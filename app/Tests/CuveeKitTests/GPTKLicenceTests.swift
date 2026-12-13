import AppKit
import Foundation
import Testing

@testable import CuveeKit

// MARK: - Helpers

private let session = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")],
    signedInAt: .distantPast
)

private let preview = Sample.crossOverPreview
/// The version a fresh pick of GPTK installs: Apple's latest.
private let latest = Sample.gptkVersions[0]

@MainActor
private func signedInModel(_ engine: PreviewEngine) -> AppModel {
    AppModel(
        engine: engine, sessionStore: MemorySessionStore(session), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
}

/// A model on the fresh scenario, signed in, with Preview's GPTK ticked.
@MainActor
private func tickedModel(_ engine: PreviewEngine) async -> AppModel {
    let model = signedInModel(engine)
    await model.refresh()
    model.setSelected(true, preview, in: .gptk)
    return model
}

/// How many turns `eventually` lets other tasks run before it gives up.
private let turns = 10_000

@MainActor
private func eventually(_ condition: () -> Bool) async -> Bool {
    for _ in 0..<turns {
        if condition() { return true }
        await Task.yield()
    }
    return condition()
}

@MainActor
private func gptk(of model: AppModel, _ runner: URL = preview) -> ComponentState? {
    model.runners.first { $0.path == runner }?.gptk
}

// MARK: - Asking before the install

@Test @MainActor func aLicensedBuildIsDownloadedAndAskedAboutBeforeAnyInstall() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, licence: .asks)
    let model = await tickedModel(engine)
    await model.apply()
    let question = try #require(model.gptkLicenceQuestion)
    #expect(question.version == latest)
    #expect(question.build == PreviewEngine.build(of: latest))
    #expect(question.rtf == PreviewEngine.licenceRTF)
    #expect(await engine.fetches == 1)
    #expect(await engine.isKept(latest))
    // Nothing ran: the window shows the state before Apply.
    #expect(gptk(of: model) == .stock(version: "3.0"))
    #expect(model.results[ResultKey(.gptk, preview)] == nil)
    #expect(!model.run.isRunning)
    #expect(model.runJobs.isEmpty)
    #expect(model.download == nil)
}

@Test @MainActor func agreeingInstallsTheBuildWithoutASecondDownload() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, licence: .asks)
    let model = await tickedModel(engine)
    await model.apply()
    await model.answerGPTKLicence(agreed: true, to: try #require(model.gptkLicenceQuestion))
    #expect(model.gptkLicenceQuestion == nil)
    #expect(await engine.agreed == [PreviewEngine.build(of: latest)])
    #expect(await engine.fetches == 1)
    #expect(model.log.contains { $0.text == "Reusing GPTK \(latest.version) kept in Downloads" })
    #expect(model.log.contains { $0.text == "Agreed to Apple's licence for GPTK \(latest.version)" })
    #expect(gptk(of: model) == .installed(version: latest.version))
    #expect(model.results[ResultKey(.gptk, preview)] == .done)
}

@Test @MainActor func cancellingInstallsNothingKeepsTheImageAndTheRowTicked() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, licence: .asks)
    let model = await tickedModel(engine)
    await model.apply()
    await model.answerGPTKLicence(agreed: false, to: try #require(model.gptkLicenceQuestion))
    #expect(model.gptkLicenceQuestion == nil)
    #expect(await engine.agreed.isEmpty)
    #expect(await engine.isKept(latest))
    #expect(gptk(of: model) == .stock(version: "3.0"))
    #expect(model.results[ResultKey(.gptk, preview)] == nil)
    #expect(model.isSelected(preview, in: .gptk))
    #expect(model.leftOutReasons.contains(AppModel.gptkLicenceDeclined(latest.version)))
    #expect(model.log.last?.text == "Apple's licence for GPTK \(latest.version) was not agreed to; it was left out")

    // Apply shows it again, from the kept image.
    await model.apply()
    #expect(model.gptkLicenceQuestion?.version == latest)
    #expect(await engine.fetches == 1)
    #expect(!model.leftOutReasons.contains(AppModel.gptkLicenceDeclined(latest.version)))
}

@Test @MainActor func cancellingOneBuildRunsTheOtherChanges() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, licence: .asks)
    let model = await tickedModel(engine)
    model.setSelected(true, preview, in: .wine)
    await model.apply()
    await model.answerGPTKLicence(agreed: false, to: try #require(model.gptkLicenceQuestion))
    #expect(model.results[ResultKey(.wine, preview)] == .done)
    #expect(model.results[ResultKey(.gptk, preview)] == nil)
    #expect(model.isSelected(preview, in: .gptk))
}

@Test @MainActor func onlyTheAnswerToTheQuestionAskedCounts() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, licence: .asks)
    let model = await tickedModel(engine)
    await model.apply()
    let question = try #require(model.gptkLicenceQuestion)
    let other = GPTKLicenceQuestion(version: question.version, build: "another build", rtf: question.rtf)
    await model.answerGPTKLicence(agreed: true, to: other)
    #expect(model.gptkLicenceQuestion == question)
    #expect(await engine.agreed.isEmpty)

    await model.answerGPTKLicence(agreed: true, to: question)
    // The sheet closing answers "no" again, too late to count.
    await model.answerGPTKLicence(agreed: false, to: question)
    #expect(gptk(of: model) == .installed(version: latest.version))
}

@Test @MainActor func anAgreementIsKeptPerBuildAndAnotherBuildAsksAgain() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, licence: .asks)
    let model = await tickedModel(engine)
    await model.apply()
    await model.answerGPTKLicence(agreed: true, to: try #require(model.gptkLicenceQuestion))

    let older = Sample.gptkVersions[1]
    model.pickGPTKVersion(older.id, for: try #require(model.runners.first { $0.path == preview }))
    model.setSelected(true, preview, in: .gptk)
    await model.apply()
    #expect(model.gptkLicenceQuestion?.version == older)
    await model.answerGPTKLicence(agreed: true, to: try #require(model.gptkLicenceQuestion))
    #expect(gptk(of: model) == .installed(version: older.version))

    // The first build, agreed to, asks nothing.
    model.pickGPTKVersion(latest.id, for: try #require(model.runners.first { $0.path == preview }))
    model.setSelected(true, preview, in: .gptk)
    await model.apply()
    #expect(model.gptkLicenceQuestion == nil)
    #expect(gptk(of: model) == .installed(version: latest.version))
}

@Test @MainActor func aKeptImageAsksWithoutADownload() async {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, licence: .asks)
    await engine.keepImage(of: latest)
    let model = await tickedModel(engine)
    await model.apply()
    #expect(model.gptkLicenceQuestion?.version == latest)
    #expect(await engine.fetches == 0)
}

@Test @MainActor func anUnlicensedBuildAsksNothingAndDownloadsOnce() async {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    let model = await tickedModel(engine)
    await model.apply()
    #expect(model.gptkLicenceQuestion == nil)
    #expect(await engine.fetches == 1)
    #expect(model.log.contains { $0.text == "Reusing GPTK \(latest.version) kept in Downloads" })
    #expect(gptk(of: model) == .installed(version: latest.version))
}

@Test @MainActor func anUnreadableLicenceLeavesTheBuildOutSayingWhy() async {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, licence: .unreadable)
    let model = await tickedModel(engine)
    model.setSelected(true, preview, in: .wine)
    await model.apply()
    #expect(model.gptkLicenceQuestion == nil)
    #expect(model.log.contains { $0.text == PreviewEngine.unreadableLicence })
    #expect(model.leftOutReasons.contains(AppModel.gptkLicenceUnreadable(latest.version)))
    #expect(model.isSelected(preview, in: .gptk))
    #expect(model.results[ResultKey(.gptk, preview)] == nil)
    #expect(model.results[ResultKey(.wine, preview)] == .done)
    #expect(gptk(of: model) == .stock(version: "3.0"))
}

@Test func theEmptyLicenceCannotBeLaidOut() {
    #expect(LicenceText.styled(PreviewEngine.emptyRTF) == nil)
}

/// RTF the engine accepts and AppKit cannot lay out is unreadable too:
/// no sheet without Agree, and no reason saying it was not agreed to.
@Test @MainActor func aLicenceThatCannotBeLaidOutLeavesTheBuildOutAsUnreadable() async {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, licence: .unrenderable)
    let model = await tickedModel(engine)
    await model.apply()
    let reason = AppModel.gptkLicenceUnreadable(latest.version)
    #expect(model.gptkLicenceQuestion == nil)
    #expect(model.leftOutReasons.contains(reason))
    #expect(!model.leftOutReasons.contains(AppModel.gptkLicenceDeclined(latest.version)))
    #expect(model.log.contains { $0.text == reason })
    #expect(model.isSelected(preview, in: .gptk))
    #expect(gptk(of: model) == .stock(version: "3.0"))
}

/// A download for the licence that fails leaves the build to its install,
/// which the engine refuses: the row stays queued, and Apply then asks.
@Test @MainActor func anInstallRefusedForItsLicenceStaysQueuedAndTheNextApplyAsks() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, licence: .asks, fetchFails: true)
    let model = await tickedModel(engine)
    await model.apply()
    #expect(model.gptkLicenceQuestion == nil)
    guard case .refused = model.results[ResultKey(.gptk, preview)] else {
        Issue.record("expected a refusal, got \(String(describing: model.results[ResultKey(.gptk, preview)]))")
        return
    }
    #expect(model.isSelected(preview, in: .gptk))
    #expect(gptk(of: model) == .stock(version: "3.0"))
    guard case .finished(let tally) = model.run else {
        Issue.record("The run is \(model.run)")
        return
    }
    #expect(tally == Tally(refused: 1))

    await model.apply()
    #expect(try #require(model.gptkLicenceQuestion).build == PreviewEngine.build(of: latest))
}

@Test @MainActor func twoBuildsAreAskedAboutInTurn() async throws {
    let crossOver = Sample.crossOver
    let older = Sample.gptkVersions[1]
    let engine = PreviewEngine(scenario: .twoCrossOvers, stepDelay: .zero, licence: .asks)
    let model = signedInModel(engine)
    await model.refresh()
    model.pickGPTKVersion(older.id, for: try #require(model.runners.first { $0.path == preview }))
    model.setSelected(true, crossOver, in: .gptk)
    let versions = AppModel.downloadedVersions(model.plannedJobs()).map(\.0)
    #expect(Set(versions) == [latest, older])

    await model.apply()
    let first = try #require(model.gptkLicenceQuestion)
    #expect(first.version == versions[0])
    await model.answerGPTKLicence(agreed: true, to: first)
    let second = try #require(model.gptkLicenceQuestion)
    #expect(second.version == versions[1])
    await model.answerGPTKLicence(agreed: false, to: second)

    #expect(await engine.fetches == 2)
    let agreedRunner = versions[0] == latest ? crossOver : preview
    let leftRunner = agreedRunner == crossOver ? preview : crossOver
    #expect(model.results[ResultKey(.gptk, agreedRunner)] == .done)
    #expect(model.results[ResultKey(.gptk, leftRunner)] == nil)
    #expect(model.isSelected(leftRunner, in: .gptk))
    #expect(model.leftOutReasons.contains(AppModel.gptkLicenceDeclined(versions[1].version)))
}

/// Two builds left out say so in one order, whichever was asked first.
@Test @MainActor func buildsLeftOutAreListedInTheOrderOfTheirVersions() async throws {
    let older = Sample.gptkVersions[1]
    let engine = PreviewEngine(scenario: .twoCrossOvers, stepDelay: .zero, licence: .asks)
    let model = signedInModel(engine)
    await model.refresh()
    model.pickGPTKVersion(older.id, for: try #require(model.runners.first { $0.path == preview }))
    model.setSelected(true, Sample.crossOver, in: .gptk)
    await model.apply()
    await model.answerGPTKLicence(agreed: false, to: try #require(model.gptkLicenceQuestion))
    await model.answerGPTKLicence(agreed: false, to: try #require(model.gptkLicenceQuestion))

    let expected = [latest, older].sorted { $0.id < $1.id }.map { AppModel.gptkLicenceDeclined($0.version) }
    #expect(model.leftOutReasons.filter(expected.contains) == expected)
}

// MARK: - The download before the question

@Test @MainActor func theDownloadShowsAsARunAndCancellingItRunsNothing() async {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, licence: .asks, fetchWaitsForCancel: true)
    let model = await tickedModel(engine)
    let before = model.run
    let apply = Task { await model.apply() }
    #expect(await eventually { model.download != nil })
    #expect(model.run.isRunning)
    #expect(model.runJobs.count == 1)
    #expect(model.runJobs.first?.section == .gptk)
    #expect(model.runJobs.first?.steps.first == Sample.keychainStep)
    #expect(model.download?.targets == [preview])

    model.cancelRun()
    #expect(model.isCancelling)
    await apply.value
    #expect(model.gptkLicenceQuestion == nil)
    #expect(model.run == before)
    #expect(model.runJobs.isEmpty)
    #expect(model.download == nil)
    #expect(!model.isCancelling)
    #expect(model.log.contains { $0.text == "Download cancelled; the partial file was removed." })
    #expect(await !engine.isKept(latest))
    #expect(gptk(of: model) == .stock(version: "3.0"))
    #expect(model.results[ResultKey(.gptk, preview)] == nil)
}

@Test @MainActor func aDownloadApplesSessionEndedAsksForTheSignInAndAsksAfterIt() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, licence: .asks)
    let model = await tickedModel(engine)
    await engine.setAcceptsSession(false)
    await model.apply()
    // The install meets the ended session and asks for the sign-in.
    #expect(model.gptkLicenceQuestion == nil)
    #expect(model.isSignInRequested)
    #expect(model.results[ResultKey(.gptk, preview)] == .failed(Sample.signInNeededSentence))

    await engine.setAcceptsSession(true)
    await model.signedIn(with: [SessionCookie(name: "myacinfo", value: "y", domain: ".apple.com")])
    let question = try #require(model.gptkLicenceQuestion)
    #expect(question.version == latest)
    #expect(gptk(of: model) == .stock(version: "3.0"))

    await model.answerGPTKLicence(agreed: true, to: question)
    #expect(gptk(of: model) == .installed(version: latest.version))
    #expect(model.results[ResultKey(.gptk, preview)] == .done)
}

@Test @MainActor func aRetryAfterSignInLeavesOutABuildNotAgreedTo() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero, licence: .asks)
    let model = await tickedModel(engine)
    await engine.setAcceptsSession(false)
    await model.apply()
    await engine.setAcceptsSession(true)
    await model.signedIn(with: [SessionCookie(name: "myacinfo", value: "y", domain: ".apple.com")])
    await model.answerGPTKLicence(agreed: false, to: try #require(model.gptkLicenceQuestion))
    #expect(gptk(of: model) == .stock(version: "3.0"))
    #expect(model.isSelected(preview, in: .gptk))
    #expect(model.leftOutReasons.contains(AppModel.gptkLicenceDeclined(latest.version)))
}

// MARK: - The text the sheet shows

@Test func theLicenceKeepsItsFormattingInTheSystemFont() throws {
    let rtf =
        #"{\rtf1\ansi{\fonttbl\f0\froman Times;}{\colortbl;\red255\green0\blue0;}"#
        + #"\f0\fs40 Title\par\fs24\cf1 Plain \b bold\b0  and \i italic\i0\par}"#
    let text = try #require(LicenceText.styled(Data(rtf.utf8)))
    #expect(text.string.hasPrefix("Title\nPlain bold and italic"))
    let system = NSFont.systemFont(ofSize: 12).familyName
    func font(at word: String) -> NSFont? {
        let at = (text.string as NSString).range(of: word).location
        return text.attribute(.font, at: at, effectiveRange: nil) as? NSFont
    }
    for word in ["Title", "Plain", "bold", "italic"] {
        #expect(font(at: word)?.familyName == system, "\(word) is not in the system font")
        let at = (text.string as NSString).range(of: word).location
        #expect(text.attribute(.foregroundColor, at: at, effectiveRange: nil) as? NSColor == .labelColor)
    }
    #expect(font(at: "Title")?.pointSize == 20)
    #expect(font(at: "Plain")?.pointSize == 12)
    #expect(font(at: "bold")?.fontDescriptor.symbolicTraits.contains(.bold) == true)
    #expect(font(at: "Plain")?.fontDescriptor.symbolicTraits.contains(.bold) == false)
    #expect(font(at: "italic")?.fontDescriptor.symbolicTraits.contains(.italic) == true)
}

@Test(arguments: ["not a licence", "{\\rtf1\\ansi   \\par}", ""])
func aLicenceWithoutRTFTextIsNotShown(_ rtf: String) {
    #expect(LicenceText.styled(Data(rtf.utf8)) == nil)
}

@Test func aRunWithoutAFontTakesTheSystemsSize() {
    #expect(LicenceText.systemFont(like: nil).pointSize == NSFont.systemFontSize)
}

// MARK: - Sample mode

@Test func theSamplesLicenceIsReadableRTF() throws {
    let text = try #require(LicenceText.styled(SampleWorld.madeUpLicence(latest)))
    #expect(text.string.hasPrefix("Sample licence for GPTK \(latest.version)"))
    #expect(text.string.contains("It is not Apple's licence."))
}
