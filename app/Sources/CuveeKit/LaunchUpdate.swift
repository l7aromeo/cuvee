import Foundation
import Observation

/// What a check of Cuvee's releases found.
public enum UpdateCheck: Sendable, Equatable {
    /// A newer, signed release, by its version.
    case found(version: String)
    case upToDate
    /// The check could not finish, with why.
    case failed(String)
}

/// How the update check at launch ended, when the window may show.
public enum UpdateOutcome: Sendable, Equatable {
    /// The build carries no key to verify an update with.
    case skipped
    case upToDate
    /// The check did not finish, with why.
    case checkFailed(String)
    /// A release was found and could not be installed, with why.
    case installFailed(version: String, String)
    /// Cuvee opened again from the user's own copy, from where it can
    /// update; this process is quitting.
    case reopened(from: String)
    /// Cuvee cannot update where macOS runs it; the check was not made.
    case notUpdatable(UpdateProblem)

    /// The line for the log.
    public var logLine: String {
        switch self {
        case .skipped: LaunchUpdate.noKey
        case .upToDate: LaunchUpdate.upToDate
        case .checkFailed(let why): LaunchUpdate.couldNotCheck(why)
        case .installFailed(let version, let why): LaunchUpdate.couldNotInstall(version, why)
        case .reopened(let path): LaunchUpdate.reopening(path)
        case .notUpdatable(let problem): problem.why
        }
    }

    /// What the window keeps showing until the next launch, when the check
    /// left Cuvee possibly out of date; nil when there is nothing to fix.
    public var problem: UpdateProblem? {
        switch self {
        case .skipped, .upToDate, .reopened: nil
        case .notUpdatable(let problem): problem
        case .checkFailed(let why): UpdateProblem(title: UpdateProblem.couldNotCheck, why: why)
        case .installFailed(let version, let why):
            UpdateProblem(title: UpdateProblem.couldNotInstall, why: LaunchUpdate.couldNotInstall(version, why))
        }
    }
}

/// A short title for the window's version line and the full reason for
/// its help.
public struct UpdateProblem: Sendable, Equatable {
    public let title: String
    public let why: String

    public static let couldNotCheck = "Couldn't check for updates"
    public static let couldNotInstall = "Couldn't install the update"
}

/// What installs Cuvee's own updates. The app's adapter drives Sparkle; the
/// decisions around it live in `LaunchUpdate`.
@MainActor
public protocol AppUpdater: AnyObject {
    /// False when the build carries no key to verify an update with, as a
    /// build run from source does: nothing it downloaded could be trusted.
    var canVerifyUpdates: Bool { get }
    func checkForUpdate() async -> UpdateCheck
    /// Stops a check that is still waiting for an answer.
    func cancelCheck()
    /// Downloads, verifies and installs the update the check found, then
    /// relaunches Cuvee. Returns only when it could not, with why. Progress
    /// is the share downloaded, or nil while it is unknown.
    func installUpdate(progress: @escaping @MainActor (Double?) -> Void) async -> String
}

/// The update check at launch, before the window shows anything else. A
/// newer release is installed, with no way to skip it; anything that stops
/// the check opens the window as usual and says why.
@MainActor
@Observable
public final class LaunchUpdate {
    public enum Phase: Equatable, Sendable {
        case checking
        case installing(version: String, progress: Double?)
        /// The window may show; the check said what it found in the log.
        case done
    }

    public private(set) var phase: Phase = .checking

    /// How long the window waits for the releases to answer: long enough
    /// for a slow connection to fetch the small feed, short enough that a
    /// network that never answers does not keep Cuvee closed.
    public static let checkTimeout: Duration = .seconds(10)

    nonisolated public static let noKey = "Update check skipped: this build carries no update key."
    nonisolated public static let upToDate = "Cuvee is up to date."
    nonisolated public static let noAnswer = "The releases did not answer in time."

    nonisolated public static func couldNotCheck(_ why: String) -> String { "Could not check for updates: \(why)" }
    nonisolated public static func couldNotInstall(_ version: String, _ why: String) -> String {
        "Could not install Cuvee \(version): \(why)"
    }
    nonisolated public static func reopening(_ path: String) -> String {
        "Opening Cuvee again from \(path), without the download mark, so it can update there."
    }

    public init() {}

    /// Runs the check and, when a release is found, the install. Returns
    /// how it ended once the window may show; a successful install
    /// relaunches Cuvee and never returns. With a `host`, Cuvee first makes
    /// sure it runs where it can be updated (`UpdatePlacement`), and
    /// checks only then.
    public func run(
        _ updater: some AppUpdater, host: (any HostBundle)? = nil, timeout: Duration = checkTimeout
    ) async -> UpdateOutcome {
        defer { phase = .done }
        guard updater.canVerifyUpdates else { return .skipped }
        phase = .checking
        if let host {
            switch await UpdatePlacement.prepare(host) {
            case .updatable: break
            case .reopened(let path): return .reopened(from: path)
            case .notUpdatable(let problem): return .notUpdatable(problem)
            }
        }
        let check = await Self.check(updater, timeout: timeout)
        switch check {
        case .upToDate:
            return .upToDate
        case .failed(let why):
            return .checkFailed(why)
        case .found(let version):
            phase = .installing(version: version, progress: nil)
            let why = await updater.installUpdate { [weak self] share in
                self?.phase = .installing(version: version, progress: share)
            }
            return .installFailed(version: version, why)
        }
    }

    /// The check's answer, or a failure once the timeout passes without one.
    private static func check(_ updater: some AppUpdater, timeout: Duration) async -> UpdateCheck {
        let first = AsyncStream.makeStream(of: UpdateCheck?.self)
        let checking = Task {
            first.continuation.yield(await updater.checkForUpdate())
        }
        let waiting = Task {
            guard (try? await Task.sleep(for: timeout)) != nil else { return }
            first.continuation.yield(nil)
        }
        defer {
            checking.cancel()
            waiting.cancel()
            first.continuation.finish()
        }
        for await answer in first.stream {
            if let answer { return answer }
            updater.cancelCheck()
            break
        }
        return .failed(noAnswer)
    }
}

/// Sample data's updater, to show the launch gate without a network: it
/// answers as asked after a pause, and an install runs its progress to the
/// end and then reports that it installed nothing.
@MainActor
public final class SampleUpdater: AppUpdater {
    public enum Answer: String, Sendable, CaseIterable {
        case upToDate, offline, found, noKey
    }

    public let answer: Answer
    /// How long the check takes, and each tenth of the download.
    let step: Duration

    public static let version = "9.9.9"
    public static let installsNothing = "Sample data installs nothing."
    /// The download's progress arrives in this many steps.
    static let downloadSteps = 10

    public init(answer: Answer, step: Duration = .milliseconds(600)) {
        self.answer = answer
        self.step = step
    }

    public var canVerifyUpdates: Bool { answer != .noKey }

    public func checkForUpdate() async -> UpdateCheck {
        try? await Task.sleep(for: step)
        switch answer {
        case .upToDate, .noKey: return .upToDate
        case .offline: return .failed(SampleWorld.offlineCheck)
        case .found: return .found(version: Self.version)
        }
    }

    public func cancelCheck() {}

    public func installUpdate(progress: @escaping @MainActor (Double?) -> Void) async -> String {
        progress(nil)
        for done in 1...Self.downloadSteps {
            try? await Task.sleep(for: step / Self.downloadSteps)
            progress(Double(done) / Double(Self.downloadSteps))
        }
        return Self.installsNothing
    }
}
