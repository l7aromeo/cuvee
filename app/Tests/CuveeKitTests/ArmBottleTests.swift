import Foundation
import Testing

@testable import CuveeKit

// Arm bottles of a CrossOver that runs them beside Intel ones: what their
// GPTK and DXMT rows say before a run, from what the CrossOver Cuvee takes
// DXMT from gives Arm bottles.

private func bottle(_ arch: BottleArch, _ backend: GraphicsBackend = .dxmt) -> CuveeKit.Bottle {
    CuveeKit.Bottle(
        name: "Games", path: URL(filePath: "/Bottles/Games", directoryHint: .isDirectory), runner: .crossover,
        arch: arch, backend: backend, identity: .notSet,
        mirrorParts: [
            WinePart("Trusted root", .original), WinePart("nvapi64.dll", .original),
            WinePart("nvngx.dll", .original),
        ],
        dxmt: .unknown)
}

extension PreviewEngine {
    /// Makes the first CrossOver run Arm bottles, with Cuvee's DXMT whose
    /// folder gives them `arm`, and these bottles.
    fileprivate func armCrossOver(_ arm: DXMTArmSide?, bottles: [CuveeKit.Bottle]) {
        if let index = runners.firstIndex(where: { $0.kind == .crossover }) {
            runners[index].armBottles = true
            runners[index].dxmt = .installed(version: "v0.80")
            runners[index].dxmtArm = arm
        }
        self.bottles = bottles
    }
}

@MainActor
private func model(_ arm: DXMTArmSide?, _ bottles: CuveeKit.Bottle...) async -> AppModel {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    await engine.armCrossOver(arm, bottles: bottles)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return model
}

/// The CrossOver whose page shows the bottle, which takes its DXMT.
@MainActor
private func source(_ model: AppModel) throws -> CuveeKit.Runner {
    let source = try #require(model.runners.first { $0.kind == .crossover })
    #expect(source.armBottles)
    return source
}

@Test @MainActor func anArmBottleBesideCrossOversOwnArmDXMTKeepsItAsItsState() async throws {
    let arm = bottle(.arm)
    let model = await model(.crossOversOwn, arm)
    let eligibility = model.eligibility(of: arm, in: .dxmt, on: try source(model))
    #expect(eligibility == .keeps(AppModel.dxmtArmKeepsCrossOvers(try source(model).name)))
    #expect(!eligibility.canTick)
    #expect(
        AppModel.dxmtArmKeepsCrossOvers("CrossOver Preview")
            == "Keeps CrossOver Preview's own DXMT, since the DXMT build Cuvee put in CrossOver Preview has no "
            + "Arm files. Install a build that has Arm files in CrossOver Preview's DXMT row to give it Cuvee's.")
}

@Test @MainActor func anIntelBottleBesideCrossOversOwnArmDXMTTakesCuvees() async throws {
    let intel = bottle(.intel)
    let model = await model(.crossOversOwn, intel)
    #expect(model.eligibility(of: intel, in: .dxmt, on: try source(model)) == .available)
}

@Test @MainActor func anArmBottleWhoseCrossOverHasArmDXMTTakesIt() async throws {
    let arm = bottle(.arm)
    let model = await model(.sameBuild, arm)
    #expect(model.eligibility(of: arm, in: .dxmt, on: try source(model)) == .available)
}

@Test @MainActor func anArmBottleWhoseCrossOverHasNoArmDXMTIsLeftAlone() async throws {
    let arm = bottle(.arm)
    let model = await model(nil, arm)
    #expect(
        model.eligibility(of: arm, in: .dxmt, on: try source(model))
            == .unavailable(AppModel.dxmtNoArmFiles(try source(model).name)))
    #expect(
        AppModel.dxmtNoArmFiles("CrossOver")
            == "This is an Arm bottle, and CrossOver's DXMT has no Arm files, so DXMT leaves it alone.")
}

/// A build queued for the CrossOver may have Arm files: whether it has is
/// known once it is downloaded, so the row may be ticked.
@Test @MainActor func anArmBottleMayGoWhileItsCrossOverIsQueuedForAnotherBuild() async throws {
    let arm = bottle(.arm)
    let model = await model(.crossOversOwn, arm)
    let crossOver = try source(model)
    model.setSelected(true, crossOver.path, in: .dxmt)
    #expect(model.chosenDXMTBuild(for: crossOver) != nil)
    #expect(model.eligibility(of: arm, in: .dxmt, on: try source(model)) == .available)
}

/// A CrossOver whose arm64 Wine names no GPTK, as 27.0.0.41303's.
@Test @MainActor func anArmBottleOnD3DMetalSaysGPTKDoesNotRunThere() async {
    let arm = bottle(.arm, .d3dmetal)
    let model = await model(.sameBuild, arm)
    #expect(model.eligibility(of: arm, in: .gptk) == .unavailable(AppModel.gptkNotInArm))
    #expect(AppModel.gptkNotInArm == "D3DMetal does not run in Arm bottles, so GPTK leaves this bottle alone.")
}

extension PreviewEngine {
    /// Makes the first CrossOver's arm64 Wine load D3DMetal, as
    /// 27.0.0.41428's does, with Cuvee's GPTK whose folder holds Arm DLLs
    /// when `armFiles`.
    fileprivate func armD3DMetal(armFiles: Bool) {
        if let index = runners.firstIndex(where: { $0.kind == .crossover }) {
            runners[index].d3dmetalInArm = true
            runners[index].gptk = .installed(version: "4.0b4")
            runners[index].gptkServesArm = armFiles
        }
    }
}

@MainActor
private func armD3DMetalModel(armFiles: Bool, _ bottles: CuveeKit.Bottle...) async -> AppModel {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    await engine.armCrossOver(.sameBuild, bottles: bottles)
    await engine.armD3DMetal(armFiles: armFiles)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return model
}

@Test @MainActor func anArmBottleTakesGPTKFromACrossOverThatLoadsD3DMetalThere() async throws {
    let arm = bottle(.arm, .d3dmetal)
    let model = await armD3DMetalModel(armFiles: true, arm)
    let crossOver = try source(model)
    #expect(crossOver.d3dmetalInArm && crossOver.gptkServesArm)
    let eligibility = model.eligibility(of: arm, in: .gptk, on: crossOver)
    #expect(eligibility.canTick, "\(eligibility)")
}

@Test @MainActor func anArmBottleSaysCuveesGPTKHasNoArmFilesUntilARunBringsThem() async throws {
    let arm = bottle(.arm, .d3dmetal)
    let model = await armD3DMetalModel(armFiles: false, arm)
    let crossOver = try source(model)
    #expect(
        model.eligibility(of: arm, in: .gptk, on: crossOver)
            == .unavailable(AppModel.gptkNoArmFiles(crossOver.name)))
    #expect(
        AppModel.gptkNoArmFiles("CrossOver Preview")
            == "This is an Arm bottle, and Cuvee's GPTK in CrossOver Preview has no Arm files, so GPTK leaves it "
            + "alone. Install 4.0 beta 4 or later in CrossOver Preview's GPTK row to give it them.")
    // Ticking the CrossOver's GPTK row picks a release that may bring them.
    model.setSelected(true, crossOver.path, in: .gptk)
    #expect(model.eligibility(of: arm, in: .gptk, on: crossOver).canTick)
}

/// The processor shows only where the runner runs both kinds of bottle.
@Test func aBottlesRowNamesItsProcessorWhereItsRunnerRunsBoth() {
    #expect(bottle(.arm).kindTitle(armBottles: true) == "Arm · DXMT")
    #expect(bottle(.intel).kindTitle(armBottles: true) == "Intel · DXMT")
    #expect(bottle(.intel).kindTitle(armBottles: false) == "DXMT")
    var unreadable = bottle(.arm)
    unreadable.unreadable = "could not read cxbottle.conf"
    #expect(unreadable.kindTitle(armBottles: true) == "Settings unreadable")
}

/// The Build picker marks a recent build "Intel only" on a CrossOver that
/// runs Arm bottles, where the listing says it has no Arm files; nowhere
/// else, and never a release, whose listing does not say.
@Test @MainActor func theBuildPickerMarksABuildWithoutArmFilesIntelOnlyWhereArmBottlesRun() async throws {
    let model = await model(nil)
    let arm = try source(model)
    var intel = arm
    intel.armBottles = false
    let build = { (armFiles: Bool?) in
        DXMTBuild(
            source: .commit(sha: String(repeating: "c", count: 40)), date: .now, subject: "change c",
            carriesD3D12: true, armFiles: armFiles)
    }
    #expect(model.dxmtBuildMark(build(false), for: arm) == "Intel only")
    #expect(AppModel.dxmtIntelOnly == "Intel only")
    #expect(model.dxmtBuildMark(build(true), for: arm) == nil)
    #expect(model.dxmtBuildMark(build(nil), for: arm) == nil)
    #expect(model.dxmtBuildMark(build(false), for: intel) == nil)
}
