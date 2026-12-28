// swift-tools-version: 6.2
// The same as Package.swift. From this version of Swift on the parts of FluidAudio that speak and rewrite numbers can stay out.
import PackageDescription

let package = Package(
    name: "listen",
    platforms: [.macOS(.v14)],
    dependencies: [.package(url: "https://github.com/FluidInference/FluidAudio.git", exact: "0.18.8", traits: ["Diarizer"])],
    targets: [.executableTarget(name: "listen", dependencies: ["FluidAudio"])]
)
