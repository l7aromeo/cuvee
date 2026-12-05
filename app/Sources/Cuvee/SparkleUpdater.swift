import AppKit
import CuveeKit
@preconcurrency import Sparkle

/// Sparkle behind `AppUpdater`, with its own windows replaced: the launch
/// gate shows the check and the download, and every question Sparkle would
/// ask is answered "install". The feed, the key and the checks' settings
/// come from Info.plist, which the release build writes.
@MainActor
final class SparkleUpdater: NSObject, AppUpdater {
    /// Whether Cuvee opens again after an update. A sample launch that
    /// proves an update installs does not: Sparkle would relaunch it
    /// without its arguments, on the real engine. That launch quits on its
    /// own once the update is staged, and Sparkle installs it on the way
    /// out.
    private let relaunches: Bool
    // periphery:ignore - nothing reads it: holding it is what keeps
    // Sparkle's updater alive, which Sparkle leaves to its owner.
    private var updater: SPUUpdater?
    private var checking: CheckedContinuation<UpdateCheck, Never>?
    private var installing: CheckedContinuation<String, Never>?
    private var cancelCheckInSparkle: (() -> Void)?
    private var foundReply: ((SPUUserUpdateChoice) -> Void)?
    private var progress: (@MainActor (Double?) -> Void)?
    private var expectedLength: UInt64 = 0
    private var receivedLength: UInt64 = 0

    /// Info.plist keys Sparkle needs: the feed, and the public half of the
    /// key every update is signed with.
    private static let feedKey = "SUFeedURL"
    private static let publicKeyKey = "SUPublicEDKey"

    init(relaunches: Bool = true) {
        self.relaunches = relaunches
    }

    var canVerifyUpdates: Bool {
        let info = Bundle.main.infoDictionary ?? [:]
        let key = info[Self.publicKeyKey] as? String ?? ""
        let feed = info[Self.feedKey] as? String ?? ""
        return Bundle.main.bundleURL.pathExtension == "app" && !key.isEmpty && !feed.isEmpty
    }

    func checkForUpdate() async -> UpdateCheck {
        let updater = SPUUpdater(hostBundle: .main, applicationBundle: .main, userDriver: self, delegate: self)
        self.updater = updater
        do {
            try updater.start()
        } catch {
            return .failed(error.localizedDescription)
        }
        return await withCheckedContinuation { continuation in
            checking = continuation
            updater.checkForUpdates()
        }
    }

    func cancelCheck() {
        cancelCheckInSparkle?()
        cancelCheckInSparkle = nil
        finishCheck(.failed(LaunchUpdate.noAnswer))
    }

    func installUpdate(progress: @escaping @MainActor (Double?) -> Void) async -> String {
        guard let reply = foundReply else { return Self.nothingFound }
        foundReply = nil
        self.progress = progress
        return await withCheckedContinuation { continuation in
            installing = continuation
            reply(.install)
        }
    }

    /// Asked to install when no check found anything: a broken invariant of
    /// `LaunchUpdate`, reported rather than trapped.
    static let nothingFound = "No update was found to install."
    /// Sparkle closed the update without an error or a relaunch.
    static let stopped = "The update stopped before it was installed."

    private func finishCheck(_ result: UpdateCheck) {
        checking?.resume(returning: result)
        checking = nil
    }

    private func finishInstall(_ why: String) {
        installing?.resume(returning: why)
        installing = nil
    }

    /// Ends whatever is waiting with Sparkle's error.
    private func fail(_ error: NSError) {
        finishCheck(.failed(error.localizedDescription))
        finishInstall(error.localizedDescription)
    }
}

extension SparkleUpdater: SPUUserDriver {
    func show(_ request: SPUUpdatePermissionRequest, reply: @escaping (SUUpdatePermissionResponse) -> Void) {
        // Cuvee checks at every launch on its own; Sparkle's scheduled
        // checks and the system profile stay off.
        reply(SUUpdatePermissionResponse(automaticUpdateChecks: false, sendSystemProfile: false))
    }

    func showUserInitiatedUpdateCheck(cancellation: @escaping () -> Void) {
        cancelCheckInSparkle = cancellation
    }

    func showUpdateFound(
        with appcastItem: SUAppcastItem, state: SPUUserUpdateState, reply: @escaping (SPUUserUpdateChoice) -> Void
    ) {
        cancelCheckInSparkle = nil
        foundReply = reply
        finishCheck(.found(version: appcastItem.displayVersionString))
    }

    func showUpdateReleaseNotes(with downloadData: SPUDownloadData) {}

    func showUpdateReleaseNotesFailedToDownloadWithError(_ error: any Error) {}

    func showUpdateNotFoundWithError(_ error: any Error, acknowledgement: @escaping () -> Void) {
        cancelCheckInSparkle = nil
        finishCheck(.upToDate)
        acknowledgement()
    }

    func showUpdaterError(_ error: any Error, acknowledgement: @escaping () -> Void) {
        cancelCheckInSparkle = nil
        fail(error as NSError)
        acknowledgement()
    }

    func showDownloadInitiated(cancellation: @escaping () -> Void) {
        progress?(nil)
    }

    func showDownloadDidReceiveExpectedContentLength(_ expectedContentLength: UInt64) {
        expectedLength = expectedContentLength
        receivedLength = 0
    }

    func showDownloadDidReceiveData(ofLength length: UInt64) {
        receivedLength += length
        guard expectedLength > 0 else { return }
        progress?(min(1, Double(receivedLength) / Double(expectedLength)))
    }

    func showDownloadDidStartExtractingUpdate() {
        progress?(nil)
    }

    func showExtractionReceivedProgress(_ progress: Double) {}

    func showReady(toInstallAndRelaunch reply: @escaping (SPUUserUpdateChoice) -> Void) {
        // "Install" has Sparkle's installer quit Cuvee and open it again.
        // Without a relaunch Sparkle would abort here instead, leaving the
        // staged update to install whenever Cuvee next quits; quitting now
        // installs it at once.
        if relaunches {
            reply(.install)
        } else {
            NSApp.terminate(nil)
        }
    }

    func showInstallingUpdate(
        withApplicationTerminated applicationTerminated: Bool, retryTerminatingApplication: @escaping () -> Void
    ) {}

    func showUpdateInstalledAndRelaunched(_ relaunched: Bool, acknowledgement: @escaping () -> Void) {
        acknowledgement()
    }

    func showUpdateInFocus() {}

    func dismissUpdateInstallation() {
        // The session is over: anything still waiting did not get its
        // answer, and the window opens.
        finishCheck(.failed(Self.stopped))
        finishInstall(Self.stopped)
    }
}

extension SparkleUpdater: SPUUpdaterDelegate {
    nonisolated func updaterShouldRelaunchApplication(_ updater: SPUUpdater) -> Bool {
        MainActor.assumeIsolated { relaunches }
    }

    nonisolated func updater(
        _ updater: SPUUpdater, didFinishUpdateCycleFor updateCheck: SPUUpdateCheck, error: (any Error)?
    ) {
        MainActor.assumeIsolated {
            if let error { fail(error as NSError) } else { dismissUpdateInstallation() }
        }
    }
}
