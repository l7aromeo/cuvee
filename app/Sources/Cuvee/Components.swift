import CuveeKit
import SwiftUI

/// What the runner rows say beside the engine's state, where a badge alone
/// is terse.
@MainActor
enum RunnerText {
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

    /// Version · Wine version · location, as one line.
    static func detail(of runner: Runner) -> String {
        var parts = runner.version.map { [$0] } ?? []
        if let wine = runner.wineVersion { parts.append("Wine \(wine)") }
        parts.append(runner.path.path(percentEncoded: false).abbreviatingHome)
        return parts.joined(separator: " · ")
    }
}

/// The bottles of one runner family under the GPU identity row: whether
/// each reports the same card as its Wine. They are not ticked on their
/// own; they follow the install patched.
struct BottleIdentityList: View {
    let model: AppModel
    let kind: RunnerKind

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text("\(kind.title) bottles follow this patch")
                .font(.caption.weight(.medium))
                .foregroundStyle(Palette.secondaryInk)
            ForEach(model.bottles.filter { $0.runner == kind }) { bottle in
                line(bottle).padding(.leading, -22)
            }
        }
        .padding(.leading, 22)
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
                symbol: "person.crop.circle", tint: .secondary)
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

/// The GPTK versions Apple offers, or why there are none, in the engine's
/// words. Shared by every CrossOver page: one version is chosen for all.
struct GPTKVersionPicker: View {
    @Bindable var model: AppModel

    var body: some View {
        switch model.gptkVersions {
        case .idle:
            if model.appleSession == nil {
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
        case .loaded(let versions):
            Picker("Version", selection: $model.chosenGPTKVersionID) {
                if let latest = versions.first {
                    Text("Latest (\(latest.version))").tag(String?.none)
                }
                Divider()
                ForEach(versions.dropFirst()) { version in
                    Text(label(version)).tag(Optional(version.id))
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

    private func label(_ version: GPTKVersion) -> String {
        guard let date = version.published else { return version.version }
        return "\(version.version) · \(date.formatted(date: .abbreviated, time: .omitted))"
    }
}

/// The download of Apple's disk image while it runs, with a way to stop it.
struct DownloadRow: View {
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
            Text(amount).font(.caption).foregroundStyle(Palette.secondaryInk).monospacedDigit()
        }
    }

    private var amount: String {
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

/// DXMT's build picker and Direct3D 12 switch, shared by every page with a
/// DXMT row: one build is chosen for all.
struct DXMTControls: View {
    @Bindable var model: AppModel

    var body: some View {
        buildPicker
        d3d12Toggle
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
