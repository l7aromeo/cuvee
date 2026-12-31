import Foundation

/// What games are told about the graphics card, layer by layer, as the
/// engine reads it from a runner's or a bottle's files, each reading judged
/// against the card picked for the runner. Several readings can share a
/// layer: one per graphics backend, and per GPTK folder where the folders
/// read apart.
public struct GamesSee: Sendable, Hashable {
    /// The readings in the engine's order: Wine's device list first.
    public var readings: [LayerReading]

    public init(readings: [LayerReading]) {
        self.readings = readings
    }

    /// Wine's device list, where it names a card.
    public var wine: LayerReading? {
        readings.first { $0.layer == .wine && $0.card != nil }
    }

    /// The card games are told, by Wine's device list.
    public var card: String? { wine?.card }

    /// The driver version games are told, by Wine's device list.
    public var driver: String? { wine?.driver }

    /// Whether games are told the picked card: no reading tells another,
    /// and every layer there tells it or leaves it to each bottle, with at
    /// least one telling it.
    public var tellsThePick: Bool {
        let statuses = GamesSeeLayer.allCases.map(status(of:)).filter { $0 != .absent }
        return statuses.contains(.tells) && statuses.allSatisfy { $0 == .tells || $0 == .perBottle }
    }

    /// Whether a reading tells games something other than the picked card,
    /// a runner-wide one on a bottle included.
    public var tellsAnother: Bool {
        readings.contains { $0.verdict == .other }
    }

    /// What is left before every reading tells the picked card: each
    /// reading that tells another, in the engine's sentence, with what fixes
    /// it. A runner-wide reading on a bottle is left to the runner's card.
    public var leftToDo: [LeftToDo] {
        readings.compactMap { reading in
            guard reading.isLeftToDo, let sentence = reading.shortOfCard else { return nil }
            return LeftToDo(sentence: sentence, remedies: reading.remedies, leftAsIs: LeftAsIs(reading))
        }
    }

    /// What fixes everything left to do, each once, in the order the
    /// readings first name it: two readings fixed alike offer one button.
    public var remedies: [Remedy] {
        Self.distinct(leftToDo.flatMap(\.remedies))
    }

    /// What one layer reports, in the engine's few words: each distinct
    /// answer of its readings, in their order, which reading gives which
    /// being in ``help(of:)``; nil when none could be read.
    public func tells(of layer: GamesSeeLayer) -> String? {
        let told = Self.distinct(readings.filter { $0.layer == layer }.compactMap { $0.tells ?? $0.card })
        return told.isEmpty ? nil : told.joined(separator: " / ")
    }

    /// What one layer's chip says: the layer and what it tells, and "old
    /// driver" where every reading telling another is off by its driver
    /// alone. A reading off by its card as well names the card only.
    public func chip(of layer: GamesSeeLayer) -> String {
        let title = tells(of: layer).map { "\(layer.title) · \($0)" } ?? layer.title
        let other = readings.filter { $0.layer == layer && $0.verdict == .other }
        return !other.isEmpty && other.allSatisfy(\.oldDriver) ? "\(title) · \(Self.oldDriver)" : title
    }

    /// What a chip adds for a layer off the picked card by its driver alone.
    static let oldDriver = "old driver"

    /// The layers a bottle reads as its runner does that tell another card:
    /// the runner's card says them and offers their fix.
    public var leftToTheRunner: [GamesSeeLayer] {
        GamesSeeLayer.allCases.filter { layer in
            readings.contains { $0.layer == layer && $0.runnerWide && $0.verdict == .other }
        }
    }

    /// One quiet line on a bottle whose only shortfall is its runner's,
    /// pointing to the card of `runner`, which offers the fix; nil while the
    /// bottle has its own left to do, or nothing of the runner's.
    public func setOnRunner(named runner: String) -> String? {
        let layers = leftToTheRunner.map(\.title)
        guard leftToDo.isEmpty, !layers.isEmpty else { return nil }
        let verb = layers.count > 1 ? "are" : "is"
        return "\(AppModel.sentenceList(layers)) \(verb) set on \(runner)'s card above."
    }

    /// What one layer's chip says in its tooltip: a line per reading, named
    /// by its backend and folders where the layer has several.
    public func help(of layer: GamesSeeLayer) -> String {
        let ofLayer = readings.filter { $0.layer == layer }
        return ofLayer.map { reading in
            let said = reading.said
            // The engine's sentence names its backend and folder already.
            guard reading.shortOfCard == nil, ofLayer.count > 1 || !reading.folders.isEmpty,
                let place = reading.place
            else { return said }
            return "\(place): \(said)"
        }.joined(separator: "\n")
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
                lines += Self.distinct(ofLayer.compactMap { $0.whyUnknown.map($0.ofLayer) })
            }
            let unnamed = ofLayer.filter { $0.verdict != .other && $0.card == nil }
            lines += Self.distinct(unnamed.compactMap { $0.leftAsIs.map($0.ofLayer) })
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

    /// The files Cuvee reads but leaves as they are where they tell the
    /// picked card, once each; one that tells another says it in what is
    /// left to do, and a build Cuvee does not know in its plain line.
    public var leftAsIs: [LeftAsIs] {
        Self.distinct(
            readings.filter { $0.verdict != .other && $0.unsupported == nil }.compactMap(LeftAsIs.init))
    }

    private static func distinct<Line: Equatable>(_ lines: [Line]) -> [Line] {
        lines.reduce(into: []) { kept, line in if !kept.contains(line) { kept.append(line) } }
    }

    /// What one layer's chip shows, for the layer as a whole: another card
    /// where any reading tells one; else the pick where any tells it, a
    /// reading that could not be read, such as a backend that is not
    /// installed, taking nothing away; else each bottle's.
    public func status(of layer: GamesSeeLayer) -> LayerStatus {
        let verdicts = readings.filter { $0.layer == layer }.map(\.verdict)
        if verdicts.isEmpty { return .absent }
        if verdicts.contains(.other) { return .other }
        if verdicts.contains(.tells) { return .tells }
        if verdicts.contains(.perBottle) { return .perBottle }
        return .unknown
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

/// A reading that tells games another card or driver than the one picked,
/// and what makes it tell the pick.
public struct LeftToDo: Sendable, Hashable {
    /// The engine's sentence, naming the backend that serves the reading.
    public var sentence: String
    /// What makes it tell the pick, in the order to apply them, as the
    /// engine derived it from the files it read.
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

/// What makes a reading tell the picked card.
public enum Remedy: Sendable, Hashable {
    /// Applying the runner's GPU identity.
    case gpuIdentity
    /// Applying the GPU identity with this bottle ticked, which writes the
    /// card into its settings.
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

/// What a layer's chip says.
public enum LayerStatus: Sendable, Hashable {
    /// A reading of the layer tells the picked card, and none another.
    case tells
    /// A reading tells games another card or driver.
    case other
    /// No reading of the layer could be read.
    case unknown
    /// Each bottle decides what the layer tells, and no reading tells a
    /// card.
    case perBottle
    /// The runner or bottle has nothing at this layer.
    case absent
}

/// How a reading stands against the card picked for the runner.
public enum LayerVerdict: Sendable, Hashable {
    /// It tells the picked card.
    case tells
    /// It tells another card, another driver or the Apple GPU.
    case other
    /// Nothing could be read.
    case unread
    /// Each bottle decides what it tells, and nothing it reads is another
    /// card's.
    case perBottle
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
    public var vendorID: UInt16?
    public var deviceID: UInt16?
    /// The driver as the window shows it: NVIDIA's `621.24`, not Windows'
    /// `32.0.16.2124` (the engine's `shown_driver`).
    public var driver: String?
    /// The engine's reason when the card could not be read.
    public var whyUnknown: String?
    /// How it stands against the picked card.
    public var verdict: LayerVerdict
    /// The engine's sentence on what it tells instead of the picked card,
    /// naming its backend; nil unless it tells another, and on a bottle's
    /// runner-wide reading.
    public var shortOfCard: String?
    /// Whether it is the runner's own reading, shown on a bottle: the
    /// runner's card says it and offers its fix.
    public var runnerWide: Bool
    /// Whether it is off the picked card by its driver alone, which is
    /// older than Cuvee's.
    public var oldDriver: Bool
    /// The GPTK folders it was read in, every one that reads the same.
    public var folders: [String]
    /// What makes it tell the picked card; empty when it does.
    public var remedies: [Remedy]
    /// Why Cuvee leaves the file it was read from as it is, when it cannot
    /// patch it but still reads the card it names.
    public var leftAsIs: String?
    /// What it reports, in the engine's few words: a card's short name,
    /// the Apple GPU, or PCI ids. Nil when nothing could be read.
    public var tells: String?
    /// The file it was read from, when it is of a build Cuvee does not
    /// know and leaves as shipped.
    public var unsupported: UnsupportedFile?
    /// On D3DMetal's DXGI readings, the games D3DMetal names itself, which
    /// keep what it gives them; nil elsewhere or when the list was not read.
    public var namedGames: [NamedGame]?
    /// Whose bottles it is for, where a CrossOver's Intel and Arm files
    /// tell otherwise; nil where one reading stands for both.
    public var arch: BottleArch?

    public init(
        layer: GamesSeeLayer, backend: GraphicsBackend? = nil, source: String? = nil, card: String? = nil,
        vendorID: UInt16? = nil, deviceID: UInt16? = nil, driver: String? = nil, whyUnknown: String? = nil,
        verdict: LayerVerdict = .unread,
        shortOfCard: String? = nil, runnerWide: Bool = false, oldDriver: Bool = false, folders: [String] = [],
        remedies: [Remedy] = [],
        leftAsIs: String? = nil, tells: String? = nil, unsupported: UnsupportedFile? = nil,
        namedGames: [NamedGame]? = nil, arch: BottleArch? = nil
    ) {
        self.layer = layer
        self.backend = backend
        self.source = source
        self.card = card
        self.vendorID = vendorID
        self.deviceID = deviceID
        self.driver = driver
        self.whyUnknown = whyUnknown
        self.verdict = verdict
        self.shortOfCard = shortOfCard
        self.runnerWide = runnerWide
        self.oldDriver = oldDriver
        self.folders = folders
        self.remedies = remedies
        self.leftAsIs = leftAsIs
        self.tells = tells
        self.unsupported = unsupported
        self.namedGames = namedGames
        self.arch = arch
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

    /// Who gives the reading, for a chip's tooltip: its backend, with its
    /// GPTK folders, as in "D3DMetal (apple_gptk, apple_gptk3)", and whose
    /// bottles it is for where Intel and Arm bottles read apart; nil for
    /// Wine's, which every backend shares, where it stands for both.
    var place: String? {
        let named: String? =
            if let backend, backend != .unset {
                folders.isEmpty ? backend.title : "\(backend.title) (\(folders.joined(separator: ", ")))"
            } else {
                nil
            }
        guard let arch else { return named }
        return "\(named ?? layer.title) for \(arch.title) bottles"
    }

    /// A line of the card's notes, `said` of this reading's layer, naming
    /// whose bottles it is for where Intel and Arm bottles read apart.
    func ofLayer(_ said: String) -> String {
        "\(arch.map { "\(layer.title) for \($0.title) bottles" } ?? layer.title): \(said)"
    }

    /// Whether the reading is said in what is left to do: it tells another
    /// card than the pick, in the engine's sentence.
    var isLeftToDo: Bool { verdict == .other && shortOfCard != nil }

    /// What the reading says, for a chip's tooltip: the engine's sentence
    /// where it tells another card, what it tells, or why nothing was read.
    var said: String {
        if verdict == .other, let shortOfCard { return shortOfCard }
        if runnerWide, let tells { return "Reports \(Self.inSentence(tells)); the runner's card offers the fix." }
        if verdict == .unread || verdict == .perBottle, let whyUnknown { return whyUnknown }
        return (tells ?? card).map { "Tells \(Self.inSentence($0))." } ?? whyUnknown ?? ""
    }

    /// The engine's few words as they read inside a sentence: the Apple
    /// GPU takes "the"; a card's name stands alone.
    static func inSentence(_ tells: String) -> String {
        tells == appleGPU ? "the \(tells)" : tells
    }

    /// How the engine names the Apple GPU in its few words.
    static let appleGPU = "Apple GPU"
}
