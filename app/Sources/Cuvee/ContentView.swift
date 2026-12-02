import CuveeKit
import SwiftUI

/// The window: runners in the sidebar, one page per runner, and the plan
/// bar across the bottom of the page.
///
/// The sidebar is Cuvee's own column rather than a NavigationSplitView's:
/// the split view can only show or hide its sidebar, and the owner wants it
/// to narrow to a rail of icons. Only the column's width animates; what is
/// inside it keeps its layout.
struct ContentView: View {
    @Bindable var model: AppModel
    @State private var selection: SidebarItem?
    @SceneStorage("sidebarIsRail") private var isSidebarRail = false

    /// How the sidebar narrows and widens.
    private static let sidebarAnimation = Animation.smooth(duration: 0.3)

    var body: some View {
        HStack(spacing: 0) {
            Sidebar(model: model, selection: $selection, isCollapsed: isSidebarRail)
                .frame(width: isSidebarRail ? SidebarMetrics.railWidth : SidebarMetrics.fullWidth, alignment: .leading)
                .clipped()
            PagePanel(model: model) { detail }
        }
        .background { WindowGlass().ignoresSafeArea() }
        // The page and the sidebar's glass run up under the traffic lights:
        // the toolbar has no band or title of its own.
        .toolbarBackgroundVisibility(.hidden, for: .windowToolbar)
        .toolbar(removing: .title)
        .tint(Palette.gold)
        .frame(minWidth: 860, idealWidth: 1040, minHeight: 600, idealHeight: 760)
        .onChange(of: model.runners.map(\.path), initial: true) { _, paths in keepSelection(paths) }
        .toolbar {
            ToolbarItem(placement: .navigation) {
                Button {
                    withAnimation(Self.sidebarAnimation) { isSidebarRail.toggle() }
                } label: {
                    Label(isSidebarRail ? "Widen Sidebar" : "Narrow Sidebar", systemImage: "sidebar.left")
                }
                .keyboardShortcut("s", modifiers: [.control, .command])
                .help(isSidebarRail ? "Show the sidebar in full (⌃⌘S)" : "Narrow the sidebar to icons (⌃⌘S)")
            }
            if model.isSampleData {
                ToolbarItem(placement: .navigation) {
                    Label("Sample data", systemImage: "theatermasks")
                        .labelStyle(.titleAndIcon)
                        .font(.caption)
                        .foregroundStyle(Palette.secondaryInk)
                        .help("Sample data. Nothing on this Mac was checked or will be changed.")
                }
            }
            ToolbarItem {
                Button {
                    Task { await model.refresh() }
                } label: {
                    Label("Check Again", systemImage: "arrow.clockwise")
                }
                .help("Check installs and bottles again")
                .keyboardShortcut("r")
                .disabled(model.run.isRunning || model.detection.isLoading)
            }
        }
        .sheet(
            isPresented: Binding(
                get: { model.isSignInRequested }, set: { if !$0 { model.signInCancelled() } })
        ) {
            AppleSignInSheet { cookies in
                Task { await model.signedIn(with: cookies) }
            } onFrameHost: { host in
                model.noteSignInFrameHost(host)
            } onCancel: {
                model.signInCancelled()
            }
        }
        .sheet(
            isPresented: Binding(
                get: { model.isAskingForGPTKTerms },
                set: { if !$0 { Task { await model.answerGPTKTerms(accepted: false) } } })
        ) {
            GPTKTermsSheet { accepted in
                Task { await model.answerGPTKTerms(accepted: accepted) }
            }
        }
        .alert(
            model.notice ?? "",
            isPresented: Binding(get: { model.notice != nil }, set: { if !$0 { model.notice = nil } })
        ) {
            Button("OK") { model.notice = nil }
        }
    }

    @ViewBuilder private var detail: some View {
        switch selection {
        case .activity:
            ActivityPage(lines: model.log)
        case .runner(let path):
            if let runner = model.runners.first(where: { $0.path == path }) {
                RunnerPage(model: model, runner: runner)
            } else {
                EmptyPage(model: model)
            }
        case nil:
            EmptyPage(model: model)
        }
    }

    /// Shows the first runner until the user picks one, and moves off a
    /// runner that is no longer listed.
    private func keepSelection(_ paths: [URL]) {
        switch selection {
        case .activity:
            return
        case .runner(let path) where paths.contains(path):
            return
        default:
            selection = paths.first.map(SidebarItem.runner)
        }
    }
}

/// The page shown while checking, when checking failed, or when no runner
/// was found.
private struct EmptyPage: View {
    let model: AppModel

    var body: some View {
        VStack(spacing: 14) {
            AppIconImage(size: 72)
            if model.detection.isLoading {
                ProgressView("Checking this Mac…")
            } else if let failure = model.detection.failure {
                Note(text: "Could not check this Mac: \(failure)", symbol: "exclamationmark.octagon.fill", tint: .red)
                Button("Try Again") { Task { await model.refresh() } }
            } else {
                Text("No CrossOver or Yaagl edition found")
                    .font(PageType.title)
                    .tracking(PageType.titleTracking)
                    .foregroundStyle(Palette.ink)
                Text("Cuvee looks for CrossOver in /Applications and for Yaagl editions in ~/Library/Application Support.")
                    .multilineTextAlignment(.center)
                    .foregroundStyle(Palette.secondaryInk)
                Button("Add Runner…") {
                    Task { if let url = await OpenPanel.chooseApp() { await model.addRunner(at: url) } }
                }
                .disabled(model.run.isRunning)
            }
        }
        .padding(40)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Palette.page)
    }
}

/// The page as a rounded panel laid on the glass, running up under the
/// title bar in its own colour; tone alone separates it from the sidebar.
/// The plan bar sits on the glass below it. Content scrolling under the
/// title bar or to the panel's foot fades out rather than ending at a hard
/// edge.
private struct PagePanel<Page: View>: View {
    let model: AppModel
    @ViewBuilder let page: Page

    var body: some View {
        GeometryReader { column in
            // The title bar's height, less the glass above the panel.
            let titleBand = max(0, column.safeAreaInsets.top - PanelMetrics.margin)
            VStack(spacing: 0) {
                page
                    .safeAreaPadding(.top, titleBand)
                    .mask { EdgeFade(top: titleBand) }
                    .modifier(WithoutSystemEdgeEffect())
                    .modifier(OverlayScrollers())
                    .background(Palette.page)
                    .clipShape(.rect(cornerRadius: PanelMetrics.cornerRadius, style: .continuous))
                    .padding([.top, .trailing], PanelMetrics.margin)
                PlanBar(model: model)
            }
            .ignoresSafeArea(.container, edges: .top)
        }
    }
}

/// An opacity ramp over the page: clear under the title bar, opaque below
/// it, with ``length`` of fade there and at the panel's foot. Opacity only:
/// what shows through is the panel's own colour.
private struct EdgeFade: View {
    /// How far content takes to fade out as it reaches an edge.
    static let length: CGFloat = 28

    let top: CGFloat

    var body: some View {
        VStack(spacing: 0) {
            Color.clear.frame(height: max(0, top - Self.length))
            LinearGradient(colors: [.clear, .black], startPoint: .top, endPoint: .bottom)
                .frame(height: min(top, Self.length))
            Color.black
            LinearGradient(colors: [.black, .clear], startPoint: .top, endPoint: .bottom)
                .frame(height: Self.length)
        }
    }
}

/// Turns off the system's own scroll edge effect, where it has one, so the
/// page fades once, by ``EdgeFade``, the same on every macOS.
private struct WithoutSystemEdgeEffect: ViewModifier {
    func body(content: Content) -> some View {
        if #available(macOS 26.0, *) {
            content.scrollEdgeEffectHidden(true, for: .vertical)
        } else {
            content
        }
    }
}

/// The page's scrollers: the system's overlay scrollers, shown only while
/// scrolling and without a track. Where macOS draws legacy scrollers
/// instead ("Show scroll bars: Always", or "Automatic" with a mouse
/// connected), SwiftUI cannot make them overlay, so the page hides them;
/// the fades at its edges show there is more to scroll.
private struct OverlayScrollers: ViewModifier {
    @State private var style = NSScroller.preferredScrollerStyle

    func body(content: Content) -> some View {
        content
            .scrollIndicators(style == .overlay ? .automatic : .hidden)
            .onReceive(NotificationCenter.default.publisher(for: NSScroller.preferredScrollerStyleDidChangeNotification)) { _ in
                style = NSScroller.preferredScrollerStyle
            }
    }
}
