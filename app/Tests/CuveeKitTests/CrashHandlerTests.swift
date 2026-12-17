import Foundation
import Testing

@testable import CuveeKit

// Crash handlers closed games left running: read with whether each runner
// runs, shown on that runner's page once two reads in a row list them, in
// place of its "in use" line when they alone keep it running, and ended by
// one Force Quit.

private let crashpad = LeftHandler(pid: 4321, name: "crashpad_handler.exe", game: "Game.exe")
private let unity = LeftHandler(pid: 4400, name: "UnityCrashHandler64.exe", game: "Other.exe")

extension PreviewEngine {
    /// Leaves `handlers` on the runner at `url`, which then runs.
    /// The sample's leftover processes are taken away, so a page's notes
    /// are about the handlers only.
    fileprivate func leave(_ handlers: [LeftHandler], on url: URL, alone: Bool = false) {
        leftovers = []
        self.handlers[url] = handlers
        if alone { onlyHandlers.insert(url) } else { onlyHandlers.remove(url) }
        setRunning(true, url)
    }

    /// Puts the sample's leftover `processes` back, the one with pid `stuck`
    /// one that Force Quit cannot end.
    fileprivate func keep(_ processes: [CuveeKit.WineProcess], stuck: UInt32) {
        leftovers = processes
        unkillable = [stuck]
    }

    fileprivate func answer(_ outcome: ForceQuitResult.Outcome, for pid: UInt32) {
        handlerAnswers[pid] = outcome
    }

    fileprivate func block(_ url: URL, _ blocker: Blocker) {
        guard let index = runners.firstIndex(where: { $0.path == url }) else { return }
        runners[index].blockers.append(blocker)
    }
}

@MainActor
private func loaded(_ handlers: [LeftHandler] = [crashpad], alone: Bool = false) async -> (AppModel, PreviewEngine) {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    await engine.leave(handlers, on: Sample.crossOverPreview, alone: alone)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return (model, engine)
}

/// Reads whether runners run `times` times in a row, as the poll does.
@MainActor private func read(_ model: AppModel, times: Int = 2) async {
    for _ in 0..<times { await model.rereadRunning() }
}

@MainActor private func preview(_ model: AppModel) throws -> Runner {
    try #require(model.runners.first { $0.path == Sample.crossOverPreview })
}

private let oneNote =
    "crashpad_handler.exe is still running, though Game.exe has closed. It keeps the game's shader cache "
    + "locked, so the next launch may compile its shaders again. Cuvee can't change CrossOver Preview until it "
    + "ends. If the game crashed, it may still be sending a report."

// MARK: - Showing

@Test @MainActor func aHandlerShowsOnlyOnceTwoReadsInARowListIt() async throws {
    let (model, _) = await loaded()
    await read(model, times: 1)
    #expect(model.handlers(shownOn: try preview(model)).isEmpty)
    #expect(model.handlerNote(of: try preview(model)) == nil)
    await read(model, times: 1)
    #expect(model.handlers(shownOn: try preview(model)) == [crashpad])
    #expect(model.handlerNote(of: try preview(model)) == oneNote)
}

@Test @MainActor func aHandlerGoneAtTheNextReadLeavesAtOnce() async throws {
    let (model, engine) = await loaded()
    await read(model)
    await engine.leave([], on: Sample.crossOverPreview)
    await read(model, times: 1)
    #expect(model.handlerNote(of: try preview(model)) == nil)
}

@Test @MainActor func aHandlerNewToTheLatestReadWaitsForTheNext() async throws {
    let (model, engine) = await loaded()
    await read(model)
    await engine.leave([crashpad, unity], on: Sample.crossOverPreview)
    await read(model, times: 1)
    #expect(model.handlers(shownOn: try preview(model)) == [crashpad])
    await read(model, times: 1)
    #expect(model.handlers(shownOn: try preview(model)) == [crashpad, unity])
}

@Test @MainActor func aHandlerOfAnotherPidIsANewHandler() async throws {
    let (model, engine) = await loaded()
    await read(model)
    let again = LeftHandler(pid: 5000, name: crashpad.name, game: crashpad.game)
    await engine.leave([again], on: Sample.crossOverPreview)
    await read(model, times: 1)
    #expect(model.handlers(shownOn: try preview(model)).isEmpty)
}

@Test @MainActor func aHandlerOfAnotherGameIsANewHandler() async throws {
    let (model, engine) = await loaded()
    await read(model)
    let other = LeftHandler(pid: crashpad.pid, name: crashpad.name, game: "Other.exe")
    await engine.leave([other], on: Sample.crossOverPreview)
    await read(model, times: 1)
    #expect(model.handlers(shownOn: try preview(model)).isEmpty)
}

@Test @MainActor func handlersShowOnlyOnTheirRunnersPage() async throws {
    let (model, _) = await loaded()
    await read(model)
    let others = model.runners.filter { $0.path != Sample.crossOverPreview }
    #expect(!others.isEmpty)
    #expect(others.allSatisfy { model.handlerNote(of: $0) == nil })
}

@Test @MainActor func theNoteNamesTheRunnerAsItsPageDoes() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let yaagl = try #require(await engine.runners.first { $0.kind == .yaagl })
    await engine.leave([crashpad], on: yaagl.path)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await read(model)
    let page = try #require(model.runners.first { $0.path == yaagl.path })
    #expect(model.handlerNote(of: page)?.contains("Cuvee can't change \(page.name) until it ends.") == true)
}

@Test @MainActor func severalHandlersShareOneNote() async throws {
    let (model, _) = await loaded([crashpad, unity])
    await read(model)
    #expect(
        model.handlerNote(of: try preview(model))
            == "Crash handlers are still running, though their games have closed: crashpad_handler.exe for "
            + "Game.exe (pid 4321), UnityCrashHandler64.exe for Other.exe (pid 4400). They keep the games' shader "
            + "caches locked, so the next launches may compile their shaders again. Cuvee can't change "
            + "CrossOver Preview until they end. If a game crashed, it may still be sending a report.")
}

@Test @MainActor func aRunnerNoLongerThereDropsItsHandlers() async throws {
    let (model, engine) = await loaded()
    await read(model)
    await engine.remove(runner: Sample.crossOverPreview)
    await read(model, times: 1)
    #expect(model.crashHandlers.shown[Sample.crossOverPreview] == nil)
    #expect(model.crashHandlers.last[Sample.crossOverPreview] == nil)
}

// MARK: - The "in use" line

@Test @MainActor func handlersAloneStandInForTheInUseLine() async throws {
    let (model, _) = await loaded(alone: true)
    await read(model)
    let page = try preview(model)
    #expect(model.notes(of: page) == [.handlers(oneNote)])
}

@Test @MainActor func handlersBesideSomethingElseLeaveTheInUseLine() async throws {
    let (model, _) = await loaded(alone: false)
    await read(model)
    let page = try preview(model)
    #expect(model.notes(of: page) == [.blocker(Sample.isRunning(page.name)), .handlers(oneNote)])
}

@Test @MainActor func theInUseLineStaysUntilTheHandlersShow() async throws {
    let (model, _) = await loaded(alone: true)
    await read(model, times: 1)
    let page = try preview(model)
    #expect(model.notes(of: page) == [.blocker(Sample.isRunning(page.name))])
}

@Test @MainActor func handlersAloneLeaveOtherBlockersStanding() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    await engine.leave([crashpad], on: Sample.crossOverPreview, alone: true)
    await engine.block(Sample.crossOverPreview, Blocker(.notWritable, "Cuvee cannot write to lib."))
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await read(model)
    #expect(model.notes(of: try preview(model)) == [.blocker("Cuvee cannot write to lib."), .handlers(oneNote)])
}

// MARK: - Force Quit

@Test @MainActor func forceQuitEndsTheShownHandlersOnTheirRunner() async throws {
    let (model, engine) = await loaded([crashpad, unity])
    await read(model)
    await model.forceQuit(model.handlers(shownOn: try preview(model)), on: try preview(model))
    let asked = await engine.handlerQuits
    #expect(asked.map(\.runner) == [Sample.crossOverPreview])
    #expect(asked.map(\.handlers) == [[crashpad, unity]])
    #expect(model.handlerNote(of: try preview(model)) == nil)
    #expect(!model.isForceQuitting)
}

@Test @MainActor func anEndedHandlerAddsNothingToTheLog() async throws {
    let (model, _) = await loaded()
    await read(model)
    let before = model.log.count
    await model.forceQuit([crashpad], on: try preview(model))
    #expect(model.log.count == before)
}

@Test @MainActor func aHandlerThatEndedBeforeTheClickIsLogged() async throws {
    let (model, engine) = await loaded()
    await read(model)
    await engine.answer(.gone("pid 4321 had already ended."), for: crashpad.pid)
    await model.forceQuit([crashpad], on: try preview(model))
    #expect(model.log.map(\.text).contains("pid 4321 had already ended."))
    #expect(model.handlerNote(of: try preview(model)) == nil)
}

@Test @MainActor func aHandlerNoLongerLeftOverAtTheClickIsLeftAndLogged() async throws {
    let (model, engine) = await loaded()
    await read(model)
    let why = "crashpad_handler.exe (pid 4321) was left running: Game.exe is running again."
    await engine.answer(.leftRunning(why), for: crashpad.pid)
    await model.forceQuit([crashpad], on: try preview(model))
    #expect(model.log.map(\.text).contains(why))
    #expect(model.handlerFailures(of: try preview(model)).isEmpty)
    #expect(model.handlerNote(of: try preview(model)) == nil)
}

@Test @MainActor func aHandlerLeftRunningNeedsTwoReadsToShowAgain() async throws {
    let (model, engine) = await loaded()
    await read(model)
    await engine.answer(.leftRunning("Left running."), for: crashpad.pid)
    await model.forceQuit([crashpad], on: try preview(model))
    await read(model, times: 1)
    #expect(model.handlerNote(of: try preview(model)) == nil)
    await read(model, times: 1)
    #expect(model.handlerNote(of: try preview(model)) == oneNote)
}

@Test @MainActor func aHandlerThatCannotBeEndedKeepsItsReasonUnderTheNote() async throws {
    let (model, engine) = await loaded()
    await read(model)
    let why = "crashpad_handler.exe (pid 4321) is still running after Force Quit."
    await engine.answer(.failed(why), for: crashpad.pid)
    await model.forceQuit([crashpad], on: try preview(model))
    #expect(model.handlers(shownOn: try preview(model)) == [crashpad])
    #expect(model.handlerFailures(of: try preview(model)) == [why])
    #expect(model.log.map(\.text).contains(why))
}

@Test @MainActor func theNextForceQuitOfAHandlerClearsItsEarlierReason() async throws {
    let (model, engine) = await loaded()
    await read(model)
    await engine.answer(.failed("Still running."), for: crashpad.pid)
    await model.forceQuit([crashpad], on: try preview(model))
    #expect(model.handlerFailures(of: try preview(model)) == ["Still running."])
    await engine.answer(.leftRunning("Left running."), for: crashpad.pid)
    await model.forceQuit([crashpad], on: try preview(model))
    #expect(model.forceQuitFailures[crashpad.pid] == nil)
}

@Test @MainActor func aForceQuitOfOneHandlerKeepsAnothersReason() async throws {
    let (model, engine) = await loaded([crashpad, unity])
    await read(model)
    await engine.answer(.failed("Still running."), for: crashpad.pid)
    await model.forceQuit([crashpad], on: try preview(model))
    await model.forceQuit([unity], on: try preview(model))
    #expect(model.handlerFailures(of: try preview(model)) == ["Still running."])
}

/// The sample's two leftover drivers with the first one stuck, and
/// `crashpad` shown on CrossOver Preview's page.
@MainActor private func leftoversAndAHandler() async -> (AppModel, PreviewEngine) {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let drivers = await engine.leftovers
    await engine.leave([crashpad], on: Sample.crossOverPreview)
    await engine.keep(drivers, stuck: drivers[0].pid)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await read(model)
    return (model, engine)
}

@Test @MainActor func aForceQuitOfHandlersKeepsTheLeftoversReasons() async throws {
    let (model, engine) = await leftoversAndAHandler()
    let page = try preview(model)
    await model.forceQuit(model.leftovers(shownOn: page))
    let reasons = model.forceQuitFailures(of: model.leftovers(shownOn: page))
    #expect(reasons.count == 1)
    await engine.answer(.failed("Still running."), for: crashpad.pid)
    await model.forceQuit([crashpad], on: page)
    #expect(model.forceQuitFailures(of: model.leftovers(shownOn: page)) == reasons)
}

@Test @MainActor func aForceQuitOfLeftoversKeepsTheHandlersReasons() async throws {
    let (model, engine) = await leftoversAndAHandler()
    let page = try preview(model)
    await engine.answer(.failed("Still running."), for: crashpad.pid)
    await model.forceQuit([crashpad], on: page)
    await model.forceQuit(model.leftovers(shownOn: page))
    #expect(model.handlerFailures(of: page) == ["Still running."])
}

@Test @MainActor func forceQuitWithNothingListedAsksNothing() async throws {
    let (model, engine) = await loaded()
    await model.forceQuit([], on: try preview(model))
    #expect(await engine.handlerQuits.isEmpty)
}
