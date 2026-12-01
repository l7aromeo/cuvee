import AppKit
import CuveeKit
import SwiftUI
import UniformTypeIdentifiers

/// The bar at the bottom: what Apply will do or is doing, the log, and Apply.
struct ActionBar: View {
    let model: AppModel
    @Binding var isLogShown: Bool

    var body: some View {
        HStack(spacing: 12) {
            status
            Spacer()
            Button("Show Log") { isLogShown = true }
                .disabled(model.log.isEmpty)
            Button("Apply") { Task { await model.apply() } }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
                .disabled(model.applyBlockedReason != nil)
                .help(model.applyBlockedReason ?? "Make the ticked changes")
        }
        .padding(.horizontal, 20)
        .padding(.vertical, 12)
        .background(.bar)
        .overlay(alignment: .top) { Divider() }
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
                Text(step)
                    .lineLimit(1)
                    .foregroundStyle(.secondary)
            }
        case .finished(let tally) where model.tickedCount == 0:
            Label(tally.summary, systemImage: tally.isClean ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                .foregroundStyle(tally.isClean ? Color.green : Color.orange)
        default:
            Text(model.applyBlockedReason ?? "\(model.tickedCount) selected")
                .foregroundStyle(.secondary)
        }
    }
}

/// The log of this launch, selectable and copyable.
struct LogView: View {
    let lines: [LogLine]
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        VStack(spacing: 0) {
            ScrollView {
                Text(text)
                    .font(.system(.callout, design: .monospaced))
                    .textSelection(.enabled)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding()
            }
            .defaultScrollAnchor(.bottom)
            Divider()
            HStack {
                Button("Copy") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(text, forType: .string)
                }
                Spacer()
                Button("Done") { dismiss() }
                    .keyboardShortcut(.defaultAction)
            }
            .padding()
        }
        .frame(minWidth: 560, minHeight: 360)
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
        if let custom = UserDefaults(suiteName: "com.codeweavers.CrossOver")?.string(forKey: "BottleDir"), !custom.isEmpty {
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
