import Foundation
import Testing

@testable import CuveeKit

// A clean run whose rows ended with the engine's notes says so in one line
// under its summary on its card under Runs, so a row done again shows it
// was written again without opening the log. A run with no notes, or one
// that did not go cleanly and opens its log anyway, has no such line.

@MainActor
private func loaded(cards: [URL: Card] = [:], failing: Set<URL> = []) async -> AppModel {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero, failing: failing),
        sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        cardStore: MemoryCardStore(cards), isSampleData: true)
    await model.refresh()
    return model
}

@Test @MainActor func aCleanRunWithNotesSaysTheFirstAndCountsTheRest() async throws {
    // Yaagl OS already reports the RTX 4090: its two libraries are written
    // again and nothing differs.
    let model = await loaded()
    model.setSelected(true, Sample.yaagl, in: .wine)
    await model.apply()
    let run = try #require(model.history.last)
    #expect(run.tally.isClean)
    #expect(run.notes == ["winemac.so: \(Sample.redone)", "win32u.so: \(Sample.redone)"])
    #expect(run.noteLine == "winemac.so: \(Sample.redone) And 1 more note on the rows.")
    #expect(!model.showsLog(of: run))
}

@Test @MainActor func aCleanRunWithOneNoteSaysIt() async throws {
    let model = await loaded()
    await model.loadDXMTBuilds()
    model.setSelected(true, Sample.yaaglZZZ, in: .dxmt)
    await model.apply()
    let run = try #require(model.history.last)
    let note = try #require(run.notes.first)
    #expect(run.notes.count == 1)
    #expect(run.noteLine == note)
}

@Test @MainActor func aCleanRunWithoutNotesHasNoLine() async throws {
    // Yaagl ZZZ OS's libraries are as Yaagl ships them: patched, no notes.
    let model = await loaded()
    model.setSelected(true, Sample.yaaglZZZ, in: .wine)
    await model.apply()
    let run = try #require(model.history.last)
    #expect(run.tally.isClean)
    #expect(run.notes.isEmpty)
    #expect(run.noteLine == nil)
}

@Test @MainActor func aRunThatDidNotGoCleanlyHasNoLine() async throws {
    // Yaagl OS is done again, with notes, while Yaagl ZZZ OS fails.
    let model = await loaded(failing: [Sample.yaaglZZZ])
    model.setSelected(true, Sample.yaagl, in: .wine)
    model.setSelected(true, Sample.yaaglZZZ, in: .wine)
    await model.apply()
    let run = try #require(model.history.last)
    #expect(!run.tally.isClean)
    #expect(!run.notes.isEmpty)
    #expect(run.noteLine == nil)
    #expect(model.showsLog(of: run))
}
