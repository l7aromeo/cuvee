import CuveeBackend
import Foundation

/// Which family of Wine runner an install belongs to. The family decides
/// where its files sit and which patches apply to it.
public enum RunnerKind: String, Sendable, Hashable, CaseIterable {
    case crossover
    case yaagl

    /// Name shown to the user for the family as a whole.
    public var title: String {
        switch self {
        case .crossover: "CrossOver"
        case .yaagl: "Yaagl"
        }
    }

    /// False for a family that runs every game in its own prefix, inside the
    /// runner: Yaagl. A job on such a runner names no bottles, and the engine
    /// refuses one that does.
    public var hasBottles: Bool {
        switch self {
        case .crossover: true
        case .yaagl: false
        }
    }
}

/// What the engine found when it checked a runner's Wine patch, summed up
/// over its files. The app shows exactly this; it never assumes a state the
/// engine did not report.
public enum PatchState: Sendable, Hashable {
    /// Every file is as shipped.
    case original
    /// Every file carries the current identity.
    case patched
    /// Patched by the earlier scripts, with their identity (driver 621.24),
    /// or, for a switch, by an earlier version of Cuvee. Applying moves it
    /// to the current one.
    case patchedEarlierIdentity
    /// Some files are patched and others not; applying finishes the job.
    case partlyPatched
    /// Every file holds the identity, but codesign rejects one, so CrossOver
    /// will not load it (work stopped between writing and signing). Applying
    /// signs it.
    case patchedUnsigned
    /// A file is missing or is a build the engine does not know. The reason
    /// is the engine's sentence and names the file.
    case unsupported(reason: String)
    /// A file holds Cuvee's lines as another version of Cuvee wrote them,
    /// which this version can't change. The reason names the file and how
    /// to take them out.
    case anotherVersion(reason: String)
    /// None of the files exists.
    case missing

    /// True while some of the patch is there, whole or not: games may use it,
    /// and the originals can be put back. What another version wrote, this
    /// one can't take out.
    public var isInPlace: Bool {
        switch self {
        case .patched, .patchedEarlierIdentity, .partlyPatched, .patchedUnsigned: true
        case .original, .unsupported, .anotherVersion, .missing: false
        }
    }
}

/// Something that stops the engine from writing to an install right now.
/// A Windows process still running on a Wine that has been removed, such as
/// one a deleted CrossOver left behind. It keeps files open in a bottle and
/// ignores a plain quit.
public struct WineProcess: Sendable, Hashable {
    public let pid: UInt32
    /// Its file name, such as `winedevice.exe`.
    public let name: String
    /// The files and folders it has open, its working folder included.
    public let files: [String]

    public init(pid: UInt32, name: String, files: [String]) {
        self.pid = pid
        self.name = name
        self.files = files
    }
}

/// A game's crash handler still running after the game closed. It keeps
/// the game's shader cache locked, so the next launch may compile its
/// shaders again, and it keeps files of the runner it runs on open.
public struct LeftHandler: Sendable, Hashable {
    public let pid: UInt32
    /// Its file name, such as `crashpad_handler.exe`.
    public let name: String
    /// The closed game's program, such as `Game.exe`: the name of the
    /// shader cache folder the handler holds.
    public let game: String

    public init(pid: UInt32, name: String, game: String) {
        self.pid = pid
        self.name = name
        self.game = game
    }
}

/// How a Force Quit of one leftover process ended, with the engine's
/// sentence where it did not simply end it.
public struct ForceQuitResult: Sendable, Hashable {
    public enum Outcome: Sendable, Hashable {
        case quit
        /// It had already ended.
        case gone(String)
        /// It is no longer a leftover, so it was left running.
        case notLeftover(String)
        /// It is no longer the crash handler of a closed game, or that
        /// could not be told, so nothing was signalled. The sentence says
        /// why.
        case leftRunning(String)
        case failed(String)
    }

    public let pid: UInt32
    public let outcome: Outcome

    public init(pid: UInt32, _ outcome: Outcome) {
        self.pid = pid
        self.outcome = outcome
    }
}

/// The engine checks these before every apply and restore, and refuses with
/// the same list.
public struct Blocker: Sendable, Hashable {
    public enum Kind: Sendable, Hashable {
        /// The app is running; its libraries would be replaced under it.
        case running
        /// Whether the app is running could not be checked.
        case cannotCheckRunning
        /// The bundle was downloaded and never opened. Gatekeeper would check
        /// every file on first launch and report a patched bundle as damaged.
        case awaitingFirstLaunch
        /// The user cannot write to a folder the patch needs.
        case notWritable
        /// macOS refused a change inside another app's bundle because Cuvee
        /// does not have App Management (Privacy & Security).
        case needsAppManagement
        /// The disk lacks the room a download or install needs.
        case notEnoughSpace

        /// True for the kinds that change while the window is open, as the
        /// runner's app, launcher or Wine starts and stops: what a check of
        /// running state alone reads again.
        public var isAboutRunning: Bool {
            self == .running || self == .cannotCheckRunning
        }

        /// True for the kinds the user clears outside Cuvee without touching
        /// what they queued: quitting the runner, or granting App
        /// Management. A row ticked before one appears stays ticked, and
        /// Apply waits for it.
        public var holdsTick: Bool {
            isAboutRunning || self == .needsAppManagement
        }

        /// What a row waits for, in a few words, where the page already
        /// shows the engine's whole sentence once.
        public var need: String {
            switch self {
            case .running: "Needs the runner quit first."
            case .cannotCheckRunning: "Needs a check that the runner is not running."
            case .awaitingFirstLaunch: "Needs the runner opened once first."
            case .notWritable: "Needs write access first."
            case .needsAppManagement: "Needs App Management first."
            case .notEnoughSpace: "Needs more disk space first."
            }
        }
    }

    public var kind: Kind
    /// The engine's own sentence, shown as it is, for example "CrossOver
    /// Preview is running. Quit it, including any running bottles, and try
    /// again."
    public var message: String

    public init(_ kind: Kind, _ message: String) {
        self.kind = kind
        self.message = message
    }
}

/// One part of a patch as the engine found it: a library of a runner's
/// Wine, for Yaagl also a DXMT setting, or a GPTK file in a bottle.
public struct WinePart: Sendable, Hashable {
    /// The engine's label, for example "winemac.so", "NVIDIA mode" or
    /// "nvapi64.dll".
    public var label: String
    public var state: State
    /// For a DLL Cuvee mirrors into a bottle: whose copy it is, there now
    /// when it reads patched, replaced since when it reads reverted. Nil
    /// for everything else, and for a DLL neither mirror wrote.
    public var copier: DLLCopier?
    /// For a mirrored DLL that reads reverted: CrossOver put Wine's own
    /// placeholder back over the copy when it updated the bottle.
    public var crossOverPutBack: Bool
    /// The engine's sentence on a part its switch leaves as it is, such as
    /// a build it does not support yet; nil where it says none.
    public var note: String?

    public enum State: Sendable, Hashable {
        case missing
        case original
        case patched
        /// Patched with the identity an earlier version of Cuvee wrote.
        case patchedEarlierIdentity
        case partlyPatched
        /// Patched, but its signature does not verify.
        case patchedUnsigned
        /// Not a build the engine knows, with its reason, which goes to the
        /// Log; the row says it in a plain line.
        case unrecognised(reason: String)
        /// Holds Cuvee's lines as another version of Cuvee wrote them, with
        /// the engine's reason, which says how to take them out.
        case anotherVersion(reason: String)
        /// A setting that holds the user's own value for these keys, kept as
        /// it is. The engine counts it as patched.
        case ownValues(keys: [String])
        /// Cuvee put this file in place and something has replaced it since.
        /// Apply puts it back.
        case reverted
    }

    public init(
        _ label: String, _ state: State, copier: DLLCopier? = nil, crossOverPutBack: Bool = false, note: String? = nil
    ) {
        self.label = label
        self.state = state
        self.copier = copier
        self.crossOverPutBack = crossOverPutBack
        self.note = note
    }

    /// The line under its switch for a part the switch leaves as it is:
    /// the engine's note after the part's name, or, without one, the line
    /// of a build Cuvee does not support yet. Nil for a part it changes.
    var leftAloneLine: String? {
        if let note, let first = note.first {
            return "\(label): \(first.lowercased())\(note.dropFirst())"
        }
        switch state {
        case .unrecognised, .anotherVersion: return sentence
        default: return nil
        }
    }

    /// Whether the part is left alone for a reason other than its build:
    /// the engine's note says something else than that it is not
    /// supported yet.
    var leftAloneForAnotherReason: Bool {
        guard let line = leftAloneLine else { return false }
        return !line.hasSuffix(UnsupportedPart.leftAsShipped)
    }

    /// True when the part says something its runner's summary does not.
    /// Own values and unrecognised builds have no summary of their own, so
    /// they always do.
    func addsTo(_ summary: PatchState) -> Bool {
        switch (state, summary) {
        case (.missing, .missing), (.original, .original), (.patched, .patched),
            (.patchedEarlierIdentity, .patchedEarlierIdentity), (.partlyPatched, .partlyPatched),
            (.patchedUnsigned, .patchedUnsigned):
            false
        default: true
        }
    }

    /// The part in a sentence, for the row's note.
    var sentence: String {
        switch state {
        case .ownValues(let keys): "\(label): Keeps your own value for \(keys.joined(separator: ", "))."
        case .missing: "\(label): not found."
        case .original: "\(label): not patched."
        case .patched: "\(label): patched."
        case .patchedEarlierIdentity: "\(label): patched with the earlier identity."
        case .partlyPatched: "\(label): partly patched."
        case .patchedUnsigned: "\(label): patched, not signed."
        case .unrecognised: "\(label): \(UnsupportedPart.leftAsShipped)"
        case .anotherVersion(let reason): UnsupportedPart.heldByAnotherVersion(label, because: reason)
        case .reverted: "\(label): replaced since; Apply puts it back."
        }
    }
}

/// A graphics component (GPTK or DXMT) as found in one install or bottle.
public enum ComponentState: Sendable, Hashable {
    /// The install or bottle has no place for this component.
    case notApplicable
    /// Nothing of the component is there.
    case absent
    /// The copy the runner shipped with, untouched.
    case stock(version: String?)
    /// A copy Cuvee installed, with the version it installed.
    case installed(version: String)
    /// Present, but in a layout the engine does not know.
    case unsupported(reason: String)
    /// Present, with nothing known about who put it there.
    case present(version: String?)
    /// The engine does not report this yet.
    case unknown
}

/// A card a runner can be made to report, as the engine offers them: each
/// value cited, each name fitting every place it is written.
public enum Card: String, Sendable, Hashable, CaseIterable, Codable {
    case rtx4090
    case rtx5090
    case rtx4070
    case rtx4080

    /// The card every runner reports until another is picked.
    public static let `default`: Card = .rtx4090

    /// The cards the picker shows above its divider.
    public static let featured: [Card] = [.rtx4090, .rtx5090]

    /// The rest, below the divider, in ascending order.
    public static let others: [Card] = [.rtx4070, .rtx4080]

    /// NVIDIA's short name, as NVAPI gives it.
    public var title: String {
        switch self {
        case .rtx4090: "RTX 4090"
        case .rtx5090: "RTX 5090"
        case .rtx4070: "RTX 4070"
        case .rtx4080: "RTX 4080"
        }
    }

    /// The name Wine's device list and DXGI give it.
    public var fullName: String { "NVIDIA GeForce \(title)" }

    /// Games offer DLSS Multi Frame Generation, 3x and 4x, only on an RTX
    /// 50 card.
    public var offersMultiFrameGeneration: Bool { self == .rtx5090 }
}

/// A GPTK folder inside a runner, as the engine found it: CrossOver 27 has
/// apple_gptk and the older apple_gptk3.
public struct GPTKFolder: Sendable, Hashable {
    /// Folder name, for example "apple_gptk3".
    public var name: String
    /// D3DMetal version found in it, when the engine could read one.
    public var version: String?
    /// State of the GPU identity patch on its D3DMetal, when reported.
    public var identity: PatchState?
    /// The card its D3DMetal reports, when it holds one of Cuvee's.
    public var card: Card?

    public init(name: String, version: String?, identity: PatchState? = nil, card: Card? = nil) {
        self.name = name
        self.version = version
        self.identity = identity
        self.card = card
    }
}

/// CrossOver's lib/apple_crossarchitecture beside lib/apple_gptk, as the
/// engine found it. Installing a GPTK release that carries CrossArchitecture
/// changes it together with lib/apple_gptk.
public struct CrossArchitecture: Sendable, Hashable {
    /// Whose it is.
    public enum Source: Sendable, Hashable {
        /// As CrossOver shipped it.
        case crossOver
        /// Put in by Cuvee with the GPTK release named.
        case cuvee(release: String)
        /// Neither, so Cuvee does not keep it.
        case other
    }

    public var source: Source
    /// Whether CrossOver's own is kept, so Restore can put it back.
    public var originalKept: Bool

    public init(source: Source, originalKept: Bool) {
        self.source = source
        self.originalKept = originalKept
    }
}

/// One Wine runner install: a CrossOver bundle or one Yaagl edition's
/// folder. Each Yaagl edition (Yaagl, Yaagl OS, Yaagl ZZZ OS, …) has its own
/// Wine and prefix, and is a runner of its own.
public struct Runner: Identifiable, Sendable, Hashable {
    public var id: URL { path }
    public var kind: RunnerKind
    /// Display name, for example "CrossOver Preview".
    public var name: String
    /// The .app bundle for CrossOver, the edition's support folder for Yaagl.
    public var path: URL
    /// Version of the runner itself, for example "27.0.0.41303", when known.
    public var version: String?
    /// Version of the Wine it carries, for example "11.21".
    public var wineVersion: String?
    /// State of the GPU identity patch on its Wine.
    public var wine: PatchState
    /// The parts that make up that state, in the engine's order.
    public var wineParts: [WinePart]
    /// The backend the runner runs every game with, when it decides that
    /// itself: Yaagl, from its launcher. Nil for CrossOver, whose bottles
    /// each choose, and when the engine could not read it.
    public var renderBackend: GraphicsBackend?
    /// State of a GPTK install by Cuvee into this runner.
    public var gptk: ComponentState
    /// Every GPTK folder the runner has, as found.
    public var gptkFolders: [GPTKFolder]
    /// Whether Cuvee kept CrossOver's own GPTK before replacing it, so
    /// Restore can put it back. False after an earlier tool replaced it
    /// first; nil when the engine does not report it.
    ///
    /// The engine's GPTK view reports this (`original_kept`); the bridge
    /// (GPTK pull request 7) may bring it with the install's source.
    public var gptkOriginalKept: Bool?
    /// The CrossArchitecture folder a GPTK install changes with GPTK's,
    /// where CrossOver has one.
    public var gptkCrossArchitecture: CrossArchitecture?
    /// The card Wine reports when every file holds one of Cuvee's; `wine`
    /// is judged against it, or against the default card without one.
    public var card: Card?
    /// The card an earlier tool's identity in Wine names, while `wine` is
    /// ``PatchState/patchedEarlierIdentity`` and the engine knows it.
    public var earlierCard: Card?
    public var dxmt: ComponentState
    /// The card DXMT's NVAPI tells, when it tells one of Cuvee's.
    public var dxmtCard: Card?
    /// What the engine read of its DXMT folder beyond the state, one
    /// sentence each: its NVAPI, Direct3D 12, and whether the vendor's
    /// folder is kept for Restore.
    public var dxmtNotes: [String]
    /// True when its DXMT folder holds Direct3D 12's DLL.
    public var dxmtHasD3D12: Bool
    /// Whether Restore can put back the DXMT it shipped with once Cuvee's
    /// replaces what is there: false where an earlier tool's build was
    /// replaced, which kept nothing.
    public var dxmtRestorable: Bool
    /// Whether it runs Arm bottles beside Intel ones: CrossOver 27.
    public var armBottles: Bool
    /// Whether its Arm bottles may run D3DMetal: its arm64 Wine loads it,
    /// as the engine read from disk.
    public var d3dmetalInArm: Bool
    /// Whether the GPTK folder it uses holds the DLLs Arm bottles take.
    public var gptkServesArm: Bool
    /// What its DXMT folder gives Arm bottles; nil where it has no Arm
    /// files.
    public var dxmtArm: DXMTArmSide?
    /// State of the patch that hides WINELOADER from games: Patched means
    /// hidden. Nil where Cuvee offers no such patch: Yaagl.
    public var wineloader: PatchState?
    /// State of the patch that starts a CrossOver's launcher apps with the
    /// bottle's variables: Patched means its launcher holds it. Nil where
    /// Cuvee offers no such patch: Yaagl.
    public var launcherEnv: PatchState?
    /// State of the patch that fills in the CPU features Rosetta lacks:
    /// Patched means CrossOver's x86_64 ntdll.so loads Cuvee's library and
    /// the library is there. Nil where Cuvee offers no such patch: Yaagl.
    public var cpuFeatures: PatchState?
    /// State of the patch that fixes in-game videos, summed up from the
    /// builds of CrossOver's video decoder it is for and Cuvee's WMV and WMA
    /// decoder: a build Cuvee does not know beside a known x86_64 one is
    /// left out, as is the WMV and WMA decoder where the engine leaves it as
    /// it is, and only ``videoDecoderParts`` says it. Nil where Cuvee offers
    /// no such patch: Yaagl.
    public var videoDecoder: PatchState?
    /// Each build of CrossOver's video decoder as the engine found it, the
    /// x86_64 one first, then the WMV and WMA decoder and its line in
    /// CrossOver's bin/wine.
    public var videoDecoderParts: [WinePart]
    /// Each file of the WINELOADER and launcher switches the engine does not
    /// know, with its reason, for the Log; a switch's own state says the
    /// first in plain words.
    public var unknownSwitchFiles: [WinePart]
    /// The larger cache of compiled shaders, as the engine found it. Nil
    /// where Cuvee offers no such patch: Yaagl.
    public var shaderCache: ShaderCache?
    /// The ray tracing fix, as the engine found it. Nil where Cuvee offers
    /// no such patch: Yaagl.
    public var rayTracing: RayTracing?
    /// The switch for multi frame generation, as the engine found it. Nil
    /// where Cuvee offers no such patch: Yaagl.
    public var frameGeneration: FrameGeneration?
    /// What each Fixes and features switch reaches, by its section, as the
    /// engine read it. Empty where Cuvee offers no such switches: Yaagl.
    public var switchReach: [PatchSection: SwitchReach]
    /// Reasons it cannot be written to right now. Empty when it can.
    public var blockers: [Blocker]
    /// True when the user picked it by hand rather than it being found.
    public var pickedByHand: Bool

    public init(
        kind: RunnerKind,
        name: String,
        path: URL,
        version: String?,
        wineVersion: String? = nil,
        wine: PatchState,
        wineParts: [WinePart] = [],
        renderBackend: GraphicsBackend? = nil,
        gptk: ComponentState = .notApplicable,
        gptkFolders: [GPTKFolder] = [],
        gptkOriginalKept: Bool? = nil,
        gptkCrossArchitecture: CrossArchitecture? = nil,
        card: Card? = nil,
        earlierCard: Card? = nil,
        dxmt: ComponentState = .notApplicable,
        dxmtCard: Card? = nil,
        dxmtNotes: [String] = [],
        dxmtHasD3D12: Bool = false,
        dxmtRestorable: Bool = true,
        armBottles: Bool = false,
        d3dmetalInArm: Bool = false,
        gptkServesArm: Bool = false,
        dxmtArm: DXMTArmSide? = nil,
        wineloader: PatchState? = nil,
        launcherEnv: PatchState? = nil,
        cpuFeatures: PatchState? = nil,
        videoDecoder: PatchState? = nil,
        videoDecoderParts: [WinePart] = [],
        unknownSwitchFiles: [WinePart] = [],
        shaderCache: ShaderCache? = nil, rayTracing: RayTracing? = nil,
        frameGeneration: FrameGeneration? = nil,
        switchReach: [PatchSection: SwitchReach] = [:],
        blockers: [Blocker] = [],
        pickedByHand: Bool = false
    ) {
        self.kind = kind
        self.name = name
        self.path = path
        self.version = version
        self.wineVersion = wineVersion
        self.wine = wine
        self.wineParts = wineParts
        self.renderBackend = renderBackend
        self.gptk = gptk
        self.gptkFolders = gptkFolders
        self.gptkOriginalKept = gptkOriginalKept
        self.gptkCrossArchitecture = gptkCrossArchitecture
        self.card = card
        self.earlierCard = earlierCard
        self.dxmt = dxmt
        self.dxmtCard = dxmtCard
        self.dxmtNotes = dxmtNotes
        self.dxmtHasD3D12 = dxmtHasD3D12
        self.dxmtRestorable = dxmtRestorable
        self.armBottles = armBottles
        self.d3dmetalInArm = d3dmetalInArm
        self.gptkServesArm = gptkServesArm
        self.dxmtArm = dxmtArm
        self.wineloader = wineloader
        self.launcherEnv = launcherEnv
        self.cpuFeatures = cpuFeatures
        self.videoDecoder = videoDecoder
        self.videoDecoderParts = videoDecoderParts
        self.unknownSwitchFiles = unknownSwitchFiles
        self.shaderCache = shaderCache
        self.rayTracing = rayTracing
        self.frameGeneration = frameGeneration
        self.switchReach = switchReach
        self.blockers = blockers
        self.pickedByHand = pickedByHand
    }

    /// What the row says about its Wine beyond the badge: each part that
    /// tells more than the summary, then the backend's limit, if any.
    public var wineDetails: [String] {
        var lines = wineParts.filter { $0.addsTo(wine) }.map(\.sentence)
        if let backendLimit { lines.append(backendLimit) }
        return lines
    }

    /// Under any backend but DXMT, the identity reaches Wine only: DXMT is
    /// what carries it into DXGI and NVAPI. Nothing is said when the backend
    /// is unknown or unset, since there is no fact to state.
    var backendLimit: String? {
        guard let backend = renderBackend else { return nil }
        switch backend {
        case .d3dmetal, .other:
            return "\(kind.title) runs games with \(backend.title), so games see the NVIDIA identity "
                + "in Wine only, not in DXGI or NVAPI."
        case .dxmt, .unset:
            return nil
        }
    }
}

/// The graphics backend a bottle is set to use.
public enum GraphicsBackend: Sendable, Hashable {
    case d3dmetal
    case dxmt
    /// Any other backend, by the name the bottle gives it.
    case other(String)
    /// The bottle names no backend.
    case unset

    public var title: String {
        switch self {
        case .d3dmetal: "D3DMetal"
        case .dxmt: "DXMT"
        // The engine names the backends CrossOver knows.
        case .other(let key): backendTitle(key: key)
        case .unset: "No backend set"
        }
    }

    /// Whether a bottle on this backend takes the GPU identity from its
    /// settings. One on CrossOver's Auto names no backend and takes none.
    var takesIdentity: Bool {
        switch self {
        case .d3dmetal, .dxmt: true
        case .other, .unset: false
        }
    }
}

/// Whether a bottle reports the same NVIDIA card as its Wine.
public enum BottleIdentity: Sendable, Hashable {
    /// Every key is set to the identity.
    case set
    /// The bottle sets its own value for these keys; set and unset keep them.
    case ownValues(keys: [String])
    /// Some keys are set and these are missing.
    case partial(missing: [String])
    case notSet
    /// The identity does not apply to this bottle, with the engine's reason,
    /// for example DXMT without its NVIDIA extension.
    case notApplicable(reason: String)
}

/// The processor a bottle's Wine runs on. CrossOver 27 runs Arm bottles
/// beside Intel ones; every other runner runs Intel bottles only.
public enum BottleArch: Sendable, Hashable {
    case intel
    case arm

    /// The bottle's tag, shown where its runner runs both.
    public var title: String {
        switch self {
        case .intel: "Intel"
        case .arm: "Arm"
        }
    }
}

/// What a runner's DXMT folder gives its Arm bottles.
public enum DXMTArmSide: Sendable, Hashable {
    /// The folder's own build, as Intel bottles get it.
    case sameBuild
    /// CrossOver's own DXMT, while Intel bottles get Cuvee's: the build
    /// Cuvee put in has no Arm files.
    case crossOversOwn
}

/// One Wine prefix: a CrossOver bottle or a Yaagl edition's prefix.
public struct Bottle: Identifiable, Sendable, Hashable {
    public var id: URL { path }
    public var name: String
    public var path: URL
    /// The runner family it belongs to.
    public var runner: RunnerKind
    /// The processor its Wine runs on.
    public var arch: BottleArch
    public var backend: GraphicsBackend
    public var identity: BottleIdentity
    /// The card whose every identity setting the bottle holds.
    public var card: Card?
    /// Whether the GPU identity's Restore has something to take out of the
    /// bottle, as the engine judged it: written for the backend the bottle
    /// uses now or for one it used before.
    public var identityRestorable: Bool
    public var gptk: ComponentState
    /// What GPTK and DXMT put in the bottle, file by file, as the engine
    /// read it: whether the bottle trusts Cuvee's signing root first, then
    /// the NVIDIA DLLs either mirrors into its system32, each with whose
    /// copy it is. Empty when the engine does not report them.
    public var mirrorParts: [WinePart]
    public var dxmt: ComponentState
    /// The card its nvapi64.dll tells when that is DXMT's copy Cuvee put
    /// there; nil for any other copy, or one that tells no card Cuvee writes.
    public var dxmtCard: Card?
    /// DXMT_ENABLE_NVEXT is "1", which DXMT needs to present an NVIDIA card.
    public var nvidiaExtension: Bool
    /// DXMT_ENABLE_NVEXT is "1" because Cuvee added it, and still is.
    public var nvidiaExtensionAdded: Bool
    /// Whether its own CUVEE_MFG turns multi frame generation on, which wins
    /// over its CrossOver's switch; nil where it sets none or does not run
    /// D3DMetal.
    public var ownFrameGeneration: Bool?
    /// Whether its own CUVEE_MFG_PACING paces those frames, likewise.
    public var ownFramePacing: Bool?
    /// The mirrors whose Restore has something to put back in the bottle,
    /// as the engine judged it by what that Restore does.
    public var restorable: Set<DLLCopier>
    public var pickedByHand: Bool
    /// Why the engine could not read the bottle's settings, naming the file
    /// and the error. Nothing else about it is known then, and nothing in
    /// it can be ticked until they can be read.
    public var unreadable: String?

    public init(
        name: String,
        path: URL,
        runner: RunnerKind,
        arch: BottleArch = .intel,
        backend: GraphicsBackend,
        identity: BottleIdentity,
        card: Card? = nil,
        identityRestorable: Bool = false,
        gptk: ComponentState = .absent,
        mirrorParts: [WinePart] = [],
        dxmt: ComponentState = .absent,
        dxmtCard: Card? = nil,
        nvidiaExtension: Bool = false,
        nvidiaExtensionAdded: Bool = false,
        ownFrameGeneration: Bool? = nil,
        ownFramePacing: Bool? = nil,
        restorable: Set<DLLCopier> = [],
        pickedByHand: Bool = false,
        unreadable: String? = nil
    ) {
        self.name = name
        self.path = path
        self.runner = runner
        self.arch = arch
        self.backend = backend
        self.identity = identity
        self.card = card
        self.identityRestorable = identityRestorable
        self.gptk = gptk
        self.mirrorParts = mirrorParts
        self.dxmt = dxmt
        self.dxmtCard = dxmtCard
        self.nvidiaExtension = nvidiaExtension
        self.nvidiaExtensionAdded = nvidiaExtensionAdded
        self.ownFrameGeneration = ownFrameGeneration
        self.ownFramePacing = ownFramePacing
        self.restorable = restorable
        self.pickedByHand = pickedByHand
        self.unreadable = unreadable
    }

    /// What the row says when the bottle's settings cannot be read, nil
    /// when they can.
    public var unreadableNote: String? {
        unreadable.map { "Cuvee cannot read this bottle's settings, so it changes nothing in it: \($0)." }
    }

    /// What the row says the bottle runs games with.
    public var backendTitle: String { unreadable == nil ? backend.title : "Settings unreadable" }

    /// What the bottle's row says beside its name: its backend, after its
    /// processor where its runner runs Intel and Arm bottles alike. Nothing
    /// is known of a bottle whose settings cannot be read.
    public func kindTitle(armBottles: Bool) -> String {
        armBottles && unreadable == nil ? "\(arch.title) · \(backendTitle)" : backendTitle
    }

    /// GPTK's files in the bottle in one state.
    public var gptkFiles: PatchState? { files(of: .gptk) }

    /// DXMT's files in the bottle in one state.
    public var dxmtFiles: PatchState? { files(of: .dxmt) }

    /// One mirror's files in one state: patched when the root is trusted
    /// and every DLL is its copy, original when nothing is and none of its
    /// copies was replaced since, partly patched otherwise. The other
    /// mirror's copy counts as not this one's, and its copy replaced since
    /// is no concern of this one. Nil when the engine does not report them.
    public func files(of copier: DLLCopier) -> PatchState? {
        guard !mirrorParts.isEmpty else { return nil }
        let ours = mirrorParts.filter { $0.state == .patched && ($0.copier == nil || $0.copier == copier) }.count
        if ours == mirrorParts.count { return .patched }
        if ours == 0, !mirrorParts.contains(where: { $0.state == .reverted && $0.copier == copier }) {
            return .original
        }
        return .partlyPatched
    }

    /// The other mirror, when its copy is where `copier` puts a DLL now.
    public func replacement(of copier: DLLCopier) -> DLLCopier? {
        mirrorParts.lazy.filter { $0.state == .patched }.compactMap(\.copier).first { $0 != copier }
    }

    /// What a mirror's row says beyond the badge: each part that tells more
    /// than the summary, leaving out the other mirror's copies replaced
    /// since, which its own row tells, and the DLLs CrossOver put back,
    /// which the row's own line tells with the step that works.
    public func details(of copier: DLLCopier) -> [String] {
        shownParts(of: copier).filter { !$0.crossOverPutBack }.map(\.sentence)
    }

    /// The DLLs CrossOver put back over `copier`'s copies, in the engine's
    /// order.
    public func putBack(of copier: DLLCopier) -> [String] {
        shownParts(of: copier).filter(\.crossOverPutBack).map(\.label)
    }

    /// The parts `copier`'s row tells of beyond its summary.
    private func shownParts(of copier: DLLCopier) -> [WinePart] {
        guard let summary = files(of: copier) else { return [] }
        return mirrorParts.filter { part in
            let othersReplaced = part.state == .reverted && part.copier.map { $0 != copier } == true
            return !othersReplaced && part.addsTo(summary)
        }
    }
}

/// Which of Cuvee's mirrors put a DLL in a bottle's system32: GPTK's and
/// DXMT's builds each carry their own nvapi64.dll and nvngx.dll.
public enum DLLCopier: Sendable, Hashable {
    case gptk
    case dxmt

    public var title: String {
        switch self {
        case .gptk: "GPTK"
        case .dxmt: "DXMT"
        }
    }
}

/// One Game Porting Toolkit download offered by Apple.
public struct GPTKVersion: Identifiable, Sendable, Hashable {
    /// Apple's remote path of the disk image; stable per download.
    public var id: String
    /// Short version, for example "4.0 beta 3".
    public var version: String
    /// Apple's full name of the download.
    public var name: String
    public var published: Date?

    public init(id: String, version: String, name: String, published: Date?) {
        self.id = id
        self.version = version
        self.name = name
        self.published = published
    }
}

extension GPTKVersion {
    /// A D3DMetal version as Apple writes it, the way the picker lists it:
    /// CodeWeavers' `4.0b3` reads `4.0 beta 3`. Anything not in that shape
    /// is shown as read.
    public static func applesForm(of read: String) -> String {
        guard let beta = read.wholeMatch(of: #/(?<release>[0-9]+(?:\.[0-9]+)*)b(?<beta>[0-9]+)/#) else { return read }
        return "\(beta.release) beta \(beta.beta)"
    }
}

/// One DXMT build the user can install.
public struct DXMTBuild: Identifiable, Sendable, Hashable {
    public enum Source: Sendable, Hashable {
        /// A tagged GitHub release, for example "v0.80".
        case release(tag: String)
        /// A CI build of one commit on the main branch.
        case commit(sha: String)
    }

    /// True for a tagged release, false for a build of one commit.
    public var isRelease: Bool {
        if case .release = source { return true }
        return false
    }

    public var source: Source
    /// When a release was published, or a commit's build made.
    public var date: Date
    /// The commit it was made from, in full; nil for a release when GitHub
    /// did not say.
    public var commit: String?
    /// When its code was built, by which two builds are told apart as older
    /// and newer: a release is published only some time after its commit's
    /// build was made.
    public var built: Date
    /// First line of the commit message, or the release title.
    public var subject: String
    /// Whether the build includes DXMT's Direct3D 12 DLL, as the engine
    /// reports it; nil until the engine knows, which for a release is only
    /// once it is downloaded. The DLL is optional at build time and off in
    /// some builds, so the app never assumes it.
    public var carriesD3D12: Bool?
    /// How many bytes installing it downloads, as the listing gives them:
    /// a release's archive, or a commit build's archives together. Nil
    /// when the listing does not say.
    public var downloadSize: UInt64?
    /// Whether the build has Arm files, for Arm bottles, as the listing
    /// tells: a commit build's says; a release's archive does not, so nil.
    public var armFiles: Bool?
    /// The engine's own record of the build, handed back unchanged to
    /// install it; nil for a build the engine did not list, such as the
    /// sample's.
    var record: CuveeBackend.DxmtBuild?

    public var id: String {
        switch source {
        case .release(let tag): "release:\(tag)"
        case .commit(let sha): "commit:\(sha)"
        }
    }

    /// `commit` and `built` are a release's, where they are known; the build
    /// of a commit has its own in `source` and `date`.
    public init(
        source: Source, date: Date, commit: String? = nil, built: Date? = nil, subject: String, carriesD3D12: Bool?,
        downloadSize: UInt64? = nil, armFiles: Bool? = nil
    ) {
        self.source = source
        self.date = date
        switch source {
        case .release: self.commit = commit
        case .commit(let sha): self.commit = sha
        }
        self.built = built ?? date
        self.subject = subject
        self.carriesD3D12 = carriesD3D12
        self.downloadSize = downloadSize
        self.armFiles = armFiles
    }

    /// The tag for a release, the seven-character hash for a commit.
    public var shortName: String {
        switch source {
        case .release(let tag): tag
        case .commit(let sha): String(sha.prefix(Self.shortHashLength))
        }
    }

    /// The short hash of the commit it was made from, the name main's build
    /// of that commit goes by; nil when the commit is not known.
    var shortCommit: String? {
        commit.map { String($0.prefix(Self.shortHashLength)) }
    }

    /// Length of a shortened commit hash, as git and GitHub print it.
    static let shortHashLength = 7

    /// The name the mirror gives the release of `sha`'s build: "dxmt-" and
    /// the short hash.
    static func mirrorName(of sha: String) -> String {
        "dxmt-" + sha.prefix(shortHashLength)
    }
}

/// What the engine lists of DXMT.
public struct DXMTListing: Sendable, Equatable {
    /// The builds Cuvee offers: every release and the recent builds of main
    /// the mirror holds unchanged, each newest first.
    public var builds: [DXMTBuild]
    /// Builds of main the mirror holds that are not offered.
    public var heldBack: [HeldBackDXMTBuild]
    /// Builds of main offered without their Arm files, and why.
    public var intelOnly: [IntelOnlyDXMTBuild]
    /// Published releases newer than every one offered that are not
    /// offered, newest first; with none offered, every one.
    public var heldBackReleases: [HeldBackDXMTRelease]

    public init(
        builds: [DXMTBuild], heldBack: [HeldBackDXMTBuild] = [], heldBackReleases: [HeldBackDXMTRelease] = [],
        intelOnly: [IntelOnlyDXMTBuild] = []
    ) {
        self.builds = builds
        self.heldBack = heldBack
        self.intelOnly = intelOnly
        self.heldBackReleases = heldBackReleases
    }
}

/// A release of DXMT the engine does not offer, and the engine's reason.
public struct HeldBackDXMTRelease: Sendable, Equatable {
    public var tag: String
    public var why: String

    public init(tag: String, why: String) {
        self.tag = tag
        self.why = why
    }
}

/// A build of main the engine offers for Intel bottles only, and the
/// engine's reason it has no Arm files.
public struct IntelOnlyDXMTBuild: Sendable, Equatable {
    /// The full commit hash.
    public var sha: String
    public var why: String

    public init(sha: String, why: String) {
        self.sha = sha
        self.why = why
    }

    /// The name the mirror gives the build's release.
    public var mirrorName: String {
        DXMTBuild.mirrorName(of: sha)
    }
}

/// A build of main the engine does not offer, and the engine's reason.
public struct HeldBackDXMTBuild: Sendable, Equatable {
    /// The full commit hash.
    public var sha: String
    public var why: String

    public init(sha: String, why: String) {
        self.sha = sha
        self.why = why
    }

    /// The name the mirror gives the build's release: "dxmt-" and the short
    /// hash.
    public var mirrorName: String {
        DXMTBuild.mirrorName(of: sha)
    }
}

extension Runner {
    /// Its name with its release's first two numbers, as people say it:
    /// "CrossOver 26.3" of version 26.3.0.39832. Its name alone when its
    /// version is unknown.
    public var nameWithRelease: String {
        let release = version.map { $0.split(separator: ".").prefix(Self.releaseParts).joined(separator: ".") }
        return [name, release].compactMap { $0 }.joined(separator: " ")
    }

    /// How many numbers of a version name its release: "26.3" of
    /// "26.3.0.39832".
    private static let releaseParts = 2

    /// Whether it can run `bottle`: an Arm bottle needs Arm Wine.
    public func runs(_ bottle: Bottle) -> Bool {
        bottle.runner == kind && (bottle.arch != .arm || armBottles)
    }

    /// Why it leaves out an Arm bottle of its family, as a clause.
    var cannotRunArmBottles: String { "\(nameWithRelease) can't run Arm bottles" }

    /// What lib/apple_crossarchitecture holds, for the GPTK row's details.
    public var gptkCrossArchitectureNote: String? {
        guard let cross = gptkCrossArchitecture else { return nil }
        let holds =
            switch cross.source {
            case .crossOver: "CrossOver's own CrossArchitecture"
            case .cuvee(let release): "Apple's CrossArchitecture from GPTK \(release), put in by Cuvee"
            case .other: "a CrossArchitecture that is not CrossOver's own"
            }
        return "lib/apple_crossarchitecture holds \(holds). A GPTK release that carries CrossArchitecture "
            + "changes it together with lib/apple_gptk."
    }
}
