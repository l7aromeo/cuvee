import CuveeKit
import SwiftUI

/// The window while Cuvee checks its releases at launch: only the wordmark
/// and what the check is doing, with no sidebar or control to reach before
/// an update is installed. The pages show once the check is done.
struct LaunchGate<Content: View>: View {
    let launch: LaunchUpdate
    @ViewBuilder var content: Content

    var body: some View {
        if launch.phase == .done {
            content
        } else {
            VStack(spacing: 14) {
                Text("Cuvee")
                    .font(Wordmark.font)
                    .tracking(Wordmark.tracking)
                    .foregroundStyle(Palette.ink)
                status
            }
            .multilineTextAlignment(.center)
            .frame(width: Self.statusWidth)
            .modifier(BeforeThePages())
        }
    }

    @ViewBuilder private var status: some View {
        switch launch.phase {
        case .checking, .done:
            HStack(spacing: 8) {
                ProgressView().controlSize(.small)
                Text("Checking for updates…")
            }
            .font(PageType.secondary)
            .foregroundStyle(Palette.secondaryInk)
        case .installing(let version, let progress):
            VStack(spacing: 8) {
                if let progress {
                    ProgressView(value: progress)
                } else {
                    ProgressView().progressViewStyle(.linear)
                }
                Text("Updating Cuvee to \(version)…")
                    .font(PageType.secondary)
                    .foregroundStyle(Palette.secondaryInk)
                Text("Cuvee opens again when the update is installed.")
                    .font(PageType.secondary)
                    .foregroundStyle(Palette.secondaryInk)
            }
        }
    }

    /// Wide enough for the progress bar to read as one, narrow enough to
    /// sit as a small block in the middle of the window.
    private static var statusWidth: CGFloat { 280 }
}

/// The window before it shows any page: what is in it stands in the middle,
/// on the glass alone.
struct BeforeThePages: ViewModifier {
    func body(content: Content) -> some View {
        content
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .modifier(WindowSize())
            .background { WindowGlass().ignoresSafeArea() }
            .toolbarBackgroundVisibility(.hidden, for: .windowToolbar)
            .toolbar(removing: .title)
            .tint(Palette.gold)
    }
}
