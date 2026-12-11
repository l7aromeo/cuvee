import Foundation
import Testing

@testable import CuveeKit

// A component that cannot run now is left out of Apply with its reason and
// never blocks the rest, and the footer keeps the run's whole outcome.

private let session = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")],
    signedInAt: .distantPast
)
private let newCookies = [SessionCookie(name: "myacinfo", value: "y", domain: ".apple.com")]

private let preview = Sample.crossOverPreview
/// A Yaagl edition whose Wine is not patched yet, so its GPU identity row
/// is a change Apply can make.
private let zzz = Sample.yaaglZZZ
/// A bottle on D3DMetal, whose GPTK copies from CrossOver Preview's.
private let d3dMetalBottle = Sample.bottleRoot.appending(path: "D3DMetal")

@MainActor
private func loaded(
    _ scenario: PreviewEngine.Scenario = .typical, signedIn: Bool = true, failing: Set<URL> = [],
    appleAnswer: PreviewEngine.AppleAnswer = .versions
) async -> (AppModel, PreviewEngine) {
    let engine = PreviewEngine(scenario: scenario, stepDelay: .zero, failing: failing, appleAnswer: appleAnswer)
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(signedIn ? session : nil),
        termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
    await model.refresh()
    return (model, engine)
}

/// Apple's sentence for each listing that offers nothing to install.
private let unoffered: [(PreviewEngine.AppleAnswer, String)] = [
    (.notEntitled, Sample.notEntitled),
    (.noneListed, Sample.noneListed),
    (.unexpected, Sample.unexpectedListing),
]

// MARK: - GPTK that cannot go

@Test(arguments: unoffered)
@MainActor func gptkAppleDoesNotOfferIsLeftOutAndTheRestApplies(
    _ answer: PreviewEngine.AppleAnswer, _ sentence: String
) async {
    let (model, _) = await loaded(appleAnswer: answer)
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .gptk)
    #expect(model.applyBlockedReason == nil)
    #expect(model.gptkLeftOutReason == "GPTK is left out: \(sentence)")
    await model.apply()
    #expect(model.results[ResultKey(.wine, zzz)] == .done)
    #expect(model.results[ResultKey(.gptk, preview)] == nil)
    #expect(model.isSelected(preview, in: .gptk))
}

@Test(arguments: unoffered)
@MainActor func gptkAloneThatAppleDoesNotOfferSaysWhy(_ answer: PreviewEngine.AppleAnswer, _ sentence: String) async {
    let (model, _) = await loaded(appleAnswer: answer)
    model.setSelected(true, preview, in: .gptk)
    #expect(model.applyBlockedReason == sentence)
    #expect(model.gptkLeftOutReason == nil)
}

@Test @MainActor func gptkTickedWhileSignedOutIsLeftOutAndTheRestApplies() async {
    let (model, _) = await loaded(signedIn: false)
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .gptk)
    #expect(model.applyBlockedReason == nil)
    #expect(model.gptkLeftOutReason == "GPTK is left out: Sign in with Apple to install GPTK.")
    await model.apply()
    #expect(model.results[ResultKey(.wine, zzz)] == .done)
    #expect(model.isSelected(preview, in: .gptk))
}

@Test @MainActor func gptkAloneWhileSignedOutAsksForASignIn() async {
    let (model, _) = await loaded(signedIn: false)
    model.setSelected(true, preview, in: .gptk)
    #expect(model.applyBlockedReason == "Sign in with Apple to install GPTK.")
}

/// A bottle's GPTK copies from its page's CrossOver, which holds Cuvee's GPTK:
/// nothing asks Apple, so it goes signed out, with no version and no session.
@Test @MainActor func aBottlesGPTKAloneWhileSignedOutApplies() async {
    let (model, _) = await loaded(signedIn: false)
    model.setSelected(true, d3dMetalBottle, in: .gptk, on: preview)
    #expect(model.applyBlockedReason == nil)
    #expect(model.gptkLeftOutReason == nil)
    #expect(
        model.plannedJobs() == [
            .installGPTK(version: nil, session: nil, runners: [], bottles: [d3dMetalBottle], source: preview)
        ])
    await model.apply()
    #expect(model.results[ResultKey(.gptk, d3dMetalBottle, page: preview)] == .done)
}

/// Apple's listing has no part in a bottle's GPTK, so one that offers
/// nothing blocks no bottle.
@Test(arguments: unoffered)
@MainActor func aBottlesGPTKAloneGoesWhatEverAppleLists(_ answer: PreviewEngine.AppleAnswer, _: String) async {
    let (model, _) = await loaded(appleAnswer: answer)
    model.setSelected(true, d3dMetalBottle, in: .gptk, on: preview)
    #expect(model.applyBlockedReason == nil)
    await model.apply()
    #expect(model.results[ResultKey(.gptk, d3dMetalBottle, page: preview)] == .done)
}

/// A CrossOver ticked beside the bottle still needs Apple's download.
@Test @MainActor func aCrossOversGPTKBesideABottleWhileSignedOutAsksForASignIn() async {
    let (model, _) = await loaded(signedIn: false)
    model.setSelected(true, preview, in: .gptk)
    model.setSelected(true, d3dMetalBottle, in: .gptk, on: preview)
    #expect(model.isSelected(d3dMetalBottle, in: .gptk))
    #expect(model.applyBlockedReason == AppModel.signInForGPTK)
}

@Test @MainActor func gptkThatCanGoIsNotLeftOut() async {
    let (model, _) = await loaded()
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .gptk)
    #expect(model.applyBlockedReason == nil)
    #expect(model.gptkLeftOutReason == nil)
    #expect(model.leftOutReasons.isEmpty)
}

@Test @MainActor func nothingTickedBlocksApply() async {
    let (model, _) = await loaded()
    #expect(model.applyBlockedReason == "Tick what you want to patch.")
}

@Test @MainActor func gptkAndDXMTBothLeftOutNameBoth() async {
    let (model, _) = await loaded(.offline, signedIn: false)
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .gptk)
    model.setSelected(true, preview, in: .dxmt)
    #expect(model.applyBlockedReason == nil)
    #expect(model.leftOutReasons.count == 2)
    #expect(model.leftOutReasons.first?.hasPrefix("GPTK is left out") == true)
    #expect(model.leftOutReasons.last?.hasPrefix("DXMT is left out") == true)
}

@Test @MainActor func gptkAndDXMTThatCannotGoAloneBlockWithGPTKsReason() async {
    let (model, _) = await loaded(.offline, signedIn: false)
    model.setSelected(true, preview, in: .gptk)
    model.setSelected(true, preview, in: .dxmt)
    #expect(model.applyBlockedReason == "Sign in with Apple to install GPTK.")
    #expect(model.leftOutReasons.isEmpty)
}

// MARK: - The run's outcome

/// The tally the footer shows, or nil when it shows none.
@MainActor private func shownTally(_ model: AppModel) -> Tally? {
    guard model.showsOutcome, case .finished(let tally) = model.run else { return nil }
    return tally
}

@Test @MainActor func aRunThatLeftDXMTOutStillShowsItsOutcome() async throws {
    let (model, _) = await loaded(.offline, failing: [zzz])
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .dxmt)
    #expect(model.dxmtLeftOutReason != nil)
    await model.apply()
    let tally = try #require(shownTally(model))
    #expect(tally.failed == 1)
    #expect(model.tickedCount == 1)
}

@Test @MainActor func tickingAfterARunHidesItsOutcomeUntilNothingIsTicked() async {
    let (model, _) = await loaded(.offline)
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .dxmt)
    await model.apply()
    #expect(model.showsOutcome)
    model.setSelected(false, preview, in: .dxmt)
    #expect(model.showsOutcome)
    model.setSelected(true, preview, in: .dxmt)
    #expect(!model.showsOutcome)
}

@Test @MainActor func noOutcomeShowsBeforeTheFirstRun() async {
    let (model, _) = await loaded()
    #expect(!model.showsOutcome)
}

@Test @MainActor func anInstallMadeAgainAfterASignInKeepsTheRunsOutcome() async throws {
    let (model, engine) = await loaded(failing: [zzz])
    // Apple takes the listing, then ends the session at the download.
    await engine.setAcceptsSession(false)
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .gptk)
    await model.apply()
    #expect(model.results[ResultKey(.gptk, preview)] == .failed(Sample.signInNeededSentence))

    await engine.setAcceptsSession(true)
    await model.signedIn(with: newCookies)
    #expect(model.results[ResultKey(.gptk, preview)] == .done)
    guard case .finished(let tally) = model.run else {
        Issue.record("The run is \(model.run)")
        return
    }
    // The Wine failure of the first run, and GPTK counted once, as it ended.
    #expect(tally == Tally(changed: 1, failed: 1))
}
