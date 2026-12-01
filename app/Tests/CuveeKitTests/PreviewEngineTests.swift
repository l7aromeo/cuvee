import Foundation
import Testing

@testable import CuveeKit

// The sample engine behind `--sample`: it must behave like an engine, so the
// window shows on it what it would show on the real one.

private let steam = Sample.bottleRoot.appending(path: "Steam")
private let picked = URL(filePath: "/Volumes/Games/Bottles/Picked", directoryHint: .isDirectory)

private let signedIn = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")], signedInAt: .distantPast)

@Test func theSampleEngineKeepsABottlePickedByHand() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    _ = try await engine.inspectBottle(at: picked)
    #expect(try await engine.listBottles().contains { $0.path == picked })
}

@Test @MainActor func theSampleEngineInstallsOnlyIntoTheTargetBottle() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(signedIn), isSampleData: true)
    await model.refresh()
    await model.addBottle(at: picked)
    model.setSelected(true, steam, in: .gptk)
    await model.apply()
    let bottles = try await engine.listBottles()
    #expect(bottles.first { $0.path == steam }?.gptk == .installed(version: "4.0 beta 3"))
    #expect(bottles.first { $0.path == picked }?.gptk == .absent)
}

@Test func theSampleEngineReportsItsStepsInTheLog() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    let job = Job.installDXMT(
        build: Sample.dxmtBuilds[0], d3d12: false, runners: [Sample.crossOverPreview], bottles: [])
    var events: [JobEvent] = []
    for try await event in engine.run(job) { events.append(event) }
    let steps = events.compactMap { if case .step(let text) = $0 { text } else { nil } }
    let logs = events.compactMap { if case .log(let text) = $0 { text } else { nil } }
    #expect(steps == ["Downloading DXMT v0.80", "Signing DLLs", "Updating CrossOver Preview.app"])
    #expect(logs.prefix(2) == ["Downloading DXMT v0.80", "Signing DLLs"])
    #expect(events.last == .finished(target: Sample.crossOverPreview, .done))
}
