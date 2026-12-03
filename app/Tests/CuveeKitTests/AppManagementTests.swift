import Foundation
import Testing

@testable import CuveeKit

// macOS's App Management: a job macOS stops because Cuvee may not change
// another app's bundle says so plainly, sends the user to the exact pane of
// System Settings, and checks again once they are back.

private let preview = Sample.crossOverPreview
private let zzz = Sample.yaaglZZZ

/// Remembers every pane it was asked to open.
@MainActor
private final class RecordingSettings: SettingsOpener {
    var opened: [SettingsPane] = []
    func open(_ pane: SettingsPane) { opened.append(pane) }
}

@MainActor
private func loaded(
    deniesAppManagement: Bool = true, settings: any SettingsOpener = NoSettings()
) async -> (AppModel, PreviewEngine) {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero, deniesAppManagement: deniesAppManagement)
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), cardStore: MemoryCardStore(previewOnDXMTsCard),
        settings: settings, isSampleData: true)
    await model.refresh()
    return (model, engine)
}

/// Applies Wine's identity to CrossOver Preview, which writes inside its
/// bundle.
@MainActor
private func applyToCrossOver(_ model: AppModel) async {
    model.setSelected(true, preview, in: .wine)
    await model.apply()
}

// MARK: - The pane

@Test func theLinkOpensAppManagementsPane() {
    #expect(
        SettingsPane.appManagement.url.absoluteString
            == "x-apple.systempreferences:com.apple.preference.security?Privacy_AppBundles")
}

// MARK: - A refused job

@Test @MainActor func aRefusedJobAsksForAppManagementAndChangesNothing() async {
    let (model, _) = await loaded()
    #expect(!model.needsAppManagement)
    await applyToCrossOver(model)
    #expect(model.needsAppManagement)
    #expect(model.results[ResultKey(.wine, preview)] == .refused(AppModel.waitsForAppManagement))
    #expect(model.log.contains { $0.text.contains("Cuvee needs App Management to change CrossOver Preview.") })
}

@Test @MainActor func aRefusedJobCountsEveryRowLeftAlone() async throws {
    let (model, _) = await loaded()
    let runner = try #require(model.runners.first { $0.path == preview })
    let rows = 1 + model.familyBottles(of: runner).count
    await applyToCrossOver(model)
    #expect(model.run == .finished(Tally(runners: Count(refused: 1), bottles: Count(refused: rows - 1))))
}

@Test @MainActor func aJobOutsideABundleIsNotRefused() async {
    let (model, _) = await loaded()
    model.setSelected(true, zzz, in: .wine)
    await model.apply()
    #expect(model.results[ResultKey(.wine, zzz)] == .done)
    #expect(!model.needsAppManagement)
}

@Test @MainActor func withAppManagementTheJobRuns() async {
    let (model, _) = await loaded(deniesAppManagement: false)
    await applyToCrossOver(model)
    #expect(model.results[ResultKey(.wine, preview)] == .done)
    #expect(!model.needsAppManagement)
}

/// The sample's engine, with a listing that never names App Management:
/// whether macOS's `access(2)` tells after a refused write is not known.
private struct SilentListing: PatchEngine {
    let inner: PreviewEngine

    func listRunners() async throws -> [Runner] {
        try await inner.listRunners().map { runner in
            var runner = runner
            runner.blockers.removeAll { $0.kind == .needsAppManagement }
            return runner
        }
    }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { inner.run(job) }
    func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        inner.run(job, cancellation: cancellation)
    }
}

@Test @MainActor func theRefusalOutlastsAListingThatDoesNotNameIt() async {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero, deniesAppManagement: true)
    let model = AppModel(engine: SilentListing(inner: engine), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await applyToCrossOver(model)
    #expect(model.needsAppManagement)
}

@Test @MainActor func aRefusedChangeIsTickedAgainOnceItCanGo() async throws {
    let (model, engine) = await loaded()
    await applyToCrossOver(model)
    // A row held by App Management cannot be ticked, so it is not left
    // ticked: Apply acts only on rows the user sees ticked.
    let held = try #require(model.runners.first { $0.path == preview })
    #expect(!model.eligibility(of: held, in: .wine).canTick)
    #expect(!model.isSelected(preview, in: .wine))
    await engine.grantAppManagement()
    await model.checkAgain()
    let granted = try #require(model.runners.first { $0.path == preview })
    #expect(model.eligibility(of: granted, in: .wine).canTick)
}

// MARK: - Granting it

@Test @MainActor func openSettingsOpensTheExactPane() async {
    let settings = RecordingSettings()
    let (model, _) = await loaded(settings: settings)
    await applyToCrossOver(model)
    model.openAppManagementSettings()
    #expect(settings.opened == [.appManagement])
    #expect(model.openedAppManagementSettings)
    #expect(model.log.last?.text == "Opened System Settings › Privacy & Security › App Management.")
}

@Test @MainActor func comingBackFromSettingsChecksAgain() async {
    let (model, engine) = await loaded()
    await applyToCrossOver(model)
    model.openAppManagementSettings()
    await engine.grantAppManagement()
    await model.becameActive()
    #expect(!model.needsAppManagement)
    #expect(!model.openedAppManagementSettings)
}

@Test @MainActor func comingBackWithoutVisitingSettingsChecksNothing() async {
    let (model, engine) = await loaded()
    await applyToCrossOver(model)
    await engine.grantAppManagement()
    await model.becameActive()
    #expect(model.needsAppManagement)
}

@Test @MainActor func checkAgainAfterTheGrantClearsIt() async {
    let (model, engine) = await loaded()
    await applyToCrossOver(model)
    await engine.grantAppManagement()
    await model.checkAgain()
    #expect(!model.needsAppManagement)
    await applyToCrossOver(model)
    #expect(model.results[ResultKey(.wine, preview)] == .done)
}

@Test @MainActor func checkAgainWithoutTheGrantStillAsks() async {
    let (model, _) = await loaded()
    await applyToCrossOver(model)
    await model.checkAgain()
    // The sample's macOS, like the real one, answers a check with the
    // refusal once it has refused a write.
    #expect(model.needsAppManagement)
}

@Test @MainActor func theSamplesOpenSettingsStandsForTurningItOn() async {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero, deniesAppManagement: true)
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), settings: SampleSettings(engine: engine),
        isSampleData: true)
    await model.refresh()
    await applyToCrossOver(model)
    model.openAppManagementSettings()
    // SampleSettings grants on its own task; checking again waits for it.
    await Task.yield()
    await engine.grantAppManagement()
    await model.becameActive()
    #expect(!model.needsAppManagement)
}

// MARK: - Found by a check

@Test @MainActor func aBlockerFoundByACheckAsksForItToo() async {
    let (model, _) = await loaded()
    await applyToCrossOver(model)
    await model.checkAgain()
    let blockers = model.runners.first { $0.path == preview }?.blockers ?? []
    #expect(blockers.map(\.kind) == [.needsAppManagement])
    #expect(model.runners.first { $0.path == zzz }?.blockers.isEmpty == true)
}
