import Foundation

/// A file of a build Cuvee does not know yet, which it leaves as the vendor
/// shipped it, as the engine read it.
public struct UnsupportedFile: Sendable, Hashable {
    /// The file's name, such as "winemac.so".
    public var file: String
    /// Why the engine does not know it, in its own words. It names offsets
    /// and patterns, so it goes to the Log, never to a card.
    public var detail: String

    public init(file: String, detail: String) {
        self.file = file
        self.detail = detail
    }
}

/// A part of a runner Cuvee leaves as shipped because it does not support
/// its build yet, as one plain line says it on the runner's row and in its
/// What games are told card.
public struct UnsupportedPart: Sendable, Hashable {
    /// The part, as in "CrossOver 26.3's Wine" or "DXMT's NVAPI".
    public var part: String
    /// What it tells games, in the engine's few words; nil when the engine
    /// could not read it, or when what is left to do says it.
    public var tells: String?
    /// The file the engine does not know; nil where only its row's state
    /// says so.
    public var file: UnsupportedFile?
    /// The part came with a DXMT Cuvee installed, rather than with the
    /// runner.
    public var installed: Bool

    public init(part: String, tells: String? = nil, file: UnsupportedFile? = nil, installed: Bool = false) {
        self.part = part
        self.tells = tells
        self.file = file
        self.installed = installed
    }

    /// What follows the part's name in every line of a part the runner
    /// shipped with.
    public static let leftAsShipped = "not supported yet, left as shipped."
    /// What follows it for DXMT's NVAPI in a DXMT Cuvee installed.
    public static let installedAsShipped = "not supported yet, installed as DXMT ships it."

    /// The line, with what the part tells games only where the engine read
    /// it and nothing else on the page says it.
    public var line: String {
        let line = "\(part): \(installed ? Self.installedAsShipped : Self.leftAsShipped)"
        guard let tells else { return line }
        return "\(line) It tells games \(LayerReading.inSentence(tells))."
    }

    /// The Log's line, with the engine's own reason.
    public var logLine: String? {
        file.map { "\(part) is not supported yet: \($0.file): \($0.detail)" }
    }

    /// The line for `file`, which a switch would change in a build Cuvee
    /// does not know, with the engine's `reason`, a clause such as "it has
    /// no room for the library's load command", as its second sentence.
    public static func leftAsShipped(_ file: String, because reason: String) -> String {
        "\(file): \(leftAsShipped) \(reason.prefix(1).uppercased())\(reason.dropFirst())."
    }

    /// How the engine begins its reason for a file holding Cuvee's lines as
    /// another version of Cuvee wrote them, which is no build Cuvee does not
    /// know.
    static let anotherVersionShape = "it holds lines another version of Cuvee wrote"

    /// Whether the engine's `reason` is that a file holds lines another
    /// version of Cuvee wrote.
    public static func isAnotherVersion(_ reason: String) -> Bool {
        reason.hasPrefix(anotherVersionShape)
    }

    /// The line for `file` when it holds lines another version of Cuvee
    /// wrote: the engine's `reason`, which says how to take them out, as
    /// its sentence.
    public static func heldByAnotherVersion(_ file: String, because reason: String) -> String {
        "\(file): \(reason.prefix(1).uppercased())\(reason.dropFirst())."
    }

    /// The Wine of `runner`, named with its release, as in "CrossOver
    /// 26.3's Wine".
    public static func wine(of runner: Runner) -> String {
        "\(runner.nameWithRelease)'s Wine"
    }

    /// The D3DMetal of the GPTK folder `folder`, as in "D3DMetal 3.0
    /// (apple_gptk3)".
    public static func d3dmetal(of folder: GPTKFolder) -> String {
        "\(["D3DMetal", folder.version].compactMap { $0 }.joined(separator: " ")) (\(folder.name))"
    }

    /// DXMT's NVAPI, whose part is named by its backend and layer.
    public static let dxmtNVAPI = "DXMT's NVAPI"
}
