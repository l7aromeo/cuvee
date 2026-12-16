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
    _ scenario: PreviewEngine.Scenario = .typical, cards: [URL: Card] = [:],
    change: (@Sendable (inout Runner) -> Void)? = nil
) async -> AppModel {
    let inner = PreviewEngine(scenario: scenario, stepDelay: .zero)
    let engine: any PatchEngine = change.map { Altered(inner: inner, change: $0) } ?? inner
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(session), cardStore: MemoryCardStore(cards),
        isSampleData: true)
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
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: try runner(model, preview))
    #expect(model.isSelected(preview, in: .gptk))
    #expect(model.queuedSummary == "1 change queued for CrossOver Preview")
    #expect(model.queuedNote(of: preview, in: .gptk) == "Queued to install 4.0 beta 2 in place of 4.0 beta 3.")
    #expect(model.plannedJobs().count == 1)
}

@Test @MainActor func pickingAnotherDXMTBuildQueuesItsInstall() async throws {
    let model = await loaded(.dxmtFromMain)
    model.pickDXMTBuild(try build("v0.74").id, for: try runner(model, preview))
    #expect(model.isSelected(preview, in: .dxmt))
    #expect(model.queuedNote(of: preview, in: .dxmt) == "Queued to install v0.74 in place of f0f9000.")
}

@Test @MainActor func aPickerOnItsDefaultQueuesNothingWhateverTheRunnerHas() async throws {
    // CrossOver Preview holds f0f9000; the picker rests on v0.80.
    let model = await loaded(.dxmtFromMain)
    let page = try runner(model, preview)
    #expect(model.eligibility(of: page, in: .dxmt).changesDisk)
    #expect(model.tickedCount == 0)
    // Picked, unticked by hand, then back on the default: still nothing.
    model.pickDXMTBuild(try build("v0.74").id, for: page)
    model.setSelected(false, preview, in: .dxmt)
    model.pickDXMTBuild(nil, for: page)
    #expect(model.tickedCount == 0)
}

@Test @MainActor func aPickBackToTheDefaultUnticksWhatThePickTicked() async throws {
    let model = await loaded(.dxmtFromMain)
    let page = try runner(model, preview)
    model.pickDXMTBuild(try build("v0.74").id, for: page)
    model.pickDXMTBuild(try build("v0.71").id, for: page)
    #expect(model.isSelected(preview, in: .dxmt))
    model.pickDXMTBuild(nil, for: page)
    #expect(!model.isSelected(preview, in: .dxmt))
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
    // Both CrossOvers have DXMT; a pick on one page is for that runner.
    let model = await loaded(.dxmtD3D12)
    model.pickDXMTBuild(try build("v0.74").id, for: try runner(model, preview))
    #expect(model.isSelected(preview, in: .dxmt))
    #expect(!model.isSelected(crossOver, in: .dxmt))
}

@Test @MainActor func aPickOnARunnerThatCannotBeChangedTicksNothing() async throws {
    let model = await loaded { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.blockers = [Blocker(.running, "CrossOver Preview is running.")]
    }
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: try runner(model, preview))
    #expect(model.chosenGPTKVersion(for: try runner(model, preview)) == Sample.gptkVersions[1])
    #expect(model.tickedCount == 0)
}

@Test(waitLimit) @MainActor func picksWaitWhileARunGoes() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .milliseconds(60))
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(session), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    let page = try runner(model, preview)
    model.setSelected(true, Sample.yaaglZZZ, in: .wine)
    let apply = Task { await model.apply() }
    try await until { model.run.isRunning }
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: page)
    #expect(model.gptkPicks.isEmpty)
    #expect(!model.isSelected(preview, in: .gptk))
    model.cancelRun()
    await apply.value
}

// MARK: - A pick back

@Test @MainActor func aPickBackToTheDiskUnticksWhatAPickTicked() async throws {
    let model = await loaded()
    let page = try runner(model, preview)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: page)
    model.pickGPTKVersion(nil, for: page)
    #expect(!model.isSelected(preview, in: .gptk))
    #expect(model.queuedSummary == "No changes queued")
}

@Test @MainActor func aPickBackKeepsATickTheUserMade() async throws {
    // The user ticks GPTK to install the same version again from scratch.
    let model = await loaded()
    let page = try runner(model, preview)
    model.setSelected(true, preview, in: .gptk)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: page)
    model.pickGPTKVersion(nil, for: page)
    #expect(model.isSelected(preview, in: .gptk))
    #expect(model.queuedNote(of: preview, in: .gptk) == "Queued to do again from scratch.")
}

@Test @MainActor func aTickTheUserTookAwayIsNotGivenBackByAPickBack() async throws {
    let model = await loaded()
    let page = try runner(model, preview)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: page)
    model.setSelected(false, preview, in: .gptk)
    model.pickGPTKVersion(Sample.gptkVersions[2].id, for: page)
    model.setSelected(false, preview, in: .gptk)
    model.pickGPTKVersion(nil, for: page)
    #expect(!model.isSelected(preview, in: .gptk))
}

@Test @MainActor func aTickTheUserMadeAgainIsTheirs() async throws {
    // Unticked and ticked again by hand: the pick back leaves it.
    let model = await loaded()
    let page = try runner(model, preview)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: page)
    model.setSelected(false, preview, in: .gptk)
    model.setSelected(true, preview, in: .gptk)
    model.pickGPTKVersion(nil, for: page)
    #expect(model.isSelected(preview, in: .gptk))
}

@Test @MainActor func aSecondPickAwayKeepsTheRowUntilThePicksGoBack() async throws {
    let model = await loaded()
    let page = try runner(model, preview)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: page)
    model.pickGPTKVersion(Sample.gptkVersions[2].id, for: page)
    #expect(model.isSelected(preview, in: .gptk))
    model.pickGPTKVersion(nil, for: page)
    #expect(!model.isSelected(preview, in: .gptk))
}

@Test @MainActor func aPickBackToWhereItStartedUnticksARowWithNothingInstalled() async throws {
    // Nothing of DXMT on disk, so every build differs from it; the pick
    // that ticked it is undone all the same.
    let model = await loaded(change: previewDXMT(.absent))
    let page = try runner(model, preview)
    let start = model.dxmtPickerChoice(of: page)
    model.pickDXMTBuild(try build("v0.74").id, for: page)
    #expect(model.isSelected(preview, in: .dxmt))
    model.pickDXMTBuild(start, for: page)
    #expect(!model.isSelected(preview, in: .dxmt))
}

@Test @MainActor func aPickOnOnePageLeavesAnotherRunnersPickerAndRow() async throws {
    // Each runner has its own version: what a page shows is what that
    // runner gets.
    let model = await loaded(.twoCrossOvers)
    let other = try runner(model, crossOver)
    let start = model.chosenGPTKVersion(for: other)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: try runner(model, preview))
    #expect(model.isSelected(preview, in: .gptk))
    #expect(model.gptkPickerChoice(of: other) == nil)
    #expect(model.chosenGPTKVersion(for: other) == start)
    #expect(!model.isSelected(crossOver, in: .gptk))

    model.pickGPTKVersion(Sample.gptkVersions[2].id, for: other)
    #expect(model.chosenGPTKVersion(for: try runner(model, preview)) == Sample.gptkVersions[1])
    model.pickGPTKVersion(nil, for: other)
    #expect(model.isSelected(preview, in: .gptk))
}

@Test @MainActor func aDXMTPickOnOnePageLeavesAnotherRunnersBuild() async throws {
    let model = await loaded(.dxmtD3D12)
    let other = try runner(model, crossOver)
    model.pickDXMTBuild(try build("v0.74").id, for: try runner(model, preview))
    #expect(model.chosenDXMTBuild(for: other) == (try build("v0.80")))
    #expect(model.dxmtPickerChoice(of: other) == nil)
    #expect(!model.isSelected(crossOver, in: .dxmt))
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
    // CrossOver Preview holds f0f9000 without Direct3D 12; the picker
    // rests on v0.80, but the switch is judged by the build it holds.
    let model = await loaded(.dxmtFromMain)
    let page = try runner(model, preview)
    #expect(model.canPickDXMTD3D12(for: page))
    model.pickDXMTD3D12(true, for: page)
    #expect(model.isSelected(preview, in: .dxmt))
    #expect(model.dxmtD3D12Shown(for: page))
    #expect(model.queuedNote(of: preview, in: .dxmt) == "Queued to add Direct3D 12 with f0f9000.")
    guard case .installDXMT(_, let d3d12, _, _, _, _) = try #require(model.plannedJobs().first) else {
        Issue.record("expected a DXMT install")
        return
    }
    #expect(d3d12)
}

// VoiceOver's hint on the switch says why it cannot be used, from the
// model, so it reads as the window does.

@Test @MainActor func theSwitchHasNoHintWhileItCanBeUsed() async throws {
    let model = await loaded(.dxmtFromMain)
    let page = try runner(model, preview)
    #expect(model.dxmtD3D12Hint(for: page) == nil)
    #expect(model.canPickDXMTD3D12(for: page))
}

@Test @MainActor func aSwitchHeldByItsBuildHintsTheLineUnderIt() async throws {
    let model = await loaded()
    let page = try runner(model, preview)
    guard case .unavailable(let line) = model.dxmtD3D12Eligibility(for: page) else {
        Issue.record("expected the typical CrossOver Preview's build to hold the switch")
        return
    }
    #expect(model.dxmtD3D12Hint(for: page) == line)
    #expect(!model.canPickDXMTD3D12(for: page))
}

@Test @MainActor func aSwitchHeldByItsRowHintsTheRowsReason() async throws {
    let model = await loaded(.dxmtFromMain) { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.blockers = [Blocker(.running, "CrossOver Preview is running.")]
    }
    let page = try runner(model, preview)
    #expect(model.dxmtD3D12Hint(for: page) == "CrossOver Preview is running.")
    #expect(!model.canPickDXMTD3D12(for: page))
}

@Test(waitLimit) @MainActor func aSwitchHeldByARunHintsWhatCuveeIsWorkingOn() async throws {
    let engine = PreviewEngine(scenario: .dxmtFromMain, stepDelay: .milliseconds(60))
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(session), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    let page = try runner(model, preview)
    model.setSelected(true, Sample.yaaglZZZ, in: .wine)
    let apply = Task { await model.apply() }
    try await until { model.run.isRunning }
    #expect(model.dxmtD3D12Hint(for: page) == "Cuvee is working on Yaagl ZZZ OS. Changes wait until it is done.")
    #expect(!model.canPickDXMTD3D12(for: page))
    model.cancelRun()
    await apply.value
}

@Test @MainActor func turningDirect3D12BackUnticksWhatTheSwitchTicked() async throws {
    let model = await loaded(.dxmtFromMain)
    let page = try runner(model, preview)
    model.pickDXMTD3D12(true, for: page)
    #expect(model.isSelected(preview, in: .dxmt))
    model.pickDXMTD3D12(false, for: page)
    #expect(!model.isSelected(preview, in: .dxmt))
    #expect(!model.dxmtD3D12Shown(for: page))
}

@Test @MainActor func turningDirect3D12BackKeepsADXMTTickTheUserMade() async throws {
    let model = await loaded(.dxmtFromMain)
    let page = try runner(model, preview)
    model.pickDXMTBuild(try build("f0f9000").id, for: page)
    model.setSelected(true, preview, in: .dxmt)
    model.pickDXMTD3D12(true, for: page)
    model.pickDXMTD3D12(false, for: page)
    #expect(model.isSelected(preview, in: .dxmt))
}

@Test @MainActor func turningDirect3D12OffQueuesTheBuildWithoutIt() async throws {
    let model = await loaded(change: previewDXMT(.installed(version: "f0f9000"), d3d12: true))
    let page = try runner(model, preview)
    #expect(model.dxmtD3D12Shown(for: page))
    model.pickDXMTD3D12(false, for: page)
    #expect(model.isSelected(preview, in: .dxmt))
    #expect(model.queuedNote(of: preview, in: .dxmt) == "Queued to install f0f9000 without Direct3D 12.")
    // The build stays the one the runner has, not the picker's default.
    #expect(model.chosenDXMTBuild(for: page) == (try build("f0f9000")))
    guard case .installDXMT(let queued?, let d3d12, _, _, _, _) = try #require(model.plannedJobs().first) else {
        Issue.record("expected a DXMT install of a build")
        return
    }
    #expect(queued == (try build("f0f9000")))
    #expect(!d3d12)

    // Back: nothing queued, and the picker on its default again.
    model.pickDXMTD3D12(true, for: page)
    #expect(!model.isSelected(preview, in: .dxmt))
    #expect(model.dxmtPickerChoice(of: page) == nil)
}

@Test @MainActor func theSwitchWaitsForABuildThatCanTakeIt() async throws {
    // v0.80 is chosen, and whether it has Direct3D 12 is not known.
    let model = await loaded(change: previewDXMT(.installed(version: "v0.80")))
    let page = try runner(model, preview)
    #expect(!model.canPickDXMTD3D12(for: page))
    model.pickDXMTD3D12(true, for: page)
    #expect(model.tickedCount == 0)
}

@Test @MainActor func theSwitchWaitsForAPickWhenTheBuildHeldIsNoLongerListed() async throws {
    // A build of main that left the listing: judging the switch by the
    // default release would move the runner off its build.
    let model = await loaded(change: previewDXMT(.installed(version: "0123abc"), d3d12: true))
    let page = try runner(model, preview)
    #expect(
        model.dxmtD3D12Eligibility(for: page)
            == .unavailable(
                "0123abc is not among DXMT's listed builds. Choose a build in Build above to change Direct3D 12."))
    #expect(!model.canPickDXMTD3D12(for: page))
    model.pickDXMTD3D12(false, for: page)
    #expect(model.tickedCount == 0)
    #expect(model.dxmtD3D12Shown(for: page))
    // A build picked is what the switch is judged by again.
    model.pickDXMTBuild(try build("f0f9000").id, for: page)
    #expect(model.canPickDXMTD3D12(for: page))
}

@Test @MainActor func theSwitchWaitsForARunnerThatCanBeChanged() async throws {
    let model = await loaded(.dxmtFromMain) { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.blockers = [Blocker(.running, "CrossOver Preview is running.")]
    }
    #expect(!model.canPickDXMTD3D12(for: try runner(model, preview)))
}

@Test @MainActor func aSwitchLeftAloneMakesNoRowAChange() async throws {
    // The switch follows the disk until the user turns it, so picking the
    // build the runner has changes nothing.
    // Picked on the card its DXMT tells, so only the switch could change.
    let model = await loaded(
        cards: [preview: .rtx5090], change: previewDXMT(.installed(version: "f0f9000"), d3d12: true))
    let page = try runner(model, preview)
    model.pickDXMTBuild(try build("f0f9000").id, for: page)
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
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: try runner(model, preview))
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
    model.pickDXMTBuild(try build("f0f9000").id, for: page)
    model.pickDXMTD3D12(true, for: page)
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
    model.setSelected(true, target, in: .dxmt, on: Sample.crossOverPreview)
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
    model.pickGPTKVersion(picked, for: try runner(model, preview))
    #expect(model.isSelected(preview, in: .gptk))
    engine.dropped.withLock { $0 = picked }
    await model.loadGPTKVersions()
    #expect(model.gptkPicks.isEmpty)
    #expect(!model.isSelected(preview, in: .gptk))
}

@Test @MainActor func aGPUIdentityTickLeavesADXMTThatIsNotCuveesAlone() async throws {
    // CrossOver's own DXMT, of a build DXMT's listing has: installing it
    // would be a change, but not one the card asks for.
    let model = await loaded(cards: [preview: .rtx4080]) { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.dxmt = .stock(version: "v0.80")
        runner.dxmtCard = nil
    }
    model.setSelected(true, preview, in: .wine)
    #expect(!model.isSelected(preview, in: .dxmt))
    #expect(model.dxmtPicks[preview] == nil)
}

@Test @MainActor func reviewSaysWhenDXMTsBuildsDoNotListTheBuildHeld() async throws {
    // Cuvee's DXMT of a build DXMT's listing no longer has.
    let model = await loaded(cards: [preview: .rtx4080]) { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.dxmt = .installed(version: "v0.60")
    }
    model.setSelected(true, preview, in: .wine)
    #expect(!model.isSelected(preview, in: .dxmt))
    #expect(
        model.dxmtKeepsEarlierCard
            == [
                "CrossOver Preview's DXMT NVAPI keeps telling the RTX 5090: DXMT's builds do not list the build it holds."
            ])
}

@Test @MainActor func aBottlesCopiesComeOnlyFromACrossOver() async throws {
    // Yaagl OS has Cuvee's DXMT too, but no bottle copies from a Yaagl
    // edition: CrossOver Preview, telling the RTX 4090, is the source of
    // the DXMT bottle's copies, which tell the RTX 5090.
    let dxmtBottle = Sample.bottleRoot.appending(path: "DXMT")
    let engine = Altered(
        inner: PreviewEngine(scenario: .typical, stepDelay: .zero),
        change: { runner in
            if runner.path == Sample.yaagl { runner.dxmt = .installed(version: "v0.80") }
            if runner.path == Sample.crossOverPreview { runner.dxmtCard = .rtx4090 }
        },
        changeBottle: { bottle in
            guard bottle.path == dxmtBottle else { return }
            bottle.mirrorParts = Sample.dxmtBottleParts(copier: .dxmt)
            bottle.dxmtCard = .rtx5090
        })
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(session), isSampleData: true)
    await model.refresh()
    let bottle = try #require(model.bottles.first { $0.path == dxmtBottle })
    #expect(
        model.eligibility(of: bottle, in: .dxmt, on: model.page(Sample.crossOverPreview))
            == .change("copy Cuvee's DXMT into it again so its NVAPI tells the RTX 4090 instead of the RTX 5090"))
}
