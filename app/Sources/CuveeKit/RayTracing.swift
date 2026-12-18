/// What the engine found of a CrossOver's ray tracing fix: the state of its
/// files, and which of its bottles it can reach.
public struct RayTracing: Sendable, Hashable, CoversBottles {
    /// Whether one kind of bottle can get the fix.
    public typealias Cover = BottleCover<LeftOut>

    /// Why a kind of bottle can't get the fix. Each reason is the engine's
    /// clause.
    public enum LeftOut: Sendable, Hashable {
        /// Its ntdll.so has no room for the library's load command.
        case noRoom
        /// `file`, which the switch would change, is not one Cuvee knows.
        case unknownFile(file: String, reason: String)
        /// This CrossOver has no D3DMetal.
        case noD3DMetal
        /// Its D3DMetal is too old for the fix.
        case tooOld
        /// `file` of its D3DMetal is not built as Cuvee expects.
        case unknownD3DMetal(file: String, reason: String)
    }

    /// The files' state. A kind that is left out counts only where Cuvee's
    /// files are in it.
    public var state: PatchState
    public var intel: Cover
    public var arm: Cover

    public init(state: PatchState, intel: Cover = .covered, arm: Cover = .covered) {
        self.state = state
        self.intel = intel
        self.arm = arm
    }

    /// True when each kind left out lacks only a D3DMetal that can take the
    /// fix, which installing one brings: no file is of an unknown build.
    var onlyNeedsD3DMetal: Bool {
        leftOut.allSatisfy {
            switch $0.why {
            case .noD3DMetal, .tooOld: true
            case .noRoom, .unknownFile, .unknownD3DMetal: false
            }
        }
    }
}

// MARK: - What the row says

extension RayTracing {
    static let noD3DMetal = "This CrossOver has no D3DMetal, where the crash happens. \(installNewest)"
    static let tooOld = "This CrossOver's D3DMetal is too old for this fix. \(installNewest)"
    /// The newest, as not every release of 4 takes the fix. A GPTK install
    /// queued lets the switch turn on in the same Apply.
    private static let installNewest = "Queue the newest Game Porting Toolkit 4 in the GPTK row to turn this on."
    private static let canTurnOff = "You can turn it off."

    static func whole(_ why: LeftOut) -> String {
        switch why {
        case .noRoom: UnsupportedPart.leftAsShipped(LibraryRoom.file, because: LibraryRoom.reason)
        case .unknownFile(let file, let reason), .unknownD3DMetal(let file, let reason):
            UnsupportedPart.leftAsShipped(file, because: reason)
        case .noD3DMetal: noD3DMetal
        case .tooOld: tooOld
        }
    }

    static func line(_ kind: BottleKind, _ why: LeftOut) -> String {
        "\(kind.rawValue) bottles don't get this fix. \(whole(why))"
    }

    /// Why each kind is left out, in the engine's words, for the Log. A
    /// D3DMetal to install is no build Cuvee lacks, so it is not logged.
    var logReasons: [(kind: BottleKind, reason: String)] {
        leftOut.compactMap { kind, why in
            switch why {
            case .noRoom: (kind, LibraryRoom.reason)
            case .unknownFile(let file, let reason), .unknownD3DMetal(let file, let reason):
                (kind, "\(file): \(reason)")
            case .noD3DMetal, .tooOld: nil
            }
        }
    }

    /// Said where Cuvee's files are in place but reach no bottle any more,
    /// as after another D3DMetal was installed; nil where they work.
    var lostEffect: String? {
        guard !coversAny, let why = leftOut.first?.why else { return nil }
        let cause =
            switch why {
            case .noD3DMetal: "this CrossOver has no D3DMetal."
            case .tooOld: "this CrossOver's D3DMetal is too old for this fix."
            case .unknownD3DMetal: "Cuvee doesn't know this CrossOver's D3DMetal."
            case .noRoom, .unknownFile: "Cuvee doesn't know this CrossOver's files."
            }
        return "It has no effect now: \(cause) \(Self.canTurnOff)"
    }
}
