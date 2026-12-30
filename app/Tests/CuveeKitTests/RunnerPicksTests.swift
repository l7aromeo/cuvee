import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// Each runner's own GPTK version and DXMT build: where its picker starts,
// how its picks become jobs, which job its bottles go with, and what
// happens to its picks when it is no longer found.

private let session = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "made-up", domain: ".apple.com")], signedInAt: .distantPast)

private let preview = Sample.crossOverPreview
private let crossOver = Sample.crossOver

/// The sample engine with its runners changed, reordered or hidden as the
/// test sets them.
private final class Shaped: PatchEngine {
    let inner: PreviewEngine
    let change: @Sendable (inout Runner) -> Void
    let reversed: Bool
    let gptk: [GPTKVersion]?
    let hidden = Mutex<Set<URL>>([])

    init(
        _ scenario: PreviewEngine.Scenario, reversed: Bool = false, gptk: [GPTKVersion]? = nil,
        change: @escaping @Sendable (inout Runner) -> Void = { _ in }
    ) {
        inner = PreviewEngine(scenario: scenario, stepDelay: .zero)
        self.reversed = reversed
        self.gptk = gptk
        self.change = change
    }

    func listRunners() async throws -> [Runner] {
        let hidden = hidden.withLock { $0 }
        let runners = try await inner.listRunners().filter { !hidden.contains($0.path) }.map { runner in
            var changed = runner
            change(&changed)
            return changed
        }
        return reversed ? runners.reversed() : runners
    }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        if let gptk { return AppleReply(.success(gptk), cookies: nil) }
        return await inner.listGPTKVersions(session: session)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { inner.run(job) }
}

@MainActor
private func loaded(_ engine: Shaped) async -> AppModel {
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(session), isSampleData: true)
    await model.refresh()
    return model
}

@MainActor
private func runner(_ model: AppModel, _ path: URL) throws -> Runner {
    try #require(model.runners.first { $0.path == path })
}

@MainActor
private func bottle(_ model: AppModel, _ name: String) throws -> URL {
    try #require(model.bottles.first { $0.name == name }).path
}

/// A made-up GPTK version as the engine lists one, dated `day` days in.
private func gptk(_ version: String, _ day: Int) -> GPTKVersion {
    GPTKVersion(
        id: "/Developer_Tools/made-up/\(version).dmg", version: version, name: "Made-up toolkit \(version)",
        published: Date(timeIntervalSince1970: Double(day) * 86_400))
}

private func build(_ shortName: String) throws -> DXMTBuild {
    try #require(Sample.dxmtBuilds.first { $0.shortName == shortName })
}

/// What a planned install puts where, without the cards.
private struct Install: Equatable {
    let version: String?
    var d3d12 = false
    let runners: [URL]
    let bottles: [URL]
}

private func installs(_ jobs: [Job]) -> [Install] {
    jobs.compactMap { job in
        switch job {
        case .installGPTK(let version, _, let runners, let bottles, _, _):
            Install(version: version?.version, runners: runners, bottles: bottles)
        case .installDXMT(let build, let d3d12, let runners, let bottles, _, _):
            Install(version: build?.shortName, d3d12: d3d12, runners: runners, bottles: bottles)
        default: nil
        }
    }
}

// MARK: - Where the GPTK picker starts and what it lists

@Test @MainActor func theGPTKPickerStartsOnApplesNewestBesideTheVersionCuveeInstalled() async throws {
    let model = await loaded(
        Shaped(.typical) { if $0.path == preview { $0.gptk = .installed(version: "4.0 beta 2") } })
    let page = try runner(model, preview)
    #expect(model.chosenGPTKVersion(for: page) == Sample.gptkVersions[0])
    #expect(model.gptkPickerChoice(of: page) == nil)
    #expect(
        model.badgeText(of: page.gptk, in: .gptk, of: preview, queued: false) == "4.0 beta 2 · 4.0 beta 3 is newer")
    // The default is no pick: nothing is queued.
    #expect(model.tickedCount == 0)
}

/// Apple takes betas off its list, so a version is ordered by its numbers,
/// listed or not. One written another way says nothing.
@Test(arguments: [
    ("4.0 beta 1", "4.0 beta 1 · 4.0 beta 3 is newer"), ("4.0 beta 4", "4.0 beta 4 · 4.0 beta 3 is older"),
    ("4.0", "4.0 · 4.0 beta 3 is older"), ("4.0b1", "4.0b1 · 4.0 beta 3 chosen"),
])
@MainActor func aGPTKAppleDoesNotListIsOlderOrNewerByItsNumbers(_ installed: String, _ says: String) async throws {
    let model = await loaded(
        Shaped(.typical) { if $0.path == preview { $0.gptk = .installed(version: installed) } })
    #expect(try model.badgeText(of: runner(model, preview).gptk, in: .gptk, of: preview, queued: false) == says)
}

@Test @MainActor func theGPTKPickerStartsOnTheNewestEvenWhenItIsABeta() async throws {
    let listed = [gptk("4.0 beta 3", 30), gptk("3.1", 20), gptk("3.0", 10)]
    let model = await loaded(Shaped(.typical, gptk: listed))
    #expect(model.defaultGPTKVersion == listed[0])
    #expect(model.chosenGPTKVersion(for: try runner(model, preview)) == listed[0])
}

@Test @MainActor func crossOversOwnD3DMetalLeavesTheGPTKPickerOnTheNewest() async throws {
    let model = await loaded(Shaped(.typical) { if $0.path == preview { $0.gptk = .stock(version: "3.0") } })
    let page = try runner(model, preview)
    #expect(model.chosenGPTKVersion(for: page) == Sample.gptkVersions[0])
    #expect(model.badgeText(of: page.gptk, in: .gptk, of: preview, queued: false) == "Shipped 3.0")
}

@Test @MainActor func theGPTKPickerListsAtMostFiveVersionsNewestFirst() async throws {
    let listed = [
        gptk("4.1", 70), gptk("4.0", 60), gptk("4.0 beta 3", 50), gptk("4.0 beta 2", 40), gptk("3.2", 30),
        gptk("3.1", 20), gptk("3.0", 10),
    ]
    let model = await loaded(Shaped(.typical, gptk: listed))
    #expect(model.gptkPickerVersions == Array(listed.prefix(5)))
}

@Test @MainActor func theGPTKPickerListsEveryVersionWhenAppleListsFewer() async throws {
    let listed = [gptk("4.0 beta 3", 30), gptk("3.0", 10)]
    let model = await loaded(Shaped(.typical, gptk: listed))
    #expect(model.gptkPickerVersions == listed)
}

@Test @MainActor func theGPTKPickerListsNothingBelowThree() async throws {
    let listed = [gptk("4.0 beta 3", 30), gptk("3.0", 20), gptk("2.1", 10)]
    let model = await loaded(Shaped(.typical, gptk: listed))
    #expect(model.gptkPickerVersions == [listed[0], listed[1]])
}

@Test @MainActor func aBetaOfThreeIsListedAndOnlyThenAreTheFiveCounted() async throws {
    // 2.x does not use up the five; 3.0 beta 1 counts as 3.0 or newer.
    let listed = [
        gptk("4.0 beta 3", 60), gptk("3.0", 50), gptk("3.0 beta 1", 40), gptk("2.1", 30), gptk("2.0", 20),
        gptk("1.1", 10),
    ]
    let model = await loaded(Shaped(.typical, gptk: listed))
    #expect(model.gptkPickerVersions == Array(listed.prefix(3)))
}

@Test @MainActor func withNothingFromThreeOnAppleListsNothingToInstall() async throws {
    let model = await loaded(Shaped(.typical, gptk: [gptk("2.1", 20), gptk("2.0", 10)]))
    #expect(model.gptkPickerVersions.isEmpty)
    #expect(model.chosenGPTKVersion(for: try runner(model, preview)) == nil)
    model.setSelected(true, preview, in: .gptk)
    #expect(model.plannedJobs().isEmpty)
    #expect(model.applyBlockedReason == "Apple lists no GPTK 3.0 or newer.")
}

@Test @MainActor func aVersionBeyondTheFiveIsNamedOnItsBadgeButNotOffered() async throws {
    let listed = [
        gptk("4.1", 60), gptk("4.0", 50), gptk("3.3", 40), gptk("3.2", 30), gptk("3.1", 20), gptk("3.0", 10),
    ]
    let model = await loaded(
        Shaped(.typical, gptk: listed) { if $0.path == preview { $0.gptk = .installed(version: "3.0") } })
    let page = try runner(model, preview)
    #expect(!model.gptkPickerVersions.contains(listed[5]))
    #expect(model.badgeText(of: page.gptk, in: .gptk, of: preview, queued: false) == "3.0 · 4.1 is newer")
    // A pick of it, as from an earlier listing, is not honoured.
    model.gptkPicks[preview] = listed[5].id
    #expect(model.chosenGPTKVersion(for: page) == listed[0])
}

// MARK: - Jobs and bottles

@Test @MainActor func runnersOnDifferentGPTKVersionsGetAJobEachAndABottleGoesWithItsPagesCrossOver() async throws {
    // CrossOver is listed before CrossOver Preview; both hold 4.0 beta 3.
    let model = await loaded(Shaped(.twoCrossOvers))
    let d3dmetal = try bottle(model, "D3DMetal")
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: try runner(model, preview))
    model.setSelected(true, crossOver, in: .gptk)
    model.setSelected(true, preview, in: .gptk)
    model.setSelected(true, d3dmetal, in: .gptk, on: preview)
    #expect(
        installs(model.plannedJobs()) == [
            Install(version: "4.0 beta 3", runners: [crossOver], bottles: []),
            Install(version: "4.0 beta 2", runners: [preview], bottles: [d3dmetal]),
        ])
    #expect(model.bottleGPTKVersion(from: try runner(model, crossOver)) == "4.0 beta 3")
    #expect(model.bottleGPTKVersion(from: try runner(model, preview)) == "4.0 beta 2")

    model.setSelected(true, d3dmetal, in: .gptk, on: crossOver)
    #expect(
        installs(model.plannedJobs()) == [
            Install(version: "4.0 beta 3", runners: [crossOver], bottles: [d3dmetal]),
            Install(version: "4.0 beta 2", runners: [preview], bottles: []),
        ])
}

@Test @MainActor func runnersOnTheSameGPTKVersionShareOneJob() async throws {
    let model = await loaded(Shaped(.twoCrossOvers))
    model.setSelected(true, crossOver, in: .gptk)
    model.setSelected(true, preview, in: .gptk)
    #expect(
        installs(model.plannedJobs()) == [Install(version: "4.0 beta 3", runners: [crossOver, preview], bottles: [])])
}

@Test @MainActor func theDXMTBottlesGoWithTheCrossOversJobWhenAYaaglIsListedFirst() async throws {
    // Listed Yaagl ZZZ OS, Yaagl OS, CrossOver Preview: Yaagl OS, picked
    // onto v0.74, comes first, but a bottle's copies come from a CrossOver.
    let model = await loaded(Shaped(.typical, reversed: true))
    let dxmt = try bottle(model, "DXMT")
    model.pickDXMTBuild(try build("v0.74").id, for: try runner(model, Sample.yaagl))
    model.setSelected(true, preview, in: .dxmt)
    model.setSelected(true, dxmt, in: .dxmt, on: preview)
    #expect(
        installs(model.plannedJobs()) == [
            Install(version: "v0.74", runners: [Sample.yaagl], bottles: []),
            Install(version: "v0.80", runners: [preview], bottles: [dxmt]),
        ])
    #expect(model.bottleDXMTBuildName(from: try runner(model, preview)) == "v0.80")
}

@Test @MainActor func withNoCrossOverTickedTheDXMTBottlesGetAJobOfTheirOwn() async throws {
    // The engine takes a bottle's copies only from a CrossOver named in its
    // job; in the Yaagl's job it would find none.
    let model = await loaded(Shaped(.typical))
    let dxmt = try bottle(model, "DXMT")
    model.setSelected(true, Sample.yaagl, in: .dxmt)
    model.setSelected(true, dxmt, in: .dxmt, on: preview)
    #expect(
        installs(model.plannedJobs()) == [
            Install(version: "v0.80", runners: [Sample.yaagl], bottles: []),
            Install(version: nil, runners: [], bottles: [dxmt]),
        ])
    // The copies come from CrossOver Preview's DXMT, as installed.
    #expect(model.bottleDXMTBuildName(from: try runner(model, preview)) == "v0.80")
}

@Test @MainActor func aBottleAlonesCopiesComeFromItsPagesCrossOverOnlyWhenItHasCuveesDXMT() async throws {
    // CrossOver, listed first, has its own v0.74; CrossOver Preview has
    // Cuvee's v0.80, which the bottle's copies on its page come from.
    let model = await loaded(Shaped(.twoCrossOvers))
    let dxmt = try #require(model.bottles.first { $0.name == "DXMT" })
    #expect(model.bottleDXMTBuildName(from: try runner(model, preview)) == "v0.80")
    #expect(model.bottleDXMTBuildName(from: try runner(model, crossOver)) == nil)
    #expect(
        model.eligibility(of: dxmt, in: .dxmt, on: try runner(model, crossOver))
            == .unavailable(AppModel.dxmtOnThisCrossOverFirst("CrossOver")))
}

@Test @MainActor func eachRunnersReviewNamesItsOwnJobsDownload() async throws {
    let model = await loaded(Shaped(.twoCrossOvers))
    model.pickDXMTBuild(try build("v0.71").id, for: try runner(model, crossOver))
    model.pickDXMTBuild(try build("v0.74").id, for: try runner(model, preview))
    let downloads = Dictionary(uniqueKeysWithValues: model.reviewItems.map { ($0.key.target, $0.downloads) })
    #expect(downloads[crossOver]??.hasPrefix("Downloads DXMT v0.71") == true)
    #expect(downloads[preview]??.hasPrefix("Downloads DXMT v0.74") == true)
}

@Test @MainActor func oneBuildWithAndWithoutDirect3D12IsTwoJobs() async throws {
    // CrossOver holds v0.80, CrossOver Preview f0f9000 with Direct3D 12.
    let model = await loaded(Shaped(.dxmtD3D12))
    model.pickDXMTBuild(try build("f0f9000").id, for: try runner(model, crossOver))
    model.pickDXMTBuild(try build("f0f9000").id, for: try runner(model, preview))
    model.setSelected(true, preview, in: .dxmt)
    #expect(
        installs(model.plannedJobs()) == [
            Install(version: "f0f9000", d3d12: false, runners: [crossOver], bottles: []),
            Install(version: "f0f9000", d3d12: true, runners: [preview], bottles: []),
        ])
}

// MARK: - A runner no longer found

@Test @MainActor func aRunnerNoLongerFoundLosesItsPicks() async throws {
    let engine = Shaped(.typical)
    let model = await loaded(engine)
    let page = try runner(model, preview)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: page)
    model.pickDXMTBuild(try build("v0.74").id, for: page)
    #expect(model.gptkPicks[preview] != nil)
    #expect(model.dxmtPicks[preview] != nil)

    engine.hidden.withLock { $0 = [preview] }
    await model.refresh()
    #expect(model.gptkPicks.isEmpty)
    #expect(model.dxmtPicks.isEmpty)

    // Found again, it starts from what it has.
    engine.hidden.withLock { $0 = [] }
    await model.refresh()
    let back = try runner(model, preview)
    #expect(model.chosenGPTKVersion(for: back) == Sample.gptkVersions[0])
    #expect(model.chosenDXMTBuild(for: back) == (try build("v0.80")))
}
