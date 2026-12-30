import Foundation

@testable import CuveeKit

/// A hand-made engine for the model's tests: it answers with made-up data
/// and pretends to patch, so many states of the window can be tested quickly
/// without the Rust engine and without a disk. Sample mode itself runs the
/// real engine (``SampleWorld``).
public actor PreviewEngine: PatchEngine {
    /// A named set of sample installs and bottles.
    public enum Scenario: String, Sendable, CaseIterable {
        /// Like the developer Mac: CrossOver Preview patched, two Yaagl
        /// editions (Yaagl OS patched with one setting of the user's own,
        /// Yaagl ZZZ OS not patched), one D3DMetal and one DXMT bottle.
        case typical
        /// Fresh installs: nothing patched, one bundle never opened.
        case fresh
        /// One of every state the window can show, including a running app.
        case allStates
        /// Nothing installed, and the developer Mac's two leftover drivers
        /// still running.
        case empty
        /// Like typical, with no CrossOver bottle at all.
        case noBottles
        /// Like typical, with bottles that all use D3DMetal.
        case noDXMTBottle
        /// No CrossOver; three Yaagl editions: one with DXMT, one without a
        /// DXMT folder, one whose Wine runs D3DMetal; and the developer Mac's
        /// two leftover drivers still running.
        case yaaglOnly
        /// Like typical, with DXMT's builds failing to list, as offline.
        case offline
        /// Two CrossOvers with DXMT, only one of them with Direct3D 12.
        case dxmtD3D12
        /// Like typical, with a recent build of DXMT's main in CrossOver
        /// Preview, installed without Direct3D 12.
        case dxmtFromMain
        /// Two CrossOvers, only one patched: CrossOver with its own Wine and
        /// Cuvee's GPTK, CrossOver Preview with Cuvee's identity. The shared
        /// bottles tell games something different under each.
        case twoCrossOvers
        /// Two CrossOvers sharing their bottles, each with Cuvee's DXMT:
        /// CrossOver telling the RTX 4090 and running Intel bottles only, so
        /// its DXMT has no Arm files, and CrossOver Preview telling the RTX
        /// 5090 with the build's Arm files. Each bottle's DXMT row is that
        /// page's CrossOver's to fill.
        case sharedBottle
        /// Like typical, with CrossOver Preview patched as the RTX 5090 and
        /// a DXMT build whose NVAPI Cuvee cannot patch, which still tells
        /// the RTX 4090.
        case nvapiLeftAsIs
        /// A CrossOver of a build Cuvee does not know yet: its Wine, one
        /// GPTK folder's D3DMetal and DXMT's NVAPI, which still tells the
        /// RTX 4090; with a D3DMetal and a DXMT bottle.
        case unsupportedBuild
        /// CrossOver 26.3 as it ships: its Wine, D3DMetal 3.0, and DXMT
        /// v0.72, whose NVAPI names no card; with no bottle.
        case nvapiNoCard
    }

    /// How Apple answers the GPTK listing, as sample mode makes it up.
    public typealias AppleAnswer = SampleWorld.AppleAnswer

    /// What the sample's GPTK images carry.
    public enum LicenceAnswer: Sendable {
        /// No licence.
        case none
        /// A made-up licence to agree to, per version.
        case asks
        /// A licence the engine cannot read.
        case unreadable
        /// A licence the engine reads as RTF that AppKit cannot lay out.
        case unrenderable
    }

    /// The made-up licence the images carry: RTF the sheet can show.
    static let licenceRTF = Data(#"{\rtf1\ansi{\fonttbl\f0 Times;}\f0\fs24 Made-up licence\par}"#.utf8)
    /// RTF with nothing in it to lay out.
    static let emptyRTF = Data(#"{\rtf1\ansi \par}"#.utf8)
    /// Why a failing fetch fails.
    static let fetchFailure = "The network connection was lost."
    /// The engine's sentence for a licence it cannot read.
    static let unreadableLicence = "GPTK.dmg: its text is not RTF."

    var runners: [Runner]
    var bottles: [Bottle]
    /// Windows processes a removed CrossOver left running.
    var leftovers: [WineProcess]
    /// Leftovers a Force Quit cannot end, to show that path.
    var unkillable: Set<UInt32>
    /// Crash handlers closed games left on each runner, as reads of running
    /// state list them.
    var handlers: [URL: [LeftHandler]] = [:]
    /// The runners whose handlers alone keep them running.
    var onlyHandlers: Set<URL> = []
    /// What a Force Quit answers for a handler's pid instead of ending it.
    var handlerAnswers: [UInt32: ForceQuitResult.Outcome] = [:]
    /// Each Force Quit of handlers asked for, with its runner, in order.
    var handlerQuits: [(runner: URL, handlers: [LeftHandler])] = []
    private let builds: [DXMTBuild]
    /// Why DXMT's builds cannot be listed, as the engine says it; nil when
    /// they can.
    private var dxmtListingFailure: String?
    private let versions: [GPTKVersion]
    /// Pause between simulated steps; zero in tests.
    private let stepDelay: Duration
    /// Targets whose jobs end in failure, to show and test that path.
    private var failing: Set<URL>
    /// When false, ``listGPTKVersions(session:)`` and a GPTK install answer
    /// as Apple does for a session it no longer accepts.
    private var acceptsSession: Bool
    private let appleAnswer: AppleAnswer
    /// The sample disk image's size. Apple's is "multi-GB" by the scripts'
    /// account; any size shows the bar.
    public static let diskImageSize: Int64 = 2_400_000_000
    /// A made-up session the sample starts with when asked to, so GPTK rows
    /// can be ticked without Apple's page. Only the sample engine sees it.
    public static let madeUpSession = AppleSession(
        cookies: [SessionCookie(name: AppleSession.accountCookieName, value: "sample-account", domain: ".apple.com")],
        signedInAt: .distantPast)

    /// Size of the sample disk image, nil to download without a known size.
    private let diskImageSize: Int64?
    /// The sample DXMT build's archive size: about what a release of DXMT
    /// weighs, so its bar moves at a believable pace beside GPTK's.
    public static let dxmtArchiveSize: Int64 = 18_700_000
    /// True until the sample's Apple has ended the session once, at the
    /// first GPTK download after a listing it took: Apple's own way of
    /// ending a session in the middle of a run.
    private var endsSessionAtDownload: Bool
    /// The pause between two reports of a download; nil for a quarter step.
    private let downloadPause: Duration?
    /// Places picked by hand. Like the engine's, the sample's listing never
    /// returns one; only inspecting it again does.
    private var pickedByHand: Swift.Set<URL> = []
    /// How many checks of the disk succeed before every later one fails, to
    /// show a page after a failed check; nil when none fails.
    private var checksBeforeFailing: Int?
    /// True while the sample's macOS refuses every change inside a
    /// CrossOver's bundle, as it does for an app without App Management.
    private var deniesAppManagement: Bool
    /// True once a job was refused for it. Like macOS, the sample then
    /// answers checks of the disk with the refusal too, until it is granted.
    private var refusedAppManagement = false
    /// The downloads the sample keeps for reuse, by kind, the most recent
    /// last: like the engine, the last ``keptPerKind`` of each.
    private var kept: [PatchSection: [(name: String, bytes: Int64)]] = [:]
    private let licence: LicenceAnswer
    /// The builds whose licence the user agreed to.
    private(set) var agreed: Set<String> = []
    /// How many images ``fetchGPTK(_:session:cancellation:)`` downloaded.
    private(set) var fetches = 0
    /// True while a fetch's download should wait for a cancel.
    private let fetchWaitsForCancel: Bool
    /// True when a fetch fails as a network does, while an install's own
    /// download still works.
    private let fetchFails: Bool

    /// The version of Cuvee's GPTK in the CrossOver at `source`, the one
    /// a job's bottles copy from.
    private func cuveesGPTKVersion(in source: URL?) -> String? {
        guard let runner = runners.first(where: { $0.kind == .crossover && $0.path == source }),
            case .installed(let version) = runner.gptk
        else { return nil }
        return version
    }
    /// Downloads kept of each kind, as the engine keeps them.
    static let keptPerKind = 2

    public init(
        scenario: Scenario = .typical,
        stepDelay: Duration = .milliseconds(400),
        failing: Set<URL> = [],
        acceptsSession: Bool = true,
        appleAnswer: AppleAnswer = .versions,
        diskImageSize: Int64? = PreviewEngine.diskImageSize,
        endsSessionAtDownload: Bool = false,
        downloadPause: Duration? = nil,
        checksBeforeFailing: Int? = nil,
        deniesAppManagement: Bool = false,
        licence: LicenceAnswer = .none,
        fetchWaitsForCancel: Bool = false,
        fetchFails: Bool = false
    ) {
        let sample = Sample.make(scenario)
        self.licence = licence
        self.fetchWaitsForCancel = fetchWaitsForCancel
        self.fetchFails = fetchFails
        runners = sample.runners
        bottles = sample.bottles
        // The developer Mac's own case, the same with no CrossOver left to
        // list them, and one that cannot be ended.
        switch scenario {
        case .typical, .empty, .yaaglOnly: leftovers = Sample.leftovers
        case .allStates: leftovers = Sample.stuckLeftovers
        default: leftovers = []
        }
        unkillable = scenario == .allStates ? [Sample.stuckPID] : []
        builds = Sample.dxmtBuilds
        dxmtListingFailure = sample.dxmtListingFailure
        versions = Sample.gptkVersions
        self.stepDelay = stepDelay
        self.failing = failing.union(sample.failing)
        self.acceptsSession = acceptsSession
        self.appleAnswer = appleAnswer
        self.diskImageSize = diskImageSize
        self.endsSessionAtDownload = endsSessionAtDownload
        self.downloadPause = downloadPause
        self.checksBeforeFailing = checksBeforeFailing
        self.deniesAppManagement = deniesAppManagement
    }

    /// The user turned on App Management for Cuvee: the sample's macOS lets
    /// it change bundles from now on.
    public func grantAppManagement() {
        deniesAppManagement = false
        refusedAppManagement = false
    }

    /// The engine's sentence for a bundle macOS would not let Cuvee change.
    static func needsAppManagement(_ runner: Runner) -> String {
        "Cuvee needs App Management to change \(runner.name). Turn Cuvee on in System Settings › Privacy & Security › App Management, then check again."
    }

    public func setAcceptsSession(_ accepts: Bool) {
        acceptsSession = accepts
    }

    /// A Yaagl edition outside the folder Cuvee looks in, to add by hand:
    /// the listing never returns it.
    public static let handPickedEdition = Sample.handPickedEdition

    /// What loading Apple's sign-in page fails with in sample data's
    /// stand-in for an Apple that cannot be reached: the error, and the
    /// sentence, of a load made without a network.
    public static let signInUnreachable = URLError(
        .notConnectedToInternet, userInfo: [NSLocalizedDescriptionKey: Sample.offlineCheck])

    /// Makes DXMT's listing fail from now on as without a network, or
    /// answer again.
    public func setDXMTListingFails(_ fails: Bool) {
        dxmtListingFailure = fails ? Sample.offlineListing : nil
    }

    /// Makes every check of the disk from now on fail, or succeed again.
    public func setChecksFail(_ fail: Bool) {
        checksBeforeFailing = fail ? 0 : nil
    }

    public func listRunners() async throws -> [Runner] {
        try await pause()
        if let left = checksBeforeFailing {
            guard left > 0 else { throw EngineError.failed(Sample.checkFailure) }
            checksBeforeFailing = left - 1
        }
        let listed = runners.filter { !pickedByHand.contains($0.path) }
        guard refusedAppManagement else { return listed }
        return listed.map { runner in
            guard runner.kind == .crossover else { return runner }
            var refused = runner
            refused.blockers.append(Blocker(.needsAppManagement, Self.needsAppManagement(runner)))
            return refused
        }
    }

    public func inspectRunner(at url: URL) async throws -> Runner {
        try await pause()
        if let known = runners.first(where: { $0.path == url }) { return known }
        pickedByHand.insert(url)
        guard url.pathExtension == "app" else {
            // Like the engine, a folder is taken as a Yaagl edition's when
            // it looks like one.
            guard url.lastPathComponent.hasPrefix("Yaagl") else {
                throw EngineError.failed(
                    "\(url.lastPathComponent) is neither a Yaagl edition's folder nor a CrossOver app.")
            }
            let edition = Runner(
                kind: .yaagl, name: url.lastPathComponent, path: url, version: nil, wineVersion: "11.8",
                wine: .original, wineParts: Sample.yaaglParts(.original, .original, .original, .original),
                renderBackend: .dxmt, dxmt: .stock(version: "v0.74"))
            runners.append(edition)
            return edition
        }
        let runner = Runner(
            kind: .crossover,
            name: url.deletingPathExtension().lastPathComponent,
            path: url,
            version: "26.1.0",
            wineVersion: "10.0",
            wine: .unsupported(reason: "winemac.so: \(Sample.unknownWine)"),
            wineParts: [
                WinePart("winemac.so", .unrecognised(reason: Sample.unknownWine)), WinePart("win32u.so", .original),
            ],
            gptk: .stock(version: "3.0"),
            dxmt: .stock(version: "v0.71"),
            pickedByHand: true
        )
        runners.append(runner)
        return runner
    }

    public func listBottles() async throws -> [Bottle] {
        try await pause()
        return bottles.filter { !pickedByHand.contains($0.path) }
    }

    public func leftoverWineProcesses() async -> [WineProcess] {
        leftovers
    }

    /// Read at once, as the engine's check of running state reads no files.
    public func running(_ urls: [URL]) async -> [RunningRead] {
        urls.map { url in
            RunningRead(
                runner: url, blockers: runners.first { $0.path == url }?.blockers.filter(\.kind.isAboutRunning),
                handlers: handlers[url] ?? [], onlyHandlers: onlyHandlers.contains(url))
        }
    }

    /// Opens or quits the sample's runner at `url`, as the user does with
    /// CrossOver or a Yaagl launcher: it then reads as running, in the
    /// engine's words, or not.
    public func setRunning(_ running: Bool, _ url: URL) {
        guard let index = runners.firstIndex(where: { $0.path == url }) else { return }
        runners[index].blockers.removeAll { $0.kind.isAboutRunning }
        if running {
            runners[index].blockers.insert(Blocker(.running, Sample.isRunning(runners[index].name)), at: 0)
        }
    }

    /// Takes the sample's runner at `url` away, as deleting it does.
    public func remove(runner url: URL) {
        runners.removeAll { $0.path == url }
    }

    /// Adds a bottle to the sample's bottle folder, as CrossOver does when
    /// the user creates one.
    public func addBottle(_ bottle: Bottle) {
        bottles.append(bottle)
    }

    public func forceQuitLeftovers(_ pids: [UInt32]) async -> [ForceQuitResult] {
        pids.map { pid in
            guard let process = leftovers.first(where: { $0.pid == pid }) else {
                return ForceQuitResult(pid: pid, .gone("pid \(pid) had already ended."))
            }
            if unkillable.contains(pid) {
                return ForceQuitResult(pid: pid, .failed(Sample.cannotEnd(process)))
            }
            leftovers.removeAll { $0.pid == pid }
            return ForceQuitResult(pid: pid, .quit)
        }
    }

    /// Ends each handler still listed on `runner`, unless
    /// ``handlerAnswers`` says otherwise for its pid.
    public func forceQuitHandlers(runner: URL, _ listed: [LeftHandler]) async -> [ForceQuitResult] {
        handlerQuits.append((runner, listed))
        return listed.map { handler in
            if let answer = handlerAnswers[handler.pid] { return ForceQuitResult(pid: handler.pid, answer) }
            guard handlers[runner]?.contains(handler) == true else {
                return ForceQuitResult(pid: handler.pid, .gone("pid \(handler.pid) had already ended."))
            }
            handlers[runner]?.removeAll { $0 == handler }
            return ForceQuitResult(pid: handler.pid, .quit)
        }
    }

    public func inspectBottle(at url: URL) async throws -> Bottle {
        try await pause()
        if let known = bottles.first(where: { $0.path == url }) { return known }
        pickedByHand.insert(url)
        let bottle = Bottle(
            name: url.lastPathComponent,
            path: url,
            runner: .crossover,
            backend: .d3dmetal,
            identity: .notSet,
            pickedByHand: true
        )
        bottles.append(bottle)
        return bottle
    }

    public func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        do {
            try await pause()
        } catch {
            return AppleReply(.failure(error), cookies: nil)
        }
        return AppleReply(Result { try answerListing(session) }, cookies: Sample.returned(session))
    }

    private func answerListing(_ session: AppleSession) throws -> [GPTKVersion] {
        guard acceptsSession, !session.cookies.isEmpty else { throw Sample.signInNeeded }
        switch appleAnswer {
        case .versions: return versions
        case .signInNeeded: throw Sample.signInNeeded
        case .notEntitled: throw EngineError.gptkNotEntitled(Sample.notEntitled)
        case .noneListed: throw EngineError.noGPTKListed(Sample.noneListed)
        case .unexpected: throw EngineError.failed(Sample.unexpectedListing)
        }
    }

    /// The sample engine serves every section.
    public nonisolated var unavailableSections: [PatchSection: String] { [:] }

    public func listDXMTBuilds() async throws -> DXMTListing {
        try await pause()
        if let dxmtListingFailure { throw EngineError.failed(dxmtListingFailure) }
        return DXMTListing(builds: builds)
    }

    public nonisolated func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        run(job, cancellation: Cancellation())
    }

    public nonisolated func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    try await self.simulate(job, cancellation: cancellation) { continuation.yield($0) }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    // MARK: - Downloads kept for reuse

    public func keptDownloadsSize() async throws -> UInt64 {
        UInt64(kept.values.joined().reduce(0) { $0 + $1.bytes })
    }

    public func isKept(_ version: GPTKVersion) async -> Bool {
        kept[.gptk]?.contains { $0.name == Self.keptName(of: version) } ?? false
    }

    public func isKept(_ build: DXMTBuild) async -> Bool {
        kept[.dxmt]?.contains { $0.name == Self.keptName(of: build) } ?? false
    }

    /// Keeps `version`'s image, as an earlier download would have.
    func keepImage(of version: GPTKVersion) {
        keep(Self.keptName(of: version), bytes: Self.diskImageSize, in: .gptk)
    }

    /// The made-up build of `version`'s image.
    static func build(of version: GPTKVersion) -> String { "build of \(version.version)" }

    public func gptkLicence(_ version: GPTKVersion) async throws -> GPTKLicence {
        guard await isKept(version) else { return .notKept }
        switch licence {
        case .none: return .unlicensed
        case .unreadable: throw EngineError.gptkLicenceUnreadable(Self.unreadableLicence)
        case .asks, .unrenderable:
            let build = Self.build(of: version)
            let rtf = licence == .asks ? Self.licenceRTF : Self.emptyRTF
            return agreed.contains(build) ? .agreed : .asks(build: build, rtf: rtf)
        }
    }

    public func agreeGPTKLicence(_ version: GPTKVersion, build: String) async throws {
        agreed.insert(build)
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

    private func fetch(
        _ version: GPTKVersion, session: AppleSession, cancellation: Cancellation,
        emit: @Sendable (JobEvent) -> Void
    ) async throws {
        guard await !isKept(version) else { return }
        emit(.cookies(Sample.returnedAfterDownload(session)))
        guard acceptsSession else { throw Sample.signInNeeded }
        emit(.step(Sample.keychainStep))
        if fetchFails { throw EngineError.failed(Self.fetchFailure) }
        fetches += 1
        let name = Self.keptName(of: version)
        if fetchWaitsForCancel {
            emit(.step("Downloading \(name)"))
            emit(.progress(DownloadProgress(received: 1, total: Self.diskImageSize)))
            while !cancellation.isCancelled { await Task.yield() }
        }
        guard
            try await download(
                name, size: Self.diskImageSize, total: Self.diskImageSize,
                cancellation: cancellation, emit: emit)
        else { throw EngineError.cancelled("Download cancelled; the partial file was removed.") }
        keep(name, bytes: Self.diskImageSize, in: .gptk)
    }

    /// The names downloads are kept and reused under, as the log says them.
    static func keptName(of version: GPTKVersion) -> String { "GPTK \(version.version)" }
    static func keptName(of build: DXMTBuild) -> String { "DXMT \(build.shortName)" }

    public func clearKeptDownloads() async throws -> UInt64 {
        let freed = try await keptDownloadsSize()
        kept = [:]
        return freed
    }

    /// Uses the download kept as `name`, saying so; false when none is.
    private func reuse(_ name: String, in section: PatchSection, emit: @Sendable (JobEvent) -> Void) -> Bool {
        guard let index = kept[section]?.firstIndex(where: { $0.name == name }),
            let entry = kept[section]?.remove(at: index)
        else { return false }
        kept[section, default: []].append(entry)
        emit(.log("Reusing \(name) kept in Downloads"))
        return true
    }

    private func keep(_ name: String, bytes: Int64, in section: PatchSection) {
        kept[section, default: []].append((name, bytes))
        kept[section] = Array(kept[section, default: []].suffix(Self.keptPerKind))
    }

    // MARK: - Simulation

    func pause() async throws {
        if stepDelay > .zero { try await Task.sleep(for: stepDelay / 2) }
    }

    private func simulate(
        _ job: Job, cancellation: Cancellation, emit: @Sendable (JobEvent) -> Void
    ) async throws {
        try refuseBottlesWhereThereAreNone(job)
        if deniesAppManagement,
            let crossover = runners.first(where: { $0.kind == .crossover && job.targets.contains($0.path) })
        {
            refusedAppManagement = true
            throw EngineError.needsAppManagement(Self.needsAppManagement(crossover))
        }
        let targets = job.targets
        var downloaded = true
        switch job {
        case .installGPTK(let version?, let session, _, _, _, _):
            guard let session else { throw EngineError.appleSessionExpired(AppModel.signInForGPTK) }
            emit(.cookies(Sample.returnedAfterDownload(session)))
            guard acceptsSession else { throw Sample.signInNeeded }
            if endsSessionAtDownload {
                endsSessionAtDownload = false
                throw Sample.signInNeeded
            }
            emit(.step(Sample.keychainStep))
            let name = Self.keptName(of: version)
            if !reuse(name, in: .gptk, emit: emit) {
                let size = diskImageSize ?? Self.diskImageSize
                downloaded = try await download(
                    name, size: size, total: diskImageSize, cancellation: cancellation, emit: emit)
                if downloaded { keep(name, bytes: size, in: .gptk) }
            }
            // As the engine does, an image whose licence was not agreed to
            // is never opened.
            if downloaded, licence != .none, !agreed.contains(Self.build(of: version)) {
                throw EngineError.gptkLicenceNotAgreed(
                    "GPTK \(version.version) was not installed: Apple's licence for it was not agreed to.")
            }
        case .installDXMT(let build?, let d3d12, _, _, _, _):
            emit(.step(Sample.keychainStep))
            let name = Self.keptName(of: build)
            if !reuse(name, in: .dxmt, emit: emit) {
                downloaded = try await download(
                    name + (d3d12 ? " with Direct3D 12" : ""), size: Self.dxmtArchiveSize,
                    total: Self.dxmtArchiveSize, cancellation: cancellation, emit: emit)
                if downloaded { keep(name, bytes: Self.dxmtArchiveSize, in: .dxmt) }
            }
        default:
            break
        }
        guard downloaded else {
            emit(.log("Download cancelled; the partial file was removed."))
            for target in targets { emit(.finished(target: target, .cancelled)) }
            return
        }
        for step in Self.steps(for: job) {
            emit(.step(step))
            emit(.log(step))
            if stepDelay > .zero { try await Task.sleep(for: stepDelay) }
        }

        for target in targets {
            try Task.checkCancellation()
            let name = target.lastPathComponent
            if cancellation.isCancelled {
                emit(.log("\(name): left as it was, cancelled"))
                emit(.finished(target: target, .cancelled))
                continue
            }
            emit(.step("Updating \(name)"))
            if stepDelay > .zero { try await Task.sleep(for: stepDelay) }
            if let refusal = refusal(job, target) {
                emit(.log("\(name): left alone: \(refusal)"))
                emit(.finished(target: target, .refused(refusal)))
            } else if failing.contains(target) {
                emit(.log("\(name): could not write winemac.so (permission denied)"))
                emit(.finished(target: target, .failed("Could not write winemac.so: permission denied.")))
            } else {
                let unchanged = endsAsItWas(job, target)
                emit(.log("\(name): \(unchanged ? "unchanged" : "done")"))
                let notes = notes(job, target)
                apply(job, to: target)
                emit(.finished(target: target, unchanged ? .unchanged : .done))
                if !notes.isEmpty { emit(.notes(target: target, notes)) }
            }
        }
    }

    /// Downloads `size` sample bytes of `what` in steps, reporting how far
    /// it came against `total`, nil when the size is not known. False when
    /// it was cancelled before the end.
    private func download(
        _ what: String, size: Int64, total: Int64?, cancellation: Cancellation, emit: @Sendable (JobEvent) -> Void
    ) async throws -> Bool {
        let step = "Downloading \(what)"
        emit(.step(step))
        emit(.log(step))
        for part in 0...Sample.downloadParts {
            if cancellation.isCancelled { return false }
            emit(.progress(DownloadProgress(received: size * Int64(part) / Int64(Sample.downloadParts), total: total)))
            let pause = downloadPause ?? stepDelay / 4
            if pause > .zero { try await Task.sleep(for: pause) }
        }
        return true
    }

    /// What the engine notes beside a runner's outcome, worked out before
    /// the job changes it: a Wine patched again for its card is written
    /// again and ends as it was, and an installed DXMT tells of its NVAPI
    /// and Direct3D 12.
    private func notes(_ job: Job, _ target: URL) -> [String] {
        if case .installDXMT = job, target == Sample.nvextOffBottle { return [AppModel.nvidiaExtensionTurnedOff] }
        guard let runner = runners.first(where: { $0.path == target }) else { return [] }
        switch job {
        case .applyWineIdentity:
            // Yaagl's DXMT settings, already there, are not written again
            // and noted nothing.
            guard endsAsItWas(job, target) else { return [] }
            return runner.wineParts.filter { $0.state == .patched && $0.label.hasSuffix(".so") }
                .map { "\($0.label): \(Sample.redone)" }
        case .installDXMT(_, let d3d12, _, _, _, _):
            return Self.dxmtNotes(card: job.card(for: target), d3d12: d3d12)
        default:
            return []
        }
    }

    /// Whether `job` on `target` is a GPU identity done again for the card
    /// its Wine already reports, which the engine writes again from scratch
    /// and reports unchanged, since nothing differs.
    private func endsAsItWas(_ job: Job, _ target: URL) -> Bool {
        guard case .applyWineIdentity(_, _, let card) = job,
            let runner = runners.first(where: { $0.path == target })
        else { return false }
        return runner.wine == .patched && runner.card == card
    }

    static func dxmtNotes(card: Card, d3d12: Bool) -> [String] {
        [BackendEngine.nvapiPatchedNote(card)] + (d3d12 ? [BackendEngine.d3d12InstalledNote] : [])
    }

    /// Restore without a kept original is refused, as the engine refuses it.
    /// Why the engine would leave `target` alone in `job`, nil when it
    /// would not: a restore with no original kept, or bottles whose
    /// CrossOver holds no Cuvee's GPTK or DXMT to copy.
    private func refusal(_ job: Job, _ target: URL) -> String? {
        switch job {
        case .restoreGPTK:
            guard let runner = runners.first(where: { $0.path == target }), runner.gptkOriginalKept == false
            else { return nil }
            return Sample.noOriginalKept
        case .installGPTK(_, _, _, let bottles, let source, _) where bottles.contains(target):
            // As the engine reads it after the job's runners: only the
            // CrossOver named serves, never another.
            guard let crossOver = runners.first(where: { $0.kind == .crossover && $0.path == source }) else {
                return BackendEngine.noGPTKSource
            }
            return cuveesGPTKVersion(in: source) == nil ? "Install GPTK into \(crossOver.name) first." : nil
        case .installDXMT(_, _, _, let bottles, let source, _) where bottles.contains(target):
            // As the engine reads it after the job's runners: only the
            // CrossOver named serves, never another.
            guard let crossOver = runners.first(where: { $0.kind == .crossover && $0.path == source }) else {
                return BackendEngine.noDXMTSource
            }
            guard AppModel.isCuveeInstall(crossOver.dxmt) else { return "Install DXMT into \(crossOver.name) first." }
            let isArm = self.bottles.first { $0.path == target }?.arch == .arm
            guard !isArm || crossOver.dxmtArm != nil else {
                return "This is an Arm bottle, and \(crossOver.name)'s DXMT has no Arm files."
            }
            return nil
        default:
            return nil
        }
    }

    /// The engine refuses a whole Wine job that names a bottle for a runner
    /// that has none, before touching anything; so does the sample.
    private func refuseBottlesWhereThereAreNone(_ job: Job) throws {
        switch job {
        case .applyWineIdentity(let target, let named, _), .restoreWineIdentity(let target, let named):
            guard let runner = runners.first(where: { $0.path == target }), !runner.kind.hasBottles,
                let bottle = named.first
            else { return }
            throw EngineError.failed(
                "\(bottle.lastPathComponent) cannot be part of a job on \(runner.name), "
                    + "which runs its games in its own prefix")
        default:
            return
        }
    }

    private static func steps(for job: Job) -> [String] {
        switch job {
        case .applyWineIdentity: ["Checking Wine build", "Keeping the original files"]
        case .restoreWineIdentity: ["Finding the kept originals"]
        case .installGPTK: ["Opening the disk image", "Signing DLLs"]
        case .restoreGPTK: ["Finding the kept originals"]
        case .installDXMT(.some, _, _, _, _, _): ["Signing DLLs"]
        case .installDXMT(nil, _, _, _, _, _): ["Copying DXMT's NVIDIA DLLs"]
        case .restoreDXMT: ["Finding the kept originals"]
        case .setWineloaderHidden(_, true): ["Hiding WINELOADER from games"]
        case .setWineloaderHidden(_, false): ["Putting WINELOADER back"]
        case .setLauncherEnv(_, true): ["Starting launcher apps with the bottle's variables"]
        case .setLauncherEnv(_, false): ["Starting launcher apps as CrossOver ships"]
        case .setCPUFeatures(_, true): ["Filling in CPU features Rosetta lacks"]
        case .setCPUFeatures(_, false): ["Putting CrossOver's own ntdll.so back"]
        case .setVideoDecoder(_, true): ["Fixing in-game videos"]
        case .setVideoDecoder(_, false): ["Putting CrossOver's video decoder back"]
        case .setShaderCache(_, .some): ["Raising the limit of compiled shaders"]
        case .setShaderCache(_, nil): ["Bringing macOS's own limit back"]
        case .setRayTracing(_, true): ["Fixing ray tracing crashes"]
        case .setRayTracing(_, false): ["Removing the ray tracing fix"]
        case .setFrameGeneration(_, true): ["Turning on multi frame generation"]
        case .setFrameGeneration(_, false): ["Turning off multi frame generation"]
        case .setFramePacing(_, true): ["Pacing frames to the display"]
        case .setFramePacing(_, false): ["Showing frames as made"]
        }
    }

    /// The card a bottle's copy of DXMT's NVAPI tells once copied, as the
    /// engine copies it: from the CrossOver the job names as the bottles'
    /// source. Nil when that copy tells no card. A job changes its runners
    /// before its bottles, so the card is the new one.
    private func dxmtCardCopied(from source: URL?) -> Card? {
        runners.first { $0.kind == .crossover && $0.path == source }?.dxmtCard
    }

    /// Changes the sample data the way the real job would change the disk, so
    /// the next listing reports the new state.
    private func apply(_ job: Job, to target: URL) {
        if let index = runners.firstIndex(where: { $0.path == target }) {
            switch job {
            case .applyWineIdentity(_, _, let card):
                runners[index].wine = .patched
                runners[index].card = card
                runners[index].earlierCard = nil
                for part in runners[index].wineParts.indices {
                    if case .ownValues = runners[index].wineParts[part].state { continue }
                    runners[index].wineParts[part].state = .patched
                }
            case .restoreWineIdentity:
                runners[index].wine = .original
                for part in runners[index].wineParts.indices { runners[index].wineParts[part].state = .original }
                runners[index].card = nil
                runners[index].earlierCard = nil
            case .installGPTK(nil, _, _, _, _, _):
                break
            case .installGPTK(let version?, _, _, _, _, _):
                // An install over CrossOver's own copy keeps it first.
                if case .stock = runners[index].gptk { runners[index].gptkOriginalKept = true }
                runners[index].gptk = .installed(version: version.version)
            case .restoreGPTK: runners[index].gptk = .stock(version: "3.0")
            case .installDXMT(let build, let d3d12, _, _, _, _):
                guard let build else { break }
                let card = job.card(for: target)
                runners[index].dxmt = .installed(version: build.shortName)
                runners[index].dxmtCard = card
                runners[index].dxmtNotes = Self.dxmtNotes(card: card, d3d12: d3d12)
                runners[index].dxmtHasD3D12 = d3d12
            case .restoreDXMT:
                runners[index].dxmt = .stock(version: "v0.71")
                runners[index].dxmtNotes = []
                runners[index].dxmtCard = nil
                runners[index].dxmtHasD3D12 = false
            case .setWineloaderHidden(_, let hidden):
                runners[index].wineloader = hidden ? .patched : .original
            case .setLauncherEnv(_, let on):
                runners[index].launcherEnv = on ? .patched : .original
            case .setCPUFeatures(_, let on):
                runners[index].cpuFeatures = on ? .patched : .original
            case .setVideoDecoder(_, let on):
                runners[index].videoDecoder = on ? .patched : .original
            case .setShaderCache(_, let size):
                runners[index].shaderCache = ShaderCache(state: size == nil ? .original : .patched, size: size)
            case .setRayTracing(_, let on):
                runners[index].rayTracing = RayTracing(state: on ? .patched : .original)
            case .setFrameGeneration(_, let on):
                var line = runners[index].frameGeneration ?? FrameGeneration(state: .original)
                line.state = on ? .patched : .original
                // As the engine does, turning it off takes the choice of pacing too.
                if !on { line.unpaced = .original }
                runners[index].frameGeneration = line
            case .setFramePacing(_, let paced):
                // As the engine does, nothing changes while frame generation is off.
                guard var line = runners[index].frameGeneration, paced || line.state == .patched else { break }
                line.unpaced = paced ? .original : .patched
                runners[index].frameGeneration = line
            }
        }
        if let index = bottles.firstIndex(where: { $0.path == target }) {
            switch job {
            case .applyWineIdentity(_, _, let card):
                bottles[index].identity = .set
                bottles[index].card = card
                bottles[index].identityRestorable = true
            case .restoreWineIdentity:
                bottles[index].identity = .notSet
                bottles[index].card = nil
                bottles[index].identityRestorable = false
            case .installGPTK(_, _, _, _, let source, _):
                // Bottles take the version of the CrossOver they copy from.
                if let installed = cuveesGPTKVersion(in: source) {
                    bottles[index].gptk = .installed(version: installed)
                    bottles[index].restorable.insert(.gptk)
                }
            case .restoreGPTK:
                bottles[index].gptk = .absent
                bottles[index].restorable.remove(.gptk)
            case .installDXMT(_, _, _, _, let source, _):
                // The engine reads the bottle's DLLs by whose copy they are.
                bottles[index].mirrorParts = Sample.dxmtBottleParts(copier: .dxmt)
                bottles[index].dxmtCard = dxmtCardCopied(from: source)
                bottles[index].restorable.insert(.dxmt)
                if !bottles[index].nvidiaExtension, target != Sample.nvextOffBottle {
                    bottles[index].nvidiaExtension = true
                    bottles[index].nvidiaExtensionAdded = true
                }
            case .setWineloaderHidden, .setLauncherEnv, .setCPUFeatures, .setVideoDecoder, .setShaderCache,
                .setRayTracing, .setFrameGeneration, .setFramePacing:
                break
            case .restoreDXMT:
                bottles[index].mirrorParts = Sample.dxmtBottleParts(copier: nil)
                bottles[index].restorable.remove(.dxmt)
                bottles[index].dxmtCard = nil
                if bottles[index].nvidiaExtensionAdded {
                    bottles[index].nvidiaExtension = false
                    bottles[index].nvidiaExtensionAdded = false
                }
            }
        }
    }
}

/// The sample data itself, modelled on what the developer Mac really holds.
enum Sample {
    struct Set {
        var runners: [Runner]
        var bottles: [Bottle]
        var failing: Swift.Set<URL> = []
        var dxmtListingFailure: String? = nil
    }

    static let home = URL(filePath: "/Users/sample", directoryHint: .isDirectory)
    static let crossOver = URL(filePath: "/Applications/CrossOver.app", directoryHint: .isDirectory)
    static let crossOverPreview = URL(filePath: "/Applications/CrossOver Preview.app", directoryHint: .isDirectory)
    static let yaagl = home.appending(path: "Library/Application Support/Yaagl OS", directoryHint: .isDirectory)
    /// A Yaagl edition whose folder has no DXMT yet.
    static let yaaglHSR = home.appending(path: "Library/Application Support/Yaagl HSR", directoryHint: .isDirectory)
    /// A second Yaagl edition, with its own folder and Wine.
    static let yaaglZZZ = home.appending(path: "Library/Application Support/Yaagl ZZZ OS", directoryHint: .isDirectory)
    static let bottleRoot = home.appending(path: "CrossOverBottles", directoryHint: .isDirectory)
    /// A DXMT bottle whose own DXMT_ENABLE_NVEXT is "0", which a DXMT
    /// job keeps, noting so.
    static let nvextOffBottle = bottleRoot.appending(path: "NVEXT Off")
    /// A second D3DMetal bottle of the shared-bottle scenario, with no GPTK.
    static let gamesBottle = bottleRoot.appending(path: "Games")

    /// A bottle whose cxbottle.conf the engine could not read, as it lists
    /// one: by its folder name, with the error as the reason.
    static var unreadableBottle: Bottle {
        let dir = bottleRoot.appending(path: "Broken", directoryHint: .isDirectory)
        let reason =
            "could not read or write \(dir.appending(path: "cxbottle.conf").path(percentEncoded: false)): "
            + "Permission denied (os error 13)"
        return Bottle(
            name: "Broken", path: dir, runner: .crossover, backend: .unset, identity: .notApplicable(reason: reason),
            unreadable: reason)
    }

    /// A bottle's trusted root and NVIDIA DLLs: `copier`'s copies with the
    /// root trusted, or the vendor's without it.
    static func dxmtBottleParts(copier: DLLCopier?) -> [WinePart] {
        let state: WinePart.State = copier == nil ? .original : .patched
        return [WinePart(BackendEngine.trustedRoot, state)]
            + ["nvapi64.dll", "nvngx.dll"].map { WinePart($0, state, copier: copier) }
    }

    /// A leftover the sample cannot end, beside one it can. Their CrossOver
    /// is gone, while this scenario's CrossOver.app is installed.
    static let stuckPID: UInt32 = 3310
    static let stuckLeftovers = [(UInt32(2535), "winedevice.exe"), (stuckPID, "services.exe")].map { pid, name in
        WineProcess(
            pid: pid, name: name,
            files: [
                "/Applications/CrossOver 25.app/Contents/SharedSupport/CrossOver/lib/wine/x86_64-windows/\(name)",
                bottleRoot.appending(path: "D3DMetal/drive_c/windows").path(percentEncoded: false),
            ])
    }

    /// The engine's sentence for a process it could not end.
    static func cannotEnd(_ process: WineProcess) -> String {
        "\(process.name) (pid \(process.pid)) could not be force quit: operation not permitted"
    }

    /// Two device drivers a removed CrossOver left running in the D3DMetal
    /// bottle, as on the developer Mac.
    static let leftovers = [2535, 92902].map { pid in
        WineProcess(
            pid: UInt32(pid), name: "winedevice.exe",
            files: [
                "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/lib/wine/x86_64-windows/winedevice.exe",
                bottleRoot.appending(path: "D3DMetal/drive_c/windows").path(percentEncoded: false),
            ])
    }

    /// Yaagl's four parts, as the engine labels them.
    static func yaaglParts(
        _ winemac: WinePart.State, _ win32u: WinePart.State, _ dxmtConf: WinePart.State, _ nvidiaMode: WinePart.State
    ) -> [WinePart] {
        [
            WinePart("winemac.so", winemac), WinePart("win32u.so", win32u), WinePart("dxmt.conf", dxmtConf),
            WinePart("NVIDIA mode", nvidiaMode),
        ]
    }

    static func make(_ scenario: PreviewEngine.Scenario) -> Set {
        switch scenario {
        case .typical:
            return Set(
                runners: [
                    Runner(
                        kind: .crossover, name: "CrossOver Preview", path: crossOverPreview,
                        version: "27.0.0.41303", wineVersion: "11.21", wine: .patchedEarlierIdentity,
                        gptk: .installed(version: "4.0 beta 3"),
                        gptkFolders: [
                            GPTKFolder(name: "apple_gptk", version: "4.0b3", identity: .patchedEarlierIdentity),
                            // The earlier scripts left D3DMetal 3.0 as shipped.
                            GPTKFolder(name: "apple_gptk3", version: "3.0", identity: .original),
                        ],
                        // The earlier scripts replaced CrossOver's own copy
                        // before Cuvee could keep it.
                        gptkOriginalKept: false, earlierCard: .rtx5090,
                        dxmt: .installed(version: "v0.80"), dxmtCard: .rtx5090),
                    Runner(
                        kind: .yaagl, name: "Yaagl OS", path: yaagl, version: nil, wineVersion: "11.8",
                        wine: .patched,
                        wineParts: yaaglParts(
                            .patched, .patched, .ownValues(keys: ["dxgi.customDeviceDesc"]), .patched),
                        renderBackend: .dxmt, card: .rtx4090, dxmt: .stock(version: "v0.74")),
                    Runner(
                        kind: .yaagl, name: "Yaagl ZZZ OS", path: yaaglZZZ, version: nil, wineVersion: "11.8",
                        wine: .original, wineParts: yaaglParts(.original, .original, .original, .original),
                        renderBackend: .dxmt, dxmt: .stock(version: "v0.74")),
                ],
                bottles: [
                    Bottle(
                        name: "D3DMetal", path: bottleRoot.appending(path: "D3DMetal"), runner: .crossover,
                        backend: .d3dmetal, identity: .set, card: .rtx5090, gptk: .installed(version: "4.0 beta 3"),
                        restorable: [.gptk]),
                    // The developer Mac's DXMT bottle: the vendor's DLLs
                    // in system32, and its own DXMT_ENABLE_NVEXT=1.
                    Bottle(
                        name: "DXMT", path: bottleRoot.appending(path: "DXMT"), runner: .crossover,
                        backend: .dxmt, identity: .set, card: .rtx5090, mirrorParts: dxmtBottleParts(copier: nil),
                        dxmt: .unknown, nvidiaExtension: true),
                ]
            )
        case .fresh:
            return Set(
                runners: [
                    Runner(
                        kind: .crossover, name: "CrossOver", path: crossOver, version: "27.0.0.41303",
                        wineVersion: "11.21", wine: .original, gptk: .stock(version: "3.0"),
                        dxmt: .stock(version: "v0.71"),
                        blockers: [
                            Blocker(
                                .awaitingFirstLaunch,
                                "CrossOver has never been opened. Open it once and quit it, then try again.")
                        ]),
                    Runner(
                        kind: .crossover, name: "CrossOver Preview", path: crossOverPreview,
                        version: "27.0.0.41303", wineVersion: "11.21", wine: .original,
                        gptk: .stock(version: "3.0"), dxmt: .stock(version: "v0.71")),
                ],
                bottles: [
                    Bottle(
                        name: "Steam", path: bottleRoot.appending(path: "Steam"), runner: .crossover,
                        backend: .d3dmetal, identity: .notSet)
                ]
            )
        case .allStates:
            let failingBottle = bottleRoot.appending(path: "Locked")
            return Set(
                runners: [
                    Runner(
                        kind: .crossover, name: "CrossOver", path: crossOver, version: "27.0.0.41303",
                        wineVersion: "11.21", wine: .patchedEarlierIdentity,
                        gptk: .stock(version: "4.0 beta 3"),
                        gptkFolders: [
                            GPTKFolder(name: "apple_gptk", version: "4.0b3", identity: .patchedEarlierIdentity),
                            GPTKFolder(name: "apple_gptk3", version: "3.0", identity: .original),
                        ],
                        earlierCard: .rtx5090,
                        dxmt: .stock(version: "v0.71"),
                        blockers: [
                            Blocker(
                                .running, "CrossOver is running. Quit it, including any running bottles, and try again."
                            )
                        ]),
                    Runner(
                        kind: .crossover, name: "CrossOver Preview", path: crossOverPreview,
                        version: "27.0.0.41303", wineVersion: "11.21", wine: .partlyPatched,
                        gptk: .installed(version: "4.0 beta 1"),
                        gptkFolders: [
                            GPTKFolder(name: "apple_gptk", version: "4.0b1", identity: .partlyPatched),
                            GPTKFolder(name: "apple_gptk3", version: "3.0", identity: .original),
                        ],
                        gptkOriginalKept: true,
                        dxmt: .installed(version: "v0.80")),
                    Runner(
                        kind: .yaagl, name: "Yaagl OS", path: yaagl, version: nil, wineVersion: "11.8",
                        wine: .partlyPatched,
                        wineParts: yaaglParts(.patched, .patched, .missing, .original),
                        renderBackend: .d3dmetal, dxmt: .unsupported(reason: "No dxmt folder in Yaagl's Wine.")),
                ],
                bottles: [
                    Bottle(
                        name: "D3DMetal", path: bottleRoot.appending(path: "D3DMetal"), runner: .crossover,
                        backend: .d3dmetal, identity: .ownValues(keys: ["VideoPciDeviceID"]),
                        gptk: .installed(version: "4.0 beta 1"), restorable: [.gptk]),
                    Bottle(
                        name: "Locked", path: failingBottle, runner: .crossover, backend: .d3dmetal,
                        identity: .partial(missing: ["VideoPciVendorID"])),
                    Bottle(
                        name: "DXMT", path: bottleRoot.appending(path: "DXMT"), runner: .crossover,
                        backend: .dxmt, identity: .notSet),
                    Bottle(
                        name: "Old Games", path: bottleRoot.appending(path: "Old Games"), runner: .crossover,
                        backend: .other("wined3d"),
                        identity: .notApplicable(
                            reason: "The identity applies to D3DMetal and DXMT bottles; this one uses wined3d.")),
                    Self.unreadableBottle,
                ],
                failing: [failingBottle]
            )
        case .empty:
            return Set(runners: [], bottles: [])
        case .noBottles:
            var set = make(.typical)
            set.bottles = []
            return set
        case .noDXMTBottle:
            var set = make(.typical)
            set.bottles.removeAll { $0.backend == .dxmt }
            return set
        case .yaaglOnly:
            var editions = make(.typical).runners.filter { $0.kind == .yaagl }
            if let zzz = editions.firstIndex(where: { $0.path == yaaglZZZ }) {
                editions[zzz].renderBackend = .d3dmetal
            }
            editions.insert(
                Runner(
                    kind: .yaagl, name: "Yaagl HSR", path: yaaglHSR, version: nil, wineVersion: "11.8",
                    wine: .original, wineParts: yaaglParts(.original, .original, .original, .original),
                    renderBackend: .dxmt, dxmt: .absent),
                at: 1)
            return Set(runners: editions, bottles: [])
        case .offline:
            var set = make(.typical)
            set.dxmtListingFailure = offlineListing
            return set
        case .dxmtD3D12:
            var set = make(.typical)
            let main = dxmtBuilds.first { $0.carriesD3D12 == true }?.shortName ?? "main"
            if let preview = set.runners.firstIndex(where: { $0.path == crossOverPreview }) {
                set.runners[preview].dxmt = .installed(version: main)
                set.runners[preview].dxmtHasD3D12 = true
                set.runners[preview].dxmtNotes = PreviewEngine.dxmtNotes(card: .rtx5090, d3d12: true)
            }
            set.runners.insert(
                Runner(
                    kind: .crossover, name: "CrossOver", path: crossOver, version: "27.0.0.41303",
                    wineVersion: "11.21", wine: .patched, gptk: .stock(version: "3.0"), card: .rtx5090,
                    dxmt: .installed(version: "v0.80"), dxmtCard: .rtx5090,
                    dxmtNotes: PreviewEngine.dxmtNotes(card: .rtx5090, d3d12: false)),
                at: 0)
            return set
        case .dxmtFromMain:
            var set = make(.typical)
            let main = dxmtBuilds.first { $0.carriesD3D12 == true }?.shortName ?? "main"
            if let preview = set.runners.firstIndex(where: { $0.path == crossOverPreview }) {
                set.runners[preview].dxmt = .installed(version: main)
            }
            return set
        case .twoCrossOvers:
            var set = make(.typical)
            if let preview = set.runners.firstIndex(where: { $0.path == crossOverPreview }) {
                set.runners[preview].wine = .patched
                set.runners[preview].card = .rtx5090
            }
            set.runners.insert(
                Runner(
                    kind: .crossover, name: "CrossOver", path: crossOver, version: "27.0.0.41303",
                    wineVersion: "11.21", wine: .original, gptk: .installed(version: "4.0 beta 3"),
                    dxmt: .stock(version: "v0.74")),
                at: 0)
            return set
        case .sharedBottle:
            var set = make(.twoCrossOvers)
            // Each CrossOver holds its own build of Cuvee's GPTK and DXMT,
            // so its page weighs the same bottles by different ones.
            if let index = set.runners.firstIndex(where: { $0.path == crossOver }) {
                set.runners[index].gptk = .installed(version: "4.0 beta 2")
                set.runners[index].dxmt = .installed(version: "v0.80")
                set.runners[index].dxmtCard = .rtx4090
            }
            if let index = set.runners.firstIndex(where: { $0.path == crossOverPreview }) {
                set.runners[index].armBottles = true
                set.runners[index].dxmtArm = .sameBuild
            }
            set.bottles.append(
                Bottle(
                    name: "ARMDXMT", path: bottleRoot.appending(path: "ARMDXMT"), runner: .crossover, arch: .arm,
                    backend: .dxmt, identity: .set, card: .rtx5090, mirrorParts: dxmtBottleParts(copier: nil),
                    dxmt: .unknown, nvidiaExtension: true))
            set.bottles.append(
                Bottle(
                    name: "NVEXT Off", path: nvextOffBottle, runner: .crossover, backend: .dxmt, identity: .set,
                    card: .rtx5090, mirrorParts: dxmtBottleParts(copier: nil), dxmt: .unknown))
            set.bottles.append(
                Bottle(
                    name: "Games", path: gamesBottle, runner: .crossover, backend: .d3dmetal, identity: .set,
                    card: .rtx5090, gptk: .absent))
            return set
        case .nvapiLeftAsIs:
            var set = make(.typical)
            if let preview = set.runners.firstIndex(where: { $0.path == crossOverPreview }) {
                set.runners[preview].wine = .patched
                set.runners[preview].card = .rtx5090
                set.runners[preview].dxmt = .installed(version: "f0f9000")
                set.runners[preview].dxmtCard = nil
                set.runners[preview].dxmtNotes = [BackendEngine.nvapiAsShippedNote(Sample.nameFoundTwice)]
            }
            return set
        case .unsupportedBuild:
            return Set(
                runners: [
                    Runner(
                        kind: .crossover, name: "CrossOver", path: crossOver, version: "27.1.0.41720",
                        wineVersion: "11.24", wine: .unsupported(reason: "winemac.so: \(unknownWine)"),
                        wineParts: [
                            WinePart("winemac.so", .unrecognised(reason: unknownWine)),
                            WinePart("win32u.so", .original),
                        ],
                        gptk: .stock(version: "3.0"),
                        gptkFolders: [
                            GPTKFolder(name: "apple_gptk", version: "2.1", identity: .original),
                            GPTKFolder(
                                name: "apple_gptk3", version: "3.0",
                                identity: .unsupported(reason: "D3DMetal: \(gptk3LeftOut)")),
                        ],
                        dxmt: .stock(version: "v0.80"),
                        dxmtNotes: [BackendEngine.nvapiAsShippedNote(nameFoundTwice)])
                ],
                bottles: [
                    Bottle(
                        name: "D3DMetal", path: bottleRoot.appending(path: "D3DMetal"), runner: .crossover,
                        backend: .d3dmetal, identity: .notSet),
                    Bottle(
                        name: "DXMT", path: bottleRoot.appending(path: "DXMT"), runner: .crossover,
                        backend: .dxmt, identity: .notSet, mirrorParts: dxmtBottleParts(copier: nil),
                        nvidiaExtension: true),
                ]
            )
        case .nvapiNoCard:
            // The engine's DXMT view of v0.72 adds this note, as it does on
            // the real 26.3.
            return Set(
                runners: [
                    Runner(
                        kind: .crossover, name: "CrossOver", path: crossOver, version: "26.3.0.39832",
                        wineVersion: "11.0", wine: .original, gptk: .stock(version: "3.0"),
                        gptkFolders: [GPTKFolder(name: "apple_gptk", version: "3.0")],
                        dxmt: .stock(version: "v0.72"), dxmtNotes: [BackendEngine.nvapiNoCardNote])
                ],
                bottles: [])
        }
    }

    /// Why the engine does not know a Wine build's winemac.so, made up in
    /// its words.
    static let unknownWine = "GPU identity: the bytes at 0x2a4f10 are neither the original nor a known patch"

    /// What the sample's engine says when DXMT's builds cannot be listed.
    static let offlineListing = "GitHub could not be reached: the Internet connection appears to be offline."
    static let offlineCheck = "The Internet connection appears to be offline."

    /// What the sample's engine says when a check of the disk fails.
    static let checkFailure = "/Applications could not be read: Operation not permitted."

    /// A Yaagl edition outside the folder Cuvee looks in, for adding by
    /// hand: the sample's listing never returns it.
    static let handPickedEdition = home.appending(path: "Games/Yaagl Elsewhere", directoryHint: .isDirectory)

    /// How many progress reports a sample download makes.
    static let downloadParts = 8

    /// What the sample's Apple sets again on every call: the account cookie,
    /// with a new value and date. Every other cookie comes back as handed in.
    static let renewedAccountValue = "sample-renewed-account"
    /// Counted from when the tests run, so a test on the real clock sees
    /// the renewed cookie live whatever day it runs on.
    static let renewedUntil = Date.now.addingTimeInterval(SampleWorld.renewedLifetime)

    /// The session's cookies as the sample engine holds them after a listing.
    static func returned(_ session: AppleSession) -> [ReturnedCookie] {
        session.cookies.map { cookie in
            cookie.name == AppleSession.accountCookieName
                ? ReturnedCookie(
                    name: cookie.name, value: renewedAccountValue, domain: cookie.domain, path: cookie.path,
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
    static func returnedAfterDownload(_ session: AppleSession) -> [ReturnedCookie] {
        returned(session) + [
            ReturnedCookie(
                name: downloadAuth, value: "sample-download-auth", domain: "apple.com",
                expires: renewedUntil.addingTimeInterval(downloadAuthLifetime), httpOnly: false)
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
    /// The engine's note on a file done again from scratch that ends byte
    /// for byte as it was, which it reports unchanged.
    static let redone = "Written again from scratch; nothing differs."
    /// The engine's step while it reads the signing key, which macOS may
    /// hold until the user answers its Keychain prompt.
    /// The engine's sentence for a runner found running.
    static func isRunning(_ name: String) -> String {
        "\(name) is running. Quit it, including any running bottles, and try again."
    }

    static let keychainStep = "Waiting for the Keychain to open Cuvee's signing key"
    static let noOriginalKept =
        "No original of CrossOver's GPTK was kept, because another tool had replaced it first. "
        + "Reinstall CrossOver to get it back."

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

    /// What each sample DXMT build downloads: the size the sample's
    /// download runs to.
    private static let archiveSize = UInt64(PreviewEngine.dxmtArchiveSize)

    static let dxmtBuilds: [DXMTBuild] = [
        DXMTBuild(
            source: .release(tag: "v0.80"), date: date("2026-04-23"),
            commit: "589adb70c4e2f1a3b5d6978801f2e3c4d5a6b7c8", subject: "DXMT v0.80", carriesD3D12: nil,
            downloadSize: archiveSize),
        DXMTBuild(
            source: .release(tag: "v0.74"), date: date("2026-02-10"),
            commit: "cc59982e7d1b0a4f3c6e5d8b9a7f0c1e2d3b4a5f", subject: "DXMT v0.74", carriesD3D12: nil,
            downloadSize: archiveSize),
        DXMTBuild(
            source: .release(tag: "v0.71"), date: date("2025-12-02"),
            commit: "71c0de4b8a9f7e6d5c3b2a1f0e9d8c7b6a5f4e3d", subject: "DXMT v0.71", carriesD3D12: nil,
            downloadSize: archiveSize),
        DXMTBuild(
            source: .commit(sha: "f0f9000c3a41d2be97f0e8a6d1c5b4a3e2f10987"), date: date("2026-11-30"),
            subject: "d3d11: handle typeless depth formats in CopyResource", carriesD3D12: true,
            downloadSize: archiveSize),
        DXMTBuild(
            source: .commit(sha: "9b2e41a7d0c3f5e6b8a9c1d2e3f405162738495a"), date: date("2026-11-27"),
            subject: "winemetal: fix leak of command buffers on device loss", carriesD3D12: true,
            downloadSize: archiveSize),
        DXMTBuild(
            source: .commit(sha: "c47d8e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d"), date: date("2026-11-24"),
            subject: "nvext: report driver version from NVAPI query", carriesD3D12: false,
            downloadSize: archiveSize),
    ]

    private static func date(_ day: String) -> Date {
        (try? Date(day, strategy: .iso8601.year().month().day())) ?? .distantPast
    }
}

extension PreviewEngine: SampleRunnerSwitch, GrantsAppManagement {
    /// Opens or quits the sample's CrossOver Preview.
    public func setLiveRunnerRunning(_ running: Bool) async -> URL? {
        setRunning(running, Sample.crossOverPreview)
        return Sample.crossOverPreview
    }
}

extension PreviewEngine {
    /// Fails every later job's work on `target`, as a file that became
    /// unwritable.
    func startFailing(_ target: URL) {
        failing.insert(target)
    }

    /// Makes the runner at `path` hold `gptk`, as if changed outside Cuvee.
    func setGPTK(_ gptk: ComponentState, of path: URL) {
        guard let index = runners.firstIndex(where: { $0.path == path }) else { return }
        runners[index].gptk = gptk
    }
}

extension AppModel {
    /// The runner at `path`, whose page a bottle's row is looked at on.
    func page(_ path: URL) -> Runner? {
        runners.first { $0.path == path }
    }
}
