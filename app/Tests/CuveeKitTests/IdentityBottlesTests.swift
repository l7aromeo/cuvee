import Foundation
import Testing

@testable import CuveeKit

// Which bottles a GPU identity job names. A bottle whose backend takes no
// identity, as on CrossOver's Auto, has no switch and mostly no row: an Apply
// leaves it out and the Log says why, and a Restore names it only while
// something Cuvee wrote for an earlier backend still stands in it.

/// Runners and bottles the test sets, and identity jobs that end as the
/// engine ends them: a bottle whose backend takes no identity is left alone
/// with its reason, any other changed, unless `refusal` says otherwise.
private final class Shelf: PatchEngine, @unchecked Sendable {
    private struct State {
        var bottles: [Bottle]
        var refusal: String?
        var jobs: [Job] = []
    }

    let runners: [Runner]
    /// Bottles outside CrossOver's folder, there to be picked by hand.
    let elsewhere: [Bottle]
    private let lock = NSLock()
    private var state: State

    init(runners: [Runner] = [crossOver], bottles: [Bottle], elsewhere: [Bottle] = []) {
        self.runners = runners
        self.elsewhere = elsewhere
        state = State(bottles: bottles)
    }

    /// What CrossOver's folder holds, as the next check reads it.
    var bottles: [Bottle] {
        get { lock.withLock { state.bottles } }
        set { lock.withLock { state.bottles = newValue } }
    }
    /// Why the next jobs leave every bottle alone, when set.
    var refusal: String? {
        get { lock.withLock { state.refusal } }
        set { lock.withLock { state.refusal = newValue } }
    }
    /// Every job the model ran, in order.
    var jobs: [Job] { lock.withLock { state.jobs } }

    func listRunners() async throws -> [Runner] { runners }
    func inspectRunner(at url: URL) async throws -> Runner { throw EngineError.notImplemented("") }
    func listBottles() async throws -> [Bottle] { bottles }
    func inspectBottle(at url: URL) async throws -> Bottle {
        guard let bottle = elsewhere.first(where: { $0.path == url }) else { throw EngineError.notImplemented("") }
        return bottle
    }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        lock.withLock { state.jobs.append(job) }
        let outcomes = job.targets.map { ($0, outcome(of: $0, in: job)) }
        return AsyncThrowingStream { continuation in
            for (target, outcome) in outcomes { continuation.yield(.finished(target: target, outcome)) }
            continuation.finish()
        }
    }

    private func outcome(of target: URL, in job: Job) -> Outcome {
        guard let bottle = (bottles + elsewhere).first(where: { $0.path == target }) else { return .done }
        if let refusal { return .refused(refusal) }
        if case .applyWineIdentity = job, case .notApplicable(let reason) = bottle.identity { return .refused(reason) }
        return .done
    }
}

private let crossOver = Runner(
    kind: .crossover, name: "CrossOver", path: Sample.crossOver, version: nil, wine: .patched, card: .rtx5090,
    dxmt: .installed(version: "v0.80"))
private let preview = Runner(
    kind: .crossover, name: "CrossOver Preview", path: Sample.crossOverPreview, version: nil, wine: .patched,
    card: .rtx5090)

private func bottle(
    _ name: String, _ backend: GraphicsBackend, _ identity: BottleIdentity = .notSet, card: Card? = nil,
    restorable: Bool = false
) -> Bottle {
    Bottle(
        name: name, path: Sample.bottleRoot.appending(path: name), runner: .crossover, backend: backend,
        identity: identity, card: card, identityRestorable: restorable)
}

/// The engine's reason for a bottle on CrossOver's Auto.
private let noBackend = "the bottle sets no graphics backend"

/// A bottle on CrossOver's Auto; `restorable` when it still holds what
/// Cuvee wrote for an earlier backend.
private func onAuto(_ name: String, restorable: Bool = false) -> Bottle {
    bottle(name, .unset, .notApplicable(reason: noBackend), restorable: restorable)
}

@MainActor
private func loaded(_ shelf: Shelf, picks: [URL: Card] = [:]) async -> AppModel {
    let model = AppModel(
        engine: shelf, sessionStore: MemorySessionStore(), cardStore: MemoryCardStore(picks), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor
private func applyIdentity(_ model: AppModel, to runner: Runner = crossOver) async {
    model.setSelected(true, runner.path, in: .wine)
    await model.apply()
}

// MARK: - Apply

@Test(arguments: [GraphicsBackend.unset, .other("dxvk"), .other("wined3d"), .other("made-up")])
@MainActor func anApplyLeavesOutABottleWhoseBackendTakesNoIdentity(_ backend: GraphicsBackend) async throws {
    let games = bottle("Games", .d3dmetal)
    let shelf = Shelf(bottles: [games, bottle("Old", backend, .notApplicable(reason: "made up"))])
    let model = await loaded(shelf)
    model.setSelected(true, crossOver.path, in: .wine)
    let review = try #require(model.reviewItems.first)
    #expect(review.replaces == "1 bottle gets the same card.")
    await model.apply()
    #expect(shelf.jobs == [.applyWineIdentity(runner: crossOver.path, bottles: [games.path], card: .rtx5090)])
    #expect(model.runJobs.map(\.targets) == ["CrossOver and 1 bottle"])
    #expect(model.run == .finished(Tally(runners: Count(changed: 1), bottles: Count(changed: 1))))
    #expect(model.identityBottleProblems(of: crossOver).isEmpty)
}

@Test @MainActor func withEveryBottleOnAutoTheRunnerIsPatchedAloneAndCleanly() async throws {
    let shelf = Shelf(bottles: [onAuto("One"), onAuto("Two")])
    let model = await loaded(shelf)
    model.setSelected(true, crossOver.path, in: .wine)
    let review = try #require(model.reviewItems.first)
    #expect(review.replaces == nil)
    await model.apply()
    #expect(shelf.jobs == [.applyWineIdentity(runner: crossOver.path, bottles: [], card: .rtx5090)])
    #expect(model.runJobs.map(\.targets) == ["CrossOver"])
    #expect(model.run == .finished(Tally(changed: 1)))
}

/// The page shows a DXMT bottle, and the user can turn its extension on, so
/// it goes on being named and told of.
@Test @MainActor func aDXMTBottleWithoutItsExtensionIsStillNamedAndToldOf() async {
    let why = "DXMT without its NVIDIA extension (DXMT_ENABLE_NVEXT=1) presents no NVIDIA card"
    let dxmt = bottle("DXMT", .dxmt, .notApplicable(reason: why))
    let shelf = Shelf(bottles: [dxmt])
    let model = await loaded(shelf)
    await applyIdentity(model)
    #expect(shelf.jobs == [.applyWineIdentity(runner: crossOver.path, bottles: [dxmt.path], card: .rtx5090)])
    #expect(model.run == .finished(Tally(runners: Count(changed: 1), bottles: Count(refused: 1))))
    #expect(model.identityBottleProblems(of: crossOver) == ["DXMT: left alone: \(why)"])
    // Its line in the Log is the engine's to write, and this engine writes
    // none.
    #expect(!model.log.contains { $0.text.contains("left alone:") })
}

@Test @MainActor func aBottlePickedByHandOnAutoIsLeftOutThoughThePageShowsIt() async {
    let picked = onAuto("Picked")
    let shelf = Shelf(bottles: [], elsewhere: [picked])
    let model = await loaded(shelf)
    await model.addBottle(at: picked.path)
    #expect(model.pageBottles(of: .crossover).map(\.name) == ["Picked"])
    await applyIdentity(model)
    #expect(shelf.jobs == [.applyWineIdentity(runner: crossOver.path, bottles: [], card: .rtx5090)])
    #expect(model.run == .finished(Tally(changed: 1)))
}

// MARK: - The Log

/// Each bottle left out has one line, right after the job's own, in the
/// engine's words. One whose settings cannot be read has none: its page
/// says why.
@Test @MainActor func theLogSaysOnceWhyAnApplyLeavesABottleOut() async throws {
    let wineD3D = "WineD3D has no GPU identity setting"
    let shelf = Shelf(bottles: [
        bottle("Games", .d3dmetal), onAuto("Steam"), Sample.unreadableBottle,
        bottle("Old", .other("wined3d"), .notApplicable(reason: wineD3D)),
    ])
    let model = await loaded(shelf)
    await applyIdentity(model)
    let lines = try #require(model.history.last).lines.map(\.text)
    #expect(lines.first?.hasPrefix("GPU identity for CrossOver: ") == true)
    #expect(
        lines.dropFirst() == [
            "Bottle Steam: left alone: \(noBackend)", "Bottle Old: left alone: \(wineD3D)",
            "Finished: 1 changed; bottles: 1 changed",
        ])
}

/// Every bottle is left as it is then, as the page says, so naming only
/// some would read as if the rest got the card.
@Test @MainActor func theLogNamesNoBottleWhileCrossOversPickDifferentCards() async throws {
    let shelf = Shelf(runners: [crossOver, preview], bottles: [bottle("Games", .d3dmetal), onAuto("Steam")])
    let model = await loaded(shelf, picks: [preview.path: .rtx4080])
    await applyIdentity(model)
    let run = try #require(model.history.last)
    #expect(run.lines.dropFirst().map(\.text) == ["Finished: 1 changed"])
}

// MARK: - Restore

@Test @MainActor func aRestoreNamesABottleOnAnotherBackendOnlyWhileItHoldsTheIdentity() async {
    let d3dMetal = bottle("D3DMetal", .d3dmetal)
    let dxmt = bottle("DXMT", .dxmt)
    let left = onAuto("Left", restorable: true)
    let shelf = Shelf(bottles: [d3dMetal, onAuto("Clean"), dxmt, left])
    let model = await loaded(shelf)
    await model.restore(crossOver.path, in: .wine)
    #expect(
        shelf.jobs == [
            .restoreWineIdentity(runner: crossOver.path, bottles: [d3dMetal.path, dxmt.path, left.path])
        ])
    #expect(model.run == .finished(Tally(runners: Count(changed: 1), bottles: Count(changed: 3))))
    #expect(!model.log.contains { $0.text.contains("Clean") })
}

private let stillReported = "Left alone, because Wine of CrossOver Preview still reports the identity."

/// The bottle keeps the identity while another CrossOver reports it, and
/// the row says so. Once the runner is patched again there is nothing to
/// tell: the Apply leaves the bottle out.
@Test @MainActor func whatARestoreSaidOfABottleGoesOnceAnApplyLeavesItOut() async {
    let left = onAuto("Left", restorable: true)
    let shelf = Shelf(runners: [crossOver, preview], bottles: [left])
    let model = await loaded(shelf)
    shelf.refusal = stillReported
    await model.restore(crossOver.path, in: .wine)
    #expect(model.run == .finished(Tally(runners: Count(changed: 1), bottles: Count(refused: 1))))
    #expect(model.identityBottleProblems(of: crossOver) == ["Left: left alone: \(stillReported)"])
    // Neither a job of another section nor another runner's speaks for it.
    await model.restore(crossOver.path, in: .dxmt)
    await applyIdentity(model, to: preview)
    #expect(model.identityBottleProblems(of: crossOver) == ["Left: left alone: \(stillReported)"])
    await applyIdentity(model)
    #expect(model.identityBottleProblems(of: crossOver).isEmpty)
}

@Test @MainActor func whatARestoreSaidOfABottleGoesOnceACheckFindsTheIdentityGone() async {
    let shelf = Shelf(runners: [crossOver, preview], bottles: [onAuto("Left", restorable: true)])
    let model = await loaded(shelf)
    shelf.refusal = stillReported
    await model.restore(crossOver.path, in: .wine)
    #expect(!model.identityBottleProblems(of: crossOver).isEmpty)
    // Taken out in the bottle's own file since.
    shelf.bottles = [onAuto("Left")]
    await model.refresh()
    #expect(model.identityBottleProblems(of: crossOver).isEmpty)
}

@Test @MainActor func aBottlesIdentityCanBeRestoredWhereTheEngineSaysSo() async {
    let model = await loaded(Shelf(bottles: []))
    #expect(model.canRestore(bottle: onAuto("Left", restorable: true), in: .wine))
    #expect(!model.canRestore(bottle: bottle("Own", .d3dmetal, .ownValues(keys: ["D3DM_DEVICE_ID"])), in: .wine))
}

/// The real engine over a made-up bottle: what Cuvee wrote while it ran
/// D3DMetal goes, though it is on Auto now, and the bottle says so before
/// and after.
@Test @MainActor func aBottleMovedToAutoSinceIsCleanedByARestore() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    try world.addBottleMovedToAuto("Games")
    let model = AppModel(engine: world.offline, sessionStore: MemorySessionStore(), isSampleData: false)
    await model.refresh()
    #expect(model.bottles.map(\.backend) == [.unset])
    #expect(model.bottles.map(\.identityRestorable) == [true])
    await model.restore(world.crossOver, in: .wine)
    #expect(
        model.log.map(\.text).filter { $0.hasPrefix("Bottle Games") }
            == ["Bottle Games: removed D3DM_DEVICE_ID, D3DM_DEVICE_DESCRIPTION"])
    #expect(model.bottles.map(\.identityRestorable) == [false])
}

// MARK: - What the bottles hold

/// A bottle on Auto holds no card and is not shown, so it does not make
/// bottles that hold one card read as if each held its own.
@Test @MainActor func aBottleOnAutoDoesNotCountTowardWhatTheBottlesHold() async {
    let shelf = Shelf(
        runners: [crossOver, preview],
        bottles: [bottle("D3DMetal", .d3dmetal, .set, card: .rtx5090), onAuto("Steam")])
    let model = await loaded(shelf, picks: [preview.path: .rtx4080])
    #expect(model.cardConflictNote(of: .crossover)?.hasSuffix("They hold the RTX 5090.") == true)
}
