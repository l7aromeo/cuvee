import CuveeBackend
import Foundation
import Testing

@testable import CuveeKit

// Sample mode's made-up GPTK install and outside world say what the engine
// would, in the engine's own words: each sentence and step is compared here
// with the bridge's value.

private let words = CuveeBackend.gptkWords()
private let version = SampleWorld.gptkVersions[0]
private let session = AppleSession(
    cookies: [SessionCookie(name: AppleSession.accountCookieName, value: "x", domain: ".apple.com")],
    signedInAt: .distantPast)

/// An install into `runners` whose `bottles` copy from the first of them.
private func install(_ runners: [URL], _ bottles: [URL] = []) -> Job {
    .installGPTK(
        version: version, session: session, runners: runners, bottles: bottles,
        source: bottles.isEmpty ? nil : runners.first)
}

private func heard(_ stream: AsyncThrowingStream<JobEvent, any Error>) async throws -> [JobEvent] {
    var heard: [JobEvent] = []
    for try await event in stream { heard.append(event) }
    return heard
}

private func steps(_ events: [JobEvent]) -> [String] {
    events.compactMap { if case .step(let step) = $0 { step } else { nil } }
}

private func logs(_ events: [JobEvent]) -> [String] {
    events.compactMap { if case .log(let line) = $0 { line } else { nil } }
}

private func outcomes(_ events: [JobEvent]) -> [URL: Outcome] {
    var outcomes: [URL: Outcome] = [:]
    for case .finished(let target, let outcome) in events { outcomes[target] = outcome }
    return outcomes
}

private func bottle(_ world: SampleWorld) async throws -> CuveeKit.Bottle {
    try #require(try await world.listBottles().first)
}

// MARK: - What the outside world says

@Test func applesAnswersAreTheEnginesSentences() {
    #expect(
        SampleWorld.signInNeededSentence
            == appleListingNotJsonSentence(status: 200, contentType: "text/html;charset=UTF-8"))
    #expect(SampleWorld.notEntitled == appleSentences().notEntitled)
    #expect(SampleWorld.noneListed == appleSentences().noneListed)
    #expect(
        SampleWorld.unexpectedListing
            == appleListingWithFileSentence(
                name: "Evaluation environment for Windows games 4.1", path: "/Developer_Tools/gptk.zip"))
}

@Test func macOSRefusingAppManagementIsTheEnginesSentence() async {
    let world = SampleWorld(disk: StandInDisk(), deniesAppManagement: true)
    let sentence = needsAppManagementSentence(app: "/Applications/CrossOver Preview.app")
    await #expect(throws: CuveeKit.EngineError.needsAppManagement(sentence)) {
        _ = try await heard(world.run(.applyWineIdentity(runner: Sample.crossOverPreview, bottles: [])))
    }
}

@Test func aCheckOfTheDiskThatFailsSaysWhatTheEngineSays() async throws {
    let world = SampleWorld(disk: StandInDisk(), checksBeforeFailing: 0)
    let sentence = ioFailureSentence(path: "/disk/Applications", osError: EPERM)
    await #expect(throws: CuveeKit.EngineError.failed(sentence)) { _ = try await world.listRunners() }
}

// MARK: - What a made-up GPTK install says

@Test func aGPTKInstallTakesTheEnginesStepsAndLines() async throws {
    let disk = StandInDisk(.fresh)
    let world = SampleWorld(disk: disk)
    let bottle = try await bottle(world)
    let events = try await heard(world.run(install([Sample.crossOverPreview], [bottle.path])))
    #expect(
        steps(events) == [
            words.keychainStep, words.downloading, words.checking,
            gptkInstallingInto(crossover: "CrossOver Preview"), gptkPuttingInto(bottle: bottle.name),
        ])
    #expect(
        logs(events) == [
            gptkCrossoverLine(crossover: "CrossOver Preview", line: words.done),
            gptkBottleLine(bottle: bottle.name, line: words.done),
        ])
    #expect(outcomes(events) == [Sample.crossOverPreview: .done, bottle.path: .done])
    #expect(await disk.checkedRunners == [[Sample.crossOverPreview]])
    #expect(await disk.checkedBottles == [[bottle.path]])
    #expect(await disk.jobs.isEmpty)
}

@Test func aSecondInstallReusesTheKeptImageInTheEnginesWords() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh))
    _ = try await heard(world.run(install([Sample.crossOverPreview])))
    let events = try await heard(world.run(install([Sample.crossOver])))
    #expect(steps(events) == [words.keychainStep, words.checking, gptkInstallingInto(crossover: "CrossOver")])
    #expect(logs(events).first == gptkReusingKept(version: version.version))
}

@Test func aCancelDuringTheDownloadIsTheEnginesCancel() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh))
    let cancellation = Cancellation()
    cancellation.cancel()
    await #expect(throws: CuveeKit.EngineError.cancelled(words.cancelled)) {
        _ = try await heard(world.run(install([Sample.crossOverPreview]), cancellation: cancellation))
    }
    #expect(try await world.inspectRunner(at: Sample.crossOverPreview).gptk != .installed(version: version.version))
    #expect(!(await world.isKept(version)))
}

/// A cancel by the end of the check, as the engine does, leaves the
/// fresh image unkept and each target as it was.
@Test func aCancelAfterTheDownloadLeavesEachTargetInTheEnginesWords() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh), stepDelay: .milliseconds(300))
    let bottle = try await bottle(world)
    let cancellation = Cancellation()
    var events: [JobEvent] = []
    for try await event in world.run(install([Sample.crossOverPreview], [bottle.path]), cancellation: cancellation) {
        events.append(event)
        if event == .step(words.checking) { cancellation.cancel() }
    }
    #expect(
        logs(events) == [
            gptkCrossoverLine(crossover: "CrossOver Preview", line: words.cancelledBeforeInstall),
            gptkBottleLine(bottle: bottle.name, line: words.cancelledBeforeBottle),
        ])
    #expect(outcomes(events) == [Sample.crossOverPreview: .cancelled, bottle.path: .cancelled])
    #expect(!(await world.isKept(version)))
}

/// A cancel during the installs, as the engine does, still keeps the
/// image, which came down whole and was checked.
@Test func aCancelDuringTheInstallsKeepsTheImageAndLeavesTheRestInTheEnginesWords() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh), stepDelay: .milliseconds(300))
    let bottle = try await bottle(world)
    let cancellation = Cancellation()
    var events: [JobEvent] = []
    let installing = gptkInstallingInto(crossover: "CrossOver Preview")
    for try await event in world.run(install([Sample.crossOverPreview], [bottle.path]), cancellation: cancellation) {
        events.append(event)
        if event == .step(installing) { cancellation.cancel() }
    }
    #expect(
        logs(events) == [
            gptkCrossoverLine(crossover: "CrossOver Preview", line: words.done),
            gptkBottleLine(bottle: bottle.name, line: words.cancelledBeforeBottle),
        ])
    #expect(outcomes(events) == [Sample.crossOverPreview: .done, bottle.path: .cancelled])
    #expect(await world.isKept(version))
}

@Test func whatWouldStopTheEngineStopsTheMadeUpInstallBeforeAnyStep() async throws {
    let disk = StandInDisk(.fresh)
    await disk.block(with: .failed("in use"))
    let world = SampleWorld(disk: disk)
    var events: [JobEvent] = []
    await #expect(throws: CuveeKit.EngineError.failed("in use")) {
        for try await event in world.run(install([Sample.crossOverPreview])) { events.append(event) }
    }
    #expect(events.isEmpty)
    #expect(!(await world.isKept(version)))
}

@Test func aBottleTheEngineWouldLeaveAloneIsLeftAloneInItsWords() async throws {
    let disk = StandInDisk(.fresh)
    let world = SampleWorld(disk: disk)
    let bottle = try await bottle(world)
    await disk.leaveAlone(bottle.path, because: "it runs DXMT")
    let events = try await heard(world.run(install([Sample.crossOverPreview], [bottle.path])))
    #expect(!steps(events).contains(gptkPuttingInto(bottle: bottle.name)))
    #expect(logs(events).last == gptkBottleLine(bottle: bottle.name, line: "it runs DXMT"))
    #expect(outcomes(events)[bottle.path] == .refused("it runs DXMT"))
}

@Test func bottlesAloneGoToTheEngineUnlessAMadeUpCrossOverIsTheirSource() async throws {
    let disk = StandInDisk(.fresh)
    let world = SampleWorld(disk: disk)
    let bottle = try await bottle(world)
    let alone = Job.installGPTK(
        version: nil, session: nil, runners: [], bottles: [bottle.path], source: Sample.crossOverPreview)
    _ = try await heard(world.run(alone))
    #expect(await disk.jobs == [alone])

    _ = try await heard(world.run(install([Sample.crossOver])))
    // Another CrossOver's made-up GPTK serves no bottle that copies from
    // this one: the engine decides.
    _ = try await heard(world.run(alone))
    #expect(await disk.jobs == [alone, alone])

    _ = try await heard(world.run(install([Sample.crossOverPreview])))
    let events = try await heard(world.run(alone))
    #expect(await disk.jobs == [alone, alone])
    #expect(await disk.checkedBottles.last == [bottle.path])
    #expect(steps(events) == [gptkPuttingInto(bottle: bottle.name)])
    #expect(logs(events) == [gptkBottleLine(bottle: bottle.name, line: words.done)])
    #expect(try await world.inspectBottle(at: bottle.path).gptk == .installed(version: version.version))
}

@Test func restoringAMadeUpGPTKTakesTheEnginesSteps() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh))
    let bottle = try await bottle(world)
    _ = try await heard(world.run(install([Sample.crossOverPreview], [bottle.path])))
    let events = try await heard(world.run(.restoreGPTK(runners: [Sample.crossOverPreview], bottles: [bottle.path])))
    #expect(outcomes(events) == [Sample.crossOverPreview: .done, bottle.path: .done])
    #expect(
        steps(events) == [
            gptkPuttingBackIn(crossover: "CrossOver Preview"), gptkPuttingBackInto(bottle: bottle.name),
        ])
    #expect(
        logs(events) == [
            gptkCrossoverLine(crossover: "CrossOver Preview", line: words.done),
            gptkBottleLine(bottle: bottle.name, line: words.done),
        ])
}
