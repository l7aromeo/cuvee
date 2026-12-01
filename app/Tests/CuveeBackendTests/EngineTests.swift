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
/// the tests, and a job on this bundle finds nothing to patch.
private struct World {
    let root: URL

    init() throws {
        root = FileManager.default.temporaryDirectory.appending(path: "cuvee-\(UUID().uuidString)")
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

    var engine: CuveeEngine {
        CuveeEngine.inFolders(home: Self.path(home), applications: [Self.path(applications)])
    }

    func remove() {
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

    func step(text: String) {
        lock.withLock { heardSteps.append(text) }
    }

    func log(line: String) {
        lock.withLock { heardLines.append(line) }
    }

    func targetFinished(path: String, outcome: TargetOutcome) {
        lock.withLock { heardFinished.append((path, outcome)) }
    }

    var steps: [String] { lock.withLock { heardSteps } }
    var lines: [String] { lock.withLock { heardLines } }
    var finished: [(path: String, outcome: TargetOutcome)] { lock.withLock { heardFinished } }
}

@Test func runnersAndBottlesArriveAsTheEngineReadThem() throws {
    let world = try World()
    defer { world.remove() }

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
    defer { world.remove() }
    try world.addYaagl()
    let yaagl = World.path(world.yaagl)
    let bottle = World.path(world.bottle)

    let runner = try #require(world.engine.runners().last)
    #expect(runner.kind == .yaagl)
    #expect(runner.name == "Yaagl OS")
    #expect(runner.path == yaagl)
    #expect(runner.renderBackend == .dxmt)

    do {
        _ = try world.engine.applyIdentity(runner: yaagl, bottles: [bottle], listener: Heard())
        Issue.record("a bottle was accepted for a runner that has none")
    } catch let EngineError.NoBottles(path, runner, message) {
        #expect(path == bottle)
        #expect(runner == yaagl)
        #expect(message.contains(bottle))
    }
}

@Test func aPathThatIsNoRunnerThrowsTheEnginesSentence() throws {
    let world = try World()
    defer { world.remove() }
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
    defer { world.remove() }
    let heard = Heard()

    let report = try world.engine.applyIdentity(
        runner: World.path(world.app), bottles: [World.path(world.bottle)], listener: heard)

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
    defer { world.remove() }
    let heard = Heard()

    #expect(throws: EngineError.self) {
        try world.engine.restoreIdentity(
            runner: World.path(world.home), bottles: [World.path(world.bottle)], listener: heard)
    }
    #expect(heard.steps.isEmpty)
    #expect(heard.lines.isEmpty)
    #expect(heard.finished.isEmpty)
}
