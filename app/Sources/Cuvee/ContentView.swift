import AppKit
import CuveeKit
import SwiftUI

/// The window's sizes, in points.
enum WindowMetrics {
    /// The smallest width the sidebar and a runner's page fit in.
    static let minWidth: CGFloat = 860
    /// The least height the window asks for. The content's own height sets
    /// the real minimum where it is taller: about 652 points on a runner's
    /// page.
    static let minHeight: CGFloat = 600
    /// The size the window opens at with no saved frame: a first launch,
    /// and every sample-mode launch. 860 points tall fits a current
    /// MacBook's usable height with the Dock shown, and shows a runner's
    /// "What games are told" with most of its Components.
    static let defaultWidth: CGFloat = 1040
    static let defaultHeight: CGFloat = 860

    /// The size the window opens at with no saved frame: the default, or
    /// the minimum when a sample run asks for it. The content may make the
    /// window taller than `minHeight`.
    static func opening(atMinimum: Bool) -> CGSize {
        atMinimum ? CGSize(width: minWidth, height: minHeight) : CGSize(width: defaultWidth, height: defaultHeight)
    }
}

/// The window's minimum size, the same whether it shows the launch gate or
/// the pages, so it does not jump when the pages appear. The size it opens
/// at is the scene's default size.
struct WindowSize: ViewModifier {
    func body(content: Content) -> some View {
        content.frame(minWidth: WindowMetrics.minWidth, minHeight: WindowMetrics.minHeight)
    }
}

/// The window: runners in the sidebar, one page per runner, and the plan
/// bar across the bottom of the page.
///
/// The sidebar is Cuvee's own column rather than a NavigationSplitView's:
/// the split view can only show or hide its sidebar, and this one narrows to
/// a rail of icons, so that every runner stays one click away. Only the
/// column's width animates; what is inside it keeps its layout.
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
        .modifier(WindowGlassBackground())
        // The page and the sidebar's glass run up under the traffic lights:
        // the toolbar has no band or title of its own. Its background is
        // clear rather than hidden: hidden, the title bar hands its clicks
        // to the page under it, and a double-click there no longer does
        // what Desktop & Dock says.
        .toolbarBackground(Color.clear, for: .windowToolbar)
        .toolbarBackgroundVisibility(.visible, for: .windowToolbar)
        // In full screen too the toolbar stays, on the glass.
        .windowToolbarFullScreenVisibility(.visible)
        .toolbar(removing: .title)
        .tint(Palette.gold)
        .modifier(WindowSize())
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
                    Task { await model.checkAgain() }
                } label: {
                    Label("Check Again", systemImage: "arrow.clockwise")
                }
                .help("Check installs and bottles again")
                .keyboardShortcut("r")
                .disabled(!model.canCheckAgain)
            }
        }
        .sheet(
            isPresented: Binding(
                get: { model.isSignInRequested }, set: { if !$0 { model.signInCancelled() } })
        ) {
            AppleSignInSheet(
                onSignedIn: { cookies in Task { await model.signedIn(with: cookies) } },
                onFrameHost: { host in model.noteSignInFrameHost(host) },
                onCancel: { model.signInCancelled() },
                failsToLoad: LaunchArguments.current.signInUnreachable)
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
        .sheet(item: Binding(get: { model.gptkLicenceQuestion.map(LicenceSheetItem.init) }, set: { _ in })) {
            item in
            GPTKLicenceSheet(question: item.question) { agreed in
                Task { await model.answerGPTKLicence(agreed: agreed, to: item.question) }
            }
            // A sheet closed without an answer leaves its build out; one
            // already answered is ignored.
            .onDisappear { Task { await model.answerGPTKLicence(agreed: false, to: item.question) } }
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
            ActivityPage(model: model)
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
                Button("Try Again") { Task { await model.checkAgain() } }
            } else {
                Text("No CrossOver or Yaagl edition found")
                    .font(PageType.title)
                    .tracking(PageType.titleTracking)
                    .foregroundStyle(Palette.ink)
                if let searched = model.searchedPlaces {
                    Text(searched)
                        .multilineTextAlignment(.center)
                        .foregroundStyle(Palette.secondaryInk)
                }
                Button("Add Runner…") {
                    Task {
                        if let url = await OpenPanel.chooseApp(in: model.panelFolder(.crossOver)) {
                            await model.addRunner(at: url)
                        }
                    }
                }
                .disabled(model.run.isRunning)
            }
            if let note = model.leftoverNote(for: model.strayLeftovers) {
                // No runner's page is there to list them.
                LeftoverWarning(model: model, processes: model.strayLeftovers, text: note)
                    .frame(maxWidth: 520)
                    .padding(.top, 10)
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
/// title bar or to the page's foot fades out rather than ending at a hard
/// edge.
private struct PagePanel<Page: View>: View {
    let model: AppModel
    @ViewBuilder let page: Page
    /// The height of what the page lays at the panel's foot, such as a
    /// runner's notes; zero when there is nothing.
    @State private var footHeight: CGFloat = 0

    var body: some View {
        GeometryReader { column in
            // The title bar's height, less the glass above the panel.
            let titleBand = max(0, column.safeAreaInsets.top - PanelMetrics.margin)
            VStack(spacing: 0) {
                page
                    .safeAreaPadding(.top, titleBand)
                    .mask { EdgeFade(top: titleBand) }
                    // The page ends where its foot begins, so its content
                    // fades out above the foot and nothing of the page,
                    // its scroll view included, lies under it: a click or
                    // VoiceOver's pointer there finds the foot.
                    .padding(.bottom, footHeight)
                    // Laid in that room, past the page's fade.
                    .overlayPreferenceValue(PageFootKey.self, alignment: .bottom) { foot in
                        VStack(spacing: 0) { foot?.view }
                            .onGeometryChange(for: CGFloat.self) {
                                $0.size.height
                            } action: {
                                footHeight = $0
                            }
                    }
                    .modifier(WithoutSystemEdgeEffect())
                    .background(Palette.page)
                    .clipShape(.rect(cornerRadius: PanelMetrics.cornerRadius, style: .continuous))
                    .padding([.top, .trailing], PanelMetrics.margin)
                PlanBar(model: model)
            }
            .ignoresSafeArea(.container, edges: .top)
        }
    }
}

/// What a page lays at the panel's foot, below its scrolling content, such
/// as a runner's notes. The panel ends the page above it.
struct PageFoot {
    let view: AnyView

    init(_ view: some View) {
        self.view = AnyView(view)
    }
}

/// Carries a page's ``PageFoot`` up to the panel.
struct PageFootKey: PreferenceKey {
    static var defaultValue: PageFoot? { nil }

    static func reduce(value: inout PageFoot?, nextValue: () -> PageFoot?) {
        value = nextValue() ?? value
    }
}

/// An opacity ramp over the page: clear under the title bar, opaque below
/// it, with ``length`` of fade there and at the page's foot. Opacity only:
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

/// The glass behind the sidebar and the plan bar. In full screen it is the
/// window's container background, the one background the system lays
/// under the toolbar there too, so the toolbar sits on the glass rather
/// than a grey bar. Windowed it is a plain background: as the container
/// background, the title bar over the page stops answering a double-click.
private struct WindowGlassBackground: ViewModifier {
    @State private var isFullScreen = false

    func body(content: Content) -> some View {
        content
            .background {
                if !isFullScreen { WindowGlass().ignoresSafeArea() }
            }
            .containerBackground(for: .window) {
                if isFullScreen { WindowGlass() }
            }
            .background { FullScreenObserver(isFullScreen: $isFullScreen) }
    }
}

/// Says whether the window holding it is in full screen, when it joins the
/// window and each time the window enters or leaves full screen.
private struct FullScreenObserver: NSViewRepresentable {
    @Binding var isFullScreen: Bool

    func makeNSView(context: Context) -> ObserverView { ObserverView() }

    func updateNSView(_ view: ObserverView, context: Context) {
        view.onChange = { isFullScreen = $0 }
    }

    final class ObserverView: NSView {
        var onChange: (Bool) -> Void = { _ in }
        private var observers: [NSObjectProtocol] = []

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            observers.forEach(NotificationCenter.default.removeObserver)
            observers = []
            guard let window else { return }
            report(window)
            for name in [NSWindow.didEnterFullScreenNotification, NSWindow.didExitFullScreenNotification] {
                observers.append(
                    NotificationCenter.default.addObserver(forName: name, object: window, queue: .main) {
                        [weak self, weak window] _ in
                        MainActor.assumeIsolated {
                            if let window { self?.report(window) }
                        }
                    })
            }
        }

        /// Reports after the current update: SwiftUI state does not change
        /// while a view is being laid out.
        private func report(_ window: NSWindow) {
            let isFullScreen = window.styleMask.contains(.fullScreen)
            Task { @MainActor in self.onChange(isFullScreen) }
        }
    }
}
