import Foundation

// What games see in the sample, modelled on the developer Mac's readings:
// CrossOver Preview still on the earlier identity, with apple_gptk's DXGI
// on the RTX 4090's id. DXMT's NVAPI, in lib/dxmt and in a DXMT bottle that
// loads it, says RTX 4090 as DXMT ships it and the runner's card once the
// runner's DXMT is Cuvee's. A bottle is read as each CrossOver runs it, with
// that CrossOver's Wine.

extension PreviewEngine {
    public func gamesSee(runner url: URL) async throws -> GamesSee {
        try await self.pause()
        guard let runner = runners.first(where: { $0.path == url }) else {
            throw EngineError.failed("\(url.lastPathComponent) is not a runner.")
        }
        return Sample.gamesSee(of: runner)
    }

    public func gamesSee(bottle url: URL, runner: URL) async throws -> GamesSee {
        try await self.pause()
        guard let bottle = bottles.first(where: { $0.path == url }) else {
            throw EngineError.failed("\(url.lastPathComponent) is not a bottle.")
        }
        guard let crossOver = runners.first(where: { $0.path == runner && $0.kind == bottle.runner }) else {
            throw EngineError.failed("\(runner.lastPathComponent) is not a CrossOver that runs bottles.")
        }
        return Sample.gamesSee(of: bottle, under: crossOver)
    }
}

extension Sample {
    /// The cards the sample's identities name, with their PCI device ids.
    static let rtx5090 = (name: "NVIDIA GeForce RTX 5090", short: "RTX 5090", id: UInt16(0x2B85))
    static let rtx4090 = (name: "NVIDIA GeForce RTX 4090", short: "RTX 4090", id: UInt16(0x2684))
    /// Windows' driver version Cuvee's identity reports, and the earlier
    /// scripts' (621.24).
    static let windowsDriver = "32.0.19.9999"
    static let earlierWindowsDriver = "32.0.16.2124"
    /// NVAPI's driver version and branch as Cuvee's patch reports them.
    static let nvapiDriver = "999.99 (r999_99)"

    /// What DXMT's NVAPI answers as shipped: driver 999.99 on its NVAPI
    /// SDK's branch.
    static let shippedDXMTDriver = "999.99 (r57218_000)"
    static let noDXMT = "This runner has no DXMT."

    static let dxmtNVAPIDisagrees = "NVAPI says RTX 4090, while Wine says RTX 5090."
    static let gptkDXGIDisagrees = "DXGI reports device 10DE:2684 (RTX 4090), while Wine reports 10DE:2B85 (RTX 5090)."
    static let nameFromBottle = "D3DMetal takes the card's name from a bottle's D3DM_DEVICE_DESCRIPTION."
    static let dxmtPerBottle = "Each bottle sets what DXMT reports, in DXMT_CONFIG and DXMT_ENABLE_NVEXT."
    static let wineNamesMac = "Wine reports this Mac's own GPU, as Metal names it."

    static func gamesSee(of runner: Runner) -> GamesSee {
        let wine = wineReading(runner)
        switch runner.kind {
        case .crossover where runner.wine == .patchedEarlierIdentity:
            return GamesSee(readings: [
                wine,
                LayerReading(
                    layer: .dxgi, backend: .d3dmetal, source: "apple_gptk", deviceID: rtx4090.id,
                    driver: earlierWindowsDriver, whyUnknown: nameFromBottle, disagreement: gptkDXGIDisagrees,
                    remedies: [.gpuIdentity]),
                LayerReading(
                    layer: .nvapi, backend: .d3dmetal, source: "apple_gptk", card: rtx5090.short,
                    driver: "621.24 (r616_41)"),
                LayerReading(
                    layer: .dxgi, backend: .d3dmetal, source: "apple_gptk3",
                    whyUnknown: "apple_gptk3's D3DMetal is neither the original nor a known patch."),
                LayerReading(
                    layer: .nvapi, backend: .d3dmetal, source: "apple_gptk3",
                    whyUnknown: "apple_gptk3's D3DMetal is neither the original nor a known patch."),
                LayerReading(layer: .dxgi, backend: .dxmt, source: "lib/dxmt", whyUnknown: dxmtPerBottle),
                dxmtNVAPI(of: runner, under: wine),
            ])
        case .crossover:
            let card = runner.wine == .patched ? rtx5090 : nil
            return GamesSee(readings: [
                wine,
                LayerReading(
                    layer: .dxgi, backend: .d3dmetal, source: "apple_gptk", deviceID: card?.id,
                    driver: card.map { _ in windowsDriver }, whyUnknown: nameFromBottle),
                LayerReading(
                    layer: .nvapi, backend: .d3dmetal, source: "apple_gptk", card: card?.short,
                    driver: card.map { _ in nvapiDriver }, whyUnknown: card == nil ? wineNamesMac : nil),
                LayerReading(layer: .dxgi, backend: .dxmt, source: "lib/dxmt", whyUnknown: dxmtPerBottle),
                dxmtNVAPI(of: runner, under: wine),
            ])
        case .yaagl:
            let card = runner.wine == .patched ? rtx4090 : nil
            return GamesSee(readings: [
                wine,
                LayerReading(
                    layer: .dxgi, backend: .dxmt, source: "dxmt.conf", card: card?.name, deviceID: card?.id,
                    driver: card.map { _ in windowsDriver },
                    whyUnknown: card == nil ? "DXMT reports this Mac's own GPU, as Metal names it." : nil),
                LayerReading(
                    layer: .nvapi, backend: .dxmt, source: "dxmt", card: card?.short,
                    driver: card.map { _ in nvapiDriver },
                    whyUnknown: card == nil ? "NVAPI finds no NVIDIA GPU, because DXMT's NVIDIA mode is off." : nil),
            ])
        }
    }

    static func gamesSee(of bottle: Bottle, under crossOver: Runner) -> GamesSee {
        let wine = wineReading(crossOver)
        let card = bottle.identity == .set ? rtx5090 : nil
        let dxgi = LayerReading(
            layer: .dxgi, backend: bottle.backend, source: "cxbottle.conf", card: card?.name, deviceID: card?.id,
            driver: card.map { _ in windowsDriver }, whyUnknown: card == nil ? wineNamesMac : nil)
        switch bottle.backend {
        case .dxmt:
            // The bottle's placeholder nvapi64.dll loads lib/dxmt's.
            return GamesSee(readings: [wine, dxgi, dxmtNVAPI(of: crossOver, under: wine)])
        case .d3dmetal:
            return GamesSee(readings: [
                wine, dxgi,
                LayerReading(
                    layer: .nvapi, backend: .d3dmetal, source: "apple_gptk", card: card?.short,
                    driver: card.map { _ in nvapiDriver },
                    whyUnknown: card == nil ? "nvapi64.dll is not in the bottle, so games find no NVAPI." : nil),
            ])
        case .other, .unset:
            return GamesSee(readings: [
                wine,
                LayerReading(
                    layer: .dxgi, backend: bottle.backend, whyUnknown: "This bottle sets no graphics backend."),
            ])
        }
    }

    /// The NVAPI in a CrossOver's lib/dxmt: the RTX 4090 DXMT ships, or
    /// the runner's card once its DXMT is Cuvee's, since Cuvee installs
    /// DXMT with that NVAPI patched. It reads the state the DXMT row shows.
    static func dxmtNVAPI(of crossOver: Runner, under wine: LayerReading) -> LayerReading {
        guard dxmtIsThere(crossOver.dxmt) else {
            return LayerReading(layer: .nvapi, backend: .dxmt, whyUnknown: noDXMT)
        }
        let cuvees = AppModel.isCuveeInstall(crossOver.dxmt)
        let (card, driver) = cuvees ? (rtx5090.short, nvapiDriver) : (rtx4090.short, shippedDXMTDriver)
        let disagreement = nvapiDisagreement(card: card, driver: driver, wine: wine)
        // As the engine's rule 7: a Wine behind the identity first, then
        // the runner's DXMT for an NVAPI as shipped.
        let remedies: [Remedy] =
            disagreement == nil
            ? [] : (crossOver.wine == .patchedEarlierIdentity ? [.gpuIdentity] : []) + (cuvees ? [] : [.dxmt])
        return LayerReading(
            layer: .nvapi, backend: .dxmt, source: "lib/dxmt", card: card, driver: driver,
            disagreement: disagreement, remedies: remedies)
    }

    /// Whether a runner has a DXMT folder for its NVAPI to be read from.
    private static func dxmtIsThere(_ state: ComponentState) -> Bool {
        switch state {
        case .absent, .notApplicable: return false
        default: return true
        }
    }

    /// The engine's rule for an NVAPI row against Wine's: its card against
    /// the short name of Wine's, then its driver number against Wine's. A
    /// Wine that names no card is not judged against.
    static func nvapiDisagreement(card: String, driver: String, wine: LayerReading) -> String? {
        guard let wineCard = wine.card else { return nil }
        let expected = [rtx5090, rtx4090].first { $0.name == wineCard }?.short ?? wineCard
        var said: [String] = []
        if card != expected { said.append("NVAPI says \(card), while Wine says \(expected).") }
        if let wineDriver = wine.driver, let ours = driverNumber(driver), let theirs = driverNumber(wineDriver),
            ours != theirs
        {
            said.append("NVAPI reports driver \(driver), while Wine reports \(wineDriver).")
        }
        return said.isEmpty ? nil : said.joined(separator: " ")
    }

    /// A driver version as one number, as the engine compares them: NVAPI's
    /// `999.99` and Windows' `32.0.19.9999` both read 99999.
    static func driverNumber(_ text: String) -> Int? {
        let groups = (text.split(separator: " ").first ?? "").split(separator: ".", omittingEmptySubsequences: false)
        let digits: String
        if groups.count == 2, groups[1].count == 2 {
            digits = String(groups[0] + groups[1])
        } else if groups.count == 4, groups[3].count == 4, let last = groups[2].last {
            digits = String(last) + groups[3]
        } else {
            return nil
        }
        return digits.allSatisfy { ("0"..."9").contains($0) } ? Int(digits) : nil
    }

    /// Wine's device list for a runner, by its Wine's state.
    private static func wineReading(_ runner: Runner) -> LayerReading {
        let card = runner.kind == .yaagl ? rtx4090 : rtx5090
        switch runner.wine {
        case .patched:
            return LayerReading(
                layer: .wine, source: "winemac.so", card: card.name, deviceID: card.id, driver: windowsDriver)
        case .patchedEarlierIdentity:
            return LayerReading(
                layer: .wine, source: "winemac.so", card: card.name, deviceID: card.id, driver: earlierWindowsDriver)
        default:
            return LayerReading(layer: .wine, source: "winemac.so", whyUnknown: wineNamesMac)
        }
    }
}
