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
    func listGPTKVersions(session: AppleSession) async throws -> [GPTKVersion] { [] }
    func listDXMTBuilds() async throws -> [DXMTBuild] { [] }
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
        backend: .d3dmetal, identity: .notSet, gptk: installed, dxmt: installed)
    let reasons: [PatchSection: String] = unavailable ? [.gptk: "not yet", .dxmt: "not yet"] : [:]
    let model = AppModel(
        engine: ScriptedEngine(unavailableSections: reasons), sessionStore: MemorySessionStore(), isSampleData: true)

    for section in [PatchSection.gptk, .dxmt] {
        #expect(model.canRestore(runner: gptkRunner, in: section) == !unavailable)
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
    #expect(model.canRestore(runner: runner(state, at: "/A.app"), in: .wine))
}

@Test @MainActor func blockerShowsTheEngineSentenceAsItIs() async {
    let model = AppModel(engine: ScriptedEngine(), sessionStore: MemorySessionStore(), isSampleData: true)
    var blocked = runner(.original, at: "/A.app")
    let sentence = "CrossOver Preview: could not check whether it is running (ps failed). Try again."
    blocked.blockers = [Blocker(.cannotCheckRunning, sentence)]
    #expect(model.eligibility(of: blocked, in: .wine) == .unavailable(sentence))
    #expect(!model.canRestore(runner: blocked, in: .wine))
}

// MARK: - Bottles in Wine jobs

/// The engine decides which bottles a Wine job changes; the model passes the
/// whole family and shows what the engine said about each.
@Test @MainActor func restoreTakesTheWholeFamilyAndShowsTheEnginesRefusal() async {
    let restoring = runner(.patched, at: "/A.app")
    let other = runner(.patched, at: "/B.app")
    func bottle(_ name: String, _ identity: BottleIdentity) -> Bottle {
        Bottle(name: name, path: URL(filePath: "/bottles/\(name)"), runner: .crossover, backend: .d3dmetal, identity: identity)
    }
    let yaaglPrefix = Bottle(
        name: "Prefix", path: URL(filePath: "/yaagl/prefix"), runner: .yaagl, backend: .dxmt, identity: .notSet)
    let kept = "Left alone, because Wine of B still reports the identity."
    let engine = ScriptedEngine(
        runners: [restoring, other],
        bottles: [bottle("Set", .set), bottle("NotSet", .notSet), bottle("Other", .notApplicable(reason: "wined3d")), yaaglPrefix],
        outcomes: [.done, .refused(kept), .refused(kept), .refused(kept)])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await model.restore(restoring.path, in: .wine)
    #expect(engine.jobs == [
        .restoreWineIdentity(
            runner: restoring.path,
            bottles: ["Set", "NotSet", "Other"].map { URL(filePath: "/bottles/\($0)") })
    ])
    #expect(model.results[ResultKey(.wine, URL(filePath: "/bottles/Set"))] == .refused(kept))
    #expect(model.run == .finished(Tally(changed: 1, refused: 3)))
}

@Test @MainActor func applyTakesTheWholeFamily() async {
    let model = await loaded(.allStates)
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    guard case .applyWineIdentity(_, let bottles) = model.plannedJobs().first else {
        Issue.record("ticking a runner must plan a Wine job")
        return
    }
    #expect(bottles.map(\.lastPathComponent) == ["D3DMetal", "Locked", "DXMT", "Old Games"])
}

// MARK: - Counting results

@Test @MainActor func unchangedAndRefusedAreNotCountedAsChanged() async {
    let a = runner(.original, at: "/A.app")
    let engine = ScriptedEngine(
        runners: [a],
        bottles: [
            Bottle(name: "B", path: URL(filePath: "/bottles/B"), runner: .crossover, backend: .d3dmetal, identity: .notSet),
            Bottle(name: "C", path: URL(filePath: "/bottles/C"), runner: .crossover, backend: .dxmt, identity: .notSet),
        ],
        outcomes: [.done, .unchanged, .refused("no kept original of this build")])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    model.setSelected(true, a.path, in: .wine)
    await model.apply()
    let tally = Tally(changed: 1, unchanged: 1, refused: 1)
    #expect(model.run == .finished(tally))
    #expect(!tally.isClean)
    #expect(tally.summary == "1 changed, 1 already done, 1 left alone")
}

@Test func doneCountsAsChangedAndAllCleanReadsAsSuch() {
    var tally = Tally()
    tally.count(.done)
    tally.count(.unchanged)
    #expect(tally == Tally(changed: 1, unchanged: 1))
    #expect(tally.isClean)
    #expect(Tally().summary == "Nothing to do")
}

@Test func partlyDoneChangedSomethingButIsNotClean() {
    var tally = Tally()
    tally.count(.partlyDone("winemac.so left alone: unknown build"))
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

@Test @MainActor func direct3D12IsOffByDefaultAndNeedsABuildWithIt() async {
    let model = await loaded(.fresh)
    #expect(!model.wantsDXMTD3D12)
    // The latest release is built without it.
    #expect(model.dxmtD3D12Eligibility == .unavailable("v0.80 is built without Direct3D 12."))
    model.wantsDXMTD3D12 = true
    #expect(!model.installsDXMTD3D12)

    model.chosenDXMTBuildID = Sample.dxmtBuilds[1].id
    #expect(model.dxmtD3D12Eligibility == .available)
    #expect(model.installsDXMTD3D12)
}

@Test @MainActor func direct3D12ReachesTheJobOnlyForABuildWithIt() async {
    let model = await loaded(.fresh)
    model.wantsDXMTD3D12 = true
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    guard case .installDXMT(_, let withoutIt, _, _) = model.plannedJobs().first else {
        Issue.record("ticking a DXMT row must plan a DXMT job")
        return
    }
    #expect(!withoutIt)
    model.chosenDXMTBuildID = Sample.dxmtBuilds[1].id
    guard case .installDXMT(_, let withIt, _, _) = model.plannedJobs().first else { return }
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
