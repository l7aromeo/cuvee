import CuveeBackend
import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// What games are told: each layer's chip from the engine's readings, judged
// against the picked card, the card and driver Wine names, what is left to
// do, and the readings reaching the model from the bridge and the sample.

private let wine5090 = LayerReading(
    layer: .wine, source: "winemac.so", card: "NVIDIA GeForce RTX 5090", deviceID: 0x2B85, driver: "32.0.19.9999",
    verdict: .tells)
private let shortOf5090 = "DXMT's NVAPI reports RTX 4090, not the RTX 5090."
private let dxgiShortOf5090 = "D3DMetal's DXGI reports device 10DE:2684 (RTX 4090), not the RTX 5090."

// MARK: - Chips

@Test func aLayerWithNoReadingHasNoChip() {
    #expect(GamesSee(readings: [wine5090]).status(of: .nvapi) == .absent)
}

@Test func aLayerWhoseReadingTellsThePickTellsIt() {
    let games = GamesSee(readings: [wine5090, LayerReading(layer: .nvapi, card: "RTX 5090", verdict: .tells)])
    #expect(games.status(of: .nvapi) == .tells)
    #expect(games.status(of: .wine) == .tells)
}

@Test func aLayerWithAReadingTellingAnotherCardSaysSoInTheEnginesWords() {
    let games = GamesSee(readings: [
        wine5090,
        LayerReading(layer: .nvapi, backend: .d3dmetal, card: "RTX 5090", verdict: .tells),
        LayerReading(
            layer: .nvapi, backend: .dxmt, card: "RTX 4090", verdict: .other, shortOfCard: shortOf5090,
            remedies: [.dxmt]),
    ])
    #expect(games.status(of: .nvapi) == .other)
    #expect(games.leftToDo == [LeftToDo(sentence: shortOf5090, remedies: [.dxmt])])
    #expect(games.tellsAnother)
    // The tooltip says each backend's reading; the engine's sentence names
    // its own.
    #expect(games.help(of: .nvapi) == "D3DMetal: Tells RTX 5090.\n\(shortOf5090)")
}

@Test func aLayerOffByItsDriverAloneSaysOldDriverInItsChip() {
    let wineOld = LayerReading(
        layer: .wine, card: "NVIDIA GeForce RTX 5090", driver: "32.0.16.2124", verdict: .other,
        shortOfCard: "Wine reports driver 32.0.16.2124, not the RTX 5090's.", oldDriver: true, remedies: [.gpuIdentity],
        tells: "RTX 5090")
    let games = GamesSee(readings: [wineOld, LayerReading(layer: .nvapi, card: "RTX 5090", verdict: .tells)])
    #expect(games.chip(of: .wine) == "Wine · RTX 5090 · old driver")
    #expect(games.status(of: .wine) == .other)
    // Left to do keeps the engine's sentence.
    #expect(games.leftToDo.map(\.sentence) == ["Wine reports driver 32.0.16.2124, not the RTX 5090's."])
    // A layer telling the pick says only what it tells.
    #expect(games.chip(of: .nvapi) == "NVAPI · RTX 5090")
}

@Test func anNVAPINamingNoCardIsLeftToDoAndSaysNoCardInItsChip() {
    // DXMT v0.72's NVAPI, as the engine judges it: Cuvee's driver, no card.
    let noCard = LayerReading(
        layer: .nvapi, backend: .dxmt, driver: "999.99 (r57218_000)",
        whyUnknown: "This NVAPI names no card, so games take the card from DXGI.", verdict: .other,
        shortOfCard: "DXMT's NVAPI names no card, not the RTX 5090.", remedies: [.dxmt], tells: "no card")
    let games = GamesSee(readings: [wine5090, noCard])
    #expect(games.chip(of: .nvapi) == "NVAPI · no card")
    #expect(games.status(of: .nvapi) == .other)
    #expect(!games.tellsThePick)
    #expect(games.tellsAnother)
    #expect(
        games.leftToDo == [LeftToDo(sentence: "DXMT's NVAPI names no card, not the RTX 5090.", remedies: [.dxmt])])
    // Read and judged, it is no note of a layer that could not be read.
    #expect(games.notes.isEmpty)
}

@Test func aLayerOffByItsCardAndDriverNamesTheCardOnly() {
    let games = GamesSee(readings: [
        wine5090,
        LayerReading(
            layer: .nvapi, backend: .d3dmetal, card: "RTX 4090", driver: "576.02 (r616_41)", verdict: .other,
            shortOfCard: "D3DMetal's NVAPI reports RTX 4090, not the RTX 5090.", tells: "RTX 4090"),
    ])
    #expect(games.chip(of: .nvapi) == "NVAPI · RTX 4090")
}

@Test func aLayerWhoseReadingsAreOffByCardAndByDriverNamesTheCardsOnly() {
    let games = GamesSee(readings: [
        wine5090,
        LayerReading(
            layer: .nvapi, backend: .d3dmetal, card: "RTX 5090", verdict: .other, shortOfCard: "first",
            oldDriver: true, folders: ["apple_gptk"], tells: "RTX 5090"),
        LayerReading(
            layer: .nvapi, backend: .d3dmetal, card: "RTX 4090", verdict: .other, shortOfCard: "second",
            folders: ["apple_gptk3"], tells: "RTX 4090"),
    ])
    #expect(games.chip(of: .nvapi) == "NVAPI · RTX 5090 / RTX 4090")
}

@Test func aLayerWithNothingReadIsNamedAlone() {
    let games = GamesSee(readings: [wine5090, LayerReading(layer: .dxgi, whyUnknown: "gone")])
    #expect(games.chip(of: .dxgi) == "DXGI")
}

@Test func aLayerNoReadingOfWhichCouldBeReadIsUnknown() {
    let games = GamesSee(readings: [
        wine5090, LayerReading(layer: .dxgi, whyUnknown: "first"), LayerReading(layer: .dxgi, whyUnknown: "second"),
    ])
    #expect(games.status(of: .dxgi) == .unknown)
    #expect(games.help(of: .dxgi) == "first\nsecond")
}

@Test func aReadingThatCouldNotBeReadTakesNothingFromOneThatTellsThePick() {
    let games = GamesSee(readings: [
        wine5090, LayerReading(layer: .nvapi, backend: .dxmt, whyUnknown: "This runner has no DXMT."),
        LayerReading(layer: .nvapi, backend: .d3dmetal, card: "RTX 5090", verdict: .tells),
    ])
    #expect(games.status(of: .nvapi) == .tells)
    #expect(games.tellsThePick)
}

@Test func aLayerEachBottleDecidesSaysSo() {
    let games = GamesSee(readings: [
        wine5090,
        LayerReading(
            layer: .dxgi, backend: .d3dmetal, whyUnknown: Sample.d3dmetalPerBottle, verdict: .perBottle,
            folders: ["apple_gptk", "apple_gptk3"]),
        LayerReading(layer: .dxgi, backend: .dxmt, whyUnknown: Sample.dxmtPerBottle, verdict: .perBottle),
    ])
    #expect(games.status(of: .dxgi) == .perBottle)
    // The tooltip names each backend and the folders that read alike.
    #expect(
        games.help(of: .dxgi)
            == "D3DMetal (apple_gptk, apple_gptk3): \(Sample.d3dmetalPerBottle)\nDXMT: \(Sample.dxmtPerBottle)")
}

@Test func aTooltipSaysWhyForAReadingEachBottleDecidesOrNoneCouldReadEvenWithACard() {
    let read = { (verdict: LayerVerdict) in
        LayerReading(layer: .dxgi, backend: .d3dmetal, card: "RTX 4090", whyUnknown: "why", verdict: verdict)
    }
    #expect(read(.perBottle).said == "why")
    #expect(read(.unread).said == "why")
    #expect(read(.tells).said == "Tells RTX 4090.")
}

@Test func onlyAReadingTellingAnotherCardInTheEnginesSentenceIsLeftToDo() {
    #expect(LayerReading(layer: .nvapi, verdict: .other, shortOfCard: shortOf5090).isLeftToDo)
    // A bottle's runner-wide reading leaves its sentence to the runner.
    #expect(!LayerReading(layer: .wine, verdict: .other, runnerWide: true).isLeftToDo)
    #expect(!LayerReading(layer: .nvapi, card: "RTX 5090", verdict: .tells).isLeftToDo)
}

@Test func aBackendsFoldersThatReadApartEachSayTheirSentence() {
    let apart = { (folder: String) in
        LayerReading(
            layer: .nvapi, backend: .d3dmetal, card: "RTX 4090", verdict: .other,
            shortOfCard: "D3DMetal's NVAPI in \(folder) reports RTX 4090, not the RTX 5090.", folders: [folder],
            remedies: [.gpuIdentity])
    }
    let games = GamesSee(readings: [wine5090, apart("apple_gptk"), apart("apple_gptk3")])
    #expect(
        games.leftToDo.map(\.sentence) == [
            "D3DMetal's NVAPI in apple_gptk reports RTX 4090, not the RTX 5090.",
            "D3DMetal's NVAPI in apple_gptk3 reports RTX 4090, not the RTX 5090.",
        ])
    // One fix for both, offered once.
    #expect(games.remedies == [.gpuIdentity])
}

// MARK: - A bottle's runner-wide layers

private let runnerWine = LayerReading(
    layer: .wine, card: "NVIDIA GeForce RTX 5090", driver: "32.0.16.2124", verdict: .other, runnerWide: true,
    oldDriver: true, tells: "RTX 5090")

@Test func aBottleWhoseOnlyShortfallIsTheRunnersPointsToTheRunnersCard() {
    let games = GamesSee(readings: [
        runnerWine, LayerReading(layer: .dxgi, backend: .dxmt, card: "NVIDIA GeForce RTX 5090", verdict: .tells),
    ])
    #expect(games.leftToDo.isEmpty)
    #expect(games.setOnRunner(named: "CrossOver Preview") == "Wine is set on CrossOver Preview's card above.")
}

@Test func aBottleWithItsOwnLeftToDoHasNoPointer() {
    let games = GamesSee(readings: [
        runnerWine,
        LayerReading(
            layer: .dxgi, backend: .d3dmetal, card: "NVIDIA GeForce RTX 5090", verdict: .other,
            shortOfCard: "D3DMetal's DXGI reports driver 32.0.16.1656, not the RTX 5090's.", oldDriver: true,
            remedies: [.gpuIdentity]),
    ])
    #expect(!games.leftToDo.isEmpty)
    #expect(games.setOnRunner(named: "CrossOver Preview") == nil)
}

@Test func aBottleWhoseRunnerWideLayersTellThePickHasNoPointer() {
    var wine = runnerWine
    wine.verdict = .tells
    #expect(GamesSee(readings: [wine]).setOnRunner(named: "CrossOver") == nil)
}

@Test func aBottleShortOnSeveralOfTheRunnersLayersNamesThemAll() {
    let nvapi = LayerReading(layer: .nvapi, backend: .dxmt, card: "RTX 4090", verdict: .other, runnerWide: true)
    #expect(
        GamesSee(readings: [runnerWine, nvapi]).setOnRunner(named: "CrossOver")
            == "Wine and NVAPI are set on CrossOver's card above.")
}

// MARK: - Headline

@Test func gamesAreToldThePickWhenEveryLayerTellsItOrLeavesItToEachBottle() {
    let games = GamesSee(readings: [
        wine5090,
        LayerReading(layer: .dxgi, backend: .d3dmetal, verdict: .perBottle),
        LayerReading(layer: .nvapi, backend: .d3dmetal, card: "RTX 5090", verdict: .tells),
    ])
    #expect(games.tellsThePick)
    #expect(!games.tellsAnother)
    #expect(games.leftToDo.isEmpty)
}

@Test func gamesAreNotToldThePickWhileOneReadingTellsAnother() {
    let games = GamesSee(readings: [
        wine5090,
        LayerReading(layer: .nvapi, backend: .dxmt, card: "RTX 4090", verdict: .other, shortOfCard: shortOf5090),
    ])
    #expect(!games.tellsThePick)
}

@Test func gamesAreNotToldThePickWhenNoLayerTellsIt() {
    let perBottle = GamesSee(readings: [LayerReading(layer: .dxgi, backend: .dxmt, verdict: .perBottle)])
    #expect(!perBottle.tellsThePick)
    let unread = GamesSee(readings: [
        LayerReading(layer: .wine, whyUnknown: "winemac.so: gone."),
        LayerReading(layer: .nvapi, card: "RTX 5090", verdict: .tells),
    ])
    #expect(!unread.tellsThePick)
    #expect(!GamesSee(readings: []).tellsThePick)
}

@Test func aBottlesWineTellingAnotherCardKeepsTheBottleFromDoneAndLeavesItsLineToTheRunner() {
    let wine = LayerReading(
        layer: .wine, source: "winemac.so", whyUnknown: Sample.wineNamesMac, verdict: .other, runnerWide: true,
        tells: Sample.macGPU)
    let games = GamesSee(readings: [
        wine,
        LayerReading(layer: .dxgi, backend: .dxmt, card: "NVIDIA GeForce RTX 5090", verdict: .tells),
        LayerReading(layer: .nvapi, backend: .dxmt, card: "RTX 5090", verdict: .tells),
    ])
    #expect(!games.tellsThePick)
    #expect(games.tellsAnother)
    #expect(games.status(of: .wine) == .other)
    #expect(games.leftToDo.isEmpty)
    #expect(games.remedies.isEmpty)
    #expect(games.help(of: .wine) == "Reports the Apple GPU; the runner's card offers the fix.")
}

@Test func theCardAndDriverAreWinesEvenWhenAnotherLayerComesFirst() {
    let games = GamesSee(readings: [LayerReading(layer: .nvapi, card: "RTX 4090", driver: "999.99"), wine5090])
    #expect(games.card == "NVIDIA GeForce RTX 5090")
    #expect(games.driver == "32.0.19.9999")
}

@Test func withWineUnreadableTheCardIsNotTakenFromAnotherLayer() {
    let games = GamesSee(readings: [
        LayerReading(layer: .wine, whyUnknown: Sample.wineNamesMac),
        LayerReading(layer: .nvapi, card: "RTX 4090"),
    ])
    #expect(games.card == nil)
    #expect(games.driver == nil)
}

// MARK: - From the bridge

@Test func theBridgesReadingsComeAcrossInTheEnginesOrder() {
    let seen = CuveeBackend.GamesSee(layers: [
        LayerReport(
            layer: .wineDevices, backend: nil, source: "winemac.so", card: "NVIDIA GeForce RTX 5090", vendorId: 0x10DE,
            deviceId: 0x2B85, driver: "32.0.19.9999", whyUnknown: nil, verdict: .tells, shortOfCard: nil,
            runnerWide: false, oldDriver: false, folders: [], remedies: [], leftAsIs: nil, tells: nil, unsupported: nil,
            namedGames: nil, arch: nil),
        LayerReport(
            layer: .dxgi, backend: .d3dMetal, source: "apple_gptk", card: nil, vendorId: 0x10DE, deviceId: 0x2684,
            driver: "32.0.16.2124", whyUnknown: "from the bottle", verdict: .other, shortOfCard: dxgiShortOf5090,
            runnerWide: false, oldDriver: false, folders: ["apple_gptk", "apple_gptk3"], remedies: [.gpuIdentity],
            leftAsIs: nil,
            tells: nil, unsupported: nil, namedGames: nil, arch: nil),
        LayerReport(
            layer: .dxgi, backend: .dxmt, source: nil, card: nil, vendorId: nil, deviceId: nil, driver: nil,
            whyUnknown: "per bottle", verdict: .perBottle, shortOfCard: nil, runnerWide: false, oldDriver: false,
            folders: [],
            remedies: [], leftAsIs: nil, tells: nil, unsupported: nil, namedGames: nil, arch: nil),
        LayerReport(
            layer: .nvapi, backend: .dxmt, source: "lib/dxmt", card: "RTX 4090", vendorId: nil, deviceId: nil,
            driver: "999.99 (r57218_000)", whyUnknown: nil, verdict: .other, shortOfCard: shortOf5090,
            runnerWide: true, oldDriver: true, folders: [], remedies: [.dxmt], leftAsIs: nil, tells: nil,
            unsupported: Unsupported(file: "nvapi64.dll", detail: "its card name is found 2 times"), namedGames: nil,
            arch: nil),
        LayerReport(
            layer: .nvapi, backend: .d3dMetal, source: nil, card: nil, vendorId: nil, deviceId: nil, driver: nil,
            whyUnknown: "gone", verdict: .unread, shortOfCard: nil, runnerWide: false, oldDriver: false, folders: [],
            remedies: [],
            leftAsIs: nil, tells: nil, unsupported: nil, namedGames: nil, arch: nil),
    ])
    #expect(
        BackendEngine.gamesSee(seen).readings == [
            LayerReading(
                layer: .wine, source: "winemac.so", card: "NVIDIA GeForce RTX 5090", vendorID: 0x10DE, deviceID: 0x2B85,
                driver: "999.99", verdict: .tells),
            LayerReading(
                layer: .dxgi, backend: .d3dmetal, source: "apple_gptk", vendorID: 0x10DE, deviceID: 0x2684,
                driver: "621.24",
                whyUnknown: "from the bottle", verdict: .other, shortOfCard: dxgiShortOf5090,
                folders: ["apple_gptk", "apple_gptk3"], remedies: [.gpuIdentity]),
            LayerReading(layer: .dxgi, backend: .dxmt, whyUnknown: "per bottle", verdict: .perBottle),
            LayerReading(
                layer: .nvapi, backend: .dxmt, source: "lib/dxmt", card: "RTX 4090", driver: "999.99 (r57218_000)",
                verdict: .other, shortOfCard: shortOf5090, runnerWide: true, oldDriver: true, remedies: [.dxmt],
                unsupported: UnsupportedFile(file: "nvapi64.dll", detail: "its card name is found 2 times")),
            LayerReading(layer: .nvapi, backend: .d3dmetal, whyUnknown: "gone", verdict: .unread),
        ])
}

/// Answers games_see for a runner and a bottle, recording the paths asked.
private final class GamesSeeBridge: CuveeEngine, @unchecked Sendable {
    let asked = Mutex<[String]>([])

    init() { super.init(noHandle: NoHandle()) }

    required init(unsafeFromHandle handle: UInt64) { super.init(unsafeFromHandle: handle) }

    override func gamesSee(runner: String, card: CuveeBackend.Card) throws -> CuveeBackend.GamesSee {
        asked.withLock { $0.append("runner \(runner) as \(card)") }
        return CuveeBackend.GamesSee(layers: [])
    }

    override func gamesSeeBottle(bottle: String, runner: String, card: CuveeBackend.Card) throws
        -> CuveeBackend.GamesSee
    {
        asked.withLock { $0.append("bottle \(bottle) under \(runner) as \(card)") }
        throw CuveeBackend.EngineError.NotBottle(path: bottle, message: "\(bottle) is not a bottle.")
    }
}

@Test func aRunnerAndABottleAreAskedForByTheirPathsAndThePickedCard() async {
    let bridge = GamesSeeBridge()
    let engine = BackendEngine(engine: bridge)
    let runner = try? await engine.gamesSee(
        runner: URL(filePath: "/Apps/CrossOver.app", directoryHint: .isDirectory), card: .rtx5090)
    let bottle = try? await engine.gamesSee(
        bottle: URL(filePath: "/Bottles/Games", directoryHint: .isDirectory),
        runner: URL(filePath: "/Apps/CrossOver.app", directoryHint: .isDirectory), card: .rtx4070)
    #expect(runner == GamesSee(readings: []))
    #expect(bottle == nil)
    #expect(
        bridge.asked.withLock { $0 } == [
            "runner /Apps/CrossOver.app as rtx5090", "bottle /Bottles/Games under /Apps/CrossOver.app as rtx4070",
        ])
}

// MARK: - In the model

/// CrossOver Preview on the RTX 5090, the card every CrossOver reported
/// before cards could be picked.
private let previewOn5090: [URL: CuveeKit.Card] = [Sample.crossOverPreview: .rtx5090]

@MainActor private func loaded(
    _ scenario: PreviewEngine.Scenario, picks: [URL: CuveeKit.Card] = [:]
) async -> AppModel {
    let model = AppModel(
        engine: PreviewEngine(scenario: scenario, stepDelay: .zero), sessionStore: MemorySessionStore(),
        termsStore: MemoryTermsStore(accepted: true), cardStore: MemoryCardStore(picks), isSampleData: true)
    await model.refresh()
    return model
}

// MARK: - The sample's judging

@Test func theSampleTellsThePickFromAnyOneValueOfItAndNothingFromNoValue() {
    let seen = GamesSee(readings: [
        LayerReading(layer: .nvapi, card: Card.rtx4090.title),
        LayerReading(layer: .dxgi, deviceID: Sample.deviceID(.rtx4090)),
        LayerReading(layer: .wine, driver: Sample.windowsDriver),
        LayerReading(layer: .nvapi, backend: .dxmt, whyUnknown: "nvapi64.dll: gone."),
    ])
    #expect(Sample.judged(seen, picked: .rtx4090).readings.map(\.verdict) == [.tells, .tells, .tells, .unread])
}

@Test func theSampleNamesAFolderOnlyWhereItsBackendsFoldersReadApart() {
    // Each folder's D3DMetal its own driver, so they read apart.
    let off = { (folder: String, driver: String) in
        LayerReading(layer: .nvapi, backend: .d3dmetal, card: Card.rtx5090.title, driver: driver, folders: [folder])
    }
    let judged = { (readings: [LayerReading]) in
        Sample.judged(Sample.told(GamesSee(readings: readings)), picked: .rtx4090).readings.map(\.shortOfCard)
    }
    #expect(judged([off("apple_gptk", Sample.nvapiDriver)]) == ["D3DMetal's NVAPI reports RTX 5090, not the RTX 4090."])
    #expect(
        judged([off("apple_gptk", Sample.nvapiDriver), off("apple_gptk3", "576.02 (r616_41)")]) == [
            "D3DMetal's NVAPI in apple_gptk reports RTX 5090, not the RTX 4090.",
            "D3DMetal's NVAPI in apple_gptk3 reports RTX 5090, not the RTX 4090.",
        ])
}

@Test func theSampleJudgesAnNVAPINamingNoCardShortOfThePickInTheEnginesWords() throws {
    // DXMT's own driver is the identity's, so only the missing card is told.
    let seen = GamesSee(readings: [
        LayerReading(
            layer: .nvapi, backend: .dxmt, driver: Sample.shippedDXMTDriver, remedies: [.dxmt], tells: Sample.noCard)
    ])
    let reading = try #require(Sample.judged(seen, picked: .rtx5090).readings.first)
    #expect(reading.verdict == .other)
    #expect(!reading.oldDriver)
    #expect(reading.shortOfCard == "DXMT's NVAPI names no card, not the RTX 5090.")
    #expect(reading.remedies == [.dxmt])
}

@Test @MainActor func theNVAPINoCardSampleReadsCrossOver26_3AsTheEngineDoes() async throws {
    let model = await loaded(.nvapiNoCard)
    let runner = try #require(model.runners.first)
    #expect(runner.dxmtNotes == [BackendEngine.nvapiNoCardNote])
    let games = try #require(model.gamesSee[runner.path]?.value)
    let dxmt = try #require(games.readings.first { $0.layer == .nvapi && $0.backend == .dxmt })
    #expect(dxmt.tells == "no card")
    #expect(dxmt.whyUnknown == "This NVAPI names no card, so games take the card from DXGI.")
    // D3DMetal's NVAPI tells the RTX 4090 beside it.
    #expect(games.chip(of: .nvapi) == "NVAPI · RTX 4090 / no card")
    #expect(
        games.leftToDo.filter { $0.remedies.contains(.dxmt) } == [
            LeftToDo(sentence: "DXMT's NVAPI names no card, not the RTX 4090.", remedies: [.dxmt])
        ])
}

/// The DXGI reading of `bottle` as the sample reads and judges it under
/// the unpatched CrossOver of `model`, the RTX 4090 picked.
@MainActor private func sampleDXGI(_ model: AppModel, _ bottle: CuveeKit.Bottle) throws -> LayerReading {
    let runner = try #require(model.runners.first { $0.path == Sample.crossOver })
    let seen = Sample.judged(
        Sample.told(Sample.gamesSee(of: bottle, under: runner, picked: .rtx4090)), picked: .rtx4090)
    return try #require(seen.readings.first { $0.layer == .dxgi })
}

@Test @MainActor func aSampleDXMTBottleWithoutTheIdentityTellsTheAppleGPUAndTakesItsDXMTStepWhereItHasNoCopies()
    async throws
{
    let model = await loaded(.twoCrossOvers)
    var bottle = try #require(model.bottles.first { $0.backend == .dxmt })
    (bottle.identity, bottle.card, bottle.mirrorParts) = (.notSet, nil, [])
    let bare = try sampleDXGI(model, bottle)
    #expect(bare.verdict == .other)
    #expect(bare.shortOfCard == "DXMT's DXGI reports the Apple GPU, not the RTX 4090.")
    #expect(bare.remedies == [.bottleDXMT(bottle.path), .bottleIdentity(bottle.path)])
    bottle.mirrorParts = [WinePart("nvapi64.dll", .patched, copier: .dxmt)]
    #expect(try sampleDXGI(model, bottle).remedies == [.bottleIdentity(bottle.path)])
    (bottle.identity, bottle.card) = (.set, .rtx4090)
    #expect(try sampleDXGI(model, bottle).verdict == .tells)
}

@Test @MainActor func aSampleD3DMetalBottleOnAnUnpatchedRunnerTakesTheGPUIdentityOnlyWithItsGPTKStepDone()
    async throws
{
    let model = await loaded(.twoCrossOvers)
    var bottle = try #require(model.bottles.first { $0.backend == .d3dmetal })
    (bottle.identity, bottle.card, bottle.gptk) = (.notSet, nil, .installed(version: "4.0b3"))
    let done = try sampleDXGI(model, bottle)
    #expect(done.verdict == .other)
    #expect(done.remedies == [.gpuIdentity, .bottleIdentity(bottle.path)])
    bottle.gptk = .absent
    #expect(try sampleDXGI(model, bottle).remedies == [.bottleGPTK(bottle.path), .bottleIdentity(bottle.path)])
}

@Test @MainActor func aSampleBottleHoldingAnotherCardTakesTheGPUIdentity() async throws {
    let model = await loaded(.twoCrossOvers)
    for backend in [GraphicsBackend.d3dmetal, .dxmt] {
        var bottle = try #require(model.bottles.first { $0.backend == backend })
        (bottle.identity, bottle.card) = (.set, .rtx5090)
        #expect(try sampleDXGI(model, bottle).remedies.contains(.bottleIdentity(bottle.path)))
    }
}

@Test @MainActor func everyRunnerAndEachBottleUnderEachCrossOverIsReadOnACheck() async {
    let model = await loaded(.twoCrossOvers)
    #expect(Set(model.gamesSee.keys) == Set(model.runners.map(\.path)))
    let crossOvers = model.runners.filter { $0.kind == .crossover }
    #expect(crossOvers.count == 2)
    let pairs = crossOvers.flatMap { runner in
        model.bottles.map { BottleReading(runner: runner.path, bottle: $0.path) }
    }
    #expect(Set(model.bottleGamesSee.keys) == Set(pairs))
    #expect(model.gamesSee.values.allSatisfy { $0.value != nil })
    #expect(model.bottleGamesSee.values.allSatisfy { $0.value != nil })
}

/// What games see in `bottle` as the CrossOver at `runner` runs it.
@MainActor private func seen(_ model: AppModel, _ bottle: CuveeKit.Bottle, under runner: URL) throws
    -> CuveeKit.GamesSee
{
    let runner = try #require(model.runners.first { $0.path == runner })
    return try #require(model.gamesSee(of: bottle, on: runner)?.value)
}

@Test @MainActor func eachCrossOverShowsABottleWithItsOwnWine() async throws {
    let model = await loaded(.twoCrossOvers)
    let bottle = try #require(model.bottles.first { $0.backend == .dxmt })
    let unpatched = try seen(model, bottle, under: Sample.crossOver)
    #expect(unpatched.card == nil)
    // Its Wine names the Apple GPU: the bottle is not done, and the
    // runner's card says why and offers the fix.
    #expect(unpatched.status(of: .wine) == .other)
    #expect(!unpatched.tellsThePick)
    #expect(!unpatched.leftToDo.contains { $0.sentence.hasPrefix("Wine") })
    #expect(!unpatched.remedies.contains(.gpuIdentity))
    let patched = try seen(model, bottle, under: Sample.crossOverPreview)
    #expect(patched.card == "NVIDIA GeForce RTX 5090")
}

@Test @MainActor func anEngineThatCannotReadItKeepsItsSentence() async {
    let model = AppModel(engine: FailingGamesSee(), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    #expect(model.gamesSee[FailingGamesSee.runner.path]?.failure == "No games for you.")
}

/// Lists one runner and fails to read what games see.
private struct FailingGamesSee: PatchEngine {
    static let runner = CuveeKit.Runner(
        kind: .crossover, name: "CrossOver",
        path: URL(filePath: "/Applications/CrossOver.app", directoryHint: .isDirectory),
        version: nil, wine: .original)

    func listRunners() async throws -> [CuveeKit.Runner] { [Self.runner] }
    func inspectRunner(at url: URL) async throws -> CuveeKit.Runner { throw CuveeKit.EngineError.notImplemented("") }
    func listBottles() async throws -> [CuveeKit.Bottle] { [] }
    func inspectBottle(at url: URL) async throws -> CuveeKit.Bottle { throw CuveeKit.EngineError.notImplemented("") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { AsyncThrowingStream { $0.finish() } }
    func gamesSee(runner: URL, card: CuveeKit.Card) async throws -> CuveeKit.GamesSee {
        throw CuveeKit.EngineError.failed("No games for you.")
    }
}

// MARK: - The sample's readings, after the developer Mac

@Test @MainActor func theEarlierIdentitysCrossOverIsJudgedAgainstTheRTX4090Picked() async throws {
    let model = await loaded(.typical, picks: [Sample.crossOverPreview: .rtx4090])
    let preview = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(preview.card == "NVIDIA GeForce RTX 5090")
    #expect(preview.driver == Sample.earlierWindowsDriver)
    // The RTX 4090 is picked: Wine, apple_gptk and DXMT, on the earlier
    // identity's RTX 5090, tell another card; apple_gptk3, which the
    // earlier scripts left as shipped, tells its own device in DXGI and
    // the 4090 by another driver in NVAPI. Its folders read apart, so each
    // D3DMetal line names its folder.
    #expect(
        preview.leftToDo.map(\.sentence) == [
            "Wine reports RTX 5090, not the RTX 4090.",
            "D3DMetal's DXGI in apple_gptk3 reports device 66AF, not the RTX 4090.",
            "D3DMetal's NVAPI in apple_gptk reports RTX 5090, not the RTX 4090.",
            "D3DMetal's NVAPI in apple_gptk3 reports driver 561.09 (r560_88--11), not the RTX 4090's.",
            "DXMT's NVAPI reports RTX 5090, not the RTX 4090.",
        ])
    // One GPU identity fixes every D3DMetal line and Wine, offered once.
    #expect(preview.remedies == [.gpuIdentity, .dxmt])
    #expect(preview.status(of: .wine) == .other)
}

@Test @MainActor func theEarlierIdentitysCrossOverOnItsOwnCardLeavesItsDriverToDo() async throws {
    // Unpicked, it is judged against the RTX 5090 its Wine holds.
    let model = await loaded(.typical)
    let preview = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(preview.leftToDo.first?.sentence == "Wine reports driver 32.0.16.2124, not the RTX 5090's.")
    #expect(!preview.tellsThePick)
}

@Test @MainActor func theSamplesDriverOnlyLayersSayOldDriverAndItsDXMTBottlePointsToThePreview() async throws {
    // CrossOver Preview, unpicked on its Wine's RTX 5090: Wine and the
    // D3DMetal bottle's DXGI are off by their drivers alone.
    let model = await loaded(.typical)
    let runner = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(runner.chip(of: .wine) == "Wine · RTX 5090 · old driver")
    let d3dmetal = try seen(
        model, try #require(model.bottles.first { $0.backend == .d3dmetal }), under: Sample.crossOverPreview)
    #expect(d3dmetal.chip(of: .dxgi) == "DXGI · RTX 5090 · old driver")
    #expect(d3dmetal.setOnRunner(named: "CrossOver Preview") == nil)
    let dxmt = try seen(
        model, try #require(model.bottles.first { $0.backend == .dxmt }), under: Sample.crossOverPreview)
    #expect(dxmt.leftToDo.isEmpty)
    #expect(dxmt.chip(of: .wine) == "Wine · RTX 5090 · old driver")
    #expect(dxmt.setOnRunner(named: "CrossOver Preview") == "Wine is set on CrossOver Preview's card above.")
}

@Test @MainActor func aDXMTAsShippedSaysRTX4090InTheBottleUnderAnRTX5090() async throws {
    let model = await loaded(.typical, picks: previewOn5090)
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    await model.apply()
    await model.restore(Sample.crossOverPreview, in: .dxmt)
    let bottle = try #require(model.bottles.first { $0.backend == .dxmt })
    let games = try seen(model, bottle, under: Sample.crossOverPreview)
    #expect(games.status(of: .dxgi) == .tells)
    #expect(games.status(of: .nvapi) == .other)
    #expect(games.leftToDo.map(\.sentence) == [Sample.dxmtNVAPIShortOf5090])
    let runner = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(runner.leftToDo.map(\.sentence) == [Sample.dxmtNVAPIShortOf5090])
}

@Test @MainActor func applyingDXMTLeavesTheDXMTBottleAndItsRunnerTellingThePick() async throws {
    let model = await loaded(.typical, picks: previewOn5090)
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    await model.apply()
    let bottle = try #require(model.bottles.first { $0.backend == .dxmt })
    let games = try seen(model, bottle, under: Sample.crossOverPreview)
    #expect(games.tellsThePick)
    #expect(games.readings.last?.card == "RTX 5090")
    let runner = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(runner.tellsThePick)
    #expect(runner.readings.contains { $0.layer == .nvapi && $0.source == "lib/dxmt" && $0.card == "RTX 5090" })
}

@Test @MainActor func aCrossOverWithoutDXMTSaysSoForItsNVAPI() async throws {
    let runner = CuveeKit.Runner(
        kind: .crossover, name: "CrossOver", path: Sample.crossOver, version: nil, wine: .patched, dxmt: .absent)
    let nvapi = Sample.gamesSee(of: runner, picked: .rtx4090).readings.filter {
        $0.layer == .nvapi && $0.backend == .dxmt
    }
    #expect(nvapi == [LayerReading(layer: .nvapi, backend: .dxmt, whyUnknown: Sample.noDXMT)])
}

@Test func theSamplesDriverNumbersMatchTheEngines() {
    #expect(Sample.driverNumber("999.99 (r999_99)") == 99999)
    #expect(Sample.driverNumber(Sample.windowsDriver) == 99999)
    #expect(Sample.driverNumber(Sample.earlierWindowsDriver) == 62124)
    #expect(Sample.driverNumber("621.24") == 62124)
    #expect(Sample.driverNumber("999.9") == nil)
    #expect(Sample.driverNumber("32.0.19.999") == nil)
    #expect(Sample.driverNumber("3a.0.19.99x9") == nil)
}

@Test @MainActor func aD3DMetalBottleTellsThePickThroughout() async throws {
    let model = await loaded(.typical, picks: previewOn5090)
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    await model.apply()
    let bottle = try #require(model.bottles.first { $0.backend == .d3dmetal })
    let games = try seen(model, bottle, under: Sample.crossOverPreview)
    #expect(games.tellsThePick)
    #expect(GamesSeeLayer.allCases.allSatisfy { games.status(of: $0) == .tells })
}

@Test @MainActor func patchingTheEarlierIdentityLeavesNothingToDoOnTheRunner() async throws {
    let model = await loaded(.typical, picks: previewOn5090)
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    await model.apply()
    let preview = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(preview.leftToDo.isEmpty)
    #expect(preview.tellsThePick)
    #expect(preview.driver == Sample.windowsDriver)
}

@Test @MainActor func anUnpatchedYaaglEditionNamesNoNVIDIACard() async throws {
    let model = await loaded(.typical)
    let zzz = try #require(model.gamesSee[Sample.yaaglZZZ]?.value)
    #expect(zzz.card == nil)
    #expect(zzz.status(of: .nvapi) == .unknown)
    #expect(zzz.help(of: .nvapi) == "NVAPI finds no NVIDIA GPU, because DXMT's NVIDIA mode is off.")
    let os = try #require(model.gamesSee[Sample.yaagl]?.value)
    #expect(os.card == "NVIDIA GeForce RTX 4090")
}

@Test @MainActor func aPatchedCrossOversD3DMetalTellsThePickAndAnUnpatchedOneLeavesWorkToDo() async throws {
    let patched = try #require(
        await loaded(.dxmtD3D12, picks: [Sample.crossOver: .rtx5090]).gamesSee[Sample.crossOver]?.value)
    #expect(patched.card == "NVIDIA GeForce RTX 5090")
    #expect(patched.status(of: .nvapi) == .tells)
    // The runner's DXGI depends on each bottle, so only its bottles judge it.
    #expect(patched.status(of: .dxgi) == .perBottle)
    let fresh = try #require(await loaded(.fresh).gamesSee[Sample.crossOver]?.value)
    #expect(fresh.card == nil)
    #expect(fresh.tells(of: .wine) == Sample.macGPU)
    // D3DMetal's and DXMT's NVAPIs as shipped name the RTX 4090, the pick,
    // but D3DMetal's with its own driver; DXMT's tells the pick.
    #expect(fresh.tells(of: .nvapi) == "RTX 4090")
    #expect(fresh.status(of: .nvapi) == .other)
    #expect(
        fresh.leftToDo == [
            LeftToDo(sentence: "Wine reports the Apple GPU, not the RTX 4090.", remedies: [.gpuIdentity]),
            LeftToDo(
                sentence: "D3DMetal's NVAPI reports driver 576.02 (r616_41), not the RTX 4090's.",
                remedies: [.gpuIdentity]),
        ])
    // One GPU identity fixes both, offered once.
    #expect(fresh.remedies == [.gpuIdentity])
}

@Test @MainActor func aPatchedYaaglEditionsDXGITellsThePickAndAnUnpatchedOneNamesTheAppleGPU() async throws {
    let model = await loaded(.typical)
    #expect(try #require(model.gamesSee[Sample.yaagl]?.value).status(of: .dxgi) == .tells)
    let zzz = try #require(model.gamesSee[Sample.yaaglZZZ]?.value)
    #expect(zzz.status(of: .dxgi) == .other)
    #expect(zzz.tells(of: .dxgi) == Sample.macGPU)
    #expect(zzz.leftToDo.map(\.sentence).contains("DXMT's DXGI reports the Apple GPU, not the RTX 4090."))
}

@Test @MainActor func aBottleIsReadUnderItsOwnFamilysWine() async throws {
    let model = await loaded(.typical)
    let bottle = try #require(model.bottles.first { $0.backend == .dxmt })
    #expect(try seen(model, bottle, under: Sample.crossOverPreview).card == "NVIDIA GeForce RTX 5090")
    let yaagl = try #require(model.runners.first { $0.kind == .yaagl })
    #expect(model.gamesSee(of: bottle, on: yaagl) == nil)
}

@Test @MainActor func aBottleWithoutItsIdentityNamesNoNVIDIACard() async throws {
    let model = await loaded(.fresh)
    let steam = try #require(model.bottles.first { $0.name == "Steam" })
    let crossOver = try #require(model.runners.first { $0.kind == .crossover })
    let games = try seen(model, steam, under: crossOver.path)
    // Without its GPTK step DLSS is off, so D3DMetal gives AMD's entry,
    // as 4.0b3 and 3.0 both name it.
    #expect(
        games.leftToDo == [
            LeftToDo(
                sentence: "D3DMetal's DXGI reports device 1002:66AF, not the RTX 4090.",
                remedies: [.bottleGPTK(steam.path), .bottleIdentity(steam.path)])
        ])
    #expect(games.status(of: .nvapi) == .unknown)
}

// MARK: - One action under what is left to do

@Test func twoBackendsReadingsFixedAlikeReadApartAndOfferOneAction() {
    let games = CuveeKit.GamesSee(readings: [
        wine5090,
        LayerReading(
            layer: .nvapi, backend: .d3dmetal, card: "RTX 4090", verdict: .other,
            shortOfCard: "D3DMetal's NVAPI reports RTX 4090, not the RTX 5090.", remedies: [.gpuIdentity]),
        LayerReading(
            layer: .nvapi, backend: .dxmt, card: "RTX 4090", verdict: .other, shortOfCard: shortOf5090,
            remedies: [.gpuIdentity, .dxmt]),
    ])
    #expect(
        games.leftToDo.map(\.sentence) == ["D3DMetal's NVAPI reports RTX 4090, not the RTX 5090.", shortOf5090])
    #expect(games.remedies == [.gpuIdentity, .dxmt])
}

@Test func readingsThatTellThePickOfferNoAction() {
    let games = CuveeKit.GamesSee(readings: [
        wine5090, LayerReading(layer: .nvapi, backend: .dxmt, card: "RTX 5090", verdict: .tells, remedies: []),
    ])
    #expect(games.remedies.isEmpty)
}

// MARK: - What each layer says, in words

@Test func eachLayerSaysWhatItsReadingsTellOnceEach() {
    let games = CuveeKit.GamesSee(readings: [
        LayerReading(layer: .wine, card: "NVIDIA GeForce RTX 5090", tells: "RTX 5090"),
        LayerReading(layer: .dxgi, backend: .d3dmetal, deviceID: 0x2B85, tells: "RTX 5090"),
        LayerReading(layer: .dxgi, backend: .dxmt, whyUnknown: "per bottle"),
        LayerReading(layer: .nvapi, backend: .d3dmetal, card: "RTX 5090", tells: "RTX 5090"),
        LayerReading(layer: .nvapi, backend: .dxmt, card: "RTX 4090"),
    ])
    #expect(games.tells(of: .wine) == "RTX 5090")
    #expect(games.tells(of: .dxgi) == "RTX 5090")
    // A reading without the engine's words tells its card; each answer is
    // said once, which reading gives it being in the tooltip.
    #expect(games.tells(of: .nvapi) == "RTX 5090 / RTX 4090")
    let unread = CuveeKit.GamesSee(readings: [LayerReading(layer: .nvapi, whyUnknown: "gone")])
    #expect(unread.tells(of: .nvapi) == nil)
    #expect(unread.tells(of: .dxgi) == nil)
}

@Test func whyALayerCouldNotBeReadIsSaidInWordsOncePerReason() {
    let games = CuveeKit.GamesSee(readings: [
        LayerReading(layer: .wine, tells: Sample.macGPU),
        LayerReading(layer: .dxgi, backend: .d3dmetal, whyUnknown: "no D3DMetal"),
        LayerReading(layer: .dxgi, backend: .dxmt, whyUnknown: "no D3DMetal"),
        LayerReading(layer: .nvapi, backend: .dxmt, card: "RTX 4090", leftAsIs: "left as it is"),
        LayerReading(layer: .nvapi, backend: .d3dmetal, card: "RTX 4090", leftAsIs: "left as it is"),
    ])
    #expect(games.notes == ["DXGI: no D3DMetal"])
    #expect(games.leftAsIs == [LeftAsIs(layer: .nvapi, card: "RTX 4090", reason: "left as it is")])
    // A reading telling another card says why in what is left to do
    // instead; a layer read in part is not unknown.
    let warned = CuveeKit.GamesSee(readings: [
        LayerReading(layer: .wine, verdict: .tells, tells: "RTX 5090"),
        LayerReading(layer: .dxgi, backend: .d3dmetal, verdict: .tells, tells: "RTX 5090"),
        LayerReading(layer: .dxgi, backend: .dxmt, whyUnknown: "per bottle", verdict: .perBottle),
        LayerReading(
            layer: .nvapi, card: "RTX 4090", verdict: .other, shortOfCard: "differs", leftAsIs: "left as it is"),
    ])
    #expect(warned.notes.isEmpty)
    #expect(warned.leftAsIs.isEmpty)
}

@Test func aFileCuveeLeavesIsSaidInPlainWordsWithTheEngineReasonKeptApart() throws {
    let reason = "Cuvee leaves this nvapi64.dll as it is, because its architecture is not there."
    let games = CuveeKit.GamesSee(readings: [
        LayerReading(layer: .wine, card: "NVIDIA GeForce RTX 4090"),
        LayerReading(layer: .nvapi, backend: .dxmt, card: "RTX 4090", leftAsIs: reason),
    ])
    let file = try #require(games.leftAsIs.first)
    #expect(file.tells == "This DXMT's NVAPI names the RTX 4090 by itself, and Cuvee can't change it.")
    #expect(file.consequence == "Picking another card won't reach NVAPI: it keeps saying RTX 4090.")
    #expect(file.wayForward == "Installing a DXMT build whose NVAPI Cuvee can patch changes it.")
    #expect(file.sentence == "\(file.tells) \(file.consequence) \(file.wayForward)")
    // The engine's words stay out of the card's text, behind its info button.
    #expect(file.reason == reason)
    #expect(!file.sentence.contains("architecture"))
    #expect(games.notes.isEmpty)
}

@Test func aFileLeftAsItIsWithNoCardReadKeepsTheEngineReasonInTheNotes() {
    let games = CuveeKit.GamesSee(readings: [
        LayerReading(layer: .wine, card: "NVIDIA GeForce RTX 4090"),
        LayerReading(layer: .nvapi, backend: .dxmt, leftAsIs: "left as it is", tells: "PCI ids"),
    ])
    #expect(games.leftAsIs.isEmpty)
    #expect(games.notes == ["NVAPI: left as it is"])
}

@Test func theBridgeCarriesWhatEachLayerTells() {
    let seen = CuveeBackend.GamesSee(layers: [
        LayerReport(
            layer: .wineDevices, backend: nil, source: "winemac.so", card: nil, vendorId: nil, deviceId: nil,
            driver: nil, whyUnknown: Sample.wineNamesMac, verdict: .other,
            shortOfCard: "Wine reports the Apple GPU, not the RTX 4090.", runnerWide: false, oldDriver: false,
            folders: [],
            remedies: [.gpuIdentity], leftAsIs: nil, tells: "Apple GPU", unsupported: nil, namedGames: nil, arch: nil)
    ])
    let games = BackendEngine.gamesSee(seen)
    #expect(games.tells(of: .wine) == Sample.macGPU)
    #expect(games.status(of: .wine) == .other)
}

// MARK: - GPTK folders the GPU identity leaves out

@Test @MainActor func aGPTKFolderTheIdentityLeavesOutIsNamedOnItsRowAndWhenTicked() async throws {
    let model = await loaded(.unsupportedBuild)
    let crossOver = try #require(model.runners.first { $0.path == Sample.crossOver })
    let leftOut = "D3DMetal 3.0 (apple_gptk3): not supported yet, left as shipped."
    #expect(model.identityLeftOut(of: crossOver) == [leftOut])
    #expect(!model.leftOutReasons.contains(leftOut))
    model.setSelected(true, crossOver.path, in: .wine)
    #expect(model.leftOutReasons.contains(leftOut))
    // Runners whose folders the identity all takes, 3.0 included, name none.
    let typical = await loaded(.typical)
    #expect(!typical.runners.isEmpty)
    for runner in typical.runners {
        #expect(typical.identityLeftOut(of: runner).isEmpty, "\(runner.name)")
    }
}

@Test @MainActor func aFolderWhoseVersionIsUnknownIsNamedByItsFolderAlone() async throws {
    let model = await loaded(.typical)
    var runner = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    runner.gptkFolders = [GPTKFolder(name: "apple_gptk3", version: nil, identity: .unsupported(reason: "Gone."))]
    #expect(model.identityLeftOut(of: runner) == ["D3DMetal (apple_gptk3): not supported yet, left as shipped."])
}

/// A CrossOver whose Intel and Arm files tell otherwise has a reading of
/// each: the chip's tooltip and the lines under the pills name whose
/// bottles each is for.
@Test func readingsOfIntelAndArmBottlesSayWhoseTheyAre() {
    let seen = GamesSee(readings: [
        LayerReading(layer: .wine, card: "RTX 5090", verdict: .tells, tells: "RTX 5090", arch: .intel),
        LayerReading(layer: .wine, whyUnknown: "winemac.so is missing.", arch: .arm),
        LayerReading(
            layer: .nvapi, backend: .dxmt, card: "RTX 5090", verdict: .tells, tells: "RTX 5090", arch: .intel),
        LayerReading(
            layer: .nvapi, backend: .dxmt, card: "RTX 4090", verdict: .tells, tells: "RTX 4090", arch: .arm),
    ])
    #expect(
        seen.help(of: .wine)
            == "Wine for Intel bottles: Tells RTX 5090.\nWine for Arm bottles: winemac.so is missing.")
    #expect(
        seen.help(of: .nvapi)
            == "DXMT for Intel bottles: Tells RTX 5090.\nDXMT for Arm bottles: Tells RTX 4090.")
    #expect(seen.notes.isEmpty)
    let unread = GamesSee(readings: [
        LayerReading(layer: .wine, whyUnknown: "win32u.so is missing.", arch: .intel),
        LayerReading(layer: .wine, whyUnknown: "winemac.so is missing.", arch: .arm),
    ])
    #expect(
        unread.notes == [
            "Wine for Intel bottles: win32u.so is missing.", "Wine for Arm bottles: winemac.so is missing.",
        ])
}

@Test func theEnginesProcessorOfAReadingComesAcross() {
    let report = CuveeBackend.LayerReport(
        layer: .wineDevices, backend: nil, source: nil, card: nil, vendorId: nil, deviceId: nil, driver: nil,
        whyUnknown: "winemac.so is missing.", verdict: .unread, shortOfCard: nil, runnerWide: false,
        oldDriver: false, folders: [], remedies: [], leftAsIs: nil, tells: nil, unsupported: nil, namedGames: nil,
        arch: .arm)
    #expect(BackendEngine.gamesSee(CuveeBackend.GamesSee(layers: [report])).readings.first?.arch == .arm)
}
