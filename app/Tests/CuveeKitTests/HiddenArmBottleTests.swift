import Foundation
import Testing

@testable import CuveeKit

// Bottles are shared by every CrossOver, but a CrossOver without Arm Wine,
// such as 26.3, cannot run an Arm bottle: its page leaves Arm bottles out
// and says, in one line under the list, which and why. A CrossOver that
// runs Arm bottles shows them as before.

private func bottle(_ name: String, _ arch: BottleArch, _ backend: GraphicsBackend = .dxmt) -> CuveeKit.Bottle {
    CuveeKit.Bottle(
        name: name, path: URL(filePath: "/Bottles/\(name)", directoryHint: .isDirectory), runner: .crossover,
        arch: arch, backend: backend, identity: .notSet)
}

extension PreviewEngine {
    /// CrossOver as 26.3, which runs no Arm bottles, CrossOver Preview as
    /// 27.0.0.41428, which runs them and loads D3DMetal there, as the
    /// armBottles sample has them, and these bottles.
    fileprivate func releaseAndPreview(bottles: [CuveeKit.Bottle]) {
        runners = [
            Runner(
                kind: .crossover, name: "CrossOver", path: Sample.crossOver, version: "26.3.0.39832",
                wine: .original, gptk: .stock(version: "3.0"), dxmt: .stock(version: "v0.72")),
            Runner(
                kind: .crossover, name: "CrossOver Preview", path: Sample.crossOverPreview,
                version: "27.0.0.41303", wine: .original, gptk: .stock(version: "3.0"),
                dxmt: .stock(version: "v0.71"), armBottles: true, d3dmetalInArm: true),
        ]
        self.bottles = bottles
    }
}

@MainActor
private func model(_ bottles: CuveeKit.Bottle...) async -> AppModel {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    await engine.releaseAndPreview(bottles: bottles)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor
private func pages(_ model: AppModel) throws -> (release: CuveeKit.Runner, preview: CuveeKit.Runner) {
    let release = try #require(model.runners.first { $0.path == Sample.crossOver })
    let preview = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    #expect(!release.armBottles)
    #expect(preview.armBottles)
    return (release, preview)
}

@Test @MainActor func aCrossOverThatCannotRunArmBottlesLeavesThemOffItsPageAndSaysSo() async throws {
    let model = await model(bottle("Intel", .intel), bottle("ARMDXMT", .arm))
    let (release, preview) = try pages(model)
    #expect(model.pageBottles(on: release).map(\.name) == ["Intel"])
    #expect(model.hiddenArmBottlesNote(on: release) == "ARMDXMT is not shown: CrossOver 26.3 can't run Arm bottles.")
    #expect(model.pageBottles(on: preview).map(\.name) == ["Intel", "ARMDXMT"])
    #expect(model.hiddenArmBottlesNote(on: preview) == nil)
}

@Test @MainActor func theLineNamesTwoHiddenBottlesAndCountsMore() async throws {
    let two = await model(bottle("Intel", .intel), bottle("One", .arm), bottle("Two", .arm, .d3dmetal))
    #expect(
        two.hiddenArmBottlesNote(on: try pages(two).release)
            == "One and Two are not shown: CrossOver 26.3 can't run Arm bottles.")
    let three = await model(bottle("One", .arm), bottle("Two", .arm), bottle("Three", .arm, .d3dmetal))
    #expect(
        three.hiddenArmBottlesNote(on: try pages(three).release)
            == "3 Arm bottles are not shown: CrossOver 26.3 can't run Arm bottles.")
}

@Test @MainActor func anArmBottleWithNoRowIsNeitherShownNorNamed() async throws {
    // A DXVK bottle has no row on any page, Arm or not.
    let model = await model(bottle("Intel", .intel), bottle("Arm DXVK", .arm, .other("DXVK")))
    #expect(model.hiddenArmBottlesNote(on: try pages(model).release) == nil)
}

@Test @MainActor func aHiddenBottleCountsOnlyOnThePagesThatShowIt() async throws {
    let arm = bottle("ARMDXMT", .arm)
    let model = await model(bottle("Intel", .intel), arm)
    let (release, preview) = try pages(model)
    // Ticked on CrossOver Preview's page, the only one that shows it.
    model.setSelected(true, arm.path, in: .dxmt)
    #expect(model.queuedCount(of: release) == 0)
    #expect(model.queuedCount(of: preview) == 1)
}

@Test @MainActor func aPageWhoseOnlyBottlesAreArmOnesInvitesAnIntelOne() async throws {
    let onlyArm = await model(bottle("ARMDXMT", .arm))
    let (release, preview) = try pages(onlyArm)
    #expect(onlyArm.bottlesEmptyNote(on: release) == "No Intel bottles yet. Create one in CrossOver, then come back.")
    #expect(onlyArm.bottlesEmptyNote(on: preview) == nil)
    let otherBackend = await model(bottle("Old Games", .intel, .other("WineD3D")), bottle("ARMDXMT", .arm))
    #expect(
        otherBackend.bottlesEmptyNote(on: try pages(otherBackend).release)
            == "None of your Intel bottles uses D3DMetal or DXMT. In CrossOver, set a bottle's graphics backend "
            + "to one of them.")
}

@Test @MainActor func theGPUIdentitySpeaksOnlyOfTheBottlesTheRunnerRuns() async throws {
    let model = await model(bottle("Intel", .intel), bottle("ARMDXMT", .arm))
    let (release, preview) = try pages(model)
    #expect(model.runnableBottles(on: release).map(\.name) == ["Intel"])
    #expect(model.runnableBottles(on: preview).map(\.name) == ["Intel", "ARMDXMT"])
}

@Test func aRunnerIsNamedWithItsReleaseAsPeopleSayIt() {
    var runner = CuveeKit.Runner(
        kind: .crossover, name: "CrossOver", path: Sample.crossOver, version: "26.3.0.39832", wine: .original)
    #expect(runner.nameWithRelease == "CrossOver 26.3")
    runner.version = nil
    #expect(runner.nameWithRelease == "CrossOver")
}

@Test @MainActor func theBottlePickerOfACrossOverThatCannotRunArmBottlesOffersNoArmOne() async throws {
    let arm = bottle("ARMDXMT", .arm)
    let intel = bottle("Intel", .intel)
    let model = await model(intel, arm)
    let (release, preview) = try pages(model)
    #expect(!model.canPickBottle(at: arm.path, on: release))
    // The panel may name the folder without its trailing slash, or with
    // "." in its path.
    #expect(!model.canPickBottle(at: URL(filePath: "/Bottles/ARMDXMT"), on: release))
    #expect(!model.canPickBottle(at: URL(filePath: "/Bottles/./ARMDXMT/", directoryHint: .isDirectory), on: release))
    #expect(model.canPickBottle(at: intel.path, on: release))
    #expect(model.canPickBottle(at: arm.path, on: preview))
    // A folder Cuvee has not read is offered; if it is an Arm bottle, the
    // page leaves it out once added, and its line names it.
    #expect(model.canPickBottle(at: URL(filePath: "/Elsewhere/Other", directoryHint: .isDirectory), on: release))
}

@Test @MainActor func anArmD3DMetalBottleOnCrossOverPreviewWaitsForItsGPTK() async throws {
    // What the armBottles UI test reads on CrossOver Preview's page.
    let arm = bottle("Arm D3DMetal", .arm, .d3dmetal)
    let model = await model(arm)
    #expect(
        model.eligibility(of: arm, in: .gptk, on: try pages(model).preview)
            == .unavailable(
                "Copies Cuvee's GPTK from CrossOver Preview: turn on Game Porting Toolkit in Components first."))
}
