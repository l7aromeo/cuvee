import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// A pick or switch that differs from what is on disk queues its change on
// the page's runner. A pick back unticks the row only when a pick ticked it.

private let session = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")],
    signedInAt: .distantPast
)

private let preview = Sample.crossOverPreview
private let crossOver = Sample.crossOver

/// The sample engine with each runner changed as the test says.
private struct Altered: PatchEngine {
    let inner: PreviewEngine
    let change: @Sendable (inout Runner) -> Void
    var changeBottle: @Sendable (inout Bottle) -> Void = { _ in }

    func listRunners() async throws -> [Runner] {
        try await inner.listRunners().map { runner in
            var runner = runner
            change(&runner)
            return runner
        }
    }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] {
        try await inner.listBottles().map { bottle in
            var bottle = bottle
            changeBottle(&bottle)
            return bottle
        }
    }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { inner.run(job) }
}

@MainActor
private func loaded(
    _ scenario: PreviewEngine.Scenario = .typical, change: (@Sendable (inout Runner) -> Void)? = nil
) async -> AppModel {
    let inner = PreviewEngine(scenario: scenario, stepDelay: .zero)
    let engine: any PatchEngine = change.map { Altered(inner: inner, change: $0) } ?? inner
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(session), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor
private func runner(_ model: AppModel, _ path: URL) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

private func build(_ shortName: String) throws -> DXMTBuild {
    try #require(Sample.dxmtBuilds.first { $0.shortName == shortName })
}

/// CrossOver Preview's DXMT as the test sets it.
private func previewDXMT(_ state: ComponentState, d3d12: Bool = false) -> @Sendable (inout Runner) -> Void {
    { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.dxmt = state
        runner.dxmtHasD3D12 = d3d12
    }
}

// MARK: - A pick away from the disk

@Test @MainActor func pickingAnotherGPTKVersionQueuesItsInstall() async throws {
    let model = await loaded()
    #expect(model.queuedSummary == "No changes queued")
    model.pickGPTKVersion(Sample.gptkVersions[1].id, onPageOf: try runner(model, preview))
    #expect(model.isSelected(preview, in: .gptk))
    #expect(model.queuedSummary == "1 change queued for CrossOver Preview")
    #expect(model.queuedNote(of: preview, in: .gptk) == "Queued to install 4.0 beta 2 in place of 4.0 beta 3.")
    #expect(model.plannedJobs().count == 1)
}

@Test @MainActor func pickingAnotherDXMTBuildQueuesItsInstall() async throws {
    let model = await loaded(.dxmtFromMain)
    model.pickDXMTBuild(try build("v0.80").id, onPageOf: try runner(model, preview))
    #expect(model.isSelected(preview, in: .dxmt))
    #expect(model.queuedNote(of: preview, in: .dxmt) == "Queued to install v0.80 in place of f0f9000.")
}

@Test @MainActor func pickingAnotherCardQueuesTheGPUIdentity() async throws {
    // CrossOver holds the RTX 5090; the RTX 4090 is picked by default.
    let model = await loaded(.dxmtD3D12)
    let other = try runner(model, crossOver)
    #expect(!model.isSelected(crossOver, in: .wine))
    await model.pick(.rtx5090, for: other)
    // The disk holds the RTX 5090 already: nothing to queue.
    #expect(!model.isSelected(crossOver, in: .wine))
    await model.pick(.rtx4080, for: other)
    #expect(model.isSelected(crossOver, in: .wine))
    #expect(model.queuedNote(of: crossOver, in: .wine) == "Queued to report the RTX 4080 instead of the RTX 5090.")
}

@Test @MainActor func aPickTicksOnlyThePagesRunner() async throws {
    // Both CrossOvers have DXMT; the build is one choice for both.
    let model = await loaded(.dxmtD3D12)
    model.pickDXMTBuild(try build("v0.74").id, onPageOf: try runner(model, preview))
    #expect(model.isSelected(preview, in: .dxmt))
    #expect(!model.isSelected(crossOver, in: .dxmt))
}

@Test @MainActor func aPickOnARunnerThatCannotBeChangedTicksNothing() async throws {
    let model = await loaded { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.blockers = [Blocker(.running, "CrossOver Preview is running.")]
    }
    model.pickGPTKVersion(Sample.gptkVersions[1].id, onPageOf: try runner(model, preview))
    #expect(model.chosenGPTKVersion == Sample.gptkVersions[1])
    #expect(model.tickedCount == 0)
}

@Test @MainActor func picksWaitWhileARunGoes() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .milliseconds(60))
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(session), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    let page = try runner(model, preview)
    model.setSelected(true, Sample.yaaglZZZ, in: .wine)
    let apply = Task { await model.apply() }
    while !model.run.isRunning { await Task.yield() }
    model.pickGPTKVersion(Sample.gptkVersions[1].id, onPageOf: page)
    #expect(model.chosenGPTKVersionID == nil)
    #expect(!model.isSelected(preview, in: .gptk))
    model.cancelRun()
    await apply.value
}

// MARK: - A pick back

@Test @MainActor func aPickBackToTheDiskUnticksWhatAPickTicked() async throws {
    let model = await loaded()
    let page = try runner(model, preview)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, onPageOf: page)
    model.pickGPTKVersion(nil, onPageOf: page)
    #expect(!model.isSelected(preview, in: .gptk))
    #expect(model.queuedSummary == "No changes queued")
}

@Test @MainActor func aPickBackKeepsATickTheUserMade() async throws {
    // The user ticks GPTK to install the same version again from scratch.
    let model = await loaded()
    let page = try runner(model, preview)
    model.setSelected(true, preview, in: .gptk)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, onPageOf: page)
    model.pickGPTKVersion(nil, onPageOf: page)
    #expect(model.isSelected(preview, in: .gptk))
    #expect(model.queuedNote(of: preview, in: .gptk) == "Queued to do again from scratch.")
}

@Test @MainActor func aTickTheUserTookAwayIsNotGivenBackByAPickBack() async throws {
    let model = await loaded()
    let page = try runner(model, preview)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, onPageOf: page)
    model.setSelected(false, preview, in: .gptk)
    model.pickGPTKVersion(Sample.gptkVersions[2].id, onPageOf: page)
    model.setSelected(false, preview, in: .gptk)
    model.pickGPTKVersion(nil, onPageOf: page)
    #expect(!model.isSelected(preview, in: .gptk))
}

@Test @MainActor func aTickTheUserMadeAgainIsTheirs() async throws {
    // Unticked and ticked again by hand: the pick back leaves it.
    let model = await loaded()
    let page = try runner(model, preview)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, onPageOf: page)
    model.setSelected(false, preview, in: .gptk)
    model.setSelected(true, preview, in: .gptk)
    model.pickGPTKVersion(nil, onPageOf: page)
    #expect(model.isSelected(preview, in: .gptk))
}

@Test @MainActor func aSecondPickAwayKeepsTheRowUntilThePicksGoBack() async throws {
    let model = await loaded()
    let page = try runner(model, preview)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, onPageOf: page)
    model.pickGPTKVersion(Sample.gptkVersions[2].id, onPageOf: page)
    #expect(model.isSelected(preview, in: .gptk))
    model.pickGPTKVersion(nil, onPageOf: page)
    #expect(!model.isSelected(preview, in: .gptk))
}

@Test @MainActor func aPickBackToWhereItStartedUnticksARowWithNothingInstalled() async throws {
    // Nothing of DXMT on disk, so every build differs from it; the pick
    // that ticked it is undone all the same.
    let model = await loaded(change: previewDXMT(.absent))
    let page = try runner(model, preview)
    let start = model.dxmtPickerChoice
    model.pickDXMTBuild(try build("v0.74").id, onPageOf: page)
    #expect(model.isSelected(preview, in: .dxmt))
    model.pickDXMTBuild(start, onPageOf: page)
    #expect(!model.isSelected(preview, in: .dxmt))
}

@Test @MainActor func aPickBackOnAnotherPageUnticksWhatTheFirstPickTicked() async throws {
    // The version is one choice for every CrossOver.
    let model = await loaded(.twoCrossOvers)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, onPageOf: try runner(model, preview))
    model.pickGPTKVersion(nil, onPageOf: try runner(model, crossOver))
    #expect(!model.isSelected(preview, in: .gptk))
}

@Test @MainActor func aCardPickBackUnticksWhatTheCardPickTicked() async throws {
    let model = await loaded(.dxmtD3D12)
    let other = try runner(model, crossOver)
    await model.pick(.rtx4080, for: other)
    await model.pick(.rtx5090, for: other)
    #expect(!model.isSelected(crossOver, in: .wine))
}

// MARK: - Direct3D 12

@Test @MainActor func turningDirect3D12OnWithNothingQueuedQueuesDXMTOnThePage() async throws {
    let model = await loaded(.dxmtFromMain)
    let page = try runner(model, preview)
    #expect(model.canPickDXMTD3D12(onPageOf: page))
    model.pickDXMTD3D12(true, onPageOf: page)
    #expect(model.isSelected(preview, in: .dxmt))
    #expect(model.dxmtD3D12Shown)
    #expect(model.queuedNote(of: preview, in: .dxmt) == "Queued to add Direct3D 12 with f0f9000.")
    guard case .installDXMT(_, let d3d12, _, _, _) = try #require(model.plannedJobs().first) else {
        Issue.record("expected a DXMT install")
        return
    }
    #expect(d3d12)
}

@Test @MainActor func turningDirect3D12BackUnticksWhatTheSwitchTicked() async throws {
    let model = await loaded(.dxmtFromMain)
    let page = try runner(model, preview)
    model.pickDXMTD3D12(true, onPageOf: page)
    model.pickDXMTD3D12(false, onPageOf: page)
    #expect(!model.isSelected(preview, in: .dxmt))
    #expect(!model.dxmtD3D12Shown)
}

@Test @MainActor func turningDirect3D12BackKeepsADXMTTickTheUserMade() async throws {
    let model = await loaded(.dxmtFromMain)
    let page = try runner(model, preview)
    model.setSelected(true, preview, in: .dxmt)
    model.pickDXMTD3D12(true, onPageOf: page)
    model.pickDXMTD3D12(false, onPageOf: page)
    #expect(model.isSelected(preview, in: .dxmt))
}

@Test @MainActor func turningDirect3D12OffQueuesTheBuildWithoutIt() async throws {
    let model = await loaded(change: previewDXMT(.installed(version: "f0f9000"), d3d12: true))
    let page = try runner(model, preview)
    #expect(model.dxmtD3D12Shown)
    model.pickDXMTD3D12(false, onPageOf: page)
    #expect(model.isSelected(preview, in: .dxmt))
    #expect(model.queuedNote(of: preview, in: .dxmt) == "Queued to install f0f9000 without Direct3D 12.")
}

@Test @MainActor func theSwitchWaitsForABuildThatCanTakeIt() async throws {
    // v0.80 is chosen, and whether it has Direct3D 12 is not known.
    let model = await loaded(change: previewDXMT(.installed(version: "v0.80")))
    let page = try runner(model, preview)
    #expect(!model.canPickDXMTD3D12(onPageOf: page))
    model.pickDXMTD3D12(true, onPageOf: page)
    #expect(model.tickedCount == 0)
}

@Test @MainActor func theSwitchWaitsForARunnerThatCanBeChanged() async throws {
    let model = await loaded(.dxmtFromMain) { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.blockers = [Blocker(.running, "CrossOver Preview is running.")]
    }
    #expect(!model.canPickDXMTD3D12(onPageOf: try runner(model, preview)))
}

@Test @MainActor func aSwitchLeftAloneMakesNoRowAChange() async throws {
    // CrossOver has Direct3D 12 and CrossOver Preview not: the switch
    // follows neither until the user turns it.
    let model = await loaded(change: previewDXMT(.installed(version: "f0f9000"), d3d12: true))
    let page = try runner(model, preview)
    model.pickDXMTBuild(nil, onPageOf: page)
    #expect(
        model.eligibility(of: page, in: .dxmt)
            == .redo("Already has f0f9000. Ticking it installs it again from scratch."))
}

// MARK: - Checks of the disk

@Test @MainActor func aCheckThatFindsThePickInPlaceUnticksIt() async throws {
    // Another tool, or an Apply elsewhere, put the picked version in place.
    let installed = Mutex<ComponentState?>(nil)
    let model = await loaded { runner in
        guard runner.path == Sample.crossOverPreview, let gptk = installed.withLock({ $0 }) else { return }
        runner.gptk = gptk
    }
    model.pickGPTKVersion(Sample.gptkVersions[1].id, onPageOf: try runner(model, preview))
    installed.withLock { $0 = .installed(version: Sample.gptkVersions[1].version) }
    await model.refresh()
    #expect(!model.isSelected(preview, in: .gptk))
}

// MARK: - What a queued row says

@Test @MainActor func aFirstIdentityPatchSaysTheCardItWillReport() async throws {
    let model = await loaded()
    model.setSelected(true, Sample.yaaglZZZ, in: .wine)
    #expect(model.queuedNote(of: Sample.yaaglZZZ, in: .wine) == "Queued to report the RTX 4090.")
}

@Test @MainActor func aFirstInstallSaysTheVersion() async throws {
    let model = await loaded(change: previewDXMT(.absent))
    model.setSelected(true, preview, in: .dxmt)
    #expect(model.queuedNote(of: preview, in: .dxmt) == "Queued to install v0.80.")
    let page = try runner(model, preview)
    model.pickDXMTBuild(try build("f0f9000").id, onPageOf: page)
    model.pickDXMTD3D12(true, onPageOf: page)
    #expect(model.queuedNote(of: preview, in: .dxmt) == "Queued to install f0f9000 with Direct3D 12.")
}

@Test @MainActor func aFirstGPTKInstallSaysTheVersion() async throws {
    let model = await loaded { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.gptk = .stock(version: "3.0")
    }
    model.setSelected(true, preview, in: .gptk)
    #expect(model.queuedNote(of: preview, in: .gptk) == "Queued to install 4.0 beta 3.")
}

@Test @MainActor func aQueuedBottleSaysWhatItsOwnChangeDoes() async throws {
    // One bottle already holds DXMT's copies, so ticking it redoes them;
    // the line is that bottle's, not another's.
    let first = Mutex<URL?>(nil)
    let changeBottle: @Sendable (inout Bottle) -> Void = { bottle in
        guard bottle.backend == .dxmt else { return }
        let isFirst = first.withLock { seen in
            if seen == nil { seen = bottle.path }
            return seen == bottle.path
        }
        if isFirst { bottle.mirrorParts = [WinePart("nvapi64.dll", .patched, copier: .dxmt)] }
    }
    let engine = Altered(
        inner: PreviewEngine(scenario: .typical, stepDelay: .zero), change: { _ in }, changeBottle: changeBottle)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(session), isSampleData: true)
    await model.refresh()
    let target = try #require(first.withLock { $0 })
    model.setSelected(true, target, in: .dxmt)
    #expect(model.queuedNote(of: target, in: .dxmt) == "Queued to do again from scratch.")
    #expect(model.queuedNote(of: preview, in: .dxmt) == nil)
}

/// The sample engine, whose Apple listing leaves out one version once the
/// test says so.
private final class ShrinkingListing: PatchEngine {
    let inner = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let dropped = Mutex<String?>(nil)

    func listRunners() async throws -> [Runner] { try await inner.listRunners() }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        let reply = await inner.listGPTKVersions(session: session)
        let dropped = dropped.withLock { $0 }
        return AppleReply(reply.result.map { $0.filter { $0.id != dropped } }, cookies: reply.cookies)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { inner.run(job) }
}

@Test @MainActor func aPickedVersionAppleNoLongerListsUnticksWhatItTicked() async throws {
    // The pick gives way to the latest, which is what is installed.
    let engine = ShrinkingListing()
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(session), isSampleData: true)
    await model.refresh()
    let picked = Sample.gptkVersions[1].id
    model.pickGPTKVersion(picked, onPageOf: try runner(model, preview))
    #expect(model.isSelected(preview, in: .gptk))
    engine.dropped.withLock { $0 = picked }
    await model.loadGPTKVersions()
    #expect(model.chosenGPTKVersionID == nil)
    #expect(!model.isSelected(preview, in: .gptk))
}
