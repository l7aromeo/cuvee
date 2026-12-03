import Foundation
import Testing

@testable import CuveeKit

// What the sidebar and a runner's page say of a runner: the card it
// reports, its queued changes, its dot, its components and its bottles.

@MainActor private func loaded(_ scenario: PreviewEngine.Scenario) async -> AppModel {
    let model = AppModel(
        engine: PreviewEngine(scenario: scenario, stepDelay: .zero), sessionStore: MemorySessionStore(),
        termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
    await model.refresh()
    return model
}

private func runner(
    _ kind: RunnerKind = .crossover, wine: PatchState = .original, gptk: ComponentState = .notApplicable,
    dxmt: ComponentState = .notApplicable, blockers: [Blocker] = []
) -> Runner {
    Runner(
        kind: kind, name: "Made-up", path: URL(filePath: "/Applications/Made-up.app", directoryHint: .isDirectory),
        version: nil, wine: wine, gptk: gptk, dxmt: dxmt, blockers: blockers)
}

// MARK: - The card it reports

@Test func eachFamilyReportsItsOwnCardOncePatched() {
    #expect(runner(.crossover, wine: .patched).reportedCard == "RTX 5090")
    #expect(runner(.yaagl, wine: .patched).reportedCard == "RTX 4090")
}

@Test(arguments: [
    (PatchState.original, "Apple GPU"),
    (.patchedEarlierIdentity, "Earlier RTX identity"),
    (.partlyPatched, "Partly patched"),
    (.patchedUnsigned, "Patch not signed"),
    (.unsupported(reason: "unknown build"), "Build not supported"),
    (.missing, "Wine not found"),
])
func aRunnerNotFullyPatchedSaysWhatItReports(_ wine: PatchState, _ card: String) {
    #expect(runner(.crossover, wine: wine).reportedCard == card)
    #expect(runner(.yaagl, wine: wine).reportedCard == card)
}

// MARK: - Queued changes and the dot

@Test @MainActor func aRunnersQueuedCountIsItsOwnTickedRows() async throws {
    let model = await loaded(.typical)
    let preview = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    #expect(model.queuedCount(of: preview) == 0)
    model.setSelected(true, preview.path, in: .wine)
    model.setSelected(true, preview.path, in: .dxmt)
    // A ticked bottle belongs to every CrossOver; it is not this runner's.
    model.setSelected(true, Sample.bottleRoot.appending(path: "DXMT"), in: .dxmt)
    #expect(model.queuedCount(of: preview) == 2)
}

@Test @MainActor func queuedChangesComeFirstEvenOnABlockedRunner() async throws {
    let model = await loaded(.fresh)
    let blocked = try #require(model.runners.first { $0.path == Sample.crossOver })
    #expect(model.status(of: blocked) == .needsAttention)
    model.setSelected(true, blocked.path, in: .gptk)
    #expect(model.status(of: blocked) == .queued)
}

@Test(arguments: [
    (PatchState.patched, RunnerStatus.consistent),
    (.patchedEarlierIdentity, .needsAttention),
    (.partlyPatched, .needsAttention),
    (.patchedUnsigned, .needsAttention),
    (.unsupported(reason: "unknown build"), .needsAttention),
    (.missing, .needsAttention),
    (.original, .untouched),
])
@MainActor func aRunnersDotFollowsItsWine(_ wine: PatchState, _ status: RunnerStatus) async {
    let model = await loaded(.empty)
    #expect(model.status(of: runner(wine: wine)) == status)
}

@Test @MainActor func aBlockerNeedsAttentionEvenWhenPatched() async {
    let model = await loaded(.empty)
    let blocked = runner(wine: .patched, blockers: [Blocker(.running, "CrossOver is running.")])
    #expect(model.status(of: blocked) == .needsAttention)
}

@Test @MainActor func anUnpatchedWineWithCuveesComponentsIsConsistent() async {
    let model = await loaded(.empty)
    #expect(model.status(of: runner(gptk: .installed(version: "3.0"))) == .consistent)
    #expect(model.status(of: runner(dxmt: .installed(version: "v0.80"))) == .consistent)
    #expect(model.status(of: runner(gptk: .stock(version: "3.0"), dxmt: .stock(version: "v0.71"))) == .untouched)
}

// MARK: - Components and bottles on a page

@Test @MainActor func aPageHoldsTheComponentsItsRunnerHasAPlaceFor() async throws {
    let model = await loaded(.typical)
    let preview = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    let yaagl = try #require(model.runners.first { $0.path == Sample.yaagl })
    #expect(model.sections(of: preview) == [.wine, .gptk, .dxmt])
    #expect(model.sections(of: yaagl) == [.wine, .dxmt])
}

@Test @MainActor func aFamilysPageListsEachOfItsBottlesOnce() async {
    let model = await loaded(.allStates)
    // "Old Games" uses wined3d: no section has a row for it. "Broken" has
    // none either, but its page says why it cannot be read.
    #expect(model.pageBottles(of: .crossover).map(\.name) == ["D3DMetal", "Locked", "DXMT", "Broken"])
    #expect(model.pageBottles(of: .yaagl).isEmpty)
}

@Test @MainActor func aBottlePickedByHandIsOnItsFamilysPage() async {
    let model = await loaded(.empty)
    await model.addBottle(at: URL(filePath: "/tmp/Other", directoryHint: .isDirectory))
    #expect(model.pageBottles(of: .crossover).map(\.name) == ["Other"])
}

// MARK: - Picking a runner by kind

@Test @MainActor func aYaaglEditionsFolderPickedByHandIsAYaaglRunner() async throws {
    let model = await loaded(.empty)
    let folder = URL(filePath: "/Volumes/Games/Yaagl HSR OS", directoryHint: .isDirectory)
    await model.addRunner(at: folder)
    let edition = try #require(model.runners.first { $0.path == folder })
    #expect(edition.kind == .yaagl)
    #expect(edition.name == "Yaagl HSR OS")
    #expect(model.notice == nil)
}

@Test @MainActor func aYaaglEditionPickedByHandIsPatchedLikeAFoundOne() async throws {
    let model = await loaded(.empty)
    let folder = URL(filePath: "/Volumes/Games/Yaagl HSR OS", directoryHint: .isDirectory)
    await model.addRunner(at: folder)
    model.setSelected(true, folder, in: .wine)
    await model.apply()
    #expect(model.results[ResultKey(.wine, folder)] == .done)
    let edition = try #require(model.runners.first { $0.path == folder })
    #expect(edition.wine == .patched)
}

@Test @MainActor func aFolderThatIsNoYaaglEditionIsRefusedWithItsName() async {
    let model = await loaded(.empty)
    await model.addRunner(at: URL(filePath: "/Volumes/Games/Steam", directoryHint: .isDirectory))
    #expect(model.runners.isEmpty)
    #expect(model.notice?.contains("Steam is neither a Yaagl edition's folder nor a CrossOver app") == true)
}
