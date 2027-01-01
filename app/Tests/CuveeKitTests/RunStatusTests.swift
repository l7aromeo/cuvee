import Foundation
import Testing

@testable import CuveeKit

// While and after a run, the footer and the rows say what it waits on, what
// was cancelled and what failed.

private let session = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")],
    signedInAt: .distantPast
)

private let preview = Sample.crossOverPreview
private let zzz = Sample.yaaglZZZ

@MainActor
private func loaded(
    termsAccepted: Bool = true, failing: Set<URL> = [], slowDownload: Bool = false
) async -> (AppModel, PreviewEngine) {
    let engine = PreviewEngine(
        scenario: .typical, stepDelay: .zero, failing: failing,
        downloadPause: slowDownload ? .milliseconds(20) : nil)
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(session),
        termsStore: MemoryTermsStore(accepted: termsAccepted), cardStore: MemoryCardStore(previewOnDXMTsCard),
        isSampleData: true)
    await model.refresh()
    return (model, engine)
}

/// The steps a job reports, in order.
private func steps(of job: Job, on engine: PreviewEngine) async throws -> [String] {
    var steps: [String] = []
    for try await event in engine.run(job) {
        if case .step(let step) = event { steps.append(step) }
    }
    return steps
}

// MARK: - The Keychain

@Test(arguments: [PatchSection.gptk, .dxmt])
@MainActor func aSigningJobSaysItWaitsOnTheKeychainBeforeItDownloads(_ section: PatchSection) async throws {
    let (model, engine) = await loaded()
    model.setSelected(true, preview, in: section)
    let job = try #require(model.plannedJobs().first)
    let steps = try await steps(of: job, on: engine)
    let keychain = try #require(steps.firstIndex(of: Sample.keychainStep))
    let download = try #require(steps.firstIndex { $0.hasPrefix("Downloading") })
    #expect(keychain + 1 == download)
}

@Test @MainActor func aWineJobDoesNotAskTheKeychain() async throws {
    let (model, engine) = await loaded()
    model.setSelected(true, zzz, in: .wine)
    let job = try #require(model.plannedJobs().first)
    #expect(try await !steps(of: job, on: engine).contains(Sample.keychainStep))
}

// MARK: - Apple's terms declined

@Test @MainActor func declinedTermsLeaveGPTKOutAndTheRestRuns() async {
    let (model, _) = await loaded(termsAccepted: false)
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .gptk)
    await model.apply()
    #expect(model.isAskingForGPTKTerms)
    await model.answerGPTKTerms(accepted: false)
    #expect(model.results[ResultKey(.wine, zzz)] == .done)
    #expect(model.results[ResultKey(.gptk, preview)] == nil)
    #expect(model.isSelected(preview, in: .gptk))
    #expect(!model.isSelected(zzz, in: .wine))
    #expect(model.leftOutReasons == [AppModel.gptkTermsDeclined])
}

@Test @MainActor func declinedTermsWithGPTKAloneSayWhyNothingRan() async {
    let (model, _) = await loaded(termsAccepted: false)
    model.setSelected(true, preview, in: .gptk)
    await model.apply()
    await model.answerGPTKTerms(accepted: false)
    #expect(model.run == .idle)
    #expect(model.isSelected(preview, in: .gptk))
    #expect(model.applyBlockedReason == nil)
    #expect(model.leftOutReasons == [AppModel.gptkTermsDeclined])
}

@Test @MainActor func applyAsksForTheTermsAgainAfterADecline() async {
    let (model, _) = await loaded(termsAccepted: false)
    model.setSelected(true, preview, in: .gptk)
    await model.apply()
    await model.answerGPTKTerms(accepted: false)
    await model.apply()
    #expect(model.isAskingForGPTKTerms)
    #expect(model.leftOutReasons.isEmpty)
}

@Test @MainActor func theSheetClosingAfterAnAnswerIsNotASecondAnswer() async {
    let (model, _) = await loaded(termsAccepted: false)
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .gptk)
    await model.apply()
    await model.answerGPTKTerms(accepted: true)
    // The sheet's binding answers "no" as it closes.
    await model.answerGPTKTerms(accepted: false)
    #expect(model.results[ResultKey(.gptk, preview)] == .done)
    #expect(model.results[ResultKey(.wine, zzz)] == .done)
    #expect(model.leftOutReasons.isEmpty)
    #expect(!model.log.contains { $0.text.contains("not accepted") })
}

// MARK: - Cancel

@Test(waitLimit) @MainActor func aCancelledChangeReadsCancelledAndStaysQueued() async throws {
    // The identity's job waits for the cancel, so its runner meets it.
    let engine = HeldUntilCancelled(inner: PreviewEngine(scenario: .typical, stepDelay: .milliseconds(60))) {
        if case .applyWineIdentity = $0 { true } else { false }
    }
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .dxmt)
    let apply = Task { await model.apply() }
    // Cancelled once the DXMT job is done, before the identity's ends.
    try await until { model.results[ResultKey(.dxmt, preview)] != nil }
    model.cancelRun()
    await apply.value
    #expect(model.results[ResultKey(.dxmt, preview)] == .done)
    #expect(model.results[ResultKey(.wine, zzz)] == .cancelled)
    #expect(!model.isSelected(preview, in: .dxmt))
    #expect(model.isSelected(zzz, in: .wine))
    #expect(model.run == .finished(Tally(changed: 1, cancelled: 1)))
    #expect(Tally(changed: 1, cancelled: 1).summary == "1 changed, 1 cancelled")
}

@Test func aTargetTheSampleDidNotReachIsCancelled() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let cancellation = Cancellation()
    cancellation.cancel()
    var finished: [Outcome] = []
    for try await event in engine.run(.restoreDXMT(runners: [preview], bottles: []), cancellation: cancellation) {
        if case .finished(_, let outcome) = event { finished.append(outcome) }
    }
    #expect(finished == [.cancelled])
}

// MARK: - Failures

/// A failure as the engine words it: every file's reason, with full paths.
private let longFailure =
    "winemac.so: it could not be signed (could not read or write /Applications/Made Up.app/Contents/"
    + "SharedSupport/lib/wine/x86_64-unix/winemac.so.cuvee-tmp: Operation not permitted (os error 1)), "
    + "so it was left as it was win32u.so: it could not be signed (could not read or write /Applications/"
    + "Made Up.app/Contents/SharedSupport/lib/wine/x86_64-unix/win32u.so.cuvee-tmp: Operation not permitted)"

@Test func aLongFailureReadsAsOneSentenceWithItsDetailsBehind() {
    #expect(FailureLine.hasDetails(longFailure))
    #expect(FailureLine.headline(longFailure) == FailureLine.summary)
}

@Test func aShortFailureIsShownWhole() {
    let short = "Could not write winemac.so: permission denied."
    #expect(!FailureLine.hasDetails(short))
    #expect(FailureLine.headline(short) == "Failed: \(short)")
}

@Test func aFailureOfManyLinesHasDetails() {
    #expect(FailureLine.hasDetails("One.\nTwo."))
}

@Test @MainActor func restoreStaysOnTheRowWhileABlockerHoldsIt() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero, deniesAppManagement: true)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    let before = try #require(model.runners.first { $0.path == preview })
    #expect(model.hasRestore(runner: before, in: .wine))
    #expect(model.restoreWaits(runner: before) == nil)
    model.setSelected(true, preview, in: .wine)
    await model.apply()
    let runner = try #require(model.runners.first { $0.path == preview })
    let blocker = try #require(runner.blockers.first)
    #expect(!model.canTurnOff(.runner(runner), in: .wine))
    #expect(model.hasRestore(runner: runner, in: .wine))
    #expect(model.restoreWaits(runner: runner) == blocker.message)
}

@Test @MainActor func theOutcomeCountsRunnersAndBottlesApart() async throws {
    let (model, _) = await loaded()
    let runner = try #require(model.runners.first { $0.path == preview })
    let bottles = model.identityBottles(of: runner).count
    #expect(bottles > 0)
    model.setSelected(true, preview, in: .wine)
    await model.apply()
    #expect(model.run == .finished(Tally(runners: Count(changed: 1), bottles: Count(changed: bottles))))
}

/// A run can change several rows of one bottle. The bottle counts once, as
/// the outcome that tells the most: what is still to do, then what changed,
/// then what was left alone, and what was as wanted already last.
@Test(arguments: [
    (Outcome.failed("In use."), Outcome.partlyDone("Some of it."), Count(failed: 1)),
    (.partlyDone("Some of it."), .cancelled, Count(partlyDone: 1)),
    (.cancelled, .done, Count(cancelled: 1)),
    (.done, .refused("Another CrossOver needs it."), Count(changed: 1)),
    (.refused("Another CrossOver needs it."), .unchanged, Count(refused: 1)),
    (.unchanged, .unchanged, Count(unchanged: 1)),
])
func aBottleCountsOnceHoweverManyOfItsRowsARunChanges(_ telling: Outcome, _ other: Outcome, _ counted: Count) {
    for rows in [[telling, other], [other, telling]] {
        var count = Count()
        count.count(bottle: rows)
        #expect(count == counted)
    }
}

@Test func theSummaryNamesBottlesApart() {
    #expect(Tally(changed: 1).summary == "1 changed")
    #expect(
        Tally(runners: Count(unchanged: 1, failed: 1), bottles: Count(unchanged: 1, failed: 1)).summary
            == "1 already done, 1 failed; bottles: 1 already done, 1 failed")
    #expect(Tally(bottles: Count(changed: 2)).summary == "Bottles: 2 changed")
    #expect(Tally().summary == "Nothing to do")
}

@Test @MainActor func checkAgainClearsTheLastRunsFailures() async throws {
    let (model, _) = await loaded(failing: [zzz])
    model.setSelected(true, zzz, in: .wine)
    await model.apply()
    guard case .failed = model.results[ResultKey(.wine, zzz)] else {
        Issue.record("expected a failure, got \(String(describing: model.results[ResultKey(.wine, zzz)]))")
        return
    }
    await model.checkAgain()
    #expect(model.results.isEmpty)
    #expect(model.resultNotes.isEmpty)
    #expect(model.run == .idle)
}

// MARK: - Whose changes are queued

@Test @MainActor func theQueueNamesTheRunnersItBelongsTo() async throws {
    let (model, _) = await loaded()
    #expect(model.queuedSummary == "No changes queued")
    model.setSelected(true, preview, in: .wine)
    #expect(model.queuedSummary == "1 change queued for CrossOver Preview")
    model.setSelected(true, preview, in: .dxmt)
    model.setSelected(true, zzz, in: .wine)
    #expect(model.queuedSummary == "3 changes queued for CrossOver Preview and Yaagl ZZZ OS")
}

@Test @MainActor func theQueueCountsBottlesAsBottles() async throws {
    let (model, _) = await loaded()
    let bottle = try #require(model.bottles(in: .gptk).first)
    model.setSelected(true, bottle.path, in: .gptk)
    #expect(model.queuedSummary == "1 change queued for 1 bottle")
    model.setSelected(true, preview, in: .gptk)
    #expect(model.queuedSummary == "2 changes queued for CrossOver Preview and 1 bottle")
}

@Test(waitLimit) @MainActor func aCancelKeepsQueuedOnlyWhatWasTicked() async throws {
    // The Wine job waits for the cancel, so every target meets it.
    let engine = HeldUntilCancelled(
        inner: PreviewEngine(scenario: .typical, stepDelay: .milliseconds(60)), holds: { _ in true })
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        cardStore: MemoryCardStore(previewOnDXMTsCard), isSampleData: true)
    await model.refresh()
    model.setSelected(true, preview, in: .wine)
    let apply = Task { await model.apply() }
    try await until { model.run.isRunning }
    model.cancelRun()
    await apply.value
    // The Wine job reaches the runner's bottles too; only the row ticked
    // stays queued.
    #expect(model.results.values.filter { $0 == .cancelled }.count > 1)
    #expect(model.queuedSummary == "1 change queued for CrossOver Preview")
}

/// The sample engine with each job `holds` picks held until the run is
/// cancelled, then run: every target of it meets the cancel. Without the
/// hold, a cancel the main actor sends late on a busy Mac lands after the
/// engine has done a target, which a test would read as the cancel failing.
private struct HeldUntilCancelled: PatchEngine {
    let inner: PreviewEngine
    let holds: @Sendable (Job) -> Bool

    /// The longest a job waits for its cancel before it runs anyway, so a
    /// test that never cancels fails rather than hangs: as long as
    /// `waitLimit`, far beyond any machine's slowness.
    private static let longestHold: Duration = .seconds(60)
    /// How often the hold looks at the cancel.
    private static let look: Duration = .milliseconds(2)

    func listRunners() async throws -> [Runner] { try await inner.listRunners() }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { inner.run(job) }

    func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        AsyncThrowingStream { continuation in
            let task = Task {
                let end = ContinuousClock.now + Self.longestHold
                while holds(job), !cancellation.isCancelled, ContinuousClock.now < end {
                    try? await Task.sleep(for: Self.look)
                }
                do {
                    for try await event in inner.run(job, cancellation: cancellation) { continuation.yield(event) }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }
}
