import Foundation
import Observation

/// The groups of patches the window offers: three component rows, and
/// the Fixes and features row's switches, which hide WINELOADER, start
/// launcher apps with the bottle's variables, fill in the CPU features
/// Rosetta lacks, fix in-game videos, keep more compiled shaders and
/// fix ray tracing crashes, and queue and report as a row does.
public enum PatchSection: String, Sendable, Hashable, CaseIterable {
    case wine
    case gptk
    case dxmt
    case wineloader
    case launcherEnv
    case cpuFeatures
    case videoDecoder
    case shaderCache
    case rayTracing
    case frameGeneration
    /// The switch under multi frame generation that paces its frames.
    case framePacing

    /// The section's name, as its rows and the log say it.
    public var title: String {
        switch self {
        case .wine: "GPU identity"
        case .gptk: "Game Porting Toolkit"
        case .dxmt: "DXMT"
        case .wineloader: "Hide WINELOADER from games"
        case .launcherEnv: "Start launcher apps with the bottle's variables"
        case .cpuFeatures: "Fill in CPU features Rosetta lacks"
        case .videoDecoder: "Fix in-game videos"
        case .shaderCache: "Keep more compiled shaders"
        case .rayTracing: "Fix ray tracing crashes"
        case .frameGeneration: "Multi frame generation"
        case .framePacing: "Pace frames to the display"
        }
    }

    /// The build a bottle's row in this section copies from a CrossOver;
    /// nil for a section whose bottle rows copy nothing.
    public var copier: DLLCopier? {
        switch self {
        case .gptk: .gptk
        case .dxmt: .dxmt
        case .wine, .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            nil
        }
    }
}

/// A value fetched from the engine, with the states on the way to it.
public enum Loadable<Value: Sendable>: Sendable {
    case idle
    case loading
    case loaded(Value)
    case failed(String)

    public var value: Value? {
        if case .loaded(let value) = self { return value }
        return nil
    }

    public var isLoading: Bool {
        if case .loading = self { return true }
        return false
    }

    public var failure: String? {
        if case .failed(let message) = self { return message }
        return nil
    }
}

/// The GPTK downloads Apple offers the signed-in Apple ID, as far as the
/// app knows. The messages are the engine's own sentences.
public enum GPTKListing: Sendable, Equatable {
    /// Not asked: nobody is signed in.
    case idle
    case loading
    /// Newest first, as the engine orders them.
    case loaded([GPTKVersion])
    /// Apple no longer accepts the session; signing in again lists them.
    case signInNeeded(String)
    /// Apple lists the toolkit for this Apple ID, with no file to download.
    case notEntitled(String)
    /// Apple lists no toolkit at all.
    case noneListed(String)
    /// Anything else: an unexpected listing, a network failure.
    case failed(String)

    public var value: [GPTKVersion]? {
        if case .loaded(let versions) = self { return versions }
        return nil
    }
}

/// Whether a row can be ticked, and if not, why. A ticked row is queued for
/// what it makes: its change, an update, or the same again. Its switch ticks
/// it, as do a pick, the buttons beside it and the switch for everything.
public enum Eligibility: Sendable, Equatable {
    case available
    /// Holds something other than its pickers ask for: a version or card
    /// other than the one chosen. The phrase says what the change does, as
    /// the row says it once queued: "Queued to <phrase>."
    case change(String)
    /// Already in the state the patch would produce, as the sentence says.
    /// It can still be ticked: Apply then does the work again from scratch,
    /// keeping the vendor's original as it was.
    case redo(String)
    /// Cannot be patched, with the reason shown beside the row.
    case unavailable(String)
    /// Works as it is and nothing here changes it, as an Arm bottle that
    /// keeps CrossOver's own DXMT: no failure, so the row says it as its
    /// state, with the way to change it.
    case keeps(String)

    /// True when the row can be ticked.
    public var canTick: Bool {
        switch self {
        case .available, .change, .redo: true
        case .unavailable, .keeps: false
        }
    }

    /// True when ticking the row changes what is on disk, rather than
    /// doing again what is already there.
    public var changesDisk: Bool {
        switch self {
        case .available, .change: true
        case .redo, .unavailable, .keeps: false
        }
    }
}

/// One line of the log the user can open.
public struct LogLine: Identifiable, Sendable, Equatable {
    public let id: Int
    public let time: Date
    public let text: String
}

/// Where a result belongs: one row of one section. A bottle's DXMT row is
/// one per CrossOver page, since each page's CrossOver fills it with its own
/// DXMT: `page` names that CrossOver, and is nil for every other row.
public struct ResultKey: Sendable, Hashable {
    public let section: PatchSection
    public let target: URL
    public let page: URL?

    public init(_ section: PatchSection, _ target: URL, page: URL? = nil) {
        self.section = section
        self.target = target
        self.page = page
    }
}

/// A download that is running, with the section and the targets of the job
/// it fetches for, so the bar shows under that job's row and no other.
public struct RunningDownload: Sendable, Equatable {
    public let section: PatchSection
    /// The job's targets, runners first.
    public let targets: [URL]
    public let progress: DownloadProgress
}

/// The licence of a GPTK build the window asks the user to agree to.
public struct GPTKLicenceQuestion: Sendable, Equatable {
    public let version: GPTKVersion
    /// The image's SHA-256, which agreeing names.
    public let build: String
    /// The licence as an RTF document.
    public let rtf: Data
}

/// One bottle as one CrossOver runs it. Every CrossOver runs every bottle,
/// and each tells games what its own Wine and backends do, so a bottle has
/// a reading per CrossOver page.
public struct BottleReading: Sendable, Hashable {
    public let runner: URL
    public let bottle: URL

    public init(runner: URL, bottle: URL) {
        self.runner = runner
        self.bottle = bottle
    }
}

extension Outcome {
    /// How much it tells of a bottle, among the outcomes of its rows: most
    /// where something is still to do, then where something changed.
    fileprivate var weight: Int {
        switch self {
        case .unchanged: 0
        case .refused: 1
        case .done: 2
        case .cancelled: 3
        case .partlyDone: 4
        case .failed: 5
        }
    }
}

/// How many rows or bottles of a run ended which way.
public struct Count: Sendable, Equatable {
    /// Patched, installed or restored: different from before.
    public var changed = 0
    /// Already as wanted; nothing written.
    public var unchanged = 0
    /// Some parts changed and some were left alone.
    public var partlyDone = 0
    /// Left alone on purpose by the engine.
    public var refused = 0
    public var failed = 0
    /// Not reached because the run was cancelled; still to do.
    public var cancelled = 0

    public init(
        changed: Int = 0, unchanged: Int = 0, partlyDone: Int = 0, refused: Int = 0, failed: Int = 0, cancelled: Int = 0
    ) {
        self.changed = changed
        self.unchanged = unchanged
        self.partlyDone = partlyDone
        self.refused = refused
        self.failed = failed
        self.cancelled = cancelled
    }

    mutating func count(_ outcome: Outcome) {
        switch outcome {
        case .done: changed += 1
        case .unchanged: unchanged += 1
        case .partlyDone: partlyDone += 1
        case .refused: refused += 1
        case .failed: failed += 1
        case .cancelled: cancelled += 1
        }
    }

    /// Counts one bottle whose rows ended as `outcomes`, as the outcome that
    /// tells the most of it.
    mutating func count(bottle outcomes: [Outcome]) {
        if let telling = outcomes.max(by: { $0.weight < $1.weight }) { count(telling) }
    }

    var isClean: Bool { partlyDone == 0 && refused == 0 && failed == 0 && cancelled == 0 }

    /// "2 changed, 1 failed": only what happened.
    var parts: [String] {
        [
            (changed, "changed"), (partlyDone, "partly done"), (unchanged, "already done"),
            (refused, "left alone"), (failed, "failed"), (cancelled, "cancelled"),
        ]
        .filter { $0.0 > 0 }
        .map { "\($0.0) \($0.1)" }
    }
}

/// How a run ended: each of the runners' components, and apart from them
/// each bottle once, since one change to a runner can reach several bottles
/// and several rows of each.
public struct Tally: Sendable, Equatable {
    public var runners = Count()
    public var bottles = Count()

    public init(runners: Count = Count(), bottles: Count = Count()) {
        self.runners = runners
        self.bottles = bottles
    }

    /// A run of runners alone.
    public init(
        changed: Int = 0, unchanged: Int = 0, partlyDone: Int = 0, refused: Int = 0, failed: Int = 0, cancelled: Int = 0
    ) {
        self.init(
            runners: Count(
                changed: changed, unchanged: unchanged, partlyDone: partlyDone, refused: refused, failed: failed,
                cancelled: cancelled))
    }

    public var changed: Int { runners.changed + bottles.changed }
    public var unchanged: Int { runners.unchanged + bottles.unchanged }
    public var partlyDone: Int { runners.partlyDone + bottles.partlyDone }
    public var refused: Int { runners.refused + bottles.refused }
    public var failed: Int { runners.failed + bottles.failed }
    public var cancelled: Int { runners.cancelled + bottles.cancelled }

    /// True when every row ended as asked or was already so.
    public var isClean: Bool { runners.isClean && bottles.isClean }

    /// "1 changed, 1 failed; bottles: 2 already done": only what happened,
    /// nothing that did not change counted as changed, and the bottles a
    /// change reached named as bottles.
    public var summary: String {
        let runners = runners.parts.joined(separator: ", ")
        let bottles = bottles.parts.joined(separator: ", ")
        switch (runners.isEmpty, bottles.isEmpty) {
        case (true, true): return "Nothing to do"
        case (false, true): return runners
        case (true, false): return "Bottles: \(bottles)"
        case (false, false): return "\(runners); bottles: \(bottles)"
        }
    }
}

/// What the window shows while and after jobs run.
public enum RunState: Sendable, Equatable {
    case idle
    /// The engine reports steps, not how far along it is, so there is no
    /// fraction to show.
    case running(step: String)
    case finished(Tally)

    public var isRunning: Bool {
        if case .running = self { return true }
        return false
    }
}

/// The app's whole state: what the engine found, what the user ticked, and
/// what is running. It lives on the main actor; every engine call is awaited,
/// so the engine's work never runs on the main thread, and the events it
/// sends from its own thread reach this model through the job's stream.
@MainActor
@Observable
public final class AppModel {
    public let engine: any PatchEngine
    let sessionStore: any SessionStore
    /// Opens System Settings for a permission Cuvee cannot ask for itself.
    private let settings: any SettingsOpener
    /// True when the engine answers with sample data, which the window must
    /// say plainly.
    public let isSampleData: Bool

    public private(set) var detection: Loadable<Void> = .idle
    /// When the engine last listed what is installed; nil before the first
    /// check that succeeded. After a failed check the pages show what this
    /// one found, and say so.
    public private(set) var lastCheck: Date?
    /// The folders the engine read at the last check; nil before one, or
    /// for an engine that reads none.
    public private(set) var places: Places?
    /// Why Cuvee's library in front of D3DMetal did nothing on this Mac at the
    /// last check; nil where it works, and before one.
    public private(set) var libraryHold: LibraryHold?
    public internal(set) var runners: [Runner] = []
    public internal(set) var bottles: [Bottle] = []

    public var selection: [PatchSection: Set<URL>] = [:] {
        // A page belongs to a bottle's tick and goes with it, as a switch's
        // choice does with its runner's.
        // A row ticked is not turned off any more, whoever ticked it.
        didSet {
            switchChoices = switchChoices.filter { selection[$0.key.section, default: []].contains($0.key.target) }
            rowsTurnedOff = rowsTurnedOff.filter { !selection[$0.section, default: []].contains($0.target) }
            for section in Self.pagedSections {
                let ticked = selection[section, default: []]
                bottlePages[section] = bottlePages[section]?.filter { ticked.contains($0.key) }
            }
        }
    }
    /// For each section of ``pagedSections``, the CrossOver page each
    /// bottle ticked there was ticked on, whose build Apply copies into it.
    /// Every CrossOver runs the same bottles, so the tick is that page's:
    /// one page at a time, as a bottle holds one copy. See BottlePages.swift.
    var bottlePages: [PatchSection: [URL: URL]] = [:]
    /// The rows a pick ticked rather than the user, each with the picks as
    /// they stood before it: picks that go back there, or to what is on
    /// disk, untick it. A tick the user makes or takes away is theirs.
    var pickTicks: [ResultKey: PickState] = [:]
    /// The pages whose switch for everything was turned on, until a row of
    /// theirs is taken back by hand or Apply runs. See EverythingSwitch.swift.
    @ObservationIgnored var pagesTurnedOn: Set<URL> = []
    /// The pages queued to have everything Cuvee changed put back. See
    /// PutBack.swift.
    var pagesPutBack: Set<URL> = []
    /// The rows queued to go back to what their vendor ships, a bottle's with
    /// the page it was turned off on. See RowSwitches.swift.
    var rowsTurnedOff: Set<ResultKey> = []

    /// The kept session once the Keychain has given it back; nil before
    /// then, as when signed out. ``sessionCheck`` tells the two apart.
    public private(set) var appleSession: AppleSession?
    /// Where the read of the kept session stands; see ``SessionCheck``.
    public private(set) var sessionCheck: SessionCheck = .checking
    /// The read of the kept session, started at launch.
    var sessionLoad: Task<Void, Never>?
    public internal(set) var gptkVersions: GPTKListing = .idle
    /// True while the window should show Apple's sign-in sheet: the user
    /// asked for it, or Apple ended the session in the middle of a call.
    public private(set) var isSignInRequested = false
    /// The call to make again once the user has signed in, when Apple ended
    /// the session in the middle of it. Made once only, so a session Apple
    /// keeps refusing never brings the sheet back by itself.
    private var retryAfterSignIn: Retry?

    private enum Retry {
        case listing
        /// Every GPTK install a sign-in stopped, in the order they ran: one
        /// Apply makes one per version.
        case installs([GPTKInstall])
    }

    /// A GPTK install to make again after a sign-in.
    private struct GPTKInstall {
        let version: GPTKVersion
        let runners: [URL]
        let bottles: [URL]
        /// The CrossOver the bottles take GPTK from.
        let source: URL?
    }

    let termsStore: any TermsStore
    /// True until the user has agreed to Cuvee's own terms as they are now.
    /// The window shows no page before that.
    public private(set) var isAskingForTerms: Bool
    let cardStore: any CardStore
    /// The card picked for each runner that has one other than the default,
    /// by path; kept in ``cardStore``.
    public internal(set) var picks: [URL: Card]
    /// The time, asked for when a cookie's expiry matters; tests set it.
    private let now: @Sendable () -> Date
    /// True while the window asks the user to accept Apple's GPTK terms,
    /// before the first download.
    public private(set) var isAskingForGPTKTerms = false
    /// True after the user declined Apple's terms, until Apply asks again.
    private var declinedGPTKTerms = false
    /// The licence of a GPTK build the window asks the user to agree to
    /// before Apply installs it; nil while it asks nothing.
    public private(set) var gptkLicenceQuestion: GPTKLicenceQuestion?
    /// The GPTK versions the last Apply left out for their licence, by id,
    /// each with why, until Apply starts again.
    private var licenceLeftOut: [String: String] = [:]
    /// The GPTK versions whose licence the running Apply found agreed to or
    /// absent, by id, so it asks for each once.
    private var licenceSettled: Set<String> = []
    /// What goes on once the licences are answered.
    private var afterLicences: AfterLicences = .apply

    /// What waits for the answers to the GPTK licences.
    private enum AfterLicences {
        /// Apply, with every row ticked.
        case apply
        /// The GPTK installs a sign-in stopped.
        case installs([GPTKInstall])
    }
    /// The GPTK version picked for each runner whose pick is not its
    /// default, by path. Kept for this launch only: each launch starts
    /// every runner from what it has.
    public internal(set) var gptkPicks: [URL: String] = [:]

    public internal(set) var dxmtBuilds: Loadable<[DXMTBuild]> = .idle
    /// The DXMT build picked for each runner whose pick is not its default,
    /// by path, for this launch only.
    public internal(set) var dxmtPicks: [URL: String] = [:]
    /// Where the user turned a runner's Direct3D 12 switch, by path. Kept
    /// while a DXMT change is queued for it; without one, the switch
    /// follows the runner's disk.
    var d3d12Choices: [URL: Bool] = [:]
    /// What each queued Fixes and features switch is to be, by its row. See
    /// RunnerSwitches.swift.
    var switchChoices: [ResultKey: SwitchChoice] = [:]

    public private(set) var run: RunState = .idle
    /// The jobs of the running or last run, with the steps each reported.
    public private(set) var runJobs: [JobProgress] = []
    /// The runs that ended, oldest first: this launch's and, once read,
    /// the ones kept from earlier launches, the last
    /// ``SavedRunLimits/runs`` of them.
    public private(set) var history: [RunRecord] = []
    /// Where ``history`` is kept across launches.
    private let runStore: any RunStore
    /// How far the read of the kept runs has come.
    private var savedRuns: SavedRunsLoad = .reading
    /// Why the runs kept from earlier launches are not shown, when they
    /// could not be read; nil otherwise.
    public private(set) var savedRunsProblem: String?
    /// The read, saves and clears of ``runStore``, each made after the one
    /// before, so the file ends as the last asked for.
    private var runStoreWork: Task<Void, Never>?
    /// The id of the next run, counted across Clear Runs and the runs read
    /// from earlier launches, so no two runs share one.
    private var nextRunID = 0
    /// How far the running download has come, and what for; nil when
    /// nothing downloads.
    public private(set) var download: RunningDownload?
    /// Cancels the running Apply; nil when nothing runs.
    private var cancellation: Cancellation?
    /// True once the user cancelled the running Apply, until it ends.
    public private(set) var isCancelling = false
    /// Every row the last run reported on, so a GPTK install made again
    /// after a sign-in adds to that run's outcome instead of replacing it.
    private var lastRunKeys: [ResultKey] = []
    /// True once the user changed what is ticked after the last run ended.
    var ticksChangedSinceRun = false
    /// The runners and bottles the running jobs write to, in their order;
    /// empty when nothing runs.
    private(set) var runTargets: [URL] = []
    /// True while a GPTK install of the running jobs waits for a sign-in to
    /// Apple, which ended the session mid-run. The sheet is asked for once
    /// the run ends, so it never covers a job that is still running.
    public private(set) var waitsForSignIn = false
    /// Everything Cuvee did in this launch that the user can read, in
    /// memory only: nothing of it is written to disk, so it is gone when
    /// the app quits. Clear Log empties it.
    public private(set) var log: [LogLine] = []
    /// The lines of the run going on, from its start; nil when none runs.
    private(set) var runLines: [LogLine]?
    /// The id of the next log line, counted across Clear Log and the runs
    /// read from earlier launches, so no two lines share one.
    private var nextLogID = 0
    /// Each run whose own log the user opened or closed under Runs, by run
    /// id; kept here so it holds while Activity switches between Runs and
    /// Log.
    private var runLogsShown: [Int: Bool] = [:]
    /// Windows processes a removed runner left running, from the last
    /// refresh.
    public private(set) var leftoverProcesses: [WineProcess] = []
    /// True while the Mac has no network: the GPTK and DXMT lists say so
    /// instead of failing when used. See LiveReads.swift.
    public internal(set) var isOffline = false
    /// The leftover processes last written to the log, so a refresh that
    /// finds the same ones does not repeat it.
    private var loggedLeftovers: Set<UInt32> = []
    /// The Log's lines on builds Cuvee does not support, as the last read
    /// found them, so a read that finds the same ones again adds nothing.
    private var loggedUnsupported: Set<String> = []
    /// The lists of games D3DMetal names that the Log has said, by line.
    private var loggedNamedGames: Set<String> = []
    /// Why the last Force Quit could not end a process, by its pid.
    var forceQuitFailures: [UInt32: String] = [:]
    /// True while a Force Quit runs.
    public internal(set) var isForceQuitting = false
    /// Crash handlers closed games left running, as the reads of running
    /// state found them. See CrashHandlers.swift.
    var crashHandlers = CrashHandlerReads()
    /// Bytes the downloads kept for reuse take, read with every check of
    /// the disk; nil before the first read or when it failed.
    public internal(set) var keptDownloads: UInt64?
    /// The GPTK versions offered whose disk image is kept for reuse, by id;
    /// read with the listing and with every read of what is kept.
    public internal(set) var keptGPTKIDs: Set<String> = []
    /// The DXMT builds listed whose archives are kept for reuse, by id.
    public internal(set) var keptDXMTIDs: Set<String> = []
    /// Why Cuvee may be out of date, from the check at launch.
    public private(set) var updateProblem: UpdateProblem?
    /// How each row's last run ended, until a check finds the row changed.
    public private(set) var results: [ResultKey: Outcome] = [:]
    /// What each runner and bottle tells games about the graphics card, read
    /// again with every check of the disk.
    public private(set) var gamesSee: [URL: Loadable<GamesSee>] = [:]
    /// What games see in each bottle as each CrossOver runs it.
    public private(set) var bottleGamesSee: [BottleReading: Loadable<GamesSee>] = [:]
    /// How many reads of what games see have started. A read that a later
    /// one overtook, as a check is when a card is picked during it, drops
    /// its readings: they were made against what the later one replaced.
    private var gamesSeeLoads = 0
    /// What the engine said of a row beside its outcome in the last run.
    public private(set) var resultNotes: [ResultKey: [String]] = [:]
    /// The rows whose last run put the original back.
    private(set) var restoredRows: Set<ResultKey> = []
    /// What each row with an outcome looked like at the first check after
    /// its run. A later check that finds the row otherwise drops the outcome,
    /// which no longer describes what is there.
    private var outcomeStates: [ResultKey: [AnyHashable]] = [:]
    /// The runners whose job wrote a bottle's last outcome, so a runner's row
    /// tells only of the bottles its own job changed.
    public private(set) var resultRunners: [ResultKey: Set<URL>] = [:]
    /// A message about the session or a hand-picked item that failed, shown
    /// once and then cleared by the window.
    public var notice: String?
    /// True after a job macOS stopped for want of App Management, until the
    /// user checks again. macOS answers a check of the disk as if the
    /// permission were there until it has refused a write, so the refusal
    /// is kept here rather than read again.
    private var refusedForAppManagement = false
    /// The rows of the last run's GPTK installs the engine refused for a
    /// licence not yet agreed to: still to do, and asked about next Apply.
    private var awaitingLicence: Set<ResultKey> = []

    /// `termsStore`, `cardStore` and `runStore` default to ones that forget
    /// at quit, as tests and the sample-data mode want; the app passes
    /// ``DefaultsTermsStore``, ``DefaultsCardStore`` and ``FileRunStore``.
    /// The kept session is read after init, off the main thread;
    /// `keychainPatience` is how long that read may take before the window
    /// says it waits. The kept runs are read off the main thread too, so a
    /// slow disk never holds the window; ``savedRunsRead()`` waits for them.
    public init(
        engine: any PatchEngine, sessionStore: any SessionStore, termsStore: any TermsStore = MemoryTermsStore(),
        cardStore: any CardStore = MemoryCardStore(), runStore: any RunStore = MemoryRunStore(),
        settings: any SettingsOpener = NoSettings(), isSampleData: Bool, now: @escaping @Sendable () -> Date = { .now },
        keychainPatience: Duration = AppModel.keychainPatience
    ) {
        self.engine = engine
        self.sessionStore = sessionStore
        self.settings = settings
        self.termsStore = termsStore
        // A newer Cuvee's terms, agreed to before a step back, hold too.
        isAskingForTerms = termsStore.agreedTermsVersion < CuveeTerms.version
        self.cardStore = cardStore
        self.runStore = runStore
        picks = cardStore.picks
        self.now = now
        self.isSampleData = isSampleData
        sessionLoad = Task { await self.loadSession(from: sessionStore, patience: keychainPatience) }
        afterRunStore { model in
            let read = await Self.offMain { [runStore] in runStore.load() }
            model.received(read)
        }
    }

    // MARK: - Detection

    /// Asks the engine what is installed, then the lists that depend on it.
    /// `quietly` keeps the window as it is while it reads, for a read the
    /// user did not ask for: see LiveReads.swift.
    public func refresh(quietly: Bool = false) async {
        guard !run.isRunning else { return }
        if !quietly { detection = .loading }
        let before = Dictionary(
            (runners.map { ($0.path, $0.name) } + bottles.map { ($0.path, $0.name) }), uniquingKeysWith: { a, _ in a })
        do {
            async let foundRunners = engine.listRunners()
            async let foundBottles = engine.listBottles()
            let (newRunners, newBottles) = try await (foundRunners, foundBottles)
            places = await engine.places()
            libraryHold = await engine.libraryHold()
            let pickedRunners = runners.filter(\.pickedByHand)
            let pickedBottles = bottles.filter(\.pickedByHand)
            runners =
                newRunners
                + (await inspectAgain(pickedRunners, missingFrom: newRunners) { [engine] in
                    var runner = try await engine.inspectRunner(at: $0)
                    runner.pickedByHand = true
                    return runner
                })
            bottles =
                newBottles
                + (await inspectAgain(pickedBottles, missingFrom: newBottles) { [engine] in
                    var bottle = try await engine.inspectBottle(at: $0)
                    bottle.pickedByHand = true
                    return bottle
                })
            detection = .loaded(())
            lastCheck = now()
            settleOutcomes()
            prunePicks()
            pruneVersionPicks()
        } catch {
            detection = .failed(error.localizedDescription)
        }
        sayWhatWasDropped(namedAs: before)
        settleQueue()
        await loadGamesSee()
        await loadLeftovers()
        await loadKeptDownloads()
        // Offline, the lists say so until the Mac is back online.
        guard !isOffline else { return }
        if unavailableReason(.dxmt) == nil, dxmtBuilds.value == nil { await loadDXMTBuilds() }
        // Listing GPTK needs the session, so it waits for the Keychain;
        // everything above is shown already.
        await sessionLoaded()
        if unavailableReason(.gptk) == nil, appleSession != nil, gptkVersions.value == nil { await loadGPTKVersions() }
    }

    /// Reads what games see for every runner listed, and for each bottle as
    /// each runner of its family runs it, keeping the engine's sentence for
    /// one it could not read.
    func loadGamesSee() async {
        gamesSeeLoads += 1
        let load = gamesSeeLoads
        var read: [URL: Loadable<GamesSee>] = [:]
        var bottleRead: [BottleReading: Loadable<GamesSee>] = [:]
        for runner in runners {
            let card = card(for: runner)
            read[runner.path] = await Self.loadable { try await self.engine.gamesSee(runner: runner.path, card: card) }
            for bottle in bottles where bottle.runner == runner.kind {
                bottleRead[BottleReading(runner: runner.path, bottle: bottle.path)] = await Self.loadable {
                    try await self.engine.gamesSee(bottle: bottle.path, runner: runner.path, card: card)
                }
            }
        }
        guard load == gamesSeeLoads else { return }
        gamesSee = read
        bottleGamesSee = bottleRead
        queueWhatBecamePossible()
        logUnsupported()
        logNamedGames()
    }

    /// Says in the Log which games each D3DMetal names itself, and what it
    /// reports for them, which the card counts only. Runners' reads name
    /// every D3DMetal their bottles use. A list goes once for as long as
    /// reads keep finding it, and again if it goes and comes back.
    private func logNamedGames() {
        let lines = gamesSee.values.compactMap(\.value).flatMap(\.namedGames).map(\.logLine)
        var said = Set<String>()
        for line in lines where !loggedNamedGames.contains(line) && said.insert(line).inserted {
            appendLog(line)
        }
        loggedNamedGames = Set(lines)
    }

    /// Says in the Log why each build Cuvee does not support was left as
    /// shipped, in the engine's words, which the cards leave out. A line
    /// goes once for as long as reads keep finding it, and again if it
    /// goes and comes back.
    private func logUnsupported() {
        var lines: [String] = []
        for runner in runners {
            lines += unsupportedParts(of: runner).compactMap(\.logLine)
            let wine = UnsupportedPart.wine(of: runner)
            for part in runner.wineParts {
                if case .unrecognised(let reason) = part.state {
                    lines.append("\(wine) is not supported yet: \(part.label): \(reason)")
                }
            }
            // A part left alone for another reason says it on its card.
            for part in runner.unknownSwitchFiles + runner.videoDecoderParts where !part.leftAloneForAnotherReason {
                if case .unrecognised(let reason) = part.state {
                    lines.append("\(runner.nameWithRelease)'s \(part.label) is not supported yet: \(reason)")
                }
            }
            for (kind, reason) in runner.shaderCache?.logReasons ?? [] {
                lines.append(
                    "\(runner.nameWithRelease)'s \(kind.rawValue) bottles can't keep more compiled shaders: \(reason)")
            }
            for (kind, reason) in runner.rayTracing?.logReasons ?? [] {
                lines.append(
                    "\(runner.nameWithRelease)'s \(kind.rawValue) bottles can't get the ray tracing fix: \(reason)")
            }
            for folder in runner.gptkFolders {
                if case .unsupported(let reason)? = folder.identity {
                    lines.append("\(UnsupportedPart.d3dmetal(of: folder)) is not supported yet: \(reason)")
                }
            }
        }
        for bottle in bottles {
            for part in bottle.mirrorParts {
                if case .unrecognised(let reason) = part.state {
                    lines.append("\(bottle.name)'s \(part.label) is not supported yet: \(reason)")
                }
            }
        }
        var said = Set<String>()
        for line in lines where !loggedUnsupported.contains(line) && said.insert(line).inserted {
            appendLog(line)
        }
        loggedUnsupported = Set(lines)
    }

    /// Each part of `runner` left as shipped because Cuvee does not support
    /// its build yet, as what the runner and its bottles tell games reads it,
    /// each line once; DXMT's NVAPI in a DXMT Cuvee installed is said to be
    /// installed as DXMT ships it. A part one of whose readings is left to
    /// do leaves what it tells to that sentence, in every line of it.
    public func unsupportedParts(of runner: Runner) -> [UnsupportedPart] {
        let read =
            [gamesSee[runner.path]] + bottles.filter { $0.runner == runner.kind }.map { gamesSee(of: $0, on: runner) }
        var named: [(reading: LayerReading, file: UnsupportedFile, part: String)] = []
        for case .loaded(let games)? in read {
            for reading in games.readings {
                guard let file = reading.unsupported, let part = part(of: reading, on: runner) else { continue }
                named.append((reading, file, part))
            }
        }
        // A bottle's runner-wide reading has no sentence, but the runner's
        // own reading of the same part does.
        let leftToDo = Set(named.filter(\.reading.isLeftToDo).map(\.part))
        var parts: [UnsupportedPart] = []
        for (reading, file, name) in named {
            let part = UnsupportedPart(
                part: name, tells: leftToDo.contains(name) ? nil : reading.tells, file: file,
                installed: name == UnsupportedPart.dxmtNVAPI && Self.isCuveeInstall(runner.dxmt))
            if !parts.contains(where: { $0.line == part.line }) { parts.append(part) }
        }
        return parts
    }

    /// The Wine of `runner` when Cuvee does not support its build: as Games
    /// see read it, or, until then, as its status says it.
    public func wineUnsupported(of runner: Runner) -> UnsupportedPart? {
        let wine = UnsupportedPart.wine(of: runner)
        if let read = unsupportedParts(of: runner).first(where: { $0.part == wine }) { return read }
        let unknown = runner.wineParts.contains { if case .unrecognised = $0.state { true } else { false } }
        return unknown ? UnsupportedPart(part: wine) : nil
    }

    /// The part a reading of `runner`'s files names in a plain line.
    private func part(of reading: LayerReading, on runner: Runner) -> String? {
        switch (reading.layer, reading.backend) {
        case (.wine, _): return UnsupportedPart.wine(of: runner)
        case (_, .d3dmetal?):
            let folder = runner.gptkFolders.first { reading.source?.contains("/\($0.name)/") == true }
            return folder.map(UnsupportedPart.d3dmetal) ?? GraphicsBackend.d3dmetal.title
        case (.nvapi, .dxmt?): return UnsupportedPart.dxmtNVAPI
        default: return nil
        }
    }

    /// What games see in `bottle` when `runner` runs it.
    public func gamesSee(of bottle: Bottle, on runner: Runner) -> Loadable<GamesSee>? {
        bottleGamesSee[BottleReading(runner: runner.path, bottle: bottle.path)]
    }

    /// Reads the Windows processes a removed runner left running. Those no
    /// CrossOver page claims also go to the log, once for each new set.
    func loadLeftovers() async {
        leftoverProcesses = await engine.leftoverWineProcesses()
        let stray = strayLeftovers
        let pids = Set(stray.map(\.pid))
        if !stray.isEmpty, pids != loggedLeftovers { appendLog(Self.leftoverNote(stray)) }
        loggedLeftovers = pids
    }

    /// The leftover processes a page lists, each with Force Quit in reach.
    /// A CrossOver's page lists those keeping files open in its bottles;
    /// every CrossOver shares the same bottles, so each page lists them.
    /// Those no CrossOver page claims are listed on every page.
    public func leftovers(shownOn runner: Runner) -> [WineProcess] {
        runner.kind == .crossover ? leftoverProcesses : strayLeftovers
    }

    /// The leftover processes no CrossOver page claims: no CrossOver is
    /// listed, or they hold no CrossOver bottle open. Every page lists them,
    /// the page shown when no runner is found included.
    public var strayLeftovers: [WineProcess] {
        leftoverProcesses.filter { !isClaimed($0) }
    }

    /// The note a runner's page shows for its leftover processes, beside a
    /// Force Quit button; nil when there are none.
    public func leftoverNote(of runner: Runner) -> String? {
        leftoverNote(for: leftovers(shownOn: runner))
    }

    /// The note for these leftover processes; nil when there are none.
    public func leftoverNote(for processes: [WineProcess]) -> String? {
        processes.isEmpty ? nil : Self.leftoverNote(processes)
    }

    /// Why the last Force Quit could not end the processes a page lists.
    public func forceQuitFailures(of runner: Runner) -> [String] {
        forceQuitFailures(of: leftovers(shownOn: runner))
    }

    /// Why the last Force Quit could not end these processes.
    public func forceQuitFailures(of processes: [WineProcess]) -> [String] {
        processes.compactMap { forceQuitFailures[$0.pid] }
    }

    /// Ends these leftover processes off the main thread, then reads the
    /// disk again. What did not simply end goes to the log; a failure also
    /// stays under the note until the next Force Quit of that process.
    public func forceQuit(_ processes: [WineProcess]) async {
        guard !isForceQuitting, !run.isRunning, !processes.isEmpty else { return }
        isForceQuitting = true
        let results = await engine.forceQuitLeftovers(processes.map(\.pid))
        for process in processes { forceQuitFailures[process.pid] = nil }
        for result in results {
            switch result.outcome {
            case .quit: break
            case .gone(let sentence), .notLeftover(let sentence), .leftRunning(let sentence): appendLog(sentence)
            case .failed(let sentence):
                appendLog(sentence)
                forceQuitFailures[result.pid] = sentence
            }
        }
        isForceQuitting = false
        await refresh()
    }

    /// True when a CrossOver's page lists the process: a CrossOver is
    /// listed and the process holds one of its bottles open.
    private func isClaimed(_ process: WineProcess) -> Bool {
        runners.contains { $0.kind == .crossover } && isInACrossOverBottle(process)
    }

    private func isInACrossOverBottle(_ process: WineProcess) -> Bool {
        let roots = bottles.filter { $0.runner == .crossover }.map { $0.path.path(percentEncoded: false) }
        return process.files.contains { file in roots.contains { Self.isPath(file, under: $0) } }
    }

    /// True when `path` is the folder `root` or anything inside it.
    nonisolated static func isPath(_ path: String, under root: String) -> Bool {
        let folder = root.hasSuffix("/") ? String(root.dropLast()) : root
        return path == folder || path.hasPrefix(folder + "/")
    }

    /// One note listing every process.
    static func leftoverNote(_ processes: [WineProcess]) -> String {
        let listed = processes.map { "\($0.name) (pid \($0.pid))" }.joined(separator: ", ")
        if processes.count == 1 {
            return "A Wine process from a runner that is no longer installed is still running: \(listed)."
        }
        return "Wine processes from a runner that is no longer installed are still running: \(listed)."
    }

    private static func loadable<Value: Sendable>(
        _ load: () async throws -> Value
    ) async -> Loadable<Value> {
        do {
            return .loaded(try await load())
        } catch {
            return .failed(error.localizedDescription)
        }
    }

    /// Items the user picked by hand that the listing did not return, as the
    /// engine finds them now: it is asked about each again, since its
    /// listing never covers a place picked by hand. One it can no longer
    /// inspect is dropped, with the engine's reason in the log.
    private func inspectAgain<Item: Identifiable & Sendable>(
        _ picked: [Item], missingFrom found: [Item], inspect: (URL) async throws -> Item
    ) async -> [Item] where Item.ID == URL {
        let foundIDs = Set(found.map(\.id))
        var current: [Item] = []
        for item in picked where !foundIDs.contains(item.id) {
            do {
                current.append(try await inspect(item.id))
            } catch {
                appendLog("Left out \(item.id.path(percentEncoded: false)): \(error.localizedDescription)")
            }
        }
        return current
    }

    /// Adds a runner the user picked with the open panel.
    public func addRunner(at url: URL) async {
        do {
            try await engine.checkPick(url)
            var runner = try await engine.inspectRunner(at: url)
            runner.pickedByHand = true
            runners.removeAll { $0.path == runner.path }
            runners.append(runner)
            appendLog("Added \(runner.name) at \(url.path)")
            await loadGamesSee()
        } catch {
            notice = "Could not use \(url.lastPathComponent): \(error.localizedDescription)"
        }
    }

    /// What can be picked with an open panel.
    public enum Pick: Sendable {
        case crossOver, yaaglEdition, bottle
    }

    /// The folder the open panel for `pick` starts in: where the engine
    /// looks for one. Nil leaves the panel where macOS puts it.
    public func panelFolder(_ pick: Pick) -> URL? {
        switch pick {
        case .crossOver: places?.applications.first
        case .yaaglEdition: places?.applicationSupport
        case .bottle: places?.bottleDir
        }
    }

    /// Where the engine looked for runners of `kind`, as a missing kind's
    /// row says it. Nil before the engine has said.
    public func searchedPlace(_ kind: RunnerKind) -> String? {
        folders(kind).map { "Cuvee looked in \($0)" }
    }

    /// Where the engine looks for every kind of runner, as the page with
    /// none says it. Nil before the engine has said.
    public var searchedPlaces: String? {
        guard let crossOver = folders(.crossover), let yaagl = folders(.yaagl) else { return nil }
        return "Cuvee looks for CrossOver in \(crossOver) and for Yaagl editions in \(yaagl)."
    }

    /// The folders the engine reads runners of `kind` from, as it words
    /// them and joined as a list.
    private func folders(_ kind: RunnerKind) -> String? {
        guard let places else { return nil }
        let folders =
            switch kind {
            case .crossover: places.shownApplications
            case .yaagl: [places.shownApplicationSupport]
            }
        return folders.isEmpty ? nil : folders.formatted(.list(type: .and))
    }

    /// Adds a bottle the user picked with the open panel.
    public func addBottle(at url: URL) async {
        do {
            try await engine.checkPick(url)
            var bottle = try await engine.inspectBottle(at: url)
            bottle.pickedByHand = true
            bottles.removeAll { $0.path == bottle.path }
            bottles.append(bottle)
            appendLog("Added bottle \(bottle.name) at \(url.path)")
            await loadGamesSee()
        } catch {
            notice = "Could not use \(url.lastPathComponent): \(error.localizedDescription)"
        }
    }

    /// The sentence a runner's page shows when the last check of the disk
    /// failed: why, and that its runners and bottles are an earlier check's
    /// findings. What games see is read again even so. Nil while the last
    /// check succeeded.
    public var checkFailedNote: String? {
        guard let failure = detection.failure else { return nil }
        let shown =
            lastCheck.map {
                "The runners and bottles below are as Cuvee found them at "
                    + "\($0.formatted(date: .omitted, time: .shortened))."
            } ?? "The runners and bottles below are as Cuvee found them earlier."
        return "Could not check this Mac again: \(failure) \(shown)"
    }

    // MARK: - Outcomes

    /// Drops each outcome whose row a check finds otherwise than the first
    /// check after its run did, or no longer finds. Outcomes that are new
    /// since the last check have their row's state noted. The log keeps
    /// every run's outcome.
    private func settleOutcomes() {
        for key in Array(results.keys) {
            let state = rowState(key)
            if let seen = outcomeStates[key] {
                guard state != seen else { continue }
                dropOutcome(key)
            } else if let state {
                outcomeStates[key] = state
            } else {
                dropOutcome(key)
            }
        }
    }

    /// Where a run of `job` keeps the outcome of `target`'s row in
    /// `section`: a bottle's GPTK or DXMT row under the CrossOver page whose
    /// build the install copies, or that a Restore ran from.
    func rowKey(_ section: PatchSection, _ target: URL, of job: Job, restoredOn page: URL?) -> ResultKey {
        guard Self.pagedSections.contains(section), job.bottles.contains(target) else {
            return ResultKey(section, target)
        }
        switch job {
        case .installDXMT(_, _, _, _, let source, _), .installGPTK(_, _, _, _, let source, _):
            return ResultKey(section, target, page: source)
        default: return ResultKey(section, target, page: page)
        }
    }

    /// Forgets how an earlier GPU identity job on the runner of `job` ended
    /// in the bottles `job` leaves out: the runner's row tells of its last
    /// job alone.
    private func dropBottlesLeftOut(of job: Job) {
        guard Self.section(of: job) == .wine else { return }
        let runner = Set(job.runners)
        for (key, ran) in resultRunners
        where key.section == .wine && ran == runner && !job.bottles.contains(key.target) {
            dropOutcome(key)
        }
    }

    /// Forgets a row's outcome and everything kept beside it.
    private func dropOutcome(_ key: ResultKey) {
        results[key] = nil
        resultNotes[key] = nil
        resultRunners[key] = nil
        outcomeStates[key] = nil
    }

    /// What a row's outcome speaks of, as the engine last read it: the
    /// parts of its runner or bottle that the row's job changes. Nil when
    /// neither is listed any more.
    private func rowState(_ key: ResultKey) -> [AnyHashable]? {
        if let runner = runners.first(where: { $0.path == key.target }) {
            return switch key.section {
            case .wine: [runner.wine, runner.wineParts]
            case .gptk: [runner.gptk, runner.gptkOriginalKept]
            case .dxmt: [runner.dxmt, runner.dxmtHasD3D12]
            case .wineloader: [runner.wineloader]
            case .launcherEnv: [runner.launcherEnv]
            case .cpuFeatures: [runner.cpuFeatures]
            case .videoDecoder: [runner.videoDecoder, runner.videoDecoderParts]
            // Free space changes all the time and is no part of the patch.
            case .shaderCache:
                runner.shaderCache.map { [$0.state, $0.size, $0.intel, $0.arm] } ?? []
            case .rayTracing: [runner.rayTracing]
            case .frameGeneration, .framePacing: [runner.frameGeneration]
            }
        }
        if let bottle = bottles.first(where: { $0.path == key.target }) {
            let copier: DLLCopier? =
                switch key.section {
                case .wine, .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing,
                    .frameGeneration, .framePacing:
                    nil
                case .gptk: .gptk
                case .dxmt: .dxmt
                }
            guard let copier else { return [bottle.identity, bottle.identityRestorable] }
            // The trusted root has no copier: either copy changes it.
            let parts = bottle.mirrorParts.filter { $0.copier == copier || $0.copier == nil }
            let holds: [AnyHashable] =
                copier == .gptk
                ? [bottle.gptk, parts] : [bottle.dxmt, parts, bottle.nvidiaExtension, bottle.nvidiaExtensionAdded]
            // A row left alone for other CrossOvers says so only while they
            // need it.
            guard case .refused = results[key], let page = runners.first(where: { $0.path == key.page }) else {
                return holds
            }
            return holds + [crossOvers(needing: key.section, in: bottle, besides: page).map(\.path)]
        }
        return nil
    }

    // MARK: - Rows per section

    /// Installs shown in a section, in the engine's order.
    public func runners(in section: PatchSection) -> [Runner] {
        switch section {
        case .wine: runners
        case .gptk: runners.filter { $0.gptk != .notApplicable }
        case .dxmt: runners.filter { $0.dxmt != .notApplicable }
        case .wineloader: runners.filter { $0.wineloader != nil }
        case .launcherEnv: runners.filter { $0.launcherEnv != nil }
        case .cpuFeatures: runners.filter { $0.cpuFeatures != nil }
        case .videoDecoder: runners.filter { $0.videoDecoder != nil }
        case .shaderCache: runners.filter { $0.shaderCache != nil }
        case .rayTracing: runners.filter { $0.rayTracing != nil }
        case .frameGeneration, .framePacing: runners.filter { $0.frameGeneration != nil }
        }
    }

    /// Bottles shown in a section: those using the section's backend, and any
    /// the user picked by hand. The Wine section shows none; its bottles
    /// follow the runner they belong to. The Fixes and features switches
    /// change no bottle.
    public func bottles(in section: PatchSection) -> [Bottle] {
        switch section {
        case .wine, .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            []
        case .gptk: bottles.filter { $0.backend == .d3dmetal || $0.pickedByHand }
        case .dxmt: bottles.filter { $0.backend == .dxmt || $0.pickedByHand }
        }
    }

    /// The sentence the window shows when the engine cannot serve a section
    /// yet, or nil when it can.
    public func unavailableReason(_ section: PatchSection) -> String? {
        engine.unavailableSections[section]
    }

    public func eligibility(of runner: Runner, in section: PatchSection) -> Eligibility {
        eligibility(of: runner, in: section, to: switchTarget(section, of: runner))
    }

    /// Whether `runner`'s row in `section` can be changed, a switch to
    /// `choice`.
    func eligibility(of runner: Runner, in section: PatchSection, to choice: SwitchChoice) -> Eligibility {
        if let reason = unavailableReason(section) { return .unavailable(reason) }
        if let blocker = runner.blockers.first { return .unavailable(blocker.message) }
        if let waits = waitsForPutBack(on: runner) { return .unavailable(waits) }
        switch section {
        case .wine:
            switch runner.wine {
            case .original, .patchedEarlierIdentity, .partlyPatched, .patchedUnsigned: return .available
            case .patched:
                // Patched as another card: Apply moves it to the picked one.
                if let held = patchedOtherCard(of: runner) {
                    return .change("report the \(card(for: runner).title) instead of the \(held.title)")
                }
                return .redo("Already reports the \(card(for: runner).title).")
            case .unsupported(let reason): return .unavailable(wineUnsupported(of: runner)?.line ?? reason)
            case .anotherVersion(let reason): return .unavailable(reason)
            case .missing: return .unavailable("Its Wine libraries were not found.")
            }
        case .gptk: return componentEligibility(runner.gptk, wanted: chosenGPTKVersion(for: runner)?.version)
        case .dxmt:
            let build = componentEligibility(runner.dxmt, wanted: chosenDXMTBuild(for: runner)?.shortName)
            if case .redo = build, let change = d3d12Change(of: runner) { return .change(change) }
            if case .redo = build, let change = nvapiCardChange(of: runner) { return .change(change) }
            return build
        case .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            return switchEligibility(section, of: runner, to: choice)
        }
    }

    /// What a DXMT install does to `runner`'s Direct3D 12 when the user
    /// turned the switch away from what the runner holds; nil when the
    /// switch follows the disk, or the runner keeps what it has.
    private func d3d12Change(of runner: Runner) -> String? {
        guard d3d12Choices[runner.path] != nil, runner.kind == .crossover,
            installsDXMTD3D12(for: runner) != runner.dxmtHasD3D12, let build = chosenDXMTBuild(for: runner)
        else { return nil }
        return installsDXMTD3D12(for: runner)
            ? "add Direct3D 12 with \(build.shortName)" : "install \(build.shortName) without Direct3D 12"
    }

    /// The eligibility of a ticked bottle's row: a GPTK or DXMT row as the
    /// page it was ticked on shows it. See ``eligibility(of:in:on:)``.
    public func eligibility(of bottle: Bottle, in section: PatchSection) -> Eligibility {
        eligibility(of: bottle, in: section, on: page(of: bottle.path, in: section))
    }

    /// Whether `bottle`'s row in `section` can be ticked on the page of the
    /// CrossOver `page`, and what ticking it does. A GPTK or DXMT row takes
    /// that CrossOver's build, so it is judged by it; without a page it has
    /// none.
    public func eligibility(of bottle: Bottle, in section: PatchSection, on page: Runner?) -> Eligibility {
        if let reason = unavailableReason(section) { return .unavailable(reason) }
        if let note = bottle.unreadableNote { return .unavailable(note) }
        if let waits = page.flatMap(waitsForPutBack(on:)) { return .unavailable(waits) }
        switch section {
        case .wineloader: return .unavailable(Self.wineloaderNoBottles)
        case .launcherEnv: return .unavailable(Self.launcherEnvNoBottles)
        case .cpuFeatures: return .unavailable(Self.cpuFeaturesNoBottles)
        case .videoDecoder: return .unavailable(Self.videoDecoderNoBottles)
        case .shaderCache: return .unavailable(Self.shaderCacheNoBottles)
        case .rayTracing: return .unavailable(Self.rayTracingNoBottles)
        case .frameGeneration, .framePacing: return .unavailable(Self.frameGenerationNoBottles)
        case .wine:
            switch bottle.identity {
            case .set: return .redo("Identity already set.")
            case .notApplicable(let reason): return .unavailable(reason)
            case .ownValues, .partial, .notSet: return .available
            }
        case .gptk:
            // The engine leaves an Arm bottle alone unless its page's
            // CrossOver loads D3DMetal there, read from its arm64 Wine.
            if bottle.arch == .arm, page?.d3dmetalInArm != true { return .unavailable(Self.gptkNotInArm) }
            // The engine leaves a bottle alone when its page's CrossOver
            // ends the job without Cuvee's GPTK, so the row says so before
            // a run.
            guard let source = page else { return .unavailable(Self.gptkOnACrossOverFirst) }
            if !hasOrGetsCuveesGPTK(source) {
                return .unavailable(
                    putBackLine(of: bottle, in: section, on: source) ?? Self.gptkOnThisCrossOverFirst(source.name))
            }
            // A release picked for the CrossOver may bring Arm DLLs; the
            // engine says so at run time if it does not.
            if bottle.arch == .arm, !source.gptkServesArm, !isSelected(source.path, in: .gptk) {
                return .unavailable(Self.gptkNoArmFiles(source.name))
            }
            switch bottle.gptkFiles {
            case nil: return componentEligibility(bottle.gptk, wanted: bottleGPTKVersion(from: source))
            case .patched: return .redo("Already has GPTK's files.")
            default: return .available
            }
        case .dxmt:
            // The engine leaves these bottles alone, saying why only once a
            // job runs; the row says it before.
            switch bottle.backend {
            case .dxmt: break
            case .d3dmetal: return .unavailable(Self.dxmtNotOnD3DMetal)
            case .other, .unset: return .unavailable(Self.dxmtNotUsed)
            }
            guard let source = page else { return .unavailable(Self.dxmtOnACrossOverFirst) }
            if !hasOrGetsCuveesDXMT(source) {
                return .unavailable(
                    putBackLine(of: bottle, in: section, on: source) ?? Self.dxmtOnThisCrossOverFirst(source.name))
            }
            if bottle.arch == .arm, !getsABuild(source) {
                switch source.dxmtArm {
                case .sameBuild: break
                case .crossOversOwn: return .keeps(Self.dxmtArmKeepsCrossOvers(source.name))
                case nil: return .unavailable(Self.dxmtNoArmFiles(source.name))
                }
            }
            switch bottle.dxmtFiles {
            case nil: return componentEligibility(bottle.dxmt, wanted: bottleDXMTBuildName(from: source))
            case .patched:
                if let change = bottleNVAPICardChange(of: bottle, from: source) { return .change(change) }
                return .redo("Already has DXMT's NVIDIA DLLs.")
            default: return .available
            }
        }
    }

    /// What a DXMT bottle's row says about DXMT_ENABLE_NVEXT, which DXMT
    /// needs to present an NVIDIA card. A value of the bottle's own other
    /// than "1" is seen only in a job's note.
    public func nvidiaExtensionNote(of bottle: Bottle) -> String {
        if bottle.nvidiaExtensionAdded { return Self.nvidiaExtensionAdded }
        if bottle.nvidiaExtension { return Self.nvidiaExtensionOwn }
        // What the bottle's settings hold is the same on every page, so a
        // job from any page tells it.
        let notes = resultNotes.filter { $0.key.section == .dxmt && $0.key.target == bottle.path }.values.joined()
        if notes.contains(where: { $0.hasSuffix(Self.nvidiaExtensionTurnedOff) }) {
            return Self.nvidiaExtensionTurnedOff + "."
        }
        return Self.nvidiaExtensionWillBeAdded
    }

    public static let nvidiaExtensionAdded = "Cuvee turned on DXMT's NVIDIA extension."
    public static let nvidiaExtensionOwn = "NVIDIA extension on in this bottle's settings."
    /// The engine's note when a bottle's own value keeps the extension off.
    public nonisolated static let nvidiaExtensionTurnedOff = "NVIDIA extension turned off in this bottle's settings"
    public static let nvidiaExtensionWillBeAdded = "Turning it on also turns on DXMT's NVIDIA extension."

    private func componentEligibility(_ state: ComponentState, wanted: String?) -> Eligibility {
        switch state {
        case .notApplicable: .unavailable("Has no place for this component.")
        case .unsupported(let reason): .unavailable(reason)
        case .installed(let version):
            switch wanted {
            case version?: .redo("Already has \(version).")
            case let wanted?: .change("install \(wanted) in place of \(version)")
            case nil: .available
            }
        case .unknown: .unavailable("The engine does not report this yet.")
        case .absent, .stock, .present: .available
        }
    }

    /// Why putting an original back waits on the runner, or on its page that
    /// is queued to go back whole; nil when nothing holds it.
    public func restoreWaits(runner: Runner) -> String? {
        runner.blockers.first?.message ?? waitsForPutBack(on: runner)
    }

    /// True when the row has an original that can be put back, whether or not
    /// something holds the runner now.
    public func hasRestore(runner: Runner, in section: PatchSection) -> Bool {
        guard unavailableReason(section) == nil else { return false }
        switch section {
        case .wine: return runner.wine.isInPlace
        case .gptk: return Self.isCuveeInstall(runner.gptk) && runner.gptkOriginalKept != false
        case .dxmt: return Self.isCuveeInstall(runner.dxmt)
        case .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            return switchInPlace(section, runner)
        }
    }

    public func canRestore(bottle: Bottle, in section: PatchSection) -> Bool {
        guard unavailableReason(section) == nil, bottle.unreadable == nil else { return false }
        switch section {
        // The engine judges each by what putting it back does, so the window
        // never offers one that would change nothing.
        case .wine: return bottle.identityRestorable
        case .gptk: return bottle.restorable.contains(.gptk)
        case .dxmt: return bottle.restorable.contains(.dxmt)
        case .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            return false
        }
    }

    nonisolated static func isCuveeInstall(_ state: ComponentState) -> Bool {
        if case .installed = state { return true }
        return false
    }

    // MARK: - Selection

    public func isSelected(_ target: URL, in section: PatchSection) -> Bool {
        selection[section, default: []].contains(target) || AlsoTicked.rows.contains(ResultKey(section, target))
    }

    public func setSelected(_ selected: Bool, _ target: URL, in section: PatchSection) {
        // A page queued to go back whole takes no tick beside that.
        guard !selected || !pagesPutBack.contains(target) else { return }
        ticksChangedSinceRun = true
        // The user's own tick, or their own untick, outlasts any pick.
        pickTicks[ResultKey(section, target)] = nil
        if selected {
            selection[section, default: []].insert(target)
            if Self.switchSections.contains(section), let runner = runners.first(where: { $0.path == target }) {
                // What the tick means now, whatever the disk holds later.
                switchChoices[ResultKey(section, target)] = switchTarget(section, of: runner)
            }
            if section == .wine, let runner = runners.first(where: { $0.path == target }) {
                queueDXMTForIdentity(of: runner)
            }
        } else {
            // A row taken back ends what its page's switch for everything
            // asked for.
            pagesTurnedOn.subtract([target, page(of: target, in: section)?.path].compactMap { $0 })
            selection[section, default: []].remove(target)
            // A row that needed this one, as a bottle's GPTK needs a
            // CrossOver's, loses its tick with it, and so do the DXMT rows
            // a GPU identity tick brought along.
            pruneSelection()
            settlePickTicks()
            forgetD3D12ChoiceUnlessQueued()
        }
    }

    /// Says which ticked runners and bottles a check of the disk no longer
    /// found, since their queued changes go with them. `names` are the
    /// names they had before the check.
    private func sayWhatWasDropped(namedAs names: [URL: String]) {
        let listed = Set(runners.map(\.path) + bottles.map(\.path))
        var seen = Set<URL>()
        let turnedOff = PatchSection.allCases.map { section in
            Set(rowsTurnedOff.filter { $0.section == section }.map(\.target))
        }
        let queued = PatchSection.allCases.map { selection[$0, default: []] } + [pagesPutBack] + turnedOff
        let dropped = queued.flatMap { $0.sorted { $0.path < $1.path } }.filter { !listed.contains($0) }
        let gone = dropped.filter { seen.insert($0).inserted }
        guard !gone.isEmpty else { return }
        let named = gone.map { names[$0] ?? $0.lastPathComponent }.formatted(.list(type: .and))
        let changes =
            dropped.count == 1 ? "1 queued change was dropped" : "\(dropped.count) queued changes were dropped"
        let line = "\(named) \(gone.count == 1 ? "is" : "are") no longer found, so \(changes)."
        appendLog(line)
        notice = line
    }

    /// Settles what is queued after a read of the disk, whole or of one
    /// runner or bottle: drops what can no longer be done and what the disk
    /// already holds, and each pick that went with it.
    func settleQueue() {
        // First, since a row that hangs on one turned off waits for it.
        settleTurnedOff()
        pruneSelection()
        forgetD3D12ChoiceUnlessQueued()
        settlePickTicks()
        settlePutBacks()
        queueWhatBecamePossible()
    }

    /// Drops ticks on rows that can no longer be patched, so Apply never acts
    /// on a row that does not read as queued, and on switches the disk already
    /// holds as queued.
    func pruneSelection() {
        dropSwitchChoicesOnDisk()
        for section in PatchSection.allCases {
            let allowed = Set(
                runners(in: section).filter { eligibility(of: $0, in: section).canTick || isHeld($0, in: section) }
                    .map(\.path)
                    + bottles(in: section).filter { eligibility(of: $0, in: section).canTick }.map(\.path)
            )
            selection[section] = selection[section, default: []].intersection(allowed)
        }
    }

    /// The jobs Apply would run: each page put back first, then each row
    /// turned off, then for the ticked rows GPTK's and DXMT's installs, then
    /// the GPU identity. The identity is applied to what the installs leave,
    /// so its outcome still holds when the run ends: a D3DMetal GPTK installs,
    /// a DXMT bottle whose NVIDIA extension the DXMT job turns on.
    public func plannedJobs() -> [Job] {
        let wine = selection[.wine, default: []]
        let identity = runners.filter { wine.contains($0.path) }.map { runner in
            Job.applyWineIdentity(runner: runner.path, bottles: identityBottles(of: runner), card: card(for: runner))
        }
        let switches = Self.switchSections.flatMap { section in
            let queued = selection[section, default: []]
            return runners(in: section).filter { queued.contains($0.path) }.compactMap { switchJob(section, of: $0) }
        }
        return plannedPutBacks.map(\.job) + plannedTurnedOff.map(\.job) + plannedGPTKJobs + plannedDXMTJobs + identity
            + switches
    }

    /// The GPTK version Apply would install into `runner`, as Apple's
    /// listing writes it; nil where it installs none, as while signed out.
    func gptkInstalled(into runner: Runner) -> String? {
        guard isSelected(runner.path, in: .gptk), appleSession != nil else { return nil }
        return chosenGPTKVersion(for: runner)?.version
    }

    /// One GPTK install per version the ticked runners get, in the order
    /// they are listed. Each bottle takes the GPTK of the CrossOver whose
    /// page it was ticked on: with that CrossOver's job when it has one and
    /// the job carries no other's bottles, else alone after the runners'
    /// jobs, without a version or a session, asking Apple nothing.
    private var plannedGPTKJobs: [Job] {
        let (paths, bottles) = ticked(in: .gptk)
        if !paths.isEmpty, appleSession == nil { return [] }
        let picked = runners.filter { paths.contains($0.path) }.compactMap { runner in
            chosenGPTKVersion(for: runner).map { (runner: runner.path, version: $0) }
        }
        let sources = pageSources(of: bottles, in: .gptk)
        var placed = Set<URL>()
        var jobs: [Job] = Self.grouped(picked) { $0.version }.map { group in
            let paths = group.1.map(\.runner)
            let served = sources.first { paths.contains($0.0) && !placed.contains($0.0) }
            if let served { placed.insert(served.0) }
            return .installGPTK(
                version: group.0, session: appleSession, runners: paths, bottles: served?.1 ?? [],
                source: served?.0, cards: cards(of: paths))
        }
        for (source, served) in sources where !placed.contains(source) {
            jobs.append(.installGPTK(version: nil, session: nil, runners: [], bottles: served, source: source))
        }
        return jobs
    }

    /// `bottles` grouped by the CrossOver page each was ticked on in
    /// `section`, in the order the bottles come; a bottle on no page is in
    /// none.
    private func pageSources(of bottles: [URL], in section: PatchSection) -> [(URL, [URL])] {
        Self.grouped(bottles.compactMap { bottle in page(of: bottle, in: section).map { (bottle, $0.path) } }) {
            $0.1
        }.map { ($0.0, $0.1.map(\.0)) }
    }

    /// One DXMT install per build and Direct3D 12 the ticked runners get.
    /// Each bottle takes the DXMT of the CrossOver whose page it was ticked
    /// on: with that CrossOver's job when it has one and the job carries no
    /// other's bottles, else alone after the runners' jobs, without a build.
    private var plannedDXMTJobs: [Job] {
        let (paths, bottles) = ticked(in: .dxmt)
        let picked = runners.filter { paths.contains($0.path) }.compactMap { runner in
            chosenDXMTBuild(for: runner).map { (runner: runner.path, build: $0, d3d12: installsDXMTD3D12(for: runner)) }
        }
        let groups = Self.grouped(picked) { DXMTInstall(build: $0.build, d3d12: $0.d3d12) }
        let sources = pageSources(of: bottles, in: .dxmt)
        var placed = Set<URL>()
        var jobs: [Job] = groups.map { group in
            let paths = group.1.map(\.runner)
            let served = sources.first { paths.contains($0.0) && !placed.contains($0.0) }
            if let served { placed.insert(served.0) }
            return .installDXMT(
                build: group.0.build, d3d12: group.0.d3d12, runners: paths, bottles: served?.1 ?? [],
                source: served?.0, cards: cards(of: paths))
        }
        for (source, served) in sources where !placed.contains(source) {
            jobs.append(.installDXMT(build: nil, d3d12: false, runners: [], bottles: served, source: source))
        }
        return jobs
    }

    /// What one DXMT install puts in: a build, with or without Direct3D 12.
    private struct DXMTInstall: Hashable {
        let build: DXMTBuild
        let d3d12: Bool
    }

    func ticked(in section: PatchSection) -> (runners: [URL], bottles: [URL]) {
        let chosen = selection[section, default: []]
        return (
            runners(in: section).map(\.path).filter(chosen.contains),
            bottles(in: section).map(\.path).filter(chosen.contains)
        )
    }

    /// What the footer says while nothing is queued: how to queue a change.
    public static let nothingQueued = "Turn something on or off, or pick a version, to queue a change."

    /// Why Apply cannot run right now, or nil when it can: nothing is
    /// queued, or every queued row is one that cannot go now.
    public var applyBlockedReason: String? {
        if run.isRunning { return "Working…" }
        if tickedCount == 0 { return Self.nothingQueued }
        if let held = heldReason { return held }
        guard plannedJobs().isEmpty else { return nil }
        if let gptk = gptkBlockedReason { return gptk }
        if dxmtTickedWithoutBuild { return noDXMTBuildReason }
        if bottlesWithoutPage(in: .gptk) { return Self.gptkOnACrossOverFirst }
        if bottlesWithoutPage(in: .dxmt) { return Self.dxmtOnACrossOverFirst }
        return nil
    }

    /// Why Apply leaves the ticked DXMT rows out while it goes ahead with
    /// the rest: no DXMT build can be chosen. They stay ticked for later.
    public var dxmtLeftOutReason: String? {
        guard dxmtRunnersWithoutBuild, !run.isRunning, !plannedJobs().isEmpty else { return nil }
        return "DXMT is left out: \(noDXMTBuildReason)"
    }

    /// Why Apply leaves the ticked GPTK rows out while it goes ahead with
    /// the rest: no session, or no version Apple offers. They stay ticked
    /// for later, as DXMT's do.
    public var gptkLeftOutReason: String? {
        guard let reason = gptkBlockedReason, !run.isRunning, !plannedJobs().isEmpty else { return nil }
        return "GPTK is left out: \(reason)"
    }

    /// Every part of the ticked rows Apply leaves out, and why: GPTK or
    /// DXMT that cannot go now, GPTK whose terms the user declined, and the
    /// GPTK folders a ticked GPU identity leaves out, and Cuvee's DXMT a
    /// ticked GPU identity leaves on its earlier card.
    public var leftOutReasons: [String] {
        let identity =
            run.isRunning
            ? []
            : runners.filter { isSelected($0.path, in: .wine) }.flatMap(identityLeftOut) + dxmtKeepsEarlierCard
        return [gptkLeftOutReason ?? gptkTermsReason, dxmtLeftOutReason].compactMap { $0 } + gptkLicenceReasons
            + identity
    }

    /// Why ticked GPTK rows were left out for their build's licence, by
    /// version; none while a run goes or once Apply asks again.
    private var gptkLicenceReasons: [String] {
        guard !run.isRunning, !selection[.gptk, default: []].isEmpty else { return [] }
        return licenceLeftOut.sorted { $0.key < $1.key }.map(\.value)
    }

    /// Why the ticked GPTK rows were left out when the user declined
    /// Apple's terms; nil once Apply asks again or none is ticked.
    private var gptkTermsReason: String? {
        guard declinedGPTKTerms, !run.isRunning, !selection[.gptk, default: []].isEmpty else { return nil }
        return Self.gptkTermsDeclined
    }

    /// The GPTK folders a GPU identity run on `runner` leaves out, as the
    /// engine does: those whose D3DMetal is no build it knows, each in its
    /// plain line; the engine's reason goes to the Log.
    public func identityLeftOut(of runner: Runner) -> [String] {
        runner.gptkFolders.compactMap { folder in
            guard case .unsupported = folder.identity else { return nil }
            return UnsupportedPart(part: UnsupportedPart.d3dmetal(of: folder)).line
        }
    }

    /// Why the ticked GPTK rows cannot go now; nil when none is ticked or
    /// they can. Only a CrossOver's install asks Apple: bottles alone copy
    /// from a CrossOver that has Cuvee's GPTK.
    private var gptkBlockedReason: String? {
        guard !ticked(in: .gptk).runners.isEmpty else { return nil }
        if appleSession == nil {
            return sessionCheck == .done ? Self.signInForGPTK : Self.waitingForKeychain
        }
        switch gptkVersions {
        case .loaded(let versions) where !versions.isEmpty:
            return gptkPickerVersions.isEmpty ? "Apple lists no GPTK \(Self.gptkPickerFloor).0 or newer." : nil
        case .idle, .loading, .loaded: return "Waiting for the list of GPTK versions."
        case .signInNeeded(let why), .notEntitled(let why), .noneListed(let why), .failed(let why): return why
        }
    }

    private var dxmtTickedWithoutBuild: Bool {
        !selection[.dxmt, default: []].isEmpty && (dxmtRunnersWithoutBuild || dxmtBuilds.value == nil)
    }

    /// Bottles ticked in `section` on no CrossOver's page, so their copies
    /// have nowhere to come from. A page's tick always has its source: the
    /// page takes only a tick its CrossOver can serve, and unticking that
    /// CrossOver's row takes the bottle's tick with it.
    private func bottlesWithoutPage(in section: PatchSection) -> Bool {
        ticked(in: section).bottles.contains { page(of: $0, in: section) == nil }
    }

    /// Runners ticked for DXMT with no build to install.
    private var dxmtRunnersWithoutBuild: Bool {
        runners.contains { isSelected($0.path, in: .dxmt) && chosenDXMTBuild(for: $0) == nil }
    }

    /// True while the window shows the last run's outcome: from its end
    /// until the user ticks or unticks a row, and whenever nothing is
    /// ticked. Rows left out of the run stay ticked under it.
    public var showsOutcome: Bool {
        guard case .finished = run else { return false }
        return tickedCount == 0 || !ticksChangedSinceRun
    }

    /// True when the disk can be checked again: not while a run or another
    /// check is on, so two checks never overlap.
    public var canCheckAgain: Bool {
        !run.isRunning && !detection.isLoading
    }

    /// Checks the disk again because the user asked: what a refused job
    /// kept from earlier is let go, and the check says what is there now.
    public func checkAgain() async {
        guard canCheckAgain else { return }
        letGoOfLastRun()
        await refresh()
    }

    /// Lets go of what a refused job kept and of what the last run said of
    /// each row: that was true then, a check says what is there now, and
    /// Activity keeps the run.
    private func letGoOfLastRun() {
        refusedForAppManagement = false
        results = [:]
        resultNotes = [:]
        if case .finished = run { run = .idle }
    }

    // MARK: - App Management

    /// True when macOS will not let Cuvee change a runner's bundle until the
    /// user turns on App Management for Cuvee: a job was refused for it, or
    /// a check of the disk found it.
    public var needsAppManagement: Bool {
        refusedForAppManagement
            || runners.contains { runner in runner.blockers.contains { $0.kind == .needsAppManagement } }
    }

    /// What the user does in the pane, said in one line beside the button
    /// that opens it.
    public static let appManagementGuide =
        "In App Management, turn on Cuvee, or add it with + if it is not listed. macOS asks for your password."

    /// Why a row was left alone when its job was stopped for want of App
    /// Management; the row puts "Left alone:" before it.
    public static let waitsForAppManagement = "Cuvee needs App Management first."

    /// Opens Privacy & Security › App Management in System Settings.
    public func openAppManagementSettings() {
        settings.open(.appManagement)
        appendLog("Opened System Settings › Privacy & Security › App Management.")
    }

    /// Cuvee is in front again. While it needs App Management, that is when
    /// the permission may have changed, however the user went to turn it
    /// on: Cuvee's button, macOS's notification or System Settings itself.
    /// macOS sends no event when it changes, so Cuvee lists the runners
    /// again then, quietly, as a read the user did not ask for. The listing
    /// asks `access(2)` and writes nothing, so coming back never makes macOS
    /// refuse a write and show its notification again. One that still finds
    /// the refusal leaves the window as it was; only one that no longer
    /// does lets go of the refusal and of what the refused run said.
    public func becameActive() async {
        guard needsAppManagement, canReadAgain else { return }
        await relist()
        // A run may have started while the runners were listed.
        guard canReadAgain, !runners.contains(where: { $0.blockers.contains { $0.kind == .needsAppManagement } })
        else { return }
        letGoOfLastRun()
    }

    /// Number of changes queued: the rows ticked or turned off across all
    /// sections, and the pages put back, each of which is one change.
    public var tickedCount: Int {
        selection.values.reduce(pagesPutBack.count + rowsTurnedOff.count) { $0 + $1.count }
    }

    /// How many changes are queued and for which runners, so a page that
    /// shows none of them still says whose they are: "3 changes queued for
    /// CrossOver Preview and 1 bottle".
    public var queuedSummary: String {
        let count = tickedCount
        guard count > 0 else { return "No changes queued" }
        let ticked = Set(selection.values.joined()).union(pagesPutBack).union(rowsTurnedOff.map(\.target))
        var owners = runners.filter { ticked.contains($0.path) }.map(\.name)
        let bottles = ticked.filter { target in !runners.contains { $0.path == target } }
        // A bottle's GPTK or DXMT change says whose build it copies, in
        // section and page order.
        var paged = Set<URL>()
        for section in PatchSection.allCases {
            guard let copier = section.copier else { continue }
            let pages = Dictionary(grouping: bottles.compactMap { page(of: $0, in: section) }, by: \.path)
            for crossOver in runners where pages[crossOver.path] != nil {
                let count = pages[crossOver.path, default: []].count
                owners.append(
                    (count == 1 ? "1 bottle" : "\(count) bottles") + " with \(crossOver.name)'s \(copier.title)")
            }
            paged.formUnion(bottles.filter { page(of: $0, in: section) != nil })
        }
        let others = bottles.count - paged.count
        if others > 0 { owners.append(others == 1 ? "1 bottle" : "\(others) bottles") }
        let changes = count == 1 ? "1 change queued" : "\(count) changes queued"
        return "\(changes) for \(owners.formatted(.list(type: .and)))"
    }

    // MARK: - GPTK and Apple sign-in

    /// What the read of the kept session gave.
    private typealias SessionRead = Result<AppleSession?, any Error>

    /// Reads the kept session on a background queue, since the Keychain
    /// call blocks until any prompt is answered. A session signed in while
    /// it read is newer and stays. One that cannot be read leaves the
    /// window signed out, with the reason in the Log.
    private func loadSession(from store: any SessionStore, patience: Duration) async {
        // Says it waits only if the read has not ended by then.
        Task {
            try? await Task.sleep(for: patience)
            if sessionCheck == .checking { sessionCheck = .waitingForKeychain }
        }
        let read = await withCheckedContinuation { (done: CheckedContinuation<SessionRead, Never>) in
            DispatchQueue.global(qos: .userInitiated).async { done.resume(returning: Result { try store.load() }) }
        }
        switch read {
        case .success(let kept):
            if appleSession == nil { appleSession = kept }
        case .failure(let error):
            appendLog("\(Self.sessionNotRead) \(error.localizedDescription)")
        }
        sessionCheck = .done
        sayGPTKListOffline()
    }

    /// Asks the window for Apple's sign-in sheet.
    public func requestSignIn() {
        // Until the Keychain answers, the user may already be signed in.
        guard sessionCheck == .done else { return }
        isSignInRequested = true
    }

    /// The user closed the sign-in sheet without signing in. A call waiting
    /// for the sign-in is dropped; the section keeps saying why it stopped.
    public func signInCancelled() {
        isSignInRequested = false
        retryAfterSignIn = nil
    }

    /// Takes the cookies of a finished sign-in, keeps them in the session
    /// store and checks them by asking Apple for the downloads. A call Apple
    /// stopped for want of a sign-in is made once more.
    ///
    /// Nothing here asks for the sheet again: a session Apple refuses right
    /// after a sign-in is shown with its reason, never as a loop of sheets.
    public func signedIn(with cookies: [SessionCookie]) async {
        isSignInRequested = false
        let session = AppleSession(cookies: AppleSession.appleCookies(from: cookies), signedInAt: .now)
        appleSession = session
        do {
            try sessionStore.save(session)
        } catch {
            notice = "Signed in, but the session could not be kept: \(error.localizedDescription)"
        }
        appendLog("Signed in to Apple Developer (\(session.cookies.count) cookies kept)")
        await loadGPTKVersions(asksForSignIn: false)
        await retryIfSignedIn()
    }

    /// Makes the call Apple stopped again, once there is a new session and
    /// nothing else runs; a sign-in during Apply waits for Apply to end. A
    /// listing needs nothing more: signing in lists the downloads anyway.
    private func retryIfSignedIn() async {
        guard !run.isRunning, let retry = retryAfterSignIn, appleSession != nil else { return }
        retryAfterSignIn = nil
        if case .installs(let installs) = retry {
            licenceLeftOut = [:]
            licenceSettled = []
            await retryPastLicences(installs)
        }
    }

    /// Makes `installs` again once the licence of each build is answered,
    /// as Apply asks for them, leaving out the builds not agreed to.
    private func retryPastLicences(_ installs: [GPTKInstall]) async {
        afterLicences = .installs(installs)
        guard await askedLicences(of: installJobs(installs)), appleSession != nil else { return }
        // The run the sign-in stopped unticked its rows; a build left out
        // is still to do, so its rows are ticked again, saying why.
        for install in installs where licenceLeftOut[install.version.id] != nil {
            selection[.gptk, default: []].formUnion(install.runners + install.bottles)
            if let source = install.source {
                for bottle in install.bottles { bottlePages[.gptk, default: [:]][bottle] = source }
            }
        }
        // Made after the licences: a download may have renewed Apple's
        // cookies.
        let jobs = installJobs(installs).filter { !isLeftOutForLicence($0) }
        guard !jobs.isEmpty else { return }
        await perform(jobs, labels: jobs.map { _ in .gptk }, asksForSignIn: false, continuing: lastRunKeys)
    }

    /// The jobs that make `installs`, with the session there is now.
    private func installJobs(_ installs: [GPTKInstall]) -> [Job] {
        installs.map {
            Job.installGPTK(
                version: $0.version, session: appleSession, runners: $0.runners, bottles: $0.bottles,
                source: $0.source, cards: cards(of: $0.runners))
        }
    }

    /// Forgets the session, here and in the session store.
    public func signOut() {
        forgetSession()
        retryAfterSignIn = nil
        gptkVersions = .idle
        gptkPicks = [:]
        selection[.gptk] = []
        // The switches queued to go on after it cannot any more.
        pruneSelection()
        pagesTurnedOn = []
        appendLog("Signed out of Apple Developer")
    }

    private func forgetSession() {
        appleSession = nil
        try? sessionStore.delete()
    }

    /// Asks Apple for the downloads. When Apple asks to sign in again, the
    /// sign-in sheet is asked for and the listing made again after it.
    public func loadGPTKVersions() async {
        await loadGPTKVersions(asksForSignIn: true)
    }

    func loadGPTKVersions(asksForSignIn: Bool) async {
        guard appleSession != nil else { return }
        guard let session = liveSession() else {
            sessionEnded(Self.signInExpired, retry: asksForSignIn ? .listing : nil)
            return
        }
        appendLog(Self.askingForDownloads(session))
        let before = gptkVersions.value
        gptkVersions = .loading
        let reply = await engine.listGPTKVersions(session: session)
        keepReturned(reply.cookies)
        do {
            gptkVersions = .loaded(try reply.result.get())
            settleGPTKPicks(listedBefore: before)
            settlePickTicks()
            if before == nil { keepNewerGPTK() }
            queueWhatBecamePossible()
            await loadKeptGPTK()
        } catch EngineError.appleSessionExpired(let message) {
            sessionEnded(message, retry: asksForSignIn ? .listing : nil)
        } catch EngineError.gptkNotEntitled(let message) {
            gptkVersions = .notEntitled(message)
        } catch EngineError.noGPTKListed(let message) {
            gptkVersions = .noneListed(message)
        } catch {
            gptkVersions = .failed(error.localizedDescription)
        }
    }

    /// Said when the account cookie has expired by its own date, so the app
    /// does not ask Apple at all.
    static let signInExpired = "The Apple sign-in has expired. Sign in again."

    /// The session to hand the engine: without the cookies that have
    /// expired, which are forgotten in the store too. Nil when the account
    /// cookie itself is gone, so Apple cannot know the user.
    private func liveSession() -> AppleSession? {
        guard let session = appleSession else { return nil }
        let live = session.droppingExpired(at: now())
        if live != session { keep(live) }
        return live.hasAccountCookie ? live : nil
    }

    /// Takes the engine's cookies after a call to Apple into the session
    /// and its store. Nothing of a cookie's value is logged.
    private func keepReturned(_ returned: [ReturnedCookie]?) {
        guard let returned, let session = appleSession else { return }
        let merged = session.merging(returned)
        if merged != session { keep(merged) }
    }

    private func keep(_ session: AppleSession) {
        appleSession = session
        do {
            try sessionStore.save(session)
        } catch {
            notice = "The Apple session could not be kept: \(error.localizedDescription)"
        }
    }

    /// Apple no longer accepts the session. It is forgotten, the section
    /// says why with the engine's sentence, and with a call to make again,
    /// the sheet is asked for.
    private func sessionEnded(_ message: String, retry: Retry?) {
        forgetSession()
        gptkVersions = .signInNeeded(message)
        appendLog(message)
        // A later install of the same Apply joins the earlier ones, so the
        // sign-in makes every one of them again.
        if case .installs(let earlier)? = retryAfterSignIn, case .installs(let more)? = retry {
            retryAfterSignIn = .installs(earlier + more)
        } else {
            retryAfterSignIn = retry
        }
        guard retry != nil else { return }
        if run.isRunning {
            waitsForSignIn = true
        } else {
            isSignInRequested = true
        }
    }

    // MARK: - Cuvee's own terms

    /// The user agrees to Cuvee's terms: kept, and the pages show.
    public func agreeToTerms() {
        guard isAskingForTerms else { return }
        termsStore.agree(toTerms: CuveeTerms.version)
        isAskingForTerms = false
        appendLog("Agreed to Cuvee's terms")
    }

    // MARK: - Apple's GPTK terms

    /// Why the ticked GPTK rows were left out of the last Apply, and how
    /// to go on.
    static let gptkTermsDeclined =
        "GPTK is left out: Apple's terms were not accepted. Apply asks for them again."

    /// The user's answer to Apple's terms. Accepting is kept and Apply goes
    /// on; declining leaves GPTK ticked and runs the other changes. Only the
    /// first answer to one question counts: the sheet's binding answers
    /// "no" again as it closes.
    public func answerGPTKTerms(accepted: Bool) async {
        guard isAskingForGPTKTerms else { return }
        isAskingForGPTKTerms = false
        guard accepted else {
            declinedGPTKTerms = true
            appendLog("Apple's GPTK terms were not accepted; GPTK was left out")
            await applyJobs(plannedJobs().filter { !Self.downloadsGPTK($0) })
            return
        }
        termsStore.acceptGPTKTerms()
        appendLog("Accepted Apple's GPTK terms")
        await apply()
    }

    // MARK: - Apple's GPTK licence

    /// The sheet's title for the licence of GPTK `version`.
    public static func gptkLicenceTitle(_ version: String) -> String {
        "Apple's licence for GPTK \(version)"
    }
    /// The sheet's line under its title.
    public static let gptkLicenceLine =
        "Cuvee installs this build only once you agree. Your answer is kept for this build; another build asks again."
    /// Why GPTK `version`'s rows were left out when the user did not agree.
    public static func gptkLicenceDeclined(_ version: String) -> String {
        "GPTK is left out: Apple's licence for \(version) was not agreed to. Apply shows it again."
    }
    /// Why GPTK `version`'s rows were left out when its licence cannot be
    /// read, and so cannot be shown.
    public static func gptkLicenceUnreadable(_ version: String) -> String {
        "GPTK \(version) is left out: its licence could not be read, so Cuvee cannot ask you to agree to it."
    }
    /// Why they were left out when the agreement could not be kept.
    static func gptkAgreementNotKept(_ version: String, _ why: String) -> String {
        "GPTK \(version) is left out: your agreement to Apple's licence could not be kept (\(why))."
    }

    /// Where Apply goes after asking about one build's licence.
    private enum LicenceStep {
        /// Agreed to before, or no licence: the build installs.
        case settled
        /// The user is to be asked.
        case asks(build: String, rtf: Data)
        /// The build is left out, with why.
        case leftOut(String)
        /// Apply ends here: its download was cancelled.
        case stop
    }

    /// Where `version`'s build stands with its licence, downloading its
    /// image first when it is not kept. A download that fails for another
    /// reason than a cancel leaves the build to its install, which meets
    /// the same failure where the window already handles it, and which the
    /// engine refuses for a licence not agreed to.
    private func licenceStep(of version: GPTKVersion, rows: [URL]) async -> LicenceStep {
        do {
            var licence = try await engine.gptkLicence(version)
            if licence == .notKept {
                guard let session = liveSession() else { return .settled }
                switch await fetch(version, session: session, rows: rows) {
                case .kept: licence = try await engine.gptkLicence(version)
                case .cancelled: return .stop
                case .failed: return .settled
                }
            }
            switch licence {
            case .unlicensed, .agreed, .notKept: return .settled
            case .asks(let build, let rtf):
                // Text the engine takes for RTF that AppKit cannot lay out
                // would leave the sheet nothing to agree to.
                guard LicenceText.styled(rtf) != nil else {
                    let reason = Self.gptkLicenceUnreadable(version.version)
                    appendLog(reason)
                    return .leftOut(reason)
                }
                return .asks(build: build, rtf: rtf)
            }
        } catch EngineError.gptkLicenceUnreadable(let message) {
            appendLog(message)
            return .leftOut(Self.gptkLicenceUnreadable(version.version))
        } catch {
            appendLog("Failed: \(error.localizedDescription)")
            return .settled
        }
    }

    /// How a download for a licence ended.
    private enum FetchEnd {
        case kept, cancelled, failed
    }

    /// Downloads `version`'s image so its licence can be shown, as a run
    /// shows a download: one GPTK line with the engine's steps, the bar on
    /// `rows`, and Cancel. The window's run state comes back as it was.
    private func fetch(_ version: GPTKVersion, session: AppleSession, rows: [URL]) async -> FetchEnd {
        let before = (run, runJobs)
        let cancellation = Cancellation()
        self.cancellation = cancellation
        runJobs = [JobProgress(id: 0, section: .gptk, isRestore: false, targets: owners(of: rows), state: .running)]
        run = .running(step: "Starting")
        defer {
            self.cancellation = nil
            isCancelling = false
            download = nil
            (run, runJobs) = before
        }
        do {
            for try await event in engine.fetchGPTK(version, session: session, cancellation: cancellation) {
                switch event {
                case .step(let step):
                    run = .running(step: step)
                    runJobs[0].steps.append(step)
                    download = nil
                case .log(let line):
                    appendLog(line)
                case .progress(let now):
                    download = RunningDownload(section: .gptk, targets: rows, progress: now)
                case .cookies(let returned):
                    keepReturned(returned)
                case .finished, .notes:
                    break
                }
            }
            return .kept
        } catch EngineError.cancelled(let message) {
            appendLog(message)
            return .cancelled
        } catch EngineError.appleSessionExpired {
            // The install meets it too, and asks for the sign-in, saying
            // why, with the install to make again after it.
            return .failed
        } catch {
            appendLog("Failed: \(error.localizedDescription)")
            return .failed
        }
    }

    /// The user's answer to a build's licence. Agreeing is kept for that
    /// build and Apply goes on; not agreeing leaves that build's rows out,
    /// ticked, and runs the rest. Only the first answer to the question
    /// asked counts: a sheet that closes answers "no" again, which must not
    /// answer the next build's question.
    public func answerGPTKLicence(agreed: Bool, to question: GPTKLicenceQuestion) async {
        guard gptkLicenceQuestion == question else { return }
        gptkLicenceQuestion = nil
        let version = question.version
        if agreed {
            do {
                try await engine.agreeGPTKLicence(version, build: question.build)
                appendLog("Agreed to Apple's licence for GPTK \(version.version)")
            } catch {
                appendLog("Failed: \(error.localizedDescription)")
                licenceLeftOut[version.id] = Self.gptkAgreementNotKept(version.version, error.localizedDescription)
            }
        } else {
            appendLog("Apple's licence for GPTK \(version.version) was not agreed to; it was left out")
            licenceLeftOut[version.id] = Self.gptkLicenceDeclined(version.version)
        }
        switch afterLicences {
        case .apply: await applyPastQuestions()
        case .installs(let installs): await retryPastLicences(installs)
        }
    }

    /// Hosts the sign-in page loaded frames from, in this launch.
    public private(set) var signInFrameHosts: Set<String> = []

    /// Logs, once per host, a frame Apple's sign-in page loaded: the host
    /// only, never the address, so it can show which hosts the sign-in flow
    /// needs without recording anything about the account.
    public func noteSignInFrameHost(_ host: String) {
        let host = host.lowercased()
        guard signInFrameHosts.insert(host).inserted else { return }
        appendLog("Sign-in page loaded a frame from \(host)")
    }

    // MARK: - DXMT

    /// DXMT's releases, in the engine's order: newest first. The first is
    /// the default; an older one stays choosable to go back to it.
    public var dxmtStableBuilds: [DXMTBuild] {
        dxmtBuilds.value?.filter(\.isRelease) ?? []
    }

    /// The recent builds of main the engine offers, in its order. Often
    /// none, which is not an error.
    public var dxmtRecentBuilds: [DXMTBuild] {
        dxmtBuilds.value?.filter { !$0.isRelease } ?? []
    }

    /// What the Build picker adds to `build` for `runner`: "Intel only"
    /// where the runner runs Arm bottles and the listing says the build has
    /// no Arm files for them; nil anywhere else, a release included, whose
    /// listing does not say.
    public func dxmtBuildMark(_ build: DXMTBuild, for runner: Runner) -> String? {
        runner.armBottles && build.armFiles == false ? Self.dxmtIntelOnly : nil
    }

    /// The Build picker's mark on a build without Arm files.
    public static let dxmtIntelOnly = "Intel only"

    /// Why no DXMT build is chosen.
    var noDXMTBuildReason: String {
        switch dxmtBuilds {
        case .failed: return "DXMT's builds could not be listed."
        case .loaded(let builds):
            return builds.isEmpty ? "No DXMT build is listed." : "No DXMT release is listed. Choose a recent build."
        case .idle, .loading: return "Waiting for the list of DXMT builds."
        }
    }

    /// What Yaagl's DXMT row says in place of the Direct3D 12 switch, in
    /// the engine's words: the engine puts the DLL into CrossOver only.
    public static let yaaglD3D12 = "Yaagl's launcher does not use Direct3D 12."
    /// Why no bottle takes the WINELOADER switch: only the runner's files change.
    public static let wineloaderNoBottles = "Hiding WINELOADER changes CrossOver's own files, not a bottle's."
    /// Why no bottle takes the launcher variables switch: only CrossOver's
    /// launcher changes.
    public static let launcherEnvNoBottles =
        "Starting launcher apps with the bottle's variables changes CrossOver's launcher, not a bottle."
    /// Why no bottle takes the CPU switch: only CrossOver's ntdll.so
    /// changes, which every Intel bottle of the runner then loads.
    public static let cpuFeaturesNoBottles =
        "Filling in CPU features changes CrossOver's own ntdll.so, not a bottle."
    /// Why no bottle takes the video switch: only CrossOver's decoder
    /// changes, which every Intel bottle of the runner then uses.
    public static let videoDecoderNoBottles =
        "Fixing in-game videos changes CrossOver's own files, not a bottle."
    /// Why no bottle takes the shader cache switch: only CrossOver's files
    /// change, which every bottle of the runner then uses.
    public static let shaderCacheNoBottles =
        "Keeping more compiled shaders changes CrossOver's own ntdll.so, not a bottle."
    /// Why no bottle takes the ray tracing switch, for the same reason.
    public static let rayTracingNoBottles =
        "Fixing ray tracing crashes changes CrossOver's own ntdll.so, not a bottle."
    /// Why no bottle takes the frame generation switch: it is one line in
    /// CrossOver's launcher, and each bottle's DLSS setting decides.
    public static let frameGenerationNoBottles =
        "Multi frame generation changes CrossOver's own launcher, not a bottle."

    /// Why a runner's GPTK or DXMT would not be used yet and how to change
    /// that, or nil. It never blocks the install: it is valid ahead of time.
    public func usageNote(of runner: Runner, in section: PatchSection) -> String? {
        switch (runner.kind, section) {
        case (.crossover, .dxmt):
            return familyUses(.dxmt, runner.kind)
                ? nil : "No bottle uses DXMT yet. In CrossOver, set a bottle's graphics backend to DXMT."
        case (.crossover, .gptk):
            return familyUses(.d3dmetal, runner.kind)
                ? nil : "No bottle uses D3DMetal yet. In CrossOver, set a bottle's graphics backend to D3DMetal."
        case (.yaagl, .dxmt):
            if runner.dxmt == .absent { return "This edition has no DXMT yet; installing adds it." }
            switch runner.renderBackend {
            case .d3dmetal?, .other?:
                let backend = runner.renderBackend?.title ?? ""
                return "Yaagl runs this edition with \(backend), so it won't use DXMT until you pick a DXMT "
                    + "Wine build in Yaagl."
            case .dxmt?, .unset?, nil:
                return nil
            }
        default:
            return nil
        }
    }

    /// What a runner's Bottles section says when it has no row: none
    /// found invites making one; some found that use neither D3DMetal nor
    /// DXMT says how to change that. Where Arm bottles are left off the
    /// page, it speaks of Intel bottles, the ones the runner runs. Nil when
    /// it has rows.
    public func bottlesEmptyNote(on runner: Runner) -> String? {
        let kind = runner.kind
        guard pageBottles(on: runner).isEmpty else { return nil }
        let which = hiddenArmBottles(on: runner).isEmpty ? kind.title : BottleArch.intel.title
        guard !runnableBottles(on: runner).isEmpty else {
            return "No \(which) bottles yet. Create one in \(kind.title), then come back."
        }
        return "None of your \(which) bottles uses D3DMetal or DXMT. In \(kind.title), set a bottle's "
            + "graphics backend to one of them."
    }

    /// The line under a runner's Bottles section naming the bottles it
    /// leaves off its page because it cannot run Arm bottles: one or two by
    /// name, which fit one line beside the reason, more by how many. Nil
    /// when none is left off.
    public func hiddenArmBottlesNote(on runner: Runner) -> String? {
        let hidden = hiddenArmBottles(on: runner).map(\.name)
        let why = "\(runner.cannotRunArmBottles)."
        switch hidden.count {
        case 0: return nil
        case 1: return "\(hidden[0]) is not shown: \(why)"
        case 2: return "\(hidden[0]) and \(hidden[1]) are not shown: \(why)"
        default: return "\(hidden.count) Arm bottles are not shown: \(why)"
        }
    }

    private func familyUses(_ backend: GraphicsBackend, _ kind: RunnerKind) -> Bool {
        bottles.contains { $0.runner == kind && $0.backend == backend }
    }

    /// Lists DXMT's builds again. A runner's pick the new list no longer
    /// holds gives way to its default build, and so does one that has
    /// become its default, since the picker shows that one at its top.
    public func loadDXMTBuilds() async {
        let before = dxmtBuilds.value
        dxmtBuilds = .loading
        let listing: DXMTListing
        do {
            listing = try await engine.listDXMTBuilds()
        } catch {
            dxmtBuilds = .failed(error.localizedDescription)
            return
        }
        dxmtBuilds = .loaded(listing.builds)
        // A release first, so a newer one never passes unseen behind the
        // older one the picker offers as latest.
        for held in listing.heldBackReleases {
            appendLog("DXMT \(held.tag) is held back: \(held.why)")
        }
        for held in listing.heldBack {
            appendLog("\(held.mirrorName) is held back: \(held.why)")
        }
        // Only a CrossOver that runs Arm bottles has a use for Arm files.
        if runners.contains(where: \.armBottles) {
            for build in listing.intelOnly {
                appendLog("\(build.mirrorName) is for Intel bottles only: \(build.why)")
            }
        }
        settleDXMTPicks(listedBefore: before)
        settlePickTicks()
        queueWhatBecamePossible()
        await loadKeptDXMT()
    }

    // MARK: - Running jobs

    /// Runs every planned job, one after another, then checks the disk again
    /// so the rows show what is really there now.
    ///
    /// Before the first GPTK download, Apple's terms are asked for instead,
    /// and nothing runs until the user answers; declining runs the rest.
    /// Then each GPTK build's licence is asked for, once its image is kept,
    /// before anything runs: a build not agreed to is left out, ticked.
    public func apply() async {
        guard applyBlockedReason == nil else { return }
        declinedGPTKTerms = false
        licenceLeftOut = [:]
        licenceSettled = []
        await applyPastQuestions()
    }

    /// Apply past the questions answered so far: Apple's terms, then each
    /// GPTK build's licence, then the jobs.
    private func applyPastQuestions() async {
        afterLicences = .apply
        if !termsStore.acceptedGPTKTerms, plannedJobs().contains(where: Self.downloadsGPTK) {
            isAskingForGPTKTerms = true
            return
        }
        guard await askedLicences(of: plannedJobs()) else { return }
        // Planned again: a download may have renewed Apple's cookies.
        await applyJobs(plannedJobs().filter { !isLeftOutForLicence($0) })
    }

    /// Asks for the licence of each build `jobs` download that is not yet
    /// settled, downloading its image first when needed. True once every
    /// one is agreed to, unlicensed or left out; false while the window
    /// asks, or when a download was cancelled.
    private func askedLicences(of jobs: [Job]) async -> Bool {
        for (version, rows) in Self.downloadedVersions(jobs)
        where licenceLeftOut[version.id] == nil && !licenceSettled.contains(version.id) {
            switch await licenceStep(of: version, rows: rows) {
            case .settled:
                licenceSettled.insert(version.id)
            case .asks(let build, let rtf):
                gptkLicenceQuestion = GPTKLicenceQuestion(version: version, build: build, rtf: rtf)
                return false
            case .leftOut(let reason):
                licenceLeftOut[version.id] = reason
            case .stop:
                return false
            }
        }
        return true
    }

    /// Runs `jobs` as Apply, keeping ticked the rows it leaves out.
    private func applyJobs(_ jobs: [Job]) async {
        guard !jobs.isEmpty else { return }
        var leftOut: [PatchSection: Set<URL>] = [:]
        if gptkLeftOutReason != nil || declinedGPTKTerms { leftOut[.gptk] = selection[.gptk] }
        for job in plannedJobs() where isLeftOutForLicence(job) {
            leftOut[.gptk, default: []].formUnion(job.targets.filter { isSelected($0, in: .gptk) })
        }
        if dxmtLeftOutReason != nil { leftOut[.dxmt] = selection[.dxmt] }
        let ticked = selection
        let putBacks = plannedPutBacks
        let turnedOff = plannedTurnedOff
        // Whatever this run leaves is the user's to queue again.
        pagesTurnedOn = []
        awaitingLicence = []
        // Settled as soon as the jobs end, before the check of the disk that
        // follows, so the footer never shows a run's outcome beside the
        // changes it just made as still queued.
        let pageOf = { (job: Job) in
            putBacks.first { $0.job == job }?.page ?? turnedOff.first { $0.job == job }?.row.page
        }
        await perform(jobs, labels: jobs.map(Self.section(of:)), asksForSignIn: true, pageOf: pageOf) { [self] in
            // A change the cancel or a missing App Management kept from
            // running is still to do, picks and all. Only rows the user
            // ticked stay ticked: a Wine job's bottles follow its row.
            for (key, outcome) in results
            where (Self.leftToDo(outcome) || awaitingLicence.contains(key))
                && ticked[key.section, default: []].contains(key.target)
            {
                leftOut[key.section, default: []].insert(key.target)
            }
            selection = leftOut
            // A page put back only in part is still to be put back.
            let stopped = putBacks.filter { page, job in
                job.targets.contains { target in
                    results[rowKey(Self.section(of: job), target, of: job, restoredOn: page)].map(Self.leftToDo) == true
                }
            }
            pagesPutBack = Set(stopped.map(\.page))
            rowsTurnedOff = Set(turnedOff.map(\.row).filter { results[$0].map(Self.leftToDo) == true })
            pickTicks = pickTicks.filter { isSelected($0.key.target, in: $0.key.section) }
            forgetD3D12ChoiceUnlessQueued()
        }
    }

    /// The runner whose switch in front of D3DMetal `job` turns on but which
    /// waited on a GPTK install that `jobs`, this run, holds none of or that
    /// did not finish; nil for any other job, which runs.
    private func waitedOnGPTK(_ job: Job, in jobs: [Job]) -> URL? {
        let path: URL
        switch job {
        case .setRayTracing(let runner, true), .setFrameGeneration(let runner, true): path = runner
        default: return nil
        }
        guard let runner = runners.first(where: { $0.path == path }), waitsOnGPTK(Self.section(of: job), runner)
        else { return nil }
        let installs = jobs.contains {
            if case .installGPTK(_?, _, let runners, _, _, _) = $0 { runners.contains(path) } else { false }
        }
        guard installs else { return path }
        switch results[ResultKey(.gptk, path)] {
        case .done?, .unchanged?, .partlyDone?: return nil
        case .refused?, .failed?, .cancelled?, nil: return path
        }
    }

    /// True for an outcome that left the row as it was with its change
    /// still to do: cancelled, or refused until App Management is granted.
    static func leftToDo(_ outcome: Outcome) -> Bool {
        outcome == .cancelled || outcome == .refused(waitsForAppManagement)
    }

    private static func downloadsGPTK(_ job: Job) -> Bool {
        if case .installGPTK(_?, _, _, _, _, _) = job { return true }
        return false
    }

    /// Each GPTK version `jobs` download, once, in their order, with the
    /// rows of its jobs, which show its download.
    static func downloadedVersions(_ jobs: [Job]) -> [(GPTKVersion, [URL])] {
        var versions: [(GPTKVersion, [URL])] = []
        for job in jobs {
            guard case .installGPTK(let version?, _, _, _, _, _) = job else { continue }
            if let index = versions.firstIndex(where: { $0.0.id == version.id }) {
                versions[index].1 += job.targets
            } else {
                versions.append((version, job.targets))
            }
        }
        return versions
    }

    /// Whether Apply leaves `job` out for its build's licence.
    private func isLeftOutForLicence(_ job: Job) -> Bool {
        guard case .installGPTK(let version?, _, _, _, _, _) = job else { return false }
        return licenceLeftOut[version.id] != nil
    }

    /// Asks the running Apply to stop. The engine still reports every
    /// target; one it did not get to stays as it was.
    public func cancelRun() {
        guard let cancellation, !isCancelling else { return }
        cancellation.cancel()
        isCancelling = true
        appendLog("Cancelling")
    }

    /// Puts back everything on `runner`'s page that Restore Originals can,
    /// as one run: Cancel ends all of it, and the outcome counts every row,
    /// also those it leaves alone.
    public func restoreAll(of runner: Runner) async {
        guard canRestoreAll(of: runner) else { return }
        let rows = rowsToRestore(on: runner)
        let jobs = rows.compactMap { restoreJob($0.target, in: $0.section) }
        guard jobs.count == rows.count else { return }
        await perform(
            jobs, labels: rows.map(\.section), asksForSignIn: true, leftAlone: rowsLeftAlone(on: runner),
            pageOf: { _ in runner.path })
    }

    /// The runner's own rows with something to put back, whether or not
    /// something holds the runner now.
    func restorableSections(of runner: Runner) -> [PatchSection] {
        var sections = sections(of: runner).filter { hasRestore(runner: runner, in: $0) }
        // Turning multi frame generation off takes the pacing line out too.
        if sections.contains(.frameGeneration) { sections.removeAll { $0 == .framePacing } }
        return sections
    }

    private func restoreJob(_ target: URL, in section: PatchSection) -> Job? {
        let isRunner = runners.contains { $0.path == target }
        switch section {
        case .wine:
            guard let runner = runners.first(where: { $0.path == target }) else { return nil }
            return .restoreWineIdentity(runner: target, bottles: identityRestoreBottles(of: runner))
        case .gptk:
            return .restoreGPTK(runners: isRunner ? [target] : [], bottles: isRunner ? [] : [target])
        case .dxmt:
            return .restoreDXMT(runners: isRunner ? [target] : [], bottles: isRunner ? [] : [target])
        case .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            return isRunner ? Self.switchOff(section, of: target) : nil
        }
    }

    /// What the window says on every page while jobs run: what Cuvee is
    /// working on, since every control waits for it. Nil when nothing runs.
    public var busyNote: String? {
        guard !runTargets.isEmpty else { return nil }
        let names = runTargets.map(name(of:))
        return "Cuvee is working on \(names.formatted(.list(type: .and))). Changes wait until it is done."
    }

    /// The name the window gives the runner or bottle at `target`.
    func name(of target: URL) -> String {
        runners.first { $0.path == target }?.name ?? bottles.first { $0.path == target }?.name
            ?? target.lastPathComponent
    }

    /// Families whose bottles the Wine section lists, because they follow a
    /// Wine job: those that have bottles and have any found. A Yaagl
    /// edition's prefix is part of the runner, so it never gets bottle rows
    /// there.
    public var wineBottleFamilies: [RunnerKind] {
        RunnerKind.allCases.filter { kind in kind.hasBottles && bottles.contains { $0.runner == kind } }
    }

    /// The bottles of a runner family, for a GPU identity job on one of its
    /// runners, which names those it concerns. The engine decides which of
    /// them it changes (for example, it keeps the identity in bottles while
    /// another install still reports it) and says why for each one it leaves
    /// alone. A family that runs its games inside the runner has none.
    func familyBottles(of kind: RunnerKind) -> [Bottle] {
        guard kind.hasBottles else { return [] }
        // A bottle whose settings cannot be read would fail the whole job;
        // it is left as it is until they can be.
        return bottles.filter { $0.runner == kind && $0.unreadable == nil }
    }

    static func section(of job: Job) -> PatchSection {
        switch job {
        case .applyWineIdentity, .restoreWineIdentity: .wine
        case .installGPTK, .restoreGPTK: .gptk
        case .installDXMT, .restoreDXMT: .dxmt
        case .setWineloaderHidden: .wineloader
        case .setLauncherEnv: .launcherEnv
        case .setCPUFeatures: .cpuFeatures
        case .setVideoDecoder: .videoDecoder
        case .setShaderCache: .shaderCache
        case .setRayTracing: .rayTracing
        case .setFrameGeneration: .frameGeneration
        case .setFramePacing: .framePacing
        }
    }

    /// Runs the jobs one after another. A GPTK install Apple stops for want
    /// of a sign-in asks for the sheet when `asksForSignIn`, and is made
    /// again after it.
    /// The outcome counts every row `continuing` names too, the rows of a
    /// run this one finishes; a row reported again counts once, as it ended.
    /// It also counts the rows of `leftAlone`, which no job is for, and each
    /// says why.
    /// `beforeCheck` runs once the jobs have ended, before the check of the
    /// disk.
    /// `pageOf` names the CrossOver page a Restore of bottles ran from.
    private func perform(
        _ jobs: [Job], labels: [PatchSection], asksForSignIn: Bool, continuing: [ResultKey] = [],
        leftAlone: [(row: ResultKey, why: String)] = [], pageOf: (Job) -> URL? = { _ in nil },
        beforeCheck: () -> Void = {}
    ) async {
        guard !jobs.isEmpty else { return }
        for (job, section) in zip(jobs, labels) {
            let page = pageOf(job)
            dropBottlesLeftOut(of: job)
            for key in job.targets.map({ rowKey(section, $0, of: job, restoredOn: page) }) {
                results[key] = nil
                resultNotes[key] = nil
                outcomeStates[key] = nil
                if Self.isRestore(job) { restoredRows.insert(key) } else { restoredRows.remove(key) }
            }
            for bottle in job.bottles {
                resultRunners[rowKey(section, bottle, of: job, restoredOn: page)] = Set(job.runners)
            }
        }
        run = .running(step: "Starting")
        runJobs = progress(of: jobs, labels: labels)
        runLines = []
        let started = now()
        var seen = Set<URL>()
        runTargets = jobs.flatMap(\.targets).filter { seen.insert($0).inserted }
        let cancellation = Cancellation()
        self.cancellation = cancellation
        var reportedRows = continuing
        for (row, why) in leftAlone {
            dropOutcome(row)
            results[row] = .refused(why)
            appendLog("\(name(of: row.target)): Left alone: \(why)")
            reportedRows.append(row)
        }

        for (index, (job, section)) in zip(jobs, labels).enumerated() {
            let page = pageOf(job)
            let keys = job.targets.map { rowKey(section, $0, of: job, restoredOn: page) }
            // However the job ends, its rows are counted on its line.
            defer { runJobs[index].state = .finished(tally(of: keys)) }
            if cancellation.isCancelled {
                // Cancel ends the whole run: a job not started yet changes
                // nothing and stays to do.
                let names = job.targets.map(name(of:)).formatted(.list(type: .and))
                appendLog("Not started, cancelled: \(section.title) for \(names)")
                for target in job.targets {
                    results[rowKey(section, target, of: job, restoredOn: page)] = .cancelled
                    reportedRows.append(rowKey(section, target, of: job, restoredOn: page))
                }
                continue
            }
            if let waited = waitedOnGPTK(job, in: jobs) {
                // The switch needed the D3DMetal an earlier job would bring;
                // without it the engine is not asked.
                appendLog("\(name(of: waited)): \(Self.waitedOnGPTK)")
                results[rowKey(section, waited, of: job, restoredOn: page)] = .refused(Self.waitedOnGPTK)
                reportedRows.append(rowKey(section, waited, of: job, restoredOn: page))
                continue
            }
            runJobs[index].state = .running
            // What the job does and why, while the rows still say it: the
            // check after the run reads them again.
            appendLog(jobHeader(job, in: section))
            for line in leftOutLines(of: job) { appendLog(line) }
            var reported = Set<URL>()
            var job = job
            if case .installGPTK(let version?, _, let runners, let bottles, let source, let cards) = job {
                // An account cookie past its date ends the session without
                // asking Apple; the install waits for a sign-in like one
                // Apple stopped.
                guard let live = liveSession() else {
                    sessionEnded(Self.signInExpired, retry: asksForSignIn ? Self.retry(of: job) : nil)
                    for target in job.targets {
                        results[rowKey(section, target, of: job, restoredOn: page)] = .failed(Self.signInExpired)
                        reportedRows.append(rowKey(section, target, of: job, restoredOn: page))
                    }
                    continue
                }
                job = .installGPTK(
                    version: version, session: live, runners: runners, bottles: bottles, source: source, cards: cards)
            }
            do {
                for try await event in engine.run(job, cancellation: cancellation) {
                    switch event {
                    case .step(let step):
                        run = .running(step: step)
                        runJobs[index].steps.append(step)
                        download = nil
                    case .log(let line):
                        appendLog(line)
                    case .progress(let now):
                        download = RunningDownload(section: section, targets: job.targets, progress: now)
                    case .cookies(let returned):
                        keepReturned(returned)
                    case .finished(let target, let outcome):
                        reported.insert(target)
                        results[rowKey(section, target, of: job, restoredOn: page)] = outcome
                        reportedRows.append(rowKey(section, target, of: job, restoredOn: page))
                    case .notes(let target, let notes):
                        resultNotes[rowKey(section, target, of: job, restoredOn: page)] = notes
                        // The run's log keeps what the engine noted, as the
                        // row's line shows it.
                        for note in notes { appendLog("\(name(of: target)): \(note)") }
                    }
                }
            } catch EngineError.needsAppManagement(let message) {
                // Stopped before anything changed: every row of the job waits
                // for the permission, which the page asks for once.
                refusedForAppManagement = true
                appendLog(message)
                for target in job.targets where !reported.contains(target) {
                    results[rowKey(section, target, of: job, restoredOn: page)] = .refused(Self.waitsForAppManagement)
                    reported.insert(target)
                    reportedRows.append(rowKey(section, target, of: job, restoredOn: page))
                }
            } catch EngineError.gptkLicenceNotAgreed(let message) {
                // Refused before the image was opened, and the image kept:
                // the install is still to do, and Apply asks for the
                // licence next time, as when a download for it failed.
                appendLog(message)
                for target in job.targets where !reported.contains(target) {
                    let key = rowKey(section, target, of: job, restoredOn: page)
                    results[key] = .refused(message)
                    awaitingLicence.insert(key)
                    reported.insert(target)
                    reportedRows.append(key)
                }
            } catch EngineError.cancelled(let message) {
                // Cancelled before anything changed: every target the engine
                // did not report on is as it was, and still to do.
                appendLog(message)
                for target in job.targets where !reported.contains(target) {
                    results[rowKey(section, target, of: job, restoredOn: page)] = .cancelled
                    reported.insert(target)
                    reportedRows.append(rowKey(section, target, of: job, restoredOn: page))
                }
            } catch {
                if case EngineError.appleSessionExpired(let message) = error {
                    sessionEnded(message, retry: asksForSignIn ? Self.retry(of: job) : nil)
                }
                appendLog("Failed: \(error.localizedDescription)")
                for target in job.targets where !reported.contains(target) {
                    results[rowKey(section, target, of: job, restoredOn: page)] = .failed(error.localizedDescription)
                    reported.insert(target)
                    reportedRows.append(rowKey(section, target, of: job, restoredOn: page))
                }
            }
            // A download belongs to its job; the next job's row must not
            // show it.
            download = nil
            // A target the engine never reported on was not checked; saying
            // nothing would let the row look done.
            for target in job.targets where !reported.contains(target) {
                results[rowKey(section, target, of: job, restoredOn: page)] = .failed(Self.noReport)
                reportedRows.append(rowKey(section, target, of: job, restoredOn: page))
            }
        }
        self.cancellation = nil
        isCancelling = false
        let tally = tally(of: reportedRows)
        appendLog("Finished: \(tally.summary)")
        history.append(
            RunRecord(
                id: nextRunID, started: started, ended: now(), jobs: runJobs, tally: tally,
                lines: cutToLimit(runLines ?? [], markerID: nextLogID), notes: notes(of: reportedRows)))
        nextRunID += 1
        nextLogID += 1
        history = Array(history.suffix(SavedRunLimits.runs))
        runLines = nil
        saveRuns()
        lastRunKeys = reportedRows
        ticksChangedSinceRun = false
        runTargets = []
        run = .finished(tally)
        if waitsForSignIn {
            waitsForSignIn = false
            if retryAfterSignIn != nil { isSignInRequested = true }
        }
        // What games saw before the run may no longer be so: each reading
        // shows as being read until the check below has read it again.
        gamesSee = gamesSee.mapValues { _ in .loading }
        bottleGamesSee = bottleGamesSee.mapValues { _ in .loading }
        // A shared bottle holds the DXMT of the page that wrote it last, so
        // another page's line about its DXMT no longer says what is there.
        for key in reportedRows where key.page != nil && results[key] == .done {
            for other in Array(results.keys)
            where other.section == key.section && other.target == key.target && other.page != key.page {
                dropOutcome(other)
            }
        }
        beforeCheck()
        await refresh()
        await retryIfSignedIn()
    }

    /// The install to make again after a sign-in; nil for any other job.
    private static func retry(of job: Job) -> Retry? {
        guard case .installGPTK(let version?, _, let runners, let bottles, let source, _) = job else { return nil }
        return .installs([GPTKInstall(version: version, runners: runners, bottles: bottles, source: source)])
    }

    /// Why a bottle's DXMT row cannot be ticked while no CrossOver has
    /// Cuvee's DXMT or is ticked to get it: its DLLs come from there, and
    /// a CrossOver's own DXMT does not count.
    public static let dxmtOnACrossOverFirst = "Copies Cuvee's DXMT from a CrossOver: " + componentsStep(.dxmt)
    /// Why a bottle's DXMT row waits on the page of `crossOver`, which has
    /// no Cuvee's DXMT to copy yet.
    public static func dxmtOnThisCrossOverFirst(_ crossOver: String) -> String {
        "Copies Cuvee's DXMT from \(crossOver): " + componentsStep(.dxmt)
    }
    /// The engine's sentences for bottles a DXMT job leaves alone.
    public static let dxmtNotOnD3DMetal =
        "This bottle runs games with D3DMetal, which does not load DXMT's DLLs. Its NVAPI comes from GPTK."
    public static let dxmtNotUsed = "This bottle does not use DXMT."
    /// What an Arm bottle's DXMT row says where the CrossOver Cuvee takes
    /// DXMT from keeps its own for Arm bottles: a working state, with the
    /// way to Cuvee's.
    public static func dxmtArmKeepsCrossOvers(_ crossOver: String) -> String {
        "Keeps \(crossOver)'s own DXMT, since the DXMT build Cuvee put in \(crossOver) has no Arm files. "
            + "Install a build that has Arm files in \(crossOver)'s DXMT row to give it Cuvee's."
    }
    /// What an Arm bottle's DXMT row says where the CrossOver Cuvee takes
    /// DXMT from has no Arm DXMT at all.
    public static func dxmtNoArmFiles(_ crossOver: String) -> String {
        "This is an Arm bottle, and \(crossOver)'s DXMT has no Arm files, so DXMT leaves it alone."
    }
    /// What an Arm bottle's GPTK row says where its CrossOver's arm64 Wine
    /// does not load D3DMetal.
    public static let gptkNotInArm = "D3DMetal does not run in Arm bottles, so GPTK leaves this bottle alone."
    /// What it says where it does, but Cuvee's GPTK there has no Arm DLLs.
    public static func gptkNoArmFiles(_ crossOver: String) -> String {
        "This is an Arm bottle, and Cuvee's GPTK in \(crossOver) has no Arm files, so GPTK leaves it alone. "
            + "Install 4.0 beta 4 or later in \(crossOver)'s GPTK row to give it them."
    }

    /// What a CrossOver's GPTK install waits on without an Apple session:
    /// the download needs one.
    nonisolated public static let signInForGPTK = "Sign in with Apple to install GPTK."

    /// The Log's line when the kept session could not be read at launch,
    /// before the reason: the window reads as signed out, and a sign-in
    /// keeps a new session.
    nonisolated static let sessionNotRead = "Not signed in to Apple Developer:"

    /// Why a bottle's GPTK row cannot be ticked while no CrossOver has
    /// Cuvee's GPTK or is ticked to get it: a CrossOver's own GPTK does not
    /// count.
    public static let gptkOnACrossOverFirst = "Copies Cuvee's GPTK from a CrossOver: " + componentsStep(.gptk)
    /// Why a bottle's GPTK row waits on the page of `crossOver`, which has
    /// no Cuvee's GPTK to copy yet.
    public static func gptkOnThisCrossOverFirst(_ crossOver: String) -> String {
        "Copies Cuvee's GPTK from \(crossOver): " + componentsStep(.gptk)
    }

    /// The step that gets a CrossOver `copier`'s build for its bottles: its
    /// row in Components, by the title the row has there.
    static func componentsStep(_ copier: DLLCopier) -> String {
        "turn on \(copier == .gptk ? "Game Porting Toolkit" : "DXMT") in Components first."
    }

    /// What a bottle's GPTK or DXMT row says of the DLLs CrossOver put back
    /// over its copies; nil when CrossOver put none back.
    /// The step is the one that works now: the button beside the row's badge,
    /// else getting a CrossOver Cuvee's build first; none while the row waits
    /// on something else, which its reason says.
    /// `page` is the CrossOver whose page shows the row, whose build the
    /// row copies.
    public func putBackLine(of bottle: Bottle, in section: PatchSection, on page: Runner?) -> String? {
        let copier: DLLCopier
        let hasOrGets: Bool
        switch section {
        case .wine, .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            return nil
        case .gptk: (copier, hasOrGets) = (.gptk, page.map(hasOrGetsCuveesGPTK) ?? false)
        case .dxmt: (copier, hasOrGets) = (.dxmt, page.map(hasOrGetsCuveesDXMT) ?? false)
        }
        let labels = bottle.putBack(of: copier)
        guard !labels.isEmpty else { return nil }
        let happened = "CrossOver put its own \(labels.formatted(.list(type: .and))) back when it updated this bottle."
        if !hasOrGets { return "\(happened) To copy \(copier.title)'s again, \(Self.componentsStep(copier))" }
        guard eligibility(of: bottle, in: section, on: page).canTick else { return happened }
        return "\(happened) \(Self.switchUpdatePartly) copies \(copier.title)'s again."
    }

    /// The lines a bottle's GPTK or DXMT row shows on the page of `page`
    /// besides its reason, most pressing first: the DLLs CrossOver put back,
    /// unless the reason says it already, then on a DXMT bottle's DXMT row
    /// the NVIDIA extension.
    public func bottleNotes(of bottle: Bottle, in section: PatchSection, on page: Runner) -> [String] {
        var notes: [String] = []
        if let putBack = putBackLine(of: bottle, in: section, on: page),
            eligibility(of: bottle, in: section, on: page) != .unavailable(putBack)
        {
            notes.append(putBack)
        }
        if section == .dxmt, bottle.backend == .dxmt { notes.append(nvidiaExtensionNote(of: bottle)) }
        return notes
    }

    /// True when `crossOver` has Cuvee's DXMT and keeps it, or is ticked to
    /// get it with a build chosen: its page's bottles can take its DXMT.
    func hasOrGetsCuveesDXMT(_ crossOver: Runner) -> Bool {
        crossOver.kind == .crossover
            && (Self.isCuveeInstall(crossOver.dxmt) && !goesBack(.dxmt, crossOver.path) || getsABuild(crossOver))
    }

    /// True when a runner is ticked to get a DXMT build in the next Apply.
    /// What the build gives Arm bottles is known only once it is
    /// downloaded.
    private func getsABuild(_ runner: Runner) -> Bool {
        isSelected(runner.path, in: .dxmt) && chosenDXMTBuild(for: runner) != nil
    }

    /// True when `crossOver` has Cuvee's GPTK installed and keeps it, or is
    /// ticked to get it in the next Apply: its page's bottles can take its
    /// GPTK.
    func hasOrGetsCuveesGPTK(_ crossOver: Runner) -> Bool {
        crossOver.kind == .crossover
            && (Self.isCuveeInstall(crossOver.gptk) && !goesBack(.gptk, crossOver.path)
                || isSelected(crossOver.path, in: .gptk))
    }

    /// Result of a target the engine never reported on: it was not checked,
    /// and saying nothing would let the row look done.
    static let noReport = "The engine did not report a result."

    /// Records how the update check at launch ended: a line in the log,
    /// and a problem the window shows until the next launch.
    public func recordUpdate(_ outcome: UpdateOutcome) {
        appendLog(outcome.logLine)
        updateProblem = outcome.problem
    }

    /// Adds a line to the log, and to the running run's own lines while
    /// one runs.
    func appendLog(_ text: String) {
        let line = LogLine(id: nextLogID, time: .now, text: text)
        nextLogID += 1
        log.append(line)
        runLines?.append(line)
    }

    /// Empties the log. Each run keeps the lines it wrote, under Runs.
    public func clearLog() {
        log = []
    }

    /// True when `run`'s own log is shown under Runs: as the user last
    /// left it, or, until they open or close it, when the run did not end
    /// clean, since its lines say why.
    public func showsLog(of run: RunRecord) -> Bool {
        runLogsShown[run.id] ?? !run.tally.isClean
    }

    /// Shows or hides `run`'s own log under Runs, for as long as the app
    /// stays open.
    public func setShowsLog(_ shown: Bool, of run: RunRecord) {
        runLogsShown[run.id] = shown
    }

    // MARK: - Saved runs

    /// How far the read of the runs kept from earlier launches has come.
    private enum SavedRunsLoad {
        case reading
        /// The user cleared the runs before the read ended, so what it
        /// finds is dropped.
        case readingCleared
        case read
    }

    /// Empties Runs, the runs kept from earlier launches with them. The
    /// full log keeps its lines.
    public func clearRuns() {
        history = []
        runLogsShown = [:]
        if savedRuns == .reading { savedRuns = .readingCleared }
        let store = runStore
        afterRunStore { model in
            if let error = await Self.offMain({ Self.failure { try store.clear() } }) {
                model.appendLog("Could not clear the runs kept from earlier launches: \(error)")
            }
        }
    }

    /// Waits for the read of the kept runs, and every save or clear asked
    /// for since, to end; the read itself asks for a save of the runs that
    /// ended meanwhile, so this waits until no step is added.
    public func savedRunsRead() async {
        while let work = runStoreWork {
            await work.value
            if runStoreWork == work { return }
        }
    }

    /// Takes in the runs kept from earlier launches, before this launch's,
    /// or says why there are none.
    private func received(_ read: SavedRunsRead) {
        let cleared = savedRuns == .readingCleared
        savedRuns = .read
        switch read {
        case .runs(let saved) where !cleared:
            let earlier = saved.suffix(SavedRunLimits.runs).map { run in
                defer { nextRunID += 1 }
                return run.record(id: nextRunID, nextLineID: &nextLogID)
            }
            history = Array((earlier + history).suffix(SavedRunLimits.runs))
        case .runs:
            // Cleared while being read: the file goes with the clear that
            // follows.
            break
        case .setAside(let why):
            savedRunsProblem = why
            appendLog(why)
        }
        // Runs that ended while the read went on are kept now.
        if !history.isEmpty, !cleared { saveRuns() }
    }

    /// Keeps ``history`` for the next launch, once the kept runs are read:
    /// saving before would replace them with this launch's alone.
    private func saveRuns() {
        guard savedRuns == .read else { return }
        let runs = history.map(SavedRun.init)
        let store = runStore
        afterRunStore { model in
            if let error = await Self.offMain({ Self.failure { try store.save(runs) } }) {
                model.appendLog("Could not keep the runs for the next launch: \(error)")
            }
        }
    }

    /// Starts `step` once every earlier read, save or clear has ended.
    private func afterRunStore(_ step: @escaping @MainActor (AppModel) async -> Void) {
        let previous = runStoreWork
        runStoreWork = Task { [weak self] in
            await previous?.value
            guard let self else { return }
            await step(self)
        }
    }

    /// What `work` threw, in words; nil when it did not.
    private nonisolated static func failure(_ work: () throws -> Void) -> String? {
        do {
            try work()
            return nil
        } catch {
            return error.localizedDescription
        }
    }

    /// Runs `work` on a background thread: the kept runs are read and
    /// written with blocking file calls.
    private nonisolated static func offMain<T: Sendable>(_ work: @escaping @Sendable () -> T) async -> T {
        await withCheckedContinuation { continuation in
            DispatchQueue.global(qos: .userInitiated).async { continuation.resume(returning: work()) }
        }
    }
}
