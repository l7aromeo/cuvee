import XCTest

/// A CrossOver's bottles: their GPTK and DXMT rows copy Cuvee's build from a
/// CrossOver, so each says what it waits on and offers no tick it can't
/// take. Each sample has one CrossOver with a D3DMetal bottle and a DXMT one.
final class BottleRowTests: UITestCase {
    /// The one runner of each sample here.
    static let crossOver = "CrossOver"
    /// The rows' titles, the same on the CrossOver and on each bottle.
    static let gptk = "Game Porting Toolkit"
    static let dxmt = "DXMT"
    /// Why a bottle's row waits while no CrossOver has or gets Cuvee's
    /// build: a DXMT row on the page whose CrossOver it copies from.
    static let gptkWaits = "Copies Cuvee's GPTK from a CrossOver: tick Game Porting Toolkit in Components first."
    static let dxmtWaits = "Copies Cuvee's DXMT from CrossOver: tick DXMT in Components first."
    /// What a bottle's row says of the DLLs CrossOver put back over its
    /// copies.
    static let putBack = "CrossOver put its own nvapi64.dll and nvngx.dll back when it updated this bottle."
    /// The step after it while no CrossOver has or gets Cuvee's build, and
    /// once one has or gets it.
    static let gptkPutBackWaits = "\(putBack) To copy GPTK's again, tick Game Porting Toolkit in Components first."
    static let dxmtPutBackWaits = "\(putBack) To copy DXMT's again, tick DXMT in Components first."
    static let gptkCopiesAgain = "\(putBack) Ticking the row copies GPTK's again."
    static let dxmtCopiesAgain = "\(putBack) Ticking the row copies DXMT's again."
    /// The step no disabled row may offer.
    static let ticking = "Ticking the row"

    func testABottleWaitsOnACrossOverWithCuveesBuildAndCanBeTickedOnceOneGetsIt() throws {
        let app = try open("bottlesWaiting")
        // The CrossOver has only its own GPTK and DXMT, which don't count.
        XCTAssertTrue(app.staticTexts.showing(Self.gptkWaits).waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(app.staticTexts.showing(Self.dxmtWaits).exists)
        XCTAssertFalse(bottleRow(Self.gptk, in: app).isEnabled, "the D3DMetal bottle's GPTK row takes a tick")
        XCTAssertFalse(bottleRow(Self.dxmt, in: app).isEnabled, "the DXMT bottle's DXMT row takes a tick")

        // Ticked to get Cuvee's DXMT, the CrossOver frees the DXMT row.
        clickInView(crossOverRow(Self.dxmt, in: app), in: app)
        XCTAssertTrue(app.staticTexts.showing(Self.dxmtWaits).waitForNonExistence(timeout: Self.timeout))
        XCTAssertTrue(bottleRow(Self.dxmt, in: app).isEnabled, "the DXMT bottle's DXMT row is still held")
        XCTAssertFalse(bottleRow(Self.gptk, in: app).isEnabled, "the GPTK row followed DXMT's tick")
    }

    func testABottleCrossOverPutBackOverCuveesCopiesSaysSoAndCopiesAgain() throws {
        let app = try open("putBack")
        // The CrossOver still has Cuvee's GPTK and DXMT.
        XCTAssertTrue(app.staticTexts.showing(Self.gptkCopiesAgain).waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(app.staticTexts.showing(Self.dxmtCopiesAgain).exists)
        XCTAssertTrue(bottleRow(Self.gptk, in: app).isEnabled, "the D3DMetal bottle's GPTK row is held")
        XCTAssertTrue(bottleRow(Self.dxmt, in: app).isEnabled, "the DXMT bottle's DXMT row is held")
    }

    func testAPutBackBottleWaitsOnTheCrossOverFirstAndNeverOffersATickItCantTake() throws {
        let app = try open("putBackWaiting")
        // Cuvee's builds were restored off the CrossOver.
        XCTAssertTrue(app.staticTexts.showing(Self.gptkPutBackWaits).waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(app.staticTexts.showing(Self.dxmtPutBackWaits).exists)
        XCTAssertFalse(app.staticTexts.containing(Self.ticking).exists, "a held row offers its tick")
        XCTAssertFalse(bottleRow(Self.gptk, in: app).isEnabled, "the D3DMetal bottle's GPTK row takes a tick")
        XCTAssertFalse(bottleRow(Self.dxmt, in: app).isEnabled, "the DXMT bottle's DXMT row takes a tick")

        // Ticked to get Cuvee's GPTK and DXMT, the CrossOver frees both, and
        // each row says its tick copies them again.
        clickInView(crossOverRow(Self.gptk, in: app), in: app)
        XCTAssertTrue(app.staticTexts.showing(Self.gptkCopiesAgain).waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(app.staticTexts.showing(Self.dxmtPutBackWaits).exists, "DXMT's row followed GPTK's tick")
        clickInView(crossOverRow(Self.dxmt, in: app), in: app)
        XCTAssertTrue(app.staticTexts.showing(Self.dxmtCopiesAgain).waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(bottleRow(Self.gptk, in: app).isEnabled, "the D3DMetal bottle's GPTK row is still held")
        XCTAssertTrue(bottleRow(Self.dxmt, in: app).isEnabled, "the DXMT bottle's DXMT row is still held")
    }

    /// Launches the app on `scenario` and opens its CrossOver's page.
    private func open(_ scenario: String) throws -> XCUIApplication {
        let app = try launchListed(["--sample=\(scenario)"], runners: [Self.crossOver])
        app.buttons.labeled(Self.crossOver).click()
        XCTAssertTrue(crossOverRow(Self.gptk, in: app).waitForExistence(timeout: Self.timeout))
        return app
    }

    /// The CrossOver's own row titled `title`: Components comes before
    /// Bottles on the page.
    private func crossOverRow(_ title: String, in app: XCUIApplication) -> XCUIElement {
        rows(title, in: app).element(boundBy: 0)
    }

    /// The bottle's row titled `title`: only one bottle has each row.
    private func bottleRow(_ title: String, in app: XCUIApplication) -> XCUIElement {
        let row = rows(title, in: app).element(boundBy: 1)
        XCTAssertTrue(row.waitForExistence(timeout: Self.timeout), "no bottle shows a \(title) row")
        return row
    }

    private func rows(_ title: String, in app: XCUIApplication) -> XCUIElementQuery {
        app.checkBoxes.matching(NSPredicate(format: "label == %@", title))
    }
}
