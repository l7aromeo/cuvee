import Foundation
import Testing

@testable import CuveeKit

// While a run goes, the footer shows each job with the steps the engine
// reported; once it ends, each job's outcome. Activity keeps every run.

private let preview = Sample.crossOverPreview
private let zzz = Sample.yaaglZZZ

@MainActor
private func model(stepDelay: Duration = .zero) async -> AppModel {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: stepDelay), sessionStore: MemorySessionStore(),
        termsStore: MemoryTermsStore(accepted: true), cardStore: MemoryCardStore(previewOnDXMTsCard),
        isSampleData: true)
    await model.refresh()
    return model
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

/// The steps the sample engine reports for `job`, in order.
private func steps(of job: Job) async throws -> [String] {
    var steps: [String] = []
    for try await event in PreviewEngine(scenario: .typical, stepDelay: .zero).run(job) {
        if case .step(let step) = event { steps.append(step) }
    }
    return steps
}

@Test @MainActor func eachJobKeepsTheStepsTheEngineReported() async throws {
    let model = await model()
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .dxmt)
    let jobs = model.plannedJobs()
    await model.apply()
    #expect(model.runJobs.map(\.title) == ["DXMT", "GPU identity"])
    #expect(model.runJobs.map(\.targets) == ["CrossOver Preview", "Yaagl ZZZ OS"])
    for (progress, job) in zip(model.runJobs, jobs) {
        #expect(progress.steps == (try await steps(of: job)))
        #expect(!progress.steps.isEmpty)
    }
}

@Test @MainActor func eachJobEndsWithItsOwnRowsCounted() async throws {
    let model = await model()
    let page = try #require(model.runners.first { $0.path == preview })
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .wine)
    await model.apply()
    let bottles = model.familyBottles(of: page).count
    // In the order the runners are listed.
    #expect(
        model.runJobs.map(\.state) == [
            .finished(Tally(runners: Count(changed: 1), bottles: Count(changed: bottles))),
            .finished(Tally(runners: Count(changed: 1))),
        ])
    #expect(model.runJobs.map(\.targets) == ["CrossOver Preview and \(bottles) bottles", "Yaagl ZZZ OS"])
}

@Test @MainActor func aJobWaitsWhileAnEarlierOneRuns() async throws {
    let model = await model(stepDelay: .milliseconds(40))
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .dxmt)
    let apply = Task { await model.apply() }
    #expect(await eventually { model.runJobs.first?.state == .running })
    #expect(model.runJobs.last?.state == .waiting)
    #expect(await eventually { model.runJobs.first?.steps.isEmpty == false })
    model.cancelRun()
    await apply.value
}

@Test @MainActor func aJobCancelBeforeItStartedEndsCancelled() async throws {
    let model = await model(stepDelay: .milliseconds(40))
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .dxmt)
    let apply = Task { await model.apply() }
    #expect(await eventually { model.runJobs.first?.state == .running })
    model.cancelRun()
    await apply.value
    #expect(model.runJobs.last?.state == .finished(Tally(cancelled: 1)))
    #expect(model.runJobs.last?.steps.isEmpty == true)
}

@Test @MainActor func aRestoreSaysSo() async throws {
    let model = await model()
    await model.restore(preview, in: .dxmt)
    #expect(model.runJobs.map(\.title) == ["Restore DXMT"])
}

@Test @MainActor func everyRunIsKeptInOrder() async throws {
    let model = await model()
    #expect(model.history.isEmpty)
    model.setSelected(true, zzz, in: .wine)
    await model.apply()
    await model.restore(preview, in: .dxmt)
    #expect(model.history.map(\.id) == [0, 1])
    #expect(model.history.map { $0.jobs.map(\.title) } == [["GPU identity"], ["Restore DXMT"]])
    guard case .finished(let tally) = model.run else {
        Issue.record("expected the run to have finished")
        return
    }
    #expect(model.history.last?.tally == tally)
    #expect(model.history.allSatisfy { $0.started <= $0.ended })
}

@Test @MainActor func ownersNameRunnersAndCountBottles() async throws {
    let model = await model()
    let bottles = model.bottles.prefix(2).map(\.path)
    #expect(model.owners(of: [preview]) == "CrossOver Preview")
    #expect(model.owners(of: [preview] + bottles.prefix(1)) == "CrossOver Preview and 1 bottle")
    #expect(model.owners(of: Array(bottles)) == "2 bottles")
}

/// Notes how many rows are ticked each time the engine is asked to list the
/// runners, as the check of the disk does.
@MainActor
private final class TickProbe {
    var model: AppModel?
    var ticked: [Int] = []
    func record() { ticked.append(model?.tickedCount ?? -1) }
}

private struct Watching: PatchEngine {
    let inner: PreviewEngine
    let probe: TickProbe

    func listRunners() async throws -> [Runner] {
        await probe.record()
        return try await inner.listRunners()
    }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { inner.run(job) }
}

@Test @MainActor func theChangesARunMadeAreNoLongerQueuedWhileTheDiskIsCheckedAgain() async throws {
    let probe = TickProbe()
    let model = AppModel(
        engine: Watching(inner: PreviewEngine(scenario: .typical, stepDelay: .zero), probe: probe),
        sessionStore: MemorySessionStore(), isSampleData: true)
    probe.model = model
    await model.refresh()
    model.setSelected(true, zzz, in: .wine)
    probe.ticked = []
    await model.apply()
    #expect(probe.ticked == [0])
}
