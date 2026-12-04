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
    static let d3dmetalPerBottle = "What D3DMetal reports depends on each bottle's DLSS switch."
    /// The name D3DMetal gives every vendor's entry but Apple's.
    static let compatibilityMode = "AMD Compatibility Mode"
    /// How many games D3DMetal names itself: 54 in 4.0b3, 45 in 3.0.
    static let namedGames4 = 54
    static let namedGames3 = 45
    /// What D3DMetal 3.0 reports for every vendor as shipped, and what
    /// 4.0b3 reports under AMD's vendor: the same device, AMD's own driver.
    static let d3dmetal3Device: UInt16 = 0x66AF
    static let shippedD3DMetal3Driver = "30.0.15.1233"
    static let shippedD3DMetal3NVAPIDriver = "561.09 (r560_88--11)"
    static let amdD3DMetalDriver = "31.0.14051.5006"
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
        case .crossover:
            let folders =
                runner.gptkFolders.isEmpty ? [GPTKFolder(name: "apple_gptk", version: "4.0b3")] : runner.gptkFolders
            let d3dmetal = folders.map { d3dmetalReadings(of: $0, in: runner, under: wine) }
            return GamesSee(
                readings: [wine] + d3dmetal.map(\.dxgi) + [
                    LayerReading(layer: .dxgi, backend: .dxmt, source: "lib/dxmt", whyUnknown: dxmtPerBottle)
                ] + d3dmetal.map(\.nvapi) + [dxmtNVAPI(of: runner, under: wine, picked: picked)])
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
        if bottle.backend == .d3dmetal {
            return gamesSee(ofD3DMetal: bottle, under: crossOver, wine: wine, card: card)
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
        case .other, .unset, .d3dmetal:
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

    /// Whether `folder` holds D3DMetal 3.0, whose DXGI reports one device
    /// and driver for every vendor; 4.0b3 keeps them per vendor.
    private static func isD3DMetal3(_ folder: GPTKFolder) -> Bool {
        folder.version?.hasPrefix("3") == true
    }

    /// Where the engine reads `folder`'s D3DMetal in `crossOver`.
    private static func d3dmetalSource(_ folder: GPTKFolder, in crossOver: Runner) -> String {
        crossOver.path.appending(path: "Contents/SharedSupport/CrossOver/lib/\(folder.name)")
            .appending(path: "external/D3DMetal.framework/Versions/A/D3DMetal").path(percentEncoded: false)
    }

    /// The state of `folder`'s D3DMetal: the GPU identity patches every
    /// D3DMetal the engine knows with Wine, and a folder the sample gives
    /// no state of its own follows Wine.
    private static func d3dmetalIdentity(_ folder: GPTKFolder, in crossOver: Runner) -> PatchState? {
        if case .unsupported? = folder.identity { return folder.identity }
        return crossOver.wine == .patched ? .patched : folder.identity ?? crossOver.wine
    }

    /// The card `folder`'s D3DMetal holds when Cuvee's identity is on it.
    private static func d3dmetalCard(_ folder: GPTKFolder, in crossOver: Runner) -> Card? {
        d3dmetalIdentity(folder, in: crossOver) == .patched ? folder.card ?? wineCard(crossOver) : nil
    }

    /// The D3DMetal rows of `folder` in `crossOver` as the engine's rule 10
    /// reads them: its DXGI depends on each bottle, so the runner tells
    /// only 3.0's one device and driver and the games D3DMetal names; or a
    /// build the engine does not know, as its status says.
    private static func d3dmetalReadings(of folder: GPTKFolder, in crossOver: Runner, under wine: LayerReading)
        -> (dxgi: LayerReading, nvapi: LayerReading)
    {
        let source = d3dmetalSource(folder, in: crossOver)
        if case .unsupported(let reason)? = folder.identity {
            let detail = reason.hasPrefix(d3dmetalLabel) ? String(reason.dropFirst(d3dmetalLabel.count)) : reason
            let file = UnsupportedFile(file: "D3DMetal", detail: detail)
            let unknown = { (layer: GamesSeeLayer) in
                LayerReading(
                    layer: layer, backend: .d3dmetal, source: source, whyUnknown: "D3DMetal: \(detail).",
                    unsupported: file)
            }
            return (unknown(.dxgi), unknown(.nvapi))
        }
        let v3 = isD3DMetal3(folder)
        let card = d3dmetalCard(folder, in: crossOver)
        var dxgi = LayerReading(
            layer: .dxgi, backend: .d3dmetal, source: source, whyUnknown: d3dmetalPerBottle,
            namedGames: namedGames(v3: v3))
        if v3 {
            dxgi.deviceID = card.map(deviceID) ?? d3dmetal3Device
            dxgi.driver = card == nil ? shippedD3DMetal3Driver : windowsDriver
        }
        let (nvapiCard, nvapiDriver): (String, String) =
            switch (card, d3dmetalIdentity(folder, in: crossOver)) {
            case (let card?, _): (card.title, Self.nvapiDriver)
            case (nil, .patchedEarlierIdentity?): (Card.rtx5090.title, "621.24 (r616_41)")
            case (nil, _): (Card.rtx4090.title, v3 ? shippedD3DMetal3NVAPIDriver : shippedD3DMetalNVAPIDriver)
            }
        let disagreement = nvapiDisagreement(card: nvapiCard, driver: nvapiDriver, backend: .d3dmetal, wine: wine)
        let nvapi = LayerReading(
            layer: .nvapi, backend: .d3dmetal, source: source, card: nvapiCard, driver: nvapiDriver,
            disagreement: disagreement, remedies: disagreement == nil ? [] : [.gpuIdentity])
        return (dxgi, nvapi)
    }

    /// A D3DMetal bottle as the engine's rule 10 reads it: NVIDIA's vendor
    /// once its GPTK step turned DLSS on and copied nvngx.dll, else AMD's,
    /// named "AMD Compatibility Mode" unless its identity names the card.
    private static func gamesSee(ofD3DMetal bottle: Bottle, under crossOver: Runner, wine: LayerReading, card: Card?)
        -> GamesSee
    {
        let folder = crossOver.gptkFolders.first ?? GPTKFolder(name: "apple_gptk", version: "4.0b3")
        let source = d3dmetalSource(folder, in: crossOver)
        let runnerCard = d3dmetalCard(folder, in: crossOver)
        let nvidia: Bool
        if case .installed = bottle.gptk { nvidia = true } else { nvidia = false }
        let v3 = isD3DMetal3(folder)
        let vendor = nvidia ? NamedGame.nvidia : NamedGame.amd
        let (entryDevice, entryDriver): (UInt16, String) =
            switch (nvidia || v3, runnerCard) {
            case (true, let runnerCard?): (deviceID(runnerCard), windowsDriver)
            case (true, nil):
                v3 ? (d3dmetal3Device, shippedD3DMetal3Driver) : (deviceID(.rtx4090), shippedD3DMetalDriver)
            case (false, _): (d3dmetal3Device, amdD3DMetalDriver)
            }
        let name = card?.fullName ?? compatibilityMode
        var dxgi = LayerReading(
            layer: .dxgi, backend: .d3dmetal, source: card == nil ? source : "cxbottle.conf", card: name,
            deviceID: card.map(deviceID) ?? entryDevice, driver: entryDriver, namedGames: namedGames(v3: v3))
        dxgi.tells = card?.title ?? compatibilityMode
        var remedies: [Remedy] = []
        let ids = String(format: "%04X:%04X", vendor, dxgi.deviceID ?? 0)
        let dxgiSubject = subject(.dxgi, .d3dmetal)
        if wine.whyUnknown == wineNamesMac {
            dxgi.disagreement =
                nvidia
                ? "\(dxgiSubject) reports an NVIDIA card, \(ids)\(named(dxgi.deviceID)), while Wine reports this Mac's own GPU."
                : "\(dxgiSubject) says \(name), while Wine reports this Mac's own GPU."
            remedies.append(.gpuIdentity)
        } else if let wineCard = wine.card, let wineID = wine.deviceID {
            if !nvidia || dxgi.deviceID != wineID {
                var sentences = [
                    String(
                        format: "%@ reports device %@, while Wine reports %04X:%04X%@.", dxgiSubject, ids,
                        NamedGame.nvidia,
                        wineID, named(wineID))
                ]
                if let wineDriver = wine.driver, wineDriver != entryDriver {
                    sentences.append("\(dxgiSubject) reports driver \(entryDriver), while Wine reports \(wineDriver).")
                }
                dxgi.disagreement = sentences.joined(separator: " ")
            } else if name != wineCard {
                dxgi.disagreement = "\(dxgiSubject) says \(name), while Wine says \(wineCard)."
            }
        }
        if dxgi.disagreement != nil {
            if !nvidia { remedies.append(.bottleGPTK(bottle.path)) }
            if card == nil { remedies.append(.bottleIdentity(bottle.path)) }
        }
        dxgi.remedies = remedies
        let nvapi = LayerReading(
            layer: .nvapi, backend: .d3dmetal, source: source, card: card?.title,
            driver: card.map { _ in nvapiDriver },
            whyUnknown: card == nil ? "nvapi64.dll is not in the bottle, so games find no NVAPI." : nil)
        return GamesSee(readings: [wine, dxgi, nvapi])
    }

    /// " (RTX 4090)" for a device id of a card Cuvee knows, else nothing.
    private static func named(_ device: UInt16?) -> String {
        Card.allCases.first { deviceID($0) == device }.map { " (\($0.title))" } ?? ""
    }

    /// How often a sample game D3DMetal names is one of Apple's.
    private static let appleEvery = 6

    /// Invented games D3DMetal names in the sample, as many as each build
    /// names: some under NVIDIA's vendor, some AMD's, every sixth Apple's.
    static func namedGames(v3: Bool) -> [NamedGame] {
        (1...(v3 ? namedGames3 : namedGames4)).map { index in
            let vendor =
                index.isMultiple(of: appleEvery)
                ? NamedGame.apple : index.isMultiple(of: 2) ? NamedGame.amd : NamedGame.nvidia
            // 3.0 keeps a device per game: its RTX 4090 and AMD records, and
            // none for Apple's.
            let device: UInt16? =
                v3
                ? (vendor == NamedGame.nvidia
                    ? deviceID(.rtx4090) : vendor == NamedGame.amd ? d3dmetal3Device : 0) : nil
            return NamedGame(exe: "SampleGame\(index).exe", vendor: vendor, device: device)
        }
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
