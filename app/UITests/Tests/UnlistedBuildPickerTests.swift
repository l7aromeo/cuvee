import CuveeIdentifiers
import XCTest

/// A CrossOver on a Cuvee DXMT build DXMT no longer lists: its Build picker
/// waits on a choice, and any choice, the default included, is a pick that
/// ticks the DXMT row and lets Direct3D 12 follow the build chosen.
final class UnlistedBuildPickerTests: UITestCase {
    /// The sample's one runner.
    static let crossOver = "CrossOver"
    /// What the Build picker shows until a build is chosen.
    static let unchosen = "Choose a build"
    /// The picker's default, the newest release, by the start of its title.
    static let latestStable = "Latest stable"
    /// Why Direct3D 12 waits: the build on disk, by its short commit, is
    /// not among those listed.
    static let waits = "f0f9000 is not among DXMT's listed builds. Choose a build in Build above to change Direct3D 12."
    /// Why Direct3D 12 waits on the newest release: the listing does not
    /// say whether it has it.
    static let unknown = "Whether v0.80 has Direct3D 12 is known once it is downloaded. Recent builds of main have it."
    /// The newest listed build of main, which has Direct3D 12, by the start
    /// of its title in the picker.
    static let mainWithD3D12 = "9b2e41a · "

    func testTheBuildPickerWaitsOnAChoiceAndAnyChoiceTicksTheRowAndFreesDirect3D12() throws {
        let app = try launchListed(["--sample=dxmtUnlisted"], runners: [Self.crossOver])
        app.buttons.labeled(Self.crossOver).click()
        let picker = app.popUpButtons.identified(AccessibilityID.dxmtBuildPicker)
        let toggle = app.descendants(matching: .any).identified(AccessibilityID.dxmtD3D12Switch)
        let row = app.checkBoxes.labeled("DXMT")
        XCTAssertTrue(picker.waitForExistence(timeout: Self.timeout))
        XCTAssertTrue(
            wait { picker.value as? String == Self.unchosen }, "the picker shows \(picker.value ?? "nothing")")
        XCTAssertTrue(app.staticTexts.showing(Self.waits).exists)
        XCTAssertTrue(toggle.exists, "no Direct3D 12 switch")
        XCTAssertFalse(toggle.isEnabled, "Direct3D 12 changes before a build is chosen")
        XCTAssertEqual(row.value as? Int, 0, "the DXMT row is ticked before a build is chosen")

        // The default is a choice too: it ticks the row, and Direct3D 12
        // then waits on what that build says.
        choose(Self.latestStable, in: picker, of: app)
        XCTAssertTrue(wait { row.value as? Int == 1 }, "choosing the newest release did not tick the DXMT row")
        XCTAssertTrue(app.staticTexts.showing(Self.unknown).waitForExistence(timeout: Self.timeout))
        XCTAssertFalse(app.staticTexts.showing(Self.waits).exists, "the line still says to choose a build")

        // A build with Direct3D 12 frees the switch.
        choose(Self.mainWithD3D12, in: picker, of: app)
        XCTAssertTrue(wait { toggle.isEnabled }, "Direct3D 12 is still held on a build that has it")
        XCTAssertEqual(row.value as? Int, 1, "the DXMT row lost its tick")
    }

    /// Opens `picker` and chooses the item whose title starts with `title`.
    private func choose(_ title: String, in picker: XCUIElement, of app: XCUIApplication) {
        clickInView(picker, in: app)
        let item = app.menuItems.matching(NSPredicate(format: "title BEGINSWITH %@", title)).firstMatch
        XCTAssertTrue(item.waitForExistence(timeout: Self.timeout), "the Build menu has no \(title)")
        item.click()
        XCTAssertTrue(
            wait { (picker.value as? String)?.hasPrefix(title) == true },
            "the pick did not take: \(picker.value ?? "nothing")")
    }
}
