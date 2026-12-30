import CuveeBackend
import Foundation
import Testing

@testable import CuveeKit

// The footer sums the plan up in one line: what it downloads, how much, and
// what must be closed. Review lists each queued change in full. Neither
// says a size the engine did not give.

private let session = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")],
    signedInAt: .distantPast
)

private let preview = Sample.crossOverPreview
private let crossOver = Sample.crossOver
private let zzz = Sample.yaaglZZZ

/// The sample engine with each runner, and the DXMT listing, as the test
/// says.
private struct Altered: PatchEngine {
    let inner: PreviewEngine
    var change: @Sendable (inout CuveeKit.Runner) -> Void = { _ in }
    var sizes: UInt64?? = .none
    var changeBottle: @Sendable (inout CuveeKit.Bottle) -> Void = { _ in }

    func listRunners() async throws -> [CuveeKit.Runner] {
        try await inner.listRunners().map { runner in
            var runner = runner
            change(&runner)
            return runner
        }
    }
    func inspectRunner(at url: URL) async throws -> CuveeKit.Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [CuveeKit.Bottle] {
        try await inner.listBottles().map { bottle in
            var bottle = bottle
            changeBottle(&bottle)
            return bottle
        }
    }
    func inspectBottle(at url: URL) async throws -> CuveeKit.Bottle { try await inner.inspectBottle(at: url) }
    func listDXMTBuilds() async throws -> DXMTListing {
        let listing = try await inner.listDXMTBuilds()
        guard case .some(let size) = sizes else { return listing }
        return DXMTListing(
            builds: listing.builds.map { build in
                var build = build
                build.downloadSize = size
                return build
            }, heldBack: listing.heldBack)
    }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { inner.run(job) }
    func keptDownloadsSize() async throws -> UInt64 { try await inner.keptDownloadsSize() }
    func clearKeptDownloads() async throws -> UInt64 { try await inner.clearKeptDownloads() }
    func isKept(_ version: GPTKVersion) async -> Bool { await inner.isKept(version) }
    func isKept(_ build: DXMTBuild) async -> Bool { await inner.isKept(build) }
}

@MainActor
private func loaded(
    _ scenario: PreviewEngine.Scenario = .typical, sizes: UInt64?? = .none,
    change: @escaping @Sendable (inout CuveeKit.Runner) -> Void = { _ in },
    changeBottle: @escaping @Sendable (inout CuveeKit.Bottle) -> Void = { _ in }
) async -> AppModel {
    let engine = Altered(
        inner: PreviewEngine(scenario: scenario, stepDelay: .zero), change: change, sizes: sizes,
        changeBottle: changeBottle)
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(session), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    return model
}

@MainActor
private func runner(_ model: AppModel, _ path: URL) throws -> CuveeKit.Runner {
    try #require(model.runners.first { $0.path == path })
}

private func build(_ shortName: String) throws -> DXMTBuild {
    try #require(Sample.dxmtBuilds.first { $0.shortName == shortName })
}

/// The sample's DXMT archive, as Finder writes its size.
private let archive = AppModel.size(UInt64(PreviewEngine.dxmtArchiveSize))

// MARK: - Sizes from the listing

private func artifact(_ size: UInt64) -> DxmtRunArtifact {
    DxmtRunArtifact(size: size, sha256: "00", expired: false, expires: "2026-12-30T00:00:00Z")
}

private func commit(x64: UInt64, x86: UInt64, arm64: UInt64? = nil) -> DxmtCommitBuild {
    DxmtCommitBuild(
        sha: "f0f9000c3a41d2be97f0e8a6d1c5b4a3e2f10987", title: "A commit", date: "2026-11-30T00:00:00Z", runId: 1,
        x8664: artifact(x64), x86: artifact(x86), arm64: arm64.map(artifact), carriesD3d12: true)
}

@Test func aReleaseDownloadsItsArchive() throws {
    let release = DxmtRelease(
        tag: "v0.80", published: "2026-04-23T12:34:56Z", commit: nil, built: "2026-04-23T12:34:56Z", prerelease: false,
        asset: DxmtReleaseAsset(id: 7, name: "dxmt-v0.80.tar.gz", size: 1_234, sha256: nil), carriesD3d12: true)
    let listed = try BackendEngine.listing(
        DxmtBuilds(releases: [release], commits: [], withheld: [], intelOnly: [], withheldReleases: []))
    #expect(listed.builds.first?.downloadSize == 1_234)
}

@Test func aCommitBuildDownloadsBothArchives() throws {
    let listed = try BackendEngine.listing(
        DxmtBuilds(
            releases: [], commits: [commit(x64: 3_000, x86: 2_000)], withheld: [], intelOnly: [], withheldReleases: []))
    #expect(listed.builds.first?.downloadSize == 5_000)
}

/// A commit build with Arm files downloads its Arm archive too, and says
/// it has them; one without says so; a release's listing does not tell.
@Test func aCommitBuildWithArmFilesDownloadsItsArmArchiveToo() throws {
    let listed = try BackendEngine.listing(
        DxmtBuilds(
            releases: [], commits: [commit(x64: 3_000, x86: 2_000, arm64: 1_500), commit(x64: 3_000, x86: 2_000)],
            withheld: [], intelOnly: [], withheldReleases: []))
    #expect(listed.builds.map(\.downloadSize) == [6_500, 5_000])
    #expect(listed.builds.map(\.armFiles) == [true, false])
    let release = DxmtRelease(
        tag: "v0.81", published: "2026-12-08T09:00:00Z", commit: nil, built: "2026-12-08T09:00:00Z", prerelease: false,
        asset: DxmtReleaseAsset(id: 7, name: "dxmt-v0.81.tar.gz", size: 1_234, sha256: nil), carriesD3d12: nil)
    let releases = try BackendEngine.listing(
        DxmtBuilds(releases: [release], commits: [], withheld: [], intelOnly: [], withheldReleases: []))
    #expect(releases.builds.first?.armFiles == nil)
}

@Test func archivesTooLargeToAddUpCountAsTheLargestSize() throws {
    let listed = try BackendEngine.listing(
        DxmtBuilds(
            releases: [], commits: [commit(x64: .max, x86: 1)], withheld: [], intelOnly: [], withheldReleases: []))
    #expect(listed.builds.first?.downloadSize == .max)
    let arm = try BackendEngine.listing(
        DxmtBuilds(
            releases: [], commits: [commit(x64: 1, x86: 1, arm64: .max)], withheld: [], intelOnly: [],
            withheldReleases: []))
    #expect(arm.builds.first?.downloadSize == .max)
    #expect(AppModel.adding(.max, 1) == .max)
    #expect(AppModel.adding(2, 3) == 5)
}

// MARK: - The footer's line

@Test @MainActor func nothingQueuedHasNoConsequences() async {
    let model = await loaded()
    #expect(model.consequences == nil)
    #expect(model.reviewItems.isEmpty)
}

@Test @MainActor func aDXMTInstallNamesItsDownloadAndItsSize() async throws {
    let model = await loaded(.dxmtFromMain)
    model.pickDXMTBuild(try build("v0.74").id, for: try runner(model, preview))
    #expect(model.consequences == "1 download, \(archive) · CrossOver Preview must be closed")
}

@Test @MainActor func aGPTKInstallSaysItsSizeIsNotKnownYet() async throws {
    let model = await loaded()
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: try runner(model, preview))
    #expect(model.downloadsSummary == "1 download, size not known until it starts")
}

@Test @MainActor func knownAndUnknownSizesAreSaidApart() async throws {
    let model = await loaded(.dxmtFromMain)
    let page = try runner(model, preview)
    model.pickDXMTBuild(try build("v0.74").id, for: page)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: page)
    #expect(
        model.downloadsSummary
            == "2 downloads: \(archive) and GPTK 4.0 beta 2, its size is not known until it starts")
}

@Test @MainActor func noSizeKnownForAnyDownloadSaysSo() async throws {
    let model = await loaded(.dxmtFromMain, sizes: .some(nil))
    let page = try runner(model, preview)
    model.pickDXMTBuild(try build("v0.74").id, for: page)
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: page)
    #expect(model.downloadsSummary == "2 downloads, sizes not known until they start")
}

@Test @MainActor func sizesAddUp() async throws {
    let model = await loaded(.dxmtFromMain, sizes: .some(1_500_000_000))
    model.pickDXMTBuild(try build("v0.74").id, for: try runner(model, preview))
    #expect(model.downloadsSummary == "1 download, \(AppModel.size(1_500_000_000))")
}

// MARK: - Downloads kept for reuse

@Test @MainActor func aDXMTBuildKeptFromAnEarlierInstallIsNotDownloadedAgain() async throws {
    let model = await loaded()
    model.pickDXMTBuild(try build("v0.74").id, for: try runner(model, preview))
    #expect(model.downloadsSummary == "1 download, \(archive)")
    await model.apply()
    #expect(model.keptDXMTIDs == [try build("v0.74").id])

    model.pickDXMTBuild(try build("v0.74").id, for: try runner(model, Sample.yaagl))
    #expect(model.isSelected(Sample.yaagl, in: .dxmt))
    #expect(model.downloadsSummary == nil)
    #expect(model.consequences == "Yaagl OS must be closed")
    let item = try #require(model.reviewItems.first)
    #expect(item.downloads == "Uses DXMT v0.74 kept in Downloads; nothing is downloaded.")
}

@Test @MainActor func aGPTKVersionKeptFromAnEarlierInstallIsNotDownloadedAgain() async throws {
    let model = await loaded(.twoCrossOvers)
    let version = Sample.gptkVersions[1]
    model.pickGPTKVersion(version.id, for: try runner(model, preview))
    await model.apply()
    #expect(model.keptGPTKIDs == [version.id])

    model.pickGPTKVersion(version.id, for: try runner(model, crossOver))
    #expect(model.downloadsSummary == nil)
    #expect(model.reviewItems.first?.downloads == "Uses GPTK 4.0 beta 2 kept in Downloads; nothing is downloaded.")
}

@Test @MainActor func clearingTheKeptDownloadsCountsThemAgain() async throws {
    let model = await loaded()
    model.pickDXMTBuild(try build("v0.74").id, for: try runner(model, preview))
    await model.apply()
    model.pickDXMTBuild(try build("v0.74").id, for: try runner(model, Sample.yaagl))
    #expect(model.downloadsSummary == nil)

    await model.clearKeptDownloads()

    #expect(model.keptDXMTIDs.isEmpty)
    #expect(model.downloadsSummary == "1 download, \(archive)")
}

@Test @MainActor func twoJobsOfOneBuildDownloadItOnce() async throws {
    // CrossOver gets f0f9000 without Direct3D 12, CrossOver Preview with
    // it: two jobs, one archive.
    let model = await loaded(.dxmtD3D12)
    model.pickDXMTBuild(try build("f0f9000").id, for: try runner(model, crossOver))
    model.pickDXMTBuild(try build("f0f9000").id, for: try runner(model, preview))
    model.setSelected(true, preview, in: .dxmt)
    #expect(model.plannedJobs().count == 2)
    #expect(model.downloadsSummary == "1 download, \(archive)")
}

@Test @MainActor func aChangeWithoutADownloadSaysOnlyWhatMustBeClosed() async {
    let model = await loaded()
    model.setSelected(true, zzz, in: .wine)
    #expect(model.downloadsSummary == nil)
    #expect(model.consequences == "Yaagl ZZZ OS must be closed")
}

@Test @MainActor func aBottleChangeNeedsEveryCrossOverClosed() async throws {
    // Any CrossOver may be running the bottle.
    let model = await loaded(.twoCrossOvers)
    let page = model.page(Sample.crossOverPreview)
    let bottle = try #require(
        model.bottles(in: .gptk).first { model.eligibility(of: $0, in: .gptk, on: page).canTick })
    model.setSelected(true, bottle.path, in: .gptk, on: Sample.crossOverPreview)
    #expect(model.mustBeClosed == ["CrossOver", "CrossOver Preview"])
}

@Test @MainActor func aRunnerChangeNeedsOnlyThatRunnerClosed() async throws {
    let model = await loaded(.twoCrossOvers)
    model.setSelected(true, preview, in: .wine)
    #expect(model.mustBeClosed == ["CrossOver Preview"])
}

// MARK: - Review

@Test @MainActor func reviewListsEachQueuedChangeInSectionOrder() async throws {
    let model = await loaded()
    model.setSelected(true, preview, in: .dxmt)
    model.setSelected(true, zzz, in: .wine)
    model.setSelected(true, preview, in: .wine)
    #expect(model.reviewItems.map(\.key) == [.init(.wine, preview), .init(.wine, zzz), .init(.dxmt, preview)])
}

@Test @MainActor func reviewLeavesOutWhatApplyLeavesOut() async throws {
    // Signed out: GPTK stays ticked, and Apply leaves it out.
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    let model = AppModel(engine: engine, sessionStore: MemorySessionStore(session), isSampleData: true)
    await model.refresh()
    model.setSelected(true, preview, in: .gptk)
    model.setSelected(true, zzz, in: .wine)
    model.signOut()
    model.setSelected(true, preview, in: .gptk)
    #expect(model.reviewItems.map(\.key) == [.init(.wine, zzz)])
}

@Test @MainActor func aGPTKInstallOverCrossOversOwnKeepsIt() async throws {
    let model = await loaded { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.gptk = .stock(version: "3.0")
        runner.gptkOriginalKept = nil
    }
    model.setSelected(true, preview, in: .gptk)
    let item = try #require(model.reviewItems.first)
    #expect(item.does == "Installs 4.0 beta 3.")
    #expect(item.downloads == "Downloads GPTK 4.0 beta 3 from Apple, size not known until it starts.")
    #expect(item.replaces == "Replaces CrossOver's own D3DMetal 3.0 in lib/apple_gptk.")
    #expect(item.keeps == "Keeps CrossOver's own GPTK in ~/Library/Application Support/Cuvee for Restore.")
    #expect(item.cannotKeep == nil)
}

@Test @MainActor func aGPTKInstallOverAnotherToolsCannotKeepIt() async throws {
    let model = await loaded { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.gptk = .present(version: nil)
    }
    model.setSelected(true, preview, in: .gptk)
    let item = try #require(model.reviewItems.first)
    #expect(item.replaces == "Replaces the D3DMetal another tool put in lib/apple_gptk.")
    #expect(item.keeps == nil)
    #expect(item.cannotKeep?.hasPrefix("The D3DMetal in place is another tool's") == true)
}

@Test @MainActor func aGPTKWhoseOriginalWasNotKeptSaysSo() async throws {
    // CrossOver Preview in the sample: Cuvee's 4.0 beta 3, original not kept.
    let model = await loaded()
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: try runner(model, preview))
    let item = try #require(model.reviewItems.first)
    #expect(item.does == "Installs 4.0 beta 2 in place of 4.0 beta 3.")
    #expect(item.replaces == "Replaces Cuvee's GPTK 4.0 beta 3 in lib/apple_gptk.")
    #expect(item.keeps == nil)
    #expect(item.cannotKeep?.hasPrefix("CrossOver's own GPTK was not kept") == true)
}

@Test @MainActor func aGPTKWhoseOriginalWasKeptStaysKept() async throws {
    let model = await loaded { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.gptkOriginalKept = true
    }
    model.setSelected(true, preview, in: .gptk)
    let item = try #require(model.reviewItems.first)
    #expect(item.does == "Installs it again from scratch.")
    #expect(item.keeps == "CrossOver's own GPTK, kept earlier, stays kept for Restore.")
    #expect(item.cannotKeep == nil)
}

@Test @MainActor func aDXMTInstallOverAnEarlierToolsBuildCannotKeepIt() async throws {
    let model = await loaded { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.dxmt = .present(version: nil)
        runner.dxmtRestorable = false
    }
    model.setSelected(true, preview, in: .dxmt)
    let item = try #require(model.reviewItems.first)
    #expect(item.downloads == "Downloads DXMT v0.80 from DXMT's releases on GitHub, \(archive).")
    #expect(item.replaces == "Replaces the DXMT another tool put in lib/dxmt.")
    #expect(item.keeps == nil)
    #expect(item.cannotKeep?.hasPrefix("The DXMT in place is an earlier tool's build") == true)
}

@Test @MainActor func aDXMTInstallOverCuveesOwnSaysTheRunnersOwnWasNeverKept() async throws {
    // Cuvee's build replaced an earlier tool's, so nothing of the runner's
    // own was there to keep.
    let model = await loaded { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.dxmt = .installed(version: "v0.74")
        runner.dxmtRestorable = false
    }
    model.setSelected(true, preview, in: .dxmt)
    let item = try #require(model.reviewItems.first)
    #expect(item.replaces == "Replaces Cuvee's DXMT v0.74 in lib/dxmt.")
    #expect(item.keeps == nil)
    #expect(
        item.cannotKeep
            == "The runner's own DXMT was never kept, because another tool had replaced it before Cuvee's install. "
            + "Reinstalling CrossOver brings its own DXMT back.")
}

@Test @MainActor func aDXMTInstallOverTheRunnersOwnKeepsIt() async throws {
    let model = await loaded { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.dxmt = .stock(version: "v0.71")
        runner.dxmtRestorable = true
    }
    model.setSelected(true, preview, in: .dxmt)
    let item = try #require(model.reviewItems.first)
    #expect(item.replaces == "Replaces the runner's own DXMT v0.71 in lib/dxmt.")
    #expect(item.keeps == "Keeps the runner's own DXMT in ~/Library/Application Support/Cuvee for Restore.")
    #expect(item.cannotKeep == nil)
}

@Test @MainActor func aDXMTBuildOfMainComesFromCuveesCopy() async throws {
    let model = await loaded()
    model.pickDXMTBuild(try build("f0f9000").id, for: try runner(model, preview))
    let item = try #require(model.reviewItems.first)
    #expect(item.downloads?.hasPrefix("Downloads DXMT f0f9000 from Cuvee's copy of DXMT's builds of main") == true)
}

@Test @MainActor func aYaaglDXMTInstallNamesYaaglsFolders() async throws {
    let model = await loaded { runner in
        guard runner.path == Sample.yaaglZZZ else { return }
        runner.dxmt = .absent
    }
    model.setSelected(true, zzz, in: .dxmt)
    let item = try #require(model.reviewItems.first)
    #expect(item.replaces == "Adds DXMT to the dxmt folder and Wine's library folders.")
}

@Test @MainActor func aGPUIdentityNamesTheFilesAndTheBottles() async throws {
    let model = await loaded { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.wine = .original
        runner.wineParts = [WinePart("winemac.so", .original), WinePart("win32u.so", .original)]
    }
    let page = try runner(model, preview)
    model.setSelected(true, preview, in: .wine)
    let item = try #require(model.reviewItems.first)
    let bottles = model.identityBottles(of: page).count
    #expect(item.does == "Makes it report the RTX 4090.")
    #expect(item.downloads == nil)
    #expect(bottles > 1)
    #expect(
        item.replaces
            == "Replaces winemac.so and win32u.so with patched copies, signed again. \(bottles) bottles get the same "
            + "card.")
    #expect(item.keeps == "Keeps the original files in ~/Library/Application Support/Cuvee for Restore.")
}

@Test @MainActor func aPatchedRunnerKeepsItsFirstOriginals() async throws {
    let model = await loaded(.dxmtD3D12)
    await model.pick(.rtx4080, for: try runner(model, crossOver))
    let item = try #require(model.reviewItems.first)
    #expect(item.does == "Reports the RTX 4080 instead of the RTX 5090.")
    #expect(
        item.keeps
            == "The originals kept earlier stay as they are, for Restore; patched files are never kept as originals.")
}

@Test @MainActor func aDXMTBottleSaysItTurnsOnTheNVIDIAExtension() async throws {
    let model = await loaded(changeBottle: { bottle in
        bottle.nvidiaExtension = false
        bottle.nvidiaExtensionAdded = false
    })
    let bottle = try #require(
        model.bottles(in: .dxmt).first {
            model.eligibility(of: $0, in: .dxmt, on: model.page(Sample.crossOverPreview)).canTick
        })
    model.setSelected(true, bottle.path, in: .dxmt, on: Sample.crossOverPreview)
    let item = try #require(model.reviewItems.first { $0.key.target == bottle.path })
    #expect(item.does.hasSuffix("Turns on DXMT's NVIDIA extension in its settings."))
    #expect(item.keeps == "Keeps the files it replaces; Restore puts them back.")
}

@Test func aPhraseReadsAsASentence() {
    #expect(AppModel.sentence("install v0.80 in place of v0.74") == "Installs v0.80 in place of v0.74.")
    #expect(AppModel.sentence("add") == "Adds.")
}

@Test @MainActor func aDXMTBottleWithTheExtensionOnLeavesItAlone() async throws {
    let model = await loaded(changeBottle: { bottle in bottle.nvidiaExtension = true })
    let bottle = try #require(
        model.bottles(in: .dxmt).first {
            model.eligibility(of: $0, in: .dxmt, on: model.page(Sample.crossOverPreview)).canTick
        })
    model.setSelected(true, bottle.path, in: .dxmt, on: Sample.crossOverPreview)
    let item = try #require(model.reviewItems.first { $0.key.target == bottle.path })
    #expect(!item.does.contains("NVIDIA extension"))
}

@Test @MainActor func aGPUIdentityWithoutBottlesNamesOnlyItsFiles() async throws {
    let model = await loaded { runner in
        guard runner.path == Sample.yaaglZZZ else { return }
        runner.wineParts = [WinePart("winemac.so", .original)]
    }
    model.setSelected(true, zzz, in: .wine)
    #expect(model.reviewItems.first?.replaces == "Replaces winemac.so with patched copies, signed again.")
}

@Test @MainActor func aGPUIdentityWithNothingListedReplacesNothingSaid() async throws {
    let model = await loaded { runner in
        guard runner.path == Sample.yaaglZZZ else { return }
        runner.wineParts = []
    }
    model.setSelected(true, zzz, in: .wine)
    #expect(model.reviewItems.first?.replaces == nil)
}

@Test @MainActor func aGPTKBottleCopiesGPTKsDLLs() async throws {
    let model = await loaded()
    let page = model.page(Sample.crossOverPreview)
    let bottle = try #require(
        model.bottles(in: .gptk).first { model.eligibility(of: $0, in: .gptk, on: page).canTick })
    model.setSelected(true, bottle.path, in: .gptk, on: Sample.crossOverPreview)
    let item = try #require(
        model.reviewItems.first { $0.key == ResultKey(.gptk, bottle.path, page: Sample.crossOverPreview) })
    #expect(
        item.does
            == "Copies GPTK's nvapi64.dll and nvngx.dll into its system32 and makes it trust Cuvee's certificate.")
}

@Test @MainActor func aGPTKInstallNamesCrossOversCrossArchitectureAndKeepsIt() async throws {
    let model = await loaded { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.gptk = .stock(version: "4.0 beta 4")
        runner.gptkOriginalKept = nil
        runner.gptkCrossArchitecture = CrossArchitecture(source: .crossOver, originalKept: false)
    }
    model.setSelected(true, preview, in: .gptk)
    let item = try #require(model.reviewItems.first)
    #expect(
        item.replaces
            == "Replaces CrossOver's own D3DMetal 4.0 beta 4 in lib/apple_gptk. Where the release carries "
            + "CrossArchitecture, also replaces CrossOver's own in lib/apple_crossarchitecture.")
    #expect(
        item.keeps
            == "Keeps CrossOver's own GPTK in ~/Library/Application Support/Cuvee for Restore. If "
            + "CrossArchitecture is replaced, CrossOver's own is kept in ~/Library/Application Support/Cuvee for "
            + "Restore.")
    #expect(item.cannotKeep == nil)
}

@Test @MainActor func aGPTKInstallOverCuveesCrossArchitectureSaysWhatGoesThere() async throws {
    let model = await loaded { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.gptkOriginalKept = true
        runner.gptkCrossArchitecture = CrossArchitecture(source: .cuvee(release: "4.0 beta 4"), originalKept: true)
    }
    model.pickGPTKVersion(Sample.gptkVersions[1].id, for: try runner(model, preview))
    let item = try #require(model.reviewItems.first)
    #expect(
        item.replaces?.hasSuffix(
            "Replaces Cuvee's CrossArchitecture from GPTK 4.0 beta 4 in lib/apple_crossarchitecture: with the "
                + "release's, or with CrossOver's own where the release carries none.") == true)
    #expect(item.keeps?.contains("CrossArchitecture") != true)
    #expect(item.cannotKeep == nil)
}

@Test @MainActor func aGPTKInstallOverAnotherCrossArchitectureCannotKeepIt() async throws {
    let model = await loaded { runner in
        guard runner.path == Sample.crossOverPreview else { return }
        runner.gptk = .stock(version: "4.0 beta 4")
        runner.gptkCrossArchitecture = CrossArchitecture(source: .other, originalKept: false)
    }
    model.setSelected(true, preview, in: .gptk)
    let item = try #require(model.reviewItems.first)
    #expect(item.replaces?.hasSuffix("lib/apple_crossarchitecture, which is not CrossOver's own.") == true)
    #expect(item.keeps?.contains("CrossArchitecture") != true)
    #expect(
        item.cannotKeep
            == "The CrossArchitecture in place is not CrossOver's own: it is not kept, and Restore cannot bring it "
            + "back.")
}

@Test func theGPTKRowSaysWhatCrossArchitectureFolderHolds() {
    var runner = Runner(
        kind: .crossover, name: "CrossOver", path: URL(filePath: "/Apps/CrossOver.app"), version: nil,
        wine: .original)
    #expect(runner.gptkCrossArchitectureNote == nil)
    for (source, holds) in [
        (CrossArchitecture.Source.crossOver, "CrossOver's own CrossArchitecture"),
        (.cuvee(release: "4.0 beta 4"), "Apple's CrossArchitecture from GPTK 4.0 beta 4, put in by Cuvee"),
        (.other, "a CrossArchitecture that is not CrossOver's own"),
    ] {
        runner.gptkCrossArchitecture = CrossArchitecture(source: source, originalKept: false)
        #expect(
            runner.gptkCrossArchitectureNote
                == "lib/apple_crossarchitecture holds \(holds). A GPTK release that carries CrossArchitecture "
                + "changes it together with lib/apple_gptk.")
    }
}
