import CuveeBackend
import Foundation
import Testing

@testable import CuveeKit

// The games D3DMetal names itself, with the GPU it gives them while DLSS is
// off: the list goes to the Log only, never the card or a bottle's rows.

/// Where the engine reads the D3DMetal of `folder`.
private func d3dmetal(in folder: String) -> String {
    "/Applications/CrossOver.app/Contents/SharedSupport/CrossOver/lib/\(folder)"
        + "/external/D3DMetal.framework/Versions/A/D3DMetal"
}

private let twoGames = [
    CuveeKit.NamedGame(exe: "One.exe", vendor: 0x10DE),
    CuveeKit.NamedGame(exe: "Two.exe", vendor: 0x106B),
]

private func dxgi(in folder: String, games: [CuveeKit.NamedGame]?) -> LayerReading {
    LayerReading(
        layer: .dxgi, backend: .d3dmetal, source: d3dmetal(in: folder), whyUnknown: Sample.d3dmetalPerBottle,
        namedGames: games)
}

@MainActor private func loaded(_ engine: PreviewEngine) async -> AppModel {
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    return model
}

/// What the Log says before 4.0b3's list, which takes NVIDIA's device under
/// DLSS like any game.
private let dlssGivesTheCard =
    "which keep their own GPU while DLSS is off; with DLSS on (D3DM_ENABLE_METALFX and nvngx.dll)"
    + " they see the card like every other game: "

/// What the Log says before 3.0's list, whose games keep their own device.
private let dlssKeepsTheDevice =
    "which keep their own GPU while DLSS is off; with DLSS on (D3DM_ENABLE_METALFX and nvngx.dll)"
    + " they see NVIDIA but keep their own device unless the bottle sets D3DM_DEVICE_ID: "

@MainActor private func logged(_ model: AppModel) -> [String] {
    model.log.map(\.text).filter { $0.contains("keep their own GPU") }
}

@Test func aGameIsDescribedWithTheVendorAndTheDeviceD3DMetalReports() {
    #expect(CuveeKit.NamedGame(exe: "A.exe", vendor: 0x106B).described == "A.exe: Apple")
    #expect(CuveeKit.NamedGame(exe: "A.exe", vendor: 0x10DE, device: 0x2684).described == "A.exe: NVIDIA, device 2684")
    // 3.0 gives Apple's games device 0, which names no device.
    #expect(CuveeKit.NamedGame(exe: "A.exe", vendor: 0x106B, device: 0).described == "A.exe: Apple")
    #expect(CuveeKit.NamedGame(exe: "A.exe", vendor: 0x1234).described == "A.exe: vendor 1234")
}

@Test func oneD3DMetalListsItsGamesForTheLogAndNotOnTheCard() {
    let games = CuveeKit.GamesSee(readings: [dxgi(in: "apple_gptk", games: twoGames)])
    #expect(games.notes == ["DXGI: \(Sample.d3dmetalPerBottle)"])
    #expect(
        games.namedGames.map(\.logLine) == [
            "D3DMetal names 2 games, \(dlssGivesTheCard)One.exe: NVIDIA; Two.exe: Apple"
        ])
}

@Test func aListWhoseGamesCarryADeviceSaysTheyKeepItUnderDLSS() {
    let v3 = [
        CuveeKit.NamedGame(exe: "One.exe", vendor: 0x1002, device: 0x66AF),
        CuveeKit.NamedGame(exe: "Two.exe", vendor: 0x106B, device: 0),
    ]
    #expect(
        CuveeKit.GamesSee(readings: [dxgi(in: "apple_gptk3", games: v3)]).namedGames.map(\.logLine) == [
            "D3DMetal names 2 games, \(dlssKeepsTheDevice)One.exe: AMD, device 66AF; Two.exe: Apple"
        ])
}

@Test func severalD3DMetalsAreNamedByTheirFolder() {
    let games = CuveeKit.GamesSee(readings: [
        dxgi(in: "apple_gptk", games: twoGames),
        dxgi(in: "apple_gptk3", games: Array(twoGames.prefix(1))),
    ])
    #expect(
        games.namedGames.map(\.logLine) == [
            "D3DMetal in apple_gptk names 2 games, \(dlssGivesTheCard)One.exe: NVIDIA; Two.exe: Apple",
            "D3DMetal in apple_gptk3 names 1 game, \(dlssGivesTheCard)One.exe: NVIDIA",
        ])
    // A folder whose list was not read, or is empty, counts as no other.
    let one = CuveeKit.GamesSee(readings: [
        dxgi(in: "apple_gptk", games: twoGames), dxgi(in: "apple_gptk3", games: nil),
        dxgi(in: "apple_gptk4", games: []),
    ])
    #expect(one.namedGames.map(\.folder) == [nil])
}

@Test func aBuildCuveeDoesNotKnowNamesNoGames() {
    var unknown = dxgi(in: "apple_gptk3", games: twoGames)
    unknown.unsupported = UnsupportedFile(file: "D3DMetal", detail: "unknown")
    #expect(CuveeKit.GamesSee(readings: [unknown]).namedGames.isEmpty)
}

@Test func theFolderIsReadFromD3DMetalsPathOnly() {
    #expect(dxgi(in: "apple_gptk3", games: nil).gptkFolder == "apple_gptk3")
    #expect(LayerReading(layer: .dxgi, backend: .dxmt, source: d3dmetal(in: "lib")).gptkFolder == nil)
    #expect(LayerReading(layer: .dxgi, backend: .d3dmetal, source: "cxbottle.conf").gptkFolder == nil)
    #expect(LayerReading(layer: .dxgi, backend: .d3dmetal, source: "/external").gptkFolder == nil)
    #expect(LayerReading(layer: .dxgi, backend: .d3dmetal).gptkFolder == nil)
}

@Test func theListComesAcrossFromTheBridge() {
    let seen = CuveeBackend.GamesSee(layers: [
        LayerReport(
            layer: .dxgi, backend: .d3dMetal, source: d3dmetal(in: "apple_gptk"), card: nil, vendorId: nil,
            deviceId: nil, driver: nil, whyUnknown: Sample.d3dmetalPerBottle, verdict: .perBottle,
            shortOfCard: nil, runnerWide: false, oldDriver: false, folders: ["apple_gptk"], remedies: [],
            leftAsIs: nil, tells: nil, unsupported: nil,
            namedGames: [
                CuveeBackend.NamedGame(exe: "One.exe", vendor: 0x10DE, device: nil),
                CuveeBackend.NamedGame(exe: "Three.exe", vendor: 0x1002, device: 0x66AF),
            ], arch: nil)
    ])
    #expect(
        BackendEngine.gamesSee(seen).readings.first?.namedGames == [
            CuveeKit.NamedGame(exe: "One.exe", vendor: 0x10DE),
            CuveeKit.NamedGame(exe: "Three.exe", vendor: 0x1002, device: 0x66AF),
        ])
}

@Test @MainActor func theLogListsEachD3DMetalsGamesOnceWhileTheyAreThere() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let model = await loaded(engine)
    let first = logged(model)
    // CrossOver Preview's apple_gptk and apple_gptk3, each once; its
    // D3DMetal bottle reads the same apple_gptk and adds nothing.
    #expect(first.count == 2)
    #expect(first[0].hasPrefix("D3DMetal in apple_gptk names \(Sample.namedGames4) games, \(dlssGivesTheCard)"))
    #expect(first[1].hasPrefix("D3DMetal in apple_gptk3 names \(Sample.namedGames3) games, \(dlssKeepsTheDevice)"))
    #expect(first[1].contains("SampleGame1.exe: NVIDIA, device 2684; SampleGame2.exe: AMD, device 66AF"))
    await model.refresh()
    #expect(logged(model) == first)
    // Neither the runner's card nor a bottle's rows say them.
    let preview = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    let bottle = try #require(model.bottles.first { $0.backend == .d3dmetal })
    let cards = try [
        #require(model.gamesSee[preview.path]?.value), #require(model.gamesSee(of: bottle, on: preview)?.value),
    ]
    #expect(cards.allSatisfy { !$0.notes.contains { $0.contains("games") } })
    #expect(cards.allSatisfy { $0.readings.contains { !($0.namedGames ?? []).isEmpty } })
}

@Test @MainActor func aListThatGoesAndComesBackIsLoggedAgain() async throws {
    let engine = Forwarding(PreviewEngine(scenario: .typical, stepDelay: .zero))
    let list = CuveeKit.GamesSee(readings: [dxgi(in: "apple_gptk", games: twoGames)])
    engine.runnerReading = list
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    let first = logged(model)
    #expect(first == ["D3DMetal names 2 games, \(dlssGivesTheCard)One.exe: NVIDIA; Two.exe: Apple"])
    engine.runnerReading = CuveeKit.GamesSee(readings: [dxgi(in: "apple_gptk", games: nil)])
    await model.refresh()
    #expect(logged(model) == first)
    engine.runnerReading = list
    await model.refresh()
    #expect(logged(model) == first + first)
}
