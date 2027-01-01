import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// A row turned off goes back to what the vendor ships, never to what an
// earlier Apply left. Its line says after what is back, by what the disk then
// holds.

private let preview = Sample.crossOverPreview

@MainActor
private func loaded() async -> AppModel {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor
private func runner(_ model: AppModel, _ path: URL = preview) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

private func holding(
    _ kind: RunnerKind = .crossover, wine: PatchState = .original, gptk: ComponentState = .absent,
    dxmt: ComponentState = .absent
) -> Runner {
    Runner(
        kind: kind, name: "Made up", path: URL(filePath: "/Applications/Made up.app"), version: nil, wine: wine,
        gptk: gptk, dxmt: dxmt)
}

@Test(arguments: [
    (holding(), PatchSection.wine, "CrossOver's own Wine files are back." as String?),
    (holding(.yaagl), .wine, "Yaagl's own Wine files are back."),
    (holding(wine: .patched), .wine, nil),
    (holding(gptk: .stock(version: "3.0")), .gptk, "CrossOver's own GPTK 3.0 is back."),
    (holding(gptk: .stock(version: nil)), .gptk, "CrossOver's own GPTK is back."),
    (holding(gptk: .absent), .gptk, "GPTK is gone again: this CrossOver ships without it."),
    (holding(gptk: .installed(version: "4.0")), .gptk, nil),
    (holding(gptk: .present(version: nil)), .gptk, nil),
    (holding(.yaagl, dxmt: .stock(version: "v0.71")), .dxmt, "Yaagl's own DXMT v0.71 is back."),
    (holding(dxmt: .absent), .dxmt, "DXMT is gone again: this CrossOver ships without it."),
])
func theWordsNameWhatTheDiskHolds(_ runner: Runner, _ section: PatchSection, _ words: String?) {
    #expect(AppModel.restoredWords(section, of: runner) == words)
}

@Test @MainActor func afterRestoreTheRowSaysWhatIsBack() async throws {
    let model = await loaded()
    let key = ResultKey(.wine, preview)
    #expect(model.hasRestore(runner: try runner(model), in: .wine))
    await model.putBack(preview, in: .wine)
    #expect(model.results[key] == .done)
    #expect(model.rowNotes(at: key).first == "CrossOver's own Wine files are back.")
}

/// Patched twice, as another card the second time: turned off, it still goes
/// back to CrossOver's own, not to the first card.
@Test @MainActor func afterASecondPatchRestoreStillGoesBackToTheOriginal() async throws {
    let model = await loaded()
    for card in [Card.rtx4090, .rtx4070] {
        await model.pick(card, for: try runner(model))
        model.setSelected(true, preview, in: .wine)
        await model.apply()
        #expect(try runner(model).card == card)
    }
    await model.putBack(preview, in: .wine)
    #expect(try runner(model).wine == .original)
    #expect(model.rowNotes(at: ResultKey(.wine, preview)).first == "CrossOver's own Wine files are back.")
}

@Test @MainActor func anApplyIsNoRestore() async throws {
    let model = await loaded()
    let key = ResultKey(.wine, preview)
    await model.putBack(preview, in: .wine)
    model.setSelected(true, preview, in: .wine)
    await model.apply()
    #expect(model.results[key] == .done)
    #expect(model.restoredLine(at: key) == nil)
}

@Test @MainActor func aRestoreThatDidNotFinishNamesNothing() async throws {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero, deniesAppManagement: true),
        sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await model.putBack(preview, in: .wine)
    #expect(model.results[ResultKey(.wine, preview)] != .done)
    #expect(model.restoredLine(at: ResultKey(.wine, preview)) == nil)
}

/// Every row of the runner that Restore Originals put back says so, and
/// nothing of Cuvee's is left.
@Test @MainActor func afterRestoreOriginalsEachRowSaysWhatIsBack() async throws {
    let model = await loaded()
    let before = try runner(model)
    let restorable = model.sections(of: before).filter { model.hasRestore(runner: before, in: $0) }
    #expect(restorable.count >= 2)
    await model.restoreAll(of: try runner(model))
    for section in restorable {
        let key = ResultKey(section, preview)
        #expect(model.results[key] == .done)
        #expect(model.restoredLine(at: key) != nil, "\(section)")
    }
    let after = try runner(model)
    #expect(!model.sections(of: after).contains { model.hasRestore(runner: after, in: $0) })
}

/// Says every job is done and leaves the disk as it is, with one bottle's
/// GPTK still to be put back and CrossOver Preview's Wine patched, until it is
/// put back where `putsWineBack`.
private final class Untouched: PatchEngine {
    let inner = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let bottle: URL
    let putsWineBack: Bool
    private let wine = Mutex(PatchState.patched)

    init(bottle: URL, putsWineBack: Bool) {
        self.bottle = bottle
        self.putsWineBack = putsWineBack
    }

    func listRunners() async throws -> [Runner] { try await inner.listRunners().map(held) }
    func inspectRunner(at url: URL) async throws -> Runner { held(try await inner.inspectRunner(at: url)) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles().map(kept) }
    func inspectBottle(at url: URL) async throws -> Bottle { kept(try await inner.inspectBottle(at: url)) }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        if putsWineBack, case .restoreWineIdentity = job { wine.withLock { $0 = .original } }
        return AsyncThrowingStream { continuation in
            for target in job.targets { continuation.yield(.finished(target: target, .done)) }
            continuation.finish()
        }
    }

    private func held(_ found: Runner) -> Runner {
        guard found.path == preview else { return found }
        var runner = found
        runner.wine = wine.withLock { $0 }
        return runner
    }

    private func kept(_ found: Bottle) -> Bottle {
        guard found.path == bottle else { return found }
        var bottle = found
        bottle.restorable = [.gptk]
        return bottle
    }
}

@MainActor
private func untouched(putsWineBack: Bool) async throws -> (AppModel, Bottle) {
    let probe = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let games = try #require(try await probe.listBottles().first { $0.runner == .crossover && $0.unreadable == nil })
    let model = AppModel(
        engine: Untouched(bottle: games.path, putsWineBack: putsWineBack), sessionStore: MemorySessionStore(),
        isSampleData: true)
    await model.refresh()
    return (model, games)
}

/// The line goes by the disk, not by the outcome: a row that still holds
/// something of Cuvee's is not said to be back.
@Test @MainActor func aRowThatIsNotBackIsNotSaidToBe() async throws {
    let (model, games) = try await untouched(putsWineBack: false)
    await model.putBack(games.path, in: .gptk, on: preview)
    let bottleRow = model.resultKey(of: games.path, in: .gptk, on: preview)
    #expect(model.results[bottleRow] == .done)
    #expect(model.restoredLine(at: bottleRow) == nil)
    await model.putBack(preview, in: .wine)
    #expect(model.results[ResultKey(.wine, preview)] == .done)
    #expect(model.restoredLine(at: ResultKey(.wine, preview)) == nil)
}

/// Nor by the disk alone: an Apply that ends with the original in place is
/// no Restore, also right after one.
@Test @MainActor func anApplyAfterARestoreIsNotSaidToBeOne() async throws {
    let (model, _) = try await untouched(putsWineBack: true)
    let row = ResultKey(.wine, preview)
    await model.putBack(preview, in: .wine)
    #expect(model.restoredLine(at: row) == "CrossOver's own Wine files are back.")
    model.setSelected(true, preview, in: .wine)
    await model.apply()
    #expect(model.results[row] == .done)
    #expect(model.restoredLine(at: row) == nil)
}
