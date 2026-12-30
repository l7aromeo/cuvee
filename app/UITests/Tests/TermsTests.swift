import CuveeIdentifiers
import XCTest

/// Cuvee's terms, on a sample Mac where nobody has agreed to them yet.
final class TermsTests: UITestCase {
    static let agree = "Agree and Continue"
    static let title = "Before you start"

    func testThePagesShowOnlyOnceTheTermsAreAgreedTo() throws {
        let app = try launch(["--sample-terms", Self.atMinimum])
        XCTAssertTrue(app.staticTexts.showing(Self.title).waitForExistence(timeout: Self.timeout))
        for name in Self.typicalRunners {
            XCTAssertFalse(app.buttons.labeled(name).exists, "\(name) is listed before the terms are agreed to")
        }
        // At the window's least height too, both answers lie in it.
        let window = app.windows.firstMatch.frame
        for answer in ["Quit Cuvee", Self.agree] {
            let button = app.buttons.labeled(answer)
            XCTAssertTrue(window.contains(button.frame), "\(answer) at \(button.frame) lies outside \(window)")
        }
        // The page is there to be read before it can be agreed to.
        let agree = app.buttons.labeled(Self.agree)
        XCTAssertFalse(agree.isEnabled)
        XCTAssertTrue(wait { agree.isEnabled }, "the terms could never be agreed to")
        agree.click()
        for name in Self.typicalRunners {
            XCTAssertTrue(app.buttons.labeled(name).waitForExistence(timeout: Self.timeout), "no sidebar row \(name)")
        }
        XCTAssertFalse(app.staticTexts.showing(Self.title).exists)
    }

    func testQuittingAtTheTermsQuitsCuvee() throws {
        let app = try launch(["--sample-terms"])
        let quit = app.buttons.labeled("Quit Cuvee")
        XCTAssertTrue(quit.waitForExistence(timeout: Self.timeout))
        quit.click()
        XCTAssertTrue(app.wait(for: .notRunning, timeout: Self.timeout), "Cuvee did not quit")
    }

    func testTheHelpMenuShowsTheTermsAndTheLibrarysAgain() throws {
        let app = try launchListed()
        app.menuBars.menuBarItems["Help"].click()
        app.menuItems["Cuvee's Terms"].click()
        XCTAssertTrue(
            app.descendants(matching: .any).identified(AccessibilityID.terms)
                .waitForExistence(timeout: Self.timeout))
        app.buttons.labeled("Read its terms").click()
        XCTAssertTrue(app.staticTexts.showing("cuvee-d3dmetal.dylib").waitForExistence(timeout: Self.timeout))
        app.buttons.labeled("Done").click()
        XCTAssertTrue(app.staticTexts.showing("cuvee-d3dmetal.dylib").waitForNonExistence(timeout: Self.timeout))
    }
}
