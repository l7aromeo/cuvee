import Foundation
import Testing

@testable import CuveeKit

// The engine's states, the sign-in sheet's navigation rule, what a session
// shows when printed, and the Direct3D 12 switch.

@MainActor
private func loaded(_ scenario: PreviewEngine.Scenario) async -> AppModel {
    let model = AppModel(
        engine: PreviewEngine(scenario: scenario, stepDelay: .zero),
        sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return model
}

private func runner(_ wine: PatchState, at path: String) -> Runner {
    Runner(
        kind: .crossover, name: path, path: URL(filePath: path, directoryHint: .isDirectory),
        version: "27", wine: wine)
}

/// An engine with fixed installs and bottles, and jobs that end each
/// target with a scripted outcome.
private final class ScriptedEngine: PatchEngine, @unchecked Sendable {
    let runners: [Runner]
    let bottles: [Bottle]
    let outcomes: [Outcome]
    let unavailableSections: [PatchSection: String]
    private let lock = NSLock()
    private var recorded: [Job] = []

    init(
        runners: [Runner] = [], bottles: [Bottle] = [], outcomes: [Outcome] = [],
        unavailableSections: [PatchSection: String] = [:]
    ) {
        self.runners = runners
        self.bottles = bottles
        self.outcomes = outcomes
        self.unavailableSections = unavailableSections
    }

    /// Every job the model ran, in order.
    var jobs: [Job] { lock.withLock { recorded } }

    func listRunners() async throws -> [Runner] { runners }
    func inspectRunner(at url: URL) async throws -> Runner { throw EngineError.notImplemented("") }
    func listBottles() async throws -> [Bottle] { bottles }
    func inspectBottle(at url: URL) async throws -> Bottle { throw EngineError.notImplemented("") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        lock.withLock { recorded.append(job) }
        let pairs = Array(zip(job.targets, outcomes))
        return AsyncThrowingStream { continuation in
            for (target, outcome) in pairs { continuation.yield(.finished(target: target, outcome)) }
            continuation.finish()
        }
    }
}

// MARK: - Sections the engine cannot serve

@Test(arguments: [false, true])
@MainActor func nothingInstalledCanBeRestoredWhereTheEngineCannotServe(_ unavailable: Bool) async {
    let installed = ComponentState.installed(version: "4.0")
    var gptkRunner = runner(.original, at: "/A.app")
    gptkRunner.gptk = installed
    gptkRunner.dxmt = installed
    let bottle = Bottle(
        name: "Games", path: URL(filePath: "/Bottles/Games", directoryHint: .isDirectory), runner: .crossover,
        backend: .d3dmetal, identity: .notSet, gptk: installed, dxmt: installed, restorable: [.gptk, .dxmt])
    let reasons: [PatchSection: String] = unavailable ? [.gptk: "not yet", .dxmt: "not yet"] : [:]
    let model = AppModel(
        engine: ScriptedEngine(unavailableSections: reasons), sessionStore: MemorySessionStore(), isSampleData: true)

    for section in [PatchSection.gptk, .dxmt] {
        #expect(model.canTurnOff(.runner(gptkRunner), in: section) == !unavailable)
    }
    for section in [PatchSection.gptk, .dxmt] {
        #expect(model.canRestore(bottle: bottle, in: section) == !unavailable)
    }
}

// MARK: - Wine states

@Test(arguments: [PatchState.original, .patchedEarlierIdentity, .partlyPatched, .patchedUnsigned])
@MainActor func statesThatApplyCanImprove(_ state: PatchState) async {
    let model = AppModel(engine: ScriptedEngine(), sessionStore: MemorySessionStore(), isSampleData: true)
    #expect(model.eligibility(of: runner(state, at: "/A.app"), in: .wine) == .available)
}

@Test(arguments: [PatchState.patched, .patchedEarlierIdentity, .partlyPatched, .patchedUnsigned])
@MainActor func statesWithAPatchCanBeRestored(_ state: PatchState) async {
    let model = AppModel(engine: ScriptedEngine(), sessionStore: MemorySessionStore(), isSampleData: true)
    #expect(model.canTurnOff(.runner(runner(state, at: "/A.app")), in: .wine))
}

@Test @MainActor func blockerShowsTheEngineSentenceAsItIs() async {
    let model = AppModel(engine: ScriptedEngine(), sessionStore: MemorySessionStore(), isSampleData: true)
    var blocked = runner(.original, at: "/A.app")
    let sentence = "CrossOver Preview: could not check whether it is running (ps failed). Try again."
    blocked.blockers = [Blocker(.cannotCheckRunning, sentence)]
    #expect(model.eligibility(of: blocked, in: .wine) == .unavailable(sentence))
    #expect(!model.canTurnOff(.runner(blocked), in: .wine))
}

// MARK: - Bottles in Wine jobs

/// The engine decides which bottles a Wine job changes; the model passes the
/// whole family and shows what the engine said about each.
@Test @MainActor func restoreTakesTheWholeFamilyAndShowsTheEnginesRefusal() async {
    let restoring = runner(.patched, at: "/A.app")
    let other = runner(.patched, at: "/B.app")
    func bottle(_ name: String, _ identity: BottleIdentity) -> Bottle {
        Bottle(
            name: name, path: URL(filePath: "/bottles/\(name)"), runner: .crossover, backend: .d3dmetal,
            identity: identity)
    }
    let yaaglPrefix = Bottle(
        name: "Prefix", path: URL(filePath: "/yaagl/prefix"), runner: .yaagl, backend: .dxmt, identity: .notSet)
    let kept = "Left alone, because Wine of B still reports the identity."
    let engine = ScriptedEngine(
        runners: [restoring, other],
        bottles: [
            bottle("Set", .set), bottle("NotSet", .notSet), bottle("Other", .notApplicable(reason: "wined3d")),
            yaaglPrefix,
        ],
        outcomes: [.done, .refused(kept), .refused(kept), .refused(kept)])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await model.putBack(restoring.path, in: .wine)
    #expect(
        engine.jobs == [
            .restoreWineIdentity(
                runner: restoring.path,
                bottles: ["Set", "NotSet", "Other"].map { URL(filePath: "/bottles/\($0)") })
        ])
    #expect(model.results[ResultKey(.wine, URL(filePath: "/bottles/Set"))] == .refused(kept))
    #expect(model.run == .finished(Tally(runners: Count(changed: 1), bottles: Count(refused: 3))))
}

/// Every bottle of the family but "Old Games", whose WineD3D takes no
/// identity, and "Broken", whose settings cannot be read: the job would fail
/// on it, so it is left as it is.
@Test @MainActor func applyTakesTheFamilysBottlesThatTakeAnIdentity() async throws {
    let model = await loaded(.allStates)
    // CrossOver holds the earlier scripts' RTX 5090; with Preview on it
    // too, every CrossOver reports one card.
    let preview = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    await model.pick(.rtx5090, for: preview)
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    guard case .applyWineIdentity(_, let bottles, _) = model.plannedJobs().first else {
        Issue.record("ticking a runner must plan a Wine job")
        return
    }
    #expect(bottles.map(\.lastPathComponent) == ["D3DMetal", "Locked", "DXMT"])
}

// MARK: - Yaagl in Wine jobs

/// A CrossOver install with two bottles and a Yaagl folder, plus a bottle
/// of Yaagl's family that must never reach a job.
private enum Mixed {
    static let crossOver = runner(.original, at: "/A.app")
    static let yaagl = Runner(
        kind: .yaagl, name: "Yaagl OS", path: URL(filePath: "/Support/Yaagl OS", directoryHint: .isDirectory),
        version: nil, wine: .patched)
    static func bottle(_ name: String, _ kind: RunnerKind) -> Bottle {
        Bottle(
            name: name, path: URL(filePath: "/bottles/\(name)", directoryHint: .isDirectory), runner: kind,
            backend: .dxmt, identity: .notSet)
    }
    static let games = bottle("Games", .crossover)
    static let steam = bottle("Steam", .crossover)
    static let prefix = bottle("Prefix", .yaagl)

    @MainActor static func model() async -> (AppModel, ScriptedEngine) {
        let engine = ScriptedEngine(
            runners: [crossOver, yaagl], bottles: [games, prefix, steam], outcomes: [.done, .done, .done])
        let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
        await model.refresh()
        return (model, engine)
    }
}

@Test @MainActor func aYaaglJobNamesNoBottlesAndCrossOverKeepsItsFamily() async {
    let (model, _) = await Mixed.model()
    model.setSelected(true, Mixed.crossOver.path, in: .wine)
    model.setSelected(true, Mixed.yaagl.path, in: .wine)
    #expect(
        model.plannedJobs() == [
            .applyWineIdentity(runner: Mixed.crossOver.path, bottles: [Mixed.games.path, Mixed.steam.path]),
            .applyWineIdentity(runner: Mixed.yaagl.path, bottles: []),
        ])
}

@Test @MainActor func restoringYaaglNamesNoBottles() async {
    let (model, engine) = await Mixed.model()
    await model.putBack(Mixed.yaagl.path, in: .wine)
    #expect(engine.jobs == [.restoreWineIdentity(runner: Mixed.yaagl.path, bottles: [])])
}

@Test @MainActor func theWineSectionListsNoBottlesForYaagl() async {
    let (model, _) = await Mixed.model()
    #expect(model.wineBottleFamilies == [.crossover])
}

@Test(arguments: [
    ([Mixed.games], [RunnerKind.crossover]),
    ([Mixed.prefix], []),
    ([], []),
])
@MainActor func aFamilyIsListedOnlyWithBottlesOfItsOwn(_ bottles: [Bottle], _ families: [RunnerKind]) async {
    let engine = ScriptedEngine(runners: [Mixed.crossOver, Mixed.yaagl], bottles: bottles)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    #expect(model.wineBottleFamilies == families)
}

// MARK: - What a Wine row says

private func yaagl(
    _ wine: PatchState, parts: [WinePart] = [], backend: GraphicsBackend? = .dxmt
) -> Runner {
    Runner(
        kind: .yaagl, name: "Yaagl OS", path: URL(filePath: "/Support/Yaagl OS", directoryHint: .isDirectory),
        version: nil, wine: wine, wineParts: parts, renderBackend: backend)
}

@Test @MainActor func ownValuesAreSaidOnTheirPartAndTheRowStillReadsPatched() async {
    let parts = [
        WinePart("winemac.so", .patched), WinePart("win32u.so", .patched),
        WinePart("dxmt.conf", .ownValues(keys: ["dxgi.customDeviceId", "dxgi.customDeviceDesc"])),
        WinePart("NVIDIA mode", .patched),
    ]
    let runner = yaagl(.patched, parts: parts)
    #expect(runner.wineDetails == ["dxmt.conf: Keeps your own value for dxgi.customDeviceId, dxgi.customDeviceDesc."])
    let model = AppModel(engine: ScriptedEngine(), sessionStore: MemorySessionStore(), isSampleData: true)
    #expect(model.eligibility(of: runner, in: .wine) == model.eligibility(of: yaagl(.patched), in: .wine))
    #expect(model.canTurnOff(.runner(runner), in: .wine))
}

@Test func partsThatMatchTheSummarySayNothing() {
    let parts = [WinePart("winemac.so", .patched), WinePart("win32u.so", .patched)]
    #expect(yaagl(.patched, parts: parts).wineDetails.isEmpty)
}

@Test func partsThatDifferFromTheSummaryAreEachSaid() {
    let parts = [
        WinePart("winemac.so", .patched), WinePart("dxmt.conf", .missing), WinePart("NVIDIA mode", .original),
        WinePart("win32u.so", .unrecognised(reason: "a build Cuvee does not know")),
    ]
    #expect(
        yaagl(.partlyPatched, parts: parts).wineDetails == [
            "winemac.so: patched.", "dxmt.conf: not found.", "NVIDIA mode: not patched.",
            "win32u.so: not supported yet, left as shipped.",
        ])
}

@Test(arguments: [
    (
        GraphicsBackend.d3dmetal,
        "Yaagl runs games with D3DMetal, so games see the NVIDIA identity in Wine only, not in DXGI or NVAPI."
    ),
    (
        .other("wined3d"),
        "Yaagl runs games with WineD3D, so games see the NVIDIA identity in Wine only, not in DXGI or NVAPI."
    ),
])
func aBackendOtherThanDXMTIsSaid(_ backend: GraphicsBackend, _ line: String) {
    #expect(yaagl(.patched, backend: backend).wineDetails == [line])
}

@Test(arguments: [GraphicsBackend?.none, .dxmt, .unset])
func dxmtOrNoKnownBackendSaysNothing(_ backend: GraphicsBackend?) {
    #expect(yaagl(.patched, backend: backend).wineDetails.isEmpty)
}

// MARK: - Counting results

@Test @MainActor func unchangedAndRefusedAreNotCountedAsChanged() async {
    let a = runner(.original, at: "/A.app")
    let engine = ScriptedEngine(
        runners: [a],
        bottles: [
            Bottle(
                name: "B", path: URL(filePath: "/bottles/B"), runner: .crossover, backend: .d3dmetal, identity: .notSet),
            Bottle(name: "C", path: URL(filePath: "/bottles/C"), runner: .crossover, backend: .dxmt, identity: .notSet),
        ],
        outcomes: [.done, .unchanged, .refused("no kept original of this build")])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    model.setSelected(true, a.path, in: .wine)
    await model.apply()
    let tally = Tally(runners: Count(changed: 1), bottles: Count(unchanged: 1, refused: 1))
    #expect(model.run == .finished(tally))
    #expect(!tally.isClean)
    #expect(tally.summary == "1 changed; bottles: 1 already done, 1 left alone")
}

@Test func doneCountsAsChangedAndAllCleanReadsAsSuch() {
    var tally = Tally()
    tally.runners.count(.done)
    tally.runners.count(.unchanged)
    #expect(tally == Tally(changed: 1, unchanged: 1))
    #expect(tally.isClean)
    #expect(Tally().summary == "Nothing to do")
}

@Test func partlyDoneChangedSomethingButIsNotClean() {
    var tally = Tally()
    tally.runners.count(.partlyDone("winemac.so left alone: unknown build"))
    #expect(tally == Tally(partlyDone: 1))
    #expect(!tally.isClean)
    #expect(tally.summary == "1 partly done")
    #expect(Outcome.partlyDone("x").changedSomething)
}

// MARK: - Sign-in navigation

@Test(arguments: [
    ("https://idmsa.apple.com/IDMSWebAuth/signin.html?path=%2Fdownload%2Fall%2F", true),
    ("https://developer.apple.com/download/all/", true),
    ("https://apple.com/", true),
    ("https://APPLE.COM/legal/", true),
    ("http://idmsa.apple.com/", false),
    ("https://apple.com.example.org/", false),
    ("https://notapple.com/", false),
    ("https://apple.com@example.org/", false),
    ("file:///etc/hosts", false),
    ("about:blank", false),
])
func signInSheetStaysOnApple(url: String, allowed: Bool) {
    #expect(AppleSession.allowsNavigation(to: URL(string: url)) == allowed)
}

@Test func noURLIsNoNavigation() {
    #expect(!AppleSession.allowsNavigation(to: nil))
}

// MARK: - Cookie values never printed

@Test func printingAJobNeverShowsACookieValue() {
    let secret = "S3CRET-cookie-value-0123456789"
    let session = AppleSession(
        cookies: [SessionCookie(name: "myacinfo", value: secret, domain: ".apple.com")], signedInAt: .distantPast)
    let job = Job.installGPTK(version: Sample.gptkVersions[0], session: session, runners: [], bottles: [])
    var dumpedJob = ""
    dump(job, to: &dumpedJob)
    var dumpedCookies = ""
    dump(session.cookies, to: &dumpedCookies)
    let printed = [
        "\(job)", String(reflecting: job), dumpedJob, "\(session)", String(reflecting: session.cookies), dumpedCookies,
    ]
    for text in printed {
        #expect(!text.contains(secret), "printed: \(text)")
    }
    #expect("\(job)".contains("myacinfo @ .apple.com"))
}

// MARK: - Direct3D 12

@Test @MainActor func direct3D12IsOffByDefaultAndNeedsABuildWithIt() async throws {
    let model = await loaded(.fresh)
    let preview = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    #expect(!model.wantsDXMTD3D12(for: preview))
    // With nothing picked the switch is judged by the build the runner
    // holds, and whether that release has it is not known before it is
    // downloaded.
    #expect(
        model.dxmtD3D12Eligibility(for: preview)
            == .unavailable(
                "Whether v0.71 has Direct3D 12 is known once it is downloaded. Recent builds of main have it."))
    model.d3d12Choices[preview.path] = true
    #expect(!model.installsDXMTD3D12(for: preview))

    model.dxmtPicks[preview.path] = Sample.dxmtBuilds.first { $0.carriesD3D12 == false }?.id
    #expect(
        model.dxmtD3D12Eligibility(for: preview)
            == .unavailable("c47d8e2 is built without Direct3D 12. Recent builds of main have it."))
    #expect(!model.installsDXMTD3D12(for: preview))

    model.dxmtPicks[preview.path] = Sample.dxmtBuilds.first { $0.carriesD3D12 == true }?.id
    #expect(model.dxmtD3D12Eligibility(for: preview) == .available)
    #expect(model.installsDXMTD3D12(for: preview))
}

@Test @MainActor func direct3D12ReachesTheJobOnlyForABuildWithIt() async {
    let model = await loaded(.fresh)
    model.d3d12Choices[Sample.crossOverPreview] = true
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    guard case .installDXMT(_, let withoutIt, _, _, _, _) = model.plannedJobs().first else {
        Issue.record("ticking a DXMT row must plan a DXMT job")
        return
    }
    #expect(!withoutIt)
    model.dxmtPicks[Sample.crossOverPreview] = Sample.dxmtBuilds.first { $0.carriesD3D12 == true }?.id
    guard case .installDXMT(_, let withIt, _, _, _, _) = model.plannedJobs().first else { return }
    #expect(withIt)
}

// MARK: - Bundle identifier

@Test func infoPlistCarriesTheBundleIdentifierConstant() throws {
    let plist = URL(filePath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .appending(path: "Bundle/Info.plist")
    let info = try #require(NSDictionary(contentsOf: plist) as? [String: Any])
    #expect(info["CFBundleIdentifier"] as? String == AppIdentity.bundleIdentifier)
    #expect(info["CFBundlePackageType"] as? String == "APPL")
    #expect(info["LSMinimumSystemVersion"] as? String == "15.0")
    #expect(AppIdentity.keychainService.hasPrefix(AppIdentity.bundleIdentifier))
}

/// The identifier names the app alone, with no person's name in it.
@Test func theBundleIdentifierIsTheApps() {
    #expect(AppIdentity.bundleIdentifier == "com.cuvee")
}

/// `just bundle` writes the justfile's `bundle_id` into the built app, so it
/// must be the same identifier the app uses for its Keychain items.
@Test func justfileBundlesTheSameIdentifier() throws {
    let justfile = URL(filePath: #filePath)
        .deletingLastPathComponent().deletingLastPathComponent().deletingLastPathComponent()
        .deletingLastPathComponent().appending(path: "justfile")
    let text = try String(contentsOf: justfile, encoding: .utf8)
    let line = try #require(text.split(separator: "\n").first { $0.hasPrefix("bundle_id := ") })
    #expect(line == "bundle_id := \"\(AppIdentity.bundleIdentifier)\"")
}
