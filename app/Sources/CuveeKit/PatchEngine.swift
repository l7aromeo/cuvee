import Foundation
import Synchronization

/// One change the engine is asked to make. Each job names the installs and
/// bottles it touches, so the app can report a result for every one of them.
public enum Job: Sendable, Equatable {
    /// Make a runner's Wine report `card`, and give the listed bottles the
    /// matching identity.
    case applyWineIdentity(runner: URL, bottles: [URL], card: Card = .default)
    /// Put the runner's original Wine files back and remove the identity from
    /// the listed bottles.
    case restoreWineIdentity(runner: URL, bottles: [URL])
    /// Download a GPTK version with the Apple session and install it.
    /// Each runner's D3DMetal reports its card in `cards`, or the default
    /// card when it has none there. Bottles take GPTK's NVIDIA DLLs from
    /// `source`, the CrossOver whose page they were ticked on, which must
    /// hold Cuvee's GPTK once the runners are done; with no version, only
    /// bottles are named, nothing is downloaded and no session is needed.
    case installGPTK(
        version: GPTKVersion?, session: AppleSession?, runners: [URL], bottles: [URL], source: URL? = nil,
        cards: [URL: Card] = [:])
    /// Put back what an earlier GPTK install replaced.
    case restoreGPTK(runners: [URL], bottles: [URL])
    /// Download a DXMT build and install it; with `d3d12`, its Direct3D 12
    /// DLL too. Only asked for when the build carries one. Bottles take
    /// DXMT's NVIDIA DLLs from the CrossOver at `source`, the one whose page
    /// they were picked on, since every CrossOver runs the same bottles;
    /// with no build, only bottles are named and nothing is downloaded. Each
    /// CrossOver's DXMT NVAPI tells its card in `cards`, or the default card.
    case installDXMT(
        build: DXMTBuild?, d3d12: Bool, runners: [URL], bottles: [URL], source: URL? = nil,
        cards: [URL: Card] = [:])
    /// Put back what an earlier DXMT install replaced.
    case restoreDXMT(runners: [URL], bottles: [URL])
    /// Hide WINELOADER from the games of a CrossOver, or show it again by
    /// putting the kept originals back.
    case setWineloaderHidden(runner: URL, hidden: Bool)
    /// Have a CrossOver start its launcher apps with the bottle's
    /// variables, or as it ships again.
    case setLauncherEnv(runner: URL, on: Bool)
    /// Have a CrossOver's Intel bottles load Cuvee's library, which fills
    /// in the CPU features Rosetta lacks, or take it out again.
    case setCPUFeatures(runner: URL, on: Bool)
    /// Have a CrossOver's video decoder list the format games' own players
    /// need and decode in memory, and add Cuvee's WMV and WMA decoder, or
    /// put back what it shipped.
    case setVideoDecoder(runner: URL, on: Bool)
    /// Have Metal keep up to `size` of compiled shaders for each game in a
    /// CrossOver's bottles, or, without one, macOS's own 1 GB again.
    case setShaderCache(runner: URL, size: ShaderCacheSize?)
    /// Have games in a CrossOver's bottles run without NVIDIA's opacity
    /// micromaps, which Apple's D3DMetal stops at, or leave them as they are.
    case setRayTracing(runner: URL, on: Bool)
    /// Have Cuvee's D3DMetal library make the frames of multi frame
    /// generation in every D3DMetal bottle of a CrossOver where DLSS is on,
    /// or stop.
    case setFrameGeneration(runner: URL, on: Bool)
    /// Pace multi frame generation's frames to the display in a
    /// CrossOver's D3DMetal bottles, the default, or show them as made.
    case setFramePacing(runner: URL, paced: Bool)

    /// Every install and bottle the job writes to, runners first.
    public var targets: [URL] { runners + bottles }

    /// The installs the job writes to.
    public var runners: [URL] {
        switch self {
        case .applyWineIdentity(let runner, _, _), .restoreWineIdentity(let runner, _),
            .setWineloaderHidden(let runner, _), .setLauncherEnv(let runner, _),
            .setCPUFeatures(let runner, _), .setVideoDecoder(let runner, _), .setShaderCache(let runner, _),
            .setRayTracing(let runner, _), .setFrameGeneration(let runner, _), .setFramePacing(let runner, _):
            [runner]
        case .installGPTK(_, _, let runners, _, _, _), .restoreGPTK(let runners, _),
            .installDXMT(_, _, let runners, _, _, _), .restoreDXMT(let runners, _):
            runners
        }
    }

    /// The bottles the job writes to.
    public var bottles: [URL] {
        switch self {
        case .applyWineIdentity(_, let bottles, _), .restoreWineIdentity(_, let bottles): bottles
        case .installGPTK(_, _, _, let bottles, _, _), .restoreGPTK(_, let bottles),
            .installDXMT(_, _, _, let bottles, _, _), .restoreDXMT(_, let bottles):
            bottles
        case .setWineloaderHidden, .setLauncherEnv, .setCPUFeatures, .setVideoDecoder, .setShaderCache, .setRayTracing,
            .setFrameGeneration, .setFramePacing:
            []
        }
    }

    /// The card the job makes `runner` report, for the jobs that write one.
    public func card(for runner: URL) -> Card {
        switch self {
        case .applyWineIdentity(_, _, let card): card
        case .installGPTK(_, _, _, _, _, let cards), .installDXMT(_, _, _, _, _, let cards):
            cards[runner] ?? .default
        case .restoreWineIdentity, .restoreGPTK, .restoreDXMT, .setWineloaderHidden, .setLauncherEnv,
            .setCPUFeatures, .setVideoDecoder, .setShaderCache, .setRayTracing, .setFrameGeneration, .setFramePacing:
            .default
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
    /// Not reached because the run was cancelled: as it was, and still to
    /// do.
    case cancelled

    /// True when the target is now different from before the job.
    public var changedSomething: Bool {
        switch self {
        case .done, .partlyDone: true
        case .unchanged, .refused, .failed, .cancelled: false
        }
    }
}

/// What a running job reports. The engine sends these from its own thread;
/// the stream hands them to whoever awaits it.
public enum JobEvent: Sendable, Equatable {
    /// The job started a step, for example "Downloading GPTK".
    case step(String)
    case log(String)
    /// How far a download has come. Only a GPTK install sends these, while
    /// it downloads Apple's disk image.
    case progress(DownloadProgress)
    /// Apple's cookies as the engine holds them after a call to Apple, sent
    /// before the job goes on or fails.
    case cookies([ReturnedCookie])
    /// One target is done.
    case finished(target: URL, Outcome)
    /// What one target should know beside its outcome, in the engine's
    /// words; sent with the job's report, after the target is done.
    case notes(target: URL, [String])
}

/// How far a download has come, in bytes.
///
/// Mirrors the engine's `DownloadProgress`; the bridge (GPTK pull request 7)
/// may reshape how it arrives, not what it says.
public struct DownloadProgress: Sendable, Equatable {
    public var received: Int64
    /// The whole size, when Apple sends one; nil when it does not.
    public var total: Int64?

    public init(received: Int64, total: Int64?) {
        self.received = received
        self.total = total
    }

    /// Between 0 and 1, or nil when the size is unknown, so the bar never
    /// pretends to know how far along it is.
    public var fraction: Double? {
        guard let total, total > 0 else { return nil }
        return min(Double(received) / Double(total), 1)
    }
}

/// What a call to Apple answered, with the engine's cookies as they stand
/// after it, failed or not.
///
/// The bridge (GPTK pull request 7) may reshape how the cookies arrive.
public struct AppleReply<Value: Sendable>: Sendable {
    public var result: Result<Value, any Error>
    /// Nil when the engine made no call to Apple, or does not hand its
    /// cookies back; then the session stays as it is.
    public var cookies: [ReturnedCookie]?

    public init(_ result: Result<Value, any Error>, cookies: [ReturnedCookie]?) {
        self.result = result
        self.cookies = cookies
    }
}

/// Asks a running job to stop as soon as it safely can. The job still ends
/// through its stream and reports every target; one it did not get to is
/// unchanged.
///
/// The real engine has its own cancel token; ``onCancel(_:)`` passes the
/// cancel on to it.
public final class Cancellation: Sendable {
    /// Whether it was cancelled, and what to run when it is.
    private let state = Mutex<(cancelled: Bool, actions: [@Sendable () -> Void])>((false, []))

    public init() {}

    public func cancel() {
        let actions = state.withLock { state in
            guard !state.cancelled else { return [@Sendable () -> Void]() }
            state.cancelled = true
            defer { state.actions = [] }
            return state.actions
        }
        for action in actions { action() }
    }

    public var isCancelled: Bool {
        state.withLock { $0.cancelled }
    }

    /// Runs `action` once when this is cancelled, or right away when it
    /// already was.
    public func onCancel(_ action: @escaping @Sendable () -> Void) {
        let now = state.withLock { state in
            if state.cancelled { return true }
            state.actions.append(action)
            return false
        }
        if now { action() }
    }
}

/// Failures the app treats differently from a plain error message.
///
/// The cases carrying a message hold the engine's own sentence. The Apple
/// cases mirror the engine's `AppleError`; the bridge (GPTK pull request 7)
/// maps onto them.
enum EngineError: Error, Sendable, Equatable, LocalizedError {
    /// Apple did not accept the session; the user has to sign in again.
    case appleSessionExpired(String)
    /// Apple lists the toolkit for this Apple ID, but with no file to
    /// download.
    case gptkNotEntitled(String)
    /// Apple lists no toolkit to download at all.
    case noGPTKListed(String)
    /// The user cancelled the job before anything changed.
    case cancelled(String)
    /// macOS refused to let Cuvee change a runner's bundle because Cuvee
    /// does not have App Management; nothing was changed.
    case needsAppManagement(String)
    /// The GPTK image carries a licence the user has not agreed to, so
    /// nothing of it was installed.
    case gptkLicenceNotAgreed(String)
    /// The GPTK image carries a licence that cannot be read, so the user
    /// cannot be asked to agree to it.
    case gptkLicenceUnreadable(String)
    /// The engine does not offer this call yet.
    case notImplemented(String)
    /// Anything else, with the engine's own message: an unexpected listing,
    /// a network failure.
    case failed(String)

    var errorDescription: String? {
        switch self {
        case .appleSessionExpired(let message), .gptkNotEntitled(let message), .noGPTKListed(let message),
            .cancelled(let message), .needsAppManagement(let message), .gptkLicenceNotAgreed(let message),
            .gptkLicenceUnreadable(let message), .failed(let message):
            message
        case .notImplemented(let call): "The engine does not support \(call) yet."
        }
    }
}

/// Where a GPTK build stands with the licence Apple's disk image carries.
public enum GPTKLicence: Sendable, Equatable {
    /// The image is not kept, so its licence is unknown until it is
    /// downloaded.
    case notKept
    /// The image carries no licence.
    case unlicensed
    /// The user agreed to this build's licence.
    case agreed
    /// A licence the user has not agreed to: `build`, the image's SHA-256,
    /// which agreeing names, and the licence as an RTF document.
    case asks(build: String, rtf: Data)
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
    /// Game Porting Toolkit downloads, newest first, and Apple's cookies
    /// after the call. Fails with ``EngineError/appleSessionExpired(_:)``
    /// when Apple rejects the session, ``EngineError/gptkNotEntitled(_:)``
    /// and ``EngineError/noGPTKListed(_:)`` when there is nothing this Apple
    /// ID can download.
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]>
    /// Every DXMT release, newest first, and the recent builds of main the
    /// engine offers, newest first. There may be no recent builds at all.
    /// Builds of main it holds back come apart, with the reason.
    func listDXMTBuilds() async throws -> DXMTListing

    /// What each layer of a runner tells games about the graphics card,
    /// judged against `card`, the one picked for it.
    func gamesSee(runner: URL, card: Card) async throws -> GamesSee

    /// What each layer of a bottle tells games about the graphics card
    /// when the CrossOver at `runner` runs it, judged against `card`, the
    /// one picked for that CrossOver. Every CrossOver can run any bottle,
    /// and each tells games what its own Wine and backends do.
    func gamesSee(bottle: URL, runner: URL, card: Card) async throws -> GamesSee

    /// Windows processes still running on a Wine that has been removed.
    /// Empty when there are none or they cannot be listed.
    func leftoverWineProcesses() async -> [WineProcess]

    /// Whether each runner at `runners` runs now, read without its files so
    /// it can be asked often: its blockers of the kinds
    /// ``Blocker/Kind/isAboutRunning``, or nil for a path that holds no
    /// runner any more, and the crash handlers closed games left on it.
    func running(_ runners: [URL]) async -> [RunningRead]

    /// The folders the engine reads runners and bottles from, to watch for
    /// changes; nil for an engine that reads no real folders.
    func places() async -> Places?

    /// Why Cuvee's library in front of D3DMetal, which the ray tracing and
    /// frame generation switches put there, does nothing on this Mac; nil
    /// where it works.
    func libraryHold() async -> LibraryHold?

    /// Refuses, with the engine's sentence, a folder or bundle the user
    /// picked that this engine may not use, such as one off a sample disk.
    /// Asked before the pick reaches anything else.
    func checkPick(_ url: URL) async throws

    /// Asks CrossOver again where it keeps its bottles, after its
    /// preferences changed. True when the folder moved: ``places()`` and
    /// ``bottles()`` read the new one from then on.
    func rereadBottleFolder() async -> Bool

    /// Ends these leftover processes, each only while it still is one.
    func forceQuitLeftovers(_ pids: [UInt32]) async -> [ForceQuitResult]
    /// Ends these crash handlers, which ``running(_:)`` listed for the
    /// runner at `runner`, each only while it still is the handler of that
    /// closed game on that runner. One result for each pid, in order.
    func forceQuitHandlers(runner: URL, _ handlers: [LeftHandler]) async -> [ForceQuitResult]
    /// Bytes the GPTK images and DXMT builds kept for reuse take.
    func keptDownloadsSize() async throws -> UInt64
    /// Removes every GPTK image and DXMT build kept for reuse, and returns
    /// the bytes they took.
    func clearKeptDownloads() async throws -> UInt64
    /// Whether `version`'s disk image is kept for reuse, so installing it
    /// downloads nothing. A look that changes nothing.
    func isKept(_ version: GPTKVersion) async -> Bool
    /// Whether `build`'s archives are kept for reuse as listed, so
    /// installing it downloads nothing. A look that changes nothing.
    func isKept(_ build: DXMTBuild) async -> Bool
    /// Where `version`'s build stands with its licence, read from the kept
    /// image without attaching it. A look that changes nothing. Throws
    /// ``EngineError/gptkLicenceUnreadable(_:)`` for a licence that cannot
    /// be read.
    func gptkLicence(_ version: GPTKVersion) async throws -> GPTKLicence
    /// Records that the user agreed to the licence of `version`'s build
    /// `build`. Called only on the user's own answer.
    func agreeGPTKLicence(_ version: GPTKVersion, build: String) async throws
    /// Downloads `version`'s image with `session` and keeps it, without
    /// attaching it, so its licence can be shown before any install. Sends
    /// steps, progress and cookies as a job does; a kept image downloads
    /// nothing.
    func fetchGPTK(_ version: GPTKVersion, session: AppleSession, cancellation: Cancellation)
        -> AsyncThrowingStream<JobEvent, any Error>
    /// Sections this engine cannot serve yet, each with the sentence the
    /// window shows for it. Empty when every section works.
    var unavailableSections: [PatchSection: String] { get }
    /// Runs a job. The stream ends when the job does, and throws if the job
    /// as a whole failed; a failure of one target arrives as its outcome.
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error>
    /// Runs a job that stops early once `cancellation` is cancelled, still
    /// reporting every target.
    func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error>
}

extension PatchEngine {
    /// By default an engine serves every section.
    public var unavailableSections: [PatchSection: String] { [:] }

    /// By default an engine does not read what games see.
    public func gamesSee(runner: URL, card: Card) async throws -> GamesSee {
        throw EngineError.notImplemented("reading what games see")
    }

    public func gamesSee(bottle: URL, runner: URL, card: Card) async throws -> GamesSee {
        throw EngineError.notImplemented("reading what games see")
    }

    public func leftoverWineProcesses() async -> [WineProcess] { [] }

    /// By default each runner is read whole and its running blockers kept.
    public func running(_ runners: [URL]) async -> [RunningRead] {
        var read: [RunningRead] = []
        for url in runners {
            let runner = try? await inspectRunner(at: url)
            read.append(RunningRead(runner: url, blockers: runner?.blockers.filter(\.kind.isAboutRunning)))
        }
        return read
    }

    /// By default an engine reads no folders worth watching.
    public func places() async -> Places? { nil }

    /// By default nothing holds the library back.
    public func libraryHold() async -> LibraryHold? { nil }

    /// By default an engine takes any pick.
    public func checkPick(_ url: URL) async throws {}

    /// By default the bottle folder never moves.
    public func rereadBottleFolder() async -> Bool { false }

    public func forceQuitLeftovers(_ pids: [UInt32]) async -> [ForceQuitResult] {
        pids.map { ForceQuitResult(pid: $0, .failed(cannotForceQuit)) }
    }

    public func forceQuitHandlers(runner: URL, _ handlers: [LeftHandler]) async -> [ForceQuitResult] {
        handlers.map { ForceQuitResult(pid: $0.pid, .failed(cannotForceQuit)) }
    }

    /// By default an engine keeps no downloads.
    public func keptDownloadsSize() async throws -> UInt64 { 0 }

    public func clearKeptDownloads() async throws -> UInt64 { 0 }

    public func isKept(_ version: GPTKVersion) async -> Bool { false }

    /// By default an engine's images carry no licence.
    public func gptkLicence(_ version: GPTKVersion) async throws -> GPTKLicence { .unlicensed }

    public func agreeGPTKLicence(_ version: GPTKVersion, build: String) async throws {}

    public func fetchGPTK(_ version: GPTKVersion, session: AppleSession, cancellation: Cancellation)
        -> AsyncThrowingStream<JobEvent, any Error>
    {
        AsyncThrowingStream { $0.finish() }
    }

    public func isKept(_ build: DXMTBuild) async -> Bool { false }

    /// By default a job cannot be cancelled and runs to its end.
    public func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        run(job)
    }
}

/// One runner's running state, read alone: see ``PatchEngine/running(_:)``.
public struct RunningRead: Sendable, Equatable {
    public let runner: URL
    /// Nil when no runner is at ``runner`` any more.
    public let blockers: [Blocker]?
    /// Crash handlers closed games left running on it; empty when the
    /// processes could not all be listed.
    public let handlers: [LeftHandler]
    /// True when the handlers, with Wine's own servers and services, are
    /// all that keeps the runner running.
    public let onlyHandlers: Bool

    public init(runner: URL, blockers: [Blocker]?, handlers: [LeftHandler] = [], onlyHandlers: Bool = false) {
        self.runner = runner
        self.blockers = blockers
        self.handlers = handlers
        self.onlyHandlers = onlyHandlers
    }
}

/// The folders the engine reads runners and bottles from.
public struct Places: Sendable, Equatable {
    /// Folders searched for CrossOver.
    public let applications: [URL]
    /// Each of `applications` as the engine words it, such as
    /// `/Applications`.
    public let shownApplications: [String]
    /// Where Yaagl's folders are.
    public let applicationSupport: URL
    /// `applicationSupport` as the engine words it, such as
    /// `~/Library/Application Support`.
    public let shownApplicationSupport: String
    /// CrossOver's bottle folder.
    public let bottleDir: URL
    /// Where Cuvee keeps originals, records and downloads.
    public let keepRoot: URL
    /// CrossOver's preferences file: when it changes, the bottle folder may
    /// have moved.
    public let crossOverPreferences: URL

    public init(
        applications: [URL], shownApplications: [String], applicationSupport: URL, shownApplicationSupport: String,
        bottleDir: URL, keepRoot: URL, crossOverPreferences: URL
    ) {
        self.applications = applications
        self.shownApplications = shownApplications
        self.applicationSupport = applicationSupport
        self.shownApplicationSupport = shownApplicationSupport
        self.bottleDir = bottleDir
        self.keepRoot = keepRoot
        self.crossOverPreferences = crossOverPreferences
    }
}

/// What an engine that cannot end processes says for each one.
let cannotForceQuit = "This engine cannot force quit processes."

/// Runs a blocking call on a background queue and waits for it without
/// holding the caller's thread, so the window stays responsive while the
/// engine works.
///
/// It runs on the caller's actor up to the hand-off, so the queue alone is
/// what keeps the work off the main thread, whatever isolation the caller
/// has; it also keeps blocking calls off Swift's cooperative threads, which
/// are few and must never wait.
nonisolated(nonsending) func offMainThread<T: Sendable>(
    _ work: @escaping @Sendable () throws -> T
) async throws -> T {
    try await withCheckedThrowingContinuation { continuation in
        DispatchQueue.global(qos: .userInitiated).async {
            continuation.resume(with: Result { try work() })
        }
    }
}
