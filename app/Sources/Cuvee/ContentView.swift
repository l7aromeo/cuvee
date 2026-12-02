import CuveeKit
import SwiftUI

struct ContentView: View {
    @Bindable var model: AppModel
    @State private var isLogShown = false

    var body: some View {
        VStack(spacing: 0) {
            if model.isSampleData {
                Banner(
                    text: "Sample data. Nothing on this Mac was checked or will be changed.",
                    symbol: "theatermasks", tint: .purple)
            }
            Form {
                if let failure = model.detection.failure {
                    Section {
                        Note(text: "Could not check this Mac: \(failure)", symbol: "exclamationmark.octagon.fill", tint: .red)
                            .padding(.leading, -22)
                        Button("Try Again") { Task { await model.refresh() } }
                    }
                }
                WineSection(model: model)
                GPTKSection(model: model)
                DXMTSection(model: model)
            }
            .formStyle(.grouped)
            .overlay {
                if model.detection.isLoading, model.runners.isEmpty {
                    ProgressView("Checking this Mac…")
                        .padding()
                        .background(.regularMaterial, in: .rect(cornerRadius: 10))
                }
            }
            ActionBar(model: model, isLogShown: $isLogShown)
        }
        .frame(minWidth: 600, idealWidth: 660, minHeight: 640, idealHeight: 780)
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
        .sheet(isPresented: $isLogShown) {
            LogView(lines: model.log)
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
}

/// The first line of a section the engine cannot serve yet, saying so.
struct SectionNote: View {
    let text: String

    var body: some View {
        Label(text, systemImage: "hourglass")
            .font(.callout)
            .foregroundStyle(.secondary)
            .fixedSize(horizontal: false, vertical: true)
    }
}

/// A strip across the top of the window.
struct Banner: View {
    let text: String
    let symbol: String
    let tint: Color

    var body: some View {
        Label(text, systemImage: symbol)
            .font(.callout)
            .frame(maxWidth: .infinity)
            .padding(.vertical, 6)
            .foregroundStyle(tint)
            .background(tint.opacity(0.12))
    }
}

/// The rows of one section that are installs, with their checkbox binding.
private struct RunnerRows: View {
    let model: AppModel
    let section: PatchSection
    let info: (Runner) -> String
    let badge: (Runner) -> StateBadge

    var body: some View {
        ForEach(model.runners(in: section), content: row)
    }

    private func row(_ runner: Runner) -> some View {
        PatchRow(
                title: runner.name,
                detail: detail(of: runner),
                info: info(runner),
                badge: badge(runner),
                eligibility: model.eligibility(of: runner, in: section),
                isOn: Binding(
                    get: { model.isSelected(runner.path, in: section) },
                    set: { model.setSelected($0, runner.path, in: section) }),
                canRestore: model.canRestore(runner: runner, in: section),
                isBusy: model.run.isRunning,
                result: model.results[ResultKey(section, runner.path)],
                note: note(for: runner),
                hidesReason: model.unavailableReason(section) != nil,
                restore: { Task { await model.restore(runner.path, in: section) } }
            )
    }

    private func note(for runner: Runner) -> String? {
        let said = model.resultNotes[ResultKey(section, runner.path)] ?? []
        switch section {
        case .wine: return Self.lines([Self.wineNote(runner.wine)] + runner.wineDetails + said)
        case .gptk: return Self.lines([Self.gptkFoldersNote(runner.gptkFolders), Self.gptkOriginalNote(runner)] + said)
        case .dxmt: return Self.lines(runner.dxmtNotes + said)
        }
    }

    /// Lines for one note, or none when there is nothing to say.
    static func lines(_ lines: [String?]) -> String? {
        let present = lines.compactMap { $0 }
        return present.isEmpty ? nil : present.joined(separator: "\n")
    }

    /// The runner's GPTK folders as found: D3DMetal version and the state of
    /// its GPU identity patch.
    static func gptkFoldersNote(_ folders: [GPTKFolder]) -> String? {
        guard !folders.isEmpty else { return nil }
        let parts = folders.map { folder in
            var facts: [String] = []
            if let version = folder.version { facts.append("D3DMetal \(version)") }
            if let identity = folder.identity { facts.append("identity " + StateBadge.wine(identity).text.lowercased()) }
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

    /// What a Wine state means for the user, where the badge alone is terse.
    static func wineNote(_ state: PatchState) -> String? {
        switch state {
        case .patchedEarlierIdentity:
            "Patched by the earlier scripts (driver 621.24). Applying moves it to the RTX 5090 with driver 999.99."
        case .partlyPatched: "Some of its files are patched and others not. Applying finishes the job."
        case .patchedUnsigned: "Patched, but not signed: CrossOver cannot load it. Apply signs it."
        default: nil
        }
    }

    private func detail(of runner: Runner) -> String {
        var parts = runner.version.map { [$0] } ?? []
        if let wine = runner.wineVersion { parts.append("Wine \(wine)") }
        parts.append(runner.path.path(percentEncoded: false).abbreviatingHome)
        return parts.joined(separator: " · ")
    }
}

/// The bottles of one runner family in the Wine section: whether each
/// reports the same card as its Wine, and how the last run ended for each.
/// They are not ticked on their own; they follow the install patched.
private struct BottleIdentityRow: View {
    let model: AppModel
    let kind: RunnerKind

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("\(kind.title) bottles")
                .font(.caption.weight(.medium))
                .foregroundStyle(.secondary)
            ForEach(model.bottles.filter { $0.runner == kind }) { bottle in
                line(bottle).padding(.leading, -22)
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
    }

    @ViewBuilder private func line(_ bottle: Bottle) -> some View {
        switch model.results[ResultKey(.wine, bottle.path)] {
        case .failed(let why):
            Note(text: "\(bottle.name): failed: \(why)", symbol: "xmark.octagon.fill", tint: .red)
        case .refused(let why):
            Note(text: "\(bottle.name): left alone: \(why)", symbol: "hand.raised.fill", tint: .orange)
        default:
            identityNote(bottle)
        }
    }

    private func identityNote(_ bottle: Bottle) -> Note {
        switch bottle.identity {
        case .set:
            Note(text: "\(bottle.name): reports the same card", symbol: "checkmark.circle", tint: .green)
        case .ownValues(let keys):
            Note(
                text: "\(bottle.name): keeps its own \(keys.joined(separator: ", "))",
                symbol: "person.crop.circle", tint: .blue)
        case .partial(let missing):
            Note(
                text: "\(bottle.name): partly set, missing \(missing.joined(separator: ", "))",
                symbol: "circle.lefthalf.filled", tint: .orange)
        case .notSet:
            Note(text: "\(bottle.name): reports the Apple GPU", symbol: "circle.dashed", tint: .secondary)
        case .notApplicable(let reason):
            Note(text: "\(bottle.name): \(reason)", symbol: "minus.circle", tint: .secondary)
        }
    }
}

/// The rows of one section that are bottles.
private struct BottleRows: View {
    let model: AppModel
    let section: PatchSection
    let info: String
    let badge: (Bottle) -> StateBadge
    var note: (Bottle) -> String? = { _ in nil }

    var body: some View {
        ForEach(model.bottles(in: section)) { bottle in
            PatchRow(
                title: bottle.name,
                detail: "\(bottle.backend.title) bottle · \(bottle.path.path(percentEncoded: false).abbreviatingHome)",
                info: info,
                badge: badge(bottle),
                eligibility: model.eligibility(of: bottle, in: section),
                isOn: Binding(
                    get: { model.isSelected(bottle.path, in: section) },
                    set: { model.setSelected($0, bottle.path, in: section) }),
                canRestore: model.canRestore(bottle: bottle, in: section),
                isBusy: model.run.isRunning,
                result: model.results[ResultKey(section, bottle.path)],
                note: note(bottle),
                hidesReason: model.unavailableReason(section) != nil,
                restore: { Task { await model.restore(bottle.path, in: section) } }
            )
        }
    }
}

private struct WineSection: View {
    let model: AppModel

    var body: some View {
        Section {
            RunnerRows(
                model: model, section: .wine,
                info: { InfoText.wine($0.kind) },
                badge: { StateBadge.wine($0.wine) })
            if model.detection.value != nil {
                // Ids are prefixed: rows of one section share one identity
                // space, and a family can be missing yet have bottles.
                ForEach(missingKinds, id: \.missingRowID) { kind in
                    NotFoundRow(title: kind.title, detail: searchedPlace(kind), info: InfoText.wine(kind))
                }
            }
            ForEach(model.wineBottleFamilies, id: \.bottlesRowID) { kind in
                BottleIdentityRow(model: model, kind: kind)
            }
        } header: {
            SectionHeader(title: "Patch Wine", info: InfoText.wineSection) {
                Button("Choose App…") {
                    Task { if let url = await OpenPanel.chooseApp() { await model.addRunner(at: url) } }
                }
                .controlSize(.small)
                .disabled(model.run.isRunning)
            }
        }
    }

    private var missingKinds: [RunnerKind] {
        RunnerKind.allCases.filter { kind in !model.runners.contains { $0.kind == kind } }
    }

    private func searchedPlace(_ kind: RunnerKind) -> String {
        switch kind {
        case .crossover: "Looked for CrossOver and CrossOver Preview in /Applications"
        case .yaagl: "Looked in ~/Library/Application Support"
        }
    }
}

private struct GPTKSection: View {
    @Bindable var model: AppModel

    var body: some View {
        Section {
            if let reason = model.unavailableReason(.gptk) { SectionNote(text: reason) }
            account
            if model.unavailableReason(.gptk) == nil { listing }
            if let progress = model.progress { DownloadRow(model: model, progress: progress) }
            RunnerRows(
                model: model, section: .gptk,
                info: { _ in InfoText.gptkInstall },
                badge: { StateBadge.component($0.gptk, wanted: model.chosenGPTKVersion?.version) })
            BottleRows(
                model: model, section: .gptk, info: InfoText.gptkBottle,
                badge: { bottle in
                    bottle.gptkFiles.map(StateBadge.wine)
                        ?? StateBadge.component(bottle.gptk, wanted: model.chosenGPTKVersion?.version)
                },
                note: { RunnerRows.lines($0.gptkDetails) })
            if model.detection.value != nil,
                model.runners(in: .gptk).isEmpty, model.bottles(in: .gptk).isEmpty
            {
                Note(text: "No CrossOver install or D3DMetal bottle found.", symbol: "magnifyingglass", tint: .secondary)
                    .padding(.leading, -22)
            }
        } header: {
            SectionHeader(title: "Patch GPTK", info: InfoText.gptkSection) {
                ChooseBottleButton(model: model)
            }
        }
    }

    @ViewBuilder private var account: some View {
        HStack(spacing: 8) {
            Image(systemName: model.appleSession == nil ? "person.crop.circle.badge.questionmark" : "person.crop.circle.badge.checkmark")
                .font(.title2)
                .foregroundStyle(model.appleSession == nil ? Color.secondary : Color.green)
                .accessibilityHidden(true)
            VStack(alignment: .leading, spacing: 1) {
                Text(model.appleSession == nil ? "Apple Developer account" : "Signed in to Apple Developer")
                Text(accountDetail).font(.caption).foregroundStyle(.secondary)
            }
            InfoButton(subject: "Apple Developer account", text: InfoText.appleAccount)
            Spacer()
            if model.appleSession == nil {
                Button(signInTitle) { model.requestSignIn() }
                    .disabled(model.run.isRunning || model.unavailableReason(.gptk) != nil)
            } else {
                Button("Sign Out") { model.signOut() }
                    .disabled(model.run.isRunning)
            }
        }
    }

    private var signInTitle: String {
        if case .signInNeeded = model.gptkVersions { return "Sign In Again…" }
        return "Sign In…"
    }

    private var accountDetail: String {
        guard let session = model.appleSession else { return "Needed to download the toolkit from Apple." }
        return "Since \(session.signedInAt.formatted(date: .abbreviated, time: .shortened))"
    }

    /// The versions Apple offers, or why there are none, in the engine's
    /// words.
    @ViewBuilder private var listing: some View {
        switch model.gptkVersions {
        case .idle:
            EmptyView()
        case .loading:
            LabeledContent("Version") { ProgressView().controlSize(.small) }
        case .signInNeeded(let message):
            Note(text: message, symbol: "person.crop.circle.badge.exclamationmark", tint: .orange)
                .padding(.leading, -22)
        case .notEntitled(let message):
            failure(message, symbol: "lock.fill", tint: .orange)
        case .noneListed(let message):
            failure(message, symbol: "tray", tint: .secondary)
        case .failed(let message):
            failure(message, symbol: "exclamationmark.octagon.fill", tint: .red)
        case .loaded(let versions):
            Picker("Version", selection: $model.chosenGPTKVersionID) {
                if let latest = versions.first {
                    Text("Latest (\(latest.version))").tag(String?.none)
                }
                Divider()
                ForEach(versions.dropFirst()) { version in
                    Text(versionLabel(version)).tag(Optional(version.id))
                }
            }
            .disabled(model.run.isRunning)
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

    private func versionLabel(_ version: GPTKVersion) -> String {
        guard let date = version.published else { return version.version }
        return "\(version.version) · \(date.formatted(date: .abbreviated, time: .omitted))"
    }
}

/// The download of Apple's disk image while it runs, with a way to stop it.
private struct DownloadRow: View {
    let model: AppModel
    let progress: DownloadProgress

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                // Without a size from Apple the bar does not pretend to know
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
            Text(amount).font(.caption).foregroundStyle(.secondary).monospacedDigit()
        }
        .padding(.vertical, 2)
    }

    private var amount: String {
        let received = progress.received.formatted(.byteCount(style: .file))
        guard let total = progress.total else { return "\(received) downloaded" }
        return "\(received) of \(total.formatted(.byteCount(style: .file)))"
    }
}

/// Apple's terms, asked for once before the first GPTK download.
private struct GPTKTermsSheet: View {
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

private struct DXMTSection: View {
    @Bindable var model: AppModel

    var body: some View {
        Section {
            if let reason = model.unavailableReason(.dxmt) {
                SectionNote(text: reason)
            } else {
                buildPicker
                d3d12Toggle
            }
            RunnerRows(
                model: model, section: .dxmt,
                info: { _ in InfoText.dxmtInstall },
                badge: { StateBadge.component($0.dxmt, wanted: model.chosenDXMTBuild?.shortName) })
            BottleRows(
                model: model, section: .dxmt, info: InfoText.dxmtBottle,
                badge: { StateBadge.component($0.dxmt, wanted: model.chosenDXMTBuild?.shortName) })
            if model.detection.value != nil,
                model.runners(in: .dxmt).isEmpty, model.bottles(in: .dxmt).isEmpty
            {
                Note(text: "No runner with DXMT or DXMT bottle found.", symbol: "magnifyingglass", tint: .secondary)
                    .padding(.leading, -22)
            }
        } header: {
            SectionHeader(title: "Patch DXMT", info: InfoText.dxmtSection) {
                ChooseBottleButton(model: model)
            }
        }
    }

    @ViewBuilder private var d3d12Toggle: some View {
        let eligibility = model.dxmtD3D12Eligibility
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 8) {
                Toggle("Direct3D 12", isOn: $model.wantsDXMTD3D12)
                    .toggleStyle(.switch)
                    .disabled(!eligibility.canTick || model.run.isRunning)
                InfoButton(subject: "Direct3D 12", text: InfoText.dxmtD3D12)
            }
            if case .unavailable(let reason) = eligibility, model.dxmtBuilds.value != nil {
                Note(text: reason, symbol: "info.circle", tint: .secondary).padding(.leading, -22)
            }
        }
    }

    private static func day(_ date: Date) -> String {
        date.formatted(.dateTime.day().month())
    }

    @ViewBuilder private var buildPicker: some View {
        switch model.dxmtBuilds {
        case .idle, .loading:
            LabeledContent("Build") { ProgressView().controlSize(.small) }
        case .failed(let message):
            LabeledContent("Build") {
                HStack {
                    Text(message).foregroundStyle(.red).lineLimit(2)
                    Button("Try Again") { Task { await model.loadDXMTBuilds() } }
                }
            }
        case .loaded:
            let stable = model.dxmtStableBuilds
            let recent = model.dxmtRecentBuilds
            Picker("Build", selection: $model.chosenDXMTBuildID) {
                if let newest = stable.first {
                    // The newest release is the default, so it carries nil and
                    // stays chosen when a newer one replaces it.
                    Section("Stable") {
                        Text("Latest stable (\(newest.shortName))").tag(String?.none)
                        ForEach(stable.dropFirst()) { build in
                            Text("\(build.shortName) · \(Self.day(build.date))").tag(Optional(build.id))
                        }
                    }
                } else {
                    Text("Choose a build").tag(String?.none)
                }
                if !recent.isEmpty {
                    Section("Recent builds of main") {
                        ForEach(recent) { build in
                            Text("\(build.shortName) · \(Self.day(build.date)) · \(build.subject)")
                                .tag(Optional(build.id))
                        }
                    }
                }
            }
            .disabled(model.run.isRunning)
        }
    }
}

private struct ChooseBottleButton: View {
    let model: AppModel

    var body: some View {
        Button("Choose Bottle…") {
            Task { if let url = await OpenPanel.chooseBottle() { await model.addBottle(at: url) } }
        }
        .controlSize(.small)
        .disabled(model.run.isRunning)
    }
}

extension RunnerKind {
    var missingRowID: String { "missing-" + rawValue }
    var bottlesRowID: String { "bottles-" + rawValue }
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
