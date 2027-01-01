import CuveeIdentifiers
import XCTest

/// Queue, review, then apply, and the pages around it: Review and Return,
/// each run's own log in Activity, a runner's own pickers, the page's column,
/// what the What games are told card says Cuvee leaves as it is, and the
/// notes at a runner page's foot.
final class PlanFlowTests: UITestCase {
    /// The runner whose GPU identity is not patched yet, so turning it on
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
        try turnOnGPUIdentity(of: Self.unpatched, in: app)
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
        try turnOnGPUIdentity(of: Self.unpatched, in: app)
        app.typeKey(.return, modifierFlags: [])
        XCTAssertFalse(app.staticTexts.showing(Self.changed).waitForExistence(timeout: Self.returnGrace))
        XCTAssertTrue(app.staticTexts.showing(Self.queued).exists)
    }

    // MARK: - Turning a row off

    /// A row that is on is queued to go back by its switch, which takes that
    /// back too; Apply puts the original back, and the row says whose it is.
    func testARowTurnedOffGoesBackWithApplyAndSaysWhatIsBack() throws {
        let app = try launchListed()
        try turnOnGPUIdentity(of: Self.unpatched, in: app)
        app.buttons.labeled("Apply").click()
        XCTAssertTrue(app.staticTexts.showing(Self.changed).waitForExistence(timeout: Self.timeout))
        let toggle = rowSwitch(AccessibilityID.identitySwitch, in: app)
        XCTAssertTrue(wait { toggle.isEnabled && toggle.value as? Int == 1 }, "a patched row does not read on")
        let goes = app.staticTexts.showing("Queued to report the Apple GPU again, putting back Yaagl's own files.")
        // With nothing queued the footer says how the last run ended.
        for (on, footer) in [(0, Self.queued), (1, Self.changed), (0, Self.queued)] {
            clickInView(toggle, in: app)
            XCTAssertTrue(wait { toggle.value as? Int == on }, "the switch does not turn")
            XCTAssertTrue(app.staticTexts.showing(footer).waitForExistence(timeout: Self.timeout), "no \(footer)")
            XCTAssertEqual(goes.exists, on == 0, "the row's line does not follow its switch")
        }
        app.buttons.labeled("Apply").click()
        XCTAssertTrue(
            app.staticTexts.showing("Yaagl's own Wine files are back.").waitForExistence(timeout: Self.timeout),
            "the row does not say what is back")
        XCTAssertEqual(toggle.value as? Int, 0, "the row reads on with the original back")
    }

    // MARK: - Activity

    func testARunsLogStaysOpenAcrossTheLogAndKeepsItsLinesAfterClearLog() throws {
        let app = try launchListed()
        try turnOnGPUIdentity(of: Self.unpatched, in: app)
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
        try patchGPUIdentityAgain(of: Self.patched, in: app)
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
        clickInView(picker, in: app)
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
        // At its minimum the window is narrower than any screen, so zooming
        // widens it.
        let app = try launchListed([Self.atMinimum])
        app.buttons.labeled("CrossOver Preview").click()
        let window = app.windows.firstMatch
        let page = app.scrollViews.identified(AccessibilityID.runnerPage)
        let content = app.descendants(matching: .any).identified(AccessibilityID.runnerPageContent)
        let card = app.descendants(matching: .any).identified(AccessibilityID.runnerGamesSee)
        XCTAssertTrue(
            content.waitForExistence(timeout: Self.timeout),
            "runner-page.content is missing from the accessibility tree")
        // While it reads, the card is one line sized to its words; read, it
        // spans the column. CrossOver Preview's layers tell another card.
        XCTAssertTrue(card.staticTexts.showing("Left to do").waitForExistence(timeout: Self.timeout))
        assertSpansTheColumn(settled(ColumnFrames(window: window, page: page, content: content, card: card)))

        // A narrow sidebar and a zoomed window leave a page wider than the
        // column even on a small screen, such as CI's 1024 by 768. The
        // system's default for a double-click on a title bar zooms the
        // window; here, the bar over the page.
        app.buttons.labeled("Narrow Sidebar").click()
        let narrow = window.frame.width
        window.coordinate(withNormalizedOffset: CGVector(dx: 0.6, dy: 0)).withOffset(CGVector(dx: 0, dy: 14))
            .doubleClick()
        XCTAssertTrue(wait { window.frame.width > narrow }, "a double-click on the title bar did not zoom the window")
        let zoomed = settled(ColumnFrames(window: window, page: page, content: content, card: card))
        XCTAssertGreaterThan(
            zoomed.content.width, Self.columnWidth, "the zoomed page is too narrow to centre a column: \(zoomed)")
        assertSpansTheColumn(zoomed)
    }

    /// Where the window, the runner page, the page's content and its Games
    /// see card are, read together.
    private struct ColumnFrames: Equatable, CustomStringConvertible {
        let window, page, content, card: CGRect

        @MainActor init(window: XCUIElement, page: XCUIElement, content: XCUIElement, card: XCUIElement) {
            self.window = window.frame
            self.page = page.frame
            self.content = content.frame
            self.card = card.frame
        }

        var description: String {
            "window \(window.width) wide, page \(page.minX)+\(page.width), "
                + "content \(content.minX)+\(content.width), card \(card.minX)+\(card.width)"
        }
    }

    /// `read` once the window and the page have stopped moving: two reads a
    /// tenth of a second apart that agree. XCUITest reads each frame on its
    /// own, so frames read while the window or the page still changes size
    /// belong to different layouts. Every layout read on the way is written
    /// to the test's log.
    private func settled(_ read: @autoclosure () -> ColumnFrames, line: UInt = #line) -> ColumnFrames {
        var last = read()
        print("column frames: \(last)")
        let still = wait {
            let now = read()
            defer { last = now }
            if now == last { return true }
            print("column frames: \(now)")
            return false
        }
        XCTAssertTrue(still, "the page kept changing: \(last)", line: line)
        return last
    }

    /// Checks that the card is as wide as the page's column, less its inset,
    /// and centred in the page's content as its scroll view lays it: from
    /// the page's leading edge, and no wider than the page. Under a legacy
    /// scroller (a mouse connected, or "Show scroll bars: Always", as on
    /// CI's runners) AppKit makes it narrower by the scroller's slot, which
    /// the app reads and the test does not guess at.
    private func assertSpansTheColumn(_ frames: ColumnFrames, line: UInt = #line) {
        XCTAssertEqual(frames.content.minX, frames.page.minX, accuracy: Self.tolerance, "\(frames)", line: line)
        XCTAssertLessThanOrEqual(frames.content.width, frames.page.width, "\(frames)", line: line)
        let column = min(frames.content.width, Self.columnWidth)
        XCTAssertEqual(
            frames.card.width, column - 2 * Self.contentInset, accuracy: Self.tolerance, "\(frames)", line: line)
        XCTAssertEqual(frames.card.midX, frames.content.midX, accuracy: Self.tolerance, "\(frames)", line: line)
    }

    // MARK: - What games are told

    func testGamesAreToldIsOneQuietLineWhereEveryLayerTellsThePickAndShowsEachLayerWhereOneDoesNot() throws {
        let app = try launchListed()
        let card = app.descendants(matching: .any).identified(AccessibilityID.runnerGamesSee)
        let chips = card.descendants(matching: .any).matching(NSPredicate(format: "label BEGINSWITH %@", "DXGI"))

        // Yaagl OS's Wine, DXGI and NVAPI all tell the RTX 4090, the pick.
        app.buttons.labeled(Self.patched).click()
        let line = card.descendants(matching: .any)
            .matching(NSPredicate(format: "label BEGINSWITH %@", "Games are told RTX 4090")).firstMatch
        XCTAssertTrue(line.waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(card.staticTexts.showing("What games are told").exists)
        XCTAssertFalse(chips.firstMatch.exists, "a layer's chip shows though every layer tells the pick")

        // CrossOver Preview, unpicked, reports the RTX 5090 its Wine holds
        // from the earlier scripts; Wine's driver and D3DMetal tell another.
        app.buttons.labeled("CrossOver Preview").click()
        XCTAssertTrue(chips.firstMatch.waitForExistence(timeout: Self.timeout))
        let unfinished = card.descendants(matching: .any)
            .matching(NSPredicate(format: "label == %@", "Not every layer tells RTX 5090 yet")).firstMatch
        XCTAssertTrue(unfinished.exists)
        XCTAssertTrue(card.staticTexts.showing("Left to do").exists)
    }

    func testEachLineLeftToDoNamesItsBackendAndTheCardOffersTheGPUIdentityOnce() throws {
        let app = try launchListed(["--sample=fresh"], runners: ["CrossOver"])
        app.buttons.labeled("CrossOver").click()
        let card = app.descendants(matching: .any).identified(AccessibilityID.runnerGamesSee)
        // CrossOver as shipped, the RTX 4090 picked: Wine tells the Apple
        // GPU, and each GPTK folder's NVAPI the 4090 with its own driver,
        // named by its folder as the two read apart. D3DMetal 4.0b3's DXGI
        // is decided per bottle, so the runner leaves it out; 3.0's names
        // the Apple GPU's device for every bottle.
        XCTAssertTrue(
            card.staticTexts.showing("Wine reports the Apple GPU, not the RTX 4090.").waitForExistence(
                timeout: Self.timeout))
        XCTAssertTrue(
            card.staticTexts.showing(
                "D3DMetal's NVAPI in apple_gptk reports driver 576.02 (r616_41), not the RTX 4090's."
            ).exists)
        XCTAssertTrue(
            card.staticTexts.showing(
                "D3DMetal's NVAPI in apple_gptk3 reports driver 561.09 (r560_88--11), not the RTX 4090's."
            ).exists)
        XCTAssertTrue(
            card.staticTexts.showing("D3DMetal's DXGI in apple_gptk3 reports device 66AF, not the RTX 4090.").exists)
        XCTAssertFalse(
            card.staticTexts.containing("D3DMetal's DXGI in apple_gptk ").exists,
            "the runner warns about a bottle's DXGI")
        // Wine's reason is said once, in what is left to do.
        XCTAssertFalse(card.staticTexts.showing("Wine reports the Apple GPU, as Metal names it.").exists)
        let action = card.staticTexts.matching(NSPredicate(format: "value == %@", "Apply the GPU identity."))
        XCTAssertEqual(action.count, 1, "the GPU identity is offered more than once")
    }

    func testGamesSeeSaysWhichDXMTFileCuveeLeavesAsItIs() throws {
        let app = try launchListed(["--sample=nvapiLeftAsIs"])
        app.buttons.labeled("CrossOver Preview").click()
        XCTAssertTrue(
            app.staticTexts.containing("by itself, and Cuvee can't change it.").waitForExistence(
                timeout: Self.timeout))
    }

    func testGamesAreToldSaysDXMTsNVAPINamesNoCardAndOffersCuveesDXMTOnce() throws {
        let app = try launchListed(["--sample=nvapiNoCard"], runners: ["CrossOver"])
        app.buttons.labeled("CrossOver").click()
        let card = app.descendants(matching: .any).identified(AccessibilityID.runnerGamesSee)
        // CrossOver 26.3 as it ships, the RTX 4090 picked: D3DMetal's NVAPI
        // tells the 4090, and DXMT v0.72's names no card.
        let chip = card.descendants(matching: .any)
            .matching(NSPredicate(format: "label BEGINSWITH %@", "NVAPI · RTX 4090 / no card:")).firstMatch
        XCTAssertTrue(chip.waitForExistence(timeout: Self.timeout))
        // D3DMetal's DXGI reads only its PCI device id, and tells it.
        let dxgi = card.descendants(matching: .any)
            .matching(NSPredicate(format: "label BEGINSWITH %@", "DXGI · device 66AF:")).firstMatch
        XCTAssertTrue(dxgi.exists, "the DXGI chip does not tell its device id")
        XCTAssertTrue(card.staticTexts.showing("DXMT's NVAPI names no card, not the RTX 4090.").exists)
        let fix = card.staticTexts.matching(
            NSPredicate(format: "value == %@", "Install Cuvee's DXMT, whose NVAPI tells the runner's card."))
        XCTAssertEqual(fix.count, 1, "Cuvee's DXMT is not offered once")

        // The DXMT row says why in its popover.
        clickInView(app.buttons.labeled("About DXMT"), in: app)
        XCTAssertTrue(
            app.staticTexts.showing("Its NVAPI names no card, so games take it from DXGI.").waitForExistence(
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
        // The crash handler's note comes last: it takes two looks in a row at
        // what runs, seconds apart. The notes grow then, so nothing is
        // measured before.
        XCTAssertTrue(
            notes.staticTexts.containing("crashpad_handler.exe is still running").waitForExistence(
                timeout: Self.timeout), "no note on the crash handler")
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
        let last = app.staticTexts.showing(
            "Bottles are shared by every CrossOver install. Here, each shows what games see when this CrossOver runs it."
        )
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
