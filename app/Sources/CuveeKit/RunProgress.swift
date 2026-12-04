import Foundation

/// One job of a run as the footer shows it while it runs and Activity
/// keeps it after: what it is for, the steps the engine reported, and how
/// it ended.
public struct JobProgress: Sendable, Equatable, Identifiable {
    public enum State: Sendable, Equatable {
        /// An earlier job of the run is still going.
        case waiting
        case running
        /// How its rows ended.
        case finished(Tally)
    }

    public let id: Int
    public let section: PatchSection
    /// True for a Restore, false for an install or patch.
    public let isRestore: Bool
    /// "CrossOver Preview and 2 bottles".
    public let targets: String
    /// The steps the engine reported, in order, as it worded them. The last
    /// is the one in progress while the job runs.
    public internal(set) var steps: [String] = []
    public internal(set) var state: State = .waiting

    /// "Restore DXMT", "Game Porting Toolkit".
    public var title: String { isRestore ? "Restore \(section.title)" : section.title }
}

/// One finished run, as Activity lists it, with the log lines written
/// while it ran and no others.
public struct RunRecord: Sendable, Equatable, Identifiable {
    public let id: Int
    public let started: Date
    public let ended: Date
    public let jobs: [JobProgress]
    public let tally: Tally
    public let lines: [LogLine]
}

extension AppModel {
    /// "CrossOver Preview and 2 bottles": the runners by name, the bottles
    /// counted, as the footer counts queued changes.
    func owners(of targets: [URL]) -> String {
        var owners = runners.filter { targets.contains($0.path) }.map(\.name)
        let bottles = targets.filter { target in !runners.contains { $0.path == target } }.count
        if bottles > 0 { owners.append(bottles == 1 ? "1 bottle" : "\(bottles) bottles") }
        return owners.formatted(.list(type: .and))
    }

    /// The jobs of the run about to start, each waiting.
    func progress(of jobs: [Job], labels: [PatchSection]) -> [JobProgress] {
        zip(jobs, labels).enumerated().map { index, pair in
            JobProgress(
                id: index, section: pair.1, isRestore: Self.isRestore(pair.0), targets: owners(of: pair.0.targets))
        }
    }

    /// How the rows `keys` name ended, runners and bottles apart.
    func tally(of keys: [ResultKey]) -> Tally {
        var tally = Tally()
        var counted = Set<ResultKey>()
        for key in keys where counted.insert(key).inserted {
            if let outcome = results[key] {
                tally.count(outcome, inBottle: !runners.contains { $0.path == key.target })
            }
        }
        return tally
    }

    static func isRestore(_ job: Job) -> Bool {
        switch job {
        case .restoreWineIdentity, .restoreGPTK, .restoreDXMT: true
        case .applyWineIdentity, .installGPTK, .installDXMT: false
        }
    }
}
