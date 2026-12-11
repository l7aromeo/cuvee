import Foundation
import Testing

@testable import CuveeKit

// The sample engine behind `--sample`: it must behave like an engine, so the
// window shows on it what it would show on the real one.

private let steam = Sample.bottleRoot.appending(path: "Steam")
private let picked = URL(filePath: "/Volumes/Games/Bottles/Picked", directoryHint: .isDirectory)

private let signedIn = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")], signedInAt: .distantPast)

/// Like the engine's, the sample's listing never returns a bottle picked by
/// hand; inspecting it again finds it as it is now.
@Test func theSampleEngineKeepsABottlePickedByHandOutOfItsListing() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    _ = try await engine.inspectBottle(at: picked)
    #expect(try await !engine.listBottles().contains { $0.path == picked })
    #expect(try await engine.inspectBottle(at: picked).path == picked)
}

@Test @MainActor func theSampleEngineInstallsOnlyIntoTheTargetBottle() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(signedIn), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    await model.addBottle(at: picked)
    model.setSelected(true, Sample.crossOverPreview, in: .gptk)
    model.setSelected(true, steam, in: .gptk, on: Sample.crossOverPreview)
    await model.apply()
    let bottles = try await engine.listBottles()
    #expect(bottles.first { $0.path == steam }?.gptk == .installed(version: "4.0 beta 3"))
    #expect(try await engine.inspectBottle(at: picked).gptk == .absent)
}

/// Like the engine, the sample leaves a bottle named alone for GPTK as it
/// was while no CrossOver holds Cuvee's GPTK to copy from, saying why.
@Test func theSampleEngineLeavesABottleAloneWithoutCuveesGPTK() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    let job = Job.installGPTK(version: nil, session: nil, runners: [], bottles: [steam], source: Sample.crossOver)
    var events: [JobEvent] = []
    for try await event in engine.run(job) { events.append(event) }
    #expect(events.contains(.finished(target: steam, .refused("Install GPTK into CrossOver first."))))
    #expect(try await engine.listBottles().first { $0.path == steam }?.gptk == .absent)
}

/// A bottle named alone takes the version of the CrossOver it copies from,
/// with no download and no session.
@Test func theSampleEngineCopiesCuveesGPTKIntoABottleAlone() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    let install = Job.installGPTK(
        version: Sample.gptkVersions[0], session: signedIn, runners: [Sample.crossOverPreview], bottles: [])
    for try await _ in engine.run(install) {}
    var events: [JobEvent] = []
    let alone = Job.installGPTK(
        version: nil, session: nil, runners: [], bottles: [steam], source: Sample.crossOverPreview)
    for try await event in engine.run(alone) {
        events.append(event)
    }
    #expect(!events.contains { if case .progress = $0 { true } else { false } })
    #expect(events.contains(.finished(target: steam, .done)))
    let installed = Sample.gptkVersions[0].version
    #expect(try await engine.listBottles().first { $0.path == steam }?.gptk == .installed(version: installed))
}

@Test func theSampleEngineReportsItsStepsInTheLog() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    let job = Job.installDXMT(
        build: Sample.dxmtBuilds[0], d3d12: false, runners: [Sample.crossOverPreview], bottles: [])
    var events: [JobEvent] = []
    for try await event in engine.run(job) { events.append(event) }
    let steps = events.compactMap { if case .step(let text) = $0 { text } else { nil } }
    let logs = events.compactMap { if case .log(let text) = $0 { text } else { nil } }
    #expect(
        steps == [Sample.keychainStep, "Downloading DXMT v0.80", "Signing DLLs", "Updating CrossOver Preview.app"])
    #expect(logs.prefix(2) == ["Downloading DXMT v0.80", "Signing DLLs"])
    #expect(
        events.suffix(2) == [
            .finished(target: Sample.crossOverPreview, .done),
            .notes(target: Sample.crossOverPreview, [BackendEngine.nvapiPatchedNote(.rtx4090)]),
        ])
}

@Test func theSampleEngineRefusesABottleOnAYaaglJob() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    var events: [JobEvent] = []
    do {
        for try await event in engine.run(.applyWineIdentity(runner: Sample.yaagl, bottles: [steam])) {
            events.append(event)
        }
        Issue.record("a bottle was accepted for Yaagl")
    } catch let EngineError.failed(message) {
        #expect(message == "Steam cannot be part of a job on Yaagl OS, which runs its games in its own prefix")
    }
    #expect(events.isEmpty)
}

@Test func theSampleYaaglKeepsTheUsersOwnValueWhenPatchedAndLosesItsPartsOnRestore() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    func parts() async throws -> [WinePart.State] {
        try #require(try await engine.listRunners().first { $0.path == Sample.yaagl }).wineParts.map(\.state)
    }
    let own = WinePart.State.ownValues(keys: ["dxgi.customDeviceDesc"])
    #expect(try await parts() == [.patched, .patched, own, .patched])

    for try await _ in engine.run(.applyWineIdentity(runner: Sample.yaagl, bottles: [])) {}
    #expect(try await parts() == [.patched, .patched, own, .patched])

    for try await _ in engine.run(.restoreWineIdentity(runner: Sample.yaagl, bottles: [])) {}
    #expect(try await parts() == [.original, .original, .original, .original])
}
