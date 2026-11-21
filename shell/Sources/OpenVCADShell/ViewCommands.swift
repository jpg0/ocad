import AppKit
import SceneKit
import OpenVCADKit

protocol ViewCommandsHost: AnyObject {
    var sceneViewport: SCNView { get }
    var viewportCamera: SCNNode { get }
    var activeViewDocument: Document? { get }
    func viewState(of document: Document) -> ViewState
    func setViewState(_ state: ViewState, of document: Document)
    func requestSceneDisplay()
}

final class ViewCommands: NSObject, NSMenuItemValidation {
    static let viewAllTitle = "View All"
    static let viewAllKeyEquivalent = "a"
    static let viewAllModifierMask: NSEvent.ModifierFlags = [.command, .shift]
    static let orthographicTitle = "Orthographic"

    private enum CameraBinding: Equatable {
        case detached
        case bound(to: ObjectIdentifier)
    }

    private weak var host: ViewCommandsHost?
    private var cameraBinding: CameraBinding = .detached

    init(host: ViewCommandsHost) {
        self.host = host
    }

    func menuItems() -> [NSMenuItem] {
        var items: [NSMenuItem] = []
        for preset in ViewPreset.allCases {
            let item = NSMenuItem(
                title: preset.title, action: #selector(applyPreset(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = preset.rawValue
            items.append(item)
        }

        let viewAll = NSMenuItem(
            title: Self.viewAllTitle, action: #selector(viewAll(_:)),
            keyEquivalent: Self.viewAllKeyEquivalent)
        viewAll.keyEquivalentModifierMask = Self.viewAllModifierMask
        viewAll.target = self
        items.append(viewAll)

        let orthographic = NSMenuItem(
            title: Self.orthographicTitle, action: #selector(toggleProjection(_:)),
            keyEquivalent: "")
        orthographic.target = self
        items.append(orthographic)
        return items
    }

    func captureCurrentView() {
        guard let host, let document = host.activeViewDocument, let state = currentState() else {
            return
        }
        host.setViewState(state, of: document)
    }

    func restoreActiveView() {
        guard let host, let document = host.activeViewDocument else { return }
        guard host.viewState(of: document).isFramed else {
            cameraBinding = .detached
            return
        }
        cameraBinding = .bound(to: ObjectIdentifier(document))
        apply(host.viewState(of: document))
    }

    func meshDidChange(_ mesh: Mesh) {
        guard let host, let document = host.activeViewDocument else { return }
        var state = currentState() ?? ViewState()
        if let framing = state.framing {
            state.framing = CameraFraming.reclipped(framing, for: mesh) ?? framing
        } else {
            state.framing = CameraFraming.suggest(for: mesh)
        }
        host.setViewState(state, of: document)
        guard state.isFramed else {
            cameraBinding = .detached
            return
        }
        cameraBinding = .bound(to: ObjectIdentifier(document))
        apply(state)
    }

    func validateMenuItem(_ menuItem: NSMenuItem) -> Bool {
        switch menuItem.action {
        case #selector(applyPreset(_:)):
            guard let document = host?.activeViewDocument, let preset = preset(of: menuItem) else {
                return false
            }
            return preset.needsMesh ? document.mesh?.bounds != nil : true
        case #selector(viewAll(_:)):
            return host?.activeViewDocument?.mesh?.bounds != nil
        case #selector(toggleProjection(_:)):
            guard let host, let document = host.activeViewDocument else { return false }
            let state = currentState() ?? host.viewState(of: document)
            menuItem.state = state.projection == .orthographic ? .on : .off
            return true
        default:
            return true
        }
    }

    @objc private func applyPreset(_ sender: NSMenuItem) {
        guard let preset = preset(of: sender),
            let document = host?.activeViewDocument,
            let state = currentState(),
            let framing = state.framing,
            let applied = CameraFraming.applying(preset, to: framing, mesh: document.mesh)
        else { return }
        var updated = state
        updated.framing = applied
        store(updated)
    }

    @objc private func viewAll(_ sender: Any?) {
        guard let document = host?.activeViewDocument, let mesh = document.mesh,
            let state = currentState(), let framing = state.framing,
            let fitted = CameraFraming.fit(for: mesh, keepingOrientationOf: framing)
        else { return }
        var updated = state
        updated.framing = fitted
        store(updated)
    }

    @objc private func toggleProjection(_ sender: Any?) {
        guard var state = currentState() else { return }
        state.projection = state.projection == .orthographic ? .perspective : .orthographic
        store(state)
    }

    private func preset(of menuItem: NSMenuItem) -> ViewPreset? {
        guard let raw = menuItem.representedObject as? String else { return nil }
        return ViewPreset(rawValue: raw)
    }

    private func currentState() -> ViewState? {
        guard let host, let document = host.activeViewDocument else { return nil }
        switch cameraBinding {
        case .bound(let id) where id == ObjectIdentifier(document):
            return captured()
        case .bound, .detached:
            return host.viewState(of: document)
        }
    }

    private func captured() -> ViewState? {
        guard let host, let camera = host.viewportCamera.camera else { return nil }
        let node = host.viewportCamera
        let framing = Framing(
            position: point(node.position),
            target: point(host.sceneViewport.defaultCameraController.target),
            up: point(node.worldUp),
            zNear: Float(camera.zNear),
            zFar: Float(camera.zFar))
        return ViewState(
            framing: framing,
            projection: camera.usesOrthographicProjection ? .orthographic : .perspective)
    }

    private func store(_ state: ViewState) {
        guard let host, let document = host.activeViewDocument else { return }
        host.setViewState(state, of: document)
        guard state.isFramed else {
            cameraBinding = .detached
            return
        }
        cameraBinding = .bound(to: ObjectIdentifier(document))
        apply(state)
    }

    private func apply(_ state: ViewState) {
        guard let host, let camera = host.viewportCamera.camera, let framing = state.framing else {
            return
        }
        let node = host.viewportCamera
        node.position = vector(framing.position)
        node.look(
            at: vector(framing.target), up: vector(framing.up), localFront: SCNVector3(0, 0, -1))
        camera.zNear = Double(framing.zNear)
        camera.zFar = Double(framing.zFar)
        host.sceneViewport.defaultCameraController.target = vector(framing.target)
        camera.usesOrthographicProjection = state.projection == .orthographic
        if state.projection == .orthographic {
            camera.orthographicScale = Double(
                Projection.orthographicScale(
                    distance: framing.distance, fieldOfView: Float(camera.fieldOfView)))
        }
        host.requestSceneDisplay()
    }

    private func point(_ vector: SCNVector3) -> Framing.Point {
        Framing.Point(x: Float(vector.x), y: Float(vector.y), z: Float(vector.z))
    }

    private func vector(_ point: Framing.Point) -> SCNVector3 {
        SCNVector3(x: CGFloat(point.x), y: CGFloat(point.y), z: CGFloat(point.z))
    }
}
