// swift-tools-version:5.10
import Foundation
import PackageDescription

let infoPlist = URL(fileURLWithPath: #filePath).deletingLastPathComponent().appendingPathComponent("Info.plist").path

let package = Package(
    name: "tractus-rec",
    platforms: [.macOS("14.4")],
    products: [
        .executable(name: "tractus-rec", targets: ["tractus-rec"]),
    ],
    targets: [
        .target(name: "RecorderKit"),
        .target(name: "ObjCCatch"),
        .executableTarget(
            name: "tractus-rec",
            dependencies: ["RecorderKit", "ObjCCatch"],
            linkerSettings: [
                .unsafeFlags(["-Xlinker", "-sectcreate", "-Xlinker", "__TEXT", "-Xlinker", "__info_plist", "-Xlinker", infoPlist]),
            ]
        ),
        .testTarget(name: "RecorderKitTests", dependencies: ["RecorderKit", "ObjCCatch", "tractus-rec"]),
    ],
    swiftLanguageVersions: [.v5]
)
