import CuveeBackend
import Foundation
import Testing

@testable import CuveeKit

// What the engine notes beside a row's outcome reaches the row: a GPU
// identity patch redone from the installed file, and an installed DXMT's
// NVAPI and Direct3D 12.

/// A bridge whose GPU identity jobs answer with a report carrying notes on
/// some of its files; nothing else is called.
private final class IdentityBridge: CuveeEngine, @unchecked Sendable {
    private let wineNotes: [String?]
    private let gptkNotes: [String?]

    init(wine: [String?], gptk: [String?] = []) {
        wineNotes = wine
        gptkNotes = gptk
        super.init(noHandle: NoHandle())
    }

    required init(unsafeFromHandle handle: UInt64) {
        wineNotes = []
        gptkNotes = []
        super.init(unsafeFromHandle: handle)
    }

    override func applyIdentity(
        runner: String, bottles: [String], card: CuveeBackend.Card, listener: JobListener
    ) throws -> JobReport {
        answer(runner, listener)
    }

    override func restoreIdentity(runner: String, bottles: [String], listener: JobListener) throws -> JobReport {
        answer(runner, listener)
    }

    private func answer(_ runner: String, _ listener: JobListener) -> JobReport {
        listener.targetFinished(path: runner, outcome: .done)
        let labels = ["winemac.so", "win32u.so", "D3DMetal"]
        func files(_ notes: [String?], from first: Int) -> [FileReport] {
            notes.enumerated().map { index, note in
                FileReport(
                    label: labels[first + index], path: "\(runner)/\(labels[first + index])", before: .patched,
                    after: .patched, outcome: .patched, note: note)
            }
        }
        return JobReport(
            runner: RunnerResult(
                path: runner, name: "Made-up", outcome: .done,
                wine: PatchReport(files: files(wineNotes, from: 0), summary: .patched),
                gptk: gptkNotes.isEmpty
                    ? []
                    : [
                        GptkResult(
                            dir: "\(runner)/lib/apple_gptk",
                            report: PatchReport(files: files(gptkNotes, from: 2), summary: .patched))
                    ]),
            bottles: [])
    }
}

/// A bridge whose GPTK jobs answer with a bottle whose nvapi64.dll was
/// written again with nothing different, as the engine notes it; nothing
/// else is called.
private final class GPTKBridge: CuveeEngine, @unchecked Sendable {
    init() { super.init(noHandle: NoHandle()) }

    required init(unsafeFromHandle handle: UInt64) { super.init(unsafeFromHandle: handle) }

    override func installGptk(
        apps: [RunnerCard], bottles: GptkBottles?, release: GptkRelease, jar: CookieJar, listener: JobListener,
        cancel: CancelToken
    ) throws -> GptkJobReport {
        answer(bottles?.bottles ?? [], listener)
    }

    override func restoreGptk(apps: [String], bottles: [String], listener: JobListener) throws -> GptkJobReport {
        answer(bottles, listener)
    }

    private func answer(_ bottles: [String], _ listener: JobListener) -> GptkJobReport {
        GptkJobReport(
            installs: [],
            bottles: bottles.map { bottle in
                listener.targetFinished(path: bottle, outcome: .unchanged)
                return GptkBottleResult(
                    path: bottle, name: "Games", outcome: .unchanged,
                    files: [
                        FileReport(
                            label: "nvapi64.dll", path: "\(bottle)/drive_c/windows/system32/nvapi64.dll",
                            before: .patched, after: .patched, outcome: .unchanged, note: writtenAgain)
                    ])
            })
    }
}

private let crossOver = URL(filePath: "/Apps/CrossOver.app", directoryHint: .isDirectory)
private let gamesBottle = URL(filePath: "/Bottles/Games", directoryHint: .isDirectory)
private let writtenAgain = "Written again from scratch; nothing differs."
private let redone = "Redone from the installed file."

private func drain(_ stream: AsyncThrowingStream<JobEvent, any Error>) async -> [JobEvent] {
    var events: [JobEvent] = []
    do {
        for try await event in stream { events.append(event) }
    } catch {}
    return events
}

// MARK: - GPU identity

@Test func aRedoneFileIsNotedAfterTheRunnersOutcomeWithItsName() async {
    let bridge = IdentityBridge(wine: [redone, nil], gptk: [redone])
    let events = await drain(BackendEngine(engine: bridge).run(.applyWineIdentity(runner: crossOver, bottles: [])))
    #expect(
        events.suffix(2) == [
            .finished(target: crossOver, .done),
            .notes(target: crossOver, ["winemac.so: \(redone)", "D3DMetal: \(redone)"]),
        ])
}

@Test func anIdentityJobWithoutNotesSendsNone() async {
    let events = await drain(
        BackendEngine(engine: IdentityBridge(wine: [nil, nil])).run(.applyWineIdentity(runner: crossOver, bottles: [])))
    #expect(!events.contains { if case .notes = $0 { true } else { false } })
}

@Test func aRestoredIdentitySendsItsNotesToo() async {
    let events = await drain(
        BackendEngine(engine: IdentityBridge(wine: [redone])).run(.restoreWineIdentity(runner: crossOver, bottles: [])))
    #expect(events.last == .notes(target: crossOver, ["winemac.so: \(redone)"]))
}

// MARK: - GPTK in bottles

@Test func aBottleDLLWrittenAgainIsNotedAfterTheBottlesOutcome() async throws {
    let version = BackendEngine.version(
        GptkRelease(
            name: "Evaluation environment for Windows games 4.0 beta 3", version: "4.0 beta 3",
            date: ListingDate(year: 2026, month: 10, day: 7, hour: 18, minute: 5),
            remotePath: "/Developer_Tools/made_up/made_up.dmg"))
    let session = AppleSession(
        cookies: [SessionCookie(name: "myacinfo", value: "made-up-session", domain: ".apple.com")],
        signedInAt: .now)
    let job = Job.installGPTK(
        version: version, session: session, runners: [], bottles: [gamesBottle], source: Sample.crossOver)
    let events = await drain(BackendEngine(engine: GPTKBridge()).run(job))
    // The session's cookies go back last, after the report.
    #expect(
        events.filter { if case .cookies = $0 { false } else { true } }.suffix(2) == [
            .finished(target: gamesBottle, .unchanged),
            .notes(target: gamesBottle, ["nvapi64.dll: \(writtenAgain)"]),
        ])
}

@Test func aBottleRestoredSendsItsNotesToo() async {
    let events = await drain(
        BackendEngine(engine: GPTKBridge()).run(.restoreGPTK(runners: [], bottles: [gamesBottle])))
    #expect(events.last == .notes(target: gamesBottle, ["nvapi64.dll: \(writtenAgain)"]))
}

// MARK: - The sample says the same

@MainActor private func loaded(_ scenario: PreviewEngine.Scenario) async -> AppModel {
    let model = AppModel(
        engine: PreviewEngine(scenario: scenario, stepDelay: .zero), sessionStore: MemorySessionStore(),
        termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
    await model.refresh()
    return model
}

@Test @MainActor func aWinePatchedAgainForItsCardInTheSampleIsUnchangedAndSaysItWasWrittenAgain() async {
    // Yaagl OS already reports the RTX 4090, the card it is applied with.
    let model = await loaded(.typical)
    model.setSelected(true, Sample.yaagl, in: .wine)
    await model.apply()
    #expect(model.results[ResultKey(.wine, Sample.yaagl)] == .unchanged)
    #expect(
        model.resultNotes[ResultKey(.wine, Sample.yaagl)]
            == ["winemac.so: \(Sample.redone)", "win32u.so: \(Sample.redone)"])
    #expect(model.log.contains { $0.text == "Yaagl OS: unchanged" })
}

@Test @MainActor func aWinePatchedAgainForAnotherCardInTheSampleIsDoneWithoutNotes() async {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        termsStore: MemoryTermsStore(accepted: true), cardStore: MemoryCardStore([Sample.yaagl: .rtx5090]),
        isSampleData: true)
    await model.refresh()
    model.setSelected(true, Sample.yaagl, in: .wine)
    await model.apply()
    #expect(model.results[ResultKey(.wine, Sample.yaagl)] == .done)
    #expect(model.resultNotes[ResultKey(.wine, Sample.yaagl)] == nil)
}

@Test @MainActor func aWinePatchedForTheFirstTimeInTheSampleHasNoNotes() async {
    // Yaagl ZZZ OS's libraries are as Yaagl ships them.
    let model = await loaded(.typical)
    model.setSelected(true, Sample.yaaglZZZ, in: .wine)
    await model.apply()
    #expect(model.results[ResultKey(.wine, Sample.yaaglZZZ)] == .done)
    #expect(model.resultNotes[ResultKey(.wine, Sample.yaaglZZZ)] == nil)
}

@Test(arguments: [false, true])
@MainActor func aDXMTInstalledInTheSampleTellsOfItsNVAPIAndDirect3D12(_ d3d12: Bool) async throws {
    let model = await loaded(.typical)
    await model.loadDXMTBuilds()
    // A recent build of main that carries Direct3D 12, so the switch counts.
    let build = try #require(model.dxmtRecentBuilds.first { $0.carriesD3D12 == true })
    model.dxmtPicks[Sample.crossOverPreview] = build.id
    model.d3d12Choices[Sample.crossOverPreview] = d3d12
    #expect(
        model.installsDXMTD3D12(for: try #require(model.runners.first { $0.path == Sample.crossOverPreview })) == d3d12)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    await model.apply()
    // Installed with the card the runner reports: unpicked, the RTX 5090
    // its Wine holds from the earlier scripts.
    let notes = [BackendEngine.nvapiPatchedNote(.rtx5090)] + (d3d12 ? [BackendEngine.d3d12InstalledNote] : [])
    #expect(model.resultNotes[ResultKey(.dxmt, Sample.crossOverPreview)] == notes)
    let runner = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    #expect(runner.dxmtNotes == notes)
}

@Test @MainActor func aDXMTRestoredInTheSampleHasNoNotesLeft() async throws {
    let model = await loaded(.typical)
    await model.loadDXMTBuilds()
    model.chooseDXMTD3D12Build(for: try #require(model.runners.first { $0.path == Sample.crossOverPreview }))
    #expect(model.isSelected(Sample.crossOverPreview, in: .dxmt))
    await model.apply()
    #expect(try #require(model.runners.first { $0.path == Sample.crossOverPreview }).dxmtHasD3D12)
    await model.restore(Sample.crossOverPreview, in: .dxmt)
    let runner = try #require(model.runners.first { $0.path == Sample.crossOverPreview })
    #expect(runner.dxmtNotes.isEmpty)
    #expect(!runner.dxmtHasD3D12)
    #expect(model.resultNotes[ResultKey(.dxmt, Sample.crossOverPreview)] == nil)
}
