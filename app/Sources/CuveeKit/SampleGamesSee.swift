import Foundation

// What games see in the sample, modelled on the developer Mac's readings:
// CrossOver Preview still on the earlier identity, with apple_gptk's DXGI
// on the RTX 4090's id and DXMT's NVAPI saying RTX 4090, and a DXMT bottle
// whose NVAPI says RTX 4090 under a Wine that says RTX 5090. A bottle is
// read as each CrossOver runs it, with that CrossOver's Wine.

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
                    driver: earlierWindowsDriver, whyUnknown: nameFromBottle, disagreement: gptkDXGIDisagrees),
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
                LayerReading(
                    layer: .nvapi, backend: .dxmt, source: "lib/dxmt", card: rtx4090.short,
                    driver: "999.99 (r57218_000)", disagreement: dxmtNVAPIDisagrees),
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
            return GamesSee(readings: [
                wine, dxgi,
                // DXMT's shipped NVAPI disagrees only with a Wine that
                // names a card.
                LayerReading(
                    layer: .nvapi, backend: .dxmt, source: "lib/dxmt", card: rtx4090.short,
                    driver: "999.99 (r57218_000)", disagreement: wine.card == nil ? nil : dxmtNVAPIDisagrees),
            ])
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
