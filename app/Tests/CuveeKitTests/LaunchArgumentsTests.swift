import Testing

@testable import CuveeKit

// Cuvee's own arguments: each accepted one reads as asked, an unknown one
// or one with an unknown value stops the launch naming it and what is
// accepted, and the arguments macOS or Xcode add are left alone.

private func parse(_ arguments: String...) throws(LaunchArgumentError) -> LaunchArguments {
    try LaunchArguments.parse(["Cuvee"] + arguments)
}

private func refusal(_ arguments: String...) -> String? {
    do throws(LaunchArgumentError) {
        _ = try LaunchArguments.parse(["Cuvee"] + arguments)
        return nil
    } catch {
        return error.message
    }
}

// MARK: - Accepted

@Test func noArgumentsRunTheRealEngine() throws {
    #expect(try parse() == LaunchArguments())
    #expect(try parse().scenario == nil)
}

@Test func onlyTheMacsOwnRunKeepsTheWindowsState() throws {
    #expect(try parse().keepsWindowState)
    #expect(try !parse("--sample").keepsWindowState)
    #expect(try !parse("--sample=putBack").keepsWindowState)
}

@Test func aBareSampleIsTheTypicalScenario() throws {
    #expect(try parse("--sample").scenario == "typical")
}

/// Which disks exist is the engine's to say when it starts, so any name is
/// taken here.
@Test(arguments: ["typical", "allStates", "bottlesWaiting", "aDiskNotYetBuilt"])
func aScenarioIsTakenByItsName(_ scenario: String) throws {
    #expect(try parse("--sample=\(scenario)").scenario == scenario)
}

@Test(arguments: SampleWorld.AppleAnswer.allCases)
func everyAppleAnswerIsAccepted(_ answer: SampleWorld.AppleAnswer) throws {
    #expect(try parse("--sample", "--sample-apple=\(answer.rawValue)").appleAnswer == answer)
}

@Test(arguments: SampleUpdater.Answer.allCases)
func everyUpdateAnswerIsAccepted(_ answer: SampleUpdater.Answer) throws {
    let launch = try parse("--sample", "--sample-update=\(answer.rawValue)")
    #expect(launch.updateAnswer == answer)
    #expect(!launch.sampleUsesSparkle)
}

@Test func theUpdateCheckCanBeSparkles() throws {
    #expect(try parse("--sample", "--sample-update=sparkle").sampleUsesSparkle)
}

@Test func theSamplesStepsAreRead() throws {
    let launch = try parse("--sample", "--sample-apply", "--sample-hand-picked", "--sample-recheck=fails")
    #expect(launch.autoApply)
    #expect(launch.addsHandPicked)
    #expect(launch.failsRechecks)
}

@Test func theWindowOpensAtItsMinimumOnlyWhenTheSampleAsks() throws {
    #expect(try parse("--sample", "--sample-window=minimum").opensAtMinimum)
    #expect(try !parse("--sample").opensAtMinimum)
}

@Test func theSamplesAppleSessionAndDownloadsAreRead() throws {
    let signedIn = try parse("--sample", "--sample-signed-in", "--sample-slow-download")
    #expect(signedIn.startsSignedIn && !signedIn.endsSessionAtDownload && signedIn.slowDownload)
    let ending = try parse("--sample", "--sample-session-ends")
    #expect(ending.startsSignedIn && ending.endsSessionAtDownload && !ending.slowDownload)
    #expect(!ending.servesLicence)
    let licensed = try parse("--sample", "--sample-licence")
    #expect(licensed.startsSignedIn && licensed.servesLicence && !licensed.endsSessionAtDownload)
}

@Test func theSamplesMacOSMayRefuseAppManagement() throws {
    #expect(try parse("--sample", "--sample-no-app-management").deniesAppManagement)
    #expect(try !parse("--sample").deniesAppManagement)
}

@Test func theSamplesRunnerMayOpenAndQuitByItself() throws {
    #expect(try parse("--sample", "--sample-live").opensAndQuitsRunner)
    #expect(try !parse("--sample").opensAndQuitsRunner)
}

@Test func theSamplesSavedRunsMayBeUnreadable() throws {
    #expect(try parse("--sample", "--sample-saved-runs-unreadable").savedRunsUnreadable)
    #expect(try !parse("--sample").savedRunsUnreadable)
}

@Test func theSampleMayStartBeforeTheTermsAreAgreedTo() throws {
    #expect(try parse("--sample", "--sample-terms").startsBeforeTerms)
    #expect(try !parse("--sample").startsBeforeTerms)
}

@Test func theSignInOpensReachableOrNot() throws {
    let reachable = try parse("--sample", "--sample-sign-in")
    #expect(reachable.showSignIn && !reachable.signInUnreachable)
    let unreachable = try parse("--sample", "--sample-sign-in=unreachable")
    #expect(unreachable.showSignIn && unreachable.signInUnreachable)
}

@Test(arguments: LaunchArguments.Appearance.allCases)
func everyAppearanceIsAccepted(_ appearance: LaunchArguments.Appearance) throws {
    #expect(try parse("--appearance=\(appearance.rawValue)").appearance == appearance)
}

@Test(arguments: ["0", "0.45", "1"])
func aGlassTintFromZeroToOneIsAccepted(_ tint: String) throws {
    #expect(try parse("--glass-tint=\(tint)").glassTint == Double(tint))
}

@Test func theLastOfARepeatedOptionCounts() throws {
    #expect(try parse("--sample=empty", "--sample=offline").scenario == "offline")
    #expect(!(try parse("--sample", "--sample-update=sparkle", "--sample-update=offline").sampleUsesSparkle))
}

// MARK: - Left alone

@Test func argumentsMacOSAndXcodeAddAreLeftAlone() throws {
    let launch = try parse("-NSDocumentRevisionsDebugMode", "YES", "-AppleLanguages", "(en)", "--sample=empty")
    #expect(launch.scenario == "empty")
}

@Test func theProcessNameIsNotAnArgument() throws {
    #expect(try LaunchArguments.parse(["--sample-bogus"]) == LaunchArguments())
}

// MARK: - Refused

@Test(arguments: ["--sample-aply", "--samples", "--appearances=dark", "--glass-tinted=0.4", "--sample-"])
func anUnknownOptionIsNamedWithEveryOption(_ argument: String) {
    let message = refusal("--sample", argument)
    #expect(message?.hasPrefix("Unknown argument \(argument).\n") == true)
    #expect(message?.hasSuffix(LaunchArguments.usage) == true)
}

@Test func theUsageListsEveryOptionAndItsValues() {
    #expect(
        LaunchArguments.usage == """
            Cuvee's own arguments:
              --sample[=scenario]
              --sample-apple=versions|signInNeeded|notEntitled|noneListed|unexpected
              --sample-apply
              --sample-update=upToDate|offline|found|noKey|sparkle
              --sample-sign-in[=unreachable]
              --sample-signed-in
              --sample-session-ends
              --sample-licence
              --sample-slow-download
              --sample-hand-picked
              --sample-recheck=fails
              --sample-no-app-management
              --sample-live
              --sample-saved-runs-unreadable
              --sample-terms
              --sample-window=minimum
              --appearance=light|dark
              --glass-tint=a number from 0 to 1
            """)
}

@Test func anEmptyScenarioIsRefused() {
    #expect(
        refusal("--sample=")
            == "Unknown value in --sample=. --sample accepts no value or the scenario of a disk `just sample-disk` built."
    )
}

@Test func anUnknownAppleAnswerIsNamedWithTheAnswers() {
    #expect(
        refusal("--sample", "--sample-apple=later")
            == "Unknown value in --sample-apple=later. --sample-apple accepts versions, signInNeeded, notEntitled, "
            + "noneListed, unexpected.")
}

@Test func anUnknownUpdateAnswerIsNamedWithTheAnswers() {
    #expect(
        refusal("--sample", "--sample-update=never")
            == "Unknown value in --sample-update=never. --sample-update accepts upToDate, offline, found, noKey, "
            + "sparkle.")
}

@Test(arguments: ["--sample-apple", "--sample-update", "--sample-recheck", "--sample-window"])
func aSampleOptionMissingItsValueIsRefused(_ argument: String) {
    #expect(refusal("--sample", argument)?.hasPrefix("Unknown value in \(argument). \(argument) accepts ") == true)
}

@Test(arguments: ["--appearance", "--glass-tint"])
func anOptionMissingItsValueIsRefused(_ argument: String) {
    #expect(refusal(argument)?.hasPrefix("Unknown value in \(argument). \(argument) accepts ") == true)
}

@Test(arguments: [
    "--sample-apply=yes", "--sample-hand-picked=1", "--sample-signed-in=no", "--sample-session-ends=now",
    "--sample-slow-download=2", "--sample-no-app-management=yes", "--sample-live=fast", "--sample-licence=on",
    "--sample-saved-runs-unreadable=yes", "--sample-terms=agreed",
])
func aValueForAnOptionThatTakesNoneIsRefused(_ argument: String) {
    #expect(refusal("--sample", argument)?.contains(" accepts no value.") == true)
}

@Test func anUnknownSignInValueIsRefused() {
    #expect(
        refusal("--sample", "--sample-sign-in=offline")
            == "Unknown value in --sample-sign-in=offline. --sample-sign-in accepts no value or unreachable.")
}

@Test func anUnknownRecheckIsRefused() {
    #expect(
        refusal("--sample", "--sample-recheck=succeeds")
            == "Unknown value in --sample-recheck=succeeds. --sample-recheck accepts fails.")
}

@Test func anUnknownWindowSizeIsRefused() {
    #expect(
        refusal("--sample", "--sample-window=narrow")
            == "Unknown value in --sample-window=narrow. --sample-window accepts minimum.")
}

@Test func anUnknownAppearanceIsNamedWithTheAppearances() {
    #expect(
        refusal("--appearance=sepia") == "Unknown value in --appearance=sepia. --appearance accepts light, dark.")
}

@Test(arguments: ["-0.1", "1.5", "half", "nan", ""])
func aGlassTintOutsideZeroToOneIsRefused(_ tint: String) {
    #expect(
        refusal("--glass-tint=\(tint)")
            == "Unknown value in --glass-tint=\(tint). --glass-tint accepts a number from 0 to 1.")
}

@Test(arguments: [
    "--sample-apply", "--sample-sign-in", "--sample-update=found", "--sample-recheck=fails", "--sample-signed-in",
    "--sample-session-ends", "--sample-slow-download", "--sample-no-app-management", "--sample-live",
    "--sample-saved-runs-unreadable", "--sample-window=minimum", "--sample-licence", "--sample-terms",
])
func aSampleOptionWithoutSampleIsRefused(_ argument: String) {
    #expect(refusal(argument) == "\(argument) works only with --sample.")
}

@Test func aSampleOptionBeforeSampleIsAccepted() throws {
    #expect(try parse("--sample-apply", "--sample").autoApply)
}

// MARK: - AppKit's reading of the same arguments

@Test func appKitOpensNoArgumentAsADocument() {
    // A word AppKit leaves unpaired would otherwise be opened as a document,
    // and no window would show.
    #expect(LaunchArguments.appKitDefaults == ["NSTreatUnknownArgumentsAsOpen": "NO"])
}
