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

/// A bottle whose DLLs GPTK wrote where they are patched or replaced
/// since, as the engine reports them, and whose Restore the engine judged
/// to have work when `restorable`.
private func bottle(
    _ root: WinePart.State, _ nvapi: WinePart.State, _ nvngx: WinePart.State, restorable: Bool = false
) -> Bottle {
    func dll(_ name: String, _ state: WinePart.State) -> WinePart {
        WinePart(name, state, copier: state == .patched || state == .reverted ? .gptk : nil)
    }
    return Bottle(
        name: "Games", path: URL(filePath: "/Bottles/Games", directoryHint: .isDirectory), runner: .crossover,
        backend: .d3dmetal, identity: .set, gptk: .unknown,
        mirrorParts: [WinePart("Trusted root", root), dll("nvapi64.dll", nvapi), dll("nvngx.dll", nvngx)],
        restorable: restorable ? [.gptk] : [])
}

@MainActor
private func shown(_ bottle: Bottle) async throws -> (AppModel, Bottle) {
    let model = AppModel(
        engine: BottlesEngine(bottles: [bottle]), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return (model, try #require(model.bottles(in: .gptk).first))
}

/// The CrossOver page `model` shows its bottles on.
@MainActor private func page(_ model: AppModel) throws -> Runner {
    try #require(model.runners.first)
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

@Test @MainActor func aBottleWithEveryGPTKFileIsDone() async throws {
    let (model, shown) = try await shown(bottle(.patched, .patched, .patched))
    #expect(
        model.eligibility(of: shown, in: .gptk, on: try page(model))
            == .redo("Already has GPTK's files. Ticking it copies them again."))
}

@Test @MainActor func aBottleWithNoneOfThemCanBeSetUp() async throws {
    let (model, shown) = try await shown(bottle(.original, .original, .missing))
    #expect(model.eligibility(of: shown, in: .gptk, on: try page(model)) == .available)
}

@Test(arguments: [bottle(.patched, .original, .patched), bottle(.original, .reverted, .original)])
@MainActor func aBottleWithSomeOfThemCanBeFinished(_ bottle: Bottle) async throws {
    let (model, shown) = try await shown(bottle)
    #expect(model.eligibility(of: shown, in: .gptk, on: try page(model)) == .available)
}

@Test(arguments: [false, true])
@MainActor func gptksRestoreIsOfferedAsTheEngineJudgedIt(_ restorable: Bool) async throws {
    // The same files either way: the engine, which knows what Restore
    // does, decides whether it has work.
    let (model, shown) = try await shown(bottle(.patched, .original, .original, restorable: restorable))
    #expect(model.canRestore(bottle: shown, in: .gptk) == restorable)
    #expect(!model.canRestore(bottle: shown, in: .dxmt))
}

// MARK: - CrossOver's placeholders back over the copies

/// The GPTK bottle with `putBack` replaced by CrossOver's own placeholders.
private func putBack(_ dlls: Set<String>, copier: DLLCopier = .gptk) -> Bottle {
    func dll(_ name: String) -> WinePart {
        dlls.contains(name)
            ? WinePart(name, .reverted, copier: copier, crossOverPutBack: true)
            : WinePart(name, .patched, copier: copier)
    }
    return Bottle(
        name: "Games", path: URL(filePath: "/Bottles/Games", directoryHint: .isDirectory), runner: .crossover,
        backend: copier == .gptk ? .d3dmetal : .dxmt, identity: .set, gptk: .unknown,
        mirrorParts: [WinePart("Trusted root", .patched), dll("nvapi64.dll"), dll("nvngx.dll")])
}

@Test func thePopoverLeavesWhatCrossOverPutBackToTheRowsLine() {
    #expect(putBack(["nvapi64.dll", "nvngx.dll"]).details(of: .gptk) == ["Trusted root: patched."])
    #expect(putBack(["nvngx.dll"]).details(of: .gptk) == ["Trusted root: patched.", "nvapi64.dll: patched."])
}

@Test func theDLLsCrossOverPutBackAreNamedInTheEnginesOrder() {
    #expect(putBack(["nvapi64.dll", "nvngx.dll"]).putBack(of: .gptk) == ["nvapi64.dll", "nvngx.dll"])
    #expect(putBack(["nvngx.dll"]).putBack(of: .gptk) == ["nvngx.dll"])
}

@Test func theDXMTRowNamesOnlyDXMTsCopiesPutBack() {
    let bottle = putBack(["nvapi64.dll", "nvngx.dll"], copier: .dxmt)
    #expect(bottle.putBack(of: .dxmt) == ["nvapi64.dll", "nvngx.dll"])
    #expect(bottle.putBack(of: .gptk).isEmpty)
}
