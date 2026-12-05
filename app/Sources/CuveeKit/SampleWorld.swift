import Foundation

/// Sample mode: Cuvee's own engine on a made-up disk that
/// `just sample-disk <scenario>` built, with only what lies outside the Mac
/// made up here. Every runner, bottle, state, sentence and "What games are
/// told" comes from the engine reading the disk, as on a user's Mac, and the
/// Wine and DXMT jobs run for real on the disk's copies.
///
/// What is made up: Apple's GPTK listing, its session and its downloads,
/// with a GPTK install that writes nothing (the release app never trusts a
/// D3DMetal Apple did not sign, so none can be installed on the disk); the
/// pace of a download; macOS refusing App Management; and a check of the
/// disk that fails.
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
        deniesAppManagement: Bool = false
    ) throws {
        self.init(
            disk: try BackendEngine(sample: scenario), appleAnswer: appleAnswer,
            endsSessionAtDownload: endsSessionAtDownload, downloadPause: downloadPause, stepDelay: stepDelay,
            checksBeforeFailing: checksBeforeFailing, deniesAppManagement: deniesAppManagement)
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
        now: @escaping @Sendable () -> Date = { .now }
    ) {
        engine = disk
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

    public func checkPick(_ url: URL) async throws {
        try await engine.checkPick(url)
    }

    public func rereadBottleFolder() async -> Bool {
        await engine.rereadBottleFolder()
    }

    public func forceQuitLeftovers(_ pids: [UInt32]) async -> [ForceQuitResult] {
        await engine.forceQuitLeftovers(pids)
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

    /// A runner as the engine read it, with a made-up GPTK install and
    /// macOS's App Management refusal laid over it.
    private func madeUp(_ runner: Runner) -> Runner {
        var runner = runner
        if let version = gptkInstalled[runner.path] {
            if case .stock = runner.gptk { runner.gptkOriginalKept = true }
            runner.gptk = .installed(version: version)
        }
        if refusedAppManagement, runner.kind == .crossover {
            runner.blockers.append(Blocker(.needsAppManagement, Self.needsAppManagement(runner.name)))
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
        let folder = await engine.places()?.applications.first?.path(percentEncoded: false) ?? "Applications"
        return "\(folder) could not be read: Operation not permitted."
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
            throw EngineError.needsAppManagement(Self.needsAppManagement(crossover.name))
        }
        switch job {
        case .installGPTK(let version, let session, let runners, let bottles, _):
            try await installGPTK(
                version, session: session, targets: runners + bottles,
                cancellation: cancellation, emit: emit)
        case .restoreGPTK(let runners, let bottles):
            let madeUp = (runners + bottles).filter { gptkInstalled[$0] != nil }
            for target in madeUp {
                gptkInstalled[target] = nil
                emit(.log("\(target.lastPathComponent): done"))
                emit(.finished(target: target, .done))
            }
            let left = Job.restoreGPTK(
                runners: runners.filter { !madeUp.contains($0) }, bottles: bottles.filter { !madeUp.contains($0) })
            if !left.targets.isEmpty { try await forward(left, cancellation: cancellation, emit: emit) }
        default:
            try await forward(job, cancellation: cancellation, emit: emit)
        }
    }

    /// Runs `job` on the disk with the engine.
    private func forward(_ job: Job, cancellation: Cancellation, emit: @Sendable (JobEvent) -> Void) async throws {
        for try await event in engine.run(job, cancellation: cancellation) { emit(event) }
    }

    /// A GPTK install as Apple's side would run it, which writes nothing to
    /// the disk: each target then reads as holding `version`, or the
    /// version of the CrossOver bottles alone copy from.
    private func installGPTK(
        _ version: GPTKVersion?, session: AppleSession?, targets: [URL],
        cancellation: Cancellation, emit: @Sendable (JobEvent) -> Void
    ) async throws {
        if let version {
            guard let session else { throw EngineError.appleSessionExpired(AppModel.signInForGPTK) }
            emit(.cookies(returnedAfterDownload(session)))
            guard acceptsSession else { throw Self.signInNeeded }
            if endsSessionAtDownload {
                endsSessionAtDownload = false
                throw Self.signInNeeded
            }
            emit(.step(Self.keychainStep))
            if keptGPTK.contains(version.id) {
                keptGPTK.removeAll { $0 == version.id }
                emit(.log("Reusing GPTK \(version.version) kept in Downloads"))
            } else if try await !download("GPTK \(version.version)", cancellation: cancellation, emit: emit) {
                emit(.log("Download cancelled; the partial file was removed."))
                for target in targets { emit(.finished(target: target, .cancelled)) }
                return
            }
            keptGPTK = Array((keptGPTK + [version.id]).suffix(Self.keptPerKind))
        }
        for step in version == nil ? ["Signing DLLs"] : ["Opening the disk image", "Signing DLLs"] {
            emit(.step(step))
            emit(.log(step))
            if stepDelay > .zero { try await Task.sleep(for: stepDelay) }
        }
        let copied = try await cuveesGPTK()
        for target in targets {
            let name = target.lastPathComponent
            if cancellation.isCancelled {
                emit(.log("\(name): left as it was, cancelled"))
                emit(.finished(target: target, .cancelled))
                continue
            }
            emit(.step("Updating \(name)"))
            guard let installed = version?.version ?? copied else {
                emit(.log("\(name): left alone: \(Self.noCrossOverHasGPTK)"))
                emit(.finished(target: target, .refused(Self.noCrossOverHasGPTK)))
                continue
            }
            gptkInstalled[target] = installed
            emit(.log("\(name): done"))
            emit(.finished(target: target, .done))
        }
    }

    /// The version of Cuvee's GPTK in the first CrossOver that has it, the
    /// one bottles alone copy from.
    private func cuveesGPTK() async throws -> String? {
        try await listRunnersQuietly().lazy.compactMap { runner -> String? in
            guard runner.kind == .crossover, case .installed(let version) = runner.gptk else { return nil }
            return version
        }.first
    }

    /// The runners, without counting as a check of the disk.
    private func listRunnersQuietly() async throws -> [Runner] {
        try await engine.listRunners().map(madeUp)
    }

    /// Reports a made-up download of a disk image in steps. False when it
    /// was cancelled before the end.
    private func download(
        _ what: String, cancellation: Cancellation, emit: @Sendable (JobEvent) -> Void
    ) async throws -> Bool {
        let step = "Downloading \(what)"
        emit(.step(step))
        emit(.log(step))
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

    /// The engine's sentence for a bundle macOS would not let Cuvee change.
    static func needsAppManagement(_ name: String) -> String {
        "Cuvee needs App Management to change \(name). Turn Cuvee on in System Settings › Privacy & Security › App Management, then check again."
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

    /// The engine's sentences for Apple's answers, as `AppleError` words them.
    static let signInNeededSentence =
        "Apple asks to sign in again. The downloads listing at "
        + "developer.apple.com/services-account/QH65B2/downloadws/listDownloads.action answered HTTP 200 "
        + "with Content-Type \"text/html;charset=UTF-8\", not JSON."
    static let signInNeeded = EngineError.appleSessionExpired(signInNeededSentence)
    static let notEntitled =
        "This Apple ID may not download Apple's Game Porting Toolkit: Apple lists it, but with no file to download."
    static let noneListed = "Apple lists no Game Porting Toolkit to download."
    static let unexpectedListing =
        "Apple lists \"Evaluation environment for Windows games 4.1\" with the file \"/Developer_Tools/gptk.zip\", "
        + "which is not a disk image path."
    /// The engine's step while it reads the signing key, which macOS may
    /// hold until the user answers its Keychain prompt.
    static let keychainStep = "Waiting for the Keychain to open Cuvee's signing key"
    /// The engine's reason for leaving bottles named alone for GPTK when no
    /// CrossOver holds Cuvee's GPTK.
    static let noCrossOverHasGPTK =
        "No CrossOver holds Cuvee's GPTK, so it was left as it was. Install GPTK into a CrossOver first."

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
                downloadPause: slowDownload ? SampleWorld.slowDownloadPause : SampleWorld.downloadPause,
                checksBeforeFailing: failsRechecks ? 1 : nil, deniesAppManagement: deniesAppManagement))
    }

    @MainActor
    func makeSampleModel(world: SampleWorld) -> AppModel {
        AppModel(
            engine: world,
            sessionStore: MemorySessionStore(startsSignedIn ? SampleWorld.madeUpSession : nil),
            runStore: MemoryRunStore(
                savedRunsUnreadable ? .setAside(FileRunStore.setAside(because: FileRunStore.unreadable)) : .runs([])),
            settings: SampleSettings(engine: world),
            isSampleData: true)
    }
}
