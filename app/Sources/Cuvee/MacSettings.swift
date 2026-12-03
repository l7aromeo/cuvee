import AppKit
import CuveeKit

/// Opens a pane of System Settings through Launch Services.
struct MacSettings: SettingsOpener {
    @MainActor func open(_ pane: SettingsPane) {
        NSWorkspace.shared.open(pane.url)
    }
}
