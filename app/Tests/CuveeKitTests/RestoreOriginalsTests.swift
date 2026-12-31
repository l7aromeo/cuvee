import Foundation
import Testing

@testable import CuveeKit

// Restore Originals puts back the page's bottles with its runner
// (RestoreOriginals.swift).

/// A CrossOver with Cuvee's GPTK, DXMT, GPU identity and one switch.
private let changed = Runner(
    kind: .crossover, name: "CrossOver", path: Sample.crossOver, version: "26.3.0.39832", wine: .patched,
    gptk: .installed(version: "4.0 beta 4"), card: .rtx4090, dxmt: .installed(version: "v0.80"), cpuFeatures: .patched)

/// The same as it ships.
private let original: Runner = {
    var runner = changed
    runner.wine = .original
    runner.card = nil
    runner.gptk = .stock(version: "3.0")
    runner.dxmt = .stock(version: "v0.72")
    runner.cpuFeatures = .original
    return runner
}()

private func preview(_ runner: Runner) -> Runner {
    var runner = runner
    runner.name = "CrossOver Preview"
    runner.path = Sample.crossOverPreview
    return runner
}

/// A bottle on `backend` that holds the card and the files of `copier`, or
/// nothing of Cuvee's.
private func bottle(
    _ name: String, _ backend: GraphicsBackend, copier: DLLCopier? = nil, holdsCard: Bool? = nil
) -> Bottle {
    Bottle(
        name: name, path: Sample.bottleRoot.appending(path: name), runner: .crossover, backend: backend,
        identity: holdsCard ?? (copier != nil) ? .set : .notSet, identityRestorable: holdsCard ?? (copier != nil),
        mirrorParts: Sample.dxmtBottleParts(copier: copier), restorable: copier.map { [$0] } ?? [])
}

private let games = bottle("Games", .d3dmetal, copier: .gptk)
private let steam = bottle("Steam", .d3dmetal, copier: .gptk)
private let indie = bottle("Indie", .dxmt, copier: .dxmt)

@MainActor
private func page(_ runners: [Runner], _ bottles: [Bottle]) async -> (model: AppModel, shelf: Shelf) {
    let shelf = Shelf(runners: runners, bottles: bottles)
    let model = AppModel(
        engine: shelf, sessionStore: MemorySessionStore(PreviewEngine.madeUpSession),
        termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
    await model.refresh()
    return (model, shelf)
}

@MainActor
private func runner(_ model: AppModel, _ path: URL = Sample.crossOver) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

@MainActor
private func press(_ model: AppModel, _ path: URL = Sample.crossOver) async throws {
    await model.restoreAll(of: try runner(model, path))
}

@MainActor
private func help(_ model: AppModel, _ path: URL = Sample.crossOver) throws -> String {
    model.restoreAllHelp(of: try runner(model, path))
}

/// The runner's own rows go first. Each bottle is a job of its own, so one
/// that cannot go back holds up neither the runner nor another bottle.
@Test @MainActor func restoreOriginalsPutsBackTheRunnerThenEachBottle() async throws {
    let (model, shelf) = await page([changed], [games, steam, indie])
    #expect(try model.canRestoreAll(of: runner(model)))
    #expect(
        try help(model)
            == "Puts back the originals of everything Cuvee changed in CrossOver and the bottles Games, Steam and "
            + "Indie, at once, whatever was applied since.")
    shelf.outcomes = [steam.path: .failed("Steam is in use.")]
    try await press(model)
    #expect(
        shelf.jobs == [
            .restoreWineIdentity(runner: Sample.crossOver, bottles: [games.path, steam.path, indie.path]),
            .restoreGPTK(runners: [Sample.crossOver], bottles: []),
            .restoreDXMT(runners: [Sample.crossOver], bottles: []),
            .setCPUFeatures(runner: Sample.crossOver, on: false),
            .restoreGPTK(runners: [], bottles: [games.path]),
            .restoreGPTK(runners: [], bottles: [steam.path]),
            .restoreDXMT(runners: [], bottles: [indie.path]),
        ])
    // The bottles' rows on this page say how it went.
    let page = Sample.crossOver
    #expect(model.results[ResultKey(.gptk, games.path, page: page)] == .done)
    #expect(model.results[ResultKey(.gptk, steam.path, page: page)] == .failed("Steam is in use."))
    #expect(model.results[ResultKey(.dxmt, indie.path, page: page)] == .done)
    #expect(model.results[ResultKey(.gptk, page)] == .done)
}

/// After an update of CrossOver only the bottles hold something of Cuvee's.
@Test @MainActor func withOnlyBottlesLeftTheButtonWorksAndNamesThem() async throws {
    let card = bottle("Card", .d3dmetal, holdsCard: true)
    let (model, shelf) = await page([original], [games, card, bottle("Clean", .dxmt)])
    #expect(try model.canRestoreAll(of: runner(model)))
    #expect(
        try help(model)
            == "Puts back the originals of everything Cuvee changed in the bottles Games and Card, at once, "
            + "whatever was applied since.")
    try await press(model)
    // A job on GPU identity is what takes the card out of a bottle.
    #expect(shelf.jobs.count == 2)
    guard case .restoreWineIdentity(Sample.crossOver, let bottles)? = shelf.jobs.first else {
        Issue.record("\(shelf.jobs)")
        return
    }
    #expect(Set(bottles).isSuperset(of: [games.path, card.path]))
    #expect(shelf.jobs.last == .restoreGPTK(runners: [], bottles: [games.path]))
}

@Test @MainActor func withOneBottleLeftTheHelpNamesOne() async throws {
    let (model, _) = await page([original], [games])
    #expect(try help(model).contains(" changed in the bottle Games, at once"))
}

/// A bottle that has moved to another backend has no row any more, or one of
/// the other backend's. What it got before goes back all the same, with
/// Restore Originals and with Put everything back.
@Test(arguments: [GraphicsBackend.other("DXVK"), .unset, .dxmt])
@MainActor func aBottleOnAnotherBackendNowGoesBackToo(_ backend: GraphicsBackend) async throws {
    let moved = bottle("Moved", backend, copier: .gptk, holdsCard: false)
    let (model, shelf) = await page([changed], [moved])
    #expect(try model.putBackSteps(on: runner(model)).first { $0.section == .gptk }?.bottles == [moved.path])
    #expect(try help(model).contains(" changed in CrossOver and the bottle Moved, at once"))
    try await press(model)
    #expect(shelf.jobs.last == .restoreGPTK(runners: [], bottles: [moved.path]))
}

/// GPTK and DXMT each stay in the bottles another CrossOver has that one for,
/// and the row says which CrossOver until it needs them no more.
@Test @MainActor func aBottleAnotherCrossOverNeedsStaysAndSaysWhy() async throws {
    var other = preview(original)
    other.gptk = changed.gptk
    let (model, shelf) = await page([changed, other], [games, indie])
    #expect(
        try help(model)
            == "Puts back the originals of everything Cuvee changed in CrossOver and the bottles Games and Indie, "
            + "at once, whatever was applied since. The bottle Games keeps Cuvee's files while another CrossOver "
            + "has Cuvee's GPTK or DXMT.")
    try await press(model)
    #expect(!shelf.jobs.contains(.restoreGPTK(runners: [], bottles: [games.path])))
    #expect(shelf.jobs.last == .restoreDXMT(runners: [], bottles: [indie.path]))
    let row = ResultKey(.gptk, games.path, page: Sample.crossOver)
    let why = "CrossOver Preview still has Cuvee's GPTK."
    #expect(model.results[row] == .refused(why))
    #expect(model.log.contains { $0.text == "Games: Left alone: \(why)" })
    // The card went out of both bottles, so both changed.
    guard case .finished(let tally) = model.run else {
        Issue.record("The run is \(model.run)")
        return
    }
    #expect(tally.bottles == Count(changed: 2))
    // This CrossOver is as it ships now; the other still needs the bottle's.
    shelf.runners = [original, other]
    await model.refresh()
    #expect(model.results[row] == .refused(why))
    // The other CrossOver's own GPTK is back: the line would no longer hold.
    shelf.runners = [original, preview(original)]
    await model.refresh()
    #expect(model.results[row] == nil)
    #expect(try model.canRestoreAll(of: runner(model)))
}

/// The line takes the place of what the row said of its last run.
@Test @MainActor func aRowLeftAloneNoLongerTellsOfItsEarlierRun() async throws {
    let (model, _) = await page([changed, preview(changed)], [games])
    let row = ResultKey(.gptk, games.path, page: Sample.crossOver)
    await model.restore(games.path, in: .gptk, on: Sample.crossOver)
    #expect(model.results[row] == .done)
    try await press(model)
    #expect(model.results[row] == .refused("CrossOver Preview still has Cuvee's GPTK."))
}

/// A page queued to be put back has its builds until Apply, which can still
/// be taken back, so its CrossOver needs the bottles' files until then.
@Test @MainActor func aPageQueuedToBePutBackStillNeedsItsBottles() async throws {
    let (model, shelf) = await page([changed, preview(changed)], [games])
    model.queuePutBack(on: try runner(model, Sample.crossOverPreview))
    try await press(model)
    #expect(
        model.results[ResultKey(.gptk, games.path, page: Sample.crossOver)]
            == .refused("CrossOver Preview still has Cuvee's GPTK."))
    shelf.runners = [original, preview(changed)]
    await model.refresh()
    #expect(
        model.plannedJobs().contains(.restoreGPTK(runners: [Sample.crossOverPreview], bottles: [games.path])))
}

/// What Cancel kept from going back is not queued for Apply, and the button
/// goes on with it.
@Test @MainActor func aStopHalfwayLeavesTheRestToTheNextPress() async throws {
    let (model, shelf) = await page([changed], [games, indie])
    shelf.outcomes = [Sample.crossOver: .done, indie.path: .cancelled]
    try await press(model)
    let row = ResultKey(.dxmt, indie.path, page: Sample.crossOver)
    #expect(model.results[row] == .cancelled)
    #expect(model.rowNotes(at: row) == ["Cancelled; not put back"])
    #expect(model.tickedCount == 0)
    shelf.runners = [original]
    shelf.bottles = [bottle("Games", .d3dmetal), bottle("Indie", .dxmt, copier: .dxmt, holdsCard: false)]
    shelf.outcomes = [:]
    await model.refresh()
    #expect(try help(model).contains(" changed in the bottle Indie, at once"))
    let before = shelf.jobs.count
    try await press(model)
    #expect(Array(shelf.jobs.dropFirst(before)) == [.restoreDXMT(runners: [], bottles: [indie.path])])
}

/// A page put back whole stays queued when Cancel stops it, and says so.
@Test @MainActor func aStoppedPutBackIsStillQueued() async throws {
    let (model, shelf) = await page([changed], [games])
    model.queuePutBack(on: try runner(model))
    shelf.outcomes = [Sample.crossOver: .cancelled, games.path: .cancelled]
    await model.apply()
    #expect(try model.isPutBackQueued(on: runner(model)))
    #expect(model.rowNotes(at: ResultKey(.gptk, Sample.crossOver)).isEmpty)
    #expect(model.rowNotes(at: ResultKey(.gptk, games.path, page: Sample.crossOver)).isEmpty)
}

/// Yaagl runs its games in its own prefix, so CrossOver's bottles are none of
/// its page's.
@Test @MainActor func aYaaglPagePutsBackYaaglAlone() async throws {
    let edition = Runner(
        kind: .yaagl, name: "Yaagl OS", path: Sample.yaagl, version: nil, wine: .patched, renderBackend: .dxmt,
        dxmt: .installed(version: "v0.80"))
    let (model, shelf) = await page([edition], [games, indie])
    #expect(
        try help(model, Sample.yaagl)
            == "Puts back the originals of everything Cuvee changed in Yaagl OS, at once, whatever was applied since.")
    try await press(model, Sample.yaagl)
    #expect(
        shelf.jobs == [
            .restoreWineIdentity(runner: Sample.yaagl, bottles: []),
            .restoreDXMT(runners: [Sample.yaagl], bottles: []),
        ])
}

@Test @MainActor func whereNothingCanGoBackTheButtonIsOffAndSaysWhy() async throws {
    let (model, shelf) = await page([original], [bottle("Clean", .dxmt)])
    #expect(try !model.canRestoreAll(of: runner(model)))
    #expect(try help(model) == "Nothing of Cuvee's here can be put back.")
    // The files another CrossOver needs are no work for this page.
    var both = [games, steam]
    for index in both.indices { both[index].identityRestorable = false }
    shelf.bottles = both
    shelf.runners = [original, preview(changed)]
    await model.refresh()
    #expect(try !model.canRestoreAll(of: runner(model)))
    #expect(
        try help(model)
            == "Nothing of Cuvee's here can be put back. The bottles Games and Steam keep Cuvee's files while "
            + "another CrossOver has Cuvee's GPTK or DXMT.")
    try await press(model)
    #expect(shelf.jobs.isEmpty)
}

@Test @MainActor func theButtonWaitsWhileItsCrossOverRuns() async throws {
    var running = changed
    running.blockers = [Blocker(.running, "CrossOver is running. Quit it and try again.")]
    let (model, shelf) = await page([running], [games])
    #expect(try !model.canRestoreAll(of: runner(model)))
    #expect(try help(model) == "CrossOver is running. Quit it and try again.")
    try await press(model)
    #expect(shelf.jobs.isEmpty)
}
