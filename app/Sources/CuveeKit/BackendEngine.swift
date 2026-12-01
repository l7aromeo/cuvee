import CuveeBackend
import Foundation

/// The real engine: the Rust code behind the UniFFI bindings in
/// `CuveeBackend`.
///
/// It only translates. Every state, outcome and sentence comes from the
/// engine as it is; the model decides what the window offers. The bindings
/// block and their records are not `Sendable`, so each call runs on a
/// background queue and is turned into this module's own types there.
///
/// The engine cannot list or install GPTK or DXMT builds yet; those calls
/// throw ``EngineError/notImplemented(_:)``, and ``unavailableSections``
/// says so for the window.
public struct BackendEngine: PatchEngine {
    private let engine: Result<CuveeEngine, EngineError>

    /// The engine for the signed-in Mac user: their home folder and the
    /// usual Applications folders. If it cannot start, every call throws
    /// the reason.
    public init() {
        do {
            engine = .success(try CuveeEngine.forCurrentUser())
        } catch {
            engine = .failure(Self.translate(error))
        }
    }

    /// An engine built for a given world, such as `CuveeEngine.inFolders`
    /// in tests.
    public init(engine: CuveeEngine) {
        self.engine = .success(engine)
    }

    /// Version of the Rust engine the app was built with.
    public var version: String { Engine.version }

    public var unavailableSections: [PatchSection: String] { Self.unavailable }

    /// What the engine does not offer yet, in the words the window shows.
    static let unavailable: [PatchSection: String] = [
        .gptk: "Cuvee cannot download or install GPTK yet. The rows show what it found.",
        .dxmt: "Cuvee cannot download or install DXMT builds yet. The rows show what it found.",
    ]

    public func listRunners() async throws -> [Runner] {
        try await call { engine in engine.runners().map(Self.runner) }
    }

    public func inspectRunner(at url: URL) async throws -> Runner {
        let path = Self.path(of: url)
        return try await call { engine in Self.runner(try engine.inspectRunner(path: path)) }
    }

    public func listBottles() async throws -> [Bottle] {
        try await call { engine in try engine.bottles().map(Self.bottle) }
    }

    public func inspectBottle(at url: URL) async throws -> Bottle {
        let path = Self.path(of: url)
        return try await call { engine in Self.bottle(try engine.inspectBottle(path: path)) }
    }

    public func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.failure(EngineError.notImplemented("listing GPTK versions")), cookies: nil)
    }

    public func listDXMTBuilds() async throws -> [DXMTBuild] {
        throw EngineError.notImplemented("listing DXMT builds")
    }

    public func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        AsyncThrowingStream { continuation in
            let engine: CuveeEngine
            do {
                engine = try self.engine.get()
            } catch {
                continuation.finish(throwing: error)
                return
            }
            let runner: URL
            let bottles: [URL]
            let restoring: Bool
            switch job {
            case .applyWineIdentity(let target, let targets):
                (runner, bottles, restoring) = (target, targets, false)
            case .restoreWineIdentity(let target, let targets):
                (runner, bottles, restoring) = (target, targets, true)
            case .installGPTK, .restoreGPTK:
                continuation.finish(throwing: EngineError.notImplemented("installing or restoring GPTK"))
                return
            case .installDXMT, .restoreDXMT:
                continuation.finish(throwing: EngineError.notImplemented("installing or restoring DXMT"))
                return
            }
            let runnerPath = Self.path(of: runner)
            let bottlePaths = bottles.map(Self.path(of:))
            let listener = StreamListener(continuation)
            DispatchQueue.global(qos: .userInitiated).async {
                do {
                    // The engine logs each file and each bottle's change
                    // itself while the job runs; the report adds nothing to
                    // the log.
                    _ =
                        restoring
                        ? try engine.restoreIdentity(runner: runnerPath, bottles: bottlePaths, listener: listener)
                        : try engine.applyIdentity(runner: runnerPath, bottles: bottlePaths, listener: listener)
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: Self.translate(error))
                }
            }
        }
    }

    /// Runs a blocking call off the main thread, translating its error.
    private func call<T: Sendable>(_ work: @escaping @Sendable (CuveeEngine) throws -> T) async throws -> T {
        let engine = try self.engine.get()
        do {
            return try await offMainThread { try work(engine) }
        } catch {
            throw Self.translate(error)
        }
    }
}

/// Hands what a running job tells its listener to the job's stream. The
/// engine calls it on the thread the job runs on; the continuation may be
/// used from any thread.
private final class StreamListener: JobListener, Sendable {
    private let continuation: AsyncThrowingStream<JobEvent, any Error>.Continuation

    init(_ continuation: AsyncThrowingStream<JobEvent, any Error>.Continuation) {
        self.continuation = continuation
    }

    func step(text: String) {
        continuation.yield(.step(text))
    }

    func log(line: String) {
        continuation.yield(.log(line))
    }

    func targetFinished(path: String, outcome: TargetOutcome) {
        continuation.yield(.finished(target: BackendEngine.url(of: path), BackendEngine.outcome(outcome)))
    }
}

// MARK: - Translation, one bridge type to one app type

extension BackendEngine {
    /// The engine's error as the app's, keeping the engine's own sentence.
    static func translate(_ error: any Error) -> EngineError {
        if let error = error as? EngineError { return error }
        guard let error = error as? CuveeBackend.EngineError else { return .failed(error.localizedDescription) }
        switch error {
        case .AppleSignInNeeded(let message): return .appleSessionExpired(message)
        case .GptkNotEntitled(let message): return .gptkNotEntitled(message)
        case .NoGptkListed(let message): return .noGPTKListed(message)
        case .Cancelled(let message): return .cancelled(message)
        case .NotRunner(_, let message), .NotSupported(_, let message), .NotBottle(_, let message),
            .NoBottles(_, _, let message), .Blocked(_, let message), .NothingNamed(let message),
            .Failed(let message):
            return .failed(message)
        }
    }

    /// The bridge speaks in paths without a trailing slash; the app keys rows
    /// by directory URLs.
    static func url(of path: String) -> URL {
        URL(filePath: path, directoryHint: .isDirectory)
    }

    static func path(of url: URL) -> String {
        let path = url.path(percentEncoded: false)
        return path.count > 1 && path.hasSuffix("/") ? String(path.dropLast()) : path
    }

    static func runner(_ runner: CuveeBackend.Runner) -> Runner {
        Runner(
            kind: kind(runner.kind),
            name: runner.name,
            path: url(of: runner.path),
            version: runner.version,
            wineVersion: runner.wineVersion,
            wine: state(runner.wine.summary),
            wineParts: runner.wine.files.map { WinePart($0.label, part($0.after)) },
            renderBackend: runner.renderBackend.map(backend),
            // The runner view says which GPTK folders exist, not what Cuvee
            // installed in them.
            gptk: runner.gptk.isEmpty ? .notApplicable : .unknown,
            gptkFolders: runner.gptk.map { folder in
                GPTKFolder(
                    name: URL(filePath: folder.dir).lastPathComponent, version: folder.d3dmetalVersion,
                    identity: state(folder.identity.summary))
            },
            dxmt: runner.dxmtPresent ? .present(version: nil) : .absent,
            blockers: runner.blockers.map(blocker)
        )
    }

    static func bottle(_ bottle: CuveeBackend.Bottle) -> Bottle {
        Bottle(
            name: bottle.name,
            path: url(of: bottle.path),
            runner: kind(bottle.family),
            backend: backend(bottle.backend),
            identity: identity(bottle.identity),
            gptk: .unknown,
            gptkParts: [WinePart(trustedRoot, part(bottle.trustsCuveeCa))]
                + bottle.gptkDlls.map { WinePart($0.label, part($0.after)) },
            dxmt: .unknown
        )
    }

    static func kind(_ kind: CuveeBackend.RunnerKind) -> RunnerKind {
        switch kind {
        case .crossOver: .crossover
        case .yaagl: .yaagl
        }
    }

    static func state(_ summary: PatchSummary) -> PatchState {
        switch summary {
        case .original: .original
        case .patched: .patched
        case .patchedUnsigned: .patchedUnsigned
        case .patchedEarlierIdentity: .patchedEarlierIdentity
        case .partlyPatched: .partlyPatched
        case .unsupported(let reason): .unsupported(reason: reason)
        case .missing: .missing
        }
    }

    static func part(_ state: FileState) -> WinePart.State {
        switch state {
        case .missing: .missing
        case .original: .original
        case .patched: .patched
        case .patchedUnsigned: .patchedUnsigned
        case .patchedEarlierIdentity: .patchedEarlierIdentity
        case .partlyPatched: .partlyPatched
        case .unrecognised(let reason): .unrecognised(reason: reason)
        case .ownValues(let keys): .ownValues(keys: keys)
        case .reverted: .reverted
        }
    }

    /// Label of a bottle's trust in Cuvee's signing root, as the engine's
    /// job reports name it.
    static let trustedRoot = "Trusted root"

    static func blocker(_ blocker: CuveeBackend.Blocker) -> Blocker {
        let kind: Blocker.Kind =
            switch blocker.kind {
            case .running: .running
            case .cannotCheckRunning: .cannotCheckRunning
            case .awaitingFirstLaunch: .awaitingFirstLaunch
            case .notWritable: .notWritable
            case .notEnoughSpace: .notEnoughSpace
            }
        return Blocker(kind, blocker.message)
    }

    static func backend(_ backend: CuveeBackend.Backend) -> GraphicsBackend {
        switch backend {
        case .d3dMetal: .d3dmetal
        case .dxmt: .dxmt
        case .other(let name): .other(name)
        case .unset: .unset
        }
    }

    static func identity(_ identity: CuveeBackend.BottleIdentity) -> BottleIdentity {
        switch identity {
        case .set: .set
        case .ownValues(let keys): .ownValues(keys: keys)
        case .partial(let missing): .partial(missing: missing)
        case .notSet: .notSet
        case .notApplicable(let reason): .notApplicable(reason: reason)
        }
    }

    static func outcome(_ outcome: TargetOutcome) -> Outcome {
        switch outcome {
        case .done: .done
        case .unchanged: .unchanged
        case .partlyDone(let reason): .partlyDone(reason)
        case .refused(let reason): .refused(reason)
        case .failed(let reason): .failed(reason)
        }
    }
}
