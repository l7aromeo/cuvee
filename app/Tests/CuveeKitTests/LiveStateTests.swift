import Foundation
import Testing

@testable import CuveeKit

// The window follows the Mac while it is open: each event from a fake
// source becomes the smallest re-read through the engine, and only that.

private let preview = Sample.crossOverPreview
private let yaagl = Sample.yaagl
private let bottleRoot = Sample.bottleRoot
private let support = Sample.home.appending(path: "Library/Application Support", directoryHint: .isDirectory)
private let keepRoot = support.appending(path: "Cuvee", directoryHint: .isDirectory)
private let preferences = Sample.home.appending(path: "Library/Preferences/com.codeweavers.CrossOver.plist")
private let samplePlaces = placesWith(bottleDir: bottleRoot)

private func placesWith(bottleDir: URL) -> Places {
    Places(
        applications: [URL(filePath: "/Applications", directoryHint: .isDirectory)],
        shownApplications: ["/Applications"],
        applicationSupport: support, shownApplicationSupport: "~/Library/Application Support",
        bottleDir: bottleDir, keepRoot: keepRoot, crossOverPreferences: preferences)
}

/// The sample engine, counting the calls a re-read makes.
private actor Counting: PatchEngine {
    let inner: PreviewEngine
    private(set) var calls: [String: Int] = [:]

    init(_ inner: PreviewEngine) { self.inner = inner }

    func count(_ call: String) -> Int { calls[call, default: 0] }
    private func note(_ call: String) { calls[call, default: 0] += 1 }

    func listRunners() async throws -> [Runner] {
        note("listRunners")
        return try await inner.listRunners()
    }
    func inspectRunner(at url: URL) async throws -> Runner {
        note("inspectRunner")
        return try await inner.inspectRunner(at: url)
    }
    func listBottles() async throws -> [Bottle] {
        note("listBottles")
        let bottles = try await inner.listBottles()
        guard bottleDir != bottleRoot else { return bottles }
        return bottles.map { bottle in
            var moved = bottle
            moved.path = bottleDir.appending(path: bottle.name, directoryHint: .isDirectory)
            return moved
        }
    }
    func inspectBottle(at url: URL) async throws -> Bottle {
        note("inspectBottle")
        return try await inner.inspectBottle(at: url)
    }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        note("listGPTKVersions")
        return await inner.listGPTKVersions(session: session)
    }
    func listDXMTBuilds() async throws -> DXMTListing {
        note("listDXMTBuilds")
        return try await inner.listDXMTBuilds()
    }
    func leftoverWineProcesses() async -> [WineProcess] {
        note("leftoverWineProcesses")
        return await inner.leftoverWineProcesses()
    }
    func running(_ runners: [URL]) async -> [RunningRead] {
        note("running")
        return await inner.running(runners)
    }
    func places() async -> Places? { placesWith(bottleDir: bottleDir) }

    /// CrossOver's bottle folder as the engine last read it, and as
    /// CrossOver is set now.
    private var bottleDir = bottleRoot
    private var setTo = bottleRoot

    /// Sets CrossOver's bottle folder, as its preferences window does.
    func setBottleFolder(_ folder: URL) { setTo = folder }

    func rereadBottleFolder() async -> Bool {
        note("rereadBottleFolder")
        guard setTo != bottleDir else { return false }
        bottleDir = setTo
        return true
    }
    nonisolated func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { inner.run(job) }
    nonisolated func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        inner.run(job, cancellation: cancellation)
    }
}

/// Events a test sends, and the folders the live state asked to watch.
@MainActor
private final class FakeSource: LiveEventSource {
    let events: AsyncStream<LiveEvent>
    let send: AsyncStream<LiveEvent>.Continuation
    private(set) var deep: Set<URL> = []
    private(set) var shallow: Set<URL> = []

    init() { (events, send) = AsyncStream.makeStream() }

    func watch(deep: Set<URL>, shallow: Set<URL>) {
        self.deep = deep
        self.shallow = shallow
    }
}

/// Work scheduled for later, run when the test says.
@MainActor
private final class ManualScheduler: LiveScheduler {
    private(set) var waiting: [(delay: Duration, work: @MainActor () async -> Void)] = []

    func after(_ delay: Duration, _ work: @escaping @MainActor () async -> Void) {
        waiting.append((delay, work))
    }

    var delays: [Duration] { waiting.map(\.delay) }

    /// Runs what is waiting now; what it schedules waits for the next call.
    func runDue() async {
        let due = waiting
        waiting = []
        for item in due { await item.work() }
    }
}

/// A clock a test moves.
@MainActor
private final class Hands {
    var now = ContinuousClock.now
}

@MainActor
private struct Live {
    let engine: PreviewEngine
    let counting: Counting
    let model: AppModel
    let source = FakeSource()
    let scheduler = ManualScheduler()
    let hands = Hands()
    let live: LiveState

    init(_ scenario: PreviewEngine.Scenario = .typical, signedIn: Bool = false) async {
        engine = PreviewEngine(scenario: scenario, stepDelay: .zero)
        counting = Counting(engine)
        let session =
            signedIn
            ? AppleSession(
                cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")],
                signedInAt: .distantPast) : nil
        model = AppModel(
            engine: counting, sessionStore: MemorySessionStore(session),
            termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
        await model.refresh()
        let hands = hands
        live = LiveState(model: model, source: source, scheduler: scheduler, now: { hands.now })
        await live.start()
    }

    func calls(_ call: String) async -> Int { await counting.count(call) }

    func runner(_ path: URL) -> Runner? { model.runners.first { $0.path == path } }
}

private func file(_ root: URL, _ path: String) -> URL { root.appending(path: path) }

// MARK: - Apps opening and quitting

@Test @MainActor func quittingTheRunnerClearsItsRunningStateWithoutCheckAgain() async {
    let live = await Live()
    await live.engine.setRunning(true, preview)
    await live.live.handle(.launched(preview))
    #expect(live.runner(preview)?.isRunning == true)
    await live.engine.setRunning(false, preview)
    await live.live.handle(.quit(preview))
    #expect(live.runner(preview)?.isRunning == false)
    #expect(await live.calls("listRunners") == 1)
    #expect(await live.calls("inspectRunner") == 0)
}

@Test @MainActor func openingTheRunnerHoldsApplyAndKeepsTheTick() async {
    let live = await Live()
    live.model.setSelected(true, preview, in: .dxmt)
    #expect(live.model.applyBlockedReason == nil)
    await live.engine.setRunning(true, preview)
    await live.live.handle(.launched(preview))
    #expect(live.model.isSelected(preview, in: .dxmt))
    #expect(live.model.applyBlockedReason == Sample.isRunning("CrossOver Preview"))
    // A full check while it runs keeps the tick too.
    await live.model.checkAgain()
    #expect(live.model.isSelected(preview, in: .dxmt))
    await live.engine.setRunning(false, preview)
    await live.live.handle(.quit(preview))
    #expect(live.model.applyBlockedReason == nil)
    #expect(live.model.isSelected(preview, in: .dxmt))
}

@Test @MainActor func wineStillRunningAfterTheAppQuitIsReadAgainShortlyAfter() async {
    let live = await Live()
    await live.live.handle(.quit(preview))
    #expect(live.scheduler.delays.contains(LiveState.Timing().afterApp))
    await live.engine.setRunning(true, preview)
    await live.scheduler.runDue()
    #expect(live.runner(preview)?.isRunning == true)
}

@Test @MainActor func aYaaglLauncherCountsAsItsRunner() async {
    let live = await Live()
    await live.engine.setRunning(true, yaagl)
    await live.live.handle(.launched(URL(filePath: "/Applications/Yaagl OS.app", directoryHint: .isDirectory)))
    #expect(live.runner(yaagl)?.isRunning == true)
}

@Test @MainActor func anotherAppOpeningReadsNothing() async {
    let live = await Live()
    await live.live.handle(.launched(URL(filePath: "/Applications/Safari.app", directoryHint: .isDirectory)))
    #expect(await live.calls("running") == 0)
}

@Test @MainActor func aRunnerGoneWhenItsStateIsReadIsDroppedWithItsTick() async {
    let live = await Live()
    live.model.setSelected(true, preview, in: .dxmt)
    await live.engine.remove(runner: preview)
    await live.live.handle(.quit(preview))
    #expect(live.runner(preview) == nil)
    #expect(!live.model.isSelected(preview, in: .dxmt))
    #expect(live.model.log.contains { $0.text.contains("CrossOver Preview") })
}

extension PreviewEngine {
    fileprivate func block(_ url: URL, _ blocker: Blocker) {
        guard let index = runners.firstIndex(where: { $0.path == url }) else { return }
        runners[index].blockers.append(blocker)
    }

    fileprivate func setBackend(_ backend: GraphicsBackend, of url: URL) {
        guard let index = bottles.firstIndex(where: { $0.path == url }) else { return }
        bottles[index].backend = backend
    }
}

@Test @MainActor func aReadKeepsWhatElseTheRunnerWaitsFor() async throws {
    let live = await Live()
    let locked = Blocker(.notWritable, "lib/dxmt is not writable.")
    await live.engine.block(preview, locked)
    await live.model.refresh()
    let waiting = try #require(live.runner(preview))
    let other = waiting.blockers.filter { !$0.kind.isAboutRunning }
    #expect(other == [locked])
    await live.engine.setRunning(true, waiting.path)
    await live.live.handle(.launched(waiting.path))
    let after = try #require(live.runner(waiting.path))
    #expect(after.isRunning)
    #expect(after.blockers.filter { !$0.kind.isAboutRunning } == other)
}

// MARK: - Reading whether runners run, every few seconds

@Test @MainActor func theProcessesAreReadOnlyWhileSomethingWaitsOnThem() async {
    let live = await Live(.noBottles)
    // The typical sample lists leftover processes; with them gone, and
    // nothing ticked or running, nothing is read.
    _ = await live.engine.forceQuitLeftovers(live.model.leftoverProcesses.map(\.pid))
    await live.model.refresh()
    await live.scheduler.runDue()
    #expect(live.scheduler.waiting.isEmpty)
    live.model.setSelected(true, preview, in: .dxmt)
    await live.live.handle(.visible(true))
    #expect(live.scheduler.delays == [LiveState.Timing().poll])
    // A game started without any app opening shows on the next read.
    await live.engine.setRunning(true, preview)
    await live.scheduler.runDue()
    #expect(live.runner(preview)?.isRunning == true)
    #expect(live.model.applyBlockedReason == Sample.isRunning("CrossOver Preview"))
    // Hidden, the reads stop.
    await live.live.handle(.visible(false))
    await live.scheduler.runDue()
    #expect(live.scheduler.waiting.isEmpty)
}

@Test @MainActor func theLeftoverNoteGoesOnceItsProcessesEnd() async {
    let live = await Live()
    #expect(!live.model.leftoverProcesses.isEmpty)
    #expect(live.scheduler.delays == [LiveState.Timing().poll])
    _ = await live.engine.forceQuitLeftovers(live.model.leftoverProcesses.map(\.pid))
    await live.scheduler.runDue()
    #expect(live.model.leftoverProcesses.isEmpty)
}

// MARK: - Files

@Test @MainActor func aChangedRunnerFileRereadsThatRunnerOnceAfterTheBurst() async {
    let live = await Live()
    let lib = file(preview, "Contents/SharedSupport/CrossOver/lib/wine/x86_64-unix/winemac.so")
    await live.live.handle(.filesChanged([lib]))
    await live.live.handle(.filesChanged([lib, file(preview, "Contents/Info.plist")]))
    #expect(live.scheduler.delays.filter { $0 == LiveState.Timing().files }.count == 1)
    #expect(await live.calls("inspectRunner") == 0)
    let listed = live.model.runners.map(\.path)
    await live.engine.setRunning(true, preview)
    await live.scheduler.runDue()
    #expect(await live.calls("inspectRunner") == 1)
    #expect(await live.calls("listRunners") == 1)
    // That runner is read anew, and only it.
    #expect(live.model.runners.map(\.path) == listed)
    #expect(live.runner(preview)?.isRunning == true)
    #expect(live.model.runners.filter(\.isRunning).map(\.path) == [preview])
}

@Test @MainActor func aRereadThatMakesARowUnusableTakesItsTick() async {
    let live = await Live()
    live.model.setSelected(true, preview, in: .dxmt)
    await live.engine.block(preview, Blocker(.notWritable, "lib/dxmt is not writable."))
    await live.live.handle(.filesChanged([file(preview, "Contents/Info.plist")]))
    await live.scheduler.runDue()
    #expect(!live.model.isSelected(preview, in: .dxmt))
}

@Test @MainActor func aRunnerAddedByHandStaysSoWhenReadAgain() async {
    let live = await Live()
    await live.model.addRunner(at: PreviewEngine.handPickedEdition)
    await live.live.handle(
        .filesChanged([file(PreviewEngine.handPickedEdition, "wine/lib/wine/x86_64-unix/winemac.so")]))
    await live.scheduler.runDue()
    #expect(await live.calls("inspectRunner") == 2)
    #expect(live.runner(PreviewEngine.handPickedEdition)?.pickedByHand == true)
    #expect(live.model.runners.filter(\.pickedByHand).map(\.path) == [PreviewEngine.handPickedEdition])
}

@Test @MainActor func aFileTheEngineDoesNotReadIsIgnored() async {
    let live = await Live()
    let before = live.scheduler.waiting.count
    await live.live.handle(.filesChanged([file(preview, "Contents/Resources/English.lproj/Help.html")]))
    #expect(live.scheduler.waiting.count == before)
}

@Test @MainActor func aBottleCreatedInCrossOverAppears() async throws {
    let live = await Live()
    var made = try #require(live.model.bottles.first)
    made.name = "New Games"
    made.path = bottleRoot.appending(path: "New Games", directoryHint: .isDirectory)
    await live.engine.addBottle(made)
    await live.live.handle(.filesChanged([file(made.path, "cxbottle.conf")]))
    #expect(live.scheduler.delays.contains(LiveState.Timing().relist))
    await live.scheduler.runDue()
    #expect(live.model.bottles.contains { $0.path == made.path })
}

@Test @MainActor func aBottleChangedWhileNothingRunsIsReadAgain() async throws {
    let live = await Live()
    let bottle = try #require(live.model.bottles.first { $0.backend == .dxmt })
    let listed = live.model.bottles.map(\.path)
    live.model.setSelected(true, bottle.path, in: .dxmt, on: preview)
    await live.engine.setBackend(.d3dmetal, of: bottle.path)
    await live.live.handle(.filesChanged([file(bottle.path, "cxbottle.conf")]))
    await live.scheduler.runDue()
    #expect(await live.calls("inspectBottle") == 1)
    // That bottle is read anew, and only it; a DXMT tick it no longer
    // takes goes.
    #expect(live.model.bottles.map(\.path) == listed)
    #expect(live.model.bottles.first { $0.path == bottle.path }?.backend == .d3dmetal)
    #expect(live.model.bottles.filter { $0.backend == .d3dmetal }.count > 1)
    #expect(!live.model.isSelected(bottle.path, in: .dxmt))
}

@Test @MainActor func bottleWritesWhileAGameRunsWaitUntilItStops() async throws {
    let live = await Live()
    let bottle = try #require(live.model.bottles.first)
    await live.engine.setRunning(true, preview)
    await live.live.handle(.launched(preview))
    for _ in 0..<20 {
        await live.live.handle(.filesChanged([file(bottle.path, "user.reg"), file(bottle.path, "system.reg")]))
    }
    await live.scheduler.runDue()
    #expect(await live.calls("inspectBottle") == 0)
    await live.engine.setRunning(false, preview)
    await live.live.handle(.quit(preview))
    #expect(await live.calls("inspectBottle") == 1)
}

@Test @MainActor func aYaaglPrefixWrittenWhileItRunsIsReadOnceItStops() async {
    let live = await Live()
    await live.engine.setRunning(true, yaagl)
    await live.live.handle(.launched(URL(filePath: "/Applications/Yaagl OS.app", directoryHint: .isDirectory)))
    await live.live.handle(.filesChanged([file(yaagl, "wineprefix/user.reg"), file(yaagl, "dxmt.conf")]))
    await live.scheduler.runDue()
    #expect(await live.calls("inspectRunner") == 0)
    await live.engine.setRunning(false, yaagl)
    await live.live.handle(.quit(URL(filePath: "/Applications/Yaagl OS.app", directoryHint: .isDirectory)))
    #expect(await live.calls("inspectRunner") == 1)
    // Read once: opening and quitting again with nothing written reads
    // nothing more.
    await live.engine.setRunning(true, yaagl)
    await live.live.handle(.launched(URL(filePath: "/Applications/Yaagl OS.app", directoryHint: .isDirectory)))
    await live.engine.setRunning(false, yaagl)
    await live.live.handle(.quit(URL(filePath: "/Applications/Yaagl OS.app", directoryHint: .isDirectory)))
    #expect(await live.calls("inspectRunner") == 1)
}

@Test @MainActor func aYaaglPrefixIsReadAtOnceWhileOnlyAnotherRunnerRuns() async {
    let live = await Live()
    await live.engine.setRunning(true, preview)
    await live.live.handle(.launched(preview))
    await live.live.handle(.filesChanged([file(yaagl, "wineprefix/user.reg")]))
    await live.scheduler.runDue()
    #expect(await live.calls("inspectRunner") == 1)
}

@Test @MainActor func aBottleAddedByHandStaysSoWhenReadAgain() async {
    let live = await Live()
    let picked = Sample.home.appending(path: "Games/My Bottle", directoryHint: .isDirectory)
    await live.model.addBottle(at: picked)
    await live.live.handle(.filesChanged([file(picked, "cxbottle.conf")]))
    await live.scheduler.runDue()
    #expect(await live.calls("inspectBottle") == 2)
    #expect(live.model.bottles.filter(\.pickedByHand).map(\.path) == [picked])
}

@Test @MainActor func bottlesWaitForCrossOverNotForYaagl() async throws {
    let live = await Live()
    let bottle = try #require(live.model.bottles.first)
    await live.engine.setRunning(true, yaagl)
    await live.engine.setRunning(true, preview)
    await live.live.handle(.launched(preview))
    await live.live.handle(.filesChanged([file(bottle.path, "user.reg")]))
    await live.engine.setRunning(false, preview)
    await live.live.handle(.quit(preview))
    #expect(await live.calls("inspectBottle") == 1)
}

@Test(waitLimit) @MainActor func aRunsOwnWritesAreNotRead() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .milliseconds(30))
    let counting = Counting(engine)
    let model = AppModel(
        engine: counting, sessionStore: MemorySessionStore(nil), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    let scheduler = ManualScheduler()
    let live = LiveState(model: model, source: FakeSource(), scheduler: scheduler)
    await live.start()
    model.setSelected(true, preview, in: .dxmt)
    let apply = Task { await model.apply() }
    try await until { model.run.isRunning }
    await live.handle(.filesChanged([file(preview, "Contents/SharedSupport/CrossOver/lib/dxmt/d3d11.dll")]))
    await live.handle(.filesChanged([file(keepRoot, "Originals/CrossOver Preview/x")]))
    await apply.value
    await scheduler.runDue()
    #expect(await counting.count("inspectRunner") == 0)
    #expect(await counting.count("listRunners") == 2)
}

@Test(waitLimit) @MainActor func whatChangesElsewhereDuringARunIsReadOnceItEnds() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .milliseconds(30))
    let counting = Counting(engine)
    let model = AppModel(
        engine: counting, sessionStore: MemorySessionStore(nil), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    let scheduler = ManualScheduler()
    let live = LiveState(model: model, source: FakeSource(), scheduler: scheduler)
    await live.start()
    var made = try #require(model.bottles.first)
    made.name = "New Games"
    made.path = bottleRoot.appending(path: "New Games", directoryHint: .isDirectory)
    model.setSelected(true, preview, in: .dxmt)
    let apply = Task { await model.apply() }
    try await until { model.run.isRunning }
    await engine.addBottle(made)
    await live.handle(.filesChanged([file(yaagl, "wine/lib/wine/x86_64-unix/winemac.so"), made.path]))
    // Due while the run goes, so they wait for it.
    await scheduler.runDue()
    #expect(await counting.count("inspectRunner") == 0)
    await apply.value
    let listed = await counting.count("listRunners")
    await scheduler.runDue()
    #expect(await counting.count("inspectRunner") == 1)
    #expect(await counting.count("listRunners") == listed + 1)
}

@Test @MainActor func cuveesOwnFolderChangedByHandIsReadAgain() async {
    let live = await Live()
    await live.live.handle(.filesChanged([file(keepRoot, "Downloads/Kept/DXMT/v0.80-abc/record")]))
    await live.scheduler.runDue()
    #expect(await live.calls("listRunners") == 2)
}

// MARK: - Waking, the network, coming to the front

@Test @MainActor func aRunnerGoneIsNoLongerWatchedAndOneRunningIsReadEveryFewSeconds() async {
    let live = await Live(.noBottles)
    #expect(live.source.deep.contains(yaagl.standardizedFileURL))
    await live.engine.remove(runner: yaagl)
    await live.engine.setRunning(true, preview)
    await live.live.handle(.filesChanged([yaagl]))
    #expect(live.scheduler.waiting.isEmpty == false)
    await live.scheduler.runDue()
    #expect(!live.source.deep.contains(yaagl.standardizedFileURL))
    #expect(live.scheduler.delays == [LiveState.Timing().poll])
}

@Test @MainActor func wakingReadsWhetherRunnersRunAndTheListsAgain() async {
    let live = await Live()
    await live.live.handle(.woke)
    #expect(await live.calls("running") == 1)
    #expect(await live.calls("listRunners") == 2)
}

@Test @MainActor func offlineTheListsSaySoAndBackOnlineTheyAreFetched() async {
    let engine = PreviewEngine(scenario: .offline, stepDelay: .zero)
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(nil), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    let live = LiveState(model: model, source: FakeSource(), scheduler: ManualScheduler())
    await live.handle(.network(online: false))
    #expect(model.dxmtBuilds.failure == AppModel.offlineNote)
    await model.refresh()
    #expect(model.dxmtBuilds.failure == AppModel.offlineNote)
    await engine.setDXMTListingFails(false)
    await live.handle(.network(online: true))
    #expect(model.dxmtBuilds.value?.isEmpty == false)
    #expect(model.gptkVersions == .idle)
}

@Test @MainActor func offlineASignedInGPTKListSaysSoAndIsFetchedOnceOnline() async {
    let session = AppleSession(
        cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")], signedInAt: .distantPast)
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(session),
        termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
    await model.sessionLoaded()
    let live = LiveState(model: model, source: FakeSource(), scheduler: ManualScheduler())
    await live.handle(.network(online: false))
    #expect(model.gptkVersions == .failed(AppModel.offlineNote))
    await live.handle(.network(online: true))
    #expect(model.gptkVersions.value?.isEmpty == false)
}

@Test @MainActor func aSessionTheKeychainGivesBackWhileOfflineSaysTheGPTKListWaits() async {
    let session = AppleSession(
        cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")], signedInAt: .distantPast)
    let store = HeldSessionStore(session)
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: store,
        termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
    let live = LiveState(model: model, source: FakeSource(), scheduler: ManualScheduler())
    // The Mac goes offline while the Keychain still reads the session.
    await live.handle(.network(online: false))
    #expect(model.gptkVersions == .idle)
    store.letThrough()
    await model.sessionLoaded()
    #expect(model.gptkVersions == .failed(AppModel.offlineNote))
    await live.handle(.network(online: true))
    #expect(model.gptkVersions.value?.isEmpty == false)
}

@Test @MainActor func comingToTheFrontReadsTheListsAtMostEveryHalfMinute() async {
    let live = await Live()
    await live.live.handle(.becameActive)
    #expect(await live.calls("running") == 1)
    #expect(await live.calls("listRunners") == 1)
    live.hands.now += .seconds(31)
    await live.live.handle(.becameActive)
    await live.live.handle(.becameActive)
    #expect(await live.calls("running") == 3)
    #expect(await live.calls("listRunners") == 2)
}

@Test @MainActor func comingToTheFrontAsksAppleEveryFewMinutesAndDXMTHourly() async {
    let live = await Live(signedIn: true)
    let listed = await live.calls("listGPTKVersions")
    live.hands.now += .seconds(299)
    await live.live.handle(.becameActive)
    #expect(await live.calls("listGPTKVersions") == listed)
    live.hands.now += .seconds(2)
    await live.live.handle(.becameActive)
    #expect(await live.calls("listGPTKVersions") == listed + 1)
    #expect(await live.calls("listDXMTBuilds") == 1)
    live.hands.now += .seconds(3600)
    await live.live.handle(.becameActive)
    #expect(await live.calls("listDXMTBuilds") == 2)
}

// MARK: - CrossOver's bottle folder

private let movedBottles = Sample.home.appending(path: "Games/Bottles", directoryHint: .isDirectory)

@Test @MainActor func aBottleFolderMovedInCrossOverIsListedFromAndWatched() async throws {
    let live = await Live()
    await live.counting.setBottleFolder(movedBottles)
    // macOS writes the preferences in steps: one read for all of them.
    await live.live.handle(.filesChanged([preferences]))
    await live.live.handle(.filesChanged([preferences]))
    #expect(live.scheduler.delays.filter { $0 == LiveState.Timing().preferences }.count == 1)
    #expect(await live.calls("rereadBottleFolder") == 0)
    await live.scheduler.runDue()
    #expect(await live.calls("rereadBottleFolder") == 1)
    #expect(await live.calls("listBottles") == 2)
    #expect(!live.model.bottles.isEmpty)
    #expect(live.model.bottles.allSatisfy { $0.path.deletingLastPathComponent() == movedBottles })
    #expect(live.source.deep.contains(movedBottles.standardizedFileURL))
    #expect(!live.source.deep.contains(bottleRoot.standardizedFileURL))
    // A bottle made in the new folder is listed too.
    await live.live.handle(.filesChanged([file(movedBottles, "Another")]))
    #expect(live.scheduler.delays.contains(LiveState.Timing().relist))
}

@Test @MainActor func preferencesChangedWithTheBottleFolderAsItWasDoNothing() async {
    let live = await Live()
    let watched = live.source.deep
    await live.live.handle(.filesChanged([preferences]))
    await live.scheduler.runDue()
    #expect(await live.calls("rereadBottleFolder") == 1)
    #expect(await live.calls("listBottles") == 1)
    #expect(await live.calls("listRunners") == 1)
    #expect(live.source.deep == watched)
}

@Test @MainActor func otherAppsPreferencesAreNotRead() async {
    let live = await Live()
    await live.live.handle(.filesChanged([file(preferences.deletingLastPathComponent(), "com.apple.finder.plist")]))
    #expect(!live.scheduler.delays.contains(LiveState.Timing().preferences))
    await live.scheduler.runDue()
    #expect(await live.calls("rereadBottleFolder") == 0)
}

@Test(waitLimit) @MainActor func aBottleFolderMovedDuringARunIsReadOnceItEnds() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .milliseconds(30))
    let counting = Counting(engine)
    let model = AppModel(
        engine: counting, sessionStore: MemorySessionStore(nil), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    let scheduler = ManualScheduler()
    let live = LiveState(model: model, source: FakeSource(), scheduler: scheduler)
    await live.start()
    await counting.setBottleFolder(movedBottles)
    model.setSelected(true, preview, in: .dxmt)
    let apply = Task { await model.apply() }
    try await until { model.run.isRunning }
    await live.handle(.filesChanged([preferences]))
    await scheduler.runDue()
    #expect(await counting.count("rereadBottleFolder") == 0)
    #expect(scheduler.delays.contains(LiveState.Timing().preferences))
    await apply.value
    await scheduler.runDue()
    #expect(await counting.count("rereadBottleFolder") == 1)
    #expect(model.bottles.allSatisfy { $0.path.deletingLastPathComponent() == movedBottles })
}

// MARK: - What is watched

@Test @MainActor func theRunnersTheBottlesAndCuveesFolderAreWatched() async {
    let live = await Live()
    let deep = live.source.deep
    #expect(deep.contains(preview.standardizedFileURL))
    #expect(deep.contains(yaagl.standardizedFileURL))
    #expect(deep.contains(bottleRoot.standardizedFileURL))
    #expect(deep.contains(keepRoot.standardizedFileURL))
    #expect(deep.contains(preferences.deletingLastPathComponent().standardizedFileURL))
    #expect(live.source.shallow.contains(support.standardizedFileURL))
    #expect(live.source.shallow.contains(URL(filePath: "/Applications", directoryHint: .isDirectory)))
}

@Test(arguments: [
    ("Contents/SharedSupport/CrossOver/lib/apple_gptk/external/D3DMetal.framework/Versions/A/D3DMetal", true),
    ("Contents/SharedSupport/CrossOver/lib64/wine/x86_64-unix/win32u.so", true),
    ("Contents/Info.plist", true),
    ("Contents/Resources/English.lproj/Help.html", false),
])
@MainActor func aCrossOverFileCountsWhenTheEngineReadsIt(_ inside: String, counts: Bool) async {
    let live = await Live()
    let map = LiveMap(runners: live.model.runners, bottles: live.model.bottles, places: samplePlaces)
    #expect(map.target(of: file(preview, inside)) == (counts ? .runner(preview) : nil))
}

@Test @MainActor func aYaaglFolderSplitsItsOwnFilesFromWhatItsWineWrites() async {
    let live = await Live()
    let map = LiveMap(runners: live.model.runners, bottles: live.model.bottles, places: samplePlaces)
    #expect(map.target(of: file(yaagl, "wine/lib/wine/x86_64-unix/winemac.so")) == .runner(yaagl))
    #expect(map.target(of: file(yaagl, "dxmt/x86_64-windows/d3d11.dll")) == .runner(yaagl))
    #expect(map.target(of: file(yaagl, ".storage/wine_tag.neustorage")) == .runner(yaagl))
    #expect(map.target(of: file(yaagl, "wineprefix/user.reg")) == .prefix(yaagl))
    #expect(map.target(of: file(yaagl, "dxmt.conf")) == .prefix(yaagl))
    #expect(map.target(of: file(yaagl, "wineprefix/drive_c/users/sample/log.txt")) == nil)
    #expect(map.target(of: yaagl) == .relist)
}

@Test @MainActor func aBottleCountsOnlyTheFilesTheEngineReads() async throws {
    let live = await Live()
    let bottle = try #require(live.model.bottles.first).path
    let map = LiveMap(runners: live.model.runners, bottles: live.model.bottles, places: samplePlaces)
    for inside in LiveMap.bottleFiles {
        #expect(map.target(of: file(bottle, inside)) == .bottle(bottle))
    }
    #expect(map.target(of: file(bottle, "system.reg")) == nil)
    #expect(map.target(of: file(bottle, "dosdevices/c:")) == nil)
    #expect(map.target(of: bottle) == .relist)
    #expect(map.target(of: file(bottleRoot, "Another")) == .relist)
    #expect(map.target(of: file(bottleRoot, "Another/cxbottle.conf")) == .relist)
    #expect(map.target(of: file(bottleRoot, "Another/drive_c")) == nil)
    #expect(map.target(of: file(bottleRoot, "Another/drive_c/windows")) == nil)
    #expect(map.target(of: support) == .relist)
    #expect(map.target(of: file(keepRoot, "Originals/x")) == .keep)
    #expect(map.target(of: preferences) == .bottleFolder)
    let otherPreferences = preferences.deletingLastPathComponent()
    #expect(map.target(of: file(otherPreferences, "com.apple.finder.plist")) == nil)
    #expect(map.target(of: file(otherPreferences, "com.codeweavers.CrossOver.plist.Xa9b2")) == nil)
    #expect(map.target(of: URL(filePath: "/Users/sample/Documents/x")) == nil)
}

// MARK: - The sample

@Test @MainActor func theSamplesRunnerOpensAndQuitsWithTheEventsMacOSSends() async {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let scheduler = ManualScheduler()
    let sample = SampleLiveEvents(engine: engine, inner: nil, scheduler: scheduler)
    var events = sample.events.makeAsyncIterator()
    await scheduler.runDue()
    #expect(await events.next() == .launched(preview))
    #expect(await engine.running([preview]).first?.blockers?.first?.kind == .running)
    await scheduler.runDue()
    #expect(await events.next() == .quit(preview))
    #expect(await engine.running([preview]).first?.blockers == [])
}

@Test @MainActor func theSampleSourcePassesMacOSsEventsAndWatchesOnThrough() async {
    let inner = FakeSource()
    let sample = SampleLiveEvents(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), inner: inner, scheduler: ManualScheduler())
    var events = sample.events.makeAsyncIterator()
    inner.send.yield(.woke)
    #expect(await events.next() == .woke)
    sample.watch(deep: [preview], shallow: [support])
    #expect(inner.deep == [preview] && inner.shallow == [support])
}

@Test @MainActor func theTaskSchedulerWorksAfterItsDelay() async {
    var worked = false
    await withCheckedContinuation { (done: CheckedContinuation<Void, Never>) in
        TaskScheduler().after(.milliseconds(10)) {
            worked = true
            done.resume()
        }
    }
    #expect(worked)
}

/// An engine that knows only how to read runners whole.
private struct Whole: PatchEngine {
    let runner: Runner
    func listRunners() async throws -> [Runner] { [runner] }
    func inspectRunner(at url: URL) async throws -> Runner {
        guard url == runner.path else { throw EngineError.failed("gone") }
        return runner
    }
    func listBottles() async throws -> [Bottle] { [] }
    func inspectBottle(at url: URL) async throws -> Bottle { throw EngineError.failed("gone") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { AsyncThrowingStream { $0.finish() } }
}

@Test func anEngineWithoutItsOwnRunningCheckReadsTheRunnerWhole() async throws {
    let blockers = [
        Blocker(.running, "It runs."), Blocker(.notWritable, "Locked."), Blocker(.cannotCheckRunning, "No ps."),
    ]
    let runner = Runner(
        kind: .crossover, name: "CrossOver", path: Sample.crossOver, version: nil, wineVersion: nil, wine: .original,
        gptk: .absent, dxmt: .absent, blockers: blockers)
    let engine = Whole(runner: runner)
    let gone = URL(filePath: "/Applications/Gone.app", directoryHint: .isDirectory)
    #expect(
        await engine.running([Sample.crossOver, gone]) == [
            RunningRead(runner: Sample.crossOver, blockers: [blockers[0], blockers[2]]),
            RunningRead(runner: gone, blockers: nil),
        ])
    #expect(await engine.places() == nil)
}
