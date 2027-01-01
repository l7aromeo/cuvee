import SwiftUI

/// A button in an info popover: what it says it does, and what it does.
struct InfoAction {
    let title: String
    let says: String
    let identifier: String
    let run: () -> Void
}

/// An info button's text in its popover: whole where the screen has room for
/// it, else as tall as the screen allows and scrolling. macOS keeps a popover
/// on the screen, but the end of one taller than that lies behind the Dock.
struct InfoPopover: View {
    @Environment(\.dismiss) private var dismiss
    let text: String
    let details: [String]
    /// A button under those facts, for what is needed next to never.
    var action: InfoAction? = nil

    /// The width a text reads well at.
    private static let width: CGFloat = 340
    /// How much taller a popover is than what it shows: macOS draws its arrow
    /// on one side and keeps as much free on the other.
    private static let edges: CGFloat = 26

    var body: some View {
        ViewThatFits(in: .vertical) {
            words
            KeyScrollView { words }
        }
        .frame(maxHeight: Self.room)
    }

    private var words: some View {
        VStack(alignment: .leading, spacing: 10) {
            ForEach(Array(details.enumerated()), id: \.offset) { _, detail in
                Text(detail).foregroundStyle(Palette.ink)
            }
            if let action {
                Text(action.says).foregroundStyle(Palette.ink)
                Button(action.title) {
                    dismiss()
                    action.run()
                }
                .controlSize(.small)
                .accessibilityIdentifier(action.identifier)
            }
            Text(text).foregroundStyle(details.isEmpty ? Palette.ink : Palette.secondaryInk)
        }
        .font(PageType.secondary)
        .lineSpacing(PageType.lineSpacing / 2)
        .fixedSize(horizontal: false, vertical: true)
        // Narrower only beside a scroller that takes room of its own.
        .frame(idealWidth: Self.width, maxWidth: Self.width, alignment: .leading)
        .padding()
    }

    /// The height the text may take on the screen of the window in front,
    /// which is the one its button was pressed in.
    private static var room: CGFloat {
        NSScreen.main.map { $0.visibleFrame.height - edges } ?? .infinity
    }
}

/// A scroll view that the keyboard moves as macOS's own do: the arrows by
/// lines, Page Up, Page Down and Space by pages, Home and End to its ends.
/// SwiftUI's takes no keys by itself. Escape closes what the view is in, as
/// it gets every key first.
private struct KeyScrollView<Content: View>: View {
    @ViewBuilder let content: Content
    @State private var position = ScrollPosition(edge: .top)
    @State private var visible = CGRect.zero
    @FocusState private var takesKeys: Bool
    @Environment(\.dismiss) private var dismiss

    /// Two of the text's lines: what an arrow moves, and what stays in view
    /// from one page to the next.
    private static var step: CGFloat { 36 }

    var body: some View {
        ScrollView { content }
            .scrollPosition($position)
            .onScrollGeometryChange(for: CGRect.self, of: \.visibleRect) { _, now in visible = now }
            .focusable()
            .focusEffectDisabled()
            .focused($takesKeys)
            .onAppear { takesKeys = true }
            .onKeyPress(phases: [.down, .repeat]) { press in
                let page = visible.height - Self.step
                switch press.key {
                case .downArrow: scroll(by: Self.step)
                case .upArrow: scroll(by: -Self.step)
                case .space: scroll(by: press.modifiers.contains(.shift) ? -page : page)
                case .pageDown: scroll(by: page)
                case .pageUp: scroll(by: -page)
                case .home: position.scrollTo(edge: .top)
                case .end: position.scrollTo(edge: .bottom)
                case .escape: dismiss()
                default: return .ignored
                }
                return .handled
            }
    }

    private func scroll(by distance: CGFloat) {
        position.scrollTo(y: visible.minY + distance)
    }
}
