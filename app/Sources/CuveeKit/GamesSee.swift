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
                Disagreement(sentence: $0, remedies: reading.remedies, leftAsIs: reading.leftAsIs)
            }
        }
    }

    /// What one layer reports, in the engine's few words: each distinct
    /// answer of its readings, in their order; nil when none could be read.
    public func tells(of layer: GamesSeeLayer) -> String? {
        var told: [String] = []
        for reading in readings where reading.layer == layer {
            if let tells = reading.tells ?? reading.card, !told.contains(tells) { told.append(tells) }
        }
        return told.isEmpty ? nil : told.joined(separator: " / ")
    }

    /// What the card says in words under its pills, one line per layer:
    /// why a layer could not be read, and why Cuvee leaves a file it reads
    /// as it is where that layer agrees, so no reason hides in a tooltip.
    public var notes: [String] {
        GamesSeeLayer.allCases.flatMap { layer -> [String] in
            var lines: [String] = []
            if case .unknown(let whys) = status(of: layer) {
                lines.append("\(layer.title): " + Self.distinct(whys).joined(separator: " "))
            }
            let leftAsIs = readings.filter { $0.layer == layer && $0.disagreement == nil }.compactMap(\.leftAsIs)
            lines += Self.distinct(leftAsIs).map { "\(layer.title): \($0)" }
            return lines
        }
    }

    private static func distinct(_ lines: [String]) -> [String] {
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

/// A reading that tells games another card or driver than Wine, and what
/// makes it agree.
public struct Disagreement: Sendable, Hashable {
    /// The engine's sentence.
    public var sentence: String
    /// What makes it agree, in the order to apply them, as the engine
    /// derived it from the files it read.
    public var remedies: [Remedy]
    /// Why Cuvee leaves the reading's file as it is, when it cannot patch
    /// it.
    public var leftAsIs: String?

    public init(sentence: String, remedies: [Remedy], leftAsIs: String? = nil) {
        self.sentence = sentence
        self.remedies = remedies
        self.leftAsIs = leftAsIs
    }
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

    public init(
        layer: GamesSeeLayer, backend: GraphicsBackend? = nil, source: String? = nil, card: String? = nil,
        deviceID: UInt16? = nil, driver: String? = nil, whyUnknown: String? = nil, disagreement: String? = nil,
        remedies: [Remedy] = [], leftAsIs: String? = nil, tells: String? = nil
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
    }

    /// True when it reports nothing that could be read.
    var isUnknown: Bool { tells == nil && card == nil && deviceID == nil }
}
