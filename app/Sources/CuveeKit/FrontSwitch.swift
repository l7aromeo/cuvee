/// Why a kind of bottle can't have D3DMetal opened through Cuvee's library in
/// front of it. Each reason is the engine's clause.
public enum FrontLeftOut: Sendable, Hashable {
    /// Its ntdll.so has no room for the library's load command.
    case noRoom
    /// `file`, which the switch would change, is not one Cuvee knows.
    case unknownFile(file: String, reason: String)
    /// This CrossOver has no D3DMetal.
    case noD3DMetal
    /// Its D3DMetal is too old for the library.
    case tooOld
    /// `file` of its D3DMetal is not built as Cuvee expects.
    case unknownD3DMetal(file: String, reason: String)
}

/// What the engine found of a switch that is a part of Cuvee's library in
/// front of D3DMetal: fixing ray tracing crashes, or multi frame generation.
/// Each is on by a setting of its own, and the library goes in with the first
/// and out with the last, so neither needs the other.
protocol FrontSwitch: CoversBottles where Why == FrontLeftOut {
    /// The files' state. A kind that is left out counts only where Cuvee's
    /// files are in it.
    var state: PatchState { get }
    /// What the switch turns on, within a sentence.
    static var what: String { get }
    /// What a CrossOver without D3DMetal lacks it for, as a clause.
    static var needsD3DMetal: String { get }
}

extension FrontSwitch {
    /// True when each kind left out lacks only a D3DMetal that can be opened
    /// through the library, which installing one brings: no file is of an
    /// unknown build.
    var onlyNeedsD3DMetal: Bool {
        leftOut.allSatisfy {
            switch $0.why {
            case .noD3DMetal, .tooOld: true
            case .noRoom, .unknownFile, .unknownD3DMetal: false
            }
        }
    }

    // MARK: - What the row says

    static var noD3DMetal: String { "This CrossOver has no D3DMetal, \(needsD3DMetal). \(frontInstallNewest)" }
    static var tooOld: String { "This CrossOver's D3DMetal is too old for \(what). \(frontInstallNewest)" }

    static func whole(_ why: FrontLeftOut) -> String {
        switch why {
        case .noRoom: UnsupportedPart.leftAsShipped(LibraryRoom.file, because: LibraryRoom.reason)
        case .unknownFile(let file, let reason), .unknownD3DMetal(let file, let reason):
            UnsupportedPart.leftAsShipped(file, because: reason)
        case .noD3DMetal: noD3DMetal
        case .tooOld: tooOld
        }
    }

    static func line(_ kind: BottleKind, _ why: FrontLeftOut) -> String {
        "\(kind.rawValue) bottles don't get \(what). \(whole(why))"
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
            case .tooOld: "this CrossOver's D3DMetal is too old for \(Self.what)."
            case .unknownD3DMetal: "Cuvee doesn't know this CrossOver's D3DMetal."
            case .noRoom, .unknownFile: "Cuvee doesn't know this CrossOver's files."
            }
        return frontHasNoEffect(cause)
    }
}

/// The newest, as not every release of 4 can be opened through the library. A
/// GPTK install queued lets the switch turn on in the same Apply.
private let frontInstallNewest = "Queue the newest Game Porting Toolkit 4 in the GPTK row to turn this on."

/// What a switch that is on says where it does nothing, for `cause`, a
/// sentence.
func frontHasNoEffect(_ cause: String) -> String { "It has no effect now: \(cause) You can turn it off." }

/// The switches that are parts of the library in front of D3DMetal. They
/// queue as the other switches do (RunnerSwitches.swift).
extension AppModel {
    /// What `section`'s switch on `runner` holds, where it is one of these.
    func frontSwitch(_ section: PatchSection, of runner: Runner) -> (any FrontSwitch)? {
        switch section {
        case .rayTracing: runner.rayTracing
        case .frameGeneration: runner.frameGeneration
        case .wine, .gptk, .dxmt, .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .framePacing:
            nil
        }
    }

    /// What changing `found` on `runner` to `choice` does, which is `turnOn`
    /// or `turnOff`; unavailable, with why, where it cannot. Turning a patch
    /// off always can, also where it reaches no bottle any more; turning it on
    /// waits while GPTK is queued to go back. Where only a
    /// D3DMetal is missing, a GPTK install in the same Apply lets it turn on:
    /// the install runs first, and the engine then judges the D3DMetal it put
    /// in. `held` is a reason of the switch's own why it cannot turn on.
    func frontEligibility(
        _ found: some FrontSwitch, of runner: Runner, to choice: SwitchChoice, turnOn: String, turnOff: String,
        held: String? = nil
    ) -> Eligibility {
        switch found.state {
        case .missing: return .unavailable(Self.frontNotFound)
        case .unsupported(let reason), .anotherVersion(let reason): return .unavailable(reason)
        case .original, .patched, .partlyPatched, .patchedUnsigned, .patchedEarlierIdentity: break
        }
        guard choice != .off else { return .change(turnOff) }
        if let held { return .unavailable(held) }
        if goesBack(.gptk, runner.path) { return .unavailable(Self.frontWaitsForGPTK) }
        guard let leftOut = found.unavailable else { return .change(turnOn) }
        guard found.onlyNeedsD3DMetal, let version = gptkInstalled(into: runner) else { return .unavailable(leftOut) }
        return .change(Self.frontTurnOn(turnOn, after: version))
    }

    /// Whether `section`'s switch on `runner` waits on a GPTK install in the
    /// same run: none of its bottles can get it before.
    func waitsOnGPTK(_ section: PatchSection, _ runner: Runner) -> Bool {
        guard let found = frontSwitch(section, of: runner) else { return false }
        return found.unavailable != nil && found.onlyNeedsD3DMetal
    }

    static func frontTurnOn(_ turnOn: String, after version: String) -> String {
        "\(turnOn), once GPTK \(version) is installed"
    }
    nonisolated public static let frontNotFound = "Its ntdll.so was not found."
    /// Why such a switch can't be turned on while the D3DMetal it would need
    /// goes: which one CrossOver's own is shows only once that is back.
    nonisolated static let frontWaitsForGPTK =
        "The Game Porting Toolkit is queued to go back. Turn it on again, or apply that first."
    /// The row's line where a switch waited on a GPTK install in the same run
    /// that did not finish: nothing was asked of the engine.
    static let waitedOnGPTK = "Not changed: it waited on the GPTK install, which did not finish."
}
