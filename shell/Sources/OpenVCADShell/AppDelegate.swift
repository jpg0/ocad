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

final class AppDelegate: NSObject, NSApplicationDelegate, NSTextViewDelegate, SCNSceneRendererDelegate {
    private var window: NSWindow!
    private var editor: NSTextView!
    private var sceneView: SCNView!
    private var status: NSTextField!
    private var content = SCNNode()
    private let cameraNode = SCNNode()
    private let axesNode = SCNNode()
    private var axesVisible = true
    private var axesButton: NSButton!
    private var lastMesh: Mesh?

    // The corner orientation indicator.
    private let gizmoContent = SCNNode()
    private let gizmoCameraNode = SCNNode()
    private var gizmoView: PassthroughSCNView!
    private var gizmoVisible = true
    private var gizmoButton: NSButton!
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

    /// The top toolbar. Extensible: more buttons go in this stack.
    private func buildToolbar() -> NSView {
        let stack = NSStackView()
        stack.orientation = .horizontal
        stack.alignment = .centerY
        stack.spacing = 8
        stack.edgeInsets = NSEdgeInsets(top: 4, left: 10, bottom: 4, right: 10)
        stack.translatesAutoresizingMaskIntoConstraints = false

        axesButton = NSButton(title: "Axes", target: self, action: #selector(toggleAxes(_:)))
        axesButton.setButtonType(.pushOnPushOff)
        axesButton.state = axesVisible ? .on : .off
        axesButton.image = NSImage(systemSymbolName: "move.3d", accessibilityDescription: "Axes")
        axesButton.imagePosition = .imageLeading
        axesButton.toolTip = "Show the X, Y and Z axes, graduated in millimetres"
        stack.addArrangedSubview(axesButton)

        gizmoButton = NSButton(title: "XYZ", target: self, action: #selector(toggleGizmo(_:)))
        gizmoButton.setButtonType(.pushOnPushOff)
        gizmoButton.state = gizmoVisible ? .on : .off
        gizmoButton.image = NSImage(systemSymbolName: "cube.transparent", accessibilityDescription: "Orientation")
        gizmoButton.imagePosition = .imageLeading
        gizmoButton.toolTip = "Show the orientation indicator in the corner"
        stack.addArrangedSubview(gizmoButton)

        let spacer = NSView()
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        stack.addArrangedSubview(spacer)
        return stack
    }

    private func buildWindow() {
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1100, height: 720),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered, defer: false)
        window.title = "OpenVCAD"
        // A dark chrome to match the Darcula editor and the dark viewport.
        window.appearance = NSAppearance(named: .darkAqua)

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
        editor.backgroundColor = Darcula.background
        editor.drawsBackground = true
        editor.insertionPointColor = Darcula.caret
        editor.selectedTextAttributes = [.backgroundColor: Darcula.selection]
        editorScroll.backgroundColor = Darcula.background
        editorScroll.drawsBackground = true
        editor.typingAttributes = SyntaxHighlighting.baseAttributes()
        if let storage = editor.textStorage { SyntaxHighlighting.apply(to: storage) }
        editorScroll.documentView = editor
        editorScroll.widthAnchor.constraint(greaterThanOrEqualToConstant: 360).isActive = true

        // Viewport
        sceneView = SCNView()
        sceneView.translatesAutoresizingMaskIntoConstraints = false
        sceneView.allowsCameraControl = true
        sceneView.autoenablesDefaultLighting = false
        sceneView.backgroundColor = NSColor(calibratedWhite: 0.09, alpha: 1)
        buildScene()
        // Orbit around Z, matching the Z-up world, not SceneKit's Y-up default.
        sceneView.defaultCameraController.worldUp = SCNVector3(0, 0, 1)

        // Corner orientation indicator, over the bottom-left of the viewport.
        // Passthrough so it never steals the orbit gestures behind it.
        gizmoView = PassthroughSCNView()
        gizmoView.translatesAutoresizingMaskIntoConstraints = false
        gizmoView.backgroundColor = .clear
        gizmoView.allowsCameraControl = false
        gizmoView.isPlaying = true
        gizmoView.isHidden = !gizmoVisible
        buildGizmoScene()
        sceneView.addSubview(gizmoView)
        NSLayoutConstraint.activate([
            gizmoView.leadingAnchor.constraint(equalTo: sceneView.leadingAnchor, constant: 10),
            gizmoView.bottomAnchor.constraint(equalTo: sceneView.bottomAnchor, constant: -10),
            gizmoView.widthAnchor.constraint(equalToConstant: 96),
            gizmoView.heightAnchor.constraint(equalToConstant: 96),
        ])

        split.addArrangedSubview(editorScroll)
        split.addArrangedSubview(sceneView)

        // Status bar
        status = NSTextField(labelWithString: "booting…")
        status.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        status.textColor = .secondaryLabelColor
        status.translatesAutoresizingMaskIntoConstraints = false

        let root = NSView()
        let toolbar = buildToolbar()
        root.addSubview(toolbar)
        root.addSubview(split)
        root.addSubview(status)
        NSLayoutConstraint.activate([
            toolbar.topAnchor.constraint(equalTo: root.topAnchor),
            toolbar.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            toolbar.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            toolbar.heightAnchor.constraint(equalToConstant: 34),
            split.topAnchor.constraint(equalTo: toolbar.bottomAnchor),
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
        // Camera. Its clipping range is set from the model each render (below);
        // SceneKit's default zFar of 100 clips anything further away.
        cameraNode.camera = SCNCamera()
        cameraNode.camera?.zNear = 0.1
        cameraNode.camera?.zFar = 100_000
        scene.rootNode.addChildNode(cameraNode)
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
        scene.rootNode.addChildNode(axesNode)
        scene.rootNode.addChildNode(content)
        sceneView.scene = scene
        sceneView.pointOfView = cameraNode
        sceneView.delegate = self
        // Keep the render loop running so the corner indicator tracks the view.
        sceneView.isPlaying = true
    }

    /// Frame the model: put the camera a few radii away along a three-quarter
    /// direction and set the clipping planes to bracket it, so nothing is cut
    /// off and any model size works.
    private func frameCamera(_ mesh: Mesh) {
        guard let framing = CameraFraming.suggest(for: mesh) else { return }
        let target = SCNVector3(x: CGFloat(framing.target.x), y: CGFloat(framing.target.y), z: CGFloat(framing.target.z))
        cameraNode.position = SCNVector3(
            x: CGFloat(framing.position.x), y: CGFloat(framing.position.y), z: CGFloat(framing.position.z))
        // Z-up, matching the world (SceneKit's look(at:) defaults to Y-up).
        cameraNode.look(at: target, up: SCNVector3(0, 0, 1), localFront: SCNVector3(0, 0, -1))
        cameraNode.camera?.zNear = Double(framing.zNear)
        cameraNode.camera?.zFar = Double(framing.zFar)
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
        if let storage = editor.textStorage { SyntaxHighlighting.apply(to: storage) }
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
        lastMesh = render.mesh
        rebuildAxes(for: render.mesh)
        frameCamera(render.mesh)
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

    // MARK: - Axes

    @objc private func toggleAxes(_ sender: NSButton) {
        axesVisible = sender.state == .on
        axesNode.isHidden = !axesVisible
        if axesVisible, let mesh = lastMesh { rebuildAxes(for: mesh) }
    }

    /// (Re)build the coordinate axes: X, Y and Z through the origin, running off
    /// past the view so they read as heading to infinity, graduated with a large
    /// mark every 10 mm and a small mark every 1 mm. Line-based, so it stays
    /// crisp at any zoom.
    private func rebuildAxes(for mesh: Mesh) {
        axesNode.isHidden = !axesVisible
        for child in axesNode.childNodes { child.removeFromParentNode() }
        guard axesVisible else { return }

        let half = mesh.bounds.map { b in
            max(
                max(abs(b.min.x), abs(b.max.x)),
                max(max(abs(b.min.y), abs(b.max.y)), max(abs(b.min.z), abs(b.max.z))))
        } ?? 50
        let plan = Axes.plan(halfExtent: half)

        // The axes themselves, in the usual X = red, Y = green, Z = blue.
        let length = plan.length
        axesNode.addChildNode(
            LineBuilder.node([SCNVector3(-length, 0, 0), SCNVector3(length, 0, 0)], color: .systemRed))
        axesNode.addChildNode(
            LineBuilder.node([SCNVector3(0, -length, 0), SCNVector3(0, length, 0)], color: .systemGreen))
        axesNode.addChildNode(
            LineBuilder.node([SCNVector3(0, 0, -length), SCNVector3(0, 0, length)], color: .systemBlue))

        // Graduations: a short mark every 1 mm, a long mark every 10 mm. X and Y
        // ticks stand in Z, Z ticks lie in X, so they read as a ruler.
        let small: Float = 0.4
        let large: Float = 1.6
        var smallSegments: [SCNVector3] = []
        var largeSegments: [SCNVector3] = []
        for tick in plan.ticks {
            let s = tick.large ? large : small
            let o = tick.offset
            let marks = [
                SCNVector3(o, -s, 0), SCNVector3(o, s, 0),  // on X (rotated into the ground plane)
                SCNVector3(-s, o, 0), SCNVector3(s, o, 0),  // on Y (rotated into the ground plane)
                SCNVector3(-s, 0, o), SCNVector3(s, 0, o),  // on Z
            ]
            if tick.large { largeSegments.append(contentsOf: marks) }
            else { smallSegments.append(contentsOf: marks) }
        }
        axesNode.addChildNode(LineBuilder.node(smallSegments, color: NSColor(white: 0.45, alpha: 1)))
        axesNode.addChildNode(LineBuilder.node(largeSegments, color: NSColor(white: 0.75, alpha: 1)))

        // A number on each large mark, drawn on top (they ignore the depth
        // buffer) and billboarded so they always face the camera. The axis
        // names live on the corner indicator, so they are not repeated here.
        let numberSize: CGFloat = 2.5

        let gap = large + 2
        // Label orientation per axis, as (reading direction, face normal);
        // TextLabel derives the up vector. Tuned by eye against the view.
        let xLabel = (reading: SCNVector3(1, 0, 0), normal: SCNVector3(0, 0, 1))
        let yLabel = (reading: SCNVector3(0, 1, 0), normal: SCNVector3(0, 0, 1))
        let zLabel = (reading: SCNVector3(0, 1, 0), normal: SCNVector3(1, 0, 0))
        for tick in plan.ticks where tick.large {
            let text = String(Int(tick.offset))
            let o = tick.offset
            axesNode.addChildNode(TextLabel.node(
                text, reading: xLabel.reading, normal: xLabel.normal, at: SCNVector3(o, gap, 0),
                size: numberSize, color: .white))
            axesNode.addChildNode(TextLabel.node(
                text, reading: yLabel.reading, normal: yLabel.normal, at: SCNVector3(gap, o, 0),
                size: numberSize, color: .white))
            axesNode.addChildNode(TextLabel.node(
                text, reading: zLabel.reading, normal: zLabel.normal, at: SCNVector3(-gap, 0, o),
                size: numberSize, color: .white))
        }
    }

    // MARK: - Orientation gizmo

    @objc private func toggleGizmo(_ sender: NSButton) {
        gizmoVisible = sender.state == .on
        gizmoView.isHidden = !gizmoVisible
    }

    /// A tiny fixed scene: R/G/B axes with labels, seen by a fixed camera. The
    /// content is rotated to match the main camera each frame
    /// (see `renderer(_:updateAtTime:)`), so it reads as a compass.
    private func buildGizmoScene() {
        let scene = SCNScene()

        let camera = SCNCamera()
        camera.usesOrthographicProjection = true
        camera.orthographicScale = 1.6
        gizmoCameraNode.camera = camera
        gizmoCameraNode.position = SCNVector3(0, 0, 3)
        scene.rootNode.addChildNode(gizmoCameraNode)

        let length: Float = 1
        let back: Float = 0.35
        gizmoContent.addChildNode(
            LineBuilder.node([SCNVector3(-back, 0, 0), SCNVector3(length, 0, 0)], color: .systemRed))
        gizmoContent.addChildNode(
            LineBuilder.node([SCNVector3(0, -back, 0), SCNVector3(0, length, 0)], color: .systemGreen))
        gizmoContent.addChildNode(
            LineBuilder.node([SCNVector3(0, 0, -back), SCNVector3(0, 0, length)], color: .systemBlue))

        let tip = length + 0.32
        gizmoContent.addChildNode(gizmoLabel("X", SCNVector3(tip, 0, 0), .systemRed))
        gizmoContent.addChildNode(gizmoLabel("Y", SCNVector3(0, tip, 0), .systemGreen))
        gizmoContent.addChildNode(gizmoLabel("Z", SCNVector3(0, 0, tip), .systemBlue))
        scene.rootNode.addChildNode(gizmoContent)
        gizmoView.scene = scene
        gizmoView.pointOfView = gizmoCameraNode
    }

    private func gizmoLabel(_ string: String, _ position: SCNVector3, _ color: NSColor) -> SCNNode {
        let text = SCNText(string: string, extrusionDepth: 0)
        text.font = NSFont.systemFont(ofSize: 1, weight: .bold)
        text.flatness = 0.1
        let material = SCNMaterial()
        material.lightingModel = .constant
        material.diffuse.contents = color
        material.isDoubleSided = true
        text.materials = [material]
        let node = SCNNode(geometry: text)
        let box = text.boundingBox
        node.pivot = SCNMatrix4MakeTranslation((box.min.x + box.max.x) / 2, (box.min.y + box.max.y) / 2, 0)
        node.scale = SCNVector3(0.32, 0.32, 0.32)
        node.position = position
        // Always face the viewer: the axis lines turn with the model, but the
        // letters stay readable.
        node.constraints = [SCNBillboardConstraint()]
        return node
    }

    /// Match the indicator to the view: the fixed gizmo camera sees world axes
    /// rotated by the inverse of the main camera's orientation, which is how the
    /// main camera sees them. Read the renderer's own point of view, since the
    /// camera controller drives that node.
    func renderer(_ renderer: SCNSceneRenderer, updateAtTime time: TimeInterval) {
        guard gizmoVisible, let pov = renderer.pointOfView else { return }
        let q = pov.presentation.orientation
        gizmoContent.orientation = SCNQuaternion(x: -q.x, y: -q.y, z: -q.z, w: q.w)
    }
}

/// An SCNView that ignores mouse events, so the corner indicator never steals
/// orbit gestures behind it.
final class PassthroughSCNView: SCNView {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

/// A 3-D text label oriented in the scene (no billboard), so each number lies
/// along the axis it labels: `reading` is the direction the text runs, `normal`
/// the way it faces.
enum TextLabel {
    static func node(
        _ string: String, reading: SCNVector3, normal: SCNVector3,
        at position: SCNVector3, size: CGFloat, color: NSColor
    ) -> SCNNode {
        let text = SCNText(string: string, extrusionDepth: 0)
        text.font = NSFont.monospacedDigitSystemFont(ofSize: 1, weight: .regular)
        text.flatness = 0.1
        let material = SCNMaterial()
        material.lightingModel = .constant
        material.diffuse.contents = color
        material.isDoubleSided = true
        // Participate in depth so a label behind the part is occluded.
        material.readsFromDepthBuffer = true
        material.writesToDepthBuffer = true
        text.materials = [material]

        let node = SCNNode(geometry: text)
        let box = text.boundingBox
        node.pivot = SCNMatrix4MakeTranslation(
            (box.min.x + box.max.x) / 2, (box.min.y + box.max.y) / 2, 0)

        // Build the basis: reading (text +X), up (text +Y), normal (text +Z).
        let r = normalize(reading)
        let n = normalize(normal)
        let u = cross(n, r)
        var m = SCNMatrix4Identity
        m.m11 = r.x * size; m.m21 = r.y * size; m.m31 = r.z * size
        m.m12 = u.x * size; m.m22 = u.y * size; m.m32 = u.z * size
        m.m13 = n.x * size; m.m23 = n.y * size; m.m33 = n.z * size
        m.m41 = position.x; m.m42 = position.y; m.m43 = position.z
        node.transform = m
        return node
    }

    private static func cross(_ a: SCNVector3, _ b: SCNVector3) -> SCNVector3 {
        SCNVector3(a.y * b.z - a.z * b.y, a.z * b.x - a.x * b.z, a.x * b.y - a.y * b.x)
    }

    private static func normalize(_ v: SCNVector3) -> SCNVector3 {
        let length = (v.x * v.x + v.y * v.y + v.z * v.z).squareRoot()
        return length > 0 ? SCNVector3(v.x / length, v.y / length, v.z / length) : v
    }
}

/// A node of flat-coloured line segments, for the grid and axes.
enum LineBuilder {
    static func node(_ points: [SCNVector3], color: NSColor) -> SCNNode {
        guard points.count >= 2 else { return SCNNode() }
        let element = SCNGeometryElement(
            indices: (0..<UInt32(points.count)).map { $0 }, primitiveType: .line)
        let geometry = SCNGeometry(sources: [SCNGeometrySource(vertices: points)], elements: [element])
        let material = SCNMaterial()
        material.lightingModel = .constant
        material.diffuse.contents = color
        geometry.materials = [material]
        return SCNNode(geometry: geometry)
    }
}

enum SceneGeometry {
    static func geometry(from mesh: Mesh) -> SCNGeometry {
        let vertices = mesh.vertices.map {
            SCNVector3(x: CGFloat($0.x), y: CGFloat($0.y), z: CGFloat($0.z))
        }

        // Per-facet normals from the winding. We emit three unshared vertices
        // per triangle, so a flat normal per facet is exact.
        var normals: [SCNVector3] = []
        normals.reserveCapacity(vertices.count)
        for t in mesh.triangles {
            let a = mesh.vertices[Int(t.a)]
            let b = mesh.vertices[Int(t.b)]
            let c = mesh.vertices[Int(t.c)]
            let ux = Double(b.x - a.x), uy = Double(b.y - a.y), uz = Double(b.z - a.z)
            let vx = Double(c.x - a.x), vy = Double(c.y - a.y), vz = Double(c.z - a.z)
            var nx = uy * vz - uz * vy
            var ny = uz * vx - ux * vz
            var nz = ux * vy - uy * vx
            let length = (nx * nx + ny * ny + nz * nz).squareRoot()
            if length > 0 { nx /= length; ny /= length; nz /= length }
            let n = SCNVector3(x: CGFloat(nx), y: CGFloat(ny), z: CGFloat(nz))
            normals.append(n)
            normals.append(n)
            normals.append(n)
        }

        let indices = mesh.triangles.flatMap { [$0.a, $0.b, $0.c] }
        let geometry = SCNGeometry(
            sources: [SCNGeometrySource(vertices: vertices), SCNGeometrySource(normals: normals)],
            elements: [SCNGeometryElement(indices: indices, primitiveType: .triangles)])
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
