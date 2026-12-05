import CuveeIdentifiers
import XCTest

/// A runner's Direct3D 12 switch carries its own name, so VoiceOver and a
/// search by label both find it as Direct3D 12, and its value says whether
/// it is on. The hint it gives while held comes from the model, whose tests
/// check it: XCUITest on macOS cannot read an element's hint.
final class Direct3D12SwitchNameTests: UITestCase {
    /// The switch's name, as its title beside it shows it.
    static let name = "Direct3D 12"
    /// The typical sample's CrossOver, whose DXMT has no Direct3D 12.
    static let preview = "CrossOver Preview"
    /// The dxmtUnlisted sample's one runner, whose DXMT has Direct3D 12.
    static let crossOver = "CrossOver"

    func testTheSwitchIsNamedAndOffWhereDXMTHasNoDirect3D12() throws {
        let app = try launchListed()
        app.buttons.labeled(Self.preview).click()
        let toggle = direct3D12Switch(in: app)
        XCTAssertEqual(toggle.label, Self.name, "the switch is not named for VoiceOver")
        XCTAssertEqual(toggle.value as? Int, 0, "the switch reads on where DXMT has no Direct3D 12")
    }

    func testTheSwitchIsNamedAndOnWhereDXMTHasDirect3D12() throws {
        let app = try launchListed(["--sample=dxmtUnlisted"], runners: [Self.crossOver])
        app.buttons.labeled(Self.crossOver).click()
        let toggle = direct3D12Switch(in: app)
        XCTAssertEqual(toggle.label, Self.name, "the switch is not named for VoiceOver")
        XCTAssertEqual(toggle.value as? Int, 1, "the switch reads off where DXMT has Direct3D 12")
    }

    /// The open runner page's Direct3D 12 switch, once it is there.
    private func direct3D12Switch(in app: XCUIApplication) -> XCUIElement {
        let toggle = app.descendants(matching: .any).identified(AccessibilityID.dxmtD3D12Switch)
        XCTAssertTrue(toggle.waitForExistence(timeout: Self.timeout), "no Direct3D 12 switch")
        return toggle
    }
}
