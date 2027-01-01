import CuveeIdentifiers
import XCTest

/// Every CrossOver runs the same bottles. A bottle's GPTK row takes the GPTK
/// of the CrossOver from whose page it is turned on, so each page weighs it
/// by its own CrossOver; the change stays on its page, the other page says
/// where it is, and the footer names whose GPTK it takes. In the
/// twoCrossOvers sample only CrossOver holds Cuvee's GPTK.
final class SharedBottleTests: UITestCase {
    static let crossOver = "CrossOver"
    static let preview = "CrossOver Preview"
    /// The runners the twoCrossOvers sample lists.
    static let runners = [crossOver, preview, "Yaagl OS", "Yaagl ZZZ OS"]
    /// What CrossOver Preview's page says of the D3DMetal bottle's GPTK row:
    /// it would copy from CrossOver Preview, which has only its own GPTK.
    static let previewWaits =
        "Copies Cuvee's GPTK from CrossOver Preview: turn on Game Porting Toolkit in Components first."
    static let queuedOnCrossOver = "Queued on CrossOver's page, with its GPTK."
    static let withCrossOversGPTK = "1 bottle with CrossOver's GPTK"

    func testABottlesGPTKTurnedOnFromOnePageStaysThereAndTheOtherPageSaysWhere() throws {
        let app = try launchListed(["--sample=twoCrossOvers"], runners: Self.runners)
        app.buttons.labeled(Self.preview).click()
        XCTAssertTrue(
            app.staticTexts.showing(Self.previewWaits).waitForExistence(timeout: Self.timeout),
            "CrossOver Preview's page does not weigh the bottle by its own GPTK")
        XCTAssertFalse(bottleRow(in: app).isEnabled, "CrossOver Preview's page takes a change it cannot make")

        app.buttons.labeled(Self.crossOver).click()
        XCTAssertTrue(
            app.staticTexts.showing(Self.previewWaits).waitForNonExistence(timeout: Self.timeout),
            "CrossOver's page shows CrossOver Preview's line")
        let row = bottleRow(in: app)
        XCTAssertTrue(row.isEnabled, "CrossOver's page cannot turn the bottle's row on")
        clickInView(row, in: app)
        XCTAssertTrue(
            app.staticTexts.containing(Self.withCrossOversGPTK).waitForExistence(timeout: Self.timeout),
            "the footer does not name whose GPTK the bottle takes")

        // CrossOver Preview's page shows the same bottle as it is, off, and
        // says where its change is.
        app.buttons.labeled(Self.preview).click()
        XCTAssertTrue(
            app.staticTexts.showing(Self.queuedOnCrossOver).waitForExistence(timeout: Self.timeout),
            "CrossOver Preview's page does not say the bottle is queued on CrossOver's")
        XCTAssertEqual(bottleRow(in: app).value as? Int, 0, "the change moved to CrossOver Preview's page")
        XCTAssertTrue(app.staticTexts.containing(Self.withCrossOversGPTK).exists, "the footer lost the change")

        // Back on CrossOver's page the change is still its own.
        app.buttons.labeled(Self.crossOver).click()
        XCTAssertTrue(
            app.staticTexts.showing(Self.queuedOnCrossOver).waitForNonExistence(timeout: Self.timeout),
            "CrossOver's page says its own change is elsewhere")
        XCTAssertEqual(bottleRow(in: app).value as? Int, 1, "CrossOver's page lost its change")
        XCTAssertTrue(app.staticTexts.containing(Self.withCrossOversGPTK).exists, "the footer lost the change")
    }

    /// The switch of the D3DMetal bottle's GPTK row, the only bottle with one.
    private func bottleRow(in app: XCUIApplication) -> XCUIElement {
        let row = rowSwitch(AccessibilityID.bottleGPTKSwitch, in: app)
        XCTAssertTrue(row.waitForExistence(timeout: Self.timeout), "no bottle shows a GPTK row")
        return row
    }
}
