import Foundation
import Synchronization
import Testing

@testable import CuveeKit

/// The sample engine whose CrossOver Preview holds the switches in front of
/// D3DMetal a test puts there, each written by its own jobs as the engine
/// does: turning one on where its D3DMetal can't take it is refused, and
/// neither changes the other.
final class FrontDisk: PatchEngine {
    static let preview = Sample.crossOverPreview
    static let downloadBroke = "The download broke off."
    /// The engine's refusal where the D3DMetal installed can't be opened
    /// through the library.
    static let engineTooOld =
        "this CrossOver's D3DMetal is too old, so nothing was changed. "
        + "Install the newest Game Porting Toolkit 4 to use this."

    let inner: PreviewEngine
    let held: Mutex<(rayTracing: RayTracing, frameGeneration: FrameGeneration)>
    /// Why Cuvee's library does nothing on this Mac, where a test gives a
    /// reason.
    let hold: Mutex<LibraryHold?>
    /// Whether a GPTK install fails, as a download that breaks off does.
    let gptkFails: Bool
    /// The bottles in place of the sample's, where a test gives some.
    let bottles: [Bottle]?
    /// Every job asked of it, in order.
    let ran = Mutex<[Job]>([])

    init(
        _ rayTracing: RayTracing, _ frameGeneration: FrameGeneration, hold: LibraryHold?, gptkFails: Bool,
        licence: PreviewEngine.LicenceAnswer, bottles: [Bottle]?
    ) {
        // A GPTK with a licence to ask about is one not installed yet.
        inner = PreviewEngine(scenario: licence == .none ? .typical : .fresh, stepDelay: .zero, licence: licence)
        held = Mutex((rayTracing, frameGeneration))
        self.hold = Mutex(hold)
        self.gptkFails = gptkFails
        self.bottles = bottles
    }

    /// A model that has read such a disk; `signedIn` to Apple, as a GPTK
    /// install needs.
    @MainActor
    static func loaded(
        rayTracing: RayTracing = RayTracing(state: .original),
        frameGeneration: FrameGeneration = FrameGeneration(state: .original), hold: LibraryHold? = nil,
        signedIn: Bool = false, gptkFails: Bool = false, licence: PreviewEngine.LicenceAnswer = .none,
        bottles: [Bottle]? = nil
    ) async -> (AppModel, FrontDisk) {
        let disk = FrontDisk(
            rayTracing, frameGeneration, hold: hold, gptkFails: gptkFails, licence: licence, bottles: bottles)
        let session = AppleSession(
            cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")], signedInAt: .distantPast)
        let model = AppModel(
            engine: disk, sessionStore: signedIn ? MemorySessionStore(session) : MemorySessionStore(),
            termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
        await model.refresh()
        return (model, disk)
    }

    func listRunners() async throws -> [Runner] { try await inner.listRunners().map(changed) }
    func inspectRunner(at url: URL) async throws -> Runner { changed(try await inner.inspectRunner(at: url)) }
    func listBottles() async throws -> [Bottle] {
        if let bottles { return bottles }
        return try await inner.listBottles()
    }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func libraryHold() async -> LibraryHold? { hold.withLock { $0 } }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func isKept(_ version: GPTKVersion) async -> Bool { await inner.isKept(version) }
    func fetchGPTK(_ version: GPTKVersion, session: AppleSession, cancellation: Cancellation)
        -> AsyncThrowingStream<JobEvent, any Error>
    {
        inner.fetchGPTK(version, session: session, cancellation: cancellation)
    }
    func gptkLicence(_ version: GPTKVersion) async throws -> GPTKLicence { try await inner.gptkLicence(version) }
    func agreeGPTKLicence(_ version: GPTKVersion, build: String) async throws {
        try await inner.agreeGPTKLicence(version, build: build)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        ran.withLock { $0.append(job) }
        if case .installGPTK = job, gptkFails { return ended(job.targets, .failed(Self.downloadBroke)) }
        let refused = held.withLock { held in
            switch job {
            case .setRayTracing(_, true) where held.rayTracing.unavailable != nil: return true
            case .setFrameGeneration(_, true) where held.frameGeneration.unavailable != nil: return true
            case .setRayTracing(_, let on): held.rayTracing.state = on ? .patched : .original
            case .setFrameGeneration(_, let on):
                held.frameGeneration.state = on ? .patched : .original
                if !on { held.frameGeneration.unpaced = .original }
            case .setFramePacing(_, let paced) where paced || held.frameGeneration.state == .patched:
                held.frameGeneration.unpaced = paced ? .original : .patched
            default: break
            }
            return false
        }
        return refused ? ended(job.targets, .refused(Self.engineTooOld)) : inner.run(job)
    }

    func put(_ found: any FrontSwitch) {
        held.withLock {
            if let fix = found as? RayTracing { $0.rayTracing = fix }
            if let found = found as? FrameGeneration { $0.frameGeneration = found }
        }
    }

    private func ended(_ targets: [URL], _ outcome: Outcome) -> AsyncThrowingStream<JobEvent, any Error> {
        AsyncThrowingStream { stream in
            for target in targets { stream.yield(.finished(target: target, outcome)) }
            stream.finish()
        }
    }

    private func changed(_ runner: Runner) -> Runner {
        guard runner.path == Self.preview else { return runner }
        var runner = runner
        (runner.rayTracing, runner.frameGeneration) = held.withLock { $0 }
        return runner
    }
}
