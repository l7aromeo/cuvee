import Foundation
import Testing

@testable import CuveeKit

// The switches of GPU identity, GPTK, DXMT and each bottle's GPTK or DXMT: on
// is what the disk has of Cuvee's or what Apply puts there, off is the
// vendor's own. What each reads, queues and takes back, alone, beside the rows
// that hang on it, on two pages, under the page's own switch and around a run.

// MARK: - The page

private func day(_ number: Double) -> Date { Date(timeIntervalSince1970: number * 86_400) }

private let newestGPTK = GPTKVersion(id: "4", version: "4.0 beta 4", name: "GPTK 4.0 beta 4", published: day(400))
private let earlierGPTK = GPTKVersion(id: "3", version: "3.0", name: "GPTK 3.0", published: day(100))
private let newestDXMT = DXMTBuild(
    source: .release(tag: "v0.80"), date: day(300), commit: "8080808080", subject: "v0.80", carriesD3D12: false)
private let earlierDXMT = DXMTBuild(
    source: .release(tag: "v0.72"), date: day(100), commit: "7272727272", subject: "v0.72", carriesD3D12: false)
private let laterMain = DXMTBuild(
    source: .commit(sha: "abcdef1234"), date: day(350), subject: "later", carriesD3D12: true)

private let running = Blocker(.running, "CrossOver is running. Quit it and try again.")

/// A CrossOver as it ships.
private let fresh = Runner(
    kind: .crossover, name: "CrossOver", path: Sample.crossOver, version: "26.3.0.39832", wine: .original,
    gptk: .stock(version: "3.0"), dxmt: .stock(version: "v0.72"), wineloader: .original,
    rayTracing: RayTracing(state: .original, intel: .leftOut(.tooOld), arm: .absent),
    frameGeneration: FrameGeneration(state: .original, intel: .leftOut(.tooOld), arm: .absent))

/// The same with everything on, whole and current.
private let whole: Runner = {
    var runner = fresh
    runner.wine = .patched
    runner.card = .rtx4090
    runner.gptk = .installed(version: newestGPTK.version)
    runner.gptkOriginalKept = true
    runner.dxmt = .installed(version: newestDXMT.shortName)
    runner.dxmtCard = .rtx4090
    runner.wineloader = .patched
    runner.rayTracing = RayTracing(state: .patched)
    runner.frameGeneration = FrameGeneration(state: .patched)
    return runner
}()

private func with(_ runner: Runner, _ change: (inout Runner) -> Void) -> Runner {
    var runner = runner
    change(&runner)
    return runner
}

private func preview(_ runner: Runner) -> Runner {
    with(runner) {
        $0.name = "CrossOver Preview"
        $0.path = Sample.crossOverPreview
    }
}

/// A bottle on `backend` with or without what Cuvee puts into it.
private func bottle(_ name: String, _ backend: GraphicsBackend, whole: Bool) -> Bottle {
    let copier: DLLCopier = backend == .dxmt ? .dxmt : .gptk
    return Bottle(
        name: name, path: Sample.bottleRoot.appending(path: name), runner: .crossover, backend: backend,
        identity: whole ? .set : .notSet, card: whole ? .rtx4090 : nil,
        mirrorParts: Sample.dxmtBottleParts(copier: whole ? copier : nil),
        dxmtCard: whole && backend == .dxmt ? .rtx4090 : nil, nvidiaExtension: backend == .dxmt,
        restorable: whole ? [copier] : [])
}

private let steam = Sample.bottleRoot.appending(path: "Steam")
private let epic = Sample.bottleRoot.appending(path: "Epic")

private func bottles(whole: Bool) -> [Bottle] {
    [bottle("Steam", .d3dmetal, whole: whole), bottle("Epic", .dxmt, whole: whole)]
}

@MainActor
private func page(
    _ runners: [Runner], _ bottles: [Bottle] = bottles(whole: true), signedIn: Bool = true, picks: [URL: Card] = [:]
) async -> (model: AppModel, shelf: Shelf) {
    let shelf = Shelf(
        runners: runners, bottles: bottles, versions: [newestGPTK, earlierGPTK],
        builds: [newestDXMT, earlierDXMT, laterMain])
    let model = AppModel(
        engine: shelf, sessionStore: MemorySessionStore(signedIn ? PreviewEngine.madeUpSession : nil),
        termsStore: MemoryTermsStore(accepted: true), cardStore: MemoryCardStore(picks), isSampleData: true)
    await model.refresh()
    return (model, shelf)
}

/// A row of the page, as a hand finds it.
private enum Row: CaseIterable {
    case identity, gptk, dxmt, steamGPTK, epicDXMT

    var section: PatchSection {
        switch self {
        case .identity: .wine
        case .gptk, .steamGPTK: .gptk
        case .dxmt, .epicDXMT: .dxmt
        }
    }

    @MainActor func owner(_ model: AppModel, _ page: URL = Sample.crossOver) throws -> RowOwner {
        let target =
            switch self {
            case .identity, .gptk, .dxmt: page
            case .steamGPTK: steam
            case .epicDXMT: epic
            }
        return try #require(model.row(of: target, on: page))
    }

    @MainActor func isOn(_ model: AppModel, _ page: URL = Sample.crossOver) throws -> Bool {
        model.rowShown(section, of: try owner(model, page))
    }

    @MainActor func turn(_ on: Bool, _ model: AppModel, _ page: URL = Sample.crossOver) throws {
        model.setRowShown(on, section, of: try owner(model, page))
    }

    @MainActor func hint(_ model: AppModel, _ page: URL = Sample.crossOver) throws -> String? {
        model.rowHint(section, of: try owner(model, page))
    }

    @MainActor func update(_ model: AppModel, _ page: URL = Sample.crossOver) throws -> String? {
        model.rowUpdate(section, of: try owner(model, page))?.title
    }

    @MainActor func pressUpdate(_ model: AppModel, _ page: URL = Sample.crossOver) throws {
        model.toggleRowUpdate(section, of: try owner(model, page))
    }

    @MainActor func says(_ model: AppModel, _ page: URL = Sample.crossOver) throws -> String? {
        model.rowQueuedNote(section, of: try owner(model, page))
    }

    @MainActor func reason(_ model: AppModel, _ page: URL = Sample.crossOver) throws -> String? {
        model.rowReason(section, of: try owner(model, page))
    }

    /// Where the row's outcome is kept.
    @MainActor func key(_ model: AppModel, _ page: URL = Sample.crossOver) throws -> ResultKey {
        model.rowKey(section, of: try owner(model, page))
    }

    /// The job that puts back what it holds on a page with two bottles.
    var goesBack: Job {
        switch self {
        case .identity: .restoreWineIdentity(runner: Sample.crossOver, bottles: [steam, epic])
        case .gptk: .restoreGPTK(runners: [Sample.crossOver], bottles: [])
        case .dxmt: .restoreDXMT(runners: [Sample.crossOver], bottles: [])
        case .steamGPTK: .restoreGPTK(runners: [], bottles: [steam])
        case .epicDXMT: .restoreDXMT(runners: [], bottles: [epic])
        }
    }
}

// MARK: - One row

/// Turned on and off again, a row that is off queues nothing.
@Test(arguments: Row.allCases) @MainActor private func aRowThatIsOffIsTurnedOnAndBack(_ row: Row) async throws {
    // A bottle's row needs its CrossOver's own first.
    let isBottle = [.steamGPTK, .epicDXMT].contains(row)
    let (model, shelf) = await page([isBottle ? whole : fresh], bottles(whole: false))
    #expect(try !row.isOn(model))
    #expect(try row.update(model) == nil)
    try row.turn(true, model)
    #expect(try row.isOn(model))
    #expect(try row.says(model) != nil)
    #expect(model.tickedCount == 1)
    #expect(model.plannedJobs().map(AppModel.section(of:)) == [row.section])
    #expect(try model.plannedJobs()[0].targets.contains(row.owner(model).path))
    // Its switch takes that back, and no button beside it does.
    #expect(try row.update(model) == nil)
    try row.turn(false, model)
    #expect(try !row.isOn(model))
    #expect(try row.says(model) == nil)
    #expect(model.tickedCount == 0)
    #expect(shelf.jobs.isEmpty)
}

/// Turned off and on again, a row that is on queues nothing either.
@Test(arguments: Row.allCases) @MainActor private func aRowThatIsOnIsTurnedOffAndBack(_ row: Row) async throws {
    let (model, shelf) = await page([whole])
    #expect(try row.isOn(model))
    #expect(try row.hint(model) == nil)
    try row.turn(false, model)
    #expect(try !row.isOn(model))
    #expect(model.tickedCount == 1)
    #expect(model.plannedJobs() == [row.goesBack])
    #expect(model.applyBlockedReason == nil)
    #expect(shelf.jobs.isEmpty)
    try row.turn(true, model)
    #expect(try row.isOn(model))
    #expect(try row.says(model) == nil)
    #expect(model.tickedCount == 0)
    #expect(model.plannedJobs().isEmpty)
}

@Test(arguments: [
    (Row.identity, "Queued to report the Apple GPU again, putting back CrossOver's own files."),
    (.gptk, "Queued to take Cuvee's GPTK out, putting back what CrossOver ships."),
    (.dxmt, "Queued to take Cuvee's DXMT out, putting back what CrossOver ships."),
    (.steamGPTK, "Queued to take GPTK's files out of this bottle, putting back its own."),
    (.epicDXMT, "Queued to take DXMT's files out of this bottle, putting back its own."),
]) @MainActor private func aRowTurnedOffSaysWhatGoes(_ row: Row, _ words: String) async throws {
    let (model, _) = await page([whole])
    try row.turn(false, model)
    #expect(try row.says(model) == words)
}

/// Turning a row off or on where it stands so already does nothing.
@Test @MainActor func turningARowToWhereItStandsQueuesNothing() async throws {
    let (model, _) = await page([whole])
    try Row.gptk.turn(true, model)
    #expect(model.tickedCount == 0)
    try Row.gptk.turn(false, model)
    try Row.gptk.turn(false, model)
    #expect(model.tickedCount == 1)
}

/// A way a row can be behind, with what its button says.
private struct Behind: CustomTestStringConvertible {
    let row: Row
    let button: String
    let runner: Runner
    var steams = PatchState.patched
    var testDescription: String { "\(row), \(button)" }

    static let all = [
        Behind(row: .identity, button: "Update", runner: with(whole) { $0.wine = .patchedEarlierIdentity }),
        Behind(row: .identity, button: "Finish", runner: with(whole) { $0.wine = .partlyPatched }),
        Behind(row: .identity, button: "Sign Again", runner: with(whole) { $0.wine = .patchedUnsigned }),
        Behind(row: .identity, button: "Patch as RTX 4090", runner: with(whole) { $0.card = .rtx5090 }),
        Behind(row: .gptk, button: "Update", runner: with(whole) { $0.gptk = .installed(version: "3.0") }),
        Behind(
            row: .gptk, button: "Install 4.0 beta 4",
            runner: with(whole) { $0.gptk = .installed(version: "4.0 beta 5") }),
        Behind(row: .dxmt, button: "Update", runner: with(whole) { $0.dxmt = .installed(version: "v0.72") }),
        Behind(
            row: .dxmt, button: "Install v0.80",
            runner: with(whole) { $0.dxmt = .installed(version: laterMain.shortName) }),
        Behind(row: .steamGPTK, button: "Finish", runner: whole, steams: .partlyPatched),
    ]

    @MainActor func page() async -> AppModel {
        var held = bottles(whole: true)
        if steams == .partlyPatched { held[0].mirrorParts[1].state = .original }
        // A card the Wine holds that is not the one picked.
        return await CuveeKitTests.page([runner], held, picks: [Sample.crossOver: .rtx4090]).model
    }
}

/// A row that is behind reads on, with a button that queues what puts it
/// right and then takes that back.
@Test(arguments: Behind.all) @MainActor private func aRowThatIsBehindIsBroughtUpToDateBesideItsBadge(
    _ behind: Behind
) async throws {
    let model = await behind.page()
    let row = behind.row
    #expect(try row.isOn(model))
    #expect(try row.update(model) == behind.button)
    try row.pressUpdate(model)
    #expect(try row.update(model) == "Undo")
    #expect(try row.isOn(model))
    #expect(try row.says(model) != nil)
    #expect(model.plannedJobs().contains { AppModel.section(of: $0) == row.section && $0 != row.goesBack })
    try row.pressUpdate(model)
    #expect(try row.update(model) == behind.button)
    #expect(model.tickedCount == 0)
}

/// Turned off, it goes back whether or not its update was queued, and turned
/// on again nothing is.
@Test(arguments: Behind.all, [false, true]) @MainActor private func aRowThatIsBehindIsTurnedOff(
    _ behind: Behind, _ queued: Bool
) async throws {
    let model = await behind.page()
    let row = behind.row
    if queued { try row.pressUpdate(model) }
    try row.turn(false, model)
    #expect(try !row.isOn(model))
    #expect(try row.update(model) == nil)
    #expect(model.plannedJobs() == [row.goesBack])
    try row.turn(true, model)
    #expect(model.tickedCount == 0)
    #expect(try row.update(model) == behind.button)
}

/// Signed out, no list says which GPTK would come, so its row has no button.
@Test @MainActor func aGPTKWithNoListToGoByHasNoButton() async throws {
    let (model, _) = await page([with(whole) { $0.gptk = .installed(version: "3.0") }], signedIn: false)
    #expect(try Row.gptk.isOn(model))
    #expect(try Row.gptk.update(model) == nil)
}

/// A DXMT build no longer listed stays until a build is chosen: its picker
/// asks for one, so no button offers any. It can be turned off.
@Test @MainActor func aDXMTNoLongerListedHasNoButtonUntilABuildIsChosen() async throws {
    let (model, _) = await page([with(whole) { $0.dxmt = .installed(version: "0000000") }])
    #expect(try Row.dxmt.isOn(model))
    #expect(try Row.dxmt.update(model) == nil)
    #expect(try model.rowHint(.dxmt, of: Row.dxmt.owner(model)) == nil)
    let runner = try #require(model.runners.first)
    model.pickDXMTBuild(nil, for: runner)
    #expect(try Row.dxmt.update(model) == "Undo")
    // Taken back, the change is no longer queued, but the build is chosen.
    try Row.dxmt.pressUpdate(model)
    #expect(model.tickedCount == 0)
    #expect(try Row.dxmt.update(model) == "Install v0.80")
}

/// Whole and current, a row has no button on the page. It can still be done
/// again from scratch, from its info.
@Test(arguments: [
    (Row.identity, "Patch Again", "Already reports the RTX 4090."),
    (.gptk, "Install Again", "Already has 4.0 beta 4."), (.dxmt, "Install Again", "Already has v0.80."),
    (.steamGPTK, "Copy Again", "Already has GPTK's files."),
    (.epicDXMT, "Copy Again", "Already has DXMT's NVIDIA DLLs."),
]) @MainActor private func aWholeRowIsDoneAgainFromItsInfo(_ row: Row, _ title: String, _ has: String) async throws {
    let (model, _) = await page([whole])
    let owner = try row.owner(model)
    #expect(try row.update(model) == nil)
    let again = try #require(model.rowAgain(row.section, of: owner))
    #expect(again.title == title)
    #expect(again.says == "\(has) \(title) does it from scratch; the kept originals stay as they are.")
    model.doRowAgain(row.section, of: owner)
    #expect(model.plannedJobs().map(AppModel.section(of:)) == [row.section])
    #expect(model.plannedJobs() != [row.goesBack])
    // Queued, the info offers it no more, and the row takes it back.
    #expect(model.rowAgain(row.section, of: owner) == nil)
    #expect(try row.update(model) == "Undo")
    try row.pressUpdate(model)
    #expect(model.tickedCount == 0)
    // Turned off, there is nothing to do again.
    try row.turn(false, model)
    #expect(model.rowAgain(row.section, of: owner) == nil)
    model.doRowAgain(row.section, of: owner)
    #expect(model.plannedJobs() == [row.goesBack])
}

/// Behind or not there, a row is not done again: its button or its switch
/// does more.
@Test @MainActor func onlyAWholeRowIsDoneAgain() async throws {
    let (behind, _) = await page([with(whole) { $0.gptk = .installed(version: "3.0") }])
    #expect(try behind.rowAgain(.gptk, of: Row.gptk.owner(behind)) == nil)
    let (off, _) = await page([fresh], bottles(whole: false))
    #expect(try off.rowAgain(.gptk, of: Row.gptk.owner(off)) == nil)
    let (held, _) = await page([with(whole) { $0.blockers = [running] }])
    #expect(try held.rowAgain(.gptk, of: Row.gptk.owner(held)) == nil)
}

/// With no original to go back to, a row stays on and says how to get it.
@Test @MainActor func aRowWithoutAnOriginalCannotBeTurnedOff() async throws {
    let (model, _) = await page([
        with(whole) {
            $0.gptkOriginalKept = false
            $0.dxmtRestorable = false
        }
    ])
    for row in [Row.gptk, .dxmt] {
        let why = try #require(try row.hint(model))
        #expect(why.contains("CrossOver"))
        #expect(try model.rowKeeps(row.section, of: row.owner(model)) == why)
        try row.turn(false, model)
        #expect(try row.isOn(model))
    }
    #expect(model.tickedCount == 0)
    // One whose original is there says nothing of it.
    #expect(try model.rowKeeps(.wine, of: Row.identity.owner(model)) == nil)
}

/// A row that is off has the vendor's own or another tool's, so a missing
/// original says nothing there.
@Test(arguments: [ComponentState.stock(version: "1"), .present(version: "1")])
@MainActor func aRowThatIsOffSaysNothingOfAnOriginal(_ state: ComponentState) async throws {
    let (model, _) = await page(
        [
            with(fresh) {
                $0.gptk = state
                $0.gptkOriginalKept = false
                $0.dxmt = state
                $0.dxmtRestorable = false
            }
        ], bottles(whole: false))
    for row in [Row.gptk, .dxmt] {
        #expect(try !row.isOn(model))
        #expect(try model.rowKeeps(row.section, of: row.owner(model)) == nil)
        #expect(try row.hint(model) == nil)
    }
}

/// What cannot be turned on is greyed out where it is off, and says why.
@Test @MainActor func aRowThatCannotBeTurnedOnSaysWhy() async throws {
    let unknown = "A build Cuvee does not know."
    let (model, _) = await page([with(fresh) { $0.gptk = .unsupported(reason: unknown) }], bottles(whole: false))
    for (row, why) in [
        (Row.gptk, unknown),
        (.steamGPTK, "Copies Cuvee's GPTK from CrossOver: turn on Game Porting Toolkit in Components first."),
        (.epicDXMT, "Copies Cuvee's DXMT from CrossOver: turn on DXMT in Components first."),
    ] {
        #expect(try !row.isOn(model))
        #expect(try row.hint(model) == why)
        #expect(try row.reason(model) == why)
        try row.turn(true, model)
        #expect(try !row.isOn(model))
    }
    #expect(model.tickedCount == 0)
}

/// A bottle with another CrossOver's files is on here too, though this one
/// has none to copy, and they can be taken out here.
@Test @MainActor func aBottleWithAnotherCrossOversFilesCanBeTurnedOffHere() async throws {
    let (model, _) = await page([fresh, preview(whole)])
    #expect(try Row.steamGPTK.isOn(model))
    #expect(try Row.steamGPTK.hint(model) == nil)
    #expect(try Row.steamGPTK.update(model) == nil)
    // Nothing is missing, so nothing is said to be.
    #expect(try Row.steamGPTK.reason(model) == nil)
    try Row.steamGPTK.turn(false, model)
    #expect(model.plannedJobs() == [Row.steamGPTK.goesBack])
}

/// An Arm bottle that keeps CrossOver's own DXMT is fine as it is: it reads
/// on, cannot be turned and says why, and the page counts it as on.
@Test @MainActor func aBottleThatKeepsCrossOversDXMTReadsOn() async throws {
    var arm = bottle("Epic", .dxmt, whole: false)
    arm.arch = .arm
    let runner = with(whole) {
        $0.armBottles = true
        $0.dxmtArm = .crossOversOwn
    }
    let (model, _) = await page([runner], [bottle("Steam", .d3dmetal, whole: true), arm])
    let why = AppModel.dxmtArmKeepsCrossOvers("CrossOver")
    #expect(try Row.epicDXMT.isOn(model))
    #expect(try Row.epicDXMT.hint(model) == why)
    #expect(try model.rowKeeps(.dxmt, of: Row.epicDXMT.owner(model)) == why)
    try Row.epicDXMT.turn(false, model)
    #expect(try Row.epicDXMT.isOn(model))
    #expect(model.tickedCount == 0)
    #expect(model.everythingShown(on: runner))
}

/// CrossOver put its own DLLs back when it updated the bottle: the rest of
/// Cuvee's change is there, so the row is on and its button copies them again.
@Test @MainActor func aBottleWhoseDLLsCrossOverPutBackIsFinished() async throws {
    var put = bottle("Steam", .d3dmetal, whole: true)
    for index in put.mirrorParts.indices.dropFirst() {
        put.mirrorParts[index].state = .reverted
        put.mirrorParts[index].crossOverPutBack = true
    }
    let (model, _) = await page([whole], [put])
    #expect(try Row.steamGPTK.isOn(model))
    #expect(try Row.steamGPTK.update(model) == "Finish")
    let line = model.putBackLine(of: put, in: .gptk, on: model.runners.first)
    #expect(line?.hasSuffix("Finish copies GPTK's again.") == true)
    try Row.steamGPTK.pressUpdate(model)
    #expect(model.plannedJobs().map(AppModel.section(of:)) == [.gptk])
}

// MARK: - Rows that hang on each other

/// A bottle's change needs its CrossOver's own. With that turned off, it is
/// dropped and its row says what it needs.
@Test(arguments: [(Row.gptk, Row.steamGPTK), (.dxmt, .epicDXMT)])
@MainActor private func aBottlesChangeGoesWithTheRowItCopiesFrom(_ source: Row, _ copy: Row) async throws {
    let (model, _) = await page([whole], bottles(whole: false))
    try copy.turn(true, model)
    try source.turn(false, model)
    #expect(try !copy.isOn(model))
    #expect(try copy.reason(model)?.contains("in Components first.") == true)
    #expect(model.plannedJobs() == [source.goesBack])
    // Kept after all, it can be copied from again.
    try source.turn(true, model)
    #expect(try copy.hint(model) == nil)
}

/// What a bottle has already is its own row's to take out.
@Test @MainActor func aBottleKeepsItsFilesWhenItsCrossOversRowIsTurnedOff() async throws {
    let (model, _) = await page([whole])
    try Row.gptk.turn(false, model)
    #expect(try Row.steamGPTK.isOn(model))
    #expect(try Row.steamGPTK.hint(model) == nil)
    let review = try #require(model.reviewItems.first)
    #expect(review.keeps?.contains("1 bottle keeps GPTK's files until turned off in its own row.") == true)
    try Row.steamGPTK.turn(false, model)
    #expect(model.plannedJobs() == [Row.gptk.goesBack, Row.steamGPTK.goesBack])
    #expect(model.reviewItems.allSatisfy { $0.keeps?.contains("until turned off") != true })
}

/// The switches in front of D3DMetal need one that is new enough. None is
/// turned on while GPTK goes; one that is on stays so.
@Test(arguments: [PatchSection.rayTracing, .frameGeneration])
@MainActor func aSwitchInFrontOfD3DMetalIsNotTurnedOnWhileGPTKGoes(_ section: PatchSection) async throws {
    let other: PatchSection = section == .rayTracing ? .frameGeneration : .rayTracing
    let (model, _) = await page([
        with(whole) {
            if section == .rayTracing { $0.rayTracing = RayTracing(state: .original) }
            if section == .frameGeneration { $0.frameGeneration = FrameGeneration(state: .original) }
        }
    ])
    let runner = try #require(model.runners.first)
    model.setSwitchShown(true, section, for: runner)
    #expect(model.switchShown(section, for: runner))
    try Row.gptk.turn(false, model)
    #expect(!model.switchShown(section, for: runner))
    #expect(model.switchHint(section, for: runner) == AppModel.frontWaitsForGPTK)
    #expect(model.switchShown(other, for: runner))
    #expect(model.canChangeSwitch(other, for: runner))
    #expect(model.plannedJobs() == [Row.gptk.goesBack])
    let needs = try #require(model.reviewItems.first?.keeps)
    #expect(needs.hasPrefix("\(other.title) has no effect after it where CrossOver's own D3DMetal is too old."))
    try Row.gptk.turn(true, model)
    #expect(model.switchHint(section, for: runner) == nil)
}

/// A card picked brings DXMT along, unless the user turned that off.
@Test @MainActor func gpuIdentityBringsNoDXMTAlongThatIsTurnedOff() async throws {
    let (model, _) = await page([whole])
    try Row.dxmt.turn(false, model)
    try Row.epicDXMT.turn(false, model)
    await model.pick(.rtx5090, for: try #require(model.runners.first))
    #expect(try Row.identity.update(model) == "Undo")
    #expect(try !Row.dxmt.isOn(model))
    #expect(try !Row.epicDXMT.isOn(model))
    #expect(
        model.plannedJobs() == [
            Row.dxmt.goesBack, Row.epicDXMT.goesBack,
            .applyWineIdentity(runner: Sample.crossOver, bottles: [steam, epic], card: .rtx5090),
        ])
    // None of Cuvee's DXMT is left that could tell the earlier card.
    #expect(model.leftOutReasons.isEmpty)
}

/// DXMT that came along goes with the GPU identity it came with.
@Test @MainActor func turningGPUIdentityOffTakesBackWhatItBroughtAlong() async throws {
    let (model, _) = await page([whole])
    await model.pick(.rtx5090, for: try #require(model.runners.first))
    #expect(model.tickedCount == 3)
    try Row.identity.turn(false, model)
    #expect(model.plannedJobs() == [Row.identity.goesBack])
    #expect(try Row.dxmt.isOn(model))
    #expect(try Row.epicDXMT.isOn(model))
}

/// Picking something for a row that was turned off turns it on with that.
@Test @MainActor func aPickUnderARowThatIsOffTurnsItOn() async throws {
    let (model, _) = await page([whole])
    let runner = try #require(model.runners.first)
    for row in [Row.identity, .gptk, .dxmt] { try row.turn(false, model) }
    model.pickGPTKVersion(earlierGPTK.id, for: runner)
    model.pickDXMTBuild(earlierDXMT.id, for: runner)
    await model.pick(.rtx5090, for: runner)
    for row in [Row.identity, .gptk, .dxmt] {
        #expect(try row.isOn(model), "\(row)")
        #expect(model.plannedJobs().filter { AppModel.section(of: $0) == row.section } != [row.goesBack], "\(row)")
    }
    // Picked back, all is as it was before anything was touched.
    model.pickGPTKVersion(nil, for: runner)
    model.pickDXMTBuild(nil, for: runner)
    await model.pick(.rtx4090, for: runner)
    #expect(model.tickedCount == 0)
    for row in Row.allCases { #expect(try row.isOn(model), "\(row)") }
}

/// A pick of what is there already queues nothing, so the row it is under is
/// only kept: one that another pick had queued before it was turned off.
@Test(arguments: [Row.identity, .gptk, .dxmt])
@MainActor private func aPickOfWhatIsThereKeepsTheRowTurnedOff(_ row: Row) async throws {
    let (model, _) = await page([whole])
    let runner = try #require(model.runners.first)
    for card in [Card.rtx5090, .rtx4090] {
        let isThere = card == .rtx4090
        switch row {
        case .identity: await model.pick(card, for: runner)
        case .gptk: model.pickGPTKVersion(isThere ? nil : earlierGPTK.id, for: runner)
        default: model.pickDXMTBuild(isThere ? nil : earlierDXMT.id, for: runner)
        }
        #expect(try row.isOn(model))
        #expect((try row.update(model) == "Undo") == !isThere)
        if !isThere { try row.turn(false, model) }
    }
    #expect(model.tickedCount == 0)
}

/// Direct3D 12 comes with DXMT and goes with it. Turned on while DXMT goes, it
/// keeps DXMT, and where the build already has it, that is all.
@Test @MainActor func direct3D12GoesWithDXMT() async throws {
    let (model, _) = await page([
        with(whole) {
            $0.dxmt = .installed(version: laterMain.shortName)
            $0.dxmtHasD3D12 = true
        }
    ])
    let runner = try #require(model.runners.first)
    #expect(model.dxmtD3D12Shown(for: runner))
    try Row.dxmt.turn(false, model)
    #expect(!model.dxmtD3D12Shown(for: runner))
    model.pickDXMTD3D12(true, for: runner)
    #expect(try Row.dxmt.isOn(model))
    #expect(model.dxmtD3D12Shown(for: runner))
    #expect(model.tickedCount == 0)
}

/// The button under Direct3D 12 picks a build too. Where that is the one
/// there, DXMT is only kept.
@Test @MainActor func theBuildWithDirect3D12KeepsADXMTTurnedOff() async throws {
    let (model, _) = await page([
        with(whole) {
            $0.dxmt = .installed(version: laterMain.shortName)
            $0.dxmtHasD3D12 = true
        }
    ])
    let runner = try #require(model.runners.first)
    // The button is there once a build without Direct3D 12 is picked.
    model.pickDXMTBuild(earlierDXMT.id, for: runner)
    try Row.dxmt.turn(false, model)
    #expect(model.plannedJobs() == [Row.dxmt.goesBack])
    model.chooseDXMTD3D12Build(for: runner)
    #expect(try Row.dxmt.isOn(model))
    #expect(model.tickedCount == 0)
}

/// A bottle that holds a card for a backend it used before gives it back with
/// the last CrossOver that reports one, and not before.
@Test @MainActor func theLastGPUIdentityTurnedOffTakesTheCardOutOfEveryBottle() async throws {
    var moved = bottle("Moved", .other("DXVK"), whole: false)
    moved.identity = .notApplicable(reason: "It uses DXVK.")
    moved.identityRestorable = true
    let (model, _) = await page([whole, preview(whole)], bottles(whole: true) + [moved])
    try Row.identity.turn(false, model)
    #expect(model.plannedJobs() == [Row.identity.goesBack])
    try Row.identity.turn(false, model, Sample.crossOverPreview)
    #expect(
        model.plannedJobs() == [
            Row.identity.goesBack,
            .restoreWineIdentity(runner: Sample.crossOverPreview, bottles: [steam, epic, moved.path]),
        ])
    // The first kept after all, the other's leaves it alone.
    try Row.identity.turn(true, model)
    #expect(model.plannedJobs() == [.restoreWineIdentity(runner: Sample.crossOverPreview, bottles: [steam, epic])])
}

// MARK: - More than one page

/// A shared bottle turned off on one page is on by the disk on the other,
/// which says where it goes, and the change moves to the page used last.
@Test @MainActor func aSharedBottleIsTurnedOffOnOnePageAtATime() async throws {
    let (model, _) = await page([whole, preview(whole)])
    let there = Sample.crossOverPreview
    try Row.steamGPTK.turn(false, model)
    #expect(try !Row.steamGPTK.isOn(model))
    #expect(try Row.steamGPTK.isOn(model, there))
    #expect(try Row.steamGPTK.says(model, there) == "Queued to go back, on CrossOver's page.")
    try Row.steamGPTK.turn(false, model, there)
    #expect(try Row.steamGPTK.isOn(model))
    #expect(try !Row.steamGPTK.isOn(model, there))
    #expect(try Row.steamGPTK.says(model) == "Queued to go back, on CrossOver Preview's page.")
    #expect(model.tickedCount == 1)
    #expect(model.plannedJobs() == [Row.steamGPTK.goesBack])
    // Copied again on the first page, it goes back on neither.
    model.doRowAgain(.gptk, of: try Row.steamGPTK.owner(model))
    #expect(model.tickedCount == 1)
    #expect(model.plannedJobs() != [Row.steamGPTK.goesBack])
    #expect(try Row.steamGPTK.isOn(model, there))
    #expect(try Row.steamGPTK.says(model, there) == "Queued on CrossOver's page, with its GPTK.")
}

/// Only the bottle turned off is said to go back on the other page, and only
/// it reads off for the page's own switch.
@Test @MainActor func aBottleTurnedOffLeavesTheOtherBottlesAlone() async throws {
    let other = bottle("Other", .d3dmetal, whole: true)
    let (model, _) = await page([whole, preview(whole)], bottles(whole: true) + [other])
    let (here, there) = (Sample.crossOver, Sample.crossOverPreview)
    try Row.steamGPTK.turn(false, model)
    let owner = try #require(model.row(of: other.path, on: there))
    #expect(model.rowQueuedNote(.gptk, of: owner) == nil)
    #expect(try Row.epicDXMT.says(model, there) == nil)
    let runner = try #require(model.runners.first { $0.path == here })
    #expect(model.everythingLine(on: runner) == "Still off: 1 bottle.")
}

/// A change queued on one page is replaced by turning the bottle off on the
/// other.
@Test @MainActor func aSharedBottlesChangeIsReplacedFromTheOtherPage() async throws {
    let (model, _) = await page([whole, preview(whole)])
    model.doRowAgain(.dxmt, of: try Row.epicDXMT.owner(model))
    try Row.epicDXMT.turn(false, model, Sample.crossOverPreview)
    #expect(model.tickedCount == 1)
    #expect(model.plannedJobs() == [Row.epicDXMT.goesBack])
    // Each page counts it, as both show the bottle.
    for runner in model.runners {
        #expect(model.queuedCount(of: runner) == 1)
        #expect(model.status(of: runner) == .queued)
    }
}

/// One page goes back whole, and a bottle both show is turned off on the
/// other: it goes back once.
@Test @MainActor func aBottleGoesBackOnceBesideAPageThatGoesBackWhole() async throws {
    let (model, _) = await page([preview(whole), whole])
    let other = try #require(model.runners.first)
    try Row.gptk.turn(false, model)
    try Row.steamGPTK.turn(false, model)
    model.setEverythingShown(false, on: other)
    let bottles = model.plannedJobs().filter { AppModel.section(of: $0) == .gptk }.flatMap(\.bottles)
    #expect(bottles == [steam])
}

/// Nobody needs a bottle's copies once every CrossOver gives up the build they
/// are of, one by its row and one with its page.
@Test @MainActor func aRowTurnedOffNeedsABottlesFilesNoMore() async throws {
    let (model, _) = await page([whole, preview(whole)])
    let there = try #require(model.runners.last)
    model.setEverythingShown(false, on: there)
    #expect(model.plannedJobs().filter { AppModel.section(of: $0) == .gptk }.flatMap(\.bottles).isEmpty)
    try Row.gptk.turn(false, model)
    #expect(model.plannedJobs().filter { AppModel.section(of: $0) == .gptk }.flatMap(\.bottles) == [steam])
}

// MARK: - The page's own switch

/// A row turned off is off for the page too, whose switch takes that back.
@Test(arguments: Row.allCases) @MainActor private func thePagesSwitchTurnsARowBackOn(_ row: Row) async throws {
    let (model, _) = await page([with(whole) { $0.wineloader = .original }])
    let runner = try #require(model.runners.first)
    let named: [Row: String] = [
        .identity: "GPU identity and 1 switch", .gptk: "1 switch and Game Porting Toolkit",
        .dxmt: "1 switch and DXMT", .steamGPTK: "1 switch and 1 bottle", .epicDXMT: "1 switch and 1 bottle",
    ]
    try row.turn(false, model)
    #expect(!model.everythingShown(on: runner))
    #expect(model.everythingLine(on: runner) == "Still off: \(try #require(named[row])).")
    model.setEverythingShown(true, on: runner)
    #expect(model.everythingShown(on: runner))
    #expect(try row.isOn(model))
    #expect(model.plannedJobs() == [.setWineloaderHidden(runner: Sample.crossOver, hidden: true)])
}

/// A bottle turned off on another page is that page's to change.
@Test @MainActor func aBottleTurnedOffOnTheOtherPageIsNotOffHere() async throws {
    let (model, _) = await page([whole, preview(whole)])
    try Row.steamGPTK.turn(false, model)
    let other = try #require(model.runners.last)
    #expect(model.everythingShown(on: other))
}

/// With everything on, every switch on the page reads on. This is what the
/// switch at the top promises.
@Test @MainActor func everyRowReadsOnOnceEverythingIs() async throws {
    for (runner, held) in [(whole, bottles(whole: true)), (fresh, bottles(whole: false))] {
        let (model, _) = await page([runner], held)
        let shown = try #require(model.runners.first)
        if !model.everythingShown(on: shown) { model.setEverythingShown(true, on: shown) }
        #expect(model.everythingShown(on: shown))
        for row in Row.allCases { #expect(try row.isOn(model), "\(row)") }
        for section in [PatchSection.wineloader, .rayTracing, .frameGeneration] {
            #expect(model.switchShown(section, for: shown), "\(section)")
        }
    }
}

/// Queued to go back whole, each row that goes reads off and waits; one that
/// has no original stays on. A row turned off before is part of it.
@Test @MainActor func everyRowThatGoesBackWithThePageReadsOff() async throws {
    let (model, _) = await page([with(whole) { $0.dxmtRestorable = false }])
    let runner = try #require(model.runners.first)
    model.setEverythingShown(false, on: runner)
    #expect(model.isPutBackQueued(on: runner))
    for row in Row.allCases {
        #expect(try row.isOn(model) == (row == .dxmt), "\(row)")
        #expect(try row.hint(model) == model.waitsForPutBack(on: runner), "\(row)")
        #expect(try row.update(model) == nil, "\(row)")
        try row.turn(row != .dxmt, model)
        #expect(try row.isOn(model) == (row == .dxmt), "\(row)")
    }
    #expect(!model.switchShown(.wineloader, for: runner))
    #expect(!model.dxmtD3D12Shown(for: runner))
    #expect(model.tickedCount == 1)
    model.setEverythingShown(true, on: runner)
    for row in Row.allCases { #expect(try row.isOn(model), "\(row)") }
}

// MARK: - Around a run

/// While CrossOver is open nothing new is queued on its rows; what was before
/// stays, can be taken back, and Apply waits for it.
@Test @MainActor func aRunningCrossOverHoldsItsRows() async throws {
    let (model, shelf) = await page([whole])
    try Row.identity.turn(false, model)
    shelf.runners = [with(whole) { $0.blockers = [running] }]
    await model.refresh()
    #expect(try !Row.identity.isOn(model))
    #expect(model.applyBlockedReason == running.message)
    #expect(try Row.gptk.hint(model) == running.message)
    try Row.gptk.turn(false, model)
    #expect(try Row.gptk.isOn(model))
    #expect(try Row.identity.hint(model) == nil)
    try Row.identity.turn(true, model)
    #expect(model.tickedCount == 0)
    #expect(try Row.identity.hint(model) == running.message)
}

/// Its button says so as well, and cannot be pressed.
@Test @MainActor func aRunningCrossOverHoldsTheButtonToo() async throws {
    let (model, _) = await page([
        with(whole) {
            $0.gptk = .installed(version: "3.0")
            $0.blockers = [running]
        }
    ])
    let update = try #require(try model.rowUpdate(.gptk, of: Row.gptk.owner(model)))
    #expect(update.title == "Update")
    #expect(update.hint == running.message)
    try Row.gptk.pressUpdate(model)
    #expect(model.tickedCount == 0)
}

/// One that can never be changed again holds nothing for later.
@Test @MainActor func aRowOfACrossOverThatCannotBeChangedIsDropped() async throws {
    let (model, shelf) = await page([whole])
    try Row.identity.turn(false, model)
    shelf.runners = [with(whole) { $0.blockers = [Blocker(.notWritable, "It cannot be changed.")] }]
    await model.refresh()
    #expect(model.tickedCount == 0)
}

@Test(waitLimit) @MainActor func whileJobsRunNoRowIsTurned() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .milliseconds(30))
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    let owner = try #require(model.row(of: Sample.crossOverPreview))
    #expect(model.rowShown(.wine, of: owner))
    model.setRowShown(false, .wine, of: owner)
    let run = Task { await model.apply() }
    try await until { model.run.isRunning }
    #expect(model.rowHint(.wine, of: owner) == model.busyNote)
    model.setRowShown(true, .wine, of: owner)
    #expect(!model.rowShown(.wine, of: owner))
    model.cancelRun()
    await run.value
}

/// A way a job ends without putting its row back.
private enum Ending: CaseIterable {
    case cancelled, needsAppManagement, refused, failed

    @MainActor var outcome: Outcome {
        switch self {
        case .cancelled: .cancelled
        case .needsAppManagement: .refused(AppModel.waitsForAppManagement)
        case .refused: .refused("It is in use.")
        case .failed: .failed("It could not be signed.")
        }
    }
}

/// Stopped before it changed anything, a row is still to go off. Refused or
/// failed, it reads on again, as it is, and its line says why.
@Test(arguments: Ending.allCases) @MainActor private func aRowThatDidNotGoOffSaysWhy(_ ending: Ending) async throws {
    let (outcome, staysQueued) = (ending.outcome, [.cancelled, .needsAppManagement].contains(ending))
    let (model, shelf) = await page([whole])
    for row in [Row.gptk, .epicDXMT] { try row.turn(false, model) }
    shelf.outcomes = [Sample.crossOver: outcome, epic: outcome]
    await model.apply()
    for row in [Row.gptk, .epicDXMT] {
        #expect(try row.isOn(model) == !staysQueued)
        #expect(try model.results[row.key(model)] == outcome)
        #expect((try row.says(model) != nil) == staysQueued)
    }
    #expect(model.tickedCount == (staysQueued ? 2 : 0))
    // The run's outcome shows until the user changes what is queued.
    #expect(model.showsOutcome)
    guard staysQueued else { return }
    try Row.gptk.turn(true, model)
    #expect(!model.showsOutcome)
}

/// Done, it reads off and its line names what is back.
@Test @MainActor func aRowThatWentOffSaysWhatIsBack() async throws {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        isSampleData: true)
    await model.refresh()
    let owner = try #require(model.row(of: Sample.crossOverPreview))
    model.setRowShown(false, .wine, of: owner)
    await model.apply()
    let after = try #require(model.row(of: Sample.crossOverPreview))
    #expect(!model.rowShown(.wine, of: after))
    #expect(model.tickedCount == 0)
    #expect(model.rowNotes(at: model.rowKey(.wine, of: after)).first == "CrossOver's own Wine files are back.")
}

/// Put back some other way since, there is nothing left to do.
@Test @MainActor func aRowTheDiskPutBackMeanwhileIsDropped() async throws {
    let (model, shelf) = await page([whole])
    for row in Row.allCases { try row.turn(false, model) }
    #expect(model.tickedCount == 5)
    shelf.runners = [with(whole) { $0.wine = .original }]
    shelf.bottles = [bottle("Steam", .d3dmetal, whole: false), bottle("Epic", .dxmt, whole: true)]
    await model.refresh()
    #expect(model.tickedCount == 3)
    #expect(model.plannedJobs() == [Row.gptk.goesBack, Row.dxmt.goesBack, Row.epicDXMT.goesBack])
}

/// A bottle's row turned off is dropped once its page shows it no more, as
/// after another backend was set, or nothing is left to put back.
@Test(arguments: [false, true]) @MainActor func aBottlesRowThatCannotGoBackIsDropped(_ moved: Bool) async throws {
    let (model, shelf) = await page([whole])
    try Row.steamGPTK.turn(false, model)
    if moved { shelf.bottles[0].backend = .dxmt } else { shelf.bottles[0].restorable = [] }
    await model.refresh()
    #expect(model.tickedCount == 0)
}

/// What went from the disk is dropped and counted in the notice.
@Test @MainActor func aRowOfWhatIsGoneIsDroppedAndSaid() async throws {
    let (model, shelf) = await page([whole, preview(fresh)])
    try Row.identity.turn(false, model)
    try Row.epicDXMT.turn(false, model)
    shelf.runners = [preview(fresh)]
    shelf.bottles = [bottle("Steam", .d3dmetal, whole: true)]
    await model.refresh()
    #expect(model.tickedCount == 0)
    #expect(model.notice == "CrossOver and Epic are no longer found, so 2 queued changes were dropped.")
}

/// The page a bottle was turned off on is gone, and with it the row.
@Test @MainActor func aBottleTurnedOffOnAPageThatIsGoneIsDropped() async throws {
    let (model, shelf) = await page([whole, preview(whole)])
    try Row.steamGPTK.turn(false, model)
    shelf.runners = [preview(whole)]
    await model.refresh()
    #expect(model.tickedCount == 0)
    #expect(try Row.steamGPTK.isOn(model, Sample.crossOverPreview))
}

/// Taking GPTK out asks Apple nothing, so it needs no account.
@Test @MainActor func gptkIsTurnedOffSignedOut() async throws {
    let (model, shelf) = await page([whole])
    try Row.gptk.turn(false, model)
    model.signOut()
    #expect(try !Row.gptk.isOn(model))
    #expect(model.applyBlockedReason == nil)
    await model.apply()
    #expect(shelf.jobs == [Row.gptk.goesBack])
    #expect(!model.isSignInRequested)
}

/// Rows go back before anything is installed, each in a job of its own, so a
/// bottle in use holds up no other.
@Test @MainActor func rowsGoBackFirstAndEachOnItsOwn() async throws {
    let (model, shelf) = await page([with(whole) { $0.wineloader = .original }])
    let runner = try #require(model.runners.first)
    model.setSwitchShown(true, .wineloader, for: runner)
    model.pickDXMTBuild(earlierDXMT.id, for: runner)
    for row in [Row.epicDXMT, .steamGPTK, .gptk, .identity] { try row.turn(false, model) }
    #expect(model.queuedSummary == "6 changes queued for CrossOver and 2 bottles")
    await model.apply()
    #expect(
        shelf.jobs == [
            Row.identity.goesBack, Row.gptk.goesBack, Row.steamGPTK.goesBack, Row.epicDXMT.goesBack,
            .installDXMT(build: earlierDXMT, d3d12: false, runners: [Sample.crossOver], bottles: []),
            .setWineloaderHidden(runner: Sample.crossOver, hidden: true),
        ])
    for row in [Row.identity, .gptk, .steamGPTK, .epicDXMT] { #expect(try model.results[row.key(model)] == .done) }
}

// MARK: - In Review

@Test @MainActor func reviewSaysWhatEachRowGivesBack() async throws {
    var held = bottles(whole: true)
    for index in held.indices { held[index].identityRestorable = true }
    held[1].nvidiaExtensionAdded = true
    let (model, _) = await page([with(whole) { $0.rayTracing = RayTracing(state: .original) }], held)
    for row in Row.allCases { try row.turn(false, model) }
    let items = model.reviewItems
    #expect(items.map(\.title) == ["GPU identity", "Game Porting Toolkit", "Game Porting Toolkit", "DXMT", "DXMT"])
    #expect(items.map(\.target) == ["CrossOver", "CrossOver", "Bottle “Steam”", "CrossOver", "Bottle “Epic”"])
    #expect(
        items.map(\.does) == [
            "Reports the Apple GPU again, putting back CrossOver's own files.",
            "Takes Cuvee's GPTK out, putting back what CrossOver ships.", "Takes GPTK's files out of it.",
            "Takes Cuvee's DXMT out, putting back what CrossOver ships.", "Takes DXMT's files out of it.",
        ])
    #expect(
        items[0].replaces
            == "Puts back CrossOver's own Wine files, kept before Cuvee's first change. 2 bottles give the card back.")
    #expect(items[1].keeps?.hasPrefix("Multi frame generation has no effect after it") == true)
    #expect(items[4].keeps == "Turns DXMT's NVIDIA extension off again in its settings.")
    #expect(items.allSatisfy { $0.downloads == nil && $0.cannotKeep == nil })
    #expect(model.mustBeClosed == ["CrossOver"])
}

/// It counts the bottles that hold the card, not all that Apply looks at.
@Test(arguments: [(0, ""), (1, " 1 bottle gives the card back."), (2, " 2 bottles give the card back.")])
@MainActor func reviewCountsTheBottlesThatGiveTheCardBack(_ holding: Int, _ words: String) async throws {
    var held = bottles(whole: true)
    for index in held.indices { held[index].identityRestorable = index < holding }
    let (model, _) = await page([whole], held)
    try Row.identity.turn(false, model)
    let files = "Puts back CrossOver's own Wine files, kept before Cuvee's first change."
    #expect(model.reviewItems.map(\.replaces) == [files + words])
}

/// A bottle's setting goes only with DXMT, and only where Cuvee turned it on.
@Test @MainActor func reviewNamesABottlesSettingOnlyWhereItGoes() async throws {
    var held = bottles(whole: true)
    held[0].nvidiaExtensionAdded = true
    let (model, _) = await page([whole], held)
    for row in [Row.steamGPTK, .epicDXMT] { try row.turn(false, model) }
    #expect(model.reviewItems.map(\.keeps) == [nil, nil])
}

// MARK: - Yaagl

@Test @MainActor func aYaaglEditionsRowsAreTurnedOffToo() async throws {
    let edition = Runner(
        kind: .yaagl, name: "Yaagl OS", path: Sample.yaagl, version: nil, wine: .patched, renderBackend: .dxmt,
        dxmt: .installed(version: newestDXMT.shortName))
    let (model, _) = await page([edition], [])
    try Row.identity.turn(false, model, Sample.yaagl)
    try Row.dxmt.turn(false, model, Sample.yaagl)
    #expect(
        try Row.identity.says(model, Sample.yaagl)
            == "Queued to report the Apple GPU again, putting back Yaagl's own files.")
    #expect(
        model.plannedJobs() == [
            .restoreWineIdentity(runner: Sample.yaagl, bottles: []),
            .restoreDXMT(runners: [Sample.yaagl], bottles: []),
        ])
}
