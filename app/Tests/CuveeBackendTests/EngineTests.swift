import CuveeBackend
import Foundation
import Testing

@Test func engineVersionIsAnsweredByRust() {
    // Three dot-separated numbers: the Cargo package version of cuvee-core.
    #expect(Engine.version.wholeMatch(of: /\d+\.\d+\.\d+/) != nil)
}

/// A made-up home with its own applications folder, holding a CrossOver
/// bundle with no Wine in it and one bottle, and a Yaagl folder where a test
/// adds one. The engine never sees what is installed on the machine running
/// the tests, and a job on this bundle finds nothing to patch. Its folder
/// goes when the world is released.
private final class World: Sendable {
    let root: URL

    init() throws {
        root = scratchFolder()
        let support = app.appending(path: "Contents/SharedSupport/CrossOver")
        try FileManager.default.createDirectory(at: support, withIntermediateDirectories: true)
        try Self.infoPlist.write(to: app.appending(path: "Contents/Info.plist"), atomically: true, encoding: .utf8)
        try FileManager.default.createDirectory(at: bottle, withIntermediateDirectories: true)
        try Self.bottleConf.write(to: bottle.appending(path: "cxbottle.conf"), atomically: true, encoding: .utf8)
    }

    var home: URL { root.appending(path: "home") }
    var applications: URL { root.appending(path: "Applications") }
    var app: URL { applications.appending(path: "CrossOver.app") }
    var bottle: URL { home.appending(path: "Library/Application Support/CrossOver/Bottles/Games") }

    var yaagl: URL { home.appending(path: "Library/Application Support/Yaagl OS") }

    /// Adds a Yaagl folder with an empty Wine in it, and its launcher app,
    /// whose script runs that Wine build with DXMT.
    func addYaagl() throws {
        let files = FileManager.default
        try files.createDirectory(at: yaagl.appending(path: "wine"), withIntermediateDirectories: true)
        try files.createDirectory(at: yaagl.appending(path: ".storage"), withIntermediateDirectories: true)
        try Self.yaaglWineTag.write(
            to: yaagl.appending(path: ".storage/wine_tag.neustorage"), atomically: true, encoding: .utf8)
        let resources = applications.appending(path: "Yaagl OS.app/Contents/Resources")
        try files.createDirectory(at: resources, withIntermediateDirectories: true)
        try "[{id:\"\(Self.yaaglWineTag)\",renderBackend:\"dxmt\"}]".write(
            to: resources.appending(path: "resources.neu"), atomically: true, encoding: .utf8)
    }

    /// The made-up Yaagl folder's name for its Wine build.
    static let yaaglWineTag = "1.0-made-up"

    /// The macOS the engine runs as, one whose D3DMetal keeps DLSS on, so
    /// no answer depends on the Mac running the tests.
    static let macOSMajor: UInt32 = 26

    var engine: CuveeEngine { engine(keys: Keys()) }

    func engine(keys: Keys) -> CuveeEngine {
        CuveeEngine.inFolders(
            home: Self.path(home), applications: [Self.path(applications)], keyStore: keys,
            macosMajor: Self.macOSMajor)
    }

    deinit {
        try? FileManager.default.removeItem(at: root)
    }

    static func path(_ url: URL) -> String {
        url.path(percentEncoded: false)
    }

    static let infoPlist = """
        <?xml version="1.0" encoding="UTF-8"?>
        <!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
        <plist version="1.0">
        <dict>
        <key>CFBundleIdentifier</key>
        <string>com.codeweavers.CrossOver</string>
        <key>CFBundleVersion</key>
        <string>27.0.0.1</string>
        </dict>
        </plist>

        """

    static let bottleConf = """
        [Bottle]
        "WineArch" = "win64"

        [EnvironmentVariables]
        "CX_GRAPHICS_BACKEND" = "d3dmetal"

        """
}

/// Collects what a job tells its listener. The engine calls it from the
/// thread the job runs on.
private final class Heard: JobListener, @unchecked Sendable {
    private let lock = NSLock()
    private var heardSteps: [String] = []
    private var heardLines: [String] = []
    private var heardFinished: [(path: String, outcome: TargetOutcome)] = []
    private var heardProgress: [(done: UInt64, total: UInt64?)] = []

    func step(text: String) {
        lock.withLock { heardSteps.append(text) }
    }

    func log(line: String) {
        lock.withLock { heardLines.append(line) }
    }

    func targetFinished(path: String, outcome: TargetOutcome) {
        lock.withLock { heardFinished.append((path, outcome)) }
    }

    func progress(done: UInt64, total: UInt64?) {
        lock.withLock { heardProgress.append((done, total)) }
    }

    var steps: [String] { lock.withLock { heardSteps } }
    var lines: [String] { lock.withLock { heardLines } }
    var finished: [(path: String, outcome: TargetOutcome)] { lock.withLock { heardFinished } }
    var heardNothing: Bool {
        lock.withLock { heardSteps.isEmpty && heardLines.isEmpty && heardFinished.isEmpty && heardProgress.isEmpty }
    }
}

/// A key store in memory, as the Keychain would be, that fails with
/// `failure` when one is given.
private final class Keys: KeyStore, @unchecked Sendable {
    private let lock = NSLock()
    private var key: Data?
    private let failure: String?

    init(failure: String? = nil) {
        self.failure = failure
    }

    func load() throws -> Data? {
        if let failure { throw KeyStoreError.Failed(message: failure) }
        return lock.withLock { key }
    }

    func save(key: Data) throws {
        if let failure { throw KeyStoreError.Failed(message: failure) }
        lock.withLock { self.key = key }
    }
}

/// Cookies of each kind the jar keeps; the values are made up.
private let madeUpCookies = [
    AppleCookie(name: "myacinfo", value: "made-up-session", domain: "apple.com", path: "/", expires: nil),
    AppleCookie(
        name: "DSESSIONID", value: "\"made-up-quoted\"", domain: "developer.apple.com",
        path: "/services-account", expires: 1_900_000_000),
]

/// A release as the engine lists one; the path is made up.
private let madeUpRelease = GptkRelease(
    name: "Evaluation environment for Windows games 4.0 beta 3", version: "4.0 beta 3",
    date: ListingDate(year: 2026, month: 10, day: 7, hour: 18, minute: 5),
    remotePath: "/Developer_Tools/made_up/made_up.dmg")

@Test func runnersAndBottlesArriveAsTheEngineReadThem() throws {
    let world = try World()

    let runners = world.engine.runners()
    #expect(runners.count == 1)
    let runner = try #require(runners.first)
    #expect(runner.kind == .crossOver)
    #expect(runner.name == "CrossOver")
    #expect(runner.path == World.path(world.app))
    #expect(runner.version == "27.0.0.1")
    #expect(runner.wine.summary == .missing)
    #expect(runner.blockers.isEmpty)

    let bottles = try world.engine.bottles()
    #expect(bottles.count == 1)
    let bottle = try #require(bottles.first)
    #expect(bottle.name == "Games")
    #expect(bottle.backend == .d3dMetal)
    #expect(bottle.identity == .notSet)
    #expect(bottle.family == .crossOver)
}

@Test func aYaaglFolderArrivesAsARunnerThatTakesNoBottles() throws {
    let world = try World()
    try world.addYaagl()
    let yaagl = World.path(world.yaagl)
    let bottle = World.path(world.bottle)

    let runner = try #require(world.engine.runners().last)
    #expect(runner.kind == .yaagl)
    #expect(runner.name == "Yaagl OS")
    #expect(runner.path == yaagl)
    #expect(runner.renderBackend == .dxmt)

    do {
        _ = try world.engine.applyIdentity(runner: yaagl, bottles: [bottle], card: .rtx4090, listener: Heard())
        Issue.record("a bottle was accepted for a runner that has none")
    } catch let EngineError.NoBottles(path, runner, message) {
        #expect(path == bottle)
        #expect(runner == yaagl)
        #expect(message.contains(bottle))
    }
}

@Test func aPathThatIsNoRunnerThrowsTheEnginesSentence() throws {
    let world = try World()
    let elsewhere = World.path(world.home)

    do {
        _ = try world.engine.inspectRunner(path: elsewhere)
        Issue.record("a folder that is no runner was accepted")
    } catch let EngineError.NotRunner(path, message) {
        #expect(path == elsewhere)
        #expect(message.contains(elsewhere))
    }
}

@Test func aJobCallsTheSwiftListenerOncePerTargetAndInOrder() throws {
    let world = try World()
    let heard = Heard()

    let report = try world.engine.applyIdentity(
        runner: World.path(world.app), bottles: [World.path(world.bottle)], card: .rtx4090, listener: heard)

    let bottle = try #require(report.bottles.first)
    // The bundle has no Wine, so nothing reports the identity and the engine
    // leaves the bottle alone.
    guard case .refused(let reason) = bottle.outcome else {
        Issue.record("the bottle was not left alone: \(bottle.outcome)")
        return
    }
    #expect(reason.hasPrefix("Left alone"))

    #expect(heard.steps.first == "Patching Wine")
    #expect(!heard.lines.isEmpty)
    #expect(heard.finished.map(\.path) == [report.runner.path, bottle.path])
    #expect(heard.finished.map(\.outcome) == [report.runner.outcome, bottle.outcome])
}

@Test func aJobOnWhatIsNoRunnerThrowsBeforeTheListenerHearsAnything() throws {
    let world = try World()
    let heard = Heard()

    #expect(throws: EngineError.self) {
        try world.engine.restoreIdentity(
            runner: World.path(world.home), bottles: [World.path(world.bottle)], listener: heard)
    }
    #expect(heard.steps.isEmpty)
    #expect(heard.lines.isEmpty)
    #expect(heard.finished.isEmpty)
}

@Test func aCookieJarGivesBackTheCookiesSwiftMadeItWith() throws {
    let jar = try CookieJar(cookies: madeUpCookies)
    #expect(jar.cookies() == madeUpCookies)
}

@Test func anInstallCancelledBeforeItStartsThrowsCancelledWithoutAskingApple() throws {
    let world = try World()
    let heard = Heard()
    let jar = try CookieJar(cookies: madeUpCookies)
    let cancel = CancelToken()
    cancel.cancel()

    #expect {
        try world.engine.installGptk(
            apps: [RunnerCard(runner: World.path(world.app), card: .rtx4090)], bottles: nil, release: madeUpRelease,
            jar: jar, listener: heard,
            cancel: cancel)
    } throws: { error in
        guard case EngineError.Cancelled = error else { return false }
        return true
    }
    #expect(heard.heardNothing)
    #expect(jar.cookies() == madeUpCookies)
}

@Test func aSwiftKeyStoreFailureStopsAnInstallWithItsSentence() throws {
    let world = try World()
    let heard = Heard()
    let jar = try CookieJar(cookies: madeUpCookies)

    #expect {
        try world.engine(keys: Keys(failure: "The Keychain is locked.")).installGptk(
            apps: [RunnerCard(runner: World.path(world.app), card: .rtx4090)], bottles: nil, release: madeUpRelease,
            jar: jar, listener: heard,
            cancel: CancelToken())
    } throws: { error in
        guard case EngineError.Failed(let message) = error else { return false }
        return message.contains("The Keychain is locked.")
    }
    // Only the step that says the run waits on the Keychain.
    #expect(heard.steps == ["Waiting for the Keychain to open Cuvee's signing key"])
    #expect(heard.lines.isEmpty && heard.finished.isEmpty)
}
