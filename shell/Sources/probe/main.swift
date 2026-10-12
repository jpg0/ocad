import Foundation
import OpenVCADKit

// A tiny CLI over the pipeline, for headless debugging:
//   swift run probe [model-file]
// Resolves the Engine/Kernel from the repo it lives in.
let root = URL(fileURLWithPath: FileManager.default.currentDirectoryPath).deletingLastPathComponent()
let engine = root.appendingPathComponent("engine/_build/default/bin/serve.bc")
let lib = root.appendingPathComponent("engine/_build/default/lib")
let kernel = root.appendingPathComponent("target/debug/kernel-host")

let model: String
if CommandLine.arguments.count > 1 {
    model = try String(contentsOfFile: CommandLine.arguments[1], encoding: .utf8)
} else {
    model = "sphere ~radius:3. ()"
}

let pipeline = try Pipeline(engineBinary: engine, libDirectory: lib, kernelBinary: kernel)
defer { pipeline.close() }
do {
    let render = try pipeline.render(model: model)
    print("ok: \(render.mesh.triangles.count) triangles, fidelity \(render.fidelity)")
} catch {
    print("error: \(error)")
}
