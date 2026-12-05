import Foundation

/// A pane of System Settings Cuvee sends the user to, for a permission no
/// app can ask for itself.
public enum SettingsPane: Sendable, Equatable {
    /// Privacy & Security › App Management, which lets an app change other
    /// apps' bundles.
    case appManagement

    /// The link that opens the pane. `com.apple.preference.security` is the
    /// Privacy & Security extension's legacy identifier, and
    /// `Privacy_AppBundles` the anchor its TCCServiceList.plist gives the
    /// App Management list (`kTCCServiceSystemPolicyAppBundles`), as macOS
    /// 27.2 ships them.
    public var url: URL {
        switch self {
        case .appManagement:
            URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_AppBundles")!
        }
    }
}

/// Opens a pane of System Settings. The app passes one that asks macOS to;
/// tests and the sample data pass their own.
public protocol SettingsOpener: Sendable {
    @MainActor func open(_ pane: SettingsPane)
}

/// Opens nothing, for tests that do not look.
public struct NoSettings: SettingsOpener {
    public init() {}
    @MainActor public func open(_ pane: SettingsPane) {}
}

/// A sample whose macOS can grant Cuvee App Management.
protocol GrantsAppManagement: Sendable {
    /// The user turned on App Management for Cuvee.
    func grantAppManagement() async
}

extension SampleWorld: GrantsAppManagement {}

/// The sample data's System Settings: opening App Management's pane stands
/// for the user turning Cuvee on there, so the sample shows what follows.
struct SampleSettings: SettingsOpener {
    let engine: any GrantsAppManagement

    @MainActor func open(_ pane: SettingsPane) {
        switch pane {
        case .appManagement: Task { await engine.grantAppManagement() }
        }
    }
}
