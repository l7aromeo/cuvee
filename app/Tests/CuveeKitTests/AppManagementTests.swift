import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// macOS's App Management: a job macOS stops because Cuvee may not change
// another app's bundle says so plainly, sends the user to the exact pane of
// System Settings, and checks again whenever Cuvee comes back to the front,
// however the user went to turn it on.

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

// MARK: - Keeping what was queued

/// Everything the user queued: the ticks and every picker's value.
private struct Queued: Equatable {
    let selection: [PatchSection: Set<URL>]
    let pickTicks: [ResultKey: PickState]
    let cards: [URL: Card]
    let gptk: [URL: String]
    let dxmt: [URL: String]
    let d3d12: [URL: Bool]

    @MainActor init(_ model: AppModel) {
        selection = model.selection.filter { !$0.value.isEmpty }
        pickTicks = model.pickTicks
        cards = model.picks
        gptk = model.gptkPicks
        dxmt = model.dxmtPicks
        d3d12 = model.d3d12Choices
    }
}

/// Picks the RTX 4090 for CrossOver Preview, whose Wine holds the stock
/// card, and DXMT's build with Direct3D 12 on: each queues its row.
@MainActor
private func pickOnCrossOver(_ model: AppModel) async throws {
    let runner = try #require(model.runners.first { $0.path == preview })
    await model.pick(.rtx4090, for: runner)
    let picked = try #require(model.runners.first { $0.path == preview })
    model.chooseDXMTD3D12Build(for: picked)
    #expect(model.isSelected(preview, in: .wine))
    #expect(model.isSelected(preview, in: .dxmt))
    #expect(model.d3d12Choices[preview] == true)
}

@Test @MainActor func aRefusedChangeStaysQueued() async throws {
    let (model, _) = await loaded()
    model.setSelected(true, preview, in: .wine)
    let queued = Queued(model)
    await model.apply()
    #expect(model.needsAppManagement)
    #expect(Queued(model) == queued)
    // The tick waits for the permission, as one waits for a runner to quit:
    // the row says what is queued, and Apply says what it waits for.
    let held = try #require(model.runners.first { $0.path == preview })
    #expect(model.applyBlockedReason == PreviewEngine.needsAppManagement(held))
    #expect(model.queuedNote(of: preview, in: .wine) == "Queued to report the RTX 5090.")
}

@Test @MainActor func aRefusedChangeStaysQueuedWhenTheListingDoesNotNameIt() async {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero, deniesAppManagement: true)
    let model = AppModel(engine: SilentListing(inner: engine), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    model.setSelected(true, preview, in: .wine)
    let queued = Queued(model)
    await model.apply()
    #expect(model.needsAppManagement)
    #expect(Queued(model) == queued)
}

@Test @MainActor func aTickStaysWhenACheckFindsThePermissionMissing() async {
    let (model, engine) = await loaded()
    model.setSelected(true, preview, in: .wine)
    let queued = Queued(model)
    // Another window's Apply was refused: this one learns it from the disk.
    let other = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await other.refresh()
    await applyToCrossOver(other)
    await model.checkAgain()
    #expect(model.needsAppManagement)
    #expect(Queued(model) == queued)
}

@Test @MainActor func applyWaitsForTheHeldRowBesideAFreeOne() async throws {
    let (model, engine) = await loaded()
    // Wine's section comes first: its free row is looked at before the
    // held DXMT row.
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .dxmt)
    #expect(model.isSelected(preview, in: .dxmt))
    let other = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await other.refresh()
    await applyToCrossOver(other)
    await model.checkAgain()
    let held = try #require(model.runners.first { $0.path == preview })
    #expect(model.applyBlockedReason == PreviewEngine.needsAppManagement(held))
}

@Test @MainActor func picksStayQueuedAfterARefusal() async throws {
    let (model, _) = await loaded()
    try await pickOnCrossOver(model)
    let queued = Queued(model)
    await model.apply()
    #expect(model.needsAppManagement)
    #expect(Queued(model) == queued)
}

@Test @MainActor func picksSurviveTheReturnFromSettings() async throws {
    let (model, engine) = await loaded()
    try await pickOnCrossOver(model)
    let queued = Queued(model)
    await model.apply()
    model.openAppManagementSettings()
    await engine.grantAppManagement()
    await model.becameActive()
    #expect(!model.needsAppManagement)
    #expect(Queued(model) == queued)
    #expect(model.applyBlockedReason == nil)
    await model.apply()
    #expect(model.results[ResultKey(.wine, preview)] == .done)
    #expect(model.results[ResultKey(.dxmt, preview)] == .done)
    let patched = try #require(model.runners.first { $0.path == preview })
    #expect(patched.card == .rtx4090)
    #expect(patched.dxmtHasD3D12 == true)
}

@Test @MainActor func aRowThatChangedInTheSameRunReadsTheDisk() async throws {
    let (model, _) = await loaded()
    model.setSelected(true, preview, in: .wine)
    model.setSelected(true, zzz, in: .wine)
    await model.apply()
    #expect(model.results[ResultKey(.wine, zzz)] == .done)
    #expect(model.isSelected(preview, in: .wine))
    #expect(!model.isSelected(zzz, in: .wine))
    let changed = try #require(model.runners.first { $0.path == zzz })
    #expect(changed.wine == .patched)
}

// MARK: - Granting it

@Test @MainActor func openSettingsOpensTheExactPane() async {
    let settings = RecordingSettings()
    let (model, _) = await loaded(settings: settings)
    await applyToCrossOver(model)
    model.openAppManagementSettings()
    #expect(settings.opened == [.appManagement])
    #expect(model.log.last?.text == "Opened System Settings › Privacy & Security › App Management.")
}

@Test @MainActor func comingBackFromSettingsChecksAgain() async {
    let (model, engine) = await loaded()
    await applyToCrossOver(model)
    model.openAppManagementSettings()
    await engine.grantAppManagement()
    await model.becameActive()
    #expect(!model.needsAppManagement)
}

/// macOS's own notification has a Manage button that opens the pane, and
/// System Settings can be opened by hand: neither goes through Cuvee.
@Test @MainActor func comingBackAfterTurningItOnElsewhereChecksAgain() async {
    let (model, engine) = await loaded()
    await applyToCrossOver(model)
    await engine.grantAppManagement()
    await model.becameActive()
    #expect(!model.needsAppManagement)
    // What the refused run said of each row was true then.
    #expect(model.results.isEmpty)
    #expect(model.run == .idle)
    await applyToCrossOver(model)
    #expect(model.results[ResultKey(.wine, preview)] == .done)
}

/// The sample's engine, counting how often runners are listed: every check
/// of the disk lists them, so the count tells whether one ran.
private final class CountedListing: PatchEngine, Sendable {
    let inner: PreviewEngine
    let listings = Mutex(0)

    init(_ inner: PreviewEngine) { self.inner = inner }

    func listRunners() async throws -> [Runner] {
        listings.withLock { $0 += 1 }
        return try await inner.listRunners()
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

@MainActor
private func counted(
    deniesAppManagement: Bool = true, stepDelay: Duration = .zero
) async -> (AppModel, PreviewEngine, CountedListing) {
    let engine = PreviewEngine(scenario: .typical, stepDelay: stepDelay, deniesAppManagement: deniesAppManagement)
    let listing = CountedListing(engine)
    let model = AppModel(engine: listing, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return (model, engine, listing)
}

/// Lets the model's tasks run until `condition` holds, waiting at most
/// `limit` in all.
@MainActor
private func eventually(within limit: Duration = .seconds(10), _ condition: () -> Bool) async -> Bool {
    let end = ContinuousClock.now + limit
    while ContinuousClock.now < end {
        if condition() { return true }
        try? await Task.sleep(for: .milliseconds(2))
    }
    return condition()
}

@Test @MainActor func comingBackWithoutNeedingItChecksNothing() async {
    let (model, _, listing) = await counted(deniesAppManagement: false)
    let before = listing.listings.withLock { $0 }
    await model.becameActive()
    #expect(listing.listings.withLock { $0 } == before)
}

@Test @MainActor func comingBackStillWithoutItLeavesTheWindowAsItWas() async throws {
    let (model, _, listing) = await counted()
    await applyToCrossOver(model)
    let runner = try #require(model.runners.first { $0.path == preview })
    let notes = model.notes(of: runner)
    let results = model.results
    let run = model.run
    let before = listing.listings.withLock { $0 }
    // Whether Cuvee's own button opened the pane or not.
    model.openAppManagementSettings()
    await model.becameActive()
    await model.becameActive()
    #expect(listing.listings.withLock { $0 } == before + 2)
    #expect(model.needsAppManagement)
    #expect(model.notes(of: try #require(model.runners.first { $0.path == preview })) == notes)
    #expect(model.results == results)
    #expect(model.run == run)
}

@Test @MainActor func comingBackDuringARunChecksNothing() async {
    let (model, _, listing) = await counted(stepDelay: .milliseconds(200))
    await applyToCrossOver(model)
    #expect(model.needsAppManagement)
    // The refused tick stays queued and holds Apply; Yaagl's bundle is not
    // another app's, so its run goes, step by step.
    model.setSelected(false, preview, in: .wine)
    model.setSelected(true, zzz, in: .wine)
    let applying = Task { await model.apply() }
    #expect(await eventually { model.run.isRunning })
    let before = listing.listings.withLock { $0 }
    await model.becameActive()
    #expect(listing.listings.withLock { $0 } == before)
    await applying.value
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
