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
    let suite = "Cuvee test \(UUID().uuidString)"
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    #expect(DefaultsCardStore(suiteName: suite).picks.isEmpty)
    DefaultsCardStore(suiteName: suite).save([Sample.crossOver: .rtx5090, Sample.yaagl: .rtx4070])
    #expect(DefaultsCardStore(suiteName: suite).picks == [Sample.crossOver: .rtx5090, Sample.yaagl: .rtx4070])
}

@Test func aCardThisVersionDoesNotKnowIsLeftOutRatherThanGuessed() throws {
    let suite = "Cuvee test \(UUID().uuidString)"
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer { defaults.removePersistentDomain(forName: suite) }
    defaults.set(
        ["/Applications/CrossOver.app/": "rtx9090", "/Applications/CrossOver Preview.app/": "rtx5090"],
        forKey: DefaultsCardStore.key)
    #expect(DefaultsCardStore(suiteName: suite).picks == [Sample.crossOverPreview: .rtx5090])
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
    #expect(model.gamesSee[Sample.yaaglZZZ]?.value?.disagreements == [])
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

@Test @MainActor func aRunnerPatchedAsAnotherCardSaysSoAndStaysGreen() async throws {
    // The second CrossOver: patched as the RTX 5090 before cards could be
    // picked, with every layer agreeing on it.
    let model = await loaded(.dxmtD3D12)
    let crossOver = try runner(model, Sample.crossOver)
    #expect(model.card(for: crossOver) == .rtx4090)
    #expect(model.patchedOtherCard(of: crossOver) == .rtx5090)
    #expect(crossOver.reportedCard == "RTX 5090")
    #expect(!model.gamesMaySeeDifferentCards(on: crossOver))
    #expect(model.status(of: crossOver) == .consistent)
    #expect(model.statusLabel(of: crossOver) == "Patched as RTX 5090")
    #expect(
        model.eligibility(of: crossOver, in: .wine) == .change("Ticking it makes it report the RTX 4090 instead."))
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
    // RTX 5090: with the 4090 picked, Wine is what to change; with the 5090
    // picked, DXMT is.
    let model = await loaded(.twoCrossOvers)
    await model.restore(Sample.crossOverPreview, in: .dxmt)
    let preview = try runner(model, Sample.crossOverPreview)
    let before = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(before.disagreeing.flatMap(\.remedies) == [.gpuIdentity])
    await model.pick(.rtx5090, for: preview)
    let after = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(after.disagreeing.flatMap(\.remedies) == [.dxmt])
}

// MARK: - Bottles every CrossOver shares

@Test @MainActor func bottlesGetTheIdentityWhileEveryCrossOverPicksTheSameCard() async throws {
    let model = await loaded(.twoCrossOvers, picks: [Sample.crossOver: .rtx5090, Sample.crossOverPreview: .rtx5090])
    #expect(model.cardConflict(of: .crossover) == nil)
    #expect(model.cardConflictNote(of: .crossover) == nil)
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
        model.cardConflictNote(of: .crossover)
            == "Bottles are shared by every CrossOver and hold one card. CrossOver picks the RTX 4090 and "
            + "CrossOver Preview picks the RTX 5090, so Apply leaves the bottles' identity as it is. "
            + "They hold the RTX 5090.")
    #expect(model.cardConflict(of: .yaagl) == nil)
}

@Test @MainActor func theConflictNoteSaysEveryCrossOversPick() async throws {
    // allStates: CrossOver and CrossOver Preview, bottles holding no card
    // of Cuvee's whole.
    let model = await loaded(.allStates, picks: [Sample.crossOverPreview: .rtx4080])
    #expect(
        model.cardConflictNote(of: .crossover)
            == "Bottles are shared by every CrossOver and hold one card. CrossOver picks the RTX 4090 and "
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
    #expect(model.cardConflictNote(of: .crossover)?.hasSuffix("They hold the RTX 5090.") == true)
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
