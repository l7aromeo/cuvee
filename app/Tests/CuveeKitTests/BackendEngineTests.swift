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

@Test func listingShowsTheWorldAsTheEngineReadIt() async throws {
    let world = try MadeUpWorld()
    defer { world.remove() }
    try world.addCrossOver()
    try world.addBottle("Games")

    let runners = try await world.engine.listRunners()
    #expect(
        runners == [
            CuveeKit.Runner(
                kind: .crossover, name: "CrossOver", path: world.crossOver, version: "27.0.0.1",
                wineVersion: nil, wine: .missing,
                wineParts: [WinePart("winemac.so", .missing), WinePart("win32u.so", .missing)],
                gptk: .notApplicable, gptkFolders: [], dxmt: .absent, blockers: [])
        ])

    let bottles = try await world.engine.listBottles()
    #expect(
        bottles == [
            CuveeKit.Bottle(
                name: "Games", path: world.bottle("Games"), runner: .crossover, backend: .d3dmetal,
                identity: .notSet, gptk: .unknown,
                gptkParts: [
                    WinePart("Trusted root", .missing), WinePart("nvapi64.dll", .missing),
                    WinePart("nvngx.dll", .missing),
                ], dxmt: .unknown)
        ])
}

@Test func aFailedListingCarriesTheEnginesSentence() async throws {
    let world = try MadeUpWorld()
    defer { world.remove() }
    try world.breakBottlesFolder()

    await #expect {
        try await world.engine.listBottles()
    } throws: { error in
        isFailure(error, containing: BackendEngine.path(of: world.bottles))
    }
}

@Test func aFolderThatIsNoRunnerCarriesTheEnginesSentence() async throws {
    let world = try MadeUpWorld()
    defer { world.remove() }

    await #expect {
        try await world.engine.inspectRunner(at: world.home)
    } throws: { error in
        isFailure(error, containing: BackendEngine.path(of: world.home))
    }
}

@Test func aPickedRunnerOrBottleIsFoundWithOrWithoutATrailingSlash() async throws {
    let world = try MadeUpWorld()
    defer { world.remove() }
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
    defer { world.remove() }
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
    defer { world.remove() }
    try world.addCrossOver()
    try world.addBottle("Games")
    let model = AppModel(engine: world.engine, sessionStore: MemorySessionStore(), isSampleData: false)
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
    defer { world.remove() }
    try world.addCrossOver()
    try world.addBottleWithIdentity("Games")
    let model = AppModel(engine: world.engine, sessionStore: MemorySessionStore(), isSampleData: false)
    await model.refresh()
    #expect(model.bottles.map(\.identity) == [.set])

    // No Wine reports the identity, so restoring takes it out of the bottle.
    await model.restore(world.crossOver, in: .wine)

    let bottleLines = model.log.map(\.text).filter { $0.contains("Games") }
    #expect(bottleLines == ["Games: removed D3DM_DEVICE_ID, D3DM_DEVICE_DESCRIPTION"], "\(model.log.map(\.text))")
}

@Test func aRestoreJobRunsTheEnginesRestore() async throws {
    let world = try MadeUpWorld()
    defer { world.remove() }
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
    defer { world.remove() }
    try world.addBottle("Games")

    let (events, error) = await drain(
        world.engine.run(.restoreWineIdentity(runner: world.home, bottles: [world.bottle("Games")])))

    #expect(events.isEmpty)
    let failure = try #require(error)
    #expect(isFailure(failure, containing: BackendEngine.path(of: world.home)))
}

@Test func gptkAndDXMTSayTheyAreNotThereYet() async throws {
    let world = try MadeUpWorld()
    defer { world.remove() }
    let engine = world.engine

    #expect(Set(engine.unavailableSections.keys) == [.gptk, .dxmt])
    await #expect(throws: CuveeKit.EngineError.notImplemented("listing DXMT builds")) {
        try await engine.listDXMTBuilds()
    }
    let listing = await engine.listGPTKVersions(session: AppleSession(cookies: [], signedInAt: .now))
    #expect(throws: CuveeKit.EngineError.notImplemented("listing GPTK versions")) { try listing.result.get() }
    #expect(listing.cookies == nil)
    for job in [Job.restoreGPTK(runners: [world.crossOver], bottles: []), .restoreDXMT(runners: [world.crossOver], bottles: [])] {
        let (events, error) = await drain(engine.run(job))
        #expect(events.isEmpty)
        #expect((error as? CuveeKit.EngineError).map { if case .notImplemented = $0 { true } else { false } } == true)
    }
}

@Test @MainActor func theWindowOffersNothingInSectionsTheEngineCannotServe() async throws {
    let world = try MadeUpWorld()
    defer { world.remove() }
    try world.addCrossOver()
    try world.addBottle("Games")
    let model = AppModel(engine: world.engine, sessionStore: MemorySessionStore(), isSampleData: false)

    await model.refresh()

    let runner = try #require(model.runners.first)
    let bottle = try #require(model.bottles.first)
    #expect(model.unavailableReason(.wine) == nil)
    for section in [PatchSection.gptk, .dxmt] {
        let reason = try #require(model.unavailableReason(section))
        #expect(reason == BackendEngine.unavailable[section])
        #expect(model.eligibility(of: runner, in: section) == .unavailable(reason))
        #expect(model.eligibility(of: bottle, in: section) == .unavailable(reason))
        #expect(!model.canRestore(runner: runner, in: section))
        #expect(!model.canRestore(bottle: bottle, in: section))
    }
    // Nothing asks the engine for builds it cannot install.
    #expect(model.dxmtBuilds.failure == nil)
    #expect(model.dxmtBuilds.value == nil)
}

@Test func yaaglIsListedAfterCrossOverWithItsBackendAndParts() async throws {
    let world = try MadeUpWorld()
    defer { world.remove() }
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
    defer { world.remove() }
    try world.addYaagl()
    try world.addBottle("Games")
    let model = AppModel(engine: world.engine, sessionStore: MemorySessionStore(), isSampleData: false)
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
        wine: report(.unsupported(reason: reason)), gptk: [], dxmtPresent: false, renderBackend: nil, blockers: [])

    #expect(
        BackendEngine.runner(runner)
            == CuveeKit.Runner(
                kind: .yaagl, name: "Yaagl OS", path: directory("/Library/Yaagl OS"), version: nil,
                wineVersion: "11.8", wine: .unsupported(reason: reason), gptk: .notApplicable, gptkFolders: [],
                dxmt: .absent, blockers: []))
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
        gptk: [
            GptkFolder(
                dir: "/Apps/CrossOver.app/lib/apple_gptk", d3dmetalVersion: "4.0", identity: report(.original),
                kind: .current, source: .codeWeavers, originalKept: false, dlls: []),
            GptkFolder(
                dir: "/Apps/CrossOver.app/lib/apple_gptk3", d3dmetalVersion: nil, identity: report(.missing),
                kind: .fallback, source: .unrecognised(reason: "no D3DMetal"), originalKept: false, dlls: []),
        ],
        dxmtPresent: true, renderBackend: nil, blockers: blockers)

    let mapped = BackendEngine.runner(runner)

    #expect(mapped.wine == .patched)
    #expect(mapped.gptk == .unknown)
    #expect(
        mapped.gptkFolders == [
            GPTKFolder(name: "apple_gptk", version: "4.0", identity: .original),
            GPTKFolder(name: "apple_gptk3", version: nil, identity: .missing),
        ])
    #expect(mapped.dxmt == .present(version: nil))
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
        path: "/Bottles/Games", name: "Games", backend: .dxmt, nvidiaExtension: true,
        identity: .ownValues(keys: ["dxgi.customDeviceId"]), family: .yaagl, trustsCuveeCa: .missing, gptkDlls: [])

    #expect(
        BackendEngine.bottle(bottle)
            == CuveeKit.Bottle(
                name: "Games", path: directory("/Bottles/Games"), runner: .yaagl, backend: .dxmt,
                identity: .ownValues(keys: ["dxgi.customDeviceId"]), gptk: .unknown,
                gptkParts: [WinePart("Trusted root", .missing)], dxmt: .unknown))
}

@Test func aBottlesGPTKFilesComeAcrossTrustedRootFirstAsTheyAreNow() {
    func dll(_ label: String, before: FileState, after: FileState) -> FileReport {
        FileReport(
            label: label, path: "/Bottles/Games/drive_c/windows/system32/\(label)", before: before, after: after,
            outcome: .unchanged)
    }
    let bottle = CuveeBackend.Bottle(
        path: "/Bottles/Games", name: "Games", backend: .d3dMetal, nvidiaExtension: false, identity: .set,
        family: .crossOver, trustsCuveeCa: .patched,
        gptkDlls: [
            dll("nvapi64.dll", before: .patched, after: .reverted), dll("nvngx.dll", before: .original, after: .patched),
        ])

    #expect(
        BackendEngine.bottle(bottle).gptkParts == [
            WinePart("Trusted root", .patched), WinePart("nvapi64.dll", .reverted), WinePart("nvngx.dll", .patched),
        ])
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

@Test(arguments: [
    (CuveeBackend.BottleIdentity.set, CuveeKit.BottleIdentity.set),
    (.ownValues(keys: ["D3DM_DEVICE_ID"]), .ownValues(keys: ["D3DM_DEVICE_ID"])),
    (.partial(missing: ["D3DM_DEVICE_DESCRIPTION"]), .partial(missing: ["D3DM_DEVICE_DESCRIPTION"])),
    (.notSet, .notSet),
    (.notApplicable(reason: "DXMT without its NVIDIA extension"), .notApplicable(reason: "DXMT without its NVIDIA extension")),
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
        case .AppleSignInNeeded, .GptkNotEntitled, .NoGptkListed, .Cancelled:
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
])
func everyErrorTheWindowActsOnKeepsItsCaseAndSentence(
    _ error: CuveeBackend.EngineError, _ expected: CuveeKit.EngineError
) {
    #expect(BackendEngine.translate(error) == expected)
}

@Test func anAppErrorPassesThroughUnchanged() {
    #expect(BackendEngine.translate(CuveeKit.EngineError.notImplemented("x")) == .notImplemented("x"))
}

@Test func pathsReachTheBridgeWithoutATrailingSlash() {
    #expect(BackendEngine.path(of: directory("/Apps/CrossOver.app")) == "/Apps/CrossOver.app")
    #expect(BackendEngine.path(of: URL(filePath: "/Apps/CrossOver.app", directoryHint: .notDirectory)) == "/Apps/CrossOver.app")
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
        gptk: [], dxmtPresent: true, renderBackend: .other(name: "wined3d"), blockers: [])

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
    (.unrecognised(reason: "unknown bytes"), .unrecognised(reason: "unknown bytes")),
    (.ownValues(keys: ["DXMT_ENABLE_NVEXT"]), .ownValues(keys: ["DXMT_ENABLE_NVEXT"])),
    (.reverted, .reverted),
])
func everyFileStateHasItsPartState(_ state: FileState, _ expected: WinePart.State) {
    #expect(BackendEngine.part(state) == expected)
}
