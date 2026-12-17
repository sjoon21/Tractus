// swift-tools-version:6.2
import PackageDescription

let package = Package(
    name: "tractus-diar",
    platforms: [.macOS("14.4")],
    products: [
        .executable(name: "tractus-diar", targets: ["tractus-diar"]),
    ],
    dependencies: [
        // Quirk: traits를 비우지 않으면 NeMo 텍스트 정규화 바이너리가 함께 링크된다.
        .package(url: "https://github.com/FluidInference/FluidAudio.git", exact: "0.17.5", traits: []),
    ],
    targets: [
        .target(name: "DiarKit"),
        .executableTarget(name: "tractus-diar", dependencies: ["DiarKit", .product(name: "FluidAudio", package: "FluidAudio")]),
        .testTarget(name: "DiarTests", dependencies: ["DiarKit", "tractus-diar"]),
    ],
    swiftLanguageModes: [.v5]
)
