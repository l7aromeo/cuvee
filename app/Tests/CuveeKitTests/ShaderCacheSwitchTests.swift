import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// The shader cache switch and its size: the size on disk, the size queued
// and the size of another CrossOver are never taken for one another, a run
// that fails or a disk that changes leaves the window saying what the disk
// holds, and each way a bottle can be left out has its line.

private let crossOver = Sample.crossOver
private let preview = Sample.crossOverPreview
private let five = ShaderCacheSize(mebibytes: 5120)
private let ten = ShaderCacheSize(mebibytes: 10240)
private let twenty = ShaderCacheSize(mebibytes: 20480)
private let bytesPerGB: UInt64 = 1_000_000_000

/// The sample engine over a disk of shader caches, one for each CrossOver,
/// which a job writes and a test can change behind the window's back.
private final class CacheDisk: PatchEngine {
    /// How the next jobs end.
    enum Ending { case done, failed, cancelled }

    let inner = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let caches: Mutex<[URL: ShaderCache]>
    let ending = Mutex(Ending.done)
    let blockers = Mutex<[URL: [Blocker]]>([:])

    init(_ caches: [URL: ShaderCache]) { self.caches = Mutex(caches) }

    /// The sample's CrossOver Preview, and a CrossOver beside it.
    func listRunners() async throws -> [Runner] {
        let listed = try await inner.listRunners()
        guard var other = listed.first(where: { $0.path == preview }) else { return [] }
        other.path = crossOver
        other.name = "CrossOver"
        return (listed.filter { $0.path != crossOver } + [other]).map(changed)
    }
    func inspectRunner(at url: URL) async throws -> Runner {
        guard let runner = try await listRunners().first(where: { $0.path == url }) else {
            throw CocoaError(.fileNoSuchFile)
        }
        return runner
    }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }

    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        guard case .setShaderCache(let runner, let size) = job else { return inner.run(job) }
        let ending = ending.withLock { $0 }
        if ending == .done {
            caches.withLock { caches in
                caches[runner]?.state = size == nil ? .original : .patched
                caches[runner]?.size = size
            }
        }
        return AsyncThrowingStream { continuation in
            switch ending {
            case .done: continuation.yield(.finished(target: runner, .done))
            case .failed: continuation.yield(.finished(target: runner, .failed("Signing failed.")))
            case .cancelled: continuation.yield(.finished(target: runner, .cancelled))
            }
            continuation.finish()
        }
    }

    func put(_ cache: ShaderCache, on runner: URL) { caches.withLock { $0[runner] = cache } }

    private func changed(_ runner: Runner) -> Runner {
        var runner = runner
        runner.shaderCache = caches.withLock { $0[runner.path] }
        runner.blockers = blockers.withLock { $0[runner.path] ?? [] }
        return runner
    }
}

private func on(_ size: ShaderCacheSize) -> ShaderCache { ShaderCache(state: .patched, size: size) }
private let off = ShaderCache(state: .original)

@MainActor
private func loaded(_ caches: [URL: ShaderCache]) async -> (AppModel, CacheDisk) {
    let disk = CacheDisk(caches)
    let model = AppModel(engine: disk, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return (model, disk)
}

@MainActor
private func runner(_ model: AppModel, _ path: URL) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

@MainActor
private func jobs(_ model: AppModel) -> [Job] {
    model.plannedJobs().filter { AppModel.section(of: $0) == .shaderCache }
}

/// What `path`'s page shows: the switch, the size under it, its badge's
/// size and its queued line.
private struct Shown: Equatable {
    var isOn: Bool
    var size: ShaderCacheSize?
    var badge: String?
    var queued: String?

    init(_ isOn: Bool, _ size: ShaderCacheSize? = nil, badge: String? = nil, queued: String? = nil) {
        (self.isOn, self.size, self.badge, self.queued) = (isOn, size, badge, queued)
    }

    @MainActor
    init(_ model: AppModel, _ path: URL) throws {
        let runner = try runner(model, path)
        self.init(
            model.switchShown(.shaderCache, for: runner), model.shaderCacheSizeShown(for: runner),
            badge: model.switchSizeOnDisk(.shaderCache, of: runner),
            queued: model.queuedNote(of: path, in: .shaderCache))
    }
}

// MARK: - The sizes

@Test func theSizesAreTheEnginesAndStartAtTenGB() {
    #expect(ShaderCacheSize.all == [five, ten, twenty])
    #expect(ShaderCacheSize.all.map(\.title) == ["5 GB", "10 GB", "20 GB"])
    #expect(ShaderCacheSize.standard == ten)
}

// MARK: - One CrossOver

@Test @MainActor func itShowsTheSizeOnDiskAndQueuesNothing() async throws {
    let (model, _) = await loaded([preview: on(twenty), crossOver: off])
    #expect(try Shown(model, preview) == Shown(true, twenty, badge: "20 GB"))
    #expect(try Shown(model, crossOver) == Shown(false))
    #expect(jobs(model).isEmpty)
}

@Test @MainActor func turnedOnItStartsAtTenGBAndTheBadgeKeepsToTheDisk() async throws {
    let (model, _) = await loaded([preview: off])
    model.setSwitchShown(true, .shaderCache, for: try runner(model, preview))
    #expect(
        try Shown(model, preview) == Shown(true, ten, queued: "Queued to raise the limit from 1 GB to 10 GB."))
    #expect(jobs(model) == [.setShaderCache(runner: preview, size: ten)])
}

@Test @MainActor func anotherSizeChangesTheQueuedChange() async throws {
    let (model, _) = await loaded([preview: off])
    model.setSwitchShown(true, .shaderCache, for: try runner(model, preview))
    model.pickShaderCacheSize(five, for: try runner(model, preview))
    #expect(
        try Shown(model, preview) == Shown(true, five, queued: "Queued to raise the limit from 1 GB to 5 GB."))
    #expect(jobs(model) == [.setShaderCache(runner: preview, size: five)])
    model.setSwitchShown(false, .shaderCache, for: try runner(model, preview))
    #expect(try Shown(model, preview) == Shown(false))
    #expect(jobs(model).isEmpty)
    // Turned on again, it starts at the standard size, not a dropped pick.
    model.setSwitchShown(true, .shaderCache, for: try runner(model, preview))
    #expect(model.shaderCacheSizeShown(for: try runner(model, preview)) == ten)
}

@Test(arguments: [
    (twenty, "Queued to raise the limit from 10 GB to 20 GB."),
    (five, "Queued to lower the limit from 10 GB to 5 GB."),
])
@MainActor func anotherSizeOnAPatchedCrossOverQueuesAndPickingTheOldOneDropsIt(
    _ size: ShaderCacheSize, _ queued: String
) async throws {
    let (model, _) = await loaded([preview: on(ten)])
    model.pickShaderCacheSize(size, for: try runner(model, preview))
    #expect(try Shown(model, preview) == Shown(true, size, badge: "10 GB", queued: queued))
    #expect(jobs(model) == [.setShaderCache(runner: preview, size: size)])
    model.pickShaderCacheSize(ten, for: try runner(model, preview))
    #expect(try Shown(model, preview) == Shown(true, ten, badge: "10 GB"))
    #expect(jobs(model).isEmpty)
}

@Test @MainActor func turnedOffItQueuesOffAndTurnedBackItDropsTheChange() async throws {
    let (model, _) = await loaded([preview: on(twenty)])
    // A size queued before does not survive the switch going off and on.
    model.pickShaderCacheSize(five, for: try runner(model, preview))
    model.setSwitchShown(false, .shaderCache, for: try runner(model, preview))
    #expect(
        try Shown(model, preview)
            == Shown(false, badge: "20 GB", queued: "Queued to lower the limit from 20 GB to macOS's own 1 GB."))
    #expect(jobs(model) == [.setShaderCache(runner: preview, size: nil)])
    model.setSwitchShown(true, .shaderCache, for: try runner(model, preview))
    #expect(try Shown(model, preview) == Shown(true, twenty, badge: "20 GB"))
    #expect(jobs(model).isEmpty)
}

@Test @MainActor func aSizeIsPickedOnlyWhileTheSwitchIsOn() async throws {
    let (model, _) = await loaded([preview: off])
    model.pickShaderCacheSize(twenty, for: try runner(model, preview))
    #expect(try Shown(model, preview) == Shown(false))
    #expect(jobs(model).isEmpty)
}

/// Half written, unsigned, or from an earlier Cuvee: on, with the size the
/// files hold where the engine could read one, and its button keeps that.
@Test(arguments: [PatchState.partlyPatched, .patchedUnsigned, .patchedEarlierIdentity], [twenty, nil])
@MainActor func aPatchThatIsBehindReadsOnAndItsButtonKeepsTheSize(
    _ state: PatchState, _ size: ShaderCacheSize?
) async throws {
    let (model, _) = await loaded([preview: ShaderCache(state: state, size: size)])
    #expect(try Shown(model, preview) == Shown(true, size))
    model.toggleSwitchUpdate(.shaderCache, for: try runner(model, preview))
    let wanted = size ?? ten
    #expect(
        try Shown(model, preview) == Shown(true, wanted, queued: "Queued to set the limit to \(wanted.title)."))
    #expect(jobs(model) == [.setShaderCache(runner: preview, size: wanted)])
    #expect(model.reviewItems.first { $0.key.section == .shaderCache }?.replaces == AppModel.shaderCacheChanges)
}

@Test(arguments: [
    (twenty as ShaderCacheSize?, "Queued to lower the limit from 20 GB to macOS's own 1 GB."),
    (nil, "Queued to put back macOS's own limit of 1 GB."),
])
@MainActor func aPatchThatIsBehindTurnsOffAndBack(_ size: ShaderCacheSize?, _ queued: String) async throws {
    let (model, _) = await loaded([preview: ShaderCache(state: .patchedEarlierIdentity, size: size)])
    model.setSwitchShown(false, .shaderCache, for: try runner(model, preview))
    #expect(try Shown(model, preview) == Shown(false, queued: queued))
    #expect(jobs(model) == [.setShaderCache(runner: preview, size: nil)])
    model.setSwitchShown(true, .shaderCache, for: try runner(model, preview))
    #expect(try Shown(model, preview) == Shown(true, size))
    #expect(jobs(model).isEmpty)
}

/// Another size writes the whole patch again, so it puts it right as well.
@Test @MainActor func anotherSizePutsAPatchThatIsBehindRight() async throws {
    let (model, _) = await loaded([preview: ShaderCache(state: .patchedEarlierIdentity, size: ten)])
    model.pickShaderCacheSize(twenty, for: try runner(model, preview))
    #expect(
        try Shown(model, preview) == Shown(true, twenty, queued: "Queued to raise the limit from 10 GB to 20 GB."))
    #expect(model.switchUpdate(.shaderCache, for: try runner(model, preview))?.title == "Undo")
    model.toggleSwitchUpdate(.shaderCache, for: try runner(model, preview))
    #expect(try Shown(model, preview) == Shown(true, ten))
    #expect(jobs(model).isEmpty)
}

/// The badge names no size the engine could not read, and its button writes
/// one.
@Test @MainActor func aWholePatchWithoutASizeIsBehind() async throws {
    let (model, _) = await loaded([preview: ShaderCache(state: .patched)])
    #expect(try Shown(model, preview) == Shown(true))
    #expect(model.switchUpdate(.shaderCache, for: try runner(model, preview))?.title == "Finish")
}

// MARK: - Two CrossOvers

@Test @MainActor func twoCrossOversKeepTheirOwnSizesHoweverTheirPagesAreSwitched() async throws {
    let (model, _) = await loaded([crossOver: on(five), preview: on(twenty)])
    model.pickShaderCacheSize(ten, for: try runner(model, crossOver))
    let queued = Shown(true, ten, badge: "5 GB", queued: "Queued to raise the limit from 5 GB to 10 GB.")
    for _ in 0..<2 {
        #expect(try Shown(model, crossOver) == queued)
        #expect(try Shown(model, preview) == Shown(true, twenty, badge: "20 GB"))
    }
    model.setSwitchShown(false, .shaderCache, for: try runner(model, preview))
    #expect(try Shown(model, crossOver) == queued)
    #expect(
        Set(jobs(model).map(\.targets)) == [[crossOver], [preview]]
            && jobs(model).contains(.setShaderCache(runner: crossOver, size: ten))
            && jobs(model).contains(.setShaderCache(runner: preview, size: nil)))

    await model.apply()
    #expect(try Shown(model, crossOver) == Shown(true, ten, badge: "10 GB"))
    #expect(try Shown(model, preview) == Shown(false))
}

@Test @MainActor func droppingOneCrossOversChangeKeepsTheOthers() async throws {
    let (model, _) = await loaded([crossOver: on(five), preview: on(five)])
    model.pickShaderCacheSize(ten, for: try runner(model, crossOver))
    model.pickShaderCacheSize(twenty, for: try runner(model, preview))
    model.pickShaderCacheSize(five, for: try runner(model, crossOver))
    #expect(jobs(model) == [.setShaderCache(runner: preview, size: twenty)])
    #expect(model.shaderCacheSizeShown(for: try runner(model, crossOver)) == five)
}

/// A tick that names no choice means the change from that CrossOver's own
/// disk, never from another's.
@Test @MainActor func aTickMeansTheChangeFromItsOwnCrossOversDisk() async throws {
    let (model, _) = await loaded([crossOver: off, preview: on(twenty)])
    for path in [crossOver, preview] { model.setSelected(true, path, in: .shaderCache) }
    #expect(model.switchChoiceShown(.shaderCache, for: try runner(model, crossOver)) == .upTo(ten))
    #expect(model.switchChoiceShown(.shaderCache, for: try runner(model, preview)) == .off)
}

// MARK: - Runs

@Test @MainActor func applyWritesTheSizeAndTheWindowFollowsTheDisk() async throws {
    let (model, disk) = await loaded([preview: off])
    model.setSwitchShown(true, .shaderCache, for: try runner(model, preview))
    model.pickShaderCacheSize(twenty, for: try runner(model, preview))
    await model.apply()
    #expect(disk.caches.withLock { $0[preview]?.size } == twenty)
    #expect(model.results[ResultKey(.shaderCache, preview)] == .done)
    #expect(try Shown(model, preview) == Shown(true, twenty, badge: "20 GB"))
    #expect(model.history.last?.jobs.map(\.title) == ["Keep more compiled shaders"])
}

@Test(arguments: [on(five), off])
@MainActor func aFailedRunLeavesWhatTheDiskHolds(_ before: ShaderCache) async throws {
    let (model, disk) = await loaded([preview: before])
    disk.ending.withLock { $0 = .failed }
    model.setSwitchShown(true, .shaderCache, for: try runner(model, preview))
    model.pickShaderCacheSize(twenty, for: try runner(model, preview))
    await model.apply()
    #expect(model.results[ResultKey(.shaderCache, preview)] == .failed("Signing failed."))
    #expect(
        try Shown(model, preview) == (before.size == nil ? Shown(false) : Shown(true, five, badge: "5 GB")))
    #expect(jobs(model).isEmpty)
    #expect(model.switchChoices.isEmpty)
}

/// A cancelled change is still to do, at the size that was picked.
@Test @MainActor func aCancelledRunKeepsThePickedSizeQueued() async throws {
    let (model, disk) = await loaded([preview: on(five)])
    disk.ending.withLock { $0 = .cancelled }
    model.pickShaderCacheSize(twenty, for: try runner(model, preview))
    await model.apply()
    #expect(
        try Shown(model, preview)
            == Shown(true, twenty, badge: "5 GB", queued: "Queued to raise the limit from 5 GB to 20 GB."))
    #expect(jobs(model) == [.setShaderCache(runner: preview, size: twenty)])
}

/// Free space changes all the time; only the patch changing makes the last
/// run's line stale.
@Test @MainActor func theRunsLineOutlastsFreeSpaceButNotThePatch() async throws {
    let (model, disk) = await loaded([preview: off])
    let key = ResultKey(.shaderCache, preview)
    model.setSwitchShown(true, .shaderCache, for: try runner(model, preview))
    await model.apply()
    var cache = on(ten)
    cache.freeBytes = 50 * bytesPerGB
    disk.put(cache, on: preview)
    await model.refresh()
    #expect(model.results[key] == .done)
    disk.put(on(five), on: preview)
    await model.refresh()
    #expect(model.results[key] == nil)
}

// MARK: - A disk that changes while a change is queued

@Test @MainActor func aQueuedSizeStaysTheSameWhenTheDiskChangesUnderIt() async throws {
    let (model, disk) = await loaded([preview: on(five)])
    model.pickShaderCacheSize(twenty, for: try runner(model, preview))
    disk.put(off, on: preview)
    await model.reread(runner: preview)
    #expect(
        try Shown(model, preview) == Shown(true, twenty, queued: "Queued to raise the limit from 1 GB to 20 GB."))
    #expect(jobs(model) == [.setShaderCache(runner: preview, size: twenty)])
}

/// A queued "off" never turns into "on" because an update put CrossOver's
/// own files back meanwhile.
@Test @MainActor func aQueuedOffIsDroppedWhenTheDiskIsOffAlready() async throws {
    let (model, disk) = await loaded([preview: on(five)])
    model.setSwitchShown(false, .shaderCache, for: try runner(model, preview))
    disk.put(off, on: preview)
    await model.reread(runner: preview)
    #expect(try Shown(model, preview) == Shown(false))
    #expect(jobs(model).isEmpty)
    #expect(model.switchChoices.isEmpty)
}

@Test @MainActor func aQueuedSizeIsDroppedWhenTheDiskHoldsItAlready() async throws {
    let (model, disk) = await loaded([preview: on(five), crossOver: on(five)])
    model.pickShaderCacheSize(twenty, for: try runner(model, preview))
    model.pickShaderCacheSize(ten, for: try runner(model, crossOver))
    disk.put(on(twenty), on: preview)
    await model.refresh()
    #expect(try Shown(model, preview) == Shown(true, twenty, badge: "20 GB"))
    #expect(jobs(model) == [.setShaderCache(runner: crossOver, size: ten)])
}

/// The limit going out of reach drops a size queued for it, as Apply could
/// not make it.
@Test @MainActor func aQueuedSizeIsDroppedWhenNoBottleCanGetItAnyMore() async throws {
    let (model, disk) = await loaded([preview: on(five)])
    model.pickShaderCacheSize(twenty, for: try runner(model, preview))
    disk.put(ShaderCache(state: .patched, size: five, intel: limitGone, arm: limitGone), on: preview)
    await model.refresh()
    #expect(try Shown(model, preview) == Shown(true, five, badge: "5 GB"))
    #expect(jobs(model).isEmpty)
}

// MARK: - Held

@Test @MainActor func aRunningCrossOverHoldsTheSwitchAndItsSize() async throws {
    let (model, disk) = await loaded([preview: on(five)])
    let running = Blocker(.running, "CrossOver Preview is running. Quit it and try again.")
    disk.blockers.withLock { $0[preview] = [running] }
    await model.refresh()
    let held = try runner(model, preview)
    #expect(!model.canChangeSwitch(.shaderCache, for: held))
    #expect(!model.canPickShaderCacheSize(for: held))
    model.pickShaderCacheSize(twenty, for: held)
    model.setSwitchShown(false, .shaderCache, for: held)
    #expect(try Shown(model, preview) == Shown(true, five, badge: "5 GB"))
}

/// A change queued before CrossOver started waits, and can be changed or
/// dropped meanwhile.
@Test @MainActor func aQueuedSizeWaitsForARunningCrossOverAndCanBeChanged() async throws {
    let (model, disk) = await loaded([preview: on(five)])
    model.pickShaderCacheSize(twenty, for: try runner(model, preview))
    disk.blockers.withLock { $0[preview] = [Blocker(.running, "CrossOver Preview is running.")] }
    await model.refresh()
    #expect(model.shaderCacheSizeShown(for: try runner(model, preview)) == twenty)
    #expect(model.canPickShaderCacheSize(for: try runner(model, preview)))
    model.pickShaderCacheSize(ten, for: try runner(model, preview))
    #expect(
        try Shown(model, preview)
            == Shown(true, ten, badge: "5 GB", queued: "Queued to raise the limit from 5 GB to 10 GB."))
    model.pickShaderCacheSize(five, for: try runner(model, preview))
    #expect(jobs(model).isEmpty)
}

// MARK: - Bottles left out

private let limitGone = ShaderCache.Cover.leftOut(.limitNotFound(reason: "no call to it"))
private let unchecked = ShaderCache.Cover.leftOut(.notChecked(reason: "Rosetta is not installed"))
private let noRoom = ShaderCache.Cover.leftOut(.noRoom)
private let unknown = ShaderCache.Cover.leftOut(.unknownFile(file: "ntdll.so", reason: "it holds no known code"))
private let noRoomLine =
    "ntdll.so: not supported yet, left as shipped. It has no room for the library's load command."
private let unknownLine = "ntdll.so: not supported yet, left as shipped. It holds no known code."

@Test(arguments: [
    (limitGone, limitGone, ShaderCache.limitNotFound),
    (limitGone, .absent, ShaderCache.limitNotFound),
    (unchecked, unchecked, ShaderCache.notChecked),
    (noRoom, .absent, noRoomLine),
    (unknown, unknown, unknownLine),
    (
        limitGone, noRoom,
        "Intel bottles keep 1 GB: Cuvee couldn't find the limit in Metal's Intel code. "
            + "Arm bottles keep 1 GB. \(noRoomLine)"
    ),
])
func whereNoBottleCanGetItOneLineSaysWhy(_ intel: ShaderCache.Cover, _ arm: ShaderCache.Cover, _ line: String) {
    let cache = ShaderCache(state: .original, intel: intel, arm: arm)
    #expect(cache.unavailable == line)
    #expect(cache.leftOutLines.isEmpty)
}

@Test(arguments: [
    (ShaderCache.Cover.covered, limitGone, "Arm bottles keep 1 GB: Cuvee couldn't find the limit in Metal's Arm code."),
    (.covered, unchecked, "Arm bottles may keep 1 GB: Cuvee couldn't check Metal's Arm code."),
    (unchecked, .covered, "Intel bottles may keep 1 GB: Cuvee couldn't check Metal's Intel code."),
    (.covered, noRoom, "Arm bottles keep 1 GB. \(noRoomLine)"),
    (.covered, unknown, "Arm bottles keep 1 GB. \(unknownLine)"),
])
@MainActor func oneKindLeftOutHasItsLineWhileTheSwitchStillTurns(
    _ intel: ShaderCache.Cover, _ arm: ShaderCache.Cover, _ line: String
) async throws {
    for state in [PatchState.original, .patched] {
        let size = state == .patched ? five : nil
        let (model, _) = await loaded([preview: ShaderCache(state: state, size: size, intel: intel, arm: arm)])
        let preview = try runner(model, preview)
        #expect(model.switchLeftAsShipped(.shaderCache, of: preview) == [line])
        #expect(model.canChangeSwitch(.shaderCache, for: preview))
        #expect(model.shaderCacheWarnings(for: preview).isEmpty)
    }
}

@Test @MainActor func aCrossOverWithoutArmWineSaysNothingOfArm() async throws {
    let (model, _) = await loaded([preview: ShaderCache(state: .original, arm: .absent)])
    let preview = try runner(model, preview)
    #expect(model.switchLeftAsShipped(.shaderCache, of: preview).isEmpty)
    #expect(model.canChangeSwitch(.shaderCache, for: preview))
}

@Test @MainActor func outOfReachItCannotBeTurnedOn() async throws {
    let (model, _) = await loaded([preview: ShaderCache(state: .original, intel: limitGone, arm: limitGone)])
    let found = try runner(model, preview)
    #expect(model.switchHint(.shaderCache, for: found) == ShaderCache.limitNotFound)
    model.setSwitchShown(true, .shaderCache, for: found)
    #expect(jobs(model).isEmpty)
    #expect(model.shaderCacheWarnings(for: found).isEmpty)
    #expect(!model.hasRestore(runner: found, in: .shaderCache))
}

/// Behind and out of reach: its button could not put it right, so that
/// waits, a warning says why, and the switch still turns off.
@Test(arguments: [PatchState.partlyPatched, .patchedUnsigned, .patchedEarlierIdentity])
@MainActor func behindAndOutOfReachItOnlyTurnsOff(_ state: PatchState) async throws {
    let (model, _) = await loaded([preview: ShaderCache(state: state, size: ten, intel: limitGone, arm: limitGone)])
    #expect(model.switchUpdate(.shaderCache, for: try runner(model, preview))?.hint == ShaderCache.limitNotFound)
    #expect(model.shaderCacheWarnings(for: try runner(model, preview)) == [ShaderCache.noEffect])
    #expect(model.switchUpdateHeld(.shaderCache, for: try runner(model, preview)) == nil)
    model.toggleSwitchUpdate(.shaderCache, for: try runner(model, preview))
    #expect(jobs(model).isEmpty)
    model.setSwitchShown(false, .shaderCache, for: try runner(model, preview))
    #expect(jobs(model) == [.setShaderCache(runner: preview, size: nil)])
}

@Test(arguments: [
    (limitGone, limitGone, ShaderCache.noEffect), (limitGone, .absent, ShaderCache.noEffect),
    (unchecked, limitGone, ShaderCache.effectUnknown),
])
@MainActor func onButOutOfReachItWarnsAndOnlyTurnsOff(
    _ intel: ShaderCache.Cover, _ arm: ShaderCache.Cover, _ warning: String
) async throws {
    let (model, _) = await loaded([
        preview: ShaderCache(state: .patched, size: ten, intel: intel, arm: arm, freeBytes: bytesPerGB)
    ])
    // Little space is no news where nothing grows.
    #expect(model.shaderCacheWarnings(for: try runner(model, preview)) == [warning])
    #expect(try Shown(model, preview) == Shown(true, ten, badge: "10 GB"))
    #expect(!model.canPickShaderCacheSize(for: try runner(model, preview)))
    model.setSwitchShown(false, .shaderCache, for: try runner(model, preview))
    #expect(jobs(model) == [.setShaderCache(runner: preview, size: nil)])
    model.setSwitchShown(true, .shaderCache, for: try runner(model, preview))
    #expect(jobs(model).isEmpty)
}

@Test(arguments: [
    (PatchState.missing, AppModel.shaderCacheNotFound), (.unsupported(reason: "Why not."), "Why not."),
])
@MainActor func withoutItsFilesItCannotBeTurned(_ state: PatchState, _ reason: String) async throws {
    let (model, _) = await loaded([preview: ShaderCache(state: state)])
    #expect(model.switchHint(.shaderCache, for: try runner(model, preview)) == reason)
}

/// The Log has the engine's reasons, once, and the window none of them.
@Test @MainActor func theLogSaysWhyAKindIsLeftOut() async throws {
    let (model, _) = await loaded([
        preview: ShaderCache(state: .original, intel: unknown, arm: limitGone), crossOver: off,
    ])
    await model.refresh()
    let lines = model.log.map(\.text).filter { $0.contains("compiled shaders") }
    #expect(lines.count == 2)
    #expect(
        lines.first?.hasSuffix("Intel bottles can't keep more compiled shaders: ntdll.so: it holds no known code")
            == true)
    #expect(lines.last?.hasSuffix("Arm bottles can't keep more compiled shaders: no call to it") == true)
}

// MARK: - Free space

@Test(arguments: [
    (UInt64(10_737_418_239), ten, "Only 10 GB is free on this disk. One game could fill it."),
    (10_737_418_240, ten, nil),
    (8 * bytesPerGB, five, nil),
    (bytesPerGB, five, "Only 1 GB is free on this disk. One game could fill it."),
    (bytesPerGB - 1, five, "Less than 1 GB is free on this disk. One game could fill it."),
    (nil, twenty, nil),
])
@MainActor func littleFreeSpaceIsWarnedOfAndThePickStillWorks(
    _ free: UInt64?, _ size: ShaderCacheSize, _ warning: String?
) async throws {
    let (model, _) = await loaded([preview: ShaderCache(state: .original, freeBytes: free)])
    #expect(model.shaderCacheWarnings(for: try runner(model, preview)).isEmpty)
    model.setSwitchShown(true, .shaderCache, for: try runner(model, preview))
    model.pickShaderCacheSize(size, for: try runner(model, preview))
    #expect(model.shaderCacheWarnings(for: try runner(model, preview)) == [warning].compactMap { $0 })
    #expect(jobs(model) == [.setShaderCache(runner: preview, size: size)])
}

// MARK: - Where it is offered, restore and review

@Test @MainActor func yaaglHasNoSuchSwitchAndNoBottleTakesIt() async throws {
    let (model, _) = await loaded([preview: off])
    let yaagl = try runner(model, Sample.yaagl)
    #expect(!model.runners(in: .shaderCache).contains { $0.path == Sample.yaagl })
    #expect(model.eligibility(of: yaagl, in: .shaderCache) == .unavailable(AppModel.shaderCacheCrossOverOnly))
    #expect(model.shaderCacheWarnings(for: yaagl).isEmpty)
    #expect(model.bottles(in: .shaderCache).isEmpty)
    let bottle = try #require(model.bottles.first)
    #expect(model.eligibility(of: bottle, in: .shaderCache) == .unavailable(AppModel.shaderCacheNoBottles))
}

@Test @MainActor func restoreOriginalsBringsTheLimitBack() async throws {
    let (model, _) = await loaded([preview: on(twenty), crossOver: on(five)])
    await model.restoreAll(of: try runner(model, preview))
    #expect(model.results[ResultKey(.shaderCache, preview)] == .done)
    #expect(model.history.last?.jobs.map(\.title).contains("Keep macOS's own 1 GB of compiled shaders") == true)
    #expect(try Shown(model, preview) == Shown(false))
    #expect(try Shown(model, crossOver) == Shown(true, five, badge: "5 GB"))
}

@Test @MainActor func theReviewTellsFirstUseAnotherSizeAndOffApart() async throws {
    let (model, _) = await loaded([preview: on(ten), crossOver: off])
    model.setSwitchShown(true, .shaderCache, for: try runner(model, crossOver))
    model.pickShaderCacheSize(twenty, for: try runner(model, preview))
    func item(_ path: URL) throws -> ReviewItem {
        try #require(model.reviewItems.first { $0.key == ResultKey(.shaderCache, path) })
    }
    #expect(try item(crossOver).does == AppModel.shaderCacheKeeps(ten))
    #expect(try item(crossOver).replaces == AppModel.shaderCacheChanges)
    #expect(try item(crossOver).keeps == AppModel.switchKeeps)
    #expect(try item(preview).does == AppModel.shaderCacheKeeps(twenty))
    #expect(try item(preview).replaces == AppModel.shaderCacheRewrites)
    #expect(try item(preview).keeps == nil)
    model.setSwitchShown(false, .shaderCache, for: try runner(model, preview))
    #expect(try item(preview).does == AppModel.shaderCacheStops)
    #expect(try item(preview).replaces == AppModel.shaderCachePutsBack)
    #expect(try item(preview).keeps == nil)
}

@Test @MainActor func onlyWithoutASizeIsItsJobARestore() {
    #expect(AppModel.isRestore(.setShaderCache(runner: preview, size: nil)))
    #expect(!AppModel.isRestore(.setShaderCache(runner: preview, size: five)))
    #expect(AppModel.section(of: .setShaderCache(runner: preview, size: five)) == .shaderCache)
    #expect(Job.setShaderCache(runner: preview, size: five).targets == [preview])
    #expect(Job.setShaderCache(runner: preview, size: five).bottles.isEmpty)
    #expect(Job.setShaderCache(runner: preview, size: five).card(for: preview) == .default)
}
