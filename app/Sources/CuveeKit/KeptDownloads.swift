import Foundation

extension AppModel {
    /// Reads how much space the downloads kept for reuse take, and which
    /// of the versions and builds offered are among them.
    func loadKeptDownloads() async {
        keptDownloads = try? await engine.keptDownloadsSize()
        await loadKeptGPTK()
        await loadKeptDXMT()
    }

    /// Asks the engine which GPTK versions the pickers offer are kept.
    func loadKeptGPTK() async {
        var kept = Set<String>()
        for version in gptkPickerVersions where await engine.isKept(version) { kept.insert(version.id) }
        keptGPTKIDs = kept
    }

    /// Asks the engine which DXMT builds listed are kept.
    func loadKeptDXMT() async {
        var kept = Set<String>()
        for build in dxmtBuilds.value ?? [] where await engine.isKept(build) { kept.insert(build.id) }
        keptDXMTIDs = kept
    }

    /// True when `job` installs a download kept for reuse, which it then
    /// downloads no more.
    func usesKeptDownload(_ job: Job) -> Bool {
        switch job {
        case .installGPTK(let version?, _, _, _, _, _): keptGPTKIDs.contains(version.id)
        case .installDXMT(let build?, _, _, _, _, _): keptDXMTIDs.contains(build.id)
        default: false
        }
    }

    /// What the Activity page says about the downloads kept for reuse; nil
    /// when their size could not be read.
    public var keptDownloadsLine: String? {
        guard let bytes = keptDownloads else { return nil }
        let held = bytes == 0 ? "No downloads are kept." : "Kept downloads take \(Self.size(bytes))."
        return held + " " + Self.keptDownloadsWhy
    }

    /// Why downloads are kept, beside how much space they take.
    public static let keptDownloadsWhy =
        "Cuvee keeps the last two GPTK and DXMT downloads and checks each again before using it, "
        + "so installing one again downloads nothing."

    /// True when Clear Downloads has something to clear and nothing runs.
    public var canClearKeptDownloads: Bool {
        !run.isRunning && (keptDownloads ?? 0) > 0
    }

    /// Removes the downloads kept for reuse, saying in Activity how much
    /// space that freed, or why it could not.
    public func clearKeptDownloads() async {
        guard canClearKeptDownloads else { return }
        do {
            let freed = try await engine.clearKeptDownloads()
            appendLog("Cleared the kept downloads, freeing \(Self.size(freed))")
        } catch {
            let why = "The kept downloads could not be cleared: \(error.localizedDescription)"
            appendLog(why)
            notice = why
        }
        await loadKeptDownloads()
    }

    /// Bytes as Finder writes them.
    nonisolated static func size(_ bytes: UInt64) -> String {
        Int64(clamping: bytes).formatted(.byteCount(style: .file))
    }
}
