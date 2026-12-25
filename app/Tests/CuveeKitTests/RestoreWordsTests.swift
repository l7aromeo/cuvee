import Foundation
import Testing

@testable import CuveeKit

// Restore Original goes back to what the vendor ships, never to what an
// earlier Apply left. Its help says so before, and the row's line says after
// what is back, by what the disk then holds.

private let preview = Sample.crossOverPreview

@MainActor
private func loaded() async -> AppModel {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor
private func runner(_ model: AppModel, _ path: URL = preview) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

private func holding(
    _ kind: RunnerKind = .crossover, wine: PatchState = .original, gptk: ComponentState = .absent,
    dxmt: ComponentState = .absent
) -> Runner {
    Runner(
        kind: kind, name: "Made up", path: URL(filePath: "/Applications/Made up.app"), version: nil, wine: wine,
        gptk: gptk, dxmt: dxmt)
}

@Test(arguments: [
    (holding(), PatchSection.wine, "CrossOver's own Wine files are back." as String?),
    (holding(.yaagl), .wine, "Yaagl's own Wine files are back."),
    (holding(wine: .patched), .wine, nil),
    (holding(gptk: .stock(version: "3.0")), .gptk, "CrossOver's own GPTK 3.0 is back."),
    (holding(gptk: .stock(version: nil)), .gptk, "CrossOver's own GPTK is back."),
    (holding(gptk: .absent), .gptk, "GPTK is gone again: this CrossOver ships without it."),
    (holding(gptk: .installed(version: "4.0")), .gptk, nil),
    (holding(gptk: .present(version: nil)), .gptk, nil),
    (holding(.yaagl, dxmt: .stock(version: "v0.71")), .dxmt, "Yaagl's own DXMT v0.71 is back."),
    (holding(dxmt: .absent), .dxmt, "DXMT is gone again: this CrossOver ships without it."),
])
func theWordsNameWhatTheDiskHolds(_ runner: Runner, _ section: PatchSection, _ words: String?) {
    #expect(AppModel.restoredWords(section, of: runner) == words)
}

@Test func theHelpSaysItGoesBackToWhatTheVendorShips() {
    #expect(
        AppModel.restoreDoes(holding(.yaagl))
            == "Puts back what Yaagl ships here, at once, whatever was applied since.")
}

@Test @MainActor func afterRestoreTheRowSaysWhatIsBack() async throws {
    let model = await loaded()
    let key = ResultKey(.wine, preview)
    #expect(model.hasRestore(runner: try runner(model), in: .wine))
    await model.restore(preview, in: .wine)
    #expect(model.results[key] == .done)
    #expect(model.rowNotes(at: key).first == "CrossOver's own Wine files are back.")
}

/// Patched twice, as another card the second time: Restore still goes back
/// to CrossOver's own, not to the first card.
@Test @MainActor func afterASecondPatchRestoreStillGoesBackToTheOriginal() async throws {
    let model = await loaded()
    for card in [Card.rtx4090, .rtx4070] {
        await model.pick(card, for: try runner(model))
        model.setSelected(true, preview, in: .wine)
        await model.apply()
        #expect(try runner(model).card == card)
    }
    await model.restore(preview, in: .wine)
    #expect(try runner(model).wine == .original)
    #expect(model.rowNotes(at: ResultKey(.wine, preview)).first == "CrossOver's own Wine files are back.")
}

@Test @MainActor func anApplyIsNoRestore() async throws {
    let model = await loaded()
    let key = ResultKey(.wine, preview)
    await model.restore(preview, in: .wine)
    model.setSelected(true, preview, in: .wine)
    await model.apply()
    #expect(model.results[key] == .done)
    #expect(model.restoredLine(at: key) == nil)
}

@Test @MainActor func aRestoreThatDidNotFinishNamesNothing() async throws {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero, deniesAppManagement: true),
        sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await model.restore(preview, in: .wine)
    #expect(model.results[ResultKey(.wine, preview)] != .done)
    #expect(model.restoredLine(at: ResultKey(.wine, preview)) == nil)
}

/// Every row of the runner that Restore Originals put back says so, and
/// nothing of Cuvee's is left.
@Test @MainActor func afterRestoreOriginalsEachRowSaysWhatIsBack() async throws {
    let model = await loaded()
    let before = try runner(model)
    let restorable = model.sections(of: before).filter { model.hasRestore(runner: before, in: $0) }
    #expect(restorable.count >= 2)
    await model.restoreAll(of: try runner(model))
    for section in restorable {
        let key = ResultKey(section, preview)
        #expect(model.results[key] == .done)
        #expect(model.restoredLine(at: key) != nil, "\(section)")
    }
    let after = try runner(model)
    #expect(!model.sections(of: after).contains { model.hasRestore(runner: after, in: $0) })
}
