import Foundation
import Testing

@testable import CuveeKit

// The ray tracing switch: how its change reads, what the Log and Review say of
// it, and that it can be taken out. What it does as the other switch in front
// of D3DMetal does is in FrontSwitchTests.swift, and what every switch does
// alike in RunnerSwitchesTests.swift and QueuedSwitchTests.swift.

private let preview = FrontDisk.preview

@MainActor
private func loaded(_ fix: RayTracing) async -> (AppModel, FrontDisk) { await FrontDisk.loaded(rayTracing: fix) }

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
    (.partlyPatched, false, "Queued to stop fixing ray tracing crashes."),
    (.patchedUnsigned, false, "Queued to stop fixing ray tracing crashes."),
    (.patchedEarlierIdentity, false, "Queued to stop fixing ray tracing crashes."),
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

// MARK: - The Log

/// The Log has the engine's reasons, once; a D3DMetal to install is none.
@Test @MainActor func theLogSaysWhyABottleCannotGetTheFix() async throws {
    let (model, disk) = await loaded(
        RayTracing(
            state: .original,
            intel: .leftOut(.unknownD3DMetal(file: "libd3dshared.dylib", reason: "it reads no variables")),
            arm: .leftOut(.noRoom)))
    await model.refresh()
    let lines = { model.log.map(\.text).filter { $0.contains("ray tracing fix") } }
    #expect(lines().count == 2)
    #expect(
        lines().first?.hasSuffix(
            "Intel bottles can't get the ray tracing fix: libd3dshared.dylib: it reads no variables") == true)
    #expect(
        lines().last?.hasSuffix(
            "Arm bottles can't get the ray tracing fix: it has no room for the library's load command") == true)
    disk.put(RayTracing(state: .original, intel: .leftOut(.noD3DMetal), arm: .leftOut(.tooOld)))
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
