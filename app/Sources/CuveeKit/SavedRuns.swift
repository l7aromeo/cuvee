import Foundation
import Synchronization

/// Where Activity's runs are kept across launches. Each call blocks, so the
/// model makes them off the main thread, one at a time and in order.
public protocol RunStore: Sendable {
    /// The runs kept, oldest first.
    func load() -> SavedRunsRead
    /// Keeps `runs` in place of what was kept.
    func save(_ runs: [SavedRun]) throws
    /// Removes what is kept.
    func clear() throws
}

/// What a read of the kept runs found.
public enum SavedRunsRead: Sendable, Equatable {
    /// The runs, oldest first; none when nothing was kept yet.
    case runs([SavedRun])
    /// The file could not be read, or a newer Cuvee wrote it; it was moved
    /// aside, and the sentence says why and where.
    case setAside(String)
}

/// One finished run as it is kept: what Activity shows of it, without the
/// ids a launch gives its runs and lines.
public struct SavedRun: Sendable, Equatable, Codable {
    public struct Job: Sendable, Equatable, Codable {
        public let section: String
        public let isRestore: Bool
        public let targets: String
        public let steps: [String]
        public let tally: SavedTally
    }

    public struct Line: Sendable, Equatable, Codable {
        public let time: Date
        public let text: String
    }

    public let started: Date
    public let ended: Date
    public let jobs: [Job]
    public let tally: SavedTally
    public let lines: [Line]
    /// The engine's notes on the run's rows. Optional because a file
    /// written before runs kept notes has none, and still reads.
    public var notes: [String]?
}

/// A ``Tally`` as it is kept.
public struct SavedTally: Sendable, Equatable, Codable {
    public struct Count: Sendable, Equatable, Codable {
        let changed, unchanged, partlyDone, refused, failed, cancelled: Int
    }

    let runners: Count
    let bottles: Count
}

/// How many runs Activity keeps and how long each one's log may be.
public enum SavedRunLimits {
    /// The runs kept, newest; older ones are dropped as new ones come. Enough
    /// to look back over weeks of use, few enough to read at once.
    public static let runs = 50
    /// The lines one run's log keeps, the "left out" line included. A run's
    /// log is a few dozen lines; one with thousands is a run gone wrong,
    /// whose start and end are what tell of it.
    public static let lines = 1000
}

extension SavedRun {
    init(_ record: RunRecord) {
        started = record.started
        ended = record.ended
        jobs = record.jobs.map { job in
            let tally: Tally = if case .finished(let tally) = job.state { tally } else { Tally() }
            return Job(
                section: job.section.rawValue, isRestore: job.isRestore, targets: job.targets, steps: job.steps,
                tally: SavedTally(tally))
        }
        tally = SavedTally(record.tally)
        lines = record.lines.map { Line(time: $0.time, text: $0.text) }
        notes = record.notes
    }

    /// The run as this launch lists it, as run `id`, with its lines' ids
    /// from `nextLineID` on. A job of a section this Cuvee does not know is
    /// left out.
    func record(id: Int, nextLineID: inout Int) -> RunRecord {
        let jobs = jobs.enumerated().compactMap { index, job -> JobProgress? in
            guard let section = PatchSection(rawValue: job.section) else { return nil }
            var progress = JobProgress(id: index, section: section, isRestore: job.isRestore, targets: job.targets)
            progress.steps = job.steps
            progress.state = .finished(job.tally.tally)
            return progress
        }
        let lines = lines.map { line in
            defer { nextLineID += 1 }
            return LogLine(id: nextLineID, time: line.time, text: line.text)
        }
        return RunRecord(
            id: id, started: started, ended: ended, jobs: jobs, tally: tally.tally, lines: lines, notes: notes ?? [])
    }
}

extension SavedTally {
    init(_ tally: Tally) {
        runners = Count(tally.runners)
        bottles = Count(tally.bottles)
    }

    var tally: Tally { Tally(runners: runners.count, bottles: bottles.count) }
}

extension SavedTally.Count {
    init(_ count: CuveeKit.Count) {
        changed = count.changed
        unchanged = count.unchanged
        partlyDone = count.partlyDone
        refused = count.refused
        failed = count.failed
        cancelled = count.cancelled
    }

    var count: CuveeKit.Count {
        CuveeKit.Count(
            changed: changed, unchanged: unchanged, partlyDone: partlyDone, refused: refused, failed: failed,
            cancelled: cancelled)
    }
}

/// A run's lines cut to `limit`: the first half and the last, around a
/// line with id `markerID` saying how many were left out, timed as the
/// first of those. A run that went wrong tells how in its start, what it
/// was asked, and its end, where it stopped; its middle repeats.
func cutToLimit(_ lines: [LogLine], limit: Int = SavedRunLimits.lines, markerID: Int) -> [LogLine] {
    guard lines.count > limit else { return lines }
    let head = limit / 2
    let tail = limit - head - 1
    let leftOut = lines.count - head - tail
    let marker = LogLine(id: markerID, time: lines[head].time, text: "… \(leftOut) lines left out")
    return Array(lines.prefix(head)) + [marker] + Array(lines.suffix(tail))
}

/// Keeps the runs in one JSON file in a folder, written whole in one step.
public struct FileRunStore: RunStore {
    /// The file's format. A file of a later version, written by a newer
    /// Cuvee, is set aside rather than read wrongly. A field added to a run
    /// is optional, read when present, and needs no new version: an older
    /// Cuvee skips it. The version goes up only for a change an older
    /// Cuvee would read wrongly, such as a field renamed or retyped.
    static let version = 1
    static let fileName = "Runs.json"
    /// What a file that could not be read is renamed to; a later one
    /// replaces it.
    static let setAsideName = "Runs (unreadable).json"
    /// Why a file that is not the runs, or not whole, was set aside.
    public static let unreadable = "are not a list of runs Cuvee can read"

    let folder: URL

    /// Keeps the runs in `folder`, made when first written to.
    public init(folder: URL) {
        self.folder = folder
    }

    /// Cuvee's own folder in the user's caches: runs are a convenience
    /// macOS may clear, not something the user made.
    public static var inCaches: FileRunStore {
        FileRunStore(
            folder: URL.cachesDirectory.appending(path: AppIdentity.bundleIdentifier, directoryHint: .isDirectory))
    }

    var file: URL { folder.appending(path: Self.fileName) }

    private struct Contents: Codable {
        // periphery:ignore - written to the file by the encoder; read back
        // through `Version`.
        let version: Int
        let runs: [SavedRun]
    }

    /// Only the version, so a newer file is told apart from a broken one.
    private struct Version: Decodable {
        let version: Int
    }

    public func load() -> SavedRunsRead {
        let data: Data
        do {
            data = try Data(contentsOf: file)
        } catch CocoaError.fileReadNoSuchFile {
            return .runs([])
        } catch {
            return moveAside(because: "could not be read (\(error.localizedDescription))")
        }
        let decoder = Self.decoder
        guard let version = try? decoder.decode(Version.self, from: data).version else {
            return moveAside(because: Self.unreadable)
        }
        guard version <= Self.version else {
            return moveAside(because: "were written by a newer Cuvee")
        }
        do {
            return .runs(try decoder.decode(Contents.self, from: data).runs)
        } catch {
            return moveAside(because: Self.unreadable)
        }
    }

    public func save(_ runs: [SavedRun]) throws {
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let data = try Self.encoder.encode(Contents(version: Self.version, runs: runs))
        try data.write(to: file, options: .atomic)
    }

    public func clear() throws {
        do {
            try FileManager.default.removeItem(at: file)
        } catch CocoaError.fileNoSuchFile {
            // Nothing was kept.
        }
    }

    /// Moves the file aside, so the next save starts a new one and the old
    /// one stays for a look, and says so.
    private func moveAside(because why: String) -> SavedRunsRead {
        let aside = folder.appending(path: Self.setAsideName)
        let manager = FileManager.default
        do {
            if manager.fileExists(atPath: aside.path(percentEncoded: false)) { try manager.removeItem(at: aside) }
            try manager.moveItem(at: file, to: aside)
            return .setAside(Self.setAside(because: why))
        } catch {
            return .setAside(
                "The runs kept from earlier launches \(why), and Cuvee could not set them aside: "
                    + error.localizedDescription)
        }
    }

    /// What Activity says of runs set aside because they `why`.
    public static func setAside(because why: String) -> String {
        "The runs kept from earlier launches \(why), so Cuvee set them aside as “\(setAsideName)” in its caches."
    }

    private static var encoder: JSONEncoder {
        let encoder = JSONEncoder()
        encoder.dateEncodingStrategy = .iso8601
        return encoder
    }

    private static var decoder: JSONDecoder {
        let decoder = JSONDecoder()
        decoder.dateDecodingStrategy = .iso8601
        return decoder
    }
}

/// Keeps the runs until the process ends, writing nothing to disk, as
/// tests and the sample-data mode want.
public final class MemoryRunStore: RunStore {
    private let kept: Mutex<SavedRunsRead>

    public init(_ read: SavedRunsRead = .runs([])) {
        kept = Mutex(read)
    }

    public func load() -> SavedRunsRead { kept.withLock { $0 } }

    public func save(_ runs: [SavedRun]) throws { kept.withLock { $0 = .runs(runs) } }

    public func clear() throws { kept.withLock { $0 = .runs([]) } }

    /// What is kept now, for tests.
    public var runs: [SavedRun] {
        if case .runs(let runs) = load() { runs } else { [] }
    }
}
