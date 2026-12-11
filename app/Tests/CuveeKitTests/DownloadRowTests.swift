import Foundation
import Testing

@testable import CuveeKit

// Which row shows a running download: the row of the component it is for,
// on each page that shows one of its job's targets, once per page.

private let session = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")],
    signedInAt: .distantPast
)

private let preview = Sample.crossOverPreview
/// The sample's other CrossOver, which no job here targets.
private let otherCrossOver = Sample.crossOver
private let steam = Sample.bottleRoot.appending(path: "Steam")
private let half = DownloadProgress(received: 50, total: 100)
/// A second CrossOver bottle, which only some tests add.
private let games = Bottle(
    name: "Games", path: Sample.bottleRoot.appending(path: "Games"), runner: .crossover, backend: .d3dmetal,
    identity: .notSet)

extension PreviewEngine {
    fileprivate func add(_ bottle: Bottle) {
        bottles.append(bottle)
    }
}

/// Lists like the sample engine and hands each job's stream to the test,
/// which sends the job's events itself.
private final class HeldEngine: PatchEngine, @unchecked Sendable {
    let inner = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    private let lock = NSLock()
    private var held: [(Job, AsyncThrowingStream<JobEvent, any Error>.Continuation)] = []

    var jobs: [Job] { lock.withLock { held.map(\.0) } }
    var latest: AsyncThrowingStream<JobEvent, any Error>.Continuation? { lock.withLock { held.last?.1 } }

    func listRunners() async throws -> [Runner] { try await inner.listRunners() }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply((await inner.listGPTKVersions(session: session)).result, cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { run(job, cancellation: Cancellation()) }
    func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        let (stream, continuation) = AsyncThrowingStream.makeStream(of: JobEvent.self, throwing: (any Error).self)
        lock.withLock { held.append((job, continuation)) }
        return stream
    }
}

/// How many times `eventually` lets other tasks run before it gives up:
/// counted in turns, not time, so a busy machine cannot make it flaky.
private let turns = 10_000

@MainActor
private func eventually(_ condition: () -> Bool) async -> Bool {
    for _ in 0..<turns {
        if condition() { return true }
        await Task.yield()
    }
    return condition()
}

/// A signed-in model over `engine` with `ticked` rows selected, and its
/// Apply started.
@MainActor
private func applying(_ ticked: [(URL, PatchSection)], on engine: HeldEngine) async -> (AppModel, Task<Void, Never>) {
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(session), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    // A bottle's DXMT row is ticked on CrossOver Preview's page.
    for (target, section) in ticked {
        if section == .dxmt, model.bottles.contains(where: { $0.path == target }) {
            model.setSelected(true, target, in: section, on: preview)
        } else {
            model.setSelected(true, target, in: section)
        }
    }
    return (model, Task { await model.apply() })
}

@MainActor
private func page(_ model: AppModel, _ path: URL) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

/// Ends the job running now with every target done.
private func finish(_ engine: HeldEngine) {
    for target in engine.jobs.last?.targets ?? [] { engine.latest?.yield(.finished(target: target, .done)) }
    engine.latest?.finish()
}

@Test @MainActor func aGPTKDownloadShowsUnderTheGPTKRow() async throws {
    let engine = HeldEngine()
    let (model, apply) = await applying([(preview, .gptk)], on: engine)
    #expect(await eventually { engine.latest != nil })
    engine.latest?.yield(.progress(half))
    #expect(await eventually { model.download?.progress == half })
    #expect(model.downloadRow(onPageOf: try page(model, preview)) == ResultKey(.gptk, preview))
    finish(engine)
    await apply.value
}

@Test @MainActor func aDXMTDownloadAfterGPTKsShowsUnderTheDXMTRow() async throws {
    let engine = HeldEngine()
    let (model, apply) = await applying([(preview, .gptk), (preview, .dxmt)], on: engine)
    #expect(await eventually { engine.jobs.count == 1 })
    engine.latest?.yield(.progress(half))
    #expect(await eventually { model.download != nil })
    finish(engine)
    #expect(await eventually { engine.jobs.count == 2 })
    guard case .installDXMT = engine.jobs.last else {
        Issue.record("The second job is not DXMT's: \(engine.jobs)")
        return
    }
    engine.latest?.yield(.step("Downloading DXMT v0.80"))
    engine.latest?.yield(.progress(half))
    #expect(await eventually { model.download?.progress == half })
    #expect(model.downloadRow(onPageOf: try page(model, preview)) == ResultKey(.dxmt, preview))
    finish(engine)
    await apply.value
}

@Test @MainActor func aDownloadEndsWithItsJob() async throws {
    let engine = HeldEngine()
    let (model, apply) = await applying([(preview, .gptk), (preview, .dxmt)], on: engine)
    #expect(await eventually { engine.jobs.count == 1 })
    engine.latest?.yield(.progress(half))
    #expect(await eventually { model.download != nil })
    finish(engine)
    // The next job has started and said nothing yet.
    #expect(await eventually { engine.jobs.count == 2 })
    #expect(model.download == nil)
    finish(engine)
    await apply.value
}

@Test @MainActor func aRunnerTheDownloadIsNotForShowsNoBar() async throws {
    let engine = HeldEngine()
    let (model, apply) = await applying([(preview, .gptk)], on: engine)
    #expect(await eventually { engine.latest != nil })
    engine.latest?.yield(.progress(half))
    #expect(await eventually { model.download?.progress == half })
    #expect(model.downloadRow(onPageOf: try page(model, otherCrossOver)) == nil)
    finish(engine)
    await apply.value
}

@Test @MainActor func aDownloadForBottlesAloneShowsUnderTheBottlesRow() async throws {
    let engine = HeldEngine()
    let (model, apply) = await applying([(steam, .gptk)], on: engine)
    #expect(await eventually { engine.latest != nil })
    #expect(engine.jobs.last?.targets == [steam])
    engine.latest?.yield(.progress(half))
    #expect(await eventually { model.download?.progress == half })
    #expect(model.downloadRow(onPageOf: try page(model, preview)) == ResultKey(.gptk, steam))
    finish(engine)
    await apply.value
}

@Test @MainActor func aDownloadForSeveralBottlesShowsOnceUnderTheFirst() async throws {
    let engine = HeldEngine()
    await engine.inner.add(games)
    let (model, apply) = await applying([(steam, .gptk), (games.path, .gptk)], on: engine)
    #expect(await eventually { engine.latest != nil })
    let bottles = try #require(engine.jobs.last?.targets)
    #expect(Set(bottles) == [steam, games.path])
    engine.latest?.yield(.progress(half))
    #expect(await eventually { model.download?.progress == half })
    #expect(model.downloadRow(onPageOf: try page(model, preview)) == ResultKey(.gptk, bottles[0]))
    finish(engine)
    await apply.value
}

@Test @MainActor func aDownloadForARunnerAndItsBottleShowsOnceUnderTheRunner() async throws {
    let engine = HeldEngine()
    let (model, apply) = await applying([(preview, .gptk), (steam, .gptk)], on: engine)
    #expect(await eventually { engine.latest != nil })
    #expect(engine.jobs.last?.targets == [preview, steam])
    engine.latest?.yield(.progress(half))
    #expect(await eventually { model.download?.progress == half })
    #expect(model.downloadRow(onPageOf: try page(model, preview)) == ResultKey(.gptk, preview))
    // Another CrossOver's page shows the same bottle, so the bar goes there.
    #expect(model.downloadRow(onPageOf: try page(model, otherCrossOver)) == ResultKey(.gptk, steam))
    finish(engine)
    await apply.value
}

/// A bottle takes the DXMT of the page it was ticked on, whose own row
/// shows the download; another CrossOver's page does not, as its row of the
/// bottle is not in the job.
@Test @MainActor func aDXMTDownloadForARunnerAndABottleShowsOnlyOnThatRunnersPage() async throws {
    let engine = HeldEngine()
    let dxmtBottle = Bottle(
        name: "DXMT", path: Sample.bottleRoot.appending(path: "DXMT"), runner: .crossover, backend: .dxmt,
        identity: .notSet)
    await engine.inner.add(dxmtBottle)
    let (model, apply) = await applying([(preview, .dxmt), (dxmtBottle.path, .dxmt)], on: engine)
    #expect(await eventually { engine.latest != nil })
    #expect(engine.jobs.last?.targets == [preview, dxmtBottle.path])
    engine.latest?.yield(.progress(half))
    #expect(await eventually { model.download?.progress == half })
    #expect(model.downloadRow(onPageOf: try page(model, preview)) == ResultKey(.dxmt, preview))
    #expect(model.downloadRow(onPageOf: try page(model, otherCrossOver)) == nil)
    finish(engine)
    await apply.value
}

@Test @MainActor func noRowShowsABarWhenNothingDownloads() async throws {
    let engine = HeldEngine()
    let (model, apply) = await applying([(preview, .gptk)], on: engine)
    #expect(await eventually { engine.latest != nil })
    #expect(model.downloadRow(onPageOf: try page(model, preview)) == nil)
    finish(engine)
    await apply.value
}

// MARK: - The sample

@Test func theSampleDownloadsADXMTBuildWithItsProgress() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    let build = try #require(Sample.dxmtBuilds.first)
    var reports: [DownloadProgress] = []
    for try await event in engine.run(.installDXMT(build: build, d3d12: false, runners: [preview], bottles: [])) {
        if case .progress(let now) = event { reports.append(now) }
    }
    #expect(reports.first == DownloadProgress(received: 0, total: PreviewEngine.dxmtArchiveSize))
    #expect(
        reports.last == DownloadProgress(received: PreviewEngine.dxmtArchiveSize, total: PreviewEngine.dxmtArchiveSize))
    #expect(reports.count == Sample.downloadParts + 1)
}

@Test func theSampleDownloadsNothingForBottlesAlone() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    var reports = 0
    for try await event in engine.run(.installDXMT(build: nil, d3d12: false, runners: [], bottles: [steam])) {
        if case .progress = event { reports += 1 }
    }
    #expect(reports == 0)
}
