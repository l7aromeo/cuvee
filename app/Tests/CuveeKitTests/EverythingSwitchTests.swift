import Foundation
import Testing

@testable import CuveeKit

// The switch at the top of a runner's page: what it reads and says in each
// situation of the page, what sliding it on queues, and what sliding it off
// takes back. Nothing runs before Apply.

// MARK: - The page

private func day(_ number: Double) -> Date { Date(timeIntervalSince1970: number * 86_400) }

private let newestGPTK = GPTKVersion(id: "4", version: "4.0 beta 4", name: "GPTK 4.0 beta 4", published: day(400))
private let earlierGPTK = GPTKVersion(id: "3", version: "3.0", name: "GPTK 3.0", published: day(100))

private let newestDXMT = DXMTBuild(
    source: .release(tag: "v0.80"), date: day(300), commit: "8080808080", subject: "v0.80", carriesD3D12: false)
private let earlierDXMT = DXMTBuild(
    source: .release(tag: "v0.72"), date: day(100), commit: "7272727272", subject: "v0.72", carriesD3D12: false)
/// Builds of main: one made after the newest release, one before it.
private let laterMain = DXMTBuild(
    source: .commit(sha: "abcdef1234"), date: day(350), subject: "later", carriesD3D12: true)
private let earlierMain = DXMTBuild(
    source: .commit(sha: "1234abcdef"), date: day(200), subject: "earlier", carriesD3D12: true)

/// A CrossOver as it ships, whose own D3DMetal is too old for the switches in
/// front of it.
private let fresh = Runner(
    kind: .crossover, name: "CrossOver", path: Sample.crossOver, version: "26.3.0.39832", wine: .original,
    gptk: .stock(version: "3.0"), dxmt: .stock(version: "v0.72"), wineloader: .original, launcherEnv: .original,
    cpuFeatures: .original, videoDecoder: .original, shaderCache: ShaderCache(state: .original),
    rayTracing: RayTracing(state: .original, intel: .leftOut(.tooOld), arm: .absent),
    frameGeneration: FrameGeneration(state: .original, intel: .leftOut(.tooOld), arm: .absent))

/// The same with everything on, whole and current.
private let whole: Runner = {
    var runner = fresh
    runner.wine = .patched
    runner.card = .rtx4090
    runner.gptk = .installed(version: newestGPTK.version)
    runner.gptkOriginalKept = true
    runner.dxmt = .installed(version: newestDXMT.shortName)
    runner.dxmtCard = .rtx4090
    for part in [\Runner.wineloader, \.launcherEnv, \.cpuFeatures, \.videoDecoder] { runner[keyPath: part] = .patched }
    runner.shaderCache = ShaderCache(state: .patched, size: .standard)
    runner.rayTracing = RayTracing(state: .patched)
    runner.frameGeneration = FrameGeneration(state: .patched)
    return runner
}()

private func preview(_ runner: Runner) -> Runner {
    var runner = runner
    runner.name = "CrossOver Preview"
    runner.path = Sample.crossOverPreview
    return runner
}

private let noExtension = "DXMT without its NVIDIA extension (DXMT_ENABLE_NVEXT=1) presents no NVIDIA card"

/// A bottle on `backend` with or without what Cuvee puts into it.
private func bottle(
    _ name: String, _ backend: GraphicsBackend, whole: Bool = false, identity: BottleIdentity? = nil
) -> Bottle {
    let copier: DLLCopier = backend == .dxmt ? .dxmt : .gptk
    let without: BottleIdentity = backend == .dxmt ? .notApplicable(reason: noExtension) : .notSet
    let identity = identity ?? (whole ? .set : without)
    return Bottle(
        name: name, path: Sample.bottleRoot.appending(path: name), runner: .crossover, backend: backend,
        identity: identity, card: identity == .set ? .rtx4090 : nil,
        mirrorParts: Sample.dxmtBottleParts(copier: whole ? copier : nil),
        dxmtCard: whole && backend == .dxmt ? .rtx4090 : nil, nvidiaExtension: whole && backend == .dxmt,
        restorable: whole ? [copier] : [])
}

private func bottles(whole: Bool) -> [Bottle] {
    [
        bottle("One", .d3dmetal, whole: whole), bottle("Two", .d3dmetal, whole: whole),
        bottle("Three", .dxmt, whole: whole),
    ]
}

@MainActor
private func page(
    _ runners: [Runner], _ bottles: [Bottle], signedIn: Bool = true, picks: [URL: Card] = [:],
    builds: [DXMTBuild] = [newestDXMT, earlierDXMT, laterMain, earlierMain],
    versions: [GPTKVersion] = [newestGPTK, earlierGPTK]
) async -> (model: AppModel, shelf: Shelf) {
    let shelf = Shelf(runners: runners, bottles: bottles, versions: versions, builds: builds)
    let model = AppModel(
        engine: shelf, sessionStore: MemorySessionStore(signedIn ? PreviewEngine.madeUpSession : nil),
        termsStore: MemoryTermsStore(accepted: true), cardStore: MemoryCardStore(picks), isSampleData: true)
    await model.refresh()
    return (model, shelf)
}

/// The page's runner, as the model read it last.
@MainActor
private func runner(_ model: AppModel, _ path: URL = Sample.crossOver) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

/// Slides the page's switch.
@MainActor
private func slide(_ on: Bool, _ model: AppModel, _ path: URL = Sample.crossOver) throws {
    model.setEverythingShown(on, on: try runner(model, path))
}

@MainActor
private func line(_ model: AppModel, _ path: URL = Sample.crossOver) throws -> String {
    model.everythingLine(on: try runner(model, path))
}

@MainActor
private func isOn(_ model: AppModel, _ path: URL = Sample.crossOver) throws -> Bool {
    model.everythingShown(on: try runner(model, path))
}

private let everySwitch: [PatchSection] = [
    .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
]
private let everyPart = "GPU identity, 7 switches, Game Porting Toolkit, DXMT and 3 bottles"
/// The same as a put-back names it: the bottles themselves stay.
private let takenOut = "GPU identity, 7 switches, Game Porting Toolkit, DXMT and Cuvee's files in 3 bottles"

// MARK: - Turning it on

@Test @MainActor func aFreshPageSaysWhatTheSwitchTurnsOnAndSlidingItQueuesAllOfIt() async throws {
    let (model, shelf) = await page([fresh], bottles(whole: false))
    #expect(try !isOn(model))
    #expect(try model.canChangeEverything(on: runner(model)))
    #expect(try line(model) == "Turns on \(everyPart).")
    try slide(true, model)
    #expect(try isOn(model))
    #expect(try line(model) == "Queued: \(everyPart). Apply makes the changes.")
    let names = shelf.bottles.map(\.path)
    for section in [.wine, .gptk, .dxmt] + everySwitch {
        #expect(model.isSelected(Sample.crossOver, in: section), "\(section)")
    }
    #expect(model.isSelected(names[0], in: .gptk, on: Sample.crossOver))
    #expect(model.isSelected(names[1], in: .gptk, on: Sample.crossOver))
    #expect(model.isSelected(names[2], in: .dxmt, on: Sample.crossOver))
    #expect(model.tickedCount == 13)
    #expect(shelf.jobs.isEmpty)
    await model.apply()
    #expect(
        shelf.jobs == [
            .installGPTK(
                version: newestGPTK, session: PreviewEngine.madeUpSession, runners: [Sample.crossOver],
                bottles: Array(names[0...1]), source: Sample.crossOver),
            .installDXMT(
                build: newestDXMT, d3d12: false, runners: [Sample.crossOver], bottles: [names[2]],
                source: Sample.crossOver),
            .applyWineIdentity(runner: Sample.crossOver, bottles: names, card: .rtx4090),
            .setWineloaderHidden(runner: Sample.crossOver, hidden: true),
            .setLauncherEnv(runner: Sample.crossOver, on: true), .setCPUFeatures(runner: Sample.crossOver, on: true),
            .setVideoDecoder(runner: Sample.crossOver, on: true),
            .setShaderCache(runner: Sample.crossOver, size: .standard),
            .setRayTracing(runner: Sample.crossOver, on: true),
            .setFrameGeneration(runner: Sample.crossOver, on: true),
        ])
}

@Test @MainActor func whatIsStillOffIsNamed() async throws {
    var some = whole
    some.wineloader = .original
    some.launcherEnv = .original
    let (model, _) = await page(
        [some],
        [
            bottle("One", .d3dmetal, whole: true), bottle("Two", .d3dmetal, identity: .set),
            bottle("Three", .dxmt, whole: true),
        ])
    #expect(try !isOn(model))
    #expect(try line(model) == "Still off: 2 switches and 1 bottle.")
    try slide(true, model)
    #expect(try isOn(model))
    #expect(try line(model) == "Queued: 2 switches and 1 bottle. Apply makes the changes.")
    #expect(model.tickedCount == 3)
}

@Test(arguments: [PatchState.patchedEarlierIdentity, .partlyPatched, .patchedUnsigned])
@MainActor func whatIsBehindIsNamedAndBroughtUpToDate(_ state: PatchState) async throws {
    var behind = whole
    behind.wine = state
    behind.earlierCard = .rtx4090
    behind.cpuFeatures = state
    behind.gptk = .installed(version: earlierGPTK.version)
    behind.dxmt = .installed(version: earlierDXMT.shortName)
    var partly = bottle("One", .d3dmetal, whole: true)
    partly.mirrorParts[1].state = .original
    let (model, _) = await page([behind], [partly, bottle("Three", .dxmt, whole: true)])
    let named = "GPU identity, 1 switch, Game Porting Toolkit, DXMT and 1 bottle"
    #expect(try !isOn(model))
    #expect(try line(model) == "Needs an update: \(named).")
    try slide(true, model)
    #expect(try isOn(model))
    #expect(try line(model) == "Queued: \(named). Apply makes the changes.")
    let jobs = model.plannedJobs()
    #expect(jobs.contains(.setCPUFeatures(runner: Sample.crossOver, on: true)))
    #expect(jobs.contains { if case .installGPTK(newestGPTK, _, _, _, _, _) = $0 { true } else { false } })
    #expect(jobs.contains { if case .installDXMT(newestDXMT, _, _, _, _, _) = $0 { true } else { false } })
    #expect(jobs.contains { if case .applyWineIdentity = $0 { true } else { false } })
}

@Test @MainActor func whatIsOffAndWhatIsBehindAreNamedApart() async throws {
    var mixed = whole
    mixed.videoDecoder = .original
    mixed.launcherEnv = .patchedEarlierIdentity
    let (model, _) = await page([mixed], bottles(whole: true))
    #expect(try line(model) == "Still off: 1 switch. Needs an update: 1 switch.")
    try slide(true, model)
    #expect(try line(model) == "Queued: 2 switches. Apply makes the changes.")
}

@Test @MainActor func allThatIsOnAndCurrentReadsOnAndQueuesNothing() async throws {
    let (model, _) = await page([whole], bottles(whole: true))
    #expect(try isOn(model))
    #expect(try line(model) == "Everything here is on and up to date.")
    #expect(model.tickedCount == 0)
}

/// Ticking every row by hand is the same as the switch, and unticking one is
/// not.
@Test @MainActor func theSwitchFollowsTheRowsTickedByHand() async throws {
    var one = whole
    one.wineloader = .original
    let (model, _) = await page([one], bottles(whole: true))
    model.setSwitchShown(true, .wineloader, for: try runner(model))
    #expect(try isOn(model))
    model.setSwitchShown(false, .wineloader, for: try runner(model))
    #expect(try !isOn(model))
    #expect(try line(model) == "Still off: 1 switch.")
    // One queued to go off is off too, and the switch takes that back.
    model.setSwitchShown(false, .cpuFeatures, for: try runner(model))
    #expect(try line(model) == "Still off: 2 switches.")
    try slide(true, model)
    #expect(try isOn(model))
    #expect(model.plannedJobs() == [.setWineloaderHidden(runner: Sample.crossOver, hidden: true)])
}

/// Frames shown unpaced are a switch turned off, like any other.
@Test @MainActor func pacingTurnedOffIsTurnedOnToo() async throws {
    var unpaced = whole
    unpaced.frameGeneration = FrameGeneration(state: .patched, unpaced: .patched)
    let (model, _) = await page([unpaced], bottles(whole: true))
    #expect(try line(model) == "Still off: 1 switch.")
    try slide(true, model)
    #expect(model.plannedJobs() == [.setFramePacing(runner: Sample.crossOver, paced: true)])
}

// MARK: - What stays as it is

@Test @MainActor func whatIsGreyedOutStaysAndIsCounted() async throws {
    var some = whole
    some.videoDecoder = .unsupported(reason: "a build Cuvee does not know")
    some.launcherEnv = .missing
    some.wineloader = .original
    let (model, _) = await page([some], bottles(whole: true))
    let greyed = "2 can't be turned on; each says why."
    #expect(try line(model) == "Still off: 1 switch. \(greyed)")
    try slide(true, model)
    #expect(try isOn(model))
    #expect(try line(model) == "Queued: 1 switch. Apply makes the changes. \(greyed)")
    #expect(model.tickedCount == 1)
}

@Test @MainActor func besideWhatIsGreyedOutTheRestReadsOn() async throws {
    var some = whole
    some.videoDecoder = .missing
    let (model, _) = await page([some], bottles(whole: true))
    #expect(try isOn(model))
    #expect(try line(model) == "Everything else is on and up to date. 1 can't be turned on; it says why.")
}

@Test @MainActor func aPageWhereNothingCanBeTurnedOnSaysSo() async throws {
    let unknown = PatchState.unsupported(reason: "a build Cuvee does not know")
    var none = fresh
    none.wine = unknown
    none.gptk = .unsupported(reason: "no")
    none.dxmt = .unsupported(reason: "no")
    for part in [\Runner.wineloader, \.launcherEnv, \.cpuFeatures, \.videoDecoder] { none[keyPath: part] = unknown }
    none.shaderCache = ShaderCache(state: unknown)
    none.rayTracing = RayTracing(state: unknown)
    none.frameGeneration = FrameGeneration(state: unknown)
    let (model, _) = await page([none], bottles(whole: false))
    #expect(try !isOn(model))
    #expect(try !model.canChangeEverything(on: runner(model)))
    #expect(try line(model) == "Nothing here can be turned on; each row says why.")
    try slide(true, model)
    #expect(model.tickedCount == 0)
}

/// Sliding the switch on never goes back a version, and never loses the
/// Direct3D 12 a build of main brought.
@Test(arguments: [(laterMain, false), (earlierMain, true)])
@MainActor func aBuildNewerThanThePickersIsLeftAlone(_ held: DXMTBuild, _ hasD3D12: Bool) async throws {
    var newer = whole
    newer.dxmt = .installed(version: held.shortName)
    newer.dxmtHasD3D12 = hasD3D12
    newer.wineloader = .original
    let (model, _) = await page([newer], bottles(whole: true))
    #expect(try line(model) == "Still off: 1 switch.")
    try slide(true, model)
    #expect(try isOn(model))
    #expect(!model.isSelected(Sample.crossOver, in: .dxmt))
}

/// An earlier build of main without Direct3D 12 is an earlier version.
@Test @MainActor func anEarlierBuildOfMainNeedsAnUpdate() async throws {
    var older = whole
    older.dxmt = .installed(version: earlierMain.shortName)
    let (model, _) = await page([older], bottles(whole: true))
    #expect(try line(model) == "Needs an update: DXMT.")
}

/// A CrossOver's own GPTK newer than any Apple lists.
private let beyondApples = ComponentState.stock(version: "4.0 beta 5")

/// A CrossOver whose own D3DMetal is newer than any Apple lists keeps it. A
/// shared bottle that has Cuvee's files from another CrossOver is on there
/// too, though this one has none to copy; one without them stays off.
@Test @MainActor func aCrossOversOwnNewerGPTKIsLeftAlone() async throws {
    var newer = whole
    newer.gptk = beyondApples
    let (model, _) = await page([newer], bottles(whole: true))
    let stays = "CrossOver's own Game Porting Toolkit is newer than what Cuvee would install, so it stays."
    #expect(try line(model) == "Everything else is on and up to date. \(stays)")
    #expect(try !model.rowShown(.gptk, of: .runner(runner(model))))
    try slide(true, model)
    #expect(model.tickedCount == 0)
    let some = [bottle("One", .d3dmetal, whole: true), bottle("Two", .d3dmetal)]
    let (without, _) = await page([newer], some)
    #expect(
        try line(without) == "Everything else is on and up to date. \(stays) 1 can't be turned on; it says why.")
}

/// Signed out nothing tells that it is newer, so GPTK is ticked with the
/// rest. Once Apple's list is there, it goes back out, and the bottles' rows
/// that waited on it with it; the other rows stay queued.
@Test @MainActor func aCrossOversOwnNewerGPTKIsLeftAloneOnceSignedIn() async throws {
    var newer = fresh
    newer.gptk = beyondApples
    let (model, _) = await page([newer], bottles(whole: false), signedIn: false)
    try slide(true, model)
    #expect(model.isSelected(Sample.crossOver, in: .gptk))
    await model.signedIn(with: PreviewEngine.madeUpSession.cookies)
    #expect(try isOn(model))
    #expect(
        try line(model)
            == "Queued: GPU identity, 5 switches, DXMT and 1 bottle. Apply makes the changes. CrossOver's own Game "
            + "Porting Toolkit is newer than what Cuvee would install, so it stays. 4 can't be turned on; each says why."
    )
    #expect(!model.plannedJobs().contains { AppModel.section(of: $0) == .gptk })
    // One picked by hand is the user's, older or not.
    model.pickGPTKVersion(earlierGPTK.id, for: try runner(model))
    model.setSelected(true, Sample.crossOver, in: .gptk)
    await model.loadGPTKVersions()
    #expect(model.isSelected(Sample.crossOver, in: .gptk))
    // So is one ticked by hand before the sign-in.
    let (byHand, _) = await page([newer], [], signedIn: false)
    byHand.setSelected(true, Sample.crossOver, in: .gptk)
    await byHand.signedIn(with: PreviewEngine.madeUpSession.cookies)
    #expect(byHand.isSelected(Sample.crossOver, in: .gptk))
}

/// Apple takes a beta off its list once a later one is out: what Cuvee put in
/// from it is an earlier version all the same.
@Test @MainActor func aGPTKAppleNoLongerListsNeedsAnUpdate() async throws {
    var older = whole
    older.gptk = .installed(version: "4.0 beta 3")
    let (model, _) = await page([older], bottles(whole: true))
    #expect(try line(model) == "Needs an update: Game Porting Toolkit.")
    try slide(true, model)
    #expect(try isOn(model))
    #expect(model.isSelected(Sample.crossOver, in: .gptk))
}

/// It says "up to date" only where the lists tell: not signed out of Apple,
/// nor for a build no longer listed, nor for one that stays though it is
/// older.
@Test @MainActor func whatTheListsDoNotTellIsNotCalledUpToDate() async throws {
    let on = "Everything here is on."
    let (signedOut, _) = await page([whole], bottles(whole: true), signedIn: false)
    #expect(try isOn(signedOut))
    #expect(try line(signedOut) == on)
    let (listsNothing, _) = await page([whole], bottles(whole: true), builds: [])
    #expect(try line(listsNothing) == on)
    var unlisted = whole
    unlisted.dxmt = .installed(version: "0000000")
    let (notListed, _) = await page([unlisted], bottles(whole: true))
    #expect(try line(notListed) == on)
    var older = whole
    older.dxmt = .installed(version: earlierMain.shortName)
    older.dxmtHasD3D12 = true
    let (stays, _) = await page([older], bottles(whole: true))
    #expect(try line(stays) == on)
    var newer = whole
    newer.dxmt = .installed(version: laterMain.shortName)
    let (current, _) = await page([newer], bottles(whole: true))
    #expect(try line(current) == "Everything here is on and up to date.")
}

/// Only a GPU identity tick changes the card of a DXMT newer than the
/// picker's and leaves its build.
@Test @MainActor func aNewerDXMTThatTellsAnotherCardFollowsTheGPUIdentity() async throws {
    var newer = whole
    newer.dxmt = .installed(version: laterMain.shortName)
    newer.dxmtCard = .rtx5090
    let (model, _) = await page([newer], bottles(whole: true))
    #expect(try line(model) == "Needs an update: GPU identity.")
    try slide(true, model)
    #expect(try isOn(model))
    let builds = model.plannedJobs().compactMap { job in
        if case .installDXMT(let build, _, _, _, _, _) = job { build } else { nil }
    }
    #expect(builds == [laterMain])
    // Taken back, the picker stands where it stood.
    try slide(false, model)
    #expect(model.dxmtPicks.isEmpty)
    #expect(model.tickedCount == 0)
}

/// A bottle picked by hand has a row for each backend, and only the one of the
/// backend it uses is its own: both put their DLLs in the same place, so the
/// other would only take that one's out. One on no backend has GPTK's.
@Test(arguments: [(GraphicsBackend.d3dmetal, PatchSection.gptk), (.dxmt, .dxmt), (.unset, .gptk)])
@MainActor func aBottleCountsOnceByTheRowItUses(_ backend: GraphicsBackend, _ row: PatchSection) async throws {
    var picked = bottle("One", backend, whole: true)
    picked.pickedByHand = true
    let (on, _) = await page([whole], [picked])
    #expect(try line(on) == "Everything here is on and up to date.")
    picked = bottle("One", backend)
    picked.pickedByHand = true
    let (off, _) = await page([whole], [picked])
    #expect(try line(off) == "Still off: 1 bottle.")
    try slide(true, off)
    #expect(try isOn(off))
    #expect(off.tickedCount == 1)
    #expect(off.isSelected(picked.path, in: row))
}

@Test @MainActor func aBottleThatCannotBeReadIsNotTurnedOn() async throws {
    let (model, _) = await page([whole], [bottle("One", .d3dmetal, whole: true), Sample.unreadableBottle])
    #expect(try line(model) == "Everything else is on and up to date. 1 can't be turned on; it says why.")
}

// MARK: - What the page lists as left to do

private let one = Sample.bottleRoot.appending(path: "One")
private let three = Sample.bottleRoot.appending(path: "Three")

/// A row whose files read whole can have something left that only its Apply
/// does, such as a new bottle's card. What games are told lists it, so the
/// switch cannot say that everything is up to date.
@Test(arguments: [
    (Sample.crossOver, Remedy.gpuIdentity, "GPU identity"), (Sample.crossOver, .dxmt, "DXMT"),
    (one, .bottleIdentity(one), "GPU identity"), (one, .bottleGPTK(one), "1 bottle"),
    (three, .bottleDXMT(three), "1 bottle"),
])
@MainActor func whatIsLeftToDoNeedsAnUpdate(_ target: URL, _ remedy: Remedy, _ named: String) async throws {
    let (model, shelf) = await page([whole], bottles(whole: true))
    shelf.leftToDo = [target: [remedy]]
    await model.refresh()
    #expect(try line(model) == "Needs an update: \(named).")
    try slide(true, model)
    #expect(try isOn(model))
    #expect(try line(model) == "Queued: \(named). Apply makes the changes.")
    #expect(try model.isQueued(remedy, on: runner(model)))
}

/// A card or another build is the user's to pick, and a bottle's own setting
/// theirs to change: the switch does neither, so it does not wait for them.
@Test @MainActor func whatOnlyTheUserCanChangeDoesNotKeepItOff() async throws {
    let (model, shelf) = await page([whole], bottles(whole: true))
    let file = one.appending(path: "cxbottle.conf")
    shelf.leftToDo = [
        Sample.crossOver: [.card(.rtx5090), .otherDXMTBuild], one: [.setting("D3DM_DEVICE_ID", file: file)],
    ]
    await model.refresh()
    #expect(try isOn(model))
}

/// A DXMT bottle takes the card only once its NVIDIA extension is on, which
/// its own row turns on, so both go into one Apply.
@Test @MainActor func aNewDXMTBottleGetsItsCardInTheSameApply() async throws {
    let (model, shelf) = await page([whole], [bottle("Three", .dxmt), bottle("One", .d3dmetal, whole: true)])
    shelf.leftToDo = [three: [.bottleDXMT(three), .bottleIdentity(three)]]
    await model.refresh()
    #expect(try line(model) == "Still off: 1 bottle. Needs an update: GPU identity.")
    try slide(true, model)
    #expect(try line(model) == "Queued: GPU identity and 1 bottle. Apply makes the changes.")
    #expect(model.plannedJobs().map(AppModel.section(of:)) == [.dxmt, .wine])
}

/// What the engine finds after the switch was slid on is queued as well, so
/// it does not go off by itself.
@Test @MainActor func whatIsFoundLeftToDoLaterIsQueuedToo() async throws {
    var some = whole
    some.wineloader = .original
    let (model, shelf) = await page([some], bottles(whole: true))
    try slide(true, model)
    shelf.leftToDo = [Sample.crossOver: [.gpuIdentity]]
    await model.loadGamesSee()
    #expect(try isOn(model))
    #expect(model.isSelected(Sample.crossOver, in: .wine))
}

/// What comes up while CrossOver runs waits as its rows do, and is queued once
/// it quits.
@Test @MainActor func whatIsFoundWhileItRunsIsQueuedOnceItQuits() async throws {
    var some = whole
    some.wineloader = .original
    let (model, shelf) = await page([some], bottles(whole: true))
    try slide(true, model)
    var held = some
    held.blockers = [Blocker(.running, "CrossOver is running. Quit it and try again.")]
    shelf.runners = [held]
    shelf.leftToDo = [Sample.crossOver: [.gpuIdentity]]
    await model.refresh()
    #expect(try !isOn(model))
    #expect(!model.isSelected(Sample.crossOver, in: .wine))
    shelf.runners = [some]
    await model.rereadRunning()
    #expect(try isOn(model))
    #expect(model.isSelected(Sample.crossOver, in: .wine))
}

/// A shared bottle's card comes with whichever page's GPU identity is queued,
/// so the other page does not wait for it too.
@Test @MainActor func aSharedBottlesCardComesFromEitherPage() async throws {
    let (model, shelf) = await page([whole, preview(whole)], bottles(whole: true))
    shelf.leftToDo = [one: [.bottleIdentity(one)]]
    await model.refresh()
    #expect(try line(model) == "Needs an update: GPU identity.")
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    #expect(try line(model) == "Everything here is on and up to date.")
}

// MARK: - Another card

@Test @MainActor func anotherCardPickedNeedsTheGPUIdentityAndDXMTAgain() async throws {
    let (model, _) = await page([whole], bottles(whole: true), picks: [Sample.crossOver: .rtx5090])
    #expect(try line(model) == "Needs an update: GPU identity, DXMT and 1 bottle.")
    try slide(true, model)
    #expect(try isOn(model))
    #expect(model.plannedJobs().map(AppModel.section(of:)) == [.dxmt, .wine])
}

// MARK: - Apple's sign-in

/// GPTK is ticked as by hand while signed out. Its version is known only once
/// signed in, and then the switches that need it join, so the switch is not
/// slid twice.
@Test @MainActor func whatASignInMakesPossibleIsQueuedToo() async throws {
    let (model, _) = await page([fresh], bottles(whole: false), signedIn: false)
    let signIn = "Sign in to Apple for the Game Porting Toolkit; 2 more switches need it."
    let some = "GPU identity, 5 switches, Game Porting Toolkit, DXMT and 3 bottles"
    #expect(try line(model) == "Turns on \(some). \(signIn)")
    try slide(true, model)
    #expect(try isOn(model))
    #expect(try line(model) == "Queued: \(some). Apply makes the changes. \(signIn)")
    await model.signedIn(with: PreviewEngine.madeUpSession.cookies)
    #expect(try isOn(model))
    #expect(try line(model) == "Queued: \(everyPart). Apply makes the changes.")
}

/// Only a switch that GPTK alone keeps off counts as waiting for the sign-in.
/// One this Mac or an unknown file keeps off cannot be turned on either way.
@Test @MainActor func aSwitchThatASignInDoesNotHelpIsNotSaidToNeedIt() async throws {
    var some = fresh
    some.frameGeneration?.dlssOff = "This macOS turns DLSS off."
    let greyed = "1 can't be turned on; it says why."
    let signIn = "Sign in to Apple for the Game Porting Toolkit"
    let (held, _) = await page([some], bottles(whole: false), signedIn: false)
    #expect(try line(held).hasSuffix(" \(greyed) \(signIn); 1 more switch needs it."))
    some.rayTracing?.intel = .leftOut(.unknownFile(file: "ntdll.so", reason: "unknown build"))
    let (unknown, _) = await page([some], bottles(whole: false), signedIn: false)
    #expect(try line(unknown).hasSuffix(" 2 can't be turned on; each says why. \(signIn)."))
}

/// What the user takes back by hand on a page that was turned on.
private enum TakenBack: CaseIterable {
    case bottleRow, queuedSwitch, switchOnDisk, rowOnDisk
}

/// Once the user takes one back, nothing is queued by itself any more.
@Test(arguments: TakenBack.allCases)
@MainActor private func aRowTakenBackEndsWhatTheSwitchAskedFor(_ what: TakenBack) async throws {
    var some = fresh
    some.launcherEnv = .patched
    some.dxmt = whole.dxmt
    some.dxmtCard = whole.dxmtCard
    let (model, shelf) = await page([some], bottles(whole: false), signedIn: false)
    try slide(true, model)
    switch what {
    case .bottleRow: model.setSelected(false, shelf.bottles[2].path, in: .dxmt, on: Sample.crossOver)
    case .queuedSwitch: model.setSwitchShown(false, .cpuFeatures, for: try runner(model))
    case .switchOnDisk: model.setSwitchShown(false, .launcherEnv, for: try runner(model))
    case .rowOnDisk: model.setRowShown(false, .dxmt, of: .runner(try runner(model)))
    }
    let count = model.tickedCount
    await model.signedIn(with: PreviewEngine.madeUpSession.cookies)
    #expect(try !isOn(model))
    #expect(model.tickedCount == count)
}

/// Nor once the user signed out, which takes the GPTK rows back.
@Test @MainActor func signingOutEndsWhatTheSwitchAskedFor() async throws {
    let (model, _) = await page([fresh], bottles(whole: false))
    try slide(true, model)
    model.signOut()
    let count = model.tickedCount
    await model.signedIn(with: PreviewEngine.madeUpSession.cookies)
    #expect(model.tickedCount == count)
}

/// Signed out nothing installs GPTK, so the switches queued to go on after it
/// are taken back with it.
@Test @MainActor func signingOutTakesBackTheSwitchesThatWaitForGPTK() async throws {
    let (model, _) = await page([fresh], [])
    try slide(true, model)
    #expect(model.isSelected(Sample.crossOver, in: .rayTracing))
    model.signOut()
    #expect(!model.isSelected(Sample.crossOver, in: .rayTracing))
    #expect(!model.isSelected(Sample.crossOver, in: .frameGeneration))
    #expect(model.isSelected(Sample.crossOver, in: .cpuFeatures))
    #expect(
        try line(model)
            == "Still off: Game Porting Toolkit. "
            + "Sign in to Apple for the Game Porting Toolkit; 2 more switches need it.")
}

/// Nor once nothing of it is queued any more, as when the disk has it.
@Test @MainActor func aPageWithNothingQueuedIsDone() async throws {
    var some = whole
    some.wineloader = .original
    let (model, shelf) = await page([some], bottles(whole: true))
    try slide(true, model)
    shelf.runners = [whole]
    await model.refresh()
    #expect(model.tickedCount == 0)
    shelf.runners = [some]
    await model.refresh()
    #expect(try !isOn(model))
    #expect(model.tickedCount == 0)
}

/// Nor does Apply leave anything behind that queues by itself.
@Test @MainActor func afterApplyNothingIsQueuedByItself() async throws {
    let (model, shelf) = await page([fresh], bottles(whole: false))
    try slide(true, model)
    await model.apply()
    shelf.runners = [whole]
    shelf.bottles = bottles(whole: true)
    await model.refresh()
    #expect(try isOn(model))
    var later = whole
    later.wineloader = .original
    shelf.runners = [later]
    await model.refresh()
    #expect(try !isOn(model))
    #expect(model.tickedCount == 0)
}

// MARK: - While it waits

@Test @MainActor func aCrossOverThatRunsHoldsTheSwitchWhereTheDiskHasIt() async throws {
    let running = Blocker(.running, "CrossOver is running. Quit it and try again.")
    var held = fresh
    held.blockers = [running]
    let (model, shelf) = await page([held], bottles(whole: false))
    #expect(try !isOn(model))
    #expect(try !model.canChangeEverything(on: runner(model)))
    #expect(try model.everythingHint(on: runner(model)) == running.message)
    #expect(try line(model) == "Turns on \(everyPart).")
    try slide(true, model)
    #expect(model.tickedCount == 0)
    var on = whole
    on.blockers = [running]
    shelf.runners = [on]
    shelf.bottles = bottles(whole: true)
    await model.refresh()
    #expect(try isOn(model))
    #expect(try !model.canChangeEverything(on: runner(model)))
}

@Test(waitLimit) @MainActor func aRunHoldsTheSwitch() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .milliseconds(30))
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    let edition = try runner(model, Sample.yaaglZZZ)
    model.setEverythingShown(true, on: edition)
    let run = Task { await model.apply() }
    try await until { model.run.isRunning }
    #expect(!model.canChangeEverything(on: edition))
    let busy = try #require(model.busyNote)
    #expect(model.everythingHint(on: edition) == busy)
    model.setEverythingShown(false, on: edition)
    #expect(model.everythingShown(on: edition))
    model.cancelRun()
    await run.value
}

/// What is queued can be taken back while its runner is held.
@Test @MainActor func aHeldQueueCanBeTakenBack() async throws {
    let (model, shelf) = await page([fresh], bottles(whole: false))
    try slide(true, model)
    var held = fresh
    held.blockers = [Blocker(.running, "CrossOver is running. Quit it and try again.")]
    shelf.runners = [held]
    await model.refresh()
    #expect(try isOn(model))
    #expect(try model.canChangeEverything(on: runner(model)))
    try slide(false, model)
    #expect(model.tickedCount == 0)
}

// MARK: - Two CrossOvers

/// Each page's switch takes back what is queued on that page alone, and a
/// bottle queued on one page is not moved to the other.
@Test @MainActor func aBottleQueuedOnTheOtherPageStaysThere() async throws {
    let (model, shelf) = await page([fresh, preview(fresh)], bottles(whole: false))
    let shared = shelf.bottles.map(\.path)
    try slide(true, model)
    try slide(true, model, Sample.crossOverPreview)
    for path in [Sample.crossOver, Sample.crossOverPreview] { #expect(try isOn(model, path)) }
    #expect(model.isSelected(shared[0], in: .gptk, on: Sample.crossOver))
    #expect(model.tickedCount == 23)
    try slide(false, model, Sample.crossOverPreview)
    #expect(try isOn(model))
    #expect(try !isOn(model, Sample.crossOverPreview))
    #expect(model.tickedCount == 13)
}

/// A shared bottle holds one card, so with two picked it cannot be right for
/// both pages, and neither takes it from the other.
@Test @MainActor func aSharedBottleThatTellsTheOthersCardIsNotBehind() async throws {
    var other = preview(whole)
    other.card = .rtx5090
    other.dxmtCard = .rtx5090
    let (model, _) = await page(
        [whole, other], bottles(whole: true), picks: [Sample.crossOverPreview: .rtx5090])
    #expect(try isOn(model))
    #expect(try isOn(model, Sample.crossOverPreview))
}

// MARK: - Yaagl

@Test @MainActor func aYaaglPageHasTheSwitchForWhatItHas() async throws {
    let yaagl = Runner(
        kind: .yaagl, name: "Yaagl OS", path: Sample.yaagl, version: nil, wine: .original, renderBackend: .dxmt,
        dxmt: .stock(version: "v0.72"))
    let (model, shelf) = await page([yaagl], bottles(whole: false))
    #expect(try line(model, Sample.yaagl) == "Turns on GPU identity and DXMT.")
    try slide(true, model, Sample.yaagl)
    #expect(try line(model, Sample.yaagl) == "Queued: GPU identity and DXMT. Apply makes the changes.")
    await model.apply()
    #expect(shelf.jobs.map(AppModel.section(of:)) == [.dxmt, .wine])
}

// MARK: - Turning it off

@Test @MainActor func slidingItOffDropsWhatIsQueued() async throws {
    var some = whole
    some.wineloader = .original
    some.launcherEnv = .patchedEarlierIdentity
    let (model, _) = await page([some], bottles(whole: true))
    try slide(true, model)
    try slide(false, model)
    #expect(try !isOn(model))
    #expect(model.tickedCount == 0)
    #expect(try !model.isPutBackQueued(on: runner(model)))
    #expect(try line(model) == "Still off: 1 switch. Needs an update: 1 switch.")
}

@Test @MainActor func withAllAppliedSlidingItOffQueuesPuttingEverythingBack() async throws {
    let (model, shelf) = await page([whole], bottles(whole: true))
    try slide(false, model)
    #expect(try !isOn(model))
    #expect(try model.isPutBackQueued(on: runner(model)))
    #expect(try line(model) == "Queued to take out: \(takenOut). Turn this on to keep everything as it is.")
    // One change of the page, in the footer, the sidebar and Review.
    #expect(model.queuedSummary == "1 change queued for CrossOver")
    #expect(try model.queuedCount(of: runner(model)) == 1)
    #expect(try model.status(of: runner(model)) == .queued)
    let review = try #require(model.reviewItems.first)
    #expect(model.reviewItems.count == 1)
    #expect(review.title == "Put everything back")
    #expect(review.target == "CrossOver")
    #expect(review.does == "Takes out \(takenOut).")
    #expect(review.cannotKeep == nil)
    #expect(shelf.jobs.isEmpty)
    #expect(model.applyBlockedReason == nil)
    await model.apply()
    let names = shelf.bottles.map(\.path)
    #expect(
        shelf.jobs == [
            .restoreWineIdentity(runner: Sample.crossOver, bottles: names),
            .restoreGPTK(runners: [Sample.crossOver], bottles: Array(names[0...1])),
            .restoreDXMT(runners: [Sample.crossOver], bottles: [names[2]]),
            .setWineloaderHidden(runner: Sample.crossOver, hidden: false),
            .setLauncherEnv(runner: Sample.crossOver, on: false), .setCPUFeatures(runner: Sample.crossOver, on: false),
            .setVideoDecoder(runner: Sample.crossOver, on: false),
            .setShaderCache(runner: Sample.crossOver, size: nil),
            .setRayTracing(runner: Sample.crossOver, on: false),
            .setFrameGeneration(runner: Sample.crossOver, on: false),
        ])
    #expect(try !model.isPutBackQueued(on: runner(model)))
    let said = model.log.map(\.text).filter { $0.hasSuffix(": put back what Cuvee replaced.") }
    #expect(said.count == shelf.jobs.count)
    // The bottles' rows on this page say how it went.
    #expect(model.results[model.resultKey(of: names[2], in: .dxmt, on: Sample.crossOver)] == .done)
}

/// While it is queued, the page's rows wait with that reason, so none can
/// say the opposite, and sliding the switch on takes it back.
@Test @MainActor func aQueuedPutBackHoldsTheRowsAndIsTakenBack() async throws {
    let (model, shelf) = await page([whole], bottles(whole: true))
    try slide(false, model)
    let page = try runner(model)
    let waits = Eligibility.unavailable(try #require(model.waitsForPutBack(on: page)))
    #expect(model.eligibility(of: page, in: .wine) == waits)
    #expect(model.eligibility(of: page, in: .gptk) == waits)
    #expect(!model.canChangeSwitch(.cpuFeatures, for: page))
    #expect(model.eligibility(of: shelf.bottles[2], in: .dxmt, on: page) == waits)
    // The page says it once, at its top, and no row repeats it.
    #expect(model.pageSaysWhy(of: page))
    #expect(model.canChangeEverything(on: page))
    try slide(true, model)
    #expect(try isOn(model))
    #expect(!model.isPutBackQueued(on: page))
    #expect(!model.pageSaysWhy(of: page))
    #expect(model.tickedCount == 0)
    #expect(model.eligibility(of: page, in: .wine).canTick)
}

/// What else a hand can use on the page: every picker, switch, row and button
/// that would change something of its own.
private enum PageControl: CaseIterable {
    case card, gptkVersion, dxmtBuild, d3d12, d3d12Build, shaderCacheSize, aSwitch, row, bottleRow, remedy
    case rowAgain, bottleRowAgain, restoreAll

    @MainActor func use(_ model: AppModel, _ page: Runner, _ bottle: Bottle) async {
        switch self {
        case .card: await model.pick(.rtx5090, for: page)
        case .gptkVersion: model.pickGPTKVersion(earlierGPTK.id, for: page)
        case .dxmtBuild: model.pickDXMTBuild(earlierDXMT.id, for: page)
        case .d3d12: model.pickDXMTD3D12(true, for: page)
        case .d3d12Build: model.chooseDXMTD3D12Build(for: page)
        case .shaderCacheSize: model.pickShaderCacheSize(ShaderCacheSize(mebibytes: 20_480), for: page)
        case .aSwitch: model.setSwitchShown(false, .cpuFeatures, for: page)
        case .row: model.setRowShown(false, .gptk, of: .runner(page))
        case .bottleRow: model.setRowShown(false, .dxmt, of: .bottle(bottle, on: page))
        case .rowAgain: model.doRowAgain(.gptk, of: .runner(page))
        case .bottleRowAgain: model.doRowAgain(.dxmt, of: .bottle(bottle, on: page))
        case .remedy: await model.queue(.gpuIdentity, on: page)
        case .restoreAll: await model.restoreAll(of: page)
        }
    }
}

/// What the controls of a page show and have done.
private struct PageState: Equatable {
    let ticked, jobs: Int
    let card: Card
    let gptk, dxmt: String?
    let hasD3D12: Bool
    let isPutBackQueued: Bool

    @MainActor init(_ model: AppModel, _ page: Runner, _ shelf: Shelf) {
        ticked = model.tickedCount
        jobs = shelf.jobs.count
        card = model.card(for: page)
        gptk = model.gptkPickerChoice(of: page)
        dxmt = model.dxmtPickerChoice(of: page)
        hasD3D12 = model.dxmtD3D12Shown(for: page)
        isPutBackQueued = model.isPutBackQueued(on: page)
    }
}

/// Each works on a page that is on, and none beside a queued put-back: it
/// neither queues something of its own nor puts a part back early.
@Test(arguments: PageControl.allCases) @MainActor private func onlyTheTopSwitchWorksWhileThePageGoesBack(
    _ control: PageControl
) async throws {
    // Direct3D 12 can be turned only where the build held can carry it.
    let held = control == .d3d12 ? laterMain : newestDXMT
    for goesBack in [false, true] {
        var on = whole
        on.dxmt = .installed(version: held.shortName)
        let (model, shelf) = await page([on], bottles(whole: true), builds: [newestDXMT, earlierDXMT, laterMain])
        if goesBack { try slide(false, model) }
        let page = try runner(model)
        #expect(model.isPutBackQueued(on: page) == goesBack)
        #expect((model.pageWaits(of: page) != nil) == goesBack)
        let before = PageState(model, page, shelf)
        await control.use(model, page, shelf.bottles[2])
        #expect((PageState(model, page, shelf) == before) == goesBack)
    }
}

/// The page says why at its top, which may be scrolled away, so each control
/// says it too, as its help and to VoiceOver.
@Test @MainActor func eachControlSaysThatThePageGoesBack() async throws {
    let (model, _) = await page([whole], bottles(whole: true))
    #expect(try model.pageWaits(of: runner(model)) == nil)
    #expect(try model.restoreWaits(runner: runner(model)) == nil)
    #expect(try model.canTurnOff(.runner(runner(model)), in: .dxmt))
    try slide(false, model)
    let page = try runner(model)
    let why = "Everything on this page is queued to be put back. Turn on the switch at the top to keep it."
    #expect(model.pageWaits(of: page) == why)
    #expect(model.waitsForPutBack(on: page) == why)
    #expect(model.restoreWaits(runner: page) == why)
    #expect(!model.canTurnOff(.runner(page), in: .dxmt))
    #expect(model.switchHint(.cpuFeatures, for: page) == why)
    #expect(model.dxmtD3D12Hint(for: page) == why)
    #expect(model.eligibility(of: page, in: .wine) == .unavailable(why))
    // A line under Left to do does not repeat it; its button says it.
    #expect(model.eligibility(of: .card(.rtx5090), on: page) == .unavailable(why))
    #expect(model.hold(of: .card(.rtx5090), on: page) == nil)
}

/// A bottle keeps its copies while another CrossOver, which runs it too,
/// still has Cuvee's; the last one takes them out.
@Test @MainActor func aSharedBottleKeepsItsFilesWhileAnotherCrossOverUsesThem() async throws {
    let (model, shelf) = await page([whole, preview(whole)], bottles(whole: true))
    try slide(false, model)
    #expect(
        try line(model)
            == "Queued to take out: GPU identity, 7 switches, Game Porting Toolkit and DXMT. "
            + "Turn this on to keep everything as it is.")
    #expect(model.plannedJobs().contains(.restoreDXMT(runners: [Sample.crossOver], bottles: [])))
    shelf.runners = [whole, preview(fresh)]
    await model.refresh()
    #expect(
        model.plannedJobs().contains(
            .restoreDXMT(runners: [Sample.crossOver], bottles: [shelf.bottles[2].path])))
}

/// Put back in one Apply, each bottle goes back once, with the last page, and
/// so does what a bottle held for a backend it used before.
@Test @MainActor func twoPagesPutBackTogetherShareTheBottles() async throws {
    var moved = bottle("Moved", .other("DXVK"), identity: .notApplicable(reason: "It uses DXVK."))
    moved.identityRestorable = true
    let shared = bottles(whole: true)
    let (model, _) = await page([whole, preview(whole)], shared + [moved])
    try slide(false, model)
    try slide(false, model, Sample.crossOverPreview)
    let jobs = model.plannedJobs()
    let names = shared.map(\.path)
    #expect(jobs.contains(.restoreGPTK(runners: [Sample.crossOver], bottles: [])))
    #expect(jobs.contains(.restoreGPTK(runners: [Sample.crossOverPreview], bottles: Array(names[0...1]))))
    #expect(jobs.contains(.restoreDXMT(runners: [Sample.crossOver], bottles: [])))
    #expect(jobs.contains(.restoreDXMT(runners: [Sample.crossOverPreview], bottles: [names[2]])))
    #expect(jobs.contains(.restoreWineIdentity(runner: Sample.crossOver, bottles: names)))
    #expect(jobs.contains(.restoreWineIdentity(runner: Sample.crossOverPreview, bottles: names + [moved.path])))
    #expect(model.reviewItems.map(\.target) == ["CrossOver", "CrossOver Preview"])
    #expect(model.reviewItems.allSatisfy { $0.keeps == nil })
    #expect(model.queuedSummary == "2 changes queued for CrossOver and CrossOver Preview")
    // The page whose job took the bottle says how it went there.
    await model.apply()
    #expect(model.results[model.resultKey(of: names[2], in: .dxmt, on: Sample.crossOverPreview)] == .done)
    #expect(model.results[model.resultKey(of: names[2], in: .dxmt, on: Sample.crossOver)] == nil)
}

/// GPTK and DXMT each stay only in the bottles the other CrossOver has that one
/// for.
@Test @MainActor func aSharedBottleGivesUpWhatTheOtherCrossOverHasNot() async throws {
    var other = preview(whole)
    other.dxmt = .stock(version: "v0.72")
    let (model, shelf) = await page([whole, other], bottles(whole: true))
    try slide(false, model)
    let jobs = model.plannedJobs()
    #expect(jobs.contains(.restoreGPTK(runners: [Sample.crossOver], bottles: [])))
    #expect(jobs.contains(.restoreDXMT(runners: [Sample.crossOver], bottles: [shelf.bottles[2].path])))
}

/// Changing a bottle, every CrossOver must be closed, since each may run it.
@Test @MainActor func aPutBackSaysWhatMustBeClosedAndWhichBottlesStay() async throws {
    let (model, shelf) = await page([whole, preview(whole)], bottles(whole: true))
    try slide(false, model)
    #expect(model.mustBeClosed == ["CrossOver"])
    #expect(
        model.reviewItems.first?.keeps == "Bottles keep Cuvee's files while another CrossOver has Cuvee's GPTK or DXMT."
    )
    shelf.runners = [whole, preview(fresh)]
    await model.refresh()
    #expect(model.mustBeClosed == ["CrossOver", "CrossOver Preview"])
    #expect(try #require(model.reviewItems.first).keeps == nil)
}

/// A GPTK put in over another tool's has no original to go back to.
@Test @MainActor func whatCannotBePutBackIsSaidInReview() async throws {
    var kept = whole
    kept.gptkOriginalKept = false
    let (model, _) = await page([kept], bottles(whole: true))
    try slide(false, model)
    #expect(
        try line(model).hasPrefix("Queued to take out: GPU identity, 7 switches, DXMT and Cuvee's files in 3 bottles."))
    let review = try #require(model.reviewItems.first)
    #expect(review.cannotKeep?.hasPrefix("Cuvee's GPTK stays. CrossOver's own GPTK was not kept") == true)
    #expect(
        model.plannedJobs().contains(.restoreGPTK(runners: [], bottles: Array(bottles(whole: true)[0...1].map(\.path))))
    )
}

@Test @MainActor func aDXMTWithoutAnOriginalStaysToo() async throws {
    var kept = whole
    kept.dxmtRestorable = false
    let (model, _) = await page([kept], [])
    try slide(false, model)
    #expect(try line(model).hasPrefix("Queued to take out: GPU identity, 7 switches and Game Porting Toolkit."))
    #expect(try #require(model.reviewItems.first?.cannotKeep).hasPrefix("Cuvee's DXMT stays. "))
}

/// Where nothing can go back, the switch does not offer it.
@Test @MainActor func aPageWithNothingToPutBackStaysOn() async throws {
    let edition = Runner(
        kind: .yaagl, name: "Yaagl OS", path: Sample.yaagl, version: nil, wine: .missing, renderBackend: .dxmt,
        dxmt: .installed(version: newestDXMT.shortName), dxmtRestorable: false)
    let (model, _) = await page([edition], [])
    #expect(try isOn(model, Sample.yaagl))
    #expect(try model.everythingHint(on: runner(model, Sample.yaagl)) == "Nothing of Cuvee's here can be put back.")
    try slide(false, model, Sample.yaagl)
    #expect(try isOn(model, Sample.yaagl))
}

@Test @MainActor func aQueuedPutBackWaitsWhileItsCrossOverRuns() async throws {
    let (model, shelf) = await page([whole], bottles(whole: true))
    try slide(false, model)
    var held = whole
    held.blockers = [Blocker(.running, "CrossOver is running. Quit it and try again.")]
    shelf.runners = [held]
    await model.refresh()
    #expect(try model.isPutBackQueued(on: runner(model)))
    #expect(model.applyBlockedReason == "CrossOver is running. Quit it and try again.")
    #expect(try model.canChangeEverything(on: runner(model)))
}

/// Cancelled, it is still to do; done by Restore Originals, it is not.
@Test @MainActor func aQueuedPutBackStaysOnlyWhileThereIsSomethingToPutBack() async throws {
    let (model, shelf) = await page([whole], bottles(whole: true))
    try slide(false, model)
    shelf.outcomes = [Sample.crossOver: .cancelled]
    await model.apply()
    #expect(try model.isPutBackQueued(on: runner(model)))
    #expect(model.tickedCount == 1)
    shelf.runners = [fresh]
    shelf.bottles = bottles(whole: false)
    await model.refresh()
    #expect(try !model.isPutBackQueued(on: runner(model)))
    #expect(model.tickedCount == 0)
}

@Test @MainActor func aPutBackOfACrossOverThatWentIsDroppedAndSaid() async throws {
    let (model, shelf) = await page([whole, preview(fresh)], bottles(whole: true))
    try slide(false, model)
    shelf.runners = [preview(fresh)]
    await model.refresh()
    #expect(model.tickedCount == 0)
    #expect(model.notice == "CrossOver is no longer found, so 1 queued change was dropped.")
}
