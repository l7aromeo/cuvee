import CuveeBackend
import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// What games see: each layer's pill from the engine's readings, the card and
// driver Wine names, the engine's disagreements, and the readings reaching
// the model from the bridge and the sample.

private let wine5090 = LayerReading(
    layer: .wine, source: "winemac.so", card: "NVIDIA GeForce RTX 5090", deviceID: 0x2B85, driver: "32.0.19.9999")
private let disagreeing = "NVAPI says RTX 4090, while Wine says RTX 5090."
/// A row that differs in both card and driver carries both sentences.
private let dxgiDisagreeing =
    "DXGI reports device 10DE:2684 (RTX 4090), while Wine reports 10DE:2B85 (RTX 5090). "
    + "DXGI reports driver 32.0.16.2124, while Wine reports 32.0.19.9999."

// MARK: - Pills

@Test func aLayerWithNoReadingHasNoPill() {
    #expect(GamesSee(readings: [wine5090]).status(of: .nvapi) == .absent)
}

@Test func aLayerWithoutDisagreementAgrees() {
    let games = GamesSee(readings: [wine5090, LayerReading(layer: .nvapi, card: "RTX 5090")])
    #expect(games.status(of: .nvapi) == .agrees)
    #expect(games.status(of: .wine) == .agrees)
}

@Test func aLayerWithADisagreementSaysItInTheEnginesWords() {
    let games = GamesSee(readings: [
        wine5090,
        LayerReading(layer: .nvapi, backend: .d3dmetal, card: "RTX 5090"),
        LayerReading(layer: .nvapi, backend: .dxmt, card: "RTX 4090", disagreement: disagreeing),
    ])
    #expect(games.status(of: .nvapi) == .differs([disagreeing]))
    #expect(games.disagreements == [disagreeing])
}

@Test func aLayerNoReadingOfWhichCouldBeReadSaysWhy() {
    let games = GamesSee(readings: [
        wine5090, LayerReading(layer: .dxgi, whyUnknown: "first"), LayerReading(layer: .dxgi, whyUnknown: "second"),
    ])
    #expect(games.status(of: .dxgi) == .unknown(["first", "second"]))
}

@Test func aLayerWithOneReadingKnownAgreesDespiteAnUnknownOne() {
    let games = GamesSee(readings: [
        wine5090, LayerReading(layer: .dxgi, whyUnknown: "unreadable"),
        LayerReading(layer: .dxgi, deviceID: 0x2B85, whyUnknown: "name from the bottle"),
    ])
    #expect(games.status(of: .dxgi) == .agrees)
}

// MARK: - Headline

@Test func theCardAndDriverAreWinesEvenWhenAnotherLayerComesFirst() {
    let games = GamesSee(readings: [LayerReading(layer: .nvapi, card: "RTX 4090", driver: "999.99"), wine5090])
    #expect(games.card == "NVIDIA GeForce RTX 5090")
    #expect(games.driver == "32.0.19.9999")
}

@Test func withWineUnreadableTheCardIsNotTakenFromAnotherLayer() {
    let games = GamesSee(readings: [
        LayerReading(layer: .wine, whyUnknown: "Wine reports this Mac's own GPU, as Metal names it."),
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
            deviceId: 0x2B85, driver: "32.0.19.9999", whyUnknown: nil, disagreement: nil, remedies: [],
            leftAsIs: nil, tells: nil, unsupported: nil, namedGames: nil),
        LayerReport(
            layer: .dxgi, backend: .d3dMetal, source: "apple_gptk", card: nil, vendorId: 0x10DE, deviceId: 0x2684,
            driver: "32.0.16.2124", whyUnknown: "from the bottle", disagreement: dxgiDisagreeing,
            remedies: [.gpuIdentity], leftAsIs: nil, tells: nil, unsupported: nil, namedGames: nil),
        LayerReport(
            layer: .nvapi, backend: .dxmt, source: "lib/dxmt", card: "RTX 4090", vendorId: nil, deviceId: nil,
            driver: "999.99 (r57218_000)", whyUnknown: nil, disagreement: disagreeing, remedies: [.dxmt],
            leftAsIs: nil, tells: nil,
            unsupported: Unsupported(file: "nvapi64.dll", detail: "its card name is found 2 times"), namedGames: nil),
    ])
    #expect(
        BackendEngine.gamesSee(seen).readings == [
            wine5090,
            LayerReading(
                layer: .dxgi, backend: .d3dmetal, source: "apple_gptk", deviceID: 0x2684, driver: "32.0.16.2124",
                whyUnknown: "from the bottle", disagreement: dxgiDisagreeing, remedies: [.gpuIdentity]),
            LayerReading(
                layer: .nvapi, backend: .dxmt, source: "lib/dxmt", card: "RTX 4090", driver: "999.99 (r57218_000)",
                disagreement: disagreeing, remedies: [.dxmt],
                unsupported: UnsupportedFile(file: "nvapi64.dll", detail: "its card name is found 2 times")),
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
    // Its Wine names the Mac's own GPU, so the bottle's NVIDIA card warns.
    #expect(!unpatched.disagreements.isEmpty)
    #expect(unpatched.disagreeing.allSatisfy { $0.remedies.first == .gpuIdentity })
    let patched = try seen(model, bottle, under: Sample.crossOverPreview)
    #expect(patched.card == "NVIDIA GeForce RTX 5090")
    #expect(patched.disagreements.isEmpty)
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

/// Cuvee's DXMT NVAPI on a runner still on the earlier identity: the card
/// agrees, the driver does not.
private let earlierDriverDisagrees = "DXMT's NVAPI reports driver 999.99 (r999_99), while Wine reports 32.0.16.2124."

@Test @MainActor func theEarlierIdentitysCrossOverShowsBothDisagreements() async throws {
    let model = await loaded(.typical)
    let preview = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(preview.card == "NVIDIA GeForce RTX 5090")
    #expect(preview.driver == Sample.earlierWindowsDriver)
    // apple_gptk3, which the earlier scripts left as shipped, still tells
    // its own RTX 4090 and driver in NVAPI.
    #expect(
        preview.disagreements == [
            "D3DMetal's NVAPI says RTX 4090, while Wine says RTX 5090. "
                + "D3DMetal's NVAPI reports driver 561.09 (r560_88--11), while Wine reports 32.0.16.2124.",
            earlierDriverDisagrees,
        ])
    #expect(preview.status(of: .wine) == .agrees)
}

@Test @MainActor func aDXMTAsShippedSaysRTX4090InTheBottleUnderAnRTX5090() async throws {
    let model = await loaded(.typical, picks: previewOn5090)
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    await model.apply()
    await model.restore(Sample.crossOverPreview, in: .dxmt)
    let bottle = try #require(model.bottles.first { $0.backend == .dxmt })
    let games = try seen(model, bottle, under: Sample.crossOverPreview)
    #expect(games.status(of: .dxgi) == .agrees)
    #expect(games.status(of: .nvapi) == .differs([Sample.dxmtNVAPIDisagrees]))
    let runner = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(runner.disagreements == [Sample.dxmtNVAPIDisagrees])
}

@Test @MainActor func applyingDXMTLeavesTheDXMTBottleAndItsRunnerAgreeing() async throws {
    let model = await loaded(.typical, picks: previewOn5090)
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    await model.apply()
    let bottle = try #require(model.bottles.first { $0.backend == .dxmt })
    let games = try seen(model, bottle, under: Sample.crossOverPreview)
    #expect(games.disagreements.isEmpty)
    #expect(games.readings.last?.card == "RTX 5090")
    let runner = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(runner.disagreements.isEmpty)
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

@Test @MainActor func aD3DMetalBottleAgreesThroughout() async throws {
    let model = await loaded(.typical)
    let bottle = try #require(model.bottles.first { $0.backend == .d3dmetal })
    let games = try seen(model, bottle, under: Sample.crossOverPreview)
    #expect(games.disagreements.isEmpty)
    #expect(GamesSeeLayer.allCases.allSatisfy { games.status(of: $0) == .agrees })
}

@Test @MainActor func patchingTheEarlierIdentityLeavesNoDisagreementOnTheRunner() async throws {
    let model = await loaded(.typical, picks: previewOn5090)
    model.setSelected(true, Sample.crossOverPreview, in: .wine)
    await model.apply()
    let preview = try #require(model.gamesSee[Sample.crossOverPreview]?.value)
    #expect(preview.disagreements.isEmpty)
    #expect(preview.driver == Sample.windowsDriver)
}

@Test @MainActor func anUnpatchedYaaglEditionNamesNoNVIDIACard() async throws {
    let model = await loaded(.typical)
    let zzz = try #require(model.gamesSee[Sample.yaaglZZZ]?.value)
    #expect(zzz.card == nil)
    #expect(zzz.status(of: .nvapi) == .unknown(["NVAPI finds no NVIDIA GPU, because DXMT's NVIDIA mode is off."]))
    let os = try #require(model.gamesSee[Sample.yaagl]?.value)
    #expect(os.card == "NVIDIA GeForce RTX 4090")
}

@Test @MainActor func aPatchedCrossOversD3DMetalAgreesAndAnUnpatchedOneWarnsThatItTellsNVIDIA() async throws {
    let patched = try #require(await loaded(.dxmtD3D12).gamesSee[Sample.crossOver]?.value)
    #expect(patched.card == "NVIDIA GeForce RTX 5090")
    #expect(patched.status(of: .nvapi) == .agrees)
    // The runner's DXGI depends on each bottle, so only its bottles judge it.
    #expect(patched.status(of: .dxgi) == .unknown([Sample.d3dmetalPerBottle, Sample.dxmtPerBottle]))
    let fresh = try #require(await loaded(.fresh).gamesSee[Sample.crossOver]?.value)
    #expect(fresh.card == nil)
    #expect(fresh.tells(of: .wine) == Sample.macGPU)
    // D3DMetal's and DXMT's NVAPIs as shipped answer the RTX 4090, while
    // Wine names the Mac's own GPU: each warns, the GPU identity first.
    #expect(fresh.tells(of: .nvapi) == "RTX 4090")
    #expect(
        fresh.disagreements == [
            Sample.nvapiDisagreesWithMac("RTX 4090", backend: .d3dmetal),
            Sample.nvapiDisagreesWithMac("RTX 4090", backend: .dxmt),
        ])
    #expect(fresh.disagreeing.allSatisfy { $0.remedies.first == .gpuIdentity })
    // Both NVAPIs tell the RTX 4090: one pill, one answer.
    #expect(fresh.status(of: .nvapi) == .differs(fresh.disagreements))
    // One GPU identity fixes all three, so the card offers it once.
    #expect(fresh.remedies.first == .gpuIdentity)
    #expect(fresh.remedies.filter { $0 == .gpuIdentity }.count == 1)
}

@Test @MainActor func aPatchedYaaglEditionsDXGIAgreesAndAnUnpatchedOneNamesTheMac() async throws {
    let model = await loaded(.typical)
    #expect(try #require(model.gamesSee[Sample.yaagl]?.value).status(of: .dxgi) == .agrees)
    // Both name the Mac's own GPU, so they agree.
    let zzz = try #require(model.gamesSee[Sample.yaaglZZZ]?.value)
    #expect(zzz.status(of: .dxgi) == .agrees)
    #expect(zzz.tells(of: .dxgi) == Sample.macGPU)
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
    // Without its GPTK step DLSS is off, so D3DMetal gives AMD's entry.
    #expect(
        games.disagreeing == [
            Disagreement(
                sentence: "D3DMetal's DXGI says AMD Compatibility Mode, while Wine reports this Mac's own GPU.",
                remedies: [.gpuIdentity, .bottleGPTK(steam.path), .bottleIdentity(steam.path)])
        ])
    #expect(games.status(of: .nvapi) == .unknown(["nvapi64.dll is not in the bottle, so games find no NVAPI."]))
}

// MARK: - One action under every warning

private let macWine = LayerReading(layer: .wine, source: "winemac.so", whyUnknown: Sample.wineNamesMac)

@Test func twoBackendsReadingsFixedAlikeReadApartAndOfferOneAction() {
    let games = CuveeKit.GamesSee(readings: [
        macWine,
        LayerReading(
            layer: .nvapi, backend: .d3dmetal, card: "RTX 4090",
            disagreement: Sample.nvapiDisagreesWithMac("RTX 4090", backend: .d3dmetal), remedies: [.gpuIdentity]),
        LayerReading(
            layer: .nvapi, backend: .dxmt, card: "RTX 4090",
            disagreement: Sample.nvapiDisagreesWithMac("RTX 4090", backend: .dxmt), remedies: [.gpuIdentity, .dxmt]),
    ])
    #expect(
        games.disagreements == [
            "D3DMetal's NVAPI says RTX 4090, while Wine reports this Mac's own GPU.",
            "DXMT's NVAPI says RTX 4090, while Wine reports this Mac's own GPU.",
        ])
    #expect(games.remedies == [.gpuIdentity, .dxmt])
}

@Test func oneDisagreeingReadingOffersItsOwnActions() {
    let games = CuveeKit.GamesSee(readings: [
        macWine,
        LayerReading(
            layer: .dxgi, backend: .d3dmetal, deviceID: 0x2684, disagreement: Sample.gptkDXGIDisagreesWithMac,
            remedies: [.gpuIdentity]),
    ])
    #expect(games.disagreements == [Sample.gptkDXGIDisagreesWithMac])
    #expect(games.remedies == [.gpuIdentity])
}

@Test func readingsThatAgreeOfferNoAction() {
    let games = CuveeKit.GamesSee(readings: [
        wine5090, LayerReading(layer: .nvapi, backend: .dxmt, card: "RTX 5090", remedies: []),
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
    // A reading without the engine's words tells its card; backends that
    // answer differently are each named.
    #expect(games.tells(of: .nvapi) == "D3DMetal RTX 5090 / DXMT RTX 4090")
    let unread = CuveeKit.GamesSee(readings: [LayerReading(layer: .nvapi, whyUnknown: "gone")])
    #expect(unread.tells(of: .nvapi) == nil)
    #expect(unread.tells(of: .dxgi) == nil)
}

@Test func whyALayerCouldNotBeReadIsSaidInWordsOncePerReason() {
    let games = CuveeKit.GamesSee(readings: [
        LayerReading(layer: .wine, tells: "This Mac's GPU"),
        LayerReading(layer: .dxgi, backend: .d3dmetal, whyUnknown: "no D3DMetal"),
        LayerReading(layer: .dxgi, backend: .dxmt, whyUnknown: "no D3DMetal"),
        LayerReading(layer: .nvapi, backend: .dxmt, card: "RTX 4090", leftAsIs: "left as it is"),
        LayerReading(layer: .nvapi, backend: .d3dmetal, card: "RTX 4090", leftAsIs: "left as it is"),
    ])
    #expect(games.notes == ["DXGI: no D3DMetal"])
    #expect(games.leftAsIs == [LeftAsIs(layer: .nvapi, card: "RTX 4090", reason: "left as it is")])
    // A disagreeing reading says why in its warning instead; a layer read
    // in part is not unknown.
    let warned = CuveeKit.GamesSee(readings: [
        LayerReading(layer: .wine, tells: "RTX 5090"),
        LayerReading(layer: .dxgi, backend: .d3dmetal, tells: "RTX 5090"),
        LayerReading(layer: .dxgi, backend: .dxmt, whyUnknown: "per bottle"),
        LayerReading(layer: .nvapi, card: "RTX 4090", disagreement: "differs", leftAsIs: "left as it is"),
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
            driver: nil, whyUnknown: Sample.wineNamesMac, disagreement: nil, remedies: [], leftAsIs: nil,
            tells: "This Mac's GPU", unsupported: nil, namedGames: nil)
    ])
    let games = BackendEngine.gamesSee(seen)
    #expect(games.tells(of: .wine) == "This Mac's GPU")
    #expect(games.status(of: .wine) == .agrees)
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
