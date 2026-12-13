import CuveeIdentifiers
import XCTest

/// A CrossOver's Game compatibility row sits right below GPU identity, its
/// title alone at the rows' left edge. Each of its switches, which hide
/// WINELOADER and start launcher apps with the bottle's variables, carries
/// its own name, reads on only where its patch is whole, has its own badge
/// saying what the engine read in each state a sample disk holds, and its
/// own line. Why a held switch cannot be turned comes from the model, whose
/// tests check it.
final class GameCompatibilityTests: UITestCase {
    /// A switch's name, its identifiers and how its queued line reads.
    struct Switch {
        let name: String
        let toggle: String
        let badge: String
        let line: String
        let queued: String
    }

    static let wineloader = Switch(
        name: "Hide WINELOADER from games", toggle: AccessibilityID.wineloaderSwitch,
        badge: AccessibilityID.wineloaderBadge, line: AccessibilityID.wineloaderLine,
        queued: "Queued to hide WINELOADER from games.")
    static let launcherEnv = Switch(
        name: "Start launcher apps with the bottle's variables", toggle: AccessibilityID.launcherEnvSwitch,
        badge: AccessibilityID.launcherEnvBadge, line: AccessibilityID.launcherEnvLine,
        queued: "Queued to start launcher apps with the bottle's variables.")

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
    /// The runners the armBottles sample lists.
    static let armBottlesRunners = [crossOver, preview, "Yaagl OS"]
    /// The runners the twoCrossOvers sample lists.
    static let twoCrossOversRunners = [crossOver, preview, "Yaagl OS", "Yaagl ZZZ OS"]
    /// How a finished run's line reads when the engine noted nothing.
    static let done = "Done"

    func testBothAreOffAndNotPatchedWhereCrossOverShipsThem() throws {
        let app = try launchListed()
        let row = try openRow(of: Self.preview, in: app)
        try expect(Self.wineloader, in: row, of: Self.preview, on: false, badge: "Not patched")
        try expect(Self.launcherEnv, in: row, of: Self.preview, on: false, badge: "Not patched")
    }

    func testBothAreOnAndPatchedWhereCuveeChangedThem() throws {
        let app = try launchListed(["--sample=twoCrossOvers"], runners: Self.twoCrossOversRunners)
        let row = try openRow(of: Self.preview, in: app)
        try expect(Self.wineloader, in: row, of: Self.preview, on: true, badge: "Patched")
        try expect(Self.launcherEnv, in: row, of: Self.preview, on: true, badge: "Patched")
    }

    func testWineloaderIsOffWhereAFileIsUnsignedOrStillShowsIt() throws {
        let app = try launchListed(["--sample=allStates"], runners: Self.allStatesRunners)
        let crossOver = try openRow(of: Self.crossOver, in: app)
        try expect(Self.wineloader, in: crossOver, of: Self.crossOver, on: false, badge: "Not signed")
        let preview = try openRow(of: Self.preview, in: app)
        try expect(Self.wineloader, in: preview, of: Self.preview, on: false, badge: "Partly patched")
    }

    /// CrossOver Preview's launcher in armBottles holds the block Cuvee 0.3.0
    /// wrote: the switch reads off, says the patch is an earlier version's,
    /// and turns on to write the current block.
    func testTheLauncherSwitchIsOffWhereAnEarlierVersionPatchedIt() throws {
        let app = try launchListed(["--sample=armBottles"], runners: Self.armBottlesRunners)
        let row = try openRow(of: Self.preview, in: app)
        let toggle = try expect(Self.launcherEnv, in: row, of: Self.preview, on: false, badge: "Earlier version")
        XCTAssertTrue(toggle.isEnabled, "the launcher switch cannot be turned over an earlier version's block")
    }

    /// CrossOver Preview's launcher in allStates lacks the line the
    /// launcher variables go after: that switch cannot be turned and says
    /// why, while the WINELOADER switch still can.
    func testALauncherWithoutItsLineHoldsOnlyItsOwnSwitch() throws {
        let app = try launchListed(["--sample=allStates"], runners: Self.allStatesRunners)
        let row = try openRow(of: Self.preview, in: app)
        let held = try expect(Self.launcherEnv, in: row, of: Self.preview, on: false, badge: "Build not supported")
        XCTAssertFalse(held.isEnabled, "the launcher switch can be turned on a launcher Cuvee does not know")
        let line = row.descendants(matching: .any).identified(Self.launcherEnv.line)
        XCTAssertTrue(line.staticTexts.containing("was not found").exists, "the held switch does not say why")
        let free = try expect(Self.wineloader, in: row, of: Self.preview, on: false, badge: "Partly patched")
        XCTAssertTrue(free.isEnabled, "the WINELOADER switch is held by the launcher's")
    }

    func testNeitherCanBeTurnedOnABuildCuveeDoesNotKnowWhereItsFilesAreUnknown() throws {
        let app = try launchListed(["--sample=unsupportedBuild"], runners: [Self.crossOver])
        let row = try openRow(of: Self.crossOver, in: app)
        let toggle = try expect(Self.wineloader, in: row, of: Self.crossOver, on: false, badge: "Build not supported")
        XCTAssertFalse(toggle.isEnabled, "the switch can be turned on a build Cuvee does not know")
        // Its launcher is one Cuvee knows, so that switch still turns.
        let launcher = try expect(Self.launcherEnv, in: row, of: Self.crossOver, on: false, badge: "Not patched")
        XCTAssertTrue(launcher.isEnabled, "the launcher switch is held by an unknown Wine")
    }

    func testTurningBothQueuesALineUnderEach() throws {
        let app = try launchListed()
        let row = try openRow(of: Self.preview, in: app)
        for item in [Self.wineloader, Self.launcherEnv] {
            clickInView(row.descendants(matching: .any).identified(item.toggle), in: app)
        }
        for item in [Self.wineloader, Self.launcherEnv] {
            let line = row.descendants(matching: .any).identified(item.line)
            XCTAssertTrue(line.waitForExistence(timeout: Self.timeout), "no line under \(item.name)")
            XCTAssertTrue(line.staticTexts.showing(item.queued).exists, "\(item.name)'s line")
            let toggle = row.descendants(matching: .any).identified(item.toggle)
            XCTAssertEqual(toggle.value as? Int, 1, "\(item.name) does not show its queued change")
        }
    }

    func testApplySaysDoneOnlyUnderTheSwitchThatChanged() throws {
        let app = try launchListed()
        let row = try openRow(of: Self.preview, in: app)
        clickInView(row.descendants(matching: .any).identified(Self.launcherEnv.toggle), in: app)
        app.buttons.labeled("Apply").click()
        let line = row.descendants(matching: .any).identified(Self.launcherEnv.line)
        XCTAssertTrue(
            line.staticTexts.showing(Self.done).waitForExistence(timeout: Self.timeout),
            "no Done under the launcher switch")
        let badge = row.descendants(matching: .any).identified(Self.launcherEnv.badge)
        XCTAssertTrue(wait { badge.value as? String == "Patched" }, "the launcher badge does not read the disk again")
        XCTAssertFalse(
            row.descendants(matching: .any).identified(Self.wineloader.line).exists,
            "the WINELOADER switch, which did not change, has a line")
        XCTAssertEqual(
            row.descendants(matching: .any).identified(Self.wineloader.badge).value as? String, "Not patched")
    }

    /// Opens `runner`'s page and returns its Game compatibility row, after
    /// checking where the row and its title sit.
    private func openRow(of runner: String, in app: XCUIApplication, line: UInt = #line) throws -> XCUIElement {
        app.buttons.labeled(runner).click()
        let row = app.descendants(matching: .any).identified(AccessibilityID.gameCompatibilityRow)
        XCTAssertTrue(row.waitForExistence(timeout: Self.timeout), "no Game compatibility row", line: line)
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
        return row
    }

    /// Checks `item`'s switch and badge in `row`, and that the switch sits
    /// below the title, indented past it; returns the switch.
    @discardableResult
    private func expect(
        _ item: Switch, in row: XCUIElement, of runner: String, on: Bool, badge: String, line: UInt = #line
    ) throws -> XCUIElement {
        let toggle = row.descendants(matching: .any).identified(item.toggle)
        XCTAssertTrue(toggle.waitForExistence(timeout: Self.timeout), "\(item.name) is not in the row", line: line)
        let title = row.staticTexts.showing(Self.rowTitle)
        XCTAssertLessThan(title.frame.maxY, toggle.frame.minY + Self.edgeSlack, "not below the title", line: line)
        XCTAssertGreaterThan(toggle.frame.minX, title.frame.minX, "not indented past the title", line: line)
        XCTAssertEqual(toggle.label, item.name, "the switch is not named for VoiceOver", line: line)
        XCTAssertEqual(toggle.value as? Int, on ? 1 : 0, "\(runner)'s \(item.name)", line: line)
        let shown = row.descendants(matching: .any).identified(item.badge)
        XCTAssertTrue(shown.waitForExistence(timeout: Self.timeout), "no badge for \(item.name)", line: line)
        // A static text's words are its value on macOS, not its label.
        XCTAssertEqual(shown.value as? String, badge, "\(runner)'s \(item.name) badge", line: line)
        // The badge sits on the switch's own line.
        XCTAssertEqual(shown.frame.midY, toggle.frame.midY, accuracy: toggle.frame.height / 2, line: line)
        return toggle
    }
}
