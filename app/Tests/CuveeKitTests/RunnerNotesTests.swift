import Foundation
import Testing

@testable import CuveeKit

// A runner's page floats its notes over its foot, most pressing first: a
// failed check, a run going on, what keeps the runner from being changed,
// then processes a removed CrossOver left running.

private let crossOver = Sample.crossOver
private let preview = Sample.crossOverPreview
private let zzz = Sample.yaaglZZZ

@MainActor
private func model(
    _ scenario: PreviewEngine.Scenario = .typical, stepDelay: Duration = .zero, checksBeforeFailing: Int? = nil,
    deniesAppManagement: Bool = false
) async -> AppModel {
    let engine = PreviewEngine(
        scenario: scenario, stepDelay: stepDelay, checksBeforeFailing: checksBeforeFailing,
        deniesAppManagement: deniesAppManagement)
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    return model
}

@MainActor
private func runner(_ model: AppModel, _ path: URL) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

@MainActor
private func eventually(within limit: Duration = .seconds(10), _ condition: () -> Bool) async -> Bool {
    let end = ContinuousClock.now + limit
    while ContinuousClock.now < end {
        if condition() { return true }
        try? await Task.sleep(for: .milliseconds(2))
    }
    return condition()
}

@Test @MainActor func aRunnerWithNothingToSayHasNoNotes() async throws {
    let model = await model()
    #expect(model.notes(of: try runner(model, zzz)).isEmpty)
}

@Test @MainActor func aBlockerComesBeforeTheLeftoverProcesses() async throws {
    let model = await model(.allStates)
    let crossOver = try runner(model, crossOver)
    let leftover = try #require(model.leftoverNote(of: crossOver))
    #expect(
        model.notes(of: crossOver) == [
            .blocker("CrossOver is running. Quit it, including any running bottles, and try again."),
            .leftover(leftover),
        ])
}

@Test @MainActor func appManagementIsSaidInPlaceOfTheRunnersBlocker() async throws {
    let model = await model(deniesAppManagement: true)
    model.setSelected(true, preview, in: .wine)
    await model.apply()
    let preview = try runner(model, preview)
    #expect(!preview.blockers.isEmpty)
    #expect(model.notes(of: preview).filter { if case .blocker = $0 { true } else { false } }.isEmpty)
    #expect(model.notes(of: preview).first == .appManagement("Cuvee needs App Management to change CrossOver Preview."))
    #expect(!model.notes(of: try runner(model, zzz)).contains { if case .appManagement = $0 { true } else { false } })
}

@Test @MainActor func aFailedCheckComesFirstAndARunGoingOnNext() async throws {
    let model = await model(stepDelay: .milliseconds(300), checksBeforeFailing: 1)
    await model.refresh()
    let failed = try #require(model.checkFailedNote)
    model.setSelected(true, zzz, in: .wine)
    let run = Task { await model.apply() }
    #expect(await eventually { model.busyNote != nil })
    let busy = try #require(model.busyNote)
    let notes = model.notes(of: try runner(model, zzz))
    #expect(notes == [.checkFailed(failed), .busy(busy)])
    #expect(notes.map(\.isWarning) == [true, false])
    model.cancelRun()
    await run.value
}
