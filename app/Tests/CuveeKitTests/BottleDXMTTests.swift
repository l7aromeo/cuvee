import CuveeBackend
import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// DXMT in a bottle: whose NVIDIA DLLs are in its system32, when its DXMT
// row can be ticked, what it says about DXMT_ENABLE_NVEXT, how it is
// planned and restored, and the sample's DXMT bottle before and after.

private let dxmtBottlePath = Sample.bottleRoot.appending(path: "DXMT")

private func parts(root: WinePart.State = .patched, _ dlls: (WinePart.State, DLLCopier?)...) -> [WinePart] {
    [WinePart("Trusted root", root)]
        + zip(["nvapi64.dll", "nvngx.dll"], dlls).map { WinePart($0, $1.0, copier: $1.1) }
}

private func bottle(
    _ backend: GraphicsBackend = .dxmt, parts: [WinePart] = [], nvidiaExtension: Bool = false, added: Bool = false,
    restorable: Set<DLLCopier> = []
) -> CuveeKit.Bottle {
    CuveeKit.Bottle(
        name: "Games", path: URL(filePath: "/Bottles/Games", directoryHint: .isDirectory), runner: .crossover,
        backend: backend, identity: .notSet, mirrorParts: parts, dxmt: .unknown, nvidiaExtension: nvidiaExtension,
        nvidiaExtensionAdded: added, restorable: restorable)
}

extension PreviewEngine {
    /// Gives every runner of `kind` this DXMT, and these bottles when given.
    fileprivate func change(dxmt: ComponentState, of kind: CuveeKit.RunnerKind, bottles: [CuveeKit.Bottle]? = nil) {
        for index in runners.indices where runners[index].kind == kind { runners[index].dxmt = dxmt }
        if let bottles { self.bottles = bottles }
    }
}

/// The typical sample with its CrossOver's DXMT set to `dxmt`, and these
/// bottles when given.
@MainActor
private func model(
    crossOverDXMT dxmt: ComponentState = .installed(version: "v0.80"), bottles: [CuveeKit.Bottle]? = nil
) async -> (AppModel, PreviewEngine) {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    await engine.change(dxmt: dxmt, of: .crossover, bottles: bottles)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return (model, engine)
}

// MARK: - Whose copy

@Test func dxmtsCopiesOfBothDLLsMeanDXMTsFilesAreIn() {
    let games = bottle(parts: parts((.patched, .dxmt), (.patched, .dxmt)))
    #expect(games.dxmtFiles == .patched)
    #expect(games.gptkFiles == .partlyPatched)
    #expect(games.replacement(of: .gptk) == .dxmt)
    #expect(games.replacement(of: .dxmt) == nil)
}

@Test func gptksCopiesReadAsReplacedOnTheDXMTRow() {
    let games = bottle(parts: parts((.patched, .gptk), (.patched, .gptk)))
    #expect(games.gptkFiles == .patched)
    #expect(games.dxmtFiles == .partlyPatched)
    #expect(games.replacement(of: .dxmt) == .gptk)
    #expect(games.replacement(of: .gptk) == nil)
}

@Test func theVendorsDLLsAreNeithersCopy() {
    let games = bottle(parts: parts(root: .original, (.original, nil), (.original, nil)))
    #expect(games.dxmtFiles == .original)
    #expect(games.gptkFiles == .original)
    #expect(games.replacement(of: .dxmt) == nil)
}

@Test func oneDLLOfDXMTsIsPartlyDone() {
    #expect(bottle(parts: parts((.patched, .dxmt), (.original, nil))).dxmtFiles == .partlyPatched)
}

@Test func dxmtFilesAreUnknownWithoutReportedParts() {
    #expect(bottle().dxmtFiles == nil)
}

// MARK: - A copy replaced since

@Test func dxmtsCopyReplacedSinceIsDXMTsAloneToPutBack() {
    let games = bottle(parts: parts(root: .original, (.reverted, .dxmt), (.original, nil)))
    #expect(games.dxmtFiles == .partlyPatched)
    #expect(games.gptkFiles == .original)
    #expect(games.replacement(of: .gptk) == nil)
    #expect(games.details(of: .gptk).isEmpty)
    #expect(games.details(of: .dxmt).contains("nvapi64.dll: replaced since; Apply puts it back."))
}

@Test func gptksCopyReplacedSinceIsGPTKsAloneToPutBack() {
    let games = bottle(parts: parts(root: .original, (.reverted, .gptk), (.original, nil)))
    #expect(games.gptkFiles == .partlyPatched)
    #expect(games.dxmtFiles == .original)
    #expect(games.replacement(of: .dxmt) == nil)
    #expect(games.details(of: .dxmt).isEmpty)
    #expect(games.details(of: .gptk).contains("nvapi64.dll: replaced since; Apply puts it back."))
}

@Test func theOtherMirrorsCopyThereStillReplacesThisOnesWhileItsOtherWasReplacedSince() {
    let games = bottle(parts: parts((.patched, .gptk), (.reverted, .gptk)))
    #expect(games.replacement(of: .dxmt) == .gptk)
    #expect(!games.details(of: .dxmt).contains("nvngx.dll: replaced since; Apply puts it back."))
}

// MARK: - Ticking

@Test @MainActor func aD3DMetalBottleSaysDXMTDoesNotLoadThere() async {
    let (model, _) = await model()
    #expect(
        model.eligibility(of: bottle(.d3dmetal), in: .dxmt, on: model.page(Sample.crossOverPreview))
            == .unavailable(
                "This bottle runs games with D3DMetal, which does not load DXMT's DLLs. Its NVAPI comes from GPTK."))
}

@Test(arguments: [GraphicsBackend.other("OpenGL"), .unset])
@MainActor func aBottleOfAnotherBackendDoesNotUseDXMT(backend: GraphicsBackend) async {
    let (model, _) = await model()
    #expect(
        model.eligibility(of: bottle(backend), in: .dxmt, on: model.page(Sample.crossOverPreview))
            == .unavailable("This bottle does not use DXMT."))
}

@Test @MainActor func aDXMTBottleWaitsForACrossOverWithCuveesDXMT() async {
    let (model, _) = await model(crossOverDXMT: .stock(version: "v0.71"))
    #expect(
        model.eligibility(
            of: bottle(parts: parts((.original, nil), (.original, nil))), in: .dxmt,
            on: model.page(Sample.crossOverPreview))
            == .unavailable("Copies Cuvee's DXMT from CrossOver Preview: tick DXMT in Components first."))
}

@Test @MainActor func aCrossOverTickedForDXMTWithABuildLetsTheBottleGo() async {
    let (model, _) = await model(crossOverDXMT: .stock(version: "v0.71"))
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    #expect(
        model.runners.first { $0.path == Sample.crossOverPreview }.flatMap { model.chosenDXMTBuild(for: $0) } != nil)
    #expect(
        model.eligibility(
            of: bottle(parts: parts((.original, nil), (.original, nil))), in: .dxmt,
            on: model.page(Sample.crossOverPreview)) == .available)
}

@Test @MainActor func aCrossOverTickedWithoutABuildDoesNotLetTheBottleGo() async {
    let games = bottle(parts: parts((.original, nil), (.original, nil)))
    let model = AppModel(
        engine: FixedDXMTEngine([games], crossOverDXMT: .stock(version: "v0.71")), sessionStore: MemorySessionStore(),
        isSampleData: true)
    await model.refresh()
    model.setSelected(true, Sample.crossOver, in: .dxmt)
    #expect(model.runners.first { $0.path == Sample.crossOver }.flatMap { model.chosenDXMTBuild(for: $0) } == nil)
    #expect(
        model.eligibility(of: games, in: .dxmt, on: model.page(Sample.crossOver))
            == .unavailable(AppModel.dxmtOnThisCrossOverFirst("CrossOver")))
}

@Test @MainActor func aYaaglTickedForDXMTDoesNotLetTheBottleGo() async throws {
    let (model, _) = await model(crossOverDXMT: .stock(version: "v0.71"))
    let yaagl = try #require(model.runners.first { $0.kind == .yaagl })
    model.setSelected(true, yaagl.path, in: .dxmt)
    #expect(model.chosenDXMTBuild(for: yaagl) != nil)
    #expect(
        model.eligibility(
            of: bottle(parts: parts((.original, nil), (.original, nil))), in: .dxmt,
            on: model.page(Sample.crossOverPreview))
            == .unavailable(AppModel.dxmtOnThisCrossOverFirst("CrossOver Preview")))
}

@Test @MainActor func aYaaglWithCuveesDXMTDoesNotCount() async {
    let (model, _) = await model(crossOverDXMT: .stock(version: "v0.71"))
    #expect(model.runners.contains { $0.kind == .yaagl })
    let engine = PreviewEngine(scenario: .yaaglOnly, stepDelay: .zero)
    await engine.change(
        dxmt: .installed(version: "v0.80"), of: .yaagl,
        bottles: [bottle(parts: parts((.original, nil), (.original, nil)))])
    let yaaglOnly = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await yaaglOnly.refresh()
    #expect(
        yaaglOnly.eligibility(
            of: bottle(parts: parts((.original, nil), (.original, nil))), in: .dxmt,
            on: yaaglOnly.page(Sample.crossOverPreview))
            == .unavailable(AppModel.dxmtOnACrossOverFirst))
}

@Test @MainActor func aBottleWithDXMTsCopiesIsDoneAgainFromScratch() async {
    let (model, _) = await model()
    #expect(
        model.eligibility(
            of: bottle(parts: parts((.patched, .dxmt), (.patched, .dxmt))), in: .dxmt,
            on: model.page(Sample.crossOverPreview))
            == .redo("Already has DXMT's NVIDIA DLLs. Ticking it copies them again."))
}

// MARK: - The NVIDIA extension

@Test @MainActor func theExtensionLineSaysWhoTurnedItOn() async {
    let (model, _) = await model()
    #expect(
        model.nvidiaExtensionNote(of: bottle(nvidiaExtension: true, added: true))
            == "Cuvee turned on DXMT's NVIDIA extension.")
    #expect(
        model.nvidiaExtensionNote(of: bottle(nvidiaExtension: true)) == "NVIDIA extension on in this bottle's settings."
    )
    #expect(model.nvidiaExtensionNote(of: bottle()) == "Ticking it also turns on DXMT's NVIDIA extension.")
}

/// A CrossOver with Cuvee's DXMT, the bottles given, no DXMT build listed,
/// and jobs that end each target unchanged with the notes given, as the
/// engine does for a bottle whose own DXMT_ENABLE_NVEXT=0 it keeps.
private final class FixedDXMTEngine: PatchEngine {
    let bottles: [CuveeKit.Bottle]
    let notes: [String]
    let crossOverDXMT: ComponentState

    init(
        _ bottles: [CuveeKit.Bottle], notes: [String] = [], crossOverDXMT: ComponentState = .installed(version: "v0.80")
    ) {
        self.bottles = bottles
        self.notes = notes
        self.crossOverDXMT = crossOverDXMT
    }

    func listRunners() async throws -> [CuveeKit.Runner] {
        [
            CuveeKit.Runner(
                kind: .crossover, name: "CrossOver", path: Sample.crossOver, version: nil, wine: .original,
                dxmt: crossOverDXMT)
        ]
    }
    func inspectRunner(at url: URL) async throws -> CuveeKit.Runner { throw CuveeKit.EngineError.notImplemented("") }
    func listBottles() async throws -> [CuveeKit.Bottle] { bottles }
    func inspectBottle(at url: URL) async throws -> CuveeKit.Bottle { throw CuveeKit.EngineError.notImplemented("") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        let notes = self.notes
        return AsyncThrowingStream { continuation in
            for target in job.targets {
                continuation.yield(.finished(target: target, .unchanged))
                if !notes.isEmpty { continuation.yield(.notes(target: target, notes)) }
            }
            continuation.finish()
        }
    }
}

@Test @MainActor func aJobNoteThatTheBottleTurnedItOffIsShown() async throws {
    let games = bottle(parts: parts((.original, nil), (.original, nil)))
    let model = AppModel(
        engine: FixedDXMTEngine(
            [games], notes: ["DXMT_ENABLE_NVEXT: NVIDIA extension turned off in this bottle's settings"]),
        sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    model.setSelected(true, games.path, in: .dxmt, on: Sample.crossOver)
    await model.apply()
    #expect(model.nvidiaExtensionNote(of: games) == "NVIDIA extension turned off in this bottle's settings.")
}

// MARK: - Restore

@Test(arguments: [false, true])
@MainActor func dxmtsRestoreIsOfferedAsTheEngineJudgedIt(_ restorable: Bool) async {
    // A root trusted with nothing of DXMT's reads partly patched either
    // way; whether Restore has work is the engine's to say.
    let (model, _) = await model()
    let games = bottle(parts: parts((.original, nil), (.original, nil)), restorable: restorable ? [.dxmt] : [])
    #expect(games.dxmtFiles == .partlyPatched)
    #expect(model.canRestore(bottle: games, in: .dxmt) == restorable)
    #expect(!model.canRestore(bottle: games, in: .gptk))
}

// MARK: - Planning

@Test @MainActor func aBottleAloneIsPlannedWithoutABuildWhileACrossOverHasCuveesDXMT() async {
    let (model, _) = await model()
    model.setSelected(true, dxmtBottlePath, in: .dxmt, on: Sample.crossOverPreview)
    #expect(
        model.plannedJobs() == [
            .installDXMT(
                build: nil, d3d12: false, runners: [], bottles: [dxmtBottlePath], source: Sample.crossOverPreview)
        ])
    #expect(model.applyBlockedReason == nil)
    #expect(model.dxmtLeftOutReason == nil)
}

@Test @MainActor func aBottleAloneWithoutABuildIsNotLeftOut() async {
    let games = bottle(parts: parts((.original, nil), (.original, nil)))
    let model = AppModel(engine: FixedDXMTEngine([games]), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    model.setSelected(true, games.path, in: .dxmt, on: Sample.crossOver)
    #expect(model.dxmtStableBuilds.isEmpty)
    #expect(
        model.plannedJobs() == [
            .installDXMT(build: nil, d3d12: false, runners: [], bottles: [games.path], source: Sample.crossOver)
        ])
    #expect(model.dxmtLeftOutReason == nil)
    #expect(model.applyBlockedReason == nil)
}

@Test @MainActor func aBottleCannotBeTickedOnAPageWhoseCrossOverHasNoCuveesDXMT() async {
    let games = bottle(parts: parts((.original, nil), (.original, nil)))
    let model = AppModel(
        engine: FixedDXMTEngine([games], crossOverDXMT: .stock(version: "v0.71")), sessionStore: MemorySessionStore(),
        isSampleData: true)
    await model.refresh()
    model.setSelected(true, games.path, in: .dxmt, on: Sample.crossOver)
    #expect(!model.isSelected(games.path, in: .dxmt))
    #expect(model.plannedJobs().isEmpty)
}

/// A bottle ticked while its page's CrossOver was ticked to get Cuvee's
/// DXMT loses its tick when that CrossOver is unticked, as it has nothing
/// left to copy.
@Test @MainActor func aBottleLosesItsTickWithThePagesCrossOverItCopiesFrom() async throws {
    let (model, _) = await model(crossOverDXMT: .stock(version: "v0.71"))
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    model.setSelected(true, dxmtBottlePath, in: .dxmt, on: Sample.crossOverPreview)
    #expect(model.isSelected(dxmtBottlePath, in: .dxmt, on: Sample.crossOverPreview))
    model.setSelected(false, Sample.crossOverPreview, in: .dxmt)
    #expect(!model.isSelected(dxmtBottlePath, in: .dxmt))
    #expect(model.plannedJobs().isEmpty)
}

/// A bottle ticked with no page, as nothing in the window ticks one, has
/// no CrossOver to copy from and is not planned.
@Test @MainActor func aBottleTickedWithoutAPageIsNotPlanned() async {
    let (model, _) = await model()
    model.setSelected(true, dxmtBottlePath, in: .dxmt)
    #expect(model.plannedJobs().isEmpty)
    #expect(model.applyBlockedReason == AppModel.dxmtOnACrossOverFirst)
}

@Test @MainActor func aRunnerWithoutABuildIsLeftOutWhileTheBottleGoesAlone() async throws {
    let games = bottle(parts: parts((.original, nil), (.original, nil)))
    let model = AppModel(engine: FixedDXMTEngine([games]), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    model.setSelected(true, games.path, in: .dxmt, on: Sample.crossOver)
    model.setSelected(true, Sample.crossOver, in: .dxmt)
    #expect(model.runners.first { $0.path == Sample.crossOver }.flatMap { model.chosenDXMTBuild(for: $0) } == nil)
    #expect(
        model.plannedJobs() == [
            .installDXMT(build: nil, d3d12: false, runners: [], bottles: [games.path], source: Sample.crossOver)
        ])
    #expect(model.applyBlockedReason == nil)
    #expect(model.dxmtLeftOutReason?.hasPrefix("DXMT is left out: ") == true)
}

// MARK: - The bridge

/// Answers a DXMT install with one bottle's report, its switch note
/// included.
private final class BottleBridge: CuveeEngine, @unchecked Sendable {
    /// The build each install was asked for, nil for bottles alone.
    let builds = Mutex<[CuveeBackend.DxmtBuild?]>([])
    /// The CrossOver each install's bottles were to take DXMT from.
    let sources = Mutex<[String?]>([])

    init() { super.init(noHandle: NoHandle()) }

    required init(unsafeFromHandle handle: UInt64) { super.init(unsafeFromHandle: handle) }

    override func installDxmt(
        build: CuveeBackend.DxmtBuild?, runners: [RunnerCard], bottles: DxmtBottles?, d3d12: Bool,
        listener: JobListener, cancel: CancelToken
    ) throws -> DxmtJobReport {
        builds.withLock { $0.append(build) }
        sources.withLock { $0.append(bottles?.source) }
        let switchReport = FileReport(
            label: "DXMT_ENABLE_NVEXT", path: "/Bottles/Games/cxbottle.conf",
            before: .ownValues(keys: ["DXMT_ENABLE_NVEXT"]),
            after: .ownValues(keys: ["DXMT_ENABLE_NVEXT"]), outcome: .unchanged,
            note: "NVIDIA extension turned off in this bottle's settings")
        let dll = FileReport(
            label: "nvapi64.dll", path: "/Bottles/Games/drive_c/windows/system32/nvapi64.dll", before: .original,
            after: .patched, outcome: .patched)
        return DxmtJobReport(
            runners: [],
            bottles: [
                DxmtBottleResult(
                    path: "/Bottles/Games", name: "Games", outcome: .done,
                    notes: ["This Arm bottle keeps CrossOver's own DXMT."],
                    files: [switchReport, dll])
            ])
    }
}

@Test func aBottlesFileNotesComeAcrossFromADXMTJob() async throws {
    let engine = BackendEngine(engine: BottleBridge())
    let build = try #require(
        BackendEngine.listing(
            DxmtBuilds(
                releases: [
                    DxmtRelease(
                        tag: "v0.80", published: "2026-04-23T12:34:56Z", commit: nil, built: "2026-04-23T12:34:56Z",
                        prerelease: false,
                        asset: DxmtReleaseAsset(id: 7, name: "dxmt-v0.80.tar.gz", size: 1_000, sha256: nil),
                        carriesD3d12: false)
                ], commits: [], withheld: [], intelOnly: [], withheldReleases: [])
        ).builds.first)
    var notes: [JobEvent] = []
    let games = URL(filePath: "/Bottles/Games", directoryHint: .isDirectory)
    for try await event in engine.run(
        .installDXMT(
            build: build, d3d12: false, runners: [Sample.crossOver], bottles: [games], source: Sample.crossOver))
    {
        if case .notes = event { notes.append(event) }
    }
    #expect(
        notes == [
            .notes(
                target: games,
                [
                    "This Arm bottle keeps CrossOver's own DXMT.",
                    "DXMT_ENABLE_NVEXT: NVIDIA extension turned off in this bottle's settings",
                ])
        ])
}

@Test func bottlesAloneAreInstalledWithoutABuildFromTheCrossOverNamed() async throws {
    let bridge = BottleBridge()
    let engine = BackendEngine(engine: bridge)
    for try await _ in engine.run(
        .installDXMT(build: nil, d3d12: false, runners: [], bottles: [dxmtBottlePath], source: Sample.crossOverPreview))
    {}
    #expect(bridge.builds.withLock { $0 } == [nil])
    #expect(bridge.sources.withLock { $0 } == [BackendEngine.path(of: Sample.crossOverPreview)])
}

@Test func bottlesWithoutACrossOverToTakeDXMTFromReachNoEngine() async throws {
    let bridge = BottleBridge()
    let engine = BackendEngine(engine: bridge)
    await #expect(throws: EngineError.failed(BackendEngine.noDXMTSource)) {
        for try await _ in engine.run(.installDXMT(build: nil, d3d12: false, runners: [], bottles: [dxmtBottlePath])) {}
    }
    #expect(bridge.builds.withLock { $0 }.isEmpty)
}

// MARK: - The sample's DXMT bottle

@Test @MainActor func theSamplesDXMTBottleTakesDXMTsCopiesAndKeepsItsOwnSwitch() async throws {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        isSampleData: true)
    await model.refresh()
    var games = try #require(model.bottles.first { $0.path == dxmtBottlePath })
    #expect(games.dxmtFiles == .original)
    #expect(model.nvidiaExtensionNote(of: games) == AppModel.nvidiaExtensionOwn)
    #expect(model.eligibility(of: games, in: .dxmt, on: model.page(Sample.crossOverPreview)) == .available)
    #expect(!model.canRestore(bottle: games, in: .dxmt))

    model.setSelected(true, games.path, in: .dxmt, on: Sample.crossOverPreview)
    await model.apply()
    games = try #require(model.bottles.first { $0.path == dxmtBottlePath })
    #expect(games.dxmtFiles == .patched)
    #expect(model.nvidiaExtensionNote(of: games) == AppModel.nvidiaExtensionOwn)
    #expect(model.canRestore(bottle: games, in: .dxmt))

    await model.restore(games.path, in: .dxmt)
    games = try #require(model.bottles.first { $0.path == dxmtBottlePath })
    #expect(games.dxmtFiles == .original)
    #expect(model.nvidiaExtensionNote(of: games) == AppModel.nvidiaExtensionOwn)
}

@Test @MainActor func aBottleWithoutTheSwitchGetsItFromCuveeAndLosesItOnRestore() async throws {
    let plain = CuveeKit.Bottle(
        name: "DXMT", path: dxmtBottlePath, runner: .crossover, backend: .dxmt, identity: .notSet,
        mirrorParts: Sample.dxmtBottleParts(copier: nil), dxmt: .unknown)
    let (model, _) = await model(bottles: [plain])
    model.setSelected(true, dxmtBottlePath, in: .dxmt, on: Sample.crossOverPreview)
    await model.apply()
    var games = try #require(model.bottles.first)
    #expect(model.nvidiaExtensionNote(of: games) == AppModel.nvidiaExtensionAdded)
    await model.restore(dxmtBottlePath, in: .dxmt)
    games = try #require(model.bottles.first)
    #expect(!games.nvidiaExtension)
}
