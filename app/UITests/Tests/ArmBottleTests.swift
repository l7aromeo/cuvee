import CuveeIdentifiers
import XCTest

/// A CrossOver that runs Arm bottles beside Intel ones: each bottle's row
/// names its processor, an Arm bottle on D3DMetal takes GPTK where the
/// CrossOver loads D3DMetal in Arm bottles, and one beside CrossOver's own
/// Arm DXMT shows that as its state with the way to Cuvee's. One on DXVK,
/// which no component changes, has no row, as any DXVK bottle. The
/// armBottles sample has these on CrossOver Preview, which loads D3DMetal
/// in Arm bottles and whose DXMT is Cuvee's for Intel bottles alone. Its
/// CrossOver is 26.3, which runs no Arm bottles: its page leaves them out
/// and names them.
final class ArmBottleTests: UITestCase {
    static let crossOver = "CrossOver"
    static let preview = "CrossOver Preview"
    /// The runners the armBottles sample lists.
    static let runners = [crossOver, preview, "Yaagl OS"]
    /// How a bottle's row names its processor and backend.
    static let armDXMT = "Arm · DXMT"
    static let intelDXMT = "Intel · DXMT"
    /// What the Arm D3DMetal bottle's GPTK row says on CrossOver Preview,
    /// which loads D3DMetal in Arm bottles but has no GPTK of Cuvee's yet.
    static let gptkFromPreview =
        "Copies Cuvee's GPTK from CrossOver Preview: turn on Game Porting Toolkit in Components first."
    /// What it would say on a CrossOver that does not load D3DMetal there.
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
        XCTAssertTrue(app.staticTexts.showing(Self.gptkFromPreview).exists, "the Arm D3DMetal bottle's GPTK row")
        XCTAssertFalse(app.staticTexts.showing(Self.gptkNotInArm).exists, "GPTK leaves an Arm bottle alone")
        XCTAssertTrue(app.staticTexts.showing(Self.keeps).exists, "the Arm DXMT bottle does not show its state")
        XCTAssertFalse(app.staticTexts.showing(Self.armDXVK).exists, "the Arm DXVK bottle has a row")
        // Readings arrive after the rows.
        XCTAssertTrue(
            app.staticTexts.containing(Self.forArm).waitForExistence(timeout: Self.timeout),
            "no reading names Arm bottles")
    }

    /// What CrossOver 26.3's page says under its bottles of the Arm ones
    /// with rows it leaves out.
    static let armNotShown = "Arm D3DMetal and Arm DXMT are not shown: CrossOver 26.3 can't run Arm bottles."
    static let intelDXMTBottle = "Intel DXMT"

    func testACrossOverThatRunsNoArmBottlesLeavesThemOutAndNamesThem() throws {
        let app = try launchListed(["--sample=armBottles"], runners: Self.runners)
        app.buttons.labeled(Self.crossOver).click()
        XCTAssertTrue(
            app.staticTexts.showing(Self.armNotShown).waitForExistence(timeout: Self.timeout),
            "CrossOver's page does not name the Arm bottles it leaves out")
        XCTAssertTrue(app.staticTexts.showing(Self.intelDXMTBottle).exists, "the Intel bottle is not on the page")
        XCTAssertFalse(app.staticTexts.containing(Self.armDXMT).exists, "an Arm bottle has a row")
        // CrossOver Preview runs them: its page shows them and no such line.
        app.buttons.labeled(Self.preview).click()
        XCTAssertTrue(
            app.staticTexts.containing(Self.armDXMT).waitForExistence(timeout: Self.timeout),
            "CrossOver Preview's page lost its Arm bottles")
        XCTAssertFalse(app.staticTexts.showing(Self.armNotShown).exists, "CrossOver Preview's page hides them")
    }

    /// A bottle shared by both CrossOvers, which takes the DXMT of the page
    /// it is queued on, and what the other page and the footer say of it.
    static let queuedOnPreview = "Queued on CrossOver Preview's page, with its DXMT."
    static let withPreviewsDXMT = "1 bottle with CrossOver Preview's DXMT"

    func testABottleQueuedOnOnePageStaysThereAndTheOtherPageSaysWhere() throws {
        let app = try launchListed(["--sample=armBottles"], runners: Self.runners)
        app.buttons.labeled(Self.preview).click()
        queueAgain(from: try infoOfIntelDXMT(in: app), by: "Copy Again", in: app)
        XCTAssertTrue(
            app.staticTexts.containing(Self.withPreviewsDXMT).waitForExistence(timeout: Self.timeout),
            "the footer does not name whose DXMT the bottle takes")

        // CrossOver's page shows the same bottle as it is and says where its
        // change is.
        app.buttons.labeled(Self.crossOver).click()
        XCTAssertTrue(
            app.staticTexts.showing(Self.queuedOnPreview).waitForExistence(timeout: Self.timeout),
            "CrossOver's page does not say the bottle is queued on CrossOver Preview's")
        XCTAssertTrue(app.staticTexts.containing(Self.withPreviewsDXMT).exists, "the footer lost the change")

        // Back on CrossOver Preview's page the change is still its own.
        app.buttons.labeled(Self.preview).click()
        XCTAssertTrue(
            app.staticTexts.showing(Self.queuedOnPreview).waitForNonExistence(timeout: Self.timeout),
            "CrossOver Preview's page says its own change is elsewhere")
        XCTAssertTrue(app.staticTexts.containing(Self.withPreviewsDXMT).exists, "the footer lost the change")
    }

    /// The info button of the Intel bottle's DXMT row, the one bottle's that
    /// is on and can be turned: the Arm bottle keeps CrossOver's own DXMT. The
    /// CrossOver's row has a button of the same name, so it is the one level
    /// with the bottle's switch.
    private func infoOfIntelDXMT(in app: XCUIApplication) throws -> XCUIElement {
        let rows = app.descendants(matching: .any).matching(identifier: AccessibilityID.bottleDXMTSwitch)
        XCTAssertTrue(rows.firstMatch.waitForExistence(timeout: Self.timeout), "no bottle has a DXMT row")
        let on = (0..<rows.count).map { rows.element(boundBy: $0) }.first { $0.isEnabled && $0.value as? Int == 1 }
        let level = try XCTUnwrap(on, "no bottle has Cuvee's DXMT").frame.midY
        let infos = app.buttons.matching(NSPredicate(format: "label == %@", "About DXMT")).allElementsBoundByIndex
        let nearest = infos.min { abs($0.frame.midY - level) < abs($1.frame.midY - level) }
        return try XCTUnwrap(nearest, "no DXMT row has an info button")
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
        clickInView(picker, in: app)
        let titles = starts.map { start in
            let item = app.menuItems.matching(NSPredicate(format: "title BEGINSWITH %@", start)).firstMatch
            XCTAssertTrue(item.waitForExistence(timeout: Self.timeout), "the Build menu has no \(start)")
            return item.title
        }
        app.typeKey(.escape, modifierFlags: [])
        return titles
    }
}
