import XCTest

/// The window following a runner that starts and stops while it is open,
/// on `--sample-live`, whose CrossOver Preview opens and quits every few
/// seconds with the events macOS sends for it.
final class LiveStateTests: UITestCase {
    /// The runner the sample opens and quits.
    static let runner = "CrossOver Preview"
    /// The start of the note its page shows while it runs.
    static let runningNote = "\(runner) is running"

    func testARunnerThatStartsAndQuitsShowsAndClearsItsNoteUnasked() throws {
        let app = try launchListed(["--sample-live"])
        app.buttons.labeled(Self.runner).click()
        let note = app.staticTexts.containing(Self.runningNote)
        // Waits longer than the sample's period each way, so a page that
        // follows nothing fails here instead of passing by chance.
        XCTAssertTrue(note.waitForExistence(timeout: Self.timeout), "the page never said \(Self.runner) is running")
        // No Check Again: the quit macOS reports clears the note by itself.
        XCTAssertTrue(note.waitForNonExistence(timeout: Self.timeout), "the note stayed after \(Self.runner) quit")
    }
}
