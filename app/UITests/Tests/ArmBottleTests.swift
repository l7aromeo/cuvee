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
}
