import Foundation
import Testing

@testable import CuveeKit

// The multi frame generation switch and the pacing one under it: the notes
// under them, what a bottle's own setting does, and the review. What the first
// does as the other switch in front of D3DMetal does is in
// FrontSwitchTests.swift, and what every switch does alike in
// RunnerSwitchesTests.swift.

private let preview = FrontDisk.preview

private let needsMacOS = "DLSS needs macOS 26."

@MainActor
private func loaded(
    _ found: FrameGeneration, fix: RayTracing = RayTracing(state: .original), bottles: [Bottle]? = nil
) async -> (AppModel, FrontDisk) {
    await FrontDisk.loaded(rayTracing: fix, frameGeneration: found, bottles: bottles)
}

@MainActor
private func runner(_ model: AppModel, _ path: URL = preview) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

@MainActor
private func jobs(_ model: AppModel) -> [Job] {
    model.plannedJobs().filter {
        [.rayTracing, .frameGeneration, .framePacing].contains(AppModel.section(of: $0))
    }
}

// MARK: - Turning it

@Test(arguments: [
    (PatchState.original, true, "Queued to make 2x, 3x and 4x frames in D3DMetal bottles with DLSS on."),
    (.patched, false, "Queued to leave games D3DMetal's own 2x frame generation."),
    (.patchedUnsigned, false, "Queued to leave games D3DMetal's own 2x frame generation."),
    (.patchedEarlierIdentity, false, "Queued to leave games D3DMetal's own 2x frame generation."),
])
@MainActor func turningFrameGenerationQueuesItsChangeAndTurningItBackDropsIt(
    _ state: PatchState, _ on: Bool, _ queued: String
) async throws {
    let (model, _) = await loaded(FrameGeneration(state: state))
    model.setSwitchShown(on, .frameGeneration, for: try runner(model))
    #expect(model.queuedNote(of: preview, in: .frameGeneration) == queued)
    #expect(jobs(model) == [.setFrameGeneration(runner: preview, on: on)])
    model.setSwitchShown(!on, .frameGeneration, for: try runner(model))
    #expect(jobs(model).isEmpty)
}

/// Where this Mac keeps DLSS off, it cannot turn on, and the engine's reason
/// says why, whatever GPTK is queued. One that is on warns that it does
/// nothing, and still turns off.
@Test @MainActor func aMacThatKeepsDLSSOffHoldsItOffAndLetsItGo() async throws {
    let (off, _) = await loaded(FrameGeneration(state: .original, dlssOff: needsMacOS))
    #expect(off.switchHint(.frameGeneration, for: try runner(off)) == needsMacOS)
    off.setSwitchShown(true, .frameGeneration, for: try runner(off))
    #expect(jobs(off).isEmpty)
    #expect(off.switchWarnings(.frameGeneration, for: try runner(off)).isEmpty)
    let (on, _) = await loaded(FrameGeneration(state: .patched, dlssOff: needsMacOS))
    #expect(
        on.switchWarnings(.frameGeneration, for: try runner(on)) == [
            "It has no effect now: DLSS needs macOS 26. You can turn it off."
        ])
    on.setSwitchShown(false, .frameGeneration, for: try runner(on))
    #expect(jobs(on) == [.setFrameGeneration(runner: preview, on: false)])
}

// MARK: - The notes under it

@Test @MainActor func onTheNotesSayWhatGamesNeedForThreeAndFourX() async throws {
    let (model, _) = await loaded(FrameGeneration(state: .patched))
    await model.pick(.rtx4090, for: try runner(model))
    #expect(
        model.frameGenerationNotes(for: try runner(model)) == [
            AppModel.frameGenerationNeedsRTX50(.rtx4090), AppModel.frameGenerationNeedsDLSS,
        ])
    #expect(AppModel.frameGenerationNeedsRTX50(.rtx4090).contains("RTX 4090"))
    await model.pick(.rtx5090, for: try runner(model))
    #expect(model.frameGenerationNotes(for: try runner(model)) == [AppModel.frameGenerationNeedsDLSS])
}

@Test @MainActor func offOrQueuedOffTheSwitchHasNoNotes() async throws {
    let (model, _) = await loaded(FrameGeneration(state: .original))
    #expect(model.frameGenerationNotes(for: try runner(model)).isEmpty)
    let (queued, _) = await loaded(FrameGeneration(state: .patched))
    queued.setSwitchShown(false, .frameGeneration, for: try runner(queued))
    #expect(queued.frameGenerationNotes(for: try runner(queued)).isEmpty)
    queued.setSwitchShown(true, .frameGeneration, for: try runner(queued))
    #expect(!queued.frameGenerationNotes(for: try runner(queued)).isEmpty)
}

/// A D3DMetal bottle that sets frame generation or its pacing itself.
private func bottle(
    _ name: String, generation: Bool? = nil, pacing: Bool? = nil, arch: BottleArch = .intel
) -> Bottle {
    Bottle(
        name: name, path: Sample.bottleRoot.appending(path: name), runner: .crossover, arch: arch, backend: .d3dmetal,
        identity: .notSet, ownFrameGeneration: generation, ownFramePacing: pacing)
}

/// A bottle's own setting wins over the switch, so the bottles that go the
/// other way are named, those on this page alone.
@Test @MainActor func bottlesWhoseOwnSettingGoesTheOtherWayAreNamed() async throws {
    let bottles = [
        bottle("One", generation: false), bottle("Two", generation: true), bottle("Three", generation: false),
        bottle("Four"), bottle("Arm", generation: false, arch: .arm),
    ]
    let on = RayTracing(state: .patched)
    let (model, _) = await loaded(FrameGeneration(state: .patched), fix: on, bottles: bottles)
    let off = "Stays off in One and Three: CUVEE_MFG in a bottle's own cxbottle.conf wins over this switch."
    #expect(model.frameGenerationNotes(for: try runner(model)).last == off)
    model.setSwitchShown(false, .frameGeneration, for: try runner(model))
    #expect(
        model.frameGenerationNotes(for: try runner(model)) == [
            "Stays on in Two: CUVEE_MFG in a bottle's own cxbottle.conf wins over this switch."
        ])
}

/// With the other switch in front of D3DMetal off too, no library is there to
/// make frames, so nothing stays on.
@Test @MainActor func withoutTheLibraryNoBottleStaysOn() async throws {
    let (model, _) = await loaded(FrameGeneration(state: .original), bottles: [bottle("One", generation: true)])
    #expect(model.frameGenerationNotes(for: try runner(model)).isEmpty)
}

@Test func onlyAnRTX50CardOffersThreeAndFourX() {
    #expect(Card.allCases.filter(\.offersMultiFrameGeneration) == [.rtx5090])
}

// MARK: - Where it is offered, restore and review

@Test @MainActor func yaaglHasNoFrameGenerationSwitchAndNoBottleTakesIt() async throws {
    let (model, _) = await loaded(FrameGeneration(state: .original))
    let yaagl = try runner(model, Sample.yaagl)
    #expect(model.runners(in: .frameGeneration).map(\.path) == [preview])
    #expect(model.switchState(.frameGeneration, of: yaagl) == nil)
    #expect(
        model.eligibility(of: yaagl, in: .frameGeneration) == .unavailable(AppModel.frameGenerationCrossOverOnly))
    #expect(model.frameGenerationNotes(for: yaagl).isEmpty)
    #expect(model.bottles(in: .frameGeneration).isEmpty)
    let bottle = try #require(model.bottles.first)
    #expect(model.eligibility(of: bottle, in: .frameGeneration) == .unavailable(AppModel.frameGenerationNoBottles))
}

@Test @MainActor func restoreOriginalsTurnsFrameGenerationOff() async throws {
    let (model, _) = await loaded(FrameGeneration(state: .patched))
    await model.restoreAll(of: try runner(model))
    #expect(model.results[ResultKey(.frameGeneration, preview)] == .done)
    #expect(model.history.last?.jobs.map(\.title).contains("Turn off multi frame generation") == true)
    #expect(try runner(model).frameGeneration?.state == .original)
}

@Test(arguments: [true, false])
@MainActor func theReviewSaysWhatTheFrameGenerationSwitchChanges(_ on: Bool) async throws {
    let (model, _) = await loaded(FrameGeneration(state: on ? .original : .patched))
    model.setSwitchShown(on, .frameGeneration, for: try runner(model))
    let item = try #require(model.reviewItems.first { $0.key == ResultKey(.frameGeneration, preview) })
    #expect(item.title == "Multi frame generation")
    #expect(item.target == "CrossOver Preview")
    #expect(item.does == (on ? AppModel.frameGenerationTurnsOn : AppModel.frameGenerationTurnsOff))
    #expect(item.replaces == (on ? AppModel.rayTracingChanges : AppModel.rayTracingPutsBack))
    #expect((item.keeps != nil) == on)
}

/// Over an earlier Cuvee's library the review says that it is replaced.
@Test @MainActor func theReviewSaysAnEarlierLibraryIsReplaced() async throws {
    let (model, _) = await loaded(FrameGeneration(state: .patchedEarlierIdentity))
    model.toggleSwitchUpdate(.frameGeneration, for: try runner(model))
    let item = try #require(model.reviewItems.first { $0.key == ResultKey(.frameGeneration, preview) })
    #expect(item.does == AppModel.frameGenerationUpdates)
    #expect(item.replaces == AppModel.frameGenerationReplacesLibrary)
}

/// Over an earlier library the switch reads on, since that one makes the
/// frames, and its update button puts this one's in place.
@Test @MainActor func applyUpdatesAnEarlierLibrary() async throws {
    let (model, disk) = await loaded(FrameGeneration(state: .patchedEarlierIdentity))
    #expect(model.switchShown(.frameGeneration, for: try runner(model)))
    #expect(AppModel.switchBadgeWords(.patchedEarlierIdentity) == "Earlier version")
    #expect(model.switchUpdate(.frameGeneration, for: try runner(model)) == SwitchUpdate(title: "Update", hint: nil))
    model.toggleSwitchUpdate(.frameGeneration, for: try runner(model))
    #expect(
        model.queuedNote(of: preview, in: .frameGeneration)
            == "Queued to make 2x, 3x and 4x frames with this version of Cuvee's library.")
    await model.apply()
    #expect(disk.ran.withLock { $0 } == [.setFrameGeneration(runner: preview, on: true)])
    #expect(try runner(model).frameGeneration == FrameGeneration(state: .patched))
    #expect(model.switchShown(.frameGeneration, for: try runner(model)))
    #expect(model.switchUpdate(.frameGeneration, for: try runner(model)) == nil)
}

/// The update needs what turning it on needs, so the button waits where this
/// Mac keeps DLSS off, and says why; off stays open.
@Test @MainActor func theUpdateWaitsWhereDLSSIsOffWhileOffStaysOpen() async throws {
    let (model, _) = await loaded(FrameGeneration(state: .patchedEarlierIdentity, dlssOff: needsMacOS))
    #expect(
        model.switchUpdate(.frameGeneration, for: try runner(model)) == SwitchUpdate(title: "Update", hint: needsMacOS))
    model.toggleSwitchUpdate(.frameGeneration, for: try runner(model))
    #expect(jobs(model).isEmpty)
    #expect(model.canChangeSwitch(.frameGeneration, for: try runner(model)))
}

@Test @MainActor func turningTheFrameGenerationSwitchOffIsARestore() {
    #expect(AppModel.isRestore(.setFrameGeneration(runner: preview, on: false)))
    #expect(!AppModel.isRestore(.setFrameGeneration(runner: preview, on: true)))
    #expect(Job.setFrameGeneration(runner: preview, on: true).targets == [preview])
    #expect(Job.setFrameGeneration(runner: preview, on: true).bottles.isEmpty)
    #expect(Job.setFrameGeneration(runner: preview, on: true).card(for: preview) == .default)
    #expect(AppModel.section(of: .setFrameGeneration(runner: preview, on: true)) == .frameGeneration)
}

// MARK: - Pacing frames to the display

/// Frame generation on, its frames paced or not.
private func generating(paced: Bool) -> FrameGeneration {
    FrameGeneration(state: .patched, unpaced: paced ? .original : .patched)
}

/// The pacing switch shows only while frame generation is shown on, and
/// reads on, paced, by default.
@Test @MainActor func thePacingSwitchShowsOnlyUnderFrameGenerationAndIsOnByDefault() async throws {
    let (off, _) = await loaded(FrameGeneration(state: .original))
    #expect(!off.framePacingShown(for: try runner(off)))
    off.setSwitchShown(true, .frameGeneration, for: try runner(off))
    #expect(off.framePacingShown(for: try runner(off)))
    #expect(off.switchShown(.framePacing, for: try runner(off)))
    let (on, _) = await loaded(generating(paced: true))
    #expect(on.framePacingShown(for: try runner(on)))
    #expect(on.switchShown(.framePacing, for: try runner(on)))
    on.setSwitchShown(false, .frameGeneration, for: try runner(on))
    #expect(!on.framePacingShown(for: try runner(on)))
    let (yaagl, _) = await loaded(generating(paced: true))
    #expect(!yaagl.framePacingShown(for: try runner(yaagl, Sample.yaagl)))
    #expect(yaagl.switchState(.framePacing, of: try runner(yaagl, Sample.yaagl)) == nil)
}

/// Pacing reads off while a setting leaves frames unpaced, for each kind of
/// bottle or one, and has no update button: on again takes that out.
@Test(arguments: [PatchState.patched, .partlyPatched])
@MainActor func pacingReadsOffWhileFramesAreLeftUnpaced(_ unpaced: PatchState) async throws {
    let (model, _) = await loaded(FrameGeneration(state: .patched, unpaced: unpaced))
    #expect(!model.switchShown(.framePacing, for: try runner(model)))
    #expect(model.switchUpdate(.framePacing, for: try runner(model)) == nil)
    model.setSwitchShown(true, .framePacing, for: try runner(model))
    #expect(jobs(model) == [.setFramePacing(runner: preview, paced: true)])
}

/// Off leaves frames unpaced; on again paces them.
@Test(arguments: [
    (true, false, "Queued to show frames as they are made, without pacing."),
    (false, true, "Queued to pace frames to the display again."),
])
@MainActor func turningPacingQueuesItsChangeAndTurningItBackDropsIt(
    _ pacedOnDisk: Bool, _ paced: Bool, _ queued: String
) async throws {
    let (model, _) = await loaded(generating(paced: pacedOnDisk))
    #expect(model.switchShown(.framePacing, for: try runner(model)) == pacedOnDisk)
    model.setSwitchShown(paced, .framePacing, for: try runner(model))
    #expect(model.queuedNote(of: preview, in: .framePacing) == queued)
    #expect(jobs(model) == [.setFramePacing(runner: preview, paced: paced)])
    model.setSwitchShown(pacedOnDisk, .framePacing, for: try runner(model))
    #expect(jobs(model).isEmpty)
}

/// Under the pacing switch, a line says what off means while it is off, and
/// another names the bottles whose own setting goes the other way. Neither
/// is there while the switch is hidden.
@Test @MainActor func thePacingNotesSayWhatOffMeansAndNameTheBottlesThatGoTheOtherWay() async throws {
    let bottles = [bottle("One", pacing: false), bottle("Two", pacing: true), bottle("Three")]
    let (model, _) = await loaded(generating(paced: true), bottles: bottles)
    #expect(
        model.framePacingNotes(for: try runner(model)) == [
            "Not paced in One: CUVEE_MFG_PACING in a bottle's own cxbottle.conf wins over this switch."
        ])
    model.setSwitchShown(false, .framePacing, for: try runner(model))
    #expect(
        model.framePacingNotes(for: try runner(model)) == [
            AppModel.framePacingOffNote,
            "Still paced in Two: CUVEE_MFG_PACING in a bottle's own cxbottle.conf wins over this switch.",
        ])
    model.setSwitchShown(false, .frameGeneration, for: try runner(model))
    #expect(model.framePacingNotes(for: try runner(model)).isEmpty)
    let (plain, _) = await loaded(generating(paced: true), bottles: [bottle("Three")])
    #expect(plain.framePacingNotes(for: try runner(plain)).isEmpty)
}

/// Turned on again, the row says that frames are paced as by default.
@Test @MainActor func pacedAgainItsLineSaysSo() async throws {
    let (model, _) = await loaded(generating(paced: false))
    model.setSwitchShown(true, .framePacing, for: try runner(model))
    await model.apply()
    #expect(model.results[ResultKey(.framePacing, preview)] == .done)
    #expect(model.rowNotes(at: ResultKey(.framePacing, preview)) == ["Paced to the display again, the default."])
}

/// Frame generation queued on lets pacing be turned off in the same
/// Apply, after it; both are done.
@Test @MainActor func pacingTurnsOffInTheSameApplyAsFrameGenerationTurnsOn() async throws {
    let (model, disk) = await loaded(FrameGeneration(state: .original))
    model.setSwitchShown(true, .frameGeneration, for: try runner(model))
    #expect(model.canChangeSwitch(.framePacing, for: try runner(model)))
    model.setSwitchShown(false, .framePacing, for: try runner(model))
    #expect(
        jobs(model) == [
            .setFrameGeneration(runner: preview, on: true), .setFramePacing(runner: preview, paced: false),
        ])
    await model.apply()
    #expect(model.results[ResultKey(.framePacing, preview)] == .done)
    #expect(disk.ran.withLock { $0 }.last == .setFramePacing(runner: preview, paced: false))
    #expect(try runner(model).frameGeneration?.unpaced == .patched)
    #expect(!model.switchShown(.framePacing, for: try runner(model)))
}

/// Frame generation queued off drops a queued pacing change, since turning
/// it off takes that choice with it, and its switch hides.
@Test @MainActor func frameGenerationQueuedOffDropsAQueuedPacingChange() async throws {
    let (model, _) = await loaded(generating(paced: true))
    model.setSwitchShown(false, .framePacing, for: try runner(model))
    model.setSwitchShown(false, .frameGeneration, for: try runner(model))
    #expect(jobs(model) == [.setFrameGeneration(runner: preview, on: false)])
    #expect(model.queuedNote(of: preview, in: .framePacing) == nil)
    model.setSwitchShown(true, .frameGeneration, for: try runner(model))
    #expect(jobs(model).isEmpty)
    #expect(model.switchShown(.framePacing, for: try runner(model)))
}

/// Turning frame generation off takes the choice of pacing with it, so the
/// switch reads on again once frame generation is back.
@Test @MainActor func frameGenerationOffTakesThePacingChoiceWithIt() async throws {
    let (model, _) = await loaded(generating(paced: false))
    model.setSwitchShown(false, .frameGeneration, for: try runner(model))
    await model.apply()
    #expect(try runner(model).frameGeneration?.state == .original)
    #expect(try runner(model).frameGeneration?.unpaced == .original)
    model.setSwitchShown(true, .frameGeneration, for: try runner(model))
    #expect(model.switchShown(.framePacing, for: try runner(model)))
}

/// Without frame generation, frames cannot be left unpaced.
@Test @MainActor func pacingCannotTurnOffWhileFrameGenerationIsOff() async throws {
    let (model, _) = await loaded(FrameGeneration(state: .original))
    #expect(model.switchHint(.framePacing, for: try runner(model)) == AppModel.framePacingNeedsFrameGeneration)
    model.setSwitchShown(false, .framePacing, for: try runner(model))
    #expect(jobs(model).isEmpty)
}

@Test(arguments: [true, false])
@MainActor func theReviewSaysWhatThePacingSwitchChanges(_ paced: Bool) async throws {
    let (model, _) = await loaded(generating(paced: !paced))
    model.setSwitchShown(paced, .framePacing, for: try runner(model))
    let item = try #require(model.reviewItems.first { $0.key == ResultKey(.framePacing, preview) })
    #expect(item.does == (paced ? AppModel.framePacingTurnsOn : AppModel.framePacingTurnsOff))
    #expect(item.replaces == AppModel.framePacingChanges)
    #expect(item.keeps == nil)
}

/// Restore Originals turns frame generation off, which takes the choice of
/// pacing too, without a step of its own.
@Test @MainActor func restoreOriginalsTakesThePacingChoiceToo() async throws {
    let (model, disk) = await loaded(generating(paced: false))
    await model.restoreAll(of: try runner(model))
    #expect(!disk.ran.withLock { $0 }.contains { AppModel.section(of: $0) == .framePacing })
    #expect(try runner(model).frameGeneration?.unpaced == .original)
}
