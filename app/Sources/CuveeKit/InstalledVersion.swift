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
    /// How `installed`, the GPTK or DXMT version a row has, stands beside
    /// the one chosen in `section`'s picker. `queued` is whether the row is
    /// ticked to install the chosen one.
    public func installedVersion(_ installed: String, in section: PatchSection, queued: Bool) -> InstalledVersion {
        let dated: [(version: String, date: Date?)]
        let chosen: String?
        switch section {
        case .wine:
            return .chosen(installed)
        case .gptk:
            dated = (gptkVersions.value ?? []).map { ($0.version, $0.published) }
            chosen = chosenGPTKVersion?.version
        case .dxmt:
            dated = (dxmtBuilds.value ?? []).map { ($0.shortName, $0.date) }
            chosen = chosenDXMTBuild?.shortName
        }
        guard let chosen, chosen != installed else { return .chosen(installed) }
        let installedDate = dated.first { $0.version == installed }?.date
        let chosenDate = dated.first { $0.version == chosen }?.date
        return .other(
            installed: installed, chosen: chosen, order: Self.order(of: installedDate, beside: chosenDate),
            queued: queued)
    }

    /// Older or newer by the two dates; nil when either is missing or they
    /// are equal.
    nonisolated static func order(of installed: Date?, beside chosen: Date?) -> InstalledVersion.Order? {
        guard let installed, let chosen, installed != chosen else { return nil }
        return installed < chosen ? .older : .newer
    }
}
