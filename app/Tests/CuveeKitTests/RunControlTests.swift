import Foundation
import Testing

@testable import CuveeKit

// Restore Originals is one run that Cancel ends whole, a session Apple ends
// mid-run waits for the run before the sign-in sheet, and every page says
// what Cuvee is working on while controls wait.

private let session = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")],
    signedInAt: .distantPast
)

private let preview = Sample.crossOverPreview
private let zzz = Sample.yaaglZZZ

extension PreviewEngine {
    fileprivate func add(_ bottle: Bottle) {
        bottles.append(bottle)
    }
}

/// The sample engine, recording every job it is asked to run.
private actor RecordingEngine: PatchEngine {
    let inner: PreviewEngine
    private(set) var jobs: [Job] = []

    init(_ inner: PreviewEngine) { self.inner = inner }

    func listRunners() async throws -> [Runner] { try await inner.listRunners() }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    private func record(_ job: Job) { jobs.append(job) }
    nonisolated func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        run(job, cancellation: Cancellation())
    }
    nonisolated func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        Task { await record(job) }
        return inner.run(job, cancellation: cancellation)
    }
}

@MainActor
private func loaded(
    _ engine: any PatchEngine, signedIn: Bool = false
) async -> AppModel {
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(signedIn ? session : nil),
        termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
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

@MainActor private func finishedLines(_ model: AppModel) -> [String] {
    model.log.map(\.text).filter { $0.hasPrefix("Finished:") }
}

// MARK: - Restore Originals

@Test @MainActor func restoreOriginalsIsOneRunWithOneOutcome() async throws {
    let model = await loaded(PreviewEngine(scenario: .typical, stepDelay: .zero))
    let runner = try #require(model.runners.first { $0.path == preview })
    let restorable = model.sections(of: runner).filter { model.canRestore(runner: runner, in: $0) }
    #expect(restorable.count >= 2, "restorable: \(restorable)")
    await model.restoreAll(of: runner)
    #expect(finishedLines(model).count == 1)
    guard case .finished(let tally) = model.run else {
        Issue.record("The run is \(model.run)")
        return
    }
    // One outcome for every row the run wrote to: each component of the
    // runner, and the bottles its Wine restore takes the identity from.
    #expect(
        tally.changed + tally.unchanged + tally.partlyDone + tally.refused + tally.failed + tally.cancelled
            == model.results.count)
    #expect(Set(model.results.keys.filter { $0.target == preview }.map(\.section)) == Set(restorable))
}

@Test @MainActor func cancellingRestoreOriginalsEndsAllOfIt() async throws {
    let model = await loaded(PreviewEngine(scenario: .typical, stepDelay: .milliseconds(60)))
    let runner = try #require(model.runners.first { $0.path == preview })
    let restorable = model.sections(of: runner).filter { model.canRestore(runner: runner, in: $0) }
    let last = try #require(restorable.last)
    let all = Task { await model.restoreAll(of: runner) }
    #expect(await eventually { model.run.isRunning })
    model.cancelRun()
    await all.value
    #expect(finishedLines(model).count == 1)
    #expect(model.results[ResultKey(last, preview)] == .cancelled)
}

@Test @MainActor func restoreOriginalsWaitsForTheRunningApply() async throws {
    let engine = RecordingEngine(PreviewEngine(scenario: .typical, stepDelay: .milliseconds(200)))
    let model = await loaded(engine)
    let runner = try #require(model.runners.first { $0.path == preview })
    model.setSelected(true, zzz, in: .wine)
    let apply = Task { await model.apply() }
    #expect(await eventually { model.run.isRunning })
    await model.restoreAll(of: runner)
    #expect(finishedLines(model).isEmpty)
    await apply.value
    #expect(await engine.jobs.count == 1)
}

@Test @MainActor func aCancelledApplyAsksForNoFurtherJob() async throws {
    let engine = RecordingEngine(PreviewEngine(scenario: .typical, stepDelay: .milliseconds(60)))
    let model = await loaded(engine)
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .dxmt)
    #expect(model.plannedJobs().count == 2)
    let apply = Task { await model.apply() }
    #expect(await eventually { model.run.isRunning })
    model.cancelRun()
    await apply.value
    #expect(await engine.jobs.count == 1)
    #expect(model.results[ResultKey(.dxmt, preview)] == .cancelled)
    // The job not started is in the outcome, as a row still to do.
    guard case .finished(let tally) = model.run else {
        Issue.record("The run is \(model.run)")
        return
    }
    #expect(
        tally.changed + tally.unchanged + tally.partlyDone + tally.refused + tally.failed + tally.cancelled
            == model.results.count)
    #expect(model.log.contains { $0.text == "Not started, cancelled: DXMT for CrossOver Preview" })
}

// MARK: - A session that ends mid-run

@Test @MainActor func aSessionEndedMidRunAsksForTheSheetOnlyWhenTheRunEnds() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .milliseconds(30), endsSessionAtDownload: true)
    let model = await loaded(engine, signedIn: true)
    // DXMT's job runs after GPTK's, so the run goes on once Apple ends the
    // session.
    model.setSelected(true, preview, in: .gptk)
    model.setSelected(true, preview, in: .dxmt)
    let apply = Task { await model.apply() }
    #expect(await eventually { model.waitsForSignIn })
    #expect(model.run.isRunning)
    #expect(!model.isSignInRequested)
    await apply.value
    #expect(!model.waitsForSignIn)
    #expect(model.isSignInRequested)
}

@Test @MainActor func aSessionEndedOutsideARunAsksForTheSheetAtOnce() async {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero, acceptsSession: false)
    let model = await loaded(engine, signedIn: true)
    #expect(model.isSignInRequested)
    #expect(!model.waitsForSignIn)
}

// MARK: - Busy pages

@Test @MainActor func everyPageSaysWhatCuveeIsWorkingOn() async throws {
    let model = await loaded(PreviewEngine(scenario: .typical, stepDelay: .milliseconds(30)))
    #expect(model.busyNote == nil)
    model.setSelected(true, zzz, in: .wine)
    let apply = Task { await model.apply() }
    #expect(await eventually { model.run.isRunning })
    #expect(model.busyNote == "Cuvee is working on Yaagl ZZZ OS. Changes wait until it is done.")
    await apply.value
    #expect(model.busyNote == nil)
}

@Test @MainActor func theBusyNoteNamesEveryRunnerAndBottleOnce() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .milliseconds(30))
    // A bottle whose name is not its folder's, as CrossOver allows.
    let bottle = Bottle(
        name: "My Games", path: Sample.bottleRoot.appending(path: "Games Folder"), runner: .crossover,
        backend: .d3dmetal, identity: .notSet)
    await engine.add(bottle)
    let model = await loaded(engine)
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .dxmt)
    model.setSelected(true, preview, in: .wine)
    let apply = Task { await model.apply() }
    #expect(await eventually { model.run.isRunning })
    let note = try #require(model.busyNote)
    #expect(note.components(separatedBy: "CrossOver Preview").count == 2)
    #expect(note.contains("Yaagl ZZZ OS"))
    #expect(note.contains(bottle.name))
    model.cancelRun()
    await apply.value
}

// MARK: - The sample

@Test func theSamplesAppleEndsTheSessionOnceAtTheDownload() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero, endsSessionAtDownload: true)
    let version = try #require(Sample.gptkVersions.first)
    let job = Job.installGPTK(version: version, session: session, runners: [preview], bottles: [])
    await #expect(throws: EngineError.self) {
        for try await _ in engine.run(job) {}
    }
    var finished: [Outcome] = []
    for try await event in engine.run(job) {
        if case .finished(_, let outcome) = event { finished.append(outcome) }
    }
    #expect(finished == [.done])
}

@Test func aSlowSampleDownloadTakesItsPauses() async throws {
    let pause = Duration.milliseconds(30)
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero, downloadPause: pause)
    let version = try #require(Sample.gptkVersions.first)
    let job = Job.installGPTK(version: version, session: session, runners: [preview], bottles: [])
    let start = ContinuousClock.now
    for try await _ in engine.run(job) {}
    #expect(ContinuousClock.now - start >= pause * (Sample.downloadParts + 1))
}
