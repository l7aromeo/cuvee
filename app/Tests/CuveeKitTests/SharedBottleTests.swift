import Foundation
import Testing

@testable import CuveeKit

// Every CrossOver runs the same bottles, and each page shows a bottle as its
// own CrossOver runs it. A bottle's GPTK or DXMT row belongs to the page it
// is on: its tick, the CrossOver whose build Apply copies and the last run's
// line. What the bottle holds is the same on every page.

@MainActor private func loaded() async -> AppModel {
    await loadedWithEngine().model
}

@MainActor private func loadedWithEngine() async -> (model: AppModel, engine: PreviewEngine) {
    let engine = PreviewEngine(scenario: .sharedBottle, stepDelay: .zero)
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        cardStore: MemoryCardStore([:]), isSampleData: true)
    await model.refresh()
    return (model, engine)
}

/// Both CrossOvers, as first visited then second.
private let orders = [(Sample.crossOver, Sample.crossOverPreview), (Sample.crossOverPreview, Sample.crossOver)]
private let intel = Sample.bottleRoot.appending(path: "DXMT")
private let arm = Sample.bottleRoot.appending(path: "ARMDXMT")
/// The D3DMetal bottles: one holding Cuvee's GPTK 4.0 beta 3, one with none.
private let d3dMetal = Sample.bottleRoot.appending(path: "D3DMetal")
private let games = Sample.gamesBottle

@MainActor private func runner(_ model: AppModel, _ path: URL) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

@MainActor private func bottle(_ model: AppModel, _ path: URL) throws -> Bottle {
    try #require(model.bottles.first { $0.path == path })
}

/// One bottle row as a page shows it.
private struct Row: Equatable {
    let section: PatchSection
    let bottle: URL
    let eligibility: Eligibility
    let ticked: Bool
    let queued: String?
    let result: Outcome?
    let resultNotes: [String]
    let lines: [String]
    let seen: GamesSee?
}

/// Every bottle row on the page of the CrossOver at `path`.
@MainActor private func page(_ model: AppModel, _ path: URL) throws -> [Row] {
    let page = try runner(model, path)
    return model.pageBottles(of: page.kind).flatMap { bottle in
        PatchSection.allCases.filter { model.bottles(in: $0).contains(bottle) }.map { section in
            let key = model.resultKey(of: bottle.path, in: section, on: path)
            return Row(
                section: section, bottle: bottle.path,
                eligibility: model.eligibility(of: bottle, in: section, on: page),
                ticked: model.isSelected(bottle.path, in: section, on: path),
                queued: model.queuedNote(of: bottle.path, in: section, on: path), result: model.results[key],
                resultNotes: model.resultNotes[key] ?? [], lines: model.bottleNotes(of: bottle, in: section, on: page),
                seen: model.gamesSee(of: bottle, on: page)?.value)
        }
    }
}

@MainActor private func result(
    _ model: AppModel, _ bottle: URL, in section: PatchSection = .dxmt, on page: URL
) -> Outcome? {
    model.results[model.resultKey(of: bottle, in: section, on: page)]
}

/// The version of Cuvee's GPTK the CrossOver at `path` holds.
@MainActor private func gptkVersion(_ model: AppModel, _ path: URL) throws -> String {
    guard case .installed(let version) = try runner(model, path).gptk else {
        Issue.record("\(path.lastPathComponent) holds no Cuvee's GPTK")
        return ""
    }
    return version
}

/// What a page's GPTK row offers a bottle holding GPTK `held` while the
/// page's CrossOver holds `wanted`.
private func gptkRow(holding held: String, from wanted: String) -> Eligibility {
    held == wanted
        ? .redo("Already has \(held). Ticking it installs it again from scratch.")
        : .change("install \(wanted) in place of \(held)")
}

/// What a page's DXMT row offers a bottle holding a copy that tells `told`
/// while the page's CrossOver tells `wanted`.
private func copiesAgain(_ wanted: Card, insteadOf told: Card) -> Eligibility {
    .change("copy Cuvee's DXMT into it again so its NVAPI tells the \(wanted.title) instead of the \(told.title)")
}

@Test @MainActor func eachPageShowsItsOwnCrossOversViewOfASharedBottleAndTheSameAgainOnReturn() async throws {
    let model = await loaded()
    for (first, second) in orders {
        let before = try page(model, first)
        _ = try page(model, second)
        #expect(try page(model, first) == before)
    }
    // Only CrossOver Preview's DXMT has Arm files: the Arm bottle's row is
    // its page's to fill, and CrossOver's page says why it cannot.
    let armBottle = try bottle(model, arm)
    #expect(
        model.eligibility(of: armBottle, in: .dxmt, on: try runner(model, Sample.crossOver))
            == .unavailable(AppModel.dxmtNoArmFiles("CrossOver")))
    #expect(model.eligibility(of: armBottle, in: .dxmt, on: try runner(model, Sample.crossOverPreview)).canTick)
    // Each page judges the bottle by its own CrossOver's build and card.
    for path in [Sample.crossOver, Sample.crossOverPreview] {
        let row = try #require(try page(model, path).first { $0.bottle == intel && $0.section == .dxmt })
        #expect(row.eligibility.canTick)
        #expect(row.seen == model.bottleGamesSee[BottleReading(runner: path, bottle: intel)]?.value)
    }
}

@Test @MainActor func aTickStaysOnThePageItWasMadeOnAndTheOtherPageSaysWhere() async throws {
    for (first, second) in orders {
        let model = await loaded()
        let name = try runner(model, first).name
        model.setSelected(true, intel, in: .dxmt, on: first)
        _ = try page(model, second)
        #expect(model.isSelected(intel, in: .dxmt, on: first))
        #expect(!model.isSelected(intel, in: .dxmt, on: second))
        #expect(model.queuedNote(of: intel, in: .dxmt, on: second) == "Queued on \(name)'s page, with its DXMT.")
        #expect(
            model.plannedJobs() == [
                .installDXMT(build: nil, d3d12: false, runners: [], bottles: [intel], source: first)
            ])
        #expect(model.queuedSummary == "1 change queued for 1 bottle with \(name)'s DXMT")
        // Unticking on the other page takes nothing away: its box is off.
        model.setSelected(false, intel, in: .dxmt, on: second)
        #expect(model.isSelected(intel, in: .dxmt, on: first))
        // Ticking it there moves the tick: a bottle holds one DXMT.
        model.setSelected(true, intel, in: .dxmt, on: second)
        #expect(!model.isSelected(intel, in: .dxmt, on: first))
        #expect(
            model.plannedJobs() == [
                .installDXMT(build: nil, d3d12: false, runners: [], bottles: [intel], source: second)
            ])
        #expect(model.tickedCount == 1)
    }
}

@Test @MainActor func bottlesTickedOnTwoPagesEachTakeTheirOwnPagesDXMTInOneApply() async throws {
    let model = await loaded()
    model.setSelected(true, intel, in: .dxmt, on: Sample.crossOver)
    model.setSelected(true, arm, in: .dxmt, on: Sample.crossOverPreview)
    #expect(
        model.plannedJobs() == [
            .installDXMT(build: nil, d3d12: false, runners: [], bottles: [intel], source: Sample.crossOver),
            .installDXMT(build: nil, d3d12: false, runners: [], bottles: [arm], source: Sample.crossOverPreview),
        ])
    #expect(
        model.queuedSummary
            == "2 changes queued for 1 bottle with CrossOver's DXMT and 1 bottle with CrossOver Preview's DXMT")
    #expect(
        model.reviewItems.map(\.target) == [
            "Bottle “DXMT”, with CrossOver's DXMT", "Bottle “ARMDXMT”, with CrossOver Preview's DXMT",
        ])
}

@Test @MainActor func aBottleAppliedOnOnePageShowsTheOtherPageItsNewStateAndNotTheRunsLine() async throws {
    for (first, second) in orders {
        let model = await loaded()
        let (told, wanted) = (
            try #require(try runner(model, first).dxmtCard), try #require(try runner(model, second).dxmtCard)
        )
        model.setSelected(true, intel, in: .dxmt, on: first)
        await model.apply()
        #expect(result(model, intel, on: first) == .done)
        // The other page shows what the bottle holds now, through its own
        // CrossOver: a copy telling the first CrossOver's card.
        #expect(result(model, intel, on: second) == nil)
        #expect(try bottle(model, intel).dxmtCard == told)
        let other = try runner(model, second)
        #expect(
            model.eligibility(of: try bottle(model, intel), in: .dxmt, on: other)
                == copiesAgain(wanted, insteadOf: told))
        #expect(model.gamesSee(of: try bottle(model, intel), on: other)?.value != nil)
        // Back on the first page, its line is still there.
        _ = try page(model, second)
        #expect(result(model, intel, on: first) == .done)
    }
}

@Test @MainActor func applyingTheSameBottleOnTheOtherPageAfterwardsLeavesEachPageALineThatHolds() async throws {
    for (first, second) in orders {
        let model = await loaded()
        let (cardOfFirst, cardOfSecond) = (
            try #require(try runner(model, first).dxmtCard), try #require(try runner(model, second).dxmtCard)
        )
        model.setSelected(true, intel, in: .dxmt, on: first)
        await model.apply()
        model.setSelected(true, intel, in: .dxmt, on: second)
        await model.apply()
        // The bottle holds the second page's copy now: its line is the one
        // that holds, and the first page's "Done" no longer says what is
        // there, so it goes; the first page offers its own card again.
        #expect(try bottle(model, intel).dxmtCard == cardOfSecond)
        #expect(result(model, intel, on: second) == .done)
        #expect(result(model, intel, on: first) == nil)
        #expect(
            model.eligibility(of: try bottle(model, intel), in: .dxmt, on: try runner(model, first))
                == copiesAgain(cardOfFirst, insteadOf: cardOfSecond))
    }
}

@Test @MainActor func aRestoreLineStaysOnItsPageAndTheOtherReadsTheBottleAgain() async throws {
    for (first, second) in orders {
        let model = await loaded()
        model.setSelected(true, intel, in: .dxmt, on: first)
        await model.apply()
        await model.restore(intel, in: .dxmt, on: second)
        #expect(result(model, intel, on: second) == .done)
        #expect(result(model, intel, on: first) == nil)
        #expect(
            model.rowNotes(at: model.resultKey(of: intel, in: .dxmt, on: second)).first
                == "This bottle's own files are back.")
        #expect(model.restoredLine(at: model.resultKey(of: intel, in: .dxmt, on: first)) == nil)
        #expect(try bottle(model, intel).dxmtCard == nil)
        #expect(!model.canRestore(bottle: try bottle(model, intel), in: .dxmt))
    }
}

@Test @MainActor func aBottlesOwnNVIDIAExtensionSettingReadsTheSameOnEveryPage() async throws {
    for (first, second) in orders {
        let model = await loaded()
        model.setSelected(true, Sample.nvextOffBottle, in: .dxmt, on: first)
        await model.apply()
        let off = try bottle(model, Sample.nvextOffBottle)
        for path in [first, second] {
            #expect(
                model.bottleNotes(of: off, in: .dxmt, on: try runner(model, path)).last
                    == AppModel.nvidiaExtensionTurnedOff + ".")
        }
    }
}

@Test @MainActor func anArmBottleTicksOnlyOnAPageWhoseDXMTHasArmFilesAndGoesWithThatCrossOver() async throws {
    let model = await loaded()
    model.setSelected(true, arm, in: .dxmt, on: Sample.crossOver)
    #expect(model.tickedCount == 0)
    model.setSelected(true, arm, in: .dxmt, on: Sample.crossOverPreview)
    await model.apply()
    #expect(result(model, arm, on: Sample.crossOverPreview) == .done)
    #expect(try bottle(model, arm).dxmtCard == .rtx5090)
}

@Test @MainActor func theTickedPagesOwnRowSaysWhatItsChangeDoes() async throws {
    for (first, _) in orders {
        let model = await loaded()
        model.setSelected(true, intel, in: .dxmt, on: first)
        let note = try #require(model.queuedNote(of: intel, in: .dxmt, on: first))
        #expect(note == model.queuedNote(of: intel, in: .dxmt))
    }
}

/// A run on the other page that did not write the bottle leaves this
/// page's line, which still says what is there.
@Test @MainActor func aFailedRunOnTheOtherPageLeavesThisPagesLine() async throws {
    for (first, second) in orders {
        let (model, engine) = await loadedWithEngine()
        model.setSelected(true, intel, in: .dxmt, on: first)
        await model.apply()
        #expect(result(model, intel, on: first) == .done)
        await engine.startFailing(intel)
        model.setSelected(true, intel, in: .dxmt, on: second)
        await model.apply()
        #expect(result(model, intel, on: second) == .failed("Could not write winemac.so: permission denied."))
        #expect(result(model, intel, on: first) == .done)
    }
}

/// A job's note that a bottle turned DXMT's NVIDIA extension off speaks of
/// that bottle alone.
@Test @MainActor func aNVIDIAExtensionNoteSpeaksOnlyOfItsOwnBottle() async throws {
    let model = await loaded()
    model.setSelected(true, Sample.nvextOffBottle, in: .dxmt, on: Sample.crossOver)
    await model.apply()
    #expect(
        model.nvidiaExtensionNote(of: try bottle(model, Sample.nvextOffBottle))
            == AppModel.nvidiaExtensionTurnedOff + ".")
    var unswitched = try bottle(model, intel)
    unswitched.nvidiaExtension = false
    unswitched.nvidiaExtensionAdded = false
    #expect(model.nvidiaExtensionNote(of: unswitched) == AppModel.nvidiaExtensionWillBeAdded)
}

/// A bottle's DXMT badge weighs what it holds against the build its own
/// page's CrossOver would copy.
@Test @MainActor func aBottlesBadgeWeighsItsDXMTAgainstItsOwnPagesBuild() async throws {
    let model = await loaded()
    let older = try #require(Sample.dxmtBuilds.first { $0.shortName == "v0.74" })
    model.pickDXMTBuild(older.id, for: try runner(model, Sample.crossOverPreview))
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    #expect(
        model.installedVersion("v0.80", in: .dxmt, of: intel, on: Sample.crossOver, queued: false)
            == .chosen("v0.80"))
    #expect(
        model.installedVersion("v0.80", in: .dxmt, of: intel, on: Sample.crossOverPreview, queued: false)
            != .chosen("v0.80"))
}

// MARK: - GPTK

/// Sequence 1: A, B, A with no Apply. Each page weighs the bottle against
/// its own CrossOver's GPTK, and shows the same again on return.
@Test @MainActor func eachPageWeighsASharedBottlesGPTKByItsOwnCrossOver() async throws {
    for (first, second) in orders {
        let model = await loaded()
        let before = try page(model, first)
        _ = try page(model, second)
        #expect(try page(model, first) == before)
        for path in [first, second] {
            let version = try gptkVersion(model, path)
            #expect(
                model.eligibility(of: try bottle(model, d3dMetal), in: .gptk, on: try runner(model, path))
                    == gptkRow(holding: "4.0 beta 3", from: version))
            // The badge weighs what the bottle holds against the same.
            let badge = model.installedVersion("4.0 beta 3", in: .gptk, of: d3dMetal, on: path, queued: false)
            #expect((badge == .chosen("4.0 beta 3")) == (version == "4.0 beta 3"))
        }
    }
}

/// A page whose CrossOver holds no Cuvee's GPTK waits on it by name, while
/// another page's CrossOver serves the same bottle.
@Test @MainActor func aPageWhoseCrossOverHasNoCuveesGPTKWaitsOnItByName() async throws {
    let engine = PreviewEngine(scenario: .sharedBottle, stepDelay: .zero)
    await engine.setGPTK(.stock(version: "3.0"), of: Sample.crossOver)
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        cardStore: MemoryCardStore([:]), isSampleData: true)
    await model.refresh()
    let row = try bottle(model, games)
    #expect(
        model.eligibility(of: row, in: .gptk, on: try runner(model, Sample.crossOver))
            == .unavailable(AppModel.gptkOnThisCrossOverFirst("CrossOver")))
    #expect(model.eligibility(of: row, in: .gptk, on: try runner(model, Sample.crossOverPreview)) == .available)
    model.setSelected(true, games, in: .gptk, on: Sample.crossOver)
    #expect(model.tickedCount == 0)
}

/// Sequence 3: a tick on A, then B and back. The tick stays on A, B says
/// where it is, and ticking it on B moves it: a bottle holds one GPTK.
@Test @MainActor func aGPTKTickStaysOnThePageItWasMadeOnAndTheOtherPageSaysWhere() async throws {
    for (first, second) in orders {
        let model = await loaded()
        let name = try runner(model, first).name
        model.setSelected(true, games, in: .gptk, on: first)
        _ = try page(model, second)
        _ = try page(model, first)
        #expect(model.isSelected(games, in: .gptk, on: first))
        #expect(!model.isSelected(games, in: .gptk, on: second))
        #expect(model.queuedNote(of: games, in: .gptk, on: second) == "Queued on \(name)'s page, with its GPTK.")
        #expect(model.queuedNote(of: games, in: .gptk, on: first) == model.queuedNote(of: games, in: .gptk))
        #expect(
            model.plannedJobs() == [
                .installGPTK(version: nil, session: nil, runners: [], bottles: [games], source: first)
            ])
        #expect(model.queuedSummary == "1 change queued for 1 bottle with \(name)'s GPTK")
        #expect(model.reviewItems.map(\.target) == ["Bottle “Games”, with \(name)'s GPTK"])
        model.setSelected(false, games, in: .gptk, on: second)
        #expect(model.isSelected(games, in: .gptk, on: first))
        model.setSelected(true, games, in: .gptk, on: second)
        #expect(!model.isSelected(games, in: .gptk, on: first))
        #expect(
            model.plannedJobs() == [
                .installGPTK(version: nil, session: nil, runners: [], bottles: [games], source: second)
            ])
        #expect(model.tickedCount == 1)
    }
}

/// Sequence 2: Apply on A, then B. A keeps its line; B shows what the
/// bottle holds now, weighed by its own CrossOver, and not A's line.
@Test @MainActor func aGPTKBottleAppliedOnOnePageShowsTheOtherPageItsNewStateAndNotTheRunsLine() async throws {
    for (first, second) in orders {
        let model = await loaded()
        let (copied, own) = (try gptkVersion(model, first), try gptkVersion(model, second))
        model.setSelected(true, games, in: .gptk, on: first)
        await model.apply()
        #expect(result(model, games, in: .gptk, on: first) == .done)
        #expect(try bottle(model, games).gptk == .installed(version: copied))
        #expect(result(model, games, in: .gptk, on: second) == nil)
        #expect(
            model.eligibility(of: try bottle(model, games), in: .gptk, on: try runner(model, second))
                == gptkRow(holding: copied, from: own))
        _ = try page(model, second)
        #expect(result(model, games, in: .gptk, on: first) == .done)
    }
}

/// Sequence 4: Apply on B after A applied. The bottle holds B's GPTK, so
/// B's line holds and A's "Done" goes; A weighs the bottle again.
@Test @MainActor func applyingAGPTKBottleOnTheOtherPageAfterwardsLeavesEachPageALineThatHolds() async throws {
    for (first, second) in orders {
        let model = await loaded()
        let (ofFirst, ofSecond) = (try gptkVersion(model, first), try gptkVersion(model, second))
        model.setSelected(true, games, in: .gptk, on: first)
        await model.apply()
        model.setSelected(true, games, in: .gptk, on: second)
        await model.apply()
        #expect(try bottle(model, games).gptk == .installed(version: ofSecond))
        #expect(result(model, games, in: .gptk, on: second) == .done)
        #expect(result(model, games, in: .gptk, on: first) == nil)
        #expect(
            model.eligibility(of: try bottle(model, games), in: .gptk, on: try runner(model, first))
                == gptkRow(holding: ofSecond, from: ofFirst))
    }
}

/// A run on the other page that did not write the bottle leaves this
/// page's line, which still says what is there.
@Test @MainActor func aFailedGPTKRunOnTheOtherPageLeavesThisPagesLine() async throws {
    for (first, second) in orders {
        let (model, engine) = await loadedWithEngine()
        model.setSelected(true, games, in: .gptk, on: first)
        await model.apply()
        await engine.startFailing(games)
        model.setSelected(true, games, in: .gptk, on: second)
        await model.apply()
        #expect(
            result(model, games, in: .gptk, on: second) == .failed("Could not write winemac.so: permission denied."))
        #expect(result(model, games, in: .gptk, on: first) == .done)
    }
}

/// Sequence 5: bottles ticked on both pages go in one Apply, each with its
/// own page's GPTK, and each page keeps its own line.
@Test @MainActor func gptkBottlesTickedOnTwoPagesEachTakeTheirOwnPagesGPTKInOneApply() async throws {
    let model = await loaded()
    model.setSelected(true, games, in: .gptk, on: Sample.crossOver)
    model.setSelected(true, d3dMetal, in: .gptk, on: Sample.crossOverPreview)
    // In the order the bottles are listed.
    #expect(
        model.plannedJobs() == [
            .installGPTK(version: nil, session: nil, runners: [], bottles: [d3dMetal], source: Sample.crossOverPreview),
            .installGPTK(version: nil, session: nil, runners: [], bottles: [games], source: Sample.crossOver),
        ])
    #expect(
        model.queuedSummary
            == "2 changes queued for 1 bottle with CrossOver's GPTK and 1 bottle with CrossOver Preview's GPTK")
    #expect(
        model.reviewItems.map(\.target) == [
            "Bottle “D3DMetal”, with CrossOver Preview's GPTK", "Bottle “Games”, with CrossOver's GPTK",
        ])
    await model.apply()
    #expect(try bottle(model, games).gptk == .installed(version: "4.0 beta 2"))
    #expect(try bottle(model, d3dMetal).gptk == .installed(version: "4.0 beta 3"))
    #expect(result(model, games, in: .gptk, on: Sample.crossOver) == .done)
    #expect(result(model, games, in: .gptk, on: Sample.crossOverPreview) == nil)
    #expect(result(model, d3dMetal, in: .gptk, on: Sample.crossOverPreview) == .done)
    #expect(result(model, d3dMetal, in: .gptk, on: Sample.crossOver) == nil)
}

/// A bottle's GPTK and DXMT ticks are on their own pages, and the footer
/// names each.
@Test @MainActor func aFootersBottleChangesNameEachCrossOverTheyCopyFrom() async throws {
    let model = await loaded()
    model.setSelected(true, games, in: .gptk, on: Sample.crossOverPreview)
    model.setSelected(true, intel, in: .dxmt, on: Sample.crossOver)
    #expect(
        model.queuedSummary
            == "2 changes queued for 1 bottle with CrossOver Preview's GPTK and 1 bottle with CrossOver's DXMT")
}

@Test @MainActor func aGPTKRestoreLineStaysOnItsPageAndTheOtherReadsTheBottleAgain() async throws {
    for (first, second) in orders {
        let model = await loaded()
        model.setSelected(true, games, in: .gptk, on: first)
        await model.apply()
        await model.restore(games, in: .gptk, on: second)
        #expect(result(model, games, in: .gptk, on: second) == .done)
        #expect(result(model, games, in: .gptk, on: first) == nil)
        #expect(try bottle(model, games).gptk == .absent)
    }
}
