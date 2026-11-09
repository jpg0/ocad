import Foundation
import OpenVCADKit

let root = URL(fileURLWithPath: FileManager.default.currentDirectoryPath).deletingLastPathComponent()
let engine = root.appendingPathComponent("engine/_build/default/bin/serve.bc")
let lib = root.appendingPathComponent("engine/_build/default/lib")
let kernel = root.appendingPathComponent("target/debug/kernel-host")
let scad = root.appendingPathComponent("target/debug/scad-import")

let model: String
if CommandLine.arguments.count > 1 {
    model = try String(contentsOfFile: CommandLine.arguments[1], encoding: .utf8)
} else {
    model = "sphere ~radius:3. ()"
}

let pipeline = try Pipeline(
    engineBinary: engine, libDirectory: lib, kernelBinary: kernel, scadBinary: scad)
defer { pipeline.close() }
do {
    let render = try pipeline.render(model: model)
    print("ok: \(render.mesh.triangles.count) triangles, fidelity \(render.fidelity)")
    for diagnostic in render.diagnostics {
        print("diagnostic: \(diagnostic)")
    }
} catch {
    print("error: \(error)")
    for diagnostic in error.diagnostics {
        print("diagnostic: \(diagnostic)")
    }
}
