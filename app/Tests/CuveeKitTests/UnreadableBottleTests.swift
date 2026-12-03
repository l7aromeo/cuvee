import Foundation
import Testing

@testable import CuveeKit

// A bottle whose settings cannot be read is listed with the reason, on its
// family's page, with nothing in it to tick and no job sent to it.

/// The real engine over made-up folders: CrossOver with a readable bottle,
/// "Games", and one, "Broken", whose cxbottle.conf is a folder.
@MainActor
private func modelWithABrokenBottle(_ world: MadeUpWorld) async throws -> (AppModel, conf: URL) {
    try world.addCrossOver()
    try world.addBottle("Games")
    let conf = world.bottle("Broken").appending(path: "cxbottle.conf", directoryHint: .notDirectory)
    try FileManager.default.createDirectory(at: conf, withIntermediateDirectories: true)
    let model = AppModel(engine: world.offline, sessionStore: MemorySessionStore(), isSampleData: false)
    await model.refresh()
    return (model, conf)
}

@Test @MainActor func aBottleWhoseSettingsCannotBeReadShowsWhyOnItsPage() async throws {
    let world = try MadeUpWorld()
    defer { world.remove() }
    let (model, conf) = try await modelWithABrokenBottle(world)

    let broken = try #require(model.pageBottles(of: .crossover).first { $0.name == "Broken" })
    let note = try #require(broken.unreadableNote)
    #expect(note.hasPrefix("Cuvee cannot read this bottle's settings, so it changes nothing in it: "))
    #expect(note.contains(conf.path(percentEncoded: false)))
    #expect(broken.backendTitle == "Settings unreadable")
    #expect(model.bottles.first { $0.name == "Games" }?.unreadable == nil)
}

@Test @MainActor func nothingInABottleWhoseSettingsCannotBeReadCanBeTicked() async throws {
    let world = try MadeUpWorld()
    defer { world.remove() }
    let (model, _) = try await modelWithABrokenBottle(world)
    var broken = try #require(model.bottles.first { $0.name == "Broken" })
    let note = try #require(broken.unreadableNote)
    // Even picked by hand, where every section has a row for it, and with
    // files of Cuvee's that Restore would otherwise take out.
    broken.pickedByHand = true
    broken.mirrorParts = [WinePart("Trusted root", .patched), WinePart("nvapi64.dll", .patched, copier: .dxmt)]

    for section in PatchSection.allCases {
        #expect(model.eligibility(of: broken, in: section) == .unavailable(note))
        #expect(!model.canRestore(bottle: broken, in: section))
    }
}

@Test @MainActor func aWineJobLeavesOutABottleWhoseSettingsCannotBeRead() async throws {
    let world = try MadeUpWorld()
    defer { world.remove() }
    let (model, _) = try await modelWithABrokenBottle(world)
    model.setSelected(true, world.crossOver, in: .wine)

    guard case .applyWineIdentity(_, let bottles, _) = model.plannedJobs().first else {
        Issue.record("ticking CrossOver must plan a Wine job")
        return
    }
    #expect(bottles == [world.bottle("Games")])
}

@Test func aReadableBottleSaysNothingOfItsSettings() {
    let bottle = Bottle(
        name: "Games", path: URL(filePath: "/made-up/Games"), runner: .crossover, backend: .dxmt, identity: .notSet)
    #expect(bottle.unreadableNote == nil)
    #expect(bottle.backendTitle == "DXMT")
}
