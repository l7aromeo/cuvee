import Foundation

/// An engine that answers with sample data and pretends to patch, so every
/// state of the window can be shown and tested without the Rust engine and
/// without touching the disk. The window labels it as sample data.
public actor PreviewEngine: PatchEngine {
    /// A named set of sample installs and bottles.
    public enum Scenario: String, Sendable, CaseIterable {
        /// Like the developer Mac: CrossOver Preview patched, Yaagl patched
        /// with one setting of the user's own, one D3DMetal and one DXMT
        /// bottle.
        case typical
        /// Fresh installs: nothing patched, one bundle never opened.
        case fresh
        /// One of every state the window can show, including a running app.
        case allStates
        /// Nothing installed.
        case empty
    }

    private var runners: [Runner]
    private var bottles: [Bottle]
    private let builds: [DXMTBuild]
    private let versions: [GPTKVersion]
    /// Pause between simulated steps; zero in tests.
    private let stepDelay: Duration
    /// Targets whose jobs end in failure, to show and test that path.
    private let failing: Set<URL>
    /// When false, ``listGPTKVersions(session:)`` answers as Apple does for a
    /// session it no longer accepts.
    private var acceptsSession: Bool

    public init(
        scenario: Scenario = .typical,
        stepDelay: Duration = .milliseconds(400),
        failing: Set<URL> = [],
        acceptsSession: Bool = true
    ) {
        let sample = Sample.make(scenario)
        runners = sample.runners
        bottles = sample.bottles
        builds = Sample.dxmtBuilds
        versions = Sample.gptkVersions
        self.stepDelay = stepDelay
        self.failing = failing.union(sample.failing)
        self.acceptsSession = acceptsSession
    }

    public func setAcceptsSession(_ accepts: Bool) {
        acceptsSession = accepts
    }

    public func listRunners() async throws -> [Runner] {
        try await pause()
        return runners
    }

    public func inspectRunner(at url: URL) async throws -> Runner {
        try await pause()
        if let known = runners.first(where: { $0.path == url }) { return known }
        guard url.pathExtension == "app" else {
            throw EngineError.failed("\(url.lastPathComponent) is not a CrossOver app.")
        }
        let runner = Runner(
            kind: .crossover,
            name: url.deletingPathExtension().lastPathComponent,
            path: url,
            version: "26.1.0",
            wineVersion: "10.0",
            wine: .unsupported(reason: "CrossOver 26.1.0 has a winemac.so build the patch was not written for."),
            gptk: .stock(version: "3.0"),
            dxmt: .stock(version: "v0.71"),
            pickedByHand: true
        )
        runners.append(runner)
        return runner
    }

    public func listBottles() async throws -> [Bottle] {
        try await pause()
        return bottles
    }

    public func inspectBottle(at url: URL) async throws -> Bottle {
        try await pause()
        if let known = bottles.first(where: { $0.path == url }) { return known }
        let bottle = Bottle(
            name: url.lastPathComponent,
            path: url,
            runner: .crossover,
            backend: .d3dmetal,
            identity: .notSet,
            pickedByHand: true
        )
        bottles.append(bottle)
        return bottle
    }

    public func listGPTKVersions(session: AppleSession) async throws -> [GPTKVersion] {
        try await pause()
        guard acceptsSession, !session.cookies.isEmpty else { throw EngineError.appleSessionExpired }
        return versions
    }

    /// The sample engine serves every section.
    public nonisolated var unavailableSections: [PatchSection: String] { [:] }

    public func listDXMTBuilds() async throws -> [DXMTBuild] {
        try await pause()
        return builds
    }

    public nonisolated func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> {
        AsyncThrowingStream { continuation in
            let task = Task {
                do {
                    try await self.simulate(job) { continuation.yield($0) }
                    continuation.finish()
                } catch {
                    continuation.finish(throwing: error)
                }
            }
            continuation.onTermination = { _ in task.cancel() }
        }
    }

    // MARK: - Simulation

    private func pause() async throws {
        if stepDelay > .zero { try await Task.sleep(for: stepDelay / 2) }
    }

    private func simulate(_ job: Job, emit: @Sendable (JobEvent) -> Void) async throws {
        try refuseBottlesWhereThereAreNone(job)
        let targets = job.targets
        for step in Self.steps(for: job) {
            emit(.step(step))
            emit(.log(step))
            if stepDelay > .zero { try await Task.sleep(for: stepDelay) }
        }
        if case .installGPTK = job, !acceptsSession { throw EngineError.appleSessionExpired }

        for target in targets {
            try Task.checkCancellation()
            let name = target.lastPathComponent
            emit(.step("Updating \(name)"))
            if stepDelay > .zero { try await Task.sleep(for: stepDelay) }
            if failing.contains(target) {
                emit(.log("\(name): could not write winemac.so (permission denied)"))
                emit(.finished(target: target, .failed("Could not write winemac.so: permission denied.")))
            } else {
                emit(.log("\(name): done"))
                apply(job, to: target)
                emit(.finished(target: target, .done))
            }
        }
    }

    /// The engine refuses a whole Wine job that names a bottle for a runner
    /// that has none, before touching anything; so does the sample.
    private func refuseBottlesWhereThereAreNone(_ job: Job) throws {
        switch job {
        case .applyWineIdentity(let target, let named), .restoreWineIdentity(let target, let named):
            guard let runner = runners.first(where: { $0.path == target }), !runner.kind.hasBottles,
                let bottle = named.first
            else { return }
            throw EngineError.failed(
                "\(bottle.lastPathComponent) cannot be part of a job on \(runner.name), "
                    + "which runs its games in its own prefix")
        default:
            return
        }
    }

    private static func steps(for job: Job) -> [String] {
        switch job {
        case .applyWineIdentity: ["Checking Wine build", "Keeping the original files"]
        case .restoreWineIdentity: ["Finding the kept originals"]
        case .installGPTK(let version, _, _, _):
            ["Downloading GPTK \(version.version)", "Opening the disk image", "Signing DLLs"]
        case .restoreGPTK: ["Finding the kept originals"]
        case .installDXMT(let build, let d3d12, _, _):
            ["Downloading DXMT \(build.shortName)" + (d3d12 ? " with Direct3D 12" : ""), "Signing DLLs"]
        case .restoreDXMT: ["Finding the kept originals"]
        }
    }

    /// Changes the sample data the way the real job would change the disk, so
    /// the next listing reports the new state.
    private func apply(_ job: Job, to target: URL) {
        if let index = runners.firstIndex(where: { $0.path == target }) {
            switch job {
            case .applyWineIdentity:
                runners[index].wine = .patched
                for part in runners[index].wineParts.indices {
                    if case .ownValues = runners[index].wineParts[part].state { continue }
                    runners[index].wineParts[part].state = .patched
                }
            case .restoreWineIdentity:
                runners[index].wine = .original
                for part in runners[index].wineParts.indices { runners[index].wineParts[part].state = .original }
            case .installGPTK(let version, _, _, _): runners[index].gptk = .installed(version: version.version)
            case .restoreGPTK: runners[index].gptk = .stock(version: "3.0")
            case .installDXMT(let build, _, _, _): runners[index].dxmt = .installed(version: build.shortName)
            case .restoreDXMT: runners[index].dxmt = .stock(version: "v0.71")
            }
        }
        if let index = bottles.firstIndex(where: { $0.path == target }) {
            switch job {
            case .applyWineIdentity: bottles[index].identity = .set
            case .restoreWineIdentity: bottles[index].identity = .notSet
            case .installGPTK(let version, _, _, _): bottles[index].gptk = .installed(version: version.version)
            case .restoreGPTK: bottles[index].gptk = .absent
            case .installDXMT(let build, _, _, _): bottles[index].dxmt = .installed(version: build.shortName)
            case .restoreDXMT: bottles[index].dxmt = .absent
            }
        }
    }
}

/// The sample data itself, modelled on what the developer Mac really holds.
enum Sample {
    struct Set {
        var runners: [Runner]
        var bottles: [Bottle]
        var failing: Swift.Set<URL> = []
    }

    static let home = URL(filePath: "/Users/sample", directoryHint: .isDirectory)
    static let crossOver = URL(filePath: "/Applications/CrossOver.app", directoryHint: .isDirectory)
    static let crossOverPreview = URL(filePath: "/Applications/CrossOver Preview.app", directoryHint: .isDirectory)
    static let yaagl = home.appending(path: "Library/Application Support/Yaagl OS", directoryHint: .isDirectory)
    static let bottleRoot = home.appending(path: "CrossOverBottles", directoryHint: .isDirectory)

    /// Yaagl's four parts, as the engine labels them.
    static func yaaglParts(
        _ winemac: WinePart.State, _ win32u: WinePart.State, _ dxmtConf: WinePart.State, _ nvidiaMode: WinePart.State
    ) -> [WinePart] {
        [
            WinePart("winemac.so", winemac), WinePart("win32u.so", win32u), WinePart("dxmt.conf", dxmtConf),
            WinePart("NVIDIA mode", nvidiaMode),
        ]
    }

    static func make(_ scenario: PreviewEngine.Scenario) -> Set {
        switch scenario {
        case .typical:
            return Set(
                runners: [
                    Runner(
                        kind: .crossover, name: "CrossOver Preview", path: crossOverPreview,
                        version: "27.0.0.41303", wineVersion: "11.21", wine: .patchedEarlierIdentity,
                        gptk: .installed(version: "4.0 beta 3"),
                        gptkFolders: [
                            GPTKFolder(name: "apple_gptk", version: "4.0b3", identity: .patchedEarlierIdentity),
                            GPTKFolder(name: "apple_gptk3", version: "3.0", identity: .original),
                        ],
                        dxmt: .installed(version: "v0.80")),
                    Runner(
                        kind: .yaagl, name: "Yaagl OS", path: yaagl, version: nil, wineVersion: "11.8",
                        wine: .patched,
                        wineParts: yaaglParts(
                            .patched, .patched, .ownValues(keys: ["dxgi.customDeviceDesc"]), .patched),
                        renderBackend: .dxmt, dxmt: .stock(version: "v0.74")),
                ],
                bottles: [
                    Bottle(
                        name: "D3DMetal", path: bottleRoot.appending(path: "D3DMetal"), runner: .crossover,
                        backend: .d3dmetal, identity: .set, gptk: .installed(version: "4.0 beta 3")),
                    Bottle(
                        name: "DXMT", path: bottleRoot.appending(path: "DXMT"), runner: .crossover,
                        backend: .dxmt, identity: .set, dxmt: .installed(version: "v0.80")),
                ]
            )
        case .fresh:
            return Set(
                runners: [
                    Runner(
                        kind: .crossover, name: "CrossOver", path: crossOver, version: "27.0.0.41303",
                        wineVersion: "11.21", wine: .original, gptk: .stock(version: "3.0"),
                        dxmt: .stock(version: "v0.71"),
                        blockers: [Blocker(.awaitingFirstLaunch, "CrossOver has never been opened. Open it once and quit it, then try again.")]),
                    Runner(
                        kind: .crossover, name: "CrossOver Preview", path: crossOverPreview,
                        version: "27.0.0.41303", wineVersion: "11.21", wine: .original,
                        gptk: .stock(version: "3.0"), dxmt: .stock(version: "v0.71")),
                ],
                bottles: [
                    Bottle(
                        name: "Steam", path: bottleRoot.appending(path: "Steam"), runner: .crossover,
                        backend: .d3dmetal, identity: .notSet)
                ]
            )
        case .allStates:
            let failingBottle = bottleRoot.appending(path: "Locked")
            return Set(
                runners: [
                    Runner(
                        kind: .crossover, name: "CrossOver", path: crossOver, version: "27.0.0.41303",
                        wineVersion: "11.21", wine: .patchedEarlierIdentity,
                        gptk: .stock(version: "4.0 beta 3"),
                        gptkFolders: [
                            GPTKFolder(name: "apple_gptk", version: "4.0b3", identity: .patchedEarlierIdentity),
                            GPTKFolder(name: "apple_gptk3", version: "3.0", identity: .original),
                        ],
                        dxmt: .stock(version: "v0.71"),
                        blockers: [Blocker(.running, "CrossOver is running. Quit it, including any running bottles, and try again.")]),
                    Runner(
                        kind: .crossover, name: "CrossOver Preview", path: crossOverPreview,
                        version: "27.0.0.41303", wineVersion: "11.21", wine: .partlyPatched,
                        gptk: .installed(version: "4.0 beta 1"),
                        gptkFolders: [
                            GPTKFolder(name: "apple_gptk", version: "4.0b1", identity: .partlyPatched),
                            GPTKFolder(name: "apple_gptk3", version: "3.0", identity: .original),
                        ],
                        dxmt: .installed(version: "v0.80")),
                    Runner(
                        kind: .yaagl, name: "Yaagl OS", path: yaagl, version: nil, wineVersion: "11.8",
                        wine: .partlyPatched,
                        wineParts: yaaglParts(.patched, .patched, .missing, .original),
                        renderBackend: .d3dmetal, dxmt: .unsupported(reason: "No dxmt folder in Yaagl's Wine.")),
                ],
                bottles: [
                    Bottle(
                        name: "D3DMetal", path: bottleRoot.appending(path: "D3DMetal"), runner: .crossover,
                        backend: .d3dmetal, identity: .ownValues(keys: ["VideoPciDeviceID"]),
                        gptk: .installed(version: "4.0 beta 1")),
                    Bottle(
                        name: "Locked", path: failingBottle, runner: .crossover, backend: .d3dmetal,
                        identity: .partial(missing: ["VideoPciVendorID"])),
                    Bottle(
                        name: "DXMT", path: bottleRoot.appending(path: "DXMT"), runner: .crossover,
                        backend: .dxmt, identity: .notSet),
                    Bottle(
                        name: "Old Games", path: bottleRoot.appending(path: "Old Games"), runner: .crossover,
                        backend: .other("wined3d"),
                        identity: .notApplicable(reason: "The identity applies to D3DMetal and DXMT bottles; this one uses wined3d.")),
                ],
                failing: [failingBottle]
            )
        case .empty:
            return Set(runners: [], bottles: [])
        }
    }

    static let gptkVersions: [GPTKVersion] = [
        GPTKVersion(
            id: "/Developer_Tools/Evaluation_environment_for_Windows_games_4.0_beta_3/Evaluation_environment_for_Windows_games_4.0_beta_3.dmg",
            version: "4.0 beta 3", name: "Evaluation environment for Windows games 4.0 beta 3",
            published: date("2026-11-12")),
        GPTKVersion(
            id: "/Developer_Tools/Evaluation_environment_for_Windows_games_4.0_beta_2/Evaluation_environment_for_Windows_games_4.0_beta_2.dmg",
            version: "4.0 beta 2", name: "Evaluation environment for Windows games 4.0 beta 2",
            published: date("2026-10-01")),
        GPTKVersion(
            id: "/Developer_Tools/Evaluation_environment_for_Windows_games_3.0/Evaluation_environment_for_Windows_games_3.0.dmg",
            version: "3.0", name: "Evaluation environment for Windows games 3.0",
            published: date("2026-06-09")),
    ]

    static let dxmtBuilds: [DXMTBuild] = [
        DXMTBuild(source: .release(tag: "v0.80"), date: date("2026-04-23"), subject: "DXMT v0.80", carriesD3D12: false),
        DXMTBuild(
            source: .commit(sha: "f0f9000c3a41d2be97f0e8a6d1c5b4a3e2f10987"), date: date("2026-11-30"),
            subject: "d3d11: handle typeless depth formats in CopyResource", carriesD3D12: true),
        DXMTBuild(
            source: .commit(sha: "9b2e41a7d0c3f5e6b8a9c1d2e3f405162738495a"), date: date("2026-11-27"),
            subject: "winemetal: fix leak of command buffers on device loss", carriesD3D12: true),
        DXMTBuild(
            source: .commit(sha: "c47d8e2f1a0b9c8d7e6f5a4b3c2d1e0f9a8b7c6d"), date: date("2026-11-24"),
            subject: "nvext: report driver version from NVAPI query", carriesD3D12: false),
    ]

    private static func date(_ day: String) -> Date {
        (try? Date(day, strategy: .iso8601.year().month().day())) ?? .distantPast
    }
}
