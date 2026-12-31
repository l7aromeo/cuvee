import AppKit
import CuveeIdentifiers
import CuveeKit
import SwiftUI

/// What the runner rows say beside the engine's state, where a badge alone
/// is terse.
@MainActor
enum RunnerText {
    /// The runner's GPTK folders as found: D3DMetal version and the state of
    /// its GPU identity patch.
    static func gptkFoldersNote(_ folders: [GPTKFolder]) -> String? {
        guard !folders.isEmpty else { return nil }
        let parts = folders.map { folder in
            var facts: [String] = []
            if let version = folder.version { facts.append("D3DMetal \(version)") }
            if let identity = folder.identity {
                facts.append("identity " + StateBadge.wine(identity).text.lowercased())
            }
            return facts.isEmpty ? folder.name : "\(folder.name) (\(facts.joined(separator: ", ")))"
        }
        return "GPTK folders: " + parts.joined(separator: "; ")
    }

    /// Why Restore is missing from a GPTK Cuvee installed: nothing of
    /// CrossOver's own was there to keep.
    static func gptkOriginalNote(_ runner: Runner) -> String? {
        guard case .installed = runner.gptk, runner.gptkOriginalKept == false else { return nil }
        return "CrossOver's own GPTK was not kept, because another tool had replaced it first, so it cannot be "
            + "restored. Reinstall CrossOver to get it back."
    }

    /// Version · Wine version · location, as one line.
    static func detail(of runner: Runner) -> String {
        var parts = runner.version.map { [$0] } ?? []
        if let wine = runner.wineVersion { parts.append("Wine \(wine)") }
        parts.append(runner.path.path(percentEncoded: false).abbreviatingHome)
        return parts.joined(separator: " · ")
    }
}

/// What a family's bottles say of the GPU identity: they are not ticked on
/// their own but follow the install patched, so the GPU identity row tells
/// of them.
@MainActor
enum BottleIdentityText {
    /// Every bottle the runner's own last identity run failed on or left
    /// alone, one per line, for the row's own line.
    static func problem(_ model: AppModel, _ runner: Runner) -> String? {
        let problems = model.identityBottleProblems(of: runner)
        return problems.isEmpty ? nil : problems.joined(separator: "\n")
    }

    /// One sentence for the info popover on what each bottle reports.
    static func summary(_ model: AppModel, _ runner: Runner) -> String? {
        let kind = runner.kind
        let parts = model.runnableBottles(on: runner).map { bottle in
            switch bottle.identity {
            case .set: "\(bottle.name) reports the same card"
            case .ownValues(let keys): "\(bottle.name) keeps its own \(keys.joined(separator: ", "))"
            case .partial(let missing): "\(bottle.name) is partly set, missing \(missing.joined(separator: ", "))"
            case .notSet: "\(bottle.name) reports the Apple GPU"
            case .notApplicable(let reason): "\(bottle.name): \(reason)"
            }
        }
        guard !parts.isEmpty else { return nil }
        return "\(kind.title) bottles follow this patch. " + parts.joined(separator: "; ") + "."
    }
}

/// The card a runner is to report: the two most asked for first, then the
/// rest. Every card offered has its identity cited end to end. Under it, what
/// a pick does and does not do, so a bigger card is not taken for speed.
struct CardPicker: View {
    @Bindable var model: AppModel
    let runner: Runner

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            Picker(
                "Card",
                selection: Binding(
                    get: { model.card(for: runner) },
                    set: { card in Task { await model.pick(card, for: runner) } })
            ) {
                ForEach(CuveeKit.Card.featured, id: \.self) { Text($0.title).tag($0) }
                Divider()
                ForEach(CuveeKit.Card.others, id: \.self) { Text($0.title).tag($0) }
            }
            .accessibilityIdentifier(AccessibilityID.cardPicker)
            .waits(with: runner, in: model)
            Group {
                Text(Self.whatItDoes)
                if model.card(for: runner) == .rtx5090 {
                    Text(Self.newestCard)
                }
            }
            .font(PageType.secondary)
            .foregroundStyle(Palette.secondaryInk)
            .fixedSize(horizontal: false, vertical: true)
        }
    }

    /// Said under the picker, so a bigger card is not mistaken for speed.
    static let whatItDoes =
        "Changes only what games are told; it doesn't make anything faster. RTX 4090 suits most games."

    /// Said when the newest card is picked: games offer DLSS features by
    /// the card's generation.
    static let newestCard = "Some games may then offer DLSS features the Mac can't run."
}

/// The GPTK versions Apple offers, or why there are none, in the engine's
/// words. Each runner has its own pick.
struct GPTKVersionPicker: View {
    @Bindable var model: AppModel
    /// The page the picker is on: a pick queues its runner's install.
    let runner: Runner

    var body: some View {
        switch model.gptkVersions {
        case .idle:
            if model.sessionCheck == .waitingForKeychain, let status = model.accountStatus {
                Note(text: status, symbol: "key", tint: .secondary)
                    .padding(.leading, -22)
            } else if model.sessionCheck == .done, model.appleSession == nil {
                HStack {
                    Note(
                        text: "Sign in with your Apple Developer account to list Apple's versions.",
                        symbol: "person.crop.circle.badge.questionmark", tint: .secondary
                    )
                    .padding(.leading, -22)
                    Spacer()
                    Button("Sign In…") { model.requestSignIn() }
                        .controlSize(.small)
                        .disabled(model.run.isRunning)
                }
            }
        case .loading:
            LabeledContent("Version") { ProgressView().controlSize(.small) }
        case .signInNeeded(let message):
            HStack {
                Note(text: message, symbol: "person.crop.circle.badge.exclamationmark", tint: .orange)
                    .padding(.leading, -22)
                Spacer()
                Button("Sign In Again…") { model.requestSignIn() }
                    .controlSize(.small)
                    .disabled(model.run.isRunning)
            }
        case .notEntitled(let message):
            failure(message, symbol: "lock.fill", tint: .orange)
        case .noneListed(let message):
            failure(message, symbol: "tray", tint: .secondary)
        case .failed(let message):
            failure(message, symbol: "exclamationmark.octagon.fill", tint: .red)
        case .loaded:
            // The default, Apple's newest, is listed once at the top; then
            // the rest of the versions offered.
            let offered = model.gptkPickerVersions
            Picker(
                "Version",
                selection: Binding(
                    get: { model.gptkPickerChoice(of: runner) },
                    set: { model.pickGPTKVersion($0, for: runner) })
            ) {
                if let latest = offered.first {
                    Text("Latest (\(latest.version))").tag(String?.none)
                }
                Divider()
                ForEach(offered.dropFirst()) { version in
                    Text(label(version)).tag(Optional(version.id))
                }
            }
            .waits(with: runner, in: model)
        }
    }

    private func failure(_ message: String, symbol: String, tint: Color) -> some View {
        HStack(alignment: .firstTextBaseline) {
            Note(text: message, symbol: symbol, tint: tint).padding(.leading, -22)
            Spacer()
            Button("Try Again") { Task { await model.loadGPTKVersions() } }
                .controlSize(.small)
                .disabled(model.run.isRunning)
        }
    }

    private func label(_ version: GPTKVersion) -> String {
        guard let date = version.published else { return version.version }
        return "\(version.version) · \(date.formatted(date: .abbreviated, time: .omitted))"
    }
}

/// A download while it runs, under the row it is for, with a way to stop it.
struct DownloadRow: View {
    let model: AppModel
    let progress: DownloadProgress

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                // Without a known size the bar does not pretend to know
                // how far along it is.
                if let fraction = progress.fraction {
                    ProgressView(value: fraction).accessibilityLabel("Downloading")
                } else {
                    ProgressView().progressViewStyle(.linear).accessibilityLabel("Downloading")
                }
                Button(model.isCancelling ? "Cancelling…" : "Cancel") { model.cancelRun() }
                    .controlSize(.small)
                    .disabled(model.isCancelling)
            }
            Text(DownloadText.amount(progress)).font(.caption).foregroundStyle(Palette.secondaryInk).monospacedDigit()
        }
    }
}

/// How much of a download has come, as the rows and the footer say it.
enum DownloadText {
    static func amount(_ progress: DownloadProgress) -> String {
        let received = progress.received.formatted(.byteCount(style: .file))
        guard let total = progress.total else { return "\(received) downloaded" }
        return "\(received) of \(total.formatted(.byteCount(style: .file)))"
    }
}

/// Apple's terms, asked for once before the first GPTK download.
struct GPTKTermsSheet: View {
    let answer: (Bool) -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Apple's terms for the Game Porting Toolkit").font(.headline)
            Text(InfoText.gptkTerms).fixedSize(horizontal: false, vertical: true)
            Link("Read Apple's terms", destination: GPTKTerms.url)
            HStack {
                Spacer()
                Button("Don't Download") { answer(false) }
                    .keyboardShortcut(.cancelAction)
                Button("Accept and Download") { answer(true) }
                    .keyboardShortcut(.defaultAction)
            }
        }
        .padding(20)
        .frame(width: 440)
    }
}

/// Apple's licence for one GPTK build, shown before Apply installs it.
/// Agree installs the build and is kept for it; Cancel leaves it out.
struct GPTKLicenceSheet: View {
    let question: GPTKLicenceQuestion
    let answer: (Bool) -> Void

    /// The text's area: tall enough to read a page of the licence at once.
    private static let textHeight: CGFloat = 340
    /// Wide enough for the licence's lines to read as a document.
    private static let width: CGFloat = 560

    var body: some View {
        let licence = LicenceText.styled(question.rtf)
        VStack(alignment: .leading, spacing: 12) {
            Text(AppModel.gptkLicenceTitle(question.version.version)).font(.headline)
            if let licence {
                Text(AppModel.gptkLicenceLine).fixedSize(horizontal: false, vertical: true)
                LicenceTextView(text: licence)
                    .frame(height: Self.textHeight)
                    .clipShape(RoundedRectangle(cornerRadius: 6))
            } else {
                // The sheet cannot show what the user would agree to, so it
                // offers no Agree.
                Text(AppModel.gptkLicenceUnreadable(question.version.version))
                    .fixedSize(horizontal: false, vertical: true)
            }
            HStack {
                Spacer()
                Button("Cancel") { answer(false) }
                    .keyboardShortcut(.cancelAction)
                if licence != nil {
                    Button("Agree") { answer(true) }
                        .keyboardShortcut(.defaultAction)
                }
            }
        }
        .padding(20)
        .frame(width: Self.width)
    }
}

/// The licence question as a sheet's item: one sheet per build asked
/// about.
struct LicenceSheetItem: Identifiable {
    let question: GPTKLicenceQuestion
    var id: String { question.build }
}

/// A licence's text, read-only and selectable, scrolling inside its frame.
/// Return and Esc answer the sheet even once the text is clicked into.
struct LicenceTextView: NSViewRepresentable {
    let text: NSAttributedString

    /// Room between the text and the edge of its area.
    private static let inset = NSSize(width: 10, height: 10)

    func makeNSView(context: Context) -> NSScrollView {
        let scroll = SheetTextView.scrollableTextView()
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true
        if let view = scroll.documentView as? NSTextView {
            view.isEditable = false
            view.isSelectable = true
            view.drawsBackground = true
            view.backgroundColor = .textBackgroundColor
            view.textContainerInset = Self.inset
            view.textStorage?.setAttributedString(text)
        }
        return scroll
    }

    func updateNSView(_ scroll: NSScrollView, context: Context) {
        guard let view = scroll.documentView as? NSTextView, view.attributedString() != text else { return }
        view.textStorage?.setAttributedString(text)
    }
}

/// A runner's DXMT build picker and Direct3D 12 switch: each runner has
/// its own pick.
struct DXMTControls: View {
    @Bindable var model: AppModel
    /// The page's runner: a pick queues its install. Yaagl's launcher has
    /// no use for Direct3D 12.
    let runner: Runner

    var body: some View {
        buildPicker
        if model.dxmtBuilds.value != nil {
            switch runner.kind {
            case .crossover: d3d12
            case .yaagl:
                Note(text: AppModel.yaaglD3D12, symbol: "info.circle", tint: .secondary).padding(.leading, -22)
            }
        }
    }

    /// The switch: what is on disk until a DXMT change is queued, then
    /// what that change does. Turning it away from the disk queues DXMT on
    /// this page's runner. When the chosen build cannot take it, why and
    /// the way to a build that can.
    private var d3d12: some View {
        SwitchRow(
            title: "Direct3D 12", info: InfoText.dxmtD3D12,
            isOn: Binding(
                get: { model.dxmtD3D12Shown(for: runner) }, set: { model.pickDXMTD3D12($0, for: runner) }),
            isHeld: !model.canPickDXMTD3D12(for: runner), hint: model.dxmtD3D12Hint(for: runner),
            identifier: AccessibilityID.dxmtD3D12Switch
        ) {
        } lines: {
            if case .unavailable(let reason) = model.dxmtD3D12Eligibility(for: runner) {
                HStack(alignment: .firstTextBaseline) {
                    Note(text: reason, symbol: "info.circle", tint: .secondary).padding(.leading, -22)
                    Spacer()
                    if let build = model.dxmtD3D12Build(for: runner) {
                        Button("Use \(build.shortName) from main") { model.chooseDXMTD3D12Build(for: runner) }
                            .controlSize(.small)
                            .waits(
                                with: runner, in: model,
                                help:
                                    "Choose \(build.shortName), the newest build of main with Direct3D 12, and turn it on."
                            )
                    }
                }
            }
        }
    }

    private static func day(_ date: Date) -> String {
        date.formatted(.dateTime.day().month())
    }

    private func label(of release: DXMTBuild, newest: DXMTBuild?) -> String {
        release == newest
            ? "Latest stable (\(release.shortName))" : "\(release.shortName) · \(Self.day(release.date))"
    }

    @ViewBuilder private var buildPicker: some View {
        switch model.dxmtBuilds {
        case .idle, .loading:
            LabeledContent("Build") { ProgressView().controlSize(.small) }
        case .failed(let message):
            HStack(alignment: .firstTextBaseline) {
                Note(
                    text: "Could not list DXMT's builds. \(message)", symbol: "wifi.exclamationmark", tint: .orange
                )
                .padding(.leading, -22)
                Spacer()
                Button("Try Again") { Task { await model.loadDXMTBuilds() } }
                    .controlSize(.small)
                    .disabled(model.run.isRunning)
            }
        case .loaded:
            // The default, the newest release, carries nil and is listed
            // first among the releases. With no release, a build must be
            // picked; so must one for a runner on a build DXMT no longer
            // lists, where any choice, the default included, is a change.
            let fallback = model.defaultDXMTBuild
            let stable = model.dxmtStableBuilds
            let recent = model.dxmtRecentBuilds
            Picker(
                "Build",
                selection: Binding(
                    get: { model.dxmtPickerChoice(of: runner) }, set: { model.pickDXMTBuild($0, for: runner) })
            ) {
                if model.awaitsDXMTBuild(for: runner) {
                    Text("Choose a build").tag(Optional(AppModel.unchosenDXMTBuild))
                } else if fallback == nil {
                    Text("Choose a build").tag(String?.none)
                }
                if !stable.isEmpty {
                    Section("Stable") {
                        ForEach(stable) { build in
                            Text(label(of: build, newest: stable.first))
                                .tag(build == fallback ? String?.none : Optional(build.id))
                        }
                    }
                }
                if !recent.isEmpty {
                    Section("Recent builds of main") {
                        ForEach(recent) { build in
                            let mark = model.dxmtBuildMark(build, for: runner).map { " · \($0)" } ?? ""
                            Text("\(build.shortName) · \(Self.day(build.date))\(mark) · \(build.subject)")
                                .tag(Optional(build.id))
                        }
                    }
                }
            }
            .accessibilityIdentifier(AccessibilityID.dxmtBuildPicker)
            .waits(with: runner, in: model)
        }
    }
}

/// The first line of a component the engine cannot serve yet, saying so.
struct NotYetNote: View {
    let text: String

    var body: some View {
        Label(text, systemImage: "hourglass")
            .font(.callout)
            .foregroundStyle(Palette.secondaryInk)
            .fixedSize(horizontal: false, vertical: true)
    }
}

extension String {
    /// The path with the home folder written as ~ and no trailing slash, as
    /// Finder users read it.
    var abbreviatingHome: String {
        let path = count > 1 && hasSuffix("/") ? String(dropLast()) : self
        return path.replacingHome
    }

    private var replacingHome: String {
        let home = FileManager.default.homeDirectoryForCurrentUser.path(percentEncoded: false)
        let trimmedHome = home.hasSuffix("/") ? String(home.dropLast()) : home
        return hasPrefix(trimmedHome + "/") ? "~" + dropFirst(trimmedHome.count) : self
    }
}

/// A CrossOver's Fixes and features row: fixes for games that CrossOver's
/// own files make possible, each a switch. No checkbox: its title starts
/// where the other rows' checkboxes do, so it reads as their peer, and
/// stands alone. Each switch sits under it at the other rows' control
/// indent, as Direct3D 12 sits under DXMT, with its own info, its own badge
/// saying what the engine read from disk, and its own line under it.
struct FixesAndFeaturesRow: View {
    @Bindable var model: AppModel
    let runner: Runner

    static let title = "Fixes and features"
    static let summary = "What games see of Wine"

    /// The switches this runner offers, in order.
    private var sections: [PatchSection] {
        AppModel.switchSections.filter {
            model.switchState($0, of: runner) != nil && ($0 != .framePacing || model.framePacingShown(for: runner))
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(Self.title).font(PageType.body).foregroundStyle(Palette.ink)
                .padding(.vertical, 2)
            ForEach(sections, id: \.self) { section in
                // Pacing sits under multi frame generation, a step further in.
                RunnerSwitch(model: model, runner: runner, section: section)
                    .padding(.leading, section == .framePacing ? 44 : 22)
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 12)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(AccessibilityID.fixesAndFeaturesRow)
    }
}

/// How much each game may keep, under the shader cache switch while it is
/// on. It shows the queued size, otherwise the one on disk.
struct ShaderCacheSizePicker: View {
    @Bindable var model: AppModel
    let runner: Runner
    let shown: ShaderCacheSize

    private static let name = "Size for each game"

    var body: some View {
        HStack(spacing: 6) {
            Text("Up to")
            Picker(
                Self.name,
                selection: Binding(get: { shown }, set: { model.pickShaderCacheSize($0, for: runner) })
            ) {
                ForEach(ShaderCacheSize.all, id: \.self) { Text($0.title).tag($0) }
            }
            .labelsHidden()
            .fixedSize()
            .disabled(!model.canPickShaderCacheSize(for: runner))
            .accessibilityLabel(Self.name)
            .accessibilityIdentifier(AccessibilityID.shaderCacheSize)
            Text("for each game")
        }
        .foregroundStyle(Palette.secondaryInk)
    }
}

/// The chips under a Fixes and features switch, which say what it reaches:
/// quiet tags in the tone of the page, never a border.
private struct ReachChips: View {
    let chips: [String]

    var body: some View {
        HStack(spacing: 6) {
            ForEach(chips, id: \.self) { chip in
                Text(chip)
                    .font(PageType.secondary)
                    .foregroundStyle(Palette.secondaryInk)
                    .lineLimit(1)
                    .fixedSize()
                    .padding(.horizontal, 8)
                    .padding(.vertical, 2)
                    .background(Color.secondary.opacity(Self.fill), in: .capsule)
            }
        }
    }

    /// The chip's fill, as faint as a GPU card chip's.
    static let fill = 0.15
}

/// One switch of the Fixes and features row: what the disk holds until a
/// change is queued, then that change; its badge says what the disk holds,
/// with a button beside it where that is not whole or not this version's,
/// chips under its title the bottles and layer it reaches, its line under
/// those the queued change, how the last run ended or why it
/// cannot be turned, and a last line each file it leaves as shipped.
struct RunnerSwitch: View {
    @Bindable var model: AppModel
    let runner: Runner
    let section: PatchSection

    private var title: String { section.title }
    private var key: ResultKey { ResultKey(section, runner.path) }
    private var hint: String? { model.switchHint(section, for: runner) }
    private var badge: StateBadge {
        let state = model.switchState(section, of: runner) ?? .missing
        // Paced frames are the default and need no line in bin/wine.
        if section == .framePacing, state == .original {
            return StateBadge(text: AppModel.framePacingDefaultBadge, symbol: "checkmark.circle", tint: .secondary)
        }
        return StateBadge.gameSwitch(state, size: model.switchSizeOnDisk(section, of: runner))
    }

    private var info: String {
        switch section {
        case .launcherEnv: InfoText.launcherEnv
        case .cpuFeatures: InfoText.cpuFeatures
        case .videoDecoder: InfoText.videoDecoder
        case .shaderCache: InfoText.shaderCache
        case .rayTracing: InfoText.rayTracing
        case .frameGeneration: InfoText.frameGeneration
        case .framePacing: InfoText.framePacing
        case .wineloader, .wine, .gptk, .dxmt: InfoText.wineloader
        }
    }

    private var ids: (toggle: String, badge: String, line: String, reach: String) {
        switch section {
        case .launcherEnv:
            (
                AccessibilityID.launcherEnvSwitch, AccessibilityID.launcherEnvBadge, AccessibilityID.launcherEnvLine,
                AccessibilityID.launcherEnvReach
            )
        case .cpuFeatures:
            (
                AccessibilityID.cpuFeaturesSwitch, AccessibilityID.cpuFeaturesBadge, AccessibilityID.cpuFeaturesLine,
                AccessibilityID.cpuFeaturesReach
            )
        case .videoDecoder:
            (
                AccessibilityID.videoDecoderSwitch, AccessibilityID.videoDecoderBadge,
                AccessibilityID.videoDecoderLine, AccessibilityID.videoDecoderReach
            )
        case .shaderCache:
            (
                AccessibilityID.shaderCacheSwitch, AccessibilityID.shaderCacheBadge, AccessibilityID.shaderCacheLine,
                AccessibilityID.shaderCacheReach
            )
        case .rayTracing:
            (
                AccessibilityID.rayTracingSwitch, AccessibilityID.rayTracingBadge, AccessibilityID.rayTracingLine,
                AccessibilityID.rayTracingReach
            )
        case .frameGeneration:
            (
                AccessibilityID.frameGenerationSwitch, AccessibilityID.frameGenerationBadge,
                AccessibilityID.frameGenerationLine, AccessibilityID.frameGenerationReach
            )
        case .framePacing:
            (
                AccessibilityID.framePacingSwitch, AccessibilityID.framePacingBadge,
                AccessibilityID.framePacingLine, AccessibilityID.framePacingReach
            )
        case .wineloader, .wine, .gptk, .dxmt:
            (
                AccessibilityID.wineloaderSwitch, AccessibilityID.wineloaderBadge, AccessibilityID.wineloaderLine,
                AccessibilityID.wineloaderReach
            )
        }
    }

    var body: some View {
        SwitchRow(
            title: title, info: info,
            isOn: Binding(
                get: { model.switchShown(section, for: runner) },
                set: { model.setSwitchShown($0, section, for: runner) }),
            isHeld: !model.canChangeSwitch(section, for: runner), hint: hint, identifier: ids.toggle
        ) {
            badge.accessibilityIdentifier(ids.badge)
            if let update = model.switchUpdate(section, for: runner) {
                Button(update.title) { model.toggleSwitchUpdate(section, for: runner) }
                    .controlSize(.small)
                    .disabled(update.hint != nil)
                    .help(update.hint ?? "")
                    .accessibilityLabel("\(update.title) \(title)")
                    .accessibilityHint(update.hint ?? "")
                    .accessibilityIdentifier(AccessibilityID.switchUpdate)
            }
        } lines: {
            if let spoken = model.switchReachSpoken(section, of: runner) {
                ReachChips(chips: model.switchChips(section, of: runner))
                    .accessibilityElement(children: .ignore)
                    .accessibilityLabel(spoken)
                    .accessibilityIdentifier(ids.reach)
            }
            if section == .shaderCache, let size = model.shaderCacheSizeShown(for: runner) {
                ShaderCacheSizePicker(model: model, runner: runner, shown: size)
            }
            if section == .framePacing {
                ForEach(model.framePacingNotes(for: runner), id: \.self) { note in
                    Note(text: note, symbol: "info.circle", tint: .secondary).padding(.leading, -22)
                        .accessibilityElement(children: .contain)
                        .accessibilityIdentifier(AccessibilityID.framePacingNote)
                }
            }
            if section == .frameGeneration {
                ForEach(model.frameGenerationNotes(for: runner), id: \.self) { note in
                    Note(text: note, symbol: "info.circle", tint: .secondary).padding(.leading, -22)
                        .accessibilityElement(children: .contain)
                        .accessibilityIdentifier(AccessibilityID.frameGenerationNote)
                }
            }
            // A note insets its symbol past a checkbox; here the symbol
            // lines up with the title.
            if let line {
                line.padding(.leading, -22)
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier(ids.line)
            }
            ForEach(model.switchWarnings(section, for: runner), id: \.self) { warning in
                Note(text: warning, symbol: "exclamationmark.triangle", tint: .orange).padding(.leading, -22)
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier(warningIdentifier)
            }
            ForEach(model.switchLeftAsShipped(section, of: runner), id: \.self) { left in
                Note(text: left, symbol: "info.circle", tint: .secondary).padding(.leading, -22)
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier(AccessibilityID.switchLeftAsShipped)
            }
        }
    }

    /// The identifier of the switch's warnings; only these switches have any.
    private var warningIdentifier: String {
        switch section {
        case .rayTracing: AccessibilityID.rayTracingWarning
        case .frameGeneration: AccessibilityID.frameGenerationWarning
        default: AccessibilityID.shaderCacheWarning
        }
    }

    /// The most pressing line: a change queued now, then how the last run
    /// ended, then why the switch cannot be turned or its button waits,
    /// unless the page says that already.
    private var line: Note? {
        if let queued = model.queuedNote(of: runner.path, in: section) {
            return Note(text: queued, symbol: "arrow.right.circle.fill", tint: Palette.goldInk)
        }
        if let result = model.results[key] {
            return ResultLine.note(for: result, saying: model.rowNotes(at: key))
        }
        if !model.pageSaysWhy(of: runner), case .unavailable(let reason) = model.eligibility(of: runner, in: section) {
            return Note(text: reason, symbol: "exclamationmark.triangle", tint: .orange)
        }
        if let held = model.switchUpdateHeld(section, for: runner) {
            return Note(text: held, symbol: "exclamationmark.triangle", tint: .orange)
        }
        return nil
    }
}
