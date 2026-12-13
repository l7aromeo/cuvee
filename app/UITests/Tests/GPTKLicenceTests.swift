import CuveeIdentifiers
import XCTest

/// Apple's licence for a GPTK build, shown before Apply installs it (#255):
/// the sample's Apple serves a made-up licence with `--sample-licence`.
final class GPTKLicenceTests: UITestCase {
    static let runner = "CrossOver Preview"
    static let gptk = "Game Porting Toolkit"
    /// The start of the sheet's title, which ends in the build's version.
    static let title = "Apple's licence for GPTK "
    /// The line under the title.
    static let line =
        "Cuvee installs this build only once you agree. Your answer is kept for this build; another build asks again."
    /// The start and end of the footer's reason for a build not agreed to,
    /// around its version.
    static let declined = "GPTK is left out: Apple's licence for "
    static let declinedEnd = " was not agreed to. Apply shows it again."
    /// The log's line for an agreement.
    static let agreed = "Agreed to Apple's licence for GPTK "

    /// Ticks the runner's GPTK row and applies, accepting Apple's terms,
    /// which sample mode asks for once per launch, and returns the licence
    /// sheet once the image is downloaded.
    private func applyToTheLicence(in app: XCUIApplication, acceptingTerms: Bool) -> XCUIElement {
        app.buttons.labeled("Apply").click()
        if acceptingTerms {
            let accept = app.buttons.labeled("Accept and Download")
            XCTAssertTrue(accept.waitForExistence(timeout: Self.timeout), "Apple's terms were not asked for")
            accept.click()
        }
        let sheet = app.sheets.firstMatch
        XCTAssertTrue(
            sheet.staticTexts.matching(NSPredicate(format: "value BEGINSWITH %@", Self.title)).firstMatch
                .waitForExistence(timeout: Self.timeout), "no licence sheet")
        return sheet
    }

    func testTheLicenceIsAskedBeforeTheInstallAndCancelLeavesGPTKOutUntilAgreed() throws {
        let app = try launchListed([Self.atMinimum, "--sample-licence"])
        app.buttons.labeled(Self.runner).click()
        let box = app.checkBoxes.labeled(Self.gptk)
        XCTAssertTrue(box.waitForExistence(timeout: Self.timeout))
        clickInView(box, in: app)

        var sheet = applyToTheLicence(in: app, acceptingTerms: true)
        XCTAssertTrue(sheet.staticTexts.showing(Self.line).exists)
        XCTAssertTrue(sheet.textViews.firstMatch.exists, "the licence's text is not shown")
        XCTAssertTrue(sheet.buttons.labeled("Agree").isEnabled, "Agree waits")
        sheet.buttons.labeled("Cancel").click()
        XCTAssertTrue(sheet.waitForNonExistence(timeout: Self.timeout))
        let reason = app.staticTexts.matching(
            NSPredicate(format: "value BEGINSWITH %@ AND value ENDSWITH %@", Self.declined, Self.declinedEnd)
        ).firstMatch
        XCTAssertTrue(reason.waitForExistence(timeout: Self.timeout), "no reason GPTK was left out")
        XCTAssertEqual(box.value as? Int, 1, "the GPTK row was unticked")

        // Apply shows it again, from the image kept, and Return agrees
        // there even once the licence's text is clicked into, as a user
        // does to scroll or select it.
        sheet = applyToTheLicence(in: app, acceptingTerms: false)
        sheet.textViews.firstMatch.click()
        app.typeKey(.return, modifierFlags: [])
        XCTAssertTrue(sheet.waitForNonExistence(timeout: Self.timeout))
        XCTAssertTrue(reason.waitForNonExistence(timeout: Self.timeout), "GPTK is still left out")
        // The agreement is logged before the run starts, so the full Log
        // holds it rather than the run's own.
        app.buttons.labeled("Activity").click()
        let log = app.radioButtons.labeled("Log")
        XCTAssertTrue(log.waitForExistence(timeout: Self.timeout))
        log.click()
        XCTAssertTrue(app.staticTexts.containing(Self.agreed).waitForExistence(timeout: Self.timeout))
    }
}
