import CuveeBackend
import Foundation
import Testing

@testable import CuveeKit

// What fixes a reading that tells another card than the pick: the engine's
// remedies reaching the model, the row each ticks on the runner's page, and
// a queued fix leaving nothing to do after Apply, in the sample.

/// CrossOver Preview on the RTX 5090, the card every CrossOver reported
/// before cards could be picked.
private let previewOn5090: [URL: CuveeKit.Card] = [Sample.crossOverPreview: .rtx5090]

@MainActor private func loaded(
    _ scenario: PreviewEngine.Scenario, picks: [URL: CuveeKit.Card] = [:]
) async -> AppModel {
    let model = AppModel(
        engine: PreviewEngine(scenario: scenario, stepDelay: .zero), sessionStore: MemorySessionStore(),
        termsStore: MemoryTermsStore(accepted: true), cardStore: MemoryCardStore(picks), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor private func preview(_ model: AppModel) throws -> CuveeKit.Runner {
    try #require(model.runners.first { $0.path == Sample.crossOverPreview })
}

@MainActor private func dxmtBottle(_ model: AppModel) throws -> CuveeKit.Bottle {
    try #require(model.bottles.first { $0.backend == .dxmt })
}

@MainActor private func d3dmetalBottle(_ model: AppModel) throws -> CuveeKit.Bottle {
    try #require(model.bottles.first { $0.backend == .d3dmetal })
}

/// The section and target a remedy ticks, comparable.
@MainActor private func ticks(_ model: AppModel, _ remedy: CuveeKit.Remedy, on runner: CuveeKit.Runner) -> [String] {
    model.row(of: remedy, on: runner).map { ["\($0.section)", $0.target.path] } ?? []
}

// MARK: - From the bridge

@Test func everyRemedyComesAcrossFromTheBridge() {
    let seen = CuveeBackend.GamesSee(layers: [
        LayerReport(
            layer: .nvapi, backend: .dxmt, source: nil, card: "RTX 4090", vendorId: nil, deviceId: nil,
            driver: nil, whyUnknown: nil, verdict: .other, shortOfCard: "differs", runnerWide: false, oldDriver: false,
            folders: [],
            remedies: [
                .gpuIdentity, .bottleIdentity(bottle: "/Bottles/Games"), .dxmt,
                .bottleDxmt(bottle: "/Bottles/Games"),
                .setting(setting: "D3DM_DEVICE_ID", file: "/Bottles/Games/cxbottle.conf"),
                .bottleGptk(bottle: "/Bottles/Games"),
            ], leftAsIs: nil, tells: nil, unsupported: nil, namedGames: nil, arch: nil)
    ])
    let games = URL(filePath: "/Bottles/Games", directoryHint: .isDirectory)
    #expect(
        BackendEngine.gamesSee(seen).readings.first?.remedies == [
            .gpuIdentity, .bottleIdentity(games), .dxmt, .bottleDXMT(games),
            .setting("D3DM_DEVICE_ID", file: URL(filePath: "/Bottles/Games/cxbottle.conf")), .bottleGPTK(games),
        ])
}

@Test func eachSentenceKeepsItsOwnRemedies() {
    let games = CuveeKit.GamesSee(readings: [
        LayerReading(layer: .wine, card: "NVIDIA GeForce RTX 5090", verdict: .tells),
        LayerReading(layer: .dxgi, verdict: .other, shortOfCard: "first", remedies: [.gpuIdentity]),
        LayerReading(layer: .nvapi, card: "RTX 5090", verdict: .tells),
        LayerReading(layer: .nvapi, verdict: .other, shortOfCard: "second", remedies: [.gpuIdentity, .dxmt]),
    ])
    #expect(
        games.leftToDo == [
            LeftToDo(sentence: "first", remedies: [.gpuIdentity]),
            LeftToDo(sentence: "second", remedies: [.gpuIdentity, .dxmt]),
        ])
}

// MARK: - The row each ticks

@Test @MainActor func eachRemedyTicksTheRowWhoseApplyMakesIt() async throws {
    let model = await loaded(.typical)
    let runner = try preview(model)
    let bottle = try dxmtBottle(model).path
    #expect(ticks(model, .gpuIdentity, on: runner) == ["wine", runner.path.path])
    // A bottle's identity follows its runner's GPU identity.
    #expect(ticks(model, .bottleIdentity(bottle), on: runner) == ["wine", runner.path.path])
    #expect(ticks(model, .dxmt, on: runner) == ["dxmt", runner.path.path])
    #expect(ticks(model, .bottleDXMT(bottle), on: runner) == ["dxmt", bottle.path])
    let d3dmetal = try d3dmetalBottle(model).path
    #expect(ticks(model, .bottleGPTK(d3dmetal), on: runner) == ["gptk", d3dmetal.path])
    #expect(ticks(model, .setting("D3DM_DEVICE_ID", file: bottle), on: runner) == [])
}

@Test @MainActor func queueingARemedyTicksItsRow() async throws {
    let model = await loaded(.typical)
    let runner = try preview(model)
    let bottle = try dxmtBottle(model).path
    #expect(!model.isQueued(.bottleDXMT(bottle), on: runner))
    await model.queue(.bottleDXMT(bottle), on: runner)
    #expect(model.isSelected(bottle, in: .dxmt))
    #expect(model.isQueued(.bottleDXMT(bottle), on: runner))
    await model.queue(.gpuIdentity, on: runner)
    #expect(model.isSelected(runner.path, in: .wine))
}

@Test @MainActor func aRemedyWhoseRowCannotBeTickedSaysWhyAndStaysUnqueued() async throws {
    let model = await loaded(.typical)
    var blocked = try preview(model)
    blocked.blockers = [Blocker(.running, "CrossOver is running.")]
    #expect(model.eligibility(of: .gpuIdentity, on: blocked) == .unavailable("CrossOver is running."))
    await model.queue(.gpuIdentity, on: blocked)
    #expect(!model.isSelected(blocked.path, in: .wine))
    let gone = URL(filePath: "/Bottles/Gone", directoryHint: .isDirectory)
    #expect(model.eligibility(of: .bottleDXMT(gone), on: blocked) == .unavailable(AppModel.remedyBottleGone))
}

@Test @MainActor func aSettingCuveeLeavesIsNamedWithItsFileAndQueuesNothing() async throws {
    let model = await loaded(.typical)
    let runner = try preview(model)
    let file = URL(filePath: "/Bottles/Games/cxbottle.conf")
    let setting = CuveeKit.Remedy.setting("D3DM_DEVICE_ID", file: file)
    #expect(model.eligibility(of: setting, on: runner) == nil)
    await model.queue(setting, on: runner)
    #expect(PatchSection.allCases.allSatisfy { model.selection[$0, default: []].isEmpty })
    #expect(model.title(of: setting, on: runner).hasPrefix("D3DM_DEVICE_ID in cxbottle.conf sets this."))
    // The DLSS switch says what turning it off does.
    #expect(
        model.title(of: .setting("D3DM_ENABLE_METALFX", file: file), on: runner)
            == "This bottle turns DLSS off itself in cxbottle.conf, so D3DMetal reports AMD. "
            + "Cuvee leaves it as it is, so change it there.")
}

@Test @MainActor func aBottleRemedyNamesTheBottle() async throws {
    let model = await loaded(.typical, picks: [Sample.crossOverPreview: .rtx4090])
    let runner = try preview(model)
    let bottle = try dxmtBottle(model)
    #expect(model.title(of: .bottleDXMT(bottle.path), on: runner).hasPrefix("Add DXMT to the bottle “\(bottle.name)”,"))
    let d3dmetal = try d3dmetalBottle(model)
    #expect(
        model.title(of: .bottleGPTK(d3dmetal.path), on: runner)
            == "Add GPTK to the bottle “\(d3dmetal.name)”, which turns on its DLSS switch and copies nvngx.dll.")
    // Each backend reads the card from a setting of its own.
    for bottle in [bottle, d3dmetal] {
        #expect(
            model.title(of: .bottleIdentity(bottle.path), on: runner)
                == "Apply the GPU identity, which sets the RTX 4090 in the bottle “\(bottle.name)”.")
    }
}

@Test @MainActor func aBottlesCardWaitsWhileCrossOversPickDifferentCards() async throws {
    let model = await loaded(.twoCrossOvers, picks: [Sample.crossOverPreview: .rtx5090])
    let runner = try #require(model.runners.first { $0.path == Sample.crossOver })
    let bottle = try d3dmetalBottle(model).path
    let waits = "Needs the same card picked for every CrossOver first."
    #expect(model.eligibility(of: .bottleIdentity(bottle), on: runner) == .unavailable(waits))
    #expect(model.hold(of: .bottleIdentity(bottle), on: runner) == waits)
    await model.queue(.bottleIdentity(bottle), on: runner)
    #expect(!model.isSelected(runner.path, in: .wine))
    // The runner's own files take their card, and the bottles keep theirs.
    await model.queue(.gpuIdentity, on: runner)
    #expect(model.isQueued(.gpuIdentity, on: runner))
    #expect(!model.isQueued(.bottleIdentity(bottle), on: runner))
}

@Test @MainActor func aBottlesCardStandsForTheGPUIdentityItComesWith() async throws {
    let bottle = URL(filePath: "/Bottles/Games", directoryHint: .isDirectory)
    let games = CuveeKit.GamesSee(readings: [
        LayerReading(layer: .dxgi, verdict: .other, shortOfCard: "first", remedies: [.bottleIdentity(bottle)]),
        LayerReading(layer: .nvapi, verdict: .other, shortOfCard: "second", remedies: [.gpuIdentity, .dxmt]),
    ])
    let runner = CuveeKit.GamesSee(readings: [
        LayerReading(layer: .nvapi, verdict: .other, shortOfCard: "only", remedies: [.gpuIdentity])
    ])
    let one = await loaded(.typical)
    #expect(one.remedies(of: games, on: try preview(one)) == [.bottleIdentity(bottle), .dxmt])
    #expect(one.remedies(of: runner, on: try preview(one)) == [.gpuIdentity])
    // Then only the runner's own files can take the card.
    let two = await loaded(.twoCrossOvers, picks: previewOn5090)
    #expect(two.remedies(of: games, on: try preview(two)) == [.bottleIdentity(bottle), .gpuIdentity, .dxmt])
}

// MARK: - In the sample, end to end

@Test @MainActor func aWineBehindTheIdentityIsFixedByTheGPUIdentity() async throws {
    let model = await loaded(.typical, picks: previewOn5090)
    let runner = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(!runner.leftToDo.isEmpty)
    #expect(runner.leftToDo.allSatisfy { $0.remedies == [.gpuIdentity] })
}

@Test @MainActor func queueingTheRunnersDXMTFromTheBottleLeavesItTellingThePick() async throws {
    let model = await loaded(.typical, picks: previewOn5090)
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    await model.apply()
    await model.restore(Sample.crossOverPreview, in: .dxmt)
    let runner = try preview(model)
    let bottle = try dxmtBottle(model)
    let before = try #require(model.gamesSee(of: bottle, on: runner)?.value)
    #expect(before.leftToDo == [LeftToDo(sentence: Sample.dxmtNVAPIShortOf5090, remedies: [.dxmt])])
    await model.queue(.dxmt, on: runner)
    await model.apply()
    let after = try #require(model.gamesSee(of: bottle, on: try preview(model))?.value)
    #expect(after.leftToDo.isEmpty)
    #expect(after.tellsThePick)
}

// MARK: - An NVAPI Cuvee leaves as it is

@Test func theWaysPastAnNVAPICuveeLeavesComeAcrossWithItsReason() {
    let why = "Cuvee leaves this nvapi64.dll as it is, because its card name is found 2 times."
    let seen = CuveeBackend.GamesSee(layers: [
        LayerReport(
            layer: .nvapi, backend: .dxmt, source: nil, card: "RTX 4090", vendorId: nil, deviceId: nil,
            driver: nil, whyUnknown: nil, verdict: .other, shortOfCard: "differs", runnerWide: false, oldDriver: false,
            folders: [],
            remedies: [.card(card: .rtx4090), .otherDxmtBuild], leftAsIs: why, tells: "RTX 4090", unsupported: nil,
            namedGames: nil, arch: nil)
    ])
    let games = BackendEngine.gamesSee(seen)
    #expect(games.readings.first?.leftAsIs == why)
    #expect(
        games.leftToDo == [
            LeftToDo(
                sentence: "differs", remedies: [.card(.rtx4090), .otherDXMTBuild],
                leftAsIs: LeftAsIs(layer: .nvapi, card: "RTX 4090", reason: why))
        ])
}

@Test @MainActor func pickingTheCardAnNVAPITellsPicksItAndTicksTheGPUIdentity() async throws {
    let model = await loaded(.nvapiLeftAsIs, picks: previewOn5090)
    let runner = try preview(model)
    #expect(ticks(model, .card(.rtx4090), on: runner) == ["wine", runner.path.path])
    #expect(!model.isQueued(.card(.rtx4090), on: runner))
    await model.queue(.card(.rtx4090), on: runner)
    #expect(model.card(for: runner) == .rtx4090)
    #expect(model.isSelected(runner.path, in: .wine))
    #expect(model.isQueued(.card(.rtx4090), on: runner))
    // The row ticked with another card picked is not this remedy queued.
    await model.pick(.rtx5090, for: runner)
    #expect(!model.isQueued(.card(.rtx4090), on: runner))
}

@Test @MainActor func anotherDXMTBuildIsTheUsersToChooseWhileTheRowWouldInstallTheBuildHeld() async throws {
    let model = await loaded(.nvapiLeftAsIs, picks: previewOn5090)
    let held = try #require(model.dxmtBuilds.value?.first { $0.shortName == "f0f9000" })
    model.pickDXMTBuild(held.id, for: try preview(model))
    model.selection = [:]
    let runner = try preview(model)
    #expect(model.otherDXMTBuild(for: runner) == nil)
    #expect(model.row(of: .otherDXMTBuild, on: runner) == nil)
    #expect(model.eligibility(of: .otherDXMTBuild, on: runner) == nil)
    await model.queue(.otherDXMTBuild, on: runner)
    #expect(PatchSection.allCases.allSatisfy { model.selection[$0, default: []].isEmpty })
    #expect(model.title(of: .otherDXMTBuild, on: runner).contains("DXMT row's Build menu"))
    #expect(model.title(of: .card(.rtx4090), on: runner).hasPrefix("Pick the RTX 4090"))
}

@Test @MainActor func anotherDXMTBuildTheRowWouldInstallIsQueuedFromTheCard() async throws {
    // The runner holds f0f9000, whose NVAPI Cuvee leaves; the DXMT row
    // starts on the latest release, another build.
    let model = await loaded(.nvapiLeftAsIs, picks: previewOn5090)
    let runner = try preview(model)
    let other = try #require(model.otherDXMTBuild(for: runner))
    #expect(other.shortName == "v0.80")
    #expect(ticks(model, .otherDXMTBuild, on: runner) == ["dxmt", runner.path.path])
    #expect(model.title(of: .otherDXMTBuild, on: runner).hasPrefix("Install DXMT v0.80, the build the DXMT row picks."))
    #expect(!model.isQueued(.otherDXMTBuild, on: runner))
    await model.queue(.otherDXMTBuild, on: runner)
    #expect(model.isSelected(runner.path, in: .dxmt))
    #expect(model.isQueued(.otherDXMTBuild, on: runner))
}

@Test @MainActor func anNVAPICuveeLeftIsLeftToDoUntilItsCardIsPickedAndApplied() async throws {
    let model = await loaded(.nvapiLeftAsIs, picks: previewOn5090)
    let runner = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(
        runner.leftToDo.filter { $0.leftAsIs != nil } == [
            LeftToDo(
                sentence: Sample.dxmtNVAPIShortOf5090, remedies: [.card(.rtx4090), .otherDXMTBuild],
                leftAsIs: LeftAsIs(layer: .nvapi, card: "RTX 4090", reason: Sample.nvapiLeftAsIs))
        ])
    // Its sentence says what it tells, so the plain line does not again.
    #expect(
        model.unsupportedParts(of: try preview(model)).map(\.line)
            == ["DXMT's NVAPI: not supported yet, installed as DXMT ships it."])
    await model.queue(.card(.rtx4090), on: try preview(model))
    await model.apply()
    let after = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(after.leftToDo.isEmpty)
    // Telling the pick now, the file is still said in its plain line.
    #expect(after.leftAsIs.isEmpty)
    #expect(
        model.unsupportedParts(of: try preview(model)).map(\.line)
            == ["DXMT's NVAPI: not supported yet, installed as DXMT ships it. It tells games RTX 4090."])
    #expect(after.notes.isEmpty)
}

@Test @MainActor func aRunnersBlockerIsNamedBrieflyUnderEachFixNotInFull() async throws {
    let model = await loaded(.typical)
    var blocked = try preview(model)
    let sentence = "CrossOver Preview is running. Quit it, including any running bottles, and try again."
    blocked.blockers = [Blocker(.running, sentence)]
    let bottle = try dxmtBottle(model).path
    // The page says the sentence once; each fix on the runner's rows says
    // what it waits for.
    for remedy: CuveeKit.Remedy in [.gpuIdentity, .bottleIdentity(bottle), .dxmt, .card(.rtx5090)] {
        #expect(model.eligibility(of: remedy, on: blocked) == .unavailable(sentence))
        #expect(model.hold(of: remedy, on: blocked) == CuveeKit.Blocker.Kind.running.need)
    }
    // A bottle's own row is not held by the runner's blocker, and any other
    // reason is said in full.
    #expect(model.hold(of: .bottleDXMT(bottle), on: blocked) == nil)
    let gone = URL(filePath: "/Bottles/Gone", directoryHint: .isDirectory)
    #expect(model.hold(of: .bottleDXMT(gone), on: blocked) == AppModel.remedyBottleGone)
    #expect(model.hold(of: .gpuIdentity, on: try preview(model)) == nil)
    #expect(model.hold(of: .otherDXMTBuild, on: blocked) == nil)
}

@Test @MainActor func aRunnerHeldByAppManagementSaysSoBrieflyUnderEachFix() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero, deniesAppManagement: true)
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    await model.apply()
    let held = try preview(model)
    #expect(held.blockers.map(\.kind) == [.needsAppManagement])
    for remedy: CuveeKit.Remedy in [.gpuIdentity, .dxmt, .card(.rtx5090)] {
        #expect(model.hold(of: remedy, on: held) == "Needs App Management first.")
    }
}

@Test func eachBlockerNamesWhatItWaitsForInItsOwnWords() {
    let kinds: [CuveeKit.Blocker.Kind] = [
        .running, .cannotCheckRunning, .awaitingFirstLaunch, .notWritable, .needsAppManagement, .notEnoughSpace,
    ]
    let needs = kinds.map(\.need)
    #expect(Set(needs).count == kinds.count)
    #expect(needs.allSatisfy { $0.hasPrefix("Needs ") && $0.hasSuffix(".") })
}

// MARK: - While a run goes

@Test(waitLimit) @MainActor func aFixWaitsWhileARunGoesAndThePageSaysWhyOnce() async throws {
    let model = AppModel(
        engine: PreviewEngine(scenario: .nvapiLeftAsIs, stepDelay: .milliseconds(60)),
        sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        cardStore: MemoryCardStore(previewOn5090), isSampleData: true)
    await model.refresh()
    let runner = try preview(model)
    let card = model.card(for: runner)
    model.setSelected(true, Sample.yaaglZZZ, in: .wine)
    let apply = Task { await model.apply() }
    try await until { model.run.isRunning }
    let busy = try #require(model.busyNote)
    for remedy: CuveeKit.Remedy in [.gpuIdentity, .dxmt, .card(.rtx4090), .otherDXMTBuild] {
        #expect(model.eligibility(of: remedy, on: runner) == .unavailable(busy))
        // The page says it at the top; each fix's line does not repeat it.
        #expect(model.hold(of: remedy, on: runner) == nil)
        await model.queue(remedy, on: runner)
    }
    #expect(!model.isSelected(runner.path, in: .wine))
    #expect(!model.isSelected(runner.path, in: .dxmt))
    #expect(model.card(for: runner) == card)
    model.cancelRun()
    await apply.value
}
