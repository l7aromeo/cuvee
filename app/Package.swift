// swift-tools-version: 6.0
import PackageDescription

let package = Package(
    name: "Cuvee",
    platforms: [.macOS(.v15)],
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
        // The window.
        .executableTarget(name: "Cuvee", dependencies: ["CuveeKit"]),
        .testTarget(name: "CuveeBackendTests", dependencies: ["CuveeBackend"]),
        // The real engine runs in tests only over made-up folders.
        .testTarget(name: "CuveeKitTests", dependencies: ["CuveeKit", "CuveeBackend"]),
    ]
)
