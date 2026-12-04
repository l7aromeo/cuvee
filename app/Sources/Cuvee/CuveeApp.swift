import AppKit
import CuveeKit
import SwiftUI

@main
struct CuveeApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @State private var model = LaunchArguments.current.makeModel()
    @State private var launch = LaunchUpdate()

    var body: some Scene {
        Window("Cuvee", id: "main") {
            LaunchGate(launch: launch) {
                ContentView(model: model)
                    .task {
                        if LaunchArguments.current.showSignIn {
                            // Signing in waits until the kept session is read.
                            await model.sessionLoaded()
                            model.requestSignIn()
                        }
                        await model.refresh()
                        if LaunchArguments.current.addsHandPicked {
                            await model.addRunner(at: PreviewEngine.handPickedEdition)
                        }
                        if LaunchArguments.current.autoApply { await LaunchArguments.tickEverything(in: model) }
                    }
                    // Back from System Settings, Cuvee checks whether the
                    // permission it sent the user for is there now.
                    .onReceive(NotificationCenter.default.publisher(for: NSApplication.didBecomeActiveNotification)) {
                        _ in
                        Task { await model.becameActive() }
                    }
            }
            .task {
                // Before any page: a newer release is installed first.
                model.recordUpdate(await launch.run(LaunchArguments.current.makeUpdater()))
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
/// unless asked. Before the launch finishes, AppKit is told to open no
/// argument as a document.
final class AppDelegate: NSObject, NSApplicationDelegate {
    func applicationWillFinishLaunching(_ notification: Notification) {
        UserDefaults.standard.register(defaults: LaunchArguments.appKitDefaults)
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.setActivationPolicy(.regular)
        // Outside an app bundle macOS has no icon for the process; Cuvee's
        // own goes to the Dock and to the window, never a generic one.
        if Bundle.main.bundleURL.pathExtension != "app", let icon = BrandResources.appIcon {
            NSApp.applicationIconImage = icon
        }
        if let appearance = LaunchArguments.current.appearance {
            NSApp.appearance = NSAppearance(named: appearance == .dark ? .darkAqua : .aqua)
        }
        NSApp.activate()
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

/// The launch as the app acts on it: the model, the updater and the sample's
/// own steps.
extension LaunchArguments {
    /// The process's own arguments. One of Cuvee's own that it does not know
    /// stops the launch with a message saying which and what it accepts,
    /// before any window or engine.
    static let current: LaunchArguments = {
        do throws(LaunchArgumentError) {
            return try LaunchArguments.parse(CommandLine.arguments)
        } catch {
            FileHandle.standardError.write(Data("cuvee: \(error.message)\n".utf8))
            exit(usageExitCode)
        }
    }()

    /// sysexits.h's EX_USAGE: the command was used wrongly.
    static let usageExitCode: Int32 = 64

    @MainActor
    func makeModel() -> AppModel {
        if let scenario {
            let engine = PreviewEngine(
                scenario: scenario, appleAnswer: appleAnswer, endsSessionAtDownload: endsSessionAtDownload,
                downloadPause: slowDownload ? PreviewEngine.slowDownloadPause : nil,
                checksBeforeFailing: failsRechecks ? 1 : nil, deniesAppManagement: deniesAppManagement)
            return AppModel(
                engine: engine,
                sessionStore: MemorySessionStore(startsSignedIn ? PreviewEngine.madeUpSession : nil),
                settings: SampleSettings(engine: engine),
                isSampleData: true
            )
        }
        return AppModel(
            engine: BackendEngine(), sessionStore: KeychainSessionStore(), termsStore: DefaultsTermsStore(),
            cardStore: DefaultsCardStore(), settings: MacSettings(), isSampleData: false)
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
        await model.sessionLoaded()
        for section in PatchSection.allCases where section != .gptk || model.appleSession != nil {
            // Only rows Apply would change; a patched row is not done again.
            for runner in model.runners(in: section) where model.eligibility(of: runner, in: section).changesDisk {
                model.setSelected(true, runner.path, in: section)
            }
            for bottle in model.bottles(in: section) where model.eligibility(of: bottle, in: section).changesDisk {
                model.setSelected(true, bottle.path, in: section)
            }
        }
        await model.apply()
    }
}
