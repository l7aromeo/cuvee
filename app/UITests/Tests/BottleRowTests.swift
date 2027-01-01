import CuveeIdentifiers
import XCTest

/// A CrossOver's bottles: their GPTK and DXMT rows copy Cuvee's build from a
/// CrossOver, so each says what it waits on and offers nothing it can't do.
/// Each sample has one CrossOver with a D3DMetal bottle and a DXMT one.
final class BottleRowTests: UITestCase {
    /// The one runner of each sample here.
    static let crossOver = "CrossOver"
    /// The rows' titles, the same on the CrossOver and on each bottle.
    static let gptk = "Game Porting Toolkit"
    static let dxmt = "DXMT"
    /// Why a bottle's row waits while the CrossOver of its page, which it
    /// copies from, neither has nor gets Cuvee's build.
    static let gptkWaits = "Copies Cuvee's GPTK from CrossOver: turn on Game Porting Toolkit in Components first."
    static let dxmtWaits = "Copies Cuvee's DXMT from CrossOver: turn on DXMT in Components first."
    /// What a bottle's row says of the DLLs CrossOver put back over its
    /// copies.
    static let putBack = "CrossOver put its own nvapi64.dll and nvngx.dll back when it updated this bottle."
    /// The step after it while no CrossOver has or gets Cuvee's build, and
    /// once one has or gets it.
    static let gptkPutBackWaits = "\(putBack) To copy GPTK's again, turn on Game Porting Toolkit in Components first."
    static let dxmtPutBackWaits = "\(putBack) To copy DXMT's again, turn on DXMT in Components first."
    static let gptkCopiesAgain = "\(putBack) Finish copies GPTK's again."
    static let dxmtCopiesAgain = "\(putBack) Finish copies DXMT's again."

    func testABottleWaitsOnACrossOverWithCuveesBuildAndCanBeTurnedOnOnceOneGetsIt() throws {
        let app = try open("bottlesWaiting")
        let (gptk, dxmt) = (bottleGPTK(in: app), bottleDXMT(in: app))
        // The CrossOver has only its own GPTK and DXMT, which don't count.
        XCTAssertTrue(app.staticTexts.showing(Self.gptkWaits).waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(app.staticTexts.showing(Self.dxmtWaits).exists)
        XCTAssertFalse(gptk.isEnabled, "the D3DMetal bottle's GPTK row can be turned on")
        XCTAssertFalse(dxmt.isEnabled, "the DXMT bottle's DXMT row can be turned on")

        // Queued to get Cuvee's DXMT, the CrossOver frees the DXMT row.
        clickInView(rowSwitch(AccessibilityID.dxmtSwitch, in: app), in: app)
        XCTAssertTrue(app.staticTexts.showing(Self.dxmtWaits).waitForNonExistence(timeout: Self.timeout))
        XCTAssertTrue(dxmt.isEnabled, "the DXMT bottle's DXMT row is still held")
        XCTAssertFalse(gptk.isEnabled, "the GPTK row followed DXMT's")
    }

    func testABottleCrossOverPutBackOverCuveesCopiesSaysSoAndCopiesAgain() throws {
        let app = try open("putBack")
        // The CrossOver still has Cuvee's GPTK and DXMT. What else Cuvee put
        // into the bottle is there, so its row is on.
        XCTAssertTrue(app.staticTexts.showing(Self.gptkCopiesAgain).waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(app.staticTexts.showing(Self.dxmtCopiesAgain).exists)
        for (row, title) in [(bottleGPTK(in: app), Self.gptk), (bottleDXMT(in: app), Self.dxmt)] {
            XCTAssertEqual(row.value as? Int, 1, "the bottle's \(title) row reads off")
            XCTAssertTrue(finish(title, in: app).isEnabled, "the bottle's \(title) cannot be finished")
        }
        clickInView(finish(Self.gptk, in: app), in: app)
        XCTAssertTrue(
            app.buttons.labeled("Undo \(Self.gptk)").waitForExistence(timeout: Self.timeout), "nothing was queued")
        XCTAssertTrue(
            app.staticTexts.containing("1 change queued for").waitForExistence(timeout: Self.timeout),
            "the footer does not count it")
    }

    func testAPutBackBottleWaitsOnTheCrossOverFirstAndOffersNothingItCantDo() throws {
        let app = try open("putBackWaiting")
        // Cuvee's builds were restored off the CrossOver.
        XCTAssertTrue(app.staticTexts.showing(Self.gptkPutBackWaits).waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(app.staticTexts.showing(Self.dxmtPutBackWaits).exists)
        XCTAssertFalse(finish(Self.gptk, in: app).exists, "the GPTK row offers what it can't do")
        XCTAssertFalse(finish(Self.dxmt, in: app).exists, "the DXMT row offers what it can't do")

        // Queued to get Cuvee's GPTK and DXMT, the CrossOver frees both, and
        // each row says that its button copies them again.
        clickInView(rowSwitch(AccessibilityID.gptkSwitch, in: app), in: app)
        XCTAssertTrue(app.staticTexts.showing(Self.gptkCopiesAgain).waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(app.staticTexts.showing(Self.dxmtPutBackWaits).exists, "DXMT's row followed GPTK's")
        clickInView(rowSwitch(AccessibilityID.dxmtSwitch, in: app), in: app)
        XCTAssertTrue(app.staticTexts.showing(Self.dxmtCopiesAgain).waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(finish(Self.gptk, in: app).isEnabled, "the GPTK row is still held")
        XCTAssertTrue(finish(Self.dxmt, in: app).isEnabled, "the DXMT row is still held")
    }

    /// Launches the app on `scenario` and opens its CrossOver's page.
    private func open(_ scenario: String) throws -> XCUIApplication {
        let app = try launchListed(["--sample=\(scenario)"], runners: [Self.crossOver])
        app.buttons.labeled(Self.crossOver).click()
        XCTAssertTrue(rowSwitch(AccessibilityID.gptkSwitch, in: app).waitForExistence(timeout: Self.timeout))
        return app
    }

    /// The switches of the bottles' rows: only one bottle has each.
    private func bottleGPTK(in app: XCUIApplication) -> XCUIElement {
        rowSwitch(AccessibilityID.bottleGPTKSwitch, in: app)
    }

    private func bottleDXMT(in app: XCUIApplication) -> XCUIElement {
        rowSwitch(AccessibilityID.bottleDXMTSwitch, in: app)
    }

    /// The button that puts right the one row titled `title` that is not
    /// whole, the bottle's.
    private func finish(_ title: String, in app: XCUIApplication) -> XCUIElement {
        app.buttons.labeled("Finish \(title)")
    }
}
