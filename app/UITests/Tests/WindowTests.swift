import AppKit
import CuveeIdentifiers
import XCTest

/// The window's flows on the sample's typical Mac: CrossOver Preview and two
/// Yaagl editions, of which Yaagl ZZZ OS has its Wine as shipped.
final class WindowTests: UITestCase {
    /// The runner whose GPU identity is not patched yet, so turning it on
    /// queues a change.
    static let unpatched = "Yaagl ZZZ OS"
    /// The size the window opens at with no saved frame, which sample mode
    /// never has: tall enough for a runner's "What games are told" and
    /// most of its Components.
    static let defaultSize = CGSize(width: 1040, height: 860)
    /// How far two sizes may differ and still be the same: the window's
    /// scale rounds them.
    static let tolerance: CGFloat = 2

    func testTheWindowOpensAtItsDefaultSize() throws {
        // A screen smaller than the default, such as CI's 1024 by 768,
        // fits the window to the part of it the menu bar and Dock leave.
        let screen = try XCTUnwrap(NSScreen.main, "no screen to open the window on").visibleFrame.size
        let expected = CGSize(
            width: min(Self.defaultSize.width, screen.width), height: min(Self.defaultSize.height, screen.height))
        let app = try launchListed()
        let window = app.windows.firstMatch
        XCTAssertTrue(window.waitForExistence(timeout: Self.timeout))
        let opened = window.frame.size
        XCTAssertTrue(
            abs(opened.width - expected.width) <= Self.tolerance
                && abs(opened.height - expected.height) <= Self.tolerance,
            "the window opened at \(opened), not its default size as far as the screen \(screen) holds it")
    }

    func testEachSidebarRowOpensItsRunnersPage() throws {
        let app = try launchListed()
        for name in Self.typicalRunners {
            app.buttons.labeled(name).click()
            let title = app.staticTexts.matching(identifier: AccessibilityID.runnerPageTitle).showing(name)
            XCTAssertTrue(title.waitForExistence(timeout: Self.timeout), "\(name)'s row did not open its page")
        }
    }

    func testActivityOpensOnRunsWithTheLogOneClickAway() throws {
        let app = try launchListed()
        let row = app.buttons.labeled("Activity")
        XCTAssertTrue(row.waitForExistence(timeout: Self.timeout))
        row.click()
        XCTAssertTrue(app.staticTexts.showing("Nothing has run yet.").waitForExistence(timeout: Self.timeout))
        app.radioButtons.labeled("Log").click()
        XCTAssertTrue(app.buttons.labeled("Copy Log").waitForExistence(timeout: Self.timeout))
    }

    func testTurningARowOnCountsItInTheFooter() throws {
        let app = try launchListed()
        try turnOnGPUIdentity(of: Self.unpatched, in: app)
        XCTAssertTrue(
            app.staticTexts.showing("1 change queued for \(Self.unpatched)").waitForExistence(timeout: Self.timeout))
    }

    func testApplyMakesTheQueuedChangeAndSaysSo() throws {
        let app = try launchListed()
        try turnOnGPUIdentity(of: Self.unpatched, in: app)
        app.buttons.labeled("Apply").click()
        // The footer's outcome: the one runner change made.
        XCTAssertTrue(app.staticTexts.showing("1 changed").waitForExistence(timeout: Self.timeout))
    }

    func testTheSignInSheetOpensAndCancels() throws {
        // As without a network: the sheet loads nothing, so no test reaches
        // Apple.
        let app = try launch(["--sample-sign-in=unreachable"])
        let sheet = app.sheets.firstMatch
        XCTAssertTrue(sheet.waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(sheet.buttons.labeled("Try Again").waitForExistence(timeout: Self.timeout))
        sheet.buttons.labeled("Cancel").click()
        XCTAssertTrue(sheet.waitForNonExistence(timeout: Self.timeout))
    }
}
