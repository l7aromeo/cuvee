import Foundation
import Testing

@testable import CuveeKit

// The window shows the disk as the engine last read it: a place picked by
// hand is read again with every check, a failed check says so, and a run's
// outcome goes once a later check finds its row changed.

/// A fixed time for the last check, so its sentence can be compared.
private let checkedAt = Date(timeIntervalSince1970: 1_800_000_000)

@MainActor
private func sampleModel(checksBeforeFailing: Int? = nil) -> (AppModel, PreviewEngine) {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero, checksBeforeFailing: checksBeforeFailing)
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true, now: { checkedAt })
    return (model, engine)
}

extension PreviewEngine {
    /// Something outside Cuvee puts a runner's Wine back, as a CrossOver
    /// update would.
    fileprivate func revertWineOutsideCuvee(_ url: URL) {
        guard let index = runners.firstIndex(where: { $0.path == url }) else { return }
        runners[index].wine = .original
    }
}

// MARK: - Places picked by hand

@Test @MainActor func aRunnerPickedByHandShowsWhatARunDid() async {
    let (model, _) = sampleModel()
    await model.refresh()
    let edition = PreviewEngine.handPickedEdition
    await model.addRunner(at: edition)
    #expect(model.runners.first { $0.path == edition }?.wine == .original)

    model.setSelected(true, edition, in: .wine)
    await model.apply()

    #expect(model.results[ResultKey(.wine, edition)] == .done)
    #expect(model.runners.first { $0.path == edition }?.wine == .patched)
    #expect(model.runners.first { $0.path == edition }?.pickedByHand == true)
}

@Test @MainActor func aRunnerPickedByHandHasWhatGamesSeeOnceAdded() async {
    let (model, _) = sampleModel()
    await model.refresh()
    let edition = PreviewEngine.handPickedEdition
    await model.addRunner(at: edition)
    #expect(model.gamesSee[edition]?.value != nil)
}

@Test @MainActor func aBottlePickedByHandHasWhatGamesSeeUnderEachCrossOverOnceAdded() async throws {
    let (model, _) = sampleModel()
    await model.refresh()
    let bottle = URL(filePath: "/Users/sample/Elsewhere/Picked", directoryHint: .isDirectory)
    await model.addBottle(at: bottle)
    let added = try #require(model.bottles.first { $0.path == bottle })
    let crossOvers = model.runners.filter { $0.kind == added.runner }
    #expect(!crossOvers.isEmpty)
    for runner in crossOvers {
        #expect(model.gamesSee(of: added, on: runner)?.value != nil, "\(runner.name)")
    }
}

@Test @MainActor func aCrossOverPickedByHandHasWhatGamesSeeInEachBottleOnceAdded() async throws {
    let (model, _) = sampleModel()
    await model.refresh()
    let app = URL(filePath: "/Users/sample/Elsewhere/CrossOver.app", directoryHint: .isDirectory)
    await model.addRunner(at: app)
    let added = try #require(model.runners.first { $0.path == app })
    let bottles = model.bottles.filter { $0.runner == .crossover }
    #expect(!bottles.isEmpty)
    for bottle in bottles {
        #expect(model.gamesSee(of: bottle, on: added)?.value != nil, "\(bottle.name)")
    }
}

@Test func theSampleListsNoPlacePickedByHand() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let edition = PreviewEngine.handPickedEdition
    let bottle = URL(filePath: "/Users/sample/Elsewhere/Picked", directoryHint: .isDirectory)
    _ = try await engine.inspectRunner(at: edition)
    _ = try await engine.inspectBottle(at: bottle)

    #expect(try await !engine.listRunners().contains { $0.path == edition })
    #expect(try await !engine.listBottles().contains { $0.path == bottle })
    #expect(try await engine.inspectRunner(at: edition).path == edition)
}

/// The real engine over made-up folders: a bottle outside the bottles
/// folder, which its listing never returns.
@Test @MainActor func aBottlePickedByHandIsReadAgainFromTheDisk() async throws {
    let world = try MadeUpWorld()
    let picked = try pickedBottle(in: world)
    let model = AppModel(engine: world.offline, sessionStore: MemorySessionStore(), isSampleData: false)
    await model.refresh()
    await model.addBottle(at: picked)
    #expect(model.bottles.first { $0.path == picked }?.identity == .notSet)

    try (MadeUpWorld.bottleConf + MadeUpWorld.identityLines).write(
        to: picked.appending(path: "cxbottle.conf"), atomically: true, encoding: .utf8)
    await model.refresh()

    #expect(model.bottles.first { $0.path == picked }?.identity == .set)
}

@Test @MainActor func aBottlePickedByHandThatIsGoneIsLeftOutAndLogged() async throws {
    let world = try MadeUpWorld()
    let picked = try pickedBottle(in: world)
    let model = AppModel(engine: world.offline, sessionStore: MemorySessionStore(), isSampleData: false)
    await model.refresh()
    await model.addBottle(at: picked)
    #expect(model.bottles.contains { $0.path == picked })

    try FileManager.default.removeItem(at: picked)
    await model.refresh()

    #expect(!model.bottles.contains { $0.path == picked })
    #expect(model.log.contains { $0.text.hasPrefix("Left out \(picked.path(percentEncoded: false))") })
}

/// A D3DMetal bottle in a folder of its own, outside the bottles folder.
private func pickedBottle(in world: MadeUpWorld) throws -> URL {
    let picked = world.home.appending(path: "Elsewhere/Picked", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: picked, withIntermediateDirectories: true)
    try MadeUpWorld.bottleConf.write(to: picked.appending(path: "cxbottle.conf"), atomically: true, encoding: .utf8)
    return picked
}

// MARK: - A failed check

@Test @MainActor func aFailedCheckSaysSoAndWhenTheShownOneWasMade() async {
    let (model, _) = sampleModel(checksBeforeFailing: 1)
    await model.refresh()
    let listed = model.runners
    #expect(model.checkFailedNote == nil)

    await model.refresh()

    let time = checkedAt.formatted(date: .omitted, time: .shortened)
    #expect(
        model.checkFailedNote
            == "Could not check this Mac again: \(Sample.checkFailure) The runners and bottles below are as Cuvee "
            + "found them at \(time).")
    #expect(model.runners == listed)
}

@Test @MainActor func aCheckThatSucceedsAgainTakesTheNoteAway() async {
    let (model, engine) = sampleModel(checksBeforeFailing: 1)
    await model.refresh()
    await model.refresh()
    #expect(model.checkFailedNote != nil)

    await engine.setChecksFail(false)
    await model.refresh()

    #expect(model.checkFailedNote == nil)
}

@Test @MainActor func aFirstCheckThatFailsSaysNothingWasFoundYet() async {
    let (model, _) = sampleModel(checksBeforeFailing: 0)
    await model.refresh()
    #expect(model.checkFailedNote?.hasSuffix("The runners and bottles below are as Cuvee found them earlier.") == true)
}

// MARK: - Outcomes a later check contradicts

@Test @MainActor func anOutcomeStaysWhileItsRowIsAsTheRunLeftIt() async {
    let (model, _) = sampleModel()
    await model.refresh()
    model.setSelected(true, Sample.yaaglZZZ, in: .wine)
    await model.apply()

    await model.refresh()

    #expect(model.results[ResultKey(.wine, Sample.yaaglZZZ)] == .done)
}

@Test @MainActor func anOutcomeGoesOnceACheckFindsItsRowChanged() async {
    let (model, engine) = sampleModel()
    await model.refresh()
    model.setSelected(true, Sample.yaaglZZZ, in: .wine)
    await model.apply()
    #expect(model.results[ResultKey(.wine, Sample.yaaglZZZ)] == .done)

    await engine.revertWineOutsideCuvee(Sample.yaaglZZZ)
    await model.refresh()

    #expect(model.results[ResultKey(.wine, Sample.yaaglZZZ)] == nil)
    #expect(model.resultNotes[ResultKey(.wine, Sample.yaaglZZZ)] == nil)
}

@Test @MainActor func aNewRunOfTheSameRowKeepsItsOwnOutcome() async {
    let (model, _) = sampleModel()
    await model.refresh()
    model.setSelected(true, Sample.yaaglZZZ, in: .wine)
    await model.apply()

    // Restore changes the row the first run left; its own outcome stays.
    await model.restore(Sample.yaaglZZZ, in: .wine)

    #expect(model.results[ResultKey(.wine, Sample.yaaglZZZ)] == .done)
    #expect(model.runners.first { $0.path == Sample.yaaglZZZ }?.wine == .original)
}

// MARK: - A bottle's outcome

private let dxmtBottle = Sample.bottleRoot.appending(path: "DXMT")

extension PreviewEngine {
    /// Something outside Cuvee puts the vendor's NVIDIA DLLs back in a bottle.
    fileprivate func replaceDXMTCopiesOutsideCuvee(_ url: URL) {
        guard let index = bottles.firstIndex(where: { $0.path == url }) else { return }
        bottles[index].mirrorParts = Sample.dxmtBottleParts(copier: nil)
    }

    /// Something outside Cuvee leaves GPTK's copy of a DLL in a bottle.
    fileprivate func addGPTKCopyOutsideCuvee(_ url: URL) {
        guard let index = bottles.firstIndex(where: { $0.path == url }) else { return }
        bottles[index].mirrorParts.append(WinePart("nvngx_dlssg.dll", .patched, copier: .gptk))
    }

    /// The user turns DXMT's NVIDIA extension off in the bottle's settings.
    fileprivate func turnOffNVIDIAExtensionOutsideCuvee(_ url: URL) {
        guard let index = bottles.firstIndex(where: { $0.path == url }) else { return }
        bottles[index].nvidiaExtension = false
        bottles[index].nvidiaExtensionAdded = false
    }
}

/// The DXMT bottle after a run that copied DXMT's DLLs into it.
@MainActor
private func dxmtBottleAfterARun() async -> (AppModel, PreviewEngine) {
    let (model, engine) = sampleModel()
    await model.refresh()
    model.setSelected(true, dxmtBottle, in: .dxmt, on: Sample.crossOverPreview)
    await model.apply()
    return (model, engine)
}

@Test @MainActor func aBottlesOutcomeGoesOnceItsCopiesAreReplaced() async {
    let (model, engine) = await dxmtBottleAfterARun()
    #expect(model.results[ResultKey(.dxmt, dxmtBottle, page: Sample.crossOverPreview)] == .done)
    #expect(model.resultRunners[ResultKey(.dxmt, dxmtBottle, page: Sample.crossOverPreview)] != nil)

    await engine.replaceDXMTCopiesOutsideCuvee(dxmtBottle)
    await model.refresh()

    #expect(model.results[ResultKey(.dxmt, dxmtBottle, page: Sample.crossOverPreview)] == nil)
    #expect(model.resultRunners[ResultKey(.dxmt, dxmtBottle, page: Sample.crossOverPreview)] == nil)
}

@Test @MainActor func aBottlesDXMTOutcomeStaysWhenOnlyGPTKsCopiesChange() async {
    let (model, engine) = await dxmtBottleAfterARun()

    await engine.addGPTKCopyOutsideCuvee(dxmtBottle)
    await model.refresh()

    #expect(model.results[ResultKey(.dxmt, dxmtBottle, page: Sample.crossOverPreview)] == .done)
}

@Test @MainActor func aBottlesDXMTOutcomeGoesOnceItsNVIDIAExtensionIsTurnedOff() async {
    let (model, engine) = await dxmtBottleAfterARun()

    await engine.turnOffNVIDIAExtensionOutsideCuvee(dxmtBottle)
    await model.refresh()

    #expect(model.results[ResultKey(.dxmt, dxmtBottle, page: Sample.crossOverPreview)] == nil)
}
