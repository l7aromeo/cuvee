import Foundation
import Testing

@testable import CuveeKit

// Every CrossOver runs the same bottles, and each page shows a bottle as its
// own CrossOver runs it. A bottle's DXMT row belongs to the page it is on:
// its tick, the CrossOver whose DXMT Apply copies and the last run's line.
// What the bottle holds is the same on every page.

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

@MainActor private func result(_ model: AppModel, _ bottle: URL, on page: URL) -> Outcome? {
    model.results[model.resultKey(of: bottle, in: .dxmt, on: page)]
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
