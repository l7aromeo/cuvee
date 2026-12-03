import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// The DXMT build picker: every release in a Stable group, the recent builds
// of main the engine offers in a group of their own, and a choice that holds
// up when a later listing changes.

/// Answers each DXMT listing with the next of its listings; a nil one fails.
private final class ListingsEngine: PatchEngine {
    private let listings: Mutex<[DXMTListing?]>

    init(_ listings: [[DXMTBuild]?]) {
        self.listings = Mutex(listings.map { $0.map { DXMTListing(builds: $0) } })
    }

    init(listings: [DXMTListing]) {
        self.listings = Mutex(listings)
    }

    func listRunners() async throws -> [Runner] { [page] }
    func inspectRunner(at url: URL) async throws -> Runner { throw EngineError.notImplemented("") }
    func listBottles() async throws -> [Bottle] { [] }
    func inspectBottle(at url: URL) async throws -> Bottle { throw EngineError.notImplemented("") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { AsyncThrowingStream { $0.finish() } }

    func listDXMTBuilds() async throws -> DXMTListing {
        let next = listings.withLock { $0.isEmpty ? nil : $0.removeFirst() }
        guard let next else { throw EngineError.failed("GitHub could not be reached.") }
        return next
    }
}

private func release(_ tag: String, _ day: Int = 1) -> DXMTBuild {
    DXMTBuild(source: .release(tag: tag), date: date(day), subject: "DXMT \(tag)", carriesD3D12: false)
}

private func commit(_ digit: Character, _ day: Int = 1) -> DXMTBuild {
    DXMTBuild(
        source: .commit(sha: String(repeating: digit, count: 40)), date: date(day),
        subject: "change \(digit)", carriesD3D12: true)
}

private func date(_ day: Int) -> Date {
    Date(timeIntervalSince1970: Double(day) * 86_400)
}

private let newest = release("v0.80", 30)
private let older = release("v0.74", 20)
private let oldest = release("v0.71", 10)
private let first = commit("a", 40)
private let second = commit("b", 39)

/// The runner whose page the picker is on: a CrossOver with no DXMT, so
/// its picker starts on the newest release.
private let page = Runner(
    kind: .crossover, name: "CrossOver Preview", path: Sample.crossOverPreview, version: "27.0.0.41303",
    wineVersion: "11.21", wine: .original, dxmt: .absent)

/// A model that has read the disk and the first of `listings`.
@MainActor private func model(listing listings: [[DXMTBuild]?]) async -> AppModel {
    let model = AppModel(engine: ListingsEngine(listings), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    if case .idle = model.dxmtBuilds { await model.loadDXMTBuilds() }
    return model
}

// MARK: - Groups

@Test @MainActor func everyReleaseIsInTheStableGroupInTheOrderGiven() async {
    let model = await model(listing: [[newest, first, older, second, oldest]])
    #expect(model.dxmtStableBuilds == [newest, older, oldest])
    #expect(model.dxmtRecentBuilds == [first, second])
}

@Test @MainActor func everyRecentBuildGivenIsShownInTheOrderGiven() async {
    // Four builds, dates out of order: the app neither caps nor sorts them.
    let builds = [commit("c", 5), commit("d", 9), commit("e", 7), commit("f", 8)]
    let model = await model(listing: [[newest] + builds])
    #expect(model.dxmtRecentBuilds == builds)
}

@Test @MainActor func anOlderReleaseCanBeChosenToGoBackTo() async throws {
    let engine = PreviewEngine(scenario: .fresh, stepDelay: .zero)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    let older = try #require(model.dxmtStableBuilds.dropFirst().first)
    model.dxmtPicks[page.path] = older.id
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    guard case .installDXMT(let build, _, _, _, _) = model.plannedJobs().first else {
        Issue.record("ticking a DXMT row must plan a DXMT job")
        return
    }
    #expect(build == older)
}

// MARK: - No recent builds

@Test @MainActor func aListingWithoutRecentBuildsIsNoError() async {
    let model = await model(listing: [[newest, older]])
    #expect(model.dxmtBuilds.value == [newest, older])
    #expect(model.dxmtRecentBuilds.isEmpty)
    #expect(model.chosenDXMTBuild(for: page) == newest)
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    #expect(model.applyBlockedReason == nil)
}

@Test @MainActor func recentBuildsGoneOnALaterListingLeaveNoError() async {
    let model = await model(listing: [[newest, first], [newest]])
    #expect(model.dxmtRecentBuilds == [first])
    await model.loadDXMTBuilds()
    #expect(model.dxmtBuilds.value == [newest])
    #expect(model.dxmtRecentBuilds.isEmpty)
    #expect(model.chosenDXMTBuild(for: page) == newest)
}

@Test @MainActor func recentBuildsAppearingOnALaterListingAreOffered() async {
    let model = await model(listing: [[newest], [newest, first]])
    #expect(model.dxmtRecentBuilds.isEmpty)
    await model.loadDXMTBuilds()
    #expect(model.dxmtRecentBuilds == [first])
    #expect(model.chosenDXMTBuild(for: page) == newest)
}

// MARK: - A choice across listings

@Test @MainActor func aChosenBuildOfMainNoLongerListedGivesWayToTheNewestRelease() async {
    let model = await model(listing: [[newest, first, second], [newest, second]])
    model.dxmtPicks[page.path] = first.id
    await model.loadDXMTBuilds()
    #expect(model.dxmtPicks[page.path] == nil)
    #expect(model.chosenDXMTBuild(for: page) == newest)
    #expect(
        model.log.last?.text == "aaaaaaa, picked for CrossOver Preview, is no longer listed; v0.80 is chosen instead")
}

@Test @MainActor func aChosenBuildStillListedStaysChosen() async {
    let model = await model(listing: [
        [newest, first, second], [release("v0.81", 50), newest, commit("c", 41), second],
    ])
    model.dxmtPicks[page.path] = second.id
    let logged = model.log.count
    await model.loadDXMTBuilds()
    #expect(model.dxmtPicks[page.path] == second.id)
    #expect(model.chosenDXMTBuild(for: page) == second)
    #expect(model.log.count == logged)
}

@Test @MainActor func aChosenReleaseThatBecomesTheNewestIsTheDefault() async {
    // The picker shows the newest release as the default, untagged; a choice
    // that names it would match no row.
    let model = await model(listing: [[newest, older, oldest], [older, oldest]])
    model.dxmtPicks[page.path] = older.id
    let logged = model.log.count
    await model.loadDXMTBuilds()
    #expect(model.dxmtPicks[page.path] == nil)
    #expect(model.chosenDXMTBuild(for: page) == older)
    #expect(model.log.count == logged)
}

@Test @MainActor func aChosenBuildGoneWithNoReleaseLeftAsksForAnother() async {
    let model = await model(listing: [[newest, first], [second]])
    model.dxmtPicks[page.path] = first.id
    await model.loadDXMTBuilds()
    #expect(model.chosenDXMTBuild(for: page) == nil)
    #expect(model.log.last?.text == "aaaaaaa, picked for CrossOver Preview, is no longer listed; choose another build")
}

@Test @MainActor func aFailedListingKeepsTheChoiceForTheNextOne() async {
    let model = await model(listing: [[newest, first], nil, [newest, first]])
    model.dxmtPicks[page.path] = first.id
    await model.loadDXMTBuilds()
    #expect(model.dxmtBuilds.failure == "GitHub could not be reached.")
    #expect(model.dxmtPicks[page.path] == first.id)
    await model.loadDXMTBuilds()
    #expect(model.chosenDXMTBuild(for: page) == first)
}

// MARK: - The way to Direct3D 12

@Test @MainActor func aBuildWithoutDirect3D12OffersTheNewestBuildOfMainWithIt() async {
    let model = await model(listing: [[newest, first, second]])
    #expect(
        model.dxmtD3D12Eligibility(for: page)
            == .unavailable("v0.80 is built without Direct3D 12. Recent builds of main have it.")
    )
    #expect(model.dxmtD3D12Build(for: page) == first)
    model.chooseDXMTD3D12Build(for: page)
    #expect(model.chosenDXMTBuild(for: page) == first)
    #expect(model.installsDXMTD3D12(for: page))
    #expect(model.dxmtD3D12Build(for: page) == nil)
}

@Test @MainActor func withNoBuildOfMainCarryingDirect3D12NoneIsOffered() async {
    let model = await model(listing: [[newest, older]])
    #expect(
        model.dxmtD3D12Eligibility(for: page)
            == .unavailable("v0.80 is built without Direct3D 12. None of DXMT's listed builds of main has it."))
    #expect(model.dxmtD3D12Build(for: page) == nil)
    model.chooseDXMTD3D12Build(for: page)
    #expect(model.chosenDXMTBuild(for: page) == newest)
    #expect(!model.installsDXMTD3D12(for: page))
}

// MARK: - Nothing to default to

@Test @MainActor func withNoReleaseListedABuildOfMainMustBeChosen() async {
    let model = await model(listing: [[first]])
    let reason = "No DXMT release is listed. Choose a recent build."
    #expect(model.chosenDXMTBuild(for: page) == nil)
    #expect(model.defaultDXMTBuild == nil)
    #expect(model.dxmtD3D12Eligibility(for: page) == .unavailable(reason))
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    #expect(model.applyBlockedReason == reason)
    model.dxmtPicks[page.path] = first.id
    #expect(model.applyBlockedReason == nil)
}

@Test @MainActor func withNothingListedTheWindowSaysSo() async {
    let model = await model(listing: [[]])
    #expect(model.dxmtD3D12Eligibility(for: page) == .unavailable("No DXMT build is listed."))
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    #expect(model.applyBlockedReason == "No DXMT build is listed.")
}
