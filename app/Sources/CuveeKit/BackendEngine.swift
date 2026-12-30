import CuveeBackend
import Foundation
import Synchronization

/// The real engine: the Rust code behind the UniFFI bindings in
/// `CuveeBackend`.
///
/// It only translates. Every state, outcome and sentence comes from the
/// engine as it is; the model decides what the window offers. The bindings
/// block and their records are not `Sendable`, so each call runs on a
/// background queue and is turned into this module's own types there.
public struct BackendEngine: PatchEngine {
    private let engine: Result<CuveeEngine, EngineError>

    /// The engine for the signed-in Mac user: their home folder and the
    /// usual Applications folders, with the signing key this build keeps
    /// (``SecretsVault/signingKeyStore(chainKept:)``). If it cannot start,
    /// every call throws the reason.
    public init(vault: SecretsVault) {
        self.init(vault: vault, making: { try CuveeEngine.forCurrentUser(keyStore: $0) })
    }

    /// The engine `make` builds around the key store of `vault`'s build.
    init(vault: SecretsVault, making make: (any KeyStore) throws -> CuveeEngine) {
        let link = EngineLink()
        do {
            let made = try make(vault.signingKeyStore(chainKept: { link.engine?.hasSigningChain() ?? false }))
            link.engine = made
            engine = .success(made)
        } catch {
            engine = .failure(Self.translate(error))
        }
    }

    /// An engine built for a given world, such as `CuveeEngine.inFolders`
    /// in tests.
    public init(engine: CuveeEngine) {
        self.engine = .success(engine)
    }

    /// The engine of sample mode, on the made-up disk that
    /// `just sample-disk <scenario>` built: it reads and writes nothing
    /// outside the disk, lists only the disk's made-up processes and keeps
    /// its signing key in memory, never in the Keychain. Throws the
    /// engine's reason when there is no such disk.
    public init(sample scenario: String) throws {
        do {
            engine = .success(try CuveeEngine.sample(scenario: scenario))
        } catch {
            throw Self.translate(error)
        }
    }

    /// Opens or quits the sample disk's runner at `url`, as the user would.
    /// Refused on an engine that is not on a sample disk.
    public func setSampleRunning(_ running: Bool, _ url: URL) async throws {
        let path = Self.path(of: url)
        try await call { engine in try engine.setSampleRunning(runner: path, running: running) }
    }

    /// Every section is served.
    public var unavailableSections: [PatchSection: String] { [:] }

    public func listRunners() async throws -> [Runner] {
        try await call { engine in engine.runners().map { Self.runner($0, dxmt: Self.dxmtView(of: $0, in: engine)) } }
    }

    public func inspectRunner(at url: URL) async throws -> Runner {
        let path = Self.path(of: url)
        return try await call { engine in
            let runner = try engine.inspectRunner(path: path)
            return Self.runner(runner, dxmt: Self.dxmtView(of: runner, in: engine))
        }
    }

    /// The engine's reading of a runner's DXMT folder, when it has one.
    static func dxmtView(of runner: CuveeBackend.Runner, in engine: CuveeEngine) -> Result<DxmtView, EngineError>? {
        guard runner.dxmtPresent else { return nil }
        return Result { try engine.dxmtView(runner: runner.path) }.mapError(translate)
    }

    public func listBottles() async throws -> [Bottle] {
        try await call { engine in try engine.bottles().map(Self.bottle) }
    }

    /// The engine's read-only check of a GPTK install into `runners` and
    /// `bottles`; see ``SampleDisk/checkGPTK(runners:bottles:source:)``.
    func checkGPTK(runners: [URL], bottles: [URL], source: URL?) async throws -> [String?] {
        let apps = runners.map(Self.path(of:))
        let bottles = bottles.map(Self.path(of:))
        let source = source.map(Self.path(of:))
        return try await call { engine in try engine.checkGptk(apps: apps, bottles: bottles, source: source) }
    }

    public func inspectBottle(at url: URL) async throws -> Bottle {
        let path = Self.path(of: url)
        return try await call { engine in Self.bottle(try engine.inspectBottle(path: path)) }
    }

    public func gamesSee(runner url: URL, card: Card) async throws -> GamesSee {
        let path = Self.path(of: url)
        let card = Self.card(card)
        return try await call { engine in Self.gamesSee(try engine.gamesSee(runner: path, card: card)) }
    }

    public func gamesSee(bottle url: URL, runner: URL, card: Card) async throws -> GamesSee {
        let path = Self.path(of: url)
        let runner = Self.path(of: runner)
        let card = Self.card(card)
        return try await call { engine in
            Self.gamesSee(try engine.gamesSeeBottle(bottle: path, runner: runner, card: card))
        }
    }

    public func leftoverWineProcesses() async -> [WineProcess] {
        // The engine answers an empty list when it cannot look; only a
        // missing engine fails here, and it is reported elsewhere.
        (try? await call { engine in engine.leftoverWineProcesses().map(Self.process) }) ?? []
    }

    public func running(_ runners: [URL]) async -> [RunningRead] {
        let paths = runners.map(Self.path(of:))
        // A missing engine reads nothing; the full check reports it.
        let read = try? await call { engine in engine.running(paths: paths) }
        return (read ?? []).map { found in
            RunningRead(
                runner: Self.url(of: found.path),
                blockers: found.blockers?.map(Self.blocker),
                handlers: found.handlers.map(Self.handler), onlyHandlers: found.onlyHandlers)
        }
    }

    public func places() async -> Places? {
        try? await call { engine in
            let places = engine.places()
            let folder = Self.url(of:)
            return Places(
                applications: places.applications.map(folder), shownApplications: places.applicationsShown,
                applicationSupport: folder(places.applicationSupport),
                shownApplicationSupport: places.applicationSupportShown,
                bottleDir: folder(places.bottleDir), keepRoot: folder(places.keepRoot),
                crossOverPreferences: URL(filePath: places.crossoverPreferences, directoryHint: .notDirectory))
        }
    }

    public func libraryHold() async -> LibraryHold? {
        // A missing engine reads nothing; the full check reports it.
        try? await call { engine in
            LibraryHold(libraryWorks: engine.d3dmetalLibraryWorks(), kind: .ofThisProcess())
        }
    }

    public func checkPick(_ url: URL) async throws {
        let path = Self.path(of: url)
        try await call { engine in try engine.checkPick(path: path) }
    }

    public func rereadBottleFolder() async -> Bool {
        // A missing engine reads no folder; the full check reports it.
        (try? await call { engine in engine.rereadBottleDir() }) ?? false
    }

    public func forceQuitLeftovers(_ pids: [UInt32]) async -> [ForceQuitResult] {
        // The engine checks each pid again before it ends it, which takes a
        // moment; a missing engine ends nothing.
        let ended = try? await call { engine in engine.forceQuitLeftovers(pids: pids).map(Self.quitResult) }
        return ended ?? pids.map { ForceQuitResult(pid: $0, .failed(cannotForceQuit)) }
    }

    public func forceQuitHandlers(runner: URL, _ handlers: [CuveeKit.LeftHandler]) async -> [ForceQuitResult] {
        let path = Self.path(of: runner)
        let listed = handlers.map { CuveeBackend.LeftHandler(pid: $0.pid, name: $0.name, game: $0.game) }
        // The engine lists the processes again and checks each handler
        // before it ends it; a missing engine ends nothing.
        let ended = try? await call { engine in
            engine.forceQuitHandlers(runner: path, handlers: listed).map(Self.quitResult)
        }
        return ended ?? handlers.map { ForceQuitResult(pid: $0.pid, .failed(cannotForceQuit)) }
    }

    public func keptDownloadsSize() async throws -> UInt64 {
        try await call { engine in try engine.keptDownloadsSize() }
    }

    public func clearKeptDownloads() async throws -> UInt64 {
        try await call { engine in try engine.clearKeptDownloads() }
    }

    /// False when the engine cannot answer: the footer then counts the
    /// download, which the install checks again anyway.
    public func isKept(_ version: GPTKVersion) async -> Bool {
        guard let release = try? Self.release(of: version) else { return false }
        return (try? await call { engine in try engine.isGptkKept(release: release) }) ?? false
    }

    public func isKept(_ build: DXMTBuild) async -> Bool {
        guard let record = build.record else { return false }
        return (try? await call { engine in engine.isDxmtKept(build: record) }) ?? false
    }

    public func gptkLicence(_ version: GPTKVersion) async throws -> GPTKLicence {
        let release = try Self.release(of: version)
        return try await call { engine in Self.licence(try engine.gptkLicence(release: release)) }
    }

    public func agreeGPTKLicence(_ version: GPTKVersion, build: String) async throws {
        let release = try Self.release(of: version)
        try await call { engine in try engine.agreeGptkLicence(release: release, build: build) }
    }

    public func fetchGPTK(_ version: GPTKVersion, session: AppleSession, cancellation: Cancellation)
        -> AsyncThrowingStream<JobEvent, any Error>
    {
        AsyncThrowingStream { continuation in
            let engine: CuveeEngine
            let release: GptkRelease
            let jar: CookieJar
            do {
                engine = try self.engine.get()
                release = try Self.release(of: version)
                jar = try Self.jar(session)
            } catch {
                continuation.finish(throwing: Self.translate(error))
                return
            }
            let listener = StreamListener(continuation)
            let token = CancelToken()
            cancellation.onCancel { token.cancel() }
            DispatchQueue.global(qos: .userInitiated).async {
                // Apple may renew the session on a failed call too, so the
                // jar goes back either way, before the stream ends.
                let failure: (any Error)?
                do {
                    _ = try engine.fetchGptk(release: release, jar: jar, listener: listener, cancel: token)
                    failure = nil
                } catch {
                    failure = Self.translate(error)
                }
                continuation.yield(.cookies(Self.returned(jar)))
                continuation.finish(throwing: failure)
            }
        }
    }

    /// The engine's answer on a build's licence, the RTF as bytes.
    static func licence(_ licence: CuveeBackend.GptkLicence) -> GPTKLicence {
        switch licence {
        case .notKept: .notKept
        case .unlicensed: .unlicensed
        case .agreed: .agreed
        case .asks(let build, let rtf): .asks(build: build, rtf: rtf)
        }
    }

    /// The engine's sentence is kept for every outcome but Quit, which the
    /// window shows by the note going.
    static func quitResult(_ result: QuitResult) -> ForceQuitResult {
        switch result.outcome {
        case .quit: ForceQuitResult(pid: result.pid, .quit)
        case .gone: ForceQuitResult(pid: result.pid, .gone(result.message))
        case .notLeftover: ForceQuitResult(pid: result.pid, .notLeftover(result.message))
        case .failed: ForceQuitResult(pid: result.pid, .failed(result.message))
        case .leftRunning: ForceQuitResult(pid: result.pid, .leftRunning(result.message))
        }
    }

    static func handler(_ handler: CuveeBackend.LeftHandler) -> CuveeKit.LeftHandler {
        CuveeKit.LeftHandler(pid: handler.pid, name: handler.name, game: handler.game)
    }

    static func process(_ process: CuveeBackend.WineProcess) -> WineProcess {
        WineProcess(pid: process.pid, name: process.name, files: process.files)
    }

    public func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        let engine: CuveeEngine
        let jar: CookieJar
        do {
            engine = try self.engine.get()
            jar = try Self.jar(session)
        } catch {
            return AppleReply(.failure(error), cookies: nil)
        }
        // Apple may renew the session on a failed call too, so the jar goes
        // back either way.
        do {
            let versions = try await offMainThread { try engine.listGptkReleases(jar: jar).map(Self.version) }
            return AppleReply(.success(versions), cookies: Self.returned(jar))
        } catch {
            return AppleReply(.failure(Self.translate(error)), cookies: Self.returned(jar))
        }
    }

    public func listDXMTBuilds() async throws -> DXMTListing {
        try await call { engine in try Self.listing(try engine.listDxmtBuilds()) }
    }

    public func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        run(job, cancellation: Cancellation())
    }

    public func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        AsyncThrowingStream { continuation in
            let engine: CuveeEngine
            do {
                engine = try self.engine.get()
            } catch {
                continuation.finish(throwing: error)
                return
            }
            let listener = StreamListener(continuation)
            let work: @Sendable () throws -> Void
            switch job {
            case .applyWineIdentity(let runner, let bottles, let card):
                let (runner, bottles) = (Self.path(of: runner), bottles.map(Self.path(of:)))
                let card = Self.card(card)
                work = {
                    let report = try engine.applyIdentity(
                        runner: runner, bottles: bottles, card: card, listener: listener)
                    Self.yieldNotes(of: report, to: continuation)
                }
            case .restoreWineIdentity(let runner, let bottles):
                let (runner, bottles) = (Self.path(of: runner), bottles.map(Self.path(of:)))
                work = {
                    let report = try engine.restoreIdentity(runner: runner, bottles: bottles, listener: listener)
                    Self.yieldNotes(of: report, to: continuation)
                }
            case .installGPTK(nil, _, _, let bottles, let source, _):
                // No version names bottles alone: the engine takes GPTK's
                // DLLs from the CrossOver at `source`, asking Apple nothing.
                guard let named = Self.gptkBottles(bottles, from: source) else {
                    continuation.finish(throwing: EngineError.failed(Self.noGPTKSource))
                    return
                }
                let token = CancelToken()
                cancellation.onCancel { token.cancel() }
                work = {
                    let report = try engine.installGptkBottlesAlone(bottles: named, listener: listener, cancel: token)
                    Self.yieldNotes(of: report, to: continuation)
                }
            case .installGPTK(let version?, let session, let runners, let bottles, let source, _):
                let named = Self.gptkBottles(bottles, from: source)
                if !bottles.isEmpty, named == nil {
                    continuation.finish(throwing: EngineError.failed(Self.noGPTKSource))
                    return
                }
                let release: GptkRelease
                let jar: CookieJar
                do {
                    release = try Self.release(of: version)
                    guard let session else { throw EngineError.appleSessionExpired(AppModel.signInForGPTK) }
                    jar = try Self.jar(session)
                } catch {
                    continuation.finish(throwing: error)
                    return
                }
                let token = CancelToken()
                cancellation.onCancel { token.cancel() }
                let apps = Self.runnerCards(runners, of: job)
                work = {
                    // Apple may renew the session on a failed call too, so
                    // the jar goes back either way, before the job ends.
                    defer { continuation.yield(.cookies(Self.returned(jar))) }
                    let report = try engine.installGptk(
                        apps: apps, bottles: named, release: release, jar: jar, listener: listener, cancel: token)
                    Self.yieldNotes(of: report, to: continuation)
                }
            case .restoreGPTK(let runners, let bottles):
                let (apps, bottles) = (runners.map(Self.path(of:)), bottles.map(Self.path(of:)))
                work = {
                    let report = try engine.restoreGptk(apps: apps, bottles: bottles, listener: listener)
                    Self.yieldNotes(of: report, to: continuation)
                }
            case .installDXMT(let build, let d3d12, let runners, let bottles, let source, _):
                // No build names bottles alone: the engine takes DXMT's DLLs
                // from the CrossOver at `source`.
                let record = build?.record
                if let build, record == nil {
                    continuation.finish(
                        throwing: EngineError.failed(
                            "DXMT \(build.shortName) was not listed by the engine. List DXMT's builds again."))
                    return
                }
                let named: DxmtBottles?
                switch (bottles.isEmpty, source) {
                case (true, _): named = nil
                case (false, let source?):
                    named = DxmtBottles(source: Self.path(of: source), bottles: bottles.map(Self.path(of:)))
                case (false, nil):
                    continuation.finish(throwing: EngineError.failed(Self.noDXMTSource))
                    return
                }
                let token = CancelToken()
                cancellation.onCancel { token.cancel() }
                let paths = Self.runnerCards(runners, of: job)
                work = {
                    let report = try engine.installDxmt(
                        build: record, runners: paths, bottles: named, d3d12: d3d12, listener: listener, cancel: token
                    )
                    Self.yieldNotes(of: report, to: continuation)
                }
            case .restoreDXMT(let runners, let bottles):
                let (paths, bottles) = (runners.map(Self.path(of:)), bottles.map(Self.path(of:)))
                work = {
                    let report = try engine.restoreDxmt(runners: paths, bottles: bottles, listener: listener)
                    Self.yieldNotes(of: report, to: continuation)
                }
            case .setWineloaderHidden(let runner, let hidden):
                let runner = Self.path(of: runner)
                work = {
                    let report = try engine.setWineloaderHidden(runner: runner, hidden: hidden, listener: listener)
                    Self.yieldNotes(of: report, to: continuation)
                }
            case .setLauncherEnv(let runner, let on):
                let runner = Self.path(of: runner)
                work = {
                    let report = try engine.setLauncherEnv(runner: runner, on: on, listener: listener)
                    Self.yieldNotes(of: report, to: continuation)
                }
            case .setCPUFeatures(let runner, let on):
                let runner = Self.path(of: runner)
                work = {
                    let report = try engine.setCpuFeatures(runner: runner, on: on, listener: listener)
                    Self.yieldNotes(of: report, to: continuation)
                }
            case .setVideoDecoder(let runner, let on):
                let runner = Self.path(of: runner)
                work = {
                    var report = try engine.setVideoDecoder(runner: runner, on: on, listener: listener)
                    // The row always says which files are left as they are,
                    // so the run's own line does not repeat it.
                    report.runner.wine.files.removeAll(where: \.isUnread)
                    Self.yieldNotes(of: report, to: continuation)
                }
            case .setShaderCache(let runner, let size):
                let runner = Self.path(of: runner)
                work = {
                    var report = try engine.setShaderCache(
                        runner: runner, sizeMib: size.map { UInt32($0.mebibytes) }, listener: listener)
                    // The row always says which kind of bottle is left out,
                    // so the run's own line does not repeat it.
                    report.runner.wine.files.removeAll {
                        if case .unrecognised = $0.after { true } else { false }
                    }
                    Self.yieldNotes(of: report, to: continuation)
                }
            case .setFrameGeneration(let runner, let on):
                let runner = Self.path(of: runner)
                work = {
                    let report = try engine.setFrameGeneration(runner: runner, on: on, listener: listener)
                    Self.yieldNotes(of: report, to: continuation)
                }
            case .setFramePacing(let runner, let paced):
                let runner = Self.path(of: runner)
                work = {
                    let report = try engine.setFramePacing(runner: runner, paced: paced, listener: listener)
                    Self.yieldNotes(of: report, to: continuation)
                }
            case .setRayTracing(let runner, let on):
                let runner = Self.path(of: runner)
                work = {
                    var report = try engine.setRayTracing(runner: runner, on: on, listener: listener)
                    // The row always says which kind of bottle is left out,
                    // so the run's own line does not repeat it.
                    report.runner.wine.files.removeAll {
                        if case .unrecognised = $0.after { true } else { false }
                    }
                    Self.yieldNotes(of: report, to: continuation)
                }
            }
            DispatchQueue.global(qos: .userInitiated).async {
                do {
                    // The engine reports each target and logs each change
                    // itself while the job runs; a report adds only its
                    // notes.
                    try work()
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
final class StreamListener: JobListener, Sendable {
    private let continuation: AsyncThrowingStream<JobEvent, any Error>.Continuation
    /// Bytes of the download last passed on, nil before the first.
    private let lastProgress = Mutex<UInt64?>(nil)

    /// Bytes between two progress events. The engine reports every chunk it
    /// writes, far more often than a progress bar can show; a mebibyte is
    /// about 2,400 events for Apple's 2.4 GB disk image.
    static let progressStep: UInt64 = 1 << 20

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

    /// Passes on the first report, the last and one per ``progressStep``,
    /// and any that goes back, as when a download starts over.
    func progress(done: UInt64, total: UInt64?) {
        let due = lastProgress.withLock { last in
            let due = last.map { done < $0 || done - $0 >= Self.progressStep } ?? true
            guard due || done == total else { return false }
            last = done
            return true
        }
        guard due else { return }
        let total = total.map { Int64(clamping: $0) }
        continuation.yield(.progress(DownloadProgress(received: Int64(clamping: done), total: total)))
    }
}

/// The engine as its own key store reaches it, to ask whether a signing
/// chain is kept. Held weakly, since the engine holds the store.
final class EngineLink: Sendable {
    private struct Weak { weak var engine: CuveeEngine? }
    private let held = Mutex(Weak())

    var engine: CuveeEngine? {
        get { held.withLock { $0.engine } }
        set { held.withLock { $0.engine = newValue } }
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
        case .GptkLicenceNotAgreed(_, let message): return .gptkLicenceNotAgreed(message)
        case .GptkLicenceUnreadable(let message): return .gptkLicenceUnreadable(message)
        case .Blocked(let blockers, let message) where blockers.contains { $0.kind == .needsAppManagement }:
            return .needsAppManagement(message)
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

    /// Apple's session as a jar the engine sends and updates. A cookie the
    /// engine refuses to send means the stored session is unusable, so it
    /// reads as Apple asking to sign in again, in the engine's words.
    static func jar(_ session: AppleSession) throws -> CookieJar {
        do {
            return try CookieJar(cookies: session.cookies.map(appleCookie))
        } catch CuveeBackend.EngineError.Failed(let message) {
            throw EngineError.appleSessionExpired(message)
        } catch {
            throw translate(error)
        }
    }

    /// The bridge takes a domain without the leading dot a browser writes,
    /// and dates in whole seconds since 1970.
    static func appleCookie(_ cookie: SessionCookie) -> AppleCookie {
        let domain = cookie.domain.hasPrefix(".") ? String(cookie.domain.dropFirst()) : cookie.domain
        let expires = cookie.expires.map { Int64($0.timeIntervalSince1970.rounded(.down)) }
        return AppleCookie(name: cookie.name, value: cookie.value, domain: domain, path: cookie.path, expires: expires)
    }

    /// Every cookie the jar holds now, for the model to keep.
    static func returned(_ jar: CookieJar) -> [ReturnedCookie] {
        jar.cookies().map { cookie in
            ReturnedCookie(
                name: cookie.name, value: cookie.value, domain: cookie.domain, path: cookie.path,
                expires: cookie.expires.map { Date(timeIntervalSince1970: TimeInterval($0)) })
        }
    }

    /// Apple's listing writes dates without a zone. Read and written back as
    /// UTC, a date reaches the engine again exactly as it was listed.
    static let listingCalendar: Calendar = {
        var calendar = Calendar(identifier: .gregorian)
        calendar.timeZone = .gmt
        return calendar
    }()

    static func version(_ release: GptkRelease) -> GPTKVersion {
        let date = release.date
        let published = listingCalendar.date(
            from: DateComponents(
                year: Int(date.year), month: Int(date.month), day: Int(date.day), hour: Int(date.hour),
                minute: Int(date.minute)))
        return GPTKVersion(id: release.remotePath, version: release.version, name: release.name, published: published)
    }

    /// The engine's DXMT listing in the app's terms, each build keeping the
    /// engine's record. A date the app cannot read fails the listing.
    static func listing(_ builds: DxmtBuilds) throws -> DXMTListing {
        let releases = try builds.releases.map { release in
            var build = DXMTBuild(
                source: .release(tag: release.tag), date: try date(release.published, of: release.tag),
                commit: release.commit, built: try date(release.built, of: release.tag),
                subject: "DXMT \(release.tag)", carriesD3D12: release.carriesD3d12, downloadSize: release.asset.size)
            build.record = .release(release: release)
            return build
        }
        let commits = try builds.commits.map { commit in
            var build = DXMTBuild(
                source: .commit(sha: commit.sha),
                date: try date(commit.date, of: String(commit.sha.prefix(DXMTBuild.shortHashLength))),
                subject: commit.title, carriesD3D12: commit.carriesD3d12,
                // The engine downloads every archive, as it counts them.
                downloadSize: [commit.x86.size, commit.arm64?.size].compactMap { $0 }
                    .reduce(commit.x8664.size, AppModel.adding),
                armFiles: commit.arm64 != nil)
            build.record = .commit(build: commit)
            return build
        }
        return DXMTListing(
            builds: releases + commits, heldBack: builds.withheld.map { HeldBackDXMTBuild(sha: $0.sha, why: $0.why) },
            heldBackReleases: builds.withheldReleases.map { HeldBackDXMTRelease(tag: $0.tag, why: $0.why) },
            intelOnly: builds.intelOnly.map { IntelOnlyDXMTBuild(sha: $0.sha, why: $0.why) })
    }

    /// A date of DXMT's listing: ISO 8601 in UTC, as GitHub writes it.
    static func date(_ text: String, of build: String) throws -> Date {
        do {
            return try Date(text, strategy: .iso8601)
        } catch {
            throw EngineError.failed("DXMT's listing gives \(build) a date Cuvee cannot read: \(text).")
        }
    }

    /// The release the engine listed, rebuilt from the version the window
    /// chose. One without its date was not listed by the engine.
    static func release(of version: GPTKVersion) throws -> GptkRelease {
        let parts = version.published.map {
            listingCalendar.dateComponents([.year, .month, .day, .hour, .minute], from: $0)
        }
        guard let parts,
            let year = parts.year.flatMap(UInt16.init(exactly:)),
            let month = parts.month.flatMap(UInt8.init(exactly:)),
            let day = parts.day.flatMap(UInt8.init(exactly:)),
            let hour = parts.hour.flatMap(UInt8.init(exactly:)),
            let minute = parts.minute.flatMap(UInt8.init(exactly:))
        else {
            throw EngineError.failed(
                "GPTK \(version.version) was not listed by the engine. List Apple's releases again.")
        }
        return GptkRelease(
            name: version.name, version: version.version,
            date: ListingDate(year: year, month: month, day: day, hour: hour, minute: minute),
            remotePath: version.id)
    }

    /// The engine's layer readings, in its order, each driver written as
    /// the window shows it.
    static func gamesSee(_ seen: CuveeBackend.GamesSee) -> GamesSee {
        GamesSee(
            readings: seen.layers.map { report in
                LayerReading(
                    layer: layer(report.layer), backend: report.backend.map(backend), source: report.source,
                    card: report.card, vendorID: report.vendorId, deviceID: report.deviceId,
                    driver: report.driver.map { shownDriver(read: $0) },
                    whyUnknown: report.whyUnknown, verdict: verdict(report.verdict),
                    shortOfCard: report.shortOfCard, runnerWide: report.runnerWide, oldDriver: report.oldDriver,
                    folders: report.folders,
                    remedies: report.remedies.map(remedy), leftAsIs: report.leftAsIs, tells: report.tells,
                    unsupported: report.unsupported.map { UnsupportedFile(file: $0.file, detail: $0.detail) },
                    namedGames: report.namedGames?.map {
                        NamedGame(exe: $0.exe, vendor: $0.vendor, device: $0.device)
                    },
                    arch: report.arch.map { $0 == .arm ? .arm : .intel })
            })
    }

    static func verdict(_ verdict: CuveeBackend.Verdict) -> LayerVerdict {
        switch verdict {
        case .tells: .tells
        case .other: .other
        case .unread: .unread
        case .perBottle: .perBottle
        }
    }

    static func remedy(_ remedy: CuveeBackend.Remedy) -> Remedy {
        switch remedy {
        case .gpuIdentity: .gpuIdentity
        case .bottleIdentity(let bottle): .bottleIdentity(url(of: bottle))
        case .dxmt: .dxmt
        case .bottleDxmt(let bottle): .bottleDXMT(url(of: bottle))
        case .setting(let setting, let file): .setting(setting, file: URL(filePath: file))
        case .card(let card): .card(Self.card(card))
        case .otherDxmtBuild: .otherDXMTBuild
        case .bottleGptk(let bottle): .bottleGPTK(url(of: bottle))
        }
    }

    static func layer(_ layer: CuveeBackend.Layer) -> GamesSeeLayer {
        switch layer {
        case .wineDevices: .wine
        case .dxgi: .dxgi
        case .nvapi: .nvapi
        }
    }

    /// The notes on the runner's files from a GPU identity job's report,
    /// each after its file's name, as the job log says them: a patch redone
    /// from the installed file says so.
    static func yieldNotes(
        of report: JobReport, to continuation: AsyncThrowingStream<JobEvent, any Error>.Continuation
    ) {
        let files = report.runner.wine.files + report.runner.gptk.flatMap(\.report.files)
        let notes = files.compactMap { file in file.note.map { "\(file.label): \($0)" } }
        guard !notes.isEmpty else { return }
        continuation.yield(.notes(target: url(of: report.runner.path), notes))
    }

    /// Each bottle's notes from a GPTK job's report, after its outcome: a
    /// DLL written again with nothing different says so.
    static func yieldNotes(
        of report: GptkJobReport, to continuation: AsyncThrowingStream<JobEvent, any Error>.Continuation
    ) {
        for result in report.bottles {
            let notes = result.files.compactMap { file in file.note.map { "\(file.label): \($0)" } }
            if !notes.isEmpty { continuation.yield(.notes(target: url(of: result.path), notes)) }
        }
    }

    /// Each runner's notes from a DXMT job's report, after its outcome.
    static func yieldNotes(
        of report: DxmtJobReport, to continuation: AsyncThrowingStream<JobEvent, any Error>.Continuation
    ) {
        for result in report.runners where !result.notes.isEmpty {
            continuation.yield(.notes(target: url(of: result.path), result.notes))
        }
        for result in report.bottles {
            let notes = result.notes + result.files.compactMap { file in file.note.map { "\(file.label): \($0)" } }
            if !notes.isEmpty { continuation.yield(.notes(target: url(of: result.path), notes)) }
        }
    }

    static func runner(_ runner: CuveeBackend.Runner, dxmt view: Result<DxmtView, EngineError>? = nil) -> Runner {
        Runner(
            kind: kind(runner.kind),
            name: runner.name,
            path: url(of: runner.path),
            version: runner.version,
            wineVersion: runner.wineVersion,
            wine: state(runner.wine.summary),
            wineParts: runner.wine.files.map { WinePart($0.label, part($0.after)) },
            renderBackend: runner.renderBackend.map(backend),
            gptk: gptk(runner.gptk),
            gptkFolders: runner.gptk.map { folder in
                GPTKFolder(
                    name: URL(filePath: folder.dir).lastPathComponent,
                    version: folder.d3dmetalVersion.map(GPTKVersion.applesForm),
                    identity: state(folder.identity.summary), card: folder.card.map(card))
            },
            gptkOriginalKept: runner.gptk.first { $0.kind == .current }?.originalKept,
            gptkCrossArchitecture: runner.gptk.first { $0.kind == .current }?.crossArchitecture.map(crossArchitecture),
            card: runner.card.map(card),
            earlierCard: runner.earlierCard.map(card),
            dxmt: dxmt(view),
            dxmtCard: (try? view?.get()).flatMap(nvapiCard),
            dxmtNotes: (try? view?.get()).map {
                dxmtNotes($0, kind: kind(runner.kind), armBottles: runner.armBottles)
            } ?? [],
            dxmtHasD3D12: (try? view?.get())?.d3d12 ?? false,
            dxmtRestorable: (try? view?.get()).map(dxmtRestorable) ?? true,
            armBottles: runner.armBottles,
            d3dmetalInArm: runner.d3dmetalInArm,
            gptkServesArm: runner.gptk.first { $0.kind == .current }?.servesArm ?? false,
            dxmtArm: (try? view?.get())?.arm64.map { $0.crossoverSOwn ? .crossOversOwn : .sameBuild },
            wineloader: runner.wineloader.map(olderSwitch), launcherEnv: runner.launcherEnv.map(olderSwitch),
            cpuFeatures: runner.cpuFeatures.map(cpuFeatures),
            videoDecoder: runner.videoDecoder.map(videoDecoder),
            videoDecoderParts: runner.videoDecoder?.files.map { WinePart($0.label, part($0.after), note: $0.note) }
                ?? [],
            unknownSwitchFiles: [runner.wineloader, runner.launcherEnv].flatMap { unknownFiles($0?.files ?? []) },
            shaderCache: runner.shaderCache.map(shaderCache), rayTracing: runner.rayTracing.map(rayTracing),
            frameGeneration: runner.frameGeneration.map(frameGeneration),
            switchReach: runner.reach.map(switchReach) ?? [:],
            blockers: runner.blockers.map(blocker)
        )
    }

    /// GPTK as the folder CrossOver uses holds it, its D3DMetal version in
    /// Apple's form. A runner with no GPTK folder at all has no place for
    /// it; one with only older folders has none in the place Cuvee installs
    /// to.
    static func gptk(_ folders: [CuveeBackend.GptkFolder]) -> ComponentState {
        guard !folders.isEmpty else { return .notApplicable }
        guard let current = folders.first(where: { $0.kind == .current }) else { return .absent }
        switch current.source {
        case .codeWeavers: return .stock(version: current.d3dmetalVersion.map(GPTKVersion.applesForm))
        case .cuvee(let release): return .installed(version: release)
        case .earlierTool: return .present(version: current.d3dmetalVersion.map(GPTKVersion.applesForm))
        case .unrecognised(let reason): return .unsupported(reason: reason)
        }
    }

    /// CrossOver's CrossArchitecture folder, whose source reads as a GPTK
    /// folder's does.
    static func crossArchitecture(_ folder: CuveeBackend.CrossArchitectureFolder) -> CrossArchitecture {
        let source: CrossArchitecture.Source =
            switch folder.source {
            case .codeWeavers: .crossOver
            case .cuvee(let release): .cuvee(release: release)
            case .earlierTool, .unrecognised: .other
            }
        return CrossArchitecture(source: source, originalKept: folder.originalKept)
    }

    /// DXMT as the runner's folder holds it. No folder means no place for
    /// it; a folder the engine could not read says why.
    static func dxmt(_ view: Result<DxmtView, EngineError>?) -> ComponentState {
        guard let view else { return .absent }
        switch view {
        case .failure(let error): return .unsupported(reason: error.localizedDescription)
        case .success(let view):
            switch view.source {
            case .vendor: return .stock(version: nil)
            case .cuvee(let build): return .installed(version: build)
            case .earlierTool: return .present(version: nil)
            case .unrecognised(let why): return .unsupported(reason: why)
            case .missing: return .absent
            }
        }
    }

    /// The card a DXMT's NVAPI tells, when it tells one of Cuvee's.
    static func nvapiCard(_ view: DxmtView) -> Card? {
        switch view.nvapi {
        case .patched(let told): card(told)
        case .asShipped, .noCard: nil
        }
    }

    /// The note on a DXMT whose NVAPI Cuvee patched.
    static func nvapiPatchedNote(_ card: Card) -> String { "Its NVAPI tells the \(card.title)." }
    /// The note on a DXMT whose NVAPI Cuvee left as DXMT ships it, with the
    /// engine's reason, unless that reason only says the same.
    static func nvapiAsShippedNote(_ why: String) -> String {
        why == nvapiAsShippedWhy ? nvapiAsShippedPlainNote : "\(nvapiAsShippedPrefix)\(why)"
    }
    static let nvapiAsShippedPrefix = "Its NVAPI is as DXMT ships it: "
    static let nvapiAsShippedPlainNote = "Its NVAPI is as DXMT ships it."
    /// The engine's reason for an NVAPI every place of which holds DXMT's
    /// bytes, which the note already says.
    static let nvapiAsShippedWhy = CuveeBackend.nvapiAsShippedWhy()
    /// The note on a DXMT whose NVAPI names no card, as DXMT's builds before
    /// GetFullName do: there is nothing to tell.
    static let nvapiNoCardNote = "Its NVAPI names no card, so games take it from DXGI."
    /// Why a DXMT job naming bottles without the CrossOver they take DXMT
    /// from does not start: every CrossOver runs the same bottles, so none
    /// is picked for them.
    static let noDXMTSource = "No CrossOver was named for the bottles to take DXMT from."
    /// The same for a GPTK job.
    static let noGPTKSource = "No CrossOver was named for the bottles to take GPTK from."

    /// The bottles of a GPTK job with the CrossOver they take GPTK from;
    /// nil when there are bottles but no source, or no bottles.
    static func gptkBottles(_ bottles: [URL], from source: URL?) -> GptkBottles? {
        guard !bottles.isEmpty, let source else { return nil }
        return GptkBottles(source: path(of: source), bottles: bottles.map(path(of:)))
    }
    /// The note on a DXMT that has Direct3D 12.
    static let d3d12InstalledNote = "Direct3D 12 is installed."
    /// The note on a DXMT that has Direct3D 12 for Intel and Arm bottles.
    static let d3d12BothNote = "Direct3D 12 is installed for Intel and Arm bottles."
    /// The note on a DXMT that has Direct3D 12 for Arm bottles alone.
    static let d3d12ArmNote = "Direct3D 12 is installed for Arm bottles."
    /// What the NVAPI note ends with where Intel and Arm bottles' NVAPI
    /// tell the same.
    static let forBothSuffix = ", for Intel and Arm bottles."
    /// What starts a note on the NVAPI of Arm bottles where it tells
    /// otherwise than Intel bottles'.
    static let armPrefix = "For Arm bottles: "
    /// The note on a CrossOver whose Arm bottles keep its own DXMT, since
    /// the build Cuvee put in has no Arm files: a working setup, with the
    /// way to Cuvee's for them.
    static let armKeepsCrossOverNote =
        "Arm bottles keep CrossOver's own DXMT, since this build has no Arm files. "
        + "Installing a DXMT build with Arm files gives them Cuvee's."

    /// The note on what an NVAPI tells.
    static func nvapiNote(_ nvapi: NvapiIdentity) -> String {
        switch nvapi {
        case .patched(let told): nvapiPatchedNote(card(told))
        case .asShipped(let why): nvapiAsShippedNote(why)
        case .noCard: nvapiNoCardNote
        }
    }

    /// Whether Restore can put back the DXMT a runner shipped with, once
    /// Cuvee's replaces what is there: not where an earlier tool's build
    /// was replaced, which kept nothing.
    static func dxmtRestorable(_ view: DxmtView) -> Bool {
        switch view.source {
        case .earlierTool: false
        case .cuvee: view.originalKept
        default: true
        }
    }

    /// The way back to a runner's own DXMT when Cuvee kept none, as the
    /// engine's Restore says it.
    static func dxmtWayBack(_ kind: RunnerKind) -> String {
        switch kind {
        case .crossover: "Reinstalling CrossOver brings its own DXMT back."
        case .yaagl: "Yaagl's launcher downloads its own DXMT again when the version it stored differs."
        }
    }

    /// What the window says of a runner's DXMT beyond its state, from the
    /// engine's reading of the folder.
    static func dxmtNotes(_ view: DxmtView, kind: RunnerKind, armBottles: Bool = false) -> [String] {
        var notes: [String] = []
        let arm = armBottles ? view.arm64 : nil
        let nvapi = nvapiNote(view.nvapi)
        switch arm {
        case .some(let arm) where arm.crossoverSOwn:
            notes.append(nvapi)
            notes.append(armKeepsCrossOverNote)
        case .some(let arm) where arm.nvapi == view.nvapi:
            notes.append(nvapi.dropLast() + forBothSuffix)
        case .some(let arm):
            notes.append(nvapi)
            notes.append(armPrefix + nvapiNote(arm.nvapi))
        case nil:
            notes.append(nvapi)
        }
        switch (view.d3d12, arm.map { $0.d3d12 && !$0.crossoverSOwn }) {
        case (true, true?): notes.append(d3d12BothNote)
        case (true, _): notes.append(d3d12InstalledNote)
        case (false, true?): notes.append(d3d12ArmNote)
        default: break
        }
        switch view.source {
        case .earlierTool:
            notes.append("Built and signed by an earlier tool. Installing replaces it and keeps nothing to restore.")
        case .cuvee where !view.originalKept:
            notes.append(
                "The vendor's DXMT was not kept, because another tool had replaced it first, so Restore cannot "
                    + "put it back. \(dxmtWayBack(kind))")
        default:
            break
        }
        return notes
    }

    static func bottle(_ bottle: CuveeBackend.Bottle) -> Bottle {
        Bottle(
            name: bottle.name,
            path: url(of: bottle.path),
            runner: kind(bottle.family),
            arch: bottle.arch == .arm ? .arm : .intel,
            backend: backend(bottle.backend),
            identity: identity(bottle.identity),
            card: bottle.card.map(card),
            identityRestorable: bottle.identityRestorable,
            gptk: .unknown,
            mirrorParts: [WinePart(trustedRoot, part(bottle.trustsCuveeCa))]
                + bottle.mirroredDlls.map { dll in
                    WinePart(
                        dll.file.label, part(dll.file.after), copier: dll.copier.map(copier),
                        crossOverPutBack: dll.crossoverPutBack)
                },
            dxmt: .unknown,
            dxmtCard: bottle.dxmtCard.map(card),
            nvidiaExtension: bottle.nvidiaExtension,
            nvidiaExtensionAdded: bottle.nvidiaExtensionAdded,
            ownFrameGeneration: bottle.ownFrameGeneration,
            ownFramePacing: bottle.ownFramePacing,
            restorable: Set(bottle.restorable.map(copier)),
            unreadable: bottle.unreadable
        )
    }

    static func card(_ card: CuveeBackend.Card) -> Card {
        switch card {
        case .rtx4090: .rtx4090
        case .rtx5090: .rtx5090
        case .rtx4070: .rtx4070
        case .rtx4080: .rtx4080
        }
    }

    static func card(_ card: Card) -> CuveeBackend.Card {
        switch card {
        case .rtx4090: .rtx4090
        case .rtx5090: .rtx5090
        case .rtx4070: .rtx4070
        case .rtx4080: .rtx4080
        }
    }

    /// Each runner of a job as a path, with the card the job makes it report.
    static func runnerCards(_ runners: [URL], of job: Job) -> [RunnerCard] {
        runners.map { RunnerCard(runner: path(of: $0), card: card(job.card(for: $0))) }
    }

    static func copier(_ copier: CuveeBackend.Copier) -> DLLCopier {
        switch copier {
        case .gptk: .gptk
        case .dxmt: .dxmt
        }
    }

    static func kind(_ kind: CuveeBackend.RunnerKind) -> RunnerKind {
        switch kind {
        case .crossOver: .crossover
        case .yaagl: .yaagl
        }
    }

    /// The engine's name for CrossOver's launcher, which it gives with the
    /// edit it looked for in parentheses.
    private static let launcher = "bin/wine"
    /// A patch site no known build was found at, in plain words, as the
    /// CPU switch's reason has them; the engine's own words go to the Log.
    private static func unknownSite(_ site: String) -> String {
        "its \(site) entry is not one Cuvee knows"
    }

    /// The state of the WINELOADER or launcher switch. A file of a build
    /// Cuvee does not know reads as the one line an unsupported part has,
    /// its file named and the reason after it in plain words; a launcher
    /// holding lines another version of Cuvee wrote reads as that.
    static func olderSwitch(_ report: PatchReport) -> PatchState {
        guard case .unsupported = report.summary, let file = report.files.first(where: \.isUnread)
        else { return state(report.summary) }
        let name = file.label.hasPrefix(launcher) ? launcher : file.label
        switch file.after {
        case .anotherVersion(let reason):
            return .anotherVersion(reason: UnsupportedPart.heldByAnotherVersion(name, because: reason))
        case .unrecognised(let reason, let site):
            return .unsupported(reason: UnsupportedPart.leftAsShipped(name, because: site.map(unknownSite) ?? reason))
        default:
            return state(report.summary)
        }
    }

    /// The files the engine does not read, a build it does not know or
    /// lines another version of Cuvee wrote, with its reasons.
    private static func unknownFiles(_ files: [FileReport]) -> [WinePart] {
        files.filter(\.isUnread).map { WinePart($0.label, part($0.after)) }
    }

    /// The CPU switch's state, as the other switches' is, except that a
    /// file of a build Cuvee does not know reads as the one line an
    /// unsupported part has, its file named and the engine's reason after
    /// it.
    static func cpuFeatures(_ report: PatchReport) -> PatchState {
        guard case .unsupported = report.summary else { return state(report.summary) }
        for file in report.files {
            if case .unrecognised(let reason, _) = file.after {
                let name = URL(filePath: file.path).lastPathComponent
                return .unsupported(reason: UnsupportedPart.leftAsShipped(name, because: reason))
            }
        }
        return state(report.summary)
    }

    /// The video switch's state, as the other switches' is, except that an
    /// x86_64 decoder, the report's first file, of a build Cuvee does not
    /// know reads as the one plain line an unsupported part has. The
    /// engine's reason names code shapes, so it goes to the Log.
    static func videoDecoder(_ report: PatchReport) -> PatchState {
        guard let x86 = report.files.first, case .unrecognised = x86.after else { return state(report.summary) }
        return .unsupported(reason: "\(x86.label): \(UnsupportedPart.leftAsShipped)")
    }

    /// The larger shader cache. Where a file of CrossOver's keeps every
    /// bottle from it, its state reads as the one line that says why; where
    /// only this Mac's Metal does, CrossOver's files are still its own.
    static func shaderCache(_ found: CuveeBackend.ShaderCache) -> ShaderCache {
        var cache = ShaderCache(
            state: state(found.report.summary), size: found.sizeMib.map { ShaderCacheSize(mebibytes: Int($0)) },
            intel: cover(found.intel), arm: cover(found.arm), freeBytes: found.freeBytes)
        if case .unsupported = cache.state, let why = cache.unavailable {
            cache.state = cache.onlyMetalIsInTheWay ? .original : .unsupported(reason: why)
        }
        return cache
    }

    private static func cover(_ cover: ShaderCacheCover) -> ShaderCache.Cover {
        switch cover {
        case .covered: .covered
        case .absent: .absent
        case .leftOut(let why):
            switch why {
            case .noRoom: .leftOut(.noRoom)
            case .unknownFile(let file, let reason): .leftOut(.unknownFile(file: file, reason: reason))
            case .limitNotFound(let reason): .leftOut(.limitNotFound(reason: reason))
            case .notChecked(let reason): .leftOut(.notChecked(reason: reason))
            }
        }
    }

    /// What each switch reaches, by the section that shows it.
    static func switchReach(_ found: CuveeBackend.Reaches) -> [PatchSection: SwitchReach] {
        [
            .wineloader: switchReach(found.wineloader), .launcherEnv: switchReach(found.launcherEnv),
            .cpuFeatures: switchReach(found.cpuFeatures), .videoDecoder: switchReach(found.videoDecoder),
            .shaderCache: switchReach(found.shaderCache), .rayTracing: switchReach(found.rayTracing),
            .frameGeneration: switchReach(found.frameGeneration),
        ]
    }

    static func switchReach(_ found: CuveeBackend.Reach) -> SwitchReach {
        let layer: GraphicsBackend? =
            switch found.layer {
            case .d3dMetal?: .d3dmetal
            case .dxmt?: .dxmt
            case nil: nil
            }
        return SwitchReach(intel: found.intel, arm: found.arm, layer: layer)
    }

    static func frameGeneration(_ found: CuveeBackend.FrameGeneration) -> FrameGeneration {
        var found = FrameGeneration(
            state: state(found.report.summary), unpaced: state(found.unpaced.summary), intel: cover(found.intel),
            arm: cover(found.arm), dlssOff: found.dlssOff)
        found.state = frontState(of: found)
        return found
    }

    static func rayTracing(_ found: CuveeBackend.RayTracing) -> RayTracing {
        var fix = RayTracing(state: state(found.report.summary), intel: cover(found.intel), arm: cover(found.arm))
        fix.state = frontState(of: fix)
        return fix
    }

    /// The state of a switch in front of D3DMetal. Where no bottle can get
    /// it, it reads as the one line that says why; where all it needs is
    /// another D3DMetal, CrossOver's files are still its own.
    private static func frontState(of found: some FrontSwitch) -> PatchState {
        guard case .unsupported = found.state, let why = found.unavailable else { return found.state }
        return found.onlyNeedsD3DMetal ? .original : .unsupported(reason: why)
    }

    private static func cover(_ cover: CuveeBackend.FrontCover) -> BottleCover<CuveeKit.FrontLeftOut> {
        switch cover {
        case .covered: .covered
        case .absent: .absent
        case .leftOut(let why):
            switch why {
            case .noRoom: .leftOut(.noRoom)
            case .unknownFile(let file, let reason): .leftOut(.unknownFile(file: file, reason: reason))
            case .noD3dMetal: .leftOut(.noD3DMetal)
            case .tooOld: .leftOut(.tooOld)
            case .unknownD3dMetal(let file, let reason): .leftOut(.unknownD3DMetal(file: file, reason: reason))
            }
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
        case .unrecognised(let reason, _): .unrecognised(reason: reason)
        case .anotherVersion(let reason): .anotherVersion(reason: reason)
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
            case .needsAppManagement: .needsAppManagement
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
        case .cancelled: .cancelled
        case .failed(let reason): .failed(reason)
        }
    }
}

extension FileReport {
    /// Whether the engine left the file unread after the run: a build it
    /// does not know, or lines another version of Cuvee wrote.
    var isUnread: Bool {
        switch after {
        case .unrecognised, .anotherVersion: true
        default: false
        }
    }
}
