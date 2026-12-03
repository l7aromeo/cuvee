import Foundation
import Testing

@testable import CuveeKit

// The downloads kept for reuse: how much space they take, read with every
// check of the disk, a download used again instead of fetched, and Clear
// Downloads.

private let signedIn = AppleSession(
    cookies: [SessionCookie(name: "myacinfo", value: "x", domain: ".apple.com")], signedInAt: .distantPast)

@MainActor
private func model(_ engine: any PatchEngine = PreviewEngine(scenario: .typical, stepDelay: .zero)) async -> AppModel {
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(signedIn), termsStore: MemoryTermsStore(accepted: true),
        isSampleData: true)
    await model.refresh()
    return model
}

/// Installs the chosen DXMT build into CrossOver Preview.
@MainActor
private func installDXMT(_ model: AppModel) async {
    model.setSelected(true, Sample.crossOverPreview, in: .dxmt)
    await model.apply()
}

@Test @MainActor func nothingKeptSaysSoAndOffersNothingToClear() async {
    let model = await model()
    #expect(model.keptDownloads == 0)
    #expect(model.keptDownloadsLine == "No downloads are kept. " + AppModel.keptDownloadsWhy)
    #expect(!model.canClearKeptDownloads)
}

@Test @MainActor func aDownloadIsKeptAndItsSpaceShown() async {
    let model = await model()
    await installDXMT(model)
    let size = UInt64(PreviewEngine.dxmtArchiveSize)
    #expect(model.keptDownloads == size)
    #expect(
        model.keptDownloadsLine == "Kept downloads take \(AppModel.size(size)). " + AppModel.keptDownloadsWhy)
    #expect(model.canClearKeptDownloads)
}

@Test @MainActor func aKeptDownloadIsUsedAgainAndActivitySaysSo() async {
    let model = await model()
    await installDXMT(model)
    #expect(!model.log.contains { $0.text.hasPrefix("Reusing") })
    await installDXMT(model)
    #expect(model.log.contains { $0.text == "Reusing DXMT v0.80 kept in Downloads" })
    #expect(model.keptDownloads == UInt64(PreviewEngine.dxmtArchiveSize))
}

@Test @MainActor func clearingFreesTheSpaceAndSaysHowMuch() async {
    let model = await model()
    await installDXMT(model)
    await model.clearKeptDownloads()
    let freed = AppModel.size(UInt64(PreviewEngine.dxmtArchiveSize))
    #expect(model.log.last?.text == "Cleared the kept downloads, freeing \(freed)")
    #expect(model.keptDownloads == 0)
    #expect(!model.canClearKeptDownloads)
    await installDXMT(model)
    #expect(!model.log.contains { $0.text.hasPrefix("Reusing") })
}

@Test func theSampleKeepsTheLastTwoOfEachKind() async throws {
    let engine = PreviewEngine(scenario: .typical, stepDelay: .zero)
    for build in Sample.dxmtBuilds.prefix(3) {
        let job = Job.installDXMT(build: build, d3d12: false, runners: [Sample.crossOverPreview], bottles: [])
        for try await _ in engine.run(job) {}
    }
    #expect(try await engine.keptDownloadsSize() == 2 * UInt64(PreviewEngine.dxmtArchiveSize))
}

@Test @MainActor func aClearThatFailsSaysWhy() async {
    let model = await model(KeptEngine(size: 5, clearing: .failed("Disk is locked.")))
    await model.clearKeptDownloads()
    let why = "The kept downloads could not be cleared: \(EngineError.failed("Disk is locked.").localizedDescription)"
    #expect(model.notice == why)
    #expect(model.log.last?.text == why)
    #expect(model.keptDownloads == 5)
}

@Test @MainActor func aSizeThatCannotBeReadShowsNoLine() async {
    let model = await model(KeptEngine(size: nil, clearing: nil))
    #expect(model.keptDownloads == nil)
    #expect(model.keptDownloadsLine == nil)
    #expect(!model.canClearKeptDownloads)
}

@Test func theRealEngineSizesAndClearsWhatItKept() async throws {
    let world = try MadeUpWorld()
    let entry = world.home.appending(
        path: "Library/Application Support/Cuvee/Downloads/Kept/GPTK/Sample", directoryHint: .isDirectory)
    try FileManager.default.createDirectory(at: entry, withIntermediateDirectories: true)
    try Data(count: 300).write(to: entry.appending(path: "GPTK.dmg"))
    let engine = world.engine
    #expect(try await engine.keptDownloadsSize() == 300)
    #expect(try await engine.clearKeptDownloads() == 300)
    #expect(try await engine.keptDownloadsSize() == 0)
}

/// An engine with nothing installed whose kept downloads take `size`
/// bytes, or cannot be read when nil; clearing fails with `clearing`.
private struct KeptEngine: PatchEngine {
    let size: UInt64?
    let clearing: EngineError?

    func listRunners() async throws -> [Runner] { [] }
    func inspectRunner(at url: URL) async throws -> Runner { throw EngineError.notImplemented("") }
    func listBottles() async throws -> [Bottle] { [] }
    func inspectBottle(at url: URL) async throws -> Bottle { throw EngineError.notImplemented("") }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { AsyncThrowingStream { $0.finish() } }

    func keptDownloadsSize() async throws -> UInt64 {
        guard let size else { throw EngineError.failed("Unreadable.") }
        return size
    }

    func clearKeptDownloads() async throws -> UInt64 {
        if let clearing { throw clearing }
        return size ?? 0
    }
}
