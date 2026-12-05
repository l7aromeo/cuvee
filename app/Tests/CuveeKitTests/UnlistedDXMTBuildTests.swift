import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// A CrossOver holding a DXMT build that DXMT's listing no longer has, such as
// a build of main that aged out: its Build picker shows no build as chosen
// until one is, and any choice, the newest release included, queues the
// install that lets Direct3D 12 change.

private let crossOver = URL(filePath: "/made-up/Applications/CrossOver.app")
private let aged = "f0f9000"
private let latest = DXMTBuild(
    source: .release(tag: "v0.80"), date: Date(timeIntervalSince1970: 1_800_000_000), subject: "v0.80",
    carriesD3D12: true)
private let older = DXMTBuild(
    source: .release(tag: "v0.79"), date: Date(timeIntervalSince1970: 1_790_000_000), subject: "v0.79",
    carriesD3D12: true)
private let waiting =
    "f0f9000 is not among DXMT's listed builds. Choose a build in Build above to change Direct3D 12."

/// One CrossOver whose DXMT the test sets, and a listing of two releases.
private final class OneCrossOver: PatchEngine {
    let dxmt: Mutex<ComponentState>

    init(_ dxmt: ComponentState) { self.dxmt = Mutex(dxmt) }

    private var runner: Runner {
        Runner(
            kind: .crossover, name: "CrossOver", path: crossOver, version: "26.3.0", wine: .original,
            dxmt: dxmt.withLock { $0 })
    }

    func listRunners() async throws -> [Runner] { [runner] }
    func inspectRunner(at url: URL) async throws -> Runner { runner }
    func listBottles() async throws -> [Bottle] { [] }
    func inspectBottle(at url: URL) async throws -> Bottle { throw EngineError.notImplemented("no bottles") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: [latest, older]) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { AsyncThrowingStream { $0.finish() } }
}

@MainActor private func loaded(_ engine: OneCrossOver) async -> AppModel {
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor private func page(_ model: AppModel) throws -> Runner {
    try #require(model.runners.first { $0.path == crossOver })
}

@Test @MainActor func thePickerStartsOnChooseABuild() async throws {
    let model = await loaded(OneCrossOver(.installed(version: aged)))
    let runner = try page(model)
    #expect(model.awaitsDXMTBuild(for: runner))
    #expect(model.dxmtPickerChoice(of: runner) == AppModel.unchosenDXMTBuild)
    #expect(model.dxmtD3D12Eligibility(for: runner) == .unavailable(waiting))
    #expect(!model.canPickDXMTD3D12(for: runner))
}

@Test @MainActor func choosingTheNewestReleaseTicksTheRowAndFreesTheSwitch() async throws {
    let model = await loaded(OneCrossOver(.installed(version: aged)))
    model.pickDXMTBuild(nil, for: try page(model))
    let runner = try page(model)
    #expect(model.isSelected(crossOver, in: .dxmt))
    #expect(!model.awaitsDXMTBuild(for: runner))
    #expect(model.dxmtPickerChoice(of: runner) == nil)
    #expect(model.canPickDXMTD3D12(for: runner))
}

@Test @MainActor func choosingAnotherBuildTicksTheRowAndFreesTheSwitch() async throws {
    let model = await loaded(OneCrossOver(.installed(version: aged)))
    model.pickDXMTBuild(older.id, for: try page(model))
    let runner = try page(model)
    #expect(model.isSelected(crossOver, in: .dxmt))
    #expect(model.dxmtPickerChoice(of: runner) == older.id)
    #expect(model.canPickDXMTD3D12(for: runner))
}

@Test @MainActor func theWaitingLineGoesOnceABuildIsChosen() async throws {
    let model = await loaded(OneCrossOver(.installed(version: aged)))
    #expect(model.dxmtD3D12Eligibility(for: try page(model)) == .unavailable(waiting))
    model.pickDXMTBuild(nil, for: try page(model))
    #expect(model.dxmtD3D12Eligibility(for: try page(model)) == .available)
}

@Test @MainActor func goingBackToTheNewestReleaseKeepsTheRowTicked() async throws {
    let model = await loaded(OneCrossOver(.installed(version: aged)))
    model.pickDXMTBuild(older.id, for: try page(model))
    model.pickDXMTBuild(nil, for: try page(model))
    let runner = try page(model)
    #expect(model.isSelected(crossOver, in: .dxmt))
    #expect(model.dxmtPickerChoice(of: runner) == nil)
}

@Test @MainActor func theNewestReleaseChosenOutlivesAFreshListing() async throws {
    let model = await loaded(OneCrossOver(.installed(version: aged)))
    model.pickDXMTBuild(nil, for: try page(model))
    await model.refresh()
    let runner = try page(model)
    #expect(model.isSelected(crossOver, in: .dxmt))
    #expect(model.dxmtPickerChoice(of: runner) == nil)
}

@Test @MainActor func aRunnerOnAListedBuildStartsOnTheDefaultAsBefore() async throws {
    let model = await loaded(OneCrossOver(.installed(version: older.shortName)))
    let runner = try page(model)
    #expect(!model.awaitsDXMTBuild(for: runner))
    #expect(model.dxmtPickerChoice(of: runner) == nil)
    model.pickDXMTBuild(nil, for: runner)
    #expect(!model.isSelected(crossOver, in: .dxmt))
}

@Test @MainActor func afterApplyThePickerStaysOnTheAppliedBuild() async throws {
    let engine = OneCrossOver(.installed(version: aged))
    let model = await loaded(engine)
    model.pickDXMTBuild(older.id, for: try page(model))
    engine.dxmt.withLock { $0 = .installed(version: older.shortName) }
    await model.apply()
    let runner = try page(model)
    #expect(model.runners.first?.dxmt == .installed(version: older.shortName))
    #expect(!model.awaitsDXMTBuild(for: runner))
    #expect(model.dxmtPickerChoice(of: runner) == older.id)
}
