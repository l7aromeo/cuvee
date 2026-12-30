import CuveeBackend
import Foundation

@testable import CuveeKit

/// A made-up home with its own Applications folder in a temporary folder.
/// The real engine reads only this, never what is installed on the machine
/// running the tests.
///
/// It starts empty; each builder adds the least the engine accepts: a
/// CrossOver bundle with no Wine in it, or a bottle with only its config.
/// Its folder goes when the world is released, at the end of the test that
/// made it.
final class MadeUpWorld: Sendable {
    /// A macOS whose D3DMetal keeps DLSS on: the one a world runs as unless
    /// a test names another.
    static let dlssMacOS: UInt32 = 26

    let root: URL
    /// The macOS the engine runs as, so no answer depends on the Mac
    /// running the tests.
    let macOSMajor: UInt32

    init(macOSMajor: UInt32 = dlssMacOS) throws {
        root = scratchFolder()
        self.macOSMajor = macOSMajor
        try FileManager.default.createDirectory(at: home, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: applications, withIntermediateDirectories: true)
    }

    deinit {
        try? FileManager.default.removeItem(at: root)
    }

    var home: URL { root.appending(path: "home", directoryHint: .isDirectory) }
    var applications: URL { root.appending(path: "Applications", directoryHint: .isDirectory) }
    var crossOver: URL { applications.appending(path: "CrossOver.app", directoryHint: .isDirectory) }
    var bottles: URL {
        home.appending(path: "Library/Application Support/CrossOver/Bottles", directoryHint: .isDirectory)
    }

    var yaagl: URL {
        home.appending(path: "Library/Application Support/Yaagl OS", directoryHint: .isDirectory)
    }

    func bottle(_ name: String) -> URL {
        bottles.appending(path: name, directoryHint: .isDirectory)
    }

    /// The bridge's engine over this world, its signing key kept in memory.
    var bridge: CuveeEngine { bridge(keys: MemoryKeys()) }

    func bridge(keys: MemoryKeys) -> CuveeEngine {
        CuveeEngine.inFolders(
            home: BackendEngine.path(of: home), applications: [BackendEngine.path(of: applications)], keyStore: keys,
            macosMajor: macOSMajor)
    }

    /// The app's engine over this world.
    var engine: BackendEngine { BackendEngine(engine: bridge) }

    func engine(keys: MemoryKeys) -> BackendEngine { BackendEngine(engine: bridge(keys: keys)) }

    /// The engine for a model: the real one over these folders, except that
    /// DXMT's listing, which a refresh asks for and which would reach
    /// GitHub, answers with no builds. No test reaches the network.
    var offline: OfflineDXMT { OfflineDXMT(engine) }

    /// Adds a CrossOver bundle with no Wine inside: the engine finds it and
    /// has nothing to patch.
    func addCrossOver() throws {
        let support = crossOver.appending(path: "Contents/SharedSupport/CrossOver")
        try FileManager.default.createDirectory(at: support, withIntermediateDirectories: true)
        try Self.infoPlist.write(
            to: crossOver.appending(path: "Contents/Info.plist"), atomically: true, encoding: .utf8)
    }

    /// Adds a bottle set to D3DMetal.
    func addBottle(_ name: String) throws {
        try write(Self.bottleConf, toBottle: name)
    }

    /// Adds a bottle set to D3DMetal that already reports the NVIDIA card:
    /// the two settings Cuvee writes, with the values it writes.
    func addBottleWithIdentity(_ name: String) throws {
        try write(Self.bottleConf + Self.identityLines, toBottle: name)
    }

    /// Adds a bottle on CrossOver's Auto, which writes no backend, that got
    /// the same two settings while it ran D3DMetal.
    func addBottleMovedToAuto(_ name: String) throws {
        try write(Self.bottleConf.replacing(Self.backendLine, with: "") + Self.identityLines, toBottle: name)
    }

    private func write(_ conf: String, toBottle name: String) throws {
        try FileManager.default.createDirectory(at: bottle(name), withIntermediateDirectories: true)
        try conf.write(to: bottle(name).appending(path: "cxbottle.conf"), atomically: true, encoding: .utf8)
    }

    /// Adds a Yaagl data folder whose Wine holds nothing to patch, and its
    /// launcher, which runs that Wine build with DXMT.
    func addYaagl() throws {
        let files = FileManager.default
        try files.createDirectory(at: yaagl.appending(path: "wine"), withIntermediateDirectories: true)
        try files.createDirectory(at: yaagl.appending(path: ".storage"), withIntermediateDirectories: true)
        try Self.yaaglWineTag.write(
            to: yaagl.appending(path: ".storage/wine_tag.neustorage"), atomically: true, encoding: .utf8)
        let resources = applications.appending(path: "Yaagl OS.app/Contents/Resources")
        try files.createDirectory(at: resources, withIntermediateDirectories: true)
        try "[{id:\"\(Self.yaaglWineTag)\",renderBackend:\"dxmt\"}]".write(
            to: resources.appending(path: "resources.neu"), atomically: true, encoding: .utf8)
    }

    /// The made-up Wine build's name, as Yaagl stores it and its launcher
    /// lists it.
    static let yaaglWineTag = "1.0-made-up"

    /// Puts a plain file where the bottles folder belongs, so listing
    /// bottles fails.
    func breakBottlesFolder() throws {
        try FileManager.default.createDirectory(
            at: bottles.deletingLastPathComponent(), withIntermediateDirectories: true)
        try Data().write(to: URL(filePath: BackendEngine.path(of: bottles), directoryHint: .notDirectory))
    }

    /// The version is a CrossOver 27 build number; the identifier is what
    /// the engine checks to call a bundle CrossOver.
    static let infoPlist = """
        <?xml version="1.0" encoding="UTF-8"?>
        <!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
        <plist version="1.0">
        <dict>
        <key>CFBundleIdentifier</key>
        <string>com.codeweavers.CrossOver</string>
        <key>CFBundleVersion</key>
        <string>27.0.0.1</string>
        </dict>
        </plist>

        """

    static let bottleConf = """
        [Bottle]
        "WineArch" = "win64"

        [EnvironmentVariables]
        \(backendLine)

        """
    static let backendLine = """
        "CX_GRAPHICS_BACKEND" = "d3dmetal"
        """

    /// Appended to the [EnvironmentVariables] section above: the RTX 5090's
    /// device id and name, as the engine sets them.
    static let identityLines = """
        "D3DM_DEVICE_ID" = "0x2B85"
        "D3DM_DEVICE_DESCRIPTION" = "NVIDIA GeForce RTX 5090"

        """
}

/// The signing key in memory, as the Keychain would hold it, never the real
/// Keychain. With a `failure`, every load and save fails with that sentence.
final class MemoryKeys: KeyStore, @unchecked Sendable {
    private let lock = NSLock()
    private var key: Data?
    private let failure: String?

    init(failure: String? = nil) {
        self.failure = failure
    }

    func load() throws -> Data? {
        if let failure { throw KeyStoreError.Failed(message: failure) }
        return lock.withLock { key }
    }

    func save(key: Data) throws {
        if let failure { throw KeyStoreError.Failed(message: failure) }
        lock.withLock { self.key = key }
    }
}

/// An engine that answers DXMT's listing with no builds and hands
/// everything else to the real engine.
struct OfflineDXMT: PatchEngine {
    let real: BackendEngine

    init(_ real: BackendEngine) {
        self.real = real
    }

    var unavailableSections: [PatchSection: String] { real.unavailableSections }
    func listRunners() async throws -> [CuveeKit.Runner] { try await real.listRunners() }
    func inspectRunner(at url: URL) async throws -> CuveeKit.Runner { try await real.inspectRunner(at: url) }
    func listBottles() async throws -> [CuveeKit.Bottle] { try await real.listBottles() }
    func inspectBottle(at url: URL) async throws -> CuveeKit.Bottle { try await real.inspectBottle(at: url) }
    func listGPTKVersions(session: AppleSession) async -> AppleReply<[GPTKVersion]> {
        await real.listGPTKVersions(session: session)
    }
    func listDXMTBuilds() async throws -> DXMTListing { DXMTListing(builds: []) }
    func run(_ job: Job) -> AsyncThrowingStream<JobEvent, any Error> { real.run(job) }
    func run(_ job: Job, cancellation: Cancellation) -> AsyncThrowingStream<JobEvent, any Error> {
        real.run(job, cancellation: cancellation)
    }
}
