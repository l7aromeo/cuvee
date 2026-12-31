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

    /// "Restore DXMT", "Game Porting Toolkit"; a Fixes and features
    /// switch's undo says what it does.
    public var title: String {
        switch (section, isRestore) {
        case (.wineloader, true): Self.showWineloader
        case (.launcherEnv, true): Self.launcherEnvAsShipped
        case (.cpuFeatures, true): Self.cpuFeaturesOff
        case (.videoDecoder, true): Self.videoDecoderAsShipped
        case (.shaderCache, true): Self.shaderCacheOff
        case (.rayTracing, true): Self.rayTracingOff
        case (.frameGeneration, true): Self.frameGenerationOff
        case (.framePacing, true): Self.framePacingOn
        case (_, true): "Restore \(section.title)"
        case (_, false): section.title
        }
    }

    static let showWineloader = "Show WINELOADER to games"
    static let launcherEnvAsShipped = "Start launcher apps as CrossOver ships them"
    static let cpuFeaturesOff = "Stop filling in CPU features Rosetta lacks"
    static let videoDecoderAsShipped = "Put CrossOver's video decoder back"
    static let shaderCacheOff = "Keep macOS's own 1 GB of compiled shaders"
    static let rayTracingOff = "Stop fixing ray tracing crashes"
    static let frameGenerationOff = "Turn off multi frame generation"
    static let framePacingOn = "Pace frames to the display again"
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
    /// The engine's notes on the rows the run reported, in the order it
    /// reported them.
    public let notes: [String]

    /// The line under a clean run's summary when its rows ended with notes:
    /// the first, and how many more there are. Nil for a run without notes,
    /// and for one that did not go cleanly, whose log opens by itself.
    public var noteLine: String? {
        guard tally.isClean, let first = notes.first else { return nil }
        let more = notes.count - 1
        guard more > 0 else { return first }
        return "\(first) And \(more) more \(more == 1 ? "note" : "notes") on the rows."
    }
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

    /// How the rows `keys` name ended, each runner's row and each bottle
    /// counted once.
    func tally(of keys: [ResultKey]) -> Tally {
        var tally = Tally()
        var bottles: [URL: [Outcome]] = [:]
        for key in Set(keys) {
            guard let outcome = results[key] else { continue }
            if runners.contains(where: { $0.path == key.target }) {
                tally.runners.count(outcome)
            } else {
                bottles[key.target, default: []].append(outcome)
            }
        }
        for outcomes in bottles.values { tally.bottles.count(bottle: outcomes) }
        return tally
    }

    /// The engine's notes on the rows `keys` name, each row once, in the
    /// order they were reported.
    func notes(of keys: [ResultKey]) -> [String] {
        var seen = Set<ResultKey>()
        return keys.filter { seen.insert($0).inserted }.flatMap { resultNotes[$0] ?? [] }
    }

    static func isRestore(_ job: Job) -> Bool {
        switch job {
        case .restoreWineIdentity, .restoreGPTK, .restoreDXMT: true
        case .applyWineIdentity, .installGPTK, .installDXMT: false
        case .setWineloaderHidden(_, let hidden): !hidden
        case .setLauncherEnv(_, let on), .setCPUFeatures(_, let on), .setVideoDecoder(_, let on),
            .setRayTracing(_, let on), .setFrameGeneration(_, let on):
            !on
        // Restoring puts the default, paced frames, back.
        case .setFramePacing(_, let paced): paced
        case .setShaderCache(_, let size): size == nil
        }
    }
}
