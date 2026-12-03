import CuveeIdentifiers
import XCTest

/// Queue, review, then apply, and the pages around it: Review and Return
/// (#77), each run's own log in Activity, a runner's own pickers (#104), the
/// page's column (#106), what Games see says Cuvee leaves as it is (#110),
/// and the notes floating over a runner page's foot.
final class PlanFlowTests: UITestCase {
    /// The runner whose GPU identity is not patched yet, so ticking it
    /// queues a change.
    static let unpatched = "Yaagl ZZZ OS"
    /// What the footer says with that one change queued.
    static let queued = "1 change queued for \(unpatched)"
    /// The footer's outcome once that change is made.
    static let changed = "1 changed"
    /// The widest the page's column grows, as PanelMetrics has it.
    static let columnWidth: CGFloat = 820
    /// How far the page's content sits in from the column's edges, as
    /// PanelMetrics has it.
    static let contentInset: CGFloat = 24
    /// How far two frames may differ and still be the same layout: the
    /// window's scale rounds them.
    static let tolerance: CGFloat = 2
    /// How long Return is given to start a run that must not start: longer
    /// than a sample run takes to end.
    static let returnGrace: TimeInterval = 5
    /// How far each scroll moves the page.
    static let scrollStep: CGFloat = 1000
    /// How many scrolls it takes at most to reach the bottom of the longest
    /// sample page.
    static let scrollTries = 10

    // MARK: - Review and Return

    func testReviewShowsTheQueuedChangeAndReturnAppliesFromIt() throws {
        let app = try launchListed()
        try tickGPUIdentity(of: Self.unpatched, in: app)
        app.buttons.labeled("Review…").click()
        let sheet = app.sheets.firstMatch
        XCTAssertTrue(sheet.waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(sheet.staticTexts.showing("Review").exists)
        app.typeKey(.return, modifierFlags: [])
        XCTAssertTrue(sheet.waitForNonExistence(timeout: Self.timeout))
        XCTAssertTrue(app.staticTexts.showing(Self.changed).waitForExistence(timeout: Self.timeout))
    }

    func testReturnOnThePageAppliesNothing() throws {
        let app = try launchListed()
        try tickGPUIdentity(of: Self.unpatched, in: app)
        app.typeKey(.return, modifierFlags: [])
        XCTAssertFalse(app.staticTexts.showing(Self.changed).waitForExistence(timeout: Self.returnGrace))
        XCTAssertTrue(app.staticTexts.showing(Self.queued).exists)
    }

    // MARK: - Activity

    func testARunsLogStaysOpenAcrossTheLogAndKeepsItsLinesAfterClearLog() throws {
        let app = try launchListed()
        try tickGPUIdentity(of: Self.unpatched, in: app)
        app.buttons.labeled("Apply").click()
        XCTAssertTrue(app.staticTexts.showing(Self.changed).waitForExistence(timeout: Self.timeout))
        app.buttons.labeled("Activity").click()
        let show = app.disclosureTriangles.labeled("Show log")
        XCTAssertTrue(show.waitForExistence(timeout: Self.timeout))
        show.click()
        let lines = app.staticTexts.containing("Finished: \(Self.changed)")
        XCTAssertTrue(lines.waitForExistence(timeout: Self.timeout))

        app.radioButtons.labeled("Log").click()
        let clear = app.buttons.labeled("Clear Log")
        XCTAssertTrue(clear.waitForExistence(timeout: Self.timeout))
        clear.click()
        XCTAssertTrue(
            app.staticTexts.containing("Each run keeps its own lines under Runs.").waitForExistence(
                timeout: Self.timeout))

        app.radioButtons.labeled("Runs").click()
        XCTAssertTrue(app.disclosureTriangles.labeled("Hide log").waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(lines.waitForExistence(timeout: Self.timeout))
    }

    // MARK: - Pickers

    func testADXMTBuildPickedForOneYaaglLeavesTheOthersPicker() throws {
        let app = try launchListed()
        let picker = app.popUpButtons.identified(AccessibilityID.dxmtBuildPicker)
        app.buttons.labeled(Self.unpatched).click()
        XCTAssertTrue(picker.waitForExistence(timeout: Self.timeout))
        picker.click()
        let older = app.menuItems.matching(NSPredicate(format: "title BEGINSWITH %@", "v0.74")).firstMatch
        XCTAssertTrue(older.waitForExistence(timeout: Self.timeout))
        older.click()
        XCTAssertTrue(wait { (picker.value as? String)?.hasPrefix("v0.74") == true }, "the pick did not take")

        app.buttons.labeled("Yaagl OS").click()
        let title = app.staticTexts.matching(identifier: AccessibilityID.runnerPageTitle).showing("Yaagl OS")
        XCTAssertTrue(title.waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(picker.waitForExistence(timeout: Self.timeout))
        XCTAssertEqual(picker.value as? String, "Latest stable (v0.80)")
    }

    // MARK: - The page's column

    func testGamesSeeSpansTheColumnAndTheColumnCentresOnceTheTitleBarZooms() throws {
        let app = try launchListed()
        app.buttons.labeled("CrossOver Preview").click()
        let page = app.scrollViews.identified(AccessibilityID.runnerPage)
        let card = app.descendants(matching: .any).identified(AccessibilityID.runnerGamesSee)
        XCTAssertTrue(card.waitForExistence(timeout: Self.timeout))
        assertSpansTheColumn(card, of: page)

        // The system's default for a double-click on a title bar zooms the
        // window; here, the bar over the page.
        let window = app.windows.firstMatch
        let narrow = window.frame.width
        window.coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0)).withOffset(CGVector(dx: 0, dy: 14))
            .doubleClick()
        XCTAssertTrue(wait { window.frame.width > narrow }, "a double-click on the title bar did not zoom the window")
        XCTAssertGreaterThan(page.frame.width, Self.columnWidth, "the zoomed page is too narrow to centre a column")
        assertSpansTheColumn(card, of: page)
    }

    /// Checks that `card` is as wide as the page's column, less its inset,
    /// and centred in `page`.
    private func assertSpansTheColumn(_ card: XCUIElement, of page: XCUIElement, line: UInt = #line) {
        let column = min(page.frame.width, Self.columnWidth)
        XCTAssertEqual(card.frame.width, column - 2 * Self.contentInset, accuracy: Self.tolerance, line: line)
        XCTAssertEqual(card.frame.midX, page.frame.midX, accuracy: Self.tolerance, line: line)
    }

    // MARK: - Games see

    func testGamesSeeSaysWhichDXMTFileCuveeLeavesAsItIs() throws {
        let app = try launchListed(["--sample=nvapiLeftAsIs"])
        app.buttons.labeled("CrossOver Preview").click()
        XCTAssertTrue(
            app.staticTexts.containing("by itself, and Cuvee can't change it.").waitForExistence(
                timeout: Self.timeout))
    }

    // MARK: - Notes

    func testTheNotesFloatOverThePageAndItsLastLineScrollsClearOfThem() throws {
        let app = try launchListed(["--sample=allStates"], runners: ["CrossOver", "CrossOver Preview", "Yaagl OS"])
        app.buttons.labeled("CrossOver").click()
        let notes = app.descendants(matching: .any).identified(AccessibilityID.runnerNotes)
        XCTAssertTrue(notes.waitForExistence(timeout: Self.timeout))
        let blocker = notes.staticTexts.showing(
            "CrossOver is running. Quit it, including any running bottles, and try again.")
        XCTAssertTrue(blocker.waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(blocker.isHittable)

        // Scrolled down as far as it goes, the page's last line sits above
        // the notes, where it can be read and clicked.
        let page = app.scrollViews.identified(AccessibilityID.runnerPage)
        let last = app.staticTexts.showing("Bottles are shared by every CrossOver install.")
        XCTAssertTrue(last.waitForExistence(timeout: Self.timeout))
        for _ in 0..<Self.scrollTries where !(last.isHittable && last.frame.maxY <= notes.frame.minY) {
            page.scroll(byDeltaX: 0, deltaY: -Self.scrollStep)
        }
        XCTAssertTrue(last.isHittable, "the page's last line is under the notes at the bottom")
        XCTAssertLessThanOrEqual(last.frame.maxY, notes.frame.minY)
    }
}
