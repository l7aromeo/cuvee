import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// What games see is never shown from an earlier state than the latest read:
// after a run, each reading shows as being read until the check after it
// has read it again, and a read that a later one overtook is dropped.

private let preview = Sample.crossOverPreview

/// The sample engine, whose reads of what games see wait, once held, until
/// the test lets them go: the real engine takes seconds over them.
private final class HeldReadsEngine: PatchEngine {
    let inner = PreviewEngine(scenario: .typical, stepDelay: .zero)
    /// Whether reads wait, and of which runner only when one is named.
    private let state = Mutex<(holding: Bool, runner: URL?, waiting: [CheckedContinuation<Void, Never>])>(
        (false, nil, []))

    /// Reads waiting now.
    var held: Int { state.withLock { $0.waiting.count } }

    /// Holds every read from now on, or only those for `runner`.
    func hold(at runner: URL? = nil) { state.withLock { $0 = (true, runner, $0.waiting) } }

    /// Reads from now on go through; those waiting stay held.
    func letNewReadsThrough() { state.withLock { $0.holding = false } }

    func release() {
        let waiting = state.withLock { state in
            state.holding = false
            defer { state.waiting = [] }
            return state.waiting
        }
        for read in waiting { read.resume() }
    }

    private func gate(_ runner: URL) async {
        await withCheckedContinuation { read in
            let goes = state.withLock { state in
                let waits = state.holding && (state.runner ?? runner) == runner
                if waits { state.waiting.append(read) }
                return !waits
            }
            if goes { read.resume() }
        }
    }

    func listRunners() async throws -> [Runner] { try await inner.listRunners() }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func gamesSee(runner: URL, card: Card) async throws -> GamesSee {
        await gate(runner)
        return try await inner.gamesSee(runner: runner, card: card)
    }
    func gamesSee(bottle: URL, runner: URL, card: Card) async throws -> GamesSee {
        await gate(runner)
        return try await inner.gamesSee(bottle: bottle, runner: runner, card: card)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { inner.run(job) }
    func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        inner.run(job, cancellation: cancellation)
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

/// The NVAPI card DXMT's row tells in `seen`.
private func dxmtNVAPICard(_ seen: Loadable<GamesSee>?) -> String? {
    seen?.value?.readings.first { $0.layer == .nvapi && $0.backend == .dxmt }?.card
}

@Test @MainActor func aRunShowsWhatGamesSawBeforeItAsBeingReadAgain() async throws {
    let engine = HeldReadsEngine()
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        cardStore: MemoryCardStore([preview: .rtx5090]), isSampleData: true)
    await model.refresh()
    model.setSelected(true, preview, in: .wine)
    await model.apply()
    await model.restore(preview, in: .dxmt)
    let bottle = try #require(model.bottles.first { $0.backend == .dxmt })
    let runner = try #require(model.runners.first { $0.path == preview })
    // DXMT as it ships tells the RTX 4090; Cuvee's DXMT tells the picked
    // card, here and in the bottle that loads it.
    #expect(dxmtNVAPICard(model.gamesSee[preview]) == "RTX 4090")
    #expect(dxmtNVAPICard(model.gamesSee(of: bottle, on: runner)) == "RTX 4090")

    model.setSelected(true, preview, in: .dxmt)
    engine.hold()
    let apply = Task { await model.apply() }
    // The run is over and the check after it is reading what games see.
    #expect(await eventually { engine.held > 0 })
    #expect(model.run != .idle && !model.run.isRunning)
    // The runner's row already shows the DXMT the run installed.
    let installed = try #require(model.runners.first { $0.path == preview })
    #expect(AppModel.isCuveeInstall(installed.dxmt))
    #expect(model.gamesSee[preview]?.isLoading == true)
    #expect(model.gamesSee(of: bottle, on: runner)?.isLoading == true)

    engine.release()
    await apply.value
    #expect(dxmtNVAPICard(model.gamesSee[preview]) == "RTX 5090")
    #expect(dxmtNVAPICard(model.gamesSee(of: bottle, on: runner)) == "RTX 5090")
}

@Test @MainActor func aCardPickedWhileACheckReadsIsWhatGamesSeeIsJudgedAgainst() async throws {
    let engine = HeldReadsEngine()
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    let runner = try #require(model.runners.first { $0.path == preview })
    let onPick = try await engine.inner.gamesSee(runner: preview, card: .rtx5090)
    #expect(model.gamesSee[preview]?.value != onPick, "the two cards must read differently")

    // A check reads what games see, judged against the RTX 4090, and is
    // held at its first read while the RTX 5090 is picked and read.
    engine.hold()
    let check = Task { await model.refresh() }
    #expect(await eventually { engine.held > 0 })
    engine.letNewReadsThrough()
    await model.pick(.rtx5090, for: runner)
    #expect(model.gamesSee[preview]?.value == onPick)

    // The check ends last; its reading is older than the pick's.
    engine.release()
    await check.value
    #expect(model.gamesSee[preview]?.value == onPick)
}

/// A model over `engine` that has read the disk once, with a check started
/// and held at its read of what games see on the last runner it lists, after
/// every bottle it read; new reads go through.
@MainActor
private func checkHeld(on engine: HeldReadsEngine) async -> (AppModel, Task<Void, Never>) {
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    // The sample lists its CrossOvers, which run the bottles, first.
    #expect(model.runners.last?.kind.hasBottles == false)
    engine.hold(at: model.runners.last?.path)
    let check = Task { await model.refresh() }
    #expect(await eventually { engine.held > 0 })
    engine.letNewReadsThrough()
    return (model, check)
}

@Test @MainActor func aRunnerAddedWhileACheckReadsKeepsWhatGamesSee() async {
    let engine = HeldReadsEngine()
    let (model, check) = await checkHeld(on: engine)
    let edition = PreviewEngine.handPickedEdition
    await model.addRunner(at: edition)
    #expect(model.gamesSee[edition]?.value != nil)

    engine.release()
    await check.value
    #expect(model.gamesSee[edition]?.value != nil)
}

@Test @MainActor func aBottleAddedWhileACheckReadsKeepsWhatGamesSee() async throws {
    let engine = HeldReadsEngine()
    let (model, check) = await checkHeld(on: engine)
    let path = URL(filePath: "/Users/sample/Elsewhere/Picked", directoryHint: .isDirectory)
    await model.addBottle(at: path)
    let bottle = try #require(model.bottles.first { $0.path == path })
    let runner = try #require(model.runners.first { $0.kind == bottle.runner })
    #expect(model.gamesSee(of: bottle, on: runner)?.value != nil)

    engine.release()
    await check.value
    #expect(model.gamesSee(of: bottle, on: runner)?.value != nil)
}
