import Foundation
import Testing

@testable import CuveeKit

// A card picked on a runner whose DXMT is Cuvee's brings that DXMT's NVAPI,
// and each DXMT bottle's copy of it, along in the same Apply: the build the
// runner holds goes in again, so only the card changes. Only Cuvee's own
// DXMT follows a card; any other keeps its remedy.

private let preview = Sample.crossOverPreview

/// CrossOver Preview picked on the RTX 5090, the card the sample's Cuvee
/// DXMT tells, so ticking its GPU identity brings no DXMT along. For tests
/// of anything else that tick it.
let previewOnDXMTsCard: [URL: Card] = [Sample.crossOverPreview: .rtx5090]
private let dxmtBottle = Sample.bottleRoot.appending(path: "DXMT")

extension PreviewEngine {
    /// Someone turns DXMT's NVIDIA extension off in the DXMT bottle.
    fileprivate func turnOffNVIDIAExtension() {
        guard let index = bottles.firstIndex(where: { $0.path == dxmtBottle }) else { return }
        bottles[index].nvidiaExtension = false
        bottles[index].nvidiaExtensionAdded = false
    }
}

/// A sample with CrossOver Preview picked on the RTX 5090, the card its
/// Cuvee DXMT tells; the typical one unless `scenario` says otherwise.
@MainActor
private func onRTX5090(_ scenario: PreviewEngine.Scenario = .typical) async -> AppModel {
    await onRTX5090(PreviewEngine(scenario: scenario, stepDelay: .zero))
}

@MainActor
private func onRTX5090(_ engine: PreviewEngine) async -> AppModel {
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        cardStore: MemoryCardStore([preview: .rtx5090]), isSampleData: true)
    await model.refresh()
    return model
}

/// The same, with Cuvee's DXMT copied into the DXMT bottle.
@MainActor
private func withBottleCopies() async throws -> AppModel {
    let model = await onRTX5090()
    model.setSelected(true, dxmtBottle, in: .dxmt, on: Sample.crossOverPreview)
    await model.apply()
    #expect(try bottle(model).dxmtCard == .rtx5090)
    return model
}

@MainActor private func runner(_ model: AppModel) throws -> Runner {
    try #require(model.runners.first { $0.path == preview })
}

@MainActor private func bottle(_ model: AppModel) throws -> Bottle {
    try #require(model.bottles.first { $0.path == dxmtBottle })
}

/// The planned DXMT install, if any, with the card it gives CrossOver
/// Preview's NVAPI.
@MainActor private func dxmtInstall(_ model: AppModel) -> (
    build: DXMTBuild?, runners: [URL], bottles: [URL], card: Card
)? {
    for job in model.plannedJobs() {
        if case .installDXMT(let build, _, let runners, let bottles, _, _) = job {
            return (build, runners, bottles, job.card(for: preview))
        }
    }
    return nil
}

// MARK: - What a card pick queues

@Test @MainActor func aCardPickQueuesTheRunnersDXMTWithTheBuildItHolds() async throws {
    let model = await onRTX5090()
    #expect(!model.isSelected(preview, in: .dxmt))
    await model.pick(.rtx4090, for: try runner(model))
    #expect(model.isSelected(preview, in: .wine))
    #expect(model.isSelected(preview, in: .dxmt))
    #expect(
        model.eligibility(of: try runner(model), in: .dxmt)
            == .change("install v0.80 again so its NVAPI tells the RTX 4090 instead of the RTX 5090"))
    let install = try #require(dxmtInstall(model))
    #expect(install.build?.shortName == "v0.80")
    #expect(install.runners == [preview])
    #expect(install.card == .rtx4090)
}

@Test @MainActor func aCardPickKeepsTheHeldBuildWhereTheDefaultIsAnother() async throws {
    // CrossOver Preview holds a build of DXMT's main, not the default.
    let model = await onRTX5090(.dxmtFromMain)
    let held = try #require(model.heldDXMTBuild(of: try runner(model)))
    #expect(model.defaultDXMTBuild?.id != held.id)
    await model.pick(.rtx4090, for: try runner(model))
    #expect(dxmtInstall(model)?.build?.id == held.id)
}

@Test @MainActor func aCardPickQueuesEachDXMTBottleWhoseCopyTellsTheEarlierCard() async throws {
    let model = try await withBottleCopies()
    await model.pick(.rtx4090, for: try runner(model))
    #expect(model.isSelected(dxmtBottle, in: .dxmt))
    #expect(
        model.eligibility(of: try bottle(model), in: .dxmt, on: model.page(Sample.crossOverPreview))
            == .change("copy Cuvee's DXMT into it again, for the RTX 4090 instead of the RTX 5090"))
    #expect(dxmtInstall(model)?.bottles == [dxmtBottle])
}

@Test @MainActor func aDXMTBottleWithoutCuveesCopiesIsNotQueuedByACardPick() async throws {
    let model = await onRTX5090()
    await model.pick(.rtx4090, for: try runner(model))
    #expect(!model.isSelected(dxmtBottle, in: .dxmt))
}

@Test @MainActor func theCardBackUnticksWhatItQueuedAndDropsOnlyItsPin() async throws {
    let model = try await withBottleCopies()
    await model.pick(.rtx4090, for: try runner(model))
    await model.pick(.rtx5090, for: try runner(model))
    #expect(!model.isSelected(preview, in: .wine))
    #expect(!model.isSelected(preview, in: .dxmt))
    #expect(!model.isSelected(dxmtBottle, in: .dxmt))
    #expect(model.dxmtPicks[preview] == nil)
}

@Test @MainActor func aBuildTheUserPickedStaysThroughACardPick() async throws {
    let model = await onRTX5090()
    let other = try #require(model.dxmtBuilds.value?.first { $0.shortName == "v0.74" })
    model.pickDXMTBuild(other.id, for: try runner(model))
    await model.pick(.rtx4090, for: try runner(model))
    await model.pick(.rtx5090, for: try runner(model))
    #expect(model.dxmtPicks[preview] == other.id)
    #expect(model.isSelected(preview, in: .dxmt))
}

@Test @MainActor func anNVAPICuveeLeftAsItShipsIsNotQueuedByACardPick() async throws {
    let model = await onRTX5090(.nvapiLeftAsIs)
    await model.pick(.rtx4090, for: try runner(model))
    #expect(!model.isSelected(preview, in: .dxmt))
}

@Test @MainActor func withoutTheBuildListedNothingOfDXMTIsQueuedAndReviewSaysWhy() async throws {
    let model = await onRTX5090(.offline)
    await model.pick(.rtx4090, for: try runner(model))
    #expect(model.isSelected(preview, in: .wine))
    #expect(!model.isSelected(preview, in: .dxmt))
    let keeps = "CrossOver Preview's DXMT NVAPI keeps telling the RTX 5090: \(Sample.offlineListing)"
    #expect(model.dxmtKeepsEarlierCard == [keeps])
    #expect(model.leftOutReasons.contains(keeps), "\(model.leftOutReasons)")
}

// MARK: - Review and Activity

@Test @MainActor func reviewSaysTheHeldBuildGoesInAgainForTheCard() async throws {
    let model = try await withBottleCopies()
    await model.pick(.rtx4090, for: try runner(model))
    let items = model.reviewItems.filter { $0.key.section == .dxmt }
    #expect(
        items.map(\.does) == [
            "Installs v0.80 again so its NVAPI tells the RTX 4090 instead of the RTX 5090.",
            "Copies Cuvee's DXMT into it again, for the RTX 4090 instead of the RTX 5090.",
        ])
    #expect(items.map(\.target) == ["CrossOver Preview", "Bottle “DXMT”, with CrossOver Preview's DXMT"])
}

@Test @MainActor func activitySaysWhatEachJobDoesAndWhy() async throws {
    let model = try await withBottleCopies()
    await model.pick(.rtx4090, for: try runner(model))
    await model.apply()
    let header =
        "DXMT for CrossOver Preview: install v0.80 again so its NVAPI tells the RTX 4090 instead of the RTX 5090; "
        + "for the bottle “DXMT”: copy Cuvee's DXMT into it again, for the RTX 4090 instead of the RTX 5090."
    let lines = model.log.map(\.text)
    #expect(lines.contains(header), "\(lines)")
    // The run's own card under Runs says it too.
    let run = try #require(model.history.last)
    #expect(run.lines.map(\.text).contains(header))
}

// MARK: - End to end in the sample

@Test @MainActor func afterTheApplyGamesSeeOneCardInTheRunnerAndTheBottle() async throws {
    let model = try await withBottleCopies()
    await model.pick(.rtx4090, for: try runner(model))
    await model.apply()
    let runnerSees = try #require(model.gamesSee[preview]?.value)
    let bottleSees = try #require(model.gamesSee(of: try bottle(model), on: try runner(model))?.value)
    #expect(runnerSees.status(of: .nvapi) == .tells)
    #expect(bottleSees.status(of: .nvapi) == .tells)
    #expect(try bottle(model).dxmtCard == .rtx4090)
}

@Test @MainActor func aBottleCopyLeftOnTheEarlierCardIsOfferedAgainThoughGamesAreToldTheNewOne() async throws {
    let model = try await withBottleCopies()
    await model.pick(.rtx4090, for: try runner(model))
    model.setSelected(false, dxmtBottle, in: .dxmt, on: Sample.crossOverPreview)
    await model.apply()
    let sees = try #require(model.gamesSee(of: try bottle(model), on: try runner(model))?.value)
    let nvapi = try #require(sees.readings.first { $0.layer == .nvapi })
    #expect(nvapi.card == Card.rtx4090.title)
    #expect(sees.status(of: .nvapi) == .tells)
    // With no CrossOver ticked, the copies come from the one with Cuvee's
    // DXMT, which now tells the RTX 4090.
    #expect(
        model.eligibility(of: try bottle(model), in: .dxmt, on: model.page(Sample.crossOverPreview))
            == .change("copy Cuvee's DXMT into it again, for the RTX 4090 instead of the RTX 5090"))
}

@Test @MainActor func restoringABottlesDXMTForgetsItsCopysCard() async throws {
    let model = try await withBottleCopies()
    await model.putBack(dxmtBottle, in: .dxmt)
    #expect(try bottle(model).dxmtCard == nil)
}

// MARK: - Remedy wording

@Test @MainActor func aBottleRemedyNamesTheBottleAsABottle() async throws {
    let model = await onRTX5090()
    let runner = try runner(model)
    #expect(
        model.title(of: .bottleDXMT(dxmtBottle), on: runner)
            == "Add DXMT to the bottle “DXMT”, which copies Cuvee's DLLs.")
    #expect(
        model.title(of: .bottleIdentity(dxmtBottle), on: runner)
            == "Apply the GPU identity, which sets the RTX 5090 in the bottle “DXMT”.")
}

@Test @MainActor func aBottleWithoutTheNVIDIAExtensionIsToldItIsTurnedOn() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    await engine.turnOffNVIDIAExtension()
    let model = await onRTX5090(engine)
    #expect(
        model.title(of: .bottleDXMT(dxmtBottle), on: try runner(model))
            == "Add DXMT to the bottle “DXMT”, which turns on its NVIDIA extension and copies Cuvee's DLLs.")
}

@Test @MainActor func aBottleWithCuveesCopiesIsToldOnlyItsNVIDIAExtensionIsTurnedOn() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let model = await onRTX5090(engine)
    model.setSelected(true, dxmtBottle, in: .dxmt, on: Sample.crossOverPreview)
    await model.apply()
    await engine.turnOffNVIDIAExtension()
    await model.refresh()
    #expect(
        model.title(of: .bottleDXMT(dxmtBottle), on: try runner(model))
            == "Add DXMT to the bottle “DXMT” again, which turns on its NVIDIA extension.")
}

// MARK: - GPU identity first, DXMT later

@Test @MainActor func dxmtAppliedAfterTheIdentityTellsTheCardPickedBefore() async throws {
    let model = try await withBottleCopies()
    // Not the default card, so a DXMT job that forgot the pick shows.
    await model.pick(.rtx4080, for: try runner(model))
    model.setSelected(false, preview, in: .dxmt)
    model.setSelected(false, dxmtBottle, in: .dxmt, on: Sample.crossOverPreview)
    #expect(
        model.dxmtKeepsEarlierCard
            == ["CrossOver Preview's DXMT NVAPI keeps telling the RTX 5090: its DXMT row is not queued."])
    await model.apply()
    #expect(try runner(model).card == .rtx4080)
    #expect(try runner(model).dxmtCard == .rtx5090)
    #expect(try bottle(model).dxmtCard == .rtx5090)

    model.setSelected(true, preview, in: .dxmt)
    model.setSelected(true, dxmtBottle, in: .dxmt, on: Sample.crossOverPreview)
    #expect(!model.isSelected(preview, in: .wine))
    await model.apply()
    #expect(try runner(model).dxmtCard == .rtx4080)
    #expect(try bottle(model).dxmtCard == .rtx4080)
}

// MARK: - What the GPU identity tick brings along

@Test @MainActor func aGPUIdentityTickedByHandBringsCuveesDXMTThatTellsAnotherCard() async throws {
    let model = try await withBottleCopies()
    await model.pick(.rtx4090, for: try runner(model))
    model.setSelected(false, preview, in: .wine)
    #expect(!model.isSelected(preview, in: .dxmt))
    #expect(!model.isSelected(dxmtBottle, in: .dxmt))
    #expect(model.dxmtPicks[preview] == nil)

    model.setSelected(true, preview, in: .wine)
    #expect(model.isSelected(preview, in: .dxmt))
    #expect(model.isSelected(dxmtBottle, in: .dxmt))
    #expect(dxmtInstall(model)?.build?.shortName == "v0.80")
    // A D3DMetal bottle's GPTK files carry no card, so its row stays.
    #expect(model.selection[.gptk, default: []].isEmpty)
}

@Test @MainActor func untickingTheGPUIdentityKeepsWhatTheUserTicked() async throws {
    let model = try await withBottleCopies()
    await model.pick(.rtx4090, for: try runner(model))
    // The user ticks the bottle's row themselves.
    model.setSelected(true, dxmtBottle, in: .dxmt, on: Sample.crossOverPreview)
    model.setSelected(false, preview, in: .wine)
    #expect(!model.isSelected(preview, in: .dxmt))
    #expect(model.isSelected(dxmtBottle, in: .dxmt))
}

@Test @MainActor func aGPUIdentityOnTheCardDXMTTellsTicksNoDXMT() async throws {
    let model = try await withBottleCopies()
    model.setSelected(true, preview, in: .wine)
    #expect(!model.isSelected(preview, in: .dxmt))
    #expect(!model.isSelected(dxmtBottle, in: .dxmt))
    #expect(model.dxmtPicks[preview] == nil)
}

@Test @MainActor func untickingTheGPUIdentityDropsTheBuildItPinned() async throws {
    // CrossOver Preview holds a build of DXMT's main, not the default, so
    // the pin is one the picker would not show by itself.
    let model = await onRTX5090(.dxmtFromMain)
    let held = try #require(model.heldDXMTBuild(of: try runner(model)))
    await model.pick(.rtx4090, for: try runner(model))
    #expect(model.dxmtPicks[preview] == held.id)
    model.setSelected(false, preview, in: .wine)
    #expect(model.dxmtPicks[preview] == nil)
}
