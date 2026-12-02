import CuveeKit
import SwiftUI

/// The window: runners in the sidebar, one page per runner, and the plan
/// bar across the bottom of the page.
struct ContentView: View {
    @Bindable var model: AppModel
    @State private var selection: SidebarItem?

    var body: some View {
        NavigationSplitView {
            Sidebar(model: model, selection: $selection)
        } detail: {
            detail
                .safeAreaInset(edge: .top, spacing: 0) {
                    if model.isSampleData {
                        Banner(text: "Sample data. Nothing on this Mac was checked or will be changed.", symbol: "theatermasks")
                    }
                }
                .safeAreaInset(edge: .bottom, spacing: 0) { PlanBar(model: model) }
        }
        .navigationTitle("Cuvee")
        .tint(Palette.gold)
        .frame(minWidth: 860, idealWidth: 1040, minHeight: 600, idealHeight: 760)
        .onChange(of: model.runners.map(\.path), initial: true) { _, paths in keepSelection(paths) }
        .toolbar {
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
                    .font(BrandFont.serif(24, relativeTo: .title))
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
        .background(Palette.field)
    }
}

/// A strip across the top of the page.
struct Banner: View {
    let text: String
    let symbol: String

    var body: some View {
        Label(text, systemImage: symbol)
            .font(.callout)
            .frame(maxWidth: .infinity)
            .padding(.vertical, 6)
            .foregroundStyle(Palette.ink)
            .background(Palette.raised)
            .overlay(alignment: .bottom) { Divider().overlay(Palette.hairline) }
    }
}
