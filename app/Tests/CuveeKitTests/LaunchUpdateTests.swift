import Foundation
import Testing

@testable import CuveeKit

// The update check at launch: what each answer does to the window and the
// log, with an updater that answers as told and records what it was asked.

@MainActor
private final class FakeUpdater: AppUpdater {
    enum Answer {
        case now(UpdateCheck)
        /// Answers after a pause, like a slow connection.
        case after(Duration, UpdateCheck)
        /// Never answers until the check is cancelled, like a network that
        /// takes the request and goes quiet.
        case never
    }

    let canVerifyUpdates: Bool
    let answer: Answer
    let installFailure: String
    private(set) var checks = 0
    private(set) var cancels = 0
    private(set) var installs = 0
    /// The launch's phase when the install began, and after it reported
    /// half the download.
    private(set) var phaseAtInstall: LaunchUpdate.Phase?
    private(set) var phaseAtHalf: LaunchUpdate.Phase?
    weak var launch: LaunchUpdate?
    private var pending: CheckedContinuation<UpdateCheck, Never>?

    init(canVerifyUpdates: Bool = true, answer: Answer, installFailure: String = "The download stopped.") {
        self.canVerifyUpdates = canVerifyUpdates
        self.answer = answer
        self.installFailure = installFailure
    }

    func checkForUpdate() async -> UpdateCheck {
        checks += 1
        switch answer {
        case .now(let check):
            return check
        case .after(let pause, let check):
            try? await Task.sleep(for: pause)
            return check
        case .never:
            return await withCheckedContinuation { pending = $0 }
        }
    }

    func cancelCheck() {
        cancels += 1
        pending?.resume(returning: .failed("Cancelled."))
        pending = nil
    }

    func installUpdate(progress: @escaping @MainActor (Double?) -> Void) async -> String {
        installs += 1
        phaseAtInstall = launch?.phase
        progress(0.5)
        phaseAtHalf = launch?.phase
        return installFailure
    }
}

/// What one launch's check left: the log line and the problem the window
/// shows, as the model recorded them, and the gate.
private struct Ran {
    let line: String?
    let problem: UpdateProblem?
    let launch: LaunchUpdate
}

@MainActor
private func run(_ updater: FakeUpdater, timeout: Duration = LaunchUpdate.checkTimeout) async -> Ran {
    let launch = LaunchUpdate()
    updater.launch = launch
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical), sessionStore: MemorySessionStore(), isSampleData: true)
    model.recordUpdate(await launch.run(updater, timeout: timeout))
    return Ran(line: model.log.last?.text, problem: model.updateProblem, launch: launch)
}

@MainActor @Test func aLaunchStartsByChecking() {
    #expect(LaunchUpdate().phase == .checking)
}

@MainActor @Test func aBuildWithoutAnUpdateKeyDoesNotCheckAndSaysSo() async {
    let updater = FakeUpdater(canVerifyUpdates: false, answer: .now(.found(version: "9.9.9")))
    let ran = await run(updater)
    #expect(ran.line == "Update check skipped: this build carries no update key.")
    #expect(ran.problem == nil)
    #expect(updater.checks == 0)
    #expect(updater.installs == 0)
    #expect(ran.launch.phase == .done)
}

@MainActor @Test func anUpToDateCuveeOpensTheWindow() async {
    let updater = FakeUpdater(answer: .now(.upToDate))
    let ran = await run(updater)
    #expect(ran.line == "Cuvee is up to date.")
    #expect(ran.problem == nil)
    #expect(updater.checks == 1)
    #expect(updater.installs == 0)
    #expect(ran.launch.phase == .done)
}

@MainActor @Test func aFailedCheckOpensTheWindowAndSaysWhy() async {
    let updater = FakeUpdater(answer: .now(.failed("The Internet connection appears to be offline.")))
    let ran = await run(updater)
    #expect(ran.line == "Could not check for updates: The Internet connection appears to be offline.")
    #expect(
        ran.problem
            == UpdateProblem(
                title: "Couldn't check for updates", why: "The Internet connection appears to be offline."))
    #expect(updater.installs == 0)
    #expect(updater.cancels == 0)
    #expect(ran.launch.phase == .done)
}

@MainActor @Test func aSlowAnswerWithinTheTimeoutIsTaken() async {
    let updater = FakeUpdater(answer: .after(.milliseconds(100), .upToDate))
    let ran = await run(updater, timeout: .seconds(30))
    #expect(ran.line == "Cuvee is up to date.")
    #expect(updater.cancels == 0)
}

@MainActor @Test func aCheckWithNoAnswerIsCancelledAtTheTimeout() async {
    let updater = FakeUpdater(answer: .never)
    let ran = await run(updater, timeout: .milliseconds(50))
    #expect(ran.line == "Could not check for updates: The releases did not answer in time.")
    #expect(
        ran.problem
            == UpdateProblem(
                title: "Couldn't check for updates", why: "The releases did not answer in time."))
    #expect(updater.cancels == 1)
    #expect(updater.installs == 0)
    #expect(ran.launch.phase == .done)
}

@MainActor @Test func aFoundReleaseIsInstalledWithItsProgressShown() async {
    let updater = FakeUpdater(answer: .now(.found(version: "1.2.0")))
    _ = await run(updater)
    #expect(updater.installs == 1)
    #expect(updater.phaseAtInstall == .installing(version: "1.2.0", progress: nil))
    #expect(updater.phaseAtHalf == .installing(version: "1.2.0", progress: 0.5))
}

@MainActor @Test func anInstallThatFailsOpensTheWindowAndSaysWhy() async {
    let updater = FakeUpdater(
        answer: .now(.found(version: "1.2.0")), installFailure: "The update's signature is not valid.")
    let ran = await run(updater)
    #expect(ran.line == "Could not install Cuvee 1.2.0: The update's signature is not valid.")
    #expect(
        ran.problem
            == UpdateProblem(
                title: "Couldn't install the update",
                why: "Could not install Cuvee 1.2.0: The update's signature is not valid."))
    #expect(ran.launch.phase == .done)
}

@MainActor @Test func aModelStartsWithNoUpdateProblem() {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical), sessionStore: MemorySessionStore(), isSampleData: true)
    #expect(model.updateProblem == nil)
    #expect(model.log.isEmpty)
}

// MARK: - Sample data

@MainActor @Test func theSampleAnswersAsAsked() async {
    #expect(await SampleUpdater(answer: .upToDate, step: .zero).checkForUpdate() == .upToDate)
    #expect(
        await SampleUpdater(answer: .offline, step: .zero).checkForUpdate()
            == .failed("The Internet connection appears to be offline."))
    #expect(await SampleUpdater(answer: .found, step: .zero).checkForUpdate() == .found(version: "9.9.9"))
}

@MainActor @Test func theSampleWithoutAKeyIsSkipped() async {
    #expect(!SampleUpdater(answer: .noKey, step: .zero).canVerifyUpdates)
    #expect(SampleUpdater(answer: .found, step: .zero).canVerifyUpdates)
    let launch = LaunchUpdate()
    #expect(await launch.run(SampleUpdater(answer: .noKey, step: .zero)) == .skipped)
}

@MainActor @Test func theSampleInstallRunsItsProgressToTheEndAndInstallsNothing() async {
    var shares: [Double?] = []
    let why = await SampleUpdater(answer: .found, step: .zero).installUpdate { shares.append($0) }
    #expect(why == "Sample data installs nothing.")
    #expect(shares == [nil, 0.1, 0.2, 0.3, 0.4, 0.5, 0.6, 0.7, 0.8, 0.9, 1.0])
}
