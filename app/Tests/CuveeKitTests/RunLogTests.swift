import Foundation
import Testing

@testable import CuveeKit

// Each run keeps the log lines written from its start to its end, and no
// others. Lines outside a run stay in the full log alone. Clear Log empties
// the full log only. The full log is never kept on disk; the runs are
// (SavedRunsTests).

private let preview = Sample.crossOverPreview
private let zzz = Sample.yaaglZZZ

@MainActor
private func model(
    cardStore: any CardStore = MemoryCardStore(), termsStore: any TermsStore = MemoryTermsStore(accepted: true)
)
    async -> AppModel
{
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        termsStore: termsStore, cardStore: cardStore, isSampleData: true)
    await model.refresh()
    return model
}

/// Runs a GPU identity patch on Yaagl ZZZ OS, then a DXMT restore on
/// CrossOver Preview: two runs that write different lines.
@MainActor
private func twoRuns(on model: AppModel) async {
    model.setSelected(true, zzz, in: .wine)
    await model.apply()
    await model.restore(preview, in: .dxmt)
}

@Test @MainActor func eachRunKeepsOnlyTheLinesWrittenWhileItRan() async throws {
    let model = await model()
    let first = model.log.count
    model.setSelected(true, zzz, in: .wine)
    await model.apply()
    let second = try #require(model.log.firstIndex { $0.text.hasPrefix("Finished") }) + 1
    let betweenRuns = model.log.count
    await model.restore(preview, in: .dxmt)
    #expect(model.history.count == 2)
    let lines = model.history.map(\.lines)
    #expect(lines[0] == Array(model.log[first..<second]))
    #expect(lines[1] == Array(model.log[betweenRuns..<(betweenRuns + lines[1].count)]))
    #expect(lines.allSatisfy { $0.count > 1 })
    #expect(lines.allSatisfy { $0.last?.text.hasPrefix("Finished") == true })
    #expect(Set(lines[0].map(\.id)).isDisjoint(with: lines[1].map(\.id)))
    #expect(lines[0].contains { $0.text.contains("Yaagl ZZZ OS") })
    #expect(!lines[1].contains { $0.text.contains("Yaagl ZZZ OS") })
}

@Test @MainActor func aLineOutsideARunIsInTheLogAndInNoRun() async throws {
    let model = await model()
    model.recordUpdate(.checkFailed("offline"))
    await twoRuns(on: model)
    #expect(model.runLines == nil)
    model.recordUpdate(.upToDate)
    let outside = [UpdateOutcome.checkFailed("offline").logLine, UpdateOutcome.upToDate.logLine]
    for text in outside {
        #expect(model.log.contains { $0.text == text })
        #expect(!model.history.contains { $0.lines.contains { $0.text == text } })
    }
}

@Test @MainActor func clearLogEmptiesTheLogAndEachRunKeepsItsLines() async throws {
    let model = await model()
    await twoRuns(on: model)
    let history = model.history
    #expect(!model.log.isEmpty)
    model.clearLog()
    #expect(model.log.isEmpty)
    #expect(model.history == history)
    #expect(model.history.allSatisfy { !$0.lines.isEmpty })
    model.setSelected(true, zzz, in: .wine)
    await model.apply()
    let ids = model.history.flatMap { $0.lines.map(\.id) }
    #expect(Set(ids).count == ids.count)
}

@Test @MainActor func noLogLineIsKeptOnDiskOrInANewWindow() async throws {
    let folder = FileManager.default.temporaryDirectory.appending(
        path: "cuvee-test-\(UUID().uuidString)", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    defer { try? FileManager.default.removeItem(at: folder) }
    let suite = folder.appending(path: "defaults").path(percentEncoded: false)
    let cards = DefaultsCardStore(suiteName: suite)
    let terms = DefaultsTermsStore(suiteName: suite)
    let first = await model(cardStore: cards, termsStore: terms)
    first.recordUpdate(.checkFailed("offline"))
    await twoRuns(on: first)
    let defaults = try #require(UserDefaults(suiteName: suite))
    let kept = defaults.persistentDomain(forName: suite).map { "\($0)" } ?? ""
    for line in first.history.flatMap(\.lines) + first.log {
        #expect(!kept.contains(line.text))
    }
    let second = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        termsStore: terms, cardStore: cards, isSampleData: true)
    #expect(second.log.isEmpty)
    #expect(second.history.isEmpty)
}

@Test @MainActor func aRunLogStaysAsTheUserLeftItAndStartsOpenWhenTheRunDidNotEndClean() async throws {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero, deniesAppManagement: true),
        sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
    await model.refresh()
    model.setSelected(true, zzz, in: .wine)
    await model.apply()
    model.setSelected(true, preview, in: .wine)
    await model.apply()
    let clean = try #require(model.history.first)
    let refused = try #require(model.history.last)
    #expect(clean.tally.isClean)
    #expect(!refused.tally.isClean)
    #expect(!model.showsLog(of: clean))
    #expect(model.showsLog(of: refused))
    model.setShowsLog(true, of: clean)
    model.setShowsLog(false, of: refused)
    #expect(model.showsLog(of: clean))
    #expect(!model.showsLog(of: refused))
}

@Test @MainActor func whatTheEngineNotesIsInTheRunsLogAfterTheTargetsName() async throws {
    // Yaagl OS already reports the RTX 4090, the card it is applied with, so
    // its Wine is written again and noted as such.
    let model = await model()
    model.setSelected(true, Sample.yaagl, in: .wine)
    await model.apply()
    let notes = try #require(model.resultNotes[ResultKey(.wine, Sample.yaagl)])
    let noted = notes.map { "Yaagl OS: \($0)" }
    let run = try #require(model.history.last)
    #expect(!noted.isEmpty)
    #expect(noted.allSatisfy { line in run.lines.contains { $0.text == line } })
    #expect(noted.allSatisfy { line in model.log.contains { $0.text == line } })
}
