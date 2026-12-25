import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// The multi frame generation switch: why it cannot turn on, its wait on Fix
// ray tracing crashes in the same Apply, the notes under it, and its review.
// What every switch does alike is in RunnerSwitchesTests.swift.

private let preview = Sample.crossOverPreview

/// How the engine says each kind waits on the ray tracing switch.
private let waitsOnRayTracing = "Turn on Fix ray tracing crashes too: its library makes the frames."
/// The engine's reason where each kind is held back for its own reason.
private let bothKinds =
    "Intel bottles: This CrossOver runs no Intel bottles with D3DMetal. "
    + "Arm bottles: This CrossOver's Arm bottles do not run D3DMetal."
private let needsMacOS = "DLSS needs macOS 26."
/// The engine's refusal of a ray tracing fix, which leaves the line out.
private let rayTracingRefused = "this CrossOver's D3DMetal is too old for this fix, so nothing was changed."

/// The sample engine whose CrossOver Preview holds the ray tracing fix and
/// frame generation line a test puts there, which a job writes as the
/// engine would: the fix turned on lets each kind use the line.
private final class LineDisk: PatchEngine {
    let inner = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let state: Mutex<(fix: RayTracing, line: FrameGeneration)>
    /// Whether turning on the ray tracing fix is refused.
    let rayTracingFails: Bool
    /// The bottles in place of the sample's, where a test gives some.
    let bottles: [Bottle]?
    /// Every job asked of it, in order.
    let ran = Mutex<[Job]>([])

    init(_ fix: RayTracing, _ line: FrameGeneration, rayTracingFails: Bool = false, bottles: [Bottle]? = nil) {
        state = Mutex((fix, line))
        self.rayTracingFails = rayTracingFails
        self.bottles = bottles
    }

    func listRunners() async throws -> [Runner] { try await inner.listRunners().map(changed) }
    func inspectRunner(at url: URL) async throws -> Runner { changed(try await inner.inspectRunner(at: url)) }
    func listBottles() async throws -> [Bottle] {
        if let bottles { return bottles }
        return try await inner.listBottles()
    }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        ran.withLock { $0.append(job) }
        if case .setRayTracing(let runner, true) = job, rayTracingFails {
            return AsyncThrowingStream { stream in
                stream.yield(.finished(target: runner, .refused(rayTracingRefused)))
                stream.finish()
            }
        }
        state.withLock {
            switch job {
            case .setRayTracing(_, let on):
                $0.fix.state = on ? .patched : .original
                if on, $0.line.waitsOnRayTracing { $0.line = FrameGeneration(state: $0.line.state) }
            case .setFrameGeneration(_, let on):
                $0.line.state = on ? .patched : .original
                if on { $0.line.earlierLibrary = false } else { $0.line.unpaced = .original }
            case .setFramePacing(_, let paced) where paced || $0.line.state == .patched:
                $0.line.unpaced = paced ? .original : .patched
            default: break
            }
        }
        return inner.run(job)
    }

    private func changed(_ runner: Runner) -> Runner {
        guard runner.path == preview else { return runner }
        var runner = runner
        (runner.rayTracing, runner.frameGeneration) = state.withLock { ($0.fix, $0.line) }
        return runner
    }
}

@MainActor
private func loaded(
    _ line: FrameGeneration, fix: RayTracing = RayTracing(state: .original), rayTracingFails: Bool = false,
    bottles: [Bottle]? = nil
) async -> (AppModel, LineDisk) {
    let disk = LineDisk(fix, line, rayTracingFails: rayTracingFails, bottles: bottles)
    let model = AppModel(engine: disk, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return (model, disk)
}

/// The line off, each kind waiting only on the ray tracing switch.
private let waiting = FrameGeneration(
    state: .original, refusal: waitsOnRayTracing, waitsOnRayTracing: true)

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
    (PatchState.original, true, "Queued to make 3x and 4x frames in D3DMetal bottles with DLSS on."),
    (.patched, false, "Queued to leave games D3DMetal's own 2x frame generation."),
    (.patchedUnsigned, false, "Queued to leave games D3DMetal's own 2x frame generation."),
    (.patchedEarlierIdentity, false, "Queued to leave games D3DMetal's own 2x frame generation."),
])
@MainActor func turningTheLineQueuesItsChangeAndTurningItBackDropsIt(
    _ state: PatchState, _ on: Bool, _ queued: String
) async throws {
    let (model, _) = await loaded(FrameGeneration(state: state))
    model.setSwitchShown(on, .frameGeneration, for: try runner(model))
    #expect(model.queuedNote(of: preview, in: .frameGeneration) == queued)
    #expect(jobs(model) == [.setFrameGeneration(runner: preview, on: on)])
    model.setSwitchShown(!on, .frameGeneration, for: try runner(model))
    #expect(jobs(model).isEmpty)
}

/// Where no kind can use it, the switch is held with the engine's reason,
/// also while it waits on a ray tracing fix that is not queued.
@Test(arguments: [(needsMacOS, false), (bothKinds, false), (waitsOnRayTracing, true)])
@MainActor func whereNoKindCanUseItTheSwitchIsHeldWithWhy(_ refusal: String, _ waits: Bool) async throws {
    let (model, _) = await loaded(FrameGeneration(state: .original, refusal: refusal, waitsOnRayTracing: waits))
    #expect(model.switchHint(.frameGeneration, for: try runner(model)) == refusal)
    #expect(!model.canChangeSwitch(.frameGeneration, for: try runner(model)))
    model.setSwitchShown(true, .frameGeneration, for: try runner(model))
    #expect(jobs(model).isEmpty)
}

/// A line on disk can always be taken out, whatever holds turning it on.
@Test @MainActor func aLineOnDiskCanAlwaysBeTurnedOff() async throws {
    let (model, _) = await loaded(
        FrameGeneration(state: .patched, refusal: needsMacOS))
    #expect(model.switchShown(.frameGeneration, for: try runner(model)))
    model.setSwitchShown(false, .frameGeneration, for: try runner(model))
    #expect(jobs(model) == [.setFrameGeneration(runner: preview, on: false)])
}

@Test(arguments: [
    (PatchState.missing, AppModel.launcherEnvNotFound),
    (.unsupported(reason: "bin/wine: not supported yet."), "bin/wine: not supported yet."),
    (
        .anotherVersion(reason: "bin/wine holds another version's line."),
        "bin/wine holds another version's line."
    ),
])
@MainActor func withoutAKnownLauncherTheSwitchCannotBeTurned(_ state: PatchState, _ reason: String) async throws {
    let (model, _) = await loaded(FrameGeneration(state: state))
    #expect(model.switchHint(.frameGeneration, for: try runner(model)) == reason)
}

// MARK: - Waiting on Fix ray tracing crashes

/// Ray tracing's fix queued on lets the switch turn on in the same Apply:
/// the fix runs first, then the line, and both are done.
@Test @MainActor func aQueuedRayTracingFixLetsTheSwitchTurnOnInTheSameApply() async throws {
    let (model, disk) = await loaded(waiting)
    model.setSwitchShown(true, .rayTracing, for: try runner(model))
    #expect(model.canChangeSwitch(.frameGeneration, for: try runner(model)))
    model.setSwitchShown(true, .frameGeneration, for: try runner(model))
    #expect(
        model.queuedNote(of: preview, in: .frameGeneration)
            == "Queued to make 3x and 4x frames in D3DMetal bottles with DLSS on, once ray tracing crashes are fixed.")
    #expect(
        jobs(model) == [.setRayTracing(runner: preview, on: true), .setFrameGeneration(runner: preview, on: true)])
    await model.apply()
    #expect(model.results[ResultKey(.rayTracing, preview)] == .done)
    #expect(model.results[ResultKey(.frameGeneration, preview)] == .done)
    #expect(disk.ran.withLock { $0 }.contains(.setFrameGeneration(runner: preview, on: true)))
    #expect(try runner(model).frameGeneration?.state == .patched)
}

/// Where the fix does not finish, the line waits on it: the engine is
/// never asked, and the row and the Log say why.
@Test @MainActor func whereTheRayTracingFixFailsTheSwitchWaitsAndSaysSo() async throws {
    let (model, disk) = await loaded(waiting, rayTracingFails: true)
    model.setSwitchShown(true, .rayTracing, for: try runner(model))
    model.setSwitchShown(true, .frameGeneration, for: try runner(model))
    await model.apply()
    #expect(model.results[ResultKey(.rayTracing, preview)] == .refused(rayTracingRefused))
    #expect(
        model.results[ResultKey(.frameGeneration, preview)]
            == .refused(AppModel.frameGenerationWaitedOnRayTracing))
    #expect(!disk.ran.withLock { $0 }.contains(.setFrameGeneration(runner: preview, on: true)))
    #expect(model.log.contains { $0.text.hasSuffix(AppModel.frameGenerationWaitedOnRayTracing) })
}

/// Taking the fix out of the queue takes the switch out with it and holds
/// it again.
@Test @MainActor func theSwitchLeavesTheQueueWithTheRayTracingFixItWaitedOn() async throws {
    let (model, _) = await loaded(waiting)
    model.setSwitchShown(true, .rayTracing, for: try runner(model))
    model.setSwitchShown(true, .frameGeneration, for: try runner(model))
    #expect(jobs(model).count == 2)
    model.setSwitchShown(false, .rayTracing, for: try runner(model))
    #expect(jobs(model).isEmpty)
    #expect(!model.switchShown(.frameGeneration, for: try runner(model)))
    #expect(model.switchHint(.frameGeneration, for: try runner(model)) == waitsOnRayTracing)
}

/// A line that can be used already does not wait: a failing ray tracing
/// change in the same run leaves it to run.
@Test @MainActor func aSwitchThatDoesNotWaitRunsWhateverRayTracingDoes() async throws {
    let (model, disk) = await loaded(
        FrameGeneration(state: .original), rayTracingFails: true)
    model.setSwitchShown(true, .rayTracing, for: try runner(model))
    model.setSwitchShown(true, .frameGeneration, for: try runner(model))
    await model.apply()
    #expect(model.results[ResultKey(.frameGeneration, preview)] == .done)
    #expect(disk.ran.withLock { $0 }.contains(.setFrameGeneration(runner: preview, on: true)))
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

/// With the ray tracing fix off no library is there to make frames, so
/// nothing stays on.
@Test @MainActor func withoutTheRayTracingFixNoBottleStaysOn() async throws {
    let (model, _) = await loaded(waiting, bottles: [bottle("One", generation: true)])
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

@Test @MainActor func restoreOriginalsTakesTheLineOut() async throws {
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
    #expect(item.replaces == (on ? AppModel.frameGenerationAdds : AppModel.frameGenerationTakesOut))
    #expect((item.keeps != nil) == on)
}

/// Over an earlier library the review says what is replaced, and names the
/// line only where it is not there yet.
@Test(arguments: [
    (
        PatchState.patchedEarlierIdentity, AppModel.frameGenerationUpdates, AppModel.frameGenerationReplacesLibrary,
        false
    ),
    (
        .original, AppModel.frameGenerationTurnsOn,
        "\(AppModel.frameGenerationAdds) \(AppModel.frameGenerationReplacesLibrary)", true
    ),
])
@MainActor func theReviewSaysAnEarlierLibraryIsReplaced(
    _ state: PatchState, _ does: String, _ replaces: String, _ keeps: Bool
) async throws {
    let (model, _) = await loaded(FrameGeneration(state: state, earlierLibrary: true))
    model.setSwitchShown(true, .frameGeneration, for: try runner(model))
    model.toggleSwitchUpdate(.frameGeneration, for: try runner(model))
    let item = try #require(model.reviewItems.first { $0.key == ResultKey(.frameGeneration, preview) })
    #expect(item.does == does)
    #expect(item.replaces == replaces)
    #expect((item.keeps != nil) == keeps)
}

/// Turned off, the library stays, so the review names the line alone.
@Test @MainActor func turningOffOverAnEarlierLibraryTakesOutTheLineOnly() async throws {
    let (model, _) = await loaded(FrameGeneration(state: .patched, earlierLibrary: true))
    model.setSwitchShown(false, .frameGeneration, for: try runner(model))
    let item = try #require(model.reviewItems.first { $0.key == ResultKey(.frameGeneration, preview) })
    #expect(item.replaces == AppModel.frameGenerationTakesOut)
}

/// Over an earlier library the switch reads on, since that one makes the
/// frames, and its update button puts this one's in place.
@Test @MainActor func applyUpdatesAnEarlierLibrary() async throws {
    let (model, disk) = await loaded(FrameGeneration(state: .patchedEarlierIdentity, earlierLibrary: true))
    #expect(model.switchShown(.frameGeneration, for: try runner(model)))
    #expect(AppModel.switchBadgeWords(.patchedEarlierIdentity) == "Earlier version")
    #expect(model.switchUpdate(.frameGeneration, for: try runner(model)) == SwitchUpdate(title: "Update", hint: nil))
    model.toggleSwitchUpdate(.frameGeneration, for: try runner(model))
    #expect(
        model.queuedNote(of: preview, in: .frameGeneration)
            == "Queued to make 3x and 4x frames with this version of Cuvee's library.")
    await model.apply()
    #expect(disk.ran.withLock { $0 } == [.setFrameGeneration(runner: preview, on: true)])
    #expect(try runner(model).frameGeneration == FrameGeneration(state: .patched))
    #expect(model.switchShown(.frameGeneration, for: try runner(model)))
    #expect(model.switchUpdate(.frameGeneration, for: try runner(model)) == nil)
}

/// The update needs what turning it on needs, so the button waits where no
/// kind of bottle can use it, and says why; off stays open.
@Test @MainActor func theUpdateWaitsWhereNoKindCanUseItWhileOffStaysOpen() async throws {
    let (model, _) = await loaded(
        FrameGeneration(state: .patchedEarlierIdentity, refusal: needsMacOS, earlierLibrary: true))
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

/// Pacing reads off while the line that leaves frames unpaced is in place,
/// whole or not, and has no update button: on again takes the line out.
@Test(arguments: [PatchState.patched, .partlyPatched, .patchedUnsigned, .patchedEarlierIdentity])
@MainActor func pacingReadsOffWhileItsLineIsInPlace(_ unpaced: PatchState) async throws {
    let (model, _) = await loaded(FrameGeneration(state: .patched, unpaced: unpaced))
    #expect(!model.switchShown(.framePacing, for: try runner(model)))
    #expect(model.switchUpdate(.framePacing, for: try runner(model)) == nil)
    model.setSwitchShown(true, .framePacing, for: try runner(model))
    #expect(jobs(model) == [.setFramePacing(runner: preview, paced: true)])
}

/// Off writes the line that leaves frames unpaced; on again takes it out.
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
/// it off takes both lines out, and its switch hides.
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

/// Turning frame generation off takes the pacing line out with its own, so
/// the switch reads on again once frame generation is back.
@Test @MainActor func frameGenerationOffTakesThePacingLineOutWithIt() async throws {
    let (model, _) = await loaded(generating(paced: false))
    model.setSwitchShown(false, .frameGeneration, for: try runner(model))
    await model.apply()
    #expect(try runner(model).frameGeneration?.state == .original)
    #expect(try runner(model).frameGeneration?.unpaced == .original)
    model.setSwitchShown(true, .frameGeneration, for: try runner(model))
    #expect(model.switchShown(.framePacing, for: try runner(model)))
}

/// Without frame generation, frames cannot be left unpaced; pacing again
/// is always open, to take a line left behind.
@Test @MainActor func pacingCannotTurnOffWhileFrameGenerationIsOff() async throws {
    let (model, _) = await loaded(FrameGeneration(state: .original))
    #expect(model.switchHint(.framePacing, for: try runner(model)) == AppModel.framePacingNeedsFrameGeneration)
    model.setSwitchShown(false, .framePacing, for: try runner(model))
    #expect(jobs(model).isEmpty)
    let (left, _) = await loaded(FrameGeneration(state: .original, unpaced: .patched))
    #expect(left.switchHint(.framePacing, for: try runner(left)) == nil)
    left.setSwitchShown(true, .framePacing, for: try runner(left))
    #expect(jobs(left) == [.setFramePacing(runner: preview, paced: true)])
}

@Test(arguments: [
    (PatchState.missing, AppModel.launcherEnvNotFound),
    (.unsupported(reason: "bin/wine: not supported yet."), "bin/wine: not supported yet."),
    (
        .anotherVersion(reason: "bin/wine holds another version's line."),
        "bin/wine holds another version's line."
    ),
])
@MainActor func withoutAKnownLauncherPacingCannotBeTurned(_ state: PatchState, _ reason: String) async throws {
    let (model, _) = await loaded(FrameGeneration(state: .patched, unpaced: state))
    #expect(model.switchHint(.framePacing, for: try runner(model)) == reason)
    #expect(!model.canChangeSwitch(.framePacing, for: try runner(model)))
}

/// Restore Originals turns frame generation off, which takes the pacing
/// line too, without a step of its own; alone, the pacing line goes by its
/// own step.
@Test @MainActor func restoreOriginalsTakesThePacingLineOut() async throws {
    let (model, disk) = await loaded(generating(paced: false))
    await model.restoreAll(of: try runner(model))
    #expect(!disk.ran.withLock { $0 }.contains { AppModel.section(of: $0) == .framePacing })
    #expect(try runner(model).frameGeneration?.unpaced == .original)
    let (left, leftDisk) = await loaded(FrameGeneration(state: .original, unpaced: .patched))
    await left.restoreAll(of: try runner(left))
    #expect(leftDisk.ran.withLock { $0 }.contains(.setFramePacing(runner: preview, paced: true)))
    #expect(left.history.last?.jobs.map(\.title).contains("Pace frames to the display again") == true)
    #expect(try runner(left).frameGeneration?.unpaced == .original)
}

/// A queued pacing change is the choice made: it goes once the disk holds
/// it, and stays itself while the disk holds something else.
@Test @MainActor func aQueuedPacingChangeGoesOnceTheDiskHoldsIt() async throws {
    let (model, disk) = await loaded(generating(paced: true))
    model.setSwitchShown(false, .framePacing, for: try runner(model))
    disk.state.withLock { $0.line.unpaced = .partlyPatched }
    await model.reread(runner: preview)
    #expect(!model.switchShown(.framePacing, for: try runner(model)))
    #expect(jobs(model) == [.setFramePacing(runner: preview, paced: false)])
    disk.state.withLock { $0.line.unpaced = .patched }
    await model.reread(runner: preview)
    #expect(!model.switchShown(.framePacing, for: try runner(model)))
    #expect(!model.isSelected(preview, in: .framePacing))
    #expect(jobs(model).isEmpty)
}

@Test(arguments: [true, false])
@MainActor func theReviewSaysWhatThePacingSwitchChanges(_ paced: Bool) async throws {
    let (model, _) = await loaded(generating(paced: !paced))
    model.setSwitchShown(paced, .framePacing, for: try runner(model))
    let item = try #require(model.reviewItems.first { $0.key == ResultKey(.framePacing, preview) })
    #expect(item.title == "Pace frames to the display")
    #expect(item.target == "CrossOver Preview")
    #expect(item.does == (paced ? AppModel.framePacingTurnsOn : AppModel.framePacingTurnsOff))
    #expect(item.replaces == (paced ? AppModel.framePacingTakesOut : AppModel.framePacingAdds))
    #expect((item.keeps != nil) == !paced)
}

@Test @MainActor func pacingAgainIsARestore() {
    #expect(AppModel.isRestore(.setFramePacing(runner: preview, paced: true)))
    #expect(!AppModel.isRestore(.setFramePacing(runner: preview, paced: false)))
    #expect(Job.setFramePacing(runner: preview, paced: false).targets == [preview])
    #expect(Job.setFramePacing(runner: preview, paced: false).bottles.isEmpty)
    #expect(Job.setFramePacing(runner: preview, paced: false).card(for: preview) == .default)
    #expect(AppModel.section(of: .setFramePacing(runner: preview, paced: false)) == .framePacing)
}
