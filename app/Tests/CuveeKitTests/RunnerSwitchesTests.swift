import Foundation
import Testing

@testable import CuveeKit

// The Game compatibility switches, which hide WINELOADER and start launcher
// apps with the bottle's variables: what the disk holds until a change is
// queued, on only when the patch is whole, each its own job, neither
// touching the other, and Restore Originals covering both.

private let preview = Sample.crossOverPreview

/// The sample engine with CrossOver Preview's WINELOADER files and launcher
/// as the test sets them, until a job changes them, and its blockers.
private struct Hiding: PatchEngine {
    let inner: PreviewEngine
    let state: PatchState
    var launcherEnv: PatchState = .original
    var blockers: [Blocker] = []

    func listRunners() async throws -> [Runner] {
        try await inner.listRunners().map(changed)
    }
    func inspectRunner(at url: URL) async throws -> Runner { changed(try await inner.inspectRunner(at: url)) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { inner.run(job) }

    private func changed(_ runner: Runner) -> Runner {
        guard runner.path == preview else { return runner }
        var runner = runner
        // The sample has no such files; a job's change wins over the test's.
        if runner.wineloader == nil { runner.wineloader = state }
        if runner.launcherEnv == nil { runner.launcherEnv = launcherEnv }
        runner.blockers = blockers
        return runner
    }
}

@MainActor
private func loaded(
    _ state: PatchState, launcherEnv: PatchState = .original, blockers: [Blocker] = []
) async -> AppModel {
    let engine = Hiding(
        inner: PreviewEngine(scenario: .typical, stepDelay: .zero), state: state, launcherEnv: launcherEnv,
        blockers: blockers)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor
private func runner(_ model: AppModel, _ path: URL = preview) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

@MainActor
private func wineloaderJobs(_ model: AppModel) -> [Job] { switchJobs(model, .wineloader) }

@MainActor
private func switchJobs(_ model: AppModel, _ section: PatchSection) -> [Job] {
    model.plannedJobs().filter { AppModel.section(of: $0) == section }
}

/// Loads the sample with `state` in `section`'s patch, the other's as
/// CrossOver ships it.
@MainActor
private func loaded(_ section: PatchSection, _ state: PatchState, blockers: [Blocker] = []) async -> AppModel {
    section == .launcherEnv
        ? await loaded(.original, launcherEnv: state, blockers: blockers)
        : await loaded(state, blockers: blockers)
}

/// The other switch than `section`.
private func other(_ section: PatchSection) -> PatchSection {
    section == .launcherEnv ? .wineloader : .launcherEnv
}

@Test(arguments: [
    (PatchState.patched, true),
    (.original, false),
    (.partlyPatched, false),
    (.patchedUnsigned, false),
])
@MainActor func theSwitchReadsOnOnlyWhenEveryFileHidesIt(_ state: PatchState, _ on: Bool) async throws {
    let model = await loaded(state)
    #expect(model.switchShown(.wineloader, for: try runner(model)) == on)
    #expect(wineloaderJobs(model).isEmpty)
}

@Test(arguments: [
    (PatchState.original, true, "Queued to hide WINELOADER from games."),
    (.partlyPatched, true, "Queued to hide WINELOADER from games in every file."),
    (.patchedUnsigned, true, "Queued to hide WINELOADER from games in every file."),
    (.patched, false, "Queued to show WINELOADER to games again, putting back CrossOver's own files."),
])
@MainActor func turningTheSwitchQueuesItsChangeAndTurningItBackDropsIt(
    _ state: PatchState, _ hides: Bool, _ queued: String
) async throws {
    let model = await loaded(state)
    let crossOver = try runner(model)
    model.setSwitchShown(hides, .wineloader, for: crossOver)
    #expect(model.switchShown(.wineloader, for: crossOver) == hides)
    #expect(model.isSelected(preview, in: .wineloader))
    #expect(wineloaderJobs(model) == [.setWineloaderHidden(runner: preview, hidden: hides)])
    #expect(model.queuedNote(of: preview, in: .wineloader) == queued)
    model.setSwitchShown(!hides, .wineloader, for: crossOver)
    #expect(!model.isSelected(preview, in: .wineloader))
    #expect(wineloaderJobs(model).isEmpty)
    #expect(model.queuedNote(of: preview, in: .wineloader) == nil)
}

@Test(arguments: [
    (
        PatchState.unsupported(reason: "ntdll.so (x86_64): not found in the file"),
        "ntdll.so (x86_64): not found in the file"
    ),
    (.missing, "Its ntdll.so and launcher were not found."),
])
@MainActor func aBuildTheEngineDoesNotKnowCannotBeTurned(_ state: PatchState, _ reason: String) async throws {
    let model = await loaded(state)
    let crossOver = try runner(model)
    #expect(model.switchHint(.wineloader, for: crossOver) == reason)
    model.setSwitchShown(true, .wineloader, for: crossOver)
    #expect(!model.switchShown(.wineloader, for: crossOver))
    #expect(wineloaderJobs(model).isEmpty)
}

@Test @MainActor func aRunningCrossOverHoldsTheSwitchWithItsReason() async throws {
    let running = Blocker(.running, "CrossOver Preview is running. Quit it and try again.")
    let model = await loaded(.original, blockers: [running])
    let crossOver = try runner(model)
    #expect(model.switchHint(.wineloader, for: crossOver) == running.message)
    model.setSwitchShown(true, .wineloader, for: crossOver)
    #expect(wineloaderJobs(model).isEmpty)
}

@Test @MainActor func yaaglHasNoSwitch() async throws {
    let model = await loaded(.original)
    let yaagl = try runner(model, Sample.yaagl)
    #expect(!model.runners(in: .wineloader).contains { $0.path == Sample.yaagl })
    #expect(!model.sections(of: yaagl).contains(.wineloader))
    #expect(model.eligibility(of: yaagl, in: .wineloader) == .unavailable(AppModel.wineloaderCrossOverOnly))
    model.setSwitchShown(true, .wineloader, for: yaagl)
    #expect(wineloaderJobs(model).isEmpty)
}

@Test(arguments: [
    (PatchState.original, true, "Queued to start launcher apps with the bottle's variables."),
    (.patchedEarlierIdentity, true, "Queued to start launcher apps with the bottle's variables."),
    (.patched, false, "Queued to start launcher apps as CrossOver ships them, putting back its own launcher."),
])
@MainActor func turningTheLauncherSwitchQueuesItsChangeAndTurningItBackDropsIt(
    _ state: PatchState, _ on: Bool, _ queued: String
) async throws {
    let model = await loaded(.launcherEnv, state)
    let crossOver = try runner(model)
    #expect(model.switchShown(.launcherEnv, for: crossOver) == !on)
    model.setSwitchShown(on, .launcherEnv, for: crossOver)
    #expect(model.switchShown(.launcherEnv, for: crossOver) == on)
    #expect(switchJobs(model, .launcherEnv) == [.setLauncherEnv(runner: preview, on: on)])
    #expect(model.queuedNote(of: preview, in: .launcherEnv) == queued)
    model.setSwitchShown(!on, .launcherEnv, for: crossOver)
    #expect(switchJobs(model, .launcherEnv).isEmpty)
    #expect(model.queuedNote(of: preview, in: .launcherEnv) == nil)
}

@Test(arguments: [
    (
        PatchState.unsupported(reason: "bin/wine: the line it goes after was not found"),
        "bin/wine: the line it goes after was not found"
    ),
    (.missing, "Its launcher, bin/wine, was not found."),
])
@MainActor func aLauncherTheEngineDoesNotKnowCannotBeTurned(_ state: PatchState, _ reason: String) async throws {
    let model = await loaded(.launcherEnv, state)
    let crossOver = try runner(model)
    #expect(model.switchHint(.launcherEnv, for: crossOver) == reason)
    model.setSwitchShown(true, .launcherEnv, for: crossOver)
    #expect(!model.switchShown(.launcherEnv, for: crossOver))
    #expect(switchJobs(model, .launcherEnv).isEmpty)
    // The other switch still turns.
    #expect(model.switchHint(.wineloader, for: crossOver) == nil)
    model.setSwitchShown(true, .wineloader, for: crossOver)
    #expect(wineloaderJobs(model) == [.setWineloaderHidden(runner: preview, hidden: true)])
}

@Test @MainActor func aRunningCrossOverHoldsTheLauncherSwitchToo() async throws {
    let running = Blocker(.running, "CrossOver Preview is running. Quit it and try again.")
    let model = await loaded(.launcherEnv, .original, blockers: [running])
    let crossOver = try runner(model)
    #expect(model.switchHint(.launcherEnv, for: crossOver) == running.message)
    model.setSwitchShown(true, .launcherEnv, for: crossOver)
    #expect(switchJobs(model, .launcherEnv).isEmpty)
}

@Test @MainActor func yaaglHasNoLauncherSwitch() async throws {
    let model = await loaded(.original)
    let yaagl = try runner(model, Sample.yaagl)
    #expect(!model.runners(in: .launcherEnv).contains { $0.path == Sample.yaagl })
    #expect(model.switchState(.launcherEnv, of: yaagl) == nil)
    #expect(model.eligibility(of: yaagl, in: .launcherEnv) == .unavailable(AppModel.launcherEnvCrossOverOnly))
    model.setSwitchShown(true, .launcherEnv, for: yaagl)
    #expect(switchJobs(model, .launcherEnv).isEmpty)
}

@Test(arguments: [PatchSection.wineloader, .launcherEnv])
@MainActor func eachSwitchQueuesOnlyItsOwnJob(_ section: PatchSection) async throws {
    let model = await loaded(.original)
    model.setSwitchShown(true, section, for: try runner(model))
    #expect(switchJobs(model, section).count == 1)
    #expect(switchJobs(model, other(section)).isEmpty)
    #expect(!model.switchShown(other(section), for: try runner(model)))
    #expect(model.queuedNote(of: preview, in: other(section)) == nil)
}

@Test @MainActor func bothSwitchesQueueTogetherAndApplySaysDoneOnEach() async throws {
    let model = await loaded(.original)
    model.setSwitchShown(true, .wineloader, for: try runner(model))
    model.setSwitchShown(true, .launcherEnv, for: try runner(model))
    #expect(
        model.plannedJobs().filter { AppModel.switchSections.contains(AppModel.section(of: $0)) } == [
            .setWineloaderHidden(runner: preview, hidden: true), .setLauncherEnv(runner: preview, on: true),
        ])
    #expect(model.queuedNote(of: preview, in: .wineloader) != nil)
    #expect(model.queuedNote(of: preview, in: .launcherEnv) != nil)
    await model.apply()
    #expect(model.results[ResultKey(.wineloader, preview)] == .done)
    #expect(model.results[ResultKey(.launcherEnv, preview)] == .done)
    #expect(try runner(model).wineloader == .patched)
    #expect(try runner(model).launcherEnv == .patched)
}

@Test(arguments: [PatchSection.wineloader, .launcherEnv])
@MainActor func applySaysDoneOnlyOnTheSwitchThatChanged(_ section: PatchSection) async throws {
    let model = await loaded(.original)
    model.setSwitchShown(true, section, for: try runner(model))
    await model.apply()
    #expect(model.results[ResultKey(section, preview)] == .done)
    #expect(model.results[ResultKey(other(section), preview)] == nil)
    #expect(model.switchShown(section, for: try runner(model)))
    #expect(!model.switchShown(other(section), for: try runner(model)))
}

@Test(arguments: [PatchSection.wineloader, .launcherEnv])
@MainActor func turningOneOffLeavesTheOtherOn(_ section: PatchSection) async throws {
    let model = await loaded(.patched, launcherEnv: .patched)
    model.setSwitchShown(false, section, for: try runner(model))
    await model.apply()
    #expect(model.switchState(section, of: try runner(model)) == .original)
    #expect(model.switchState(other(section), of: try runner(model)) == .patched)
    #expect(model.results[ResultKey(other(section), preview)] == nil)
}

@Test @MainActor func applyStartsLauncherAppsWithVariablesAndSaysSo() async throws {
    let model = await loaded(.original)
    model.setSwitchShown(true, .launcherEnv, for: try runner(model))
    await model.apply()
    #expect(model.history.last?.jobs.map(\.title) == ["Start launcher apps with the bottle's variables"])
    #expect(!model.isSelected(preview, in: .launcherEnv))
}

@Test @MainActor func restoreOriginalsPutsBackBothAndLeavesAnUnchangedOneAlone() async throws {
    let model = await loaded(.original, launcherEnv: .patched)
    let crossOver = try runner(model)
    #expect(model.hasRestore(runner: crossOver, in: .launcherEnv))
    #expect(!model.hasRestore(runner: crossOver, in: .wineloader))
    await model.restoreAll(of: crossOver)
    #expect(model.results[ResultKey(.launcherEnv, preview)] == .done)
    #expect(model.results[ResultKey(.wineloader, preview)] == nil)
    #expect(model.history.last?.jobs.map(\.title).contains("Start launcher apps as CrossOver ships them") == true)
    #expect(try runner(model).launcherEnv == .original)
}

@Test(arguments: [true, false])
@MainActor func theReviewSaysWhatTheLauncherSwitchChanges(_ on: Bool) async throws {
    let model = await loaded(.launcherEnv, on ? .original : .patched)
    model.setSwitchShown(on, .launcherEnv, for: try runner(model))
    let item = try #require(model.reviewItems.first { $0.key == ResultKey(.launcherEnv, preview) })
    #expect(item.title == "Start launcher apps with the bottle's variables")
    #expect(item.does == (on ? AppModel.launcherEnvAdds : AppModel.launcherEnvTakesOut))
    #expect(item.replaces == (on ? AppModel.launcherEnvChanges : AppModel.launcherEnvPutsBack))
    #expect((item.keeps != nil) == on)
}

@Test @MainActor func turningLauncherAppsBackIsARestore() {
    #expect(AppModel.isRestore(.setLauncherEnv(runner: preview, on: false)))
    #expect(!AppModel.isRestore(.setLauncherEnv(runner: preview, on: true)))
    #expect(AppModel.section(of: .setLauncherEnv(runner: preview, on: true)) == .launcherEnv)
    #expect(Job.setLauncherEnv(runner: preview, on: true).targets == [preview])
    #expect(Job.setLauncherEnv(runner: preview, on: true).bottles.isEmpty)
    #expect(Job.setLauncherEnv(runner: preview, on: true).card(for: preview) == .default)
}

@Test @MainActor func itsRowComesRightBelowGPUIdentityAndRestoreOriginalsCountsIt() async throws {
    let model = await loaded(.patched)
    let crossOver = try runner(model)
    #expect(model.sections(of: crossOver).contains(.wineloader))
    #expect(model.componentRows(of: crossOver) == [.wine, .wineloader, .gptk, .dxmt])
    #expect(model.hasRestore(runner: crossOver, in: .wineloader))
    #expect(model.bottles(in: .wineloader).isEmpty)
    #expect(model.bottles(in: .launcherEnv).isEmpty)
    #expect(model.sections(of: crossOver).contains(.launcherEnv))
}

@Test @MainActor func applyHidesItSaysDoneAndTheSwitchFollowsTheDisk() async throws {
    let model = await loaded(.original)
    model.setSwitchShown(true, .wineloader, for: try runner(model))
    await model.apply()
    #expect(model.results[ResultKey(.wineloader, preview)] == .done)
    #expect(try runner(model).wineloader == .patched)
    #expect(!model.isSelected(preview, in: .wineloader))
    #expect(model.switchShown(.wineloader, for: try runner(model)))
    #expect(model.history.last?.jobs.map(\.title) == ["Hide WINELOADER from games"])
}

@Test(arguments: [PatchState.patched, .partlyPatched, .patchedUnsigned])
@MainActor func restoreOriginalsShowsItAgain(_ state: PatchState) async throws {
    let model = await loaded(state)
    await model.restoreAll(of: try runner(model))
    #expect(model.results[ResultKey(.wineloader, preview)] == .done)
    #expect(model.history.last?.jobs.map(\.title).contains("Show WINELOADER to games") == true)
    #expect(try runner(model).wineloader == .original)
    #expect(!model.switchShown(.wineloader, for: try runner(model)))
}

@Test @MainActor func restoreOriginalsLeavesAnUnchangedOneAlone() async throws {
    let model = await loaded(.original)
    let crossOver = try runner(model)
    #expect(!model.hasRestore(runner: crossOver, in: .wineloader))
    await model.restoreAll(of: crossOver)
    #expect(model.results[ResultKey(.wineloader, preview)] == nil)
}

@Test(arguments: [
    (PatchState.original, ReviewItems.hides),
    (.patched, ReviewItems.shows),
])
@MainActor func theReviewSaysWhatTheSwitchChanges(_ state: PatchState, _ hides: Bool) async throws {
    let model = await loaded(state)
    model.setSwitchShown(hides, .wineloader, for: try runner(model))
    let item = try #require(model.reviewItems.first { $0.key == ResultKey(.wineloader, preview) })
    #expect(item.title == "Hide WINELOADER from games")
    #expect(item.target == "CrossOver Preview")
    #expect(item.does == (hides ? AppModel.wineloaderHides : AppModel.wineloaderShows))
    #expect(item.replaces == (hides ? AppModel.wineloaderReplaces : AppModel.wineloaderPutsBack))
    #expect((item.keeps != nil) == hides)
}

@Test @MainActor func showingItIsARestoreAndHidingItIsNot() {
    #expect(AppModel.isRestore(.setWineloaderHidden(runner: preview, hidden: false)))
    #expect(!AppModel.isRestore(.setWineloaderHidden(runner: preview, hidden: true)))
    #expect(AppModel.section(of: .setWineloaderHidden(runner: preview, hidden: true)) == .wineloader)
    #expect(Job.setWineloaderHidden(runner: preview, hidden: true).targets == [preview])
}

/// Names for the review test's two cases, which read better than a bare
/// Bool in the test's arguments.
private enum ReviewItems {
    static let hides = true
    static let shows = false
}

@Test @MainActor func aLauncherAnEarlierVersionPatchedCountsForRestoreOriginals() async throws {
    let model = await loaded(.launcherEnv, .patchedEarlierIdentity)
    #expect(model.hasRestore(runner: try runner(model), in: .launcherEnv))
}

@Test(arguments: [
    (PatchState.patchedEarlierIdentity, "Earlier version" as String?),
    (.patched, nil),
    (.original, nil),
    (.partlyPatched, nil),
    (.patchedUnsigned, nil),
    (.missing, nil),
    (.unsupported(reason: "bin/wine: not found"), nil),
])
func aSwitchAnEarlierVersionPatchedSaysSoAndTheRestSayWhatWinesWould(_ state: PatchState, _ words: String?) {
    #expect(AppModel.switchBadgeWords(state) == words)
}
