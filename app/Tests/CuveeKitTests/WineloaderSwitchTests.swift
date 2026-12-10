import Foundation
import Testing

@testable import CuveeKit

// The switch that hides WINELOADER: what the disk holds until a change is
// queued, on only when every file hides it, its own job, and Restore
// Originals covering it.

private let preview = Sample.crossOverPreview

/// The sample engine with CrossOver Preview's WINELOADER files as the test
/// sets them, until a job changes them, and its blockers.
private struct Hiding: PatchEngine {
    let inner: PreviewEngine
    let state: PatchState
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
        runner.blockers = blockers
        return runner
    }
}

@MainActor
private func loaded(_ state: PatchState, blockers: [Blocker] = []) async -> AppModel {
    let engine = Hiding(inner: PreviewEngine(scenario: .typical, stepDelay: .zero), state: state, blockers: blockers)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor
private func runner(_ model: AppModel, _ path: URL = preview) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

@MainActor
private func wineloaderJobs(_ model: AppModel) -> [Job] {
    model.plannedJobs().filter { AppModel.section(of: $0) == .wineloader }
}

@Test(arguments: [
    (PatchState.patched, true),
    (.original, false),
    (.partlyPatched, false),
    (.patchedUnsigned, false),
])
@MainActor func theSwitchReadsOnOnlyWhenEveryFileHidesIt(_ state: PatchState, _ on: Bool) async throws {
    let model = await loaded(state)
    #expect(model.wineloaderShown(for: try runner(model)) == on)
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
    model.setWineloaderShown(hides, for: crossOver)
    #expect(model.wineloaderShown(for: crossOver) == hides)
    #expect(model.isSelected(preview, in: .wineloader))
    #expect(wineloaderJobs(model) == [.setWineloaderHidden(runner: preview, hidden: hides)])
    #expect(model.queuedNote(of: preview, in: .wineloader) == queued)
    model.setWineloaderShown(!hides, for: crossOver)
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
    #expect(model.wineloaderHint(for: crossOver) == reason)
    model.setWineloaderShown(true, for: crossOver)
    #expect(!model.wineloaderShown(for: crossOver))
    #expect(wineloaderJobs(model).isEmpty)
}

@Test @MainActor func aRunningCrossOverHoldsTheSwitchWithItsReason() async throws {
    let running = Blocker(.running, "CrossOver Preview is running. Quit it and try again.")
    let model = await loaded(.original, blockers: [running])
    let crossOver = try runner(model)
    #expect(model.wineloaderHint(for: crossOver) == running.message)
    model.setWineloaderShown(true, for: crossOver)
    #expect(wineloaderJobs(model).isEmpty)
}

@Test @MainActor func yaaglHasNoSwitch() async throws {
    let model = await loaded(.original)
    let yaagl = try runner(model, Sample.yaagl)
    #expect(!model.runners(in: .wineloader).contains { $0.path == Sample.yaagl })
    #expect(!model.sections(of: yaagl).contains(.wineloader))
    #expect(model.eligibility(of: yaagl, in: .wineloader) == .unavailable(AppModel.wineloaderCrossOverOnly))
    model.setWineloaderShown(true, for: yaagl)
    #expect(wineloaderJobs(model).isEmpty)
}

@Test @MainActor func itsRowComesRightBelowGPUIdentityAndRestoreOriginalsCountsIt() async throws {
    let model = await loaded(.patched)
    let crossOver = try runner(model)
    #expect(model.sections(of: crossOver).contains(.wineloader))
    #expect(model.componentRows(of: crossOver) == [.wine, .wineloader, .gptk, .dxmt])
    #expect(model.hasRestore(runner: crossOver, in: .wineloader))
    #expect(model.bottles(in: .wineloader).isEmpty)
}

@Test @MainActor func applyHidesItSaysDoneAndTheSwitchFollowsTheDisk() async throws {
    let model = await loaded(.original)
    model.setWineloaderShown(true, for: try runner(model))
    await model.apply()
    #expect(model.results[ResultKey(.wineloader, preview)] == .done)
    #expect(try runner(model).wineloader == .patched)
    #expect(!model.isSelected(preview, in: .wineloader))
    #expect(model.wineloaderShown(for: try runner(model)))
    #expect(model.history.last?.jobs.map(\.title) == ["Hide WINELOADER from games"])
}

@Test(arguments: [PatchState.patched, .partlyPatched, .patchedUnsigned])
@MainActor func restoreOriginalsShowsItAgain(_ state: PatchState) async throws {
    let model = await loaded(state)
    await model.restoreAll(of: try runner(model))
    #expect(model.results[ResultKey(.wineloader, preview)] == .done)
    #expect(model.history.last?.jobs.map(\.title).contains("Show WINELOADER to games") == true)
    #expect(try runner(model).wineloader == .original)
    #expect(!model.wineloaderShown(for: try runner(model)))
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
    model.setWineloaderShown(hides, for: try runner(model))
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
