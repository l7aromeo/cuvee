import Foundation

/// One change the engine is asked to make. Each job names the installs and
/// bottles it touches, so the app can report a result for every one of them.
public enum Job: Sendable, Equatable {
    /// Make a runner's Wine report the NVIDIA card, and give the listed
    /// bottles the matching identity.
    case applyWineIdentity(runner: URL, bottles: [URL])
    /// Put the runner's original Wine files back and remove the identity from
    /// the listed bottles.
    case restoreWineIdentity(runner: URL, bottles: [URL])
    /// Download a GPTK version with the Apple session and install it.
    case installGPTK(version: GPTKVersion, session: AppleSession, runners: [URL], bottles: [URL])
    /// Put back what an earlier GPTK install replaced.
    case restoreGPTK(runners: [URL], bottles: [URL])
    /// Download a DXMT build and install it; with `d3d12`, its Direct3D 12
    /// DLL too. Only asked for when the build carries one.
    case installDXMT(build: DXMTBuild, d3d12: Bool, runners: [URL], bottles: [URL])
    /// Put back what an earlier DXMT install replaced.
    case restoreDXMT(runners: [URL], bottles: [URL])

    /// Every install and bottle the job writes to, runners first.
    public var targets: [URL] {
        switch self {
        case .applyWineIdentity(let runner, let bottles), .restoreWineIdentity(let runner, let bottles):
            [runner] + bottles
        case .installGPTK(_, _, let runners, let bottles),
            .restoreGPTK(let runners, let bottles),
            .installDXMT(_, _, let runners, let bottles),
            .restoreDXMT(let runners, let bottles):
            runners + bottles
        }
    }
}

/// How one target of a job ended, as the engine sums it up. What happened
/// to each file is in the job's log.
public enum Outcome: Sendable, Equatable {
    /// Changed as asked: patched, signed, installed or restored.
    case done
    /// Already in the wanted state; nothing was written.
    case unchanged
    /// Some parts changed and others were left alone; the reason names them.
    case partlyDone(String)
    /// Left alone on purpose, with the engine's reason.
    case refused(String)
    /// Tried and put back as it was, with the reason.
    case failed(String)

    /// True when the target is now different from before the job.
    public var changedSomething: Bool {
        switch self {
        case .done, .partlyDone: true
        case .unchanged, .refused, .failed: false
        }
    }
}

/// What a running job reports. The engine sends these from its own thread;
/// the stream hands them to whoever awaits it.
public enum JobEvent: Sendable, Equatable {
    /// The job started a step, for example "Downloading GPTK".
    case step(String)
    case log(String)
    /// One target is done.
    case finished(target: URL, Outcome)
}

/// Failures the app treats differently from a plain error message.
public enum EngineError: Error, Sendable, Equatable, LocalizedError {
    /// Apple did not accept the session; the user has to sign in again.
    case appleSessionExpired
    /// The engine does not offer this call yet.
    case notImplemented(String)
    /// Anything else, with the engine's own message.
    case failed(String)

    public var errorDescription: String? {
        switch self {
        case .appleSessionExpired: "Your Apple session has expired. Sign in again."
        case .notImplemented(let call): "The engine does not support \(call) yet."
        case .failed(let message): message
        }
    }
}

/// Everything the app asks of the patching engine. The app only ever talks to
/// this protocol, so it can run on sample data as well as on the real engine.
///
/// Every call may take time and must never run on the main thread. A
/// conformer whose underlying calls block runs them with ``offMainThread(_:)``.
public protocol PatchEngine: Sendable {
    /// Every runner found in its usual place.
    func listRunners() async throws -> [Runner]
    /// A runner at a place the user picked by hand.
    func inspectRunner(at url: URL) async throws -> Runner
    /// Every bottle found in its usual place.
    func listBottles() async throws -> [Bottle]
    /// A bottle at a place the user picked by hand.
    func inspectBottle(at url: URL) async throws -> Bottle
    /// Game Porting Toolkit downloads, newest first. Throws
    /// ``EngineError/appleSessionExpired`` when Apple rejects the session.
    func listGPTKVersions(session: AppleSession) async throws -> [GPTKVersion]
    /// The latest DXMT release first, then recent builds of main, newest first.
    func listDXMTBuilds() async throws -> [DXMTBuild]
    /// Sections this engine cannot serve yet, each with the sentence the
    /// window shows for it. Empty when every section works.
    var unavailableSections: [PatchSection: String] { get }
    /// Runs a job. The stream ends when the job does, and throws if the job
    /// as a whole failed; a failure of one target arrives as its outcome.
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error>
}

extension PatchEngine {
    /// By default an engine serves every section.
    public var unavailableSections: [PatchSection: String] { [:] }
}

/// Runs a blocking call on a background queue and waits for it without
/// holding the caller's thread, so the window stays responsive while the
/// engine works.
///
/// It runs on the caller's actor up to the hand-off, so the queue alone is
/// what keeps the work off the main thread, whatever isolation the caller
/// has; it also keeps blocking calls off Swift's cooperative threads, which
/// are few and must never wait.
public nonisolated(nonsending) func offMainThread<T: Sendable>(
    _ work: @escaping @Sendable () throws -> T
) async throws -> T {
    try await withCheckedThrowingContinuation { continuation in
        DispatchQueue.global(qos: .userInitiated).async {
            continuation.resume(with: Result { try work() })
        }
    }
}
