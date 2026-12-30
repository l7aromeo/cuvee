import CuveeIdentifiers
import CuveeKit
import SwiftUI

/// Everything about one runner on one page: its header, the switch that turns
/// everything on, its components (GPU identity, Fixes and features, GPTK,
/// DXMT) and its family's bottles, with its notes at the panel's foot, below
/// the page's scrolling content.
struct RunnerPage: View {
    @Bindable var model: AppModel
    let runner: Runner
    @State private var slot = ScrollerSlot()

    var body: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 20) {
                header
                EverythingCard(model: model, runner: runner)
                GamesSeeCard(model: model, runner: runner, seen: model.gamesSee[runner.path])
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier(AccessibilityID.runnerGamesSee)
                Card(title: "Components") {
                    ForEach(Array(model.componentRows(of: runner).enumerated()), id: \.element) { index, section in
                        if index > 0 { RowSeparator() }
                        if section == .wineloader {
                            FixesAndFeaturesRow(model: model, runner: runner)
                        } else {
                            ComponentRow(model: model, runner: runner, section: section)
                        }
                    }
                }
                if runner.kind.hasBottles {
                    BottlesCard(model: model, runner: runner, downloadRow: model.downloadRow(onPageOf: runner))
                }
                if let scope {
                    Text(scope)
                        .font(PageType.secondary)
                        .foregroundStyle(Palette.secondaryInk)
                        .lineSpacing(PageType.lineSpacing / 2)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
            .padding(.horizontal, PanelMetrics.contentInset)
            .padding(.bottom, PanelMetrics.contentInset)
            .padding(.top, PanelMetrics.titleGap)
            .pageColumn()
            .background {
                // The content as laid out, for the column's UI test. A
                // container element reports the union of its children's
                // frames, all inside the page's inset; a leaf in the
                // background reports its own, the content's whole width.
                Color.clear
                    .accessibilityElement()
                    .accessibilityLabel("\(runner.name) page")
                    .accessibilityIdentifier(AccessibilityID.runnerPageContent)
            }
            .measuresScrolledColumn(into: $slot)
            .trackFreeScroller()
        }
        .measuresScrollView(into: $slot)
        .accessibilityIdentifier(AccessibilityID.runnerPage)
        .background(Palette.page)
        // The panel lays the notes below the page across its whole width;
        // the slot keeps them in the column the page's cards are in.
        .preference(
            key: PageFootKey.self,
            value: PageFoot(RunnerNotesCard(model: model, runner: runner).padding(.trailing, slot.width))
        )
        .onChange(of: model.notes(of: runner)) { old, new in
            for note in new where note.isWarning && !old.contains(note) {
                AccessibilityNotification.Announcement(note.text).post()
            }
        }
    }

    private var header: some View {
        HStack(alignment: .firstTextBaseline, spacing: 12) {
            VStack(alignment: .leading, spacing: 4) {
                Text(runner.name)
                    .font(PageType.title)
                    .tracking(PageType.titleTracking)
                    .foregroundStyle(Palette.ink)
                    .accessibilityIdentifier(AccessibilityID.runnerPageTitle)
                Text(RunnerText.detail(of: runner))
                    .font(PageType.secondary)
                    .foregroundStyle(Palette.secondaryInk)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .textSelection(.enabled)
            }
            Spacer()
            Button("Restore Originals") { Task { await model.restoreAll(of: runner) } }
                .disabled(restorable.isEmpty || model.run.isRunning)
                .help(model.busyNote ?? restoreHelp)
        }
    }

    /// What on this page is shared beyond this runner, said once here
    /// rather than under each control.
    private var scope: String? {
        guard runner.kind.hasBottles, !model.pageBottles(on: runner).isEmpty else { return nil }
        return "Bottles are shared by every \(runner.kind.title) install. "
            + "Here, each shows what games see when this \(runner.kind.title) runs it."
    }

    /// The runner's components that Restore can put back.
    private var restorable: [PatchSection] {
        model.sections(of: runner).filter { model.canRestore(runner: runner, in: $0) }
    }

    /// What Restore Originals does, or why it waits.
    private var restoreHelp: String {
        guard restorable.isEmpty else {
            return "Puts back what \(runner.kind.title) ships for everything Cuvee changed here, at once, "
                + "whatever was applied since."
        }
        if let waits = model.restoreWaits(runner: runner),
            model.sections(of: runner).contains(where: { model.hasRestore(runner: runner, in: $0) })
        {
            return waits
        }
        return "Nothing of Cuvee's on this runner can be put back."
    }
}

/// A group of rows on one surface a step lighter than the page, with faint
/// inset lines between rows and no stroke, under a quiet heading.
struct Card<Content: View>: View {
    let title: String
    var trailing: AnyView? = nil
    @ViewBuilder var content: Content

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(title)
                    .font(PageType.body)
                    .foregroundStyle(Palette.secondaryInk)
                Spacer()
                trailing
            }
            VStack(alignment: .leading, spacing: 0) {
                content
            }
            .font(PageType.body)
            .background(Palette.card, in: .rect(cornerRadius: PanelMetrics.cornerRadius, style: .continuous))
        }
    }
}

/// One component of a runner: its checkbox row and what belongs with it.
private struct ComponentRow: View {
    @Bindable var model: AppModel
    let runner: Runner
    let section: PatchSection

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if let reason = model.unavailableReason(section) {
                NotYetNote(text: reason)
            }
            PatchRow(
                title: title,
                summary: summary,
                info: info,
                badge: badge,
                eligibility: model.eligibility(of: runner, in: section),
                isOn: Binding(
                    get: { model.isSelected(runner.path, in: section) },
                    set: { model.setSelected($0, runner.path, in: section) }),
                canRestore: model.hasRestore(runner: runner, in: section),
                restoreDoes: AppModel.restoreDoes(runner),
                restoreWaits: model.restoreWaits(runner: runner),
                isBusy: model.run.isRunning,
                queued: model.queuedNote(of: runner.path, in: section),
                result: model.results[ResultKey(section, runner.path)],
                resultNotes: model.rowNotes(at: ResultKey(section, runner.path)),
                note: note,
                details: details,
                hidesReason: model.unavailableReason(section) != nil || model.pageSaysWhy(of: runner),
                restore: { Task { await model.restore(runner.path, in: section) } }
            )
            extras
            if model.downloadRow(onPageOf: runner) == ResultKey(section, runner.path), let download = model.download {
                DownloadRow(model: model, progress: download.progress).padding(.leading, 22)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }

    @ViewBuilder private var extras: some View {
        switch section {
        case .wine:
            VStack(alignment: .leading, spacing: 10) {
                CardPicker(model: model, runner: runner)
                if let conflict = model.cardConflictNote(on: runner) {
                    Note(text: conflict, symbol: "square.stack.3d.up.trianglebadge.exclamationmark", tint: .orange)
                        .padding(.leading, -22)
                }
            }
            .padding(.leading, 22)
        case .gptk:
            if model.unavailableReason(.gptk) == nil {
                GPTKVersionPicker(model: model, runner: runner).padding(.leading, 22)
            }
        case .dxmt:
            if model.unavailableReason(.dxmt) == nil {
                DXMTControls(model: model, runner: runner).padding(.leading, 22)
            }
        case .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            EmptyView()
        }
    }

    private var title: String { section.title }

    private var summary: String {
        switch section {
        case .wine: "The graphics card games see"
        case .gptk: "D3DMetal for DirectX 11 and 12"
        case .dxmt: "DirectX 10 and 11 on Metal"
        case .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            FixesAndFeaturesRow.summary
        }
    }

    private var info: String {
        switch section {
        case .wine: InfoText.wine(runner.kind)
        case .gptk: InfoText.gptkInstall
        case .dxmt: InfoText.dxmtInstall(restorable: runner.dxmtRestorable)
        case .wineloader: InfoText.wineloader
        case .launcherEnv: InfoText.launcherEnv
        case .cpuFeatures: InfoText.cpuFeatures
        case .videoDecoder: InfoText.videoDecoder
        case .shaderCache: InfoText.shaderCache
        case .rayTracing: InfoText.rayTracing
        case .frameGeneration: InfoText.frameGeneration
        case .framePacing: InfoText.framePacing
        }
    }

    private var badge: StateBadge {
        switch section {
        case .wine: StateBadge.wine(runner.wine, as: model.patchedOtherCard(of: runner))
        case .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            StateBadge.gameSwitch(model.switchState(section, of: runner) ?? .missing)
        case .gptk, .dxmt:
            StateBadge.component(
                section == .gptk ? runner.gptk : runner.dxmt, in: section, of: runner.path, model: model)
        }
    }

    /// The row's own line: for the GPU identity, a bottle the last run did
    /// not finish, else what the Wine state means, then each GPTK folder it
    /// leaves out, which only Activity would show otherwise.
    private var note: String? {
        switch section {
        case .wine:
            let lines =
                [BottleIdentityText.problem(model, runner) ?? model.wineNote(of: runner)].compactMap { $0 }
                + model.identityLeftOut(of: runner)
            return lines.isEmpty ? nil : lines.joined(separator: "\n")
        case .gptk, .dxmt, .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing,
            .frameGeneration, .framePacing:
            return model.usageNote(of: runner, in: section)
        }
    }

    /// The facts for the info popover.
    private var details: [String] {
        switch section {
        case .wine:
            runner.wineDetails + [BottleIdentityText.summary(model, runner)].compactMap { $0 }
        case .gptk:
            [
                RunnerText.gptkOriginalNote(runner), RunnerText.gptkFoldersNote(runner.gptkFolders),
                runner.gptkCrossArchitectureNote,
            ].compactMap { $0 }
        case .dxmt:
            runner.dxmtNotes
        case .wineloader, .launcherEnv, .cpuFeatures, .videoDecoder, .shaderCache, .rayTracing, .frameGeneration,
            .framePacing:
            []
        }
    }
}

/// The bottles of one runner family, each with a row per component it can
/// take. CrossOver's bottles are shared by every CrossOver install, so the
/// same bottles show on each CrossOver page, but for Arm bottles on the page
/// of one without Arm Wine, which a line under them names.
struct BottlesCard: View {
    @Bindable var model: AppModel
    /// The page's runner: its family's bottles are shown, each as it runs
    /// them.
    let runner: Runner
    /// The row on this page that shows the running download, if a bottle's.
    let downloadRow: ResultKey?

    var body: some View {
        Card(
            title: "Bottles",
            // The empty state carries its own buttons.
            trailing: model.bottlesEmptyNote(on: runner) != nil
                ? nil
                : AnyView(
                    Button("Choose Bottle…") { chooseBottle() }
                        .controlSize(.small)
                        .disabled(model.run.isRunning))
        ) {
            if let empty = model.bottlesEmptyNote(on: runner) {
                VStack(alignment: .leading, spacing: 10) {
                    Text(empty)
                        .foregroundStyle(Palette.ink)
                        .lineSpacing(PageType.lineSpacing)
                        .fixedSize(horizontal: false, vertical: true)
                    HStack {
                        Button("Choose Bottle…") { chooseBottle() }
                        Button("Check Again") { Task { await model.checkAgain() } }
                            .disabled(!model.canCheckAgain)
                    }
                    .controlSize(.small)
                    .disabled(model.run.isRunning)
                }
                .padding(16)
            } else {
                ForEach(Array(bottles.enumerated()), id: \.element.id) { index, bottle in
                    if index > 0 { RowSeparator() }
                    BottleRow(model: model, runner: runner, bottle: bottle, downloadRow: downloadRow)
                }
            }
            // Under the list: the bottles left off it, since this runner
            // cannot run them.
            if let hidden = model.hiddenArmBottlesNote(on: runner) {
                RowSeparator()
                // Its icon at the card's edge, as a bottle's name is.
                Note(text: hidden, symbol: "info.circle", tint: .secondary)
                    .padding(.leading, -22)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 12)
            }
        }
    }

    private var bottles: [Bottle] { model.pageBottles(on: runner) }

    private func chooseBottle() {
        Task {
            let (model, runner) = (model, runner)
            let folder = model.panelFolder(.bottle)
            if let url = await OpenPanel.chooseBottle(in: folder, offers: { model.canPickBottle(at: $0, on: runner) }) {
                await model.addBottle(at: url)
            }
        }
    }
}

/// One bottle: a row per component it can take.
private struct BottleRow: View {
    @Bindable var model: AppModel
    /// The runner whose page shows the bottle: what games see is read as it
    /// runs the bottle.
    let runner: Runner
    let bottle: Bottle
    let downloadRow: ResultKey?

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack(spacing: 6) {
                Text(bottle.name).font(PageType.body.weight(.medium)).foregroundStyle(Palette.ink)
                Text(
                    "\(bottle.kindTitle(armBottles: runner.armBottles)) · "
                        + bottle.path.path(percentEncoded: false).abbreviatingHome
                )
                .font(PageType.secondary)
                .foregroundStyle(Palette.secondaryInk)
                .lineLimit(1)
                .truncationMode(.middle)
            }
            // Nothing else about a bottle is known while its settings cannot
            // be read, so the row says only why.
            if let note = bottle.unreadableNote {
                Note(text: note, symbol: "exclamationmark.triangle", tint: .orange)
            } else {
                GamesSeeCard(
                    model: model, runner: runner, seen: model.gamesSee(of: bottle, on: runner), compact: true)
            }
            ForEach(sections, id: \.self) { section in
                PatchRow(
                    title: section == .gptk ? "Game Porting Toolkit" : "DXMT",
                    summary: "NVIDIA DLLs in system32",
                    info: section == .gptk ? InfoText.gptkBottle : InfoText.dxmtBottle,
                    badge: badge(section),
                    eligibility: model.eligibility(of: bottle, in: section, on: runner),
                    isOn: Binding(
                        get: { model.isSelected(bottle.path, in: section, on: runner.path) },
                        set: { model.setSelected($0, bottle.path, in: section, on: runner.path) }),
                    canRestore: model.canRestore(bottle: bottle, in: section),
                    restoreDoes: AppModel.restoreDoesInBottle,
                    restoreWaits: model.waitsForPutBack(on: runner),
                    isBusy: model.run.isRunning,
                    queued: model.queuedNote(of: bottle.path, in: section, on: runner.path),
                    result: model.results[key(section)],
                    resultNotes: model.rowNotes(at: key(section)),
                    note: notes(section).first,
                    details: notes(section).dropFirst() + bottle.details(of: Self.copier(section)),
                    hidesReason: model.unavailableReason(section) != nil || model.isPutBackQueued(on: runner),
                    restore: { Task { await model.restore(bottle.path, in: section, on: runner.path) } }
                )
                if downloadRow == key(section), let download = model.download {
                    DownloadRow(model: model, progress: download.progress).padding(.leading, 22)
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
    }

    private var sections: [PatchSection] {
        PatchSection.allCases.filter { model.bottles(in: $0).contains(bottle) }
    }

    /// Where the row's last run is kept for this page.
    private func key(_ section: PatchSection) -> ResultKey {
        model.resultKey(of: bottle.path, in: section, on: runner.path)
    }

    /// The badge of an Arm bottle that keeps CrossOver's own DXMT.
    static let keepsCrossOversDXMT = "CrossOver's DXMT"

    private static func copier(_ section: PatchSection) -> DLLCopier {
        section == .gptk ? .gptk : .dxmt
    }

    /// The row's lines besides its reason: the first under it, the rest in
    /// its popover.
    private func notes(_ section: PatchSection) -> [String] {
        model.bottleNotes(of: bottle, in: section, on: runner)
    }

    private func badge(_ section: PatchSection) -> StateBadge {
        // A bottle that keeps what it has shows that, not files Cuvee
        // never meant to change.
        if case .keeps = model.eligibility(of: bottle, in: section, on: runner) {
            return StateBadge(text: Self.keepsCrossOversDXMT, symbol: "checkmark.circle", tint: .secondary)
        }
        let copier = Self.copier(section)
        if let other = bottle.replacement(of: copier) {
            return StateBadge(
                text: "Replaced by \(other.title)'s copy", symbol: "arrow.left.arrow.right", tint: .orange)
        }
        let files = section == .gptk ? bottle.gptkFiles : bottle.dxmtFiles
        return files.map { StateBadge.wine($0) }
            ?? StateBadge.component(
                section == .gptk ? bottle.gptk : bottle.dxmt, in: section, of: bottle.path, on: runner.path,
                model: model)
    }
}

/// A warning for the whole page: orange, in full, however long the
/// engine's sentence is.
struct PageWarning<Accessory: View>: View {
    let text: String
    @ViewBuilder var accessory: Accessory

    var body: some View {
        Label {
            VStack(alignment: .leading, spacing: 6) {
                Text(text).foregroundStyle(Palette.ink)
                accessory
            }
        } icon: {
            Image(systemName: "exclamationmark.triangle.fill").foregroundStyle(.orange)
        }
        .font(PageType.body)
        .lineSpacing(PageType.lineSpacing)
        .fixedSize(horizontal: false, vertical: true)
    }
}

extension PageWarning where Accessory == EmptyView {
    init(text: String) {
        self.init(text: text) { EmptyView() }
    }
}

/// What to do when macOS will not let Cuvee change a CrossOver's bundle: a
/// plain sentence, the button to the exact pane of System Settings with a
/// line on what to turn on there, and Check Again for afterwards.
struct AppManagementWarning: View {
    let model: AppModel
    let text: String

    var body: some View {
        PageWarning(text: text) {
            Text(AppModel.appManagementGuide)
                .font(PageType.secondary)
                .foregroundStyle(Palette.secondaryInk)
            HStack {
                Button("Open Settings") { model.openAppManagementSettings() }
                    .buttonStyle(.borderedProminent)
                Button("Check Again") { Task { await model.checkAgain() } }
                    .disabled(!model.canCheckAgain)
            }
            .controlSize(.small)
        }
    }
}

/// The note on Wine processes a removed runner left running, with the
/// button that ends exactly those, and why any could not be ended.
struct LeftoverWarning: View {
    let model: AppModel
    /// The processes the note lists and Force Quit ends.
    let processes: [WineProcess]
    let text: String

    var body: some View {
        let listed = processes
        PageWarning(text: text) {
            HStack(spacing: 8) {
                Button(listed.count == 1 ? "Force Quit It" : "Force Quit Them") {
                    Task { await model.forceQuit(listed) }
                }
                .controlSize(.small)
                .disabled(model.isForceQuitting || model.run.isRunning)
                .help("Ends only the processes listed here, without asking them to quit first.")
                if model.isForceQuitting {
                    ProgressView().controlSize(.small).accessibilityLabel("Force quitting")
                }
            }
            ForEach(model.forceQuitFailures(of: listed), id: \.self) { failure in
                Text(failure).font(PageType.secondary).foregroundStyle(.orange)
            }
        }
    }
}

/// The note on crash handlers closed games left running on a runner, with
/// the one button that ends exactly those, without asking, and why any
/// could not be ended.
struct HandlerWarning: View {
    let model: AppModel
    let runner: Runner
    let text: String

    var body: some View {
        let listed = model.handlers(shownOn: runner)
        PageWarning(text: text) {
            HStack(spacing: 8) {
                Button("Force Quit") {
                    Task { await model.forceQuit(listed, on: runner) }
                }
                .controlSize(.small)
                .disabled(model.isForceQuitting || model.run.isRunning)
                .help(
                    listed.count == 1
                        ? "Ends only this crash handler, without asking it to quit first."
                        : "Ends only these crash handlers, without asking them to quit first.")
                if model.isForceQuitting {
                    ProgressView().controlSize(.small).accessibilityLabel("Force quitting")
                }
            }
            ForEach(model.handlerFailures(of: runner), id: \.self) { failure in
                Text(failure).font(PageType.secondary).foregroundStyle(.orange)
            }
        }
    }
}

/// A runner's notes, most pressing first, in one card at the panel's foot
/// above the footer, on the footer's glass. Nothing at all when there is
/// no note.
struct RunnerNotesCard: View {
    let model: AppModel
    let runner: Runner

    var body: some View {
        let notes = model.notes(of: runner)
        if !notes.isEmpty {
            VStack(alignment: .leading, spacing: 12) {
                ForEach(notes, id: \.self) { note in
                    RunnerNoteView(model: model, runner: runner, note: note)
                }
            }
            .padding(PanelMetrics.notesPadding)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background {
                ZStack {
                    Rectangle().fill(.regularMaterial)
                    GlassTint()
                }
                .clipShape(.rect(cornerRadius: PanelMetrics.cornerRadius, style: .continuous))
            }
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier(AccessibilityID.runnerNotes)
            .padding(.horizontal, PanelMetrics.contentInset)
            .padding(.bottom, PanelMetrics.notesGap)
            .pageColumn()
        }
    }
}

/// One of a runner's notes, with the buttons that act on it.
private struct RunnerNoteView: View {
    let model: AppModel
    let runner: Runner
    let note: RunnerNote

    var body: some View {
        switch note {
        case .checkFailed(let text):
            PageWarning(text: text) {
                Button("Try Again") { Task { await model.checkAgain() } }
                    .controlSize(.small)
                    .disabled(model.run.isRunning || model.detection.isLoading)
            }
        case .busy(let text):
            Label(text, systemImage: "clock")
                .font(PageType.secondary)
                .foregroundStyle(Palette.secondaryInk)
                .fixedSize(horizontal: false, vertical: true)
        case .appManagement(let text):
            AppManagementWarning(model: model, text: text)
        case .blocker(let text):
            PageWarning(text: text)
        case .handlers(let text):
            HandlerWarning(model: model, runner: runner, text: text)
        case .leftover(let text):
            LeftoverWarning(model: model, processes: model.leftovers(shownOn: runner), text: text)
        }
    }
}
