import AppKit
import CuveeKit
import SwiftUI
import UniformTypeIdentifiers

/// The plan bar on the glass below the page's panel: what Apply will do or
/// is doing, and Apply as the one primary button. The panel's rounded edge
/// parts them; no border.
struct PlanBar: View {
    let model: AppModel
    @State private var isReviewing = false

    var body: some View {
        HStack(spacing: 12) {
            status
            Spacer()
            if case .running = model.run {
                Button(model.isCancelling ? "Cancelling…" : "Cancel") { model.cancelRun() }
                    .disabled(model.isCancelling)
            }
            Button("Review…") { isReviewing = true }
                .disabled(model.run.isRunning || model.reviewItems.isEmpty)
                .help("See each queued change in full before applying it")
            // Not the window's default action: Return anywhere else would
            // start downloads and patching. It applies only here.
            Button("Apply") { Task { await model.apply() } }
                .primaryButton()
                .disabled(model.applyBlockedReason != nil)
                .help(model.applyBlockedReason ?? "Make the queued changes")
        }
        .onKeyPress(.return) {
            Task { await model.pressReturn(in: .footer) }
            return .handled
        }
        // Lined up with the page's text above it.
        .padding(.leading, PanelMetrics.contentInset)
        .padding(.trailing, PanelMetrics.contentInset + PanelMetrics.margin)
        .padding(.vertical, 10)
        .sheet(isPresented: $isReviewing) {
            ReviewSheet(model: model) { isReviewing = false }
        }
    }

    @ViewBuilder private var status: some View {
        switch model.run {
        case .running(let step):
            // The engine reports steps, not a fraction, so the bar does not
            // pretend to know how far along it is.
            HStack(spacing: 10) {
                ProgressView()
                    .controlSize(.small)
                    .accessibilityLabel("Working")
                VStack(alignment: .leading, spacing: 1) {
                    Text(step)
                        .lineLimit(1)
                        .foregroundStyle(Palette.secondaryInk)
                    if model.waitsForSignIn {
                        Text("GPTK waits for a sign-in to Apple, asked for when this run ends.")
                            .font(PageType.secondary)
                            .foregroundStyle(Palette.goldInk)
                    }
                }
            }
        case .finished(let tally) where model.showsOutcome:
            // The run's whole outcome first; rows it left out stay ticked
            // and are named under it.
            VStack(alignment: .leading, spacing: 1) {
                Label(
                    tally.summary,
                    systemImage: tally.isClean ? "checkmark.circle.fill" : "exclamationmark.triangle.fill"
                )
                .foregroundStyle(tally.isClean ? Color.green : Color.orange)
                if model.tickedCount > 0 {
                    Text(([queued] + reasons).joined(separator: " · "))
                        .font(PageType.secondary)
                        .foregroundStyle(Palette.secondaryInk)
                }
            }
        default:
            VStack(alignment: .leading, spacing: 1) {
                Text(queued)
                    .font(PageType.body.weight(.medium))
                    .foregroundStyle(model.tickedCount > 0 ? Palette.goldInk : Palette.ink)
                if model.tickedCount == 0 {
                    Text("Pick a version or tick a component to queue a change.")
                        .font(PageType.secondary)
                        .foregroundStyle(Palette.secondaryInk)
                } else {
                    // What Apply needs, then why it cannot run or what it
                    // leaves out.
                    ForEach(
                        [model.applyBlockedReason == nil ? model.consequences : nil].compactMap { $0 } + reasons,
                        id: \.self
                    ) {
                        line in
                        Text(line).font(PageType.secondary).foregroundStyle(Palette.secondaryInk)
                    }
                }
            }
        }
    }

    /// Why Apply cannot run, or what it leaves out.
    private var reasons: [String] {
        model.applyBlockedReason.map { [$0] } ?? model.leftOutReasons
    }

    private var queued: String { model.queuedSummary }
}

/// What Cuvee did in this launch: the log, selectable and copyable.
struct ActivityPage: View {
    let model: AppModel

    private var lines: [LogLine] { model.log }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("Activity")
                    .font(PageType.title)
                    .tracking(PageType.titleTracking)
                    .foregroundStyle(Palette.ink)
                Spacer()
                Button("Copy Log") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(text, forType: .string)
                }
                .disabled(lines.isEmpty)
            }
            .padding([.horizontal, .bottom], PanelMetrics.contentInset)
            .padding(.top, PanelMetrics.titleGap)
            if let kept = model.keptDownloadsLine {
                HStack(alignment: .firstTextBaseline, spacing: 12) {
                    Text(kept)
                        .font(PageType.secondary)
                        .foregroundStyle(Palette.secondaryInk)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer(minLength: 8)
                    Button("Clear Downloads") { Task { await model.clearKeptDownloads() } }
                        .controlSize(.small)
                        .disabled(!model.canClearKeptDownloads)
                        .help("Delete the kept GPTK and DXMT downloads. The next install downloads again.")
                }
                .padding([.horizontal, .bottom], PanelMetrics.contentInset)
            }
            if lines.isEmpty {
                Text("Nothing has run yet.")
                    .foregroundStyle(Palette.secondaryInk)
                    .padding(.horizontal, 24)
                Spacer()
            } else {
                ScrollView {
                    Text(text)
                        .font(.system(.callout, design: .monospaced))
                        .foregroundStyle(Palette.ink)
                        .textSelection(.enabled)
                        .frame(maxWidth: .infinity, alignment: .leading)
                        .padding(16)
                        .trackFreeScroller()
                }
                .defaultScrollAnchor(.bottom)
                .background(Palette.card, in: .rect(cornerRadius: PanelMetrics.cornerRadius, style: .continuous))
                .padding([.horizontal, .bottom], 24)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Palette.page)
    }

    private var text: String {
        lines.map { "\($0.time.formatted(date: .omitted, time: .standard))  \($0.text)" }
            .joined(separator: "\n")
    }
}

/// The open panels for picking what detection did not find.
@MainActor
enum OpenPanel {
    /// A runner's .app bundle, starting in /Applications.
    static func chooseApp() async -> URL? {
        let panel = NSOpenPanel()
        panel.message = "Choose a CrossOver app"
        panel.prompt = "Choose"
        panel.allowedContentTypes = [.applicationBundle]
        panel.directoryURL = URL(filePath: "/Applications", directoryHint: .isDirectory)
        panel.treatsFilePackagesAsDirectories = false
        return await run(panel)
    }

    /// A Yaagl edition's data folder (the one Yaagl keeps its Wine in),
    /// starting in Application Support, where Yaagl puts them.
    static func chooseYaaglEdition() async -> URL? {
        let panel = NSOpenPanel()
        panel.message = "Choose a Yaagl edition's folder, such as \"Yaagl OS\""
        panel.prompt = "Choose"
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.directoryURL = FileManager.default.homeDirectoryForCurrentUser
            .appending(path: "Library/Application Support", directoryHint: .isDirectory)
        return await run(panel)
    }

    /// A bottle folder, starting in CrossOver's bottle folder when it exists.
    static func chooseBottle() async -> URL? {
        let panel = NSOpenPanel()
        panel.message = "Choose a bottle folder (the one that holds drive_c)"
        panel.prompt = "Choose"
        panel.canChooseFiles = false
        panel.canChooseDirectories = true
        panel.directoryURL = crossOverBottleFolder
        return await run(panel)
    }

    /// CrossOver's bottle folder: its BottleDir preference, else its default.
    private static var crossOverBottleFolder: URL {
        if let custom = UserDefaults(suiteName: "com.codeweavers.CrossOver")?.string(forKey: "BottleDir"),
            !custom.isEmpty
        {
            return URL(filePath: (custom as NSString).expandingTildeInPath, directoryHint: .isDirectory)
        }
        return FileManager.default.homeDirectoryForCurrentUser
            .appending(path: "Library/Application Support/CrossOver/Bottles", directoryHint: .isDirectory)
    }

    private static func run(_ panel: NSOpenPanel) async -> URL? {
        panel.allowsMultipleSelection = false
        let response = await panel.begin()
        return response == .OK ? panel.url : nil
    }
}
