import Foundation

/// Where a test's folder goes: `$TMPDIR/cuvee-tests/<pid>-<UUID>`, beside
/// the Rust tests' folders. A run stopped partway removes nothing; the pid
/// in the name lets the next Rust test run remove what it left once this
/// process has ended. The folder is not made here. CuveeBackendTests has
/// the same function, as the two test targets share no code.
func scratchFolder() -> URL {
    FileManager.default.temporaryDirectory.appending(
        path: "cuvee-tests/\(ProcessInfo.processInfo.processIdentifier)-\(UUID().uuidString)",
        directoryHint: .isDirectory)
}
