// swift-tools-version: 6.0
// The program that turns speech into text for `src/recorder.rs`. Apple's chip for models is reached only from Swift, so this is a small program of its own. The version of FluidAudio is fixed: it is code
// from outside, and it changes only when somebody has looked at the new one.
import PackageDescription

let package = Package(
    name: "listen",
    platforms: [.macOS(.v14)],
    dependencies: [.package(url: "https://github.com/FluidInference/FluidAudio.git", exact: "0.18.8")],
    targets: [.executableTarget(name: "listen", dependencies: ["FluidAudio"])]
)
