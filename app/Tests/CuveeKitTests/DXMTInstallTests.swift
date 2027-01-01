import CuveeBackend
import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// DXMT's install and restore through the bridge, over a stand-in engine that
// records what it is asked and answers with made-up reports: nothing is
// downloaded and no runner is written to.

/// What the stand-in engine was asked for an install.
private struct InstallCall: Sendable {
    var build: CuveeBackend.DxmtBuild?
    var runners: [String]
    /// The card asked of each runner, in the same order.
    var cards: [CuveeBackend.Card]
    var bottles: [String]
    var d3d12: Bool
    var cancelledAtStart: Bool
}

/// An engine with nothing behind it that answers DXMT's install and
/// restore. Any other call would reach for a Rust engine that is not there.
private final class InstallBridge: CuveeEngine, @unchecked Sendable {
    private let outcome: TargetOutcome
    private let notes: [String]
    private let failure: CuveeBackend.EngineError?
    let installs = Mutex<[InstallCall]>([])
    let restores = Mutex<[(runners: [String], bottles: [String])]>([])

    init(outcome: TargetOutcome = .done, notes: [String] = [], failure: CuveeBackend.EngineError? = nil) {
        self.outcome = outcome
        self.notes = notes
        self.failure = failure
        super.init(noHandle: NoHandle())
    }

    required init(unsafeFromHandle handle: UInt64) {
        outcome = .done
        notes = []
        failure = nil
        super.init(unsafeFromHandle: handle)
    }

    override func installDxmt(
        build: CuveeBackend.DxmtBuild?, runners: [RunnerCard], bottles: DxmtBottles?, d3d12: Bool,
        listener: JobListener, cancel: CancelToken
    ) throws -> DxmtJobReport {
        installs.withLock {
            $0.append(
                InstallCall(
                    build: build, runners: runners.map(\.runner), cards: runners.map(\.card),
                    bottles: bottles?.bottles ?? [], d3d12: d3d12,
                    cancelledAtStart: cancel.isCancelled()))
        }
        return try answer(runners.map(\.runner), listener)
    }

    override func restoreDxmt(runners: [String], bottles: [String], listener: JobListener) throws -> DxmtJobReport {
        restores.withLock { $0.append((runners, bottles)) }
        return try answer(runners, listener)
    }

    private func answer(_ runners: [String], _ listener: JobListener) throws -> DxmtJobReport {
        if let failure { throw failure }
        for runner in runners { listener.targetFinished(path: runner, outcome: outcome) }
        return DxmtJobReport(
            runners: runners.map { path in
                DxmtRunnerResult(
                    path: path, name: "Made-up", kind: .crossOver, outcome: outcome, notes: notes,
                    view: view(source: .vendor))
            }, bottles: [])
    }
}

private func view(
    source: DxmtSource, nvapi: NvapiIdentity = .patched(card: .rtx4090), d3d12: Bool = false, originalKept: Bool = true,
    arm64: DxmtArmView? = nil
) -> DxmtView {
    DxmtView(
        dir: "/Apps/CrossOver.app/lib/dxmt", source: source, nvapi: nvapi, d3d12: d3d12, originalKept: originalKept,
        arm64: arm64, dlls: [])
}

private let crossOver = URL(filePath: "/Apps/CrossOver.app", directoryHint: .isDirectory)

/// A build as the engine listed it, carrying the engine's record.
private func listed() throws -> DXMTBuild {
    let release = DxmtRelease(
        tag: "v0.80", published: "2026-04-23T12:34:56Z", commit: nil, built: "2026-04-23T12:34:56Z", prerelease: false,
        asset: DxmtReleaseAsset(id: 7, name: "dxmt-v0.80.tar.gz", size: 1_000, sha256: nil), carriesD3d12: true)
    return try #require(
        BackendEngine.listing(
            DxmtBuilds(releases: [release], commits: [], withheld: [], intelOnly: [], withheldReleases: [])
        ).builds
            .first)
}

private func drain(
    _ stream: AsyncThrowingStream<JobEvent, any Error>
) async -> (events: [JobEvent], error: (any Error)?) {
    var events: [JobEvent] = []
    do {
        for try await event in stream { events.append(event) }
        return (events, nil)
    } catch {
        return (events, error)
    }
}

// MARK: - Install

@Test func anInstallHandsBackTheListedRecordUnchanged() async throws {
    let bridge = InstallBridge(notes: ["Its NVAPI now tells the RTX 5090."])
    let build = try listed()
    let job = Job.installDXMT(build: build, d3d12: true, runners: [crossOver], bottles: [])
    let (events, error) = await drain(BackendEngine(engine: bridge).run(job))

    #expect(error == nil)
    let call = try #require(bridge.installs.withLock { $0.first })
    #expect(call.build == build.record)
    #expect(call.runners == ["/Apps/CrossOver.app"])
    #expect(call.cards == [.rtx4090])
    #expect(call.bottles.isEmpty)
    #expect(call.d3d12)
    #expect(!call.cancelledAtStart)
    #expect(
        events == [
            .finished(target: crossOver, .done), .notes(target: crossOver, ["Its NVAPI now tells the RTX 5090."]),
        ])
}

@Test func anInstallAsksEachRunnerForItsPickedCard() async throws {
    let bridge = InstallBridge()
    let other = URL(filePath: "/Apps/CrossOver Preview.app", directoryHint: .isDirectory)
    _ = await drain(
        BackendEngine(engine: bridge).run(
            .installDXMT(
                build: try listed(), d3d12: false, runners: [crossOver, other], bottles: [],
                cards: [other: .rtx5090])))
    let call = try #require(bridge.installs.withLock { $0.first })
    #expect(call.runners == ["/Apps/CrossOver.app", "/Apps/CrossOver Preview.app"])
    #expect(call.cards == [.rtx4090, .rtx5090])
}

@Test func anInstallWithoutDirect3D12SaysSo() async throws {
    let bridge = InstallBridge()
    _ = await drain(
        BackendEngine(engine: bridge).run(
            .installDXMT(build: try listed(), d3d12: false, runners: [crossOver], bottles: [])))
    #expect(bridge.installs.withLock { $0.first?.d3d12 } == false)
}

@Test func aReportWithoutNotesSendsNone() async throws {
    let (events, _) = await drain(
        BackendEngine(engine: InstallBridge()).run(
            .installDXMT(build: try listed(), d3d12: false, runners: [crossOver], bottles: [])))
    #expect(events == [.finished(target: crossOver, .done)])
}

@Test func aBuildTheEngineDidNotListIsRefusedBeforeTheEngine() async {
    let bridge = InstallBridge()
    let sample = DXMTBuild(source: .release(tag: "v0.80"), date: .distantPast, subject: "DXMT v0.80", carriesD3D12: nil)
    let (events, error) = await drain(
        BackendEngine(engine: bridge).run(.installDXMT(build: sample, d3d12: false, runners: [crossOver], bottles: [])))
    #expect(events.isEmpty)
    #expect(
        error as? CuveeKit.EngineError
            == .failed("DXMT v0.80 was not listed by the engine. List DXMT's builds again."))
    #expect(bridge.installs.withLock { $0.isEmpty })
}

@Test func cancellingTheJobReachesTheEnginesToken() async throws {
    let bridge = InstallBridge()
    let cancellation = Cancellation()
    cancellation.cancel()
    _ = await drain(
        BackendEngine(engine: bridge).run(
            .installDXMT(build: try listed(), d3d12: false, runners: [crossOver], bottles: []),
            cancellation: cancellation))
    #expect(bridge.installs.withLock { $0.first?.cancelledAtStart } == true)
}

@Test func theEnginesRefusalKeepsItsSentence() async throws {
    let sentence = "DXMT cannot go into bottles yet. Pick runners only."
    let (_, error) = await drain(
        BackendEngine(engine: InstallBridge(failure: .Failed(message: sentence))).run(
            .installDXMT(build: try listed(), d3d12: false, runners: [crossOver], bottles: [])))
    #expect(error as? CuveeKit.EngineError == .failed(sentence))
}

// MARK: - Restore

@Test func aRestoreNamesTheRunnersAndPassesTheEnginesOutcome() async {
    let way = "An earlier tool's DXMT was replaced and not kept. Reinstall CrossOver to get its own back."
    let bridge = InstallBridge(outcome: .refused(reason: way))
    let (events, error) = await drain(
        BackendEngine(engine: bridge).run(.restoreDXMT(runners: [crossOver], bottles: [])))
    #expect(error == nil)
    #expect(bridge.restores.withLock { $0.map(\.runners) } == [["/Apps/CrossOver.app"]])
    #expect(bridge.restores.withLock { $0.map(\.bottles) } == [[]])
    #expect(events == [.finished(target: crossOver, .refused(way))])
}

@Test func aRestoreSendsTheEnginesNotes() async {
    let note = "The vendor's DXMT is back."
    let (events, _) = await drain(
        BackendEngine(engine: InstallBridge(notes: [note])).run(.restoreDXMT(runners: [crossOver], bottles: [])))
    #expect(events == [.finished(target: crossOver, .done), .notes(target: crossOver, [note])])
}

// MARK: - What the folder holds

@Test(arguments: [
    (DxmtSource.vendor, ComponentState.stock(version: nil)),
    (.cuvee(build: "v0.80"), .installed(version: "v0.80")),
    (.earlierTool, .present(version: nil)),
    (.unrecognised(why: "an unknown d3d11.dll"), .unsupported(reason: "an unknown d3d11.dll")),
    (.missing, .absent),
])
func aDXMTFolderReadsAsItsSource(_ source: DxmtSource, _ state: ComponentState) {
    #expect(BackendEngine.dxmt(.success(view(source: source))) == state)
}

@Test func aRunnerWithoutADXMTFolderHasNone() {
    #expect(BackendEngine.dxmt(nil) == .absent)
}

@Test func aFolderTheEngineCouldNotReadSaysWhy() {
    #expect(
        BackendEngine.dxmt(.failure(.failed("could not read lib/dxmt")))
            == .unsupported(reason: "could not read lib/dxmt"))
}

@Test func anNVAPIThatNamesNoCardSaysSoAndTellsNoCard() {
    let noCard = view(source: .vendor, nvapi: .noCard)
    #expect(
        BackendEngine.dxmtNotes(noCard, kind: .crossover) == ["Its NVAPI names no card, so games take it from DXGI."])
    #expect(BackendEngine.nvapiCard(noCard) == nil)
}

@Test func anNVAPIWhoseEveryPlaceHoldsDXMTsBytesSaysItOnce() {
    // The engine's reason restates the note, so the note says it once.
    let shipped = view(source: .vendor, nvapi: .asShipped(why: "it answers as DXMT ships it"))
    #expect(BackendEngine.dxmtNotes(shipped, kind: .crossover) == ["Its NVAPI is as DXMT ships it."])
    #expect(BackendEngine.nvapiAsShippedWhy == "it answers as DXMT ships it")
}

@Test func theNotesSayWhatTheFolderHolds() {
    #expect(BackendEngine.dxmtNotes(view(source: .vendor), kind: .crossover) == ["Its NVAPI tells the RTX 4090."])
    #expect(
        BackendEngine.dxmtNotes(view(source: .vendor, nvapi: .patched(card: .rtx4080)), kind: .crossover)
            == ["Its NVAPI tells the RTX 4080."])
    #expect(
        BackendEngine.dxmtNotes(
            view(source: .vendor, nvapi: .asShipped(why: "Yaagl keeps DXMT's own"), d3d12: true), kind: .crossover)
            == ["Its NVAPI is as DXMT ships it: Yaagl keeps DXMT's own", "Direct3D 12 is installed."])
    #expect(
        BackendEngine.dxmtNotes(view(source: .earlierTool), kind: .crossover).last
            == "Built and signed by an earlier tool. Installing replaces it and keeps nothing to restore.")
    #expect(
        BackendEngine.dxmtNotes(view(source: .cuvee(build: "v0.80"), originalKept: false), kind: .crossover).last
            == "The vendor's DXMT was not kept, because another tool had replaced it first, so Restore cannot "
            + "put it back. Reinstalling CrossOver brings its own DXMT back.")
    #expect(
        BackendEngine.dxmtNotes(view(source: .cuvee(build: "v0.80"), originalKept: false), kind: .yaagl).last?
            .hasSuffix("Yaagl's launcher downloads its own DXMT again when the version it stored differs.") == true)
    // Kept, or not Cuvee's: nothing to warn of.
    #expect(BackendEngine.dxmtNotes(view(source: .cuvee(build: "v0.80")), kind: .crossover).count == 1)
    #expect(BackendEngine.dxmtNotes(view(source: .vendor, originalKept: false), kind: .crossover).count == 1)
}

/// A CrossOver running Arm bottles: its NVAPI note covers both when they
/// tell alike, else names Arm bottles'; Arm bottles kept on CrossOver's own
/// DXMT are a state with its way forward; a runner without Arm bottles
/// says nothing of them.
@Test func theNotesSayWhatArmBottlesGet() {
    func notes(_ arm: DxmtArmView, d3d12: Bool = false, armBottles: Bool = true) -> [String] {
        BackendEngine.dxmtNotes(
            view(source: .cuvee(build: "v0.81"), nvapi: .patched(card: .rtx5090), d3d12: d3d12, arm64: arm),
            kind: .crossover, armBottles: armBottles)
    }
    let alike = DxmtArmView(nvapi: .patched(card: .rtx5090), d3d12: false, crossoverSOwn: false)
    #expect(notes(alike) == ["Its NVAPI tells the RTX 5090, for Intel and Arm bottles."])
    #expect(notes(alike, armBottles: false) == ["Its NVAPI tells the RTX 5090."])
    let other = DxmtArmView(nvapi: .asShipped(why: "its branch is found 1 times"), d3d12: true, crossoverSOwn: false)
    #expect(
        notes(other, d3d12: true) == [
            "Its NVAPI tells the RTX 5090.",
            "For Arm bottles: Its NVAPI is as DXMT ships it: its branch is found 1 times",
            "Direct3D 12 is installed for Intel and Arm bottles.",
        ])
    #expect(notes(other).last == "Direct3D 12 is installed for Arm bottles.")
    let kept = DxmtArmView(nvapi: .patched(card: .rtx4090), d3d12: true, crossoverSOwn: true)
    #expect(
        notes(kept, d3d12: true) == [
            "Its NVAPI tells the RTX 5090.",
            "Arm bottles keep CrossOver's own DXMT, since this build has no Arm files. "
                + "Installing a DXMT build with Arm files gives them Cuvee's.",
            "Direct3D 12 is installed.",
        ])
}

@Test func restoreCanPutBackTheRunnersOwnDXMTUnlessAnEarlierToolsWasReplaced() {
    #expect(BackendEngine.dxmtRestorable(view(source: .vendor, originalKept: false)))
    #expect(BackendEngine.dxmtRestorable(view(source: .cuvee(build: "v0.80"))))
    #expect(!BackendEngine.dxmtRestorable(view(source: .cuvee(build: "v0.80"), originalKept: false)))
    #expect(!BackendEngine.dxmtRestorable(view(source: .earlierTool)))
}

// MARK: - The model

/// Answers each job by finishing each target and then sending the next of
/// its notes, if any.
private final class NotingEngine: PatchEngine {
    private let notes: Mutex<[[String]]>

    init(_ notes: [[String]]) {
        self.notes = Mutex(notes)
    }

    func listRunners() async throws -> [CuveeKit.Runner] {
        [
            CuveeKit.Runner(
                kind: .crossover, name: "CrossOver", path: crossOver, version: nil, wine: .original,
                dxmt: .installed(version: "v0.72"))
        ]
    }
    func inspectRunner(at url: URL) async throws -> CuveeKit.Runner { throw CuveeKit.EngineError.notImplemented("") }
    func listBottles() async throws -> [CuveeKit.Bottle] { [] }
    func inspectBottle(at url: URL) async throws -> CuveeKit.Bottle { throw CuveeKit.EngineError.notImplemented("") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        let notes = self.notes.withLock { $0.isEmpty ? [] : $0.removeFirst() }
        return AsyncThrowingStream { continuation in
            for target in job.targets {
                continuation.yield(.finished(target: target, .done))
                if !notes.isEmpty { continuation.yield(.notes(target: target, notes)) }
            }
            continuation.finish()
        }
    }
}

@Test @MainActor func aRowKeepsTheEnginesNotesUntilItsNextRun() async {
    let note = "Direct3D 12 was not put in: Yaagl's Wine has no place for it."
    let model = AppModel(engine: NotingEngine([[note]]), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await model.putBack(crossOver, in: .dxmt)
    #expect(model.resultNotes[ResultKey(.dxmt, crossOver)] == [note])
    // The other sections' rows hear nothing of it.
    #expect(model.resultNotes[ResultKey(.wine, crossOver)] == nil)
}

@Test @MainActor func aNewRunOfTheRowForgetsItsLastNotes() async {
    let model = AppModel(
        engine: NotingEngine([["First run."], []]), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    await model.putBack(crossOver, in: .dxmt)
    #expect(model.resultNotes[ResultKey(.dxmt, crossOver)] == ["First run."])
    await model.putBack(crossOver, in: .dxmt)
    #expect(model.resultNotes[ResultKey(.dxmt, crossOver)] == nil)
}

@Test @MainActor func aTickedDXMTBottleGoesWithTheRunnersInOneJob() async throws {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        isSampleData: true)
    await model.refresh()
    let bottle = try #require(model.bottles.first { $0.name == "DXMT" })
    model.setSelected(true, bottle.path, in: .dxmt, on: Sample.crossOverPreview)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    guard case .installDXMT(let build, _, let runners, let bottles, _, _) = model.plannedJobs().first else {
        Issue.record("a ticked DXMT runner must plan a DXMT job")
        return
    }
    #expect(build != nil)
    #expect(runners == [Sample.crossOverPreview])
    #expect(bottles == [bottle.path])
}
