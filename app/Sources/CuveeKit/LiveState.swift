import Foundation

/// Something on the Mac that may have changed what the window shows.
public enum LiveEvent: Sendable, Equatable {
    /// An app opened, by its bundle.
    case launched(URL)
    /// An app quit, by its bundle.
    case quit(URL)
    /// Files or folders changed, as FSEvents reports them.
    case filesChanged([URL])
    /// The Mac woke from sleep.
    case woke
    /// The Mac went offline, or came back online.
    case network(online: Bool)
    /// Cuvee came to the front.
    case becameActive
    /// The window became visible, or stopped being visible.
    case visible(Bool)
}

/// Where the events come from: macOS in the app, a fake in tests and in
/// the sample's `--sample-live`.
@MainActor
public protocol LiveEventSource: AnyObject {
    /// Every event, in order, for as long as the window is open.
    var events: AsyncStream<LiveEvent> { get }
    /// Watches these folders for changes from now on, in place of the ones
    /// before: `deep` with everything under them, `shallow` for what is
    /// added to them or taken away.
    func watch(deep: Set<URL>, shallow: Set<URL>)
}

/// Runs work later, on the main actor: a task that sleeps in the app, one
/// a test runs when it chooses.
@MainActor
public protocol LiveScheduler: AnyObject {
    func after(_ delay: Duration, _ work: @escaping @MainActor () async -> Void)
}

/// Sleeps, then works.
@MainActor
public final class TaskScheduler: LiveScheduler {
    public init() {}

    public func after(_ delay: Duration, _ work: @escaping @MainActor () async -> Void) {
        Task { @MainActor in
            try? await Task.sleep(for: delay)
            await work()
        }
    }
}

/// Keeps the window's state current while it is open: each event becomes
/// the smallest re-read through the engine that covers it.
///
/// - An app opening or quitting reads whether runners run, at once and
///   again shortly after, since Wine's processes trail the app.
/// - While the window is visible and a change is queued, a runner runs or
///   leftover processes are listed, whether runners run is read every few
///   seconds; the leftovers with it.
/// - A changed file re-reads the runner or bottle it belongs to, when it is
///   one the engine reads for state; others are ignored. A bottle's files,
///   and a Yaagl prefix's, change all the time while a game runs, so they
///   are read once the runner stops.
/// - A runner or bottle appearing or going, a wake from sleep, and coming
///   to the front read the lists again; coming to the front at most once a
///   ``Timing/relistOnActive``.
/// - CrossOver's preferences changing asks it again where its bottles are;
///   when the folder moved, the bottles are listed from the new one and it
///   is watched in place of the old.
/// - The network going and coming tells the GPTK and DXMT lists.
///
/// During a run the run's own targets and Cuvee's folder are not read: the
/// run reads the disk again when it ends.
@MainActor
public final class LiveState {
    /// How long each kind of wait is.
    public struct Timing: Sendable {
        /// Changed files are gathered this long before they are read.
        public var files: Duration = .milliseconds(500)
        /// A runner or bottle appearing or going is read after this.
        public var relist: Duration = .seconds(1)
        /// CrossOver's preferences are read this long after they change:
        /// macOS writes them a little after CrossOver sets them, at times in
        /// several steps.
        public var preferences: Duration = .seconds(1)
        /// Whether runners run is read again this long after an app opened
        /// or quit, once Wine's processes have started or ended.
        public var afterApp: Duration = .milliseconds(1500)
        /// Between two reads of whether runners run, while one is wanted.
        public var poll: Duration = .seconds(3)
        /// Coming to the front reads the lists again at most this often.
        public var relistOnActive: Duration = .seconds(30)
        /// Coming to the front asks Apple about the session at most this
        /// often.
        public var appleCheck: Duration = .seconds(300)
        /// Coming to the front fetches DXMT's builds again once the last
        /// fetch is older than this.
        public var lists: Duration = .seconds(3600)

        public init() {}
    }

    private let model: AppModel
    private let source: LiveEventSource
    private let scheduler: LiveScheduler
    private let timing: Timing
    private let now: () -> ContinuousClock.Instant
    private var places: Places?

    private var visible = true
    private var pollScheduled = false
    private var runningInFlight = false
    private var runningAgain = false

    private var pendingRunners: Set<URL> = []
    private var pendingBottles: Set<URL> = []
    private var pendingRelist = false
    private var filesScheduled = false
    private var relistScheduled = false
    private var bottleFolderScheduled = false
    /// Bottles, and Yaagl folders by their prefix, whose files changed
    /// while their runner ran: read once it stops.
    private var heldBottles: Set<URL> = []
    private var heldPrefixes: Set<URL> = []

    private var lastActiveRelist: ContinuousClock.Instant?
    private var lastAppleCheck: ContinuousClock.Instant?
    private var listsFetched: ContinuousClock.Instant?

    public init(
        model: AppModel, source: LiveEventSource, scheduler: LiveScheduler = TaskScheduler(),
        timing: Timing = Timing(), now: @escaping () -> ContinuousClock.Instant = { .now }
    ) {
        self.model = model
        self.source = source
        self.scheduler = scheduler
        self.timing = timing
        self.now = now
    }

    /// Handles every event until the source ends. Call once the window's
    /// first check of the disk is done.
    public func run() async {
        await start()
        for await event in source.events {
            await handle(event)
        }
    }

    /// Learns the engine's folders and watches them; the window's check of
    /// the disk has just read everything, lists included.
    func start() async {
        places = await model.engine.places()
        listsFetched = now()
        lastAppleCheck = now()
        lastActiveRelist = now()
        watchAgain()
        schedulePoll()
    }

    /// Acts on one event.
    public func handle(_ event: LiveEvent) async {
        switch event {
        case .launched(let app), .quit(let app):
            guard isRunnerApp(app) else { return }
            await readRunning()
            scheduler.after(timing.afterApp) { [weak self] in await self?.readRunning() }
        case .filesChanged(let paths):
            gather(paths)
        case .woke:
            await readRunning()
            await relistNow()
        case .network(let online):
            await model.networkChanged(online: online)
            if online { listsFetched = now() }
        case .becameActive:
            await becameActive()
        case .visible(let isVisible):
            visible = isVisible
            schedulePoll()
        }
    }

    // MARK: - Running state

    /// Whether the app at `app` is a runner's own or a Yaagl launcher.
    private func isRunnerApp(_ app: URL) -> Bool {
        let name = app.lastPathComponent
        return model.runners.contains { runner in
            switch runner.kind {
            case .crossover: runner.path.standardizedFileURL == app.standardizedFileURL
            case .yaagl: name == "\(runner.name).app"
            }
        }
    }

    /// Reads whether runners run, one read at a time; one asked for while
    /// another goes follows it. Changes held for a runner that stopped are
    /// read then.
    func readRunning() async {
        guard !runningInFlight else {
            runningAgain = true
            return
        }
        runningInFlight = true
        repeat {
            runningAgain = false
            let stopped = await model.rereadRunning()
            if !stopped.isEmpty { await readHeld(after: stopped) }
        } while runningAgain
        runningInFlight = false
        schedulePoll()
    }

    /// True while whether runners run is worth reading every few seconds.
    var wantsPoll: Bool {
        visible
            && (model.tickedCount > 0 || model.runners.contains(where: \.isRunning)
                || !model.leftoverProcesses.isEmpty)
    }

    private func schedulePoll() {
        guard wantsPoll, !pollScheduled else { return }
        pollScheduled = true
        scheduler.after(timing.poll) { [weak self] in
            guard let self else { return }
            pollScheduled = false
            guard wantsPoll else { return }
            await readRunning()
        }
    }

    // MARK: - Files

    private func gather(_ paths: [URL]) {
        let map = LiveMap(runners: model.runners, bottles: model.bottles, places: places)
        let running = model.run.isRunning
        let runTargets = Set(model.runTargets.map(\.standardizedFileURL))
        for path in paths {
            guard let target = map.target(of: path) else { continue }
            // A run's own writes: the run reads the disk again when it ends.
            if running, target.isWrittenByRuns(runTargets) { continue }
            switch target {
            case .runner(let runner): pendingRunners.insert(runner)
            case .bottle(let bottle):
                if model.runners.contains(where: { $0.kind == .crossover && $0.isRunning }) {
                    heldBottles.insert(bottle)
                } else {
                    pendingBottles.insert(bottle)
                }
            case .prefix(let runner):
                if model.runners.contains(where: { $0.path == runner && $0.isRunning }) {
                    heldPrefixes.insert(runner)
                } else {
                    pendingRunners.insert(runner)
                }
            case .relist, .keep:
                pendingRelist = true
            case .bottleFolder:
                scheduleBottleFolder()
            }
        }
        if !pendingRunners.isEmpty || !pendingBottles.isEmpty, !filesScheduled {
            filesScheduled = true
            scheduler.after(timing.files) { [weak self] in await self?.readFiles() }
        }
        if pendingRelist, !relistScheduled {
            relistScheduled = true
            scheduler.after(timing.relist) { [weak self] in await self?.relistPending() }
        }
    }

    /// Reads each runner and bottle whose files changed, once each. During
    /// a run or a full check they wait for it to end.
    private func readFiles() async {
        filesScheduled = false
        guard model.canReadAgain else {
            filesScheduled = true
            scheduler.after(timing.files) { [weak self] in await self?.readFiles() }
            return
        }
        let runners = pendingRunners
        let bottles = pendingBottles
        pendingRunners = []
        pendingBottles = []
        for runner in runners { await model.reread(runner: runner) }
        for bottle in bottles { await model.reread(bottle: bottle) }
        watchAgain()
    }

    private func relistPending() async {
        relistScheduled = false
        guard model.canReadAgain else {
            relistScheduled = true
            scheduler.after(timing.relist) { [weak self] in await self?.relistPending() }
            return
        }
        pendingRelist = false
        await relistNow()
    }

    private func scheduleBottleFolder() {
        guard !bottleFolderScheduled else { return }
        bottleFolderScheduled = true
        scheduler.after(timing.preferences) { [weak self] in await self?.readBottleFolder() }
    }

    /// Asks CrossOver again where its bottles are. When the folder moved,
    /// lists the bottles from there and watches it in place of the old one.
    /// During a run or a full check it waits for it to end.
    private func readBottleFolder() async {
        bottleFolderScheduled = false
        guard model.canReadAgain else {
            scheduleBottleFolder()
            return
        }
        guard await model.engine.rereadBottleFolder() else { return }
        places = await model.engine.places()
        await relistNow()
    }

    private func relistNow() async {
        await model.relist()
        watchAgain()
        schedulePoll()
    }

    /// Reads what changed while the runners in `stopped` ran: their
    /// prefixes, and the bottles once no CrossOver runs.
    private func readHeld(after stopped: Set<URL>) async {
        for runner in heldPrefixes.intersection(stopped) {
            heldPrefixes.remove(runner)
            await model.reread(runner: runner)
        }
        guard !model.runners.contains(where: { $0.kind == .crossover && $0.isRunning }) else { return }
        let bottles = heldBottles
        heldBottles = []
        for bottle in bottles { await model.reread(bottle: bottle) }
    }

    private func watchAgain() {
        let map = LiveMap(runners: model.runners, bottles: model.bottles, places: places)
        source.watch(deep: map.deepRoots, shallow: map.shallowRoots)
    }

    // MARK: - Coming to the front

    private func becameActive() async {
        await model.becameActive()
        await readRunning()
        let now = now()
        if lastActiveRelist.map({ now - $0 >= timing.relistOnActive }) ?? true {
            lastActiveRelist = now
            await relistNow()
        }
        if lastAppleCheck.map({ now - $0 >= timing.appleCheck }) ?? true {
            lastAppleCheck = now
            await model.checkAppleSession()
        }
        if listsFetched.map({ now - $0 >= timing.lists }) ?? true {
            listsFetched = now
            await model.fetchDXMTBuildsAgain()
        }
    }
}

/// Which runner or bottle a changed path belongs to, when it is a file the
/// engine reads for state, and which folders to watch.
struct LiveMap {
    enum Target: Equatable {
        /// A file of the runner itself: its patched binaries, its library
        /// folders, its version.
        case runner(URL)
        /// A file of a bottle the engine reads: its settings, its user.reg
        /// (trusted roots) or a DLL Cuvee copies into its system32.
        case bottle(URL)
        /// A file of a Yaagl folder's prefix or settings that its Wine and
        /// launcher write while they run: read once it stops.
        case prefix(URL)
        /// A runner or bottle appeared or went.
        case relist
        /// Something in Cuvee's own folder: kept originals or downloads.
        case keep
        /// CrossOver's preferences, which say where its bottles are.
        case bottleFolder

        /// True for a target a run writes: one of `runTargets`, or Cuvee's
        /// own folder.
        func isWrittenByRuns(_ runTargets: Set<URL>) -> Bool {
            switch self {
            case .runner(let url), .bottle(let url), .prefix(let url): runTargets.contains(url.standardizedFileURL)
            case .keep: true
            case .relist, .bottleFolder: false
            }
        }
    }

    let runners: [Runner]
    let bottles: [Bottle]
    let places: Places?

    /// The bottle files the engine reads, relative to the bottle.
    static let bottleFiles: Set<String> = [
        "cxbottle.conf", "user.reg",
        "drive_c/windows/system32/nvapi64.dll", "drive_c/windows/system32/nvngx.dll",
    ]
    /// The parts of a CrossOver bundle the engine reads.
    static let crossOverInfo = "Contents/Info.plist"
    static let crossOverLibraries = [
        "Contents/SharedSupport/CrossOver/lib/", "Contents/SharedSupport/CrossOver/lib64/",
    ]
    /// The folders of a Yaagl folder the engine reads, which nothing writes
    /// while it runs.
    static let yaaglFolders: Set<String> = ["wine", "dxmt", ".storage"]
    /// The files of a Yaagl folder its Wine or launcher write while they
    /// run.
    static let yaaglPrefixFiles: Set<String> = ["dxmt.conf", "wineprefix/user.reg"]

    func target(of changed: URL) -> Target? {
        let path = Self.path(changed)
        if let places {
            if path == Self.path(places.crossOverPreferences) { return .bottleFolder }
            if Self.relative(path, under: Self.path(places.keepRoot)) != nil { return .keep }
            let shallow = (places.applications + [places.applicationSupport]).map(Self.path)
            if shallow.contains(path) { return .relist }
        }
        for runner in runners {
            let root = Self.path(runner.path)
            if path == root || path == Self.path(runner.path.deletingLastPathComponent()) { return .relist }
            guard let inside = Self.relative(path, under: root) else { continue }
            switch runner.kind {
            case .crossover:
                if inside == Self.crossOverInfo || Self.crossOverLibraries.contains(where: inside.hasPrefix) {
                    return .runner(runner.path)
                }
            case .yaagl:
                if Self.yaaglPrefixFiles.contains(inside) { return .prefix(runner.path) }
                if let first = inside.split(separator: "/").first, Self.yaaglFolders.contains(String(first)) {
                    return .runner(runner.path)
                }
            }
            return nil
        }
        for bottle in bottles {
            let root = Self.path(bottle.path)
            if path == root { return .relist }
            guard let inside = Self.relative(path, under: root) else { continue }
            return Self.bottleFiles.contains(inside) ? .bottle(bottle.path) : nil
        }
        // A bottle CrossOver created or removed: the folder itself, or its
        // settings file appearing.
        if let places, let inside = Self.relative(path, under: Self.path(places.bottleDir)) {
            let parts = inside.split(separator: "/")
            if parts.count == 1 || (parts.count == 2 && parts[1] == "cxbottle.conf") { return .relist }
        }
        return nil
    }

    /// Folders watched with everything under them: each runner, the bottle
    /// folder, Cuvee's own, and the folder of CrossOver's preferences, which
    /// macOS replaces by renaming a new file onto it.
    var deepRoots: Set<URL> {
        var roots = Set(runners.map(\.path.standardizedFileURL))
        if let places {
            roots.insert(places.bottleDir.standardizedFileURL)
            roots.insert(places.keepRoot.standardizedFileURL)
            roots.insert(places.crossOverPreferences.deletingLastPathComponent().standardizedFileURL)
        }
        return roots
    }

    /// Folders watched for what is added or taken away: where CrossOver and
    /// Yaagl are found, and the folder of each runner added by hand.
    var shallowRoots: Set<URL> {
        var roots = Set(runners.map { $0.path.deletingLastPathComponent().standardizedFileURL })
        if let places {
            roots.formUnion(places.applications.map(\.standardizedFileURL))
            roots.insert(places.applicationSupport.standardizedFileURL)
        }
        return roots
    }

    /// The path without a trailing slash.
    static func path(_ url: URL) -> String {
        let path = url.standardizedFileURL.path(percentEncoded: false)
        return path.count > 1 && path.hasSuffix("/") ? String(path.dropLast()) : path
    }

    /// `path` relative to `root`, when it is under it.
    static func relative(_ path: String, under root: String) -> String? {
        guard path.hasPrefix(root + "/") else { return nil }
        return String(path.dropFirst(root.count + 1))
    }
}

/// What `--sample-live` opens and quits: the sample's CrossOver Preview.
public protocol SampleRunnerSwitch: Sendable {
    /// Opens or quits the sample's CrossOver Preview, as the user would,
    /// and returns where it is; nil when the sample has none.
    func setLiveRunnerRunning(_ running: Bool) async -> URL?
}

extension SampleWorld: SampleRunnerSwitch {}

/// The sample's own events for `--sample-live`: its CrossOver Preview opens
/// and quits every ``period``, as a user would, with the launch and quit
/// macOS sends for it. The events of `inner`, macOS's own, come through as
/// they are.
@MainActor
public final class SampleLiveEvents: LiveEventSource {
    /// Long enough to look at the page each way.
    public static let period: Duration = .seconds(8)

    public let events: AsyncStream<LiveEvent>
    private let continuation: AsyncStream<LiveEvent>.Continuation
    private let engine: any SampleRunnerSwitch
    private let inner: LiveEventSource?
    private let scheduler: LiveScheduler
    private let period: Duration

    public init(
        engine: any SampleRunnerSwitch, inner: LiveEventSource?, scheduler: LiveScheduler = TaskScheduler(),
        period: Duration = SampleLiveEvents.period
    ) {
        (events, continuation) = AsyncStream.makeStream(bufferingPolicy: .unbounded)
        self.engine = engine
        self.inner = inner
        self.scheduler = scheduler
        self.period = period
        if let inner {
            let send = continuation
            Task { @MainActor in
                for await event in inner.events { send.yield(event) }
            }
        }
        toggle(opening: true)
    }

    public func watch(deep: Set<URL>, shallow: Set<URL>) {
        inner?.watch(deep: deep, shallow: shallow)
    }

    /// After ``period``, opens or quits CrossOver Preview, then the other.
    private func toggle(opening: Bool) {
        scheduler.after(period) { [weak self] in
            guard let self else { return }
            if let app = await engine.setLiveRunnerRunning(opening) {
                continuation.yield(opening ? .launched(app) : .quit(app))
            }
            toggle(opening: !opening)
        }
    }
}
