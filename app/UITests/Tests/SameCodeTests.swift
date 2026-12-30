import XCTest

/// CrossOver Preview on the build of main that DXMT has since made its
/// newest release of, which is the one the Build picker starts on.
final class SameCodeTests: UITestCase {
    func testTheReleaseMadeOfTheBuildInstalledIsSaidToBeTheSameCode() throws {
        let app = try launchListed(["--sample=dxmtSameCode"])
        app.buttons.labeled("CrossOver Preview").click()
        XCTAssertTrue(
            app.staticTexts.showing("f0f9000 · same code as v0.81").waitForExistence(timeout: Self.timeout))
    }
}
