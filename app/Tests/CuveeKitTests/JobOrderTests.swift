import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// The order of Apply's jobs: the installs first, then the GPU identity, so
// the identity is applied to what the installs leave and its outcome is
// still true when the run ends.

private let dxmtBottle = Sample.bottleRoot.appending(path: "DXMT")

private let signedIn = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")],
    signedInAt: .distantPast
)

/// The engine's reason for leaving a DXMT bottle without its NVIDIA
/// extension alone.
private let noNVIDIAExtension =
    "DXMT without its NVIDIA extension (DXMT_ENABLE_NVEXT=1) presents no NVIDIA card, so it was left as is"

/// The engine's reason for leaving a D3DMetal alone whose kept original is
/// another build's.
private let anotherBuildKept = "D3DMetal: the kept original is another build's, which must not be lost."

/// The sample engine, with two of the real engine's rules that depend on
/// what ran earlier in the run. The GPU identity leaves a runner's D3DMetal
/// alone while its kept original is another build's, which a GPTK install
/// of that build makes its own (#193). It leaves a DXMT bottle alone while
/// DXMT_ENABLE_NVEXT is off, which the DXMT job turns on.
private final class OrderedEngine: PatchEngine, Sendable {
    let inner: PreviewEngine
    private let ran = Mutex<[Job]>([])

    init(_ inner: PreviewEngine) { self.inner = inner }

    func listRunners() async throws -> [Runner] { try await inner.listRunners() }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }

    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        let earlier = ran.withLock { ran in
            defer { ran.append(job) }
            return ran
        }
        guard case .applyWineIdentity(let runner, let bottles, let card) = job else { return inner.run(job) }
        let gptkFirst = earlier.contains {
            if case .installGPTK(_?, _, let runners, _, _, _) = $0 { runners.contains(runner) } else { false }
        }
        let extensionOn = Set(
            earlier.flatMap { job -> [URL] in
                if case .installDXMT(_, _, _, let bottles, _, _) = job { bottles } else { [] }
            })
        return AsyncThrowingStream { continuation in
            Task {
                let off = await self.inner.bottlesWithoutNVIDIAExtension(bottles).subtracting(extensionOn)
                let rest = Job.applyWineIdentity(
                    runner: runner, bottles: bottles.filter { !off.contains($0) }, card: card)
                do {
                    for try await event in self.inner.run(rest) {
                        if case .finished(runner, let outcome) = event, !gptkFirst, outcome == .done {
                            continuation.yield(.finished(target: runner, .partlyDone(anotherBuildKept)))
                        } else {
                            continuation.yield(event)
                        }
                    }
                    for bottle in bottles where off.contains(bottle) {
                        continuation.yield(.finished(target: bottle, .refused(noNVIDIAExtension)))
                    }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
        }
    }
}

extension PreviewEngine {
    /// Turns DXMT_ENABLE_NVEXT off in the bottle at `path`, and takes its
    /// identity out, as before it was ever applied.
    fileprivate func withoutNVIDIAExtension(_ path: URL) {
        guard let index = bottles.firstIndex(where: { $0.path == path }) else { return }
        bottles[index].nvidiaExtension = false
        bottles[index].nvidiaExtensionAdded = false
        bottles[index].identity = .notSet
        bottles[index].card = nil
    }

    fileprivate func bottlesWithoutNVIDIAExtension(_ paths: [URL]) -> Set<URL> {
        Set(bottles.filter { paths.contains($0.path) && $0.backend == .dxmt && !$0.nvidiaExtension }.map(\.path))
    }
}

@MainActor
private func model(_ engine: OrderedEngine) -> AppModel {
    AppModel(
        engine: engine, sessionStore: MemorySessionStore(signedIn), termsStore: MemoryTermsStore(accepted: true),
        cardStore: MemoryCardStore([:]), isSampleData: true)
}

@Test @MainActor func theIdentityGoesAfterTheInstallsOfTheSameRun() async throws {
    let engine = OrderedEngine(PreviewEngine(scenario: .fresh, stepDelay: .zero))
    let model = model(engine)
    await model.refresh()
    await model.loadDXMTBuilds()
    for section in [PatchSection.wine, .gptk, .dxmt] {
        model.setSelected(true, Sample.crossOverPreview, in: section)
    }
    let order = model.plannedJobs().map(AppModel.section(of:))
    #expect(order == [.gptk, .dxmt, .wine])
}

@Test @MainActor func aD3DMetalGPTKInstallsIsPatchedByTheIdentityAfterIt() async throws {
    let engine = OrderedEngine(PreviewEngine(scenario: .fresh, stepDelay: .zero))
    let model = model(engine)
    await model.refresh()
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    model.setSelected(true, Sample.crossOverPreview, in: .gptk)
    await model.apply()
    #expect(model.results[ResultKey(.wine, Sample.crossOverPreview)] == .done)
    #expect(model.runners.first { $0.path == Sample.crossOverPreview }?.wine == .patched)
}

@Test @MainActor func aDXMTBottleTheDXMTJobTurnsNVIDIAOnTakesTheIdentityInTheSameRun() async throws {
    let preview = PreviewEngine(scenario: .typical, stepDelay: .zero)
    await preview.withoutNVIDIAExtension(dxmtBottle)
    let engine = OrderedEngine(preview)
    let model = model(engine)
    await model.refresh()
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    model.setSelected(true, dxmtBottle, in: .dxmt, on: Sample.crossOverPreview)
    await model.apply()
    #expect(model.results[ResultKey(.wine, dxmtBottle)] == .done)
    let bottle = try #require(model.bottles.first { $0.path == dxmtBottle })
    #expect(bottle.nvidiaExtension)
    #expect(bottle.identity == .set)
}
