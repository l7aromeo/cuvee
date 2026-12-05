import Foundation

@testable import CuveeKit

// What games are told in the sample, modelled on the developer Mac's
// readings: CrossOver Preview still on the earlier identity, with
// apple_gptk's DXGI on the RTX 4090's id. DXMT's NVAPI, in lib/dxmt and in a
// DXMT bottle that loads it, says RTX 4090 as DXMT ships it and the card it
// was installed with once the runner's DXMT is Cuvee's. A bottle is read as
// each CrossOver runs it, with that CrossOver's Wine. Each reading is then
// judged against the card picked for the runner, as the engine's rule 6
// does, and keeps what fixes it only where it tells another.

extension PreviewEngine {
    public func gamesSee(runner url: URL, card: Card) async throws -> GamesSee {
        try await self.pause()
        guard let runner = runners.first(where: { $0.path == url }) else {
            throw EngineError.failed("\(url.lastPathComponent) is not a runner.")
        }
        return Sample.judged(Sample.told(Sample.gamesSee(of: runner, picked: card)), picked: card)
    }

    public func gamesSee(bottle url: URL, runner: URL, card: Card) async throws -> GamesSee {
        try await self.pause()
        guard let bottle = bottles.first(where: { $0.path == url }) else {
            throw EngineError.failed("\(url.lastPathComponent) is not a bottle.")
        }
        guard let crossOver = runners.first(where: { $0.path == runner && $0.kind == bottle.runner }) else {
            throw EngineError.failed("\(runner.lastPathComponent) is not a CrossOver that runs bottles.")
        }
        return Sample.judged(Sample.told(Sample.gamesSee(of: bottle, under: crossOver, picked: card)), picked: card)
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

    /// The engine's sentence on DXMT's NVAPI as it ships with the RTX 5090
    /// picked.
    static let dxmtNVAPIShortOf5090 = "DXMT's NVAPI reports RTX 4090, not the RTX 5090."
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
    static let wineNamesMac = "Wine reports the Apple GPU, as Metal names it."
    static let dxmtNamesMac = "DXMT reports the Apple GPU, as Metal names it."
    /// What an NVAPI naming no card tells, as the engine's `NO_CARD` in
    /// games_see.rs says it.
    static let noCard = "no card"
    /// Why such an NVAPI has no card, as the engine's `NVAPI_NAMES_NO_CARD`
    /// in games_see.rs says it.
    static let nvapiNamesNoCard = "This NVAPI names no card, so games take the card from DXGI."
    /// What a reading naming the Apple GPU tells, as the engine says it.
    static let macGPU = LayerReading.appleGPU
    /// Why the GPU identity leaves the developer Mac's apple_gptk3 out.
    static let gptk3LeftOut =
        "NVAPI display driver version: the bytes at 0x17c585 are neither the original nor a known patch"
    /// What D3DMetal as Apple ships it tells: the RTX 4090's id in DXGI,
    /// and its name and driver in NVAPI.
    static let shippedD3DMetalDriver = "32.0.16.1656"
    static let shippedD3DMetalNVAPIDriver = "576.02 (r616_41)"

    /// Who tells games what a reading reads, as the engine's sentences name
    /// it: the layer, after the backend serving it when there is one, and
    /// its GPTK folder where the backend's folders read apart.
    static func subject(_ reading: LayerReading, apart: Bool = false) -> String {
        let named =
            switch reading.backend {
            case nil, .unset?: reading.layer.title
            case let backend?: "\(backend.title)'s \(reading.layer.title)"
            }
        guard apart, !reading.folders.isEmpty else { return named }
        return "\(named) in \(reading.folders.joined(separator: ", "))"
    }

    /// `seen` with what each reading tells, in the engine's few words, where
    /// the sample did not say: a card's short name, the Apple GPU, or the
    /// device's ids; and with GPTK folders that read the same made one
    /// reading, as the engine's rule 3 does.
    static func told(_ seen: GamesSee) -> GamesSee {
        var readings: [LayerReading] = []
        for var reading in seen.readings {
            reading.tells = reading.tells ?? tells(reading)
            if let kept = readings.firstIndex(where: { sameReading($0, reading) }) {
                readings[kept].folders += reading.folders
            } else {
                readings.append(reading)
            }
        }
        return GamesSee(readings: readings)
    }

    /// Whether `a` and `b` read the same, wherever each was read.
    private static func sameReading(_ a: LayerReading, _ b: LayerReading) -> Bool {
        var (a, b) = (a, b)
        (a.source, b.source, a.folders, b.folders) = (nil, nil, [], [])
        return a == b
    }

    /// `seen` judged against `picked` as the engine's rule 6 judges it: a
    /// reading naming the Apple GPU or no card, or another id, name or
    /// driver than the identity's, tells another, in a sentence naming its
    /// backend, and keeps what fixes it; one whose values are all the
    /// identity's tells it; one that read nothing is unread, unless each
    /// bottle decides it.
    static func judged(_ seen: GamesSee, picked: Card) -> GamesSee {
        let readings = seen.readings
        return GamesSee(
            readings: readings.map { reading in
                var reading = reading
                let told = notPicked(reading, picked)
                let read = reading.card != nil || reading.deviceID != nil || reading.driver != nil
                let mac = reading.tells == macGPU
                let namesNone = reading.tells == noCard
                if mac || namesNone || !told.isEmpty {
                    reading.verdict = .other
                } else if reading.verdict != .perBottle {
                    reading.verdict = read ? .tells : .unread
                }
                reading.oldDriver = told == [.driver]
                guard reading.verdict == .other, !reading.runnerWide else {
                    reading.remedies = []
                    return reading
                }
                let apart = readings.filter { $0.layer == reading.layer && $0.backend == reading.backend }.count > 1
                reading.shortOfCard = shortOf(picked, reading, told: told, apart: apart)
                return reading
            })
    }

    /// The values a reading tells that `picked`'s identity does not: its
    /// vendor or device, its name, its driver.
    private enum Told { case device, name, driver }

    private static func notPicked(_ reading: LayerReading, _ picked: Card) -> [Told] {
        var told: [Told] = []
        let otherVendor = reading.vendorID.map { $0 != NamedGame.nvidia } ?? false
        if otherVendor || reading.deviceID.map({ $0 != deviceID(picked) }) == true { told.append(.device) }
        let name = reading.layer == .nvapi ? picked.title : picked.fullName
        if let card = reading.card, card != name { told.append(.name) }
        if let driver = reading.driver, let number = driverNumber(driver), number != driverNumber(windowsDriver) {
            told.append(.driver)
        }
        return told
    }

    /// The engine's sentence on what `reading` tells instead of `picked`:
    /// the Apple GPU or no card, else a card Cuvee knows by its name, else
    /// differing ids, else its name, else its driver.
    private static func shortOf(_ picked: Card, _ reading: LayerReading, told: [Told], apart: Bool) -> String {
        let subject = subject(reading, apart: apart)
        let card = picked.title
        if reading.tells == macGPU { return "\(subject) reports the Apple GPU, not the \(card)." }
        // As the engine's `short_of_card` in games_see.rs words it.
        if reading.tells == noCard { return "\(subject) names no card, not the \(card)." }
        let namesACard = Card.allCases.contains { $0.title == reading.tells }
        let other: String? =
            if told.contains(.name) && namesACard {
                reading.tells
            } else if told.contains(.device), let device = reading.deviceID {
                reading.vendorID.map { String(format: "device %04X:%04X%@", $0, device, named(device)) }
                    ?? String(format: "device %04X", device)
            } else if told.contains(.name) {
                reading.tells
            } else {
                nil
            }
        if let other { return "\(subject) reports \(other), not the \(card)." }
        if let driver = reading.driver { return "\(subject) reports driver \(driver), not the \(card)'s." }
        return "\(subject) does not report the \(card)."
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
            let d3dmetal = folders.map { d3dmetalReadings(of: $0, in: runner) }
            return GamesSee(
                readings: [wine] + d3dmetal.map(\.dxgi) + [
                    LayerReading(
                        layer: .dxgi, backend: .dxmt, source: "lib/dxmt", whyUnknown: dxmtPerBottle, verdict: .perBottle
                    )
                ] + d3dmetal.map(\.nvapi) + [dxmtNVAPI(of: runner, picked: picked)])
        case .yaagl:
            let card = runner.wine == .patched ? wineCard(runner) : nil
            return GamesSee(readings: [
                wine,
                LayerReading(
                    layer: .dxgi, backend: .dxmt, source: "dxmt.conf", card: card?.fullName,
                    deviceID: card.map(deviceID),
                    driver: card.map { _ in windowsDriver },
                    whyUnknown: card == nil ? dxmtNamesMac : nil, remedies: [.gpuIdentity]),
                LayerReading(
                    layer: .nvapi, backend: .dxmt, source: "dxmt", card: card?.title,
                    driver: card.map { _ in nvapiDriver },
                    whyUnknown: card == nil ? "NVAPI finds no NVIDIA GPU, because DXMT's NVIDIA mode is off." : nil),
            ])
        }
    }

    static func gamesSee(of bottle: Bottle, under crossOver: Runner, picked: Card) -> GamesSee {
        // Wine is the CrossOver's: the bottle counts it, and the runner's
        // card says it and offers its fix.
        var wine = wineReading(crossOver)
        wine.runnerWide = true
        let card = bottle.identity == .set ? bottle.card ?? legacyCard(.crossover) : nil
        if bottle.backend == .d3dmetal {
            return gamesSee(ofD3DMetal: bottle, under: crossOver, wine: wine, card: card)
        }
        // DXMT_CONFIG names the card; DXMT's NVIDIA switch, which its DXMT
        // step turns on, gives NVIDIA's vendor.
        let dxgi = LayerReading(
            layer: .dxgi, backend: bottle.backend, source: "cxbottle.conf", card: card?.fullName,
            deviceID: card.map(deviceID),
            driver: card.map { _ in windowsDriver }, whyUnknown: card == nil ? dxmtNamesMac : nil,
            remedies: (hasDXMTCopies(bottle) ? [] : [.bottleDXMT(bottle.path)]) + [.bottleIdentity(bottle.path)])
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
                return GamesSee(readings: [wine, dxgi, copiedNVAPI(of: bottle)])
            }
            return GamesSee(readings: [wine, dxgi, dxmtNVAPI(of: crossOver, picked: picked)])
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
    private static func d3dmetalReadings(of folder: GPTKFolder, in crossOver: Runner)
        -> (dxgi: LayerReading, nvapi: LayerReading)
    {
        let source = d3dmetalSource(folder, in: crossOver)
        if case .unsupported(let reason)? = folder.identity {
            let detail = reason.hasPrefix(d3dmetalLabel) ? String(reason.dropFirst(d3dmetalLabel.count)) : reason
            let file = UnsupportedFile(file: "D3DMetal", detail: detail)
            let unknown = { (layer: GamesSeeLayer) in
                LayerReading(
                    layer: layer, backend: .d3dmetal, source: source, whyUnknown: "D3DMetal: \(detail).",
                    folders: [folder.name], unsupported: file)
            }
            return (unknown(.dxgi), unknown(.nvapi))
        }
        let v3 = isD3DMetal3(folder)
        let card = d3dmetalCard(folder, in: crossOver)
        // The GPU identity patches the one device and driver 3.0 tells.
        var dxgi = LayerReading(
            layer: .dxgi, backend: .d3dmetal, source: source, whyUnknown: d3dmetalPerBottle, verdict: .perBottle,
            folders: [folder.name], remedies: [.gpuIdentity], namedGames: namedGames(v3: v3))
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
        let nvapi = LayerReading(
            layer: .nvapi, backend: .d3dmetal, source: source, card: nvapiCard, driver: nvapiDriver,
            folders: [folder.name], remedies: [.gpuIdentity])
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
            vendorID: nvidia ? NamedGame.nvidia : NamedGame.amd, deviceID: card.map(deviceID) ?? entryDevice,
            driver: entryDriver, namedGames: namedGames(v3: v3))
        dxgi.tells = card?.title ?? compatibilityMode
        // As the engine's rule 7: D3DMetal's own entry gives the device and
        // driver until the GPU identity patches it; the bottle's GPTK step
        // gives NVIDIA's vendor, and its identity the card's name.
        var remedies: [Remedy] = []
        if (nvidia || v3) && runnerCard == nil { remedies.append(.gpuIdentity) }
        if !nvidia { remedies.append(.bottleGPTK(bottle.path)) }
        if card == nil { remedies.append(.bottleIdentity(bottle.path)) }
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
    static func dxmtNVAPI(of crossOver: Runner, picked: Card) -> LayerReading {
        guard dxmtIsThere(crossOver.dxmt) else {
            return LayerReading(layer: .nvapi, backend: .dxmt, whyUnknown: noDXMT)
        }
        // A DXMT whose NVAPI names no card, as v0.72 ships: only its own
        // driver, which Cuvee's DXMT replaces with one naming the card.
        if crossOver.dxmtNotes.contains(BackendEngine.nvapiNoCardNote) {
            return LayerReading(
                layer: .nvapi, backend: .dxmt, source: "lib/dxmt", driver: shippedDXMTDriver,
                whyUnknown: nvapiNamesNoCard, remedies: [.dxmt], tells: noCard)
        }
        let leftAsIs = crossOver.dxmtNotes.contains { $0.hasPrefix(BackendEngine.nvapiAsShippedPrefix) }
        let patched = AppModel.isCuveeInstall(crossOver.dxmt) && !leftAsIs
        let (card, driver) =
            patched
            ? ((crossOver.dxmtCard ?? legacyCard(.crossover)).title, nvapiDriver)
            : (Card.rtx4090.title, shippedDXMTDriver)
        // As the engine's rule 7, the runner's DXMT; by its rule 8, an NVAPI
        // Cuvee left is passed by picking its card or another build.
        let remedies: [Remedy] =
            leftAsIs ? (card == picked.title ? [] : [.card(.rtx4090)]) + [.otherDXMTBuild] : [.dxmt]
        return LayerReading(
            layer: .nvapi, backend: .dxmt, source: "lib/dxmt", card: card, driver: driver,
            remedies: remedies, leftAsIs: leftAsIs ? nvapiLeftAsIs : nil,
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
    static func copiedNVAPI(of bottle: Bottle) -> LayerReading {
        let (card, driver) = bottle.dxmtCard.map { ($0.title, nvapiDriver) } ?? (Card.rtx4090.title, shippedDXMTDriver)
        return LayerReading(
            layer: .nvapi, backend: .dxmt, source: "system32", card: card, driver: driver,
            remedies: [.bottleDXMT(bottle.path)])
    }

    /// Whether a runner has a DXMT folder for its NVAPI to be read from.
    private static func dxmtIsThere(_ state: ComponentState) -> Bool {
        switch state {
        case .absent, .notApplicable: return false
        default: return true
        }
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
                driver: windowsDriver, remedies: [.gpuIdentity])
        case .patchedEarlierIdentity:
            // The earlier scripts' identity named the RTX 5090.
            return LayerReading(
                layer: .wine, source: "winemac.so", card: Card.rtx5090.fullName, deviceID: deviceID(.rtx5090),
                driver: earlierWindowsDriver, remedies: [.gpuIdentity])
        case .unsupported:
            let detail =
                runner.wineParts.lazy.compactMap { part -> String? in
                    if case .unrecognised(let reason) = part.state { reason } else { nil }
                }.first ?? unknownWine
            return LayerReading(
                layer: .wine, source: "winemac.so", whyUnknown: "winemac.so: \(detail).",
                unsupported: UnsupportedFile(file: "winemac.so", detail: detail))
        default:
            return LayerReading(layer: .wine, source: "winemac.so", whyUnknown: wineNamesMac, remedies: [.gpuIdentity])
        }
    }
}
