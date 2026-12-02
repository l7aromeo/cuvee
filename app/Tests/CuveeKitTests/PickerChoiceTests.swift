import Foundation
import Testing

@testable import CuveeKit

// The pickers keep the user's choice and name it truthfully: Direct3D 12
// stays as chosen while DXMT is queued, a badge says what is installed and
// what is queued or chosen, and a chosen GPTK version that is no longer
// listed gives way with a line in the log.

private let signedIn = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")], signedInAt: .distantPast)

@MainActor
private func model(failing: Set<URL> = [], engine: (any PatchEngine)? = nil) -> AppModel {
    AppModel(
        engine: engine ?? PreviewEngine(scenario: .typical, stepDelay: .zero, failing: failing),
        sessionStore: MemorySessionStore(signedIn), termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
}

@MainActor
private func chooseD3D12Build(_ model: AppModel) throws {
    let build = try #require(model.dxmtRecentBuilds.first { $0.carriesD3D12 == true })
    model.chosenDXMTBuildID = build.id
    model.wantsDXMTD3D12 = true
}

// MARK: - Direct3D 12

@Test @MainActor func direct3D12StaysAsChosenWhileDXMTIsQueued() async throws {
    let model = model()
    await model.refresh()
    try chooseD3D12Build(model)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)

    await model.refresh()

    #expect(model.isSelected(Sample.crossOverPreview, in: .dxmt))
    #expect(model.installsDXMTD3D12)
}

@Test @MainActor func direct3D12FollowsTheDiskAgainWithNothingQueued() async throws {
    let model = model()
    await model.refresh()
    try chooseD3D12Build(model)

    await model.refresh()

    // CrossOver Preview's DXMT has no Direct3D 12 on the disk.
    #expect(!model.wantsDXMTD3D12)
}

@Test @MainActor func direct3D12FollowsTheDiskAgainOnceApplyLeavesNothingQueued() async throws {
    let model = model(failing: [Sample.crossOverPreview])
    await model.refresh()
    try chooseD3D12Build(model)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)

    await model.apply()

    #expect(model.selection[.dxmt, default: []].isEmpty)
    // The install failed, so the disk still has none.
    #expect(!model.wantsDXMTD3D12)
}

// MARK: - What a badge says

@Test @MainActor func theChosenVersionInstalledIsNamedAlone() async {
    let model = model()
    await model.refresh()
    #expect(model.installedVersion("v0.80", in: .dxmt, queued: false) == .chosen("v0.80"))
    #expect(model.installedVersion("v0.80", in: .dxmt, queued: false).text == "v0.80")
}

@Test @MainActor func anOlderInstalledVersionSaysTheChosenOneIsNewer() async {
    let model = model()
    await model.refresh()
    let version = model.installedVersion("v0.74", in: .dxmt, queued: false)
    #expect(version == .other(installed: "v0.74", chosen: "v0.80", order: .older, queued: false))
    #expect(version.text == "v0.74 · v0.80 is newer")
    #expect(model.installedVersion("v0.74", in: .dxmt, queued: true).text == "v0.74 → newer v0.80")
}

@Test @MainActor func aNewerInstalledVersionIsNeverCalledOlder() async throws {
    let model = model()
    await model.refresh()
    model.chosenDXMTBuildID = try #require(model.dxmtStableBuilds.first { $0.shortName == "v0.74" }).id
    let version = model.installedVersion("v0.80", in: .dxmt, queued: false)
    #expect(version == .other(installed: "v0.80", chosen: "v0.74", order: .newer, queued: false))
    #expect(version.text == "v0.80 · v0.74 is older")
    #expect(model.installedVersion("v0.80", in: .dxmt, queued: true).text == "v0.80 → older v0.74")
}

@Test @MainActor func aVersionTheListingDoesNotDateClaimsNoOrder() async {
    let model = model()
    await model.refresh()
    let version = model.installedVersion("v0.60", in: .dxmt, queued: false)
    #expect(version == .other(installed: "v0.60", chosen: "v0.80", order: nil, queued: false))
    #expect(version.text == "v0.60 · v0.80 chosen")
    #expect(model.installedVersion("v0.60", in: .dxmt, queued: true).text == "v0.60 → v0.80")
}

@Test @MainActor func gptkVersionsAreOrderedByAppleDates() async throws {
    let model = model()
    await model.refresh()
    model.chosenGPTKVersionID = try #require(model.gptkVersions.value?.first { $0.version == "3.0" }).id
    #expect(
        model.installedVersion("4.0 beta 3", in: .gptk, queued: false)
            == .other(installed: "4.0 beta 3", chosen: "3.0", order: .newer, queued: false))
}

@Test func theSameDateClaimsNoOrder() {
    let day = Date(timeIntervalSince1970: 1_800_000_000)
    #expect(AppModel.order(of: day, beside: day) == nil)
    #expect(AppModel.order(of: nil, beside: day) == nil)
    #expect(AppModel.order(of: day, beside: nil) == nil)
}

// MARK: - A chosen GPTK version no longer listed

/// The sample engine with Apple's listing scripted, one answer per call.
private actor ScriptedListing: PatchEngine {
    let inner = PreviewEngine(scenario: .typical, stepDelay: .zero)
    var listings: [[GPTKVersion]]
    init(_ listings: [[GPTKVersion]]) { self.listings = listings }

    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success(listings.count > 1 ? listings.removeFirst() : listings[0]), cookies: nil)
    }
    func listRunners() async throws -> [Runner] { try await inner.listRunners() }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    nonisolated func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { inner.run(job) }
    nonisolated func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        inner.run(job, cancellation: cancellation)
    }
}

@Test @MainActor func aChosenGPTKVersionNoLongerListedGivesWayAndSaysSo() async throws {
    let all = Sample.gptkVersions
    let model = model(engine: ScriptedListing([all, all.filter { $0.version != "3.0" }]))
    await model.refresh()
    model.chosenGPTKVersionID = try #require(all.first { $0.version == "3.0" }).id

    await model.loadGPTKVersions()

    #expect(model.chosenGPTKVersionID == nil)
    #expect(model.log.last?.text == "GPTK 3.0 is no longer listed; 4.0 beta 3 is chosen instead")
}

@Test @MainActor func aChosenGPTKVersionThatBecameTheNewestIsTheDefault() async throws {
    let all = Sample.gptkVersions
    let model = model(engine: ScriptedListing([all, Array(all.dropFirst())]))
    await model.refresh()
    model.chosenGPTKVersionID = all[1].id

    await model.loadGPTKVersions()

    #expect(model.chosenGPTKVersionID == nil)
    #expect(model.chosenGPTKVersion == all[1])
    #expect(!model.log.contains { $0.text.contains("no longer listed") })
}

@Test @MainActor func aChosenGPTKVersionStillListedStaysChosen() async throws {
    let all = Sample.gptkVersions
    let model = model(engine: ScriptedListing([all]))
    await model.refresh()
    model.chosenGPTKVersionID = all[1].id

    await model.loadGPTKVersions()

    #expect(model.chosenGPTKVersionID == all[1].id)
}
