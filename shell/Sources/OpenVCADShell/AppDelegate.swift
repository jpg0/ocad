import AppKit
import SceneKit
import OpenVCADKit

/// Where the Engine and Kernel binaries live. Overridable by environment so the
/// Shell can be pointed at a build anywhere; otherwise resolved from the
/// working directory (run it from `shell/`).
struct Paths {
    let engine: URL
    let lib: URL
    let kernel: URL

    static func resolve() -> Paths {
        let env = ProcessInfo.processInfo.environment
        let cwd = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
        let root = cwd.lastPathComponent == "shell" ? cwd.deletingLastPathComponent() : cwd
        func pick(_ override: String?, _ candidate: URL) -> URL {
            if let override { return URL(fileURLWithPath: override) }
            return candidate
        }
        return Paths(
            engine: pick(env["OPENVCAD_ENGINE"], root.appendingPathComponent("engine/_build/default/bin/serve.bc")),
            lib: pick(env["OPENVCAD_LIB"], root.appendingPathComponent("engine/_build/default/lib")),
            kernel: pick(env["OPENVCAD_KERNEL"], root.appendingPathComponent("target/debug/kernel-host")))
    }
}

let defaultModel = """
(* A Model. Edit it and the preview follows. *)
cube ~size:(v 20. 20. 20.) ()
-- cylinder ~radius:5. ~height:40. ()
"""

final class AppDelegate: NSObject, NSApplicationDelegate, NSTextViewDelegate {
    private var window: NSWindow!
    private var editor: NSTextView!
    private var sceneView: SCNView!
    private var status: NSTextField!
    private var content = SCNNode()
    private var pipeline: Pipeline?
    private var debounce: Timer?
    private let renderQueue = DispatchQueue(label: "openvcad.render")

    func applicationDidFinishLaunching(_ notification: Notification) {
        buildMenu()
        buildWindow()
        preparePipeline()
        scheduleRender()
        NSApp.activate(ignoringOtherApps: true)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    // MARK: - UI

    private func buildMenu() {
        let mainMenu = NSMenu()
        let appItem = NSMenuItem()
        mainMenu.addItem(appItem)
        let appMenu = NSMenu()
        appMenu.addItem(withTitle: "Quit OpenVCAD", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appItem.submenu = appMenu
        NSApp.mainMenu = mainMenu
    }

    private func buildWindow() {
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1100, height: 720),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered, defer: false)
        window.title = "OpenVCAD"

        let split = NSSplitView()
        split.isVertical = true
        split.dividerStyle = .thin
        split.translatesAutoresizingMaskIntoConstraints = false

        // Editor
        let editorScroll = NSScrollView()
        editorScroll.hasVerticalScroller = true
        editorScroll.translatesAutoresizingMaskIntoConstraints = false
        editor = NSTextView()
        editor.isRichText = false
        editor.isAutomaticQuoteSubstitutionEnabled = false
        editor.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        editor.string = defaultModel
        editor.delegate = self
        editorScroll.documentView = editor
        editorScroll.widthAnchor.constraint(greaterThanOrEqualToConstant: 360).isActive = true

        // Viewport
        sceneView = SCNView()
        sceneView.translatesAutoresizingMaskIntoConstraints = false
        sceneView.allowsCameraControl = true
        sceneView.autoenablesDefaultLighting = false
        sceneView.backgroundColor = NSColor(calibratedWhite: 0.09, alpha: 1)
        buildScene()

        split.addArrangedSubview(editorScroll)
        split.addArrangedSubview(sceneView)

        // Status bar
        status = NSTextField(labelWithString: "booting…")
        status.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        status.textColor = .secondaryLabelColor
        status.translatesAutoresizingMaskIntoConstraints = false

        let root = NSView()
        root.addSubview(split)
        root.addSubview(status)
        NSLayoutConstraint.activate([
            split.topAnchor.constraint(equalTo: root.topAnchor),
            split.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            split.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            split.bottomAnchor.constraint(equalTo: status.topAnchor, constant: -4),
            status.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 10),
            status.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -10),
            status.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -6),
            status.heightAnchor.constraint(equalToConstant: 16),
        ])
        window.contentView = root
        window.center()
        window.makeKeyAndOrderFront(nil)
    }

    private func buildScene() {
        let scene = SCNScene()
        // Camera, looking at the origin from up-and-back.
        let camera = SCNNode()
        camera.camera = SCNCamera()
        camera.position = SCNVector3(60, -70, 50)
        camera.look(at: SCNVector3Zero)
        scene.rootNode.addChildNode(camera)
        // A key light and a fill, so an unlit-looking default doesn't read flat.
        let key = SCNNode()
        key.light = SCNLight(); key.light?.type = .directional
        key.light?.intensity = 900
        key.eulerAngles = SCNVector3(-0.9, 0.7, 0)
        scene.rootNode.addChildNode(key)
        let fill = SCNNode()
        fill.light = SCNLight(); fill.light?.type = .ambient
        fill.light?.intensity = 350
        scene.rootNode.addChildNode(fill)
        scene.rootNode.addChildNode(content)
        sceneView.scene = scene
        sceneView.pointOfView = camera
    }

    // MARK: - Pipeline

    private func preparePipeline() {
        let paths = Paths.resolve()
        for (name, url) in [("Engine", paths.engine), ("Kernel", paths.kernel)] {
            if !FileManager.default.fileExists(atPath: url.path) {
                status.stringValue = "\(name) not built at \(url.path) — run `dune build` / `cargo build`"
                status.textColor = .systemRed
                return
            }
        }
        do {
            pipeline = try Pipeline(engineBinary: paths.engine, libDirectory: paths.lib, kernelBinary: paths.kernel)
        } catch {
            status.stringValue = "failed to start the Engine: \(error)"
            status.textColor = .systemRed
        }
    }

    func textDidChange(_ notification: Notification) {
        debounce?.invalidate()
        debounce = Timer.scheduledTimer(withTimeInterval: 0.35, repeats: false) { [weak self] _ in
            self?.scheduleRender()
        }
    }

    private func scheduleRender() {
        guard let pipeline else { return }
        let model = editor.string
        renderQueue.async { [weak self] in
            let started = DispatchTime.now()
            do {
                let render = try pipeline.render(model: model)
                let ms = Double(DispatchTime.now().uptimeNanoseconds - started.uptimeNanoseconds) / 1e6
                DispatchQueue.main.async { self?.present(render, ms: ms) }
            } catch {
                DispatchQueue.main.async { self?.present(error: error) }
            }
        }
    }

    private func present(_ render: Render, ms: Double) {
        content.geometry = SceneGeometry.geometry(from: render.mesh)
        sceneView.pointOfView?.look(at: SCNVector3Zero)
        let fidelity = render.isAnalytic ? "analytic" : "fidelity \(render.fidelity)"
        var line = String(format: "%.0f ms · %d triangles · %@", ms, render.mesh.triangles.count, fidelity)
        if !render.degradations.isEmpty {
            line += " · degraded: " + render.degradations.joined(separator: "; ")
        }
        status.stringValue = line
        status.textColor = render.isAnalytic && render.degradations.isEmpty ? .secondaryLabelColor : .systemOrange
    }

    private func present(error: Error) {
        status.stringValue = "\(error)"
        status.textColor = .systemRed
    }
}

enum SceneGeometry {
    static func geometry(from mesh: Mesh) -> SCNGeometry {
        let vertices = mesh.vertices.map { SCNVector3($0.x, $0.y, $0.z) }
        let indices = mesh.triangles.flatMap { [$0.a, $0.b, $0.c] }
        let source = SCNGeometrySource(vertices: vertices)
        let element = SCNGeometryElement(indices: indices, primitiveType: .triangles)
        let geometry = SCNGeometry(sources: [source], elements: [element])
        let material = SCNMaterial()
        material.lightingModel = .physicallyBased
        material.diffuse.contents = NSColor.systemTeal
        material.metalness.contents = 0.1
        material.roughness.contents = 0.5
        material.isDoubleSided = true
        geometry.materials = [material]
        return geometry
    }
}
