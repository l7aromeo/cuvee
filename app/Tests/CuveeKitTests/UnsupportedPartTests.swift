import Foundation
import Testing

@testable import CuveeKit

// A build Cuvee does not support yet: one plain line per part, the same on
// the runner's row and in its Games see card, and the engine's reason in
// the Log once per read.

@MainActor
private func loaded(_ engine: PreviewEngine) async -> AppModel {
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor
private func loaded(_ scenario: PreviewEngine.Scenario) async -> AppModel {
    await loaded(PreviewEngine(scenario: scenario, stepDelay: .zero))
}

extension PreviewEngine {
    /// Gives the sample's CrossOver a Wine the engine knows, or takes it
    /// back, as an update of CrossOver would.
    fileprivate func knowWine(_ known: Bool) {
        guard let index = runners.firstIndex(where: { $0.path == Sample.crossOver }) else { return }
        runners[index].wine = known ? .original : .unsupported(reason: "winemac.so: \(Sample.unknownWine)")
        runners[index].wineParts = [
            WinePart("winemac.so", known ? .original : .unrecognised(reason: Sample.unknownWine)),
            WinePart("win32u.so", .original),
        ]
    }

    /// Makes the sample CrossOver's DXMT one Cuvee installed, as it reads
    /// after Install DXMT with a build whose NVAPI Cuvee cannot patch.
    fileprivate func installedDXMT() {
        guard let index = runners.firstIndex(where: { $0.path == Sample.crossOver }) else { return }
        runners[index].dxmt = .installed(version: "v0.80")
    }

    /// Gives the sample's DXMT bottle its own nvapi64.dll of a build the
    /// engine does not know, and the runner DXMT's as shipped.
    fileprivate func ownNVAPIInDXMTBottle() {
        guard let runner = runners.firstIndex(where: { $0.path == Sample.crossOver }),
            let bottle = bottles.firstIndex(where: { $0.backend == .dxmt })
        else { return }
        runners[runner].dxmtNotes = []
        bottles[bottle].mirrorParts = [
            WinePart(BackendEngine.trustedRoot, .original),
            WinePart("nvapi64.dll", .unrecognised(reason: Sample.nameFoundTwice)),
            WinePart("nvngx.dll", .original),
        ]
    }
}

private let wineLine = "CrossOver 27.1's Wine: not supported yet, left as shipped."
private let d3dmetalLine = "D3DMetal 3.0 (apple_gptk3): not supported yet, left as shipped."
private let nvapiLine = "DXMT's NVAPI: not supported yet, left as shipped. It tells games RTX 4090."
private let installedNVAPILine = "DXMT's NVAPI: not supported yet, installed as DXMT ships it. It tells games RTX 4090."

@MainActor private func crossOver(_ model: AppModel) throws -> Runner {
    try #require(model.runners.first { $0.path == Sample.crossOver })
}

@MainActor private func logged(_ model: AppModel) -> [String] {
    model.log.map(\.text).filter { $0.contains("is not supported yet") }
}

@Test func aLineSaysWhatThePartTellsGamesOnlyWhereTheEngineReadIt() {
    #expect(UnsupportedPart(part: "DXMT's NVAPI").line == "DXMT's NVAPI: not supported yet, left as shipped.")
    #expect(
        UnsupportedPart(part: "DXMT's NVAPI", tells: "RTX 4090").line
            == "DXMT's NVAPI: not supported yet, left as shipped. It tells games RTX 4090.")
    // The engine's words for the Apple GPU take "the" mid-sentence.
    #expect(
        UnsupportedPart(part: "CrossOver 26.3's Wine", tells: "Apple GPU").line
            == "CrossOver 26.3's Wine: not supported yet, left as shipped. It tells games the Apple GPU.")
}

@Test(arguments: [
    (
        "it has no room for the library's load command",
        "ntdll.so: not supported yet, left as shipped. It has no room for the library's load command."
    ),
    (
        "its NtGetContextThread is not one Cuvee knows",
        "ntdll.so: not supported yet, left as shipped. Its NtGetContextThread is not one Cuvee knows."
    ),
])
func aSwitchsFileTakesTheEnginesReasonAsItsSecondSentence(_ reason: String, _ line: String) {
    #expect(UnsupportedPart.leftAsShipped("ntdll.so", because: reason) == line)
}

@Test func aPartIsNamedByItsRunnersReleaseOrItsGPTKFolder() {
    let crossOver = Runner(
        kind: .crossover, name: "CrossOver", path: Sample.crossOver, version: "26.3.0.41562", wine: .original)
    #expect(UnsupportedPart.wine(of: crossOver) == "CrossOver 26.3's Wine")
    let yaagl = Runner(kind: .yaagl, name: "Yaagl OS", path: Sample.yaagl, version: nil, wine: .original)
    #expect(UnsupportedPart.wine(of: yaagl) == "Yaagl OS's Wine")
    #expect(
        UnsupportedPart.d3dmetal(of: GPTKFolder(name: "apple_gptk3", version: "3.0")) == "D3DMetal 3.0 (apple_gptk3)")
    #expect(UnsupportedPart.d3dmetal(of: GPTKFolder(name: "apple_gptk3", version: nil)) == "D3DMetal (apple_gptk3)")
}

@Test func onlyTheLogHearsTheEnginesReason() {
    let part = UnsupportedPart(
        part: "DXMT's NVAPI", file: UnsupportedFile(file: "nvapi64.dll", detail: "its card name is found 2 times"))
    #expect(part.logLine == "DXMT's NVAPI is not supported yet: nvapi64.dll: its card name is found 2 times")
    #expect(!part.line.contains("found 2 times"))
    #expect(UnsupportedPart(part: "DXMT's NVAPI").logLine == nil)
}

@Test @MainActor func eachPartIsSaidOnceAcrossTheRunnersLayersAndItsBottles() async throws {
    let model = await loaded(.unsupportedBuild)
    let runner = try crossOver(model)
    // D3DMetal's DXGI and NVAPI read one file, and the DXMT bottle loads
    // the runner's NVAPI: each part once, its own sentence on its own line.
    #expect(model.unsupportedParts(of: runner).map(\.line) == [wineLine, d3dmetalLine, nvapiLine])
    let bottle = try #require(model.bottles.first { $0.backend == .dxmt })
    #expect(model.gamesSee(of: bottle, on: runner)?.value?.readings.contains { $0.unsupported != nil } == true)
}

@Test @MainActor func anNVAPIInTheDXMTCuveeInstalledSaysItWasInstalledAsDXMTShipsIt() async throws {
    let engine = PreviewEngine(scenario: .unsupportedBuild, stepDelay: .zero)
    await engine.installedDXMT()
    let model = await loaded(engine)
    let runner = try crossOver(model)
    // Only DXMT's NVAPI came with Cuvee's install; the Wine and D3DMetal
    // are still CrossOver's own.
    #expect(model.unsupportedParts(of: runner).map(\.line) == [wineLine, d3dmetalLine, installedNVAPILine])
}

@Test func aPartLineSaysInstalledOnlyWhenThePartIsMarkedInstalled() {
    #expect(
        UnsupportedPart(part: UnsupportedPart.dxmtNVAPI, installed: true).line
            == "DXMT's NVAPI: not supported yet, installed as DXMT ships it.")
    #expect(
        UnsupportedPart(part: UnsupportedPart.dxmtNVAPI).line == "DXMT's NVAPI: not supported yet, left as shipped.")
}

@Test @MainActor func aFixHeldByAPartLeftAsShippedLeavesItToTheCardsPlainLine() async throws {
    let model = await loaded(.unsupportedBuild)
    let runner = try crossOver(model)
    let games = try #require(model.gamesSee[runner.path]?.value)
    // D3DMetal's NVAPI is left to do, and its fix is the Wine's row, which
    // waits for a Wine Cuvee knows: the card says that Wine once, in its
    // plain line, as the runner's row does.
    #expect(games.remedies == [.gpuIdentity])
    #expect(model.eligibility(of: .gpuIdentity, on: runner) == .unavailable(wineLine))
    #expect(model.hold(of: .gpuIdentity, on: runner) == nil)
    // The card's lines, top to bottom.
    let fixes = games.remedies.flatMap { remedy in
        [model.title(of: remedy, on: runner), model.hold(of: remedy, on: runner)].compactMap { $0 }
    }
    let lines =
        model.unsupportedParts(of: runner).map(\.line) + games.notes + games.leftAsIs.map(\.sentence)
        + games.leftToDo.flatMap { [$0.sentence] + [$0.leftAsIs?.sentence].compactMap { $0 } } + fixes
    #expect(lines.filter { $0.contains(UnsupportedPart.leftAsShipped) } == [wineLine, d3dmetalLine, nvapiLine])
    // Any other reason on the same runner is still said in full.
    let gone = URL(filePath: "/Bottles/Gone", directoryHint: .isDirectory)
    #expect(model.hold(of: .bottleDXMT(gone), on: runner) == AppModel.remedyBottleGone)
}

@Test @MainActor func aPartLeftToDoLeavesWhatItTellsToThatSentenceInEveryLineOfIt() async throws {
    let engine = Forwarding(PreviewEngine(scenario: .unsupportedBuild, stepDelay: .zero))
    let file = UnsupportedFile(file: "winemac.so", detail: "its device list is found 2 times")
    let sentence = "Wine reports the Apple GPU, not the RTX 4090."
    // The runner's Wine says it in what is left to do; each bottle's, being
    // the runner's, says nothing of its own.
    engine.runnerReading = GamesSee(readings: [
        LayerReading(
            layer: .wine, source: "winemac.so", verdict: .other, shortOfCard: sentence, tells: "Apple GPU",
            unsupported: file)
    ])
    engine.bottleReadings[Sample.crossOver] = GamesSee(readings: [
        LayerReading(
            layer: .wine, source: "winemac.so", verdict: .other, runnerWide: true, tells: "Apple GPU", unsupported: file
        )
    ])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    let runner = try crossOver(model)
    #expect(model.gamesSee[runner.path]?.value?.leftToDo.map(\.sentence) == [sentence])
    #expect(model.unsupportedParts(of: runner).map(\.line) == [wineLine])
}

@Test @MainActor func aPartTellingThePickKeepsWhatItTellsInItsLine() async throws {
    let engine = Forwarding(PreviewEngine(scenario: .unsupportedBuild, stepDelay: .zero))
    let file = UnsupportedFile(file: "winemac.so", detail: "its device list is found 2 times")
    engine.runnerReading = GamesSee(readings: [
        LayerReading(layer: .wine, source: "winemac.so", verdict: .tells, tells: "RTX 4090", unsupported: file)
    ])
    engine.bottleReadings[Sample.crossOver] = GamesSee(readings: [])
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    let runner = try crossOver(model)
    #expect(
        model.unsupportedParts(of: runner).map(\.line)
            == ["CrossOver 27.1's Wine: not supported yet, left as shipped. It tells games RTX 4090."])
}

@Test @MainActor func aPartOnlyABottlesOwnFileNamesIsSaidOnItsRunnersPage() async throws {
    let engine = PreviewEngine(scenario: .unsupportedBuild, stepDelay: .zero)
    await engine.ownNVAPIInDXMTBottle()
    let model = await loaded(engine)
    // The runner's own NVAPI is DXMT's as shipped; the bottle's copy is the
    // one Cuvee does not know.
    let runner = try crossOver(model)
    #expect(
        model.gamesSee[runner.path]?.value?.readings.contains { $0.backend == .dxmt && $0.unsupported != nil } == false)
    #expect(model.unsupportedParts(of: runner).map(\.line) == [wineLine, d3dmetalLine, nvapiLine])
}

@Test @MainActor func theRunnersRowSaysItsWineInTheSameLine() async throws {
    let model = await loaded(.unsupportedBuild)
    let runner = try crossOver(model)
    #expect(model.eligibility(of: runner, in: .wine) == .unavailable(wineLine))
    // Until Games see are read, its parts say the Wine is not supported.
    var unread = runner
    unread.path = Sample.crossOverPreview
    #expect(model.wineUnsupported(of: unread) == UnsupportedPart(part: "CrossOver 27.1's Wine"))
    // A Wine whose status names a missing file keeps the engine's sentence.
    unread.wineParts = [WinePart("winemac.so", .original), WinePart("win32u.so", .missing)]
    unread.wine = .unsupported(reason: "win32u.so was not found")
    #expect(model.wineUnsupported(of: unread) == nil)
    #expect(model.eligibility(of: unread, in: .wine) == .unavailable("win32u.so was not found"))
}

@Test @MainActor func aGPTKFolderTheIdentityLeavesOutIsSaidInItsPlainLine() async throws {
    let model = await loaded(.unsupportedBuild)
    #expect(model.identityLeftOut(of: try crossOver(model)) == [d3dmetalLine])
}

@Test @MainActor func aWineOrMirrorPartOfAnUnknownBuildIsSaidPlainly() {
    #expect(
        WinePart("winemac.so", .unrecognised(reason: Sample.unknownWine)).sentence
            == "winemac.so: not supported yet, left as shipped.")
}

@Test @MainActor func theLogHasEachReasonOncePerReadAndAgainWhenItComesBack() async throws {
    let engine = PreviewEngine(scenario: .unsupportedBuild, stepDelay: .zero)
    let model = await loaded(engine)
    let first = logged(model)
    #expect(
        first == [
            "CrossOver 27.1's Wine is not supported yet: winemac.so: \(Sample.unknownWine)",
            "D3DMetal 3.0 (apple_gptk3) is not supported yet: D3DMetal: \(Sample.gptk3LeftOut)",
            "DXMT's NVAPI is not supported yet: nvapi64.dll: \(Sample.nameFoundTwice)",
        ])
    // Reading the same builds again adds nothing.
    await model.refresh()
    #expect(logged(model) == first)
    // A Wine Cuvee knows says nothing; one that turns unknown again does.
    await engine.knowWine(true)
    await model.refresh()
    #expect(logged(model) == first)
    await engine.knowWine(false)
    await model.refresh()
    #expect(logged(model) == first + [first[0]])
}

@Test func aBuildCuveeDoesNotKnowIsLeftToItsPlainLineInTheCard() {
    let file = UnsupportedFile(file: "D3DMetal", detail: "the bytes at 0x17c585 are unknown")
    let games = GamesSee(readings: [
        LayerReading(layer: .wine, card: "NVIDIA GeForce RTX 4090", tells: "RTX 4090"),
        LayerReading(layer: .nvapi, backend: .d3dmetal, whyUnknown: "D3DMetal: \(file.detail).", unsupported: file),
        LayerReading(layer: .nvapi, backend: .dxmt, whyUnknown: "This runner has no DXMT."),
    ])
    #expect(games.notes == ["NVAPI: This runner has no DXMT."])
    let leftAsIs = GamesSee(readings: [
        LayerReading(layer: .wine, card: "NVIDIA GeForce RTX 4090", tells: "RTX 4090"),
        LayerReading(
            layer: .nvapi, backend: .dxmt, card: "RTX 4090", leftAsIs: "left as it is", tells: "RTX 4090",
            unsupported: UnsupportedFile(file: "nvapi64.dll", detail: "its card name is found 2 times")),
    ])
    #expect(leftAsIs.leftAsIs.isEmpty)
}

@Test func eachReasonALayerCouldNotBeReadHasItsOwnLine() {
    let games = GamesSee(readings: [
        LayerReading(layer: .wine, card: "NVIDIA GeForce RTX 4090", tells: "RTX 4090"),
        LayerReading(layer: .nvapi, backend: .d3dmetal, whyUnknown: "D3DMetal is missing."),
        LayerReading(layer: .nvapi, backend: .dxmt, whyUnknown: "This runner has no DXMT."),
        LayerReading(layer: .nvapi, backend: .dxmt, whyUnknown: "This runner has no DXMT."),
    ])
    #expect(games.notes == ["NVAPI: D3DMetal is missing.", "NVAPI: This runner has no DXMT."])
}
