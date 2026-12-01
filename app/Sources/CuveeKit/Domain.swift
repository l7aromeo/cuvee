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
}

/// What the engine found when it checked a runner's Wine patch, summed up
/// over its files. The app shows exactly this; it never assumes a state the
/// engine did not report.
public enum PatchState: Sendable, Hashable {
    /// Every file is as shipped.
    case original
    /// Every file carries the current identity.
    case patched
    /// Patched by the earlier scripts, with their identity (driver 621.24).
    /// Applying moves it to the current one.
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
    /// None of the files exists.
    case missing
}

/// Something that stops the engine from writing to an install right now.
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

/// A GPTK folder inside a runner, as the engine found it: CrossOver 27 has
/// apple_gptk and the older apple_gptk3.
public struct GPTKFolder: Sendable, Hashable {
    /// Folder name, for example "apple_gptk3".
    public var name: String
    /// D3DMetal version found in it, when the engine could read one.
    public var version: String?
    /// State of the GPU identity patch on its D3DMetal, when reported.
    public var identity: PatchState?

    public init(name: String, version: String?, identity: PatchState? = nil) {
        self.name = name
        self.version = version
        self.identity = identity
    }
}

/// One Wine runner install: a CrossOver bundle or a Yaagl folder.
public struct Runner: Identifiable, Sendable, Hashable {
    public var id: URL { path }
    public var kind: RunnerKind
    /// Display name, for example "CrossOver Preview".
    public var name: String
    /// The .app bundle for CrossOver, the support folder for Yaagl.
    public var path: URL
    /// Version of the runner itself, for example "27.0.0.41303", when known.
    public var version: String?
    /// Version of the Wine it carries, for example "11.21".
    public var wineVersion: String?
    /// State of the GPU identity patch on its Wine.
    public var wine: PatchState
    /// State of a GPTK install by Cuvee into this runner.
    public var gptk: ComponentState
    /// Every GPTK folder the runner has, as found.
    public var gptkFolders: [GPTKFolder]
    public var dxmt: ComponentState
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
        gptk: ComponentState = .notApplicable,
        gptkFolders: [GPTKFolder] = [],
        dxmt: ComponentState = .notApplicable,
        blockers: [Blocker] = [],
        pickedByHand: Bool = false
    ) {
        self.kind = kind
        self.name = name
        self.path = path
        self.version = version
        self.wineVersion = wineVersion
        self.wine = wine
        self.gptk = gptk
        self.gptkFolders = gptkFolders
        self.dxmt = dxmt
        self.blockers = blockers
        self.pickedByHand = pickedByHand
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
        case .other(let name): name
        case .unset: "No backend set"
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

/// One Wine prefix: a CrossOver bottle or Yaagl's prefix.
public struct Bottle: Identifiable, Sendable, Hashable {
    public var id: URL { path }
    public var name: String
    public var path: URL
    /// The runner family it belongs to.
    public var runner: RunnerKind
    public var backend: GraphicsBackend
    public var identity: BottleIdentity
    public var gptk: ComponentState
    public var dxmt: ComponentState
    public var pickedByHand: Bool

    public init(
        name: String,
        path: URL,
        runner: RunnerKind,
        backend: GraphicsBackend,
        identity: BottleIdentity,
        gptk: ComponentState = .absent,
        dxmt: ComponentState = .absent,
        pickedByHand: Bool = false
    ) {
        self.name = name
        self.path = path
        self.runner = runner
        self.backend = backend
        self.identity = identity
        self.gptk = gptk
        self.dxmt = dxmt
        self.pickedByHand = pickedByHand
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

/// One DXMT build the user can install.
public struct DXMTBuild: Identifiable, Sendable, Hashable {
    public enum Source: Sendable, Hashable {
        /// A tagged GitHub release, for example "v0.80".
        case release(tag: String)
        /// A CI build of one commit on the main branch.
        case commit(sha: String)
    }

    public var source: Source
    public var date: Date
    /// First line of the commit message, or the release title.
    public var subject: String
    /// True when the build includes DXMT's Direct3D 12 DLL, as the engine
    /// reports it. Optional at build time and off in some builds, so the app
    /// never assumes it.
    public var carriesD3D12: Bool

    public var id: String {
        switch source {
        case .release(let tag): "release:\(tag)"
        case .commit(let sha): "commit:\(sha)"
        }
    }

    public init(source: Source, date: Date, subject: String, carriesD3D12: Bool) {
        self.source = source
        self.date = date
        self.subject = subject
        self.carriesD3D12 = carriesD3D12
    }

    /// The tag for a release, the seven-character hash for a commit.
    public var shortName: String {
        switch source {
        case .release(let tag): tag
        case .commit(let sha): String(sha.prefix(Self.shortHashLength))
        }
    }

    /// Length of a shortened commit hash, as git and GitHub print it.
    static let shortHashLength = 7
}
