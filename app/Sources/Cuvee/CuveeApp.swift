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
                TermsGate(model: model) {
                    ContentView(model: model)
                        .task {
                            if LaunchArguments.current.showSignIn {
                                // Signing in waits until the kept session is read.
                                await model.sessionLoaded()
                                model.requestSignIn()
                            }
                            await model.refresh()
                            if LaunchArguments.current.addsHandPicked,
                                let edition = await (model.engine as? SampleWorld)?.handPickedEdition()
                            {
                                await model.addRunner(at: edition)
                            }
                            if LaunchArguments.current.autoApply { await LaunchArguments.tickEverything(in: model) }
                            // From here on what changes on the Mac is read again
                            // as it changes, for as long as the window is open.
                            await LiveState(model: model, source: LaunchArguments.current.makeLiveSource(for: model))
                                .run()
                        }
                }
            }
            .task {
                // Before any page: a newer release is installed first.
                model.recordUpdate(
                    await launch.run(LaunchArguments.current.makeUpdater(), host: LaunchArguments.current.makeHost()))
            }
        }
        // Sample mode neither restores the window nor saves it, frame
        // included: the app's defaults are the Mac's own run's too.
        .restorationBehavior(LaunchArguments.current.keepsWindowState ? .automatic : .disabled)
        // With no saved frame the window opens at this size: the scene
        // does not take its content's ideal size.
        .defaultSize(WindowMetrics.opening(atMinimum: LaunchArguments.current.opensAtMinimum))
        .windowResizability(.contentMinSize)
        // One bar with the window: no title (the sidebar carries the
        // wordmark), and the page runs up under the traffic lights.
        .windowToolbarStyle(.unified(showsTitle: false))
        .commands { HelpCommands(model: model) }
        TermsWindow()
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
            do {
                return try makeSampleModel(scenario: scenario)
            } catch {
                FileHandle.standardError.write(
                    Data(
                        "cuvee: \(error.localizedDescription)\nBuild its disk first: just sample-disk \(scenario)\n"
                            .utf8))
                exit(Self.usageExitCode)
            }
        }
        // One vault for the session and a release's signing key: the read
        // of the session at launch opens it, so Apply asks nothing more.
        let vault = SecretsVault(for: .ofThisProcess())
        return AppModel(
            engine: BackendEngine(vault: vault), sessionStore: VaultSessionStore(vault),
            termsStore: DefaultsTermsStore(),
            cardStore: DefaultsCardStore(), runStore: FileRunStore.inCaches, settings: MacSettings(),
            isSampleData: false)
    }

    /// macOS's events for the live state; on sample data no file is
    /// watched, and `--sample-live` adds the sample's runner opening and
    /// quitting.
    @MainActor
    func makeLiveSource(for model: AppModel) -> any LiveEventSource {
        let mac = MacLiveEvents(watchesFiles: scenario == nil)
        guard opensAndQuitsRunner, let world = model.engine as? SampleWorld else { return mac }
        return SampleLiveEvents(engine: world, inner: mac)
    }

    /// Sample data's updater with sample data, unless asked for Sparkle.
    @MainActor
    func makeUpdater() -> any AppUpdater {
        if scenario == nil { return SparkleUpdater() }
        if sampleUsesSparkle { return SparkleUpdater(relaunches: false) }
        return SampleUpdater(answer: updateAnswer)
    }

    /// The bundle Sparkle would update, made updatable where it is before
    /// the check; nil for sample data's own updater, which updates nothing.
    @MainActor
    func makeHost() -> (any HostBundle)? {
        guard scenario == nil || sampleUsesSparkle else { return nil }
        return MacHostBundle(open: Self.reopen)
    }

    /// Opens Cuvee from `bundle` as a new process with `arguments`, then
    /// quits this one. A new instance, since macOS would otherwise bring
    /// this running Cuvee forward instead.
    @MainActor
    static func reopen(_ bundle: URL, arguments: [String]) async throws {
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.arguments = arguments
        configuration.createsNewApplicationInstance = true
        _ = try await NSWorkspace.shared.openApplication(at: bundle, configuration: configuration)
        NSApp.terminate(nil)
    }

    @MainActor
    static func tickEverything(in model: AppModel) async {
        await model.sessionLoaded()
        // The Fixes and features switches only turn on, or put right what is
        // in place: off would undo a change.
        for section in AppModel.switchSections {
            for runner in model.runners(in: section) {
                model.setSwitchShown(true, section, for: runner)
                if !model.isSelected(runner.path, in: section) { model.toggleSwitchUpdate(section, for: runner) }
            }
        }
        for section in PatchSection.allCases
        where !AppModel.switchSections.contains(section) && (section != .gptk || model.appleSession != nil) {
            // Only rows Apply would change; a patched row is not done again.
            for runner in model.runners(in: section) where model.eligibility(of: runner, in: section).changesDisk {
                model.setSelected(true, runner.path, in: section)
            }
            // Each bottle on the first page of its family that can change
            // it, as ticking it there would.
            for bottle in model.bottles(in: section) {
                let page = model.runners.first { runner in
                    runner.kind == bottle.runner && model.eligibility(of: bottle, in: section, on: runner).changesDisk
                }
                if let page { model.setSelected(true, bottle.path, in: section, on: page.path) }
            }
        }
        await model.apply()
    }
}
