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

@Test(arguments: [RunnerKind.crossover, .yaagl], CuveeKit.Card.allCases)
func aPatchedRunnerReportsTheCardItsWineHolds(_ kind: RunnerKind, _ card: CuveeKit.Card) {
    var patched = runner(kind, wine: .patched)
    patched.card = card
    #expect(patched.reportedCard == card.title)
}

@Test func aPatchedRunnerWhoseCardWasNotReadNamesNone() {
    #expect(runner(.crossover, wine: .patched).reportedCard == "NVIDIA card")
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

@Test @MainActor func aRunnersQueuedCountIsItsOwnAndItsPagesBottlesTickedRows() async throws {
    let model = await loaded(.twoCrossOvers)
    let preview = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    let crossOver = try #require(model.runners.first { $0.path == Sample.crossOver })
    #expect(model.queuedCount(of: preview) == 0)
    model.setSelected(true, preview.path, in: .wine)
    model.setSelected(true, preview.path, in: .dxmt)
    // A ticked bottle shows on every CrossOver's page, so each counts it.
    model.setSelected(true, Sample.bottleRoot.appending(path: "DXMT"), in: .dxmt)
    #expect(model.queuedCount(of: preview) == 3)
    #expect(model.queuedCount(of: crossOver) == 1)
    #expect(model.status(of: crossOver) == .queued)
    #expect(model.subtitle(of: crossOver) == "Apple GPU · Cuvee's GPTK · 1 queued")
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

@Test(arguments: [
    (ComponentState.installed(version: "3.0"), ComponentState.notApplicable, "Cuvee's GPTK"),
    (.notApplicable, .installed(version: "v0.80"), "Cuvee's DXMT"),
    (.installed(version: "3.0"), .installed(version: "v0.80"), "Cuvee's GPTK and DXMT"),
])
@MainActor func anUnpatchedWineWithCuveesComponentsSaysWhatIsCuvees(
    _ gptk: ComponentState, _ dxmt: ComponentState, _ parts: String
) async {
    let model = await loaded(.empty)
    let made = runner(gptk: gptk, dxmt: dxmt)
    #expect(model.status(of: made) == .consistent)
    #expect(model.statusLabel(of: made) == "\(parts) installed, Wine not patched")
    #expect(model.subtitle(of: made) == "Apple GPU · \(parts)")
}

@Test @MainActor func onlyAPatchedWineReadsPatched() async {
    let model = await loaded(.empty)
    var patched = runner(wine: .patched, gptk: .installed(version: "3.0"))
    patched.card = .rtx4090
    #expect(model.statusLabel(of: patched) == "Patched")
    #expect(model.subtitle(of: patched) == "RTX 4090")
    #expect(model.statusLabel(of: runner()) == "Not changed by Cuvee")
    #expect(model.statusLabel(of: runner(wine: .partlyPatched)) == "Needs attention")
}

@Test @MainActor func anotherCardInABottleOnTheRunnersPageNeedsAttention() async throws {
    let engine = Forwarding(PreviewEngine(scenario: .twoCrossOvers, stepDelay: .zero))
    let wine = LayerReading(layer: .wine, card: "NVIDIA GeForce RTX 5090", verdict: .tells)
    engine.runnerReading = GamesSee(readings: [wine])
    engine.bottleReadings[Sample.crossOverPreview] = GamesSee(readings: [
        wine,
        LayerReading(layer: .nvapi, card: "RTX 4090", verdict: .other, shortOfCard: Sample.dxmtNVAPIShortOf5090),
    ])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    #expect(model.gamesSee[Sample.crossOverPreview]?.value?.tellsAnother == false)
    let preview = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    #expect(preview.wine == .patched)
    #expect(model.status(of: preview) == .needsAttention)
    #expect(model.statusLabel(of: preview) == "Needs attention: games are told another card")
    // The same bottle under the unpatched CrossOver is read as that one
    // runs it, so Preview's sentence does not show there.
    let crossOver = try #require(model.runners.first { $0.path == Sample.crossOver })
    let bottle = try #require(model.bottles.first { $0.backend == .dxmt })
    let under = try #require(model.gamesSee(of: bottle, on: crossOver)?.value)
    #expect(!under.leftToDo.map(\.sentence).contains(Sample.dxmtNVAPIShortOf5090))
}

@Test @MainActor func anotherCardInTheRunnersOwnReadingNeedsAttention() async throws {
    let engine = Forwarding(PreviewEngine(scenario: .noBottles, stepDelay: .zero))
    engine.runnerReading = GamesSee(readings: [
        LayerReading(layer: .wine, card: "NVIDIA GeForce RTX 5090", verdict: .tells),
        LayerReading(layer: .nvapi, card: "RTX 4090", verdict: .other, shortOfCard: Sample.dxmtNVAPIShortOf5090),
    ])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    let yaagl = try #require(model.runners.first { $0.path == Sample.yaagl })
    #expect(yaagl.wine == .patched)
    #expect(model.status(of: yaagl) == .needsAttention)
}

@Test @MainActor func aRunnerCuveeNeverChangedStaysGreyThoughItsGamesAreToldAnotherCard() async throws {
    let engine = Forwarding(PreviewEngine(scenario: .typical, stepDelay: .zero))
    engine.runnerReading = GamesSee(readings: [
        LayerReading(layer: .wine, card: "NVIDIA GeForce RTX 5090", verdict: .tells),
        LayerReading(layer: .nvapi, card: "RTX 4090", verdict: .other, shortOfCard: Sample.dxmtNVAPIShortOf5090),
    ])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    // Yaagl ZZZ OS: Wine and DXMT as shipped.
    let untouched = try #require(model.runners.first { $0.path == Sample.yaaglZZZ })
    #expect(model.gamesAreToldAnotherCard(on: untouched))
    #expect(model.status(of: untouched) == .untouched)
    #expect(model.statusLabel(of: untouched) == "Not changed by Cuvee")
    // Yaagl OS: Wine patched by Cuvee, so the same reading needs attention.
    let changed = try #require(model.runners.first { $0.path == Sample.yaagl })
    #expect(model.status(of: changed) == .needsAttention)
    #expect(model.statusLabel(of: changed) == "Needs attention: games are told another card")
}

@Test(arguments: [
    (PatchState.patched, ComponentState.notApplicable, ComponentState.notApplicable, true),
    (.partlyPatched, .notApplicable, .notApplicable, true),
    (.patchedUnsigned, .notApplicable, .notApplicable, true),
    (.original, .installed(version: "3.0"), .notApplicable, true),
    (.original, .notApplicable, .installed(version: "v0.80"), true),
    (.patchedEarlierIdentity, .notApplicable, .installed(version: "v0.80"), true),
    (.original, .stock(version: "3.0"), .stock(version: "v0.71"), false),
    (.patchedEarlierIdentity, .notApplicable, .notApplicable, false),
    (.unsupported(reason: "unknown build"), .notApplicable, .notApplicable, false),
    (.missing, .notApplicable, .notApplicable, false),
])
func cuveeHasChangedARunnerWhenItsIdentityOrAnInstallOfItsIsThere(
    _ wine: PatchState, _ gptk: ComponentState, _ dxmt: ComponentState, _ changed: Bool
) {
    #expect(AppModel.isChangedByCuvee(runner(wine: wine, gptk: gptk, dxmt: dxmt)) == changed)
}

@Test @MainActor func anUnpatchedWineWithCuveesComponentsIsConsistent() async {
    let model = await loaded(.empty)
    #expect(model.status(of: runner(gptk: .installed(version: "3.0"))) == .consistent)
    #expect(model.status(of: runner(dxmt: .installed(version: "v0.80"))) == .consistent)
    #expect(model.status(of: runner(gptk: .stock(version: "3.0"), dxmt: .stock(version: "v0.71"))) == .untouched)
}

// MARK: - The GPU identity row's bottles

@Test @MainActor func theIdentityRowTellsOfEveryBottleItsOwnRunLeftAndNoOthers() async throws {
    let engine = Forwarding(PreviewEngine(scenario: .twoCrossOvers, stepDelay: .zero))
    // CrossOver picks the RTX 5090 CrossOver Preview is patched as, so the
    // identity job takes every bottle.
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(),
        cardStore: MemoryCardStore([Sample.crossOver: .rtx5090]), isSampleData: true)
    await model.refresh()
    let crossOver = try #require(model.runners.first { $0.path == Sample.crossOver })
    let preview = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    let bottles = model.bottles.filter { $0.runner == .crossover }
    #expect(bottles.count >= 2)
    engine.identityOutcomes = [.refused("Another install still reports it."), .failed("Made up.")]
    model.setSelected(true, crossOver.path, in: .wine)
    await model.apply()
    #expect(
        model.identityBottleProblems(of: crossOver) == [
            "\(bottles[0].name): left alone: Another install still reports it.",
            "\(bottles[1].name): failed: Made up.",
        ])
    #expect(model.identityBottleProblems(of: preview).isEmpty)
}

/// The sample engine, with a reading of every runner and the outcomes of
/// an identity job's bottles set by the test.
final class Forwarding: PatchEngine, @unchecked Sendable {
    let inner: PreviewEngine
    /// What games see on every runner, when set.
    var runnerReading: GamesSee?
    /// What games see in every bottle under the runner at each key, when
    /// set.
    var bottleReadings: [URL: GamesSee] = [:]
    /// The outcome of each bottle of a GPU identity job, in order; the
    /// runner is done.
    var identityOutcomes: [Outcome] = []

    init(_ inner: PreviewEngine) { self.inner = inner }

    func listRunners() async throws -> [Runner] { try await inner.listRunners() }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func gamesSee(runner: URL, card: Card) async throws -> GamesSee {
        if let runnerReading { return runnerReading }
        return try await inner.gamesSee(runner: runner, card: card)
    }
    func gamesSee(bottle: URL, runner: URL, card: Card) async throws -> GamesSee {
        if let reading = bottleReadings[runner] { return reading }
        return try await inner.gamesSee(bottle: bottle, runner: runner, card: card)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { run(job, cancellation: Cancellation()) }
    func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        guard case .applyWineIdentity(let runner, let bottles, _) = job, !identityOutcomes.isEmpty else {
            return inner.run(job, cancellation: cancellation)
        }
        let events =
            [JobEvent.finished(target: runner, .done)]
            + zip(bottles, identityOutcomes).map { JobEvent.finished(target: $0, $1) }
            + bottles.dropFirst(identityOutcomes.count).map { JobEvent.finished(target: $0, .unchanged) }
        return AsyncThrowingStream { continuation in
            for event in events { continuation.yield(event) }
            continuation.finish()
        }
    }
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
