import Foundation

/// One download Apply would make.
public struct PlannedDownload: Sendable, Equatable {
    /// "GPTK 4.0 beta 3", "DXMT v0.80".
    public let name: String
    /// Where it comes from, as the Review sheet says it.
    public let source: String
    /// Bytes, as the listing gives them; nil when only the download itself
    /// will tell.
    public let bytes: UInt64?
}

/// One queued change as the Review sheet shows it: what it does, what it
/// downloads, what it replaces, what it keeps for Restore and what it
/// cannot keep. Every line is what the engine reported; a line it has
/// nothing for is nil.
public struct ReviewItem: Sendable, Equatable, Identifiable {
    public var id: ResultKey { key }
    public let key: ResultKey
    /// "Game Porting Toolkit", then the runner's or bottle's name.
    public let title: String
    public let target: String
    public let does: String
    public let downloads: String?
    public let replaces: String?
    public let keeps: String?
    public let cannotKeep: String?
}

extension AppModel {
    // MARK: - Downloads

    /// The downloads the queued changes make: one per version or build,
    /// since a later job of the same one reuses what the first kept, and
    /// none for one kept from an earlier install.
    public var plannedDownloads: [PlannedDownload] {
        var seen = Set<String>()
        return plannedJobs().filter { !usesKeptDownload($0) }.compactMap(Self.download(of:))
            .filter { seen.insert($0.name).inserted }
    }

    static func download(of job: Job) -> PlannedDownload? {
        switch job {
        case .installGPTK(let version?, _, _, _, _, _):
            return PlannedDownload(name: "GPTK \(version.version)", source: "Apple", bytes: nil)
        case .installDXMT(let build?, _, _, _, _, _):
            let source = build.isRelease ? "DXMT's releases on GitHub" : "Cuvee's copy of DXMT's builds of main"
            // One archive serves with or without Direct3D 12.
            return PlannedDownload(name: "DXMT \(build.shortName)", source: source, bytes: build.downloadSize)
        default:
            return nil
        }
    }

    /// "1 download, 18.7 MB", or what of it is not known yet; nil when
    /// nothing downloads.
    public var downloadsSummary: String? {
        let downloads = plannedDownloads
        guard !downloads.isEmpty else { return nil }
        let count = downloads.count == 1 ? "1 download" : "\(downloads.count) downloads"
        let known = downloads.compactMap(\.bytes)
        let unknown = downloads.filter { $0.bytes == nil }
        if unknown.isEmpty { return "\(count), \(Self.size(known.reduce(0, Self.adding)))" }
        if known.isEmpty {
            return downloads.count == 1
                ? "\(count), size not known until it starts" : "\(count), sizes not known until they start"
        }
        let names = unknown.map(\.name).formatted(.list(type: .and))
        let them = unknown.count == 1 ? "its size is" : "their sizes are"
        return "\(count): \(Self.size(known.reduce(0, Self.adding))) and \(names), \(them) not known until "
            + (unknown.count == 1 ? "it starts" : "they start")
    }

    /// Sums sizes without overflowing; a sum past the largest is the largest.
    nonisolated static func adding(_ a: UInt64, _ b: UInt64) -> UInt64 {
        let (sum, overflow) = a.addingReportingOverflow(b)
        return overflow ? .max : sum
    }

    // MARK: - What must be closed

    /// The runners that must be closed while the queued changes run, as the
    /// engine refuses otherwise: each runner a job changes, and every
    /// CrossOver when a GPTK or DXMT job changes a bottle, which any of
    /// them may be running.
    public var mustBeClosed: [String] {
        let jobs = plannedJobs()
        var paths = Set(jobs.flatMap(\.runners))
        let touchesBottles = jobs.contains { job in
            switch job {
            case .installGPTK, .installDXMT, .restoreGPTK, .restoreDXMT: !job.bottles.isEmpty
            default: false
            }
        }
        if touchesBottles { paths.formUnion(runners.filter { $0.kind == .crossover }.map(\.path)) }
        return runners.filter { paths.contains($0.path) }.map(\.name)
    }

    /// The footer's line of consequences: "1 download, 18.7 MB · CrossOver
    /// Preview must be closed"; nil when nothing is planned.
    public var consequences: String? {
        let closed = mustBeClosed
        let parts = [
            downloadsSummary,
            closed.isEmpty ? nil : "\(closed.formatted(.list(type: .and))) must be closed",
        ].compactMap { $0 }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }
}
