import Foundation
import Synchronization
import Testing

import func CuveeBackend.gptkInstallIntoFirst
import func CuveeBackend.gptkLicenceNotAgreedSentence
import func CuveeBackend.ioFailureSentence

@testable import CuveeKit

// What sample mode makes up around the engine. The engine on a disk is
// tested in Rust and by the UI tests, each app in its own process: it keeps
// a process on the first disk it opens, so these tests, which share one,
// give `SampleWorld` a stand-in for it.

/// A stand-in for the engine on a sample disk: the hand-made engine's
/// answers and jobs, folders below `/disk`, and a record of what it was
/// asked.
actor StandInDisk: SampleDisk {
    let inner: PreviewEngine
    private(set) var jobs: [Job] = []
    /// The runners and bottles of every GPTK check it was asked.
    private(set) var checkedRunners: [[URL]] = []
    private(set) var checkedBottles: [[URL]] = []
    /// Its reason, by bottle, for leaving one alone in a GPTK check.
    private var leftAlone: [URL: String] = [:]
    /// What it refuses every GPTK check with, when set.
    private var blocking: EngineError?
    private(set) var opened: [(Bool, URL)] = []
    /// Every Force Quit of crash handlers asked, with its runner.
    private(set) var handlerQuits: [(URL, [LeftHandler])] = []
    /// Every path it was asked to read as a runner or a bottle.
    private(set) var inspected: [URL] = []
    /// A folder off the disk, whose picks it refuses.
    static let elsewhere = URL(filePath: "/Elsewhere", directoryHint: .isDirectory)
    static let applications = URL(filePath: "/disk/Applications", directoryHint: .isDirectory)
    static let support = URL(filePath: "/disk/home/Library/Application Support", directoryHint: .isDirectory)

    init(_ scenario: PreviewEngine.Scenario = .typical) {
        inner = PreviewEngine(scenario: scenario, stepDelay: .zero)
    }

    func setSampleRunning(_ running: Bool, _ url: URL) async throws {
        opened.append((running, url))
    }

    func places() async -> Places? {
        // Worded unlike any real folder, so a sentence holding them came
        // from here.
        Places(
            applications: [Self.applications], shownApplications: ["/Made-up Apps"],
            applicationSupport: Self.support, shownApplicationSupport: "~/Made-up Support",
            bottleDir: Self.support.appending(path: "CrossOver/Bottles"),
            keepRoot: Self.support.appending(path: "Cuvee"),
            crossOverPreferences: URL(filePath: "/disk/home/Library/Preferences/com.codeweavers.CrossOver.plist"))
    }

    nonisolated var unavailableSections: [PatchSection: String] { [:] }
    func listRunners() async throws -> [Runner] { try await inner.listRunners() }
    func inspectRunner(at url: URL) async throws -> Runner {
        inspected.append(url)
        return try await inner.inspectRunner(at: url)
    }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle {
        inspected.append(url)
        return try await inner.inspectBottle(at: url)
    }

    static func offDisk(_ url: URL) -> String { "\(url.path(percentEncoded: false)) is not on the sample disk." }

    func checkPick(_ url: URL) async throws {
        if url.path(percentEncoded: false).hasPrefix(Self.elsewhere.path(percentEncoded: false)) {
            throw EngineError.failed(Self.offDisk(url))
        }
    }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        Issue.record("the sample's Apple listing reached the engine")
        return AppleReply(.success([]), cookies: nil)
    }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func keptDownloadsSize() async throws -> UInt64 { 0 }
    func forceQuitHandlers(runner: URL, _ handlers: [LeftHandler]) async -> [ForceQuitResult] {
        handlerQuits.append((runner, handlers))
        return handlers.map { ForceQuitResult(pid: $0.pid, .quit) }
    }
    func clearKeptDownloads() async throws -> UInt64 { 0 }

    func record(_ job: Job) { jobs.append(job) }

    func leaveAlone(_ bottle: URL, because reason: String) { leftAlone[bottle] = reason }
    func block(with error: EngineError) { blocking = error }

    func checkGPTK(runners: [URL], bottles: [URL], source: URL?) async throws -> [String?] {
        checkedRunners.append(runners)
        checkedBottles.append(bottles)
        if let blocking { throw blocking }
        return bottles.map { leftAlone[$0] }
    }

    nonisolated func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        run(job, cancellation: Cancellation())
    }

    nonisolated func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        AsyncThrowingStream { continuation in
            Task {
                await self.record(job)
                for target in job.targets { continuation.yield(.finished(target: target, .done)) }
                continuation.finish()
            }
        }
    }
}

private let session = AppleSession(
    cookies: [SessionCookie(name: AppleSession.accountCookieName, value: "x", domain: ".apple.com")],
    signedInAt: .distantPast)

private func events(_ stream: AsyncThrowingStream<JobEvent, any Error>) async throws -> [JobEvent] {
    var heard: [JobEvent] = []
    for try await event in stream { heard.append(event) }
    return heard
}

private func outcomes(_ events: [JobEvent]) -> [URL: Outcome] {
    var outcomes: [URL: Outcome] = [:]
    for case .finished(let target, let outcome) in events { outcomes[target] = outcome }
    return outcomes
}

// MARK: - The disk

@Test func aScenarioWithNoDiskIsRefusedInTheEnginesWords() {
    #expect {
        _ = try SampleWorld(scenario: "noDiskWasBuiltForThis")
    } throws: { error in
        error.localizedDescription.contains("is not a sample disk")
    }
}

@Test @MainActor func theSampleModelKeepsEverythingOfTheUsersInMemory() async throws {
    let launch = try LaunchArguments.parse(["Cuvee", "--sample", "--sample-signed-in"])
    let model = launch.makeSampleModel(world: SampleWorld(disk: StandInDisk()))
    #expect(model.sessionStore is MemorySessionStore)
    #expect(model.termsStore is MemoryTermsStore)
    #expect(model.cardStore is MemoryCardStore)
    #expect(model.isSampleData)
    #expect(model.engine is SampleWorld)
    #expect(try model.sessionStore.load() == SampleWorld.madeUpSession)
}

@Test func theSampleTakesTheDownloadPaceRecheckAndSavedRunsAsked() throws {
    var launch = try LaunchArguments.parse(["Cuvee", "--sample"])
    #expect(launch.sampleDownloadPause == SampleWorld.downloadPause)
    #expect(launch.sampleChecksBeforeFailing == nil)
    #expect(launch.sampleSavedRuns == .runs([]))
    launch.slowDownload = true
    launch.failsRechecks = true
    launch.savedRunsUnreadable = true
    #expect(launch.sampleDownloadPause == SampleWorld.slowDownloadPause)
    #expect(launch.sampleChecksBeforeFailing == 1)
    #expect(launch.sampleSavedRuns == .setAside(FileRunStore.setAside(because: FileRunStore.unreadable)))
}

@Test func wineAndDXMTJobsRunOnTheDisk() async throws {
    let disk = StandInDisk()
    let world = SampleWorld(disk: disk)
    let wine = Job.applyWineIdentity(runner: Sample.crossOverPreview, bottles: [])
    let dxmt = Job.restoreDXMT(runners: [Sample.crossOverPreview], bottles: [])
    _ = try await events(world.run(wine))
    _ = try await events(world.run(dxmt))
    #expect(await disk.jobs == [wine, dxmt])
}

@Test func theLiveRunnerIsTheDisksCrossOverPreview() async {
    let disk = StandInDisk()
    let world = SampleWorld(disk: disk)
    let app = StandInDisk.applications.appending(path: "CrossOver Preview.app", directoryHint: .isDirectory)
    #expect(await world.setLiveRunnerRunning(true) == app)
    #expect(await world.setLiveRunnerRunning(false) == app)
    #expect(await disk.opened.map(\.0) == [true, false])
    #expect(await disk.opened.map(\.1) == [app, app])
}

@Test func aForceQuitOfCrashHandlersGoesToTheDisksEngine() async {
    let disk = StandInDisk()
    let runner = StandInDisk.applications.appending(path: "CrossOver.app", directoryHint: .isDirectory)
    let handler = LeftHandler(pid: 104_011, name: "crashpad_handler.exe", game: "Game.exe")
    let results = await SampleWorld(disk: disk).forceQuitHandlers(runner: runner, [handler])
    #expect(results == [ForceQuitResult(pid: 104_011, .quit)])
    #expect(await disk.handlerQuits.map(\.0) == [runner])
    #expect(await disk.handlerQuits.map(\.1) == [[handler]])
}

@Test func theHandPickedEditionIsOnTheDiskOutsideTheFoldersCuveeLooksIn() async {
    let edition = await SampleWorld(disk: StandInDisk()).handPickedEdition()
    #expect(edition == URL(filePath: "/disk/home/Games/Yaagl Elsewhere", directoryHint: .isDirectory))
}

// MARK: - Apple, made up

@Test(arguments: [
    (SampleWorld.AppleAnswer.signInNeeded, SampleWorld.signInNeeded),
    (.notEntitled, EngineError.gptkNotEntitled(SampleWorld.notEntitled)),
    (.noneListed, EngineError.noGPTKListed(SampleWorld.noneListed)),
    (.unexpected, EngineError.failed(SampleWorld.unexpectedListing)),
])
func applesAnswerIsMadeUpAsAsked(_ answer: SampleWorld.AppleAnswer, _ error: EngineError) async {
    let reply = await SampleWorld(disk: StandInDisk(), appleAnswer: answer).listGPTKVersions(session: session)
    #expect(throws: error) { try reply.result.get() }
}

@Test func applesListingIsTheSamplesVersions() async throws {
    let reply = await SampleWorld(disk: StandInDisk()).listGPTKVersions(session: session)
    #expect(try reply.result.get() == SampleWorld.gptkVersions)
}

@Test func aSessionAppleNoLongerTakesAsksToSignInAgain() async {
    let world = SampleWorld(disk: StandInDisk())
    await world.setAcceptsSession(false)
    let reply = await world.listGPTKVersions(session: session)
    #expect(throws: SampleWorld.signInNeeded) { try reply.result.get() }
}

// MARK: - GPTK, made up

/// A day long after any date the sample was written on, as a sample run
/// years from now sees it.
private let yearsLater = Date(timeIntervalSince1970: 2_000_000_000)

@Test func applesRenewedSessionOutlivesTheDayTheSampleRunsOn() async throws {
    let dayBefore = yearsLater.addingTimeInterval(-24 * 60 * 60)
    let trust = SessionCookie(name: "dslang", value: "trust", domain: ".apple.com", expires: dayBefore)
    let dated = AppleSession(
        cookies: [
            SessionCookie(name: AppleSession.accountCookieName, value: "x", domain: ".apple.com", expires: dayBefore),
            trust,
        ],
        signedInAt: .distantPast)
    let world = SampleWorld(disk: StandInDisk(), now: { yearsLater })
    let reply = await world.listGPTKVersions(session: dated)
    let renewed = dated.merging(try #require(reply.cookies))
    #expect(renewed.droppingExpired(at: yearsLater).cookies.map(\.name) == [AppleSession.accountCookieName])
    #expect(renewed.cookies.last == trust)
}

@Test func theDownloadsOwnCookieOutlivesTheDayTheSampleRunsOn() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh), now: { yearsLater })
    let job = Job.installGPTK(
        version: SampleWorld.gptkVersions[0], session: session, runners: [Sample.crossOverPreview], bottles: [])
    let handed = try await events(world.run(job)).flatMap { event -> [ReturnedCookie] in
        if case .cookies(let cookies) = event { cookies } else { [] }
    }
    let download = try #require(handed.first { $0.name == SampleWorld.downloadAuth })
    #expect(try #require(download.expires) > yearsLater)
}

@Test func aGPTKInstallWritesNothingAndReadsAsInstalled() async throws {
    let disk = StandInDisk(.fresh)
    let world = SampleWorld(disk: disk)
    let version = SampleWorld.gptkVersions[0]
    let job = Job.installGPTK(version: version, session: session, runners: [Sample.crossOverPreview], bottles: [])
    let heard = try await events(world.run(job))
    #expect(outcomes(heard) == [Sample.crossOverPreview: .done])
    #expect(await disk.jobs.isEmpty)
    let preview = try await world.inspectRunner(at: Sample.crossOverPreview)
    #expect(preview.gptk == .installed(version: version.version))
    #expect(await world.isKept(version))
}

@Test func bottlesAloneTakeTheVersionOfTheCrossOverTheyCopyFrom() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh))
    let bottle = try #require(try await world.listBottles().first)
    let alone = Job.installGPTK(
        version: nil, session: nil, runners: [], bottles: [bottle.path], source: Sample.crossOverPreview)

    let version = SampleWorld.gptkVersions[1]
    _ = try await events(
        world.run(.installGPTK(version: version, session: session, runners: [Sample.crossOverPreview], bottles: [])))
    #expect(outcomes(try await events(world.run(alone))) == [bottle.path: .done])
    #expect(try await world.inspectBottle(at: bottle.path).gptk == .installed(version: version.version))
}

/// As the engine, an install's bottles take GPTK from the CrossOver named
/// only, read after the install: one with none is named in the reason.
@Test func aGPTKInstallsBottlesWaitOnTheCrossOverNamedNotTheOneInstalledInto() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh))
    let bottle = try #require(try await world.listBottles().first)
    let job = Job.installGPTK(
        version: SampleWorld.gptkVersions[0], session: session, runners: [Sample.crossOver], bottles: [bottle.path],
        source: Sample.crossOverPreview)
    let refused = gptkInstallIntoFirst(crossover: "CrossOver Preview")
    #expect(outcomes(try await events(world.run(job))) == [Sample.crossOver: .done, bottle.path: .refused(refused)])
    #expect(try await world.inspectBottle(at: bottle.path).gptk != .installed(version: "4.0 beta 3"))
}

@Test func aGPTKJobWithBottlesAndNoCrossOverToCopyFromDoesNotStart() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh))
    let bottle = try #require(try await world.listBottles().first)
    for job in [
        Job.installGPTK(version: nil, session: nil, runners: [], bottles: [bottle.path]),
        .installGPTK(
            version: SampleWorld.gptkVersions[0], session: session, runners: [Sample.crossOverPreview],
            bottles: [bottle.path]),
    ] {
        await #expect(throws: EngineError.failed(BackendEngine.noGPTKSource)) { _ = try await events(world.run(job)) }
    }
    #expect(try await world.inspectRunner(at: Sample.crossOverPreview).gptk != .installed(version: "4.0 beta 3"))
}

/// A CrossOver the job does not install into serves its bottles the
/// Cuvee's GPTK it holds on disk.
@Test func aGPTKJobsBottlesTakeTheGPTKTheirCrossOverHoldsOnDisk() async throws {
    let world = SampleWorld(disk: StandInDisk(.sharedBottle))
    let bottle = Sample.gamesBottle
    let job = Job.installGPTK(
        version: SampleWorld.gptkVersions[0], session: session, runners: [Sample.crossOverPreview], bottles: [bottle],
        source: Sample.crossOver)
    #expect(outcomes(try await events(world.run(job))) == [Sample.crossOverPreview: .done, bottle: .done])
    #expect(try await world.inspectBottle(at: bottle).gptk == .installed(version: "4.0 beta 2"))
}

@Test func restoringAMadeUpGPTKUndoesItAndLeavesTheRestToTheEngine() async throws {
    let disk = StandInDisk(.fresh)
    let world = SampleWorld(disk: disk)
    _ = try await events(
        world.run(
            .installGPTK(
                version: SampleWorld.gptkVersions[0], session: session, runners: [Sample.crossOverPreview],
                bottles: [])))
    let restore = Job.restoreGPTK(runners: [Sample.crossOverPreview, Sample.crossOver], bottles: [])
    let heard = try await events(world.run(restore))
    #expect(outcomes(heard) == [Sample.crossOverPreview: .done, Sample.crossOver: .done])
    #expect(await disk.jobs == [.restoreGPTK(runners: [Sample.crossOver], bottles: [])])
    #expect(try await world.inspectRunner(at: Sample.crossOverPreview).gptk != .installed(version: "4.0 beta 3"))
}

@Test func aGPTKInstallWithoutASessionAsksToSignIn() async {
    let job = Job.installGPTK(
        version: SampleWorld.gptkVersions[0], session: nil, runners: [Sample.crossOverPreview], bottles: [])
    await #expect(throws: EngineError.appleSessionExpired(AppModel.signInForGPTK)) {
        _ = try await events(SampleWorld(disk: StandInDisk()).run(job))
    }
}

@Test func applesSessionEndsAtTheFirstDownloadOnlyWhenAsked() async throws {
    let world = SampleWorld(disk: StandInDisk(), endsSessionAtDownload: true)
    let job = Job.installGPTK(
        version: SampleWorld.gptkVersions[0], session: session, runners: [Sample.crossOverPreview], bottles: [])
    await #expect(throws: SampleWorld.signInNeeded) { _ = try await events(world.run(job)) }
    #expect(outcomes(try await events(world.run(job))) == [Sample.crossOverPreview: .done])
}

@Test func aGPTKInstallCancelledBeforeItStartsLeavesEveryTargetAsItWas() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh))
    let cancellation = Cancellation()
    cancellation.cancel()
    let job = Job.installGPTK(
        version: SampleWorld.gptkVersions[0], session: session, runners: [Sample.crossOverPreview], bottles: [])
    await #expect(throws: EngineError.cancelled(SampleWorld.words.cancelled)) {
        _ = try await events(world.run(job, cancellation: cancellation))
    }
    #expect(try await world.inspectRunner(at: Sample.crossOverPreview).gptk != .installed(version: "4.0 beta 3"))
    #expect(!(await world.isKept(SampleWorld.gptkVersions[0])))
}

@Test func aGPTKDownloadTakesItsPaceBetweenParts() async throws {
    let pause = Duration.milliseconds(20)
    let world = SampleWorld(disk: StandInDisk(), downloadPause: pause)
    let job = Job.installGPTK(
        version: SampleWorld.gptkVersions[0], session: session, runners: [Sample.crossOverPreview], bottles: [])
    let took = try await ContinuousClock().measure { _ = try await events(world.run(job)) }
    #expect(took >= pause * SampleWorld.downloadParts)
}

/// Reused, a kept image counts as the most recent, as the engine's shelf
/// counts it, so the next new one replaces the other.
@Test func aReusedImageIsKeptAsTheMostRecent() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh))
    let versions = SampleWorld.gptkVersions
    for version in [versions[0], versions[1], versions[0]] {
        _ = try await events(
            world.run(.installGPTK(version: version, session: session, runners: [Sample.crossOverPreview], bottles: []))
        )
    }
    #expect(await world.isKept(versions[1]))
    _ = try await events(
        world.run(.installGPTK(version: versions[2], session: session, runners: [Sample.crossOverPreview], bottles: []))
    )
    #expect(await world.isKept(versions[0]))
    #expect(!(await world.isKept(versions[1])))
    #expect(await world.isKept(versions[2]))
}

// MARK: - The licence sample

@Test func withoutTheLicenceSampleAKeptImageCarriesNone() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh))
    let version = SampleWorld.gptkVersions[0]
    #expect(try await world.gptkLicence(version) == .notKept)
    _ = try await events(world.fetchGPTK(version, session: session, cancellation: Cancellation()))
    #expect(try await world.gptkLicence(version) == .unlicensed)
}

@Test func theLicenceSamplesImageAsksUntilAgreedAndAnotherBuildAsksAgain() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh), servesLicence: true)
    let version = SampleWorld.gptkVersions[0]
    #expect(try await world.gptkLicence(version) == .notKept)
    let heard = try await events(world.fetchGPTK(version, session: session, cancellation: Cancellation()))
    #expect(heard.contains { if case .progress = $0 { true } else { false } })
    #expect(await world.isKept(version))
    let build = SampleWorld.build(of: version)
    #expect(try await world.gptkLicence(version) == .asks(build: build, rtf: SampleWorld.madeUpLicence(version)))

    try await world.agreeGPTKLicence(version, build: build)
    #expect(try await world.gptkLicence(version) == .agreed)
    let other = SampleWorld.gptkVersions[1]
    _ = try await events(world.fetchGPTK(other, session: session, cancellation: Cancellation()))
    #expect(
        try await world.gptkLicence(other)
            == .asks(
                build: SampleWorld.build(of: other),
                rtf: SampleWorld.madeUpLicence(other)))
}

@Test func theLicenceSamplesInstallRefusesABuildNotAgreedToAndKeepsItsImage() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh), servesLicence: true)
    let version = SampleWorld.gptkVersions[0]
    let job = Job.installGPTK(version: version, session: session, runners: [Sample.crossOverPreview], bottles: [])
    await #expect(throws: EngineError.gptkLicenceNotAgreed(gptkLicenceNotAgreedSentence(version: version.version))) {
        _ = try await events(world.run(job))
    }
    #expect(await world.isKept(version))
    #expect(try await world.inspectRunner(at: Sample.crossOverPreview).gptk != .installed(version: version.version))

    try await world.agreeGPTKLicence(version, build: SampleWorld.build(of: version))
    #expect(outcomes(try await events(world.run(job))) == [Sample.crossOverPreview: .done])
}

@Test func aKeptImageIsNotFetchedAgain() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh), servesLicence: true)
    let version = SampleWorld.gptkVersions[0]
    _ = try await events(world.fetchGPTK(version, session: session, cancellation: Cancellation()))
    #expect(try await events(world.fetchGPTK(version, session: session, cancellation: Cancellation())).isEmpty)
}

@Test func aCancelledFetchKeepsNothing() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh), servesLicence: true)
    let version = SampleWorld.gptkVersions[0]
    let cancellation = Cancellation()
    cancellation.cancel()
    await #expect(throws: EngineError.cancelled(SampleWorld.words.cancelled)) {
        _ = try await events(world.fetchGPTK(version, session: session, cancellation: cancellation))
    }
    #expect(!(await world.isKept(version)))
}

@Test func aFetchMeetsTheSessionAppleEnds() async throws {
    let world = SampleWorld(disk: StandInDisk(.fresh), endsSessionAtDownload: true, servesLicence: true)
    let version = SampleWorld.gptkVersions[0]
    await #expect(throws: SampleWorld.signInNeeded) {
        _ = try await events(world.fetchGPTK(version, session: session, cancellation: Cancellation()))
    }
    #expect(!(await world.isKept(version)))
    _ = try await events(world.fetchGPTK(version, session: session, cancellation: Cancellation()))
    #expect(await world.isKept(version))
}

@Test func aGPTKDownloadReportsHowFarItCame() async throws {
    let job = Job.installGPTK(
        version: SampleWorld.gptkVersions[0], session: session, runners: [Sample.crossOverPreview], bottles: [])
    let heard = try await events(SampleWorld(disk: StandInDisk()).run(job))
    let progress = heard.compactMap { event -> DownloadProgress? in
        if case .progress(let progress) = event { progress } else { nil }
    }
    #expect(progress.first == DownloadProgress(received: 0, total: SampleWorld.diskImageSize))
    #expect(progress.last == DownloadProgress(received: SampleWorld.diskImageSize, total: SampleWorld.diskImageSize))
    #expect(progress.count == SampleWorld.downloadParts + 1)
}

// MARK: - macOS, made up

@Test func withoutAppManagementAJobOnACrossOverIsRefusedUntilGranted() async throws {
    let disk = StandInDisk()
    let world = SampleWorld(disk: disk, deniesAppManagement: true)
    let job = Job.applyWineIdentity(runner: Sample.crossOverPreview, bottles: [])
    await #expect(throws: EngineError.needsAppManagement(SampleWorld.needsAppManagement(Sample.crossOverPreview))) {
        _ = try await events(world.run(job))
    }
    #expect(await disk.jobs.isEmpty)
    let refused = try await world.listRunners().first { $0.path == Sample.crossOverPreview }
    #expect(refused?.blockers.contains { $0.kind == .needsAppManagement } == true)

    await world.grantAppManagement()
    let granted = try await world.listRunners().first { $0.path == Sample.crossOverPreview }
    #expect(granted?.blockers.contains { $0.kind == .needsAppManagement } == false)
    _ = try await events(world.run(job))
    #expect(await disk.jobs == [job])
}

@Test func aYaaglJobNeedsNoAppManagement() async throws {
    let disk = StandInDisk()
    let world = SampleWorld(disk: disk, deniesAppManagement: true)
    let job = Job.applyWineIdentity(runner: Sample.yaagl, bottles: [])
    _ = try await events(world.run(job))
    #expect(await disk.jobs == [job])
}

@Test func aCheckOfTheDiskFailsAfterTheOnesThatSucceed() async throws {
    let world = SampleWorld(disk: StandInDisk(), checksBeforeFailing: 1)
    _ = try await world.listRunners()
    await #expect(throws: EngineError.failed(ioFailureSentence(path: "/disk/Applications", osError: EPERM))) {
        _ = try await world.listRunners()
    }
}

// MARK: - Picks and places

@Test @MainActor func aPickOffTheDiskIsRefusedWithTheEnginesSentenceAndReadByNothing() async {
    let disk = StandInDisk()
    let model = AppModel(engine: SampleWorld(disk: disk), sessionStore: MemorySessionStore(), isSampleData: true)
    let app = StandInDisk.elsewhere.appending(path: "CrossOver.app", directoryHint: .isDirectory)
    await model.addRunner(at: app)
    #expect(model.notice == "Could not use CrossOver.app: \(StandInDisk.offDisk(app))")
    let bottle = StandInDisk.elsewhere.appending(path: "Steam", directoryHint: .isDirectory)
    await model.addBottle(at: bottle)
    #expect(model.notice == "Could not use Steam: \(StandInDisk.offDisk(bottle))")
    #expect(await disk.inspected == [])
    #expect(model.runners.isEmpty && model.bottles.isEmpty)
}

@Test @MainActor func aPickOnTheDiskIsAdded() async {
    let disk = StandInDisk()
    let model = AppModel(engine: SampleWorld(disk: disk), sessionStore: MemorySessionStore(), isSampleData: true)
    await model.addRunner(at: Sample.crossOverPreview)
    #expect(await disk.inspected == [Sample.crossOverPreview])
    #expect(model.runners.map(\.path) == [Sample.crossOverPreview])
}

@Test @MainActor func theEmptyStatesAndTheOpenPanelsGoByWhereTheEngineLooks() async {
    let model = AppModel(
        engine: SampleWorld(disk: StandInDisk(.empty)), sessionStore: MemorySessionStore(), isSampleData: true)
    #expect(model.searchedPlace(.yaagl) == nil)
    #expect(model.panelFolder(.yaaglEdition) == nil)
    await model.refresh()
    #expect(model.searchedPlace(.crossover) == "Cuvee looked in /Made-up Apps")
    #expect(model.searchedPlace(.yaagl) == "Cuvee looked in ~/Made-up Support")
    #expect(
        model.searchedPlaces
            == "Cuvee looks for CrossOver in /Made-up Apps and for Yaagl editions in ~/Made-up Support.")
    #expect(model.panelFolder(.crossOver) == StandInDisk.applications)
    #expect(model.panelFolder(.yaaglEdition) == StandInDisk.support)
    #expect(model.panelFolder(.bottle) == StandInDisk.support.appending(path: "CrossOver/Bottles"))
}
