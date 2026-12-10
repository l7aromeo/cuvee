import CuveeIdentifiers
import XCTest

/// A CrossOver's switch that hides WINELOADER sits in its own Game
/// compatibility row, right below GPU identity, carries its own name, reads
/// on only where every file hides it, and the row's badge says what the
/// engine read, in each state a sample disk holds. Why a held switch cannot
/// be turned comes from the model, whose tests check it.
final class WineloaderSwitchTests: UITestCase {
    /// The switch's name, as its title beside it shows it.
    static let name = "Hide WINELOADER from games"
    static let crossOver = "CrossOver"
    /// The titles of the rows around Game compatibility.
    static let gpuIdentity = "GPU identity"
    static let gptk = "Game Porting Toolkit"
    /// The row's own title.
    static let rowTitle = "Game compatibility"
    /// How far apart two left edges may be and still count as one: frames
    /// come in fractions of a point.
    static let edgeSlack: CGFloat = 1
    static let preview = "CrossOver Preview"
    /// The runners the allStates sample lists.
    static let allStatesRunners = [crossOver, preview, "Yaagl OS"]
    /// The runners the twoCrossOvers sample lists.
    static let twoCrossOversRunners = [crossOver, preview, "Yaagl OS", "Yaagl ZZZ OS"]

    func testItIsOffAndNotPatchedWhereCrossOverShipsIt() throws {
        let app = try launchListed()
        try expect(Self.preview, in: app, on: false, badge: "Not patched")
    }

    func testItIsOnAndPatchedWhereEveryFileHidesIt() throws {
        let app = try launchListed(["--sample=twoCrossOvers"], runners: Self.twoCrossOversRunners)
        try expect(Self.preview, in: app, on: true, badge: "Patched")
    }

    func testItIsOffWhereAFileIsUnsignedOrStillShowsIt() throws {
        let app = try launchListed(["--sample=allStates"], runners: Self.allStatesRunners)
        try expect(Self.crossOver, in: app, on: false, badge: "Not signed")
        try expect(Self.preview, in: app, on: false, badge: "Partly patched")
    }

    func testItCannotBeTurnedOnABuildCuveeDoesNotKnow() throws {
        let app = try launchListed(["--sample=unsupportedBuild"], runners: [Self.crossOver])
        let toggle = try expect(Self.crossOver, in: app, on: false, badge: "Build not supported")
        XCTAssertFalse(toggle.isEnabled, "the switch can be turned on a build Cuvee does not know")
    }

    /// Opens `runner`'s page and checks its switch and badge; returns the
    /// switch.
    @discardableResult
    private func expect(
        _ runner: String, in app: XCUIApplication, on: Bool, badge: String, line: UInt = #line
    ) throws -> XCUIElement {
        app.buttons.labeled(runner).click()
        let row = app.descendants(matching: .any).identified(AccessibilityID.gameCompatibilityRow)
        XCTAssertTrue(row.waitForExistence(timeout: Self.timeout), "no Game compatibility row", line: line)
        let toggle = row.descendants(matching: .any).identified(AccessibilityID.wineloaderSwitch)
        XCTAssertTrue(toggle.exists, "the switch is not in the Game compatibility row", line: line)
        // Right below GPU identity and above Game Porting Toolkit, where
        // the runner has one, by where each starts on the page. The first
        // checkbox of each name is the runner's: Components comes before
        // Bottles.
        let gpuIdentity = app.checkBoxes.labeled(Self.gpuIdentity)
        let gptk = app.checkBoxes.labeled(Self.gptk)
        XCTAssertLessThan(gpuIdentity.frame.minY, row.frame.minY, "not below GPU identity", line: line)
        if gptk.exists {
            XCTAssertLessThan(row.frame.minY, gptk.frame.minY, "not above Game Porting Toolkit", line: line)
        }
        // Its title starts where GPU identity's checkbox does, as a peer
        // of that row rather than nested under it.
        let title = row.staticTexts.showing(Self.rowTitle)
        XCTAssertEqual(
            title.frame.minX, gpuIdentity.frame.minX, accuracy: Self.edgeSlack,
            "the Game compatibility title is not at the rows' left edge", line: line)
        XCTAssertEqual(toggle.label, Self.name, "the switch is not named for VoiceOver", line: line)
        XCTAssertEqual(toggle.value as? Int, on ? 1 : 0, "\(runner)'s switch", line: line)
        let shown = row.descendants(matching: .any).identified(AccessibilityID.wineloaderBadge)
        XCTAssertTrue(shown.waitForExistence(timeout: Self.timeout), "no WINELOADER badge", line: line)
        // A static text's words are its value on macOS, not its label.
        XCTAssertEqual(shown.value as? String, badge, "\(runner)'s badge", line: line)
        return toggle
    }
}
