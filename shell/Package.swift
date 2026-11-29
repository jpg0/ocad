// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "OpenVCADShell",
    platforms: [.macOS(.v13)],
    products: [
        .executable(name: "OpenVCAD", targets: ["OpenVCADShell"]),
        .library(name: "OpenVCADKit", targets: ["OpenVCADKit"]),
        .executable(name: "probe", targets: ["probe"]),
    ],
    dependencies: [
        .package(url: "https://github.com/gonzalezreal/swift-markdown-ui", from: "2.4.1"),
    ],
    targets: [
        .target(name: "OpenVCADKit"),
        .executableTarget(name: "probe", dependencies: ["OpenVCADKit"]),
        .executableTarget(
            name: "OpenVCADShell",
            dependencies: [
                "OpenVCADKit",
                .product(name: "MarkdownUI", package: "swift-markdown-ui"),
            ]
        ),
        .testTarget(name: "OpenVCADKitTests", dependencies: ["OpenVCADKit"]),
    ]
)
