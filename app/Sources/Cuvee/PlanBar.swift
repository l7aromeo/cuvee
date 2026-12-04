import AppKit
import CuveeIdentifiers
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
        case .running:
            VStack(alignment: .leading, spacing: 6) {
                RunTimeline(jobs: model.runJobs, download: model.download)
                if model.waitsForSignIn {
                    Text("GPTK waits for a sign-in to Apple, asked for when this run ends.")
                        .font(PageType.secondary)
                        .foregroundStyle(Palette.goldInk)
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
                        // One line each; Review and the rows say it in full.
                        Text(line).font(PageType.secondary).foregroundStyle(Palette.secondaryInk)
                            .lineLimit(1).truncationMode(.tail).help(line)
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

/// The running jobs, one line each: the one running with the steps the
/// engine reported and the download's progress, the rest with how they
/// ended or that they wait. The engine reports steps, not a fraction, so
/// only a download with a known size shows how far along it is.
struct RunTimeline: View {
    let jobs: [JobProgress]
    let download: RunningDownload?

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            ForEach(jobs) { job in
                HStack(alignment: .firstTextBaseline, spacing: 8) {
                    JobIcon(state: job.state).frame(width: 14)
                    VStack(alignment: .leading, spacing: 3) {
                        // Whole when it fits; else the outcome stays and the
                        // names move to the tooltip.
                        ViewThatFits(in: .horizontal) {
                            heading(of: job, naming: true)
                            heading(of: job, naming: false).help(job.targets)
                        }
                        if job.state == .running {
                            steps(of: job)
                        }
                    }
                }
                .font(PageType.secondary)
            }
        }
    }

    private func heading(of job: JobProgress, naming: Bool) -> some View {
        HStack(spacing: 6) {
            Text(job.title).foregroundStyle(Palette.ink)
            if naming { Text(job.targets).foregroundStyle(Palette.secondaryInk) }
            if case .finished(let tally) = job.state {
                Text("· \(tally.summary)").foregroundStyle(Palette.secondaryInk)
            }
        }
        .lineLimit(1)
        .fixedSize()
    }

    /// The job's steps: those behind it ticked, the current one with the
    /// download's progress when it downloads.
    @ViewBuilder private func steps(of job: JobProgress) -> some View {
        ForEach(Array(job.steps.enumerated()), id: \.offset) { index, step in
            let isCurrent = index == job.steps.count - 1
            Label {
                Text(step).foregroundStyle(isCurrent ? Palette.ink : Palette.secondaryInk).lineLimit(1)
            } icon: {
                Image(systemName: isCurrent ? "circle.dotted" : "checkmark")
                    .foregroundStyle(isCurrent ? Palette.goldInk : Palette.secondaryInk)
            }
            if isCurrent, let download, download.section == job.section {
                HStack(spacing: 8) {
                    if let fraction = download.progress.fraction {
                        ProgressView(value: fraction).frame(maxWidth: 220).accessibilityLabel("Downloading")
                    } else {
                        ProgressView().progressViewStyle(.linear).frame(maxWidth: 220)
                            .accessibilityLabel("Downloading")
                    }
                    Text(DownloadText.amount(download.progress))
                        .foregroundStyle(Palette.secondaryInk)
                        .monospacedDigit()
                }
                .padding(.leading, 22)
            }
        }
    }
}

/// How a job of the run stands, as one small symbol.
private struct JobIcon: View {
    let state: JobProgress.State

    var body: some View {
        switch state {
        case .waiting:
            Image(systemName: "circle.dashed").foregroundStyle(Palette.secondaryInk).accessibilityLabel("Waiting")
        case .running:
            ProgressView().controlSize(.mini).accessibilityLabel("Working")
        case .finished(let tally):
            Image(systemName: tally.isClean ? "checkmark.circle.fill" : "exclamationmark.triangle.fill")
                .foregroundStyle(tally.isClean ? Color.green : Color.orange)
                .accessibilityLabel(tally.summary)
        }
    }
}

/// What Cuvee did: each run with its jobs, how they ended and its own log
/// lines, kept for later launches, and one click deeper the whole log of
/// this launch, selectable and copyable.
struct ActivityPage: View {
    let model: AppModel
    @State private var showsLog = false
    @State private var asksToClearRuns = false
    @State private var slot = ScrollerSlot()

    private var lines: [LogLine] { model.log }

    /// The slot the runs' scroller takes, which the header leaves beside
    /// it to stay in the runs' column; zero while no runs scroll.
    private var headerSlot: CGFloat { showsLog || model.history.isEmpty ? 0 : slot.width }

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text("Activity")
                    .font(PageType.title)
                    .tracking(PageType.titleTracking)
                    .foregroundStyle(Palette.ink)
                Spacer()
                if showsLog {
                    Button("Copy Log") { LogText.copy(lines) }
                        .disabled(lines.isEmpty)
                        .help("Copy the full Log. \(LogText.fullLogInMemoryOnly)")
                    Button("Clear Log") { model.clearLog() }
                        .disabled(lines.isEmpty)
                        .help(
                            "Empty the full Log. Each run keeps its own lines under Runs. "
                                + LogText.fullLogInMemoryOnly)
                } else {
                    Button("Clear Runs") { asksToClearRuns = true }
                        .disabled(model.history.isEmpty)
                        .help("Delete every run and its log, here and in Cuvee's caches. The full Log keeps its lines.")
                        .confirmationDialog("Clear all runs?", isPresented: $asksToClearRuns) {
                            Button("Clear Runs", role: .destructive) { model.clearRuns() }
                        } message: {
                            Text(
                                "Every run and its log is deleted, here and in Cuvee's caches. This can't be undone. "
                                    + "The full Log keeps its lines.")
                        }
                }
                Picker("Show", selection: $showsLog) {
                    Text("Runs").tag(false)
                    Text("Log").tag(true)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()
            }
            .padding([.horizontal, .bottom], PanelMetrics.contentInset)
            .padding(.top, PanelMetrics.titleGap)
            .pageColumn()
            .padding(.trailing, headerSlot)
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
                .pageColumn()
                .padding(.trailing, headerSlot)
            }
            if !showsLog, let problem = model.savedRunsProblem {
                Label(problem, systemImage: "exclamationmark.triangle.fill")
                    .font(PageType.secondary)
                    .foregroundStyle(Palette.cautionInk)
                    .fixedSize(horizontal: false, vertical: true)
                    .padding([.horizontal, .bottom], PanelMetrics.contentInset)
                    .pageColumn()
                    .padding(.trailing, headerSlot)
                    // One element that says the sentence: a Label's own text
                    // carries its words as a value, under an empty label.
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(problem)
                    .accessibilityIdentifier(AccessibilityID.savedRunsProblem)
            }
            if showsLog { log } else { runs }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(Palette.page)
    }

    @ViewBuilder private var runs: some View {
        if model.history.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Text("Nothing has run yet.").foregroundStyle(Palette.ink)
                Text(
                    "Each Apply and Restore shows here with how it ended and its own log. "
                        + "\(LogText.runsKept) The Log has everything Cuvee did since it opened."
                )
                .font(PageType.secondary)
                .foregroundStyle(Palette.secondaryInk)
            }
            .padding(.horizontal, PanelMetrics.contentInset)
            .pageColumn()
            Spacer()
        } else {
            ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    ForEach(model.history.reversed()) { record in RunCard(model: model, record: record) }
                }
                .padding([.horizontal, .bottom], PanelMetrics.contentInset)
                .pageColumn()
                .measuresScrolledColumn(into: $slot)
                .trackFreeScroller()
            }
            .measuresScrollView(into: $slot)
        }
    }

    @ViewBuilder private var log: some View {
        if lines.isEmpty {
            VStack(alignment: .leading, spacing: 6) {
                Text("Nothing has been logged since Cuvee opened or the Log was cleared.")
                    .foregroundStyle(Palette.ink)
                Text("Each run keeps its own lines under Runs. \(LogText.fullLogInMemoryOnly)")
                    .font(PageType.secondary)
                    .foregroundStyle(Palette.secondaryInk)
            }
            .padding(.horizontal, PanelMetrics.contentInset)
            .pageColumn()
            Spacer()
        } else {
            ScrollView {
                LogLines(lines: lines)
                    .padding(16)
                    .trackFreeScroller()
            }
            .defaultScrollAnchor(.bottom)
            .background(Palette.card, in: .rect(cornerRadius: PanelMetrics.cornerRadius, style: .continuous))
            .padding([.horizontal, .bottom], PanelMetrics.contentInset)
            .pageColumn()
        }
    }
}

/// Log lines as Activity shows and copies them: each with its time.
enum LogText {
    /// What the full Log's controls say about where it is kept.
    static let fullLogInMemoryOnly =
        "Cuvee keeps the full Log in memory only and writes none of it to disk, so it is gone when Cuvee quits."
    /// What Runs says about where the runs are kept, and how much of them.
    static let runsKept =
        "Cuvee keeps the last \(SavedRunLimits.runs) runs, each with up to "
        + "\(SavedRunLimits.lines.formatted()) lines of its log, in its caches for the next launch."

    static func of(_ lines: [LogLine]) -> String {
        lines.map { "\($0.time.formatted(date: .omitted, time: .standard))  \($0.text)" }
            .joined(separator: "\n")
    }

    static func copy(_ lines: [LogLine]) {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(of(lines), forType: .string)
    }
}

/// Log lines in the Log's monospaced, selectable text.
private struct LogLines: View {
    let lines: [LogLine]

    var body: some View {
        Text(LogText.of(lines))
            .font(.system(.callout, design: .monospaced))
            .foregroundStyle(Palette.ink)
            .textSelection(.enabled)
            .frame(maxWidth: .infinity, alignment: .leading)
    }
}

/// One finished run: when, how it ended, each of its jobs, and below them
/// its own log lines behind a disclosure, open or closed as
/// ``AppModel/showsLog(of:)`` says.
private struct RunCard: View {
    let model: AppModel
    let record: RunRecord

    private var showsLog: Bool { model.showsLog(of: record) }

    /// When a run started: its time for a run of today, with the day too
    /// for one kept from an earlier day.
    static func when(_ started: Date, now: Date = .now) -> String {
        Calendar.current.isDate(started, inSameDayAs: now)
            ? started.formatted(date: .omitted, time: .shortened)
            : started.formatted(.dateTime.day().month(.abbreviated).hour().minute())
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(alignment: .firstTextBaseline) {
                Label(
                    record.tally.summary,
                    systemImage: record.tally.isClean ? "checkmark.circle.fill" : "exclamationmark.triangle.fill"
                )
                .foregroundStyle(record.tally.isClean ? Color.green : Color.orange)
                .font(PageType.body.weight(.medium))
                Spacer()
                Text(RunCard.when(record.started))
                    .font(PageType.secondary)
                    .foregroundStyle(Palette.secondaryInk)
                    .monospacedDigit()
            }
            // What the rows' notes say, when the log stays closed.
            if let line = record.noteLine {
                Text(line)
                    .font(PageType.secondary)
                    .foregroundStyle(Palette.secondaryInk)
                    .lineLimit(1)
                    .help(record.notes.joined(separator: "\n"))
            }
            RunTimeline(jobs: record.jobs, download: nil)
            DisclosureGroup(
                isExpanded: Binding(get: { showsLog }, set: { model.setShowsLog($0, of: record) })
            ) {
                VStack(alignment: .trailing, spacing: 8) {
                    LogLines(lines: record.lines)
                        .padding(12)
                        .background(
                            Palette.page, in: .rect(cornerRadius: PanelMetrics.cornerRadius / 2, style: .continuous))
                    Button("Copy") { LogText.copy(record.lines) }
                        .controlSize(.small)
                        .help("Copy this run's log.")
                        .accessibilityLabel("Copy this run's log")
                }
                .padding(.top, 6)
            } label: {
                // The words toggle too, as they read like an action; macOS's
                // disclosure toggles only on its arrow. VoiceOver still
                // reads one disclosure triangle, named by these words.
                Text(showsLog ? "Hide log" : "Show log")
                    .font(PageType.secondary)
                    .foregroundStyle(Palette.secondaryInk)
                    .contentShape(.rect)
                    .onTapGesture { withAnimation { model.setShowsLog(!showsLog, of: record) } }
                    .accessibilityRemoveTraits(.isButton)
            }
        }
        .padding(14)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Palette.card, in: .rect(cornerRadius: PanelMetrics.cornerRadius, style: .continuous))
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
