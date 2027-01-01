import CuveeIdentifiers
import XCTest

/// Activity's runs as they are kept across launches. The sample keeps them in
/// memory, so nothing here writes to Cuvee's caches.
final class SavedRunsTests: UITestCase {
    /// A runner whose GPU identity is patched, so it can be done again.
    static let patched = "Yaagl OS"

    func testClearRunsAsksFirstThenEmptiesRunsAndLeavesTheLog() throws {
        let app = try launchListed()
        try patchGPUIdentityAgain(of: Self.patched, in: app)
        app.buttons.labeled("Apply").click()
        app.buttons.labeled("Activity").click()
        let run = app.disclosureTriangles.labeled("Show log")
        XCTAssertTrue(run.waitForExistence(timeout: Self.timeout))

        // It asks first, and Cancel keeps the run.
        let clear = app.buttons.labeled("Clear Runs")
        XCTAssertTrue(clear.isEnabled)
        clear.click()
        let dialog = app.sheets.firstMatch
        XCTAssertTrue(dialog.waitForExistence(timeout: Self.timeout), "Clear Runs did not ask first")
        XCTAssertTrue(dialog.staticTexts.containing("This can't be undone.").exists)
        dialog.buttons.titled("Cancel").click()
        XCTAssertTrue(dialog.waitForNonExistence(timeout: Self.timeout))
        XCTAssertTrue(run.exists, "Cancel cleared the runs")

        clear.click()
        XCTAssertTrue(dialog.waitForExistence(timeout: Self.timeout))
        dialog.buttons.labeled("Clear Runs").click()
        XCTAssertTrue(app.staticTexts.showing("Nothing has run yet.").waitForExistence(timeout: Self.timeout))
        XCTAssertFalse(clear.isEnabled, "Clear Runs stays enabled with nothing to clear")

        // The full Log keeps what the run wrote.
        app.radioButtons.labeled("Log").click()
        XCTAssertTrue(app.staticTexts.containing("Finished:").waitForExistence(timeout: Self.timeout))
    }

    func testRunsThatCouldNotBeReadAreSetAsideAndRunsSaysSo() throws {
        let app = try launchListed(["--sample-saved-runs-unreadable"])
        app.buttons.labeled("Activity").click()
        let problem = app.descendants(matching: .any).identified(AccessibilityID.savedRunsProblem)
        XCTAssertTrue(problem.waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(
            problem.label.contains("set them aside as “Runs (unreadable).json”"),
            "the line does not say where the runs went: \(problem.label)")
        XCTAssertTrue(app.staticTexts.showing("Nothing has run yet.").exists)
        XCTAssertFalse(app.buttons.labeled("Clear Runs").isEnabled)
    }
}
