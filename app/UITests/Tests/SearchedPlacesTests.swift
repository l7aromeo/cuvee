import XCTest

/// Where Cuvee looked for runners it did not find, as the engine words it:
/// the sample's folders are on its made-up disk, yet read as a Mac's.
final class SearchedPlacesTests: UITestCase {
    static let everyKind =
        "Cuvee looks for CrossOver in /Applications and for Yaagl editions in ~/Library/Application Support."
    static let yaagl = "Cuvee looked in ~/Library/Application Support"

    func testAMacWithNoRunnerSaysWhereCuveeLooks() throws {
        let app = try launch(["--sample=empty"])
        XCTAssertTrue(saying(Self.everyKind, in: app).waitForExistence(timeout: Self.timeout))
    }

    func testAKindNotFoundSaysWhereCuveeLookedForIt() throws {
        let app = try launchListed(["--sample=fresh"], runners: ["CrossOver"])
        XCTAssertTrue(saying(Self.yaagl, in: app).waitForExistence(timeout: Self.timeout))
    }

    /// The first element whose words hold `text`, whether shown as its
    /// value or, for a row read as one, its label.
    private func saying(_ text: String, in app: XCUIApplication) -> XCUIElement {
        app.descendants(matching: .any)
            .matching(NSPredicate(format: "label CONTAINS %@ OR value CONTAINS %@", text, text))
            .firstMatch
    }
}
