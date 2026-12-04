// swift-tools-version:5.9
import PackageDescription

let package = Package(
    name: "OCADShell",
    platforms: [.macOS(.v13)],
    products: [
        .executable(name: "OCAD", targets: ["OCADShell"]),
        .library(name: "OCADKit", targets: ["OCADKit"]),
        .executable(name: "probe", targets: ["probe"]),
    ],
    dependencies: [
        .package(url: "https://github.com/gonzalezreal/swift-markdown-ui", from: "2.4.1"),
    ],
    targets: [
        .target(name: "OCADKit"),
        .executableTarget(name: "probe", dependencies: ["OCADKit"]),
        .executableTarget(
            name: "OCADShell",
            dependencies: [
                "OCADKit",
                .product(name: "MarkdownUI", package: "swift-markdown-ui"),
            ]
        ),
        .testTarget(name: "OCADKitTests", dependencies: ["OCADKit"]),
    ]
)
