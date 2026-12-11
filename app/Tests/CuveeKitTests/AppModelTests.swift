import Foundation
import Testing

@testable import CuveeKit

// MARK: - Helpers

@MainActor
private func model(
    _ scenario: PreviewEngine.Scenario = .typical,
    failing: Set<URL> = [],
    session: AppleSession? = nil,
    cards: [URL: CuveeKit.Card] = [:]
) -> (AppModel, PreviewEngine, MemorySessionStore) {
    let engine = PreviewEngine(scenario: scenario, stepDelay: .zero, failing: failing)
    let store = MemorySessionStore(session)
    // Apple's terms are accepted, so a GPTK install runs at once; the terms
    // themselves are tested on their own.
    let terms = MemoryTermsStore(accepted: true)
    return (
        AppModel(
            engine: engine, sessionStore: store, termsStore: terms, cardStore: MemoryCardStore(cards),
            isSampleData: true),
        engine, store
    )
}

private let signedIn = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")],
    signedInAt: .distantPast
)

/// How long `BlockingEngine` waits to be released before giving up: far
/// beyond any scheduling delay, so only an engine that holds the main actor,
/// which the release can then never reach, runs out of it.
private let releaseTimeout: DispatchTimeInterval = .seconds(10)

/// The engine gave up waiting for `release()`.
private struct NeverReleased: Error {}

/// An engine whose runner listing blocks its thread, the way the UniFFI
/// bindings do, run through `offMainThread` as the real one must. It stays
/// blocked until the test calls `release()`, so a test controls how long the
/// engine is busy instead of guessing how long scheduling takes.
private struct BlockingEngine: PatchEngine {
    /// Yields once when the blocking work begins.
    let entered: AsyncStream<Void>
    private let enter: AsyncStream<Void>.Continuation
    private let gate = DispatchSemaphore(value: 0)

    init() {
        (entered, enter) = AsyncStream.makeStream(of: Void.self)
    }

    /// Lets the blocked listing return.
    func release() { gate.signal() }

    func listRunners() async throws -> [Runner] {
        try await offMainThread { [enter, gate] in
            enter.yield()
            if gate.wait(timeout: .now() + releaseTimeout) == .timedOut {
                throw NeverReleased()
            }
            return []
        }
    }
    func inspectRunner(at url: URL) async throws -> Runner { throw EngineError.notImplemented("") }
    func listBottles() async throws -> [Bottle] { [] }
    func inspectBottle(at url: URL) async throws -> Bottle { throw EngineError.notImplemented("") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { AsyncThrowingStream { $0.finish() } }
}

/// An engine whose jobs end without a word about their targets.
private struct SilentEngine: PatchEngine {
    let inner = PreviewEngine(scenario: .fresh, stepDelay: .zero)

    func listRunners() async throws -> [Runner] { try await inner.listRunners() }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        AsyncThrowingStream { continuation in
            continuation.yield(.step("Working"))
            continuation.finish()
        }
    }
}

/// Lists like the sample engine, records every job, and ends each job the
/// way `script` says.
private final class ScriptedRunEngine: PatchEngine, @unchecked Sendable {
    let inner: PreviewEngine
    let script: @Sendable (Job, AsyncThrowingStream<JobEvent, any Error>.Continuation) -> Void
    private let lock = NSLock()
    private var recorded: [Job] = []

    init(
        _ scenario: PreviewEngine.Scenario,
        script: @escaping @Sendable (Job, AsyncThrowingStream<JobEvent, any Error>.Continuation) -> Void
    ) {
        inner = PreviewEngine(scenario: scenario, stepDelay: .zero)
        self.script = script
    }

    /// Every job the model ran, in order.
    var jobs: [Job] { lock.withLock { recorded } }

    func listRunners() async throws -> [Runner] { try await inner.listRunners() }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        lock.withLock { recorded.append(job) }
        return AsyncThrowingStream { script(job, $0) }
    }
}

/// Ends every target as done, like a restore that worked.
private func finishesEverything(_ job: Job, _ continuation: AsyncThrowingStream<JobEvent, any Error>.Continuation) {
    for target in job.targets { continuation.yield(.finished(target: target, .done)) }
    continuation.finish()
}

private struct JobFailed: Error, LocalizedError {
    var errorDescription: String? { "the engine stopped" }
}

private let steam = Sample.bottleRoot.appending(path: "Steam")
private let d3dMetalBottle = Sample.bottleRoot.appending(path: "D3DMetal")
private let dxmtBottle = Sample.bottleRoot.appending(path: "DXMT")

// MARK: - Threading

@Test @MainActor func blockingWorkRunsOffTheMainThread() async throws {
    let ranOnMain = try await offMainThread { Thread.isMainThread }
    #expect(!ranOnMain)
}

@Test @MainActor func windowStaysResponsiveWhileTheEngineBlocks() async throws {
    let engine = BlockingEngine()
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: false)
    let refresh = Task { await model.refresh() }
    for await _ in engine.entered { break }
    // The engine stays blocked until released, so this runs only if the main
    // actor is free while it is busy; an engine holding the main actor would
    // time out first and the detection would have failed.
    let loadingWhileBlocked = await Task { @MainActor in model.detection.isLoading }.value
    engine.release()
    await refresh.value
    #expect(loadingWhileBlocked)
    #expect(model.detection.value != nil)
}

// MARK: - Detection never invents state

@Test @MainActor func engineFailureShowsNoRows() async throws {
    // The runner lists fine and the bottles do not: the window shows the
    // engine's sentence and no half of the world.
    let world = try MadeUpWorld()
    try world.addCrossOver()
    try world.breakBottlesFolder()
    let model = AppModel(engine: world.offline, sessionStore: MemorySessionStore(), isSampleData: false)
    await model.refresh()
    #expect(model.detection.failure?.contains(BackendEngine.path(of: world.bottles)) == true)
    #expect(model.runners.isEmpty)
    #expect(model.bottles.isEmpty)
}

@Test @MainActor func handPickedRunnerSurvivesRefresh() async throws {
    let (model, _, _) = model(.empty)
    await model.refresh()
    let picked = URL(filePath: "/Volumes/Games/CrossOver.app", directoryHint: .isDirectory)
    await model.addRunner(at: picked)
    await model.refresh()
    #expect(model.runners.map(\.path) == [picked])
    #expect(model.runners.first?.pickedByHand == true)
}

@Test @MainActor func pickingSomethingThatIsNotARunnerSaysSo() async throws {
    let (model, _, _) = model(.empty)
    await model.addRunner(at: URL(filePath: "/tmp/notes.txt"))
    #expect(model.runners.isEmpty)
    #expect(model.notice?.contains("notes.txt") == true)
}

// MARK: - Picking by hand

@Test @MainActor func pickingAListedRunnerReplacesItsRow() async {
    let (model, _, _) = model(.typical)
    await model.refresh()
    await model.addRunner(at: Sample.crossOverPreview)
    #expect(model.runners.filter { $0.path == Sample.crossOverPreview }.count == 1)
    #expect(model.runners.count == Sample.make(.typical).runners.count)
}

@Test @MainActor func pickingAListedBottleKeepsItsStateAndTheOthers() async {
    let (model, _, _) = model(.typical)
    await model.refresh()
    await model.addBottle(at: dxmtBottle)
    #expect(model.bottles.count == 2)
    #expect(model.bottles.filter { $0.path == dxmtBottle }.map(\.backend) == [.dxmt])
}

// MARK: - Eligibility

@Test @MainActor func eligibilityFollowsTheWineState() async throws {
    let (model, _, _) = model(.allStates)
    await model.refresh()
    let byName = Dictionary(uniqueKeysWithValues: model.runners.map { ($0.name, $0) })

    // Patched for another identity but running: the blocker wins.
    let running = try #require(byName["CrossOver"])
    guard case .unavailable(let reason) = model.eligibility(of: running, in: .wine) else {
        Issue.record("a running app must not be patchable")
        return
    }
    #expect(reason.contains("is running"))

    let preview = try #require(byName["CrossOver Preview"])
    let yaagl = try #require(byName["Yaagl OS"])
    #expect(model.eligibility(of: preview, in: .wine) == .available)
    // Partly patched: applying finishes the job.
    #expect(model.eligibility(of: yaagl, in: .wine) == .available)
}

@Test @MainActor func patchedForAnotherIdentityCanBePatchedAgain() async throws {
    let (model, _, _) = model(.allStates)
    await model.refresh()
    var runner = try #require(model.runners.first { $0.name == "CrossOver" })
    runner.blockers = []
    #expect(model.eligibility(of: runner, in: .wine) == .available)
}

@Test @MainActor func patchedRunnerCanBePatchedAgainAndRestored() async throws {
    let (model, _, _) = model(.fresh)
    await model.refresh()
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    await model.apply()
    let preview = try #require(model.runners.first { $0.name == "CrossOver Preview" })
    guard case .redo = model.eligibility(of: preview, in: .wine) else {
        Issue.record("a patched runner must be offered again, saying so")
        return
    }
    #expect(model.canRestore(runner: preview, in: .wine))
}

@Test @MainActor func unsupportedBuildIsNotOffered() async throws {
    let (model, _, _) = model(.typical)
    await model.refresh()
    let old = URL(filePath: "/Applications/CrossOver 26.app", directoryHint: .isDirectory)
    await model.addRunner(at: old)
    let runner = try #require(model.runners.first { $0.path == old })
    #expect(
        model.eligibility(of: runner, in: .wine)
            == .unavailable("CrossOver 26 26.1's Wine: not supported yet, left as shipped."))
    #expect(!model.canRestore(runner: runner, in: .wine))
}

@Test @MainActor func neverOpenedBundleAsksToBeOpenedFirst() async throws {
    let (model, _, _) = model(.fresh)
    await model.refresh()
    let crossOver = try #require(model.runners.first { $0.name == "CrossOver" })
    guard case .unavailable(let reason) = model.eligibility(of: crossOver, in: .wine) else {
        Issue.record("a never-opened bundle must not be patchable")
        return
    }
    #expect(reason.contains("never been opened"))
}

@Test @MainActor func sectionsShowBottlesOfTheirBackend() async throws {
    let (model, _, _) = model(.typical)
    await model.refresh()
    #expect(model.bottles(in: .gptk).map(\.name) == ["D3DMetal"])
    #expect(model.bottles(in: .dxmt).map(\.name) == ["DXMT"])
    #expect(model.bottles(in: .wine).isEmpty)
    #expect(model.runners(in: .gptk).map(\.kind) == [.crossover])
}

@Test @MainActor func handPickedBottleShowsInEverySection() async throws {
    let (model, _, _) = model(.empty)
    await model.addBottle(at: URL(filePath: "/tmp/Other", directoryHint: .isDirectory))
    #expect(model.bottles(in: .gptk).count == 1)
    #expect(model.bottles(in: .dxmt).count == 1)
}

@Test @MainActor func aComponentAlreadyAtTheChosenVersionCanBeInstalledAgain() async throws {
    let (model, _, _) = model(.typical, session: signedIn)
    await model.refresh()
    let preview = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    #expect(
        model.eligibility(of: preview, in: .gptk)
            == .redo("Already has 4.0 beta 3. Ticking it installs it again from scratch."))
    model.gptkPicks[Sample.crossOverPreview] = Sample.gptkVersions[1].id
    #expect(
        model.eligibility(of: preview, in: .gptk)
            == .change("install \(Sample.gptkVersions[1].version) in place of 4.0 beta 3"))
}

@Test @MainActor func dxmtCanBeAppliedOnceItsBuildsAreListed() async {
    let (model, _, _) = model(.fresh)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    #expect(model.applyBlockedReason == "Waiting for the list of DXMT builds.")
    await model.loadDXMTBuilds()
    #expect(model.applyBlockedReason == nil)
}

// MARK: - Planning

@Test @MainActor func winePatchTakesTheBottlesOfItsFamily() async throws {
    let (model, _, _) = model(.fresh)
    await model.refresh()
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    #expect(
        model.plannedJobs() == [
            .applyWineIdentity(runner: Sample.crossOverPreview, bottles: [Sample.bottleRoot.appending(path: "Steam")])
        ])
}

@Test @MainActor func gptkNeedsSignInBeforeApply() async throws {
    let (model, _, _) = model(.fresh)
    await model.refresh()
    model.setSelected(true, Sample.crossOverPreview, in: .gptk)
    #expect(model.applyBlockedReason == "Sign in with Apple to install GPTK.")
    #expect(model.plannedJobs().isEmpty)
}

@Test @MainActor func gptkDefaultsToTheLatestVersion() async throws {
    let (model, _, _) = model(.fresh, session: signedIn)
    await model.refresh()
    let preview = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    #expect(model.chosenGPTKVersion(for: preview)?.version == "4.0 beta 3")
    model.gptkPicks[Sample.crossOverPreview] = Sample.gptkVersions[2].id
    #expect(model.chosenGPTKVersion(for: preview)?.version == "3.0")
}

@Test @MainActor func dxmtDefaultsToTheLatestRelease() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    // CrossOver Preview holds the v0.71 it shipped with; the picker starts
    // on the newest release all the same.
    let builds = try #require(model.dxmtBuilds.value)
    let preview = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    #expect(model.chosenDXMTBuild(for: preview) == builds.first(where: \.isRelease))
    #expect(model.chosenDXMTBuild(for: preview)?.shortName == "v0.80")
}

@Test @MainActor func dxmtReleaseIsChosenEvenWhenCommitsComeFirst() async throws {
    let model = AppModel(engine: CommitsFirstEngine(), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.loadDXMTBuilds()
    // A runner with no DXMT of its own starts on the newest release.
    #expect(model.dxmtStableBuilds.first?.shortName == "v0.80")
}

private struct CommitsFirstEngine: PatchEngine {
    func listRunners() async throws -> [Runner] { [] }
    func inspectRunner(at url: URL) async throws -> Runner { throw EngineError.notImplemented("") }
    func listBottles() async throws -> [Bottle] { [] }
    func inspectBottle(at url: URL) async throws -> Bottle { throw EngineError.notImplemented("") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing {
        DXMTListing(builds: Sample.dxmtBuilds.filter { !$0.isRelease } + Sample.dxmtBuilds.filter(\.isRelease))
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { AsyncThrowingStream { $0.finish() } }
}

@Test @MainActor func aRowPatchedByApplyCanBeTickedAndAppliedAgain() async throws {
    let (model, _, _) = model(.fresh)
    await model.refresh()
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    await model.apply()
    // Applied: the ticks are spent and the row is now patched.
    #expect(model.tickedCount == 0)
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    await model.refresh()
    // A patched row keeps its tick, and Apply does it again.
    #expect(model.isSelected(Sample.crossOverPreview, in: .wine))
    #expect(
        model.plannedJobs() == [
            .applyWineIdentity(runner: Sample.crossOverPreview, bottles: [Sample.bottleRoot.appending(path: "Steam")])
        ])
    await model.apply()
    // Done again for the same card: written again, and nothing differs.
    #expect(model.results[ResultKey(.wine, Sample.crossOverPreview)] == .unchanged)
}

// MARK: - Running

@Test @MainActor func applyReportsEachTargetAndRechecksTheDisk() async throws {
    let (model, _, _) = model(.fresh)
    await model.refresh()
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    await model.apply()
    #expect(model.results[ResultKey(.wine, Sample.crossOverPreview)] == .done)
    #expect(model.run == .finished(Tally(runners: Count(changed: 1), bottles: Count(changed: 1))))
    // The new state comes from asking the engine again, not from the result.
    #expect(model.runners.first { $0.path == Sample.crossOverPreview }?.wine == .patched)
    #expect(model.log.contains { $0.text.hasPrefix("Finished") })
}

@Test @MainActor func oneFailedTargetDoesNotHideTheOthers() async throws {
    let locked = Sample.bottleRoot.appending(path: "Steam")
    let (model, _, _) = model(.fresh, failing: [locked])
    await model.refresh()
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    await model.apply()
    #expect(model.results[ResultKey(.wine, Sample.crossOverPreview)] == .done)
    guard case .failed = model.results[ResultKey(.wine, locked)] else {
        Issue.record("the locked bottle must report its failure")
        return
    }
    #expect(model.run == .finished(Tally(runners: Count(changed: 1), bottles: Count(failed: 1))))
}

@Test @MainActor func targetWithoutAResultIsReportedAsFailed() async throws {
    let model = AppModel(engine: SilentEngine(), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    await model.apply()
    #expect(model.results[ResultKey(.wine, Sample.crossOverPreview)] == .failed("The engine did not report a result."))
}

@Test @MainActor func restoreRunsAJobForThatRow() async throws {
    let (model, _, _) = model(.typical)
    await model.refresh()
    await model.restore(Sample.crossOverPreview, in: .wine)
    #expect(model.results[ResultKey(.wine, Sample.crossOverPreview)] == .done)
    #expect(model.runners.first { $0.path == Sample.crossOverPreview }?.wine == .original)
}

@Test @MainActor func gptkInstallUsesTheChosenVersionAndSession() async throws {
    let (model, _, _) = model(.fresh, session: signedIn)
    await model.refresh()
    model.gptkPicks[Sample.crossOverPreview] = Sample.gptkVersions[1].id
    model.setSelected(true, Sample.crossOverPreview, in: .gptk)
    // The listing renewed the session; the install takes it as it is now.
    let session = try #require(model.appleSession)
    #expect(
        model.plannedJobs() == [
            .installGPTK(
                version: Sample.gptkVersions[1], session: session, runners: [Sample.crossOverPreview], bottles: [])
        ])
    await model.apply()
    #expect(model.runners.first { $0.path == Sample.crossOverPreview }?.gptk == .installed(version: "4.0 beta 2"))
}

@Test @MainActor func aBottlesGPTKTickedAloneGoesToTheEngineAsBottlesAlone() async throws {
    let (model, _, _) = model(.typical, session: signedIn)
    await model.refresh()
    // The engine copies from the CrossOver of the page, which holds
    // Cuvee's GPTK.
    let preview = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    #expect(AppModel.isCuveeInstall(preview.gptk))
    let bottle = try #require(model.bottles.first { $0.path == d3dMetalBottle })
    #expect(model.eligibility(of: bottle, in: .gptk, on: preview).canTick)
    model.setSelected(true, d3dMetalBottle, in: .gptk, on: preview.path)
    let jobs = model.plannedJobs()
    guard jobs.count == 1, case .installGPTK(_, _, let runners, let bottles, let source, _) = jobs[0] else {
        Issue.record("expected one GPTK install, got \(jobs)")
        return
    }
    #expect(runners.isEmpty)
    #expect(bottles == [d3dMetalBottle])
    #expect(source == preview.path)
}

@Test @MainActor func aBottlesGPTKTickedWithItsCrossOversIdentityStillGoesAsBottlesAlone() async throws {
    let (model, _, _) = model(.typical, session: signedIn, cards: previewOnDXMTsCard)
    await model.refresh()
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    model.setSelected(true, d3dMetalBottle, in: .gptk, on: Sample.crossOverPreview)
    let jobs = model.plannedJobs()
    // The GPTK job names no runner, only the CrossOver the bottle copies
    // from; the identity follows it.
    guard jobs.count == 2, case .installGPTK(_, _, let runners, let bottles, _, _) = jobs[0],
        case .applyWineIdentity(let runner, _, _) = jobs[1]
    else {
        Issue.record("expected one GPTK install, then the identity, got \(jobs)")
        return
    }
    #expect(runner == Sample.crossOverPreview)
    #expect(runners.isEmpty)
    #expect(bottles == [d3dMetalBottle])
}

@Test @MainActor func restoringABottleRowSendsItAsABottle() async {
    let engine = ScriptedRunEngine(.typical, script: finishesEverything)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await model.restore(d3dMetalBottle, in: .gptk)
    await model.restore(dxmtBottle, in: .dxmt)
    await model.restore(Sample.crossOverPreview, in: .gptk)
    #expect(
        engine.jobs == [
            .restoreGPTK(runners: [], bottles: [d3dMetalBottle]),
            .restoreDXMT(runners: [], bottles: [dxmtBottle]),
            .restoreGPTK(runners: [Sample.crossOverPreview], bottles: []),
        ])
}

@Test @MainActor func restoringWineTakesTheBottlesOfThatRunnersFamily() async {
    let engine = ScriptedRunEngine(.typical, script: finishesEverything)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await model.restore(Sample.crossOverPreview, in: .wine)
    #expect(
        engine.jobs == [.restoreWineIdentity(runner: Sample.crossOverPreview, bottles: [d3dMetalBottle, dxmtBottle])])
}

@Test @MainActor func aJobThatStopsCountsEachUnfinishedTargetFailedOnce() async {
    let engine = ScriptedRunEngine(.fresh) { job, continuation in
        if let first = job.targets.first { continuation.yield(.finished(target: first, .done)) }
        continuation.finish(throwing: JobFailed())
    }
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    await model.apply()
    #expect(model.results[ResultKey(.wine, steam)] == .failed("the engine stopped"))
    #expect(model.run == .finished(Tally(runners: Count(changed: 1), bottles: Count(failed: 1))))
}

@Test @MainActor func targetsTheEngineNeverReportedAreCountedAsFailed() async {
    let engine = ScriptedRunEngine(.fresh) { _, continuation in continuation.finish() }
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    await model.apply()
    #expect(model.run == .finished(Tally(runners: Count(failed: 1), bottles: Count(failed: 1))))
}

// MARK: - The log

@Test @MainActor func theLogRecordsPicksAndSignOut() async {
    let (model, _, _) = model(.empty, session: signedIn)
    await model.refresh()
    await model.addRunner(at: Sample.crossOverPreview)
    await model.addBottle(at: steam)
    model.signOut()
    let texts = model.log.map(\.text)
    #expect(texts.contains("Added CrossOver Preview at /Applications/CrossOver Preview.app"))
    #expect(texts.contains { $0.hasPrefix("Added bottle Steam at ") })
    #expect(texts.last == "Signed out of Apple Developer")
}

// MARK: - Apple session

@Test @MainActor func expiredSessionIsForgottenAndSaid() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, acceptsSession: false)
    let store = MemorySessionStore(signedIn)
    let model = AppModel(engine: engine, sessionStore: store, isSampleData: true)
    await model.sessionLoaded()
    #expect(model.appleSession != nil)
    await model.refresh()
    #expect(model.appleSession == nil)
    #expect(try store.load() == nil)
    #expect(model.gptkVersions == .signInNeeded(Sample.signInNeededSentence))
    #expect(model.notice == nil)
}

@Test @MainActor func signInKeepsOnlyAppleCookies() async throws {
    let (model, _, store) = model(.fresh)
    await model.signedIn(with: [
        SessionCookie(name: "myacinfo", value: "a", domain: ".apple.com"),
        SessionCookie(name: "dqsid", value: "b", domain: "developer.apple.com"),
        SessionCookie(name: "tracker", value: "c", domain: ".example.com"),
        SessionCookie(name: "lookalike", value: "d", domain: "notapple.com"),
    ])
    let kept = try #require(try store.load()).cookies.map(\.name)
    #expect(kept == ["myacinfo", "dqsid"])
    #expect(model.gptkVersions.value?.count == 3)
}

@Test @MainActor func signOutDeletesTheStoredSession() async throws {
    let (model, _, store) = model(.fresh, session: signedIn)
    model.signOut()
    #expect(model.appleSession == nil)
    #expect(try store.load() == nil)
}

@Test func signedInOnlyOnTheDownloadsPageWithTheAccountCookie() {
    let account = SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")
    let downloads = URL(string: "https://developer.apple.com/download/all/")
    let signIn = URL(string: "https://idmsa.apple.com/IDMSWebAuth/signin.html?path=%2Fdownload%2Fall%2F")
    #expect(AppleSession.looksSignedIn(at: downloads, cookies: [account]))
    #expect(!AppleSession.looksSignedIn(at: signIn, cookies: [account]))
    #expect(!AppleSession.looksSignedIn(at: downloads, cookies: []))
    #expect(!AppleSession.looksSignedIn(at: URL(string: "https://developer.apple.com/account/"), cookies: [account]))
}

@Test func trustCookiesAreTheDESOnes() {
    let session = AppleSession(
        cookies: [
            SessionCookie(name: "DES58b0eba556d80ed2b98707e15ffafd344", value: "t", domain: "idmsa.apple.com"),
            SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com"),
        ],
        signedInAt: .distantPast)
    #expect(session.trustCookies.map(\.domain) == ["idmsa.apple.com"])
}

/// Writes to the login Keychain under a service name of its own and deletes
/// it again, to show the store works from this process.
@Test func keychainStoreRoundTrips() throws {
    let store = KeychainSessionStore(service: "Cuvee test \(UUID().uuidString)", account: "test")
    defer { try? store.delete() }
    #expect(try store.load() == nil)
    try store.save(signedIn)
    #expect(try store.load() == signedIn)
    let changed = AppleSession(cookies: [], signedInAt: .distantFuture)
    try store.save(changed)
    #expect(try store.load() == changed)
    try store.delete()
    #expect(try store.load() == nil)
}

@Test func deletingASessionThatIsNotStoredSucceeds() {
    let store = KeychainSessionStore(service: "Cuvee test \(UUID().uuidString)", account: "test")
    #expect(throws: Never.self) { try store.delete() }
}
