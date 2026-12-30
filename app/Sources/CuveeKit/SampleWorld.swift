import CuveeBackend
import Foundation

/// Sample mode: Cuvee's own engine on a made-up disk that
/// `just sample-disk <scenario>` built, with only what lies outside the Mac
/// made up here. Every runner, bottle, state, sentence and "What games are
/// told" comes from the engine reading the disk, as on a user's Mac, and the
/// Wine and DXMT jobs run for real on the disk's copies.
///
/// What is made up: Apple's GPTK listing, its session and its downloads,
/// with, when asked, a licence in each image written for the sample,
/// with a GPTK install into a CrossOver that writes nothing (the release
/// app never trusts a D3DMetal Apple did not sign, so none can be installed
/// on the disk); the pace of a download; macOS refusing App Management; and
/// a check of the disk that fails. Each says what the engine would, in the
/// engine's own words, after the engine's own check of the disk; bottles
/// alone take GPTK from the engine unless a made-up install is their source.
public actor SampleWorld: PatchEngine {
    /// How Apple answers the GPTK listing, each with the engine's sentence.
    public enum AppleAnswer: String, Sendable, CaseIterable {
        /// The sample versions, newest first.
        case versions
        /// Apple asks to sign in again, every time.
        case signInNeeded
        /// The toolkit is listed with no file this Apple ID may download.
        case notEntitled
        /// No toolkit listed at all.
        case noneListed
        /// A listing the engine cannot read.
        case unexpected
    }

    private let engine: any SampleDisk
    private let appleAnswer: AppleAnswer
    /// When false, the GPTK listing and a GPTK install answer as Apple does
    /// for a session it no longer accepts.
    private var acceptsSession = true
    /// True until Apple has ended the session once, at the first GPTK
    /// download: Apple's own way of ending a session in the middle of a run.
    private var endsSessionAtDownload: Bool
    /// The pause between two reports of a download.
    private let downloadPause: Duration
    /// Pause between simulated GPTK steps; zero in tests.
    private let stepDelay: Duration
    /// How many checks of the disk succeed before every later one fails;
    /// nil when none fails.
    private var checksBeforeFailing: Int?
    /// True while the sample's macOS refuses every change inside a
    /// CrossOver's bundle, as it does for an app without App Management.
    private var deniesAppManagement: Bool
    /// True once a job was refused for it. Like macOS, the sample then
    /// answers checks of the disk with the refusal too, until it is granted.
    private var refusedAppManagement = false
    /// The GPTK version each runner and bottle holds after a made-up
    /// install, which writes nothing to the disk.
    private var gptkInstalled: [URL: String] = [:]
    /// The GPTK images the made-up downloads keep, the most recent last.
    private var keptGPTK: [String] = []
    /// True when the sample's GPTK images carry a made-up licence.
    private let servesLicence: Bool
    /// The builds whose made-up licence the user agreed to.
    private var agreedBuilds: Set<String> = []
    /// The sample's clock, which its Apple dates renewed cookies from.
    private let now: @Sendable () -> Date

    /// Starts on the disk of `scenario`, through `CuveeEngine.sample`.
    /// Throws the engine's reason when that disk was not built.
    public init(
        scenario: String,
        appleAnswer: AppleAnswer = .versions,
        endsSessionAtDownload: Bool = false,
        downloadPause: Duration = SampleWorld.downloadPause,
        stepDelay: Duration = SampleWorld.stepDelay,
        checksBeforeFailing: Int? = nil,
        deniesAppManagement: Bool = false,
        servesLicence: Bool = false
    ) throws {
        self.init(
            disk: try BackendEngine(sample: scenario), appleAnswer: appleAnswer,
            endsSessionAtDownload: endsSessionAtDownload, downloadPause: downloadPause, stepDelay: stepDelay,
            checksBeforeFailing: checksBeforeFailing, deniesAppManagement: deniesAppManagement,
            servesLicence: servesLicence)
    }

    /// Starts on `disk`: the engine on a sample disk, or a stand-in in
    /// tests, which run in one process and so cannot open a disk (the
    /// engine keeps a process on the first disk it opens).
    init(
        disk: any SampleDisk,
        appleAnswer: AppleAnswer = .versions,
        endsSessionAtDownload: Bool = false,
        downloadPause: Duration = .zero,
        stepDelay: Duration = .zero,
        checksBeforeFailing: Int? = nil,
        deniesAppManagement: Bool = false,
        servesLicence: Bool = false,
        now: @escaping @Sendable () -> Date = { .now }
    ) {
        engine = disk
        self.servesLicence = servesLicence
        self.now = now
        self.appleAnswer = appleAnswer
        self.endsSessionAtDownload = endsSessionAtDownload
        self.downloadPause = downloadPause
        self.stepDelay = stepDelay
        self.checksBeforeFailing = checksBeforeFailing
        self.deniesAppManagement = deniesAppManagement
    }

    /// The user turned on App Management for Cuvee: the sample's macOS lets
    /// it change bundles from now on.
    public func grantAppManagement() {
        deniesAppManagement = false
        refusedAppManagement = false
    }

    /// Makes Apple accept the session again, or refuse it from now on.
    public func setAcceptsSession(_ accepts: Bool) {
        acceptsSession = accepts
    }

    /// Opens or quits the disk's CrossOver Preview, as the user would, and
    /// returns where it is; nil when the disk has none to open.
    public func setLiveRunnerRunning(_ running: Bool) async -> URL? {
        guard let applications = await engine.places()?.applications.first else { return nil }
        let app = applications.appending(path: Self.liveRunnerBundle, directoryHint: .isDirectory)
        guard (try? await engine.setSampleRunning(running, app)) != nil else { return nil }
        return app
    }

    /// A Yaagl edition outside the folders Cuvee looks in, for adding by
    /// hand: the listing never returns it.
    public func handPickedEdition() async -> URL? {
        guard let support = await engine.places()?.applicationSupport else { return nil }
        let home = support.deletingLastPathComponent().deletingLastPathComponent()
        return home.appending(path: Self.handPickedPath, directoryHint: .isDirectory)
    }

    // MARK: - The disk, read by the engine

    public nonisolated var unavailableSections: [PatchSection: String] { [:] }

    public func listRunners() async throws -> [Runner] {
        if let left = checksBeforeFailing {
            guard left > 0 else { throw EngineError.failed(await checkFailure()) }
            checksBeforeFailing = left - 1
        }
        return try await engine.listRunners().map(madeUp)
    }

    public func inspectRunner(at url: URL) async throws -> Runner {
        madeUp(try await engine.inspectRunner(at: url))
    }

    public func listBottles() async throws -> [Bottle] {
        try await engine.listBottles().map(madeUp)
    }

    public func inspectBottle(at url: URL) async throws -> Bottle {
        madeUp(try await engine.inspectBottle(at: url))
    }

    public func gamesSee(runner: URL, card: Card) async throws -> GamesSee {
        try await engine.gamesSee(runner: runner, card: card)
    }

    public func gamesSee(bottle: URL, runner: URL, card: Card) async throws -> GamesSee {
        try await engine.gamesSee(bottle: bottle, runner: runner, card: card)
    }

    public func leftoverWineProcesses() async -> [WineProcess] {
        await engine.leftoverWineProcesses()
    }

    public func running(_ runners: [URL]) async -> [RunningRead] {
        await engine.running(runners)
    }

    public func places() async -> Places? {
        await engine.places()
    }

    public func libraryHold() async -> LibraryHold? {
        await engine.libraryHold()
    }

    public func checkPick(_ url: URL) async throws {
        try await engine.checkPick(url)
    }

    public func rereadBottleFolder() async -> Bool {
        await engine.rereadBottleFolder()
    }

    public func forceQuitLeftovers(_ pids: [UInt32]) async -> [ForceQuitResult] {
        await engine.forceQuitLeftovers(pids)
    }

    public func forceQuitHandlers(runner: URL, _ handlers: [LeftHandler]) async -> [ForceQuitResult] {
        await engine.forceQuitHandlers(runner: runner, handlers)
    }

    public func listDXMTBuilds() async throws -> DXMTListing {
        try await engine.listDXMTBuilds()
    }

    public func keptDownloadsSize() async throws -> UInt64 {
        try await engine.keptDownloadsSize() + UInt64(keptGPTK.count) * UInt64(Self.diskImageSize)
    }

    public func clearKeptDownloads() async throws -> UInt64 {
        let gptk = UInt64(keptGPTK.count) * UInt64(Self.diskImageSize)
        keptGPTK = []
        return try await engine.clearKeptDownloads() + gptk
    }

    public func isKept(_ version: GPTKVersion) async -> Bool {
        keptGPTK.contains(version.id)
    }

    public func isKept(_ build: DXMTBuild) async -> Bool {
        await engine.isKept(build)
    }

    public func gptkLicence(_ version: GPTKVersion) async throws -> GPTKLicence {
        guard keptGPTK.contains(version.id) else { return .notKept }
        guard servesLicence else { return .unlicensed }
        let build = Self.build(of: version)
        return agreedBuilds.contains(build) ? .agreed : .asks(build: build, rtf: Self.madeUpLicence(version))
    }

    public func agreeGPTKLicence(_ version: GPTKVersion, build: String) async throws {
        agreedBuilds.insert(build)
    }

    public nonisolated func fetchGPTK(_ version: GPTKVersion, session: AppleSession, cancellation: Cancellation)
        -> AsyncThrowingStream<JobEvent, any Error>
    {
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    try await self.fetch(version, session: session, cancellation: cancellation) {
                        continuation.yield($0)
                    }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    /// A made-up download of `version`'s image, kept as the engine keeps it,
    /// attached nowhere; a kept one downloads nothing.
    private func fetch(
        _ version: GPTKVersion, session: AppleSession, cancellation: Cancellation,
        emit: @Sendable (JobEvent) -> Void
    ) async throws {
        guard !keptGPTK.contains(version.id) else { return }
        emit(.cookies(returnedAfterDownload(session)))
        guard acceptsSession else { throw Self.signInNeeded }
        if endsSessionAtDownload {
            endsSessionAtDownload = false
            throw Self.signInNeeded
        }
        guard try await download(cancellation: cancellation, emit: emit) else {
            throw EngineError.cancelled(Self.words.cancelled)
        }
        keep(version)
    }

    /// Keeps `version`'s image as the most recent, as the engine keeps
    /// the last ``keptPerKind``.
    private func keep(_ version: GPTKVersion) {
        keptGPTK = Array((keptGPTK.filter { $0 != version.id } + [version.id]).suffix(Self.keptPerKind))
    }

    /// A runner as the engine read it, with a made-up GPTK install and
    /// macOS's App Management refusal laid over it.
    private func madeUp(_ runner: Runner) -> Runner {
        var runner = runner
        if let version = gptkInstalled[runner.path] {
            if case .stock = runner.gptk { runner.gptkOriginalKept = true }
            runner.gptk = .installed(version: version)
        }
        if refusedAppManagement, runner.kind == .crossover {
            runner.blockers.append(Blocker(.needsAppManagement, Self.needsAppManagement(runner.path)))
        }
        return runner
    }

    private func madeUp(_ bottle: Bottle) -> Bottle {
        guard let version = gptkInstalled[bottle.path] else { return bottle }
        var bottle = bottle
        bottle.gptk = .installed(version: version)
        bottle.restorable.insert(.gptk)
        return bottle
    }

    /// What a check of the disk says when it fails: its Applications
    /// folder could not be read.
    private func checkFailure() async -> String {
        let folder = await engine.places()?.applications.first.map(BackendEngine.path(of:)) ?? "Applications"
        return ioFailureSentence(path: folder, osError: EPERM)
    }

    // MARK: - Apple, made up

    public func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(Result { try answerListing(session) }, cookies: returned(session))
    }

    private func answerListing(_ session: AppleSession) throws -> [GPTKVersion] {
        guard acceptsSession, !session.cookies.isEmpty else { throw Self.signInNeeded }
        switch appleAnswer {
        case .versions: return Self.gptkVersions
        case .signInNeeded: throw Self.signInNeeded
        case .notEntitled: throw EngineError.gptkNotEntitled(Self.notEntitled)
        case .noneListed: throw EngineError.noGPTKListed(Self.noneListed)
        case .unexpected: throw EngineError.failed(Self.unexpectedListing)
        }
    }

    // MARK: - Jobs

    public nonisolated func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        run(job, cancellation: Cancellation())
    }

    public nonisolated func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    try await self.perform(job, cancellation: cancellation) { continuation.yield($0) }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    private func perform(_ job: Job, cancellation: Cancellation, emit: @Sendable (JobEvent) -> Void) async throws {
        if deniesAppManagement,
            let crossover = try await engine.listRunners().first(where: {
                $0.kind == .crossover && job.targets.contains($0.path)
            })
        {
            refusedAppManagement = true
            throw EngineError.needsAppManagement(Self.needsAppManagement(crossover.path))
        }
        switch job {
        case .installGPTK(_, _, let runners, let bottles, let source, _) where runners.isEmpty:
            try await installGPTK(bottlesAlone: job, bottles, from: source, cancellation: cancellation, emit: emit)
        case .installGPTK(let version?, let session, let runners, let bottles, let source, _):
            try await installGPTK(
                version, session: session, runners: runners, bottles: bottles, from: source,
                cancellation: cancellation, emit: emit)
        case .restoreGPTK(let runners, let bottles):
            try await restoreGPTK(runners: runners, bottles: bottles, cancellation: cancellation, emit: emit)
        default:
            try await forward(job, cancellation: cancellation, emit: emit)
        }
    }

    /// Runs `job` on the disk with the engine.
    private func forward(_ job: Job, cancellation: Cancellation, emit: @Sendable (JobEvent) -> Void) async throws {
        for try await event in engine.run(job, cancellation: cancellation) { emit(event) }
    }

    /// A GPTK install into CrossOvers as the engine would run it, after the
    /// engine's own check of the disk, writing nothing: each CrossOver then
    /// reads as holding `version`, and each bottle the engine would not
    /// leave alone as holding what `source` holds then.
    private func installGPTK(
        _ version: GPTKVersion, session: AppleSession?, runners: [URL], bottles: [URL], from source: URL?,
        cancellation: Cancellation, emit: @Sendable (JobEvent) -> Void
    ) async throws {
        if !bottles.isEmpty, source == nil { throw EngineError.failed(BackendEngine.noGPTKSource) }
        guard let session else { throw EngineError.appleSessionExpired(AppModel.signInForGPTK) }
        let leftAlone = try await engine.checkGPTK(runners: runners, bottles: bottles, source: source)
        if cancellation.isCancelled { throw EngineError.cancelled(Self.words.cancelled) }
        try await step(Self.words.keychainStep, emit: emit)
        emit(.cookies(returnedAfterDownload(session)))
        guard acceptsSession else { throw Self.signInNeeded }
        if endsSessionAtDownload {
            endsSessionAtDownload = false
            throw Self.signInNeeded
        }
        let kept = keptGPTK.contains(version.id)
        if !kept, try await !download(cancellation: cancellation, emit: emit) {
            throw EngineError.cancelled(Self.words.cancelled)
        }
        // As the engine does, an image whose licence the user has not
        // agreed to is kept and never opened.
        if servesLicence, !agreedBuilds.contains(Self.build(of: version)) {
            keep(version)
            throw EngineError.gptkLicenceNotAgreed(gptkLicenceNotAgreedSentence(version: version.version))
        }
        try await step(Self.words.checking, emit: emit)
        if kept { emit(.log(gptkReusingKept(version: version.version))) }
        // Kept, as the engine keeps it, once whole and checked before any
        // cancel; reused, it counts as the most recent.
        if kept || !cancellation.isCancelled { keep(version) }
        let names = try await runnerNames()
        for runner in runners {
            let name = names[runner] ?? runner.deletingPathExtension().lastPathComponent
            if cancellation.isCancelled {
                emit(.log(gptkCrossoverLine(crossover: name, line: Self.words.cancelledBeforeInstall)))
                emit(.finished(target: runner, .cancelled))
                continue
            }
            try await step(gptkInstallingInto(crossover: name), emit: emit)
            gptkInstalled[runner] = version.version
            emit(.log(gptkCrossoverLine(crossover: name, line: Self.words.done)))
            emit(.finished(target: runner, .done))
        }
        guard let source else { return }
        let served = try await servedGPTK(from: source)
        try await putGPTK(served, into: bottles, leftAlone: leftAlone, cancellation: cancellation, emit: emit)
    }

    /// GPTK for bottles named alone: the engine's own job, unless the
    /// CrossOver they copy from, `source`, holds a made-up install, which
    /// the disk has no trace of.
    private func installGPTK(
        bottlesAlone job: Job, _ bottles: [URL], from source: URL?, cancellation: Cancellation,
        emit: @Sendable (JobEvent) -> Void
    ) async throws {
        guard let source else { throw EngineError.failed(BackendEngine.noGPTKSource) }
        guard gptkInstalled[source] != nil else {
            return try await forward(job, cancellation: cancellation, emit: emit)
        }
        let served = try await servedGPTK(from: source)
        let leftAlone = try await engine.checkGPTK(runners: [], bottles: bottles, source: source)
        if cancellation.isCancelled { throw EngineError.cancelled(Self.words.cancelled) }
        try await putGPTK(served, into: bottles, leftAlone: leftAlone, cancellation: cancellation, emit: emit)
    }

    /// What the CrossOver at `source` gives bottles as the engine reads it
    /// once a job's CrossOvers are done: the version of its Cuvee's GPTK,
    /// made up or on disk, else the engine's sentence for a source without.
    private func servedGPTK(from source: URL) async throws -> ServedGPTK {
        if let version = gptkInstalled[source] { return .version(version) }
        let runner = try await listRunnersQuietly().first { $0.path == source }
        if let runner, runner.kind == .crossover, case .installed(let version) = runner.gptk {
            return .version(version)
        }
        let name = runner?.name ?? source.deletingPathExtension().lastPathComponent
        return .missing(gptkInstallIntoFirst(crossover: name))
    }

    /// What a CrossOver gives the bottles that copy GPTK from it.
    private enum ServedGPTK {
        /// The version of Cuvee's GPTK it holds.
        case version(String)
        /// It holds none: the engine's reason for leaving them alone.
        case missing(String)
    }

    /// Puts the made-up GPTK `served` names into each of `bottles` as the
    /// engine would, leaving alone each the engine's check gave a reason
    /// for in `leftAlone`, then each when the source holds none.
    private func putGPTK(
        _ served: ServedGPTK, into bottles: [URL], leftAlone: [String?],
        cancellation: Cancellation, emit: @Sendable (JobEvent) -> Void
    ) async throws {
        let names = try await bottleNames()
        for (bottle, reason) in zip(bottles, leftAlone) {
            let name = names[bottle] ?? bottle.lastPathComponent
            if cancellation.isCancelled {
                emit(.log(gptkBottleLine(bottle: name, line: Self.words.cancelledBeforeBottle)))
                emit(.finished(target: bottle, .cancelled))
                continue
            }
            switch (reason, served) {
            case (let refusal?, _), (nil, .missing(let refusal)):
                emit(.log(gptkBottleLine(bottle: name, line: refusal)))
                emit(.finished(target: bottle, .refused(refusal)))
            case (nil, .version(let version)):
                try await step(gptkPuttingInto(bottle: name), emit: emit)
                gptkInstalled[bottle] = version
                emit(.log(gptkBottleLine(bottle: name, line: Self.words.done)))
                emit(.finished(target: bottle, .done))
            }
        }
    }

    /// Takes each made-up GPTK out as the engine's restore would, and
    /// leaves the rest to the engine.
    private func restoreGPTK(
        runners: [URL], bottles: [URL], cancellation: Cancellation, emit: @Sendable (JobEvent) -> Void
    ) async throws {
        let madeUp = Set((runners + bottles).filter { gptkInstalled[$0] != nil })
        let runnerNames = try await runnerNames()
        for runner in runners where madeUp.contains(runner) {
            let name = runnerNames[runner] ?? runner.deletingPathExtension().lastPathComponent
            try await step(gptkPuttingBackIn(crossover: name), emit: emit)
            gptkInstalled[runner] = nil
            emit(.log(gptkCrossoverLine(crossover: name, line: Self.words.done)))
            emit(.finished(target: runner, .done))
        }
        let bottleNames = try await bottleNames()
        for bottle in bottles where madeUp.contains(bottle) {
            let name = bottleNames[bottle] ?? bottle.lastPathComponent
            try await step(gptkPuttingBackInto(bottle: name), emit: emit)
            gptkInstalled[bottle] = nil
            emit(.log(gptkBottleLine(bottle: name, line: Self.words.done)))
            emit(.finished(target: bottle, .done))
        }
        let left = Job.restoreGPTK(
            runners: runners.filter { !madeUp.contains($0) }, bottles: bottles.filter { !madeUp.contains($0) })
        if !left.targets.isEmpty { try await forward(left, cancellation: cancellation, emit: emit) }
    }

    /// Starts a made-up step, then pauses long enough to see it.
    private func step(_ text: String, emit: @Sendable (JobEvent) -> Void) async throws {
        emit(.step(text))
        if stepDelay > .zero { try await Task.sleep(for: stepDelay) }
    }

    /// Each runner's name, by its folder or bundle.
    private func runnerNames() async throws -> [URL: String] {
        Dictionary(try await listRunnersQuietly().map { ($0.path, $0.name) }, uniquingKeysWith: { first, _ in first })
    }

    /// Each bottle's name, by its folder.
    private func bottleNames() async throws -> [URL: String] {
        Dictionary(try await engine.listBottles().map { ($0.path, $0.name) }, uniquingKeysWith: { first, _ in first })
    }

    /// The runners, without counting as a check of the disk.
    private func listRunnersQuietly() async throws -> [Runner] {
        try await engine.listRunners().map(madeUp)
    }

    /// Reports a made-up download of a disk image in parts, as the engine
    /// does. False when it was cancelled before the end.
    private func download(cancellation: Cancellation, emit: @Sendable (JobEvent) -> Void) async throws -> Bool {
        emit(.step(Self.words.downloading))
        for part in 0...Self.downloadParts {
            if cancellation.isCancelled { return false }
            emit(
                .progress(
                    DownloadProgress(
                        received: Self.diskImageSize * Int64(part) / Int64(Self.downloadParts),
                        total: Self.diskImageSize)))
            if downloadPause > .zero { try await Task.sleep(for: downloadPause) }
        }
        return true
    }
}

// MARK: - What the made-up outside world says

extension SampleWorld {
    /// The pause between two reports of a download at its usual pace.
    public static let downloadPause: Duration = .milliseconds(100)
    /// The pause between two reports of a slow download: slow enough to
    /// press Cancel while it runs, about seven seconds in all.
    public static let slowDownloadPause: Duration = .milliseconds(800)
    /// The pause between two made-up GPTK steps, long enough to see each.
    public static let stepDelay: Duration = .milliseconds(400)
    /// The made-up disk image's size. Apple's is "multi-GB" by the scripts'
    /// account; any size shows the bar.
    public static let diskImageSize: Int64 = 2_400_000_000
    /// How many progress reports a made-up download makes.
    static let downloadParts = 8
    /// GPTK images kept for reuse, as the engine keeps them.
    static let keptPerKind = 2
    /// The runner `--sample-live` opens and quits, in the disk's
    /// Applications folder.
    static let liveRunnerBundle = "CrossOver Preview.app"
    /// Where the hand-picked Yaagl edition is, below the disk's home.
    static let handPickedPath = "Games/Yaagl Elsewhere"

    /// A made-up session the sample starts with when asked to, so GPTK rows
    /// can be ticked without Apple's page. Only the sample sees it.
    public static let madeUpSession = AppleSession(
        cookies: [SessionCookie(name: AppleSession.accountCookieName, value: "sample-account", domain: ".apple.com")],
        signedInAt: .distantPast)

    /// What loading Apple's sign-in page fails with in the sample's
    /// stand-in for an Apple that cannot be reached: the error, and the
    /// sentence, of a load made without a network.
    public static let signInUnreachable = URLError(
        .notConnectedToInternet, userInfo: [NSLocalizedDescriptionKey: offlineCheck])
    static let offlineCheck = "The Internet connection appears to be offline."

    /// The engine's sentence for the bundle at `app`, which macOS would not
    /// let Cuvee change.
    static func needsAppManagement(_ app: URL) -> String {
        needsAppManagementSentence(app: BackendEngine.path(of: app))
    }

    /// What the sample's Apple sets again on every call: the account
    /// cookie, with a new value and a date counted from the sample's clock.
    /// Every other cookie comes back as handed in.
    static let renewedAccountValue = "sample-renewed-account"
    /// How long a renewed account cookie lasts: longer than any sample
    /// run, so the sample's session never ends by date while it is open,
    /// whatever day it runs on.
    static let renewedLifetime: TimeInterval = 30 * 24 * 60 * 60

    /// The session's cookies as the engine holds them after a listing.
    private func returned(_ session: AppleSession) -> [ReturnedCookie] {
        let renewedUntil = now().addingTimeInterval(Self.renewedLifetime)
        return session.cookies.map { cookie in
            cookie.name == AppleSession.accountCookieName
                ? ReturnedCookie(
                    name: cookie.name, value: Self.renewedAccountValue, domain: cookie.domain, path: cookie.path,
                    expires: renewedUntil)
                : ReturnedCookie(
                    name: cookie.name, value: cookie.value, domain: cookie.domain, path: cookie.path,
                    expires: cookie.expires, httpOnly: cookie.httpOnly)
        }
    }

    /// The download hop's own cookie, which Apple sets for 30 hours and
    /// which a download sends back to Apple's file host.
    static let downloadAuth = "ADCDownloadAuth"
    static let downloadAuthLifetime: TimeInterval = 30 * 60 * 60

    /// The jar after a download: the listing's, plus the download's own
    /// session-less cookie with its date.
    private func returnedAfterDownload(_ session: AppleSession) -> [ReturnedCookie] {
        returned(session) + [
            ReturnedCookie(
                name: Self.downloadAuth, value: "sample-download-auth", domain: "apple.com",
                expires: now().addingTimeInterval(Self.downloadAuthLifetime), httpOnly: false)
        ]
    }

    /// The engine's sentences for Apple's answers, as `AppleError` words them:
    /// a sign-in page where the listing's JSON should be, as once Apple's
    /// session has ended, and a listing of a file that is no disk image.
    static let signInNeededSentence = appleListingNotJsonSentence(
        status: 200, contentType: "text/html;charset=UTF-8")
    static let signInNeeded = EngineError.appleSessionExpired(signInNeededSentence)
    static let notEntitled = appleSentences().notEntitled
    static let noneListed = appleSentences().noneListed
    static let unexpectedListing = appleListingWithFileSentence(
        name: "Evaluation environment for Windows games 4.1", path: "/Developer_Tools/gptk.zip")
    /// What a GPTK job says, in the engine's words.
    static let words = gptkWords()

    /// The made-up build of `version`, which agreeing to its licence names:
    /// one build per version, as the sample's Apple serves each once.
    static func build(of version: GPTKVersion) -> String {
        "sample build of GPTK \(version.version)"
    }

    /// The licence in the sample's image of `version`: written for Cuvee's
    /// sample mode, long enough to scroll, with headings and emphasis so
    /// its formatting shows. Nothing in it is Apple's.
    static func madeUpLicence(_ version: GPTKVersion) -> Data {
        let sections = [
            ("Made up for the sample", "This text is invented for Cuvee's sample mode. It is not Apple's licence."),
            ("What it stands for", "Apple's own image of GPTK \(version.version) carries a licence in this place."),
            ("What Cuvee does", "Cuvee shows the licence before it installs a build and installs only once you agree."),
            (
                "Your answer",
                "Agreeing is kept for this build. Another build, or this version served again, asks again."
            ),
            ("Cancel", "Cancel installs nothing. The image stays kept, so Apply shows the licence without a download."),
            ("Formatting", "Words in \\b bold\\b0  and in \\i italics\\i0  show the formatting is kept."),
            ("Scrolling", "The text is long enough to scroll, as Apple's is, so the sheet shows how it reads."),
            ("The end", "Nothing more follows."),
        ]
        let body = sections.enumerated().map { index, section in
            "{\\b \\fs28 \(index + 1). \(section.0)}\\par\n\(section.1)\\par\\par\n"
        }.joined()
        let rtf =
            "{\\rtf1\\ansi{\\fonttbl\\f0\\fswiss Helvetica;}\\f0\\fs24\n"
            + "{\\b \\fs32 Sample licence for GPTK \(version.version)}\\par\\par\n" + body + "}"
        return Data(rtf.utf8)
    }

    /// The GPTK versions the sample's Apple lists, newest first.
    static let gptkVersions: [GPTKVersion] = [
        GPTKVersion(
            id:
                "/Developer_Tools/Evaluation_environment_for_Windows_games_4.0_beta_3/Evaluation_environment_for_Windows_games_4.0_beta_3.dmg",
            version: "4.0 beta 3", name: "Evaluation environment for Windows games 4.0 beta 3",
            published: date("2026-11-12")),
        GPTKVersion(
            id:
                "/Developer_Tools/Evaluation_environment_for_Windows_games_4.0_beta_2/Evaluation_environment_for_Windows_games_4.0_beta_2.dmg",
            version: "4.0 beta 2", name: "Evaluation environment for Windows games 4.0 beta 2",
            published: date("2026-10-01")),
        GPTKVersion(
            id:
                "/Developer_Tools/Evaluation_environment_for_Windows_games_3.0/Evaluation_environment_for_Windows_games_3.0.dmg",
            version: "3.0", name: "Evaluation environment for Windows games 3.0",
            published: date("2026-06-09")),
    ]

    private static func date(_ day: String) -> Date {
        (try? Date(day, strategy: .iso8601.year().month().day())) ?? .distantPast
    }
}

/// The engine under a ``SampleWorld``: Cuvee's engine on a sample disk,
/// which also opens and quits the disk's runners.
protocol SampleDisk: PatchEngine {
    func setSampleRunning(_ running: Bool, _ url: URL) async throws
    /// What would stop the engine installing GPTK into `runners` and
    /// `bottles` from the CrossOver at `source`, read without writing:
    /// throws the engine's blocker, else the reason the engine would leave
    /// each bottle alone, or nil.
    func checkGPTK(runners: [URL], bottles: [URL], source: URL?) async throws -> [String?]
}

extension BackendEngine: SampleDisk {}

extension LaunchArguments {
    /// The window's model for `--sample=<scenario>`: the engine on the
    /// scenario's disk, with Apple's session, the terms, the cards and the
    /// runs kept in memory only, so sample mode makes and reads no Keychain
    /// item. Throws the engine's reason when the disk was not built.
    @MainActor
    public func makeSampleModel(scenario: String) throws -> AppModel {
        makeSampleModel(
            world: try SampleWorld(
                scenario: scenario, appleAnswer: appleAnswer, endsSessionAtDownload: endsSessionAtDownload,
                downloadPause: sampleDownloadPause, checksBeforeFailing: sampleChecksBeforeFailing,
                deniesAppManagement: deniesAppManagement, servesLicence: servesLicence))
    }

    /// How long the sample's download pauses between parts, as asked.
    var sampleDownloadPause: Duration {
        slowDownload ? SampleWorld.slowDownloadPause : SampleWorld.downloadPause
    }

    /// How many checks of the disk succeed before one fails, when asked to
    /// fail one: the first, which opens the window, and then the next.
    var sampleChecksBeforeFailing: Int? { failsRechecks ? 1 : nil }

    /// The runs the sample reads back as kept from earlier launches: none,
    /// or set aside as unreadable when asked.
    var sampleSavedRuns: SavedRunsRead {
        savedRunsUnreadable ? .setAside(FileRunStore.setAside(because: FileRunStore.unreadable)) : .runs([])
    }

    @MainActor
    func makeSampleModel(world: SampleWorld) -> AppModel {
        AppModel(
            engine: world,
            sessionStore: MemorySessionStore(startsSignedIn ? SampleWorld.madeUpSession : nil),
            termsStore: MemoryTermsStore(agreed: startsBeforeTerms ? 0 : CuveeTerms.version),
            runStore: MemoryRunStore(sampleSavedRuns),
            settings: SampleSettings(engine: world),
            isSampleData: true)
    }
}
