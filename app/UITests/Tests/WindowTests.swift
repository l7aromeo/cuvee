import CuveeIdentifiers
import XCTest

/// The window's flows on the sample's typical Mac: CrossOver Preview and two
/// Yaagl editions, of which Yaagl ZZZ OS has its Wine as shipped.
final class WindowTests: UITestCase {
    /// Every runner of the typical sample, as the sidebar lists it.
    static let runners = ["CrossOver Preview", "Yaagl OS", "Yaagl ZZZ OS"]
    /// The runner whose GPU identity is not patched yet, so ticking it
    /// queues a change.
    static let unpatched = "Yaagl ZZZ OS"

    func testEachSidebarRowOpensItsRunnersPage() throws {
        let app = try launchListed()
        for name in Self.runners {
            app.buttons.labeled(name).click()
            let title = app.staticTexts.matching(identifier: AccessibilityID.runnerPageTitle).showing(name)
            XCTAssertTrue(title.waitForExistence(timeout: Self.timeout), "\(name)'s row did not open its page")
        }
    }

    func testActivityOpensWithTheLog() throws {
        let app = try launchListed()
        let row = app.buttons.labeled("Activity")
        XCTAssertTrue(row.waitForExistence(timeout: Self.timeout))
        row.click()
        XCTAssertTrue(app.buttons.labeled("Copy Log").waitForExistence(timeout: Self.timeout))
    }

    func testTickingARowCountsItInTheFooter() throws {
        let app = try launchListed()
        try tickGPUIdentity(of: Self.unpatched, in: app)
        XCTAssertTrue(
            app.staticTexts.showing("1 change queued for \(Self.unpatched)").waitForExistence(timeout: Self.timeout))
    }

    func testApplyMakesTheQueuedChangeAndSaysSo() throws {
        let app = try launchListed()
        try tickGPUIdentity(of: Self.unpatched, in: app)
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

    /// Launches the app and waits until the sidebar lists every runner of
    /// the sample. Rows below them, Activity among them, move down as the
    /// runners come in, and a click aimed before then lands on another row.
    private func launchListed() throws -> XCUIApplication {
        let app = try launch()
        for name in Self.runners {
            XCTAssertTrue(app.buttons.labeled(name).waitForExistence(timeout: Self.timeout), "no sidebar row \(name)")
        }
        return app
    }

    /// Opens `runner`'s page and ticks its GPU identity row.
    private func tickGPUIdentity(of runner: String, in app: XCUIApplication) throws {
        app.buttons.labeled(runner).click()
        let box = app.checkBoxes.labeled("GPU identity")
        XCTAssertTrue(box.waitForExistence(timeout: Self.timeout))
        box.click()
    }
}
