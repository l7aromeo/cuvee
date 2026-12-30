import CuveeBackend
import Foundation
import Testing

@testable import CuveeKit

// The engine's DXMT listing as the app takes it, from a stand-in engine that
// answers with made-up records: no test reaches GitHub or the mirror.

/// An engine with nothing behind it that answers the DXMT listing alone.
/// Any other call would reach for a Rust engine that is not there.
private final class ListingBridge: CuveeEngine, @unchecked Sendable {
    private let answer: Result<DxmtBuilds, CuveeBackend.EngineError>

    init(_ answer: Result<DxmtBuilds, CuveeBackend.EngineError>) {
        self.answer = answer
        super.init(noHandle: NoHandle())
    }

    required init(unsafeFromHandle handle: UInt64) {
        answer = .success(DxmtBuilds(releases: [], commits: [], withheld: [], intelOnly: [], withheldReleases: []))
        super.init(unsafeFromHandle: handle)
    }

    override func listDxmtBuilds() throws -> DxmtBuilds { try answer.get() }
}

private func listed(_ answer: Result<DxmtBuilds, CuveeBackend.EngineError>) async throws -> DXMTListing {
    try await BackendEngine(engine: ListingBridge(answer)).listDXMTBuilds()
}

private func release(
    _ tag: String, published: String, commit: String? = nil, built: String? = nil, prerelease: Bool = false
) -> DxmtRelease {
    DxmtRelease(
        tag: tag, published: published, commit: commit, built: built ?? published, prerelease: prerelease,
        asset: DxmtReleaseAsset(id: 7, name: "dxmt-\(tag).tar.gz", size: 1_000, sha256: nil), carriesD3d12: nil)
}

private func artifact(_ digit: Character) -> DxmtRunArtifact {
    DxmtRunArtifact(
        size: 2_000, sha256: String(repeating: digit, count: 64), expired: false, expires: "2027-02-01T00:00:00Z")
}

private func commit(_ digit: Character, date: String, d3d12: Bool?) -> DxmtCommitBuild {
    DxmtCommitBuild(
        sha: String(repeating: digit, count: 40), title: "change \(digit)", date: date, runId: 42,
        x8664: artifact("e"), x86: artifact("f"), arm64: nil, carriesD3d12: d3d12)
}

private func builds(
    releases: [DxmtRelease] = [], commits: [DxmtCommitBuild] = [], withheld: [WithheldBuild] = [],
    intelOnly: [IntelOnlyBuild] = [], withheldReleases: [WithheldRelease] = []
) -> DxmtBuilds {
    DxmtBuilds(
        releases: releases, commits: commits, withheld: withheld, intelOnly: intelOnly,
        withheldReleases: withheldReleases)
}

/// 2026-04-23 12:34:56 UTC.
private let april = Date(timeIntervalSince1970: 1_776_947_696)
/// 2026-11-30 08:00:00 UTC.
private let november = Date(timeIntervalSince1970: 1_796_025_600)

@Test func everyReleaseAndCommitBuildIsListedInTheEnginesOrder() async throws {
    let stable = release("v0.80", published: "2026-04-23T12:34:56Z")
    let early = release("v0.81-rc1", published: "2026-11-30T08:00:00Z", prerelease: true)
    let built = commit("a", date: "2026-11-30T08:00:00Z", d3d12: true)
    let without = commit("b", date: "2026-04-23T12:34:56Z", d3d12: false)
    let listing = try await listed(.success(builds(releases: [early, stable], commits: [built, without])))

    #expect(
        listing.builds.map(\.source) == [
            .release(tag: "v0.81-rc1"), .release(tag: "v0.80"), .commit(sha: built.sha), .commit(sha: without.sha),
        ])
    #expect(listing.builds.map(\.date) == [november, april, november, april])
    #expect(listing.builds.map(\.subject) == ["DXMT v0.81-rc1", "DXMT v0.80", "change a", "change b"])
    // A release says nothing of Direct3D 12 before it is downloaded.
    #expect(listing.builds.map(\.carriesD3D12) == [nil, nil, true, false])
    #expect(listing.heldBack.isEmpty)
    #expect(listing.heldBackReleases.isEmpty)
}

@Test func aBuildSaysWhichCommitItWasMadeFromAndWhenThatWasBuilt() async throws {
    let sha = String(repeating: "a", count: 40)
    let current = release("v0.81", published: "2026-11-30T08:00:00Z", commit: sha, built: "2026-04-23T12:34:56Z")
    let unsaid = release("v0.80", published: "2026-04-23T12:34:56Z")
    let main = commit("b", date: "2026-11-30T08:00:00Z", d3d12: true)
    let listing = try await listed(.success(builds(releases: [current, unsaid], commits: [main])))
    #expect(listing.builds.map(\.commit) == [sha, nil, main.sha])
    #expect(listing.builds.map(\.built) == [april, april, november])
    // The picker still shows when a release was published.
    #expect(listing.builds.map(\.date) == [november, april, november])
}

@Test func eachBuildKeepsTheEnginesRecordToHandBack() async throws {
    let stable = release("v0.80", published: "2026-04-23T12:34:56Z")
    let built = commit("a", date: "2026-11-30T08:00:00Z", d3d12: nil)
    let listing = try await listed(.success(builds(releases: [stable], commits: [built])))
    #expect(listing.builds.map(\.record) == [.release(release: stable), .commit(build: built)])
}

@Test func heldBackBuildsComeApartWithTheEnginesReason() async throws {
    let held = WithheldBuild(sha: String(repeating: "c", count: 40), runId: 43, why: "its digest does not match DXMT's")
    let listing = try await listed(
        .success(builds(releases: [release("v0.80", published: "2026-04-23T12:34:56Z")], withheld: [held])))
    #expect(listing.builds.map(\.shortName) == ["v0.80"])
    #expect(listing.heldBack == [HeldBackDXMTBuild(sha: held.sha, why: "its digest does not match DXMT's")])
}

@Test func heldBackReleasesComeApartWithTheEnginesReason() async throws {
    let held = WithheldRelease(tag: "v0.82", why: "it has no dxmt-v0.82.tar.gz or dxmt-v0.82-builtin.tar.gz")
    let listing = try await listed(
        .success(builds(releases: [release("v0.81", published: "2026-12-08T09:00:00Z")], withheldReleases: [held])))
    #expect(listing.builds.map(\.shortName) == ["v0.81"])
    #expect(
        listing.heldBackReleases == [
            HeldBackDXMTRelease(tag: "v0.82", why: "it has no dxmt-v0.82.tar.gz or dxmt-v0.82-builtin.tar.gz")
        ])
    #expect(listing.heldBack.isEmpty)
}

@Test func anEmptyListingIsNoError() async throws {
    #expect(try await listed(.success(builds())) == DXMTListing(builds: []))
}

@Test(arguments: [
    (builds(releases: [release("v0.80", published: "last spring")]), "v0.80", "last spring"),
    (
        builds(releases: [release("v0.80", published: "2026-04-23T12:34:56Z", built: "that morning")]), "v0.80",
        "that morning"
    ),
    (builds(commits: [commit("a", date: "2026-11-30", d3d12: nil)]), "aaaaaaa", "2026-11-30"),
])
func aDateTheAppCannotReadFailsTheListing(_ answer: DxmtBuilds, _ build: String, _ text: String) async {
    await #expect(
        throws: CuveeKit.EngineError.failed("DXMT's listing gives \(build) a date Cuvee cannot read: \(text).")
    ) {
        try await listed(.success(answer))
    }
}

@Test func gitHubsFailureKeepsItsSentence() async {
    let sentence = "GitHub answered 503 for DXMT's releases."
    await #expect(throws: CuveeKit.EngineError.failed(sentence)) {
        try await listed(.failure(.Failed(message: sentence)))
    }
}

// MARK: - The model

@Test @MainActor func eachHeldBackBuildIsOneLineOfTheLog() async {
    let held = [
        HeldBackDXMTBuild(sha: String(repeating: "c", count: 40), why: "its digest does not match DXMT's"),
        HeldBackDXMTBuild(sha: String(repeating: "d", count: 40), why: "DXMT's run failed"),
    ]
    let newest = DXMTBuild(source: .release(tag: "v0.80"), date: april, subject: "DXMT v0.80", carriesD3D12: nil)
    let engine = ListingEngine(DXMTListing(builds: [newest], heldBack: held))
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.loadDXMTBuilds()

    #expect(
        model.log.map(\.text) == [
            "dxmt-ccccccc is held back: its digest does not match DXMT's",
            "dxmt-ddddddd is held back: DXMT's run failed",
        ])
    // A held-back build is never offered.
    #expect(model.dxmtBuilds.value == [newest])
}

/// A newer release Cuvee cannot take is named, so the older one offered is
/// not mistaken for DXMT's latest.
@Test @MainActor func eachHeldBackReleaseIsOneLineOfTheLogBeforeTheBuilds() async {
    let newest = DXMTBuild(source: .release(tag: "v0.80"), date: april, subject: "DXMT v0.80", carriesD3D12: nil)
    let engine = ListingEngine(
        DXMTListing(
            builds: [newest],
            heldBack: [HeldBackDXMTBuild(sha: String(repeating: "c", count: 40), why: "DXMT's run failed")],
            heldBackReleases: [
                HeldBackDXMTRelease(tag: "v0.82", why: "its archive, dxmt-v0.82.tar.gz, is still uploading"),
                HeldBackDXMTRelease(tag: "v0.81", why: "it has no dxmt-v0.81.tar.gz or dxmt-v0.81-builtin.tar.gz"),
            ]))
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(), isSampleData: true)
    await model.loadDXMTBuilds()

    #expect(
        model.log.map(\.text) == [
            "DXMT v0.82 is held back: its archive, dxmt-v0.82.tar.gz, is still uploading",
            "DXMT v0.81 is held back: it has no dxmt-v0.81.tar.gz or dxmt-v0.81-builtin.tar.gz",
            "dxmt-ccccccc is held back: DXMT's run failed",
        ])
    #expect(model.dxmtBuilds.value == [newest])
}

/// Each build of main offered without Arm files is one line of the Log,
/// with the engine's reason, where a CrossOver runs Arm bottles; elsewhere
/// Arm files are of no use, and nothing is said.
@Test @MainActor func eachIntelOnlyBuildIsOneLineOfTheLogWhereACrossOverRunsArmBottles() async throws {
    let recent = DXMTBuild(
        source: .commit(sha: String(repeating: "c", count: 40)), date: april, subject: "change c",
        carriesD3D12: true, armFiles: false)
    let listing = DXMTListing(
        builds: [recent],
        intelOnly: [
            IntelOnlyDXMTBuild(
                sha: String(repeating: "c", count: 40),
                why: "DXMT's run has no clang-release-arm64ec-windows-cross")
        ])
    let crossover = try #require(
        await PreviewEngine(scenario: .typical, stepDelay: .zero).runners.first { $0.kind == .crossover })
    var arm = crossover
    arm.armBottles = true
    let said = { (runner: CuveeKit.Runner) in
        let model = AppModel(
            engine: ListingEngine(listing, runners: [runner]), sessionStore: MemorySessionStore(),
            isSampleData: true)
        // A refresh lists DXMT's builds once the runners are known.
        await model.refresh()
        return model.log.map(\.text).filter { $0.contains("Intel bottles only") }
    }
    let onArm = await said(arm)
    #expect(
        onArm == [
            "dxmt-ccccccc is for Intel bottles only: DXMT's run has no clang-release-arm64ec-windows-cross"
        ])
    let onIntel = await said(crossover)
    #expect(onIntel.isEmpty)
}

/// Answers every DXMT listing with the same one.
private struct ListingEngine: PatchEngine {
    let listing: DXMTListing
    var runners: [CuveeKit.Runner] = []

    init(_ listing: DXMTListing, runners: [CuveeKit.Runner] = []) {
        self.listing = listing
        self.runners = runners
    }

    func listRunners() async throws -> [CuveeKit.Runner] { runners }
    func inspectRunner(at url: URL) async throws -> CuveeKit.Runner { throw CuveeKit.EngineError.notImplemented("") }
    func listBottles() async throws -> [CuveeKit.Bottle] { [] }
    func inspectBottle(at url: URL) async throws -> CuveeKit.Bottle { throw CuveeKit.EngineError.notImplemented("") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { listing }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { AsyncThrowingStream { $0.finish() } }
}
