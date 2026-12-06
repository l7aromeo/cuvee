import Foundation

/// Each runner's own GPTK version, DXMT build and Direct3D 12 switch, as
/// the card picker already is: what a page shows is what its runner gets,
/// and a pick on one page never changes another runner's. Every picker
/// starts on the latest (for DXMT, the newest release); what a runner has
/// is on its badge.
extension AppModel {
    // MARK: - GPTK

    /// How many of Apple's versions a GPTK picker offers, the default
    /// included: the owner's choice, enough to go back a few releases
    /// without a long menu.
    static let gptkPickerLimit = 5

    /// The oldest major GPTK version a picker offers, by the owner's
    /// choice. A prerelease of it, such as 3.0 beta 1, counts.
    static let gptkPickerFloor = 3

    /// The versions a GPTK picker offers: Apple's, newest first as the
    /// engine lists them, betas included, from ``gptkPickerFloor`` on, at
    /// most ``gptkPickerLimit``. A version a runner has beyond them is
    /// named on its badge, not offered.
    public var gptkPickerVersions: [GPTKVersion] {
        let offered = (gptkVersions.value ?? []).filter { (Self.major(of: $0.version) ?? 0) >= Self.gptkPickerFloor }
        return Array(offered.prefix(Self.gptkPickerLimit))
    }

    /// The first number of a version as the engine lists it, such as 4 in
    /// "4.0 beta 3"; nil when it does not start with one.
    nonisolated static func major(of version: String) -> Int? {
        Int(version.prefix { $0.isASCII && $0.isNumber })
    }

    /// The version an install into `runner` uses: its pick, else the
    /// default; nil while Apple's list is not in.
    public func chosenGPTKVersion(for runner: Runner) -> GPTKVersion? {
        guard gptkVersions.value != nil else { return nil }
        return gptkPickerVersions.first { $0.id == gptkPicks[runner.path] } ?? defaultGPTKVersion
    }

    /// Where every runner's picker starts: Apple's newest, beta or not.
    /// What a runner has is on its badge, never a pick.
    public var defaultGPTKVersion: GPTKVersion? {
        gptkPickerVersions.first
    }

    /// The picker's selection for `runner`: nil while it is on the
    /// default, which the picker lists at its top.
    public func gptkPickerChoice(of runner: Runner) -> String? {
        guard let chosen = chosenGPTKVersion(for: runner), chosen != defaultGPTKVersion else { return nil }
        return chosen.id
    }

    /// Picks `id` for `runner`; nil, or its default, goes back to the
    /// default.
    func setGPTKPick(_ id: String?, for runner: Runner) {
        gptkPicks[runner.path] = id == defaultGPTKVersion?.id ? nil : id
    }

    /// The version a bottle's GPTK copies come from: that of the first
    /// CrossOver ticked for GPTK, as the engine takes them from the first
    /// CrossOver of the job; else the default.
    var bottleGPTKVersion: GPTKVersion? {
        firstTickedCrossOver(in: .gptk).flatMap(chosenGPTKVersion(for:)) ?? defaultGPTKVersion
    }

    /// Drops each runner's pick the picker no longer offers, saying in the
    /// log whether Apple stopped listing it or newer ones pushed it out,
    /// and each that has become the default. `before` is the listing the
    /// picks were made from.
    func settleGPTKPicks(listedBefore before: [GPTKVersion]?) {
        guard gptkVersions.value != nil else { return }
        let offered = gptkPickerVersions
        for (path, id) in gptkPicks {
            guard let runner = runners.first(where: { $0.path == path }) else { continue }
            if !offered.contains(where: { $0.id == id }) {
                gptkPicks[path] = nil
                let name = before?.first { $0.id == id }.map { "GPTK \($0.version)" } ?? "The GPTK version picked"
                let instead =
                    chosenGPTKVersion(for: runner).map { "\($0.version) is chosen instead" } ?? "choose another version"
                // Still listed by Apple, it fell out of the versions offered.
                let gone =
                    gptkVersions.value?.contains { $0.id == id } == true
                    ? "is no longer among the \(Self.gptkPickerLimit) newest offered" : "is no longer listed"
                appendLog("\(name), picked for \(runner.name), \(gone); \(instead)")
            } else if id == defaultGPTKVersion?.id {
                gptkPicks[path] = nil
            }
        }
    }

    // MARK: - DXMT

    /// The version a GPTK or DXMT state names, whoever put it there.
    nonisolated static func heldVersion(_ state: ComponentState) -> String? {
        switch state {
        case .installed(let version): version
        case .stock(let version), .present(let version): version
        case .notApplicable, .absent, .unsupported, .unknown: nil
        }
    }

    /// Where every runner's picker starts: the newest release, never a
    /// build of main and never the build a runner holds, which its badge
    /// shows. Nil when no release is listed and a build must be picked.
    public var defaultDXMTBuild: DXMTBuild? {
        dxmtStableBuilds.first
    }

    /// The build an install into `runner` uses: its pick, else the default.
    public func chosenDXMTBuild(for runner: Runner) -> DXMTBuild? {
        guard let builds = dxmtBuilds.value else { return nil }
        return builds.first { $0.id == dxmtPicks[runner.path] } ?? defaultDXMTBuild
    }

    /// The Build picker's tag for "Choose a build", shown while `runner`
    /// holds a build DXMT no longer lists and nothing is picked or ticked:
    /// the picker then shows no build as chosen, since none was. Empty,
    /// which no build's id is.
    public static let unchosenDXMTBuild = ""

    /// Whether `runner`'s Build picker waits on "Choose a build".
    public func awaitsDXMTBuild(for runner: Runner) -> Bool {
        unlistedHeldDXMT(of: runner) != nil
    }

    /// The picker's selection for `runner`: nil while it is on the default.
    public func dxmtPickerChoice(of runner: Runner) -> String? {
        if awaitsDXMTBuild(for: runner) { return Self.unchosenDXMTBuild }
        guard let chosen = chosenDXMTBuild(for: runner), chosen != defaultDXMTBuild else { return nil }
        return chosen.id
    }

    /// Picks `id` for `runner`; nil, or its default, goes back to the
    /// default. A runner on a build DXMT no longer lists keeps the default
    /// as a pick, since choosing it is a change like any other build.
    func setDXMTPick(_ id: String?, for runner: Runner) {
        let id = id ?? defaultDXMTBuild?.id
        dxmtPicks[runner.path] = id == defaultDXMTBuild?.id && unlistedDXMT(of: runner) == nil ? nil : id
    }

    /// The build a bottle's DXMT copies come from, as the engine takes
    /// them: that of the first CrossOver ticked for DXMT, else the build of
    /// the first CrossOver that has Cuvee's DXMT.
    var bottleDXMTBuildName: String? {
        if let runner = firstTickedCrossOver(in: .dxmt) { return chosenDXMTBuild(for: runner)?.shortName }
        return runners.first { $0.kind == .crossover && Self.isCuveeInstall($0.dxmt) }
            .flatMap { Self.heldVersion($0.dxmt) }
    }

    /// Drops each runner's pick the new listing no longer holds, saying so
    /// in the log, and each that has become the default.
    func settleDXMTPicks(listedBefore before: [DXMTBuild]?) {
        guard let builds = dxmtBuilds.value else { return }
        for (path, id) in dxmtPicks {
            guard let runner = runners.first(where: { $0.path == path }) else { continue }
            if !builds.contains(where: { $0.id == id }) {
                dxmtPicks[path] = nil
                let name = before?.first { $0.id == id }?.shortName ?? "The DXMT build picked"
                let instead =
                    chosenDXMTBuild(for: runner).map { "\($0.shortName) is chosen instead" } ?? "choose another build"
                appendLog("\(name), picked for \(runner.name), is no longer listed; \(instead)")
            } else if id == defaultDXMTBuild?.id, unlistedDXMT(of: runner) == nil {
                dxmtPicks[path] = nil
            }
        }
    }

    // MARK: - Direct3D 12

    /// The user's wish for DXMT's Direct3D 12 DLL in `runner`: what they
    /// turned the switch to while a DXMT change is queued, else what the
    /// runner has. Only CrossOver takes the DLL.
    public func wantsDXMTD3D12(for runner: Runner) -> Bool {
        runner.kind == .crossover && (d3d12Choices[runner.path] ?? runner.dxmtHasD3D12)
    }

    /// What an install into `runner` will do: the wish, held only for a
    /// build that has the DLL.
    public func installsDXMTD3D12(for runner: Runner) -> Bool {
        wantsDXMTD3D12(for: runner) && dxmtD3D12Eligibility(for: runner).canTick
    }

    /// What `runner`'s switch shows: what is on disk until a DXMT change
    /// is queued for it, then what that change will do.
    public func dxmtD3D12Shown(for runner: Runner) -> Bool {
        isSelected(runner.path, in: .dxmt) ? installsDXMTD3D12(for: runner) : runner.dxmtHasD3D12
    }

    /// The listed build `runner` holds, read from its own folder.
    func heldDXMTBuild(of runner: Runner) -> DXMTBuild? {
        guard let version = Self.heldVersion(runner.dxmt) else { return nil }
        return dxmtBuilds.value?.first { $0.shortName == version }
    }

    /// The build `runner`'s DXMT row would install when it is not the listed
    /// build the runner holds: the way past an NVAPI Cuvee leaves as it is,
    /// since the same build installed again puts the same file back. Nil
    /// when the row would install the build held, or no build is listed.
    public func otherDXMTBuild(for runner: Runner) -> DXMTBuild? {
        guard runner.dxmt != .notApplicable, let chosen = chosenDXMTBuild(for: runner),
            chosen.id != heldDXMTBuild(of: runner)?.id
        else { return nil }
        return chosen
    }

    /// The version `runner` holds when its switch would be judged by it
    /// but DXMT no longer lists it: turning the switch could then only move
    /// the runner to another build, so it waits for a pick.
    private func unlistedHeldDXMT(of runner: Runner) -> String? {
        guard dxmtPicks[runner.path] == nil, !isSelected(runner.path, in: .dxmt) else { return nil }
        return unlistedDXMT(of: runner)
    }

    /// The version `runner` holds when DXMT's listing, once read, does not
    /// have it.
    private func unlistedDXMT(of runner: Runner) -> String? {
        guard dxmtBuilds.value != nil, let held = Self.heldVersion(runner.dxmt), heldDXMTBuild(of: runner) == nil
        else { return nil }
        return held
    }

    /// The build `runner`'s switch is judged by: the one an install would
    /// use once a build is picked or a DXMT change queued; before that the
    /// listed build the runner holds, so turning the switch changes Direct3D
    /// 12 alone and never moves the runner to the default build unasked.
    func dxmtSwitchBuild(for runner: Runner) -> DXMTBuild? {
        guard dxmtPicks[runner.path] == nil, !isSelected(runner.path, in: .dxmt) else {
            return chosenDXMTBuild(for: runner)
        }
        return heldDXMTBuild(of: runner) ?? chosenDXMTBuild(for: runner)
    }

    /// Whether `runner`'s switch can be used with the build it is judged
    /// by, and if not, the way to a build that can take it.
    public func dxmtD3D12Eligibility(for runner: Runner) -> Eligibility {
        if let held = unlistedHeldDXMT(of: runner) {
            return .unavailable(
                "\(held) is not among DXMT's listed builds. Choose a build in Build above to change Direct3D 12.")
        }
        guard let build = dxmtSwitchBuild(for: runner) else { return .unavailable(noDXMTBuildReason) }
        let elsewhere =
            newestDXMTD3D12Build == nil
            ? "None of DXMT's listed builds of main has it." : "Recent builds of main have it."
        switch build.carriesD3D12 {
        case true?: return .available
        case false?: return .unavailable("\(build.shortName) is built without Direct3D 12. \(elsewhere)")
        case nil:
            return .unavailable(
                "Whether \(build.shortName) has Direct3D 12 is known once it is downloaded. \(elsewhere)")
        }
    }

    /// The build to switch `runner` to for Direct3D 12 when its chosen one
    /// cannot take it: the newest recent build of main that carries it.
    public func dxmtD3D12Build(for runner: Runner) -> DXMTBuild? {
        dxmtD3D12Eligibility(for: runner).canTick ? nil : newestDXMTD3D12Build
    }

    private var newestDXMTD3D12Build: DXMTBuild? {
        dxmtRecentBuilds.first { $0.carriesD3D12 == true }
    }

    /// Picks ``dxmtD3D12Build(for:)`` for `runner` and turns its switch on.
    func takeDXMTD3D12Build(for runner: Runner) {
        guard let build = dxmtD3D12Build(for: runner) else { return }
        dxmtPicks[runner.path] = build.id
        d3d12Choices[runner.path] = true
    }

    /// A runner's switch follows its disk again once no DXMT change is
    /// queued for it: the user's choice belongs to the change it was made
    /// for.
    func forgetD3D12ChoiceUnlessQueued() {
        d3d12Choices = d3d12Choices.filter { isSelected($0.key, in: .dxmt) }
    }

    // MARK: - Runners no longer listed

    /// Forgets the GPTK and DXMT picks of runners no longer listed, so a
    /// runner removed and added again starts from what it has.
    func pruneVersionPicks() {
        let listed = Set(runners.map(\.path))
        gptkPicks = gptkPicks.filter { listed.contains($0.key) }
        dxmtPicks = dxmtPicks.filter { listed.contains($0.key) }
    }

    /// The first CrossOver ticked in `section`, in the order runners are
    /// listed.
    func firstTickedCrossOver(in section: PatchSection) -> Runner? {
        runners.first { $0.kind == .crossover && isSelected($0.path, in: section) }
    }

    /// `items` in groups of equal key, in the order each key first comes.
    nonisolated static func grouped<Item, Key: Hashable>(_ items: [Item], by key: (Item) -> Key) -> [(Key, [Item])] {
        var order: [Key] = []
        var groups: [Key: [Item]] = [:]
        for item in items {
            let value = key(item)
            if groups[value] == nil { order.append(value) }
            groups[value, default: []].append(item)
        }
        return order.map { ($0, groups[$0] ?? []) }
    }
}
