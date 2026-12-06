import Foundation
import Testing

@testable import CuveeKit

// Making the copy the user chose updatable where it is: a translocated
// Cuvee clears the download mark from its own copy, proven to hold this
// very code, and opens again from there; anything else is left alone and
// the window says why.

/// A Mac with one Cuvee copy, whose answers the test sets, recording
/// everything done to the copy in order.
@MainActor
private final class FakeHost: HostBundle {
    enum Call: Equatable {
        case clear(String)
        case reopen(String)
    }

    let runningURL: URL
    var placement: Translocation
    var readOnly: Set<String> = []
    var present = true
    /// The answer of each code check in turn; the last one repeats.
    var sameCode: [Bool] = [true]
    var marked = true
    /// Whether clearing removes the mark, or why it fails.
    var clearing: Result<Bool, QuarantineError> = .success(true)
    var reopening: Result<Void, LaunchRefused> = .success(())
    private(set) var calls: [Call] = []
    private(set) var codeChecks = 0

    init(running: String = "/private/var/folders/xy/T/AppTranslocation/0A1B/d/Cuvee.app", placement: Translocation) {
        runningURL = URL(filePath: running)
        self.placement = placement
    }

    func translocation() -> Translocation { placement }
    func isOnReadOnlyVolume(_ url: URL) -> Bool { readOnly.contains(url.path) }
    func exists(_ url: URL) -> Bool { present }

    func isRunningCode(_ url: URL) -> Bool {
        defer { codeChecks += 1 }
        return sameCode[min(codeChecks, sameCode.count - 1)]
    }

    func isQuarantined(_ url: URL) -> Bool { marked }

    func clearQuarantine(_ url: URL) throws {
        calls.append(.clear(url.path))
        marked = !(try clearing.get())
    }

    func reopen(from url: URL) async throws {
        calls.append(.reopen(url.path))
        try reopening.get()
    }
}

/// What NSWorkspace says when macOS will not open an app.
private struct LaunchRefused: LocalizedError {
    var errorDescription: String? { "The application could not be launched" }
}

private let copy = URL(filePath: "/Users/Shared/Games/Cuvee.app")
private let onDiskImage = URL(filePath: "/Volumes/Cuvee/Cuvee.app")

@MainActor
private func translocated(from original: URL? = copy) -> FakeHost {
    FakeHost(placement: .translocated(original: original))
}

@MainActor @Test func aCopyRunWhereItIsGoesOnToTheCheck() async {
    let host = FakeHost(running: copy.path, placement: .notTranslocated)
    #expect(await UpdatePlacement.prepare(host) == .updatable)
    #expect(host.calls.isEmpty)
}

@MainActor @Test func aCopyRunFromAMountedDiskImageSaysToCopyItOut() async {
    let host = FakeHost(running: onDiskImage.path, placement: .notTranslocated)
    host.readOnly = [onDiskImage.path]
    #expect(await UpdatePlacement.prepare(host) == .notUpdatable(UpdatePlacement.diskImage))
    #expect(host.calls.isEmpty)
}

@MainActor @Test func aTranslocatedCopyOfADiskImageSaysToCopyItOutAndTouchesNothing() async {
    let host = translocated(from: onDiskImage)
    host.readOnly = [onDiskImage.path]
    #expect(await UpdatePlacement.prepare(host) == .notUpdatable(UpdatePlacement.diskImage))
    #expect(host.calls.isEmpty)
}

@MainActor @Test func aTranslocatedCopyWhoseOriginalMacOSDoesNotNameIsLeftAlone() async {
    let host = translocated(from: nil)
    #expect(await UpdatePlacement.prepare(host) == .notUpdatable(UpdatePlacement.originalUnknown))
    #expect(host.calls.isEmpty)
}

@MainActor @Test func aCopyMovedWhileCuveeRanIsLeftAlone() async {
    let host = translocated()
    host.present = false
    #expect(await UpdatePlacement.prepare(host) == .notUpdatable(UpdatePlacement.moved(copy)))
    #expect(host.calls.isEmpty)
}

@MainActor @Test func aCopyHoldingOtherCodeIsNeitherClearedNorOpened() async {
    let host = translocated()
    host.sameCode = [false]
    #expect(await UpdatePlacement.prepare(host) == .notUpdatable(UpdatePlacement.otherCode(copy)))
    #expect(host.calls.isEmpty)
}

@MainActor @Test func aCopyWithoutTheMarkIsNotOpenedAgain() async {
    let host = translocated()
    host.marked = false
    #expect(await UpdatePlacement.prepare(host) == .notUpdatable(UpdatePlacement.stillTranslocated(copy)))
    #expect(host.calls.isEmpty)
}

@MainActor @Test func aMarkThatCannotBeRemovedSaysWhyAndOpensNothing() async {
    let host = translocated()
    host.clearing = .failure(QuarantineError(item: "Cuvee.app/Contents/MacOS/Cuvee", reason: "Operation not permitted"))
    let outcome = await UpdatePlacement.prepare(host)
    #expect(
        outcome
            == .notUpdatable(
                UpdatePlacement.notCleared(copy, "Cuvee.app/Contents/MacOS/Cuvee: Operation not permitted")))
    #expect(host.calls == [.clear(copy.path)])
}

@MainActor @Test func aMarkStillThereAfterClearingOpensNothing() async {
    let host = translocated()
    host.clearing = .success(false)
    #expect(
        await UpdatePlacement.prepare(host)
            == .notUpdatable(UpdatePlacement.notCleared(copy, UpdatePlacement.markStayed)))
    #expect(host.calls == [.clear(copy.path)])
}

@MainActor @Test func aCopySwappedWhileItsMarkWasClearedIsNotOpened() async {
    let host = translocated()
    host.sameCode = [true, false]
    #expect(await UpdatePlacement.prepare(host) == .notUpdatable(UpdatePlacement.otherCode(copy)))
    #expect(host.calls == [.clear(copy.path)])
    #expect(host.codeChecks == 2)
}

@MainActor @Test func aCopyMacOSWillNotOpenSaysWhy() async {
    let host = translocated()
    host.reopening = .failure(LaunchRefused())
    let outcome = await UpdatePlacement.prepare(host)
    #expect(
        outcome == .notUpdatable(UpdatePlacement.notReopened(copy, "The application could not be launched")))
    #expect(host.calls == [.clear(copy.path), .reopen(copy.path)])
}

@MainActor @Test func theUsersCopyIsClearedThenOpenedFromItsFolder() async {
    let host = translocated()
    #expect(await UpdatePlacement.prepare(host) == .reopened(from: copy.path))
    #expect(host.calls == [.clear(copy.path), .reopen(copy.path)])
    #expect(host.codeChecks == 2)
}

@MainActor @Test func theLaunchFromTheUsersCopyNeverOpensItAgain() async {
    let first = translocated()
    #expect(await UpdatePlacement.prepare(first) == .reopened(from: copy.path))
    // Were macOS to translocate the copy again, its mark is gone: the
    // second launch says so instead of opening the copy a third time.
    let second = translocated()
    second.marked = first.marked
    #expect(await UpdatePlacement.prepare(second) == .notUpdatable(UpdatePlacement.stillTranslocated(copy)))
    #expect(second.calls.isEmpty)
}

// MARK: - The launch around it

@MainActor
private final class CountingUpdater: AppUpdater {
    private(set) var checks = 0
    var canVerifyUpdates: Bool { true }
    func checkForUpdate() async -> UpdateCheck {
        checks += 1
        return .upToDate
    }
    func cancelCheck() {}
    func installUpdate(progress: @escaping @MainActor (Double?) -> Void) async -> String { "" }
}

@MainActor
private func launch(with host: FakeHost) async -> (model: AppModel, updater: CountingUpdater) {
    let updater = CountingUpdater()
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical), sessionStore: MemorySessionStore(), isSampleData: true)
    model.recordUpdate(await LaunchUpdate().run(updater, host: host))
    return (model, updater)
}

@MainActor @Test func aCopyThatCannotUpdateSkipsTheCheckAndTheFooterSaysWhy() async {
    let host = translocated(from: onDiskImage)
    host.readOnly = [onDiskImage.path]
    let (model, updater) = await launch(with: host)
    #expect(updater.checks == 0)
    #expect(model.updateProblem == UpdatePlacement.diskImage)
    #expect(model.updateProblem?.title == "Copy Cuvee out of the disk image")
    #expect(model.log.last?.text == UpdatePlacement.diskImage.why)
}

@MainActor @Test func aCopyOpenedAgainSkipsTheCheckAndLogsWhere() async {
    let (model, updater) = await launch(with: translocated())
    #expect(updater.checks == 0)
    #expect(model.updateProblem == nil)
    #expect(
        model.log.last?.text
            == "Opening Cuvee again from \(copy.path), without the download mark, so it can update there.")
}

@MainActor @Test func anUpdatableCopyIsChecked() async {
    let (model, updater) = await launch(with: FakeHost(running: copy.path, placement: .notTranslocated))
    #expect(updater.checks == 1)
    #expect(model.log.last?.text == LaunchUpdate.upToDate)
}

@MainActor @Test func aBuildWithoutAnUpdateKeyLeavesItsCopyAlone() async {
    let host = translocated()
    let updater = NoKeyUpdater()
    #expect(await LaunchUpdate().run(updater, host: host) == .skipped)
    #expect(host.calls.isEmpty)
}

@MainActor
private final class NoKeyUpdater: AppUpdater {
    var canVerifyUpdates: Bool { false }
    func checkForUpdate() async -> UpdateCheck { .upToDate }
    func cancelCheck() {}
    func installUpdate(progress: @escaping @MainActor (Double?) -> Void) async -> String { "" }
}
