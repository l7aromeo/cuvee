import CuveeBackend
import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// Windows processes a removed CrossOver left running: read from the bridge
// on each refresh, shown on every CrossOver page when they hold a bottle
// open, and logged once when no page shows them.

private let bottle = Sample.bottleRoot.appending(path: "D3DMetal")
private let removedCrossOver = "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/lib/wine/x86_64-windows/winedevice.exe"

private func process(_ pid: UInt32, _ files: [String]) -> CuveeKit.WineProcess {
    CuveeKit.WineProcess(pid: pid, name: "winedevice.exe", files: files)
}

private let inBottle = process(2535, [removedCrossOver, bottle.appending(path: "drive_c/windows").path(percentEncoded: false)])
private let outsideBottles = process(4100, [removedCrossOver, "/private/tmp"])

extension PreviewEngine {
    fileprivate func set(leftovers: [CuveeKit.WineProcess], runners: [CuveeKit.Runner]? = nil) {
        self.leftovers = leftovers
        if let runners { self.runners = runners }
    }

    fileprivate func add(_ bottle: CuveeKit.Bottle) {
        bottles.append(bottle)
    }
}

@MainActor
private func loaded(
    _ scenario: PreviewEngine.Scenario = .typical, leftovers: [CuveeKit.WineProcess]? = nil,
    keepRunners: ((CuveeKit.Runner) -> Bool)? = nil
) async -> (AppModel, PreviewEngine) {
    let engine = PreviewEngine(scenario: scenario, stepDelay: .zero)
    if let leftovers { await engine.set(leftovers: leftovers) }
    if let keepRunners { await engine.set(leftovers: await engine.leftovers, runners: await engine.runners.filter(keepRunners)) }
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return (model, engine)
}

@MainActor private func leftoverLines(_ model: AppModel) -> [String] {
    model.log.map(\.text).filter { $0.contains("still running") }
}

// MARK: - The sample

@Test @MainActor func theDeveloperMacsTwoDriversShowOnTheCrossOverPage() async throws {
    let (model, _) = await loaded()
    let preview = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    #expect(
        model.leftoverNote(of: preview)
            == "Wine processes from a CrossOver that is no longer installed are still running: "
            + "winedevice.exe (pid 2535), winedevice.exe (pid 92902). Force Quit them in Activity Monitor.")
    #expect(leftoverLines(model).isEmpty)
}

@Test @MainActor func aYaaglPageShowsNoLeftoverNote() async throws {
    let (model, _) = await loaded()
    let yaagl = try #require(model.runners.first { $0.kind == .yaagl })
    #expect(model.leftoverNote(of: yaagl) == nil)
}

@Test @MainActor func anotherScenarioHasNoLeftovers() async {
    let (model, _) = await loaded(.fresh)
    #expect(model.leftoverProcesses.isEmpty)
    #expect(model.runners.allSatisfy { model.leftoverNote(of: $0) == nil })
}

// MARK: - Notes and the log

@Test @MainActor func oneProcessIsNamedInTheSingular() async throws {
    let (model, _) = await loaded(leftovers: [inBottle])
    let preview = try #require(model.runners.first { $0.kind == .crossover })
    #expect(
        model.leftoverNote(of: preview)
            == "A Wine process from a CrossOver that is no longer installed is still running: "
            + "winedevice.exe (pid 2535). Force Quit it in Activity Monitor.")
}

@Test @MainActor func aProcessInNoBottleGoesToTheLogNotThePage() async throws {
    let (model, _) = await loaded(leftovers: [outsideBottles])
    let preview = try #require(model.runners.first { $0.kind == .crossover })
    #expect(model.leftoverNote(of: preview) == nil)
    #expect(
        leftoverLines(model) == [
            "A Wine process from a CrossOver that is no longer installed is still running: "
                + "winedevice.exe (pid 4100). Force Quit it in Activity Monitor."
        ])
}

@Test @MainActor func onlyTheProcessesNoPageShowsAreLogged() async {
    let (model, _) = await loaded(leftovers: [inBottle, outsideBottles])
    #expect(leftoverLines(model).count == 1)
    #expect(leftoverLines(model).first?.contains("pid 4100") == true)
    #expect(leftoverLines(model).first?.contains("pid 2535") == false)
}

@Test @MainActor func theSameLeftoversAreLoggedOnceAcrossRefreshes() async {
    let (model, engine) = await loaded(leftovers: [outsideBottles])
    await model.refresh()
    #expect(leftoverLines(model).count == 1)
    await engine.set(leftovers: [outsideBottles, process(4200, ["/private/tmp"])])
    await model.refresh()
    #expect(leftoverLines(model).count == 2)
}

@Test @MainActor func leftoversThatComeBackAreLoggedAgain() async {
    let (model, engine) = await loaded(leftovers: [outsideBottles])
    await engine.set(leftovers: [])
    await model.refresh()
    await engine.set(leftovers: [outsideBottles])
    await model.refresh()
    #expect(leftoverLines(model).count == 2)
}

@Test @MainActor func aProcessInABottleIsLoggedWhenNoCrossOverIsInstalled() async {
    let (model, _) = await loaded(leftovers: [inBottle], keepRunners: { $0.kind != .crossover })
    #expect(model.runners.allSatisfy { $0.kind == .yaagl })
    #expect(leftoverLines(model).first?.contains("pid 2535") == true)
}

@Test @MainActor func aProcessInAYaaglPrefixIsNotPutOnTheCrossOverPage() async throws {
    let prefix = URL(filePath: "/yaagl/prefix", directoryHint: .isDirectory)
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    await engine.add(
        CuveeKit.Bottle(name: "Prefix", path: prefix, runner: .yaagl, backend: .dxmt, identity: .notSet))
    await engine.set(leftovers: [process(5000, ["/yaagl/prefix/drive_c"])])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    let preview = try #require(model.runners.first { $0.kind == .crossover })
    #expect(model.leftoverNote(of: preview) == nil)
    #expect(leftoverLines(model).first?.contains("pid 5000") == true)
}

@Test @MainActor func noLeftoversShowNothing() async {
    let (model, _) = await loaded(leftovers: [])
    #expect(model.runners.allSatisfy { model.leftoverNote(of: $0) == nil })
    #expect(leftoverLines(model).isEmpty)
}

@Test(arguments: [
    ("/B/D3DMetal", "/B/D3DMetal", true),
    ("/B/D3DMetal/drive_c/windows", "/B/D3DMetal", true),
    ("/B/D3DMetal/drive_c", "/B/D3DMetal/", true),
    ("/B/D3DMetal2/drive_c", "/B/D3DMetal", false),
    ("/B", "/B/D3DMetal", false),
])
func aPathIsUnderAFolderOnlyInsideIt(path: String, root: String, under: Bool) {
    #expect(AppModel.isPath(path, under: root) == under)
}

// MARK: - From the bridge

private final class LeftoverBridge: CuveeEngine, @unchecked Sendable {
    init() { super.init(noHandle: NoHandle()) }

    required init(unsafeFromHandle handle: UInt64) { super.init(unsafeFromHandle: handle) }

    override func leftoverWineProcesses() -> [CuveeBackend.WineProcess] {
        [CuveeBackend.WineProcess(pid: 2535, name: "winedevice.exe", files: ["/Gone/CrossOver.app", "/B/D3DMetal/drive_c"])]
    }
}

@Test func theBridgesLeftoversComeAcrossWhole() async {
    #expect(
        await BackendEngine(engine: LeftoverBridge()).leftoverWineProcesses() == [
            CuveeKit.WineProcess(pid: 2535, name: "winedevice.exe", files: ["/Gone/CrossOver.app", "/B/D3DMetal/drive_c"])
        ])
}
