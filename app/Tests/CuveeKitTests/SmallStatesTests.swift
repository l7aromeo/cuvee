import Foundation
import Testing

@testable import CuveeKit

// Smaller window states: ticks a check of the disk drops are named, and two
// checks of the disk never overlap.

private let zzz = Sample.yaaglZZZ
private let yaagl = Sample.yaagl

extension PreviewEngine {
    fileprivate func remove(_ paths: Set<URL>) {
        runners.removeAll { paths.contains($0.path) }
    }
}

@MainActor
private func loaded(stepDelay: Duration = .zero) async -> (AppModel, PreviewEngine) {
    let engine = PreviewEngine(scenario: .typical, stepDelay: stepDelay)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return (model, engine)
}

@MainActor private func droppedLines(_ model: AppModel) -> [String] {
    model.log.map(\.text).filter { $0.contains("no longer found") }
}

/// Lets the model's tasks run until `condition` holds, waiting at most
/// `limit` in all.
@MainActor
private func eventually(within limit: Duration = .seconds(10), _ condition: () -> Bool) async -> Bool {
    let end = ContinuousClock.now + limit
    while ContinuousClock.now < end {
        if condition() { return true }
        try? await Task.sleep(for: .milliseconds(1))
    }
    return condition()
}

// MARK: - Dropped ticks

@Test @MainActor func aTickedRunnerThatIsGoneIsNamedWithItsDroppedChange() async {
    let (model, engine) = await loaded()
    model.setSelected(true, zzz, in: .wine)
    await engine.remove([zzz])
    await model.refresh()
    let line = "Yaagl ZZZ OS is no longer found, so 1 queued change was dropped."
    #expect(droppedLines(model) == [line])
    #expect(model.notice == line)
    #expect(model.tickedCount == 0)
}

@Test @MainActor func severalTickedRunnersThatAreGoneAreNamedTogether() async {
    let (model, engine) = await loaded()
    model.setSelected(true, yaagl, in: .wine)
    model.setSelected(true, zzz, in: .wine)
    await engine.remove([yaagl, zzz])
    await model.refresh()
    #expect(
        droppedLines(model) == ["Yaagl OS and Yaagl ZZZ OS are no longer found, so 2 queued changes were dropped."])
}

@Test @MainActor func aGoneRunnerIsNamedOnceWithEveryChangeCountedByItsOwnName() async {
    let (model, engine) = await loaded()
    // Its folder is "CrossOver Preview.app"; the line uses the name it had.
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    #expect(model.tickedCount == 2)
    await engine.remove([Sample.crossOverPreview])
    await model.refresh()
    #expect(droppedLines(model) == ["CrossOver Preview is no longer found, so 2 queued changes were dropped."])
}

@Test @MainActor func aGoneRunnerWithNothingTickedIsNotNamed() async {
    let (model, engine) = await loaded()
    model.setSelected(true, yaagl, in: .wine)
    await engine.remove([zzz])
    await model.refresh()
    #expect(droppedLines(model).isEmpty)
    #expect(model.notice == nil)
    #expect(model.isSelected(yaagl, in: .wine))
}

// MARK: - Checking again

@Test @MainActor func theDiskCanBeCheckedAgainOnlyWhenNoCheckIsOn() async {
    let (model, _) = await loaded(stepDelay: .milliseconds(200))
    #expect(model.canCheckAgain)
    let check = Task { await model.refresh() }
    #expect(await eventually { model.detection.isLoading })
    #expect(!model.canCheckAgain)
    await check.value
    #expect(model.canCheckAgain)
}

@Test @MainActor func theDiskCannotBeCheckedAgainWhileARunIsOn() async {
    let (model, _) = await loaded(stepDelay: .milliseconds(30))
    model.setSelected(true, zzz, in: .wine)
    let apply = Task { await model.apply() }
    #expect(await eventually { model.run.isRunning })
    #expect(!model.canCheckAgain)
    await apply.value
}
