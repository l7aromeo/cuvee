import Foundation

/// Where macOS runs this copy of Cuvee from, as the update check needs to
/// know it.
public enum Translocation: Sendable, Equatable {
    /// Cuvee runs from the folder it is in.
    case notTranslocated
    /// macOS runs Cuvee from a hidden read-only copy (App Translocation)
    /// because the bundle carries the download mark, with the bundle it
    /// copied, or nil when macOS did not say which.
    case translocated(original: URL?)
}

/// The bundle Cuvee runs from and the few things the update check does to
/// it. The app passes the Mac's; tests pass their own.
@MainActor
public protocol HostBundle: AnyObject {
    /// The bundle this process runs from.
    var runningURL: URL { get }
    func translocation() -> Translocation
    /// True when the volume holding `url` cannot be written, as a mounted
    /// disk image's cannot.
    func isOnReadOnlyVolume(_ url: URL) -> Bool
    func exists(_ url: URL) -> Bool
    /// True when the bundle at `url` is intact and holds exactly the code
    /// this process runs: the same code directory hash, and a signature
    /// that satisfies this process's designated requirement.
    func isRunningCode(_ url: URL) -> Bool
    /// True when the bundle itself carries the download mark
    /// (`com.apple.quarantine`).
    func isQuarantined(_ url: URL) -> Bool
    /// Removes the download mark from the bundle and everything inside it,
    /// following no link; throws with why when it could not.
    func clearQuarantine(_ url: URL) throws
    /// Opens the bundle at `url` as a new process with this launch's own
    /// arguments, then quits this one. Throws with why when macOS would
    /// not open it; on success it does not return in the app.
    func reopen(from url: URL) async throws
}

/// Makes the copy the user chose updatable where it is.
///
/// Sparkle refuses to update a Cuvee that macOS runs translocated, which it
/// does for a bundle that still carries a browser download's mark, even
/// after Open Anyway. This process is running, so Gatekeeper has already
/// let this code run: the mark is removed from the user's own copy, after
/// proving it holds this very code, and Cuvee opens again from there,
/// where Sparkle can update it in place.
///
/// It relaunches at most once per download mark: it does so only after it
/// removed a mark it found, and the launch that follows finds none.
@MainActor
enum UpdatePlacement {
    enum Outcome: Sendable, Equatable {
        /// Cuvee runs where Sparkle can update it: the check goes ahead.
        case updatable
        /// Cuvee opened again from the folder at this path; this process
        /// is quitting.
        case reopened(from: String)
        /// No update is possible from here; the window opens and says why.
        case notUpdatable(UpdateProblem)
    }

    static func prepare(_ host: some HostBundle) async -> Outcome {
        switch host.translocation() {
        case .notTranslocated:
            if host.isOnReadOnlyVolume(host.runningURL) { return .notUpdatable(diskImage) }
            return .updatable
        case .translocated(nil):
            return .notUpdatable(originalUnknown)
        case .translocated(let original?):
            return await reopenUnmarked(original, host: host)
        }
    }

    /// Clears the download mark from `original` and opens it, once each
    /// check that keeps this from touching or opening anything but this
    /// very code has passed.
    private static func reopenUnmarked(_ original: URL, host: some HostBundle) async -> Outcome {
        if host.isOnReadOnlyVolume(original) { return .notUpdatable(diskImage) }
        guard host.exists(original) else { return .notUpdatable(moved(original)) }
        guard host.isRunningCode(original) else { return .notUpdatable(otherCode(original)) }
        // A copy without the mark that still runs translocated is not
        // something clearing can fix; opening it again would only loop.
        guard host.isQuarantined(original) else { return .notUpdatable(stillTranslocated(original)) }
        do {
            try host.clearQuarantine(original)
        } catch {
            return .notUpdatable(notCleared(original, error.localizedDescription))
        }
        guard !host.isQuarantined(original) else {
            return .notUpdatable(notCleared(original, markStayed))
        }
        // The copy may have been swapped while its mark was cleared.
        guard host.isRunningCode(original) else { return .notUpdatable(otherCode(original)) }
        do {
            try await host.reopen(from: original)
        } catch {
            return .notUpdatable(notReopened(original, error.localizedDescription))
        }
        return .reopened(from: original.path)
    }

    // MARK: - What the window says

    static let diskImage = UpdateProblem(
        title: "Copy Cuvee out of the disk image",
        why: "Cuvee is running from its disk image, or another volume that can't be changed, "
            + "so it can't update there. Quit Cuvee, copy it from the disk image into any folder, "
            + "and open it from there.")

    static let originalUnknown = UpdateProblem(
        title: "Couldn't find Cuvee's folder",
        why: "macOS runs Cuvee from a temporary copy because it was downloaded, and did not say "
            + "where Cuvee itself is, so it can't update. Quit Cuvee and open it again from its folder.")

    /// Error text for a mark that was cleared without error yet is still
    /// there.
    static let markStayed = "the mark was still there afterwards"

    static func moved(_ original: URL) -> UpdateProblem {
        UpdateProblem(
            title: "Couldn't update: Cuvee was moved",
            why: "Cuvee is no longer at \(original.path): it was moved, renamed or deleted while it ran, "
                + "so it can't update. Open it again from where it is now.")
    }

    static func otherCode(_ original: URL) -> UpdateProblem {
        UpdateProblem(
            title: "Couldn't update: Cuvee was replaced",
            why: "The Cuvee at \(original.path) is no longer the copy that is running, so it was left "
                + "as it is. Open that copy to update it.")
    }

    static func stillTranslocated(_ original: URL) -> UpdateProblem {
        UpdateProblem(
            title: "Couldn't update from a temporary copy",
            why: "macOS still runs Cuvee from a temporary copy of \(original.path), though that copy "
                + "no longer carries the download mark, so it can't update. Quit Cuvee and open it "
                + "again from its folder.")
    }

    static func notCleared(_ original: URL, _ why: String) -> UpdateProblem {
        UpdateProblem(
            title: "Couldn't update in this folder",
            why: "macOS runs Cuvee from a temporary copy until the download mark is removed from "
                + "\(original.path), and Cuvee could not remove it: \(why). Copy Cuvee into a folder "
                + "you can change, and open it from there.")
    }

    static func notReopened(_ original: URL, _ why: String) -> UpdateProblem {
        UpdateProblem(
            title: "Couldn't open Cuvee again",
            why: "Cuvee removed the download mark from \(original.path) but could not open it from "
                + "there: \(why). Quit Cuvee and open it again to update it.")
    }
}
