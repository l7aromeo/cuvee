import AppKit
import XCTest

/// The text behind an info button. The longest is taller than a small screen,
/// such as CI's, which is where these tests say something: a larger screen
/// shows it whole.
final class InfoTextTests: UITestCase {
    static let runner = "CrossOver Preview"
    /// The switch with the longest text on the page.
    static let longest = "Multi frame generation"
    /// How far two edges may lie apart and still be the same: frames come in
    /// fractions of a point.
    static let tolerance: CGFloat = 2

    /// macOS lets a popover taller than the screen run on behind the Dock.
    func testATallTextStaysOnTheScreen() throws {
        let screen = try XCTUnwrap(NSScreen.main, "no screen to open the text on")
        let (popover, _) = try openLongest()
        // XCUITest measures from the screen's top, AppKit from its bottom.
        let bottom = screen.frame.maxY - screen.visibleFrame.minY
        XCTAssertLessThanOrEqual(
            popover.frame.height, screen.visibleFrame.height + Self.tolerance, "the text is taller than the screen")
        XCTAssertLessThanOrEqual(
            popover.frame.maxY, bottom + Self.tolerance, "the text's end lies below what the screen shows")
    }

    func testTheKeyboardReachesATallTextsEndAndClosesIt() throws {
        let (popover, app) = try openLongest()
        let text = popover.staticTexts.firstMatch
        let top = text.frame.minY
        app.typeKey(.end, modifierFlags: [])
        XCTAssertTrue(
            wait(until: { text.frame.maxY <= popover.frame.maxY }), "End does not show the text's last line")
        app.typeKey(.home, modifierFlags: [])
        XCTAssertTrue(
            wait(until: { abs(text.frame.minY - top) <= Self.tolerance }), "Home does not go back to its first line")
        app.typeKey(.escape, modifierFlags: [])
        XCTAssertTrue(popover.waitForNonExistence(timeout: Self.timeout), "Escape does not close the text")
    }

    /// Opens the longest text of the runner's page.
    private func openLongest() throws -> (popover: XCUIElement, app: XCUIApplication) {
        let app = try launchListed()
        app.buttons.labeled(Self.runner).click()
        clickInView(app.buttons.labeled("About \(Self.longest)"), in: app)
        let popover = app.popovers.firstMatch
        XCTAssertTrue(popover.waitForExistence(timeout: Self.timeout), "the info button opens nothing")
        return (popover, app)
    }
}
