import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// A change queued on a switch is the one the user made, also when the disk
// changes before Apply, as when an update puts CrossOver's own files back:
// it never turns into the opposite, and it goes once the disk holds it.

private let preview = Sample.crossOverPreview

/// The sample engine with CrossOver Preview's switches, and its DXMT, read
/// from a disk the test changes behind the window's back.
private final class SwitchDisk: PatchEngine {
    let inner = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let states = Mutex<[PatchSection: PatchState]>([:])
    /// Whether its DXMT has Direct3D 12.
    let hasD3D12 = Mutex(false)
    /// The build its DXMT is; nil for the sample's own.
    let dxmt = Mutex<String?>(nil)
    let blockers = Mutex<[Blocker]>([])
    /// Called while a check reads a bottle picked by hand, after it has the
    /// runners.
    let whileReadingABottle = Mutex<(@MainActor @Sendable () -> Void)?>(nil)
    /// Whether the next jobs end cancelled, changing nothing.
    let cancels = Mutex(false)

    func listRunners() async throws -> [Runner] { try await inner.listRunners().map(changed) }
    func inspectRunner(at url: URL) async throws -> Runner { changed(try await inner.inspectRunner(at: url)) }
    /// Without the bottle the test picks by hand.
    func listBottles() async throws -> [Bottle] {
        try await inner.listBottles().filter { $0.path != Sample.nvextOffBottle }
    }
    func inspectBottle(at url: URL) async throws -> Bottle {
        if let look = whileReadingABottle.withLock({ $0 }) { await look() }
        return try await inner.inspectBottle(at: url)
    }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        guard cancels.withLock({ $0 }) else { return inner.run(job) }
        return AsyncThrowingStream { continuation in
            for target in job.targets { continuation.yield(.finished(target: target, .cancelled)) }
            continuation.finish()
        }
    }

    func put(_ state: PatchState, in section: PatchSection) { states.withLock { $0[section] = state } }

    private func changed(_ runner: Runner) -> Runner {
        guard runner.path == preview else { return runner }
        var runner = runner
        let states = states.withLock { $0 }
        runner.wineloader = states[.wineloader] ?? .original
        runner.launcherEnv = states[.launcherEnv] ?? .original
        runner.cpuFeatures = states[.cpuFeatures] ?? .original
        runner.videoDecoder = states[.videoDecoder] ?? .original
        let shaderCache = states[.shaderCache] ?? .original
        runner.shaderCache = ShaderCache(state: shaderCache, size: shaderCache == .patched ? .standard : nil)
        runner.rayTracing = RayTracing(state: states[.rayTracing] ?? .original)
        runner.frameGeneration = FrameGeneration(state: states[.frameGeneration] ?? .original)
        runner.blockers = blockers.withLock { $0 }
        if let version = dxmt.withLock({ $0 }) {
            runner.dxmt = .installed(version: version)
            runner.dxmtHasD3D12 = hasD3D12.withLock { $0 }
        }
        return runner
    }
}

/// The switches that each patch a file of their own, on to write it; the
/// pacing switch, off to write its line, is tested in
/// FrameGenerationSwitchTests.swift.
private let patchSwitches = AppModel.switchSections.filter { $0 != .framePacing }

@MainActor
private func loaded(_ section: PatchSection, _ state: PatchState) async -> (AppModel, SwitchDisk) {
    let disk = SwitchDisk()
    disk.put(state, in: section)
    return (await loaded(disk), disk)
}

@MainActor
private func loaded(_ disk: SwitchDisk) async -> AppModel {
    let model = AppModel(engine: disk, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor
private func runner(_ model: AppModel) throws -> Runner {
    try #require(model.runners.first { $0.path == preview })
}

/// How the window reads a changed disk: that CrossOver alone, or a check of
/// everything.
enum ReadAgain: CaseIterable {
    case runner, everything

    @MainActor func callAsFunction(_ model: AppModel) async {
        switch self {
        case .runner: await model.reread(runner: preview)
        case .everything: await model.refresh()
        }
    }
}

/// Queued one way, and the disk then already holds it.
@Test(arguments: patchSwitches, ReadAgain.allCases)
@MainActor func aQueuedOffGoesOnceTheDiskHasCrossOversOwnFiles(
    _ section: PatchSection, _ readAgain: ReadAgain
) async throws {
    let (model, disk) = await loaded(section, .patched)
    model.setSwitchShown(false, section, for: try runner(model))
    #expect(model.isSelected(preview, in: section))
    disk.put(.original, in: section)
    await readAgain(model)
    #expect(!model.switchShown(section, for: try runner(model)))
    #expect(!model.isSelected(preview, in: section))
    #expect(model.queuedNote(of: preview, in: section) == nil)
    #expect(model.plannedJobs().isEmpty)
}

@Test(arguments: patchSwitches, ReadAgain.allCases)
@MainActor func aQueuedOnGoesOnceTheDiskIsPatched(_ section: PatchSection, _ readAgain: ReadAgain) async throws {
    let (model, disk) = await loaded(section, .original)
    model.setSwitchShown(true, section, for: try runner(model))
    #expect(model.isSelected(preview, in: section))
    disk.put(.patched, in: section)
    await readAgain(model)
    #expect(model.switchShown(section, for: try runner(model)))
    #expect(!model.isSelected(preview, in: section))
    #expect(model.queuedNote(of: preview, in: section) == nil)
    #expect(model.plannedJobs().isEmpty)
}

/// The disk changes, but not to what is queued: the change stays itself.
@Test(arguments: patchSwitches)
@MainActor func aQueuedOnStaysOnWhileThePatchIsNotWhole(_ section: PatchSection) async throws {
    let (model, disk) = await loaded(section, .original)
    model.setSwitchShown(true, section, for: try runner(model))
    disk.put(.partlyPatched, in: section)
    await model.reread(runner: preview)
    #expect(model.switchShown(section, for: try runner(model)))
    #expect(model.plannedJobs().count == 1)
    #expect(!AppModel.isRestore(try #require(model.plannedJobs().first)))
}

/// An update queued on a patch that is behind goes once the disk has it
/// whole, and only then.
@Test(arguments: patchSwitches, ReadAgain.allCases)
@MainActor func aQueuedUpdateGoesOnceThePatchIsWhole(_ section: PatchSection, _ readAgain: ReadAgain) async throws {
    let (model, disk) = await loaded(section, .patchedEarlierIdentity)
    model.toggleSwitchUpdate(section, for: try runner(model))
    let queued = model.plannedJobs()
    #expect(queued.count == 1)
    for state in [PatchState.patchedEarlierIdentity, .partlyPatched, .patchedUnsigned] {
        disk.put(state, in: section)
        await readAgain(model)
        #expect(model.plannedJobs() == queued)
    }
    disk.put(.patched, in: section)
    await readAgain(model)
    #expect(model.switchShown(section, for: try runner(model)))
    #expect(!model.isSelected(preview, in: section))
    #expect(model.plannedJobs().isEmpty)
}

/// A check has the runners before it has every bottle, and the window draws
/// in between: the switch keeps the queued position there too.
@Test(arguments: patchSwitches)
@MainActor func aQueuedOffNeverShowsOnWhileACheckIsHalfDone(_ section: PatchSection) async throws {
    let (model, disk) = await loaded(section, .patched)
    var picked = try await disk.inner.inspectBottle(at: Sample.nvextOffBottle)
    picked.pickedByHand = true
    model.bottles.append(picked)
    model.setSwitchShown(false, section, for: try runner(model))
    disk.put(.original, in: section)
    let shown = Mutex<[Bool]>([])
    disk.whileReadingABottle.withLock {
        $0 = { @MainActor in
            guard let runner = try? runner(model) else { return }
            let isOn = model.switchShown(section, for: runner)
            shown.withLock { $0.append(isOn) }
        }
    }
    await model.refresh()
    #expect(shown.withLock { $0 } == [false])
}

/// A run cancelled before it reached a switch leaves its change to do, the
/// way it was queued.
@Test(arguments: patchSwitches, [true, false])
@MainActor func aCancelledChangeStaysQueuedAsItWas(_ section: PatchSection, _ on: Bool) async throws {
    let (model, disk) = await loaded(section, on ? .original : .patched)
    model.setSwitchShown(on, section, for: try runner(model))
    let queued = model.plannedJobs()
    disk.cancels.withLock { $0 = true }
    await model.apply()
    #expect(model.results[ResultKey(section, preview)] == .cancelled)
    #expect(model.switchShown(section, for: try runner(model)) == on)
    #expect(queued.count == 1)
    #expect(model.plannedJobs() == queued)
}

/// A change taken back is forgotten: a later tick goes by the disk of then.
@Test(arguments: patchSwitches)
@MainActor func aDroppedChangeIsNotWhatALaterTickMeans(_ section: PatchSection) async throws {
    let (model, disk) = await loaded(section, .patched)
    model.setSwitchShown(false, section, for: try runner(model))
    model.setSwitchShown(true, section, for: try runner(model))
    #expect(model.plannedJobs().isEmpty)
    disk.put(.original, in: section)
    await model.reread(runner: preview)
    model.setSelected(true, preview, in: section)
    #expect(model.switchShown(section, for: try runner(model)))
    #expect(model.plannedJobs().map(AppModel.isRestore) == [false])
}

// MARK: - Direct3D 12

/// CrossOver Preview with the newest build of main that has Direct3D 12,
/// whose switch the test can turn either way.
@MainActor
private func loadedWithD3D12(_ hasIt: Bool) async throws -> (AppModel, SwitchDisk) {
    let disk = SwitchDisk()
    let model = await loaded(disk)
    let build = try #require(model.dxmtRecentBuilds.first { $0.carriesD3D12 == true })
    disk.dxmt.withLock { $0 = build.shortName }
    disk.hasD3D12.withLock { $0 = hasIt }
    await model.refresh()
    #expect(model.dxmtD3D12Shown(for: try runner(model)) == hasIt)
    return (model, disk)
}

@Test(arguments: [true, false], ReadAgain.allCases)
@MainActor func aQueuedDirect3D12GoesOnceTheDiskHoldsIt(_ on: Bool, _ readAgain: ReadAgain) async throws {
    let (model, disk) = try await loadedWithD3D12(!on)
    model.pickDXMTD3D12(on, for: try runner(model))
    #expect(model.isSelected(preview, in: .dxmt))
    disk.hasD3D12.withLock { $0 = on }
    await readAgain(model)
    #expect(model.dxmtD3D12Shown(for: try runner(model)) == on)
    #expect(!model.isSelected(preview, in: .dxmt))
    #expect(model.plannedJobs().isEmpty)
}

/// A change dropped because its CrossOver can no longer be changed leaves
/// the switch on what the disk has.
@Test(arguments: ReadAgain.allCases)
@MainActor func aDroppedDirect3D12ChangeDoesNotStayQueuedInTheSwitch(_ readAgain: ReadAgain) async throws {
    let (model, disk) = try await loadedWithD3D12(false)
    model.pickDXMTD3D12(true, for: try runner(model))
    disk.blockers.withLock { $0 = [Blocker(.awaitingFirstLaunch, "Open CrossOver Preview once first.")] }
    await readAgain(model)
    #expect(!model.isSelected(preview, in: .dxmt))
    #expect(!model.dxmtD3D12Shown(for: try runner(model)))
    disk.blockers.withLock { $0 = [] }
    await model.reread(runner: preview)
    #expect(!model.wantsDXMTD3D12(for: try runner(model)))
}
