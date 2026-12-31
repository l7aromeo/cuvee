import CuveeIdentifiers
import CuveeKit
import SwiftUI

/// The window until the user agrees to Cuvee's terms: only the terms and the
/// two answers to them, with no sidebar or control to reach and nothing of
/// the Mac read. The pages show once the user agrees.
struct TermsGate<Content: View>: View {
    let model: AppModel
    @ViewBuilder var content: Content

    var body: some View {
        if model.isAskingForTerms {
            TermsPage(agree: model.agreeToTerms)
        } else {
            content
        }
    }
}

private struct TermsPage: View {
    let agree: () -> Void
    @State private var secondsLeft = CuveeTerms.secondsToRead

    var body: some View {
        VStack(spacing: Self.spacing) {
            VStack(spacing: 10) {
                AppIconImage(size: 56)
                Text(CuveeTerms.title)
                    .font(PageType.title)
                    .tracking(PageType.titleTracking)
                    .foregroundStyle(Palette.ink)
                    .accessibilityAddTraits(.isHeader)
            }
            TermsText()
            HStack(spacing: 12) {
                Spacer()
                Button("Quit Cuvee") { NSApp.terminate(nil) }
                    .keyboardShortcut(.cancelAction)
                Button(action: agree) { agreeLabel }
                    .keyboardShortcut(.defaultAction)
                    .primaryButton()
                    .disabled(secondsLeft > 0)
                    .accessibilityLabel(CuveeTerms.agree(secondsLeft: 0))
                    .accessibilityValue(CuveeTerms.wait(secondsLeft: secondsLeft))
            }
            .controlSize(.large)
        }
        .frame(width: TermsText.width)
        .padding(.vertical, Self.spacing)
        .modifier(BeforeThePages())
        .task {
            while secondsLeft > 0, (try? await Task.sleep(for: .seconds(1))) != nil { secondsLeft -= 1 }
        }
    }

    /// The seconds count down in the button. It keeps the room its longest
    /// words take, so nothing moves as they go.
    private var agreeLabel: some View {
        Text(CuveeTerms.agree(secondsLeft: CuveeTerms.secondsToRead)).hidden()
            .overlay { Text(CuveeTerms.agree(secondsLeft: secondsLeft)) }
            .monospacedDigit()
    }

    /// Room between the title, the text and the answers, and around them.
    /// With it the page fits the window at its smallest.
    private static let spacing: CGFloat = 16
}

/// What the user agrees to, as the first start shows it and the Help menu
/// again.
struct TermsText: View {
    @State private var showsLibraryTerms = false

    /// Wide enough for a point's text to read in two lines.
    static let width: CGFloat = 560

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            VStack(alignment: .leading, spacing: 0) {
                ForEach(CuveeTerms.points) { point in
                    if point != CuveeTerms.points.first { RowSeparator() }
                    row(point)
                }
            }
            .background(Palette.card, in: .rect(cornerRadius: PanelMetrics.cornerRadius, style: .continuous))
            Text(CuveeTerms.independence)
                .font(PageType.secondary)
                .foregroundStyle(Palette.secondaryInk)
                .fixedSize(horizontal: false, vertical: true)
                .padding(.horizontal, RowSeparator.inset)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(AccessibilityID.terms)
        .sheet(isPresented: $showsLibraryTerms) { LibraryTermsSheet() }
    }

    private func row(_ point: CuveeTerms.Point) -> some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            Image(systemName: point.symbol)
                .font(PageType.body)
                .foregroundStyle(Palette.goldInk)
                .frame(width: Self.symbolWidth)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 3) {
                Text(point.title)
                    .font(PageType.body.weight(.semibold))
                    .foregroundStyle(Palette.ink)
                Text(point.text)
                    .font(PageType.secondary)
                    .foregroundStyle(Palette.secondaryInk)
                    .fixedSize(horizontal: false, vertical: true)
                if point == CuveeTerms.library {
                    Button("Read its terms") { showsLibraryTerms = true }
                        .buttonStyle(.link)
                        .font(PageType.secondary)
                }
            }
        }
        .padding(.horizontal, RowSeparator.inset)
        .padding(.vertical, 10)
        .frame(maxWidth: .infinity, alignment: .leading)
    }

    /// The symbols' column: their widths differ, the texts line up.
    private static let symbolWidth: CGFloat = 22
}

/// The library's own terms, to read before agreeing to them.
private struct LibraryTermsSheet: View {
    @Environment(\.dismiss) private var dismiss

    /// Tall enough to read a page of the text at once.
    private static let textHeight: CGFloat = 340

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(CuveeTerms.libraryTitle).font(.headline)
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    ForEach(CuveeTerms.libraryTerms, id: \.self) { Text($0) }
                }
                .textSelection(.enabled)
                .padding(12)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .frame(height: Self.textHeight)
            .background(Color(nsColor: .textBackgroundColor), in: .rect(cornerRadius: 6))
            HStack {
                Spacer()
                Button("Done") { dismiss() }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: TermsText.width)
    }
}

/// The terms again, in a window of their own: a sheet could not open over
/// one the pages show.
struct TermsWindow: Scene {
    static let id = "terms"

    var body: some Scene {
        Window(CuveeTerms.windowTitle, id: Self.id) {
            TermsText()
                .frame(width: TermsText.width)
                .padding(20)
                .background(Palette.page)
        }
        .windowResizability(.contentSize)
        // Opened from the Help menu alone, never by itself at a launch.
        .restorationBehavior(.disabled)
        .commandsRemoved()
    }
}

/// The Help menu. Cuvee has no help book, for which macOS's own item only
/// says that help isn't available.
struct HelpCommands: Commands {
    let model: AppModel
    @Environment(\.openWindow) private var openWindow

    var body: some Commands {
        CommandGroup(replacing: .help) {
            Link("Cuvee Help", destination: AppIdentity.help)
            Link("Report a Problem", destination: AppIdentity.problems)
            Divider()
            Button(CuveeTerms.windowTitle) { openWindow(id: TermsWindow.id) }
                // The window itself shows them then.
                .disabled(model.isAskingForTerms)
        }
    }
}
