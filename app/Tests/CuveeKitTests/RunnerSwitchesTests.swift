import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// The Fixes and features switches, which hide WINELOADER, start launcher
// apps with the bottle's variables, fill in the CPU features Rosetta lacks,
// fix in-game videos, keep more compiled shaders, fix ray tracing crashes
// and turn on multi frame generation: what the disk holds until a change is queued, on only when the
// patch is whole, each its own job, none touching another, and Restore
// Originals covering all. The shader cache's sizes are in
// ShaderCacheSwitchTests.swift, the bottles ray tracing's fix reaches in
// RayTracingSwitchTests.swift, and frame generation's wait on ray tracing in
// FrameGenerationSwitchTests.swift.

private let preview = Sample.crossOverPreview

/// The sample engine with CrossOver Preview's WINELOADER files, launcher,
/// ntdll.so load command, video decoder, shader cache, ray tracing fix and
/// frame generation line as
/// the test sets them, until a job changes them, and its blockers.
private struct Hiding: PatchEngine {
    let inner: PreviewEngine
    let state: PatchState
    var launcherEnv: PatchState = .original
    var cpuFeatures: PatchState = .original
    var videoDecoder: PatchState = .original
    var videoDecoderParts: [WinePart] = []
    var unknownSwitchFiles: [WinePart] = []
    var shaderCache = ShaderCache(state: .original)
    var rayTracing = RayTracing(state: .original)
    var frameGeneration = FrameGeneration(state: .original)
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
        if runner.cpuFeatures == nil { runner.cpuFeatures = cpuFeatures }
        if runner.videoDecoder == nil { runner.videoDecoder = videoDecoder }
        runner.videoDecoderParts = videoDecoderParts
        runner.unknownSwitchFiles = unknownSwitchFiles
        if runner.shaderCache == nil { runner.shaderCache = shaderCache }
        if runner.rayTracing == nil { runner.rayTracing = rayTracing }
        if runner.frameGeneration == nil { runner.frameGeneration = frameGeneration }
        runner.blockers = blockers
        return runner
    }
}

@MainActor
private func loaded(
    _ state: PatchState, launcherEnv: PatchState = .original, cpuFeatures: PatchState = .original,
    videoDecoder: PatchState = .original, videoDecoderParts: [WinePart] = [],
    shaderCache: ShaderCache = ShaderCache(state: .original), rayTracing: PatchState = .original,
    frameGeneration: PatchState = .original, blockers: [Blocker] = []
) async -> AppModel {
    let engine = Hiding(
        inner: PreviewEngine(scenario: .typical, stepDelay: .zero), state: state, launcherEnv: launcherEnv,
        cpuFeatures: cpuFeatures, videoDecoder: videoDecoder, videoDecoderParts: videoDecoderParts,
        shaderCache: shaderCache, rayTracing: RayTracing(state: rayTracing),
        frameGeneration: FrameGeneration(state: frameGeneration), blockers: blockers)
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

/// Loads the sample with `state` in `section`'s patch, the others' as
/// CrossOver ships them.
@MainActor
private func loaded(_ section: PatchSection, _ state: PatchState, blockers: [Blocker] = []) async -> AppModel {
    switch section {
    case .launcherEnv: await loaded(.original, launcherEnv: state, blockers: blockers)
    case .cpuFeatures: await loaded(.original, cpuFeatures: state, blockers: blockers)
    case .videoDecoder: await loaded(.original, videoDecoder: state, blockers: blockers)
    case .shaderCache:
        await loaded(
            .original, shaderCache: ShaderCache(state: state, size: state == .patched ? .standard : nil),
            blockers: blockers)
    case .rayTracing: await loaded(.original, rayTracing: state, blockers: blockers)
    case .frameGeneration, .framePacing: await loaded(.original, frameGeneration: state, blockers: blockers)
    case .wineloader, .wine, .gptk, .dxmt: await loaded(state, blockers: blockers)
    }
}

/// The switches that each patch a file of their own, on to write it. The
/// pacing switch under multi frame generation, on by default and off to
/// write its line, has tests of its own in FrameGenerationSwitchTests.swift.
private let patchSwitches = AppModel.switchSections.filter { $0 != .framePacing }

/// Every switch but `section`.
private func others(_ section: PatchSection) -> [PatchSection] {
    patchSwitches.filter { $0 != section }
}

@Test(arguments: [
    (PatchState.patched, true),
    (.original, false),
    (.partlyPatched, true),
    (.patchedUnsigned, true),
])
@MainActor func theSwitchReadsOnWhileAnyFileHidesIt(_ state: PatchState, _ on: Bool) async throws {
    let model = await loaded(state)
    #expect(model.switchShown(.wineloader, for: try runner(model)) == on)
    #expect(wineloaderJobs(model).isEmpty)
}

@Test(arguments: [
    (PatchState.original, true, "Queued to hide WINELOADER from games."),
    (.partlyPatched, false, "Queued to show WINELOADER to games again, putting back CrossOver's own files."),
    (.patchedUnsigned, false, "Queued to show WINELOADER to games again, putting back CrossOver's own files."),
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
        PatchState.unsupported(reason: "ntdll.so (x86_64): not supported yet, left as shipped."),
        "ntdll.so (x86_64): not supported yet, left as shipped."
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
    (
        .patchedEarlierIdentity, false,
        "Queued to start launcher apps as CrossOver ships them, putting back its own launcher."
    ),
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
        PatchState.unsupported(reason: "bin/wine: not supported yet, left as shipped."),
        "bin/wine: not supported yet, left as shipped."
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

@Test(arguments: patchSwitches)
@MainActor func eachSwitchQueuesOnlyItsOwnJob(_ section: PatchSection) async throws {
    let model = await loaded(.original)
    model.setSwitchShown(true, section, for: try runner(model))
    #expect(switchJobs(model, section).count == 1)
    for other in others(section) {
        #expect(switchJobs(model, other).isEmpty)
        #expect(!model.switchShown(other, for: try runner(model)))
        #expect(model.queuedNote(of: preview, in: other) == nil)
    }
}

@Test @MainActor func everySwitchQueuesTogetherAndApplySaysDoneOnEach() async throws {
    let model = await loaded(.original)
    for section in patchSwitches { model.setSwitchShown(true, section, for: try runner(model)) }
    #expect(
        model.plannedJobs().filter { AppModel.switchSections.contains(AppModel.section(of: $0)) } == [
            .setWineloaderHidden(runner: preview, hidden: true), .setLauncherEnv(runner: preview, on: true),
            .setCPUFeatures(runner: preview, on: true), .setVideoDecoder(runner: preview, on: true),
            .setShaderCache(runner: preview, size: .standard), .setRayTracing(runner: preview, on: true),
            .setFrameGeneration(runner: preview, on: true),
        ])
    await model.apply()
    for section in patchSwitches {
        #expect(model.results[ResultKey(section, preview)] == .done)
        #expect(model.switchState(section, of: try runner(model)) == .patched)
    }
}

@Test(arguments: patchSwitches)
@MainActor func applySaysDoneOnlyOnTheSwitchThatChanged(_ section: PatchSection) async throws {
    let model = await loaded(.original)
    model.setSwitchShown(true, section, for: try runner(model))
    await model.apply()
    #expect(model.results[ResultKey(section, preview)] == .done)
    #expect(model.switchShown(section, for: try runner(model)))
    for other in others(section) {
        #expect(model.results[ResultKey(other, preview)] == nil)
        #expect(!model.switchShown(other, for: try runner(model)))
    }
}

@Test(arguments: patchSwitches)
@MainActor func turningOneOffLeavesTheOthersOn(_ section: PatchSection) async throws {
    let model = await loaded(
        .patched, launcherEnv: .patched, cpuFeatures: .patched, videoDecoder: .patched,
        shaderCache: ShaderCache(state: .patched, size: .standard), rayTracing: .patched,
        frameGeneration: .patched)
    model.setSwitchShown(false, section, for: try runner(model))
    await model.apply()
    #expect(model.switchState(section, of: try runner(model)) == .original)
    for other in others(section) {
        #expect(model.switchState(other, of: try runner(model)) == .patched)
        #expect(model.results[ResultKey(other, preview)] == nil)
    }
}

/// Turned off by hand or by Restore Originals, a switch's line says that
/// CrossOver's own is back.
@Test(arguments: patchSwitches, [true, false])
@MainActor func turnedOffItsLineSaysCrossOversOwnIsBack(_ section: PatchSection, _ byHand: Bool) async throws {
    let model = await loaded(section, .patched)
    if byHand {
        model.setSwitchShown(false, section, for: try runner(model))
        await model.apply()
    } else {
        await model.restore(preview, in: section)
    }
    #expect(model.rowNotes(at: ResultKey(section, preview)).first == "Off again, as CrossOver ships it.")
    model.setSwitchShown(true, section, for: try runner(model))
    await model.apply()
    #expect(model.restoredLine(at: ResultKey(section, preview)) == nil)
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

// MARK: - In place, but not whole or not this version's

/// Each state of a patch that is in place but behind, with what its button
/// says.
private let behind: [(PatchState, String)] = [
    (.patchedEarlierIdentity, "Update"), (.partlyPatched, "Finish"), (.patchedUnsigned, "Sign Again"),
]

/// Games use what is there, so the switch reads on and turns off like a
/// whole patch: it never says off over a patch still in effect.
@Test(arguments: patchSwitches, behind.map(\.0))
@MainActor func aPatchThatIsBehindReadsOnAndTurnsOff(_ section: PatchSection, _ state: PatchState) async throws {
    let model = await loaded(section, state)
    #expect(model.switchShown(section, for: try runner(model)))
    #expect(switchJobs(model, section).isEmpty)
    model.setSwitchShown(false, section, for: try runner(model))
    #expect(!model.switchShown(section, for: try runner(model)))
    #expect(switchJobs(model, section).map(AppModel.isRestore) == [true])
    await model.apply()
    #expect(model.switchState(section, of: try runner(model)) == .original)
    #expect(!model.switchShown(section, for: try runner(model)))
}

@Test(arguments: patchSwitches, behind.map(\.0))
@MainActor func turnedBackOnItDropsTheChangeAndQueuesNoUpdate(
    _ section: PatchSection, _ state: PatchState
) async throws {
    let model = await loaded(section, state)
    model.setSwitchShown(false, section, for: try runner(model))
    model.setSwitchShown(true, section, for: try runner(model))
    #expect(model.switchShown(section, for: try runner(model)))
    #expect(!model.isSelected(preview, in: section))
    #expect(model.plannedJobs().isEmpty)
}

@Test(arguments: patchSwitches, behind)
@MainActor func itsButtonQueuesPuttingItRightAndTakesThatBack(
    _ section: PatchSection, _ found: (state: PatchState, title: String)
) async throws {
    let model = await loaded(section, found.state)
    #expect(model.switchUpdate(section, for: try runner(model)) == SwitchUpdate(title: found.title, hint: nil))
    model.toggleSwitchUpdate(section, for: try runner(model))
    #expect(model.switchShown(section, for: try runner(model)))
    #expect(switchJobs(model, section).map(AppModel.isRestore) == [false])
    #expect(model.queuedNote(of: preview, in: section)?.hasPrefix("Queued to ") == true)
    #expect(model.switchUpdate(section, for: try runner(model)) == SwitchUpdate(title: "Undo", hint: nil))
    model.toggleSwitchUpdate(section, for: try runner(model))
    #expect(!model.isSelected(preview, in: section))
    #expect(model.plannedJobs().isEmpty)
    #expect(model.switchUpdate(section, for: try runner(model))?.title == found.title)
}

@Test(arguments: patchSwitches, behind.map(\.0))
@MainActor func applyPutsItRightAndTheButtonGoes(_ section: PatchSection, _ state: PatchState) async throws {
    let model = await loaded(section, state)
    model.toggleSwitchUpdate(section, for: try runner(model))
    await model.apply()
    #expect(model.switchState(section, of: try runner(model)) == .patched)
    #expect(model.switchShown(section, for: try runner(model)))
    #expect(!model.isSelected(preview, in: section))
    #expect(model.switchUpdate(section, for: try runner(model)) == nil)
}

@Test(arguments: patchSwitches, [PatchState.original, .patched, .missing, .unsupported(reason: "Why not.")])
@MainActor func aPatchThatIsWholeOrNotThereHasNoButton(_ section: PatchSection, _ state: PatchState) async throws {
    let model = await loaded(section, state)
    #expect(model.switchUpdate(section, for: try runner(model)) == nil)
    model.toggleSwitchUpdate(section, for: try runner(model))
    #expect(model.plannedJobs().isEmpty)
}

/// While it is queued off the switch itself takes that back.
@Test(arguments: patchSwitches)
@MainActor func queuedOffItHasNoButton(_ section: PatchSection) async throws {
    let model = await loaded(section, .patchedEarlierIdentity)
    model.setSwitchShown(false, section, for: try runner(model))
    #expect(model.switchUpdate(section, for: try runner(model)) == nil)
    model.setSwitchShown(true, section, for: try runner(model))
    #expect(model.switchUpdate(section, for: try runner(model))?.title == "Update")
}

/// Sliding the switch off changes a queued update into turning it off.
@Test(arguments: patchSwitches)
@MainActor func aQueuedUpdateTurnsIntoOff(_ section: PatchSection) async throws {
    let model = await loaded(section, .patchedEarlierIdentity)
    model.toggleSwitchUpdate(section, for: try runner(model))
    model.setSwitchShown(false, section, for: try runner(model))
    #expect(switchJobs(model, section).map(AppModel.isRestore) == [true])
}

@Test(arguments: patchSwitches)
@MainActor func aRunningCrossOverHoldsTheButtonWithItsReason(_ section: PatchSection) async throws {
    let running = Blocker(.running, "CrossOver Preview is running. Quit it and try again.")
    let model = await loaded(section, .patchedEarlierIdentity, blockers: [running])
    #expect(
        model.switchUpdate(section, for: try runner(model)) == SwitchUpdate(title: "Update", hint: running.message))
    // The page says it already, so the switch's line does not.
    #expect(model.switchUpdateHeld(section, for: try runner(model)) == nil)
    model.toggleSwitchUpdate(section, for: try runner(model))
    #expect(model.plannedJobs().isEmpty)
}

/// While a run is under way every button waits, one that would take a
/// queued update back too.
@Test(waitLimit) @MainActor func aRunHoldsTheButtons() async throws {
    let engine = Hiding(
        inner: PreviewEngine(scenario: .typical, stepDelay: .milliseconds(60)), state: .patchedEarlierIdentity,
        launcherEnv: .patchedEarlierIdentity, cpuFeatures: .original, videoDecoder: .original, videoDecoderParts: [],
        shaderCache: ShaderCache(state: .original), rayTracing: RayTracing(state: .original), blockers: [])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    model.toggleSwitchUpdate(.wineloader, for: try runner(model))
    let run = Task { await model.apply() }
    try await until { model.run.isRunning }
    let busy = try #require(model.busyNote)
    #expect(model.switchUpdate(.wineloader, for: try runner(model)) == SwitchUpdate(title: "Undo", hint: busy))
    #expect(model.switchUpdate(.launcherEnv, for: try runner(model)) == SwitchUpdate(title: "Update", hint: busy))
    #expect(model.switchUpdateHeld(.launcherEnv, for: try runner(model)) == nil)
    model.toggleSwitchUpdate(.launcherEnv, for: try runner(model))
    #expect(!model.isSelected(preview, in: .launcherEnv))
    model.cancelRun()
    await run.value
}

// MARK: - Fill in CPU features Rosetta lacks

/// How the CPU switch's line reads when ntdll.so has no room, as the
/// engine's reason makes it.
private let noRoom = "ntdll.so: not supported yet, left as shipped. It has no room for the library's load command."

@Test(arguments: [
    (PatchState.patched, true),
    (.original, false),
    (.partlyPatched, true),
    (.patchedUnsigned, true),
    (.patchedEarlierIdentity, true),
])
@MainActor func theCPUSwitchReadsOnWhileItsPatchIsInPlace(_ state: PatchState, _ on: Bool) async throws {
    let model = await loaded(.cpuFeatures, state)
    #expect(model.switchShown(.cpuFeatures, for: try runner(model)) == on)
    #expect(switchJobs(model, .cpuFeatures).isEmpty)
}

@Test(arguments: [
    (PatchState.original, true, "Queued to fill in the CPU features Rosetta lacks."),
    (.partlyPatched, false, "Queued to stop filling in CPU features."),
    (.patchedUnsigned, false, "Queued to stop filling in CPU features."),
    (.patchedEarlierIdentity, false, "Queued to stop filling in CPU features."),
    (.patched, false, "Queued to stop filling in CPU features."),
])
@MainActor func turningTheCPUSwitchQueuesItsChangeAndTurningItBackDropsIt(
    _ state: PatchState, _ on: Bool, _ queued: String
) async throws {
    let model = await loaded(.cpuFeatures, state)
    let crossOver = try runner(model)
    model.setSwitchShown(on, .cpuFeatures, for: crossOver)
    #expect(model.switchShown(.cpuFeatures, for: crossOver) == on)
    #expect(switchJobs(model, .cpuFeatures) == [.setCPUFeatures(runner: preview, on: on)])
    #expect(model.queuedNote(of: preview, in: .cpuFeatures) == queued)
    model.setSwitchShown(!on, .cpuFeatures, for: crossOver)
    #expect(switchJobs(model, .cpuFeatures).isEmpty)
    #expect(model.queuedNote(of: preview, in: .cpuFeatures) == nil)
}

@Test(arguments: [
    (PatchState.unsupported(reason: noRoom), noRoom),
    (.missing, "Its Intel ntdll.so was not found."),
])
@MainActor func anNtdllTheEngineCannotChangeHoldsOnlyTheCPUSwitch(_ state: PatchState, _ reason: String) async throws {
    let model = await loaded(.cpuFeatures, state)
    let crossOver = try runner(model)
    #expect(model.switchHint(.cpuFeatures, for: crossOver) == reason)
    #expect(model.eligibility(of: crossOver, in: .cpuFeatures) == .unavailable(reason))
    model.setSwitchShown(true, .cpuFeatures, for: crossOver)
    #expect(!model.switchShown(.cpuFeatures, for: crossOver))
    #expect(switchJobs(model, .cpuFeatures).isEmpty)
    for other in others(.cpuFeatures) {
        #expect(model.switchHint(other, for: crossOver) == nil)
        model.setSwitchShown(true, other, for: crossOver)
        #expect(switchJobs(model, other).count == 1)
    }
}

@Test @MainActor func aRunningCrossOverHoldsTheCPUSwitchToo() async throws {
    let running = Blocker(.running, "CrossOver Preview is running. Quit it and try again.")
    let model = await loaded(.cpuFeatures, .original, blockers: [running])
    let crossOver = try runner(model)
    #expect(model.switchHint(.cpuFeatures, for: crossOver) == running.message)
    model.setSwitchShown(true, .cpuFeatures, for: crossOver)
    #expect(switchJobs(model, .cpuFeatures).isEmpty)
}

@Test @MainActor func aQueuedCPUChangeCanBeDroppedWhileItsCrossOverRuns() async throws {
    let model = await loaded(.cpuFeatures, .original)
    model.setSwitchShown(true, .cpuFeatures, for: try runner(model))
    #expect(switchJobs(model, .cpuFeatures).count == 1)
    var held = try runner(model)
    held.blockers = [Blocker(.running, "CrossOver Preview is running. Quit it and try again.")]
    model.setSwitchShown(false, .cpuFeatures, for: held)
    #expect(switchJobs(model, .cpuFeatures).isEmpty)
}

@Test @MainActor func yaaglHasNoCPUSwitch() async throws {
    let model = await loaded(.original)
    let yaagl = try runner(model, Sample.yaagl)
    #expect(!model.runners(in: .cpuFeatures).contains { $0.path == Sample.yaagl })
    #expect(model.switchState(.cpuFeatures, of: yaagl) == nil)
    #expect(model.eligibility(of: yaagl, in: .cpuFeatures) == .unavailable(AppModel.cpuFeaturesCrossOverOnly))
    model.setSwitchShown(true, .cpuFeatures, for: yaagl)
    #expect(switchJobs(model, .cpuFeatures).isEmpty)
}

@Test @MainActor func noBottleTakesTheCPUSwitch() async throws {
    let model = await loaded(.original)
    #expect(model.bottles(in: .cpuFeatures).isEmpty)
    let bottle = try #require(model.bottles.first)
    #expect(
        model.eligibility(of: bottle, in: .cpuFeatures, on: try runner(model))
            == .unavailable(AppModel.cpuFeaturesNoBottles))
    #expect(!model.canRestore(bottle: bottle, in: .cpuFeatures))
}

@Test @MainActor func applyFillsInCPUFeaturesAndSaysSo() async throws {
    let model = await loaded(.original)
    model.setSwitchShown(true, .cpuFeatures, for: try runner(model))
    await model.apply()
    #expect(model.results[ResultKey(.cpuFeatures, preview)] == .done)
    #expect(try runner(model).cpuFeatures == .patched)
    #expect(!model.isSelected(preview, in: .cpuFeatures))
    #expect(model.switchShown(.cpuFeatures, for: try runner(model)))
    #expect(model.history.last?.jobs.map(\.title) == ["Fill in CPU features Rosetta lacks"])
}

@Test(arguments: [PatchState.patched, .partlyPatched, .patchedUnsigned, .patchedEarlierIdentity])
@MainActor func restoreOriginalsTakesOutTheCPUPatch(_ state: PatchState) async throws {
    let model = await loaded(.cpuFeatures, state)
    let crossOver = try runner(model)
    #expect(model.hasRestore(runner: crossOver, in: .cpuFeatures))
    await model.restoreAll(of: crossOver)
    #expect(model.results[ResultKey(.cpuFeatures, preview)] == .done)
    #expect(model.history.last?.jobs.map(\.title).contains("Stop filling in CPU features Rosetta lacks") == true)
    #expect(try runner(model).cpuFeatures == .original)
}

@Test(arguments: [PatchState.original, .unsupported(reason: noRoom), .missing])
@MainActor func restoreOriginalsLeavesAnUntouchedNtdllAlone(_ state: PatchState) async throws {
    let model = await loaded(.cpuFeatures, state)
    let crossOver = try runner(model)
    #expect(!model.hasRestore(runner: crossOver, in: .cpuFeatures))
    await model.restoreAll(of: crossOver)
    #expect(model.results[ResultKey(.cpuFeatures, preview)] == nil)
}

@Test(arguments: [true, false])
@MainActor func theReviewSaysWhatTheCPUSwitchChanges(_ on: Bool) async throws {
    let model = await loaded(.cpuFeatures, on ? .original : .patched)
    model.setSwitchShown(on, .cpuFeatures, for: try runner(model))
    let item = try #require(model.reviewItems.first { $0.key == ResultKey(.cpuFeatures, preview) })
    #expect(item.title == "Fill in CPU features Rosetta lacks")
    #expect(item.target == "CrossOver Preview")
    #expect(item.does == (on ? AppModel.cpuFeaturesFills : AppModel.cpuFeaturesLeaves))
    #expect(item.replaces == (on ? AppModel.cpuFeaturesChanges : AppModel.cpuFeaturesPutsBack))
    #expect((item.keeps != nil) == on)
}

@Test @MainActor func turningTheCPUSwitchOffIsARestore() {
    #expect(AppModel.isRestore(.setCPUFeatures(runner: preview, on: false)))
    #expect(!AppModel.isRestore(.setCPUFeatures(runner: preview, on: true)))
    #expect(AppModel.section(of: .setCPUFeatures(runner: preview, on: true)) == .cpuFeatures)
    #expect(Job.setCPUFeatures(runner: preview, on: true).targets == [preview])
    #expect(Job.setCPUFeatures(runner: preview, on: true).bottles.isEmpty)
    #expect(Job.setCPUFeatures(runner: preview, on: true).card(for: preview) == .default)
}

@Test @MainActor func theCPUSwitchSitsInTheFixesAndFeaturesRow() async throws {
    let model = await loaded(.original)
    let crossOver = try runner(model)
    #expect(
        AppModel.switchSections == [
            .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing,
        ])
    #expect(model.sections(of: crossOver).contains(.cpuFeatures))
    #expect(model.componentRows(of: crossOver) == [.wine, .wineloader, .gptk, .dxmt])
}

// MARK: - Fix in-game videos

private let unknownDecoder = "winegstreamer.dll (x86_64): not supported yet, left as shipped."
private let arm64Left = "winegstreamer.dll (arm64): not supported yet, left as shipped."

/// The decoder's builds as CrossOver 27 has them, the arm64 one unknown.
private func decoders(_ x86: WinePart.State, _ i386: WinePart.State) -> [WinePart] {
    [
        WinePart("winegstreamer.dll (x86_64)", x86), WinePart("winegstreamer.dll (i386)", i386),
        WinePart("winegstreamer.dll (arm64)", .unrecognised(reason: "the engine knows no build of this file")),
    ]
}

private let videoTurnsOff = "Queued to stop fixing in-game videos, putting back CrossOver's own video decoder."

@Test(arguments: [
    (PatchState.patched, true),
    (.original, false),
    (.partlyPatched, true),
    (.patchedUnsigned, true),
    (.patchedEarlierIdentity, true),
])
@MainActor func theVideoSwitchReadsOnWhileItsPatchIsInPlace(_ state: PatchState, _ on: Bool) async throws {
    let model = await loaded(.videoDecoder, state)
    #expect(model.switchShown(.videoDecoder, for: try runner(model)) == on)
    #expect(switchJobs(model, .videoDecoder).isEmpty)
}

@Test(arguments: [
    (PatchState.original, true, "Queued to fix in-game videos."),
    (.partlyPatched, false, videoTurnsOff),
    (.patchedUnsigned, false, videoTurnsOff),
    (.patchedEarlierIdentity, false, videoTurnsOff),
    (.patched, false, videoTurnsOff),
])
@MainActor func turningTheVideoSwitchQueuesItsChangeAndTurningItBackDropsIt(
    _ state: PatchState, _ on: Bool, _ queued: String
) async throws {
    let model = await loaded(.videoDecoder, state)
    let crossOver = try runner(model)
    model.setSwitchShown(on, .videoDecoder, for: crossOver)
    #expect(model.switchShown(.videoDecoder, for: crossOver) == on)
    #expect(switchJobs(model, .videoDecoder) == [.setVideoDecoder(runner: preview, on: on)])
    #expect(model.queuedNote(of: preview, in: .videoDecoder) == queued)
    model.setSwitchShown(!on, .videoDecoder, for: crossOver)
    #expect(switchJobs(model, .videoDecoder).isEmpty)
    #expect(model.queuedNote(of: preview, in: .videoDecoder) == nil)
}

@Test(arguments: [
    (PatchState.unsupported(reason: unknownDecoder), unknownDecoder),
    (.missing, "Its video decoder, winegstreamer.dll, was not found."),
])
@MainActor func aDecoderTheEngineCannotChangeHoldsOnlyTheVideoSwitch(
    _ state: PatchState, _ reason: String
) async throws {
    let model = await loaded(.videoDecoder, state)
    let crossOver = try runner(model)
    #expect(model.switchHint(.videoDecoder, for: crossOver) == reason)
    #expect(model.eligibility(of: crossOver, in: .videoDecoder) == .unavailable(reason))
    model.setSwitchShown(true, .videoDecoder, for: crossOver)
    #expect(!model.switchShown(.videoDecoder, for: crossOver))
    #expect(switchJobs(model, .videoDecoder).isEmpty)
    for other in others(.videoDecoder) {
        #expect(model.switchHint(other, for: crossOver) == nil)
        model.setSwitchShown(true, other, for: crossOver)
        #expect(switchJobs(model, other).count == 1)
    }
}

@Test(arguments: [
    (PatchState.original, decoders(.original, .original)),
    (.partlyPatched, decoders(.patched, .original)),
    (.patchedUnsigned, decoders(.patchedUnsigned, .patched)),
    (.patchedEarlierIdentity, decoders(.patchedEarlierIdentity, .patched)),
    (.patched, decoders(.patched, .patched)),
])
@MainActor func aDecoderBuildLeftAsShippedIsNamedWhileTheSwitchStillTurns(
    _ state: PatchState, _ parts: [WinePart]
) async throws {
    let model = await loaded(.original, videoDecoder: state, videoDecoderParts: parts)
    let crossOver = try runner(model)
    #expect(model.switchLeftAsShipped(.videoDecoder, of: crossOver) == [arm64Left])
    for other in others(.videoDecoder) { #expect(model.switchLeftAsShipped(other, of: crossOver).isEmpty) }
    #expect(model.switchHint(.videoDecoder, for: crossOver) == nil)
    let on = state == .original
    model.setSwitchShown(on, .videoDecoder, for: crossOver)
    #expect(switchJobs(model, .videoDecoder) == [.setVideoDecoder(runner: preview, on: on)])
}

@Test(arguments: [
    (PatchState.unsupported(reason: unknownDecoder), decoders(.unrecognised(reason: "not found"), .original)),
    (.missing, decoders(.missing, .missing)),
])
@MainActor func aVideoSwitchWithNothingToChangeNamesNoOtherBuild(
    _ state: PatchState, _ parts: [WinePart]
) async throws {
    let model = await loaded(.original, videoDecoder: state, videoDecoderParts: parts)
    #expect(model.switchLeftAsShipped(.videoDecoder, of: try runner(model)).isEmpty)
}

/// The WMV and WMA decoder's rows after the builds, as the engine reads
/// them where `in the way` is the row whose part keeps it from changing.
private func withPlugin(_ parts: [WinePart], inTheWay: Int?, _ note: String) -> [WinePart] {
    let rows = [
        WinePart("WMV and WMA decoder", .unrecognised(reason: "a file Cuvee did not write is in its place")),
        WinePart("bin/wine (WMV and WMA decoder)", .original),
    ]
    return parts
        + rows.enumerated().map { index, row in
            var row = row
            if index == inTheWay { row.note = note }
            return row
        }
}

@Test @MainActor func aDecoderPluginLeftAsItIsSaysWhyUnderTheSwitchAndNotInTheLog() async throws {
    let note = "Left as it is, as a file Cuvee did not write is in its place."
    let parts = withPlugin(decoders(.patched, .patched), inTheWay: 0, note)
    let model = await loaded(.original, videoDecoder: .patched, videoDecoderParts: parts)
    let crossOver = try runner(model)
    #expect(
        model.switchLeftAsShipped(.videoDecoder, of: crossOver) == [
            arm64Left, "WMV and WMA decoder: left as it is, as a file Cuvee did not write is in its place.",
        ])
    #expect(model.log.map(\.text).filter { $0.contains("WMV and WMA") }.isEmpty)
}

@Test @MainActor func aLauncherWithNoPlaceForTheDecoderLineSaysSoUnderTheSwitch() async throws {
    let note = "Left as it is, as the line that sets GStreamer's own plugin folder was not found."
    var parts = Array(decoders(.patched, .patched).dropLast())
    parts += [
        WinePart("WMV and WMA decoder", .original),
        WinePart(
            "bin/wine (WMV and WMA decoder)",
            .unrecognised(reason: "the line that sets GStreamer's own plugin folder was not found"), note: note),
    ]
    let model = await loaded(.original, videoDecoder: .patched, videoDecoderParts: parts)
    #expect(
        model.switchLeftAsShipped(.videoDecoder, of: try runner(model)) == [
            "bin/wine (WMV and WMA decoder): left as it is, as the line that sets GStreamer's own plugin folder was not found."
        ])
}

@Test @MainActor func everyDecoderBuildCuveeKnowsLeavesNoLine() async throws {
    let parts = Array(decoders(.patched, .patched).dropLast())
    let model = await loaded(.original, videoDecoder: .patched, videoDecoderParts: parts)
    #expect(model.switchLeftAsShipped(.videoDecoder, of: try runner(model)).isEmpty)
}

/// Once, in the engine's words, however often the disk is read.
@Test @MainActor func theLogSaysWhyAnOlderSwitchesFileIsLeftAsShipped() async throws {
    let engine = Hiding(
        inner: PreviewEngine(scenario: .typical, stepDelay: .zero), state: .original,
        unknownSwitchFiles: [WinePart("ntdll.so (x86_64)", .unrecognised(reason: "WINELOADER: not found in the file"))])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await model.refresh()
    let name = try runner(model).nameWithRelease
    #expect(
        model.log.map(\.text).filter { $0.contains("ntdll.so") } == [
            "\(name)'s ntdll.so (x86_64) is not supported yet: WINELOADER: not found in the file"
        ])
}

/// Each switch that edits the launcher says how to take another version's
/// lines out, and has nothing of its own to put back.
@Test @MainActor func aLauncherHoldingAnotherVersionsLinesSaysHowToTakeThemOut() async throws {
    let line = "bin/wine: It holds lines another version of Cuvee wrote for the launcher variables. Turn it off there."
    let model = await loaded(.anotherVersion(reason: line), launcherEnv: .anotherVersion(reason: line))
    let crossOver = try runner(model)
    for section in [PatchSection.wineloader, .launcherEnv] {
        #expect(model.eligibility(of: crossOver, in: section) == .unavailable(line))
        #expect(!model.switchInPlace(section, crossOver))
        #expect(model.switchUpdate(section, for: crossOver) == nil)
    }
}

/// Its switch says it in full, so the Log has nothing to add.
@Test @MainActor func theLogLeavesAnotherVersionsLinesToTheirSwitch() async throws {
    let reason =
        "it holds lines another version of Cuvee wrote for the launcher variables, which this version can't change. "
        + "To take them out, turn that switch off in the version of Cuvee that wrote them, or reinstall CrossOver"
    let engine = Hiding(
        inner: PreviewEngine(scenario: .typical, stepDelay: .zero), state: .original,
        unknownSwitchFiles: [WinePart("bin/wine (launcher variables)", .anotherVersion(reason: reason))])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    #expect(model.log.map(\.text).filter { $0.contains("bin/wine") }.isEmpty)
}

@Test @MainActor func theLogSaysWhyADecoderBuildIsLeftAsShipped() async throws {
    let model = await loaded(
        .original, videoDecoder: .patched, videoDecoderParts: decoders(.patched, .patched))
    let name = try runner(model).nameWithRelease
    #expect(
        model.log.map(\.text).filter { $0.contains("winegstreamer.dll") } == [
            "\(name)'s winegstreamer.dll (arm64) is not supported yet: the engine knows no build of this file"
        ])
}

@Test @MainActor func aRunningCrossOverHoldsTheVideoSwitchToo() async throws {
    let running = Blocker(.running, "CrossOver Preview is running. Quit it and try again.")
    let model = await loaded(.videoDecoder, .original, blockers: [running])
    let crossOver = try runner(model)
    #expect(model.switchHint(.videoDecoder, for: crossOver) == running.message)
    model.setSwitchShown(true, .videoDecoder, for: crossOver)
    #expect(switchJobs(model, .videoDecoder).isEmpty)
}

@Test @MainActor func yaaglHasNoVideoSwitch() async throws {
    let model = await loaded(.original)
    let yaagl = try runner(model, Sample.yaagl)
    #expect(!model.runners(in: .videoDecoder).contains { $0.path == Sample.yaagl })
    #expect(model.switchState(.videoDecoder, of: yaagl) == nil)
    #expect(model.eligibility(of: yaagl, in: .videoDecoder) == .unavailable(AppModel.videoDecoderCrossOverOnly))
    model.setSwitchShown(true, .videoDecoder, for: yaagl)
    #expect(switchJobs(model, .videoDecoder).isEmpty)
}

@Test @MainActor func noBottleTakesTheVideoSwitch() async throws {
    let model = await loaded(.original)
    #expect(model.bottles(in: .videoDecoder).isEmpty)
    let bottle = try #require(model.bottles.first)
    #expect(
        model.eligibility(of: bottle, in: .videoDecoder, on: try runner(model))
            == .unavailable(AppModel.videoDecoderNoBottles))
    #expect(!model.canRestore(bottle: bottle, in: .videoDecoder))
}

@Test @MainActor func applyFixesVideosAndSaysSo() async throws {
    let model = await loaded(.original)
    model.setSwitchShown(true, .videoDecoder, for: try runner(model))
    await model.apply()
    #expect(model.results[ResultKey(.videoDecoder, preview)] == .done)
    #expect(try runner(model).videoDecoder == .patched)
    #expect(!model.isSelected(preview, in: .videoDecoder))
    #expect(model.switchShown(.videoDecoder, for: try runner(model)))
    #expect(model.history.last?.jobs.map(\.title) == ["Fix in-game videos"])
}

@Test(arguments: [PatchState.patched, .partlyPatched, .patchedUnsigned, .patchedEarlierIdentity])
@MainActor func restoreOriginalsPutsCrossOversVideoDecoderBack(_ state: PatchState) async throws {
    let model = await loaded(.videoDecoder, state)
    let crossOver = try runner(model)
    #expect(model.hasRestore(runner: crossOver, in: .videoDecoder))
    await model.restoreAll(of: crossOver)
    #expect(model.results[ResultKey(.videoDecoder, preview)] == .done)
    #expect(model.history.last?.jobs.map(\.title).contains("Put CrossOver's video decoder back") == true)
    #expect(try runner(model).videoDecoder == .original)
}

@Test(arguments: [PatchState.original, .unsupported(reason: unknownDecoder), .missing])
@MainActor func restoreOriginalsLeavesAnUntouchedDecoderAlone(_ state: PatchState) async throws {
    let model = await loaded(.videoDecoder, state)
    let crossOver = try runner(model)
    #expect(!model.hasRestore(runner: crossOver, in: .videoDecoder))
    await model.restoreAll(of: crossOver)
    #expect(model.results[ResultKey(.videoDecoder, preview)] == nil)
}

@Test(arguments: [true, false])
@MainActor func theReviewSaysWhatTheVideoSwitchChanges(_ on: Bool) async throws {
    let model = await loaded(.videoDecoder, on ? .original : .patched)
    model.setSwitchShown(on, .videoDecoder, for: try runner(model))
    let item = try #require(model.reviewItems.first { $0.key == ResultKey(.videoDecoder, preview) })
    #expect(item.title == "Fix in-game videos")
    #expect(item.target == "CrossOver Preview")
    #expect(item.does == (on ? AppModel.videoDecoderFixes : AppModel.videoDecoderLeaves))
    #expect(item.replaces == (on ? AppModel.videoDecoderChanges : AppModel.videoDecoderPutsBack))
    #expect((item.keeps != nil) == on)
}

@Test @MainActor func turningTheVideoSwitchOffIsARestore() {
    #expect(AppModel.isRestore(.setVideoDecoder(runner: preview, on: false)))
    #expect(!AppModel.isRestore(.setVideoDecoder(runner: preview, on: true)))
    #expect(AppModel.section(of: .setVideoDecoder(runner: preview, on: true)) == .videoDecoder)
    #expect(Job.setVideoDecoder(runner: preview, on: true).targets == [preview])
    #expect(Job.setVideoDecoder(runner: preview, on: true).bottles.isEmpty)
    #expect(Job.setVideoDecoder(runner: preview, on: true).card(for: preview) == .default)
}

// MARK: - One Apply changes what other runners read

/// The sample's two CrossOvers, whose video switches share Cuvee's WMV and
/// WMA decoder: both read Earlier version, an earlier Cuvee's decoder being
/// in place, until an Apply on either puts this one's there, which both
/// then read.
private final class SharedDecoder: PatchEngine, Sendable {
    let inner: PreviewEngine
    let applied = Mutex(false)

    init(_ scenario: PreviewEngine.Scenario) {
        inner = PreviewEngine(scenario: scenario, stepDelay: .zero)
    }

    func listRunners() async throws -> [Runner] { try await inner.listRunners().map(read) }
    func inspectRunner(at url: URL) async throws -> Runner { read(try await inner.inspectRunner(at: url)) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        if case .setVideoDecoder(_, true) = job { applied.withLock { $0 = true } }
        return inner.run(job)
    }

    private func read(_ runner: Runner) -> Runner {
        guard runner.kind == .crossover else { return runner }
        var runner = runner
        runner.videoDecoder = applied.withLock { $0 } ? .patched : .patchedEarlierIdentity
        runner.blockers = []
        return runner
    }
}

@Test @MainActor func anApplyOnOneCrossOverRereadsTheOtherOnesSharedDecoder() async throws {
    let model = AppModel(engine: SharedDecoder(.twoCrossOvers), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    #expect(try runner(model, Sample.crossOver).videoDecoder == .patchedEarlierIdentity)
    model.toggleSwitchUpdate(.videoDecoder, for: try runner(model))
    await model.apply()
    #expect(try runner(model).videoDecoder == .patched)
    #expect(try runner(model, Sample.crossOver).videoDecoder == .patched)
}

@Test @MainActor func anApplyRereadsACrossOverPickedByHandToo() async throws {
    let picked = URL(filePath: "/Volumes/Games/CrossOver.app", directoryHint: .isDirectory)
    let model = AppModel(engine: SharedDecoder(.typical), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await model.addRunner(at: picked)
    #expect(try runner(model, picked).videoDecoder == .patchedEarlierIdentity)
    model.toggleSwitchUpdate(.videoDecoder, for: try runner(model))
    await model.apply()
    #expect(try runner(model, picked).videoDecoder == .patched)
}
