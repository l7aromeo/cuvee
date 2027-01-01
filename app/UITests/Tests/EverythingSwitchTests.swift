import CuveeIdentifiers
import XCTest

/// The switch at the top of a runner's page: its line names what it turns on,
/// one click queues all of it and another takes it back, and once all is
/// applied turning it off queues putting everything back. What it counts in
/// each state of a page comes from the model, whose tests check it.
final class EverythingSwitchTests: UITestCase {
    /// A runner of the typical sample with nothing of Cuvee's on it yet.
    static let runner = "Yaagl ZZZ OS"
    static let off = "Turns on GPU identity and DXMT."
    static let queued = "Queued: GPU identity and DXMT. Apply makes the changes."
    static let on = "Everything here is on and up to date."
    static let leaving = "Queued to take out: GPU identity and DXMT. Turn this on to keep everything as it is."

    func testTheSwitchTurnsThePageOnTakesItBackAndPutsItBack() throws {
        let app = try launchListed()
        app.buttons.labeled(Self.runner).click()
        let toggle = app.descendants(matching: .any).identified(AccessibilityID.everythingSwitch)
        XCTAssertTrue(toggle.waitForExistence(timeout: Self.timeout), "the page has no switch for everything")
        XCTAssertEqual(toggle.label, "Turn everything on")
        let rows = [AccessibilityID.identitySwitch, AccessibilityID.dxmtSwitch].map { rowSwitch($0, in: app) }
        expect(toggle, on: false, line: Self.off, footer: "No changes queued", in: app)
        clickInView(toggle, in: app)
        expect(toggle, on: true, line: Self.queued, footer: "2 changes queued for \(Self.runner)", in: app)
        clickInView(toggle, in: app)
        expect(toggle, on: false, line: Self.off, footer: "No changes queued", in: app)
        clickInView(toggle, in: app)
        app.buttons.labeled("Apply").click()
        expect(toggle, on: true, line: Self.on, footer: "2 changed", in: app)
        for row in rows { XCTAssertEqual(row.value as? Int, 1, "\(row) reads off though everything is on") }
        clickInView(toggle, in: app)
        expect(toggle, on: false, line: Self.leaving, footer: "1 change queued for \(Self.runner)", in: app)
        for control in [
            rows[0], rows[1], app.popUpButtons.identified(AccessibilityID.cardPicker),
            app.popUpButtons.identified(AccessibilityID.dxmtBuildPicker), app.buttons.labeled("Restore Originals"),
        ] {
            XCTAssertTrue(control.exists, "\(control) is not on the page")
            XCTAssertFalse(control.isEnabled, "\(control) can be used beside the queued put-back")
        }
        for row in rows { XCTAssertEqual(row.value as? Int, 0, "\(row) reads on though it goes back") }
        app.buttons.labeled("Apply").click()
        expect(toggle, on: false, line: Self.off, footer: "2 changed", in: app)
    }

    /// everythingOn has every switch of CrossOver Preview on over an earlier
    /// Cuvee's libraries, so the page's switch is off until it updates them.
    /// CrossOver 26.3 has all it can have: its D3DMetal is too old for two. Only
    /// signed in to Apple does Cuvee know that its GPTK is the latest, and that
    /// CrossOver Preview's own is newer, whose row stays off.
    func testTheSwitchUpdatesWhatAnEarlierVersionLeft() throws {
        let (crossOver, preview) = ("CrossOver", "CrossOver Preview")
        let app = try launchListed(
            ["--sample=everythingOn", "--sample-signed-in"], runners: [crossOver, preview])
        app.buttons.labeled(crossOver).click()
        let toggle = app.descendants(matching: .any).identified(AccessibilityID.everythingSwitch)
        XCTAssertTrue(toggle.waitForExistence(timeout: Self.timeout), "the page has no switch for everything")
        expect(
            toggle, on: true, line: "Everything else is on and up to date. 2 can't be turned on; each says why.",
            footer: "No changes queued", in: app)
        app.buttons.labeled(preview).click()
        let stays = "CrossOver's own Game Porting Toolkit is newer than what Cuvee would install, so it stays."
        expect(
            toggle, on: false, line: "Needs an update: 4 switches. \(stays)", footer: "No changes queued", in: app)
        clickInView(toggle, in: app)
        expect(
            toggle, on: true, line: "Queued: 4 switches. Apply makes the changes. \(stays)",
            footer: "4 changes queued for \(preview)", in: app)
        app.buttons.labeled("Apply").click()
        // Two switches share each library, so the second finds it current.
        expect(
            toggle, on: true, line: "Everything else is on and up to date. \(stays)",
            footer: "2 changed, 2 already done", in: app)
    }

    /// Waits until the switch, its line and the footer read as given.
    private func expect(
        _ toggle: XCUIElement, on: Bool, line words: String, footer: String, in app: XCUIApplication,
        line: UInt = #line
    ) {
        let said = app.staticTexts.identified(AccessibilityID.everythingLine)
        XCTAssertTrue(
            wait { said.value as? String == words }, "the line reads \(said.value ?? "nothing")", line: line)
        XCTAssertEqual(toggle.value as? Int, on ? 1 : 0, "the switch reads otherwise", line: line)
        XCTAssertTrue(
            app.staticTexts.showing(footer).waitForExistence(timeout: Self.timeout),
            "the footer does not say \(footer)",
            line: line)
    }
}
