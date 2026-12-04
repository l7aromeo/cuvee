import Foundation
import Testing

@Test func aTestsFolderIsNamedForThisProcessUnderCuveeTests() {
    let folder = scratchFolder()
    let parent = folder.deletingLastPathComponent()
    #expect(parent.lastPathComponent == "cuvee-tests")
    let temporary = FileManager.default.temporaryDirectory.standardizedFileURL
    #expect(parent.deletingLastPathComponent().standardizedFileURL == temporary)
    #expect(folder.lastPathComponent.hasPrefix("\(ProcessInfo.processInfo.processIdentifier)-"))
    #expect(scratchFolder() != folder)
}

@Test func aMadeUpWorldsFolderGoesWhenTheWorldIsReleased() throws {
    var root: URL?
    do {
        let world = try MadeUpWorld()
        root = world.root
        #expect(FileManager.default.fileExists(atPath: world.root.path(percentEncoded: false)))
    }
    let path = try #require(root).path(percentEncoded: false)
    #expect(!FileManager.default.fileExists(atPath: path))
}
