import CuveeIdentifiers
import XCTest

/// A CrossOver's Fixes and features row sits right below GPU identity, its
/// title alone at the rows' left edge. Each of its switches, which hide
/// WINELOADER, start launcher apps with the bottle's variables, fill in the
/// CPU features Rosetta lacks, fix in-game videos, keep more compiled
/// shaders, fix ray tracing crashes and turn on multi frame generation,
/// carries its own name, reads on while any of its patch is in place, has
/// its own badge saying what the engine read in each state a sample disk
/// holds, a button beside it where the patch is not whole or not this
/// version's, and its own line. Why a held switch
/// cannot be turned comes from the model, whose tests check it.
final class FixesAndFeaturesTests: UITestCase {
    /// A switch's name, its identifiers and how its queued line reads.
    struct Switch {
        let name: String
        let toggle: String
        let badge: String
        let line: String
        let queued: String
        /// Its badge once it is on and applied.
        var patched = "Patched"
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
        name: "Fix in-game videos", toggle: AccessibilityID.videoDecoderSwitch,
        badge: AccessibilityID.videoDecoderBadge, line: AccessibilityID.videoDecoderLine,
        queued: "Queued to fix in-game videos.")
    static let shaderCache = Switch(
        name: "Keep more compiled shaders", toggle: AccessibilityID.shaderCacheSwitch,
        badge: AccessibilityID.shaderCacheBadge, line: AccessibilityID.shaderCacheLine,
        queued: "Queued to raise the limit from 1 GB to 10 GB.", patched: "Patched, 10 GB")
    static let rayTracing = Switch(
        name: "Fix ray tracing crashes", toggle: AccessibilityID.rayTracingSwitch,
        badge: AccessibilityID.rayTracingBadge, line: AccessibilityID.rayTracingLine,
        queued: "Queued to run games without NVIDIA's opacity micromaps.")
    static let frameGeneration = Switch(
        name: "Multi frame generation", toggle: AccessibilityID.frameGenerationSwitch,
        badge: AccessibilityID.frameGenerationBadge, line: AccessibilityID.frameGenerationLine,
        queued: "Queued to make 2x, 3x and 4x frames in D3DMetal bottles with DLSS on.")
    /// Every switch, in the row's order.
    static let all = [wineloader, launcherEnv, cpuFeatures, videoDecoder, shaderCache, rayTracing, frameGeneration]

    static let crossOver = "CrossOver"
    /// The row's own title.
    static let rowTitle = "Fixes and features"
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
            XCTAssertTrue(toggle.isEnabled, "\(item.name) cannot be turned on where CrossOver ships its files")
        }
        // The switches sit one under another, in the row's order.
        let tops = Self.all.map { row.descendants(matching: .any).identified($0.toggle).frame.minY }
        XCTAssertEqual(tops, tops.sorted(), "the switches are not in the row's order")
    }

    /// Each switch stands before its text, so they share one left edge
    /// however long their texts are, and the other components' switches share
    /// it too. Direct3D 12 is a part of DXMT: its switch stands under the texts.
    func testEverySwitchStartsAtTheSameEdge() throws {
        let app = try launchListed()
        let row = try openRow(of: Self.preview, in: app)
        let identity = rowSwitch(AccessibilityID.identitySwitch, in: app)
        XCTAssertTrue(identity.waitForExistence(timeout: Self.timeout), "no GPU identity switch")
        let edge = identity.frame.minX
        let components = [("Game Porting Toolkit", AccessibilityID.gptkSwitch), ("DXMT", AccessibilityID.dxmtSwitch)]
        for (name, toggle) in Self.all.map({ ($0.name, $0.toggle) }) + components {
            XCTAssertEqual(
                rowSwitch(toggle, in: app).frame.minX, edge, accuracy: Self.edgeSlack,
                "\(name) starts at an edge of its own")
        }
        let direct3D12 = rowSwitch(AccessibilityID.dxmtD3D12Switch, in: app)
        XCTAssertTrue(direct3D12.waitForExistence(timeout: Self.timeout), "no Direct3D 12 switch")
        // What stands under a switch's name starts where the name does.
        let chips = row.descendants(matching: .any).identified(AccessibilityID.wineloaderReach)
        XCTAssertEqual(
            direct3D12.frame.minX, chips.frame.minX, accuracy: Self.edgeSlack,
            "Direct3D 12 does not start where the texts do")
    }

    func testAllAreOnAndPatchedWhereCuveeChangedThem() throws {
        let app = try launchListed(["--sample=twoCrossOvers"], runners: Self.twoCrossOversRunners)
        let row = try openRow(of: Self.preview, in: app)
        for item in Self.all where item.toggle != Self.shaderCache.toggle {
            try expect(item, in: row, of: Self.preview, on: true, badge: "Patched")
        }
        try expect(Self.shaderCache, in: row, of: Self.preview, on: true, badge: "Patched, 20 GB")
    }

    /// allStates runs CrossOver: its CPU switch, whose ntdll.so is left
    /// unsigned there, reads on and waits until CrossOver quits, as does its
    /// button.
    func testARunningCrossOverHoldsItsCPUSwitch() throws {
        let app = try launchListed(["--sample=allStates"], runners: Self.allStatesRunners)
        let row = try openRow(of: Self.crossOver, in: app)
        let held = try expect(Self.cpuFeatures, in: row, of: Self.crossOver, on: true, badge: "Not signed")
        XCTAssertFalse(held.isEnabled, "the CPU switch of a running CrossOver can be turned")
        let button = update("Sign Again", Self.cpuFeatures, in: row)
        XCTAssertTrue(button.exists, "nothing offers to sign the CPU switch's file again")
        XCTAssertFalse(button.isEnabled, "the file of a running CrossOver can be signed again")
    }

    /// cpuNotSigned leaves CrossOver Preview's ntdll.so unsigned with nothing
    /// running: the CPU switch reads on and its button signs it again.
    func testTheCPUSwitchReadsOnAndSignsAgainWhereItsNtdllIsUnsigned() throws {
        let app = try launchListed(["--sample=cpuNotSigned"])
        try expectPutRight("Sign Again", Self.cpuFeatures, over: "Not signed", app: app)
    }

    /// allStates gives CrossOver Preview a library an earlier Cuvee wrote:
    /// the CPU switch reads on and its button writes the current one.
    func testTheCPUSwitchReadsOnAndUpdatesWhereItsLibraryIsAnEarlierOne() throws {
        let app = try launchListed(["--sample=allStates"], runners: Self.allStatesRunners)
        try expectPutRight("Update", Self.cpuFeatures, over: "Earlier version", app: app)
    }

    /// CrossOver Preview's launcher in armBottles holds the block Cuvee 0.3.0
    /// wrote: the switch reads on, says the patch is an earlier version's,
    /// and its button writes the current block.
    func testTheLauncherSwitchReadsOnAndUpdatesWhereAnEarlierVersionPatchedIt() throws {
        let app = try launchListed(["--sample=armBottles"], runners: Self.armBottlesRunners)
        try expectPutRight("Update", Self.launcherEnv, over: "Earlier version", app: app)
    }

    /// The same block of Cuvee 0.3.0's turns off, as games use it all the
    /// same: CrossOver's own launcher is back and the button gone.
    func testAnEarlierVersionsPatchTurnsOff() throws {
        let app = try launchListed(["--sample=armBottles"], runners: Self.armBottlesRunners)
        let row = try openRow(of: Self.preview, in: app)
        let toggle = try expect(Self.launcherEnv, in: row, of: Self.preview, on: true, badge: "Earlier version")
        clickInView(toggle, in: app)
        XCTAssertTrue(
            row.descendants(matching: .any).identified(Self.launcherEnv.line).staticTexts.showing(
                "Queued to start launcher apps as CrossOver ships them, putting back its own launcher."
            ).waitForExistence(timeout: Self.timeout), "turning it off queues no line")
        XCTAssertFalse(update("Update", Self.launcherEnv, in: row).exists, "a switch queued off still offers an update")
        app.buttons.labeled("Apply").click()
        let badge = row.descendants(matching: .any).identified(Self.launcherEnv.badge)
        XCTAssertTrue(wait { badge.value as? String == "Not patched" }, "the earlier block is still there")
        XCTAssertEqual(toggle.value as? Int, 0, "the switch reads on with nothing in place")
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
        let free = try expect(Self.wineloader, in: row, of: Self.preview, on: true, badge: "Partly patched")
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
    /// unsigned there, reads on and waits until CrossOver quits.
    func testARunningCrossOverHoldsItsVideoSwitch() throws {
        let app = try launchListed(["--sample=allStates"], runners: Self.allStatesRunners)
        let row = try openRow(of: Self.crossOver, in: app)
        let held = try expect(Self.videoDecoder, in: row, of: Self.crossOver, on: true, badge: "Not signed")
        XCTAssertFalse(held.isEnabled, "the video switch of a running CrossOver can be turned")
    }

    /// videoNotSigned leaves CrossOver Preview's 64-bit decoder under a
    /// signature that no longer fits, with nothing running: the video switch
    /// reads on and its button puts that right.
    func testTheVideoSwitchReadsOnAndSignsAgainWhereItsDecoderIsUnsigned() throws {
        let app = try launchListed(["--sample=videoNotSigned"])
        try expectPutRight("Sign Again", Self.videoDecoder, over: "Not signed", app: app)
    }

    /// videoEarlier has CrossOver Preview's videos fixed by a Cuvee without
    /// the WMV and WMA decoder: the video switch reads on as an earlier
    /// version's and its button adds it.
    func testTheVideoSwitchReadsAsAnEarlierVersionsUntilTheDecoderIsAdded() throws {
        let app = try launchListed(["--sample=videoEarlier"])
        try expectPutRight("Update", Self.videoDecoder, over: "Earlier version", app: app)
    }

    /// allStates fixes CrossOver Preview's 64-bit decoder alone: the video
    /// switch reads on and its button changes the 32-bit one too.
    func testTheVideoSwitchReadsOnAndFinishesWhereOneDecoderIsLeft() throws {
        let app = try launchListed(["--sample=allStates"], runners: Self.allStatesRunners)
        try expectPutRight("Finish", Self.videoDecoder, over: "Partly patched", app: app)
    }

    /// The button beside `item`'s badge that says `words`.
    private func update(_ words: String, _ item: Switch, in row: XCUIElement) -> XCUIElement {
        row.buttons.matching(identifier: AccessibilityID.switchUpdate).labeled("\(words) \(item.name)")
    }

    /// Checks that `item` in CrossOver Preview reads on over `badge`, that
    /// its button, which says `words`, queues its line and takes it back, and
    /// that Apply then leaves the patch whole with no button.
    private func expectPutRight(
        _ words: String, _ item: Switch, over badge: String, app: XCUIApplication, line: UInt = #line
    ) throws {
        let row = try openRow(of: Self.preview, in: app)
        let toggle = try expect(item, in: row, of: Self.preview, on: true, badge: badge, line: line)
        XCTAssertTrue(toggle.isEnabled, "\(item.name) cannot be turned off", line: line)
        let button = update(words, item, in: row)
        let queued = row.descendants(matching: .any).identified(item.line).staticTexts.showing(item.queued)
        clickInView(button, in: app)
        XCTAssertTrue(queued.waitForExistence(timeout: Self.timeout), "\(words) queues no line", line: line)
        XCTAssertEqual(toggle.value as? Int, 1, "\(words) turned \(item.name) off", line: line)
        clickInView(update("Undo", item, in: row), in: app)
        XCTAssertTrue(queued.waitForNonExistence(timeout: Self.timeout), "Undo leaves the change queued", line: line)
        clickInView(button, in: app)
        app.buttons.labeled("Apply").click()
        let read = row.descendants(matching: .any).identified(item.badge)
        XCTAssertTrue(
            wait { read.value as? String == item.patched }, "\(item.name) is not whole after Apply", line: line)
        XCTAssertFalse(button.exists, "a whole patch still offers \(words)", line: line)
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

    /// armBottles: CrossOver Preview runs Arm bottles, CrossOver 26.3 none.
    /// Each switch's chips name the bottles it reaches on the runner on
    /// screen, under its title rather than under the switch, and read as one
    /// sentence; only ray tracing names a layer.
    func testEachSwitchNamesTheBottlesItReachesOnTheCrossOverShown() throws {
        let app = try launchListed(["--sample=armBottles"], runners: Self.armBottlesRunners)
        let intel = "Reaches Intel bottles."
        let both = "Reaches Intel and Arm bottles."
        let preview = try openRow(of: Self.preview, in: app)
        try expectReach(Self.wineloader, in: preview, reads: both)
        try expectReach(Self.launcherEnv, in: preview, reads: both)
        try expectReach(Self.cpuFeatures, in: preview, reads: intel)
        try expectReach(Self.videoDecoder, in: preview, reads: both)
        try expectReach(Self.shaderCache, in: preview, reads: both)
        try expectReach(
            Self.rayTracing, in: preview, reads: "Reaches Intel and Arm bottles, games on D3DMetal only.")
        let crossOver = try openRow(of: Self.crossOver, in: app)
        for item in [Self.wineloader, Self.launcherEnv, Self.shaderCache] {
            try expectReach(item, in: crossOver, reads: intel)
        }
    }

    /// unsupportedBuild: a switch Cuvee does not support there shows no
    /// chips, as its own line says why; the launcher's, which it supports,
    /// keeps them.
    func testASwitchOfABuildCuveeDoesNotKnowShowsNoChips() throws {
        let app = try launchListed(["--sample=unsupportedBuild"], runners: [Self.crossOver])
        let row = try openRow(of: Self.crossOver, in: app)
        try expectReach(Self.launcherEnv, in: row, reads: "Reaches Intel bottles.")
        for item in [Self.wineloader, Self.cpuFeatures, Self.videoDecoder, Self.shaderCache, Self.rayTracing] {
            XCTAssertFalse(
                row.descendants(matching: .any).identified(Self.reach(of: item)).exists,
                "\(item.name) shows chips where it reaches no bottle")
        }
    }

    /// The identifier of the chips under `item`.
    private static func reach(of item: Switch) -> String {
        switch item.toggle {
        case wineloader.toggle: AccessibilityID.wineloaderReach
        case launcherEnv.toggle: AccessibilityID.launcherEnvReach
        case cpuFeatures.toggle: AccessibilityID.cpuFeaturesReach
        case videoDecoder.toggle: AccessibilityID.videoDecoderReach
        case shaderCache.toggle: AccessibilityID.shaderCacheReach
        case frameGeneration.toggle: AccessibilityID.frameGenerationReach
        default: AccessibilityID.rayTracingReach
        }
    }

    /// Checks that `item`'s chips read `words` and stand under its title,
    /// past its switch.
    private func expectReach(_ item: Switch, in row: XCUIElement, reads words: String, line: UInt = #line) throws {
        let chips = row.descendants(matching: .any).identified(Self.reach(of: item))
        XCTAssertTrue(chips.waitForExistence(timeout: Self.timeout), "\(item.name) shows no chips", line: line)
        XCTAssertEqual(chips.label, words, "\(item.name)'s chips read otherwise", line: line)
        let toggle = row.descendants(matching: .any).identified(item.toggle)
        XCTAssertGreaterThan(
            chips.frame.minX, toggle.frame.maxX, "\(item.name)'s chips sit under its switch", line: line)
        XCTAssertGreaterThan(chips.frame.minY, toggle.frame.minY, "\(item.name)'s chips are not under it", line: line)
    }

    /// CrossOver Preview in armBottles has all three of its decoder builds
    /// changed, the arm64 one too: the video switch reads on, no line names
    /// a build left as shipped, and it turns off.
    func testEveryDecoderBuildOfPreviewIsChangedAndTheVideoSwitchTurnsOff() throws {
        let app = try launchListed(["--sample=armBottles"], runners: Self.armBottlesRunners)
        let row = try openRow(of: Self.preview, in: app)
        let toggle = try expect(Self.videoDecoder, in: row, of: Self.preview, on: true, badge: "Patched")
        XCTAssertTrue(toggle.isEnabled, "the video switch cannot be turned")
        let left = row.descendants(matching: .any).identified(AccessibilityID.switchLeftAsShipped)
        clickInView(toggle, in: app)
        let queued = row.descendants(matching: .any).identified(Self.videoDecoder.line).staticTexts.showing(
            "Queued to stop fixing in-game videos, putting back CrossOver's own video decoder.")
        XCTAssertTrue(queued.waitForExistence(timeout: Self.timeout), "turning the video switch off queues no line")
        XCTAssertFalse(
            left.staticTexts.containing("winegstreamer.dll").exists,
            "a line names a decoder build left as shipped")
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
    func testApplyFixesVideosAndSaysDoneOnlyThere() throws {
        try applyOnly(Self.videoDecoder)
    }

    /// The shader cache switch's Apply writes the size shown under it.
    func testApplyKeepsMoreShadersAndSaysDoneOnlyThere() throws {
        try applyOnly(Self.shaderCache)
    }

    /// The ray tracing switch's Apply runs the engine on the disk's copy of
    /// CrossOver Preview, with the sample's made-up libraries.
    func testApplyFixesRayTracingAndSaysDoneOnlyThere() throws {
        try applyOnly(Self.rayTracing)
    }

    /// The frame generation switch's Apply brings its library itself, with
    /// the ray tracing fix off, and the line about DLSS shows under it.
    func testFrameGenerationTurnsOnAloneAndSaysWhatItNeeds() throws {
        let row = try applyOnly(Self.frameGeneration)
        let dlss = frameGenerationNote(
            "Each bottle needs DLSS turned on in CrossOver's settings for it. A bottle that sets CUVEE_MFG=0 "
                + "keeps D3DMetal's own 2x.", in: row)
        XCTAssertTrue(dlss.waitForExistence(timeout: Self.timeout), "no line about DLSS under the switch")
    }

    /// The note under the frame generation switch that says `text`, among as
    /// many as it has.
    private func frameGenerationNote(_ text: String, in row: XCUIElement) -> XCUIElement {
        row.descendants(matching: .any).matching(identifier: AccessibilityID.frameGenerationNote).staticTexts
            .showing(text)
    }

    /// With both on, turning the ray tracing fix off leaves frame generation
    /// on, with the library they share.
    func testTurningRayTracingOffLeavesFrameGenerationOn() throws {
        let app = try launchListed(["--sample=twoCrossOvers"], runners: Self.twoCrossOversRunners)
        let row = try openRow(of: Self.preview, in: app)
        clickInView(row.descendants(matching: .any).identified(Self.rayTracing.toggle), in: app)
        app.buttons.labeled("Apply").click()
        let badge = row.descendants(matching: .any).identified(Self.rayTracing.badge)
        XCTAssertTrue(wait { badge.value as? String == "Not patched" }, "the ray tracing fix is still there")
        try expect(Self.frameGeneration, in: row, of: Self.preview, on: true, badge: "Patched")
    }

    /// frameGenerationEarlier has both switches on over an earlier Cuvee's
    /// library: each reads on as an earlier version's, and frame generation's
    /// button alone updates it, with ray tracing's badge following. Its
    /// Epic bottle keeps frame generation off by itself, and is named.
    func testFrameGenerationReadsAsAnEarlierVersionsUntilItsLibraryIsUpdated() throws {
        let app = try launchListed(["--sample=frameGenerationEarlier"], runners: [Self.preview])
        let row = try openRow(of: Self.preview, in: app)
        let earlier = try expect(Self.frameGeneration, in: row, of: Self.preview, on: true, badge: "Earlier version")
        XCTAssertTrue(earlier.isEnabled, "frame generation cannot be turned off over an earlier library")
        XCTAssertTrue(
            frameGenerationNote(
                "Stays off in Epic: CUVEE_MFG in a bottle's own cxbottle.conf wins over this switch.", in: row
            ).waitForExistence(timeout: Self.timeout), "the bottle that keeps it off is not named")
        clickInView(update("Update", Self.frameGeneration, in: row), in: app)
        let line = row.descendants(matching: .any).identified(Self.frameGeneration.line)
        XCTAssertTrue(
            line.staticTexts.showing("Queued to make 2x, 3x and 4x frames with this version of Cuvee's library.")
                .waitForExistence(timeout: Self.timeout), "frame generation's queued line")
        app.buttons.labeled("Apply").click()
        XCTAssertTrue(
            line.staticTexts.showing(Self.done).waitForExistence(timeout: Self.timeout), "no Done under it")
        for item in [Self.frameGeneration, Self.rayTracing] {
            let badge = row.descendants(matching: .any).identified(item.badge)
            XCTAssertTrue(wait { badge.value as? String == "Patched" }, "\(item.name) does not read as updated")
        }
    }

    /// Where frame generation is off, no pacing switch shows under it.
    func testPacingHidesWhileFrameGenerationIsOff() throws {
        let app = try launchListed()
        let row = try openRow(of: Self.preview, in: app)
        XCTAssertTrue(
            row.descendants(matching: .any).identified(Self.frameGeneration.toggle)
                .waitForExistence(timeout: Self.timeout), "no frame generation switch")
        XCTAssertFalse(
            row.descendants(matching: .any).identified(AccessibilityID.framePacingSwitch).exists,
            "the pacing switch shows while frame generation is off")
    }

    /// Under frame generation turned on, the pacing switch is on by default;
    /// turned off it says what off means, and one Apply writes its line.
    /// Frame generation queued off hides it again.
    func testPacingTurnsOffUnderFrameGeneration() throws {
        let app = try launchListed(["--sample=twoCrossOvers"], runners: Self.twoCrossOversRunners)
        let row = try openRow(of: Self.preview, in: app)
        let toggle = row.descendants(matching: .any).identified(AccessibilityID.framePacingSwitch)
        XCTAssertTrue(toggle.waitForExistence(timeout: Self.timeout), "no pacing switch under frame generation")
        XCTAssertEqual(toggle.value as? Int, 1, "pacing is not on by default")
        let badge = row.descendants(matching: .any).identified(AccessibilityID.framePacingBadge)
        XCTAssertEqual(badge.value as? String, "Default", "the pacing badge")
        let generation = row.descendants(matching: .any).identified(Self.frameGeneration.toggle)
        XCTAssertGreaterThan(toggle.frame.minY, generation.frame.minY, "pacing does not sit under frame generation")
        // Its chips start where its text does.
        let chips = row.descendants(matching: .any).identified(AccessibilityID.frameGenerationReach)
        XCTAssertEqual(
            toggle.frame.minX, chips.frame.minX, accuracy: Self.edgeSlack,
            "pacing does not start where frame generation's text does")
        clickInView(toggle, in: app)
        let line = row.descendants(matching: .any).identified(AccessibilityID.framePacingLine)
        XCTAssertTrue(
            line.staticTexts.showing("Queued to show frames as they are made, without pacing.")
                .waitForExistence(timeout: Self.timeout), "pacing's queued line")
        XCTAssertTrue(
            row.descendants(matching: .any).identified(AccessibilityID.framePacingNote)
                .waitForExistence(timeout: Self.timeout), "no line saying what off means")
        app.buttons.labeled("Apply").click()
        XCTAssertTrue(
            line.staticTexts.showing(Self.done).waitForExistence(timeout: Self.timeout), "no Done under pacing")
        XCTAssertTrue(wait { badge.value as? String == "Patched" }, "pacing's badge does not read the disk again")
        clickInView(generation, in: app)
        XCTAssertTrue(wait { !toggle.exists }, "the pacing switch stays while frame generation is queued off")
    }

    /// Turns `item` alone on CrossOver Preview as it ships and applies:
    /// Done under it and its badge reads Patched; the others keep no line
    /// and read Not patched. Returns the row.
    @discardableResult
    private func applyOnly(_ item: Switch, line: UInt = #line) throws -> XCUIElement {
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
            wait { badge.value as? String == item.patched }, "\(item.name)'s badge does not read the disk again",
            line: line)
        for other in Self.all where other.toggle != item.toggle {
            XCTAssertFalse(
                row.descendants(matching: .any).identified(other.line).exists,
                "\(other.name), which did not change, has a line", line: line)
            XCTAssertEqual(
                row.descendants(matching: .any).identified(other.badge).value as? String, "Not patched",
                "\(other.name)'s badge", line: line)
        }
        return row
    }

    // MARK: - Keep more compiled shaders

    /// The runners each shader sample lists.
    static let shaderRunners = [crossOver, preview]
    static let limitNotFound =
        "Cuvee couldn't find the shader limit in macOS's Metal, so it can't raise it. Games work as before."

    /// twoCrossOvers holds 5 GB in CrossOver and 20 GB in CrossOver Preview:
    /// each page keeps its own size, badge and queued change however often
    /// the pages are switched, and an Apply changes only the one queued.
    func testTwoCrossOversKeepTheirOwnShaderSizes() throws {
        let app = try launchListed(["--sample=twoCrossOvers"], runners: Self.twoCrossOversRunners)
        let queued = "Queued to raise the limit from 5 GB to 10 GB."
        var row = try openRow(of: Self.crossOver, in: app)
        try expectShaders(in: row, of: Self.crossOver, on: true, badge: "Patched, 5 GB", size: "5 GB")
        pickShaderSize("10 GB", in: row, app: app)
        for _ in 0..<2 {
            row = try openRow(of: Self.preview, in: app)
            try expectShaders(in: row, of: Self.preview, on: true, badge: "Patched, 20 GB", size: "20 GB")
            XCTAssertFalse(shaderLine(in: row).exists, "the other CrossOver's change is queued here")
            row = try openRow(of: Self.crossOver, in: app)
            try expectShaders(in: row, of: Self.crossOver, on: true, badge: "Patched, 5 GB", size: "10 GB")
            XCTAssertTrue(shaderLine(in: row).staticTexts.showing(queued).exists, "the queued change is gone")
        }
        app.buttons.labeled("Apply").click()
        XCTAssertTrue(
            shaderLine(in: row).staticTexts.showing(Self.done).waitForExistence(timeout: Self.timeout), "no Done")
        XCTAssertTrue(wait { self.shaderBadge(in: row) == "Patched, 10 GB" }, "the badge does not read the disk again")
        row = try openRow(of: Self.preview, in: app)
        try expectShaders(in: row, of: Self.preview, on: true, badge: "Patched, 20 GB", size: "20 GB")
    }

    /// The size shows only while the switch is on; picking the size on disk
    /// again drops the change, as does turning the switch off and on.
    func testTheShaderSizeShowsOnlyWhileOnAndGoesBackToTheDisk() throws {
        let app = try launchListed(["--sample=twoCrossOvers"], runners: Self.twoCrossOversRunners)
        let row = try openRow(of: Self.preview, in: app)
        pickShaderSize("5 GB", in: row, app: app)
        XCTAssertTrue(
            shaderLine(in: row).staticTexts.showing("Queued to lower the limit from 20 GB to 5 GB.")
                .waitForExistence(timeout: Self.timeout))
        pickShaderSize("20 GB", in: row, app: app)
        XCTAssertTrue(shaderLine(in: row).waitForNonExistence(timeout: Self.timeout), "the change is still queued")
        let toggle = row.descendants(matching: .any).identified(Self.shaderCache.toggle)
        clickInView(toggle, in: app)
        XCTAssertTrue(
            shaderLine(in: row).staticTexts.showing("Queued to lower the limit from 20 GB to macOS's own 1 GB.")
                .waitForExistence(timeout: Self.timeout))
        try expectShaders(in: row, of: Self.preview, on: false, badge: "Patched, 20 GB", size: nil)
        clickInView(toggle, in: app)
        XCTAssertTrue(shaderLine(in: row).waitForNonExistence(timeout: Self.timeout), "the change is still queued")
        try expectShaders(in: row, of: Self.preview, on: true, badge: "Patched, 20 GB", size: "20 GB")
    }

    /// shaderLimitGone: on in CrossOver Preview when macOS's limit went out
    /// of reach, which says so and only turns off; off in CrossOver, which
    /// cannot be turned.
    func testAShaderLimitThatIsGoneSaysSoAndOnlyTurnsOff() throws {
        let app = try launchListed(["--sample=shaderLimitGone"], runners: Self.shaderRunners)
        var row = try openRow(of: Self.crossOver, in: app)
        let held = try expectShaders(in: row, of: Self.crossOver, on: false, badge: "Not patched", size: nil)
        XCTAssertFalse(held.isEnabled, "the switch can be turned where the limit was not found")
        XCTAssertTrue(shaderLine(in: row).staticTexts.showing(Self.limitNotFound).exists, "it does not say why")

        row = try openRow(of: Self.preview, in: app)
        let toggle = try expectShaders(in: row, of: Self.preview, on: true, badge: "Patched, 10 GB", size: "10 GB")
        let warning = row.descendants(matching: .any).identified(AccessibilityID.shaderCacheWarning)
        XCTAssertTrue(
            warning.staticTexts.showing(
                "It has no effect now: Cuvee no longer finds the shader limit in macOS's Metal. You can turn it off."
            ).exists, "nothing says it has no effect")
        XCTAssertFalse(shaderSize(in: row).isEnabled, "a size that has no effect can be picked")
        XCTAssertTrue(toggle.isEnabled, "it cannot be turned off")
        clickInView(toggle, in: app)
        XCTAssertTrue(
            shaderLine(in: row).staticTexts.showing("Queued to lower the limit from 10 GB to macOS's own 1 GB.")
                .waitForExistence(timeout: Self.timeout))
    }

    /// One kind of bottle left out has its line while the switch still
    /// turns: no room in the arm64 ntdll.so, no limit in Metal's Arm code,
    /// and Intel code that could not be looked at without Rosetta.
    func testAKindOfBottleLeftOutIsNamedWhileTheShaderSwitchStillTurns() throws {
        for (sample, words) in [
            (
                "shaderIntelOnly",
                "Arm bottles keep 1 GB. ntdll.so: not supported yet, left as shipped. "
                    + "It has no room for the library's load command."
            ),
            ("shaderNotInArm", "Arm bottles keep 1 GB: Cuvee couldn't find the limit in Metal's Arm code."),
            ("shaderNoRosetta", "Intel bottles may keep 1 GB: Cuvee couldn't check Metal's Intel code."),
        ] {
            let app = try launchListed(["--sample=\(sample)"], runners: Self.shaderRunners)
            let row = try openRow(of: Self.preview, in: app)
            let toggle = try expectShaders(
                in: row, of: Self.preview, on: true, badge: "Patched, 10 GB", size: "10 GB")
            XCTAssertTrue(toggle.isEnabled, "\(sample): the kind left out holds the switch")
            let left = row.descendants(matching: .any).identified(AccessibilityID.switchLeftAsShipped)
            XCTAssertTrue(left.staticTexts.showing(words).exists, "\(sample): no line names the kind left out")
            app.terminate()
        }
    }

    /// shaderNoRosetta's CrossOver runs no Arm bottles, so nothing of it can
    /// be looked at: the switch is off and says why.
    func testAMacWithoutRosettaSaysTheLimitCouldNotBeChecked() throws {
        let app = try launchListed(["--sample=shaderNoRosetta"], runners: Self.shaderRunners)
        let row = try openRow(of: Self.crossOver, in: app)
        let held = try expectShaders(in: row, of: Self.crossOver, on: false, badge: "Not patched", size: nil)
        XCTAssertFalse(held.isEnabled, "the switch can be turned where Metal was not checked")
        XCTAssertTrue(
            shaderLine(in: row).staticTexts.showing(
                "Cuvee couldn't check macOS's Metal, so it can't raise the shader limit. Games work as before."
            ).exists, "it does not say why")
    }

    /// shaderLowSpace has 8 GB free: 10 GB warns and 5 GB does not, and
    /// either can be picked. Its CrossOver holds a size Cuvee never writes,
    /// so the switch reads on without one and its button writes one.
    func testLittleFreeSpaceWarnsAndASizeCuveeNeverWritesIsPartlyPatched() throws {
        let app = try launchListed(["--sample=shaderLowSpace"], runners: Self.shaderRunners)
        var row = try openRow(of: Self.preview, in: app)
        let toggle = try expectShaders(in: row, of: Self.preview, on: false, badge: "Not patched", size: nil)
        let warning = row.descendants(matching: .any).identified(AccessibilityID.shaderCacheWarning)
        XCTAssertFalse(warning.exists, "it warns of space while off")
        clickInView(toggle, in: app)
        XCTAssertTrue(
            warning.staticTexts.showing("Only 8 GB is free on this disk. One game could fill it.")
                .waitForExistence(timeout: Self.timeout), "nothing warns of the space")
        pickShaderSize("5 GB", in: row, app: app)
        XCTAssertTrue(warning.waitForNonExistence(timeout: Self.timeout), "5 GB of 8 GB still warns")
        pickShaderSize("20 GB", in: row, app: app)
        XCTAssertTrue(warning.waitForExistence(timeout: Self.timeout), "20 GB of 8 GB does not warn")
        XCTAssertTrue(
            shaderLine(in: row).staticTexts.showing("Queued to raise the limit from 1 GB to 20 GB.").exists,
            "the size that warns is not queued")

        row = try openRow(of: Self.crossOver, in: app)
        try expectShaders(in: row, of: Self.crossOver, on: true, badge: "Partly patched", size: nil)
        clickInView(update("Finish", Self.shaderCache, in: row), in: app)
        XCTAssertTrue(
            shaderLine(in: row).staticTexts.showing("Queued to set the limit to 10 GB.")
                .waitForExistence(timeout: Self.timeout))
    }

    /// Yaagl has no Fixes and features row, so none of its switches either.
    func testYaaglHasNoneOfTheSwitches() throws {
        let app = try launchListed(["--sample=twoCrossOvers"], runners: Self.twoCrossOversRunners)
        app.buttons.labeled("Yaagl OS").click()
        XCTAssertTrue(
            rowSwitch(AccessibilityID.identitySwitch, in: app).waitForExistence(timeout: Self.timeout))
        for item in Self.all {
            XCTAssertFalse(app.descendants(matching: .any).identified(item.toggle).exists, "Yaagl has \(item.name)")
        }
    }

    private func shaderLine(in row: XCUIElement) -> XCUIElement {
        row.descendants(matching: .any).identified(Self.shaderCache.line)
    }

    private func shaderBadge(in row: XCUIElement) -> String? {
        row.descendants(matching: .any).identified(Self.shaderCache.badge).value as? String
    }

    private func shaderSize(in row: XCUIElement) -> XCUIElement {
        row.popUpButtons.identified(AccessibilityID.shaderCacheSize)
    }

    /// The switch and badge as `expect` checks them, and the size under it,
    /// nil for none shown.
    @discardableResult
    private func expectShaders(
        in row: XCUIElement, of runner: String, on: Bool, badge: String, size: String?, line: UInt = #line
    ) throws -> XCUIElement {
        let toggle = try expect(Self.shaderCache, in: row, of: runner, on: on, badge: badge, line: line)
        let picker = shaderSize(in: row)
        if let size {
            XCTAssertTrue(picker.exists, "no size while the switch is on", line: line)
            XCTAssertEqual(picker.value as? String, size, "\(runner)'s size", line: line)
        } else {
            XCTAssertFalse(picker.exists, "a size shows where there is none", line: line)
        }
        return toggle
    }

    private func pickShaderSize(_ size: String, in row: XCUIElement, app: XCUIApplication) {
        clickInView(shaderSize(in: row), in: app)
        app.menuItems[size].click()
    }

    // MARK: - Fix ray tracing crashes

    static let installGPTK = "Queue the newest Game Porting Toolkit 4 in the GPTK row to turn this on."

    /// rayTracingNeedsGptk: CrossOver Preview has no D3DMetal, and
    /// CrossOver's is too old for the fix. With no GPTK install queued,
    /// neither switch can be turned, and each line says why and what to
    /// queue.
    func testWithoutAD3DMetalThatTakesTheFixTheSwitchSaysWhatToInstall() throws {
        let app = try launchListed(["--sample=rayTracingNeedsGptk"], runners: [Self.crossOver, Self.preview])
        for (runner, why) in [
            (Self.preview, "This CrossOver has no D3DMetal, where the crash happens."),
            (Self.crossOver, "This CrossOver's D3DMetal is too old for this fix."),
        ] {
            let row = try openRow(of: runner, in: app)
            let held = try expect(Self.rayTracing, in: row, of: runner, on: false, badge: "Not patched")
            XCTAssertFalse(held.isEnabled, "\(runner)'s switch can be turned with no bottle to reach")
            let line = row.descendants(matching: .any).identified(Self.rayTracing.line)
            XCTAssertTrue(
                line.staticTexts.showing("\(why) \(Self.installGPTK)").waitForExistence(timeout: Self.timeout),
                "\(runner)'s held switch does not say why")
        }
    }

    /// rayTracingD3DMetalReplaced: on in CrossOver Preview when an older
    /// D3DMetal took its own's place. The switch still reads on, warns that
    /// it has no effect, and turns off.
    func testAFixThatReachesNoBottleAnyMoreSaysSoAndTurnsOff() throws {
        let app = try launchListed(["--sample=rayTracingD3DMetalReplaced"], runners: [Self.preview])
        let row = try openRow(of: Self.preview, in: app)
        let toggle = try expect(Self.rayTracing, in: row, of: Self.preview, on: true, badge: "Patched")
        let warning = row.descendants(matching: .any).identified(AccessibilityID.rayTracingWarning)
        XCTAssertTrue(
            warning.staticTexts.showing(
                "It has no effect now: this CrossOver's D3DMetal is too old for this fix. You can turn it off."
            ).waitForExistence(timeout: Self.timeout), "nothing says it has no effect")
        XCTAssertTrue(toggle.isEnabled, "it cannot be turned off")
        clickInView(toggle, in: app)
        let line = row.descendants(matching: .any).identified(Self.rayTracing.line)
        XCTAssertTrue(
            line.staticTexts.showing("Queued to stop fixing ray tracing crashes.")
                .waitForExistence(timeout: Self.timeout), "turning it off queues no line")
        XCTAssertEqual(toggle.value as? Int, 0, "the switch does not show its queued change")
    }

    /// frameGenerationNoRelease: both switches are on, but the library in
    /// front of D3DMetal finds no released Cuvee in the Applications folder.
    /// Each says so while it is on, and no longer once it is turned off.
    func testWhereTheD3DMetalLibraryDoesNothingBothSwitchesSayWhatItNeeds() throws {
        let app = try launchListed(["--sample=frameGenerationNoRelease"], runners: [Self.preview])
        let row = try openRow(of: Self.preview, in: app)
        for (item, identifier) in [
            (Self.rayTracing, AccessibilityID.rayTracingWarning),
            (Self.frameGeneration, AccessibilityID.frameGenerationWarning),
        ] {
            let toggle = try expect(item, in: row, of: Self.preview, on: true, badge: "Patched")
            let warning = row.descendants(matching: .any).identified(identifier)
            XCTAssertTrue(
                warning.staticTexts.showing(
                    "It has no effect with this development build alone. Put a released Cuvee.app in the "
                        + "Applications folder too, then start the game again."
                ).waitForExistence(timeout: Self.timeout), "\(item.name) does not say that it has no effect")
            clickInView(toggle, in: app)
            XCTAssertTrue(wait { !warning.exists }, "\(item.name) still warns once it is queued off")
        }
    }

    /// rayTracingIntelOnly: CrossOver Preview's arm64 ntdll.so has no room
    /// for the library. The switch reads on, a line names the Arm bottles
    /// left out, and it still turns. Other switches name theirs the same
    /// way, so the line is looked for by its words.
    func testArmBottlesLeftOutAreNamedWhileTheRayTracingSwitchStillTurns() throws {
        let app = try launchListed(["--sample=rayTracingIntelOnly"], runners: [Self.preview])
        let row = try openRow(of: Self.preview, in: app)
        let toggle = try expect(Self.rayTracing, in: row, of: Self.preview, on: true, badge: "Patched")
        XCTAssertTrue(toggle.isEnabled, "the Arm bottles left out hold the switch")
        XCTAssertTrue(
            row.staticTexts.showing(
                "Arm bottles don't get this fix. ntdll.so: not supported yet, left as shipped. "
                    + "It has no room for the library's load command."
            ).waitForExistence(timeout: Self.timeout), "no line names the Arm bottles")
        XCTAssertFalse(
            row.descendants(matching: .any).identified(AccessibilityID.rayTracingWarning).exists,
            "it warns though Intel bottles have the fix")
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

    /// Opens `runner`'s page and returns its Fixes and features row, after
    /// checking where the row and its title sit.
    private func openRow(of runner: String, in app: XCUIApplication, line: UInt = #line) throws -> XCUIElement {
        app.buttons.labeled(runner).click()
        let row = app.descendants(matching: .any).identified(AccessibilityID.fixesAndFeaturesRow)
        XCTAssertTrue(row.waitForExistence(timeout: Self.timeout), "no Fixes and features row", line: line)
        // Right below GPU identity and above Game Porting Toolkit, where
        // the runner has one, by where each starts on the page.
        let gpuIdentity = rowSwitch(AccessibilityID.identitySwitch, in: app)
        let gptk = rowSwitch(AccessibilityID.gptkSwitch, in: app)
        XCTAssertLessThan(gpuIdentity.frame.minY, row.frame.minY, "not below GPU identity", line: line)
        if gptk.exists {
            XCTAssertLessThan(row.frame.minY, gptk.frame.minY, "not above Game Porting Toolkit", line: line)
        }
        // Its title starts where GPU identity's switch does, as a peer of
        // that row rather than nested under it.
        let title = row.staticTexts.showing(Self.rowTitle)
        XCTAssertEqual(
            title.frame.minX, gpuIdentity.frame.minX, accuracy: Self.edgeSlack,
            "the Fixes and features title is not at the rows' left edge", line: line)
        return row
    }

    /// Checks `item`'s switch and badge in `row`, and that the switch sits
    /// below the title, in the column of the other rows' switches; returns
    /// the switch.
    @discardableResult
    private func expect(
        _ item: Switch, in row: XCUIElement, of runner: String, on: Bool, badge: String, line: UInt = #line
    ) throws -> XCUIElement {
        let toggle = row.descendants(matching: .any).identified(item.toggle)
        XCTAssertTrue(toggle.waitForExistence(timeout: Self.timeout), "\(item.name) is not in the row", line: line)
        let title = row.staticTexts.showing(Self.rowTitle)
        XCTAssertLessThan(title.frame.maxY, toggle.frame.minY + Self.edgeSlack, "not below the title", line: line)
        XCTAssertEqual(
            toggle.frame.minX, title.frame.minX, accuracy: Self.edgeSlack, "not in the rows' column", line: line)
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
