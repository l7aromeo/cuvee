import Foundation
import Testing

@testable import CuveeKit

// What the sign-in sheet says when Apple's page cannot be loaded, and the
// loads it stops on purpose, which say nothing.

@Test func aLoadWithoutANetworkSaysApplesPageCouldNotBeReached() {
    let sentence = AppleSession.signInLoadFailure(URLError(.notConnectedToInternet))
    #expect(sentence?.hasPrefix("Couldn't reach Apple's sign-in page. ") == true)
    #expect(sentence?.count ?? 0 > "Couldn't reach Apple's sign-in page. ".count)
}

@Test func aHostThatCannotBeFoundSaysSoToo() {
    #expect(AppleSession.signInLoadFailure(URLError(.cannotFindHost)) != nil)
}

@Test func aLoadANewerOneReplacedSaysNothing() {
    #expect(AppleSession.signInLoadFailure(URLError(.cancelled)) == nil)
}

@Test func aPageTheSheetTurnedAwaySaysNothing() {
    let turnedAway = NSError(
        domain: AppleSession.webKitErrorDomain, code: AppleSession.frameLoadInterruptedByPolicyChange)
    #expect(AppleSession.signInLoadFailure(turnedAway) == nil)
}

@Test func anotherWebKitErrorSaysSo() {
    let other = NSError(domain: AppleSession.webKitErrorDomain, code: 101)
    #expect(AppleSession.signInLoadFailure(other) != nil)
}

@Test func theSamplesUnreachableAppleSaysWhatAnOfflineLoadSays() {
    #expect(
        AppleSession.signInLoadFailure(PreviewEngine.signInUnreachable)
            == "Couldn't reach Apple's sign-in page. The Internet connection appears to be offline.")
}
