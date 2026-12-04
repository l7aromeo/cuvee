import AppKit
import CuveeIdentifiers
import XCTest

/// Queue, review, then apply, and the pages around it: Review and Return
/// (#77), each run's own log in Activity, a runner's own pickers (#104), the
/// page's column (#106), what Games see says Cuvee leaves as it is (#110),
/// and the notes at a runner page's foot.
final class PlanFlowTests: UITestCase {
    /// The runner whose GPU identity is not patched yet, so ticking it
    /// queues a change.
    static let unpatched = "Yaagl ZZZ OS"
    /// What the footer says with that one change queued.
    static let queued = "1 change queued for \(unpatched)"
    /// The footer's outcome once that change is made.
    static let changed = "1 changed"
    /// The runner whose GPU identity is patched for the card it reports, so
    /// doing it again ends as it was.
    static let patched = "Yaagl OS"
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

    func testARedoThatChangesNothingSaysSoInItsRunsLog() throws {
        let app = try launchListed()
        try tickGPUIdentity(of: Self.patched, in: app)
        app.buttons.labeled("Apply").click()
        app.buttons.labeled("Activity").click()
        let show = app.disclosureTriangles.labeled("Show log")
        XCTAssertTrue(show.waitForExistence(timeout: Self.timeout))
        show.click()
        XCTAssertTrue(
            app.staticTexts.containing("\(Self.patched): winemac.so: Written again from scratch; nothing differs.")
                .waitForExistence(timeout: Self.timeout))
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

        // A narrow sidebar and a zoomed window leave a page wider than the
        // column even on a small screen, such as CI's 1024 by 768. The
        // system's default for a double-click on a title bar zooms the
        // window; here, the bar over the page.
        app.buttons.labeled("Narrow Sidebar").click()
        let window = app.windows.firstMatch
        let narrow = window.frame.width
        window.coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0)).withOffset(CGVector(dx: 0, dy: 14))
            .doubleClick()
        XCTAssertTrue(wait { window.frame.width > narrow }, "a double-click on the title bar did not zoom the window")
        XCTAssertGreaterThan(
            contentWidth(of: page, around: card), Self.columnWidth, "the zoomed page is too narrow to centre a column")
        assertSpansTheColumn(card, of: page)
    }

    /// How wide `page`'s content lays out, from `card`, centred in it: the
    /// content starts at the page's leading edge, so its width is twice the
    /// way to the card's middle.
    private func contentWidth(of page: XCUIElement, around card: XCUIElement) -> CGFloat {
        2 * (card.frame.midX - page.frame.minX)
    }

    /// Checks that `card` is as wide as the page's column, less its inset,
    /// and centred in the page's content: the whole page, or under a legacy
    /// scroller (a mouse connected, or "Show scroll bars: Always", as on
    /// CI's runners) the page less the scroller's slot while it shows.
    private func assertSpansTheColumn(_ card: XCUIElement, of page: XCUIElement, line: UInt = #line) {
        let content = contentWidth(of: page, around: card)
        let slot =
            NSScroller.preferredScrollerStyle == .legacy
            ? NSScroller.scrollerWidth(for: .regular, scrollerStyle: .legacy) : 0
        let widths = [page.frame.width, page.frame.width - slot]
        XCTAssertTrue(
            widths.contains { abs($0 - content) <= Self.tolerance },
            "the column centres in \(content) pt of a \(page.frame.width) pt page", line: line)
        let column = min(content, Self.columnWidth)
        XCTAssertEqual(card.frame.width, column - 2 * Self.contentInset, accuracy: Self.tolerance, line: line)
    }

    // MARK: - Games see

    func testGamesSeeIsOneQuietLineWhereEveryLayerAgreesAndShowsEachLayerWhereOneDiffers() throws {
        let app = try launchListed()
        let card = app.descendants(matching: .any).identified(AccessibilityID.runnerGamesSee)
        let pills = card.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", "DXGI"))

        // Yaagl OS's Wine, DXGI and NVAPI all tell the RTX 4090.
        app.buttons.labeled(Self.patched).click()
        let line = card.descendants(matching: .any)
            .matching(NSPredicate(format: "label BEGINSWITH %@", "Games see an NVIDIA GPU · RTX 4090")).firstMatch
        XCTAssertTrue(line.waitForExistence(timeout: Self.timeout))
        XCTAssertFalse(pills.firstMatch.exists, "a layer's pill shows though every layer agrees")

        // CrossOver Preview's D3DMetal tells a card its Wine does not.
        app.buttons.labeled("CrossOver Preview").click()
        XCTAssertTrue(pills.firstMatch.waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(card.staticTexts.showing("Games may see different cards").exists)
    }

    func testGamesSeeSaysWhichDXMTFileCuveeLeavesAsItIs() throws {
        let app = try launchListed(["--sample=nvapiLeftAsIs"])
        app.buttons.labeled("CrossOver Preview").click()
        XCTAssertTrue(
            app.staticTexts.containing("by itself, and Cuvee can't change it.").waitForExistence(
                timeout: Self.timeout))
    }

    // MARK: - Notes

    func testTheNotesSitBelowThePageInItsColumnAndTakeClicks() throws {
        let app = try launchListed(["--sample=allStates"], runners: ["CrossOver", "CrossOver Preview", "Yaagl OS"])
        app.buttons.labeled("CrossOver").click()
        let notes = app.descendants(matching: .any).identified(AccessibilityID.runnerNotes)
        XCTAssertTrue(notes.waitForExistence(timeout: Self.timeout))
        let blocker = notes.staticTexts.showing(
            "CrossOver is running. Quit it, including any running bottles, and try again.")
        XCTAssertTrue(blocker.waitForExistence(timeout: Self.timeout))
        // Nothing of the page lies under the notes, so what points there,
        // VoiceOver's pointer as XCUITest's hit test, finds them.
        XCTAssertTrue(blocker.isHittable, "the page lies under the notes")

        // In the column the page's cards are in, whatever the scroller.
        let card = app.descendants(matching: .any).identified(AccessibilityID.runnerGamesSee)
        XCTAssertTrue(card.waitForExistence(timeout: Self.timeout))
        XCTAssertEqual(notes.frame.minX, card.frame.minX, accuracy: Self.tolerance)
        XCTAssertEqual(notes.frame.width, card.frame.width, accuracy: Self.tolerance)

        // Scrolled down as far as it goes, the page's last line sits above
        // the notes, where it can be read and clicked.
        let page = app.scrollViews.identified(AccessibilityID.runnerPage)
        let last = app.staticTexts.showing("Bottles are shared by every CrossOver install.")
        XCTAssertTrue(last.waitForExistence(timeout: Self.timeout))
        // Which way a scroll's delta moves the page is the system's to say;
        // a scroll that does not move the last line up turns it round.
        var step = -Self.scrollStep
        for _ in 0..<Self.scrollTries where !(last.isHittable && last.frame.maxY <= notes.frame.minY) {
            let before = last.frame.minY
            page.scroll(byDeltaX: 0, deltaY: step)
            if last.frame.minY >= before { step = -step }
        }
        XCTAssertTrue(last.isHittable, "the page's last line is out of reach at the bottom")
        XCTAssertLessThanOrEqual(last.frame.maxY, notes.frame.minY)

        // A click on the notes reaches them: one of the two leftovers quits.
        notes.buttons.labeled("Force Quit Them").click()
        XCTAssertTrue(notes.staticTexts.containing("could not be force quit").waitForExistence(timeout: Self.timeout))
    }
}
