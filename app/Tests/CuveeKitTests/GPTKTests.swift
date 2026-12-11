import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// MARK: - Helpers

private let session = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")],
    signedInAt: .distantPast
)

/// The cookies a made-up sign-in hands over.
private let newCookies = [SessionCookie(name: "myacinfo", value: "y", domain: ".apple.com")]

private let preview = Sample.crossOverPreview

/// Lists like the sample engine and hands each job's stream to the test,
/// which sends the job's events itself, one at a time.
private final class SteppedEngine: PatchEngine, @unchecked Sendable {
    let inner: PreviewEngine
    private let lock = NSLock()
    private var recorded: [(Job, AsyncThrowingStream<JobEvent, any Error>.Continuation, Cancellation)] = []

    /// False to list without handing Apple's cookies back, so a session's
    /// dates stay as the test set them.
    let handsCookiesBack: Bool

    init(_ scenario: PreviewEngine.Scenario = .fresh, handsCookiesBack: Bool = true) {
        inner = PreviewEngine(scenario: scenario, stepDelay: .zero)
        self.handsCookiesBack = handsCookiesBack
    }

    var jobs: [Job] { lock.withLock { recorded.map(\.0) } }
    /// The stream of the job started last.
    var latest: AsyncThrowingStream<JobEvent, any Error>.Continuation? { lock.withLock { recorded.last?.1 } }
    /// The cancellation the job started last was given.
    var latestCancellation: Cancellation? { lock.withLock { recorded.last?.2 } }

    func listRunners() async throws -> [Runner] { try await inner.listRunners() }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        lock.withLock { listedWith.append(session) }
        let reply = await inner.listGPTKVersions(session: session)
        return handsCookiesBack ? reply : AppleReply(reply.result, cookies: nil)
    }
    private var listedWith: [AppleSession] = []
    /// The session of every listing asked for, in order.
    var listings: [AppleSession] { lock.withLock { listedWith } }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { run(job, cancellation: Cancellation()) }
    func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        let (stream, continuation) = AsyncThrowingStream.makeStream(of: JobEvent.self, throwing: (any Error).self)
        lock.withLock { recorded.append((job, continuation, cancellation)) }
        return stream
    }
}

/// How many times `eventually` lets other tasks run before it gives up:
/// counted in turns, not time, so a busy machine cannot make it flaky.
private let turns = 10_000

/// Lets the model's tasks run until `condition` holds, and says whether it
/// did.
@MainActor
private func eventually(_ condition: () -> Bool) async -> Bool {
    for _ in 0..<turns {
        if condition() { return true }
        await Task.yield()
    }
    return condition()
}

@MainActor
private func signedInModel(
    _ engine: any PatchEngine, terms: MemoryTermsStore = MemoryTermsStore(accepted: true)
) -> (AppModel, MemorySessionStore) {
    let store = MemorySessionStore(session)
    return (AppModel(engine: engine, sessionStore: store, termsStore: terms, isSampleData: true), store)
}

// MARK: - The listing

@Test(arguments: [
    (PreviewEngine.AppleAnswer.notEntitled, GPTKListing.notEntitled(Sample.notEntitled)),
    (.noneListed, .noneListed(Sample.noneListed)),
    (.unexpected, .failed(Sample.unexpectedListing)),
])
@MainActor func eachListingFailureShowsTheEnginesSentence(_ answer: PreviewEngine.AppleAnswer, _ shown: GPTKListing)
    async throws
{
    let (model, store) = signedInModel(PreviewEngine(scenario: .fresh, stepDelay: .zero, appleAnswer: answer))
    await model.refresh()
    #expect(model.gptkVersions == shown)
    // Only Apple ending the session forgets it or asks for the sheet.
    #expect(model.appleSession?.hasAccountCookie == true)
    #expect(try store.load() == model.appleSession)
    #expect(!model.isSignInRequested)
}

@Test @MainActor func aListingThatNeedsSignInAsksForTheSheetAndListsAfterIt() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, acceptsSession: false)
    let (model, store) = signedInModel(engine)
    await model.refresh()
    #expect(model.gptkVersions == .signInNeeded(Sample.signInNeededSentence))
    #expect(model.log.last?.text == Sample.signInNeededSentence)
    #expect(model.isSignInRequested)
    #expect(model.appleSession == nil)
    #expect(try store.load() == nil)

    await engine.setAcceptsSession(true)
    await model.signedIn(with: newCookies)
    #expect(!model.isSignInRequested)
    #expect(model.gptkVersions == .loaded(Sample.gptkVersions))
}

/// A model signed in with `cookies`, whose engine asks to sign in again.
@MainActor
private func refusedModel(_ cookies: [SessionCookie]) -> AppModel {
    AppModel(
        engine: PreviewEngine(scenario: .fresh, stepDelay: .zero, acceptsSession: false),
        sessionStore: MemorySessionStore(AppleSession(cookies: cookies, signedInAt: .distantPast)),
        termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
}

/// A made-up session as Apple's sign-in leaves one: the account cookie, a
/// trust cookie whose name carries an id, and a session cookie.
private let madeUpSessionCookies = [
    SessionCookie(name: "myacinfo", value: "made-up-account", domain: ".apple.com"),
    SessionCookie(name: "DES5a1b9c3e7f0d2", value: "made-up-trust", domain: "idmsa.apple.com"),
    SessionCookie(name: "dqsid", value: "made-up-session", domain: "developer.apple.com"),
]

@Test @MainActor func aListingCountsTheCookiesItSendsAndSaysTheAccountCookieIsAmongThem() async {
    let model = refusedModel(madeUpSessionCookies)
    await model.refresh()
    let asking = "Asking Apple for the downloads with 3 cookies, the account cookie among them."
    #expect(model.log.suffix(2).map(\.text) == [asking, Sample.signInNeededSentence])
}

@Test @MainActor func aListingDoesNotCountACookieThatHasExpired() async {
    let cookies = [
        SessionCookie(name: "myacinfo", value: "made-up-account", domain: ".apple.com"),
        SessionCookie(name: "dqsid", value: "made-up-session", domain: ".apple.com", expires: .distantPast),
    ]
    let model = refusedModel(cookies)
    await model.refresh()
    #expect(
        model.log.contains { $0.text == "Asking Apple for the downloads with 1 cookie, the account cookie among them." }
    )
}

@Test func theLineBeforeAListingSaysWhenTheAccountCookieIsMissing() {
    let session = AppleSession(cookies: Array(madeUpSessionCookies.dropFirst()), signedInAt: .distantPast)
    #expect(
        AppModel.askingForDownloads(session)
            == "Asking Apple for the downloads with 2 cookies; the account cookie is missing.")
}

@Test func theLineBeforeAListingNamesEveryNeededCookieByItsRole() {
    let needs = [
        AppModel.NeededCookie(role: "the account cookie", name: "myacinfo"),
        AppModel.NeededCookie(role: "the session cookie", name: "dqsid"),
        AppModel.NeededCookie(role: "the trust cookie", name: "DES5a1b9c3e7f0d2"),
    ]
    let all = AppleSession(cookies: madeUpSessionCookies, signedInAt: .distantPast)
    #expect(
        AppModel.askingForDownloads(all, needing: needs)
            == "Asking Apple for the downloads with 3 cookies, the account cookie, the session cookie"
            + " and the trust cookie among them.")
    let one = AppleSession(cookies: [madeUpSessionCookies[2]], signedInAt: .distantPast)
    #expect(
        AppModel.askingForDownloads(one, needing: needs)
            == "Asking Apple for the downloads with 1 cookie, the session cookie among them;"
            + " the account cookie and the trust cookie are missing.")
    let none = AppleSession(cookies: [], signedInAt: .distantPast)
    #expect(
        AppModel.askingForDownloads(none, needing: Array(needs.prefix(2)))
            == "Asking Apple for the downloads with 0 cookies; the account cookie and the session cookie are missing.")
}

@Test @MainActor func noCookieNameOfTheSessionReachesTheLog() async {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, acceptsSession: false)
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    // Signed in and refused by Apple, then signed in again and listed.
    await model.signedIn(with: madeUpSessionCookies)
    await engine.setAcceptsSession(true)
    await model.signedIn(with: madeUpSessionCookies)
    #expect(model.gptkVersions == .loaded(Sample.gptkVersions))
    #expect(model.log.contains { $0.text.hasPrefix("Asking Apple for the downloads") })
    for cookie in madeUpSessionCookies {
        let naming = model.log.filter { $0.text.contains(cookie.name) || $0.text.contains(cookie.value) }
        #expect(naming.isEmpty, "\(cookie.name): \(naming.map(\.text))")
    }
}

@Test @MainActor func aListingAfterASignInThatNeedsItAgainDoesNotAskAgain() async {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, acceptsSession: false)
    let (model, _) = signedInModel(engine)
    await model.refresh()
    #expect(model.isSignInRequested)

    await model.signedIn(with: newCookies)
    #expect(model.gptkVersions == .signInNeeded(Sample.signInNeededSentence))
    #expect(!model.isSignInRequested)
}

@Test @MainActor func aSessionThatEndsAnywhereElseNeedsTheUserToAsk() async {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, appleAnswer: .signInNeeded)
    let (model, _) = signedInModel(engine)
    await model.refresh()
    model.signInCancelled()
    #expect(!model.isSignInRequested)
    #expect(model.gptkVersions == .signInNeeded(Sample.signInNeededSentence))
    model.requestSignIn()
    #expect(model.isSignInRequested)
}

// MARK: - An install Apple stops for a sign-in

@MainActor
private func tickGPTK(_ model: AppModel) async {
    await model.refresh()
    model.setSelected(true, preview, in: .gptk)
}

@Test @MainActor func everyInstallASignInStoppedIsMadeAgainAfterIt() async throws {
    // Two versions, two jobs: Apple ends the session at the first, and the
    // second finds no session. The sign-in makes both again.
    let crossOver = Sample.crossOver
    let engine = PreviewEngine(scenario: .twoCrossOvers, stepDelay: .zero)
    let (model, _) = signedInModel(engine)
    await model.refresh()
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: try #require(model.runners.first { $0.path == preview }))
    model.setSelected(true, crossOver, in: .gptk)
    #expect(model.plannedJobs().count == 2)
    await engine.setAcceptsSession(false)
    await model.apply()
    #expect(model.results[ResultKey(.gptk, crossOver)] == .failed(Sample.signInNeededSentence))
    #expect(model.results[ResultKey(.gptk, preview)] == .failed(AppModel.signInExpired))

    await engine.setAcceptsSession(true)
    await model.signedIn(with: newCookies)
    #expect(model.results[ResultKey(.gptk, crossOver)] == .done)
    #expect(model.results[ResultKey(.gptk, preview)] == .done)
    #expect(model.runners.first { $0.path == crossOver }?.gptk == .installed(version: "4.0 beta 3"))
    #expect(model.runners.first { $0.path == preview }?.gptk == .installed(version: "4.0 beta 2"))
}

@Test @MainActor func anInstallThatNeedsSignInIsMadeAgainAfterIt() async {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    let (model, _) = signedInModel(engine)
    await tickGPTK(model)
    await engine.setAcceptsSession(false)
    await model.apply()
    #expect(model.results[ResultKey(.gptk, preview)] == .failed(Sample.signInNeededSentence))
    #expect(model.isSignInRequested)

    await engine.setAcceptsSession(true)
    await model.signedIn(with: newCookies)
    #expect(model.results[ResultKey(.gptk, preview)] == .done)
    #expect(model.runners.first { $0.path == preview }?.gptk == .installed(version: "4.0 beta 3"))
}

@Test @MainActor func anInstallMadeAgainThatNeedsSignInAgainStops() async {
    let engine = SteppedEngine()
    let (model, _) = signedInModel(engine)
    await tickGPTK(model)
    let apply = Task { await model.apply() }
    #expect(await eventually { engine.jobs.count == 1 })
    engine.latest?.finish(throwing: Sample.signInNeeded)
    await apply.value

    // The listing after the sign-in passes; the install made again does not.
    let signIn = Task { await model.signedIn(with: newCookies) }
    #expect(await eventually { engine.jobs.count == 2 })
    engine.latest?.finish(throwing: Sample.signInNeeded)
    await signIn.value
    #expect(model.results[ResultKey(.gptk, preview)] == .failed(Sample.signInNeededSentence))
    #expect(model.gptkVersions == .signInNeeded(Sample.signInNeededSentence))
    #expect(!model.isSignInRequested)
    #expect(engine.jobs.count == 2)
}

@Test @MainActor func aCancelledSignInDropsTheInstallWaitingForIt() async {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    let (model, _) = signedInModel(engine)
    await tickGPTK(model)
    await engine.setAcceptsSession(false)
    await model.apply()
    model.signInCancelled()

    await engine.setAcceptsSession(true)
    await model.signedIn(with: newCookies)
    #expect(model.results[ResultKey(.gptk, preview)] == .failed(Sample.signInNeededSentence))
    #expect(model.runners.first { $0.path == preview }?.gptk == .stock(version: "3.0"))
}

@Test @MainActor func aSignInDuringApplyWaitsForApplyToEndBeforeInstallingAgain() async throws {
    let engine = SteppedEngine()
    let (model, _) = signedInModel(engine)
    await tickGPTK(model)
    model.setSelected(true, preview, in: .dxmt)
    let apply = Task { await model.apply() }

    #expect(await eventually { engine.jobs.count == 1 })
    engine.latest?.finish(throwing: Sample.signInNeeded)
    #expect(await eventually { engine.jobs.count == 2 })
    // The sheet waits for the run, so it never covers a job still running.
    #expect(model.waitsForSignIn)
    #expect(!model.isSignInRequested)

    await model.signedIn(with: newCookies)
    #expect(engine.jobs.count == 2, "a second job started while the first Apply still ran")

    // The install is made again in the same Apply, once its last job ends.
    engine.latest?.yield(.finished(target: preview, .done))
    engine.latest?.finish()
    #expect(await eventually { engine.jobs.count == 3 })
    engine.latest?.yield(.finished(target: preview, .done))
    engine.latest?.finish()
    await apply.value
    guard case .installGPTK(_, let used, let runners, _, _, _) = try #require(engine.jobs.last) else {
        Issue.record("the job made again is not a GPTK install: \(engine.jobs)")
        return
    }
    // The session of the new sign-in, as its listing left it.
    #expect(used == model.appleSession)
    #expect(try #require(used).signedInAt != session.signedInAt)
    #expect(runners == [preview])
    #expect(model.results[ResultKey(.gptk, preview)] == .done)
}

// MARK: - Apple's terms

@Test @MainActor func theFirstDownloadAsksForTheTermsAndALaterOneDoesNot() async {
    let terms = MemoryTermsStore()
    let (model, _) = signedInModel(PreviewEngine(scenario: .fresh, stepDelay: .zero), terms: terms)
    await tickGPTK(model)
    await model.apply()
    #expect(model.isAskingForGPTKTerms)
    #expect(model.runners.first { $0.path == preview }?.gptk == .stock(version: "3.0"))

    await model.answerGPTKTerms(accepted: true)
    #expect(!model.isAskingForGPTKTerms)
    #expect(terms.acceptedGPTKTerms)
    #expect(model.runners.first { $0.path == preview }?.gptk == .installed(version: "4.0 beta 3"))

    model.gptkPicks[preview] = Sample.gptkVersions[1].id
    model.setSelected(true, preview, in: .gptk)
    await model.apply()
    #expect(!model.isAskingForGPTKTerms)
    #expect(model.runners.first { $0.path == preview }?.gptk == .installed(version: "4.0 beta 2"))
}

/// A bottle's GPTK downloads nothing from Apple, so it neither asks for
/// the terms nor lists a download.
@Test @MainActor func aBottlesGPTKAloneAsksForNoTermsAndDownloadsNothing() async {
    let bottle = Sample.bottleRoot.appending(path: "D3DMetal")
    let (model, _) = signedInModel(PreviewEngine(scenario: .typical, stepDelay: .zero), terms: MemoryTermsStore())
    await model.refresh()
    model.setSelected(true, bottle, in: .gptk, on: Sample.crossOverPreview)
    #expect(model.plannedDownloads.isEmpty)
    await model.apply()
    #expect(!model.isAskingForGPTKTerms)
    #expect(model.results[ResultKey(.gptk, bottle, page: Sample.crossOverPreview)] == .done)
}

@Test @MainActor func decliningTheTermsDownloadsNothing() async {
    let terms = MemoryTermsStore()
    let engine = SteppedEngine()
    let (model, _) = signedInModel(engine, terms: terms)
    await tickGPTK(model)
    await model.apply()
    await model.answerGPTKTerms(accepted: false)
    #expect(!model.isAskingForGPTKTerms)
    #expect(!terms.acceptedGPTKTerms)
    #expect(engine.jobs.isEmpty)
    #expect(model.log.last?.text == "Apple's GPTK terms were not accepted; GPTK was left out")
}

@Test @MainActor func applyingWithoutAGPTKDownloadAsksForNoTerms() async {
    let terms = MemoryTermsStore()
    let (model, _) = signedInModel(PreviewEngine(scenario: .fresh, stepDelay: .zero), terms: terms)
    await model.refresh()
    model.setSelected(true, preview, in: .wine)
    await model.apply()
    #expect(!model.isAskingForGPTKTerms)
    #expect(model.results[ResultKey(.wine, preview)] == .done)
}

// MARK: - Download progress and cancel

@Test @MainActor func progressShowsWhileDownloadingAndEndsWithTheStep() async {
    let engine = SteppedEngine()
    let (model, _) = signedInModel(engine)
    await tickGPTK(model)
    let apply = Task { await model.apply() }
    #expect(await eventually { engine.latest != nil })

    let half = DownloadProgress(received: 50, total: 100)
    engine.latest?.yield(.progress(half))
    #expect(await eventually { model.download?.progress == half })
    engine.latest?.yield(.step("Opening the disk image"))
    #expect(await eventually { model.run == .running(step: "Opening the disk image") })
    #expect(model.download == nil)

    engine.latest?.yield(.progress(half))
    #expect(await eventually { model.download?.progress == half })
    engine.latest?.yield(.finished(target: preview, .done))
    engine.latest?.finish()
    await apply.value
    #expect(model.download == nil)
}

@Test @MainActor func cancellingAsksTheEngineAndKeepsEveryTargetReported() async {
    let engine = SteppedEngine()
    let (model, _) = signedInModel(engine)
    await tickGPTK(model)
    let apply = Task { await model.apply() }
    #expect(await eventually { engine.latest != nil })

    model.cancelRun()
    model.cancelRun()
    #expect(engine.latestCancellation?.isCancelled == true)
    #expect(model.isCancelling)
    #expect(model.log.filter { $0.text == "Cancelling" }.count == 1)

    engine.latest?.yield(.finished(target: preview, .unchanged))
    engine.latest?.finish()
    await apply.value
    #expect(!model.isCancelling)
    #expect(model.results[ResultKey(.gptk, preview)] == .unchanged)
    #expect(model.run == .finished(Tally(unchanged: 1)))
}

@Test @MainActor func aJobTheEngineEndsAsCancelledLeavesItsTargetsToDo() async {
    let engine = SteppedEngine()
    let (model, _) = signedInModel(engine)
    await tickGPTK(model)
    let apply = Task { await model.apply() }
    #expect(await eventually { engine.latest != nil })
    model.cancelRun()

    let sentence = "The install was cancelled before anything changed."
    engine.latest?.finish(throwing: EngineError.cancelled(sentence))
    await apply.value
    #expect(model.results[ResultKey(.gptk, preview)] == .cancelled)
    #expect(model.run == .finished(Tally(cancelled: 1)))
    #expect(model.log.contains { $0.text == sentence })
    #expect(!model.log.contains { $0.text.hasPrefix("Failed") })
    #expect(model.appleSession?.hasAccountCookie == true)
    #expect(!model.isSignInRequested)
}

@Test func aCancellationRunsWhatWaitsOnItOnceAndRunsLateOnesAtOnce() {
    let cancellation = Cancellation()
    let runs = Mutex<[String]>([])
    cancellation.onCancel { runs.withLock { $0.append("early") } }
    #expect(runs.withLock { $0 }.isEmpty)

    cancellation.cancel()
    cancellation.cancel()
    #expect(runs.withLock { $0 } == ["early"])
    #expect(cancellation.isCancelled)

    cancellation.onCancel { runs.withLock { $0.append("late") } }
    #expect(runs.withLock { $0 } == ["early", "late"])
}

@Test @MainActor func cancellingWhenNothingRunsDoesNothing() {
    let (model, _) = signedInModel(SteppedEngine())
    model.cancelRun()
    #expect(!model.isCancelling)
    #expect(model.log.isEmpty)
}

@Test @MainActor func oneCancelStopsEveryJobOfTheApply() async {
    let engine = SteppedEngine()
    let (model, _) = signedInModel(engine)
    await tickGPTK(model)
    model.setSelected(true, preview, in: .dxmt)
    let apply = Task { await model.apply() }
    #expect(await eventually { engine.jobs.count == 1 })
    model.cancelRun()
    #expect(engine.latestCancellation?.isCancelled == true)
    engine.latest?.yield(.finished(target: preview, .unchanged))
    engine.latest?.finish()
    await apply.value
    // The DXMT job was never started; its row is as it was, still to do.
    #expect(engine.jobs.count == 1)
    #expect(model.results[ResultKey(.dxmt, preview)] == .cancelled)
}

@Test(arguments: [
    (DownloadProgress(received: 50, total: 100), 0.5 as Double?),
    (DownloadProgress(received: 0, total: 100), 0),
    (DownloadProgress(received: 150, total: 100), 1),
    (DownloadProgress(received: 50, total: nil), nil),
    (DownloadProgress(received: 50, total: 0), nil),
])
func progressIsAFractionOnlyWhenTheSizeIsKnown(_ progress: DownloadProgress, _ fraction: Double?) {
    #expect(progress.fraction == fraction)
}

// MARK: - Restore without a kept original

@Test @MainActor func aCuveeInstallRestoresOnlyWithItsOriginalKept() async throws {
    let (typical, _) = signedInModel(PreviewEngine(scenario: .typical, stepDelay: .zero))
    await typical.refresh()
    let notKept = try #require(typical.runners.first { $0.path == preview })
    #expect(notKept.gptkOriginalKept == false)
    #expect(!typical.canRestore(runner: notKept, in: .gptk))

    var kept = notKept
    kept.gptkOriginalKept = true
    #expect(typical.canRestore(runner: kept, in: .gptk))
    var unreported = notKept
    unreported.gptkOriginalKept = nil
    #expect(typical.canRestore(runner: unreported, in: .gptk))
}

// MARK: - The sample engine

private func events(of job: Job, on engine: PreviewEngine, cancellation: Cancellation = Cancellation()) async throws
    -> [JobEvent]
{
    var events: [JobEvent] = []
    for try await event in engine.run(job, cancellation: cancellation) { events.append(event) }
    return events
}

private func install(_ runners: [URL] = [preview]) -> Job {
    .installGPTK(version: Sample.gptkVersions[0], session: session, runners: runners, bottles: [])
}

@Test func theSampleDownloadReportsItsProgressToTheEnd() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    let progress = try await events(of: install(), on: engine).compactMap { event -> DownloadProgress? in
        if case .progress(let now) = event { return now }
        return nil
    }
    #expect(progress.count == Sample.downloadParts + 1)
    #expect(progress.first == DownloadProgress(received: 0, total: PreviewEngine.diskImageSize))
    #expect(
        progress.last == DownloadProgress(received: PreviewEngine.diskImageSize, total: PreviewEngine.diskImageSize))
    #expect(progress.map(\.received) == progress.map(\.received).sorted())
}

@Test func aSampleDownloadWithoutASizeSaysSo() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, diskImageSize: nil)
    let totals = try await events(of: install(), on: engine).compactMap { event -> Int64?? in
        if case .progress(let now) = event { return now.total }
        return nil
    }
    #expect(!totals.isEmpty)
    #expect(totals.allSatisfy { $0 == nil })
}

@Test func aCancelledSampleInstallLeavesEveryTargetToDo() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    let cancellation = Cancellation()
    cancellation.cancel()
    let events = try await events(of: install([preview, Sample.crossOver]), on: engine, cancellation: cancellation)
    #expect(events.contains(.log("Download cancelled; the partial file was removed.")))
    #expect(
        events.filter {
            if case .finished = $0 { return true }
            return false
        } == [.finished(target: preview, .cancelled), .finished(target: Sample.crossOver, .cancelled)])
    #expect(try await engine.listRunners().first { $0.path == preview }?.gptk == .stock(version: "3.0"))
}

@Test func aCancelledSampleJobWithoutADownloadLeavesEachTargetToDo() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let cancellation = Cancellation()
    cancellation.cancel()
    let events = try await events(
        of: .applyWineIdentity(runner: preview, bottles: []), on: engine, cancellation: cancellation)
    #expect(events.contains(.log("CrossOver Preview.app: left as it was, cancelled")))
    #expect(events.last == .finished(target: preview, .cancelled))
    #expect(try await engine.listRunners().first { $0.path == preview }?.wine == .patchedEarlierIdentity)
}

@Test func theSampleRefusesARestoreWithoutAKeptOriginal() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let events = try await events(of: .restoreGPTK(runners: [preview], bottles: []), on: engine)
    #expect(events.contains(.finished(target: preview, .refused(Sample.noOriginalKept))))
    #expect(try await engine.listRunners().first { $0.path == preview }?.gptk == .installed(version: "4.0 beta 3"))
}

@Test func aSampleInstallOverCrossOversOwnKeepsIt() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    #expect(try await engine.listRunners().first { $0.path == preview }?.gptkOriginalKept == nil)
    _ = try await events(of: install(), on: engine)
    let runner = try await engine.listRunners().first { $0.path == preview }
    #expect(runner?.gptkOriginalKept == true)
    #expect(runner?.gptk == .installed(version: "4.0 beta 3"))
}

@Test func aSampleInstallOverAnotherKeepsWhatWasKept() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    _ = try await events(of: install(), on: engine)
    #expect(try await engine.listRunners().first { $0.path == preview }?.gptkOriginalKept == false)
}

@Test func aSampleInstallWithAnEndedSessionNeedsSignIn() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, acceptsSession: false)
    await #expect(throws: Sample.signInNeeded) { _ = try await events(of: install(), on: engine) }
}

// MARK: - Apple's cookies

/// Values no log line, error or description may ever show.
private let accountValue = "account-value-7f3a"
private let trustValue = "trust-value-91c4"

private let day: TimeInterval = 24 * 60 * 60
/// The tests' "now": before the sample's renewal date, so a cookie the
/// sample renews is alive.
private let clock = Sample.renewedUntil - 30 * day

/// A clock a test moves by hand.
private final class TestClock: Sendable {
    private let time = Mutex(clock)
    var now: Date { time.withLock { $0 } }
    func advance(to date: Date) { time.withLock { $0 = date } }
}

private func cookie(_ name: String, _ value: String, expires: Date? = nil) -> SessionCookie {
    SessionCookie(
        name: name, value: value, domain: ".apple.com", path: "/account", expires: expires, secure: true,
        httpOnly: false)
}

private func cookieSession(account expires: Date? = clock + day, trust: Date? = clock + 30 * day) -> AppleSession {
    AppleSession(
        cookies: [cookie("myacinfo", accountValue, expires: expires), cookie("DES123", trustValue, expires: trust)],
        signedInAt: .distantPast)
}

@MainActor
private func cookieModel(
    _ engine: any PatchEngine, _ start: AppleSession = cookieSession(), clock: TestClock = TestClock()
) -> (AppModel, MemorySessionStore) {
    let store = MemorySessionStore(start)
    let model = AppModel(
        engine: engine, sessionStore: store, termsStore: MemoryTermsStore(accepted: true), isSampleData: true,
        now: { clock.now })
    return (model, store)
}

@Test func aRenewedCookieTakesItsNewValueAndDateAndKeepsItsPlace() {
    let renewed = cookieSession().merging([
        ReturnedCookie(
            name: "myacinfo", value: "new", domain: "elsewhere.apple.com", path: "/", expires: clock + 2 * day),
        ReturnedCookie(name: "DES123", value: trustValue, domain: ".apple.com", expires: clock + 30 * day),
    ])
    let account = renewed.cookies[0]
    #expect(account.value == "new")
    #expect(account.expires == clock + 2 * day)
    #expect(account.domain == ".apple.com" && account.path == "/account" && account.secure && !account.httpOnly)
    // Handed back as it was handed in: unchanged.
    #expect(renewed.cookies[1] == cookieSession().cookies[1])
}

@Test func aCookieTakesExactlyTheDateHandedBackNoneIncluded() {
    let merged = cookieSession().merging([
        ReturnedCookie(name: "myacinfo", value: accountValue, domain: ".apple.com", expires: clock + day),
        ReturnedCookie(name: "DES123", value: trustValue, domain: ".apple.com", expires: nil),
    ])
    #expect(merged.cookies[1].expires == nil)
    #expect(merged.cookies[0] == cookieSession().cookies[0])
}

@Test func aCookieRenewedAsASessionCookieLosesItsDate() {
    let renewed = cookieSession().merging([
        ReturnedCookie(name: "myacinfo", value: "new", domain: ".apple.com", expires: nil),
        ReturnedCookie(name: "DES123", value: trustValue, domain: ".apple.com", expires: nil),
    ])
    #expect(renewed.cookies[0].expires == nil)
}

@Test func aCookieSetAgainWithTheSameValueTakesItsNewDate() {
    let renewed = cookieSession().merging([
        ReturnedCookie(name: "myacinfo", value: accountValue, domain: ".apple.com", expires: clock + 9 * day),
        ReturnedCookie(name: "DES123", value: trustValue, domain: ".apple.com", expires: nil),
    ])
    #expect(renewed.cookies[0].expires == clock + 9 * day)
}

@Test func aCookieTheEngineNoLongerHoldsIsRemovedAndANewOneIsAddedAsSet() throws {
    let merged = cookieSession().merging([
        ReturnedCookie(name: "myacinfo", value: accountValue, domain: ".apple.com", expires: clock + day),
        ReturnedCookie(
            name: "ADCDownloadAuth", value: "download", domain: "apple.com", path: "/dl", expires: clock + day),
        ReturnedCookie(name: "DES999", value: "t", domain: "idmsa.apple.com", expires: nil, httpOnly: false),
        ReturnedCookie(name: "DES999", value: "again", domain: "idmsa.apple.com", expires: nil, httpOnly: false),
    ])
    #expect(merged.cookies.map(\.name) == ["myacinfo", "ADCDownloadAuth", "DES999"])
    #expect(
        merged.cookies[1]
            == SessionCookie(
                name: "ADCDownloadAuth", value: "download", domain: "apple.com", path: "/dl", expires: clock + day,
                secure: true, httpOnly: true))
    #expect(merged.cookies[2].httpOnly == false)
}

@Test(arguments: [
    (clock - 1, false), (clock, false), (clock + 1, true), (nil as Date?, true),
])
func aCookieExpiredByNowIsDropped(_ expires: Date?, _ kept: Bool) {
    let session = cookieSession(account: clock + day, trust: expires).droppingExpired(at: clock)
    #expect(session.cookies.contains { $0.name == "DES123" } == kept)
    #expect(session.hasAccountCookie)
}

@Test @MainActor func anExpiredAccountCookieAsksForTheSheetWithoutAskingApple() async throws {
    let engine = SteppedEngine()
    let (model, store) = cookieModel(engine, cookieSession(account: clock - 1))
    await model.refresh()
    #expect(engine.listings.isEmpty)
    #expect(model.gptkVersions == .signInNeeded(AppModel.signInExpired))
    #expect(model.isSignInRequested)
    #expect(try store.load() == nil)

    await model.signedIn(with: [cookie("myacinfo", "fresh", expires: clock + day)])
    #expect(engine.listings.count == 1)
    #expect(model.gptkVersions == .loaded(Sample.gptkVersions))
}

@Test @MainActor func aMissingAccountCookieAsksForTheSheetWithoutAskingApple() async {
    let engine = SteppedEngine()
    let start = AppleSession(cookies: [cookie("DES123", trustValue)], signedInAt: .distantPast)
    let (model, _) = cookieModel(engine, start)
    await model.refresh()
    #expect(engine.listings.isEmpty)
    #expect(model.isSignInRequested)
}

@Test @MainActor func anExpiredCookieIsDroppedBeforeTheCallAndFromTheStore() async throws {
    // No hand-back, so only the drop before the call can remove it.
    let engine = SteppedEngine(handsCookiesBack: false)
    let (model, store) = cookieModel(engine, cookieSession(trust: clock - day))
    await model.refresh()
    #expect(engine.listings.first?.cookies.map(\.name) == ["myacinfo"])
    #expect(try store.load()?.cookies.map(\.name) == ["myacinfo"])
    #expect(model.appleSession?.cookies.map(\.name) == ["myacinfo"])
}

@Test @MainActor func aRenewedAccountCookieIsSaved() async throws {
    let (model, store) = cookieModel(PreviewEngine(scenario: .fresh, stepDelay: .zero))
    await model.refresh()
    let account = try #require(try store.load()?.cookies.first { $0.name == "myacinfo" })
    #expect(account.value == Sample.renewedAccountValue)
    #expect(account.expires == Sample.renewedUntil)
    #expect(account.path == "/account")
    #expect(model.appleSession == (try store.load()))
}

@Test @MainActor func aDownloadsOwnCookieIsSavedWithItsDate() async throws {
    let (model, store) = cookieModel(PreviewEngine(scenario: .fresh, stepDelay: .zero))
    await tickGPTK(model)
    await model.apply()
    let auth = try #require(try store.load()?.cookies.first { $0.name == Sample.downloadAuth })
    #expect(auth.domain == "apple.com")
    #expect(auth.expires == Sample.renewedUntil.addingTimeInterval(Sample.downloadAuthLifetime))
    #expect(!auth.httpOnly)
}

@Test @MainActor func aFailedCallsRenewedCookiesAreSavedToo() async throws {
    let (model, store) = cookieModel(PreviewEngine(scenario: .fresh, stepDelay: .zero, appleAnswer: .notEntitled))
    await model.refresh()
    #expect(model.gptkVersions == .notEntitled(Sample.notEntitled))
    #expect(try store.load()?.cookies.first { $0.name == "myacinfo" }?.value == Sample.renewedAccountValue)
}

@Test @MainActor func anInstallsReturnedCookiesAreSavedEvenWhenItFails() async throws {
    let engine = SteppedEngine()
    let (model, store) = cookieModel(engine)
    await tickGPTK(model)
    let apply = Task { await model.apply() }
    #expect(await eventually { engine.jobs.count == 1 })
    engine.latest?.yield(
        .cookies([
            ReturnedCookie(name: "myacinfo", value: "after-install", domain: ".apple.com", expires: clock + 3 * day),
            ReturnedCookie(name: "DES123", value: trustValue, domain: ".apple.com", expires: nil),
        ]))
    engine.latest?.finish(throwing: EngineError.failed("The file Apple sent is not a disk image."))
    await apply.value
    let account = try #require(try store.load()?.cookies.first { $0.name == "myacinfo" })
    #expect(account.value == "after-install")
    #expect(account.expires == clock + 3 * day)
}

@Test @MainActor func anInstallWithAnExpiredAccountCookieWaitsForASignIn() async throws {
    let engine = SteppedEngine(handsCookiesBack: false)
    let time = TestClock()
    let (model, _) = cookieModel(engine, clock: time)
    await tickGPTK(model)
    // Listed while alive; past its date by the time of the install.
    time.advance(to: clock + day)
    await model.apply()
    #expect(engine.jobs.isEmpty)
    #expect(model.results[ResultKey(.gptk, preview)] == .failed(AppModel.signInExpired))
    #expect(model.run == .finished(Tally(failed: 1)))
    #expect(model.isSignInRequested)

    let signIn = Task { await model.signedIn(with: [cookie("myacinfo", "fresh", expires: nil)]) }
    #expect(await eventually { engine.jobs.count == 1 })
    engine.latest?.yield(.finished(target: preview, .done))
    engine.latest?.finish()
    await signIn.value
    #expect(model.results[ResultKey(.gptk, preview)] == .done)
}

@Test @MainActor func noCookieValueReachesTheLogOrAnyMessage() async throws {
    let (model, _) = cookieModel(PreviewEngine(scenario: .fresh, stepDelay: .zero, appleAnswer: .notEntitled))
    await model.refresh()
    await model.signedIn(with: cookieSession().cookies)
    model.setSelected(true, preview, in: .gptk)
    await model.apply()
    let returned = ReturnedCookie(name: "myacinfo", value: accountValue, domain: ".apple.com", expires: nil)
    let shown =
        model.log.map(\.text) + [model.notice ?? "", "\(model.gptkVersions)", "\(model.results)"]
        + [
            returned.description, returned.debugDescription, String(reflecting: returned),
            "\(JobEvent.cookies([returned]))",
        ]
    for text in shown {
        #expect(!text.contains(accountValue) && !text.contains(trustValue), "\(text)")
        #expect(!text.contains(Sample.renewedAccountValue) && !text.contains("sample-download-auth"), "\(text)")
    }
}

@Test func aSignInKeepsOneCookiePerNameWithTheMostSpecificDomain() {
    let kept = AppleSession.appleCookies(from: [
        SessionCookie(name: "myacinfo", value: "broad", domain: ".apple.com"),
        SessionCookie(name: "DSESSIONID", value: "first", domain: "developer.apple.com"),
        SessionCookie(name: "myacinfo", value: "narrow", domain: "idmsa.apple.com"),
        SessionCookie(name: "myacinfo", value: "broad again", domain: "apple.com"),
        SessionCookie(name: "DSESSIONID", value: "tie", domain: ".developer.apple.com"),
    ])
    #expect(kept.map(\.name) == ["myacinfo", "DSESSIONID"])
    #expect(kept.map(\.value) == ["narrow", "first"])
}

/// Writes to a defaults suite of its own, to show the acceptance outlives
/// the store that recorded it, as it does a launch.
@Test func acceptedTermsAreKeptInTheDefaults() throws {
    try withTemporaryDefaults { suite, _ in
        #expect(!DefaultsTermsStore(suiteName: suite).acceptedGPTKTerms)
        DefaultsTermsStore(suiteName: suite).acceptGPTKTerms()
        #expect(DefaultsTermsStore(suiteName: suite).acceptedGPTKTerms)
    }
}
