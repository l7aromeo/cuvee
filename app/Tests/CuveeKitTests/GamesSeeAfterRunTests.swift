import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// After a run, the window never shows what games saw before it beside the
// rows the run changed: until the check after the run has read what games
// see again, each reading shows as being read.

private let preview = Sample.crossOverPreview

/// The sample engine, whose reads of what games see wait, once held, until
/// the test lets them go: the real engine takes seconds over them.
private final class HeldReadsEngine: PatchEngine {
    let inner = PreviewEngine(scenario: .typical, stepDelay: .zero)
    private let state = Mutex<(holding: Bool, waiting: [CheckedContinuation<Void, Never>])>((false, []))

    /// Reads waiting now.
    var held: Int { state.withLock { $0.waiting.count } }

    func hold() { state.withLock { $0.holding = true } }

    func release() {
        let waiting = state.withLock { state in
            state.holding = false
            defer { state.waiting = [] }
            return state.waiting
        }
        for read in waiting { read.resume() }
    }

    private func gate() async {
        await withCheckedContinuation { read in
            let goes = state.withLock { state in
                if state.holding { state.waiting.append(read) }
                return !state.holding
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
        await gate()
        return try await inner.gamesSee(runner: runner, card: card)
    }
    func gamesSee(bottle: URL, runner: URL, card: Card) async throws -> GamesSee {
        await gate()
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
