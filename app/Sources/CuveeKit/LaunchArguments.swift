import Foundation

/// What Cuvee's own command-line arguments asked for.
///
/// - `--sample[=scenario]` runs the engine on the made-up disk that
///   `just sample-disk <scenario>` built (``SampleWorld``), `typical` when
///   none is named, with the session and the acceptance of Apple's terms
///   kept in memory only. A scenario with no disk stops the launch.
/// - `--sample-apple=answer` makes Apple's GPTK listing answer so: one of
///   ``SampleWorld/AppleAnswer``'s cases.
/// - `--sample-apply` ticks every row it can and applies, to show the window
///   while it works.
/// - `--sample-update=answer` makes the update check at launch answer so:
///   upToDate (the default), offline, found, noKey; or `sparkle` runs the
///   real check from Info.plist's feed and key, to prove a bundle's updates
///   without the real engine; Cuvee quits after the install instead of
///   opening again, so no copy starts without `--sample`. A copy macOS
///   runs translocated opens again from its own folder with these same
///   arguments first (`UpdatePlacement`).
/// - `--sample-sign-in` opens Apple's sign-in sheet at launch, to check the
///   page loads; `--sample-sign-in=unreachable` opens it as without a
///   network, loading nothing.
/// - `--sample-signed-in` starts with a made-up Apple session, so GPTK rows
///   can be ticked without Apple's page.
/// - `--sample-session-ends` starts signed in, and the sample's Apple ends
///   the session at the first GPTK download.
/// - `--sample-licence` starts signed in, and the sample's Apple serves
///   GPTK images that carry a made-up licence, which Apply asks the user to
///   agree to before it installs each build.
/// - `--sample-slow-download` makes the sample's GPTK download take
///   seconds, long enough to cancel it. DXMT's come off the disk at once.
/// - `--sample-hand-picked` adds a Yaagl edition by hand at launch, one the
///   listing never returns, as Add Runner would.
/// - `--sample-recheck=fails` lets the first check of the disk succeed and
///   every later one fail, to show the pages after a failed check.
/// - `--sample-no-app-management` makes the sample's macOS refuse every
///   change inside a CrossOver's bundle, as for an app without App
///   Management, until Open Settings stands for turning it on.
/// - `--sample-live` opens and quits the sample's CrossOver Preview every
///   few seconds, with the events macOS sends for it, to show the window
///   following a runner that starts and stops.
/// - `--sample-saved-runs-unreadable` starts as if the runs kept from
///   earlier launches could not be read and were set aside, to show what
///   Activity says then. Sample mode keeps its runs in memory only.
/// - `--sample-terms` starts as on a Mac where nobody has agreed to Cuvee's
///   terms yet, to show the page that asks for it. Every other sample run
///   starts with them agreed to.
/// - `--sample-window=minimum` opens the window at its minimum size rather
///   than its default one, to show the pages at their narrowest. A window
///   cannot be narrowed by a UI test's drag.
/// - `--appearance=light` or `=dark` overrides the system appearance, to
///   check the window in both.
/// - `--glass-tint=<0…1>` sets how much graphite covers the glass of the
///   sidebar and the plan bar, to tune it against different wallpapers.
///
/// Every `--sample-…` option works only with `--sample`, so none reaches
/// the real engine. Arguments that are not Cuvee's own, such as the ones
/// macOS or Xcode add (`-NSDocumentRevisionsDebugMode YES`), are left alone.
public struct LaunchArguments: Equatable, Sendable {
    public enum Appearance: String, Equatable, Sendable, CaseIterable {
        case light, dark
    }

    /// The sample disk's scenario; nil runs on the Mac itself.
    public var scenario: String?
    public var appleAnswer: SampleWorld.AppleAnswer = .versions
    public var updateAnswer: SampleUpdater.Answer = .upToDate
    public var sampleUsesSparkle = false
    public var autoApply = false
    public var showSignIn = false
    public var signInUnreachable = false
    public var startsSignedIn = false
    public var endsSessionAtDownload = false
    public var slowDownload = false
    public var servesLicence = false
    public var addsHandPicked = false
    public var failsRechecks = false
    public var deniesAppManagement = false
    public var opensAndQuitsRunner = false
    public var savedRunsUnreadable = false
    public var startsBeforeTerms = false
    /// Whether the window opens at its minimum size rather than its default
    /// one. Only a sample run asks; a real one opens at its saved frame.
    public var opensAtMinimum = false
    public var appearance: Appearance?
    public var glassTint: Double?

    public init() {}

    /// Whether the window keeps its frame and its scene's state from one
    /// launch to the next. Sample mode keeps neither: it shares the app's
    /// defaults with the app run on the Mac, whose window would otherwise
    /// open as a sample run last left it.
    public var keepsWindowState: Bool { scenario == nil }

    /// The scenario `--sample` runs when it names none.
    static let typical = "typical"
    /// The update check's answer that runs the real Sparkle check instead.
    static let sparkle = "sparkle"
    /// The only value `--sample-sign-in` takes.
    static let unreachable = "unreachable"
    /// The only value `--sample-recheck` takes.
    static let fails = "fails"
    /// The only value `--sample-window` takes.
    static let minimum = "minimum"
    /// The glass tint is an opacity.
    static let glassTintRange: ClosedRange<Double> = 0...1

    /// Reads `arguments`, the process's own name first as in
    /// `CommandLine.arguments`.
    public static func parse(_ arguments: [String]) throws(LaunchArgumentError) -> LaunchArguments {
        var parsed = LaunchArguments()
        var sampleOnly: [String] = []
        for argument in arguments.dropFirst() where Option.isOwn(argument) {
            let parts = argument.split(separator: "=", maxSplits: 1, omittingEmptySubsequences: false)
            guard let option = Option(rawValue: String(parts[0])) else {
                throw LaunchArgumentError(message: "Unknown argument \(argument).\n\(usage)")
            }
            let value = parts.count > 1 ? String(parts[1]) : nil
            if option != .sample, option.isSampleOnly { sampleOnly.append(argument) }
            try parsed.read(option, value: value, in: argument)
        }
        if parsed.scenario == nil, let first = sampleOnly.first {
            throw LaunchArgumentError(message: "\(first) works only with --sample.")
        }
        return parsed
    }

    private mutating func read(_ option: Option, value: String?, in argument: String) throws(LaunchArgumentError) {
        switch option {
        case .sample:
            let named = value ?? Self.typical
            guard !named.isEmpty else { throw Self.unknownValue(of: option, in: argument) }
            scenario = named
        case .sampleApple:
            appleAnswer = try Self.choice(Self.required(value, of: option, in: argument), of: option, in: argument)
        case .sampleUpdate:
            let value = try Self.required(value, of: option, in: argument)
            if value == Self.sparkle {
                sampleUsesSparkle = true
            } else {
                updateAnswer = try Self.choice(value, of: option, in: argument)
                sampleUsesSparkle = false
            }
        case .sampleApply:
            try Self.none(value, of: option, in: argument)
            autoApply = true
        case .sampleSignIn:
            if let value {
                guard value == Self.unreachable else { throw Self.unknownValue(of: option, in: argument) }
                signInUnreachable = true
            }
            showSignIn = true
        case .sampleSignedIn:
            try Self.none(value, of: option, in: argument)
            startsSignedIn = true
        case .sampleSessionEnds:
            try Self.none(value, of: option, in: argument)
            startsSignedIn = true
            endsSessionAtDownload = true
        case .sampleLicence:
            try Self.none(value, of: option, in: argument)
            startsSignedIn = true
            servesLicence = true
        case .sampleSlowDownload:
            try Self.none(value, of: option, in: argument)
            slowDownload = true
        case .sampleHandPicked:
            try Self.none(value, of: option, in: argument)
            addsHandPicked = true
        case .sampleNoAppManagement:
            try Self.none(value, of: option, in: argument)
            deniesAppManagement = true
        case .sampleLive:
            try Self.none(value, of: option, in: argument)
            opensAndQuitsRunner = true
        case .sampleSavedRunsUnreadable:
            try Self.none(value, of: option, in: argument)
            savedRunsUnreadable = true
        case .sampleTerms:
            try Self.none(value, of: option, in: argument)
            startsBeforeTerms = true
        case .sampleRecheck:
            guard try Self.required(value, of: option, in: argument) == Self.fails else {
                throw Self.unknownValue(of: option, in: argument)
            }
            failsRechecks = true
        case .sampleWindow:
            guard try Self.required(value, of: option, in: argument) == Self.minimum else {
                throw Self.unknownValue(of: option, in: argument)
            }
            opensAtMinimum = true
        case .appearance:
            appearance = try Self.choice(Self.required(value, of: option, in: argument), of: option, in: argument)
        case .glassTint:
            guard let tint = Double(try Self.required(value, of: option, in: argument)),
                Self.glassTintRange.contains(tint)
            else { throw Self.unknownValue(of: option, in: argument) }
            glassTint = tint
        }
    }

    private static func choice<Choice: RawRepresentable<String>>(
        _ value: String, of option: Option, in argument: String
    ) throws(LaunchArgumentError) -> Choice {
        guard let choice = Choice(rawValue: value) else { throw unknownValue(of: option, in: argument) }
        return choice
    }

    private static func required(_ value: String?, of option: Option, in argument: String)
        throws(LaunchArgumentError) -> String
    {
        guard let value else { throw unknownValue(of: option, in: argument) }
        return value
    }

    private static func none(_ value: String?, of option: Option, in argument: String) throws(LaunchArgumentError) {
        if value != nil { throw unknownValue(of: option, in: argument) }
    }

    private static func unknownValue(of option: Option, in argument: String) -> LaunchArgumentError {
        LaunchArgumentError(message: "Unknown value in \(argument). \(option.name) accepts \(option.accepted).")
    }

    /// Every option Cuvee reads, as the refusal of an unknown one lists them.
    /// AppKit's own defaults, registered before the launch finishes. AppKit
    /// reads the arguments as `-key value` pairs and opens a word left over
    /// as a document: after a Cuvee option, which it takes for a key with
    /// the next argument as its value, `-NSDocumentRevisionsDebugMode YES`
    /// leaves YES over. Cuvee opens no documents, so such a launch showed
    /// no window.
    public static let appKitDefaults = ["NSTreatUnknownArgumentsAsOpen": "NO"]

    public static var usage: String {
        "Cuvee's own arguments:\n" + Option.allCases.map { "  \($0.name)\($0.form)" }.joined(separator: "\n")
    }

    /// One of Cuvee's own options, named before any `=`.
    enum Option: String, CaseIterable {
        case sample = "--sample"
        case sampleApple = "--sample-apple"
        case sampleApply = "--sample-apply"
        case sampleUpdate = "--sample-update"
        case sampleSignIn = "--sample-sign-in"
        case sampleSignedIn = "--sample-signed-in"
        case sampleSessionEnds = "--sample-session-ends"
        case sampleLicence = "--sample-licence"
        case sampleSlowDownload = "--sample-slow-download"
        case sampleHandPicked = "--sample-hand-picked"
        case sampleRecheck = "--sample-recheck"
        case sampleNoAppManagement = "--sample-no-app-management"
        case sampleLive = "--sample-live"
        case sampleSavedRunsUnreadable = "--sample-saved-runs-unreadable"
        case sampleTerms = "--sample-terms"
        case sampleWindow = "--sample-window"
        case appearance = "--appearance"
        case glassTint = "--glass-tint"

        /// An argument that begins with an option's name is Cuvee's own,
        /// misspelt or not; anything else belongs to macOS, Xcode or the
        /// shell and is left alone.
        static func isOwn(_ argument: String) -> Bool {
            allCases.contains { argument.hasPrefix($0.rawValue) }
        }

        var name: String { rawValue }
        var isSampleOnly: Bool { rawValue.hasPrefix(Option.sample.rawValue) }

        /// What follows the name in the usage.
        var form: String {
            switch self {
            case .sample: "[=scenario]"
            case .sampleSignIn: "[=\(LaunchArguments.unreachable)]"
            case .sampleApply, .sampleSignedIn, .sampleSessionEnds, .sampleLicence, .sampleSlowDownload,
                .sampleHandPicked,
                .sampleNoAppManagement, .sampleLive, .sampleSavedRunsUnreadable, .sampleTerms:
                ""
            default: "=" + acceptedValues.joined(separator: "|")
            }
        }

        /// The values it accepts, as the refusal of an unknown one says.
        var accepted: String {
            switch self {
            case .sample: "no value or the scenario of a disk `just sample-disk` built"
            case .sampleSignIn: "no value or \(LaunchArguments.unreachable)"
            case .sampleApply, .sampleSignedIn, .sampleSessionEnds, .sampleLicence, .sampleSlowDownload,
                .sampleHandPicked,
                .sampleNoAppManagement, .sampleLive, .sampleSavedRunsUnreadable, .sampleTerms:
                "no value"
            default: acceptedValues.joined(separator: ", ")
            }
        }

        private var acceptedValues: [String] {
            switch self {
            case .sampleApple: choices(SampleWorld.AppleAnswer.self)
            case .sampleUpdate: choices(SampleUpdater.Answer.self) + [LaunchArguments.sparkle]
            case .sampleRecheck: [LaunchArguments.fails]
            case .sampleWindow: [LaunchArguments.minimum]
            case .appearance: choices(LaunchArguments.Appearance.self)
            case .glassTint: ["a number from 0 to 1"]
            case .sample, .sampleSignIn, .sampleApply, .sampleSignedIn, .sampleSessionEnds, .sampleLicence,
                .sampleSlowDownload,
                .sampleHandPicked, .sampleNoAppManagement, .sampleLive, .sampleSavedRunsUnreadable, .sampleTerms:
                []
            }
        }

        private func choices<Choice: CaseIterable & RawRepresentable<String>>(_: Choice.Type) -> [String] {
            Choice.allCases.map(\.rawValue)
        }
    }
}

/// An argument of Cuvee's own that it does not know, or one with a value
/// it does not accept: the launch stops rather than guess.
public struct LaunchArgumentError: Error, Equatable, Sendable {
    public let message: String
}
