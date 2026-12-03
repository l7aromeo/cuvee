// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "Cuvee",
    platforms: [.macOS(.v15)],
    products: [
        // For the UI tests' Xcode project (UITests/project.yml), which
        // links only this.
        .library(name: "CuveeIdentifiers", targets: ["CuveeIdentifiers"])
    ],
    dependencies: [
        // Cuvee updates itself at launch; the release pipeline embeds and
        // signs the framework. Pinned, so a build always carries the same.
        .package(url: "https://github.com/sparkle-project/Sparkle", exact: "2.10.1")
    ],
    targets: [
        // The Rust engine as a static library with its C header, written by
        // `just ffi`. Building the package before that recipe has run fails
        // on this path.
        .binaryTarget(name: "CuveeFFI", path: "Generated/CuveeFFI.xcframework"),
        // Swift face of the engine: the UniFFI bindings in Generated/ plus
        // hand-written conveniences. The generated code predates strict
        // concurrency, hence the language mode.
        .target(
            name: "CuveeBackend",
            dependencies: ["CuveeFFI"],
            swiftSettings: [.swiftLanguageMode(.v5)]
        ),
        // The app's model: what the engine found, what the user ticked, what
        // is running. No SwiftUI, so it is tested on its own.
        .target(name: "CuveeKit", dependencies: ["CuveeBackend"]),
        // The accessibility identifiers the window and its UI tests share.
        .target(name: "CuveeIdentifiers"),
        // The window, and Sparkle under it. Its resource is the app icon
        // for a run outside an app bundle, copied as it is.
        .executableTarget(
            name: "Cuvee",
            dependencies: ["CuveeKit", "CuveeIdentifiers", .product(name: "Sparkle", package: "Sparkle")],
            resources: [.copy("Resources/Icon")]),
        .testTarget(name: "CuveeBackendTests", dependencies: ["CuveeBackend"]),
        // The real engine runs in tests only over made-up folders.
        .testTarget(name: "CuveeKitTests", dependencies: ["CuveeKit", "CuveeBackend"]),
    ]
)
