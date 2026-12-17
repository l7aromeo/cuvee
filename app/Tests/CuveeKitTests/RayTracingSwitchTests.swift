import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// The ray tracing switch: which kinds of bottle its fix reaches, what the
// row says where it reaches one or none, and that a whole patch can always be
// turned off. What every switch does alike is in RunnerSwitchesTests.swift
// and QueuedSwitchTests.swift.

private let preview = Sample.crossOverPreview

/// The sample engine whose CrossOver Preview holds the ray tracing fix a
/// test puts there, which a job writes.
private final class FixDisk: PatchEngine {
    let inner = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let fix: Mutex<RayTracing>

    init(_ fix: RayTracing) { self.fix = Mutex(fix) }

    func listRunners() async throws -> [Runner] { try await inner.listRunners().map(changed) }
    func inspectRunner(at url: URL) async throws -> Runner { changed(try await inner.inspectRunner(at: url)) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        if case .setRayTracing(_, let on) = job { fix.withLock { $0.state = on ? .patched : .original } }
        return inner.run(job)
    }

    func put(_ fix: RayTracing) { self.fix.withLock { $0 = fix } }

    private func changed(_ runner: Runner) -> Runner {
        guard runner.path == preview else { return runner }
        var runner = runner
        runner.rayTracing = fix.withLock { $0 }
        return runner
    }
}

@MainActor
private func loaded(_ fix: RayTracing) async -> (AppModel, FixDisk) {
    let disk = FixDisk(fix)
    let model = AppModel(engine: disk, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return (model, disk)
}

@MainActor
private func runner(_ model: AppModel, _ path: URL = preview) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

@MainActor
private func jobs(_ model: AppModel) -> [Job] {
    model.plannedJobs().filter { AppModel.section(of: $0) == .rayTracing }
}

// MARK: - Turning it

@Test(arguments: [
    (PatchState.original, true, "Queued to run games without NVIDIA's opacity micromaps."),
    (.partlyPatched, true, "Queued to run games without NVIDIA's opacity micromaps."),
    (.patchedUnsigned, true, "Queued to run games without NVIDIA's opacity micromaps."),
    (.patchedEarlierIdentity, true, "Queued to run games without NVIDIA's opacity micromaps."),
    (.patched, false, "Queued to stop fixing ray tracing crashes."),
])
@MainActor func turningItQueuesItsChangeAndTurningItBackDropsIt(
    _ state: PatchState, _ on: Bool, _ queued: String
) async throws {
    let (model, _) = await loaded(RayTracing(state: state))
    #expect(model.switchShown(.rayTracing, for: try runner(model)) == !on)
    model.setSwitchShown(on, .rayTracing, for: try runner(model))
    #expect(model.queuedNote(of: preview, in: .rayTracing) == queued)
    #expect(jobs(model) == [.setRayTracing(runner: preview, on: on)])
    model.setSwitchShown(!on, .rayTracing, for: try runner(model))
    #expect(jobs(model).isEmpty)
}

// MARK: - Bottles it can't reach

private let noRoom = RayTracing.Cover.leftOut(.noRoom)
private let unknownFile = RayTracing.Cover.leftOut(.unknownFile(file: "ntdll.so", reason: "it holds no known code"))
private let unknownD3DMetal = RayTracing.Cover.leftOut(
    .unknownD3DMetal(file: "libd3dshared.dylib", reason: "it reads no variables"))
private let noD3DMetal = RayTracing.Cover.leftOut(.noD3DMetal)
private let tooOld = RayTracing.Cover.leftOut(.tooOld)

private let noRoomLine =
    "ntdll.so: not supported yet, left as shipped. It has no room for the library's load command."
private let unknownFileLine = "ntdll.so: not supported yet, left as shipped. It holds no known code."
private let unknownD3DMetalLine = "libd3dshared.dylib: not supported yet, left as shipped. It reads no variables."

@Test(arguments: [
    (noD3DMetal, noD3DMetal, RayTracing.noD3DMetal),
    (tooOld, .absent, RayTracing.tooOld),
    (unknownD3DMetal, unknownD3DMetal, unknownD3DMetalLine),
    (noRoom, .absent, noRoomLine),
    (unknownFile, unknownFile, unknownFileLine),
    (
        noRoom, unknownFile,
        "Intel bottles don't get this fix. \(noRoomLine) Arm bottles don't get this fix. \(unknownFileLine)"
    ),
])
func whereItReachesNoBottleOneLineSaysWhy(_ intel: RayTracing.Cover, _ arm: RayTracing.Cover, _ line: String) {
    let fix = RayTracing(state: .original, intel: intel, arm: arm)
    #expect(fix.unavailable == line)
    #expect(fix.leftOutLines.isEmpty)
}

/// A D3DMetal that can't take the fix says which one can.
@Test(arguments: [RayTracing.noD3DMetal, RayTracing.tooOld])
func aD3DMetalInTheWaySaysWhatToInstall(_ line: String) {
    #expect(line.hasSuffix(" Install the newest Game Porting Toolkit 4 to use this."))
}

@Test(arguments: [
    (noRoom, RayTracing.Cover.covered, "Intel bottles don't get this fix. \(noRoomLine)"),
    (.covered, noRoom, "Arm bottles don't get this fix. \(noRoomLine)"),
    (.covered, unknownFile, "Arm bottles don't get this fix. \(unknownFileLine)"),
])
@MainActor func oneKindItMissesHasItsLineWhileTheSwitchStillTurns(
    _ intel: RayTracing.Cover, _ arm: RayTracing.Cover, _ line: String
) async throws {
    for state in [PatchState.original, .patched] {
        let (model, _) = await loaded(RayTracing(state: state, intel: intel, arm: arm))
        let preview = try runner(model)
        #expect(model.switchLeftAsShipped(.rayTracing, of: preview) == [line])
        #expect(model.canChangeSwitch(.rayTracing, for: preview))
        #expect(model.switchWarnings(.rayTracing, for: preview).isEmpty)
    }
}

@Test @MainActor func withoutArmWineTheRowSaysNothingOfArm() async throws {
    let (model, _) = await loaded(RayTracing(state: .original, arm: .absent))
    #expect(model.switchLeftAsShipped(.rayTracing, of: try runner(model)).isEmpty)
    #expect(model.canChangeSwitch(.rayTracing, for: try runner(model)))
}

/// Not whole and out of reach: turning it on could not finish it, so the
/// switch waits and says why; Restore Originals still takes it out.
@Test(arguments: [PatchState.original, .partlyPatched, .patchedUnsigned, .patchedEarlierIdentity])
@MainActor func withNoBottleToReachItCannotBeTurnedOn(_ state: PatchState) async throws {
    let (model, _) = await loaded(RayTracing(state: state, intel: tooOld, arm: tooOld))
    let found = try runner(model)
    #expect(model.switchHint(.rayTracing, for: found) == RayTracing.tooOld)
    model.setSwitchShown(true, .rayTracing, for: found)
    #expect(jobs(model).isEmpty)
    #expect(model.switchWarnings(.rayTracing, for: found).isEmpty)
    #expect(model.hasRestore(runner: found, in: .rayTracing) == (state != .original))
}

@Test(arguments: [
    (noD3DMetal, "It has no effect now: this CrossOver has no D3DMetal. You can turn it off."),
    (
        tooOld,
        "It has no effect now: this CrossOver's D3DMetal is too old for this fix. You can turn it off."
    ),
    (unknownD3DMetal, "It has no effect now: Cuvee doesn't know this CrossOver's D3DMetal. You can turn it off."),
    (unknownFile, "It has no effect now: Cuvee doesn't know this CrossOver's files. You can turn it off."),
    (noRoom, "It has no effect now: Cuvee doesn't know this CrossOver's files. You can turn it off."),
])
@MainActor func onWithNoBottleToReachItWarnsAndOnlyTurnsOff(_ cover: RayTracing.Cover, _ warning: String) async throws {
    for arm in [cover, .absent] {
        let (model, _) = await loaded(RayTracing(state: .patched, intel: cover, arm: arm))
        #expect(model.switchWarnings(.rayTracing, for: try runner(model)) == [warning])
        #expect(model.switchShown(.rayTracing, for: try runner(model)))
        model.setSwitchShown(false, .rayTracing, for: try runner(model))
        #expect(jobs(model) == [.setRayTracing(runner: preview, on: false)])
        model.setSwitchShown(true, .rayTracing, for: try runner(model))
        #expect(jobs(model).isEmpty)
    }
}

/// Another D3DMetal, put in while the change waits, can take its reach.
@Test @MainActor func aQueuedFixIsDroppedWhenItReachesNoBottleAnyMore() async throws {
    let (model, disk) = await loaded(RayTracing(state: .original))
    model.setSwitchShown(true, .rayTracing, for: try runner(model))
    #expect(jobs(model).count == 1)
    disk.put(RayTracing(state: .original, intel: noD3DMetal, arm: noD3DMetal))
    await model.refresh()
    #expect(jobs(model).isEmpty)
    #expect(!model.switchShown(.rayTracing, for: try runner(model)))
}

/// What the last run did stays on the row until the patch or its reach
/// changes.
@Test @MainActor func theRunsLineGoesOnceTheFixLosesItsReach() async throws {
    let (model, disk) = await loaded(RayTracing(state: .original))
    model.setSwitchShown(true, .rayTracing, for: try runner(model))
    await model.apply()
    await model.refresh()
    #expect(model.results[ResultKey(.rayTracing, preview)] == .done)
    disk.put(RayTracing(state: .patched, intel: tooOld, arm: tooOld))
    await model.refresh()
    #expect(model.results[ResultKey(.rayTracing, preview)] == nil)
}

@Test(arguments: [
    (PatchState.missing, "Its ntdll.so was not found."), (.unsupported(reason: "Why not."), "Why not."),
])
@MainActor func withoutItsFilesTheFixCannotBeTurned(_ state: PatchState, _ reason: String) async throws {
    let (model, _) = await loaded(RayTracing(state: state))
    #expect(model.switchHint(.rayTracing, for: try runner(model)) == reason)
}

/// The Log has the engine's reasons, once; a D3DMetal to install is none.
@Test @MainActor func theLogSaysWhyABottleCannotGetTheFix() async throws {
    let (model, disk) = await loaded(RayTracing(state: .original, intel: unknownD3DMetal, arm: noRoom))
    await model.refresh()
    let lines = { model.log.map(\.text).filter { $0.contains("ray tracing fix") } }
    #expect(lines().count == 2)
    #expect(
        lines().first?.hasSuffix(
            "Intel bottles can't get the ray tracing fix: libd3dshared.dylib: it reads no variables") == true)
    #expect(
        lines().last?.hasSuffix(
            "Arm bottles can't get the ray tracing fix: it has no room for the library's load command") == true)
    disk.put(RayTracing(state: .original, intel: noD3DMetal, arm: tooOld))
    await model.refresh()
    #expect(lines().count == 2)
}

// MARK: - Where it is offered, restore and review

@Test @MainActor func yaaglHasNoRayTracingSwitchAndNoBottleTakesIt() async throws {
    let (model, _) = await loaded(RayTracing(state: .original))
    let yaagl = try runner(model, Sample.yaagl)
    #expect(model.runners(in: .rayTracing).map(\.path) == [preview])
    #expect(model.switchState(.rayTracing, of: yaagl) == nil)
    #expect(model.eligibility(of: yaagl, in: .rayTracing) == .unavailable(AppModel.rayTracingCrossOverOnly))
    #expect(model.switchWarnings(.rayTracing, for: yaagl).isEmpty)
    #expect(model.bottles(in: .rayTracing).isEmpty)
    let bottle = try #require(model.bottles.first)
    #expect(model.eligibility(of: bottle, in: .rayTracing) == .unavailable(AppModel.rayTracingNoBottles))
}

@Test @MainActor func restoreOriginalsTakesTheFixOut() async throws {
    let (model, _) = await loaded(RayTracing(state: .patched))
    await model.restoreAll(of: try runner(model))
    #expect(model.results[ResultKey(.rayTracing, preview)] == .done)
    #expect(model.history.last?.jobs.map(\.title).contains("Stop fixing ray tracing crashes") == true)
    #expect(try runner(model).rayTracing?.state == .original)
}

@Test(arguments: [true, false])
@MainActor func theReviewSaysWhatTheRayTracingSwitchChanges(_ on: Bool) async throws {
    let (model, _) = await loaded(RayTracing(state: on ? .original : .patched))
    model.setSwitchShown(on, .rayTracing, for: try runner(model))
    let item = try #require(model.reviewItems.first { $0.key == ResultKey(.rayTracing, preview) })
    #expect(item.title == "Fix ray tracing crashes")
    #expect(item.target == "CrossOver Preview")
    #expect(item.does == (on ? AppModel.rayTracingFixes : AppModel.rayTracingLeaves))
    #expect(item.replaces == (on ? AppModel.rayTracingChanges : AppModel.rayTracingPutsBack))
    #expect((item.keeps != nil) == on)
}

@Test @MainActor func turningTheRayTracingSwitchOffIsARestore() {
    #expect(AppModel.isRestore(.setRayTracing(runner: preview, on: false)))
    #expect(!AppModel.isRestore(.setRayTracing(runner: preview, on: true)))
    #expect(Job.setRayTracing(runner: preview, on: true).targets == [preview])
    #expect(Job.setRayTracing(runner: preview, on: true).bottles.isEmpty)
    #expect(Job.setRayTracing(runner: preview, on: true).card(for: preview) == .default)
}
