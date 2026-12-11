import XCTest

/// Every CrossOver runs the same bottles. A bottle's GPTK row takes the GPTK
/// of the CrossOver whose page it is ticked on, so each page weighs it by
/// its own CrossOver; the tick stays on its page, the other page says where
/// it is, and the footer names whose GPTK it takes. In the twoCrossOvers
/// sample only CrossOver holds Cuvee's GPTK.
final class SharedBottleTests: UITestCase {
    static let crossOver = "CrossOver"
    static let preview = "CrossOver Preview"
    /// The runners the twoCrossOvers sample lists.
    static let runners = [crossOver, preview, "Yaagl OS", "Yaagl ZZZ OS"]
    /// The row's title, the same on the CrossOver and on the bottle.
    static let gptk = "Game Porting Toolkit"
    /// What CrossOver Preview's page says of the D3DMetal bottle's GPTK row:
    /// it would copy from CrossOver Preview, which has only its own GPTK.
    static let previewWaits =
        "Copies Cuvee's GPTK from CrossOver Preview: tick Game Porting Toolkit in Components first."
    static let queuedOnCrossOver = "Queued on CrossOver's page, with its GPTK."
    static let withCrossOversGPTK = "1 bottle with CrossOver's GPTK"

    func testABottlesGPTKTickedOnOnePageStaysThereAndTheOtherPageSaysWhere() throws {
        let app = try launchListed(["--sample=twoCrossOvers"], runners: Self.runners)
        app.buttons.labeled(Self.preview).click()
        XCTAssertTrue(
            app.staticTexts.showing(Self.previewWaits).waitForExistence(timeout: Self.timeout),
            "CrossOver Preview's page does not weigh the bottle by its own GPTK")
        XCTAssertFalse(bottleRow(in: app).isEnabled, "CrossOver Preview's page takes a tick it cannot serve")

        app.buttons.labeled(Self.crossOver).click()
        XCTAssertTrue(
            app.staticTexts.showing(Self.previewWaits).waitForNonExistence(timeout: Self.timeout),
            "CrossOver's page shows CrossOver Preview's line")
        let row = bottleRow(in: app)
        XCTAssertTrue(row.isEnabled, "CrossOver's page cannot tick the bottle")
        clickInView(row, in: app)
        XCTAssertTrue(
            app.staticTexts.containing(Self.withCrossOversGPTK).waitForExistence(timeout: Self.timeout),
            "the footer does not name whose GPTK the bottle takes")

        // CrossOver Preview's page shows the same bottle unticked and says
        // where its tick is.
        app.buttons.labeled(Self.preview).click()
        XCTAssertTrue(
            app.staticTexts.showing(Self.queuedOnCrossOver).waitForExistence(timeout: Self.timeout),
            "CrossOver Preview's page does not say the bottle is queued on CrossOver's")
        XCTAssertEqual(bottleRow(in: app).value as? Int, 0, "the tick moved to CrossOver Preview's page")
        XCTAssertTrue(app.staticTexts.containing(Self.withCrossOversGPTK).exists, "the footer lost the change")

        // Back on CrossOver's page the tick is still its own.
        app.buttons.labeled(Self.crossOver).click()
        XCTAssertTrue(
            app.staticTexts.showing(Self.queuedOnCrossOver).waitForNonExistence(timeout: Self.timeout),
            "CrossOver's page says its own tick is elsewhere")
        XCTAssertEqual(bottleRow(in: app).value as? Int, 1, "CrossOver's page lost its tick")
        XCTAssertTrue(app.staticTexts.containing(Self.withCrossOversGPTK).exists, "the footer lost the change")
    }

    /// The D3DMetal bottle's GPTK row: the page's own row comes first, in
    /// Components, and only that bottle has one.
    private func bottleRow(in app: XCUIApplication) -> XCUIElement {
        let row = app.checkBoxes.matching(NSPredicate(format: "label == %@", Self.gptk)).element(boundBy: 1)
        XCTAssertTrue(row.waitForExistence(timeout: Self.timeout), "no bottle shows a GPTK row")
        return row
    }
}
