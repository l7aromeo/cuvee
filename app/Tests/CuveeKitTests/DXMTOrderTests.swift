import Foundation
import Testing

@testable import CuveeKit

// How a DXMT row says the build it holds stands to the one chosen: by the
// commit each was made from and when that was built. A release is published
// only some time after its commit's build was made, so its own date would
// call it newer than that very build, and than main's next ones.

private let crossOver = URL(filePath: "/Apps/CrossOver.app", directoryHint: .isDirectory)

/// Main's builds, by the hour each was made: the one v0.81 was made from,
/// the one before it, and the next, made before v0.81 was published.
private let released = mainBuild("f0f9000c3a41d2be97f0e8a6d1c5b4a3e2f10987", at: 0)
private let before = mainBuild("c47d8e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d", at: -40)
private let next = mainBuild("9b2e41a7d0c3f5e6b8a9c1d2e3f405162738495a", at: 10)
/// The release, published a day after its commit was built.
private let latest = DXMTBuild(
    source: .release(tag: "v0.81"), date: hour(24), commit: released.commit, built: hour(0), subject: "DXMT v0.81",
    carriesD3D12: nil)
/// The same release where GitHub did not say what it was made from.
private let unsaid = DXMTBuild(
    source: .release(tag: "v0.81"), date: hour(24), subject: "DXMT v0.81", carriesD3D12: nil)
private let earlier = DXMTBuild(
    source: .release(tag: "v0.80"), date: hour(-5_000), subject: "DXMT v0.80", carriesD3D12: nil)

private func hour(_ number: Double) -> Date {
    Date(timeIntervalSince1970: 1_796_000_000 + number * 3_600)
}

private func mainBuild(_ sha: String, at number: Double) -> DXMTBuild {
    DXMTBuild(source: .commit(sha: sha), date: hour(number), subject: "a change", carriesD3D12: true)
}

/// One CrossOver holding the DXMT build called `installed`, and DXMT's
/// listing.
private struct OneCrossOver: PatchEngine {
    let installed: String
    let builds: [DXMTBuild]

    private var runner: Runner {
        Runner(
            kind: .crossover, name: "CrossOver", path: crossOver, version: "26.3.0", wine: .original,
            dxmt: .installed(version: installed))
    }

    func listRunners() async throws -> [Runner] { [runner] }
    func inspectRunner(at url: URL) async throws -> Runner { runner }
    func listBottles() async throws -> [Bottle] { [] }
    func inspectBottle(at url: URL) async throws -> Bottle { throw EngineError.notImplemented("no bottles") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: builds) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { AsyncThrowingStream { $0.finish() } }
}

/// What the row of a CrossOver holding `installed` says with `chosen`
/// picked among `builds`.
@MainActor private func words(
    _ installed: String, choosing chosen: String, of builds: [DXMTBuild], queued: Bool = false
) async throws -> String {
    let model = AppModel(
        engine: OneCrossOver(installed: installed, builds: builds), sessionStore: MemorySessionStore(),
        isSampleData: true)
    await model.refresh()
    model.dxmtPicks[crossOver] = try #require(builds.first { $0.shortName == chosen }).id
    return model.badgeText(
        of: .installed(version: installed), in: .dxmt, of: crossOver, queued: queued)
}

@Test(arguments: [
    // The build v0.81 was made from, either way round.
    ("f0f9000", "v0.81", "f0f9000 · same code as v0.81"),
    ("v0.81", "f0f9000", "v0.81 · same code as f0f9000"),
    // Main's next build holds all of v0.81, though made before it was published.
    ("9b2e41a", "v0.81", "9b2e41a · v0.81 is older"),
    ("v0.81", "9b2e41a", "v0.81 · 9b2e41a is newer"),
    ("c47d8e2", "v0.81", "c47d8e2 · v0.81 is newer"),
    ("9b2e41a", "f0f9000", "9b2e41a · f0f9000 is older"),
    ("v0.80", "v0.81", "v0.80 · v0.81 is newer"),
])
@MainActor func aBuildStandsWhereItsCommitWasBuilt(_ installed: String, _ chosen: String, _ said: String) async throws {
    #expect(try await words(installed, choosing: chosen, of: [latest, earlier, next, released, before]) == said)
}

@Test @MainActor func theSameCodeIsSaidOfAQueuedBuildToo() async throws {
    #expect(
        try await words("f0f9000", choosing: "v0.81", of: [latest, released], queued: true)
            == "f0f9000 → v0.81, same code")
}

/// A build of main goes by its commit, which the release still names.
@Test @MainActor func aBuildNoLongerListedIsStillTheSameCode() async throws {
    #expect(try await words("f0f9000", choosing: "v0.81", of: [latest, next]) == "f0f9000 · same code as v0.81")
}

/// Its own date says only when it was published, so beside a build of main
/// nothing is claimed; two releases still stand by it.
@Test(arguments: [
    ("f0f9000", "v0.81", "f0f9000 · v0.81 chosen"),
    ("v0.81", "9b2e41a", "v0.81 · 9b2e41a chosen"),
    ("v0.80", "v0.81", "v0.80 · v0.81 is newer"),
])
@MainActor func aReleaseThatDoesNotSayItsCommitClaimsNothingBesideMain(
    _ installed: String, _ chosen: String, _ said: String
) async throws {
    #expect(try await words(installed, choosing: chosen, of: [unsaid, earlier, next, released]) == said)
}
