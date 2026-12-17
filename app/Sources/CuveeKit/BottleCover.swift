/// The two kinds of bottle a CrossOver runs, each with a Wine of its own.
enum BottleKind: String, Sendable, Hashable, CaseIterable {
    case intel = "Intel"
    case arm = "Arm"
}

/// Whether one kind of bottle can get a fix that Cuvee's library brings, and
/// why not where it can't.
public enum BottleCover<Why: Sendable & Hashable>: Sendable, Hashable {
    case covered
    /// This CrossOver has no Wine of the kind, so no such bottles.
    case absent
    case leftOut(Why)
}

/// A fix that reaches each kind of bottle on its own.
protocol CoversBottles {
    associatedtype Why: Sendable & Hashable

    var intel: BottleCover<Why> { get }
    var arm: BottleCover<Why> { get }

    /// Why a kind is left out, as the row says it where it is so for all.
    static func whole(_ why: Why) -> String
    /// The same for one kind of bottle, naming it.
    static func line(_ kind: BottleKind, _ why: Why) -> String
}

extension CoversBottles {
    /// Each kind left out, with why.
    var leftOut: [(kind: BottleKind, why: Why)] {
        [(BottleKind.intel, intel), (.arm, arm)].compactMap { kind, cover in
            if case .leftOut(let why) = cover { (kind, why) } else { nil }
        }
    }

    /// True when the fix can reach at least one kind of bottle.
    var coversAny: Bool { intel == .covered || arm == .covered }

    /// Why no bottle can get the fix, in one line for both kinds where it
    /// is the same for both; nil when one can.
    var unavailable: String? {
        guard !coversAny, !leftOut.isEmpty else { return nil }
        let whole = leftOut.map { Self.whole($0.why) }
        return Set(whole).count == 1 ? whole[0] : leftOut.map(Self.line).joined(separator: " ")
    }

    /// One line for each kind of bottle left out while the other is not.
    var leftOutLines: [String] { coversAny ? leftOut.map(Self.line) : [] }
}

/// The file Cuvee's library is loaded from, and why it can't be where the
/// file has no room, as the CPU switch says it.
enum LibraryRoom {
    static let file = "ntdll.so"
    static let reason = "it has no room for the library's load command"
}
