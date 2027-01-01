import Foundation

/// The Review sheet: each queued change in full, from what the engine read.
extension AppModel {
    /// Every queued change Apply would make now: the pages put back, the rows
    /// turned off, then those ticked, in section order, runners before
    /// bottles.
    public var reviewItems: [ReviewItem] {
        let planned = Set(
            plannedJobs().flatMap { job in
                job.targets.map { rowKey(Self.section(of: job), $0, of: job, restoredOn: nil) }
            })
        return putBackItems + turnedOffItems
            + PatchSection.allCases.flatMap { section in
                let (runnerPaths, bottlePaths) = ticked(in: section)
                let runnerItems = runnerPaths.compactMap { path in
                    runners.first { $0.path == path }.map { reviewItem(of: $0, in: section) }
                }
                let bottleItems = bottlePaths.compactMap { path in
                    bottles.first { $0.path == path }.map { reviewItem(of: $0, in: section) }
                }
                return (runnerItems + bottleItems).filter { planned.contains($0.key) }
            }
    }

    // MARK: - Rows turned off

    private var turnedOffItems: [ReviewItem] {
        plannedTurnedOff.compactMap { key, job in
            if let bottle = bottles.first(where: { $0.path == key.target }), let copier = key.section.copier {
                return turnedOffItem(key, of: bottle, copier)
            }
            return runners.first { $0.path == key.target }.map { turnedOffItem(key, of: $0, bottles: job.bottles) }
        }
    }

    private func turnedOffItem(_ key: ResultKey, of runner: Runner, bottles: [URL]) -> ReviewItem {
        let vendor = runner.kind.title
        let holding = self.bottles.filter { bottles.contains($0.path) && $0.identityRestorable }.count
        let replaces: String? =
            switch key.section {
            case .wine:
                Self.joined(
                    "Puts back \(vendor)'s own Wine files, kept before Cuvee's first change.",
                    holding == 0 ? nil : "\(holding == 1 ? "1 bottle gives" : "\(holding) bottles give") the card back."
                )
            case .gptk: "Puts back what CrossOver ships in lib/apple_gptk, kept before Cuvee's first change."
            default: "Puts back what \(vendor) ships, kept before Cuvee's first change."
            }
        return ReviewItem(
            key: key, title: key.section.title, target: runner.name,
            does: Self.sentence(goingBack(key.section, .runner(runner))), downloads: nil, replaces: replaces,
            keeps: Self.joined(
                key.section == .gptk ? whatNeedsGPTK(on: runner) : nil, bottlesThatStay(key.section, on: runner)),
            cannotKeep: nil)
    }

    /// The switches that stay on without the D3DMetal they may need.
    private func whatNeedsGPTK(on runner: Runner) -> String? {
        let names = [PatchSection.rayTracing, .frameGeneration].filter { switchShown($0, for: runner) }.map(\.title)
        guard !names.isEmpty else { return nil }
        return
            "\(Self.sentenceList(names)) \(names.count == 1 ? "has" : "have") no effect after it where CrossOver's own "
            + "D3DMetal is too old."
    }

    /// The bottles on `runner`'s page that keep the files they were given of
    /// its GPTK or DXMT, which only their own rows take out.
    private func bottlesThatStay(_ section: PatchSection, on runner: Runner) -> String? {
        guard let copier = section.copier else { return nil }
        let shown = bottlesHoldingFiles(of: section, on: runner).filter { bottle in
            !goesBack(section, bottle.path) && bottles(in: section).contains { $0.path == bottle.path }
        }
        return Self.counted(
            shown.count, "bottle keeps \(copier.title)'s files until turned off in its own row.",
            "bottles keep \(copier.title)'s files until turned off in their own rows.")
    }

    private func turnedOffItem(_ key: ResultKey, of bottle: Bottle, _ copier: DLLCopier) -> ReviewItem {
        ReviewItem(
            key: key, title: key.section.title, target: "Bottle “\(bottle.name)”",
            does: "Takes \(copier.title)'s files out of it.", downloads: nil,
            replaces: "Puts back its own nvapi64.dll and nvngx.dll, kept before Cuvee's first change.",
            keeps: copier == .dxmt && bottle.nvidiaExtensionAdded
                ? "Turns DXMT's NVIDIA extension off again in its settings." : nil,
            cannotKeep: nil)
    }

    // MARK: - Runners

    private func reviewItem(of runner: Runner, in section: PatchSection) -> ReviewItem {
        let key = ResultKey(section, runner.path)
        switch section {
        case .wine:
            return ReviewItem(
                key: key, title: section.title, target: runner.name, does: wineDoes(runner), downloads: nil,
                replaces: wineReplaces(runner), keeps: wineKeeps(runner), cannotKeep: nil)
        case .gptk:
            return ReviewItem(
                key: key, title: section.title, target: runner.name, does: componentDoes(runner, in: section),
                downloads: downloadLine(for: key),
                replaces: Self.joined(Self.gptkReplaces(runner.gptk), Self.crossReplaces(runner.gptkCrossArchitecture)),
                keeps: Self.joined(Self.gptkKeeps(runner), Self.crossKeeps(runner.gptkCrossArchitecture)),
                cannotKeep: Self.joined(Self.gptkCannotKeep(runner), Self.crossCannotKeep(runner.gptkCrossArchitecture))
            )
        case .dxmt:
            return ReviewItem(
                key: key, title: section.title, target: runner.name, does: componentDoes(runner, in: section),
                downloads: downloadLine(for: key), replaces: Self.dxmtReplaces(runner),
                keeps: Self.dxmtKeeps(runner), cannotKeep: Self.dxmtCannotKeep(runner))
        case .wineloader:
            let hides = switchTarget(.wineloader, of: runner) != .off
            return ReviewItem(
                key: key, title: section.title, target: runner.name,
                does: hides ? Self.wineloaderHides : Self.wineloaderShows, downloads: nil,
                replaces: hides ? Self.wineloaderReplaces : Self.wineloaderPutsBack,
                keeps: hides ? Self.switchKeeps : nil, cannotKeep: nil)
        case .launcherEnv:
            let adds = switchTarget(.launcherEnv, of: runner) != .off
            return ReviewItem(
                key: key, title: section.title, target: runner.name,
                does: adds ? Self.launcherEnvAdds : Self.launcherEnvTakesOut, downloads: nil,
                replaces: adds ? Self.launcherEnvChanges : Self.launcherEnvPutsBack,
                keeps: adds ? Self.switchKeeps : nil, cannotKeep: nil)
        case .cpuFeatures:
            let fills = switchTarget(.cpuFeatures, of: runner) != .off
            return ReviewItem(
                key: key, title: section.title, target: runner.name,
                does: fills ? Self.cpuFeaturesFills : Self.cpuFeaturesLeaves, downloads: nil,
                replaces: fills ? Self.cpuFeaturesChanges : Self.cpuFeaturesPutsBack,
                keeps: fills ? Self.switchKeeps : nil, cannotKeep: nil)
        case .videoDecoder:
            let fixes = switchTarget(.videoDecoder, of: runner) != .off
            return ReviewItem(
                key: key, title: section.title, target: runner.name,
                does: fixes ? Self.videoDecoderFixes : Self.videoDecoderLeaves, downloads: nil,
                replaces: fixes ? Self.videoDecoderChanges : Self.videoDecoderPutsBack,
                keeps: fixes ? Self.switchKeeps : nil, cannotKeep: nil)
        case .shaderCache:
            let size = switchTarget(.shaderCache, of: runner).size
            let onlySize = size != nil && runner.shaderCache?.state == .patched
            return ReviewItem(
                key: key, title: section.title, target: runner.name,
                does: size.map(Self.shaderCacheKeeps) ?? Self.shaderCacheStops, downloads: nil,
                replaces: onlySize
                    ? Self.shaderCacheRewrites : size == nil ? Self.shaderCachePutsBack : Self.shaderCacheChanges,
                keeps: size != nil && !onlySize ? Self.switchKeeps : nil, cannotKeep: nil)
        case .rayTracing:
            let fixes = switchTarget(.rayTracing, of: runner) != .off
            return ReviewItem(
                key: key, title: section.title, target: runner.name,
                does: fixes ? Self.rayTracingFixes : Self.rayTracingLeaves, downloads: nil,
                replaces: fixes ? Self.rayTracingChanges : Self.rayTracingPutsBack,
                keeps: fixes ? Self.switchKeeps : nil, cannotKeep: nil)
        case .frameGeneration: return frameGenerationReviewItem(key, of: runner)
        case .framePacing: return framePacingReviewItem(key, of: runner)
        }
    }

    static let wineloaderHides =
        "Keeps WINELOADER out of what games see, so games that turn NVIDIA features off when they see it keep them."
    static let wineloaderShows = "Lets games see WINELOADER again."
    static let wineloaderReplaces =
        "Renames it in Wine's ntdll.so, signed again, and in each dbghelp.dll, which is left unsigned, "
        + "and adds a line to CrossOver's launcher that removes it before Wine starts."
    static let wineloaderPutsBack =
        "Puts back CrossOver's own ntdll.so, dbghelp.dll and launcher, with CodeWeavers' signatures."
    static let switchKeeps =
        "Keeps CrossOver's own files the first time, so turning the switch off puts them back."
    static let launcherEnvAdds =
        "Starts a game's launcher app again with the bottle's variables when it lacks them, "
        + "so settings read only at start, such as ROSETTA_ADVERTISE_AVX, reach a game double-clicked in CrossOver."
    static let launcherEnvTakesOut = "Starts launcher apps as CrossOver ships them again."
    static let launcherEnvChanges =
        "Adds a block to CrossOver's launcher, bin/wine, right after it sets the bottle's variables."
    static let launcherEnvPutsBack = "Puts back CrossOver's own launcher, keeping any other change Cuvee made to it."
    static let cpuFeaturesFills =
        "Has every Intel bottle's programs see and run the CPU features Rosetta lacks, "
        + "as copy protection that checks the CPU expects."
    static let cpuFeaturesLeaves = "Leaves the CPU as Rosetta shows it again."
    static let cpuFeaturesChanges =
        "Adds a load command for Cuvee's library to CrossOver's Intel ntdll.so, signed again, "
        + "and puts the library beside it."
    static let cpuFeaturesPutsBack =
        "Takes the CPU changes out of CrossOver's Intel ntdll.so and keeps what the other switches changed there. "
        + "Cuvee's library goes too, unless another switch uses it."
    static let videoDecoderFixes =
        "Has CrossOver's video decoder list the video format games' own players need and decode in memory "
        + "instead of Direct3D, for every Intel and Arm bottle, and adds Cuvee's WMV and WMA decoder."
    static let videoDecoderLeaves = "Leaves the video decoders as CrossOver ships them again."
    static let videoDecoderChanges =
        "Changes each build of CrossOver's winegstreamer.dll that Cuvee supports, which is left unsigned, "
        + "and adds a line to CrossOver's bin/wine that loads the WMV and WMA decoder from Cuvee's folder."
    static let videoDecoderPutsBack =
        "Puts back CrossOver's own winegstreamer.dll, with CodeWeavers' signature, and bin/wine. "
        + "The WMV and WMA decoder goes too, unless another CrossOver uses it."

    static func shaderCacheKeeps(_ size: ShaderCacheSize) -> String {
        "Has Metal keep up to \(size.title) of compiled shaders for each game instead of 1 GB, "
            + "so a game that needs more doesn't compile them again on every launch."
    }
    static let shaderCacheStops =
        "Has Metal keep 1 GB of compiled shaders for each game again. It cuts a larger cache down to that."
    static let shaderCacheChanges =
        "Adds a load command for Cuvee's library to CrossOver's ntdll.so for each kind of bottle it can cover, "
        + "signed again, and puts the library and its settings beside it."
    static let shaderCacheRewrites = "Writes the new size to the settings beside Cuvee's library."
    static let shaderCachePutsBack =
        "Takes the size out of the settings. Cuvee's library and its load command go too, "
        + "unless another switch uses them."

    static let rayTracingFixes =
        "Has games run without opacity micromaps, an NVIDIA feature Apple's D3DMetal stops at, "
        + "so D3DMetal no longer stops a game that uses them."
    static let rayTracingLeaves = "Lets games ask D3DMetal for opacity micromaps again."
    static let rayTracingChanges =
        "Adds a load command for Cuvee's library to CrossOver's ntdll.so for each kind of bottle it can reach, "
        + "signed again, and puts that library, one for D3DMetal and their settings beside it."
    static let rayTracingPutsBack =
        "Removes the library for D3DMetal and its setting. Cuvee's own library and its load command go too, "
        + "unless another switch uses them."

    private func wineDoes(_ runner: Runner) -> String {
        let card = card(for: runner).title
        return switch eligibility(of: runner, in: .wine) {
        case .change(let phrase): Self.sentence(phrase)
        case .redo: "Patches it again from scratch as the \(card)."
        case .available, .unavailable, .keeps: "Makes it report the \(card)."
        }
    }

    /// The Wine libraries the patch changes, as the engine listed them, and
    /// the bottles that follow.
    private func wineReplaces(_ runner: Runner) -> String? {
        let labels = runner.wineParts.map(\.label)
        let bottles = identityBottles(of: runner).count
        let sentences = [
            labels.isEmpty ? nil : "Replaces \(labels.formatted(.list(type: .and))) with patched copies, signed again.",
            bottles == 0 ? nil : "\(bottles == 1 ? "1 bottle gets" : "\(bottles) bottles get") the same card.",
        ].compactMap { $0 }
        return sentences.isEmpty ? nil : sentences.joined(separator: " ")
    }

    private func wineKeeps(_ runner: Runner) -> String {
        runner.wine == .original
            ? "Keeps the original files in \(Self.keptFolder) for Restore."
            : "The originals kept earlier stay as they are, for Restore; patched files are never kept as originals."
    }

    /// What a GPTK or DXMT install does to the runner, from what the row
    /// says once queued.
    private func componentDoes(_ runner: Runner, in section: PatchSection) -> String {
        switch eligibility(of: runner, in: section) {
        case .change(let phrase): return Self.sentence(phrase)
        case .redo: return "Installs it again from scratch."
        case .available, .unavailable, .keeps:
            let wanted =
                section == .gptk ? chosenGPTKVersion(for: runner)?.version : chosenDXMTBuild(for: runner)?.shortName
            return wanted.map { "Installs \($0)." } ?? "Installs it."
        }
    }

    /// What the job that changes the row at `key` downloads, and from where.
    private func downloadLine(for key: ResultKey) -> String? {
        let job = plannedJobs().first { Self.section(of: $0) == key.section && $0.targets.contains(key.target) }
        guard let job, let download = Self.download(of: job) else { return nil }
        if usesKeptDownload(job) { return "Uses \(download.name) kept in Downloads; nothing is downloaded." }
        let size = download.bytes.map(Self.size) ?? "size not known until it starts"
        return "Downloads \(download.name) from \(download.source), \(size)."
    }

    private static func gptkReplaces(_ state: ComponentState) -> String? {
        switch state {
        case .stock(let version):
            "Replaces CrossOver's own D3DMetal\(version.map { " \($0)" } ?? "") in lib/apple_gptk."
        case .installed(let version): "Replaces Cuvee's GPTK \(version) in lib/apple_gptk."
        case .present: "Replaces the D3DMetal another tool put in lib/apple_gptk."
        case .absent: "Adds GPTK to lib/apple_gptk."
        case .notApplicable, .unsupported, .unknown: nil
        }
    }

    private static func gptkKeeps(_ runner: Runner) -> String? {
        switch (runner.gptk, runner.gptkOriginalKept) {
        case (.stock, _): "Keeps CrossOver's own GPTK in \(keptFolder) for Restore."
        case (.installed, true?): "CrossOver's own GPTK, kept earlier, stays kept for Restore."
        default: nil
        }
    }

    static func gptkCannotKeep(_ runner: Runner) -> String? {
        switch (runner.gptk, runner.gptkOriginalKept) {
        case (.present, _):
            "The D3DMetal in place is another tool's, not CrossOver's own: it is not kept, and Restore cannot "
                + "bring it back."
        case (.installed, false?):
            "CrossOver's own GPTK was not kept, because another tool had replaced it first. Reinstall "
                + "CrossOver to get it back."
        default: nil
        }
    }

    /// What a GPTK install does to lib/apple_crossarchitecture: only a
    /// release that carries CrossArchitecture replaces it, and one that
    /// carries none puts CrossOver's own back over Cuvee's.
    private static func crossReplaces(_ cross: CrossArchitecture?) -> String? {
        guard let cross else { return nil }
        return switch cross.source {
        case .crossOver:
            "Where the release carries CrossArchitecture, also replaces CrossOver's own in lib/apple_crossarchitecture."
        case .cuvee(let release) where cross.originalKept:
            "Replaces Cuvee's CrossArchitecture from GPTK \(release) in lib/apple_crossarchitecture: with the "
                + "release's, or with CrossOver's own where the release carries none."
        case .cuvee(let release):
            "Where the release carries CrossArchitecture, also replaces Cuvee's from GPTK \(release) in "
                + "lib/apple_crossarchitecture."
        case .other:
            "Where the release carries CrossArchitecture, also replaces the one in lib/apple_crossarchitecture, "
                + "which is not CrossOver's own."
        }
    }

    private static func crossKeeps(_ cross: CrossArchitecture?) -> String? {
        guard let cross, cross.source == .crossOver, !cross.originalKept else { return nil }
        return "If CrossArchitecture is replaced, CrossOver's own is kept in \(keptFolder) for Restore."
    }

    private static func crossCannotKeep(_ cross: CrossArchitecture?) -> String? {
        guard cross?.source == .other else { return nil }
        return
            "The CrossArchitecture in place is not CrossOver's own: it is not kept, and Restore cannot bring it back."
    }

    /// Sentences side by side, or nil when there are none.
    private static func joined(_ sentences: String?...) -> String? {
        let present = sentences.compactMap { $0 }
        return present.isEmpty ? nil : present.joined(separator: " ")
    }

    private static func dxmtReplaces(_ runner: Runner) -> String? {
        let place = runner.kind == .crossover ? "lib/dxmt" : "the dxmt folder and Wine's library folders"
        return switch runner.dxmt {
        case .stock(let version): "Replaces the runner's own DXMT\(version.map { " \($0)" } ?? "") in \(place)."
        case .installed(let version): "Replaces Cuvee's DXMT \(version) in \(place)."
        case .present: "Replaces the DXMT another tool put in \(place)."
        case .absent: "Adds DXMT to \(place)."
        case .notApplicable, .unsupported, .unknown: nil
        }
    }

    private static func dxmtKeeps(_ runner: Runner) -> String? {
        guard runner.dxmtRestorable else { return nil }
        return isCuveeInstall(runner.dxmt)
            ? "The runner's own DXMT, kept earlier, stays kept for Restore."
            : "Keeps the runner's own DXMT in \(keptFolder) for Restore."
    }

    /// What a DXMT install cannot keep: an earlier tool's build in place,
    /// or, with Cuvee's in place, the runner's own that was never kept.
    static func dxmtCannotKeep(_ runner: Runner) -> String? {
        guard !runner.dxmtRestorable else { return nil }
        return switch runner.dxmt {
        case .present:
            "The DXMT in place is an earlier tool's build: it is replaced and not kept, so Restore cannot "
                + "bring it back."
        case .installed:
            "The runner's own DXMT was never kept, because another tool had replaced it before Cuvee's install. "
                + BackendEngine.dxmtWayBack(runner.kind)
        case .notApplicable, .absent, .stock, .unsupported, .unknown: nil
        }
    }

    /// What putting `runner`'s page back cannot take out: Cuvee's GPTK or
    /// DXMT where the original was never kept, with the way to get that.
    static func staysForGood(on runner: Runner) -> String? {
        let gptk = isCuveeInstall(runner.gptk) ? gptkCannotKeep(runner) : nil
        let dxmt = isCuveeInstall(runner.dxmt) ? dxmtCannotKeep(runner) : nil
        return joined(gptk.map { "Cuvee's GPTK stays. \($0)" }, dxmt.map { "Cuvee's DXMT stays. \($0)" })
    }

    // MARK: - Bottles

    private func reviewItem(of bottle: Bottle, in section: PatchSection) -> ReviewItem {
        let page = page(of: bottle.path, in: section)
        let key = ResultKey(section, bottle.path, page: page?.path)
        let backend = section.copier?.title ?? section.title
        var does =
            "Copies \(backend)'s nvapi64.dll and nvngx.dll into its system32 and makes it trust Cuvee's "
            + "certificate."
        if section == .dxmt, case .change(let phrase) = eligibility(of: bottle, in: section) {
            does = Self.sentence(phrase)
        } else if section == .dxmt, !bottle.nvidiaExtension, !bottle.nvidiaExtensionAdded {
            does += " Turns on DXMT's NVIDIA extension in its settings."
        }
        return ReviewItem(
            key: key, title: section.title,
            target: "Bottle “\(bottle.name)”" + (page.map { ", with \($0.name)'s \(backend)" } ?? ""), does: does,
            downloads: nil, replaces: "Replaces nvapi64.dll and nvngx.dll in its system32.",
            keeps: "Keeps the files it replaces; Restore puts them back.", cannotKeep: nil)
    }

    // MARK: - Words

    /// Where Cuvee keeps what it replaces.
    static let keptFolder = "~/Library/Application Support/Cuvee"

    /// A phrase as a sentence: "install v0.80" reads "Installs v0.80.".
    nonisolated static func sentence(_ phrase: String) -> String {
        let words = phrase.split(separator: " ", maxSplits: 1).map(String.init)
        guard let verb = words.first else { return phrase }
        // The phrases start with a plain verb: install, report, add, copy.
        let third = verb.hasSuffix("y") ? String(verb.dropLast()) + "ies" : verb + "s"
        let rest = words.count > 1 ? " " + words[1] : ""
        return third.prefix(1).uppercased() + third.dropFirst() + rest + "."
    }
}
