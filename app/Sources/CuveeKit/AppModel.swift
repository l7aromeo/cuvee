import Foundation
import Observation

/// The three groups of patches the window offers.
public enum PatchSection: String, Sendable, Hashable, CaseIterable {
    case wine
    case gptk
    case dxmt
}

/// A value fetched from the engine, with the states on the way to it.
public enum Loadable<Value: Sendable>: Sendable {
    case idle
    case loading
    case loaded(Value)
    case failed(String)

    public var value: Value? {
        if case .loaded(let value) = self { return value }
        return nil
    }

    public var isLoading: Bool {
        if case .loading = self { return true }
        return false
    }

    public var failure: String? {
        if case .failed(let message) = self { return message }
        return nil
    }
}

/// Whether a row's checkbox can be ticked, and if not, why.
public enum Eligibility: Sendable, Equatable {
    case available
    /// Already in the state the patch would produce.
    case done(String)
    /// Cannot be patched, with the reason shown beside the row.
    case unavailable(String)

    public var isAvailable: Bool { self == .available }
}

/// One line of the log the user can open.
public struct LogLine: Identifiable, Sendable, Equatable {
    public let id: Int
    public let time: Date
    public let text: String
}

/// Where a result belongs: one row of one section.
public struct ResultKey: Sendable, Hashable {
    public let section: PatchSection
    public let target: URL

    public init(_ section: PatchSection, _ target: URL) {
        self.section = section
        self.target = target
    }
}

/// How many targets of a run ended which way.
public struct Tally: Sendable, Equatable {
    /// Patched, installed or restored: different from before.
    public var changed = 0
    /// Already as wanted; nothing written.
    public var unchanged = 0
    /// Some parts changed and some were left alone.
    public var partlyDone = 0
    /// Left alone on purpose by the engine.
    public var refused = 0
    public var failed = 0

    public init(changed: Int = 0, unchanged: Int = 0, partlyDone: Int = 0, refused: Int = 0, failed: Int = 0) {
        self.changed = changed
        self.unchanged = unchanged
        self.partlyDone = partlyDone
        self.refused = refused
        self.failed = failed
    }

    mutating func count(_ outcome: Outcome) {
        switch outcome {
        case .done: changed += 1
        case .unchanged: unchanged += 1
        case .partlyDone: partlyDone += 1
        case .refused: refused += 1
        case .failed: failed += 1
        }
    }

    /// True when every target ended as asked or was already so.
    public var isClean: Bool { partlyDone == 0 && refused == 0 && failed == 0 }

    /// "2 changed, 1 left alone, 1 failed": only what happened, and nothing
    /// that did not change counted as changed.
    public var summary: String {
        let parts = [
            (changed, "changed"), (partlyDone, "partly done"), (unchanged, "already done"),
            (refused, "left alone"), (failed, "failed"),
        ]
            .filter { $0.0 > 0 }
            .map { "\($0.0) \($0.1)" }
        return parts.isEmpty ? "Nothing to do" : parts.joined(separator: ", ")
    }
}

/// What the window shows while and after jobs run.
public enum RunState: Sendable, Equatable {
    case idle
    /// The engine reports steps, not how far along it is, so there is no
    /// fraction to show.
    case running(step: String)
    case finished(Tally)

    public var isRunning: Bool {
        if case .running = self { return true }
        return false
    }
}

/// The app's whole state: what the engine found, what the user ticked, and
/// what is running. It lives on the main actor; every engine call is awaited,
/// so the engine's work never runs on the main thread, and the events it
/// sends from its own thread reach this model through the job's stream.
@MainActor
@Observable
public final class AppModel {
    public let engine: any PatchEngine
    private let sessionStore: any SessionStore
    /// True when the engine answers with sample data, which the window must
    /// say plainly.
    public let isSampleData: Bool

    public private(set) var detection: Loadable<Void> = .idle
    public private(set) var runners: [Runner] = []
    public private(set) var bottles: [Bottle] = []

    public var selection: [PatchSection: Set<URL>] = [:]

    public private(set) var appleSession: AppleSession?
    public private(set) var gptkVersions: Loadable<[GPTKVersion]> = .idle
    /// The chosen GPTK download; nil means the latest.
    public var chosenGPTKVersionID: String?

    public private(set) var dxmtBuilds: Loadable<[DXMTBuild]> = .idle
    /// The chosen DXMT build; nil means the latest stable release.
    public var chosenDXMTBuildID: String?
    /// The user's wish to install DXMT's Direct3D 12 DLL too. Off by
    /// default; it only takes effect for a build that carries the DLL.
    public var wantsDXMTD3D12 = false

    public private(set) var run: RunState = .idle
    public private(set) var log: [LogLine] = []
    public private(set) var results: [ResultKey: Outcome] = [:]
    /// A message about the session or a hand-picked item that failed, shown
    /// once and then cleared by the window.
    public var notice: String?

    public init(engine: any PatchEngine, sessionStore: any SessionStore, isSampleData: Bool) {
        self.engine = engine
        self.sessionStore = sessionStore
        self.isSampleData = isSampleData
        appleSession = try? sessionStore.load()
    }

    // MARK: - Detection

    /// Asks the engine what is installed, then the lists that depend on it.
    public func refresh() async {
        guard !run.isRunning else { return }
        detection = .loading
        do {
            async let foundRunners = engine.listRunners()
            async let foundBottles = engine.listBottles()
            let (newRunners, newBottles) = try await (foundRunners, foundBottles)
            runners = keepHandPicked(from: runners, adding: newRunners)
            bottles = keepHandPicked(from: bottles, adding: newBottles)
            detection = .loaded(())
        } catch {
            detection = .failed(error.localizedDescription)
        }
        pruneSelection()
        if unavailableReason(.dxmt) == nil, dxmtBuilds.value == nil { await loadDXMTBuilds() }
        if unavailableReason(.gptk) == nil, appleSession != nil, gptkVersions.value == nil { await loadGPTKVersions() }
    }

    /// Items the user picked by hand are not in the engine's listing; the
    /// engine is asked about each again so their state stays current.
    private func keepHandPicked<Item: Identifiable & Sendable>(
        from old: [Item], adding found: [Item]
    ) -> [Item] where Item.ID == URL {
        let foundIDs = Set(found.map(\.id))
        let handPicked = old.filter { item in
            !foundIDs.contains(item.id) && Self.isHandPicked(item)
        }
        return found + handPicked
    }

    private static func isHandPicked(_ item: some Identifiable) -> Bool {
        if let runner = item as? Runner { return runner.pickedByHand }
        if let bottle = item as? Bottle { return bottle.pickedByHand }
        return false
    }

    /// Adds a runner the user picked with the open panel.
    public func addRunner(at url: URL) async {
        do {
            var runner = try await engine.inspectRunner(at: url)
            runner.pickedByHand = true
            runners.removeAll { $0.path == runner.path }
            runners.append(runner)
            appendLog("Added \(runner.name) at \(url.path)")
        } catch {
            notice = "Could not use \(url.lastPathComponent): \(error.localizedDescription)"
        }
    }

    /// Adds a bottle the user picked with the open panel.
    public func addBottle(at url: URL) async {
        do {
            var bottle = try await engine.inspectBottle(at: url)
            bottle.pickedByHand = true
            bottles.removeAll { $0.path == bottle.path }
            bottles.append(bottle)
            appendLog("Added bottle \(bottle.name) at \(url.path)")
        } catch {
            notice = "Could not use \(url.lastPathComponent): \(error.localizedDescription)"
        }
    }

    // MARK: - Rows per section

    /// Installs shown in a section, in the engine's order.
    public func runners(in section: PatchSection) -> [Runner] {
        switch section {
        case .wine: runners
        case .gptk: runners.filter { $0.gptk != .notApplicable }
        case .dxmt: runners.filter { $0.dxmt != .notApplicable }
        }
    }

    /// Bottles shown in a section: those using the section's backend, and any
    /// the user picked by hand. The Wine section shows none; its bottles
    /// follow the runner they belong to.
    public func bottles(in section: PatchSection) -> [Bottle] {
        switch section {
        case .wine: []
        case .gptk: bottles.filter { $0.backend == .d3dmetal || $0.pickedByHand }
        case .dxmt: bottles.filter { $0.backend == .dxmt || $0.pickedByHand }
        }
    }

    /// The sentence the window shows when the engine cannot serve a section
    /// yet, or nil when it can.
    public func unavailableReason(_ section: PatchSection) -> String? {
        engine.unavailableSections[section]
    }

    public func eligibility(of runner: Runner, in section: PatchSection) -> Eligibility {
        if let reason = unavailableReason(section) { return .unavailable(reason) }
        if let blocker = runner.blockers.first { return .unavailable(blocker.message) }
        switch section {
        case .wine:
            switch runner.wine {
            case .original, .patchedEarlierIdentity, .partlyPatched, .patchedUnsigned: return .available
            case .patched: return .done("Already reports the RTX card.")
            case .unsupported(let reason): return .unavailable(reason)
            case .missing: return .unavailable("Its Wine libraries were not found.")
            }
        case .gptk: return componentEligibility(runner.gptk, wanted: chosenGPTKVersion?.version)
        case .dxmt: return componentEligibility(runner.dxmt, wanted: chosenDXMTBuild?.shortName)
        }
    }

    public func eligibility(of bottle: Bottle, in section: PatchSection) -> Eligibility {
        if let reason = unavailableReason(section) { return .unavailable(reason) }
        switch section {
        case .wine:
            switch bottle.identity {
            case .set: return .done("Identity already set.")
            case .notApplicable(let reason): return .unavailable(reason)
            case .ownValues, .partial, .notSet: return .available
            }
        case .gptk:
            switch bottle.gptkFiles {
            case nil: return componentEligibility(bottle.gptk, wanted: chosenGPTKVersion?.version)
            case .patched: return .done("Already has GPTK's files.")
            default: return .available
            }
        case .dxmt: return componentEligibility(bottle.dxmt, wanted: chosenDXMTBuild?.shortName)
        }
    }

    private func componentEligibility(_ state: ComponentState, wanted: String?) -> Eligibility {
        switch state {
        case .notApplicable: .unavailable("Has no place for this component.")
        case .unsupported(let reason): .unavailable(reason)
        case .installed(let version) where version == wanted: .done("Already has \(version).")
        case .unknown: .unavailable("The engine does not report this yet.")
        case .absent, .stock, .installed, .present: .available
        }
    }

    /// True when the row can be put back the way it was.
    public func canRestore(runner: Runner, in section: PatchSection) -> Bool {
        guard runner.blockers.isEmpty, unavailableReason(section) == nil else { return false }
        switch section {
        case .wine:
            switch runner.wine {
            case .patched, .patchedEarlierIdentity, .partlyPatched, .patchedUnsigned: return true
            default: return false
            }
        case .gptk: return Self.isCuveeInstall(runner.gptk)
        case .dxmt: return Self.isCuveeInstall(runner.dxmt)
        }
    }

    public func canRestore(bottle: Bottle, in section: PatchSection) -> Bool {
        guard unavailableReason(section) == nil else { return false }
        switch section {
        case .wine: return Self.carriesIdentity(bottle)
        case .gptk:
            // Restore has something to put back once any of the bottle's
            // GPTK files is Cuvee's, or was until something replaced it.
            guard let files = bottle.gptkFiles else { return Self.isCuveeInstall(bottle.gptk) }
            return files != .original
        case .dxmt: return Self.isCuveeInstall(bottle.dxmt)
        }
    }

    /// True when some of the identity may be in the bottle, so unsetting it
    /// has something to remove. The engine keeps the bottle's own values.
    static func carriesIdentity(_ bottle: Bottle) -> Bool {
        switch bottle.identity {
        case .set, .partial, .ownValues: true
        case .notSet, .notApplicable: false
        }
    }

    private static func isCuveeInstall(_ state: ComponentState) -> Bool {
        if case .installed = state { return true }
        return false
    }

    // MARK: - Selection

    public func isSelected(_ target: URL, in section: PatchSection) -> Bool {
        selection[section, default: []].contains(target)
    }

    public func setSelected(_ selected: Bool, _ target: URL, in section: PatchSection) {
        if selected {
            selection[section, default: []].insert(target)
        } else {
            selection[section, default: []].remove(target)
        }
    }

    /// Drops ticks on rows that can no longer be patched, so Apply never acts
    /// on a row whose checkbox the user cannot see ticked.
    private func pruneSelection() {
        for section in PatchSection.allCases {
            let allowed = Set(
                runners(in: section).filter { eligibility(of: $0, in: section).isAvailable }.map(\.path)
                    + bottles(in: section).filter { eligibility(of: $0, in: section).isAvailable }.map(\.path)
            )
            selection[section] = selection[section, default: []].intersection(allowed)
        }
    }

    /// The jobs Apply would run for the ticked rows, in section order.
    public func plannedJobs() -> [Job] {
        var jobs: [Job] = []
        let wine = selection[.wine, default: []]
        for runner in runners where wine.contains(runner.path) {
            jobs.append(.applyWineIdentity(runner: runner.path, bottles: familyBottles(of: runner)))
        }
        let (gptkRunners, gptkBottles) = ticked(in: .gptk)
        if !(gptkRunners.isEmpty && gptkBottles.isEmpty), let version = chosenGPTKVersion, let session = appleSession {
            jobs.append(.installGPTK(version: version, session: session, runners: gptkRunners, bottles: gptkBottles))
        }
        let (dxmtRunners, dxmtBottles) = ticked(in: .dxmt)
        if !(dxmtRunners.isEmpty && dxmtBottles.isEmpty), let build = chosenDXMTBuild {
            jobs.append(
                .installDXMT(build: build, d3d12: installsDXMTD3D12, runners: dxmtRunners, bottles: dxmtBottles))
        }
        return jobs
    }

    private func ticked(in section: PatchSection) -> (runners: [URL], bottles: [URL]) {
        let chosen = selection[section, default: []]
        return (
            runners(in: section).map(\.path).filter(chosen.contains),
            bottles(in: section).map(\.path).filter(chosen.contains)
        )
    }

    /// Why Apply cannot run right now, or nil when it can.
    public var applyBlockedReason: String? {
        if run.isRunning { return "Working…" }
        let gptkTicked = !selection[.gptk, default: []].isEmpty
        if gptkTicked, appleSession == nil { return "Sign in with Apple to install GPTK." }
        if gptkTicked, chosenGPTKVersion == nil { return "Waiting for the list of GPTK versions." }
        if !selection[.dxmt, default: []].isEmpty, chosenDXMTBuild == nil {
            return "Waiting for the list of DXMT builds."
        }
        if selection.values.allSatisfy(\.isEmpty) { return "Tick what you want to patch." }
        return nil
    }

    /// Number of rows ticked across all sections.
    public var tickedCount: Int {
        selection.values.reduce(0) { $0 + $1.count }
    }

    // MARK: - GPTK and Apple sign-in

    public var chosenGPTKVersion: GPTKVersion? {
        guard let versions = gptkVersions.value else { return nil }
        return versions.first { $0.id == chosenGPTKVersionID } ?? versions.first
    }

    /// Takes the cookies of a finished sign-in, keeps them in the session
    /// store and checks them by asking Apple for the downloads.
    public func signedIn(with cookies: [SessionCookie]) async {
        let session = AppleSession(cookies: AppleSession.appleCookies(from: cookies), signedInAt: .now)
        appleSession = session
        do {
            try sessionStore.save(session)
        } catch {
            notice = "Signed in, but the session could not be kept: \(error.localizedDescription)"
        }
        appendLog("Signed in to Apple Developer (\(session.cookies.count) cookies kept)")
        await loadGPTKVersions()
    }

    /// Forgets the session, here and in the session store.
    public func signOut() {
        appleSession = nil
        gptkVersions = .idle
        chosenGPTKVersionID = nil
        selection[.gptk] = []
        try? sessionStore.delete()
        appendLog("Signed out of Apple Developer")
    }

    public func loadGPTKVersions() async {
        guard let session = appleSession else { return }
        gptkVersions = .loading
        do {
            gptkVersions = .loaded(try await engine.listGPTKVersions(session: session))
        } catch EngineError.appleSessionExpired {
            expireSession()
        } catch {
            gptkVersions = .failed(error.localizedDescription)
        }
    }

    private func expireSession() {
        signOut()
        notice = EngineError.appleSessionExpired.errorDescription
    }

    /// Hosts the sign-in page loaded frames from, in this launch.
    public private(set) var signInFrameHosts: Set<String> = []

    /// Logs, once per host, a frame Apple's sign-in page loaded: the host
    /// only, never the address, so it can show which hosts the sign-in flow
    /// needs without recording anything about the account.
    public func noteSignInFrameHost(_ host: String) {
        let host = host.lowercased()
        guard signInFrameHosts.insert(host).inserted else { return }
        appendLog("Sign-in page loaded a frame from \(host)")
    }

    // MARK: - DXMT

    public var chosenDXMTBuild: DXMTBuild? {
        guard let builds = dxmtBuilds.value else { return nil }
        return builds.first { $0.id == chosenDXMTBuildID } ?? builds.first { build in
            if case .release = build.source { return true }
            return false
        }
    }

    /// Whether the Direct3D 12 toggle can be used with the chosen build.
    public var dxmtD3D12Eligibility: Eligibility {
        guard let build = chosenDXMTBuild else { return .unavailable("Waiting for the list of DXMT builds.") }
        return build.carriesD3D12 ? .available : .unavailable("\(build.shortName) is built without Direct3D 12.")
    }

    /// What an install will do: the wish, held only for a build that has it.
    public var installsDXMTD3D12: Bool {
        wantsDXMTD3D12 && dxmtD3D12Eligibility.isAvailable
    }

    public func loadDXMTBuilds() async {
        dxmtBuilds = .loading
        do {
            dxmtBuilds = .loaded(try await engine.listDXMTBuilds())
        } catch {
            dxmtBuilds = .failed(error.localizedDescription)
        }
    }

    // MARK: - Running jobs

    /// Runs every planned job, one after another, then checks the disk again
    /// so the rows show what is really there now.
    public func apply() async {
        guard applyBlockedReason == nil else { return }
        let jobs = plannedJobs()
        await perform(jobs, labels: jobs.map(Self.section(of:)))
        selection = [:]
    }

    /// Puts one row back the way it was.
    public func restore(_ target: URL, in section: PatchSection) async {
        guard !run.isRunning else { return }
        let isRunner = runners.contains { $0.path == target }
        let job: Job
        switch section {
        case .wine:
            guard let runner = runners.first(where: { $0.path == target }) else { return }
            job = .restoreWineIdentity(runner: target, bottles: familyBottles(of: runner))
        case .gptk:
            job = .restoreGPTK(runners: isRunner ? [target] : [], bottles: isRunner ? [] : [target])
        case .dxmt:
            job = .restoreDXMT(runners: isRunner ? [target] : [], bottles: isRunner ? [] : [target])
        }
        await perform([job], labels: [section])
    }

    /// Families whose bottles the Wine section lists, because they follow a
    /// Wine job: those that have bottles and have any found. Yaagl's prefix is
    /// part of the runner, so it never gets bottle rows there.
    public var wineBottleFamilies: [RunnerKind] {
        RunnerKind.allCases.filter { kind in kind.hasBottles && bottles.contains { $0.runner == kind } }
    }

    /// Every bottle of a runner's family, for a Wine job on it. The engine
    /// decides which of them it changes (for example, it keeps the identity
    /// in bottles while another install still reports it) and says why for
    /// each one it leaves alone. A family that runs its games inside the
    /// runner has none to give.
    func familyBottles(of runner: Runner) -> [URL] {
        guard runner.kind.hasBottles else { return [] }
        return bottles.filter { $0.runner == runner.kind }.map(\.path)
    }

    private static func section(of job: Job) -> PatchSection {
        switch job {
        case .applyWineIdentity, .restoreWineIdentity: .wine
        case .installGPTK, .restoreGPTK: .gptk
        case .installDXMT, .restoreDXMT: .dxmt
        }
    }

    private func perform(_ jobs: [Job], labels: [PatchSection]) async {
        guard !jobs.isEmpty else { return }
        for (job, section) in zip(jobs, labels) {
            for target in job.targets { results[ResultKey(section, target)] = nil }
        }
        run = .running(step: "Starting")
        var tally = Tally()

        for (job, section) in zip(jobs, labels) {
            var reported = Set<URL>()
            do {
                for try await event in engine.run(job) {
                    switch event {
                    case .step(let step):
                        run = .running(step: step)
                    case .log(let line):
                        appendLog(line)
                    case .finished(let target, let outcome):
                        reported.insert(target)
                        results[ResultKey(section, target)] = outcome
                        tally.count(outcome)
                    }
                }
            } catch {
                if case EngineError.appleSessionExpired = error { expireSession() }
                appendLog("Failed: \(error.localizedDescription)")
                for target in job.targets where !reported.contains(target) {
                    results[ResultKey(section, target)] = .failed(error.localizedDescription)
                    reported.insert(target)
                    tally.count(.failed(error.localizedDescription))
                }
            }
            // A target the engine never reported on was not checked; saying
            // nothing would let the row look done.
            for target in job.targets where !reported.contains(target) {
                results[ResultKey(section, target)] = .failed(Self.noReport)
                tally.count(.failed(Self.noReport))
            }
        }
        run = .finished(tally)
        appendLog("Finished: \(tally.summary)")
        await refresh()
    }

    /// Result of a target the engine never reported on: it was not checked,
    /// and saying nothing would let the row look done.
    static let noReport = "The engine did not report a result."

    public func clearResults() {
        results = [:]
        if !run.isRunning { run = .idle }
    }

    private func appendLog(_ text: String) {
        log.append(LogLine(id: log.count, time: .now, text: text))
    }
}
