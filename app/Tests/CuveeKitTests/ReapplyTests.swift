import Foundation
import Testing

@testable import CuveeKit

// A patched row stays tickable, and Apply on it does the work again from
// scratch; and the sample shows each Yaagl edition as a row of its own.

@MainActor private func loaded(_ scenario: PreviewEngine.Scenario, cards: [URL: Card] = [:]) async -> AppModel {
    let model = AppModel(
        engine: PreviewEngine(scenario: scenario, stepDelay: .zero), sessionStore: MemorySessionStore(),
        termsStore: MemoryTermsStore(accepted: true), cardStore: MemoryCardStore(cards), isSampleData: true)
    await model.refresh()
    return model
}

@Test func onlyAnUnavailableRowCannotBeTicked() {
    #expect(Eligibility.available.canTick)
    #expect(Eligibility.redo("Already done.").canTick)
    #expect(!Eligibility.unavailable("Not here.").canTick)
}

// MARK: - Patched rows

@Test @MainActor func aPatchedWineRowSaysTickingItPatchesItAgain() async throws {
    let model = await loaded(.typical)
    let yaagl = try #require(model.runners.first { $0.path == Sample.yaagl })
    #expect(
        model.eligibility(of: yaagl, in: .wine)
            == .redo("Already reports the RTX 4090. Ticking it patches it again from scratch."))
}

@Test @MainActor func aBottleWithItsIdentitySaysTickingItSetsItAgain() async throws {
    let model = await loaded(.typical)
    let bottle = try #require(model.bottles.first { $0.name == "D3DMetal" })
    #expect(model.eligibility(of: bottle, in: .wine) == .redo("Identity already set. Ticking it sets it again."))
}

@Test @MainActor func dxmtAtTheChosenBuildSaysTickingItInstallsItAgain() async throws {
    // Picked on the card its DXMT tells, so a new install changes nothing.
    let model = await loaded(.typical, cards: [Sample.crossOverPreview: .rtx5090])
    await model.loadDXMTBuilds()
    let runner = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    #expect(model.chosenDXMTBuild(for: runner)?.shortName == "v0.80")
    let sentence = "Already has v0.80. Ticking it installs it again from scratch."
    #expect(model.eligibility(of: runner, in: .dxmt) == .redo(sentence))
}

@Test @MainActor func aPatchedRowKeepsItsTickAndIsPlanned() async throws {
    let model = await loaded(.typical)
    model.setSelected(true, Sample.yaagl, in: .wine)
    await model.refresh()
    #expect(model.isSelected(Sample.yaagl, in: .wine))
    #expect(model.plannedJobs() == [.applyWineIdentity(runner: Sample.yaagl, bottles: [])])
    #expect(model.applyBlockedReason == nil)
}

@Test @MainActor func aBottleAtTheChosenVersionKeepsItsTickAndIsPlanned() async throws {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero),
        sessionStore: MemorySessionStore(
            AppleSession(
                cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")], signedInAt: .distantPast)),
        termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
    await model.refresh()
    let bottle = try #require(model.bottles.first { $0.name == "D3DMetal" })
    guard case .redo = model.eligibility(of: bottle, in: .gptk, on: model.page(Sample.crossOverPreview)) else {
        Issue.record("a bottle at the chosen GPTK version must be offered again")
        return
    }
    model.setSelected(true, bottle.path, in: .gptk, on: Sample.crossOverPreview)
    await model.refresh()
    #expect(model.isSelected(bottle.path, in: .gptk))
    guard case .installGPTK(_, _, let runners, let bottles, _, _) = model.plannedJobs().first else {
        Issue.record("a ticked GPTK bottle must plan a GPTK job")
        return
    }
    #expect(runners.isEmpty)
    #expect(bottles == [bottle.path])
}

@Test @MainActor func aRowThatCannotBeTickedLosesItsTick() async {
    // The fresh CrossOver has never been opened, so it cannot be patched.
    let model = await loaded(.fresh)
    model.setSelected(true, Sample.crossOver, in: .wine)
    await model.refresh()
    #expect(!model.isSelected(Sample.crossOver, in: .wine))
}

// MARK: - Yaagl editions

@Test @MainActor func eachYaaglEditionIsARowOfItsOwn() async throws {
    let model = await loaded(.typical)
    let editions = model.runners(in: .wine).filter { $0.kind == .yaagl }
    #expect(editions.map(\.name) == ["Yaagl OS", "Yaagl ZZZ OS"])
    #expect(editions.map(\.wine) == [.patched, .original])
    let zzz = try #require(editions.last)
    #expect(model.eligibility(of: zzz, in: .wine) == .available)
}

@Test @MainActor func yaaglEditionsArePatchedEachInAJobOfItsOwn() async {
    let model = await loaded(.typical)
    model.setSelected(true, Sample.yaagl, in: .wine)
    model.setSelected(true, Sample.yaaglZZZ, in: .wine)
    #expect(
        model.plannedJobs() == [
            .applyWineIdentity(runner: Sample.yaagl, bottles: []),
            .applyWineIdentity(runner: Sample.yaaglZZZ, bottles: []),
        ])
}
