import Foundation
import Testing

@testable import CuveeKit

// What a page says in each situation the owner clicks through in sample
// mode: Direct3D 12 as the disk has it, no bottle using a component, no
// bottles at all, Yaagl editions without DXMT or on another backend, and
// DXMT's builds failing to list.

@MainActor private func loaded(_ scenario: PreviewEngine.Scenario) async -> AppModel {
    let model = AppModel(
        engine: PreviewEngine(scenario: scenario, stepDelay: .zero), sessionStore: MemorySessionStore(),
        termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor private func runner(_ model: AppModel, _ path: URL) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

/// Serves a fixed set of runners and bottles; nothing runs.
private struct FixedEngine: PatchEngine {
    let runners: [Runner]
    let bottles: [Bottle]

    func listRunners() async throws -> [Runner] { runners }
    func inspectRunner(at url: URL) async throws -> Runner { throw EngineError.notImplemented("") }
    func listBottles() async throws -> [Bottle] { bottles }
    func inspectBottle(at url: URL) async throws -> Bottle { throw EngineError.notImplemented("") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { AsyncThrowingStream { $0.finish() } }
}

private let crossOver = Runner(
    kind: .crossover, name: "CrossOver",
    path: URL(filePath: "/Applications/CrossOver.app", directoryHint: .isDirectory),
    version: nil, wine: .original, gptk: .stock(version: "3.0"), dxmt: .stock(version: "v0.71"))

private func bottle(_ name: String, _ backend: GraphicsBackend) -> Bottle {
    Bottle(
        name: name, path: URL(filePath: "/Bottles/\(name)", directoryHint: .isDirectory), runner: .crossover,
        backend: backend, identity: .notSet)
}

// MARK: - Direct3D 12 as the disk has it

@Test @MainActor func theSwitchIsOffWhenOnlySomeCrossOversHaveDirect3D12AndSaysWhich() async {
    let model = await loaded(.dxmtD3D12)
    // CrossOver Preview holds the newest build of main with Direct3D 12.
    #expect(model.runners.first { $0.path == Sample.crossOverPreview }?.dxmt == .installed(version: "f0f9000"))
    #expect(!model.wantsDXMTD3D12)
    #expect(model.dxmtD3D12Split == "Only CrossOver Preview has Direct3D 12 in place.")
}

@Test @MainActor func theSwitchFollowsTheDiskOnceEveryCrossOverHasDirect3D12() async {
    let model = await loaded(.typical)
    #expect(!model.wantsDXMTD3D12)
    model.chooseDXMTD3D12Build()
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    await model.apply()
    #expect(model.wantsDXMTD3D12)
    #expect(model.dxmtD3D12Split == nil)
}

@Test @MainActor func theUsersChoiceHoldsUntilTheNextCheck() async {
    let model = await loaded(.typical)
    model.chooseDXMTD3D12Build()
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    await model.apply()
    model.wantsDXMTD3D12 = false
    #expect(!model.wantsDXMTD3D12)
    await model.refresh()
    #expect(model.wantsDXMTD3D12)
}

@Test @MainActor func aCrossOverWithoutDXMTHasNoSayInTheSwitch() async {
    var withoutDXMT = crossOver
    withoutDXMT.dxmt = .absent
    var withD3D12 = crossOver
    withD3D12.path = URL(filePath: "/Applications/CrossOver Preview.app", directoryHint: .isDirectory)
    withD3D12.dxmt = .installed(version: "f0f9000")
    withD3D12.dxmtHasD3D12 = true
    let model = AppModel(
        engine: FixedEngine(runners: [withoutDXMT, withD3D12], bottles: []), sessionStore: MemorySessionStore(),
        isSampleData: true)
    await model.refresh()
    #expect(model.wantsDXMTD3D12)
    #expect(model.dxmtD3D12Split == nil)
}

@Test @MainActor func withNoCrossOverDXMTTheSwitchIsOff() async {
    let model = await loaded(.empty)
    #expect(!model.wantsDXMTD3D12)
    #expect(model.dxmtD3D12Split == nil)
}

// MARK: - No bottle uses a component

@Test @MainActor func withNoDXMTBottleTheDXMTRowSaysHowToGetOne() async throws {
    let model = await loaded(.noDXMTBottle)
    let preview = try runner(model, Sample.crossOverPreview)
    #expect(
        model.usageNote(of: preview, in: .dxmt)
            == "No bottle uses DXMT yet. In CrossOver, set a bottle's graphics backend to DXMT.")
    #expect(model.usageNote(of: preview, in: .gptk) == nil)
    // It is still worth installing ahead of time.
    #expect(model.eligibility(of: preview, in: .dxmt).canTick)
}

@Test @MainActor func withNoBottlesAtAllBothComponentsSayHowAndTheSectionInvites() async throws {
    let model = await loaded(.noBottles)
    let preview = try runner(model, Sample.crossOverPreview)
    #expect(
        model.usageNote(of: preview, in: .gptk)
            == "No bottle uses D3DMetal yet. In CrossOver, set a bottle's graphics backend to D3DMetal.")
    #expect(model.usageNote(of: preview, in: .dxmt) != nil)
    #expect(
        model.bottlesEmptyNote(of: .crossover) == "No CrossOver bottles yet. Create one in CrossOver, then come back.")
}

@Test @MainActor func bottlesOnOtherBackendsAreToldHowToUseOneOfCuvees() async {
    let model = AppModel(
        engine: FixedEngine(runners: [crossOver], bottles: [bottle("Old Games", .other("WineD3D"))]),
        sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    #expect(
        model.bottlesEmptyNote(of: .crossover)
            == "None of your CrossOver bottles uses D3DMetal or DXMT. In CrossOver, set a bottle's graphics backend "
            + "to one of them.")
}

@Test @MainActor func onlyTheFamilysOwnBottlesCount() async throws {
    var yaaglBottle = bottle("Prefix", .dxmt)
    yaaglBottle.runner = .yaagl
    let model = AppModel(
        engine: FixedEngine(runners: [crossOver], bottles: [yaaglBottle, bottle("Games", .d3dmetal)]),
        sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    #expect(model.usageNote(of: crossOver, in: .dxmt) != nil)
    #expect(model.usageNote(of: crossOver, in: .gptk) == nil)
}

@Test @MainActor func aPageWithBottlesSaysNothingOfThem() async throws {
    let model = await loaded(.typical)
    let preview = try runner(model, Sample.crossOverPreview)
    #expect(model.usageNote(of: preview, in: .gptk) == nil)
    #expect(model.usageNote(of: preview, in: .dxmt) == nil)
    #expect(model.bottlesEmptyNote(of: .crossover) == nil)
}

// MARK: - Yaagl editions

@Test @MainActor func anEditionWithoutDXMTCanTakeItAndSaysSo() async throws {
    let model = await loaded(.yaaglOnly)
    let hsr = try runner(model, Sample.yaaglHSR)
    #expect(model.usageNote(of: hsr, in: .dxmt) == "This edition has no DXMT yet; installing adds it.")
    #expect(model.eligibility(of: hsr, in: .dxmt).canTick)
}

@Test @MainActor func anEditionOnAnotherBackendSaysItWillNotUseDXMTYet() async throws {
    let model = await loaded(.yaaglOnly)
    let zzz = try runner(model, Sample.yaaglZZZ)
    #expect(
        model.usageNote(of: zzz, in: .dxmt)
            == "Yaagl runs this edition with D3DMetal, so it won't use DXMT until you pick a DXMT Wine build in Yaagl.")
    #expect(model.eligibility(of: zzz, in: .dxmt).canTick)
}

@Test @MainActor func anEditionOnDXMTSaysNothingMore() async throws {
    let model = await loaded(.yaaglOnly)
    #expect(model.usageNote(of: try runner(model, Sample.yaagl), in: .dxmt) == nil)
    #expect(model.runners.allSatisfy { $0.kind == .yaagl })
}

@Test @MainActor func aYaaglEditionsGPTKAndWineRowsHaveNoUsageNote() async throws {
    let model = await loaded(.yaaglOnly)
    let zzz = try runner(model, Sample.yaaglZZZ)
    #expect(model.usageNote(of: zzz, in: .gptk) == nil)
    #expect(model.usageNote(of: zzz, in: .wine) == nil)
}

// MARK: - DXMT's builds failing to list

@Test @MainActor func withDXMTUnlistedADXMTOnlyPlanIsBlocked() async {
    let model = await loaded(.offline)
    #expect(model.dxmtBuilds.failure == Sample.offlineListing)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    #expect(model.applyBlockedReason == "DXMT's builds could not be listed.")
    #expect(model.dxmtLeftOutReason == nil)
}

@Test @MainActor func withDXMTUnlistedTheRestOfThePlanGoesAheadAndDXMTStaysTicked() async {
    let model = await loaded(.offline)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    #expect(model.applyBlockedReason == nil)
    #expect(model.dxmtLeftOutReason == "DXMT is left out: DXMT's builds could not be listed.")
    #expect(model.plannedJobs().allSatisfy { if case .installDXMT = $0 { false } else { true } })
    await model.apply()
    #expect(model.results[ResultKey(.wine, Sample.crossOverPreview)] == .done)
    #expect(model.isSelected(Sample.crossOverPreview, in: .dxmt))
    #expect(!model.isSelected(Sample.crossOverPreview, in: .wine))
}

@Test @MainActor func withDXMTListedNothingIsLeftOut() async {
    let model = await loaded(.typical)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    #expect(model.dxmtLeftOutReason == nil)
    await model.apply()
    #expect(!model.isSelected(Sample.crossOverPreview, in: .dxmt))
}

// MARK: - A bottle's components

@Test @MainActor func aBottlesGPTKNeedsACrossOverWithCuveesGPTKFirst() async {
    let games = bottle("Games", .d3dmetal)
    let model = AppModel(
        engine: FixedEngine(runners: [crossOver], bottles: [games]), sessionStore: MemorySessionStore(),
        isSampleData: true)
    await model.refresh()
    #expect(model.eligibility(of: games, in: .gptk) == .unavailable(AppModel.gptkOnACrossOverFirst))
    model.setSelected(true, crossOver.path, in: .gptk)
    #expect(model.eligibility(of: games, in: .gptk).canTick)
}

@Test @MainActor func aBottlesGPTKTickGoesWithTheCrossOversThatItNeeded() async {
    let games = bottle("Games", .d3dmetal)
    let model = AppModel(
        engine: FixedEngine(runners: [crossOver], bottles: [games]), sessionStore: MemorySessionStore(),
        isSampleData: true)
    await model.refresh()
    model.setSelected(true, crossOver.path, in: .gptk)
    model.setSelected(true, games.path, in: .gptk)
    model.setSelected(false, crossOver.path, in: .gptk)
    #expect(!model.isSelected(games.path, in: .gptk))
}

@Test @MainActor func aCrossOverWithCuveesGPTKLetsABottleTakeItAlone() async {
    var withGPTK = crossOver
    withGPTK.gptk = .installed(version: "4.0 beta 3")
    let games = bottle("Games", .d3dmetal)
    let model = AppModel(
        engine: FixedEngine(runners: [withGPTK], bottles: [games]), sessionStore: MemorySessionStore(),
        isSampleData: true)
    await model.refresh()
    #expect(model.eligibility(of: games, in: .gptk) == .available)
}

@Test @MainActor func aYaaglWithAnythingDoesNotCountAsACrossOversGPTK() async {
    var yaagl = crossOver
    yaagl.kind = .yaagl
    yaagl.gptk = .installed(version: "4.0 beta 3")
    let games = bottle("Games", .d3dmetal)
    let model = AppModel(
        engine: FixedEngine(runners: [yaagl], bottles: [games]), sessionStore: MemorySessionStore(),
        isSampleData: true)
    await model.refresh()
    #expect(model.eligibility(of: games, in: .gptk) == .unavailable(AppModel.gptkOnACrossOverFirst))
}

@Test @MainActor func aDXMTBottleCanBeTickedWhileACrossOverHasCuveesDXMT() async {
    let model = await loaded(.typical)
    let dxmtBottle = model.bottles.first { $0.backend == .dxmt }
    #expect(dxmtBottle.map { model.eligibility(of: $0, in: .dxmt) } == .available)
}
