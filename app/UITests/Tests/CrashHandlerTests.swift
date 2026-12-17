import CuveeIdentifiers
import XCTest

/// The crash handlers closed games left running, on `--sample=crashHandlers`:
/// one alone in CrossOver Preview and two beside a running CrossOver, the
/// second of which no Force Quit ends.
final class CrashHandlerTests: UITestCase {
    /// The scenario's runners, as the sidebar lists them.
    static let runners = ["CrossOver", "CrossOver Preview"]
    /// The start of the note on CrossOver Preview's handler.
    static let aloneNote = "crashpad_handler.exe is still running, though Sample Game.exe has closed."
    /// The start of the note on CrossOver's two handlers.
    static let besideNote =
        "Crash handlers are still running, though their games have closed: "
        + "UnityCrashHandler64.exe for Second Sample.exe (pid 104011), "
        + "crashpad_handler.exe for Third Sample.exe (pid 104012)."
    /// The start of the note on CrossOver's handler no Force Quit ends.
    static let stuckNote = "crashpad_handler.exe is still running, though Third Sample.exe has closed."

    /// The notes card of `runner`'s page, opened.
    func notes(of runner: String, in app: XCUIApplication) -> XCUIElement {
        app.buttons.labeled(runner).click()
        return app.descendants(matching: .any).identified(AccessibilityID.runnerNotes)
    }

    func testAHandlerAloneTakesThePlaceOfTheRunningLineAndEndsWithForceQuit() throws {
        let app = try launchListed(["--sample=crashHandlers"], runners: Self.runners)
        let notes = notes(of: "CrossOver Preview", in: app)
        let note = notes.staticTexts.containing(Self.aloneNote)
        // Shown once two reads in a row found it, which a page that reads
        // once never shows.
        XCTAssertTrue(note.waitForExistence(timeout: Self.timeout), "no note on the handler")
        XCTAssertFalse(
            notes.staticTexts.containing("CrossOver Preview is running").exists,
            "the page says CrossOver Preview runs, though only the handler keeps it in use")

        notes.buttons.labeled("Force Quit").click()
        XCTAssertTrue(note.waitForNonExistence(timeout: Self.timeout), "the note stayed after its handler ended")
        XCTAssertFalse(notes.exists, "the page kept a note once nothing ran")
    }

    func testHandlersBesideARunningRunnerShareOneNoteAndAStuckOneKeepsItsReason() throws {
        let app = try launchListed(["--sample=crashHandlers"], runners: Self.runners)
        let notes = notes(of: "CrossOver", in: app)
        XCTAssertTrue(
            notes.staticTexts.containing(Self.besideNote).waitForExistence(timeout: Self.timeout),
            "no note on the two handlers")
        XCTAssertTrue(
            notes.staticTexts.containing("CrossOver is running").exists,
            "the running line went, though CrossOver itself runs")

        notes.buttons.labeled("Force Quit").click()
        // The handler that ends leaves the note; the stuck one stays, with
        // the reason it was not ended.
        XCTAssertTrue(
            notes.staticTexts.containing(Self.stuckNote).waitForExistence(timeout: Self.timeout),
            "the note does not name the stuck handler alone")
        XCTAssertTrue(
            notes.staticTexts.containing("crashpad_handler.exe (pid 104012) could not be force quit").exists,
            "no reason for the stuck handler")
        XCTAssertTrue(notes.staticTexts.containing("CrossOver is running").exists)
    }
}
