import AppKit
import SwiftUI

/// A scroller that draws its knob and no track behind it, so under legacy
/// scrollers (a mouse connected, or "Show scroll bars: Always") the knob
/// floats over the page as Finder's does. Overlay scrollers look as the
/// system draws them.
final class TrackFreeScroller: NSScroller {
    /// AppKit gives a scroller subclass that draws itself legacy scrollers
    /// only, unless it says it can be an overlay scroller; this one only
    /// leaves the track out, so it can.
    override class var isCompatibleWithOverlayScrollers: Bool { true }

    override func drawKnobSlot(in slotRect: NSRect, highlight flag: Bool) {}
}

extension View {
    /// Gives the scroll view this content sits in a ``TrackFreeScroller``.
    /// Apply it to a ScrollView's content, which is inside the AppKit
    /// scroll view, not to the ScrollView itself.
    func trackFreeScroller() -> some View {
        background(TrackFreeScrollerInstaller())
    }
}

/// An empty view inside a scroll view's content that puts a
/// ``TrackFreeScroller`` on that scroll view. SwiftUI may rebuild the scroll
/// view or AppKit replace its scroller, so it does so again whenever it
/// updates, moves to a window, or the system's scroller style changes; when
/// the scroller is already one, nothing happens. Without a scroll view
/// around it the system's own scroller stays.
private struct TrackFreeScrollerInstaller: NSViewRepresentable {
    func makeNSView(context: Context) -> InstallerView { InstallerView() }

    func updateNSView(_ view: InstallerView, context: Context) { view.install() }

    final class InstallerView: NSView {
        override init(frame: NSRect) {
            super.init(frame: frame)
            // Selector observers are removed when the view goes away.
            NotificationCenter.default.addObserver(
                self, selector: #selector(styleChanged),
                name: NSScroller.preferredScrollerStyleDidChangeNotification, object: nil)
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { nil }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            install()
        }

        @objc private func styleChanged() { install() }

        func install() {
            guard let scrollView = enclosingScrollView, !(scrollView.verticalScroller is TrackFreeScroller) else {
                return
            }
            scrollView.verticalScroller = TrackFreeScroller()
        }
    }
}
