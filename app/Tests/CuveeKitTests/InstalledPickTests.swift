import Foundation
import Testing

@testable import CuveeKit

// The DXMT build picker starts on the build that is installed, the Direct3D
// 12 switch shows what is on disk until a DXMT change is queued, and a row
// whose picker asks for something other than what it holds says what
// ticking it does.

@MainActor
private func loaded(_ engine: any PatchEngine) async -> AppModel {
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor
private func loaded(_ scenario: PreviewEngine.Scenario) async -> AppModel {
    await loaded(PreviewEngine(scenario: scenario, stepDelay: .zero))
}

@MainActor
private func preview(_ model: AppModel) throws -> Runner {
    try #require(model.runners.first { $0.path == Sample.crossOverPreview })
}

private func build(_ shortName: String) throws -> DXMTBuild {
    try #require(Sample.dxmtBuilds.first { $0.shortName == shortName })
}

/// The sample engine with CrossOver Preview's DXMT as the test sets it.
private struct PreviewDXMT: PatchEngine {
    let inner = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let dxmt: ComponentState
    var hasD3D12 = false

    func listRunners() async throws -> [Runner] {
        try await inner.listRunners().map { runner in
            guard runner.path == Sample.crossOverPreview else { return runner }
            var changed = runner
            changed.dxmt = dxmt
            changed.dxmtHasD3D12 = hasD3D12
            return changed
        }
    }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { inner.run(job) }
}

// MARK: - Where the build picker starts

@Test @MainActor func theBuildPickerStartsOnTheInstalledBuildOfMain() async throws {
    let model = await loaded(.dxmtFromMain)
    #expect(model.chosenDXMTBuild == (try build("f0f9000")))
    #expect(model.dxmtPickerChoice == nil)
    #expect(model.installedVersion("f0f9000", in: .dxmt, queued: false) == .chosen("f0f9000"))
    #expect(
        model.eligibility(of: try preview(model), in: .dxmt)
            == .redo("Already has f0f9000. Ticking it installs it again from scratch."))
    // The build installed is chosen, so nothing offers to switch to it.
    #expect(model.dxmtD3D12Build == nil)
}

@Test @MainActor func aReleaseNewerThanTheInstalledBuildIsWhereThePickerStarts() async throws {
    let model = await loaded(PreviewDXMT(dxmt: .installed(version: "v0.74")))
    #expect(model.chosenDXMTBuild == (try build("v0.80")))
    #expect(
        model.eligibility(of: try preview(model), in: .dxmt) == .change("Ticking it installs v0.80 in place of v0.74."))
}

@Test @MainActor func runnersHoldingDifferentBuildsStartOnTheNewestRelease() async throws {
    // CrossOver holds v0.80, CrossOver Preview a build of main.
    let model = await loaded(.dxmtD3D12)
    #expect(model.installedDXMTBuild == nil)
    #expect(model.chosenDXMTBuild == (try build("v0.80")))
}

@Test @MainActor func anInstalledBuildTheListingDoesNotHoldIsNoStart() async throws {
    let model = await loaded(PreviewDXMT(dxmt: .installed(version: "0123abc")))
    #expect(model.installedDXMTBuild == nil)
    #expect(model.chosenDXMTBuild == (try build("v0.80")))
}

@Test @MainActor func aReleaseChosenBesideTheInstalledBuildStaysChosen() async throws {
    let model = await loaded(.dxmtFromMain)
    let release = try build("v0.80")
    model.dxmtPickerChoice = release.id
    #expect(model.chosenDXMTBuild == release)
    #expect(model.dxmtPickerChoice == release.id)
    #expect(
        model.eligibility(of: try preview(model), in: .dxmt)
            == .change("Ticking it installs v0.80 in place of f0f9000."))

    await model.loadDXMTBuilds()

    #expect(model.chosenDXMTBuild == release)
}

@Test @MainActor func theInstalledBuildChosenByNameIsTheDefaultAgain() async throws {
    let model = await loaded(.dxmtFromMain)
    model.chosenDXMTBuildID = try build("f0f9000").id
    #expect(model.dxmtPickerChoice == nil)

    await model.loadDXMTBuilds()

    #expect(model.chosenDXMTBuildID == nil)
}

// MARK: - The Direct3D 12 switch

@Test @MainActor func switchingToABuildWithDirect3D12QueuesNothingAndSaysHow() async throws {
    // The report's case: v0.80 chosen, "Use f0f9000 from main" pressed.
    let model = await loaded(PreviewDXMT(dxmt: .installed(version: "v0.80")))
    model.chooseDXMTD3D12Build()

    #expect(model.chosenDXMTBuild == (try build("f0f9000")))
    #expect(!model.isDXMTQueued)
    #expect(!model.dxmtD3D12Shown)
    #expect(model.dxmtD3D12Hint == "Tick DXMT to turn Direct3D 12 on.")
}

@Test @MainActor func onceDXMTIsQueuedTheSwitchShowsTheChange() async throws {
    let model = await loaded(.dxmtFromMain)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    #expect(!model.dxmtD3D12Shown)
    model.wantsDXMTD3D12 = true

    #expect(model.dxmtD3D12Shown)
    #expect(model.dxmtD3D12Hint == nil)
}

@Test @MainActor func direct3D12OnDiskShowsOnUntilAChangeTurnsItOff() async throws {
    let model = await loaded(PreviewDXMT(dxmt: .installed(version: "f0f9000"), hasD3D12: true))
    #expect(model.dxmtD3D12Shown)
    #expect(model.dxmtD3D12Hint == "Tick DXMT to turn Direct3D 12 off.")
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    model.wantsDXMTD3D12 = false

    #expect(!model.dxmtD3D12Shown)
}

@Test @MainActor func untickingTheLastDXMTRowForgetsTheSwitch() async throws {
    let model = await loaded(.dxmtFromMain)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    model.wantsDXMTD3D12 = true

    model.setSelected(false, Sample.crossOverPreview, in: .dxmt)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)

    #expect(!model.dxmtD3D12Shown)
}

// MARK: - What ticking a row does

@Test func onlyRowsThatChangeTheDiskAreTickedForEverything() {
    #expect(Eligibility.available.changesDisk)
    #expect(Eligibility.change("x").changesDisk)
    #expect(!Eligibility.redo("x").changesDisk)
    #expect(!Eligibility.unavailable("x").changesDisk)
}
