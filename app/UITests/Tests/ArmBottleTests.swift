import CuveeIdentifiers
import XCTest

/// A CrossOver that runs Arm bottles beside Intel ones: each bottle's row
/// names its processor, an Arm bottle on D3DMetal says GPTK leaves it
/// alone, and one beside CrossOver's own Arm DXMT shows that as its state
/// with the way to Cuvee's. One on DXVK, which no component changes, has no
/// row, as any DXVK bottle. The armBottles sample has these on CrossOver
/// Preview, whose DXMT is Cuvee's for Intel bottles alone.
final class ArmBottleTests: UITestCase {
    static let crossOver = "CrossOver"
    static let preview = "CrossOver Preview"
    /// The runners the armBottles sample lists.
    static let runners = [crossOver, preview, "Yaagl OS"]
    /// How a bottle's row names its processor and backend.
    static let armDXMT = "Arm · DXMT"
    static let intelDXMT = "Intel · DXMT"
    /// What the Arm D3DMetal bottle's GPTK row says.
    static let gptkNotInArm = "D3DMetal does not run in Arm bottles, so GPTK leaves this bottle alone."
    /// What the Arm DXMT bottle's DXMT row says.
    static let keeps =
        "Keeps CrossOver Preview's own DXMT, since the DXMT build Cuvee put in CrossOver Preview has no Arm files. "
        + "Install a build that has Arm files in CrossOver Preview's DXMT row to give it Cuvee's."
    /// The Arm bottle on DXVK.
    static let armDXVK = "Arm DXVK"
    /// How readings that differ for Intel and Arm bottles name them.
    static let forArm = "for Arm bottles"

    func testEachBottleNamesItsProcessorAndArmBottlesSayWhatTheyGet() throws {
        let app = try launchListed(["--sample=armBottles"], runners: Self.runners)
        app.buttons.labeled(Self.preview).click()
        XCTAssertTrue(
            app.staticTexts.containing(Self.armDXMT).waitForExistence(timeout: Self.timeout),
            "no bottle row names its processor")
        XCTAssertTrue(app.staticTexts.containing(Self.intelDXMT).exists, "the Intel bottle is not named so")
        XCTAssertTrue(app.staticTexts.showing(Self.gptkNotInArm).exists, "the Arm D3DMetal bottle's GPTK row")
        XCTAssertTrue(app.staticTexts.showing(Self.keeps).exists, "the Arm DXMT bottle does not show its state")
        XCTAssertFalse(app.staticTexts.showing(Self.armDXVK).exists, "the Arm DXVK bottle has a row")
        // Readings arrive after the rows.
        XCTAssertTrue(
            app.staticTexts.containing(Self.forArm).waitForExistence(timeout: Self.timeout),
            "no reading names Arm bottles")
    }

    /// The sample's recent builds of main by the start of their titles:
    /// two with Arm files, and the oldest, whose run built none.
    static let withArm = ["f0f9000 · ", "9b2e41a · "]
    static let withoutArm = "c47d8e2 · "
    /// The Build picker's mark on a build without Arm files.
    static let intelOnly = "Intel only"

    func testTheBuildPickerMarksARecentBuildWithoutArmFilesIntelOnlyWhereArmBottlesRun() throws {
        let app = try launchListed(["--sample=armBottles"], runners: Self.runners)
        XCTAssertEqual(
            titles(of: Self.withArm + [Self.withoutArm], on: Self.preview, in: app).map(marked),
            [
                false, false, true,
            ])
        // Yaagl runs no Arm bottles: nothing is marked there.
        XCTAssertEqual(
            titles(of: Self.withArm + [Self.withoutArm], on: "Yaagl OS", in: app).map(marked),
            [
                false, false, false,
            ])
    }

    private func marked(_ title: String) -> Bool {
        title.contains(" · \(Self.intelOnly) · ")
    }

    /// The titles the Build picker of `runner` gives the builds whose titles
    /// start with `starts`, in that order.
    private func titles(of starts: [String], on runner: String, in app: XCUIApplication) -> [String] {
        app.buttons.labeled(runner).click()
        let picker = app.popUpButtons.identified(AccessibilityID.dxmtBuildPicker)
        XCTAssertTrue(picker.waitForExistence(timeout: Self.timeout), "\(runner) has no Build picker")
        picker.click()
        let titles = starts.map { start in
            let item = app.menuItems.matching(NSPredicate(format: "title BEGINSWITH %@", start)).firstMatch
            XCTAssertTrue(item.waitForExistence(timeout: Self.timeout), "the Build menu has no \(start)")
            return item.title
        }
        app.typeKey(.escape, modifierFlags: [])
        return titles
    }
}
