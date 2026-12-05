import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// What Apply leaves out of a ticked GPU identity is said while it is still
// to do: not while a run is going, which may be the one doing it, and again
// once that run has ended with the row still ticked.

private let crossOver = URL(filePath: "/made-up/Applications/CrossOver.app")

/// A GPTK folder whose D3DMetal is no build the engine knows, so a GPU
/// identity run leaves it out.
private let unknownD3DMetal = GPTKFolder(
    name: "apple_gptk3", version: "2.0", identity: .unsupported(reason: "made-up reason"))

/// One patched CrossOver whose jobs each wait until the test lets them end.
private final class HeldEngine: PatchEngine {
    let released = Mutex(false)

    private var runner: Runner {
        Runner(
            kind: .crossover, name: "CrossOver", path: crossOver, version: "26.3.0", wine: .patched,
            gptk: .stock(version: "3.0"), gptkFolders: [unknownD3DMetal])
    }

    func listRunners() async throws -> [Runner] { [runner] }
    func inspectRunner(at url: URL) async throws -> Runner { runner }
    func listBottles() async throws -> [Bottle] { [] }
    func inspectBottle(at url: URL) async throws -> Bottle { throw EngineError.notImplemented("no bottles") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        AsyncThrowingStream { continuation in
            Task {
                while !released.withLock({ $0 }) { try? await Task.sleep(for: .milliseconds(1)) }
                continuation.yield(.finished(target: crossOver, .done))
                continuation.finish()
            }
        }
    }
}

/// Lets the model's tasks run until `condition` holds, waiting at most
/// `limit` in all.
@MainActor
private func eventually(within limit: Duration = .seconds(10), _ condition: () -> Bool) async -> Bool {
    let end = ContinuousClock.now + limit
    while ContinuousClock.now < end {
        if condition() { return true }
        try? await Task.sleep(for: .milliseconds(2))
    }
    return condition()
}

@Test @MainActor func theIdentitysLeftOutPartsWaitForARunToEnd() async throws {
    let engine = HeldEngine()
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    model.setSelected(true, crossOver, in: .wine)
    let leftOut = model.identityLeftOut(of: try #require(model.runners.first))
    #expect(!leftOut.isEmpty)
    #expect(model.leftOutReasons == leftOut)

    // A Restore of the same runner's Wine keeps the identity row ticked.
    let restore = Task { await model.restore(crossOver, in: .wine) }
    #expect(await eventually { model.run.isRunning })
    #expect(model.leftOutReasons.isEmpty)

    engine.released.withLock { $0 = true }
    await restore.value
    #expect(!model.run.isRunning)
    #expect(model.isSelected(crossOver, in: .wine))
    #expect(model.leftOutReasons == leftOut)
}
