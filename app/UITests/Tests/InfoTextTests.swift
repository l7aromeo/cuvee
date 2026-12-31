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
        let before = try room()
        let (popover, _) = try openLongest()
        let room = try room()
        // What shows of a text that scrolls is its scroll view. The popover's
        // own edges are empty, so where they lie says nothing of the text.
        let scroller = popover.scrollViews.firstMatch
        let shown = (scroller.exists ? scroller : popover.staticTexts.firstMatch).frame
        XCTAssertTrue(
            room.contains(shown.minY) && room.contains(shown.maxY),
            "the text shows from \(shown.minY) to \(shown.maxY) and the screen has room from \(room), "
                + "\(before) before Cuvee opened; the popover is \(popover.frame)")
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

    /// The part of the screen between the menu bar and the Dock, from the top
    /// as XCUITest measures; AppKit measures from the first screen's bottom.
    /// Cuvee's own icon can change it: a Dock as wide as the screen gets lower
    /// with every icon.
    private func room() throws -> ClosedRange<CGFloat> {
        let first = try XCTUnwrap(NSScreen.screens.first, "no screen to open the text on")
        let free = (NSScreen.main ?? first).visibleFrame
        return (first.frame.maxY - free.maxY)...(first.frame.maxY - free.minY)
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
