import CuveeIdentifiers
import XCTest

/// A CrossOver's Game compatibility row sits right below GPU identity, its
/// title alone at the rows' left edge. Each of its switches, which hide
/// WINELOADER, start launcher apps with the bottle's variables, fill in the
/// CPU features Rosetta lacks and fix black in-game videos, carries its own
/// name, reads on only where its patch is whole, has its own badge saying
/// what the engine read in each state a sample disk holds, and its own
/// line. Why a held switch cannot be turned comes from the model, whose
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
    static let cpuFeatures = Switch(
        name: "Fill in CPU features Rosetta lacks", toggle: AccessibilityID.cpuFeaturesSwitch,
        badge: AccessibilityID.cpuFeaturesBadge, line: AccessibilityID.cpuFeaturesLine,
        queued: "Queued to fill in the CPU features Rosetta lacks.")
    static let videoDecoder = Switch(
        name: "Fix black in-game videos", toggle: AccessibilityID.videoDecoderSwitch,
        badge: AccessibilityID.videoDecoderBadge, line: AccessibilityID.videoDecoderLine,
        queued: "Queued to fix black in-game videos.")
    /// Every switch, in the row's order.
    static let all = [wineloader, launcherEnv, cpuFeatures, videoDecoder]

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

    func testAllAreOffAndNotPatchedWhereCrossOverShipsThem() throws {
        let app = try launchListed()
        let row = try openRow(of: Self.preview, in: app)
        for item in Self.all {
            let toggle = try expect(item, in: row, of: Self.preview, on: false, badge: "Not patched")
            XCTAssertTrue(toggle.isEnabled, "\(item.name) cannot be turned where CrossOver ships its files")
        }
        // The switches sit one under another, in the row's order.
        let tops = Self.all.map { row.descendants(matching: .any).identified($0.toggle).frame.minY }
        XCTAssertEqual(tops, tops.sorted(), "the switches are not in the row's order")
    }

    /// Each switch stands before its text, so they share one left edge
    /// however long their texts are, and DXMT's Direct3D 12 shares it too.
    func testEverySwitchStartsAtTheSameEdge() throws {
        let app = try launchListed()
        let row = try openRow(of: Self.preview, in: app)
        let direct3D12 = app.descendants(matching: .any).identified(AccessibilityID.dxmtD3D12Switch)
        XCTAssertTrue(direct3D12.waitForExistence(timeout: Self.timeout), "no Direct3D 12 switch")
        let edge = direct3D12.frame.minX
        for item in Self.all {
            let toggle = row.descendants(matching: .any).identified(item.toggle)
            XCTAssertEqual(
                toggle.frame.minX, edge, accuracy: Self.edgeSlack, "\(item.name) starts at an edge of its own")
        }
    }

    func testAllAreOnAndPatchedWhereCuveeChangedThem() throws {
        let app = try launchListed(["--sample=twoCrossOvers"], runners: Self.twoCrossOversRunners)
        let row = try openRow(of: Self.preview, in: app)
        for item in Self.all { try expect(item, in: row, of: Self.preview, on: true, badge: "Patched") }
    }

    /// allStates runs CrossOver: its CPU switch, whose ntdll.so is left
    /// unsigned there, reads off and waits until CrossOver quits.
    func testARunningCrossOverHoldsItsCPUSwitch() throws {
        let app = try launchListed(["--sample=allStates"], runners: Self.allStatesRunners)
        let row = try openRow(of: Self.crossOver, in: app)
        let held = try expect(Self.cpuFeatures, in: row, of: Self.crossOver, on: false, badge: "Not signed")
        XCTAssertFalse(held.isEnabled, "the CPU switch of a running CrossOver can be turned")
    }

    /// cpuNotSigned leaves CrossOver Preview's ntdll.so unsigned with nothing
    /// running: the CPU switch reads off and turns on to sign it again.
    func testTheCPUSwitchIsOffAndTurnsOnWhereItsNtdllIsUnsigned() throws {
        let app = try launchListed(["--sample=cpuNotSigned"])
        let row = try openRow(of: Self.preview, in: app)
        let unsigned = try expect(Self.cpuFeatures, in: row, of: Self.preview, on: false, badge: "Not signed")
        XCTAssertTrue(unsigned.isEnabled, "the CPU switch cannot be turned over an unsigned ntdll.so")
        try expectQueued(Self.cpuFeatures, in: row, app: app)
    }

    /// allStates gives CrossOver Preview a library an earlier Cuvee wrote:
    /// the CPU switch reads off and turns on to write the current one.
    func testTheCPUSwitchIsOffAndTurnsOnWhereItsLibraryIsAnEarlierOne() throws {
        let app = try launchListed(["--sample=allStates"], runners: Self.allStatesRunners)
        let row = try openRow(of: Self.preview, in: app)
        let earlier = try expect(Self.cpuFeatures, in: row, of: Self.preview, on: false, badge: "Earlier version")
        XCTAssertTrue(earlier.isEnabled, "the CPU switch cannot be turned over an earlier library")
        try expectQueued(Self.cpuFeatures, in: row, app: app)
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
        XCTAssertTrue(
            line.staticTexts.showing(
                "bin/wine: not supported yet, left as shipped. The line that sets the bottle's variables was not found."
            ).waitForExistence(timeout: Self.timeout),
            "the held switch does not say why")
        let free = try expect(Self.wineloader, in: row, of: Self.preview, on: false, badge: "Partly patched")
        XCTAssertTrue(free.isEnabled, "the WINELOADER switch is held by the launcher's")
    }

    /// unsupportedBuild's ntdll.so has an NtGetContextThread Cuvee does not
    /// know: the CPU switch cannot be turned and its line says why, in the
    /// words an unsupported part has.
    func testTheCPUSwitchSaysWhyItCannotBeTurnedOnAnNtdllCuveeDoesNotKnow() throws {
        let app = try launchListed(["--sample=unsupportedBuild"], runners: [Self.crossOver])
        let row = try openRow(of: Self.crossOver, in: app)
        let toggle = try expect(
            Self.cpuFeatures, in: row, of: Self.crossOver, on: false, badge: "Build not supported")
        XCTAssertFalse(toggle.isEnabled, "the CPU switch can be turned on an ntdll.so Cuvee does not know")
        let line = row.descendants(matching: .any).identified(Self.cpuFeatures.line)
        XCTAssertTrue(
            line.staticTexts.showing(
                "ntdll.so: not supported yet, left as shipped. Its NtGetContextThread is not one Cuvee knows."
            ).waitForExistence(timeout: Self.timeout),
            "the held CPU switch does not say why")
    }

    /// allStates runs CrossOver: its video switch, whose decoder is left
    /// unsigned there, reads off and waits until CrossOver quits.
    func testARunningCrossOverHoldsItsVideoSwitch() throws {
        let app = try launchListed(["--sample=allStates"], runners: Self.allStatesRunners)
        let row = try openRow(of: Self.crossOver, in: app)
        let held = try expect(Self.videoDecoder, in: row, of: Self.crossOver, on: false, badge: "Not signed")
        XCTAssertFalse(held.isEnabled, "the video switch of a running CrossOver can be turned")
    }

    /// videoNotSigned leaves CrossOver Preview's 64-bit decoder under a
    /// signature that no longer fits, with nothing running: the video switch
    /// reads off and turns on to finish it.
    func testTheVideoSwitchIsOffAndTurnsOnWhereItsDecoderIsUnsigned() throws {
        let app = try launchListed(["--sample=videoNotSigned"])
        let row = try openRow(of: Self.preview, in: app)
        let unsigned = try expect(Self.videoDecoder, in: row, of: Self.preview, on: false, badge: "Not signed")
        XCTAssertTrue(unsigned.isEnabled, "the video switch cannot be turned over an unsigned decoder")
        try expectQueued(Self.videoDecoder, in: row, app: app)
    }

    /// allStates fixes CrossOver Preview's 64-bit decoder alone: the video
    /// switch reads off and turns on to change the 32-bit one too.
    func testTheVideoSwitchIsOffAndTurnsOnWhereOneDecoderIsLeft() throws {
        let app = try launchListed(["--sample=allStates"], runners: Self.allStatesRunners)
        let row = try openRow(of: Self.preview, in: app)
        let partly = try expect(Self.videoDecoder, in: row, of: Self.preview, on: false, badge: "Partly patched")
        XCTAssertTrue(partly.isEnabled, "the video switch cannot be turned to complete its patch")
        try expectQueued(Self.videoDecoder, in: row, app: app)
    }

    /// unsupportedBuild's 64-bit decoder is one Cuvee does not know: the
    /// video switch cannot be turned and its line says so plainly.
    func testTheVideoSwitchSaysWhyItCannotBeTurnedOnADecoderCuveeDoesNotKnow() throws {
        let app = try launchListed(["--sample=unsupportedBuild"], runners: [Self.crossOver])
        let row = try openRow(of: Self.crossOver, in: app)
        let toggle = try expect(
            Self.videoDecoder, in: row, of: Self.crossOver, on: false, badge: "Build not supported")
        XCTAssertFalse(toggle.isEnabled, "the video switch can be turned on a decoder Cuvee does not know")
        let line = row.descendants(matching: .any).identified(Self.videoDecoder.line)
        XCTAssertTrue(
            line.staticTexts.showing("winegstreamer.dll (x86_64): not supported yet, left as shipped.")
                .waitForExistence(timeout: Self.timeout),
            "the held video switch does not say why")
        XCTAssertFalse(
            row.descendants(matching: .any).identified(AccessibilityID.switchLeftAsShipped).exists,
            "the video switch says twice that its build is left as shipped")
    }

    /// CrossOver Preview in armBottles has an arm64 decoder Cuvee does not
    /// know beside two it changed: the video switch reads on, a line names
    /// the one left as shipped, and it still turns off.
    func testADecoderLeftAsShippedIsNamedWhileTheVideoSwitchStillTurns() throws {
        let app = try launchListed(["--sample=armBottles"], runners: Self.armBottlesRunners)
        let row = try openRow(of: Self.preview, in: app)
        let toggle = try expect(Self.videoDecoder, in: row, of: Self.preview, on: true, badge: "Patched")
        XCTAssertTrue(toggle.isEnabled, "the arm64 decoder Cuvee does not know holds the video switch")
        let left = row.descendants(matching: .any).identified(AccessibilityID.switchLeftAsShipped)
        let words = "winegstreamer.dll (arm64): not supported yet, left as shipped."
        XCTAssertTrue(
            left.staticTexts.showing(words).waitForExistence(timeout: Self.timeout),
            "no line names the decoder left as shipped")
        clickInView(toggle, in: app)
        let queued = row.descendants(matching: .any).identified(Self.videoDecoder.line).staticTexts.showing(
            "Queued to stop fixing black in-game videos, putting back CrossOver's own video decoder.")
        XCTAssertTrue(queued.waitForExistence(timeout: Self.timeout), "turning the video switch off queues no line")
        XCTAssertTrue(left.staticTexts.showing(words).exists, "the queued line replaces the one left as shipped")
    }

    func testNeitherCanBeTurnedOnABuildCuveeDoesNotKnowWhereItsFilesAreUnknown() throws {
        let app = try launchListed(["--sample=unsupportedBuild"], runners: [Self.crossOver])
        let row = try openRow(of: Self.crossOver, in: app)
        let toggle = try expect(Self.wineloader, in: row, of: Self.crossOver, on: false, badge: "Build not supported")
        XCTAssertFalse(toggle.isEnabled, "the switch can be turned on a build Cuvee does not know")
        let line = row.descendants(matching: .any).identified(Self.wineloader.line)
        XCTAssertTrue(
            line.staticTexts.showing(
                "ntdll.so (x86_64): not supported yet, left as shipped. Its WINELOADER entry is not one Cuvee knows."
            ).waitForExistence(timeout: Self.timeout),
            "the held switch does not say why")
        // Its launcher is one Cuvee knows, so that switch still turns.
        let launcher = try expect(Self.launcherEnv, in: row, of: Self.crossOver, on: false, badge: "Not patched")
        XCTAssertTrue(launcher.isEnabled, "the launcher switch is held by an unknown Wine")
    }

    func testTurningEachQueuesALineUnderEach() throws {
        let app = try launchListed()
        let row = try openRow(of: Self.preview, in: app)
        for item in Self.all {
            clickInView(row.descendants(matching: .any).identified(item.toggle), in: app)
        }
        for item in Self.all {
            let line = row.descendants(matching: .any).identified(item.line)
            XCTAssertTrue(line.waitForExistence(timeout: Self.timeout), "no line under \(item.name)")
            XCTAssertTrue(line.staticTexts.showing(item.queued).exists, "\(item.name)'s line")
            let toggle = row.descendants(matching: .any).identified(item.toggle)
            XCTAssertEqual(toggle.value as? Int, 1, "\(item.name) does not show its queued change")
        }
    }

    func testApplySaysDoneOnlyUnderTheSwitchThatChanged() throws {
        try applyOnly(Self.launcherEnv)
    }

    /// The CPU switch's Apply runs the engine on the disk's copy of
    /// CrossOver Preview, with the sample's made-up library.
    func testApplyFillsInCPUFeaturesAndSaysDoneOnlyThere() throws {
        try applyOnly(Self.cpuFeatures)
    }

    /// The video switch's Apply runs the engine on the disk's copy of
    /// CrossOver Preview, whose decoders are made up.
    func testApplyFixesBlackVideosAndSaysDoneOnlyThere() throws {
        try applyOnly(Self.videoDecoder)
    }

    /// Turns `item` alone on CrossOver Preview as it ships and applies:
    /// Done under it and its badge reads Patched; the others keep no line
    /// and read Not patched.
    private func applyOnly(_ item: Switch, line: UInt = #line) throws {
        let app = try launchListed()
        let row = try openRow(of: Self.preview, in: app)
        clickInView(row.descendants(matching: .any).identified(item.toggle), in: app)
        app.buttons.labeled("Apply").click()
        let note = row.descendants(matching: .any).identified(item.line)
        XCTAssertTrue(
            note.staticTexts.showing(Self.done).waitForExistence(timeout: Self.timeout),
            "no Done under \(item.name)", line: line)
        let badge = row.descendants(matching: .any).identified(item.badge)
        XCTAssertTrue(
            wait { badge.value as? String == "Patched" }, "\(item.name)'s badge does not read the disk again",
            line: line)
        for other in Self.all where other.toggle != item.toggle {
            XCTAssertFalse(
                row.descendants(matching: .any).identified(other.line).exists,
                "\(other.name), which did not change, has a line", line: line)
            XCTAssertEqual(
                row.descendants(matching: .any).identified(other.badge).value as? String, "Not patched",
                "\(other.name)'s badge", line: line)
        }
    }

    /// Turns `item` on and checks its queued line and position.
    private func expectQueued(_ item: Switch, in row: XCUIElement, app: XCUIApplication, line: UInt = #line) throws {
        clickInView(row.descendants(matching: .any).identified(item.toggle), in: app)
        let note = row.descendants(matching: .any).identified(item.line)
        XCTAssertTrue(
            note.staticTexts.showing(item.queued).waitForExistence(timeout: Self.timeout),
            "\(item.name) queues no line", line: line)
        XCTAssertEqual(
            row.descendants(matching: .any).identified(item.toggle).value as? Int, 1,
            "\(item.name) does not show its queued change", line: line)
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
