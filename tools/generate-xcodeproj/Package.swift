// swift-tools-version: 6.0
import PackageDescription

// XcodeGen, built from source by SwiftPM so `just ui-test` needs nothing
// installed: it writes the Xcode project that wraps app/ for the UI tests
// (app/UITests/project.yml). XcodeGen is pinned, and Package.resolved pins
// what it depends on, so every machine generates the same project.
//
// XcodeGen exports its generator as a library but not its command line, so
// the one executable here calls the generator. PathKit and Version are
// XcodeGen's own dependencies, named here because its API takes their types;
// their ranges are the ones XcodeGen asks for.
let package = Package(
    name: "CuveeXcodeGen",
    platforms: [.macOS(.v14)],
    dependencies: [
        .package(url: "https://github.com/yonaskolb/XcodeGen", exact: "2.49.0"),
        .package(url: "https://github.com/kylef/PathKit.git", from: "1.0.1"),
        .package(url: "https://github.com/mxcl/Version", from: "2.0.0"),
    ],
    targets: [
        .executableTarget(
            name: "generate-xcodeproj",
            dependencies: [
                .product(name: "XcodeGenKit", package: "XcodeGen"),
                .product(name: "ProjectSpec", package: "XcodeGen"),
                .product(name: "PathKit", package: "PathKit"),
                .product(name: "Version", package: "Version"),
            ]
        )
    ]
)
