import Foundation
import Testing

@testable import CuveeKit

// A bottle's GPTK and DXMT rows copy Cuvee's builds from their page's CrossOver. Beside
// a CrossOver with only its own GPTK and DXMT, the rows say that Cuvee's is
// what they need and where to get it; a bottle whose copies CrossOver put
// back says so on the row, with the step that works now, and never offers a
// tick the row cannot take.

private let crossOver = URL(filePath: "/made-up/Applications/CrossOver.app")
private let latest = DXMTBuild(
    source: .release(tag: "v0.80"), date: Date(timeIntervalSince1970: 1_800_000_000), subject: "v0.80",
    carriesD3D12: true)
private let shippedCrossOver = Runner(
    kind: .crossover, name: "CrossOver", path: crossOver, version: "26.3.0", wine: .original,
    gptk: .stock(version: "3.0"), dxmt: .stock(version: nil))

private let gptkWaits = "Copies Cuvee's GPTK from CrossOver: tick Game Porting Toolkit in Components first."
private let dxmtWaits = "Copies Cuvee's DXMT from CrossOver: tick DXMT in Components first."
private let gptkPutBackWaits =
    "CrossOver put its own nvapi64.dll and nvngx.dll back when it updated this bottle. "
    + "To copy GPTK's again, tick Game Porting Toolkit in Components first."
private let gptkPutBackTicks =
    "CrossOver put its own nvapi64.dll and nvngx.dll back when it updated this bottle. "
    + "Ticking the row copies GPTK's again."
private let dxmtPutBackWaits =
    "CrossOver put its own nvapi64.dll and nvngx.dll back when it updated this bottle. "
    + "To copy DXMT's again, tick DXMT in Components first."
private let dxmtPutBackTicks =
    "CrossOver put its own nvapi64.dll and nvngx.dll back when it updated this bottle. "
    + "Ticking the row copies DXMT's again."
private let putBackAlone = "CrossOver put its own nvapi64.dll and nvngx.dll back when it updated this bottle."

/// A disk with the runners and bottles the test gives, and DXMT's listing
/// of one release.
private struct Disk: PatchEngine {
    let runners: [Runner]
    let bottles: [Bottle]

    func listRunners() async throws -> [Runner] { runners }
    func inspectRunner(at url: URL) async throws -> Runner {
        guard let runner = runners.first(where: { $0.path == url }) else {
            throw EngineError.notImplemented("no runner there")
        }
        return runner
    }
    func listBottles() async throws -> [Bottle] { bottles }
    func inspectBottle(at url: URL) async throws -> Bottle {
        guard let bottle = bottles.first(where: { $0.path == url }) else {
            throw EngineError.notImplemented("no bottle there")
        }
        return bottle
    }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: [latest]) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { AsyncThrowingStream { $0.finish() } }
}

/// A CrossOver bottle using `copier`'s backend, its copies there or, for
/// `putBack`, replaced by CrossOver's own placeholders.
private func bottle(_ copier: DLLCopier, putBack: Bool, unreadable: String? = nil) -> Bottle {
    func dll(_ name: String) -> WinePart {
        putBack
            ? WinePart(name, .reverted, copier: copier, crossOverPutBack: true)
            : WinePart(name, .original)
    }
    return Bottle(
        name: "Games", path: URL(filePath: "/made-up/Bottles/Games", directoryHint: .isDirectory),
        runner: .crossover, backend: copier == .gptk ? .d3dmetal : .dxmt, identity: .set,
        gptk: .absent,
        mirrorParts: [WinePart("Trusted root", putBack ? .patched : .original), dll("nvapi64.dll"), dll("nvngx.dll")],
        unreadable: unreadable)
}

@MainActor private func loaded(
    _ bottle: Bottle, on runner: Runner = shippedCrossOver
) async throws -> (AppModel, Bottle) {
    let model = AppModel(
        engine: Disk(runners: [runner], bottles: [bottle]), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.refresh()
    return (model, try #require(model.bottles.first))
}

/// The page showing the bottle: its CrossOver's.
@MainActor private func page(_ model: AppModel) throws -> Runner {
    try #require(model.runners.first)
}

/// Every line a row can show or put in its popover.
@MainActor private func everyLine(_ model: AppModel, _ bottle: Bottle, _ section: PatchSection) throws -> [String] {
    var lines = model.bottleNotes(of: bottle, in: section, on: try page(model))
    if case .unavailable(let reason) = model.eligibility(of: bottle, in: section, on: try page(model)) {
        lines.insert(reason, at: 0)
    }
    return lines + bottle.details(of: section == .gptk ? .gptk : .dxmt)
}

// MARK: - Waiting on a CrossOver

@Test @MainActor func aGPTKBottleBesideShippedGPTKNamesCuveesAndTheComponentsStep() async throws {
    let (model, shown) = try await loaded(bottle(.gptk, putBack: false))
    #expect(model.eligibility(of: shown, in: .gptk, on: try page(model)) == .unavailable(gptkWaits))
}

@Test @MainActor func aDXMTBottleBesideShippedDXMTNamesCuveesAndTheComponentsStep() async throws {
    let (model, shown) = try await loaded(bottle(.dxmt, putBack: false))
    #expect(model.eligibility(of: shown, in: .dxmt, on: try page(model)) == .unavailable(dxmtWaits))
}

// MARK: - Put back by CrossOver

@Test @MainActor func aGPTKBottlePutBackWithNoCuveeGPTKSaysWhatHappenedAndTheStep() async throws {
    let (model, shown) = try await loaded(bottle(.gptk, putBack: true))
    #expect(model.eligibility(of: shown, in: .gptk, on: try page(model)) == .unavailable(gptkPutBackWaits))
    #expect(try !everyLine(model, shown, .gptk).contains { $0.contains("Ticking the row") })
}

@Test @MainActor func aGPTKBottlePutBackOffersTheTickOnceACrossOverGetsCuveesGPTK() async throws {
    let (model, _) = try await loaded(bottle(.gptk, putBack: true))
    model.setSelected(true, crossOver, in: .gptk)
    let shown = try #require(model.bottles.first)
    #expect(model.eligibility(of: shown, in: .gptk, on: try page(model)).canTick)
    #expect(model.bottleNotes(of: shown, in: .gptk, on: try page(model)).first == gptkPutBackTicks)
    #expect(try everyLine(model, shown, .gptk).filter { $0.hasPrefix("CrossOver put") } == [gptkPutBackTicks])
}

@Test @MainActor func aDXMTBottlePutBackWithNoCuveeDXMTSaysWhatHappenedAndTheStep() async throws {
    let (model, shown) = try await loaded(bottle(.dxmt, putBack: true))
    #expect(model.eligibility(of: shown, in: .dxmt, on: try page(model)) == .unavailable(dxmtPutBackWaits))
    #expect(try !everyLine(model, shown, .dxmt).contains { $0.contains("Ticking the row") })
}

@Test @MainActor func aDXMTBottlePutBackOffersTheTickOnceACrossOverGetsCuveesDXMT() async throws {
    let (model, _) = try await loaded(bottle(.dxmt, putBack: true))
    model.setSelected(true, crossOver, in: .dxmt)
    let shown = try #require(model.bottles.first)
    #expect(model.eligibility(of: shown, in: .dxmt, on: try page(model)).canTick)
    #expect(
        model.bottleNotes(of: shown, in: .dxmt, on: try page(model)) == [
            dxmtPutBackTicks, model.nvidiaExtensionNote(of: shown),
        ])
}

@Test @MainActor func aPutBackRowHeldForAnotherReasonOffersNoStep() async throws {
    // Cuvee's GPTK is on the CrossOver, but the bottle cannot be read: the
    // row says why, and the put-back line promises nothing.
    var cuvees = shippedCrossOver
    cuvees.gptk = .installed(version: "4.0 beta 3")
    let (model, shown) = try await loaded(bottle(.gptk, putBack: true, unreadable: "made-up error"), on: cuvees)
    #expect(!model.eligibility(of: shown, in: .gptk, on: try page(model)).canTick)
    #expect(model.putBackLine(of: shown, in: .gptk, on: try page(model)) == putBackAlone)
    #expect(try !everyLine(model, shown, .gptk).contains { $0.contains("Ticking the row") })
}

@Test @MainActor func aBottleCrossOverPutNothingBackInHasNoPutBackLine() async throws {
    let (model, shown) = try await loaded(bottle(.gptk, putBack: false))
    #expect(model.putBackLine(of: shown, in: .gptk, on: try page(model)) == nil)
    #expect(model.bottleNotes(of: shown, in: .gptk, on: try page(model)).isEmpty)
}

// MARK: - The NVIDIA extension

@Test @MainActor func aDXMTBottlesDXMTRowAloneNotesTheNVIDIAExtension() async throws {
    let (model, shown) = try await loaded(bottle(.dxmt, putBack: false))
    #expect(model.bottleNotes(of: shown, in: .dxmt, on: try page(model)) == [model.nvidiaExtensionNote(of: shown)])
    #expect(model.bottleNotes(of: shown, in: .gptk, on: try page(model)).isEmpty)
}

@Test @MainActor func aD3DMetalBottlesDXMTRowHasNoExtensionNote() async throws {
    let (model, shown) = try await loaded(bottle(.gptk, putBack: false))
    #expect(model.bottleNotes(of: shown, in: .dxmt, on: try page(model)).isEmpty)
}
