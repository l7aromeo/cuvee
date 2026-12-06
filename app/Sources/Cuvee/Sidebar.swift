import AppKit
import CuveeKit
import SwiftUI

/// What the page beside the sidebar shows.
enum SidebarItem: Hashable {
    case runner(URL)
    case activity
}

/// The sidebar's two widths. Its content is always laid out at the full
/// width and clipped, so narrowing it to the rail moves nothing inside it:
/// the icons stay put and the labels fade.
enum SidebarMetrics {
    /// The full sidebar: wide enough for a runner's name and card line.
    static let fullWidth: CGFloat = 250
    /// The rail: one column of icons, wide enough for an icon and its
    /// status dot with the highlight around them.
    static let railWidth: CGFloat = 64
    /// The size of a row's icon.
    static let iconSize: CGFloat = 24
    /// Space between a row's highlight and the sidebar's edges.
    static let highlightInset: CGFloat = 8
}

/// The sidebar: Cuvee's icon and wordmark, one row per runner, adding a
/// runner, Activity, and the Apple account. It narrows to a rail of icons
/// and widens back; its glass is the system's behind-window material under
/// Cuvee's tint.
struct Sidebar: View {
    @Bindable var model: AppModel
    @Binding var selection: SidebarItem?
    let isCollapsed: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            brand
            ScrollView {
                VStack(alignment: .leading, spacing: 2) {
                    heading("Runners")
                    ForEach(model.runners) { runner in
                        SidebarButton(
                            title: runner.name, subtitle: model.subtitle(of: runner),
                            isSelected: selection == .runner(runner.path), isCollapsed: isCollapsed,
                            status: model.statusLabel(of: runner)
                        ) {
                            selection = .runner(runner.path)
                        } icon: {
                            RunnerIcon(runner: runner)
                                .overlay(alignment: .bottomTrailing) {
                                    StatusDot(status: model.status(of: runner)).offset(x: 3, y: 3)
                                }
                        }
                    }
                    if model.detection.value != nil {
                        ForEach(missingKinds, id: \.self) { kind in missingRow(kind) }
                    }
                    AddRunnerMenu(model: model, isCollapsed: isCollapsed)
                    Spacer().frame(height: 14)
                    SidebarButton(
                        title: "Activity", subtitle: nil, isSelected: selection == .activity, isCollapsed: isCollapsed
                    ) {
                        selection = .activity
                    } icon: {
                        Image(systemName: "clock.arrow.circlepath")
                            .font(.system(size: 16))
                            .foregroundStyle(Palette.secondaryInk)
                    }
                }
                .padding(.vertical, 6)
                .trackFreeScroller()
            }
            .scrollIndicators(isCollapsed ? .hidden : .automatic)
            AccountFooter(model: model, isCollapsed: isCollapsed)
        }
        .frame(width: SidebarMetrics.fullWidth, alignment: .leading)
        .frame(maxHeight: .infinity, alignment: .top)
        .accessibilityElement(children: .contain)
        .accessibilityLabel("Sidebar")
    }

    private var brand: some View {
        HStack(spacing: 0) {
            AppIconImage(size: 30)
                .frame(width: SidebarMetrics.railWidth)
            Text("Cuvee")
                .font(Wordmark.font)
                .tracking(Wordmark.tracking)
                .foregroundStyle(Palette.ink)
                .opacity(isCollapsed ? 0 : 1)
            Spacer()
        }
        .padding(.top, 4)
        .padding(.bottom, 10)
        .accessibilityElement(children: .ignore)
        .accessibilityLabel("Cuvee")
    }

    private func heading(_ text: String) -> some View {
        Text(text)
            .font(.caption.weight(.semibold))
            .foregroundStyle(Palette.secondaryInk)
            .padding(.leading, SidebarMetrics.highlightInset + 8)
            .padding(.bottom, 2)
            .opacity(isCollapsed ? 0 : 1)
            .accessibilityAddTraits(.isHeader)
    }

    private func missingRow(_ kind: RunnerKind) -> some View {
        HStack(alignment: .top, spacing: 0) {
            Image(systemName: "magnifyingglass")
                .font(.system(size: 14))
                .frame(width: SidebarMetrics.railWidth, height: SidebarMetrics.iconSize)
            VStack(alignment: .leading, spacing: 2) {
                Text(missingTitle(kind)).font(.callout)
                Text(searchedLine(kind))
                    .font(.caption)
                    .fixedSize(horizontal: false, vertical: true)
            }
            .padding(.trailing, 12)
            .opacity(isCollapsed ? 0 : 1)
        }
        .foregroundStyle(Palette.secondaryInk)
        .padding(.vertical, 4)
        .help("\(missingTitle(kind)). \(searchedLine(kind))")
        .accessibilityElement(children: .combine)
    }

    private var missingKinds: [RunnerKind] {
        RunnerKind.allCases.filter { kind in !model.runners.contains { $0.kind == kind } }
    }

    private func missingTitle(_ kind: RunnerKind) -> String {
        switch kind {
        case .crossover: "No CrossOver found"
        case .yaagl: "No Yaagl edition found"
        }
    }

    /// Where the engine looked, and the way to add one from elsewhere.
    private func searchedLine(_ kind: RunnerKind) -> String {
        let addOne = "Use + to add one from elsewhere."
        return model.searchedPlace(kind).map { "\($0). \(addOne)" } ?? addOne
    }
}

/// One selectable row: an icon on the rail's centre line, a title and
/// subtitle that fade when the sidebar narrows, and a highlight as wide as
/// the sidebar is.
private struct SidebarButton<Icon: View>: View {
    let title: String
    let subtitle: String?
    let isSelected: Bool
    let isCollapsed: Bool
    var status: String? = nil
    let action: () -> Void
    @ViewBuilder var icon: Icon

    var body: some View {
        Button(action: action) {
            HStack(spacing: 0) {
                icon
                    .frame(width: SidebarMetrics.iconSize, height: SidebarMetrics.iconSize)
                    .frame(width: SidebarMetrics.railWidth)
                VStack(alignment: .leading, spacing: 1) {
                    Text(title).lineLimit(1).foregroundStyle(Palette.ink)
                    if let subtitle {
                        Text(subtitle).font(.caption).foregroundStyle(Palette.secondaryInk).lineLimit(1)
                    }
                }
                .opacity(isCollapsed ? 0 : 1)
                Spacer(minLength: 8)
            }
            .padding(.vertical, 5)
            .contentShape(.rect)
        }
        .buttonStyle(.plain)
        .background(alignment: .leading) {
            RoundedRectangle(cornerRadius: 8)
                .fill(isSelected ? Palette.gold.opacity(0.18) : .clear)
                .frame(
                    width: (isCollapsed ? SidebarMetrics.railWidth : SidebarMetrics.fullWidth)
                        - 2 * SidebarMetrics.highlightInset
                )
                .padding(.leading, SidebarMetrics.highlightInset)
        }
        .help([title, status].compactMap { $0 }.joined(separator: ": "))
        // The button stays the element, so its press action reaches
        // VoiceOver; only its words are replaced.
        .accessibilityLabel(title)
        .accessibilityValue([status, subtitle].compactMap { $0 }.joined(separator: ", "))
        .accessibilityAddTraits(isSelected ? [.isButton, .isSelected] : .isButton)
    }
}

/// A runner's own icon where it is an app bundle; a symbol otherwise.
struct RunnerIcon: View {
    let runner: Runner

    var body: some View {
        if runner.path.pathExtension == "app" {
            Image(nsImage: NSWorkspace.shared.icon(forFile: runner.path.path(percentEncoded: false)))
                .resizable()
                .accessibilityHidden(true)
        } else {
            Image(systemName: "gamecontroller")
                .font(.system(size: 15))
                .foregroundStyle(Palette.secondaryInk)
                .accessibilityHidden(true)
        }
    }
}

/// The dot on a runner's icon: gold queued, green consistent, grey
/// untouched, orange needs attention.
struct StatusDot: View {
    let status: RunnerStatus

    var body: some View {
        Circle()
            .fill(color)
            .frame(width: 9, height: 9)
            .overlay(Circle().strokeBorder(Palette.glassTint, lineWidth: 1.5))
            .accessibilityHidden(true)
    }

    private var color: Color {
        switch status {
        case .queued: Palette.gold
        case .consistent: .green
        case .untouched: Color(nsColor: .systemGray)
        case .needsAttention: .orange
        }
    }

}

/// The + row: adds a runner Cuvee did not find, by kind. Cuvee finds
/// CrossOver in Applications and every Yaagl edition in Application Support
/// on its own; this is for one that lives elsewhere.
private struct AddRunnerMenu: View {
    let model: AppModel
    let isCollapsed: Bool

    var body: some View {
        Menu {
            Section("Add a runner Cuvee did not find") {
                Button("CrossOver App…") {
                    Task {
                        if let url = await OpenPanel.chooseApp(in: model.panelFolder(.crossOver)) {
                            await model.addRunner(at: url)
                        }
                    }
                }
                Button("Yaagl Edition…") {
                    Task {
                        if let url = await OpenPanel.chooseYaaglEdition(in: model.panelFolder(.yaaglEdition)) {
                            await model.addRunner(at: url)
                        }
                    }
                }
            }
        } label: {
            HStack(spacing: 0) {
                Image(systemName: "plus")
                    .font(.system(size: 14))
                    .frame(width: SidebarMetrics.railWidth, height: SidebarMetrics.iconSize)
                Text("Add runner").opacity(isCollapsed ? 0 : 1)
                Spacer(minLength: 8)
            }
            .foregroundStyle(Palette.secondaryInk)
            .padding(.vertical, 5)
            .contentShape(.rect)
        }
        .menuStyle(.button)
        .buttonStyle(.plain)
        .menuIndicator(.hidden)
        .disabled(model.run.isRunning)
        .help(
            "Add a runner Cuvee did not find. It finds CrossOver in Applications and every Yaagl edition in "
                + "Application Support on its own; add one only if it lives somewhere else."
        )
        .accessibilityLabel("Add Runner")
    }
}

/// The Apple Developer account, for GPTK downloads, and the version line.
/// On the rail only its icon shows, and it opens the same actions.
private struct AccountFooter: View {
    let model: AppModel
    let isCollapsed: Bool

    /// The account's state for help and VoiceOver, which say something
    /// even during a quick read.
    private var status: String { model.accountStatus ?? "Checking" }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 0) {
                Menu {
                    if model.appleSession == nil {
                        Button("Sign In to Apple Developer…") { model.requestSignIn() }
                            .disabled(model.unavailableReason(.gptk) != nil)
                    } else {
                        Button("Sign Out of Apple Developer") { model.signOut() }
                    }
                } label: {
                    Image(
                        systemName: model.appleSession == nil
                            ? "person.crop.circle" : "person.crop.circle.badge.checkmark"
                    )
                    .font(.system(size: 17))
                    .foregroundStyle(model.appleSession == nil ? Palette.secondaryInk : Palette.goldInk)
                    .frame(width: SidebarMetrics.railWidth, height: SidebarMetrics.iconSize)
                    .contentShape(.rect)
                }
                .menuStyle(.button)
                .buttonStyle(.plain)
                .menuIndicator(.hidden)
                .disabled(model.run.isRunning || model.sessionCheck != .done)
                .help("Apple Developer: \(status.lowercased())")
                .accessibilityLabel("Apple Developer account")
                .accessibilityValue(status)
                VStack(alignment: .leading, spacing: 0) {
                    HStack(spacing: 4) {
                        Text("Apple Developer").font(.callout).lineLimit(1)
                        InfoButton(subject: "Apple Developer account", text: InfoText.appleAccount)
                    }
                    // Blank while a quick read of the Keychain goes, so no
                    // state shows before it is known.
                    Text(model.accountStatus ?? " ")
                        .font(.caption)
                        .foregroundStyle(Palette.secondaryInk)
                }
                .opacity(isCollapsed ? 0 : 1)
                .allowsHitTesting(!isCollapsed)
                Spacer(minLength: 4)
                Group {
                    if model.sessionCheck != .done {
                        EmptyView()
                    } else if model.appleSession == nil {
                        Button("Sign In…") { model.requestSignIn() }
                            .disabled(model.run.isRunning || model.unavailableReason(.gptk) != nil)
                    } else {
                        Button("Sign Out") { model.signOut() }
                            .disabled(model.run.isRunning)
                    }
                }
                .controlSize(.small)
                .padding(.trailing, 14)
                .opacity(isCollapsed ? 0 : 1)
                .allowsHitTesting(!isCollapsed)
            }
            ZStack(alignment: .leading) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(versionLine).lineLimit(1)
                    // Until the next launch: this copy may be out of date.
                    if let problem = model.updateProblem {
                        Text(problem.title)
                            .lineLimit(1)
                            .help(problem.why)
                            .accessibilityLabel("\(problem.title): \(problem.why)")
                    }
                }
                .font(.caption)
                .foregroundStyle(Palette.secondaryInk)
                .padding(.leading, SidebarMetrics.highlightInset + 8)
                .opacity(isCollapsed ? 0 : 1)
                // The rail hides the line, so the problem keeps a sign there.
                if isCollapsed, let problem = model.updateProblem {
                    Image(systemName: "exclamationmark.triangle")
                        .font(.system(size: 13))
                        .foregroundStyle(Palette.cautionInk)
                        .frame(width: SidebarMetrics.railWidth)
                        .help("\(problem.title): \(problem.why)")
                        .accessibilityLabel("\(problem.title): \(problem.why)")
                }
            }
        }
        .padding(.top, 8)
        .padding(.bottom, 12)
    }

    private var versionLine: String {
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
        let line = version.map { "Cuvee \($0)" } ?? "Cuvee, development build"
        return model.isSampleData ? line + " · sample data" : line
    }
}
