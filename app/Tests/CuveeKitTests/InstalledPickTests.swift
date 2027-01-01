import Foundation
import Testing

@testable import CuveeKit

// Each runner's DXMT build picker starts on the newest release and its badge
// names the build that runner holds; its Direct3D 12 switch shows what is on
// disk until a DXMT change is queued, and a row whose picker asks for
// something other than what it holds says what the change does.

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

@Test @MainActor func thePickerStartsOnTheNewestReleaseBesideABuildOfMain() async throws {
    let model = await loaded(.dxmtFromMain)
    let preview = try preview(model)
    #expect(model.chosenDXMTBuild(for: preview) == (try build("v0.80")))
    #expect(model.dxmtPickerChoice(of: preview) == nil)
    // The badge names the build the runner has.
    #expect(model.badgeText(of: preview.dxmt, in: .dxmt, of: preview.path, queued: false) == "f0f9000 · v0.80 is older")
    // The default is no pick: nothing is queued.
    #expect(model.eligibility(of: preview, in: .dxmt) == .change("install v0.80 in place of f0f9000"))
    #expect(model.tickedCount == 0)
}

@Test @MainActor func thePickerStartsOnTheNewestReleaseBesideAnOlderOne() async throws {
    let model = await loaded(PreviewDXMT(dxmt: .installed(version: "v0.74")))
    let preview = try preview(model)
    #expect(model.chosenDXMTBuild(for: preview) == (try build("v0.80")))
    #expect(model.badgeText(of: preview.dxmt, in: .dxmt, of: preview.path, queued: false) == "v0.74 · v0.80 is newer")
    #expect(model.tickedCount == 0)
}

@Test @MainActor func aRunnerOnTheNewestReleaseHasItChosen() async throws {
    let model = await loaded(PreviewDXMT(dxmt: .installed(version: "v0.80")))
    let preview = try preview(model)
    #expect(model.chosenDXMTBuild(for: preview) == (try build("v0.80")))
    #expect(model.badgeText(of: preview.dxmt, in: .dxmt, of: preview.path, queued: false) == "v0.80")
}

@Test @MainActor func runnersHoldingDifferentBuildsBothStartOnTheNewestRelease() async throws {
    // CrossOver holds v0.80, CrossOver Preview a build of main.
    let model = await loaded(.dxmtD3D12)
    let crossOver = try #require(model.runners.first { $0.path == Sample.crossOver })
    #expect(model.chosenDXMTBuild(for: crossOver) == (try build("v0.80")))
    #expect(model.chosenDXMTBuild(for: try preview(model)) == (try build("v0.80")))
}

@Test @MainActor func aYaaglEditionsBadgeNamesItsOwnBuildBesideACrossOverOnMain() async throws {
    // CrossOver Preview holds f0f9000, Yaagl OS the v0.74 it shipped
    // with. The Yaagl page named CrossOver's build. Each page's picker
    // starts on the newest release; each badge names its runner's build.
    let model = await loaded(.dxmtFromMain)
    let yaagl = try #require(model.runners.first { $0.path == Sample.yaagl })
    let preview = try preview(model)
    #expect(model.chosenDXMTBuild(for: yaagl) == (try build("v0.80")))
    #expect(model.chosenDXMTBuild(for: preview) == (try build("v0.80")))
    #expect(model.dxmtPickerChoice(of: yaagl) == nil)
    #expect(model.badgeText(of: yaagl.dxmt, in: .dxmt, of: yaagl.path, queued: false) == "Shipped v0.74")
    #expect(model.badgeText(of: preview.dxmt, in: .dxmt, of: preview.path, queued: false) == "f0f9000 · v0.80 is older")
}

/// Its picker shows "Choose a build", so the badge names no build as chosen
/// before one is.
@Test @MainActor func anInstalledBuildTheListingDoesNotHoldIsNamedOnItsBadge() async throws {
    let model = await loaded(PreviewDXMT(dxmt: .installed(version: "0123abc")))
    let preview = try preview(model)
    #expect(model.chosenDXMTBuild(for: preview) == (try build("v0.80")))
    #expect(model.badgeText(of: preview.dxmt, in: .dxmt, of: preview.path, queued: false) == "0123abc")
    model.pickDXMTBuild(nil, for: preview)
    #expect(model.badgeText(of: preview.dxmt, in: .dxmt, of: preview.path, queued: true) == "0123abc → v0.80")
}

@Test @MainActor func aReleasePickedBesideTheInstalledBuildStaysPicked() async throws {
    let model = await loaded(.dxmtFromMain)
    let preview = try preview(model)
    let release = try build("v0.74")
    model.setDXMTPick(release.id, for: preview)
    #expect(model.chosenDXMTBuild(for: preview) == release)
    #expect(model.dxmtPickerChoice(of: preview) == release.id)
    #expect(model.eligibility(of: preview, in: .dxmt) == .change("install v0.74 in place of f0f9000"))

    await model.loadDXMTBuilds()

    #expect(model.chosenDXMTBuild(for: preview) == release)
}

@Test @MainActor func theDefaultPickedByNameIsNoPick() async throws {
    let model = await loaded(.dxmtFromMain)
    let preview = try preview(model)
    model.dxmtPicks[preview.path] = try build("v0.80").id
    #expect(model.dxmtPickerChoice(of: preview) == nil)

    await model.loadDXMTBuilds()

    #expect(model.dxmtPicks[preview.path] == nil)
}

// MARK: - The Direct3D 12 switch

@Test @MainActor func switchingToABuildWithDirect3D12QueuesItOnThePage() async throws {
    // The report's case: v0.80 chosen, "Use f0f9000 from main" pressed.
    let model = await loaded(PreviewDXMT(dxmt: .installed(version: "v0.80")))
    let preview = try preview(model)
    model.chooseDXMTD3D12Build(for: preview)

    #expect(model.chosenDXMTBuild(for: preview) == (try build("f0f9000")))
    #expect(model.isSelected(Sample.crossOverPreview, in: .dxmt))
    #expect(model.dxmtD3D12Shown(for: preview))
}

@Test @MainActor func onceDXMTIsQueuedTheSwitchShowsTheChange() async throws {
    let model = await loaded(.dxmtFromMain)
    let preview = try preview(model)
    model.setDXMTPick(try build("f0f9000").id, for: preview)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    #expect(!model.dxmtD3D12Shown(for: preview))
    model.d3d12Choices[preview.path] = true

    #expect(model.dxmtD3D12Shown(for: preview))
}

@Test @MainActor func direct3D12OnDiskShowsOnUntilAChangeTurnsItOff() async throws {
    let model = await loaded(PreviewDXMT(dxmt: .installed(version: "f0f9000"), hasD3D12: true))
    let preview = try preview(model)
    #expect(model.dxmtD3D12Shown(for: preview))
    model.setDXMTPick(try build("f0f9000").id, for: preview)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    model.d3d12Choices[preview.path] = false

    #expect(!model.dxmtD3D12Shown(for: preview))
}

@Test @MainActor func untickingTheDXMTRowForgetsItsSwitch() async throws {
    let model = await loaded(.dxmtFromMain)
    let preview = try preview(model)
    model.setDXMTPick(try build("f0f9000").id, for: preview)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    model.d3d12Choices[preview.path] = true
    #expect(model.dxmtD3D12Shown(for: preview))

    model.setSelected(false, Sample.crossOverPreview, in: .dxmt)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)

    #expect(!model.dxmtD3D12Shown(for: preview))
}

// MARK: - What ticking a row does

@Test func onlyRowsThatChangeTheDiskAreTickedForEverything() {
    #expect(Eligibility.available.changesDisk)
    #expect(Eligibility.change("x").changesDisk)
    #expect(!Eligibility.redo("x").changesDisk)
    #expect(!Eligibility.unavailable("x").changesDisk)
}
