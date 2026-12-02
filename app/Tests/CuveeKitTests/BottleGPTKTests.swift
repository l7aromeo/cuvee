import Foundation
import Testing

@testable import CuveeKit

// A bottle's GPTK files as the engine reports them: their summary, what the
// row adds to it, and what the window offers.

/// Lists fixed bottles and a CrossOver with Cuvee's GPTK, which a bottle's
/// GPTK row needs before it can be ticked.
private struct BottlesEngine: PatchEngine {
    let bottles: [Bottle]

    func listRunners() async throws -> [Runner] {
        [
            Runner(
                kind: .crossover, name: "CrossOver",
                path: URL(filePath: "/Applications/CrossOver.app", directoryHint: .isDirectory), version: nil,
                wine: .original, gptk: .installed(version: "4.0 beta 3"))
        ]
    }
    func inspectRunner(at url: URL) async throws -> Runner { throw EngineError.notImplemented("") }
    func listBottles() async throws -> [Bottle] { bottles }
    func inspectBottle(at url: URL) async throws -> Bottle { throw EngineError.notImplemented("") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { AsyncThrowingStream { $0.finish() } }
}

private func bottle(_ root: WinePart.State, _ nvapi: WinePart.State, _ nvngx: WinePart.State) -> Bottle {
    Bottle(
        name: "Games", path: URL(filePath: "/Bottles/Games", directoryHint: .isDirectory), runner: .crossover,
        backend: .d3dmetal, identity: .set, gptk: .unknown,
        mirrorParts: [WinePart("Trusted root", root), WinePart("nvapi64.dll", nvapi), WinePart("nvngx.dll", nvngx)])
}

@MainActor
private func shown(_ bottle: Bottle) async throws -> (AppModel, Bottle) {
    let model = AppModel(
        engine: BottlesEngine(bottles: [bottle]), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return (model, try #require(model.bottles(in: .gptk).first))
}

@Test(arguments: [
    (bottle(.patched, .patched, .patched), PatchState.patched),
    (bottle(.original, .original, .original), .original),
    (bottle(.missing, .original, .missing), .original),
    (bottle(.patched, .original, .patched), .partlyPatched),
    (bottle(.original, .reverted, .original), .partlyPatched),
    (bottle(.patched, .reverted, .patched), .partlyPatched),
])
func aBottlesGPTKFilesReadAsOneState(_ bottle: Bottle, _ files: PatchState) {
    #expect(bottle.gptkFiles == files)
}

@Test func aBottleWithoutReportedFilesHasNoFileState() {
    let bare = Bottle(
        name: "Games", path: URL(filePath: "/Bottles/Games"), runner: .crossover, backend: .d3dmetal, identity: .set,
        gptk: .installed(version: "4.0 beta 3"))
    #expect(bare.gptkFiles == nil)
    #expect(bare.details(of: .gptk).isEmpty)
}

@Test func theRowSaysWhichFileWasReplacedSince() {
    // Partly patched says nothing per file, so every file is listed, as a
    // runner's Wine files are.
    #expect(
        bottle(.patched, .reverted, .patched).details(of: .gptk) == [
            "Trusted root: patched.", "nvapi64.dll: replaced since; Apply puts it back.", "nvngx.dll: patched.",
        ])
    #expect(bottle(.missing, .original, .original).details(of: .gptk) == ["Trusted root: not found."])
    #expect(bottle(.patched, .patched, .patched).details(of: .gptk).isEmpty)
}

@Test @MainActor func aBottleWithEveryGPTKFileIsDoneAndCanBeRestored() async throws {
    let (model, shown) = try await shown(bottle(.patched, .patched, .patched))
    #expect(model.eligibility(of: shown, in: .gptk) == .redo("Already has GPTK's files. Ticking it copies them again."))
    #expect(model.canRestore(bottle: shown, in: .gptk))
}

@Test @MainActor func aBottleWithNoneOfThemCanBeSetUpButHasNothingToRestore() async throws {
    let (model, shown) = try await shown(bottle(.original, .original, .missing))
    #expect(model.eligibility(of: shown, in: .gptk) == .available)
    #expect(!model.canRestore(bottle: shown, in: .gptk))
}

@Test(arguments: [bottle(.patched, .original, .patched), bottle(.original, .reverted, .original)])
@MainActor func aBottleWithSomeOfThemCanBeFinishedOrRestored(_ bottle: Bottle) async throws {
    let (model, shown) = try await shown(bottle)
    #expect(model.eligibility(of: shown, in: .gptk) == .available)
    #expect(model.canRestore(bottle: shown, in: .gptk))
}

@Test @MainActor func aBottleWithoutReportedFilesFollowsItsGPTKState() async throws {
    let installed = Bottle(
        name: "Games", path: URL(filePath: "/Bottles/Games", directoryHint: .isDirectory), runner: .crossover,
        backend: .d3dmetal, identity: .set, gptk: .installed(version: "4.0 beta 3"))
    let (model, shown) = try await shown(installed)
    #expect(model.eligibility(of: shown, in: .gptk) == .available)
    #expect(model.canRestore(bottle: shown, in: .gptk))
}
