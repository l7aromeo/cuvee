import AppKit
import CuveeKit
import SwiftUI

@main
struct CuveeApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @State private var model = Launch.current.makeModel()
    @State private var launch = LaunchUpdate()

    var body: some Scene {
        Window("Cuvee", id: "main") {
            LaunchGate(launch: launch) {
                ContentView(model: model)
                    .task {
                        if Launch.current.showSignIn { model.requestSignIn() }
                        await model.refresh()
                        if Launch.current.addsHandPicked { await model.addRunner(at: PreviewEngine.handPickedEdition) }
                        if Launch.current.autoApply { await Launch.tickEverything(in: model) }
                    }
            }
            .task {
                // Before any page: a newer release is installed first.
                model.recordUpdate(await launch.run(Launch.current.makeUpdater()))
            }
        }
        .windowResizability(.contentMinSize)
        // One bar with the window: no title (the sidebar carries the
        // wordmark), and the page runs up under the traffic lights.
        .windowToolbarStyle(.unified(showsTitle: false))
    }
}

/// Run as a plain executable (`swift run`), the process is not an app bundle,
/// so macOS gives it no Dock icon and does not bring its window forward
/// unless asked.
final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
        // Outside an app bundle macOS has no icon for the process; Cuvee's
        // own goes to the Dock and to the window, never a generic one.
        if Bundle.main.bundleURL.pathExtension != "app", let icon = BrandResources.appIcon {
            NSApp.applicationIconImage = icon
        }
        if let appearance = Launch.current.appearance { NSApp.appearance = NSAppearance(named: appearance) }
        NSApp.activate()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

/// What the command line asked for.
///
/// - `--sample[=scenario]` runs on sample data instead of the engine, with
///   the session and the acceptance of Apple's terms kept in memory only.
///   Scenarios: typical, fresh, allStates, empty, noBottles, noDXMTBottle,
///   yaaglOnly, offline, dxmtD3D12.
/// - `--sample-apple=answer` (with `--sample`) makes Apple's GPTK listing
///   answer so: versions, signInNeeded, notEntitled, noneListed, unexpected.
/// - `--sample-apply` (with `--sample`) ticks every row it can and applies,
///   to show the window while it works.
/// - `--sample-update=answer` (with `--sample`) makes the update check at
///   launch answer so: upToDate (the default), offline, found, noKey; or
///   `sparkle` runs the real check from Info.plist's feed and key, to prove
///   a bundle's updates without the real engine; Cuvee quits after the
///   install instead of opening again, so no copy starts without `--sample`.
/// - `--sample-sign-in` (with `--sample`) opens Apple's sign-in sheet at
///   launch, to check the page loads; `--sample-sign-in=unreachable` opens
///   it as without a network, loading nothing.
/// - `--sample-signed-in` (with `--sample`) starts with a made-up Apple
///   session, so GPTK rows can be ticked without Apple's page.
/// - `--sample-session-ends` (with `--sample`) starts signed in, and the
///   sample's Apple ends the session at the first GPTK download.
/// - `--sample-slow-download` (with `--sample`) makes sample downloads take
///   seconds, long enough to cancel one.
/// - `--sample-hand-picked` (with `--sample`) adds a Yaagl edition by hand
///   at launch, one the listing never returns, as Add Runner would.
/// - `--sample-recheck=fails` (with `--sample`) lets the first check of the
///   disk succeed and every later one fail, to show the pages after a
///   failed check.
/// - `--appearance=light` or `=dark` overrides the system appearance, to
///   check the window in both.
/// - `--glass-tint=<0…1>` sets how much graphite covers the glass of the
///   sidebar and the plan bar, to tune it against different wallpapers.
struct Launch {
    var scenario: PreviewEngine.Scenario?
    var appleAnswer: PreviewEngine.AppleAnswer
    var updateAnswer: SampleUpdater.Answer
    var sampleUsesSparkle: Bool
    var autoApply: Bool
    var showSignIn: Bool
    var startsSignedIn: Bool
    var endsSessionAtDownload: Bool
    var slowDownload: Bool
    var addsHandPicked: Bool
    var failsRechecks: Bool
    var signInUnreachable: Bool
    var appearance: NSAppearance.Name?
    var glassTint: Double?

    static let current = Launch(arguments: CommandLine.arguments)

    init(arguments: [String]) {
        scenario = nil
        appleAnswer = .versions
        updateAnswer = .upToDate
        sampleUsesSparkle = false
        autoApply = false
        showSignIn = false
        startsSignedIn = false
        endsSessionAtDownload = false
        slowDownload = false
        addsHandPicked = false
        failsRechecks = false
        signInUnreachable = false
        appearance = nil
        glassTint = nil
        for argument in arguments.dropFirst() {
            if argument == "--sample" {
                scenario = .typical
            } else if argument.hasPrefix("--sample=") {
                scenario = PreviewEngine.Scenario(rawValue: String(argument.dropFirst("--sample=".count))) ?? .typical
            } else if argument.hasPrefix("--sample-apple=") {
                appleAnswer =
                    PreviewEngine.AppleAnswer(rawValue: String(argument.dropFirst("--sample-apple=".count)))
                    ?? .versions
            } else if argument == "--sample-update=sparkle" {
                sampleUsesSparkle = true
            } else if argument.hasPrefix("--sample-update=") {
                updateAnswer =
                    SampleUpdater.Answer(rawValue: String(argument.dropFirst("--sample-update=".count))) ?? .upToDate
            } else if argument == "--sample-apply" {
                autoApply = true
            } else if argument == "--sample-sign-in" {
                showSignIn = true
            } else if argument == "--sample-signed-in" {
                startsSignedIn = true
            } else if argument == "--sample-session-ends" {
                startsSignedIn = true
                endsSessionAtDownload = true
            } else if argument == "--sample-slow-download" {
                slowDownload = true
            } else if argument == "--sample-hand-picked" {
                addsHandPicked = true
            } else if argument == "--sample-recheck=fails" {
                failsRechecks = true
            } else if argument == "--sample-sign-in=unreachable" {
                showSignIn = true
                signInUnreachable = true
            } else if argument == "--appearance=light" {
                appearance = .aqua
            } else if argument == "--appearance=dark" {
                appearance = .darkAqua
            } else if argument.hasPrefix("--glass-tint="),
                let value = Double(argument.dropFirst("--glass-tint=".count)), (0...1).contains(value)
            {
                glassTint = value
            }
        }
        if scenario == nil {
            sampleUsesSparkle = false
            autoApply = false
            showSignIn = false
            startsSignedIn = false
            endsSessionAtDownload = false
            slowDownload = false
            addsHandPicked = false
            failsRechecks = false
            signInUnreachable = false
        }
    }

    @MainActor
    func makeModel() -> AppModel {
        if let scenario {
            return AppModel(
                engine: PreviewEngine(
                    scenario: scenario, appleAnswer: appleAnswer, endsSessionAtDownload: endsSessionAtDownload,
                    downloadPause: slowDownload ? PreviewEngine.slowDownloadPause : nil,
                    checksBeforeFailing: failsRechecks ? 1 : nil),
                sessionStore: MemorySessionStore(startsSignedIn ? PreviewEngine.madeUpSession : nil),
                isSampleData: true
            )
        }
        return AppModel(
            engine: BackendEngine(), sessionStore: KeychainSessionStore(), termsStore: DefaultsTermsStore(),
            isSampleData: false)
    }

    /// Sample data's updater with sample data, unless asked for Sparkle.
    @MainActor
    func makeUpdater() -> any AppUpdater {
        if scenario == nil { return SparkleUpdater() }
        if sampleUsesSparkle { return SparkleUpdater(relaunches: false) }
        return SampleUpdater(answer: updateAnswer)
    }

    @MainActor
    static func tickEverything(in model: AppModel) async {
        for section in PatchSection.allCases where section != .gptk || model.appleSession != nil {
            // Only rows Apply would change; a patched row is not done again.
            for runner in model.runners(in: section) where model.eligibility(of: runner, in: section) == .available {
                model.setSelected(true, runner.path, in: section)
            }
            for bottle in model.bottles(in: section) where model.eligibility(of: bottle, in: section) == .available {
                model.setSelected(true, bottle.path, in: section)
            }
        }
        await model.apply()
    }
}
