import CryptoKit
import CuveeBackend
import Foundation
import Testing

@testable import CuveeKit

@MainActor
private func model(_ terms: any TermsStore) -> AppModel {
    AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        termsStore: terms, isSampleData: true)
}

// MARK: - Asking

@Test @MainActor func theFirstStartAsksForTheTermsAndALaterOneDoesNot() throws {
    try withTemporaryDefaults { suite, _ in
        let first = model(DefaultsTermsStore(suiteName: suite))
        #expect(first.isAskingForTerms)
        first.agreeToTerms()
        #expect(!first.isAskingForTerms)
        #expect(!model(DefaultsTermsStore(suiteName: suite)).isAskingForTerms)
    }
}

/// A step back to an earlier Cuvee asks for nothing the user has not
/// already agreed to in a newer one.
@Test(arguments: [(-1, true), (0, false), (1, false)])
@MainActor func onlyTermsNewerThanTheOnesAgreedToAreAskedFor(_ steps: Int, _ asks: Bool) {
    #expect(model(MemoryTermsStore(agreed: CuveeTerms.version + steps)).isAskingForTerms == asks)
}

@Test @MainActor func agreeingIsLoggedOnceAndKeepsTheVersionAgreedTo() {
    let terms = MemoryTermsStore(agreed: 0)
    let model = model(terms)
    model.agreeToTerms()
    model.agreeToTerms()
    #expect(terms.agreedTermsVersion == CuveeTerms.version)
    #expect(model.log.map(\.text) == ["Agreed to Cuvee's terms"])
}

/// Cuvee's terms and Apple's for GPTK are two answers: one never stands for
/// the other.
@Test func eachTermsAreAgreedToAlone() throws {
    try withTemporaryDefaults { suite, _ in
        let store = DefaultsTermsStore(suiteName: suite)
        store.agree(toTerms: CuveeTerms.version)
        #expect(!store.acceptedGPTKTerms)
    }
    try withTemporaryDefaults { suite, _ in
        let store = DefaultsTermsStore(suiteName: suite)
        store.acceptGPTKTerms()
        #expect(store.agreedTermsVersion == 0)
    }
}

@Test @MainActor func aSampleRunAsksForTheTermsOnlyWhenToldTo() throws {
    for (option, asks) in [([], false), (["--sample-terms"], true)] {
        let launch = try LaunchArguments.parse(["Cuvee", "--sample"] + option)
        #expect(launch.makeSampleModel(world: SampleWorld(disk: StandInDisk())).isAskingForTerms == asks)
    }
}

/// The seconds until the page can be agreed to count down in its button.
@Test(arguments: [
    (CuveeTerms.secondsToRead, "Agree and Continue (10)", "in 10 seconds"),
    (2, "Agree and Continue (2)", "in 2 seconds"),
    (1, "Agree and Continue (1)", "in 1 second"),
    (0, "Agree and Continue", ""),
])
func theAgreeingButtonSaysHowLongItStillWaits(_ secondsLeft: Int, _ shown: String, _ spoken: String) {
    #expect(CuveeTerms.agree(secondsLeft: secondsLeft) == shown)
    #expect(CuveeTerms.wait(secondsLeft: secondsLeft) == spoken)
}

// MARK: - The text

/// What the user agreed to under each version: the SHA-256 of all its words.
/// A changed word fails here, so that nobody is held to a text they were
/// never shown. Where the meaning changed, count ``CuveeTerms/version`` up
/// and add its line; where only the wording did, put the new digest in the
/// current line.
private let agreedTexts = [
    1: "56e426bfe0c0641b748e3a571a25cc6d52f3f9da2acca23be3931338407632cd"
]

@Test func theTermsAreTheOnesTheirVersionStandsFor() {
    let words =
        CuveeTerms.points.flatMap { [$0.title, $0.text] } + [CuveeTerms.independence] + CuveeTerms.libraryTerms
    let digest = SHA256.hash(data: Data(words.joined(separator: "\n").utf8))
    #expect(agreedTexts[CuveeTerms.version] == digest.map { String(format: "%02x", $0) }.joined())
}

@Test func theLibrarysTermsAreShownWordForWord() {
    let text = CuveeBackend.libraryTerms()
    #expect(CuveeTerms.libraryTerms.first == "cuvee-d3dmetal.dylib")
    #expect(!CuveeTerms.libraryTerms.contains { $0.isEmpty || $0.contains(where: \.isNewline) })
    #expect(
        CuveeTerms.libraryTerms.flatMap { $0.split(separator: " ") } == text.split(whereSeparator: \.isWhitespace))
}
