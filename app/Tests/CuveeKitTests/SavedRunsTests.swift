import Foundation
import Synchronization
import Testing

@testable import CuveeKit

// Activity's runs are kept for the next launch: the last 50, each log cut
// to 1,000 lines, in one versioned file written whole. A file Cuvee cannot
// read is set aside and Activity says so. Every test here writes to a
// temporary folder or to memory, never to Cuvee's caches.

private let preview = Sample.crossOverPreview
private let zzz = Sample.yaaglZZZ

// MARK: - Helpers

/// A fresh temporary folder, removed when `body` ends.
private func inTemporaryFolder<T>(_ body: (URL) throws -> T) throws -> T {
    let folder = FileManager.default.temporaryDirectory.appending(path: "cuvee-saved-runs-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: folder) }
    return try body(folder)
}

private let start = Date(timeIntervalSince1970: 1_800_000_000)

/// A made-up run that changed `changed` runners, with `lines` lines.
private func savedRun(_ number: Int, lines: Int = 3, section: String = "wine") -> SavedRun {
    let at = start.addingTimeInterval(Double(number) * 60)
    let tally = SavedTally(Tally(runners: Count(changed: 1)))
    return SavedRun(
        started: at, ended: at.addingTimeInterval(5),
        jobs: [
            SavedRun.Job(
                section: section, isRestore: false, targets: "Run \(number)", steps: ["Patching"], tally: tally)
        ],
        tally: tally,
        lines: (0..<lines).map { SavedRun.Line(time: at, text: "run \(number) line \($0)") })
}

private func logLines(_ count: Int) -> [LogLine] {
    (0..<count).map { LogLine(id: $0, time: start.addingTimeInterval(Double($0)), text: "line \($0)") }
}

private func write(_ text: String, to folder: URL) throws {
    try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    try Data(text.utf8).write(to: folder.appending(path: FileRunStore.fileName))
}

private func contents(of folder: URL) throws -> [String] {
    try FileManager.default.contentsOfDirectory(atPath: folder.path(percentEncoded: false)).sorted()
}

/// What a read set aside said; nil when it read runs.
private func setAsideMessage(_ read: SavedRunsRead) -> String? {
    if case .setAside(let message) = read { message } else { nil }
}

// MARK: - The file

@Test func nothingKeptReadsAsNoRunsAndMakesNoFolder() throws {
    try inTemporaryFolder { folder in
        #expect(FileRunStore(folder: folder).load() == .runs([]))
        #expect(!FileManager.default.fileExists(atPath: folder.path(percentEncoded: false)))
    }
}

@Test func savedRunsReadBackAsTheyWere() throws {
    try inTemporaryFolder { folder in
        let store = FileRunStore(folder: folder)
        let runs = [savedRun(1), savedRun(2, lines: 0)]
        try store.save(runs)
        #expect(store.load() == .runs(runs))
        #expect(try contents(of: folder) == [FileRunStore.fileName])
    }
}

@Test func theFileSaysItsVersion() throws {
    try inTemporaryFolder { folder in
        try FileRunStore(folder: folder).save([])
        let data = try Data(contentsOf: folder.appending(path: FileRunStore.fileName))
        let object = try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
        #expect(object["version"] as? Int == FileRunStore.version)
    }
}

@Test func aSaveReplacesWhatWasKept() throws {
    try inTemporaryFolder { folder in
        let store = FileRunStore(folder: folder)
        try store.save([savedRun(1), savedRun(2)])
        try store.save([savedRun(3)])
        #expect(store.load() == .runs([savedRun(3)]))
    }
}

@Test func clearRemovesTheFileAndClearingNothingIsFine() throws {
    try inTemporaryFolder { folder in
        let store = FileRunStore(folder: folder)
        try store.clear()
        try store.save([savedRun(1)])
        try store.clear()
        #expect(try contents(of: folder).isEmpty)
        #expect(store.load() == .runs([]))
    }
}

@Test(arguments: [
    "not json", "{\"runs\": []}", "{\"version\": 1}", "{\"version\": 1, \"runs\": [{\"started\": 3}]}",
])
func aFileThatIsNotRunsIsSetAside(_ text: String) throws {
    try inTemporaryFolder { folder in
        try write(text, to: folder)
        let store = FileRunStore(folder: folder)
        #expect(store.load() == .setAside(FileRunStore.setAside(because: FileRunStore.unreadable)))
        #expect(try contents(of: folder) == [FileRunStore.setAsideName])
        let kept = try String(contentsOf: folder.appending(path: FileRunStore.setAsideName), encoding: .utf8)
        #expect(kept == text)
        #expect(store.load() == .runs([]))
    }
}

/// A version 1 file as the first Cuvee to keep runs writes it. Every
/// later Cuvee must read it as it is: a field added since is absent here.
private func versionOne(run extra: String = "", file topExtra: String = "") -> String {
    let none = #"{"changed": 0, "unchanged": 0, "partlyDone": 0, "refused": 0, "failed": 0, "cancelled": 0}"#
    let one = #"{"changed": 1, "unchanged": 0, "partlyDone": 0, "refused": 0, "failed": 0, "cancelled": 0}"#
    let tally = #"{"runners": \#(one), "bottles": \#(none)}"#
    return #"""
        {\#(topExtra)"version": 1, "runs": [{\#(extra)
          "started": "2027-01-15T08:00:00Z", "ended": "2027-01-15T08:00:05Z",
          "jobs": [{"section": "wine", "isRestore": false, "targets": "Yaagl OS", "steps": ["Patching"],
                    "tally": \#(tally)}],
          "tally": \#(tally),
          "lines": [{"time": "2027-01-15T08:00:01Z", "text": "Yaagl OS: changed"}]
        }]}
        """#
}

private let versionOneRun: SavedRun = {
    let started = Date(timeIntervalSince1970: 1_800_000_000)
    let tally = SavedTally(Tally(runners: Count(changed: 1)))
    return SavedRun(
        started: started, ended: started.addingTimeInterval(5),
        jobs: [
            SavedRun.Job(section: "wine", isRestore: false, targets: "Yaagl OS", steps: ["Patching"], tally: tally)
        ],
        tally: tally, lines: [SavedRun.Line(time: started.addingTimeInterval(1), text: "Yaagl OS: changed")])
}()

@Test func theFirstVersionsFileStillReads() throws {
    try inTemporaryFolder { folder in
        try write(versionOne(), to: folder)
        #expect(FileRunStore(folder: folder).load() == .runs([versionOneRun]))
    }
}

@Test func aFieldThisCuveeDoesNotKnowIsLeftUnread() throws {
    try inTemporaryFolder { folder in
        try write(versionOne(run: #""colour": "teal", "#, file: #""writer": "later", "#), to: folder)
        #expect(FileRunStore(folder: folder).load() == .runs([versionOneRun]))
    }
}

@Test func aRunKeptBeforeRunsHadNotesReadsWithNone() throws {
    try inTemporaryFolder { folder in
        try write(versionOne(), to: folder)
        let read = FileRunStore(folder: folder).load()
        guard case .runs(let runs) = read else {
            Issue.record("read \(read)")
            return
        }
        var lineID = 0
        #expect(try #require(runs.first).record(id: 0, nextLineID: &lineID).notes == [])
    }
}

@Test func aFileOfANewerVersionIsSetAsideUnread() throws {
    try inTemporaryFolder { folder in
        try write("{\"version\": \(FileRunStore.version + 1), \"runs\": \"later\"}", to: folder)
        let read = FileRunStore(folder: folder).load()
        #expect(read == .setAside(FileRunStore.setAside(because: "were written by a newer Cuvee")))
        #expect(try contents(of: folder) == [FileRunStore.setAsideName])
    }
}

@Test func aFileThatCannotBeReadIsSetAside() throws {
    try inTemporaryFolder { folder in
        // A folder where the file should be: it exists but reads as no data.
        try FileManager.default.createDirectory(
            at: folder.appending(path: FileRunStore.fileName), withIntermediateDirectories: true)
        let message = try #require(setAsideMessage(FileRunStore(folder: folder).load()))
        #expect(message.hasPrefix("The runs kept from earlier launches could not be read ("))
        #expect(message.hasSuffix("so Cuvee set them aside as “\(FileRunStore.setAsideName)” in its caches."))
        #expect(try contents(of: folder) == [FileRunStore.setAsideName])
    }
}

@Test func aLaterUnreadableFileReplacesTheOneSetAside() throws {
    try inTemporaryFolder { folder in
        try write("first", to: folder)
        _ = FileRunStore(folder: folder).load()
        try write("second", to: folder)
        _ = FileRunStore(folder: folder).load()
        let kept = try String(contentsOf: folder.appending(path: FileRunStore.setAsideName), encoding: .utf8)
        #expect(kept == "second")
    }
}

@Test func aFileThatCannotBeMovedAsideSaysSo() throws {
    try inTemporaryFolder { folder in
        try write("not json", to: folder)
        let manager = FileManager.default
        let path = folder.path(percentEncoded: false)
        try manager.setAttributes([.posixPermissions: 0o555], ofItemAtPath: path)
        defer { try? manager.setAttributes([.posixPermissions: 0o755], ofItemAtPath: path) }
        let message = try #require(setAsideMessage(FileRunStore(folder: folder).load()))
        #expect(
            message.hasPrefix(
                "The runs kept from earlier launches \(FileRunStore.unreadable), and Cuvee could not set them aside: "))
        #expect(try contents(of: folder) == [FileRunStore.fileName])
    }
}

@Test func theFileIsKeptInCuveesOwnCachesFolder() {
    let folder = FileRunStore.inCaches.folder
    #expect(folder.lastPathComponent == AppIdentity.bundleIdentifier)
    #expect(folder.deletingLastPathComponent() == URL.cachesDirectory)
}

// MARK: - A run's lines

@Test func aLogAtTheLimitIsKeptWhole() {
    let lines = logLines(SavedRunLimits.lines)
    #expect(cutToLimit(lines, markerID: -1) == lines)
}

@Test(arguments: [1, 2])
func aLongerLogKeepsItsStartAndEndAroundALineSayingHowManyWentOut(over: Int) throws {
    let lines = logLines(SavedRunLimits.lines + over)
    let cut = cutToLimit(lines, markerID: -1)
    let head = SavedRunLimits.lines / 2
    #expect(cut.count == SavedRunLimits.lines)
    #expect(Array(cut.prefix(head)) == Array(lines.prefix(head)))
    #expect(cut[head] == LogLine(id: -1, time: lines[head].time, text: "… \(over + 1) lines left out"))
    #expect(Array(cut.suffix(SavedRunLimits.lines - head - 1)) == Array(lines.suffix(SavedRunLimits.lines - head - 1)))
}

// MARK: - Runs and records

@Test @MainActor func aRunReadsBackAsTheRecordItWasKeptFrom() async throws {
    let model = AppModel(
        engine: PreviewEngine(scenario: .typical, stepDelay: .zero), sessionStore: MemorySessionStore(),
        termsStore: MemoryTermsStore(accepted: true), isSampleData: true)
    await model.refresh()
    await model.restore(preview, in: .dxmt)
    let record = try #require(model.history.last)
    var lineID = 0
    let back = SavedRun(record).record(id: record.id, nextLineID: &lineID)
    #expect(back.started == record.started && back.ended == record.ended && back.tally == record.tally)
    #expect(back.jobs == record.jobs)
    #expect(back.lines.map(\.text) == record.lines.map(\.text))
    #expect(back.lines.map(\.time) == record.lines.map(\.time))
    #expect(back.lines.map(\.id) == Array(0..<record.lines.count))
    #expect(lineID == record.lines.count)
}

@Test func aRunsNotesAreKeptAndReadBackInOrder() throws {
    let notes = ["DXMT's NVAPI tells no card.", "nvapi64.dll is CrossOver's placeholder."]
    let record = RunRecord(
        id: 4, started: start, ended: start.addingTimeInterval(5), jobs: [], tally: Tally(), lines: [], notes: notes)
    try inTemporaryFolder { folder in
        let store = FileRunStore(folder: folder)
        try store.save([SavedRun(record)])
        let read = store.load()
        guard case .runs(let runs) = read else {
            Issue.record("read \(read)")
            return
        }
        var lineID = 0
        #expect(try #require(runs.first).record(id: 4, nextLineID: &lineID).notes == notes)
    }
}

@Test func aJobOfASectionThisCuveeDoesNotKnowIsLeftOut() {
    var lineID = 0
    let record = savedRun(1, section: "vulkan").record(id: 0, nextLineID: &lineID)
    #expect(record.jobs.isEmpty)
    #expect(record.lines.count == 3)
}

// MARK: - The model

/// A run store whose read waits until the test lets it go, and which
/// counts the saves made to it.
private final class HeldRunStore: RunStore {
    private let inner: MemoryRunStore
    private let gate = DispatchSemaphore(value: 0)
    private let failing: Bool
    private let saved = Mutex(0)

    init(_ runs: [SavedRun] = [], failing: Bool = false, held: Bool = true) {
        inner = MemoryRunStore(.runs(runs))
        self.failing = failing
        if !held { gate.signal() }
    }

    func release() { gate.signal() }

    func load() -> SavedRunsRead {
        gate.wait()
        gate.signal()
        return inner.load()
    }

    func save(_ runs: [SavedRun]) throws {
        if failing { throw CocoaError(.fileWriteNoPermission) }
        saved.withLock { $0 += 1 }
        try inner.save(runs)
    }

    func clear() throws {
        if failing { throw CocoaError(.fileWriteNoPermission) }
        try inner.clear()
    }

    var runs: [SavedRun] { inner.runs }
    var saves: Int { saved.withLock { $0 } }
}

@MainActor
private func model(_ store: any RunStore, engine: any PatchEngine = PreviewEngine(scenario: .typical, stepDelay: .zero))
    async -> AppModel
{
    let model = AppModel(
        engine: engine, sessionStore: MemorySessionStore(), termsStore: MemoryTermsStore(accepted: true),
        runStore: store, isSampleData: true)
    await model.refresh()
    return model
}

/// One run that patches Yaagl ZZZ OS.
@MainActor
private func oneRun(on model: AppModel) async {
    model.setSelected(true, zzz, in: .wine)
    await model.apply()
}

@Test @MainActor func runsKeptFromEarlierLaunchesShowFirst() async throws {
    let earlier = [savedRun(1), savedRun(2)]
    let model = await model(MemoryRunStore(.runs(earlier)))
    await model.savedRunsRead()
    #expect(model.history.map(\.started) == earlier.map(\.started))
    #expect(model.history.map(\.lines).map { $0.map(\.text) } == earlier.map { $0.lines.map(\.text) })
    await oneRun(on: model)
    #expect(model.history.count == 3)
    #expect(Set(model.history.map(\.id)).count == 3)
    let lineIDs = model.history.flatMap(\.lines).map(\.id)
    #expect(Set(lineIDs).count == lineIDs.count)
    #expect(model.savedRunsProblem == nil)
}

@Test @MainActor func aKeptRunsLogOpensUnlessItEndedClean() async throws {
    let clean = savedRun(1)
    var failed = savedRun(2)
    failed = SavedRun(
        started: failed.started, ended: failed.ended, jobs: failed.jobs,
        tally: SavedTally(Tally(runners: Count(failed: 1))), lines: failed.lines)
    let model = await model(MemoryRunStore(.runs([clean, failed])))
    await model.savedRunsRead()
    #expect(model.history.map { model.showsLog(of: $0) } == [false, true])
}

@Test @MainActor func eachRunThatEndsIsKept() async throws {
    let store = MemoryRunStore(.runs([savedRun(1)]))
    let model = await model(store)
    await oneRun(on: model)
    await model.savedRunsRead()
    #expect(store.runs == model.history.map(SavedRun.init))
    #expect(store.runs.count == 2)
    await model.restore(preview, in: .dxmt)
    await model.savedRunsRead()
    #expect(store.runs == model.history.map(SavedRun.init))
    #expect(store.runs.count == 3)
}

@Test @MainActor func onlyTheLastFiftyRunsAreKept() async throws {
    let earlier = (1...SavedRunLimits.runs + 1).map { savedRun($0) }
    let store = MemoryRunStore(.runs(earlier))
    let model = await model(store)
    await model.savedRunsRead()
    #expect(model.history.map(\.started) == earlier.suffix(SavedRunLimits.runs).map(\.started))
    await oneRun(on: model)
    await model.savedRunsRead()
    #expect(model.history.count == SavedRunLimits.runs)
    #expect(model.history.first?.started == earlier[2].started)
    #expect(store.runs.count == SavedRunLimits.runs)
}

@Test @MainActor func aRunThatEndsBeforeTheReadIsKeptAfterTheEarlierOnes() async throws {
    let store = HeldRunStore([savedRun(1)])
    let model = await model(store)
    await oneRun(on: model)
    #expect(model.history.count == 1)
    #expect(store.saves == 0)
    store.release()
    await model.savedRunsRead()
    // One save, after the read: one before it would leave this launch's
    // runs alone in the file until the next, lost if Cuvee quit between.
    #expect(store.saves == 1)
    #expect(model.history.count == 2)
    #expect(model.history.first?.started == savedRun(1).started)
    #expect(store.runs == model.history.map(SavedRun.init))
}

@Test @MainActor func aRunThatEndsBeforeTheReadStillLeavesFiftyRuns() async throws {
    let earlier = (1...SavedRunLimits.runs).map { savedRun($0) }
    let store = HeldRunStore(earlier)
    let model = await model(store)
    await oneRun(on: model)
    store.release()
    await model.savedRunsRead()
    #expect(model.history.count == SavedRunLimits.runs)
    #expect(model.history.first?.started == earlier[1].started)
    #expect(store.runs.count == SavedRunLimits.runs)
}

@Test @MainActor func clearRunsEmptiesRunsAndWhatIsKeptButNotTheLog() async throws {
    let store = MemoryRunStore(.runs([savedRun(1)]))
    let model = await model(store)
    await oneRun(on: model)
    let log = model.log
    model.clearRuns()
    #expect(model.history.isEmpty)
    await model.savedRunsRead()
    #expect(store.runs.isEmpty)
    #expect(model.log == log)
    await oneRun(on: model)
    await model.savedRunsRead()
    #expect(model.history.count == 1)
    #expect(store.runs.count == 1)
}

@Test @MainActor func aRunAfterClearRunsDoesNotTakeAClearedRunsOpenLog() async throws {
    let model = await model(MemoryRunStore())
    await oneRun(on: model)
    let first = try #require(model.history.last)
    model.setShowsLog(true, of: first)
    model.clearRuns()
    await oneRun(on: model)
    let second = try #require(model.history.last)
    #expect(second.id != first.id)
    #expect(model.showsLog(of: second) == !second.tally.isClean)
}

@Test @MainActor func clearRunsDuringTheReadDropsWhatItFinds() async throws {
    let store = HeldRunStore([savedRun(1)])
    let model = await model(store)
    model.clearRuns()
    store.release()
    await model.savedRunsRead()
    #expect(model.history.isEmpty)
    #expect(store.runs.isEmpty)
    #expect(store.saves == 0)
}

@Test @MainActor func runsSetAsideStartActivityEmptyAndSaySo() async throws {
    let why = FileRunStore.setAside(because: FileRunStore.unreadable)
    let store = MemoryRunStore(.setAside(why))
    let model = await model(store)
    await model.savedRunsRead()
    #expect(model.history.isEmpty)
    #expect(model.savedRunsProblem == why)
    #expect(model.log.map(\.text).contains(why))
    await oneRun(on: model)
    await model.savedRunsRead()
    #expect(store.runs.count == 1)
}

@Test @MainActor func aSaveThatFailsIsLogged() async throws {
    let model = await model(HeldRunStore(failing: true, held: false))
    await oneRun(on: model)
    await model.savedRunsRead()
    #expect(model.history.count == 1)
    #expect(
        model.log.last?.text
            == "Could not keep the runs for the next launch: "
            + CocoaError(.fileWriteNoPermission).localizedDescription)
}

@Test @MainActor func aClearThatFailsIsLogged() async throws {
    let model = await model(HeldRunStore(failing: true, held: false))
    model.clearRuns()
    await model.savedRunsRead()
    #expect(
        model.log.last?.text
            == "Could not clear the runs kept from earlier launches: "
            + CocoaError(.fileWriteNoPermission).localizedDescription)
}

/// An engine that writes `lines` log lines at the start of every job.
private struct ChattyEngine: PatchEngine {
    let inner: PreviewEngine
    let lines: Int

    func listRunners() async throws -> [Runner] { try await inner.listRunners() }
    func inspectRunner(at url: URL) async throws -> Runner { try await inner.inspectRunner(at: url) }
    func listBottles() async throws -> [Bottle] { try await inner.listBottles() }
    func inspectBottle(at url: URL) async throws -> Bottle { try await inner.inspectBottle(at: url) }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await inner.listGPTKVersions(session: session)
    }
    func listDXMTBuilds() async throws -> DXMTListing { try await inner.listDXMTBuilds() }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { run(job, cancellation: Cancellation()) }
    func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        let events = inner.run(job, cancellation: cancellation)
        let lines = lines
        return AsyncThrowingStream { continuation in
            Task {
                for line in 0..<lines { continuation.yield(.log("chatter \(line)")) }
                do {
                    for try await event in events { continuation.yield(event) }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
        }
    }
}

@Test @MainActor func aLongRunsLogIsCutWhenItEnds() async throws {
    let engine = ChattyEngine(inner: PreviewEngine(scenario: .typical, stepDelay: .zero), lines: SavedRunLimits.lines)
    let model = await model(MemoryRunStore(), engine: engine)
    await oneRun(on: model)
    await model.restore(preview, in: .dxmt)
    for run in model.history {
        #expect(run.lines.count == SavedRunLimits.lines)
        #expect(run.lines.contains { $0.text.hasSuffix(" lines left out") })
        #expect(run.lines.last?.text.hasPrefix("Finished") == true)
    }
    // The lines that say how many went out are the runs' own; each has an
    // id no other line has.
    let markers = model.history.flatMap(\.lines).filter { $0.text.hasSuffix(" lines left out") }.map(\.id)
    #expect(Set(markers).count == 2)
    #expect(Set(markers).isDisjoint(with: model.log.map(\.id)))
    #expect(model.log.count > 2 * SavedRunLimits.lines)
}
