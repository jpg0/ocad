// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "OpenVCADShell",
    platforms: [.macOS(.v13)],
    products: [
        .executable(name: "OpenVCADShell", targets: ["OpenVCADShell"]),
        .library(name: "OpenVCADKit", targets: ["OpenVCADKit"]),
        .executable(name: "probe", targets: ["probe"]),
    ],
    targets: [
        // The Engine/Kernel client: spawns the warm Engine pool and the Kernel,
        // and turns a Model into a Mesh. No AppKit, so it is testable headlessly.
        .target(name: "OpenVCADKit"),
        // A tiny CLI over the pipeline, for headless debugging.
        .executableTarget(name: "probe", dependencies: ["OpenVCADKit"]),
        // The macOS app: editor + viewport + status, over OpenVCADKit.
        .executableTarget(name: "OpenVCADShell", dependencies: ["OpenVCADKit"]),
        .testTarget(name: "OpenVCADKitTests", dependencies: ["OpenVCADKit"]),
    ]
)
