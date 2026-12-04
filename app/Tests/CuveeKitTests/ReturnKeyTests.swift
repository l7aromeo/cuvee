import Foundation
import Testing

@testable import CuveeKit

// Return starts Apply only in the footer and the Review sheet it opens.
// Anywhere else it belongs to the control in focus: a picker, a switch, a
// checkbox. Starting downloads and patching from there was the one hazard.

@MainActor
private func queued() async -> AppModel {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        isSampleData: true)
    await model.refresh()
    model.setSelected(true, Sample.yaaglZZZ, in: .wine)
    return model
}

@Test(arguments: [KeyArea.sidebar, .page])
@MainActor func returnOutsideTheFooterAppliesNothing(_ area: KeyArea) async {
    let model = await queued()
    #expect(model.returnAction(in: area) == .nothing)
    #expect(await !model.pressReturn(in: area))
    #expect(model.run == .idle)
    #expect(model.results.isEmpty)
    #expect(model.isSelected(Sample.yaaglZZZ, in: .wine))
}

@Test(arguments: [KeyArea.footer, .review])
@MainActor func returnInTheFooterApplies(_ area: KeyArea) async {
    let model = await queued()
    #expect(model.returnAction(in: area) == .apply)
    #expect(await model.pressReturn(in: area))
    #expect(model.results[ResultKey(.wine, Sample.yaaglZZZ)] == .done)
}

@Test(arguments: KeyArea.allCases)
@MainActor func returnWithNothingQueuedDoesNothing(_ area: KeyArea) async {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        isSampleData: true)
    await model.refresh()
    #expect(model.returnAction(in: area) == .nothing)
    #expect(await !model.pressReturn(in: area))
    #expect(model.run == .idle)
}
