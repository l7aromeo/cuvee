import Foundation

import func CuveeBackend.gptkVersionOrder

/// How the GPTK or DXMT a runner or bottle has stands beside the one the
/// picker chose, for the row's badge.
public enum InstalledVersion: Sendable, Equatable {
    /// The chosen version is the one installed, or nothing is chosen.
    case chosen(String)
    /// Another version is installed than the one chosen.
    case other(installed: String, chosen: String, order: Order?, queued: Bool)

    /// How the installed version stands to the chosen one: GPTK by its
    /// numbers, DXMT by what the listing says of both.
    public enum Order: Sendable, Equatable {
        /// The installed version came out before the chosen one.
        case older
        /// The installed version came out after the chosen one.
        case newer
        /// One is DXMT's release and the other main's build of the commit it
        /// was made from: the same code under two names.
        case sameCode
    }

    /// The badge's words: what is installed and what is queued or chosen.
    /// How the two stand to each other is said only when that is known.
    public var text: String {
        switch self {
        case .chosen(let version):
            version
        case .other(let installed, let chosen, let order, queued: true):
            switch order {
            case .older?: "\(installed) → newer \(chosen)"
            case .newer?: "\(installed) → older \(chosen)"
            case .sameCode?: "\(installed) → \(chosen), same code"
            case nil: "\(installed) → \(chosen)"
            }
        case .other(let installed, let chosen, let order, queued: false):
            switch order {
            case .older?: "\(installed) · \(chosen) is newer"
            case .newer?: "\(installed) · \(chosen) is older"
            case .sameCode?: "\(installed) · same code as \(chosen)"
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
        let chosen: String?
        switch section {
        case .wine, .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            return .chosen(installed)
        case .gptk:
            chosen = runner.map { chosenGPTKVersion(for: $0)?.version } ?? source.flatMap(bottleGPTKVersion(from:))
        case .dxmt:
            chosen = runner.map { chosenDXMTBuild(for: $0)?.shortName } ?? source.flatMap(bottleDXMTBuildName(from:))
        }
        guard let chosen, chosen != installed else { return .chosen(installed) }
        let order =
            section == .gptk
            ? Self.gptkOrder(of: installed, beside: chosen) : dxmtOrder(of: installed, beside: chosen)
        return .other(installed: installed, chosen: chosen, order: order, queued: queued)
    }

    /// How the GPTK `installed` stands to `chosen`, as the engine orders
    /// Apple's listing: by their numbers, so one Apple no longer lists, or
    /// not yet, has its order too.
    private static func gptkOrder(of installed: String, beside chosen: String) -> InstalledVersion.Order? {
        switch gptkVersionOrder(installed: installed, chosen: chosen) {
        case .older?: .older
        case .newer?: .newer
        case nil: nil
        }
    }

    /// How the DXMT build called `installed` stands to the one called
    /// `chosen`: the same code when one commit made both, else by when each
    /// one's code was built. A release whose commit is not known says
    /// nothing beside a build of main: it was published some time after its
    /// code was built, and main may have been built in between.
    private func dxmtOrder(of installed: String, beside chosen: String) -> InstalledVersion.Order? {
        let builds = dxmtBuilds.value ?? []
        let held = builds.first { $0.shortName == installed }
        let wanted = builds.first { $0.shortName == chosen }
        // A build of main goes by its commit, also one no longer listed.
        if (held?.shortCommit ?? installed) == (wanted?.shortCommit ?? chosen) { return .sameCode }
        guard let held, let wanted, held.isRelease == wanted.isRelease || (held.commit != nil && wanted.commit != nil)
        else { return nil }
        return Self.order(of: held.built, beside: wanted.built)
    }

    /// The words on the GPTK or DXMT badge of the row of `target`: what it
    /// has, read from its own folder, and beside a version Cuvee installed,
    /// how that stands to the one its picker chose, unless it still waits
    /// for a choice.
    public func badgeText(
        of state: ComponentState, in section: PatchSection, of target: URL, on page: URL? = nil, queued: Bool
    ) -> String {
        switch state {
        case .notApplicable, .absent: "Not installed"
        case .stock(let version): version.map { "Shipped \($0)" } ?? "As shipped"
        case .installed(let installed):
            if section == .dxmt, let runner = runners.first(where: { $0.path == target }), awaitsDXMTBuild(for: runner)
            {
                installed
            } else {
                installedVersion(installed, in: section, of: target, on: page, queued: queued).text
            }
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
