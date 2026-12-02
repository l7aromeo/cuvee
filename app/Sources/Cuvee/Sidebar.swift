import AppKit
import CuveeKit
import SwiftUI

/// What the detail column shows.
enum SidebarItem: Hashable {
    case runner(URL)
    case activity
}

/// The sidebar: the brand, one row per runner, and the app's own things
/// (activity, the Apple account, the version) at the bottom. Its material
/// is the system's own sidebar glass.
struct Sidebar: View {
    @Bindable var model: AppModel
    @Binding var selection: SidebarItem?

    var body: some View {
        List(selection: $selection) {
            Section("Runners") {
                ForEach(model.runners) { runner in
                    RunnerSidebarRow(model: model, runner: runner)
                        .tag(SidebarItem.runner(runner.path))
                }
                if model.detection.value != nil {
                    ForEach(missingKinds, id: \.self) { kind in
                        Label("No \(kind.title) found", systemImage: "magnifyingglass")
                            .foregroundStyle(Palette.secondaryInk)
                            .help(searchedPlace(kind))
                            .selectionDisabled()
                    }
                }
                Button {
                    Task { if let url = await OpenPanel.chooseApp() { await model.addRunner(at: url) } }
                } label: {
                    Label("Add Runner…", systemImage: "plus")
                }
                .buttonStyle(.borderless)
                .foregroundStyle(Palette.secondaryInk)
                .disabled(model.run.isRunning)
                .selectionDisabled()
            }
            Section {
                Label("Activity", systemImage: "clock.arrow.circlepath")
                    .tag(SidebarItem.activity)
            }
        }
        .listStyle(.sidebar)
        // The system's sidebar material stays; the tint over it makes it
        // read as graphite rather than clear glass.
        .scrollContentBackground(.hidden)
        .background { GlassTint() }
        .safeAreaInset(edge: .top, spacing: 0) { brand }
        .safeAreaInset(edge: .bottom, spacing: 0) { footer }
        .navigationSplitViewColumnWidth(min: 220, ideal: 250, max: 320)
    }

    private var brand: some View {
        HStack(spacing: 10) {
            AppIconImage(size: 30)
            Text("Cuvee")
                .font(BrandFont.serif(24, relativeTo: .title))
                .foregroundStyle(Palette.ink)
            Spacer()
        }
        .padding(.horizontal, 16)
        .padding(.top, 6)
        .padding(.bottom, 8)
        .accessibilityElement(children: .combine)
        .accessibilityLabel("Cuvee")
    }

    private var footer: some View {
        VStack(alignment: .leading, spacing: 10) {
            AccountRow(model: model)
            Text(versionLine)
                .font(.caption)
                .foregroundStyle(Palette.secondaryInk)
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .overlay(alignment: .top) { Divider().overlay(Palette.hairline) }
    }

    private var versionLine: String {
        let version = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String
        let line = version.map { "Cuvee \($0)" } ?? "Cuvee, development build"
        return model.isSampleData ? line + " · sample data" : line
    }

    private var missingKinds: [RunnerKind] {
        RunnerKind.allCases.filter { kind in !model.runners.contains { $0.kind == kind } }
    }

    private func searchedPlace(_ kind: RunnerKind) -> String {
        switch kind {
        case .crossover: "Looked for CrossOver and CrossOver Preview in /Applications"
        case .yaagl: "Looked for Yaagl editions in ~/Library/Application Support"
        }
    }
}

/// One runner in the sidebar: its icon, name, the card it reports and its
/// queued changes, and a dot saying how it stands.
private struct RunnerSidebarRow: View {
    let model: AppModel
    let runner: Runner

    var body: some View {
        HStack(spacing: 10) {
            RunnerIcon(runner: runner)
            VStack(alignment: .leading, spacing: 1) {
                Text(runner.name).lineLimit(1)
                Text(subtitle)
                    .font(.caption)
                    .foregroundStyle(Palette.secondaryInk)
                    .lineLimit(1)
            }
            Spacer(minLength: 4)
            StatusDot(status: model.status(of: runner))
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
        .accessibilityValue(StatusDot.label(model.status(of: runner)))
    }

    private var subtitle: String {
        let queued = model.queuedCount(of: runner)
        return queued > 0 ? "\(runner.reportedCard) · \(queued) queued" : runner.reportedCard
    }
}

/// A runner's own icon where it is an app bundle; a symbol otherwise.
struct RunnerIcon: View {
    let runner: Runner

    var body: some View {
        if runner.path.pathExtension == "app" {
            Image(nsImage: NSWorkspace.shared.icon(forFile: runner.path.path(percentEncoded: false)))
                .resizable()
                .frame(width: 24, height: 24)
                .accessibilityHidden(true)
        } else {
            Image(systemName: "gamecontroller")
                .font(.system(size: 15))
                .frame(width: 24, height: 24)
                .foregroundStyle(Palette.secondaryInk)
                .accessibilityHidden(true)
        }
    }
}

/// The dot beside a runner: gold queued, green consistent, grey untouched,
/// orange needs attention.
struct StatusDot: View {
    let status: RunnerStatus

    var body: some View {
        Circle()
            .fill(color)
            .frame(width: 8, height: 8)
            .help(Self.label(status))
            .accessibilityHidden(true)
    }

    private var color: Color {
        switch status {
        case .queued: Palette.gold
        case .consistent: .green
        case .untouched: Palette.secondaryInk.opacity(0.6)
        case .needsAttention: .orange
        }
    }

    static func label(_ status: RunnerStatus) -> String {
        switch status {
        case .queued: "Changes queued"
        case .consistent: "Patched"
        case .untouched: "Not changed by Cuvee"
        case .needsAttention: "Needs attention"
        }
    }
}

/// The Apple Developer account, for GPTK downloads.
private struct AccountRow: View {
    let model: AppModel

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 6) {
                Image(systemName: model.appleSession == nil ? "person.crop.circle" : "person.crop.circle.badge.checkmark")
                    .foregroundStyle(model.appleSession == nil ? Palette.secondaryInk : Palette.goldInk)
                    .accessibilityHidden(true)
                Text("Apple Developer").font(.callout).lineLimit(1)
                InfoButton(subject: "Apple Developer account", text: InfoText.appleAccount)
            }
            HStack(spacing: 6) {
                Text(model.appleSession == nil ? "Signed out" : "Signed in")
                    .font(.caption)
                    .foregroundStyle(Palette.secondaryInk)
                Spacer(minLength: 4)
                if model.appleSession == nil {
                    Button("Sign In…") { model.requestSignIn() }
                        .controlSize(.small)
                        .disabled(model.run.isRunning || model.unavailableReason(.gptk) != nil)
                } else {
                    Button("Sign Out") { model.signOut() }
                        .controlSize(.small)
                        .disabled(model.run.isRunning)
                }
            }
        }
    }
}
