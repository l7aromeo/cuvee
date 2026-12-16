import CuveeBackend
import Foundation

/// How much compiled shaders Metal may keep for each game, as one of the
/// sizes the engine writes.
public struct ShaderCacheSize: Sendable, Hashable {
    /// MiB in one of the GB a size is named in.
    private static let mebibytesPerGB = 1024
    private static let bytesPerMebibyte: UInt64 = 1 << 20

    public let mebibytes: Int

    public init(mebibytes: Int) {
        self.mebibytes = mebibytes
    }

    /// Every size offered, smallest first.
    public static let all = shaderCacheSizesMib().map { ShaderCacheSize(mebibytes: Int($0)) }
    /// The size a switch turned on starts with.
    public static let standard = ShaderCacheSize(mebibytes: Int(shaderCacheDefaultMib()))

    public var title: String { "\(mebibytes / Self.mebibytesPerGB) GB" }
    var bytes: UInt64 { UInt64(mebibytes) * Self.bytesPerMebibyte }
}

/// What the engine found of a CrossOver's larger shader cache: the state of
/// its files, the size they hold, which of its bottles it can cover, and the
/// room on the disk that holds the caches.
public struct ShaderCache: Sendable, Hashable {
    /// The two kinds of bottle a CrossOver runs, each with a Wine of its own.
    public enum Kind: String, Sendable, Hashable, CaseIterable {
        case intel = "Intel"
        case arm = "Arm"
    }

    /// Whether one kind of bottle can get the larger cache.
    public enum Cover: Sendable, Hashable {
        case covered
        /// This CrossOver has no Wine of the kind, so no such bottles.
        case absent
        case leftOut(LeftOut)
    }

    /// Why a kind of bottle keeps macOS's own limit. Each reason is the
    /// engine's clause.
    public enum LeftOut: Sendable, Hashable {
        /// Its ntdll.so has no room for the library's load command.
        case noRoom
        /// `file` is not one Cuvee knows.
        case unknownFile(file: String, reason: String)
        /// The limit was looked for in Metal's code and not found.
        case limitNotFound(reason: String)
        /// The limit could not be looked for.
        case notChecked(reason: String)
    }

    /// The files' state. A kind that is left out counts only where Cuvee's
    /// files are in it.
    public var state: PatchState
    /// The size the files hold; nil when they hold none Cuvee writes, or
    /// two different ones.
    public var size: ShaderCacheSize?
    public var intel: Cover
    public var arm: Cover
    /// Bytes free on the disk that holds the caches; nil when unread.
    public var freeBytes: UInt64?

    public init(
        state: PatchState, size: ShaderCacheSize? = nil, intel: Cover = .covered, arm: Cover = .covered,
        freeBytes: UInt64? = nil
    ) {
        self.state = state
        self.size = size
        self.intel = intel
        self.arm = arm
        self.freeBytes = freeBytes
    }

    /// Each kind left out, with why.
    var leftOut: [(kind: Kind, why: LeftOut)] {
        [(Kind.intel, intel), (.arm, arm)].compactMap { kind, cover in
            if case .leftOut(let why) = cover { (kind, why) } else { nil }
        }
    }

    /// True when each kind left out is so for this Mac's Metal, not for a
    /// file of the CrossOver.
    var onlyMetalIsInTheWay: Bool {
        leftOut.allSatisfy {
            switch $0.why {
            case .limitNotFound, .notChecked: true
            case .noRoom, .unknownFile: false
            }
        }
    }

    /// True when the larger cache can reach at least one kind of bottle.
    var coversAny: Bool { intel == .covered || arm == .covered }
}

// MARK: - What the row says

extension ShaderCache {
    static let limitNotFound =
        "Cuvee couldn't find the shader limit in macOS's Metal, so it can't raise it. Games work as before."
    static let notChecked =
        "Cuvee couldn't check macOS's Metal, so it can't raise the shader limit. Games work as before."
    static let noEffect =
        "It has no effect now: Cuvee no longer finds the shader limit in macOS's Metal. You can turn it off."
    static let effectUnknown =
        "Cuvee couldn't check macOS's Metal, so it can't tell whether this still works. You can turn it off."
    /// The file with no room, and why, as the CPU switch says it.
    private static let noRoomFile = "ntdll.so"
    private static let noRoomReason = "it has no room for the library's load command"

    /// Why no bottle can get the larger cache, in one line for both kinds
    /// where it is the same for both; nil when one can.
    var unavailable: String? {
        guard !coversAny, !leftOut.isEmpty else { return nil }
        let whole = leftOut.map { Self.whole($0.why) }
        return Set(whole).count == 1 ? whole[0] : leftOut.map(Self.line).joined(separator: " ")
    }

    private static func whole(_ why: LeftOut) -> String {
        switch why {
        case .noRoom: UnsupportedPart.leftAsShipped(noRoomFile, because: noRoomReason)
        case .unknownFile(let file, let reason): UnsupportedPart.leftAsShipped(file, because: reason)
        case .limitNotFound: limitNotFound
        case .notChecked: notChecked
        }
    }

    /// One line for each kind of bottle left out while the other is not.
    var leftOutLines: [String] { coversAny ? leftOut.map(Self.line) : [] }

    private static func line(_ kind: Kind, _ why: LeftOut) -> String {
        let bottles = "\(kind.rawValue) bottles"
        return switch why {
        case .noRoom, .unknownFile: "\(bottles) keep 1 GB. \(whole(why))"
        case .limitNotFound: "\(bottles) keep 1 GB: Cuvee couldn't find the limit in Metal's \(kind.rawValue) code."
        // Its library looks for the limit itself when a game starts, so a
        // kind that was covered before may still be.
        case .notChecked: "\(bottles) may keep 1 GB: Cuvee couldn't check Metal's \(kind.rawValue) code."
        }
    }

    /// Why each kind is left out, in the engine's words, for the Log.
    var logReasons: [(kind: Kind, reason: String)] {
        leftOut.map { kind, why in
            switch why {
            case .noRoom: (kind, Self.noRoomReason)
            case .unknownFile(let file, let reason): (kind, "\(file): \(reason)")
            case .limitNotFound(let reason), .notChecked(let reason): (kind, reason)
            }
        }
    }

    /// Said where Cuvee's files are in place but reach no bottle any more,
    /// as after a macOS update; nil where they work.
    var lostEffect: String? {
        guard !coversAny, !leftOut.isEmpty else { return nil }
        let unchecked = leftOut.contains { if case .notChecked = $0.why { true } else { false } }
        return unchecked ? Self.effectUnknown : Self.noEffect
    }

    /// Warns that one game's cache of `size` would fill the disk; nil where
    /// it would not, or the free space was not read.
    func lowSpace(for size: ShaderCacheSize) -> String? {
        guard let freeBytes, freeBytes < size.bytes else { return nil }
        let gigabytes = freeBytes / Self.bytesPerGigabyte
        let free = gigabytes == 0 ? "Less than 1 GB is free" : "Only \(gigabytes) GB is free"
        return "\(free) on this disk. One game could fill it."
    }

    /// Free space is told in the decimal GB Finder shows.
    private static let bytesPerGigabyte: UInt64 = 1_000_000_000
}
