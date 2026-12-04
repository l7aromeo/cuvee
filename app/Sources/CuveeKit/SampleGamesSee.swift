import Foundation

// What games see in the sample, modelled on the developer Mac's readings:
// CrossOver Preview still on the earlier identity, with apple_gptk's DXGI
// on the RTX 4090's id. DXMT's NVAPI, in lib/dxmt and in a DXMT bottle that
// loads it, says RTX 4090 as DXMT ships it and the card it was installed
// with once the runner's DXMT is Cuvee's. A bottle is read as each
// CrossOver runs it, with that CrossOver's Wine. Remedies lead toward the
// card picked for the runner, as the engine's do.

extension PreviewEngine {
    public func gamesSee(runner url: URL, card: Card) async throws -> GamesSee {
        try await self.pause()
        guard let runner = runners.first(where: { $0.path == url }) else {
            throw EngineError.failed("\(url.lastPathComponent) is not a runner.")
        }
        return Sample.told(Sample.gamesSee(of: runner, picked: card))
    }

    public func gamesSee(bottle url: URL, runner: URL, card: Card) async throws -> GamesSee {
        try await self.pause()
        guard let bottle = bottles.first(where: { $0.path == url }) else {
            throw EngineError.failed("\(url.lastPathComponent) is not a bottle.")
        }
        guard let crossOver = runners.first(where: { $0.path == runner && $0.kind == bottle.runner }) else {
            throw EngineError.failed("\(runner.lastPathComponent) is not a CrossOver that runs bottles.")
        }
        return Sample.told(Sample.gamesSee(of: bottle, under: crossOver, picked: card))
    }
}

extension Sample {
    /// Each card's PCI device id, as the engine's identity table cites it.
    static func deviceID(_ card: Card) -> UInt16 {
        switch card {
        case .rtx4090: 0x2684
        case .rtx5090: 0x2B85
        case .rtx4070: 0x2786
        case .rtx4080: 0x2704
        }
    }

    /// The card a runner of `kind` patched before cards could be picked
    /// reads as: CrossOver's identity was the RTX 5090, Yaagl's the 4090.
    static func legacyCard(_ kind: RunnerKind) -> Card {
        kind == .yaagl ? .rtx4090 : .rtx5090
    }

    /// The card a runner's patched Wine reports.
    static func wineCard(_ runner: Runner) -> Card { runner.card ?? legacyCard(runner.kind) }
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

    static let dxmtNVAPIDisagrees = "DXMT's NVAPI says RTX 4090, while Wine says RTX 5090."
    /// Why the engine leaves a DXMT build's NVAPI as it ships.
    static let nameFoundTwice = "its card name is found 2 times"
    static let nvapiLeftAsIs = "Cuvee leaves this nvapi64.dll as it is, because \(nameFoundTwice)."
    static let gptkDXGIDisagrees =
        "D3DMetal's DXGI reports device 10DE:2684 (RTX 4090), while Wine reports 10DE:2B85 (RTX 5090)."
    static let nameFromBottle = "D3DMetal takes the card's name from a bottle's D3DM_DEVICE_DESCRIPTION."
    static let dxmtPerBottle = "Each bottle sets what DXMT reports, in DXMT_CONFIG and DXMT_ENABLE_NVEXT."
    static let wineNamesMac = "Wine reports this Mac's own GPU, as Metal names it."
    static let dxmtNamesMac = "DXMT reports this Mac's own GPU, as Metal names it."
    /// What a reading naming the Mac's own GPU tells, as the engine says it.
    static let macGPU = "This Mac's GPU"
    /// Why the GPU identity leaves the developer Mac's apple_gptk3 out.
    static let gptk3LeftOut =
        "NVAPI display driver version: the bytes at 0x17c585 are neither the original nor a known patch"
    /// What D3DMetal as Apple ships it tells: the RTX 4090's id in DXGI,
    /// and its name and driver in NVAPI.
    static let shippedD3DMetalDriver = "32.0.16.1656"
    static let shippedD3DMetalNVAPIDriver = "576.02 (r616_41)"
    static let gptkDXGIDisagreesWithMac =
        "D3DMetal's DXGI reports an NVIDIA card, 10DE:2684 (RTX 4090), while Wine reports this Mac's own GPU."
    static func nvapiDisagreesWithMac(_ card: String, backend: GraphicsBackend) -> String {
        "\(subject(.nvapi, backend)) says \(card), while Wine reports this Mac's own GPU."
    }

    /// Who tells games what a reading reads, as the engine's sentences name
    /// it: the layer, after the backend serving it when there is one.
    static func subject(_ layer: GamesSeeLayer, _ backend: GraphicsBackend?) -> String {
        switch backend {
        case nil, .unset?: layer.title
        case let backend?: "\(backend.title)'s \(layer.title)"
        }
    }

    /// `seen` with what each reading tells, in the engine's few words, where
    /// the sample did not say: a card's short name, this Mac's GPU, or the
    /// device's ids.
    static func told(_ seen: GamesSee) -> GamesSee {
        GamesSee(
            readings: seen.readings.map { reading in
                var reading = reading
                reading.tells = reading.tells ?? tells(reading)
                return reading
            })
    }

    private static func tells(_ reading: LayerReading) -> String? {
        if let card = reading.card { return Card.allCases.first { $0.fullName == card }?.title ?? card }
        if reading.whyUnknown == wineNamesMac || reading.whyUnknown == dxmtNamesMac { return macGPU }
        guard let id = reading.deviceID else { return nil }
        return Card.allCases.first { deviceID($0) == id }?.title ?? String(format: "10DE:%04X", id)
    }

    static func gamesSee(of runner: Runner, picked: Card) -> GamesSee {
        let wine = wineReading(runner)
        switch runner.kind {
        case .crossover where wine.unsupported != nil:
            // Nothing is judged against a Wine the engine cannot read.
            let folders =
                runner.gptkFolders.isEmpty ? [GPTKFolder(name: "apple_gptk", version: nil)] : runner.gptkFolders
            let d3dmetal = folders.map { d3dmetalReadings(of: $0, in: runner) }
            return GamesSee(
                readings: [wine] + d3dmetal.map(\.dxgi) + d3dmetal.map(\.nvapi) + [
                    LayerReading(layer: .dxgi, backend: .dxmt, source: "lib/dxmt", whyUnknown: dxmtPerBottle),
                    dxmtNVAPI(of: runner, under: wine, picked: picked),
                ])
        case .crossover where runner.wine == .patchedEarlierIdentity:
            // The developer Mac's apple_gptk3, a D3DMetal the engine knows no
            // build of.
            let gptk3 = d3dmetalReadings(
                of: runner.gptkFolders.first { $0.name == "apple_gptk3" }
                    ?? GPTKFolder(name: "apple_gptk3", version: "3.0", identity: .unsupported(reason: gptk3LeftOut)),
                in: runner)
            return GamesSee(readings: [
                wine,
                LayerReading(
                    layer: .dxgi, backend: .d3dmetal, source: "apple_gptk", deviceID: deviceID(.rtx4090),
                    driver: earlierWindowsDriver, whyUnknown: nameFromBottle, disagreement: gptkDXGIDisagrees,
                    remedies: [.gpuIdentity]),
                LayerReading(
                    layer: .nvapi, backend: .d3dmetal, source: "apple_gptk", card: Card.rtx5090.title,
                    driver: "621.24 (r616_41)"),
                gptk3.dxgi, gptk3.nvapi,
                LayerReading(layer: .dxgi, backend: .dxmt, source: "lib/dxmt", whyUnknown: dxmtPerBottle),
                dxmtNVAPI(of: runner, under: wine, picked: picked),
            ])
        case .crossover where runner.wine != .patched:
            // Wine and D3DMetal as shipped: D3DMetal tells the RTX 4090 while
            // Wine tells the Mac's own GPU, as the engine's rule 6 judges it.
            return GamesSee(readings: [
                wine,
                LayerReading(
                    layer: .dxgi, backend: .d3dmetal, source: "apple_gptk", deviceID: deviceID(.rtx4090),
                    driver: shippedD3DMetalDriver, whyUnknown: nameFromBottle,
                    disagreement: gptkDXGIDisagreesWithMac, remedies: [.gpuIdentity]),
                LayerReading(
                    layer: .nvapi, backend: .d3dmetal, source: "apple_gptk", card: Card.rtx4090.title,
                    driver: shippedD3DMetalNVAPIDriver,
                    disagreement: nvapiDisagreesWithMac(Card.rtx4090.title, backend: .d3dmetal),
                    remedies: [.gpuIdentity]),
                LayerReading(layer: .dxgi, backend: .dxmt, source: "lib/dxmt", whyUnknown: dxmtPerBottle),
                dxmtNVAPI(of: runner, under: wine, picked: picked),
            ])
        case .crossover:
            let card = wineCard(runner)
            return GamesSee(readings: [
                wine,
                LayerReading(
                    layer: .dxgi, backend: .d3dmetal, source: "apple_gptk", deviceID: deviceID(card),
                    driver: windowsDriver, whyUnknown: nameFromBottle),
                LayerReading(
                    layer: .nvapi, backend: .d3dmetal, source: "apple_gptk", card: card.title,
                    driver: nvapiDriver),
                LayerReading(layer: .dxgi, backend: .dxmt, source: "lib/dxmt", whyUnknown: dxmtPerBottle),
                dxmtNVAPI(of: runner, under: wine, picked: picked),
            ])
        case .yaagl:
            let card = runner.wine == .patched ? wineCard(runner) : nil
            return GamesSee(readings: [
                wine,
                LayerReading(
                    layer: .dxgi, backend: .dxmt, source: "dxmt.conf", card: card?.fullName,
                    deviceID: card.map(deviceID),
                    driver: card.map { _ in windowsDriver },
                    whyUnknown: card == nil ? dxmtNamesMac : nil),
                LayerReading(
                    layer: .nvapi, backend: .dxmt, source: "dxmt", card: card?.title,
                    driver: card.map { _ in nvapiDriver },
                    whyUnknown: card == nil ? "NVAPI finds no NVIDIA GPU, because DXMT's NVIDIA mode is off." : nil),
            ])
        }
    }

    static func gamesSee(of bottle: Bottle, under crossOver: Runner, picked: Card) -> GamesSee {
        let wine = wineReading(crossOver)
        let card = bottle.identity == .set ? bottle.card ?? legacyCard(.crossover) : nil
        var dxgi = LayerReading(
            layer: .dxgi, backend: bottle.backend, source: "cxbottle.conf", card: card?.fullName,
            deviceID: card.map(deviceID),
            driver: card.map { _ in windowsDriver }, whyUnknown: card == nil ? dxmtNamesMac : nil)
        if bottle.backend == .d3dmetal, card == nil {
            // D3DMetal as shipped tells its own table's RTX 4090.
            dxgi = LayerReading(
                layer: .dxgi, backend: .d3dmetal, source: "apple_gptk", deviceID: deviceID(.rtx4090),
                driver: shippedD3DMetalDriver, whyUnknown: nameFromBottle)
        }
        // A Wine naming the Mac's own GPU disagrees with a DXGI telling an
        // NVIDIA card, as the engine's rule 6 judges it.
        if wine.whyUnknown == wineNamesMac, let id = dxgi.deviceID {
            let named = Card.allCases.first { deviceID($0) == id }.map { " (\($0.title))" } ?? ""
            dxgi.disagreement = String(
                format: "%@ reports an NVIDIA card, 10DE:%04X%@, while Wine reports this Mac's own GPU.",
                subject(.dxgi, dxgi.backend), id, named)
            dxgi.remedies = [.gpuIdentity]
        }
        switch bottle.backend {
        case .dxmt:
            // A copy of a build Cuvee does not know in system32 is read as
            // it stands, as is DXMT's copy Cuvee put there; the placeholder
            // CrossOver puts there loads lib/dxmt's.
            if let reason = ownNVAPI(of: bottle) {
                return GamesSee(readings: [
                    wine, dxgi,
                    LayerReading(
                        layer: .nvapi, backend: .dxmt, source: "system32/nvapi64.dll", card: Card.rtx4090.title,
                        driver: shippedDXMTDriver,
                        leftAsIs: "Cuvee leaves this nvapi64.dll as it is, because \(reason).",
                        unsupported: UnsupportedFile(file: "nvapi64.dll", detail: reason)),
                ])
            }
            if hasDXMTCopies(bottle) {
                return GamesSee(readings: [wine, dxgi, copiedNVAPI(of: bottle, under: wine, picked: picked)])
            }
            return GamesSee(readings: [wine, dxgi, dxmtNVAPI(of: crossOver, under: wine, picked: picked)])
        case .d3dmetal:
            return GamesSee(readings: [
                wine, dxgi,
                LayerReading(
                    layer: .nvapi, backend: .d3dmetal, source: "apple_gptk", card: card?.title,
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

    /// Why the engine does not know the nvapi64.dll in `bottle`'s system32,
    /// when it does not.
    private static func ownNVAPI(of bottle: Bottle) -> String? {
        bottle.mirrorParts.lazy.compactMap { part -> String? in
            guard part.label == "nvapi64.dll", case .unrecognised(let reason) = part.state else { return nil }
            return reason
        }.first
    }

    /// The D3DMetal of `folder` in `crossOver`, as Apple ships it, or a
    /// build the engine does not know, as its status says.
    private static func d3dmetalReadings(of folder: GPTKFolder, in crossOver: Runner)
        -> (dxgi: LayerReading, nvapi: LayerReading)
    {
        let source = crossOver.path.appending(path: "Contents/SharedSupport/CrossOver/lib/\(folder.name)")
            .appending(path: "external/D3DMetal.framework/Versions/A/D3DMetal").path(percentEncoded: false)
        guard case .unsupported(let reason)? = folder.identity else {
            return (
                LayerReading(
                    layer: .dxgi, backend: .d3dmetal, source: source, deviceID: deviceID(.rtx4090),
                    driver: shippedD3DMetalDriver, whyUnknown: nameFromBottle),
                LayerReading(
                    layer: .nvapi, backend: .d3dmetal, source: source, card: Card.rtx4090.title,
                    driver: shippedD3DMetalNVAPIDriver)
            )
        }
        let detail = reason.hasPrefix(d3dmetalLabel) ? String(reason.dropFirst(d3dmetalLabel.count)) : reason
        let file = UnsupportedFile(file: "D3DMetal", detail: detail)
        let unknown = { (layer: GamesSeeLayer) in
            LayerReading(
                layer: layer, backend: .d3dmetal, source: source, whyUnknown: "D3DMetal: \(detail).", unsupported: file)
        }
        return (unknown(.dxgi), unknown(.nvapi))
    }

    /// How a GPTK folder's status names its D3DMetal before the reason.
    private static let d3dmetalLabel = "D3DMetal: "

    /// The NVAPI in a CrossOver's lib/dxmt: the RTX 4090 DXMT ships, or
    /// the card Cuvee installed DXMT with once its DXMT is Cuvee's, unless
    /// Cuvee left that build's NVAPI as it ships. It reads the state the
    /// DXMT row shows.
    static func dxmtNVAPI(of crossOver: Runner, under wine: LayerReading, picked: Card) -> LayerReading {
        guard dxmtIsThere(crossOver.dxmt) else {
            return LayerReading(layer: .nvapi, backend: .dxmt, whyUnknown: noDXMT)
        }
        let leftAsIs = crossOver.dxmtNotes.contains { $0.hasPrefix(BackendEngine.nvapiAsShippedPrefix) }
        let patched = AppModel.isCuveeInstall(crossOver.dxmt) && !leftAsIs
        let (card, driver) =
            patched
            ? ((crossOver.dxmtCard ?? legacyCard(.crossover)).title, nvapiDriver)
            : (Card.rtx4090.title, shippedDXMTDriver)
        let disagreement = nvapiDisagreement(card: card, driver: driver, backend: .dxmt, wine: wine)
        // As the engine's rule 7: Wine first when it is not on the picked
        // card, then the runner's DXMT when its NVAPI is not; by its rule 8,
        // an NVAPI Cuvee left is passed by picking its card or another build.
        var remedies: [Remedy] = []
        if disagreement != nil {
            if !wineTells(wine, picked) { remedies.append(.gpuIdentity) }
            if leftAsIs {
                if card != picked.title { remedies.append(.card(.rtx4090)) }
                remedies.append(.otherDXMTBuild)
            } else if card != picked.title || driverNumber(driver) != driverNumber(nvapiDriver) {
                remedies.append(.dxmt)
            }
        }
        return LayerReading(
            layer: .nvapi, backend: .dxmt, source: "lib/dxmt", card: card, driver: driver,
            disagreement: disagreement, remedies: remedies, leftAsIs: leftAsIs ? nvapiLeftAsIs : nil,
            unsupported: leftAsIs ? UnsupportedFile(file: "nvapi64.dll", detail: nameFoundTwice) : nil)
    }

    /// Whether the bottle holds DXMT's copies Cuvee put there, its
    /// nvapi64.dll among them: the sample writes them together.
    private static func hasDXMTCopies(_ bottle: Bottle) -> Bool {
        bottle.mirrorParts.contains { $0.copier == .dxmt }
    }

    /// The NVAPI of DXMT's copy in a bottle's system32, which games load in
    /// place of lib/dxmt's: the card it tells, or the RTX 4090 DXMT ships
    /// when it tells none of Cuvee's. Copying it again fixes it.
    static func copiedNVAPI(of bottle: Bottle, under wine: LayerReading, picked: Card) -> LayerReading {
        let (card, driver) = bottle.dxmtCard.map { ($0.title, nvapiDriver) } ?? (Card.rtx4090.title, shippedDXMTDriver)
        let disagreement = nvapiDisagreement(card: card, driver: driver, backend: .dxmt, wine: wine)
        var remedies: [Remedy] = []
        if disagreement != nil {
            if !wineTells(wine, picked) { remedies.append(.gpuIdentity) }
            // DXMT's own NVAPI and Cuvee's report the same driver number,
            // so only the card can be wrong.
            if card != picked.title { remedies.append(.bottleDXMT(bottle.path)) }
        }
        return LayerReading(
            layer: .nvapi, backend: .dxmt, source: "system32", card: card, driver: driver,
            disagreement: disagreement, remedies: remedies)
    }

    /// Whether Wine's reading names `card` with Cuvee's driver.
    private static func wineTells(_ wine: LayerReading, _ card: Card) -> Bool {
        wine.card == card.fullName
            && wine.driver.flatMap(driverNumber) == driverNumber(windowsDriver)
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
    static func nvapiDisagreement(card: String, driver: String, backend: GraphicsBackend, wine: LayerReading)
        -> String?
    {
        if wine.whyUnknown == wineNamesMac { return nvapiDisagreesWithMac(card, backend: backend) }
        let nvapi = subject(.nvapi, backend)
        guard let wineCard = wine.card else { return nil }
        let expected = Card.allCases.first { $0.fullName == wineCard }?.title ?? wineCard
        var said: [String] = []
        if card != expected { said.append("\(nvapi) says \(card), while Wine says \(expected).") }
        if let wineDriver = wine.driver, let ours = driverNumber(driver), let theirs = driverNumber(wineDriver),
            ours != theirs
        {
            said.append("\(nvapi) reports driver \(driver), while Wine reports \(wineDriver).")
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
        switch runner.wine {
        case .patched:
            let card = wineCard(runner)
            return LayerReading(
                layer: .wine, source: "winemac.so", card: card.fullName, deviceID: deviceID(card),
                driver: windowsDriver)
        case .patchedEarlierIdentity:
            // The earlier scripts' identity named the RTX 5090.
            return LayerReading(
                layer: .wine, source: "winemac.so", card: Card.rtx5090.fullName, deviceID: deviceID(.rtx5090),
                driver: earlierWindowsDriver)
        case .unsupported:
            let detail =
                runner.wineParts.lazy.compactMap { part -> String? in
                    if case .unrecognised(let reason) = part.state { reason } else { nil }
                }.first ?? unknownWine
            return LayerReading(
                layer: .wine, source: "winemac.so", whyUnknown: "winemac.so: \(detail).",
                unsupported: UnsupportedFile(file: "winemac.so", detail: detail))
        default:
            return LayerReading(layer: .wine, source: "winemac.so", whyUnknown: wineNamesMac)
        }
    }
}
