import CuveeBackend
import Foundation
import Testing

@testable import CuveeKit

// The real engine behind the app's protocol: first over a made-up world,
// then one bridge record at a time.

private func directory(_ path: String) -> URL {
    URL(filePath: path, directoryHint: .isDirectory)
}

/// Everything a job's stream sent, and the error it ended with, if any.
private func drain(
    _ stream: AsyncThrowingStream<JobEvent, any Error>
) async -> (events: [JobEvent], error: (any Error)?) {
    var events: [JobEvent] = []
    do {
        for try await event in stream { events.append(event) }
        return (events, nil)
    } catch {
        return (events, error)
    }
}

private func isFailure(_ error: any Error, containing text: String) -> Bool {
    guard case CuveeKit.EngineError.failed(let message) = error else { return false }
    return message.contains(text)
}

// MARK: - Over a made-up world

/// An engine without a D3DMetal library has none to say why it does nothing.
@Test func withoutALibraryNothingHoldsItsSwitchesBack() async throws {
    let world = try MadeUpWorld()
    #expect(await world.engine.libraryHold() == nil)
}

@Test func listingShowsTheWorldAsTheEngineReadIt() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    try world.addBottle("Games")

    let launcher = world.crossOver.appending(path: "Contents/SharedSupport/CrossOver/bin/wine")
    var runners = try await world.engine.listRunners()
    // The free space is the Mac's own, and differs from read to read.
    #expect(runners.first?.shaderCache?.freeBytes != nil)
    runners[0].shaderCache?.freeBytes = nil
    #expect(
        runners == [
            CuveeKit.Runner(
                kind: .crossover, name: "CrossOver", path: world.crossOver, version: "27.0.0.1",
                wineVersion: nil, wine: .missing,
                wineParts: [WinePart("winemac.so", .missing), WinePart("win32u.so", .missing)],
                gptk: .notApplicable, gptkFolders: [], dxmt: .absent, wineloader: .missing, launcherEnv: .missing,
                cpuFeatures: .missing, videoDecoder: .missing,
                videoDecoderParts: [
                    WinePart("winegstreamer.dll (x86_64)", .missing),
                    WinePart("WMV and WMA decoder", .original),
                    WinePart(
                        "bin/wine (WMV and WMA decoder)", .missing,
                        note: "Left as it is, as it was not found at \(launcher.path)."),
                ],
                shaderCache: CuveeKit.ShaderCache(state: .missing, intel: .absent, arm: .absent),
                rayTracing: CuveeKit.RayTracing(state: .missing, intel: .absent, arm: .absent),
                frameGeneration: CuveeKit.FrameGeneration(state: .missing, intel: .absent, arm: .absent),
                // Each switch reaches no bottle where its files are missing.
                switchReach: [
                    .wineloader: .nothing, .launcherEnv: .nothing, .cpuFeatures: .nothing, .videoDecoder: .nothing,
                    .shaderCache: .nothing, .rayTracing: .nothing, .frameGeneration: .nothing,
                ], blockers: [])
        ])

    let bottles = try await world.engine.listBottles()
    #expect(
        bottles == [
            CuveeKit.Bottle(
                name: "Games", path: world.bottle("Games"), runner: .crossover, backend: .d3dmetal,
                identity: .notSet, gptk: .unknown,
                mirrorParts: [
                    WinePart("Trusted root", .missing), WinePart("nvapi64.dll", .missing),
                    WinePart("nvngx.dll", .missing),
                ], dxmt: .unknown)
        ])
}

/// Below macOS 26 D3DMetal keeps DLSS off, which holds frame generation
/// whatever the runner has.
@Test func listingBelowMacOS26HoldsFrameGenerationForDLSS() async throws {
    let world = try MadeUpWorld(macOSMajor: 15)
    try world.addCrossOver()

    let runners = try await world.engine.listRunners()
    #expect(
        runners.map(\.frameGeneration) == [
            CuveeKit.FrameGeneration(
                state: .missing, intel: .absent, arm: .absent,
                dlssOff: "DLSS needs macOS 26; CrossOver keeps it off here.")
        ])
}

@Test func aFailedListingCarriesTheEnginesSentence() async throws {
    let world = try MadeUpWorld()
    try world.breakBottlesFolder()

    await #expect {
        try await world.engine.listBottles()
    } throws: { error in
        isFailure(error, containing: BackendEngine.path(of: world.bottles))
    }
}

@Test func aFolderThatIsNoRunnerCarriesTheEnginesSentence() async throws {
    let world = try MadeUpWorld()

    await #expect {
        try await world.engine.inspectRunner(at: world.home)
    } throws: { error in
        isFailure(error, containing: BackendEngine.path(of: world.home))
    }
}

@Test func aPickedRunnerOrBottleIsFoundWithOrWithoutATrailingSlash() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    try world.addBottle("Games")
    let plainRunner = URL(filePath: BackendEngine.path(of: world.crossOver), directoryHint: .notDirectory)
    let plainBottle = URL(filePath: BackendEngine.path(of: world.bottle("Games")), directoryHint: .notDirectory)

    for url in [world.crossOver, plainRunner] {
        #expect(try await world.engine.inspectRunner(at: url).path == world.crossOver)
    }
    for url in [world.bottle("Games"), plainBottle] {
        #expect(try await world.engine.inspectBottle(at: url).path == world.bottle("Games"))
    }
}

@Test func anApplyJobStreamsItsStepsAndOneOutcomePerTarget() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    try world.addBottle("Games")

    let (events, error) = await drain(
        world.engine.run(.applyWineIdentity(runner: world.crossOver, bottles: [world.bottle("Games")])))

    #expect(error == nil)
    #expect(events.first == .step("Patching Wine"))
    let finished: [(target: URL, outcome: Outcome)] = events.compactMap { event in
        guard case .finished(let target, let outcome) = event else { return nil }
        return (target, outcome)
    }
    #expect(finished.map(\.target) == [world.crossOver, world.bottle("Games")])
    // The bundle has no Wine, so nothing reports the identity and the engine
    // leaves the bottle alone, saying so.
    guard case .refused(let reason) = finished.last?.outcome else {
        Issue.record("the bottle was not left alone: \(String(describing: finished.last))")
        return
    }
    #expect(reason.hasPrefix("Left alone"))
}

@Test @MainActor func anApplyLogsEachFileOnce() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    try world.addBottle("Games")
    let model = AppModel(engine: world.offline, sessionStore: MemorySessionStore(), isSampleData: false)
    await model.refresh()

    model.setSelected(true, world.crossOver, in: .wine)
    await model.apply()

    for file in ["winemac.so", "win32u.so"] {
        #expect(model.log.filter { $0.text.contains(file) }.count == 1, "\(file) in \(model.log.map(\.text))")
    }
}

/// The engine logs what a job did to each bottle's settings, in its own
/// words; the window shows those lines once and adds none of its own.
@Test @MainActor func aBottlesChangeIsLoggedOnceInTheEnginesWords() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    try world.addBottleWithIdentity("Games")
    let model = AppModel(engine: world.offline, sessionStore: MemorySessionStore(), isSampleData: false)
    await model.refresh()
    #expect(model.bottles.map(\.identity) == [.set])

    // No Wine reports the identity, so restoring takes it out of the bottle.
    await model.restore(world.crossOver, in: .wine)

    let bottleLines = model.log.map(\.text).filter { $0.hasPrefix("Bottle Games") }
    #expect(
        bottleLines == ["Bottle Games: removed D3DM_DEVICE_ID, D3DM_DEVICE_DESCRIPTION"], "\(model.log.map(\.text))")
}

@Test func aRestoreJobRunsTheEnginesRestore() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    try world.addBottle("Games")

    let (events, error) = await drain(
        world.engine.run(.restoreWineIdentity(runner: world.crossOver, bottles: [world.bottle("Games")])))

    #expect(error == nil)
    #expect(events.first == .step("Restoring Wine"))
    #expect(
        events.filter { if case .finished = $0 { true } else { false } } == [
            .finished(target: world.crossOver, .unchanged), .finished(target: world.bottle("Games"), .unchanged),
        ])
}

@Test func aJobOnWhatIsNoRunnerEndsWithTheEnginesSentenceAndNoEvents() async throws {
    let world = try MadeUpWorld()
    try world.addBottle("Games")

    let (events, error) = await drain(
        world.engine.run(.restoreWineIdentity(runner: world.home, bottles: [world.bottle("Games")])))

    #expect(events.isEmpty)
    let failure = try #require(error)
    #expect(isFailure(failure, containing: BackendEngine.path(of: world.home)))
}

@Test func theEngineServesEverySection() throws {
    let world = try MadeUpWorld()
    #expect(world.engine.unavailableSections.isEmpty)
}

@Test @MainActor func everySectionIsOfferedAndAD3DMetalBottleSaysWhyDXMTSkipsIt() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    try world.addBottle("Games")
    let model = AppModel(engine: world.offline, sessionStore: MemorySessionStore(), isSampleData: false)

    await model.refresh()

    let bottle = try #require(model.bottles.first)
    for section in PatchSection.allCases { #expect(model.unavailableReason(section) == nil) }
    // The engine leaves a D3DMetal bottle out of DXMT; the row says why.
    #expect(model.eligibility(of: bottle, in: .dxmt) == .unavailable(AppModel.dxmtNotOnD3DMetal))
    #expect(!model.canRestore(bottle: bottle, in: .dxmt))
    // A refresh lists DXMT's builds now that they can be installed.
    #expect(model.dxmtBuilds.value == [])
}

@Test func yaaglIsListedAfterCrossOverWithItsBackendAndParts() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    try world.addYaagl()

    let runners = try await world.engine.listRunners()

    #expect(runners.map(\.kind) == [.crossover, .yaagl])
    let yaagl = try #require(runners.last)
    #expect(yaagl.path == world.yaagl)
    #expect(yaagl.renderBackend == .dxmt)
    #expect(yaagl.wineParts.map(\.label) == ["winemac.so", "win32u.so", "dxmt.conf", "NVIDIA mode"])
    #expect(runners.first?.renderBackend == nil)
}

/// The fear: a bottle reaching a Yaagl job, which the engine refuses as a
/// whole. With a CrossOver bottle on the Mac, applying and restoring Yaagl
/// still reach the engine and end with its outcome for the runner.
@Test @MainActor func yaaglJobsReachTheEngineWithoutTheBottlesOfCrossOver() async throws {
    let world = try MadeUpWorld()
    try world.addYaagl()
    try world.addBottle("Games")
    let model = AppModel(engine: world.offline, sessionStore: MemorySessionStore(), isSampleData: false)
    await model.refresh()
    #expect(model.bottles.map(\.path) == [world.bottle("Games")])

    model.setSelected(true, world.yaagl, in: .wine)
    await model.apply()
    await model.restore(world.yaagl, in: .wine)

    #expect(!model.log.contains { $0.text.contains("cannot be part of a job") })
    #expect(model.results[ResultKey(.wine, world.yaagl)] != nil)
    #expect(model.results[ResultKey(.wine, world.bottle("Games"))] == nil)
}

// MARK: - One bridge record at a time

private func report(_ summary: PatchSummary, files: [FileReport] = []) -> PatchReport {
    PatchReport(files: files, summary: summary)
}

@Test func yaaglComesBackAsARunnerWithItsUnsupportedWine() {
    let reason = "Wine 11.8 from Yaagl OS is a build Cuvee does not know."
    let runner = CuveeBackend.Runner(
        kind: .yaagl, name: "Yaagl OS", path: "/Library/Yaagl OS", version: nil, wineVersion: "11.8",
        wine: report(.unsupported(reason: reason)), card: nil, earlierCard: nil, gptk: [], dxmtPresent: false,
        armBottles: false, d3dmetalInArm: false,
        renderBackend: nil, wineloader: nil, launcherEnv: nil, cpuFeatures: nil, shaderCache: nil, rayTracing: nil,
        videoDecoder: nil,
        blockers: [])

    #expect(
        BackendEngine.runner(runner)
            == CuveeKit.Runner(
                kind: .yaagl, name: "Yaagl OS", path: directory("/Library/Yaagl OS"), version: nil,
                wineVersion: "11.8", wine: .unsupported(reason: reason), gptk: .notApplicable, gptkFolders: [],
                dxmt: .absent, blockers: []))
}

@Test func theCardAnEarlierToolsIdentityNamesComesAcross() {
    let runner = CuveeBackend.Runner(
        kind: .crossOver, name: "CrossOver", path: "/Apps/CrossOver.app", version: "27.0.0.1", wineVersion: "11.0",
        wine: report(.patchedEarlierIdentity), card: nil, earlierCard: .rtx5090, gptk: [], dxmtPresent: false,
        armBottles: false, d3dmetalInArm: false,
        renderBackend: nil, wineloader: nil, launcherEnv: nil, cpuFeatures: nil, shaderCache: nil, rayTracing: nil,
        videoDecoder: nil,
        blockers: [])
    let mapped = BackendEngine.runner(runner)
    #expect(mapped.wine == .patchedEarlierIdentity)
    #expect(mapped.earlierCard == .rtx5090)
    #expect(mapped.card == nil)
}

@Test func gptkFoldersDXMTAndBlockersComeAcrossAsFound() {
    let blockers: [CuveeBackend.Blocker] = [
        .init(kind: .running, path: "/Apps/CrossOver.app", message: "CrossOver is running. Quit it and try again."),
        .init(kind: .cannotCheckRunning, path: "/Apps/CrossOver.app", message: "Could not check CrossOver."),
        .init(kind: .awaitingFirstLaunch, path: "/Apps/CrossOver.app", message: "Open CrossOver once first."),
        .init(kind: .notWritable, path: "/Apps/CrossOver.app/winemac.so", message: "winemac.so is not writable."),
        .init(kind: .notEnoughSpace, path: "/Apps/CrossOver.app", message: "The disk needs 3 GB free."),
    ]
    let runner = CuveeBackend.Runner(
        kind: .crossOver, name: "CrossOver", path: "/Apps/CrossOver.app", version: "27.0.0.1", wineVersion: "11.0",
        wine: report(.patched),
        card: nil, earlierCard: nil,
        gptk: [
            GptkFolder(
                dir: "/Apps/CrossOver.app/lib/apple_gptk", d3dmetalVersion: "4.0", identity: report(.original),
                card: nil,
                kind: .current, source: .codeWeavers, originalKept: false, dlls: [], servesArm: false,
                crossArchitecture: nil),
            GptkFolder(
                dir: "/Apps/CrossOver.app/lib/apple_gptk3", d3dmetalVersion: nil, identity: report(.missing), card: nil,
                kind: .fallback, source: .unrecognised(reason: "no D3DMetal"), originalKept: false, dlls: [],
                servesArm: false, crossArchitecture: nil),
        ],
        dxmtPresent: true, armBottles: false, d3dmetalInArm: false, renderBackend: nil, wineloader: nil,
        launcherEnv: nil, cpuFeatures: nil, shaderCache: nil, rayTracing: nil, videoDecoder: nil, blockers: blockers)

    let dxmt = DxmtView(
        dir: "/Apps/CrossOver.app/lib/dxmt", source: .vendor, nvapi: .asShipped(why: "not patched yet"), d3d12: false,
        originalKept: false, arm64: nil, dlls: [])
    let mapped = BackendEngine.runner(runner, dxmt: .success(dxmt))

    #expect(mapped.wine == .patched)
    #expect(mapped.gptk == .stock(version: "4.0"))
    #expect(mapped.gptkOriginalKept == false)
    #expect(
        mapped.gptkFolders == [
            GPTKFolder(name: "apple_gptk", version: "4.0", identity: .original),
            GPTKFolder(name: "apple_gptk3", version: nil, identity: .missing),
        ])
    #expect(mapped.dxmt == .stock(version: nil))
    #expect(mapped.dxmtNotes == ["Its NVAPI is as DXMT ships it: not patched yet"])
    #expect(!mapped.dxmtHasD3D12)
    var withD3D12 = dxmt
    withD3D12.d3d12 = true
    #expect(BackendEngine.runner(runner, dxmt: .success(withD3D12)).dxmtHasD3D12)
    #expect(
        mapped.blockers == [
            CuveeKit.Blocker(.running, blockers[0].message),
            CuveeKit.Blocker(.cannotCheckRunning, blockers[1].message),
            CuveeKit.Blocker(.awaitingFirstLaunch, blockers[2].message),
            CuveeKit.Blocker(.notWritable, blockers[3].message),
            CuveeKit.Blocker(.notEnoughSpace, blockers[4].message),
        ])
}

@Test func aBottleKeepsItsFamilyBackendAndIdentity() {
    let bottle = CuveeBackend.Bottle(
        path: "/Bottles/Games", name: "Games", backend: .dxmt, nvidiaExtension: true, nvidiaExtensionAdded: true,
        ownFrameGeneration: true, ownFramePacing: false, identity: .ownValues(keys: ["dxgi.customDeviceId"]), card: nil,
        identityRestorable: true, family: .yaagl, arch: .intel,
        trustsCuveeCa: .missing,
        mirroredDlls: [], restorable: [], dxmtCard: nil, unreadable: nil)

    #expect(
        BackendEngine.bottle(bottle)
            == CuveeKit.Bottle(
                name: "Games", path: directory("/Bottles/Games"), runner: .yaagl, backend: .dxmt,
                identity: .ownValues(keys: ["dxgi.customDeviceId"]), identityRestorable: true, gptk: .unknown,
                mirrorParts: [WinePart("Trusted root", .missing)], dxmt: .unknown, nvidiaExtension: true,
                nvidiaExtensionAdded: true, ownFrameGeneration: true, ownFramePacing: false))
}

@Test func aBottleWhoseSettingsCannotBeReadKeepsTheReason() {
    let reason = "could not read or write /Bottles/Broken/cxbottle.conf: Is a directory (os error 21)"
    let bottle = CuveeBackend.Bottle(
        path: "/Bottles/Broken", name: "Broken", backend: .unset, nvidiaExtension: false,
        nvidiaExtensionAdded: false, ownFrameGeneration: nil, ownFramePacing: nil,
        identity: .notApplicable(reason: reason), card: nil, identityRestorable: false, family: .crossOver,
        arch: .intel,
        trustsCuveeCa: .missing, mirroredDlls: [], restorable: [], dxmtCard: nil, unreadable: reason)

    #expect(BackendEngine.bottle(bottle).unreadable == reason)
}

@Test func aBottlesMirroredDLLsComeAcrossTrustedRootFirstWithWhoseCopyEachIs() {
    func dll(_ label: String, before: FileState, after: FileState) -> FileReport {
        FileReport(
            label: label, path: "/Bottles/Games/drive_c/windows/system32/\(label)", before: before, after: after,
            outcome: .unchanged)
    }
    let bottle = CuveeBackend.Bottle(
        path: "/Bottles/Games", name: "Games", backend: .d3dMetal, nvidiaExtension: false, nvidiaExtensionAdded: false,
        ownFrameGeneration: nil, ownFramePacing: nil, identity: .set, card: nil, identityRestorable: true,
        family: .crossOver, arch: .intel,
        trustsCuveeCa: .patched,
        mirroredDlls: [
            MirroredDll(
                file: dll("nvapi64.dll", before: .patched, after: .reverted), copier: .gptk, crossoverPutBack: true),
            MirroredDll(
                file: dll("nvngx.dll", before: .original, after: .patched), copier: .dxmt, crossoverPutBack: false),
        ], restorable: [.dxmt, .gptk], dxmtCard: .rtx4080, unreadable: nil)

    let shown = BackendEngine.bottle(bottle)
    #expect(
        shown.mirrorParts == [
            WinePart("Trusted root", .patched),
            WinePart("nvapi64.dll", .reverted, copier: .gptk, crossOverPutBack: true),
            WinePart("nvngx.dll", .patched, copier: .dxmt),
        ])
    #expect(shown.restorable == [.gptk, .dxmt])
    #expect(BackendEngine.bottle(bottle).dxmtCard == .rtx4080)
}

@Test(arguments: [
    (PatchSummary.original, PatchState.original),
    (.patched, .patched),
    (.patchedUnsigned, .patchedUnsigned),
    (.patchedEarlierIdentity, .patchedEarlierIdentity),
    (.partlyPatched, .partlyPatched),
    (.unsupported(reason: "unknown build"), .unsupported(reason: "unknown build")),
    (.missing, .missing),
])
func everySummaryHasItsState(_ summary: PatchSummary, _ state: PatchState) {
    #expect(BackendEngine.state(summary) == state)
}

@Test(arguments: [
    (TargetOutcome.done, Outcome.done),
    (.unchanged, .unchanged),
    (.partlyDone(reason: "win32u.so was left alone"), .partlyDone("win32u.so was left alone")),
    (.refused(reason: "Left alone"), .refused("Left alone")),
    (.failed(reason: "codesign failed"), .failed("codesign failed")),
    (.cancelled(reason: "Cancelled before DXMT went in"), .cancelled),
])
func everyTargetOutcomeHasItsOutcome(_ outcome: TargetOutcome, _ expected: Outcome) {
    #expect(BackendEngine.outcome(outcome) == expected)
}

@Test(arguments: [
    (CuveeBackend.Backend.d3dMetal, GraphicsBackend.d3dmetal),
    (.dxmt, .dxmt),
    (.other(name: "wined3d"), .other("wined3d")),
    (.unset, .unset),
])
func everyBackendHasItsBackend(_ backend: CuveeBackend.Backend, _ expected: GraphicsBackend) {
    #expect(BackendEngine.backend(backend) == expected)
}

/// The backends CrossOver knows read by their names; any other by the key
/// the bottle writes.
@Test(arguments: [
    (GraphicsBackend.d3dmetal, "D3DMetal"),
    (.dxmt, "DXMT"),
    (.other("dxvk"), "DXVK"),
    (.other("wined3d"), "WineD3D"),
    (.other("made-up"), "made-up"),
    (.unset, "No backend set"),
])
func everyBackendReadsByItsName(_ backend: GraphicsBackend, _ title: String) {
    #expect(backend.title == title)
}

@Test(arguments: [
    (CuveeBackend.BottleIdentity.set, CuveeKit.BottleIdentity.set),
    (.ownValues(keys: ["D3DM_DEVICE_ID"]), .ownValues(keys: ["D3DM_DEVICE_ID"])),
    (.partial(missing: ["D3DM_DEVICE_DESCRIPTION"]), .partial(missing: ["D3DM_DEVICE_DESCRIPTION"])),
    (.notSet, .notSet),
    (
        .notApplicable(reason: "DXMT without its NVIDIA extension"),
        .notApplicable(reason: "DXMT without its NVIDIA extension")
    ),
])
func everyBottleIdentityHasItsIdentity(_ identity: CuveeBackend.BottleIdentity, _ expected: CuveeKit.BottleIdentity) {
    #expect(BackendEngine.identity(identity) == expected)
}

@Test(arguments: [
    CuveeBackend.EngineError.NotRunner(path: "/A", message: "/A is not a runner."),
    .NotSupported(path: "/Library/Yaagl OS", message: "Cuvee cannot patch Yaagl OS yet."),
    .NotBottle(path: "/B", message: "/B is not a bottle."),
    .NoBottles(
        path: "/B", runner: "/Library/Yaagl OS",
        message: "/B cannot be part of a job on /Library/Yaagl OS, which runs its games in its own prefix"),
    .Blocked(blockers: [], message: "CrossOver is running."),
    .NothingNamed(message: "Nothing was named to work on. Pick a CrossOver and try again."),
    .Failed(message: "could not read or write /C: denied"),
])
func everyEngineErrorKeepsItsSentence(_ error: CuveeBackend.EngineError) {
    let message: String =
        switch error {
        case .NotRunner(_, let message), .NotSupported(_, let message), .NotBottle(_, let message),
            .NoBottles(_, _, let message), .Blocked(_, let message), .NothingNamed(let message),
            .Failed(let message):
            message
        // Not among the arguments: the window acts on each, so each has its
        // own case below.
        case .AppleSignInNeeded, .GptkNotEntitled, .NoGptkListed, .Cancelled, .GptkLicenceNotAgreed,
            .GptkLicenceUnreadable:
            ""
        }
    #expect(BackendEngine.translate(error) == .failed(message))
}

@Test(arguments: [
    (
        CuveeBackend.EngineError.AppleSignInNeeded(message: "Apple asks to sign in again."),
        CuveeKit.EngineError.appleSessionExpired("Apple asks to sign in again.")
    ),
    (
        .GptkNotEntitled(message: "This Apple ID may not download Apple's Game Porting Toolkit."),
        .gptkNotEntitled("This Apple ID may not download Apple's Game Porting Toolkit.")
    ),
    (
        .NoGptkListed(message: "Apple lists no Game Porting Toolkit to download."),
        .noGPTKListed("Apple lists no Game Porting Toolkit to download.")
    ),
    (
        .Cancelled(message: "The install was cancelled before anything changed."),
        .cancelled("The install was cancelled before anything changed.")
    ),
    (
        .GptkLicenceNotAgreed(version: "4.0", message: "GPTK 4.0 was not installed."),
        .gptkLicenceNotAgreed("GPTK 4.0 was not installed.")
    ),
    (
        .GptkLicenceUnreadable(message: "GPTK.dmg: its text is not RTF."),
        .gptkLicenceUnreadable("GPTK.dmg: its text is not RTF.")
    ),
])
func everyErrorTheWindowActsOnKeepsItsCaseAndSentence(
    _ error: CuveeBackend.EngineError, _ expected: CuveeKit.EngineError
) {
    #expect(BackendEngine.translate(error) == expected)
}

/// A job macOS stopped for want of App Management keeps its own case, so
/// the window can send the user to the pane; any other blocker stays a
/// plain failure.
@Test func aJobStoppedForAppManagementSaysSo() {
    let message = "Cuvee needs App Management to change CrossOver."
    let blocker = CuveeBackend.Blocker(kind: .needsAppManagement, path: "/Applications/CrossOver.app", message: message)
    #expect(
        BackendEngine.translate(CuveeBackend.EngineError.Blocked(blockers: [blocker], message: message))
            == .needsAppManagement(message))
    let running = CuveeBackend.Blocker(kind: .running, path: "/Applications/CrossOver.app", message: "running")
    #expect(
        BackendEngine.translate(CuveeBackend.EngineError.Blocked(blockers: [running], message: "running"))
            == .failed("running"))
}

@Test func anAppManagementBlockerKeepsItsKind() {
    let blocker = CuveeBackend.Blocker(kind: .needsAppManagement, path: "/Applications/CrossOver.app", message: "m")
    #expect(BackendEngine.blocker(blocker) == Blocker(.needsAppManagement, "m"))
}

@Test func anAppErrorPassesThroughUnchanged() {
    #expect(BackendEngine.translate(CuveeKit.EngineError.notImplemented("x")) == .notImplemented("x"))
}

@Test func pathsReachTheBridgeWithoutATrailingSlash() {
    #expect(BackendEngine.path(of: directory("/Apps/CrossOver.app")) == "/Apps/CrossOver.app")
    #expect(
        BackendEngine.path(of: URL(filePath: "/Apps/CrossOver.app", directoryHint: .notDirectory))
            == "/Apps/CrossOver.app")
    #expect(BackendEngine.path(of: directory("/")) == "/")
    #expect(BackendEngine.url(of: "/Apps/CrossOver.app") == directory("/Apps/CrossOver.app"))
}

@Test func aYaaglRunnerBringsItsPartsAsTheyAreNowAndItsBackend() {
    func file(_ label: String, before: FileState, after: FileState) -> FileReport {
        FileReport(label: label, path: "/Library/Yaagl OS/\(label)", before: before, after: after, outcome: .unchanged)
    }
    let runner = CuveeBackend.Runner(
        kind: .yaagl, name: "Yaagl OS", path: "/Library/Yaagl OS", version: nil, wineVersion: "11.8",
        wine: report(
            .patched,
            files: [
                file("winemac.so", before: .original, after: .patched),
                file("dxmt.conf", before: .missing, after: .ownValues(keys: ["dxgi.customDeviceDesc"])),
            ]),
        card: nil, earlierCard: nil, gptk: [], dxmtPresent: true, armBottles: false, d3dmetalInArm: false,
        renderBackend: .other(name: "wined3d"),
        wineloader: nil, launcherEnv: nil, cpuFeatures: nil, shaderCache: nil, rayTracing: nil, videoDecoder: nil,
        blockers: [])

    let mapped = BackendEngine.runner(runner)

    #expect(
        mapped.wineParts == [
            WinePart("winemac.so", .patched), WinePart("dxmt.conf", .ownValues(keys: ["dxgi.customDeviceDesc"])),
        ])
    #expect(mapped.renderBackend == .other("wined3d"))
}

@Test(arguments: [
    (FileState.missing, WinePart.State.missing),
    (.original, .original),
    (.patched, .patched),
    (.patchedUnsigned, .patchedUnsigned),
    (.patchedEarlierIdentity, .patchedEarlierIdentity),
    (.partlyPatched, .partlyPatched),
    (.unrecognised(reason: "unknown bytes", site: nil), .unrecognised(reason: "unknown bytes")),
    (.ownValues(keys: ["DXMT_ENABLE_NVEXT"]), .ownValues(keys: ["DXMT_ENABLE_NVEXT"])),
    (.reverted, .reverted),
])
func everyFileStateHasItsPartState(_ state: FileState, _ expected: WinePart.State) {
    #expect(BackendEngine.part(state) == expected)
}

// MARK: - GPTK through the real engine, never as far as Apple

/// A session as the sign-in sheet keeps one; the values are made up. The
/// account cookie's date has a fraction of a second, which the bridge drops.
private let madeUpSession = AppleSession(
    cookies: [
        SessionCookie(
            name: "myacinfo", value: "made-up-session", domain: ".apple.com",
            expires: Date(timeIntervalSince1970: 1_900_000_000.75)),
        SessionCookie(
            name: "DSESSIONID", value: "made-up-id", domain: "developer.apple.com", path: "/services-account"),
    ],
    signedInAt: .now)

/// The same cookies as the engine's jar hands them back.
private let madeUpReturned = [
    ReturnedCookie(
        name: "myacinfo", value: "made-up-session", domain: "apple.com",
        expires: Date(timeIntervalSince1970: 1_900_000_000)),
    ReturnedCookie(
        name: "DSESSIONID", value: "made-up-id", domain: "developer.apple.com", path: "/services-account",
        expires: nil),
]

/// A release as the engine lists one; the path is made up.
private let madeUpRelease = GptkRelease(
    name: "Evaluation environment for Windows games 4.0 beta 3", version: "4.0 beta 3",
    date: ListingDate(year: 2026, month: 10, day: 7, hour: 18, minute: 5),
    remotePath: "/Developer_Tools/made_up/made_up.dmg")

private let madeUpVersion = BackendEngine.version(madeUpRelease)

/// A key store that fails: the engine loads the key after it checks for a
/// cancel and before it asks Apple for anything, so a job that gets past
/// the cancel stops there instead of downloading.
private let lockedKeychain = "The Keychain is locked."

@Test func aGPTKInstallCancelledBeforeItStartsEndsCancelledAndHandsTheCookiesBack() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    let cancellation = Cancellation()
    cancellation.cancel()

    let job = Job.installGPTK(version: madeUpVersion, session: madeUpSession, runners: [world.crossOver], bottles: [])
    let (events, error) = await drain(
        world.engine(keys: MemoryKeys(failure: lockedKeychain)).run(job, cancellation: cancellation))

    let ended = try #require(error as? CuveeKit.EngineError)
    guard case .cancelled = ended else {
        Issue.record("expected a cancel, got \(ended)")
        return
    }
    #expect(events == [.cookies(madeUpReturned)])
}

@Test func aGPTKFetchCancelledBeforeItStartsEndsCancelledAndHandsTheCookiesBack() async throws {
    let world = try MadeUpWorld()
    let cancellation = Cancellation()
    cancellation.cancel()

    let (events, error) = await drain(
        world.engine(keys: MemoryKeys(failure: lockedKeychain)).fetchGPTK(
            madeUpVersion, session: madeUpSession, cancellation: cancellation))

    let ended = try #require(error as? CuveeKit.EngineError)
    guard case .cancelled = ended else {
        Issue.record("expected a cancel, got \(ended)")
        return
    }
    #expect(events == [.cookies(madeUpReturned)])
}

@Test func aGPTKInstallTheEngineStopsHandsTheCookiesBack() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    try world.addBottle("Games")

    let job = Job.installGPTK(
        version: madeUpVersion, session: madeUpSession, runners: [world.crossOver], bottles: [world.bottle("Games")],
        source: world.crossOver)
    let (events, error) = await drain(world.engine(keys: MemoryKeys(failure: lockedKeychain)).run(job))

    #expect(isFailure(try #require(error), containing: lockedKeychain))
    // The sample says the same while it would wait on the Keychain.
    #expect(events == [.step(Sample.keychainStep), .cookies(madeUpReturned)])
}

/// The engine's sentence for a job that names nothing it can work from.
private let nothingNamed = "Nothing was named to work on."

/// Bottles alone go to the engine with no version and no session; while
/// the CrossOver named holds no Cuvee's GPTK it leaves them as they were,
/// in the words the sample uses too.
@Test func aGPTKInstallOnBottlesAloneWithoutCuveesGPTKSaysToInstallItFirst() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    try world.addBottle("Games")

    let job = Job.installGPTK(
        version: nil, session: nil, runners: [], bottles: [world.bottle("Games")], source: world.crossOver)
    let (events, error) = await drain(world.engine(keys: MemoryKeys(failure: lockedKeychain)).run(job))

    // Bottles alone need neither the Keychain nor a download.
    #expect(error == nil)
    #expect(!events.contains(.step(Sample.keychainStep)))
    #expect(events.contains(.finished(target: world.bottle("Games"), .refused("Install GPTK into CrossOver first."))))
}

/// GPTK bottles copy from the CrossOver named for them, so a job that
/// names none is refused before the engine, in either form.
@Test func aGPTKJobWithBottlesAndNoCrossOverToCopyFromIsRefusedBeforeTheEngine() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    try world.addBottle("Games")

    for job in [
        Job.installGPTK(version: nil, session: nil, runners: [], bottles: [world.bottle("Games")]),
        .installGPTK(
            version: madeUpVersion, session: madeUpSession, runners: [world.crossOver],
            bottles: [world.bottle("Games")]),
    ] {
        let (events, error) = await drain(world.engine.run(job))
        #expect(error as? CuveeKit.EngineError == .failed(BackendEngine.noGPTKSource))
        #expect(events.isEmpty)
    }
}

/// A CrossOver's GPTK downloads from Apple, so a job for one without a
/// session asks for a sign-in before the engine is called.
@Test func aGPTKInstallOnACrossOverWithoutASessionAsksForASignIn() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()

    let job = Job.installGPTK(version: madeUpVersion, session: nil, runners: [world.crossOver], bottles: [])
    let (events, error) = await drain(world.engine.run(job))

    #expect(error as? CuveeKit.EngineError == .appleSessionExpired(AppModel.signInForGPTK))
    #expect(events.isEmpty)
}

@Test func aGPTKRestoreThatNamesNothingIsRefusedByTheEngine() async throws {
    let world = try MadeUpWorld()

    let (events, error) = await drain(world.engine.run(.restoreGPTK(runners: [], bottles: [])))

    #expect(isFailure(try #require(error), containing: nothingNamed))
    #expect(events.isEmpty)
}

/// The targets a job's events finished, in order.
private func finished(_ events: [JobEvent]) -> [URL] {
    events.compactMap { event in
        if case .finished(let target, _) = event { target } else { nil }
    }
}

@Test func aGPTKRestoreRunsTheEnginesRestoreOnEachCrossOverThenEachBottle() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    try world.addBottle("Games")

    let (events, error) = await drain(
        world.engine.run(.restoreGPTK(runners: [world.crossOver], bottles: [world.bottle("Games")])))

    #expect(error == nil)
    #expect(finished(events) == [world.crossOver, world.bottle("Games")])
    #expect(events.contains(.step("Putting back CrossOver's own GPTK in CrossOver")))
}

@Test func aGPTKRestoreCleansABottleWhoseCrossOverIsGone() async throws {
    let world = try MadeUpWorld()
    try world.addBottle("Games")

    let (events, error) = await drain(world.engine.run(.restoreGPTK(runners: [], bottles: [world.bottle("Games")])))

    #expect(error == nil)
    #expect(finished(events) == [world.bottle("Games")])
}

@Test func aSessionTheEngineCannotSendAsksToSignInAgainWithoutCallingIt() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    let twice = AppleSession(
        cookies: madeUpSession.cookies + [SessionCookie(name: "myacinfo", value: "other", domain: "apple.com")],
        signedInAt: .now)

    let listing = await world.engine.listGPTKVersions(session: twice)
    guard case .failure(let failure) = listing.result else {
        Issue.record("expected the listing to fail")
        return
    }
    let refused = try #require(failure as? CuveeKit.EngineError)
    guard case .appleSessionExpired(let sentence) = refused else {
        Issue.record("expected a sign-in, got \(refused)")
        return
    }
    #expect(sentence.contains("two cookies of one name"))
    // A cookie's name can carry an id of the session; the sentence goes to the Log.
    #expect(!sentence.contains("myacinfo"))
    #expect(listing.cookies == nil)

    let job = Job.installGPTK(version: madeUpVersion, session: twice, runners: [world.crossOver], bottles: [])
    let (events, error) = await drain(world.engine.run(job))
    #expect(events.isEmpty)
    #expect(error as? CuveeKit.EngineError == refused)
}

@Test func aVersionTheEngineDidNotListIsRefusedBeforeTheEngine() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    var unlisted = madeUpVersion
    unlisted.published = nil

    let job = Job.installGPTK(version: unlisted, session: madeUpSession, runners: [world.crossOver], bottles: [])
    let (events, error) = await drain(world.engine.run(job))

    #expect(events.isEmpty)
    #expect(isFailure(try #require(error), containing: "4.0 beta 3 was not listed by the engine"))
}

@Test func aListedReleaseGoesBackToTheEngineExactlyAsListed() throws {
    #expect(madeUpVersion.id == madeUpRelease.remotePath)
    #expect(madeUpVersion.version == "4.0 beta 3")
    #expect(madeUpVersion.name == madeUpRelease.name)
    #expect(madeUpVersion.published == Date(timeIntervalSince1970: 1_791_396_300))
    #expect(try BackendEngine.release(of: madeUpVersion) == madeUpRelease)
}

@Test func cookiesCrossTheBridgeWithoutTheLeadingDotAndInWholeSeconds() throws {
    #expect(
        madeUpSession.cookies.map(BackendEngine.appleCookie) == [
            AppleCookie(
                name: "myacinfo", value: "made-up-session", domain: "apple.com", path: "/", expires: 1_900_000_000),
            AppleCookie(
                name: "DSESSIONID", value: "made-up-id", domain: "developer.apple.com", path: "/services-account",
                expires: nil),
        ])
    #expect(BackendEngine.returned(try BackendEngine.jar(madeUpSession)) == madeUpReturned)
}

private func folder(_ kind: GptkKind, _ source: GptkSource, kept: Bool = false) -> GptkFolder {
    GptkFolder(
        dir: "/Apps/CrossOver.app/lib/\(kind == .current ? "apple_gptk" : "apple_gptk3")", d3dmetalVersion: "4.0",
        identity: report(.original), card: nil, kind: kind, source: source, originalKept: kept, dlls: [],
        servesArm: false, crossArchitecture: nil)
}

@Test(arguments: [
    ([GptkFolder](), ComponentState.notApplicable),
    ([folder(.fallback, .codeWeavers)], .absent),
    ([folder(.current, .codeWeavers)], .stock(version: "4.0")),
    (
        [folder(.fallback, .codeWeavers), folder(.current, .cuvee(release: "4.0 beta 3"))],
        .installed(version: "4.0 beta 3")
    ),
    ([folder(.current, .earlierTool(stamp: "gptk-patch"))], .present(version: "4.0")),
    (
        [folder(.current, .unrecognised(reason: "D3DMetal is not Apple's"))],
        .unsupported(reason: "D3DMetal is not Apple's")
    ),
])
func gptkReadsAsTheFolderCrossOverUsesHoldsIt(_ folders: [GptkFolder], _ state: ComponentState) {
    #expect(BackendEngine.gptk(folders) == state)
}

@Test(arguments: [
    ([GptkFolder](), Bool?.none),
    ([folder(.fallback, .codeWeavers, kept: true)], nil),
    ([folder(.fallback, .codeWeavers, kept: true), folder(.current, .cuvee(release: "4.0 beta 3"))], false),
    ([folder(.current, .cuvee(release: "4.0 beta 3"), kept: true)], true),
])
func anOriginalCountsAsKeptForTheFolderCrossOverUses(_ folders: [GptkFolder], _ kept: Bool?) {
    let runner = CuveeBackend.Runner(
        kind: .crossOver, name: "CrossOver", path: "/Apps/CrossOver.app", version: "27.0.0.1", wineVersion: "11.0",
        wine: report(.original), card: nil, earlierCard: nil, gptk: folders, dxmtPresent: false, armBottles: false,
        d3dmetalInArm: false,
        renderBackend: nil,
        wineloader: nil, launcherEnv: nil, cpuFeatures: nil, shaderCache: nil, rayTracing: nil, videoDecoder: nil,
        blockers: [])
    #expect(BackendEngine.runner(runner).gptkOriginalKept == kept)
}

/// Every progress event a listener passed on for `reports`, in order.
private func progressPassedOn(_ reports: [(UInt64, UInt64?)]) async -> [DownloadProgress] {
    let (stream, continuation) = AsyncThrowingStream.makeStream(of: JobEvent.self, throwing: (any Error).self)
    let listener = StreamListener(continuation)
    for (done, total) in reports { listener.progress(done: done, total: total) }
    continuation.finish()
    return await drain(stream).events.compactMap { event in
        if case .progress(let progress) = event { progress } else { nil }
    }
}

@Test func downloadProgressIsPassedOnOncePerStepAndAtTheEnd() async {
    let step = StreamListener.progressStep
    let total: UInt64 = 3 * step
    let passed = await progressPassedOn([
        (0, total), (step - 1, total), (step, total), (step + 1, total), (2 * step + 1, total), (total, total),
    ])
    #expect(
        passed
            == [0, step, 2 * step + 1, total].map {
                DownloadProgress(received: Int64($0), total: Int64(total))
            })
}

@Test func aDownloadThatStartsOverIsPassedOnAtOnce() async {
    let step = StreamListener.progressStep
    let passed = await progressPassedOn([(5 * step, nil), (5 * step + 1, nil), (1, nil)])
    #expect(
        passed == [DownloadProgress(received: Int64(5 * step), total: nil), DownloadProgress(received: 1, total: nil)])
}

@Test func aKeychainFailureSaysWhatTheKeychainSaid() {
    let failure = KeychainSigningKeyStore.failure(errSecItemNotFound)
    guard case .Failed(let message) = failure else { return }
    #expect(message.hasPrefix("Keychain: "))
    #expect(message.hasSuffix("(\(errSecItemNotFound))"))
}

/// Serves one runner as the bridge reports it, and lists `madeUpVersion`.
private struct StampedEngine: PatchEngine {
    let runner: CuveeKit.Runner

    func listRunners() async throws -> [CuveeKit.Runner] { [runner] }
    func inspectRunner(at url: URL) async throws -> CuveeKit.Runner { runner }
    func listBottles() async throws -> [CuveeKit.Bottle] { [] }
    func inspectBottle(at url: URL) async throws -> CuveeKit.Bottle { throw CuveeKit.EngineError.failed("no bottles") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([madeUpVersion]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { AsyncThrowingStream { $0.finish() } }
}

@Test @MainActor func aRunnerStampedWithTheListedVersionAlreadyHasIt() async throws {
    let stamped = CuveeBackend.Runner(
        kind: .crossOver, name: "CrossOver", path: "/Apps/CrossOver.app", version: "27.0.0.1", wineVersion: "11.0",
        wine: report(.original), card: nil, earlierCard: nil,
        gptk: [folder(.current, .cuvee(release: "4.0 beta 3"), kept: true)],
        dxmtPresent: false, armBottles: false, d3dmetalInArm: false, renderBackend: nil, wineloader: nil,
        launcherEnv: nil, cpuFeatures: nil, shaderCache: nil, rayTracing: nil, videoDecoder: nil, blockers: [])
    let model = AppModel(
        engine: StampedEngine(runner: BackendEngine.runner(stamped)), sessionStore: MemorySessionStore(madeUpSession),
        termsStore: MemoryTermsStore(accepted: true), isSampleData: false)

    await model.refresh()

    let runner = try #require(model.runners.first)
    #expect(model.chosenGPTKVersion(for: runner) == madeUpVersion)
    #expect(
        model.eligibility(of: runner, in: .gptk)
            == .redo("Already has 4.0 beta 3. Ticking it installs it again from scratch."))
}

private func current(_ source: GptkSource, version: String?) -> GptkFolder {
    GptkFolder(
        dir: "/Apps/CrossOver.app/lib/apple_gptk", d3dmetalVersion: version, identity: report(.original), card: nil,
        kind: .current, source: source, originalKept: false, dlls: [], servesArm: false, crossArchitecture: nil)
}

@Test func crossOversOwnD3DMetalShipsInApplesForm() {
    #expect(BackendEngine.gptk([current(.codeWeavers, version: "4.0b3")]) == .stock(version: "4.0 beta 3"))
}

@Test func anEarlierToolsD3DMetalIsPresentInApplesForm() {
    #expect(
        BackendEngine.gptk([current(.earlierTool(stamp: "gptk-patch"), version: "4.0b3")])
            == .present(version: "4.0 beta 3"))
}

@Test func aGPTKFolderNamesItsD3DMetalInApplesForm() {
    let runner = CuveeBackend.Runner(
        kind: .crossOver, name: "CrossOver", path: "/Apps/CrossOver.app", version: "26.3.0", wineVersion: "11.0",
        wine: report(.original), card: nil, earlierCard: nil, gptk: [current(.codeWeavers, version: "4.0b3")],
        dxmtPresent: false, armBottles: false, d3dmetalInArm: false, renderBackend: nil, wineloader: nil,
        launcherEnv: nil, cpuFeatures: nil, shaderCache: nil, rayTracing: nil, videoDecoder: nil, blockers: [])
    #expect(BackendEngine.runner(runner).gptkFolders.map(\.version) == ["4.0 beta 3"])
}

@Test(arguments: [
    (PatchSummary.patched, PatchState.patched),
    (.partlyPatched, .partlyPatched),
    (.patchedUnsigned, .patchedUnsigned),
    (.original, .original),
])
func theWineloaderStateComesAcrossAsTheEngineSummedItUp(_ summary: PatchSummary, _ state: PatchState) {
    let runner = CuveeBackend.Runner(
        kind: .crossOver, name: "CrossOver", path: "/Apps/CrossOver.app", version: "26.3.0.1", wineVersion: "11.0",
        wine: report(.original), card: nil, earlierCard: nil, gptk: [], dxmtPresent: false, armBottles: false,
        d3dmetalInArm: false,
        renderBackend: nil,
        wineloader: report(summary), launcherEnv: nil, cpuFeatures: nil, shaderCache: nil, rayTracing: nil,
        videoDecoder: nil,
        blockers: [])
    #expect(BackendEngine.runner(runner).wineloader == state)
}

@Test(arguments: [
    (PatchSummary.patched, PatchState.patched),
    (.partlyPatched, .partlyPatched),
    (.original, .original),
])
func theLauncherVariablesStateComesAcrossAsTheEngineSummedItUp(_ summary: PatchSummary, _ state: PatchState) {
    let runner = CuveeBackend.Runner(
        kind: .crossOver, name: "CrossOver", path: "/Apps/CrossOver.app", version: "26.3.0.1", wineVersion: "11.0",
        wine: report(.original), card: nil, earlierCard: nil, gptk: [], dxmtPresent: false, armBottles: false,
        d3dmetalInArm: false,
        renderBackend: nil,
        wineloader: report(.original), launcherEnv: report(summary), cpuFeatures: nil, shaderCache: nil,
        rayTracing: nil,
        videoDecoder: nil, blockers: [])
    #expect(BackendEngine.runner(runner).launcherEnv == state)
    #expect(BackendEngine.runner(runner).wineloader == .original)
}

@Test(arguments: [(true, "Hiding WINELOADER from games"), (false, "Putting WINELOADER back")])
func theWineloaderJobReachesTheEngineAsQueued(_ hidden: Bool, _ step: String) async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    let (events, error) = await drain(world.engine.run(.setWineloaderHidden(runner: world.crossOver, hidden: hidden)))
    #expect(error == nil)
    #expect(events.first == .step(step))
    #expect(events.contains { if case .finished(world.crossOver, _) = $0 { true } else { false } })
}

@Test(arguments: [
    (true, "Starting launcher apps with the bottle's variables"),
    (false, "Starting launcher apps as CrossOver ships"),
])
func theLauncherVariablesJobReachesTheEngineAsQueued(_ on: Bool, _ step: String) async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    let (events, error) = await drain(world.engine.run(.setLauncherEnv(runner: world.crossOver, on: on)))
    #expect(error == nil)
    #expect(events.first == .step(step))
    #expect(events.contains { if case .finished(world.crossOver, _) = $0 { true } else { false } })
}

@Test(arguments: [
    (GptkSource.codeWeavers, CrossArchitecture.Source.crossOver),
    (.cuvee(release: "4.0 beta 4"), .cuvee(release: "4.0 beta 4")),
    (.earlierTool(stamp: "4.0 beta 4"), .other),
    (.unrecognised(reason: "it holds no Windows DLLs in wine"), .other),
])
func crossOversCrossArchitectureFolderComesAcrossWithTheCurrentGPTKFolder(
    source: GptkSource, expected: CrossArchitecture.Source
) {
    let cross = CuveeBackend.CrossArchitectureFolder(
        dir: "/Apps/CrossOver.app/lib/apple_crossarchitecture", source: source, originalKept: true)
    var gptk = folder(.current, .codeWeavers)
    gptk.crossArchitecture = cross
    let runner = CuveeBackend.Runner(
        kind: .crossOver, name: "CrossOver", path: "/Apps/CrossOver.app", version: "27.0.0.1", wineVersion: nil,
        wine: report(.original), card: nil, earlierCard: nil, gptk: [folder(.fallback, .codeWeavers), gptk],
        dxmtPresent: false, armBottles: true, d3dmetalInArm: false, renderBackend: nil, wineloader: nil,
        launcherEnv: nil, cpuFeatures: nil, shaderCache: nil, rayTracing: nil, videoDecoder: nil, blockers: [])
    #expect(
        BackendEngine.runner(runner).gptkCrossArchitecture
            == CrossArchitecture(source: expected, originalKept: true))
    var none = runner
    none.gptk = [folder(.current, .codeWeavers)]
    #expect(BackendEngine.runner(none).gptkCrossArchitecture == nil)
}

/// Whether Arm bottles may run D3DMetal comes from the engine's read of the
/// arm64 Wine, and whether they get Arm DLLs from the current GPTK folder.
@Test(arguments: [(false, false), (true, false), (false, true), (true, true)])
func whetherArmBottlesRunD3DMetalComesAcrossFromTheEngine(hooked: Bool, servesArm: Bool) {
    var current = folder(.current, .codeWeavers)
    current.servesArm = servesArm
    var fallback = folder(.fallback, .codeWeavers)
    fallback.servesArm = !servesArm
    let runner = CuveeBackend.Runner(
        kind: .crossOver, name: "CrossOver", path: "/Apps/CrossOver.app", version: "27.0.0.1", wineVersion: nil,
        wine: report(.original), card: nil, earlierCard: nil, gptk: [fallback, current],
        dxmtPresent: false, armBottles: true, d3dmetalInArm: hooked, renderBackend: nil, wineloader: nil,
        launcherEnv: nil, cpuFeatures: nil, shaderCache: nil, rayTracing: nil, videoDecoder: nil, blockers: [])
    let mapped = BackendEngine.runner(runner)
    #expect(mapped.d3dmetalInArm == hooked)
    #expect(mapped.gptkServesArm == servesArm)
}

/// Whether an Arm bottle keeps CrossOver's own DXMT Arm files or takes the
/// same build comes from the engine's read of the folder's arm64 files;
/// a folder without them gives the window no Arm side.
@Test(arguments: [
    (
        DxmtArmView?.some(DxmtArmView(nvapi: .asShipped(why: "made up"), d3d12: false, crossoverSOwn: true)),
        DXMTArmSide?.some(.crossOversOwn)
    ),
    (DxmtArmView(nvapi: .asShipped(why: "made up"), d3d12: false, crossoverSOwn: false), .sameBuild),
    (nil, nil),
])
func aDXMTBuildsArmSideComesAcrossFromTheEngine(arm64: DxmtArmView?, expected: DXMTArmSide?) {
    let runner = CuveeBackend.Runner(
        kind: .crossOver, name: "CrossOver", path: "/Apps/CrossOver.app", version: "27.0.0.1", wineVersion: nil,
        wine: report(.original), card: nil, earlierCard: nil, gptk: [], dxmtPresent: true, armBottles: true,
        d3dmetalInArm: false, renderBackend: nil, wineloader: nil, launcherEnv: nil, cpuFeatures: nil,
        shaderCache: nil, rayTracing: nil, videoDecoder: nil, blockers: [])
    let dxmt = DxmtView(
        dir: "/Apps/CrossOver.app/lib/dxmt", source: .vendor, nvapi: .asShipped(why: "made up"), d3d12: false,
        originalKept: false, arm64: arm64, dlls: [])
    #expect(BackendEngine.runner(runner, dxmt: .success(dxmt)).dxmtArm == expected)
}

@Test func everyLicenceStateKeepsItsCaseAndTheLicencesBytes() {
    let rtf = Data("{\\rtf1 made up}".utf8)
    #expect(BackendEngine.licence(.notKept) == .notKept)
    #expect(BackendEngine.licence(.unlicensed) == .unlicensed)
    #expect(BackendEngine.licence(.agreed) == .agreed)
    #expect(BackendEngine.licence(.asks(build: "ab", rtf: rtf)) == .asks(build: "ab", rtf: rtf))
}

@Test(arguments: [
    (PatchSummary.patched, PatchState.patched),
    (.partlyPatched, .partlyPatched),
    (.patchedUnsigned, .patchedUnsigned),
    (.patchedEarlierIdentity, .patchedEarlierIdentity),
    (.original, .original),
    (.missing, .missing),
])
func theCPUStateComesAcrossAsTheEngineSummedItUp(_ summary: PatchSummary, _ state: PatchState) {
    let mapped = BackendEngine.runner(cpuRunner(report(summary)))
    #expect(mapped.cpuFeatures == state)
    #expect(mapped.wineloader == .original)
    #expect(mapped.launcherEnv == .original)
}

@Test func yaaglComesAcrossWithNoCPUSwitch() {
    #expect(BackendEngine.runner(cpuRunner(nil)).cpuFeatures == nil)
}

/// The engine's summary of an ntdll.so it does not know names its label
/// and reason; the switch's line names the file and gives the reason as
/// a sentence of its own.
@Test(arguments: [
    (
        "it has no room for the library's load command",
        "ntdll.so: not supported yet, left as shipped. It has no room for the library's load command."
    ),
    (
        "it was changed without its original being kept, so this switch could not be turned off again",
        "ntdll.so: not supported yet, left as shipped. It was changed without its original being kept, "
            + "so this switch could not be turned off again."
    ),
])
func anNtdllTheEngineDoesNotKnowReadsAsTheLineOfAnUnsupportedPart(_ reason: String, _ line: String) {
    let ntdll = FileReport(
        label: "ntdll.so (x86_64)", path: "/Apps/CrossOver.app/Contents/SharedSupport/lib/wine/x86_64-unix/ntdll.so",
        before: .unrecognised(reason: reason, site: nil), after: .unrecognised(reason: reason, site: nil),
        outcome: .unchanged)
    let library = FileReport(
        label: "cuvee.dylib", path: "/Apps/CrossOver.app/Contents/SharedSupport/lib/wine/x86_64-unix/cuvee.dylib",
        before: .missing, after: .missing, outcome: .unchanged)
    let summary = PatchSummary.unsupported(reason: "ntdll.so (x86_64): \(reason)")
    let mapped = BackendEngine.runner(cpuRunner(report(summary, files: [ntdll, library])))
    #expect(mapped.cpuFeatures == .unsupported(reason: line))
}

/// An unsupported summary with no file the engine did not know, as when
/// one of its files is gone, keeps the engine's own words.
@Test func anUnsupportedCPUSummaryWithNoUnknownFileKeepsTheEnginesWords() {
    let reason = "cuvee.dylib was not found at /Apps/CrossOver.app/cuvee.dylib"
    let mapped = BackendEngine.runner(cpuRunner(report(.unsupported(reason: reason))))
    #expect(mapped.cpuFeatures == .unsupported(reason: reason))
}

@Test(arguments: [
    (true, "Filling in the CPU features Rosetta lacks"),
    (false, "Leaving the CPU features as Rosetta has them"),
])
func theCPUJobReachesTheEngineAsQueued(_ on: Bool, _ step: String) async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    let (events, error) = await drain(world.engine.run(.setCPUFeatures(runner: world.crossOver, on: on)))
    #expect(error == nil)
    #expect(events.first == .step(step))
    #expect(events.contains { if case .finished(world.crossOver, _) = $0 { true } else { false } })
}

/// A CrossOver whose CPU patch is `cpu`, its other switches as it ships
/// them; nil `cpu` stands for Yaagl's, which has none.
private func cpuRunner(_ cpu: PatchReport?) -> CuveeBackend.Runner { switchRunner(cpu: cpu, video: nil) }

/// A CrossOver whose CPU patch is `cpu` and whose video decoder is
/// `video`, its other switches as it ships them.
private func switchRunner(cpu: PatchReport?, video: PatchReport?) -> CuveeBackend.Runner {
    CuveeBackend.Runner(
        kind: .crossOver, name: "CrossOver", path: "/Apps/CrossOver.app", version: "26.3.0.1", wineVersion: "11.0",
        wine: report(.original), card: nil, earlierCard: nil, gptk: [], dxmtPresent: false, armBottles: false,
        d3dmetalInArm: false, renderBackend: nil, wineloader: report(.original), launcherEnv: report(.original),
        cpuFeatures: cpu, shaderCache: nil, rayTracing: nil, videoDecoder: video, blockers: [])
}

// MARK: - The WINELOADER and launcher switches

/// CrossOver with `files` behind the WINELOADER switch, or the launcher one,
/// summed up as the engine does: by the first file it does not know.
private func olderSwitchRunner(wineloader: [FileReport] = [], launcherEnv: [FileReport] = []) -> CuveeBackend.Runner {
    func summed(_ files: [FileReport]) -> PatchReport {
        // As the engine sums them: an unread file makes it unsupported.
        for file in files {
            switch file.after {
            case .unrecognised(let reason, _), .anotherVersion(let reason):
                return report(.unsupported(reason: "\(file.label): \(reason)"), files: files)
            default: continue
            }
        }
        return report(.original, files: files)
    }
    var runner = switchRunner(cpu: nil, video: nil)
    runner.wineloader = summed(wineloader)
    runner.launcherEnv = summed(launcherEnv)
    return runner
}

/// A file of the switch the engine does not know for `reason`, at `site`
/// where it names one; nil `reason` stands for one as shipped.
private func switchFile(_ label: String, unknown reason: String?, site: String? = nil) -> FileReport {
    switchFile(label, reason.map { FileState.unrecognised(reason: $0, site: site) } ?? .original)
}

private func switchFile(_ label: String, _ state: FileState) -> FileReport {
    FileReport(label: label, path: "/Apps/CrossOver.app/file", before: state, after: state, outcome: .unchanged)
}

/// The line names the file as the other parts do. A patch site the engine
/// names gets plain words, whatever its reason says; without one the
/// engine's sentence stays, even one that starts with the site's name.
@Test(arguments: [
    (
        "ntdll.so (x86_64)", "WINELOADER: not found in the file", "WINELOADER",
        "ntdll.so (x86_64): not supported yet, left as shipped. Its WINELOADER entry is not one Cuvee knows."
    ),
    (
        "dbghelp.dll (arm64)",
        "WINELOADER: found 2 times, so which one to patch is unknown; WINELOADER: not found in the file",
        "WINELOADER",
        "dbghelp.dll (arm64): not supported yet, left as shipped. Its WINELOADER entry is not one Cuvee knows."
    ),
    (
        "dbghelp.dll (arm64)", "WINELOADER: not found in the file; the file is not a Windows DLL", nil,
        "dbghelp.dll (arm64): not supported yet, left as shipped. "
            + "WINELOADER: not found in the file; the file is not a Windows DLL."
    ),
    (
        "ntdll.so (x86_64)", "it loads cuvee.dylib in a way Cuvee never writes", nil,
        "ntdll.so (x86_64): not supported yet, left as shipped. It loads cuvee.dylib in a way Cuvee never writes."
    ),
    (
        "bin/wine (WINELOADER)", "the line that starts Wine was not found", nil,
        "bin/wine: not supported yet, left as shipped. The line that starts Wine was not found."
    ),
    (
        "bin/wine (WINELOADER)", "it holds `# Cuvee: one` away from where Cuvee writes it", nil,
        "bin/wine: not supported yet, left as shipped. It holds `# Cuvee: one` away from where Cuvee writes it."
    ),
])
func aFileTheWineloaderSwitchDoesNotKnowReadsAsAnUnsupportedPart(
    _ label: String, _ reason: String, _ site: String?, _ line: String
) {
    let files = [switchFile("ntdll.so (arm64)", unknown: nil), switchFile(label, unknown: reason, site: site)]
    let mapped = BackendEngine.runner(olderSwitchRunner(wineloader: files))
    #expect(mapped.wineloader == .unsupported(reason: line))
    #expect(mapped.launcherEnv == .original)
    // The Log gets the engine's own words.
    #expect(mapped.unknownSwitchFiles == [WinePart(label, .unrecognised(reason: reason))])
}

@Test func aLauncherWithoutItsLineReadsAsAnUnsupportedPart() {
    let reason = "the line that sets the bottle's variables was not found"
    let file = switchFile("bin/wine (launcher variables)", unknown: reason)
    let mapped = BackendEngine.runner(olderSwitchRunner(launcherEnv: [file]))
    #expect(
        mapped.launcherEnv
            == .unsupported(
                reason: "bin/wine: not supported yet, left as shipped. "
                    + "The line that sets the bottle's variables was not found."))
    #expect(mapped.wineloader == .original)
    #expect(mapped.unknownSwitchFiles == [WinePart(file.label, .unrecognised(reason: reason))])
}

/// Lines another version of Cuvee wrote are no build Cuvee does not know:
/// both switches say whose they are and how to take them out, and never
/// that the launcher is left as shipped. The engine's state says so, not
/// the words of its reason.
@Test func aLauncherHoldingAnotherVersionsLinesReadsAsThatOnBothSwitches() {
    let reason = "lines of an edit in a form this version can't change"
    let state = FileState.anotherVersion(reason: reason)
    let wineloader = [switchFile("bin/wine (WINELOADER)", state)]
    let launcher = [switchFile("bin/wine (launcher variables)", state)]
    let mapped = BackendEngine.runner(olderSwitchRunner(wineloader: wineloader, launcherEnv: launcher))
    let line = "bin/wine: Lines of an edit in a form this version can't change."
    #expect(mapped.wineloader == .anotherVersion(reason: line))
    #expect(mapped.launcherEnv == .anotherVersion(reason: line))
    let unread = WinePart.State.anotherVersion(reason: reason)
    #expect(mapped.unknownSwitchFiles.map(\.state) == [unread, unread])
}

/// The window names the first file, as the engine's summary does; the Log
/// has every one, of both switches.
@Test func everyUnknownFileOfBothSwitchesReachesTheLog() {
    let files = [switchFile("ntdll.so (x86_64)", unknown: "a"), switchFile("bin/wine (WINELOADER)", unknown: "b")]
    let launcher = switchFile("bin/wine (launcher variables)", unknown: "c")
    let mapped = BackendEngine.runner(olderSwitchRunner(wineloader: files, launcherEnv: [launcher]))
    #expect(mapped.wineloader == .unsupported(reason: "ntdll.so (x86_64): not supported yet, left as shipped. A."))
    #expect(mapped.unknownSwitchFiles.map(\.label) == (files + [launcher]).map(\.label))
}

/// A file that is gone is no unknown build: the engine's words say which.
@Test func anUnsupportedSwitchWithNoUnknownFileKeepsTheEnginesWords() {
    let reason = "bin/wine (WINELOADER) was not found at /Apps/CrossOver.app/wine"
    var runner = olderSwitchRunner()
    runner.wineloader = report(.unsupported(reason: reason))
    runner.launcherEnv = report(.unsupported(reason: reason))
    let mapped = BackendEngine.runner(runner)
    #expect(mapped.wineloader == .unsupported(reason: reason))
    #expect(mapped.launcherEnv == .unsupported(reason: reason))
    #expect(mapped.unknownSwitchFiles.isEmpty)
}

// MARK: - The shader cache

private func shaderRunner(_ cache: CuveeBackend.ShaderCache?) -> CuveeBackend.Runner {
    var runner = switchRunner(cpu: nil, video: nil)
    runner.shaderCache = cache
    return runner
}

private func shaderCache(
    _ summary: PatchSummary, sizeMib: UInt32? = nil, intel: ShaderCacheCover = .covered,
    arm: ShaderCacheCover = .covered, freeBytes: UInt64? = nil
) -> CuveeBackend.ShaderCache {
    CuveeBackend.ShaderCache(
        report: report(summary), sizeMib: sizeMib, intel: intel, arm: arm, freeBytes: freeBytes)
}

@Test func theShaderCachesStateSizeAndFreeSpaceComeAcross() {
    let mapped = BackendEngine.runner(
        shaderRunner(shaderCache(.patched, sizeMib: 20480, freeBytes: 38_000_000_000)))
    #expect(
        mapped.shaderCache
            == CuveeKit.ShaderCache(
                state: .patched, size: ShaderCacheSize(mebibytes: 20480), intel: .covered, arm: .covered,
                freeBytes: 38_000_000_000))
}

@Test func aShaderCacheWithoutASizeHasNone() {
    let mapped = BackendEngine.runner(shaderRunner(shaderCache(.partlyPatched)))
    #expect(mapped.shaderCache?.state == .partlyPatched)
    #expect(mapped.shaderCache?.size == nil)
    #expect(mapped.shaderCache?.freeBytes == nil)
}

private let goneLimit = ShaderCacheCover.leftOut(why: .limitNotFound(reason: "no call to it"))
private let uncheckedLimit = ShaderCacheCover.leftOut(why: .notChecked(reason: "no Rosetta"))

/// Where only this Mac's Metal is in the way, CrossOver's files are as it
/// ships them and its build is no less supported; the switch's line says why
/// it cannot be turned.
@Test(arguments: [(goneLimit, goneLimit), (goneLimit, .absent), (uncheckedLimit, goneLimit)])
func aLimitOutOfReachIsNotTheCrossOversFault(_ intel: ShaderCacheCover, _ arm: ShaderCacheCover) {
    let found = shaderCache(.unsupported(reason: "no call to it"), intel: intel, arm: arm)
    let mapped = BackendEngine.runner(shaderRunner(found)).shaderCache
    #expect(mapped?.state == .original)
    #expect(mapped?.unavailable != nil)
}

/// A file of CrossOver's Cuvee does not know is: the state says which.
@Test(arguments: [ShaderCacheCover.absent, goneLimit])
func anUnknownFileMakesTheBuildUnsupported(_ arm: ShaderCacheCover) {
    let found = shaderCache(.unsupported(reason: "why"), intel: .leftOut(why: .noRoom), arm: arm)
    let mapped = BackendEngine.runner(shaderRunner(found)).shaderCache
    #expect(mapped?.unavailable != nil)
    #expect(mapped?.state == mapped?.unavailable.map { .unsupported(reason: $0) })
}

@Test func aRunnerWithoutAShaderCacheHasNone() {
    #expect(BackendEngine.runner(shaderRunner(nil)).shaderCache == nil)
}

/// Each kind of bottle keeps its own reason, not the other's.
@Test(arguments: [
    (ShaderCacheCover.covered, CuveeKit.ShaderCache.Cover.covered), (.absent, .absent),
    (.leftOut(why: .noRoom), .leftOut(.noRoom)),
    (
        .leftOut(why: .unknownFile(file: "ntdll.so", reason: "no known code")),
        .leftOut(.unknownFile(file: "ntdll.so", reason: "no known code"))
    ),
    (.leftOut(why: .limitNotFound(reason: "no call to it")), .leftOut(.limitNotFound(reason: "no call to it"))),
    (.leftOut(why: .notChecked(reason: "no Rosetta")), .leftOut(.notChecked(reason: "no Rosetta"))),
])
func whyAKindOfBottleIsLeftOutComesAcross(_ engine: ShaderCacheCover, _ app: CuveeKit.ShaderCache.Cover) {
    let intel = BackendEngine.runner(shaderRunner(shaderCache(.original, intel: engine, arm: .absent)))
    #expect(intel.shaderCache?.intel == app)
    #expect(intel.shaderCache?.arm == .absent)
    let arm = BackendEngine.runner(shaderRunner(shaderCache(.original, intel: .absent, arm: engine)))
    #expect(arm.shaderCache?.arm == app)
    #expect(arm.shaderCache?.intel == .absent)
}

@Test(arguments: [
    (ShaderCacheSize(mebibytes: 5120), "Keeping more compiled shaders"),
    (nil, "Leaving the shader limit as macOS has it"),
])
func theShaderCacheJobReachesTheEngineAsQueued(_ size: ShaderCacheSize?, _ step: String) async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    let (events, error) = await drain(world.engine.run(.setShaderCache(runner: world.crossOver, size: size)))
    #expect(error == nil)
    #expect(events.first == .step(step))
    #expect(events.contains { if case .finished(world.crossOver, _) = $0 { true } else { false } })
}

/// The engine offers only its own sizes, so a size gone astray is refused
/// rather than written.
@Test func aSizeTheEngineDoesNotOfferIsRefused() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    let (_, error) = await drain(
        world.engine.run(.setShaderCache(runner: world.crossOver, size: ShaderCacheSize(mebibytes: 7000))))
    #expect(error != nil)
}

// MARK: - The ray tracing fix

private func rayTracing(
    _ summary: PatchSummary, intel: CuveeBackend.FrontCover = .covered, arm: CuveeBackend.FrontCover = .covered
) -> CuveeKit.RayTracing? {
    var runner = switchRunner(cpu: nil, video: nil)
    runner.rayTracing = CuveeBackend.RayTracing(report: report(summary), intel: intel, arm: arm)
    return BackendEngine.runner(runner).rayTracing
}

/// Where a D3DMetal to install is all that is in the way, CrossOver's files
/// are as it ships them and its build is no less supported; the switch's
/// line says what to install.
@Test(arguments: [CuveeBackend.FrontLeftOut.noD3dMetal, .tooOld], [true, false])
func aD3DMetalToInstallLeavesTheBuildSupported(_ why: CuveeBackend.FrontLeftOut, _ hasArm: Bool) {
    let mapped = rayTracing(
        .unsupported(reason: "why"), intel: .leftOut(why: why), arm: hasArm ? .leftOut(why: why) : .absent)
    #expect(mapped?.state == .original)
    #expect(mapped?.unavailable != nil)
}

/// A file Cuvee does not know is what its state says, D3DMetal's too.
@Test(arguments: [
    CuveeBackend.FrontLeftOut.noRoom, .unknownFile(file: "ntdll.so", reason: "no known code"),
    .unknownD3dMetal(file: "D3DMetal", reason: "it reads no variables"),
])
func anUnknownFileMakesTheFixUnsupported(_ why: CuveeBackend.FrontLeftOut) {
    let mapped = rayTracing(.unsupported(reason: "why"), intel: .leftOut(why: why), arm: .absent)
    #expect(mapped?.unavailable != nil)
    #expect(mapped?.state == mapped?.unavailable.map { .unsupported(reason: $0) })
}

/// A whole patch stays one where its D3DMetal is gone, so it can be turned
/// off.
@Test func aPatchWithoutAD3DMetalStillReadsPatched() {
    let gone = FrontCover.leftOut(why: .noD3dMetal)
    #expect(rayTracing(.patched, intel: gone, arm: gone)?.state == .patched)
}

@Test func aRunnerWithoutARayTracingFixHasNone() {
    #expect(BackendEngine.runner(switchRunner(cpu: nil, video: nil)).rayTracing == nil)
}

/// Each kind of bottle keeps its own reason, not the other's.
@Test(arguments: [
    (FrontCover.covered, CuveeKit.RayTracing.Cover.covered), (.absent, .absent),
    (.leftOut(why: .noRoom), .leftOut(.noRoom)),
    (
        .leftOut(why: .unknownFile(file: "ntdll.so", reason: "no known code")),
        .leftOut(.unknownFile(file: "ntdll.so", reason: "no known code"))
    ),
    (.leftOut(why: .noD3dMetal), .leftOut(.noD3DMetal)), (.leftOut(why: .tooOld), .leftOut(.tooOld)),
    (
        .leftOut(why: .unknownD3dMetal(file: "D3DMetal", reason: "it reads no variables")),
        .leftOut(.unknownD3DMetal(file: "D3DMetal", reason: "it reads no variables"))
    ),
])
func whyABottleCannotGetTheFixComesAcross(_ engine: FrontCover, _ app: CuveeKit.RayTracing.Cover) {
    #expect(
        rayTracing(.original, intel: engine, arm: .absent)
            == CuveeKit.RayTracing(state: .original, intel: app, arm: .absent))
    #expect(
        rayTracing(.original, intel: .absent, arm: engine)
            == CuveeKit.RayTracing(state: .original, intel: .absent, arm: app))
}

// MARK: - The video decoder

private let decoderUnknown = FileState.unrecognised(reason: "the engine knows no build of this file", site: nil)

/// The report of one build of CrossOver's video decoder in `state`.
private func decoder(_ build: String, _ state: FileState) -> FileReport {
    FileReport(
        label: "winegstreamer.dll (\(build))", path: "/Apps/CrossOver.app/\(build)/winegstreamer.dll",
        before: state, after: state, outcome: .unchanged)
}

@Test(arguments: [
    (PatchSummary.patched, PatchState.patched),
    (.partlyPatched, .partlyPatched),
    (.patchedUnsigned, .patchedUnsigned),
    (.patchedEarlierIdentity, .patchedEarlierIdentity),
    (.original, .original),
    (.missing, .missing),
])
func theVideoDecodersStateComesAcrossAsTheEngineSummedItUp(_ summary: PatchSummary, _ state: PatchState) {
    let mapped = BackendEngine.runner(switchRunner(cpu: report(.original), video: report(summary)))
    #expect(mapped.videoDecoder == state)
    #expect(mapped.cpuFeatures == .original)
}

@Test func yaaglComesAcrossWithNoVideoSwitch() {
    let mapped = BackendEngine.runner(switchRunner(cpu: nil, video: nil))
    #expect(mapped.videoDecoder == nil)
    #expect(mapped.videoDecoderParts.isEmpty)
}

@Test func aDecoderBuildCuveeDoesNotKnowBesideAKnownOneLeavesTheStateAlone() {
    let files = [decoder("x86_64", .patched), decoder("i386", .original), decoder("arm64", decoderUnknown)]
    let mapped = BackendEngine.runner(switchRunner(cpu: nil, video: report(.partlyPatched, files: files)))
    #expect(mapped.videoDecoder == .partlyPatched)
    #expect(
        mapped.videoDecoderParts == [
            WinePart("winegstreamer.dll (x86_64)", .patched), WinePart("winegstreamer.dll (i386)", .original),
            WinePart(
                "winegstreamer.dll (arm64)", .unrecognised(reason: "the engine knows no build of this file")),
        ])
}

@Test func anX86DecoderCuveeDoesNotKnowReadsAsOnePlainLine() {
    let files = [decoder("x86_64", decoderUnknown), decoder("arm64", decoderUnknown)]
    let summary = PatchSummary.unsupported(reason: "winegstreamer.dll (x86_64): not found in the file")
    let mapped = BackendEngine.runner(switchRunner(cpu: nil, video: report(summary, files: files)))
    #expect(
        mapped.videoDecoder
            == .unsupported(reason: "winegstreamer.dll (x86_64): not supported yet, left as shipped."))
}

/// An x86_64 decoder that is gone is what holds the switch, not the arm64
/// one Cuvee does not know beside it.
@Test func aMissingX86DecoderBesideAnUnknownOneKeepsTheEnginesWords() {
    let files = [decoder("x86_64", .missing), decoder("i386", .original), decoder("arm64", decoderUnknown)]
    let reason = "winegstreamer.dll (x86_64) was not found at /Apps/CrossOver.app/winegstreamer.dll"
    let mapped = BackendEngine.runner(
        switchRunner(cpu: nil, video: report(.unsupported(reason: reason), files: files)))
    #expect(mapped.videoDecoder == .unsupported(reason: reason))
}

@Test(arguments: [
    (true, "Fixing in-game videos"),
    (false, "Putting CrossOver's video decoder back"),
])
func theVideoJobReachesTheEngineAsQueued(_ on: Bool, _ step: String) async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    let (events, error) = await drain(world.engine.run(.setVideoDecoder(runner: world.crossOver, on: on)))
    #expect(error == nil)
    #expect(events.first == .step(step))
    #expect(events.contains { if case .finished(world.crossOver, _) = $0 { true } else { false } })
}

/// The row always names a build left as shipped, so a run's own line does
/// not say it again.
@Test func aRunDoesNotRepeatWhichDecoderIsLeftAsShipped() async throws {
    let world = try MadeUpWorld()
    try world.addCrossOver()
    let folder = world.crossOver.appending(path: "Contents/SharedSupport/CrossOver/lib/wine/aarch64-windows")
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    try Data("made up".utf8).write(to: folder.appending(path: "winegstreamer.dll"))
    let read = try #require(try await world.engine.listRunners().first)
    #expect(read.videoDecoderParts.contains { $0.sentence.contains("(arm64): not supported yet") })

    let (events, error) = await drain(world.engine.run(.setVideoDecoder(runner: world.crossOver, on: true)))
    #expect(error == nil)
    #expect(!events.contains { if case .notes = $0 { true } else { false } })
}

/// The engine's frame generation switch crosses with how its frames go out,
/// each kind's cover and why this Mac keeps it from working.
@Test(arguments: [nil, "made-up reason"])
func theFrameGenerationSwitchComesAcrossWithItsCoversAndPacing(_ dlssOff: String?) {
    let found = CuveeBackend.FrameGeneration(
        report: CuveeBackend.PatchReport(files: [], summary: .patched),
        unpaced: CuveeBackend.PatchReport(files: [], summary: .partlyPatched), intel: .covered,
        arm: .leftOut(why: .noRoom), dlssOff: dlssOff)
    #expect(
        BackendEngine.frameGeneration(found)
            == CuveeKit.FrameGeneration(
                state: .patched, unpaced: .partlyPatched, intel: .covered, arm: .leftOut(.noRoom), dlssOff: dlssOff))
}

/// As for the ray tracing fix, a D3DMetal to install leaves the build
/// supported, and a file Cuvee does not know is what the state says.
@Test func whereFrameGenerationReachesNoBottleItsStateSaysWhy() {
    func state(_ why: CuveeBackend.FrontLeftOut) -> PatchState {
        BackendEngine.frameGeneration(
            CuveeBackend.FrameGeneration(
                report: CuveeBackend.PatchReport(files: [], summary: .unsupported(reason: "why")),
                unpaced: CuveeBackend.PatchReport(files: [], summary: .original), intel: .leftOut(why: why),
                arm: .absent, dlssOff: nil)
        ).state
    }
    #expect(state(.tooOld) == .original)
    #expect(
        state(.noRoom)
            == .unsupported(
                reason: "ntdll.so: not supported yet, left as shipped. It has no room for the library's load command."))
}
