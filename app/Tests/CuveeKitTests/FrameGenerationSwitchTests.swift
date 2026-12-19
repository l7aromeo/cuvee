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
    /// Every job asked of it, in order.
    let ran = Mutex<[Job]>([])

    init(_ fix: RayTracing, _ line: FrameGeneration, rayTracingFails: Bool = false) {
        state = Mutex((fix, line))
        self.rayTracingFails = rayTracingFails
    }

    func listRunners() async throws -> [Runner] { try await inner.listRunners().map(changed) }
    func inspectRunner(at url: URL) async throws -> Runner { changed(try await inner.inspectRunner(at: url)) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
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
            case .setFrameGeneration(_, let on): $0.line.state = on ? .patched : .original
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
    _ line: FrameGeneration, fix: RayTracing = RayTracing(state: .original), rayTracingFails: Bool = false
) async -> (AppModel, LineDisk) {
    let disk = LineDisk(fix, line, rayTracingFails: rayTracingFails)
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
        [.rayTracing, .frameGeneration].contains(AppModel.section(of: $0))
    }
}

// MARK: - Turning it

@Test(arguments: [
    (PatchState.original, true, "Queued to make 3x and 4x frames in D3DMetal bottles with DLSS on."),
    (.patched, false, "Queued to leave games D3DMetal's own 2x frame generation."),
    (.patchedUnsigned, true, "Queued to make 3x and 4x frames in D3DMetal bottles with DLSS on."),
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

@Test @MainActor func turningTheFrameGenerationSwitchOffIsARestore() {
    #expect(AppModel.isRestore(.setFrameGeneration(runner: preview, on: false)))
    #expect(!AppModel.isRestore(.setFrameGeneration(runner: preview, on: true)))
    #expect(Job.setFrameGeneration(runner: preview, on: true).targets == [preview])
    #expect(Job.setFrameGeneration(runner: preview, on: true).bottles.isEmpty)
    #expect(Job.setFrameGeneration(runner: preview, on: true).card(for: preview) == .default)
    #expect(AppModel.section(of: .setFrameGeneration(runner: preview, on: true)) == .frameGeneration)
}
