import CuveeBackend
import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// Windows processes a removed runner left running: read from the bridge
// on each refresh, shown on every CrossOver page when they hold a bottle
// open, and otherwise on every page, the one shown with no runner included,
// and logged once.

private let bottle = Sample.bottleRoot.appending(path: "D3DMetal")
private let removedCrossOver =
    "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/lib/wine/x86_64-windows/winedevice.exe"

private func process(_ pid: UInt32, _ files: [String]) -> CuveeKit.WineProcess {
    CuveeKit.WineProcess(pid: pid, name: "winedevice.exe", files: files)
}

private let inBottle = process(
    2535, [removedCrossOver, bottle.appending(path: "drive_c/windows").path(percentEncoded: false)])
private let outsideBottles = process(4100, [removedCrossOver, "/private/tmp"])

extension PreviewEngine {
    fileprivate func stick(_ pid: UInt32?) {
        unkillable = pid.map { [$0] } ?? []
    }

    fileprivate func set(leftovers: [CuveeKit.WineProcess], runners: [CuveeKit.Runner]? = nil) {
        self.leftovers = leftovers
        if let runners { self.runners = runners }
    }

    fileprivate func add(_ bottle: CuveeKit.Bottle) {
        bottles.append(bottle)
    }
}

@MainActor
private func loaded(
    _ scenario: PreviewEngine.Scenario = .typical, leftovers: [CuveeKit.WineProcess]? = nil,
    keepRunners: ((CuveeKit.Runner) -> Bool)? = nil
) async -> (AppModel, PreviewEngine) {
    let engine = PreviewEngine(scenario: scenario, stepDelay: .zero)
    if let leftovers { await engine.set(leftovers: leftovers) }
    if let keepRunners {
        await engine.set(leftovers: await engine.leftovers, runners: await engine.runners.filter(keepRunners))
    }
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return (model, engine)
}

@MainActor private func leftoverLines(_ model: AppModel) -> [String] {
    model.log.map(\.text).filter { $0.contains("still running") }
}

// MARK: - The sample

@Test @MainActor func theDeveloperMacsTwoDriversShowOnTheCrossOverPage() async throws {
    let (model, _) = await loaded()
    let preview = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    #expect(
        model.leftoverNote(of: preview)
            == "Wine processes from a runner that is no longer installed are still running: "
            + "winedevice.exe (pid 2535), winedevice.exe (pid 92902).")
    #expect(leftoverLines(model).isEmpty)
}

@Test @MainActor func aYaaglPageShowsNoLeftoverNote() async throws {
    let (model, _) = await loaded()
    let yaagl = try #require(model.runners.first { $0.kind == .yaagl })
    #expect(model.leftoverNote(of: yaagl) == nil)
}

@Test @MainActor func anotherScenarioHasNoLeftovers() async {
    let (model, _) = await loaded(.fresh)
    #expect(model.leftoverProcesses.isEmpty)
    #expect(model.runners.allSatisfy { model.leftoverNote(of: $0) == nil })
}

// MARK: - Notes and the log

@Test @MainActor func oneProcessIsNamedInTheSingular() async throws {
    let (model, _) = await loaded(leftovers: [inBottle])
    let preview = try #require(model.runners.first { $0.kind == .crossover })
    #expect(
        model.leftoverNote(of: preview)
            == "A Wine process from a runner that is no longer installed is still running: "
            + "winedevice.exe (pid 2535).")
}

@Test @MainActor func aProcessInNoBottleIsListedOnEveryPageAndLogged() async throws {
    let (model, _) = await loaded(leftovers: [outsideBottles])
    let note =
        "A Wine process from a runner that is no longer installed is still running: winedevice.exe (pid 4100)."
    #expect(model.strayLeftovers.map(\.pid) == [4100])
    #expect(model.runners.allSatisfy { model.leftoverNote(of: $0) == note })
    #expect(leftoverLines(model) == [note])
}

@Test @MainActor func severalStrayProcessesAreLoggedInThePlural() async {
    let (model, _) = await loaded(leftovers: [outsideBottles, process(4200, ["/private/tmp"])])
    #expect(
        leftoverLines(model) == [
            "Wine processes from a runner that is no longer installed are still running: "
                + "winedevice.exe (pid 4100), winedevice.exe (pid 4200)."
        ])
}

@Test @MainActor func onlyTheProcessesNoPageShowsAreLogged() async {
    let (model, _) = await loaded(leftovers: [inBottle, outsideBottles])
    #expect(leftoverLines(model).count == 1)
    #expect(leftoverLines(model).first?.contains("pid 4100") == true)
    #expect(leftoverLines(model).first?.contains("pid 2535") == false)
}

@Test @MainActor func theSameLeftoversAreLoggedOnceAcrossRefreshes() async {
    let (model, engine) = await loaded(leftovers: [outsideBottles])
    await model.refresh()
    #expect(leftoverLines(model).count == 1)
    await engine.set(leftovers: [outsideBottles, process(4200, ["/private/tmp"])])
    await model.refresh()
    #expect(leftoverLines(model).count == 2)
}

@Test @MainActor func leftoversThatComeBackAreLoggedAgain() async {
    let (model, engine) = await loaded(leftovers: [outsideBottles])
    await engine.set(leftovers: [])
    await model.refresh()
    await engine.set(leftovers: [outsideBottles])
    await model.refresh()
    #expect(leftoverLines(model).count == 2)
}

@Test @MainActor func aProcessInABottleIsOnEveryPageWhenNoCrossOverIsInstalled() async {
    let (model, _) = await loaded(leftovers: [inBottle], keepRunners: { $0.kind != .crossover })
    #expect(model.runners.allSatisfy { $0.kind == .yaagl })
    #expect(model.runners.allSatisfy { model.leftovers(shownOn: $0).map(\.pid) == [2535] })
    #expect(leftoverLines(model).first?.contains("pid 2535") == true)
}

@Test @MainActor func withNoRunnerTheLeftoversAreForThePageShownInstead() async {
    let (model, _) = await loaded(.empty)
    #expect(model.runners.isEmpty)
    #expect(model.strayLeftovers.map(\.pid) == [2535, 92902])
    #expect(
        model.leftoverNote(for: model.strayLeftovers)
            == "Wine processes from a runner that is no longer installed are still running: "
            + "winedevice.exe (pid 2535), winedevice.exe (pid 92902).")
}

@Test @MainActor func forceQuitEndsTheLeftoversListedWithNoRunner() async {
    let (model, _) = await loaded(.empty)
    await model.forceQuit(model.strayLeftovers)
    #expect(model.strayLeftovers.isEmpty)
    #expect(model.leftoverNote(for: model.strayLeftovers) == nil)
}

@Test @MainActor func aLeftoverListedWithNoRunnerKeepsItsReasonWhenItCannotBeEnded() async {
    let (model, engine) = await loaded(.empty)
    await engine.stick(2535)
    await model.forceQuit(model.strayLeftovers)
    #expect(model.strayLeftovers.map(\.pid) == [2535])
    #expect(model.forceQuitFailures(of: model.strayLeftovers).count == 1)
}

@Test @MainActor func theSampleWithoutCrossOverShowsItsLeftoversOnEveryYaaglPage() async {
    let (model, _) = await loaded(.yaaglOnly)
    #expect(!model.runners.isEmpty)
    #expect(model.runners.allSatisfy { model.leftovers(shownOn: $0).count == 2 })
}

@Test @MainActor func aProcessInAYaaglPrefixIsListedOnEveryPage() async throws {
    let prefix = URL(filePath: "/yaagl/prefix", directoryHint: .isDirectory)
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    await engine.add(
        CuveeKit.Bottle(name: "Prefix", path: prefix, runner: .yaagl, backend: .dxmt, identity: .notSet))
    await engine.set(leftovers: [process(5000, ["/yaagl/prefix/drive_c"])])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    // A Yaagl prefix is no CrossOver bottle, so no CrossOver page claims it.
    #expect(model.strayLeftovers.map(\.pid) == [5000])
    #expect(model.runners.allSatisfy { model.leftovers(shownOn: $0).map(\.pid) == [5000] })
    #expect(leftoverLines(model).first?.contains("pid 5000") == true)
}

@Test @MainActor func noLeftoversShowNothing() async {
    let (model, _) = await loaded(leftovers: [])
    #expect(model.runners.allSatisfy { model.leftoverNote(of: $0) == nil })
    #expect(leftoverLines(model).isEmpty)
}

@Test(arguments: [
    ("/B/D3DMetal", "/B/D3DMetal", true),
    ("/B/D3DMetal/drive_c/windows", "/B/D3DMetal", true),
    ("/B/D3DMetal/drive_c", "/B/D3DMetal/", true),
    ("/B/D3DMetal2/drive_c", "/B/D3DMetal", false),
    ("/B", "/B/D3DMetal", false),
])
func aPathIsUnderAFolderOnlyInsideIt(path: String, root: String, under: Bool) {
    #expect(AppModel.isPath(path, under: root) == under)
}

// MARK: - From the bridge

private final class LeftoverBridge: CuveeEngine, @unchecked Sendable {
    init() { super.init(noHandle: NoHandle()) }

    required init(unsafeFromHandle handle: UInt64) { super.init(unsafeFromHandle: handle) }

    override func leftoverWineProcesses() -> [CuveeBackend.WineProcess] {
        [
            CuveeBackend.WineProcess(
                pid: 2535, name: "winedevice.exe", files: ["/Gone/CrossOver.app", "/B/D3DMetal/drive_c"])
        ]
    }
}

@Test func theBridgesLeftoversComeAcrossWhole() async {
    #expect(
        await BackendEngine(engine: LeftoverBridge()).leftoverWineProcesses() == [
            CuveeKit.WineProcess(
                pid: 2535, name: "winedevice.exe", files: ["/Gone/CrossOver.app", "/B/D3DMetal/drive_c"])
        ])
}

// MARK: - Force Quit

/// Lists the leftovers given and answers a Force Quit as told, counting
/// the calls.
private final class QuitEngine: PatchEngine {
    let leftovers: Mutex<[CuveeKit.WineProcess]>
    let answers: Mutex<[UInt32: ForceQuitResult.Outcome]>
    let asked = Mutex<[[UInt32]]>([])

    init(_ leftovers: [CuveeKit.WineProcess], answers: [UInt32: ForceQuitResult.Outcome]) {
        self.leftovers = Mutex(leftovers)
        self.answers = Mutex(answers)
    }

    func listRunners() async throws -> [CuveeKit.Runner] {
        [CuveeKit.Runner(kind: .crossover, name: "CrossOver", path: Sample.crossOver, version: nil, wine: .original)]
    }
    func inspectRunner(at url: URL) async throws -> CuveeKit.Runner { throw CuveeKit.EngineError.notImplemented("") }
    func listBottles() async throws -> [CuveeKit.Bottle] {
        [CuveeKit.Bottle(name: "D3DMetal", path: bottle, runner: .crossover, backend: .d3dmetal, identity: .notSet)]
    }
    func inspectBottle(at url: URL) async throws -> CuveeKit.Bottle { throw CuveeKit.EngineError.notImplemented("") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { AsyncThrowingStream { $0.finish() } }
    func leftoverWineProcesses() async -> [CuveeKit.WineProcess] { leftovers.withLock { $0 } }
    func forceQuitLeftovers(_ pids: [UInt32]) async -> [ForceQuitResult] {
        asked.withLock { $0.append(pids) }
        return pids.map { pid in
            let outcome = answers.withLock { $0[pid] } ?? .quit
            if outcome == .quit { leftovers.withLock { $0.removeAll { $0.pid == pid } } }
            return ForceQuitResult(pid: pid, outcome)
        }
    }
}

@MainActor private func crossOverPage(_ model: AppModel) throws -> CuveeKit.Runner {
    try #require(model.runners.first { $0.kind == .crossover })
}

@Test @MainActor func forceQuitEndsTheSamplesLeftoversAndTheNoteGoes() async throws {
    let (model, _) = await loaded()
    let preview = try crossOverPage(model)
    let before = model.log.count
    await model.forceQuit(model.leftovers(shownOn: preview))
    #expect(model.leftoverProcesses.isEmpty)
    #expect(model.leftoverNote(of: try crossOverPage(model)) == nil)
    #expect(model.log.count == before)
    #expect(!model.isForceQuitting)
}

@Test @MainActor func aProcessThatCannotBeEndedStaysWithItsReasonUnderTheNote() async throws {
    let (model, _) = await loaded(.allStates)
    let page = try crossOverPage(model)
    await model.forceQuit(model.leftovers(shownOn: page))
    let after = try crossOverPage(model)
    #expect(model.leftovers(shownOn: after).map(\.pid) == [Sample.stuckPID])
    #expect(
        model.forceQuitFailures(of: after) == [
            "services.exe (pid 3310) could not be force quit: operation not permitted"
        ])
    #expect(model.log.last?.text == "services.exe (pid 3310) could not be force quit: operation not permitted")
}

@Test @MainActor func aGoneOrNoLongerLeftoverProcessIsLoggedButNotKeptOnThePage() async throws {
    let gone = process(10, [bottle.appending(path: "drive_c").path(percentEncoded: false)])
    let moved = process(11, [bottle.appending(path: "drive_c").path(percentEncoded: false)])
    let engine = QuitEngine(
        [gone, moved], answers: [10: .gone("pid 10 had already ended."), 11: .notLeftover("pid 11 is a game now.")])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await model.forceQuit(model.leftovers(shownOn: try crossOverPage(model)))
    #expect(model.log.suffix(2).map(\.text) == ["pid 10 had already ended.", "pid 11 is a game now."])
    #expect(model.forceQuitFailures(of: try crossOverPage(model)).isEmpty)
}

@Test @MainActor func onlyTheListedProcessesAreAskedToEnd() async throws {
    let listed = process(20, [bottle.appending(path: "drive_c").path(percentEncoded: false)])
    let elsewhere = process(21, ["/private/tmp"])
    let engine = QuitEngine([listed, elsewhere], answers: [:])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    // The page lists the one in its bottle and the one no page claims.
    let shown = model.leftovers(shownOn: try crossOverPage(model))
    #expect(shown.map(\.pid) == [20, 21])
    await model.forceQuit(shown)
    #expect(engine.asked.withLock { $0 } == [[20, 21]])
}

@Test @MainActor func nothingListedAsksNothing() async {
    let engine = QuitEngine([], answers: [:])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await model.forceQuit([])
    #expect(engine.asked.withLock { $0 }.isEmpty)
}

@Test @MainActor func aFailureGoesOnceTheNextForceQuitEndsIt() async throws {
    let stuck = process(30, [bottle.appending(path: "drive_c").path(percentEncoded: false)])
    let (model, engine) = await loaded(leftovers: [stuck])
    await engine.stick(30)
    await model.forceQuit(model.leftovers(shownOn: try crossOverPage(model)))
    #expect(model.forceQuitFailures(of: try crossOverPage(model)).count == 1)
    await engine.stick(nil)
    await model.forceQuit(model.leftovers(shownOn: try crossOverPage(model)))
    #expect(model.forceQuitFailures(of: try crossOverPage(model)).isEmpty)
    #expect(model.leftoverNote(of: try crossOverPage(model)) == nil)
}

@Test @MainActor func aFailureIsClearedByTheNextForceQuitEvenWhileStillListed() async throws {
    let stuck = process(40, [bottle.appending(path: "drive_c").path(percentEncoded: false)])
    let engine = QuitEngine([stuck], answers: [40: .failed("pid 40 would not end.")])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await model.forceQuit(model.leftovers(shownOn: try crossOverPage(model)))
    #expect(model.forceQuitFailures(of: try crossOverPage(model)) == ["pid 40 would not end."])
    engine.answers.withLock { $0[40] = .gone("pid 40 had already ended.") }
    await model.forceQuit(model.leftovers(shownOn: try crossOverPage(model)))
    #expect(model.leftovers(shownOn: try crossOverPage(model)).map(\.pid) == [40])
    #expect(model.forceQuitFailures(of: try crossOverPage(model)).isEmpty)
}

@Test @MainActor func aFailureIsNotShownOnceItsProcessIsNoLongerListed() async throws {
    let stuck = process(50, [bottle.appending(path: "drive_c").path(percentEncoded: false)])
    let engine = QuitEngine([stuck], answers: [50: .failed("pid 50 would not end.")])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await model.forceQuit(model.leftovers(shownOn: try crossOverPage(model)))
    engine.leftovers.withLock { $0 = [] }
    await model.refresh()
    #expect(model.forceQuitFailures(of: try crossOverPage(model)).isEmpty)
}

/// An engine that cannot end processes, as one that is not a PatchEngine
/// the bridge serves.
private struct BareEngine: PatchEngine {
    func listRunners() async throws -> [CuveeKit.Runner] { [] }
    func inspectRunner(at url: URL) async throws -> CuveeKit.Runner { throw CuveeKit.EngineError.notImplemented("") }
    func listBottles() async throws -> [CuveeKit.Bottle] { [] }
    func inspectBottle(at url: URL) async throws -> CuveeKit.Bottle { throw CuveeKit.EngineError.notImplemented("") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { AsyncThrowingStream { $0.finish() } }
}

@Test func anEngineThatCannotEndProcessesSaysSoForEach() async {
    let results = await BareEngine().forceQuitLeftovers([1, 2])
    #expect(
        results == [
            ForceQuitResult(pid: 1, .failed(cannotForceQuit)), ForceQuitResult(pid: 2, .failed(cannotForceQuit)),
        ])
}

@Test func anEngineThatCannotEndProcessesSaysSoForEachCrashHandler() async {
    let handlers = [
        CuveeKit.LeftHandler(pid: 1, name: "crashpad_handler.exe", game: "Game.exe"),
        CuveeKit.LeftHandler(pid: 2, name: "UnityCrashHandler64.exe", game: "Other.exe"),
    ]
    let results = await BareEngine().forceQuitHandlers(
        runner: URL(filePath: "/Applications/CrossOver.app", directoryHint: .isDirectory), handlers)
    #expect(
        results == [
            ForceQuitResult(pid: 1, .failed(cannotForceQuit)), ForceQuitResult(pid: 2, .failed(cannotForceQuit)),
        ])
}

/// Answers a Force Quit with one result of each outcome, recording the
/// pids asked.
private final class QuitBridge: CuveeEngine, @unchecked Sendable {
    let asked = Mutex<[[UInt32]]>([])

    init() { super.init(noHandle: NoHandle()) }

    required init(unsafeFromHandle handle: UInt64) { super.init(unsafeFromHandle: handle) }

    override func forceQuitLeftovers(pids: [UInt32]) -> [QuitResult] {
        asked.withLock { $0.append(pids) }
        return [
            QuitResult(pid: 1, name: "winedevice.exe", outcome: .quit, message: "winedevice.exe (pid 1) has ended."),
            QuitResult(pid: 2, name: nil, outcome: .gone, message: "pid 2 had already ended."),
            QuitResult(
                pid: 3, name: "game.exe", outcome: .notLeftover,
                message: "pid 3 is no longer a leftover Wine process, so it was left running."),
            QuitResult(
                pid: 4, name: "services.exe", outcome: .failed(why: "operation not permitted"),
                message: "services.exe (pid 4) could not be force quit: operation not permitted"),
        ]
    }
}

@Test func theBridgesResultsKeepTheEnginesSentences() async {
    let bridge = QuitBridge()
    let results = await BackendEngine(engine: bridge).forceQuitLeftovers([1, 2, 3, 4])
    #expect(bridge.asked.withLock { $0 } == [[1, 2, 3, 4]])
    #expect(
        results == [
            ForceQuitResult(pid: 1, .quit),
            ForceQuitResult(pid: 2, .gone("pid 2 had already ended.")),
            ForceQuitResult(
                pid: 3, .notLeftover("pid 3 is no longer a leftover Wine process, so it was left running.")),
            ForceQuitResult(pid: 4, .failed("services.exe (pid 4) could not be force quit: operation not permitted")),
        ])
}

@Test func theSampleSaysAProcessItDoesNotListHadAlreadyEnded() async {
    let results = await PreviewEngine(scenario: .typical, stepDelay: .zero).forceQuitLeftovers([999])
    #expect(results == [ForceQuitResult(pid: 999, .gone("pid 999 had already ended."))])
}
