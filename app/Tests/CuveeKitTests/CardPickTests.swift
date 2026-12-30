import Foundation
import Testing

@testable import CuveeKit

// The card each runner is to report: where the pick is kept, what Apply
// does with it, how the page reads a runner patched as another card, and
// what happens to bottles every CrossOver shares when the picks differ.

@MainActor private func loaded(
    _ scenario: PreviewEngine.Scenario, picks: [URL: Card] = [:]
) async -> AppModel {
    let model = AppModel(
        engine: PreviewEngine(scenario: scenario, stepDelay: .zero), sessionStore: MemorySessionStore(),
        termsStore: MemoryTermsStore(accepted: true), cardStore: MemoryCardStore(picks), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor private func runner(_ model: AppModel, _ path: URL) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

// MARK: - Where the pick is kept

@Test func picksKeptInDefaultsComeBackByRunnerPath() throws {
    try withTemporaryDefaults { suite, _ in
        #expect(DefaultsCardStore(suiteName: suite).picks.isEmpty)
        DefaultsCardStore(suiteName: suite).save([Sample.crossOver: .rtx5090, Sample.yaagl: .rtx4070])
        #expect(DefaultsCardStore(suiteName: suite).picks == [Sample.crossOver: .rtx5090, Sample.yaagl: .rtx4070])
    }
}

@Test func aCardThisVersionDoesNotKnowIsLeftOutRatherThanGuessed() throws {
    try withTemporaryDefaults { suite, defaults in
        defaults.set(
            ["/Applications/CrossOver.app/": "rtx9090", "/Applications/CrossOver Preview.app/": "rtx5090"],
            forKey: DefaultsCardStore.key)
        #expect(DefaultsCardStore(suiteName: suite).picks == [Sample.crossOverPreview: .rtx5090])
    }
}

@Test @MainActor func aPickIsKeptAndReadBackOnTheNextLaunch() async throws {
    let store = MemoryCardStore()
    let first = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        cardStore: store, isSampleData: true)
    await first.refresh()
    await first.pick(.rtx5090, for: try runner(first, Sample.yaagl))
    #expect(store.picks == [Sample.yaagl: .rtx5090])

    let next = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        cardStore: store, isSampleData: true)
    await next.refresh()
    #expect(next.card(for: try runner(next, Sample.yaagl)) == .rtx5090)
}

@Test @MainActor func pickingTheDefaultCardKeepsNoPick() async throws {
    let model = await loaded(.typical, picks: [Sample.yaagl: .rtx5090])
    await model.pick(.rtx4090, for: try runner(model, Sample.yaagl))
    #expect(model.picks.isEmpty)
    #expect(model.card(for: try runner(model, Sample.yaagl)) == .rtx4090)
}

@Test @MainActor func aRunnerNoLongerListedLosesItsPick() async throws {
    let gone = URL(filePath: "/Applications/Removed.app", directoryHint: .isDirectory)
    let store = MemoryCardStore([gone: .rtx5090, Sample.yaagl: .rtx4080])
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        cardStore: store, isSampleData: true)
    await model.refresh()
    #expect(model.picks == [Sample.yaagl: .rtx4080])
    #expect(store.picks == [Sample.yaagl: .rtx4080])
}

@Test @MainActor func aListingThatFailsForgetsNoPick() async throws {
    let store = MemoryCardStore([Sample.yaagl: .rtx4080])
    let model = AppModel(
        engine: PreviewEngine(scenario: .offline, stepDelay: .zero), sessionStore: MemorySessionStore(),
        cardStore: store, isSampleData: true)
    await model.refresh()
    if case .failed = model.detection {
        #expect(store.picks == [Sample.yaagl: .rtx4080])
    }
}

// MARK: - Apply

@Test @MainActor func applyMakesEachRunnerReportItsPickedCard() async throws {
    let model = await loaded(.typical, picks: [Sample.yaaglZZZ: .rtx4070])
    model.setSelected(true, Sample.yaaglZZZ, in: .wine)
    #expect(model.plannedJobs() == [.applyWineIdentity(runner: Sample.yaaglZZZ, bottles: [], card: .rtx4070)])
    await model.apply()
    let zzz = try runner(model, Sample.yaaglZZZ)
    #expect(zzz.wine == .patched)
    #expect(zzz.card == .rtx4070)
    #expect(model.gamesSee[Sample.yaaglZZZ]?.value?.tellsThePick == true)
}

@Test @MainActor func gptkAndDXMTInstallsCarryTheRunnersPicks() async throws {
    let model = await loaded(.typical, picks: [Sample.crossOverPreview: .rtx4080])
    await model.loadDXMTBuilds()
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    let dxmt = try #require(model.plannedJobs().first)
    #expect(dxmt.card(for: Sample.crossOverPreview) == .rtx4080)
    await model.apply()
    let preview = try runner(model, Sample.crossOverPreview)
    #expect(preview.dxmtCard == .rtx4080)
    #expect(preview.dxmtNotes.first == "Its NVAPI tells the RTX 4080.")
}

@Test func aJobWithoutAPickForARunnerUsesTheDefaultCard() {
    let job = Job.installDXMT(build: nil, d3d12: false, runners: [Sample.crossOver], bottles: [])
    #expect(job.card(for: Sample.crossOver) == .rtx4090)
    #expect(Job.restoreWineIdentity(runner: Sample.crossOver, bottles: []).card(for: Sample.crossOver) == .rtx4090)
}

// MARK: - A runner patched as another card

@Test @MainActor func aRunnerWithNoPickTakesTheCardItsWineIsPatchedAs() async throws {
    // The second CrossOver: patched as the RTX 5090 before cards could be
    // picked, with every layer telling it.
    let model = await loaded(.dxmtD3D12)
    let crossOver = try runner(model, Sample.crossOver)
    #expect(model.card(for: crossOver) == .rtx5090)
    #expect(model.picks[Sample.crossOver] == nil)
    #expect(model.patchedOtherCard(of: crossOver) == nil)
    #expect(!model.gamesAreToldAnotherCard(on: crossOver))
    #expect(model.status(of: crossOver) == .consistent)
    #expect(model.statusLabel(of: crossOver) == "Patched")
    #expect(
        model.eligibility(of: crossOver, in: .wine)
            == .redo("Already reports the RTX 5090. Ticking it patches it again from scratch."))
}

@Test @MainActor func aJobOnARunnerWithNoPickCarriesTheCardItsWineIsPatchedAs() async throws {
    let model = await loaded(.dxmtD3D12)
    model.setSelected(true, Sample.crossOver, in: .wine)
    let job = try #require(model.plannedJobs().first)
    #expect(job.card(for: Sample.crossOver) == .rtx5090)
    #expect(model.cards(of: [Sample.crossOver]) == [Sample.crossOver: .rtx5090])
}

@Test @MainActor func pickingTheDefaultCardOnARunnerPatchedAsAnotherKeepsThePickAndNeedsAttention() async throws {
    let model = await loaded(.dxmtD3D12)
    let crossOver = try runner(model, Sample.crossOver)
    await model.pick(.rtx4090, for: crossOver)
    // Kept, since unpicked the runner reports what its Wine holds.
    #expect(model.picks[Sample.crossOver] == .rtx4090)
    #expect(model.card(for: crossOver) == .rtx4090)
    #expect(model.patchedOtherCard(of: crossOver) == .rtx5090)
    #expect(model.isSelected(Sample.crossOver, in: .wine))
    #expect(model.status(of: crossOver) == .queued)
    #expect(
        model.eligibility(of: crossOver, in: .wine) == .change("report the RTX 4090 instead of the RTX 5090"))
    // Left unqueued, the runner says games are told another card.
    model.setSelected(false, Sample.crossOver, in: .wine)
    #expect(model.status(of: crossOver) == .needsAttention)
    #expect(model.statusLabel(of: crossOver) == "Needs attention: games are told another card")
    // Picking what Wine holds again is no pick: the disk leads.
    await model.pick(.rtx5090, for: crossOver)
    #expect(model.picks[Sample.crossOver] == nil)
    #expect(model.status(of: crossOver) == .consistent)
}

@Test @MainActor func anEarlierIdentityWithNoPickTakesTheCardItNames() async throws {
    // CrossOver Preview: Wine holds the earlier scripts' RTX 5090.
    let model = await loaded(.typical)
    let preview = try runner(model, Sample.crossOverPreview)
    #expect(model.card(for: preview) == .rtx5090)
    #expect(model.picks[Sample.crossOverPreview] == nil)
    #expect(
        model.wineNote(of: preview)
            == "Patched by the earlier scripts (driver 621.24). Applying moves it to the RTX 5090 with driver 999.99.")
    // Picking what it holds is no pick.
    await model.pick(.rtx5090, for: preview)
    #expect(model.picks[Sample.crossOverPreview] == nil)
}

@Test @MainActor func anEarlierIdentityNamingNoCardCuveeKnowsStartsOnTheDefault() async {
    let model = await loaded(.typical)
    let unnamed = Runner(
        kind: .crossover, name: "CrossOver", path: URL(filePath: "/Applications/Other CrossOver.app"),
        version: nil, wine: .patchedEarlierIdentity)
    #expect(model.card(for: unnamed) == .rtx4090)
}

@Test @MainActor func pickingTheDefaultCardOnAnEarlierIdentityKeepsThePickAndTheNoteNamesIt() async throws {
    let model = await loaded(.typical)
    await model.pick(.rtx4090, for: try runner(model, Sample.crossOverPreview))
    let preview = try runner(model, Sample.crossOverPreview)
    #expect(model.picks[Sample.crossOverPreview] == .rtx4090)
    #expect(model.card(for: preview) == .rtx4090)
    #expect(
        model.wineNote(of: preview)
            == "Patched by the earlier scripts (driver 621.24). Applying moves it to the RTX 4090 with driver 999.99.")
    #expect(model.isSelected(Sample.crossOverPreview, in: .wine))
    let job = try #require(model.plannedJobs().first)
    #expect(job.card(for: Sample.crossOverPreview) == .rtx4090)
}

@Test @MainActor func afterRestoreARunnerWithNoPickReportsTheDefaultCardAndQueuesNothing() async throws {
    let model = await loaded(.dxmtD3D12)
    await model.restore(Sample.crossOver, in: .wine)
    let crossOver = try runner(model, Sample.crossOver)
    #expect(crossOver.wine == .original)
    #expect(model.card(for: crossOver) == .rtx4090)
    #expect(model.picks[Sample.crossOver] == nil)
    #expect(model.queuedCount(of: crossOver) == 0)
    #expect(!model.isSelected(Sample.crossOver, in: .wine))
}

@Test @MainActor func crossOversPatchedAsDifferentCardsWithNoPicksLeaveTheBottlesAsTheyAre() async throws {
    // CrossOver is patched as the RTX 5090; Preview is patched as the
    // RTX 4090 under a pick, then read again by a model with no picks.
    let engine = PreviewEngine(scenario: .dxmtD3D12, stepDelay: .zero)
    let picking = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        cardStore: MemoryCardStore([Sample.crossOverPreview: .rtx4090]), isSampleData: true)
    await picking.refresh()
    picking.setSelected(true, Sample.crossOverPreview, in: .wine)
    await picking.apply()
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        cardStore: MemoryCardStore(), isSampleData: true)
    await model.refresh()
    let crossOver = try runner(model, Sample.crossOver)
    let preview = try runner(model, Sample.crossOverPreview)
    try #require(preview.wine == .patched && preview.card == .rtx4090)
    #expect(model.card(for: crossOver) == .rtx5090)
    #expect(model.card(for: preview) == .rtx4090)
    #expect(model.cardConflict(of: .crossover)?.map(\.card) == [model.card(for: crossOver), model.card(for: preview)])
    model.setSelected(true, Sample.crossOver, in: .wine)
    #expect(model.plannedJobs() == [.applyWineIdentity(runner: Sample.crossOver, bottles: [], card: .rtx5090)])
}

@Test @MainActor func aRunnerPatchedAsItsPickedCardIsPatchedAgainOnlyFromScratch() async throws {
    let model = await loaded(.dxmtD3D12, picks: [Sample.crossOver: .rtx5090])
    let crossOver = try runner(model, Sample.crossOver)
    #expect(model.patchedOtherCard(of: crossOver) == nil)
    #expect(model.statusLabel(of: crossOver) == "Patched")
    #expect(
        model.eligibility(of: crossOver, in: .wine)
            == .redo("Already reports the RTX 5090. Ticking it patches it again from scratch."))
}

@Test @MainActor func aNewPickReadsWhatGamesSeeAgainTowardIt() async throws {
    // CrossOver Preview with DXMT as shipped (RTX 4090) under a Wine on the
    // RTX 5090: unpicked it reports the 5090 its Wine holds, so DXMT is what
    // to change; with the 4090 picked, Wine is.
    let model = await loaded(.twoCrossOvers)
    await model.restore(Sample.crossOverPreview, in: .dxmt)
    let preview = try runner(model, Sample.crossOverPreview)
    let before = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(before.remedies == [.dxmt])
    await model.pick(.rtx4090, for: preview)
    let after = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(after.remedies == [.gpuIdentity])
}

// MARK: - Bottles every CrossOver shares

/// The note on the first CrossOver's page.
@MainActor private func conflictNote(_ model: AppModel) -> String? {
    model.runners.first { $0.kind == .crossover }.flatMap(model.cardConflictNote(on:))
}

@Test @MainActor func bottlesGetTheIdentityWhileEveryCrossOverPicksTheSameCard() async throws {
    let model = await loaded(.twoCrossOvers, picks: [Sample.crossOver: .rtx5090, Sample.crossOverPreview: .rtx5090])
    #expect(model.cardConflict(of: .crossover) == nil)
    #expect(conflictNote(model) == nil)
    model.setSelected(true, Sample.crossOver, in: .wine)
    guard case .applyWineIdentity(_, let bottles, let card) = model.plannedJobs().first else {
        Issue.record("a ticked GPU identity must plan its job")
        return
    }
    #expect(card == .rtx5090)
    #expect(Set(bottles) == Set(model.bottles.filter { $0.runner == .crossover }.map(\.path)))
}

@Test @MainActor func bottlesAreLeftAsTheyAreWhileCrossOversPickDifferentCards() async throws {
    let model = await loaded(.twoCrossOvers, picks: [Sample.crossOverPreview: .rtx5090])
    model.setSelected(true, Sample.crossOver, in: .wine)
    #expect(model.plannedJobs() == [.applyWineIdentity(runner: Sample.crossOver, bottles: [], card: .rtx4090)])
    // Every bottle in the sample holds the RTX 5090, as read from disk.
    #expect(
        conflictNote(model)
            == "Bottles are shared by every CrossOver and hold one card. CrossOver picks the RTX 4090 and "
            + "CrossOver Preview picks the RTX 5090, so Apply leaves the bottles' identity as it is. "
            + "They hold the RTX 5090.")
    #expect(model.cardConflict(of: .yaagl) == nil)
}

@Test @MainActor func theConflictNoteSaysEveryCrossOversPick() async throws {
    // allStates: CrossOver and CrossOver Preview, bottles holding no card
    // of Cuvee's whole.
    let model = await loaded(.allStates, picks: [Sample.crossOver: .rtx4090, Sample.crossOverPreview: .rtx4080])
    #expect(
        conflictNote(model)
            == "Bottles are shared by every CrossOver and hold one card. CrossOver picks the RTX 4090 and "
            + "CrossOver Preview picks the RTX 4080, so Apply leaves the bottles' identity as it is. "
            + "They hold no card of Cuvee's.")
}

@Test @MainActor func theConflictNoteSaysWhatARunnerWithNoPickIsPatchedAs() async throws {
    // allStates: CrossOver holds the earlier scripts' RTX 5090, unpicked.
    let model = await loaded(.allStates, picks: [Sample.crossOverPreview: .rtx4080])
    #expect(
        conflictNote(model)
            == "Bottles are shared by every CrossOver and hold one card. CrossOver is patched as the RTX 5090 and "
            + "CrossOver Preview picks the RTX 4080, so Apply leaves the bottles' identity as it is. "
            + "They hold no card of Cuvee's.")
}

@Test @MainActor func aBottleThatCannotBeReadDoesNotCountTowardWhatTheBottlesHold() async throws {
    let engine = PreviewEngine(scenario: .twoCrossOvers, stepDelay: .zero)
    await engine.addUnreadableBottle()
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(),
        cardStore: MemoryCardStore([Sample.crossOverPreview: .rtx5090]), isSampleData: true)
    await model.refresh()
    #expect(model.bottles.contains { $0.unreadable != nil })
    #expect(conflictNote(model)?.hasSuffix("They hold the RTX 5090.") == true)
}

extension PreviewEngine {
    fileprivate func addUnreadableBottle() {
        bottles.append(Sample.unreadableBottle)
    }
}

@Test func whatTheBottlesHoldIsOneCardNoneOrEachTheirOwn() {
    #expect(AppModel.holding([.rtx5090, .rtx5090]) == "They hold the RTX 5090.")
    #expect(AppModel.holding([nil, nil]) == "They hold no card of Cuvee's.")
    #expect(AppModel.holding([]) == "They hold no card of Cuvee's.")
    #expect(AppModel.holding([.rtx5090, nil]) == "Each keeps the card it holds.")
    #expect(AppModel.holding([.rtx5090, .rtx4070]) == "Each keeps the card it holds.")
}

@Test func aSentenceListJoinsWithCommasAndAnd() {
    #expect(AppModel.sentenceList([]) == "")
    #expect(AppModel.sentenceList(["a"]) == "a")
    #expect(AppModel.sentenceList(["a", "b"]) == "a and b")
    #expect(AppModel.sentenceList(["a", "b", "c"]) == "a, b and c")
}
