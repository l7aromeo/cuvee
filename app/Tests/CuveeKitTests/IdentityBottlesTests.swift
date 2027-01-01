import Foundation
import Testing

@testable import CuveeKit

// Which bottles a GPU identity job names: those the runner's page shows whose
// backend takes the identity. An Apply leaves out the rest, such as one on
// CrossOver's Auto or an Arm bottle the CrossOver cannot run, and the Log says
// why. A Restore names one of those only to take out what Cuvee wrote in it.

private let crossOver = Runner(
    kind: .crossover, name: "CrossOver", path: Sample.crossOver, version: nil, wine: .patched, card: .rtx5090,
    dxmt: .installed(version: "v0.80"))
private let preview = Runner(
    kind: .crossover, name: "CrossOver Preview", path: Sample.crossOverPreview, version: nil, wine: .patched,
    card: .rtx5090)
/// The same with its own Wine, which runs Arm bottles too.
private let previewWithArmWine = Runner(
    kind: .crossover, name: "CrossOver Preview", path: Sample.crossOverPreview, version: nil, wine: .original,
    armBottles: true)

private func bottle(
    _ name: String, _ backend: GraphicsBackend, _ identity: BottleIdentity = .notSet, card: Card? = nil,
    restorable: Bool = false, arch: BottleArch = .intel
) -> Bottle {
    Bottle(
        name: name, path: Sample.bottleRoot.appending(path: name), runner: .crossover, arch: arch, backend: backend,
        identity: identity, card: card, identityRestorable: restorable)
}

/// The engine's reason for a bottle on CrossOver's Auto.
private let noBackend = "the bottle sets no graphics backend"

/// The engine's reason for a bottle on DXMT with its NVIDIA extension off.
private let noExtension = "DXMT without its NVIDIA extension (DXMT_ENABLE_NVEXT=1) presents no NVIDIA card"

/// A bottle on CrossOver's Auto; `restorable` when it still holds what
/// Cuvee wrote for an earlier backend.
private func onAuto(_ name: String, restorable: Bool = false) -> Bottle {
    bottle(name, .unset, .notApplicable(reason: noBackend), restorable: restorable)
}

@MainActor
private func loaded(_ shelf: Shelf, picks: [URL: Card] = [:]) async -> AppModel {
    let model = AppModel(
        engine: shelf, sessionStore: MemorySessionStore(), cardStore: MemoryCardStore(picks), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor
private func applyIdentity(_ model: AppModel, to runner: Runner = crossOver) async {
    model.setSelected(true, runner.path, in: .wine)
    await model.apply()
}

@Test @MainActor func theInfoTextSaysWhatEachBottleHolds() async {
    // A bottle can hold another card than its CrossOver: Apply leaves it so
    // while two CrossOvers want different ones.
    let bottles = [
        bottle("Games", .d3dmetal, .set, card: .rtx5090), bottle("Old", .dxmt, .set, card: .rtx4090),
        bottle("New", .d3dmetal), bottle("Own", .d3dmetal, .ownValues(keys: ["D3DM_DEVICE_ID"])),
        bottle("Half", .d3dmetal, .partial(missing: ["D3DM_DEVICE_DESCRIPTION"])), onAuto("Auto"),
    ]
    let model = await loaded(Shelf(runners: [crossOver], bottles: bottles))
    #expect(
        model.identityBottlesNote(of: crossOver)
            == "CrossOver bottles follow this patch. Games holds the RTX 5090; Old holds the RTX 4090; "
            + "New holds no card of Cuvee's; Own keeps its own D3DM_DEVICE_ID; "
            + "Half is partly set, missing D3DM_DEVICE_DESCRIPTION; Auto: \(noBackend).")
    #expect(await loaded(Shelf(runners: [crossOver], bottles: [])).identityBottlesNote(of: crossOver) == nil)
}

// MARK: - Apply

@Test(arguments: [GraphicsBackend.unset, .other("dxvk"), .other("wined3d"), .other("made-up")])
@MainActor func anApplyLeavesOutABottleWhoseBackendTakesNoIdentity(_ backend: GraphicsBackend) async throws {
    let games = bottle("Games", .d3dmetal)
    let shelf = Shelf(
        runners: [crossOver], bottles: [games, bottle("Old", backend, .notApplicable(reason: "made up"))])
    let model = await loaded(shelf)
    model.setSelected(true, crossOver.path, in: .wine)
    let review = try #require(model.reviewItems.first)
    #expect(review.replaces == "1 bottle gets the same card.")
    await model.apply()
    #expect(shelf.jobs == [.applyWineIdentity(runner: crossOver.path, bottles: [games.path], card: .rtx5090)])
    #expect(model.runJobs.map(\.targets) == ["CrossOver and 1 bottle"])
    #expect(model.run == .finished(Tally(runners: Count(changed: 1), bottles: Count(changed: 1))))
    #expect(model.identityBottleProblems(of: crossOver).isEmpty)
}

@Test @MainActor func withEveryBottleOnAutoTheRunnerIsPatchedAloneAndCleanly() async throws {
    let shelf = Shelf(runners: [crossOver], bottles: [onAuto("One"), onAuto("Two")])
    let model = await loaded(shelf)
    model.setSelected(true, crossOver.path, in: .wine)
    let review = try #require(model.reviewItems.first)
    #expect(review.replaces == nil)
    await model.apply()
    #expect(shelf.jobs == [.applyWineIdentity(runner: crossOver.path, bottles: [], card: .rtx5090)])
    #expect(model.runJobs.map(\.targets) == ["CrossOver"])
    #expect(model.run == .finished(Tally(changed: 1)))
}

/// The page shows a DXMT bottle, and the user can turn its extension on, so
/// it goes on being named and told of.
@Test @MainActor func aDXMTBottleWithoutItsExtensionIsStillNamedAndToldOf() async {
    let dxmt = bottle("DXMT", .dxmt, .notApplicable(reason: noExtension))
    let shelf = Shelf(runners: [crossOver], bottles: [dxmt])
    let model = await loaded(shelf)
    await applyIdentity(model)
    #expect(shelf.jobs == [.applyWineIdentity(runner: crossOver.path, bottles: [dxmt.path], card: .rtx5090)])
    #expect(model.run == .finished(Tally(runners: Count(changed: 1), bottles: Count(refused: 1))))
    #expect(model.identityBottleProblems(of: crossOver) == ["DXMT: left alone: \(noExtension)"])
    // Its line in the Log is the engine's to write, and this engine writes
    // none.
    #expect(!model.log.contains { $0.text.contains("left alone:") })
}

@Test @MainActor func aBottlePickedByHandOnAutoIsLeftOutThoughThePageShowsIt() async {
    let picked = onAuto("Picked")
    let shelf = Shelf(runners: [crossOver], bottles: [], elsewhere: [picked])
    let model = await loaded(shelf)
    await model.addBottle(at: picked.path)
    #expect(model.pageBottles(of: .crossover).map(\.name) == ["Picked"])
    await applyIdentity(model)
    #expect(shelf.jobs == [.applyWineIdentity(runner: crossOver.path, bottles: [], card: .rtx5090)])
    #expect(model.run == .finished(Tally(changed: 1)))
}

/// The page of a CrossOver without Arm Wine shows no Arm bottle, whether it
/// could take the identity or not; a CrossOver that runs them names them.
@Test @MainActor func anApplyNamesAnArmBottleOnlyOnACrossOverThatRunsIt() async throws {
    let games = bottle("Games", .d3dmetal)
    let armD3DMetal = bottle("Arm D3DMetal", .d3dmetal, arch: .arm)
    let armDXMT = bottle("Arm DXMT", .dxmt, .notApplicable(reason: noExtension), arch: .arm)
    let shelf = Shelf(runners: [crossOver, previewWithArmWine], bottles: [games, armD3DMetal, armDXMT])
    let model = await loaded(shelf, picks: [previewWithArmWine.path: .rtx5090])
    await applyIdentity(model)
    #expect(shelf.jobs == [.applyWineIdentity(runner: crossOver.path, bottles: [games.path], card: .rtx5090)])
    #expect(model.run == .finished(Tally(runners: Count(changed: 1), bottles: Count(changed: 1))))
    #expect(model.identityBottleProblems(of: crossOver).isEmpty)
    let cannotRunIt = "left alone: CrossOver can't run Arm bottles"
    #expect(
        try #require(model.history.last).lines.dropFirst().map(\.text) == [
            "Bottle Arm D3DMetal: \(cannotRunIt)", "Bottle Arm DXMT: \(cannotRunIt)",
            "Finished: 1 changed; bottles: 1 changed",
        ])
    await applyIdentity(model, to: previewWithArmWine)
    let all = [games.path, armD3DMetal.path, armDXMT.path]
    #expect(shelf.jobs.last == .applyWineIdentity(runner: previewWithArmWine.path, bottles: all, card: .rtx5090))
    #expect(model.run == .finished(Tally(runners: Count(changed: 1), bottles: Count(changed: 2, refused: 1))))
    #expect(model.identityBottleProblems(of: previewWithArmWine) == ["Arm DXMT: left alone: \(noExtension)"])
}

// MARK: - The Log

/// Each bottle left out has one line, right after the job's own, in the
/// engine's words. One whose settings cannot be read has none: its page
/// says why.
@Test @MainActor func theLogSaysOnceWhyAnApplyLeavesABottleOut() async throws {
    let wineD3D = "WineD3D has no GPU identity setting"
    let shelf = Shelf(
        runners: [crossOver],
        bottles: [
            bottle("Games", .d3dmetal), onAuto("Steam"), Sample.unreadableBottle,
            bottle("Old", .other("wined3d"), .notApplicable(reason: wineD3D)),
        ])
    let model = await loaded(shelf)
    await applyIdentity(model)
    let lines = try #require(model.history.last).lines.map(\.text)
    #expect(lines.first?.hasPrefix("GPU identity for CrossOver: ") == true)
    #expect(
        lines.dropFirst() == [
            "Bottle Steam: left alone: \(noBackend)", "Bottle Old: left alone: \(wineD3D)",
            "Finished: 1 changed; bottles: 1 changed",
        ])
}

/// Every bottle is left as it is then, as the page says, so naming only
/// some would read as if the rest got the card.
@Test @MainActor func theLogNamesNoBottleWhileCrossOversPickDifferentCards() async throws {
    let shelf = Shelf(runners: [crossOver, preview], bottles: [bottle("Games", .d3dmetal), onAuto("Steam")])
    let model = await loaded(shelf, picks: [preview.path: .rtx4080])
    await applyIdentity(model)
    let run = try #require(model.history.last)
    #expect(run.lines.dropFirst().map(\.text) == ["Finished: 1 changed"])
}

// MARK: - Restore

@Test @MainActor func aRestoreNamesABottleOnAnotherBackendOnlyWhileItHoldsTheIdentity() async {
    let d3dMetal = bottle("D3DMetal", .d3dmetal)
    let dxmt = bottle("DXMT", .dxmt)
    let left = onAuto("Left", restorable: true)
    let shelf = Shelf(runners: [crossOver], bottles: [d3dMetal, onAuto("Clean"), dxmt, left])
    let model = await loaded(shelf)
    await model.putBack(crossOver.path, in: .wine)
    #expect(
        shelf.jobs == [
            .restoreWineIdentity(runner: crossOver.path, bottles: [d3dMetal.path, dxmt.path, left.path])
        ])
    #expect(model.run == .finished(Tally(runners: Count(changed: 1), bottles: Count(changed: 3))))
    #expect(!model.log.contains { $0.text.contains("Clean") })
}

/// A bottle the page does not show is named to have what Cuvee wrote taken
/// out, never to be told that it keeps it because another CrossOver still
/// reports the identity: the last Restore takes it out.
@Test(arguments: [PatchState.patched, .patchedUnsigned, .partlyPatched, .patchedEarlierIdentity, .original])
@MainActor func aRestoreNamesABottleThePageLeavesOutOnceNoOtherCrossOverReportsTheIdentity(_ other: PatchState) async {
    var preview = previewWithArmWine
    preview.wine = other
    let shown = bottle("Shown", .d3dmetal, .set, card: .rtx5090, restorable: true)
    let arm = bottle("Arm", .d3dmetal, .set, card: .rtx5090, restorable: true, arch: .arm)
    let left = onAuto("Left", restorable: true)
    let shelf = Shelf(
        runners: [crossOver, preview], bottles: [shown, arm, bottle("Clean Arm", .dxmt, arch: .arm), left])
    let model = await loaded(shelf)
    await model.putBack(crossOver.path, in: .wine)
    let named = other == .original ? [shown.path, arm.path, left.path] : [shown.path]
    #expect(shelf.jobs == [.restoreWineIdentity(runner: crossOver.path, bottles: named)])
}

/// Why the engine leaves a bottle alone where a CrossOver was patched since
/// Cuvee last looked.
private let stillReported = "Left alone, because Wine of CrossOver Preview still reports the identity."

/// The row says why a bottle was left alone. Once the runner is patched
/// again there is nothing to tell: the Apply leaves the bottle out.
@Test @MainActor func whatARestoreSaidOfABottleGoesOnceAnApplyLeavesItOut() async {
    let left = onAuto("Left", restorable: true)
    let shelf = Shelf(runners: [crossOver, previewWithArmWine], bottles: [left])
    let model = await loaded(shelf, picks: [previewWithArmWine.path: .rtx5090])
    shelf.refusal = stillReported
    await model.putBack(crossOver.path, in: .wine)
    #expect(model.run == .finished(Tally(runners: Count(changed: 1), bottles: Count(refused: 1))))
    #expect(model.identityBottleProblems(of: crossOver) == ["Left: left alone: \(stillReported)"])
    // Neither a job of another section nor another runner's speaks for it.
    await model.putBack(crossOver.path, in: .dxmt)
    await applyIdentity(model, to: previewWithArmWine)
    #expect(model.identityBottleProblems(of: crossOver) == ["Left: left alone: \(stillReported)"])
    await applyIdentity(model)
    #expect(model.identityBottleProblems(of: crossOver).isEmpty)
}

@Test @MainActor func whatARestoreSaidOfABottleGoesOnceACheckFindsTheIdentityGone() async {
    let shelf = Shelf(runners: [crossOver], bottles: [onAuto("Left", restorable: true)])
    let model = await loaded(shelf)
    shelf.refusal = stillReported
    await model.putBack(crossOver.path, in: .wine)
    #expect(!model.identityBottleProblems(of: crossOver).isEmpty)
    // Taken out in the bottle's own file since.
    shelf.bottles = [onAuto("Left")]
    await model.refresh()
    #expect(model.identityBottleProblems(of: crossOver).isEmpty)
}

@Test @MainActor func aBottlesIdentityCanBeRestoredWhereTheEngineSaysSo() async {
    let model = await loaded(Shelf(runners: [crossOver], bottles: []))
    #expect(model.canRestore(bottle: onAuto("Left", restorable: true), in: .wine))
    #expect(!model.canRestore(bottle: bottle("Own", .d3dmetal, .ownValues(keys: ["D3DM_DEVICE_ID"])), in: .wine))
}

/// The real engine over a made-up bottle: what Cuvee wrote while it ran
/// D3DMetal goes, though it is on Auto now, and the bottle says so before
/// and after.
@Test @MainActor func aBottleMovedToAutoSinceIsCleanedByARestore() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    try world.addBottleMovedToAuto("Games")
    let model = AppModel(engine: world.offline, sessionStore: MemorySessionStore(), isSampleData: false)
    await model.refresh()
    #expect(model.bottles.map(\.backend) == [.unset])
    #expect(model.bottles.map(\.identityRestorable) == [true])
    await model.restoreAll(of: try #require(model.runners.first))
    #expect(
        model.log.map(\.text).filter { $0.hasPrefix("Bottle Games") }
            == ["Bottle Games: removed D3DM_DEVICE_ID, D3DM_DEVICE_DESCRIPTION"])
    #expect(model.bottles.map(\.identityRestorable) == [false])
}

// MARK: - What the bottles hold

/// A bottle on Auto holds no card and is not shown, so it does not make
/// bottles that hold one card read as if each held its own.
@Test @MainActor func aBottleOnAutoDoesNotCountTowardWhatTheBottlesHold() async {
    let shelf = Shelf(
        runners: [crossOver, preview],
        bottles: [bottle("D3DMetal", .d3dmetal, .set, card: .rtx5090), onAuto("Steam")])
    let model = await loaded(shelf, picks: [preview.path: .rtx4080])
    #expect(model.cardConflictNote(on: crossOver)?.hasSuffix("They hold the RTX 5090.") == true)
}

/// Nor does an Arm bottle, on the page of a CrossOver that cannot run it.
@Test @MainActor func anArmBottleCountsTowardWhatTheBottlesHoldOnlyWhereItIsShown() async {
    let shelf = Shelf(
        runners: [crossOver, previewWithArmWine],
        bottles: [bottle("D3DMetal", .d3dmetal, .set, card: .rtx5090), bottle("Arm", .dxmt, arch: .arm)])
    let model = await loaded(shelf, picks: [previewWithArmWine.path: .rtx4080])
    #expect(model.cardConflictNote(on: crossOver)?.hasSuffix("They hold the RTX 5090.") == true)
    #expect(model.cardConflictNote(on: previewWithArmWine)?.hasSuffix("Each keeps the card it holds.") == true)
}
