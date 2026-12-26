import CuveeBackend
import Foundation
import Testing

@testable import CuveeKit

// The chips under each Fixes and features switch: what the engine read the
// switch reaches on a runner, as the row shows and VoiceOver reads it.

@MainActor
private func model() -> AppModel {
    AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        isSampleData: true)
}

private func crossOver(_ reach: [CuveeKit.PatchSection: SwitchReach]) -> CuveeKit.Runner {
    CuveeKit.Runner(
        kind: .crossover, name: "CrossOver", path: URL(filePath: "/Applications/CrossOver.app"), version: nil,
        wine: .original, switchReach: reach)
}

@Test @MainActor func aSwitchShowsEachKindOfBottleItReachesThenItsLayer() {
    let model = model()
    let runner = crossOver([
        .cpuFeatures: SwitchReach(intel: true, arm: false),
        .shaderCache: SwitchReach(intel: true, arm: true),
        .rayTracing: SwitchReach(intel: true, arm: true, layer: .d3dmetal),
        .videoDecoder: SwitchReach(intel: false, arm: true, layer: .dxmt),
    ])
    #expect(model.switchChips(.cpuFeatures, of: runner) == ["Intel bottle"])
    #expect(model.switchChips(.shaderCache, of: runner) == ["Intel bottle", "Arm bottle"])
    #expect(model.switchChips(.rayTracing, of: runner) == ["Intel bottle", "Arm bottle", "D3DMetal"])
    #expect(model.switchChips(.videoDecoder, of: runner) == ["Arm bottle", "DXMT"])
}

@Test @MainActor func aSwitchThatReachesNoBottleShowsNoChip() {
    let model = model()
    let runner = crossOver([.rayTracing: SwitchReach(intel: false, arm: false, layer: .d3dmetal)])
    #expect(model.switchChips(.rayTracing, of: runner).isEmpty)
    #expect(model.switchReachSpoken(.rayTracing, of: runner) == nil)
    // Nor does one the engine said nothing of, as on Yaagl.
    #expect(model.switchChips(.wineloader, of: runner).isEmpty)
    #expect(model.switchReachSpoken(.wineloader, of: runner) == nil)
}

@Test @MainActor func voiceOverReadsTheChipsAsOneSentence() {
    let model = model()
    let runner = crossOver([
        .cpuFeatures: SwitchReach(intel: true, arm: false),
        .launcherEnv: SwitchReach(intel: false, arm: true),
        .rayTracing: SwitchReach(intel: true, arm: true, layer: .d3dmetal),
    ])
    #expect(model.switchReachSpoken(.cpuFeatures, of: runner) == "Reaches Intel bottles.")
    #expect(model.switchReachSpoken(.launcherEnv, of: runner) == "Reaches Arm bottles.")
    #expect(
        model.switchReachSpoken(.rayTracing, of: runner)
            == "Reaches Intel and Arm bottles, games on D3DMetal only.")
}

@Test func eachSwitchsReachComesAcrossUnderItsOwnSection() {
    let none = CuveeBackend.Reach(intel: false, arm: false, layer: nil)
    let reaches: [(CuveeBackend.Reach, SwitchReach)] = [
        (.init(intel: true, arm: false, layer: .d3dMetal), SwitchReach(intel: true, arm: false, layer: .d3dmetal)),
        (.init(intel: false, arm: true, layer: .dxmt), SwitchReach(intel: false, arm: true, layer: .dxmt)),
    ]
    let sections: [CuveeKit.PatchSection] = [
        .wineloader, .launcherEnv, .cpuFeatures, .shaderCache, .rayTracing, .videoDecoder, .frameGeneration,
    ]
    for (found, shown) in reaches {
        for (index, section) in sections.enumerated() {
            var each = Array(repeating: none, count: sections.count)
            each[index] = found
            let mapped = BackendEngine.switchReach(
                CuveeBackend.Reaches(
                    wineloader: each[0], launcherEnv: each[1], cpuFeatures: each[2], shaderCache: each[3],
                    rayTracing: each[4], videoDecoder: each[5], frameGeneration: each[6]))
            var expected = Dictionary(uniqueKeysWithValues: sections.map { ($0, SwitchReach.nothing) })
            expected[section] = shown
            #expect(mapped == expected, "\(section)")
        }
    }
}
