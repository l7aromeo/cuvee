import Foundation

/// What games are told about the graphics card, layer by layer, as the
/// engine reads it from a runner's or a bottle's files. Several readings can
/// share a layer: one per graphics backend and per GPTK folder.
public struct GamesSee: Sendable, Hashable {
    /// The readings in the engine's order: Wine's device list first.
    public var readings: [LayerReading]

    public init(readings: [LayerReading]) {
        self.readings = readings
    }

    /// Wine's device list, which every game sees and the other layers are
    /// held to.
    public var wine: LayerReading? {
        readings.first { $0.layer == .wine && $0.card != nil }
    }

    /// The card games are told, by Wine's device list.
    public var card: String? { wine?.card }

    /// The driver version games are told, by Wine's device list.
    public var driver: String? { wine?.driver }

    /// The engine's sentences on readings that tell games another card or
    /// driver than the Wine they run under.
    public var disagreements: [String] {
        readings.compactMap(\.disagreement)
    }

    /// Each disagreeing reading's sentence with what makes it agree.
    public var disagreeing: [Disagreement] {
        readings.compactMap { reading in
            reading.disagreement.map {
                Disagreement(sentence: $0, remedies: reading.remedies, leftAsIs: LeftAsIs(reading))
            }
        }
    }

    /// What makes every disagreeing reading agree, each once, in the order
    /// the readings first name it: one action under all of the card's
    /// warnings, so two readings fixed alike offer one button.
    public var remedies: [Remedy] {
        Self.distinct(disagreeing.flatMap(\.remedies))
    }

    /// What one layer reports, in the engine's few words: each distinct
    /// answer of its readings, in their order; nil when none could be read.
    /// Where the layer's backends answer differently, each answer is named
    /// after its backend, as in "D3DMetal RTX 4090 / DXMT This Mac's GPU";
    /// one answer they all give needs no name.
    public func tells(of layer: GamesSeeLayer) -> String? {
        var told: [(backend: GraphicsBackend?, tells: String)] = []
        for reading in readings where reading.layer == layer {
            if let tells = reading.tells ?? reading.card, !told.contains(where: { $0.tells == tells }) {
                told.append((reading.backend, tells))
            }
        }
        if told.count < 2 { return told.first?.tells }
        return told.map { answer in
            switch answer.backend {
            case nil, .unset?: answer.tells
            case let backend?: "\(backend.title) \(answer.tells)"
            }
        }.joined(separator: " / ")
    }

    /// What the card says in words under its pills, one line per reason a
    /// layer could not be read, so no reason hides in a tooltip. A file
    /// left as it is whose card was not read cannot be put in plain words,
    /// so the engine's reason is said here. A build Cuvee does not know is
    /// left to its plain line, ``UnsupportedPart``.
    public var notes: [String] {
        GamesSeeLayer.allCases.flatMap { layer -> [String] in
            let ofLayer = readings.filter { $0.layer == layer && $0.unsupported == nil }
            var lines: [String] = []
            if case .unknown = status(of: layer) {
                lines += Self.distinct(ofLayer.compactMap(\.whyUnknown)).map { "\(layer.title): \($0)" }
            }
            let unnamed = ofLayer.filter { $0.disagreement == nil && $0.card == nil }
            lines += Self.distinct(unnamed.compactMap(\.leftAsIs)).map { "\(layer.title): \($0)" }
            return lines
        }
    }

    /// The games each D3DMetal names itself, once per GPTK folder, for the
    /// Log; the card and bottle rows leave them out.
    public var namedGames: [NamedGamesList] {
        let named = readings.filter { $0.unsupported == nil && !($0.namedGames ?? []).isEmpty }
        // The folder is named only where several D3DMetals name games.
        let folders = Set(named.compactMap(\.gptkFolder))
        return Self.distinct(
            named.map { reading in
                NamedGamesList(folder: folders.count > 1 ? reading.gptkFolder : nil, games: reading.namedGames ?? [])
            })
    }

    /// The files Cuvee reads but leaves as they are where their layer
    /// agrees, once each; a disagreeing reading says it in its warning, and
    /// a build Cuvee does not know in its plain line.
    public var leftAsIs: [LeftAsIs] {
        Self.distinct(
            readings.filter { $0.disagreement == nil && $0.unsupported == nil }.compactMap(LeftAsIs.init))
    }

    private static func distinct<Line: Equatable>(_ lines: [Line]) -> [Line] {
        lines.reduce(into: []) { kept, line in if !kept.contains(line) { kept.append(line) } }
    }

    /// What one layer's pill shows.
    public func status(of layer: GamesSeeLayer) -> LayerStatus {
        let ofLayer = readings.filter { $0.layer == layer }
        guard !ofLayer.isEmpty else { return .absent }
        let differing = ofLayer.compactMap(\.disagreement)
        if !differing.isEmpty { return .differs(differing) }
        if ofLayer.allSatisfy(\.isUnknown) { return .unknown(ofLayer.compactMap(\.whyUnknown)) }
        return .agrees
    }
}

/// The games one D3DMetal names itself, with the GPU it gives them while
/// DLSS is off.
public struct NamedGamesList: Sendable, Hashable {
    /// The GPTK folder, where the runner has several.
    public var folder: String?
    public var games: [NamedGame]

    /// Whether the games keep their own device once DLSS switches them to
    /// NVIDIA. 3.0 stores a device in each game's record, which the switch
    /// leaves; 4.0b3 stores none and takes NVIDIA's from its vendor table.
    var keepDeviceUnderDLSS: Bool { games.contains { $0.device != nil } }

    /// The Log's line: what DLSS does to the games, then each game and what
    /// D3DMetal reports for it.
    public var logLine: String {
        let which = folder.map { " in \($0)" } ?? ""
        let count = games.count == 1 ? "1 game" : "\(games.count) games"
        let withDLSS =
            keepDeviceUnderDLSS
            ? "see NVIDIA but keep their own device unless the bottle sets D3DM_DEVICE_ID"
            : "see the card like every other game"
        return "D3DMetal\(which) names \(count), which keep their own GPU while DLSS is off; "
            + "with DLSS on (D3DM_ENABLE_METALFX and nvngx.dll) they \(withDLSS): "
            + games.map(\.described).joined(separator: "; ")
    }
}

/// A reading that tells games another card or driver than Wine, and what
/// makes it agree.
public struct Disagreement: Sendable, Hashable {
    /// The engine's sentence.
    public var sentence: String
    /// What makes it agree, in the order to apply them, as the engine
    /// derived it from the files it read.
    public var remedies: [Remedy]
    /// The reading's file, when Cuvee cannot patch it.
    public var leftAsIs: LeftAsIs?

    public init(sentence: String, remedies: [Remedy], leftAsIs: LeftAsIs? = nil) {
        self.sentence = sentence
        self.remedies = remedies
        self.leftAsIs = leftAsIs
    }
}

/// A file Cuvee cannot patch that still names a card, such as a DXMT
/// nvapi64.dll whose places Cuvee does not find: what it tells and what
/// that means, in plain words, with the engine's own reason kept apart.
public struct LeftAsIs: Sendable, Hashable {
    public var layer: GamesSeeLayer
    /// The card the file names by itself, as the engine read it.
    public var card: String
    /// The engine's sentence on why Cuvee leaves the file as it is.
    public var reason: String

    public init(layer: GamesSeeLayer, card: String, reason: String) {
        self.layer = layer
        self.card = card
        self.reason = reason
    }

    /// The reading's file, when the engine leaves it as it is and read the
    /// card it names; it reads one whenever it leaves a file.
    public init?(_ reading: LayerReading) {
        guard let reason = reading.leftAsIs, let card = reading.card else { return nil }
        self.init(layer: reading.layer, card: card, reason: reason)
    }

    /// What the file tells and that Cuvee cannot change it.
    public var tells: String {
        "This DXMT's \(layer.title) names the \(card) by itself, and Cuvee can't change it."
    }

    /// What that means for the card picked for the runner.
    public var consequence: String {
        "Picking another card won't reach \(layer.title): it keeps saying \(card)."
    }

    /// What changes it.
    public var wayForward: String { "Installing a DXMT build whose \(layer.title) Cuvee can patch changes it." }

    /// The three, as the card says them.
    public var sentence: String { "\(tells) \(consequence) \(wayForward)" }
}

/// What makes a disagreeing reading agree with Wine.
public enum Remedy: Sendable, Hashable {
    /// Applying the runner's GPU identity.
    case gpuIdentity
    /// Applying the GPU identity with this bottle ticked, which writes its
    /// DXMT_CONFIG.
    case bottleIdentity(URL)
    /// Installing Cuvee's DXMT on the runner, whose NVAPI tells the
    /// runner's card.
    case dxmt
    /// This bottle's DXMT step, which turns DXMT's NVIDIA extension on and
    /// puts Cuvee's DXMT DLLs in the bottle.
    case bottleDXMT(URL)
    /// A setting Cuvee does not change, in this file.
    case setting(String, file: URL)
    /// Picking this card for the runner, the card a layer Cuvee cannot
    /// patch tells, and applying the GPU identity.
    case card(Card)
    /// Installing a DXMT build whose NVAPI Cuvee can patch.
    case otherDXMTBuild
    /// This bottle's GPTK step, which turns its DLSS switch on and copies
    /// nvngx.dll, so D3DMetal reports NVIDIA's vendor.
    case bottleGPTK(URL)
}

/// A game D3DMetal names in its own list, by its executable, with the
/// vendor and, where D3DMetal keeps one per game, the device it reports.
public struct NamedGame: Sendable, Hashable {
    public var exe: String
    public var vendor: UInt16
    public var device: UInt16?

    public init(exe: String, vendor: UInt16, device: UInt16? = nil) {
        self.exe = exe
        self.vendor = vendor
        self.device = device
    }

    /// The game with what D3DMetal reports for it, as the Log says it:
    /// "Game.exe: Apple" or "Game.exe: NVIDIA, device 2684".
    public var described: String {
        let vendorName = Self.vendorNames[vendor] ?? String(format: "vendor %04X", vendor)
        guard let device, device != 0 else { return "\(exe): \(vendorName)" }
        return "\(exe): \(vendorName), device \(String(format: "%04X", device))"
    }

    /// PCI vendor ids, as D3DMetal gives them to the games it names.
    static let nvidia: UInt16 = 0x10DE
    static let amd: UInt16 = 0x1002
    static let apple: UInt16 = 0x106B
    static let intel: UInt16 = 0x8086
    static let vendorNames: [UInt16: String] = [nvidia: "NVIDIA", amd: "AMD", apple: "Apple", intel: "Intel"]
}

/// One of the places a game asks which card it runs on.
public enum GamesSeeLayer: Sendable, Hashable, CaseIterable {
    /// Wine's device list: Windows' device manager, WMI and the registry.
    case wine
    case dxgi
    case nvapi

    public var title: String {
        switch self {
        case .wine: "Wine"
        case .dxgi: "DXGI"
        case .nvapi: "NVAPI"
        }
    }
}

/// What a layer's pill says.
public enum LayerStatus: Sendable, Hashable {
    /// No reading of the layer disagrees with Wine's, and at least one
    /// could be read.
    case agrees
    /// Some readings tell games another card or driver, each in the
    /// engine's sentence.
    case differs([String])
    /// No reading of the layer could be read, with the engine's reasons.
    case unknown([String])
    /// The runner or bottle has nothing at this layer.
    case absent
}

/// What one layer tells games, from one backend's or one folder's files.
public struct LayerReading: Sendable, Hashable {
    public var layer: GamesSeeLayer
    public var backend: GraphicsBackend?
    /// The file it was read from, as the engine names it.
    public var source: String?
    /// The card's name: NVAPI's short form ("RTX 5090"), the full name
    /// elsewhere. Nil when it could not be read.
    public var card: String?
    public var deviceID: UInt16?
    public var driver: String?
    /// The engine's reason when the card could not be read.
    public var whyUnknown: String?
    /// The engine's sentence when this reading tells games another card or
    /// driver than the Wine it runs under; nil when it agrees or either
    /// side is unknown.
    public var disagreement: String?
    /// What makes a disagreeing reading agree; empty when it agrees.
    public var remedies: [Remedy]
    /// Why Cuvee leaves the file it was read from as it is, when it cannot
    /// patch it but still reads the card it names.
    public var leftAsIs: String?
    /// What it reports, in the engine's few words: a card's short name,
    /// this Mac's GPU, or PCI ids. Nil when nothing could be read.
    public var tells: String?
    /// The file it was read from, when it is of a build Cuvee does not
    /// know and leaves as shipped.
    public var unsupported: UnsupportedFile?
    /// On D3DMetal's DXGI readings, the games D3DMetal names itself, which
    /// keep what it gives them; nil elsewhere or when the list was not read.
    public var namedGames: [NamedGame]?

    public init(
        layer: GamesSeeLayer, backend: GraphicsBackend? = nil, source: String? = nil, card: String? = nil,
        deviceID: UInt16? = nil, driver: String? = nil, whyUnknown: String? = nil, disagreement: String? = nil,
        remedies: [Remedy] = [], leftAsIs: String? = nil, tells: String? = nil, unsupported: UnsupportedFile? = nil,
        namedGames: [NamedGame]? = nil
    ) {
        self.layer = layer
        self.backend = backend
        self.source = source
        self.card = card
        self.deviceID = deviceID
        self.driver = driver
        self.whyUnknown = whyUnknown
        self.disagreement = disagreement
        self.remedies = remedies
        self.leftAsIs = leftAsIs
        self.tells = tells
        self.unsupported = unsupported
        self.namedGames = namedGames
    }

    /// The GPTK folder whose D3DMetal it was read from, such as
    /// `apple_gptk3`: the folder holding D3DMetal's `external` folder.
    var gptkFolder: String? {
        guard backend == .d3dmetal, let source else { return nil }
        let parts = URL(filePath: source).pathComponents
        guard let external = parts.lastIndex(of: "external"), external > 0, parts[external - 1] != "/" else {
            return nil
        }
        return parts[external - 1]
    }

    /// True when it reports nothing that could be read.
    var isUnknown: Bool { tells == nil && card == nil && deviceID == nil }
}
