import Foundation
import PathKit
import ProjectSpec
import Version
import XcodeGenKit

// Writes the Xcode project the spec at the one argument describes, beside
// it, as `xcodegen generate --spec <spec>` does, without the command line's
// cache and hooks, which Cuvee's spec does not use.

/// The XcodeGen release Package.swift pins, which the spec is read as.
let xcodeGenVersion = Version("2.49.0")

/// The name the generated project's per-user data goes under. Fixed, so no
/// user name of the machine that generated it ends up in the project.
let userName = "cuvee"

/// sysexits.h's EX_USAGE: the command was used wrongly.
let usageExitCode: Int32 = 64

guard CommandLine.arguments.count == 2 else {
    FileHandle.standardError.write(Data("usage: generate-xcodeproj <project.yml>\n".utf8))
    exit(usageExitCode)
}
let spec = Path(CommandLine.arguments[1]).absolute()
let project = try SpecLoader(version: xcodeGenVersion).loadProject(path: spec, projectRoot: nil, variables: [:])
try project.validateMinimumXcodeGenVersion(xcodeGenVersion)
try project.validate()
let writer = FileWriter(project: project)
try writer.writePlists()
let directory = spec.parent()
let generated = try ProjectGenerator(project: project).generateXcodeProject(in: directory, userName: userName)
let path = directory + "\(project.name).xcodeproj"
try writer.writeXcodeProject(generated, to: path)
print("wrote \(path)")
