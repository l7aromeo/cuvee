import Foundation

/// How the GPTK or DXMT a runner or bottle has stands beside the one the
/// picker chose, for the row's badge.
public enum InstalledVersion: Sendable, Equatable {
    /// The chosen version is the one installed, or nothing is chosen.
    case chosen(String)
    /// Another version is installed than the one chosen.
    case other(installed: String, chosen: String, order: Order?, queued: Bool)

    /// Which of the two came out first, by the listing's dates.
    public enum Order: Sendable, Equatable {
        /// The installed version came out before the chosen one.
        case older
        /// The installed version came out after the chosen one.
        case newer
    }

    /// The badge's words: what is installed and what is queued or chosen.
    /// Older or newer is said only when the listing dates both.
    public var text: String {
        switch self {
        case .chosen(let version):
            version
        case .other(let installed, let chosen, let order, queued: true):
            switch order {
            case .older?: "\(installed) → newer \(chosen)"
            case .newer?: "\(installed) → older \(chosen)"
            case nil: "\(installed) → \(chosen)"
            }
        case .other(let installed, let chosen, let order, queued: false):
            switch order {
            case .older?: "\(installed) · \(chosen) is newer"
            case .newer?: "\(installed) · \(chosen) is older"
            case nil: "\(installed) · \(chosen) chosen"
            }
        }
    }
}

extension AppModel {
    /// How `installed`, the GPTK or DXMT version the row of `target` has,
    /// stands beside the one its picker chose: the runner's own, or for a
    /// bottle the one its copies would come from the CrossOver of `page`,
    /// the page showing it. `queued` is whether the row is ticked to
    /// install the chosen one.
    public func installedVersion(
        _ installed: String, in section: PatchSection, of target: URL, on page: URL? = nil, queued: Bool
    ) -> InstalledVersion {
        let runner = runners.first { $0.path == target }
        let source = runners.first { $0.path == page }
        let dated: [(version: String, date: Date?)]
        let chosen: String?
        switch section {
        case .wine, .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            return .chosen(installed)
        case .gptk:
            dated = (gptkVersions.value ?? []).map { ($0.version, $0.published) }
            chosen = runner.map { chosenGPTKVersion(for: $0)?.version } ?? source.flatMap(bottleGPTKVersion(from:))
        case .dxmt:
            dated = (dxmtBuilds.value ?? []).map { ($0.shortName, $0.date) }
            chosen = runner.map { chosenDXMTBuild(for: $0)?.shortName } ?? source.flatMap(bottleDXMTBuildName(from:))
        }
        guard let chosen, chosen != installed else { return .chosen(installed) }
        let installedDate = dated.first { $0.version == installed }?.date
        let chosenDate = dated.first { $0.version == chosen }?.date
        return .other(
            installed: installed, chosen: chosen, order: Self.order(of: installedDate, beside: chosenDate),
            queued: queued)
    }

    /// The words on the GPTK or DXMT badge of the row of `target`: what it
    /// has, read from its own folder, and beside a version Cuvee installed,
    /// how that stands to the one its picker chose.
    public func badgeText(
        of state: ComponentState, in section: PatchSection, of target: URL, on page: URL? = nil, queued: Bool
    ) -> String {
        switch state {
        case .notApplicable, .absent: "Not installed"
        case .stock(let version): version.map { "Shipped \($0)" } ?? "As shipped"
        case .installed(let installed):
            installedVersion(installed, in: section, of: target, on: page, queued: queued).text
        case .unsupported: "Not supported"
        case .present(let version): version.map { "Present: \($0)" } ?? "Present"
        case .unknown: "Not checked"
        }
    }

    /// Older or newer by the two dates; nil when either is missing or they
    /// are equal.
    nonisolated static func order(of installed: Date?, beside chosen: Date?) -> InstalledVersion.Order? {
        guard let installed, let chosen, installed != chosen else { return nil }
        return installed < chosen ? .older : .newer
    }
}
