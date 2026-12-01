import CuveeKit
import SwiftUI
import WebKit

/// Apple's own sign-in page in a sheet. The user types the Apple ID,
/// password and two-factor code into Apple's page; Cuvee reads none of it.
/// Once the page lands on the downloads page, the sheet hands over the
/// cookies Apple set and closes.
///
/// The web view uses a store that lives in memory only, so WebKit writes no
/// cookies to disk: the session is kept only where the model puts it.
struct AppleSignInSheet: View {
    let onSignedIn: ([SessionCookie]) -> Void
    let onFrameHost: (String) -> Void
    let onCancel: () -> Void

    @State private var host: String?
    @State private var isLoading = true
    @State private var isSecure = true
    /// False until the page has drawn something: WebKit reports the page
    /// loaded seconds before Apple's form appears.
    @State private var isPageShown = false

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Image(systemName: isSecure ? "lock.fill" : "lock.open.fill")
                    .foregroundStyle(isSecure ? Color.secondary : Color.red)
                    .accessibilityLabel(isSecure ? "Secure connection" : "Not secure")
                Text(host ?? "apple.com")
                    .font(.callout.monospaced())
                    .accessibilityLabel("Page address: \(host ?? "loading")")
                if isLoading, isPageShown { ProgressView().controlSize(.small) }
                Spacer()
                Button("Cancel", role: .cancel, action: onCancel)
                    .keyboardShortcut(.cancelAction)
            }
            .padding(10)
            Divider()
            ZStack {
                SignInWebView(
                    onSignedIn: onSignedIn,
                    onFrameHost: onFrameHost,
                    onPageChange: { url, loading in
                        host = url?.host()
                        isSecure = url?.scheme == "https"
                        isLoading = loading
                    },
                    onPageShown: { isPageShown = $0 })
                if !isPageShown {
                    ProgressView("Loading Apple's sign-in page…")
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .background(.background)
                        .accessibilityAddTraits(.updatesFrequently)
                }
            }
            Divider()
            Label(
                "This is Apple's page. Your password goes only to Apple; Cuvee keeps only the sign-in cookies, in your Keychain.",
                systemImage: "hand.raised.fill"
            )
            .font(.caption)
            .foregroundStyle(.secondary)
            .padding(10)
        }
        .frame(width: 560, height: 620)
    }
}

private struct SignInWebView: NSViewRepresentable {
    let onSignedIn: ([SessionCookie]) -> Void
    let onFrameHost: (String) -> Void
    let onPageChange: (URL?, Bool) -> Void
    let onPageShown: (Bool) -> Void

    func makeCoordinator() -> Coordinator {
        Coordinator(
            onSignedIn: onSignedIn, onFrameHost: onFrameHost, onPageChange: onPageChange, onPageShown: onPageShown)
    }

    func makeNSView(context: Context) -> WKWebView {
        let configuration = WKWebViewConfiguration()
        configuration.websiteDataStore = .nonPersistent()
        let webView = WKWebView(frame: .zero, configuration: configuration)
        webView.navigationDelegate = context.coordinator
        webView.uiDelegate = context.coordinator
        webView.load(URLRequest(url: AppleSession.signInURL))
        return webView
    }

    func updateNSView(_ webView: WKWebView, context: Context) {}

    @MainActor
    final class Coordinator: NSObject, WKNavigationDelegate, WKUIDelegate {
        private let onSignedIn: ([SessionCookie]) -> Void
        private let onFrameHost: (String) -> Void
        private let onPageChange: (URL?, Bool) -> Void
        private let onPageShown: (Bool) -> Void
        private var isDone = false
        private var paintWatch: Task<Void, Never>?

        /// How often the page's snapshot is checked while it is still blank.
        static let paintPollInterval = Duration.milliseconds(250)
        /// After this long the page is shown as it is, drawn or not, so a
        /// page that never draws cannot hide behind the spinner for ever.
        static let paintTimeout = Duration.seconds(30)

        init(
            onSignedIn: @escaping ([SessionCookie]) -> Void, onFrameHost: @escaping (String) -> Void,
            onPageChange: @escaping (URL?, Bool) -> Void, onPageShown: @escaping (Bool) -> Void
        ) {
            self.onSignedIn = onSignedIn
            self.onFrameHost = onFrameHost
            self.onPageChange = onPageChange
            self.onPageShown = onPageShown
        }

        func webView(_ webView: WKWebView, didStartProvisionalNavigation navigation: WKNavigation!) {
            onPageChange(webView.url, true)
        }

        func webView(_ webView: WKWebView, didCommit navigation: WKNavigation!) {
            onPageChange(webView.url, true)
            watchPaint(of: webView)
        }

        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            onPageChange(webView.url, false)
            Task { await checkSignedIn(webView) }
        }

        func webView(_ webView: WKWebView, didFail navigation: WKNavigation!, withError error: any Error) {
            onPageChange(webView.url, false)
            stopWatching(showPage: true)
        }

        func webView(
            _ webView: WKWebView, didFailProvisionalNavigation navigation: WKNavigation!, withError error: any Error
        ) {
            onPageChange(webView.url, false)
            stopWatching(showPage: true)
        }

        /// Until a new page has drawn, the spinner covers it. Checked on
        /// WebKit's snapshot of the view, so nothing runs inside Apple's page.
        private func watchPaint(of webView: WKWebView) {
            paintWatch?.cancel()
            onPageShown(false)
            paintWatch = Task { [weak self, weak webView] in
                let started = ContinuousClock.now
                while !Task.isCancelled {
                    if ContinuousClock.now - started >= Self.paintTimeout { break }
                    try? await Task.sleep(for: Self.paintPollInterval)
                    guard let webView, !Task.isCancelled else { return }
                    if let snapshot = try? await webView.takeSnapshot(configuration: nil),
                        let image = snapshot.cgImage(forProposedRect: nil, context: nil, hints: nil),
                        PagePaint.hasContent(image)
                    {
                        break
                    }
                }
                guard !Task.isCancelled else { return }
                self?.onPageShown(true)
            }
        }

        private func stopWatching(showPage: Bool) {
            paintWatch?.cancel()
            paintWatch = nil
            if showPage { onPageShown(true) }
        }

        /// The main frame shows only https pages on apple.com and its
        /// subdomains, so the sheet's claim that this is Apple's page holds.
        /// Frames inside the page are left to Apple's own sign-in widget; the
        /// host of each is logged, so a real sign-in shows which they are.
        func webView(
            _ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction,
            decisionHandler: @escaping @MainActor (WKNavigationActionPolicy) -> Void
        ) {
            let isMainFrame = navigationAction.targetFrame?.isMainFrame ?? true
            guard isMainFrame else {
                if let host = navigationAction.request.url?.host() { onFrameHost(host) }
                return decisionHandler(.allow)
            }
            decisionHandler(AppleSession.allowsNavigation(to: navigationAction.request.url) ? .allow : .cancel)
        }

        /// Pages that open a new window (help links on the sign-in page) open
        /// in the same view instead, so nothing escapes the sheet and the
        /// navigation rule above still applies.
        func webView(
            _ webView: WKWebView, createWebViewWith configuration: WKWebViewConfiguration,
            for navigationAction: WKNavigationAction, windowFeatures: WKWindowFeatures
        ) -> WKWebView? {
            webView.load(navigationAction.request)
            return nil
        }

        private func checkSignedIn(_ webView: WKWebView) async {
            guard !isDone else { return }
            let cookies = await webView.configuration.websiteDataStore.httpCookieStore.allCookies()
                .map(SessionCookie.init)
            guard AppleSession.looksSignedIn(at: webView.url, cookies: cookies) else { return }
            isDone = true
            stopWatching(showPage: false)
            onSignedIn(cookies)
        }
    }
}

extension SessionCookie {
    init(_ cookie: HTTPCookie) {
        self.init(
            name: cookie.name,
            value: cookie.value,
            domain: cookie.domain,
            path: cookie.path,
            expires: cookie.expiresDate,
            secure: cookie.isSecure,
            httpOnly: cookie.isHTTPOnly
        )
    }
}
