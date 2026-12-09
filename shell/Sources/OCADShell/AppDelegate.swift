import AppKit
import SceneKit
import UniformTypeIdentifiers
import OCADKit

struct Paths {
    let engine: URL
    let lib: URL
    let kernel: URL
    let scad: URL
    let mcp: URL
    let indexURL: URL

    static func resolve() -> Paths {
        let env = ProcessInfo.processInfo.environment
        let root = repositoryRoot()
        let bundled = bundledPaths()
        func pick(_ override: String?, _ bundled: URL?, _ candidate: URL) -> URL {
            if let override { return URL(fileURLWithPath: override) }
            if let bundled { return bundled }
            return candidate
        }
        return Paths(
            engine: pick(env["OCAD_ENGINE"], bundled?.engine, root.appendingPathComponent("engine/_build/default/bin/serve.bc")),
            lib: pick(env["OCAD_LIB"], bundled?.lib, root.appendingPathComponent("engine/_build/default/lib")),
            kernel: pick(env["OCAD_KERNEL"], bundled?.kernel, root.appendingPathComponent("target/debug/kernel-host")),
            scad: pick(env["OCAD_SCAD"], bundled?.scad, root.appendingPathComponent("target/debug/scad-import")),
            mcp: pick(env["OCAD_MCP"], bundled?.mcp, root.appendingPathComponent("target/debug/ocad-mcp")),
            indexURL: ProjectIndex.defaultURL)
    }

    var mcpConfig: String? {
        guard FileManager.default.isExecutableFile(atPath: mcp.path) else { return nil }
        let server: [String: Any] = [
            "command": mcp.path,
            "args": ["--engine", engine.path, "--lib", lib.path, "--index", indexURL.path],
        ]
        let config = ["mcpServers": ["ocad": server]]
        guard let data = try? JSONSerialization.data(withJSONObject: config) else { return nil }
        return String(decoding: data, as: UTF8.self)
    }

    static func bundledPaths() -> Paths? {
        guard let resources = Bundle.main.resourceURL else { return nil }
        let engine = resources.appendingPathComponent("Engine")
        let paths = Paths(
            engine: engine.appendingPathComponent("serve.exe"),
            lib: engine.appendingPathComponent("lib"),
            kernel: resources.appendingPathComponent("Kernel/kernel-host"),
            scad: resources.appendingPathComponent("scad-import"),
            mcp: resources.appendingPathComponent("ocad-mcp"),
            indexURL: ProjectIndex.defaultURL)
        let fm = FileManager.default
        guard fm.fileExists(atPath: paths.engine.path),
            fm.fileExists(atPath: paths.kernel.path)
        else { return nil }
        return paths
    }

    static func repositoryRoot() -> URL {
        let fm = FileManager.default
        func isCheckout(_ url: URL) -> Bool {
            fm.fileExists(atPath: url.appendingPathComponent("engine").path)
                && fm.fileExists(atPath: url.appendingPathComponent("Cargo.toml").path)
        }
        let starts = [
            URL(fileURLWithPath: fm.currentDirectoryPath),
            URL(fileURLWithPath: CommandLine.arguments.first ?? "")
                .standardizedFileURL.deletingLastPathComponent(),
        ]
        for start in starts {
            var dir = start
            while dir.path != "/" {
                if isCheckout(dir) { return dir }
                dir = dir.deletingLastPathComponent()
            }
        }
        let cwd = URL(fileURLWithPath: fm.currentDirectoryPath)
        return cwd.lastPathComponent == "shell" ? cwd.deletingLastPathComponent() : cwd
    }
}

enum AppIcon {
    static func image() -> NSImage? {
        let bundled = Bundle.main.url(forResource: "AppIcon", withExtension: "icns")
        let sourceTree = Paths.repositoryRoot().appendingPathComponent("shell/Resources/AppIcon.icns")
        for url in [bundled, sourceTree].compactMap({ $0 }) {
            if let image = NSImage(contentsOf: url) { return image }
        }
        return nil
    }
}

let defaultModel = """
(* A Model. Edit it and the preview follows. *)
cube ~size:(v 20. 20. 20.) ()
-- cylinder ~radius:5. ~height:40. ()
"""

private enum SaveDecision { case save, discard, cancel }

private enum IndicatorPresentationState {
    case hidden
    case scheduled(token: Int, timer: Timer)
    case visible(token: Int, text: String, savedStatus: (text: String, color: NSColor))

    mutating func begin(token: Int, timer: Timer) {
        if case .scheduled(_, let existingTimer) = self {
            existingTimer.invalidate()
        }
        self = .scheduled(token: token, timer: timer)
    }

    mutating func reveal(token: Int, text: String, status: (text: String, color: NSColor)) {
        guard case .scheduled(let currentToken, let timer) = self, currentToken == token else {
            return
        }
        timer.invalidate()
        self = .visible(token: token, text: text, savedStatus: status)
    }

    mutating func finish(token: Int) -> (text: String, color: NSColor)? {
        switch self {
        case .hidden:
            return nil
        case .scheduled(let currentToken, let timer):
            guard currentToken == token else { return nil }
            timer.invalidate()
            self = .hidden
            return nil
        case .visible(let currentToken, _, let savedStatus):
            guard currentToken == token else { return nil }
            self = .hidden
            return savedStatus
        }
    }

    mutating func cancel() -> (text: String, color: NSColor)? {
        switch self {
        case .hidden:
            return nil
        case .scheduled(_, let timer):
            timer.invalidate()
            self = .hidden
            return nil
        case .visible(_, _, let savedStatus):
            self = .hidden
            return savedStatus
        }
    }
}

final class AppDelegate: NSObject, NSApplicationDelegate, NSWindowDelegate, NSTextViewDelegate,
    SCNSceneRendererDelegate, NSMenuDelegate, NSMenuItemValidation, NSTabViewDelegate
{
    private var window: NSWindow!
    private var tabView: NSTabView!
    private var tabStrip: TabStrip!
    private var sceneView: InteractiveSCNView!
    private var status: NSTextField!
    private var content = SCNNode()
    private let cameraNode = SCNNode()
    private let headlight = SCNNode()
    private let axesNode = SCNNode()
    private var axesVisible = true
    private var axesButton: NSButton!
    private var lastMesh: Mesh?

    private var documents: [Document] = []
    private var suppressTabActivation = false
    private var recentFiles = RecentFiles()
    private var recentMenu: NSMenu!
    private var pendingOpens: [URL] = []
    private var kernelMenu: NSMenu!
    private var backends: KernelBackends?
    private static let kernelBackendKey = "ocad.kernelBackend"

    private let gizmoContent = SCNNode()
    private let gizmoCameraNode = SCNNode()
    private var gizmoView: PassthroughSCNView!
    private var gizmoVisible = true
    private var gizmoButton: NSButton!
    private var badge: BadgeView!
    private var chatPane: ChatPane!
    private var editorViews: [NSView] = []
    private var modeControl: NSSegmentedControl!
    private var harnessBinaries: [String: URL] = [:]
    private var mcpConfig: String?
    private var exportButton: NSPopUpButton!
    private var orcaSlicerButton: NSButton!
    private var tessellationControl: NSSegmentedControl!
    private var previewTessellation: TessellationPreset = .medium
    private let shellConsole = ShellConsole()
    private var autoReload: AutoReloadCoordinator!
    private var viewCommands: ViewCommands!
    private var importer: ScadImporter?
    private var pipeline: Pipeline?
    private var debounce: Timer?
    private var settleTimer: Timer?
    private let renderQueue = DispatchQueue(label: "ocad.render")
    private var indicator = RenderIndicator()
    private var indicatorPresentation: IndicatorPresentationState = .hidden

    private static let openContentTypes: [UTType] = {
        var types: [UTType] = []
        for ext in ["ocad", "scad", "ml", "txt"] {
            if let type = UTType(filenameExtension: ext) { types.append(type) }
        }
        types.append(.sourceCode)
        types.append(.plainText)
        return types
    }()

    private static func saveContentTypes(for language: DocumentLanguage) -> [UTType] {
        var types: [UTType] = []
        if let type = UTType(filenameExtension: language.fileExtension) { types.append(type) }
        types.append(.sourceCode)
        types.append(.plainText)
        return types
    }

    private var activeDocument: Document? {
        guard let item = tabView.selectedTabViewItem else { return nil }
        return document(for: item)
    }

    private func document(for item: NSTabViewItem) -> Document? {
        documents.first { $0.tabItem === item }
    }

    private func document(for textView: NSTextView) -> Document? {
        documents.first { $0.textView === textView }
    }

    private var selectedBackend: String? {
        get { UserDefaults.standard.string(forKey: Self.kernelBackendKey) }
        set {
            if let newValue {
                UserDefaults.standard.set(newValue, forKey: Self.kernelBackendKey)
            } else {
                UserDefaults.standard.removeObject(forKey: Self.kernelBackendKey)
            }
        }
    }

    private var activeBackend: String? {
        backends?.resolvedBackend(selected: selectedBackend)
    }

    private static func kernelTitle(_ backend: String) -> String {
        RenderStatus.backendTitle(backend)
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        viewCommands = ViewCommands(host: self)
        buildMenu()
        buildWindow()
        preparePipeline()
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.openPending()
            if self.documents.isEmpty && !self.resumeMostRecent() {
                self.openSampleModel()
            }
        }
        NSApp.activate(ignoringOtherApps: true)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        resolveUnsavedChanges() ? .terminateNow : .terminateCancel
    }

    func applicationWillTerminate(_ notification: Notification) {
        for doc in documents { doc.chat.stop() }
        pipeline?.close()
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        resolveUnsavedChanges()
    }

    func windowWillClose(_ notification: Notification) {
        settleTimer?.invalidate()
        settleTimer = nil
    }

    func windowDidResize(_ notification: Notification) {
        requestSceneDisplay()
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        guard window != nil else {
            pendingOpens.append(contentsOf: urls)
            return
        }
        for url in urls { open(url) }
    }

    private func openPending() {
        let urls = pendingOpens
        pendingOpens.removeAll()
        for url in urls { open(url) }
    }

    private func resumeMostRecent() -> Bool {
        for url in recentFiles.existingURLs() {
            guard let source = try? ModelFile.read(url) else { continue }
            addDocument(DocumentLanguage.of(url), source: source, url: url, edited: false)
            return true
        }
        return false
    }

    func validateMenuItem(_ menuItem: NSMenuItem) -> Bool {
        switch menuItem.action {
        case #selector(toggleAxesMenu):
            menuItem.state = axesVisible ? .on : .off
        case #selector(toggleGizmoMenu):
            menuItem.state = gizmoVisible ? .on : .off
        case #selector(toggleChat):
            menuItem.state = chatPane.isHidden ? .off : .on
        case #selector(exportSTL(_:)), #selector(exportSTEP(_:)):
            return lastMesh.map { !$0.triangles.isEmpty } ?? false
        case #selector(export3MF(_:)):
            return ThreeMFExportCommand.isEnabled(mesh: lastMesh)
        case #selector(openInOrcaSlicer(_:)):
            return OrcaSlicerCommand.isEnabled(mesh: lastMesh)
        case #selector(exactRender):
            return ExactRenderCommand.isEnabled(
                mesh: activeDocument?.mesh, held: activeDocument?.held)
        default:
            break
        }
        return true
    }

    private func buildMenu() {
        let mainMenu = NSMenu()

        let appMenuItem = NSMenuItem()
        appMenuItem.submenu = makeAppMenu()
        mainMenu.addItem(appMenuItem)

        let fileMenuItem = NSMenuItem()
        fileMenuItem.submenu = makeFileMenu()
        mainMenu.addItem(fileMenuItem)

        let editMenuItem = NSMenuItem()
        editMenuItem.submenu = makeEditMenu()
        mainMenu.addItem(editMenuItem)

        let viewMenuItem = NSMenuItem()
        viewMenuItem.submenu = makeViewMenu()
        mainMenu.addItem(viewMenuItem)

        let windowMenuItem = NSMenuItem()
        windowMenuItem.submenu = makeWindowMenu()
        mainMenu.addItem(windowMenuItem)
        NSApp.windowsMenu = windowMenuItem.submenu

        NSApp.mainMenu = mainMenu
    }

    private func commandItem(
        _ title: String, _ action: Selector, key: String = "",
        modifiers: NSEvent.ModifierFlags = .command
    ) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: action, keyEquivalent: key)
        item.keyEquivalentModifierMask = modifiers
        item.target = self
        return item
    }

    private func responderItem(
        _ title: String, _ action: String, key: String = "",
        modifiers: NSEvent.ModifierFlags = .command
    ) -> NSMenuItem {
        let item = NSMenuItem(title: title, action: Selector(action), keyEquivalent: key)
        item.keyEquivalentModifierMask = modifiers
        return item
    }

    private func makeAppMenu() -> NSMenu {
        let menu = NSMenu()
        menu.addItem(responderItem("About OCAD", "orderFrontStandardAboutPanel:"))
        menu.addItem(.separator())
        menu.addItem(responderItem("Hide OCAD", "hide:", key: "h"))
        menu.addItem(responderItem(
            "Hide Others", "hideOtherApplications:", key: "h", modifiers: [.command, .option]))
        menu.addItem(responderItem("Show All", "unhideAllApplications:"))
        menu.addItem(.separator())
        menu.addItem(responderItem("Quit OCAD", "terminate:", key: "q"))
        return menu
    }

    private func makeFileMenu() -> NSMenu {
        let menu = NSMenu(title: "File")
        menu.addItem(commandItem("New Model", #selector(newModel), key: "t"))
        menu.addItem(commandItem(
            "New OpenSCAD Script", #selector(newScadScript), key: "t", modifiers: [.command, .shift]))
        menu.addItem(commandItem("Open…", #selector(openModel), key: "o"))

        recentMenu = NSMenu(title: "Open Recent")
        recentMenu.delegate = self
        recentMenu.autoenablesItems = false
        let recentItem = NSMenuItem(title: "Open Recent", action: nil, keyEquivalent: "")
        recentItem.submenu = recentMenu
        menu.addItem(recentItem)
        menu.addItem(commandItem(
            "Import STEP…", #selector(importStep), key: "i", modifiers: [.command, .shift]))

        menu.addItem(.separator())
        menu.addItem(commandItem("Save", #selector(saveModel), key: "s"))
        menu.addItem(commandItem("Save As…", #selector(saveModelAs), key: "s", modifiers: [.command, .shift]))
        menu.addItem(.separator())
        menu.addItem(commandItem("Export STL…", #selector(exportSTL(_:)), key: "e", modifiers: [.command, .shift]))
        menu.addItem(commandItem("Export STEP…", #selector(exportSTEP(_:))))
        menu.addItem(ThreeMFExportCommand.menuItem(target: self, action: #selector(export3MF(_:))))
        menu.addItem(OrcaSlicerCommand.menuItem(target: self, action: #selector(openInOrcaSlicer(_:))))
        menu.addItem(.separator())
        menu.addItem(commandItem("Close Tab", #selector(closeTab), key: "w"))
        return menu
    }

    private func makeEditMenu() -> NSMenu {
        let menu = NSMenu(title: "Edit")
        menu.addItem(responderItem("Undo", "undo:", key: "z"))
        menu.addItem(responderItem("Redo", "redo:", key: "z", modifiers: [.command, .shift]))
        menu.addItem(.separator())
        menu.addItem(responderItem("Cut", "cut:", key: "x"))
        menu.addItem(responderItem("Copy", "copy:", key: "c"))
        menu.addItem(responderItem("Paste", "paste:", key: "v"))
        menu.addItem(responderItem("Delete", "delete:"))
        menu.addItem(.separator())
        menu.addItem(responderItem("Select All", "selectAll:", key: "a"))
        for item in FindBar.editMenuItems() { menu.addItem(item) }
        return menu
    }

    private func makeViewMenu() -> NSMenu {
        let menu = NSMenu(title: "View")
        for item in viewCommands.menuItems() { menu.addItem(item) }
        menu.addItem(.separator())
        menu.addItem(commandItem("Show Axes", #selector(toggleAxesMenu)))
        menu.addItem(commandItem("Show Orientation", #selector(toggleGizmoMenu)))
        menu.addItem(commandItem(
            ChatPane.toggleTitle, #selector(toggleChat), key: ChatPane.toggleKeyEquivalent,
            modifiers: [.command, .shift]))
        menu.addItem(.separator())

        kernelMenu = NSMenu(title: "Kernel")
        kernelMenu.delegate = self
        kernelMenu.autoenablesItems = false
        let kernelItem = NSMenuItem(title: "Kernel", action: nil, keyEquivalent: "")
        kernelItem.submenu = kernelMenu
        menu.addItem(kernelItem)
        menu.addItem(ExactRenderCommand.menuItem(target: self, action: #selector(exactRender)))
        menu.addItem(.separator())
        for item in shellConsole.menuItems() { menu.addItem(item) }
        return menu
    }

    private func makeWindowMenu() -> NSMenu {
        let menu = NSMenu(title: "Window")
        menu.addItem(responderItem("Minimize", "performMiniaturize:", key: "m"))
        menu.addItem(responderItem("Zoom", "performZoom:"))
        menu.addItem(.separator())
        menu.addItem(responderItem("Bring All to Front", "arrangeInFront:"))
        return menu
    }

    private func buildToolbar() -> NSView {
        let stack = NSStackView()
        stack.orientation = .horizontal
        stack.alignment = .centerY
        stack.spacing = 8
        stack.edgeInsets = NSEdgeInsets(top: 4, left: 10, bottom: 4, right: 10)
        stack.translatesAutoresizingMaskIntoConstraints = false

        modeControl = NSSegmentedControl(
            labels: ["Chat", "Code"], trackingMode: .selectOne, target: self, action: #selector(switchMode(_:)))
        modeControl.selectedSegment = 0
        modeControl.toolTip = "Switch the left pane between the chat and the code editor"
        modeControl.setAccessibilityLabel("Chat or editor")
        stack.addArrangedSubview(modeControl)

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

        tessellationControl = NSSegmentedControl(
            labels: TessellationPreset.allCases.map(\.label),
            trackingMode: .selectOne,
            target: self,
            action: #selector(selectTessellation(_:)))
        tessellationControl.selectedSegment =
            TessellationPreset.allCases.firstIndex(of: previewTessellation) ?? 1
        tessellationControl.toolTip = "Preview tessellation angular deflection (20° fastest, 2° finest)"
        tessellationControl.setAccessibilityLabel("Preview tessellation angle")
        stack.addArrangedSubview(tessellationControl)

        exportButton = NSPopUpButton(frame: .zero, pullsDown: true)
        exportButton.bezelStyle = .rounded
        exportButton.imagePosition = .imageLeading
        let exportTitleItem = NSMenuItem(title: "Export", action: nil, keyEquivalent: "")
        exportTitleItem.image = NSImage(
            systemSymbolName: "square.and.arrow.up", accessibilityDescription: "Export")
        let exportMenu = NSMenu()
        exportMenu.autoenablesItems = false
        exportMenu.addItem(exportTitleItem)
        let exportSTLItem = NSMenuItem(
            title: "Export as STL…", action: #selector(exportSTL(_:)), keyEquivalent: "")
        exportSTLItem.target = self
        exportMenu.addItem(exportSTLItem)
        let exportSTEPItem = NSMenuItem(
            title: "Export as STEP…", action: #selector(exportSTEP(_:)), keyEquivalent: "")
        exportSTEPItem.target = self
        exportMenu.addItem(exportSTEPItem)
        exportButton.menu = exportMenu
        exportButton.toolTip = "Export the current model as STL or STEP"
        exportButton.isEnabled = false
        stack.addArrangedSubview(exportButton)

        orcaSlicerButton = NSButton(title: "OrcaSlicer", target: self, action: #selector(openInOrcaSlicer(_:)))
        orcaSlicerButton.image = NSImage(systemSymbolName: "arrow.up.forward.app", accessibilityDescription: "Open in OrcaSlicer")
        orcaSlicerButton.imagePosition = .imageLeading
        orcaSlicerButton.toolTip = "Export the current Mesh as a temporary STL file and open it in OrcaSlicer"
        orcaSlicerButton.isEnabled = false
        stack.addArrangedSubview(orcaSlicerButton)
        return stack
    }

    private func buildWindow() {
        window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1100, height: 720),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered, defer: false)
        window.title = "Untitled"
        window.delegate = self
        window.appearance = NSAppearance(named: .darkAqua)

        let split = NSSplitView()
        split.isVertical = true
        split.dividerStyle = .thin
        split.translatesAutoresizingMaskIntoConstraints = false

        tabView = NSTabView()
        tabView.translatesAutoresizingMaskIntoConstraints = false
        tabView.tabViewType = .noTabsNoBorder
        tabView.delegate = self

        tabStrip = TabStrip()
        tabStrip.translatesAutoresizingMaskIntoConstraints = false
        tabStrip.onSelect = { [weak self] document in self?.select(document) }
        tabStrip.onClose = { [weak self] document in self?.close(document) }

        badge = BadgeView()
        badge.translatesAutoresizingMaskIntoConstraints = false

        let editorPane = NSView()
        editorPane.translatesAutoresizingMaskIntoConstraints = false
        editorPane.addSubview(tabView)
        editorPane.addSubview(badge)
        editorViews = [tabView, badge]
        for view in editorViews { view.isHidden = true }

        harnessBinaries = ChatHarnessRegistry.locateAll()
        mcpConfig = Paths.resolve().mcpConfig
        chatPane = ChatPane()
        chatPane.translatesAutoresizingMaskIntoConstraints = false
        chatPane.isHidden = false
        editorPane.addSubview(chatPane)
        NSLayoutConstraint.activate([
            chatPane.topAnchor.constraint(equalTo: editorPane.topAnchor),
            chatPane.leadingAnchor.constraint(equalTo: editorPane.leadingAnchor),
            chatPane.trailingAnchor.constraint(equalTo: editorPane.trailingAnchor),
            chatPane.bottomAnchor.constraint(equalTo: editorPane.bottomAnchor),
        ])
        NSLayoutConstraint.activate([
            tabView.topAnchor.constraint(equalTo: editorPane.topAnchor),
            tabView.leadingAnchor.constraint(equalTo: editorPane.leadingAnchor),
            tabView.trailingAnchor.constraint(equalTo: editorPane.trailingAnchor),
            tabView.bottomAnchor.constraint(equalTo: editorPane.bottomAnchor),
            badge.topAnchor.constraint(equalTo: editorPane.topAnchor, constant: 8),
            badge.trailingAnchor.constraint(equalTo: editorPane.trailingAnchor, constant: -12),
            editorPane.widthAnchor.constraint(greaterThanOrEqualToConstant: 360),
        ])

        autoReload = AutoReloadCoordinator(
            window: window,
            noticeHost: editorPane,
            documents: { [weak self] in self?.documents ?? [] },
            activeDocument: { [weak self] in self?.activeDocument },
            render: { [weak self] document in
                document.handle(event: .reload)
                self?.scheduleRenderAfterDebounce(document)
            })

        shellConsole.activeDocumentName = { [weak self] in self?.activeDocument?.name }
        shellConsole.textViewForDocument = { [weak self] name in
            self?.documents.first { $0.name == name }?.textView
        }
        shellConsole.activateDocument = { [weak self] name in
            guard let self, let document = self.documents.first(where: { $0.name == name })
            else { return }
            self.select(document)
        }

        sceneView = InteractiveSCNView()
        sceneView.translatesAutoresizingMaskIntoConstraints = false
        sceneView.allowsCameraControl = true
        sceneView.autoenablesDefaultLighting = false
        sceneView.backgroundColor = NSColor(calibratedWhite: 0.09, alpha: 1)
        sceneView.onInteraction = { [weak self] in self?.beginInteractiveDisplay() }
        buildScene()
        sceneView.defaultCameraController.worldUp = SCNVector3(0, 0, 1)

        gizmoView = PassthroughSCNView()
        gizmoView.translatesAutoresizingMaskIntoConstraints = false
        gizmoView.backgroundColor = .clear
        gizmoView.allowsCameraControl = false
        gizmoView.isPlaying = false
        gizmoView.isHidden = !gizmoVisible
        buildGizmoScene()
        sceneView.addSubview(gizmoView)
        NSLayoutConstraint.activate([
            gizmoView.leadingAnchor.constraint(equalTo: sceneView.leadingAnchor, constant: 10),
            gizmoView.bottomAnchor.constraint(equalTo: sceneView.bottomAnchor, constant: -10),
            gizmoView.widthAnchor.constraint(equalToConstant: 96),
            gizmoView.heightAnchor.constraint(equalToConstant: 96),
        ])

        split.addArrangedSubview(editorPane)
        split.addArrangedSubview(sceneView)

        shellConsole.pane.translatesAutoresizingMaskIntoConstraints = false
        shellConsole.pane.setContentHuggingPriority(.defaultHigh, for: .vertical)
        shellConsole.pane.setContentCompressionResistancePriority(.required, for: .vertical)
        split.setContentHuggingPriority(.defaultLow, for: .vertical)

        let mainStack = NSStackView(views: [split, shellConsole.pane])
        mainStack.orientation = .vertical
        mainStack.spacing = 0
        mainStack.distribution = .fill
        mainStack.translatesAutoresizingMaskIntoConstraints = false
        split.widthAnchor.constraint(equalTo: mainStack.widthAnchor).isActive = true
        shellConsole.pane.widthAnchor.constraint(equalTo: mainStack.widthAnchor).isActive = true

        status = NSTextField(labelWithString: "booting…")
        status.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        status.textColor = .secondaryLabelColor
        status.setAccessibilityLabel("Render status")
        status.translatesAutoresizingMaskIntoConstraints = false

        let root = NSView()
        let toolbar = buildToolbar()
        let toolbarSeparator = NSView()
        toolbarSeparator.translatesAutoresizingMaskIntoConstraints = false
        toolbarSeparator.wantsLayer = true
        toolbarSeparator.layer?.backgroundColor = TabColors.separator.cgColor
        root.addSubview(tabStrip)
        root.addSubview(toolbar)
        root.addSubview(toolbarSeparator)
        root.addSubview(mainStack)
        root.addSubview(status)
        NSLayoutConstraint.activate([
            tabStrip.topAnchor.constraint(equalTo: root.topAnchor),
            tabStrip.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            tabStrip.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            tabStrip.heightAnchor.constraint(equalToConstant: TabStrip.height),
            toolbar.topAnchor.constraint(equalTo: tabStrip.bottomAnchor),
            toolbar.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            toolbar.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            toolbar.heightAnchor.constraint(equalToConstant: 34),
            toolbarSeparator.topAnchor.constraint(equalTo: toolbar.bottomAnchor),
            toolbarSeparator.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            toolbarSeparator.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            toolbarSeparator.heightAnchor.constraint(equalToConstant: 1),
            mainStack.topAnchor.constraint(equalTo: toolbarSeparator.bottomAnchor),
            mainStack.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            mainStack.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            mainStack.bottomAnchor.constraint(equalTo: status.topAnchor, constant: -4),
            status.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 10),
            status.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -10),
            status.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -6),
            status.heightAnchor.constraint(equalToConstant: 16),
        ])
        window.contentView = root
        window.center()
        window.makeKeyAndOrderFront(nil)
        requestSceneDisplay()
    }

    private func buildScene() {
        let scene = SCNScene()
        cameraNode.camera = SCNCamera()
        cameraNode.camera?.zNear = 0.1
        cameraNode.camera?.zFar = 100_000
        scene.rootNode.addChildNode(cameraNode)
        let key = SCNNode()
        key.light = SCNLight(); key.light?.type = .directional
        key.light?.intensity = 400
        key.eulerAngles = SCNVector3(-0.9, 0.7, 0)
        scene.rootNode.addChildNode(key)
        headlight.light = SCNLight(); headlight.light?.type = .directional
        headlight.light?.intensity = 700
        scene.rootNode.addChildNode(headlight)
        let fill = SCNNode()
        fill.light = SCNLight(); fill.light?.type = .ambient
        fill.light?.intensity = 220
        scene.rootNode.addChildNode(fill)
        scene.rootNode.addChildNode(axesNode)
        scene.rootNode.addChildNode(content)
        sceneView.scene = scene
        sceneView.pointOfView = cameraNode
        sceneView.delegate = self
        sceneView.isPlaying = false
    }

    func requestSceneDisplay() {
        syncHeadlightAndGizmo()
        sceneView.needsDisplay = true
        if !gizmoView.isHidden { gizmoView.needsDisplay = true }
    }

    private func syncHeadlightAndGizmo() {
        guard let pov = sceneView.pointOfView else { return }
        headlight.transform = pov.presentation.worldTransform
        guard gizmoVisible else { return }
        let q = pov.presentation.orientation
        gizmoContent.orientation = SCNQuaternion(x: -q.x, y: -q.y, z: -q.z, w: q.w)
    }

    private func beginInteractiveDisplay() {
        sceneView.isPlaying = true
        gizmoView.isPlaying = true
        settleTimer?.invalidate()
        let timer = Timer(timeInterval: 0.5, repeats: false) { [weak self] _ in
            self?.endInteractiveDisplay()
        }
        RunLoop.main.add(timer, forMode: .common)
        settleTimer = timer
    }

    private func endInteractiveDisplay() {
        settleTimer?.invalidate()
        settleTimer = nil
        sceneView.isPlaying = false
        gizmoView.isPlaying = false
        requestSceneDisplay()
    }

    private func preparePipeline() {
        let paths = Paths.resolve()
        for (name, url) in [("Engine", paths.engine), ("Kernel", paths.kernel)] {
            if !FileManager.default.fileExists(atPath: url.path) {
                let message = "\(name) not built at \(url.path) — run `dune build` / `cargo build`"
                status.stringValue = message
                status.textColor = .systemRed
                shellConsole.record(startupFailure: message)
                return
            }
        }
        do {
            let pipeline = try Pipeline(
                engineBinary: paths.engine, libDirectory: paths.lib,
                kernelBinary: paths.kernel, scadBinary: paths.scad)
            backends = pipeline.kernelBackends()
            pipeline.kernelBackend = activeBackend
            if let notice = backends?.missingOcctNotice {
                shellConsole.record(missingBackend: notice)
            }
            self.pipeline = pipeline
        } catch {
            let message = "failed to start the Engine: \(error)"
            status.stringValue = message
            status.textColor = .systemRed
            shellConsole.record(startupFailure: message)
        }
        importer = ScadImporter(binary: paths.scad)
    }

    func textDidChange(_ notification: Notification) {
        guard let textView = notification.object as? NSTextView,
            let doc = document(for: textView)
        else { return }
        if !doc.isEdited { markEdited(doc, true) }
        if let storage = textView.textStorage {
            SyntaxHighlighting.apply(to: storage, language: doc.language)
        }
        doc.handle(event: .edit)
        shellConsole.refresh(textView: textView, documentName: doc.name)
        scheduleRenderAfterDebounce(doc)
    }

    private func scheduleRenderAfterDebounce(_ doc: Document) {
        guard doc === activeDocument else { return }
        debounce?.invalidate()
        debounce = Timer.scheduledTimer(withTimeInterval: 0.35, repeats: false) { [weak self] _ in
            self?.scheduleRender()
        }
    }

    private func beginIndicator() -> Int {
        let token = indicator.begin()
        let timer = Timer(timeInterval: RenderIndicator.showDelay, repeats: false) { [weak self] _ in
            self?.revealIndicator(token)
        }
        RunLoop.main.add(timer, forMode: .common)
        indicatorPresentation.begin(token: token, timer: timer)
        return token
    }

    private func revealIndicator(_ token: Int) {
        guard indicator.isCurrent(token) else { return }
        let text = RenderIndicator.text(hasMesh: lastMesh != nil)
        indicatorPresentation.reveal(
            token: token, text: text,
            status: (status.stringValue, status.textColor ?? .secondaryLabelColor))
        guard case .visible(let currentToken, _, _) = indicatorPresentation, currentToken == token else {
            return
        }
        status.stringValue = text
        status.textColor = .secondaryLabelColor
    }

    private func endIndicator(_ token: Int) {
        guard indicator.finish(token) else { return }
        if let saved = indicatorPresentation.finish(token: token) {
            status.stringValue = saved.text
            status.textColor = saved.color
        }
    }

    private func cancelIndicator() {
        indicator.cancel()
        if let saved = indicatorPresentation.cancel() {
            status.stringValue = saved.text
            status.textColor = saved.color
        }
    }

    private func scheduleRender() {
        guard let pipeline, let doc = activeDocument else { return }
        let source = doc.source
        if source.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            _ = doc.generation.next()
            doc.mesh = nil
            doc.held = nil
            clearMesh()
            status.stringValue = ""
            status.textColor = .secondaryLabelColor
            return
        }
        let stamp = doc.generation.next()
        let language = doc.language
        let tessellation = previewTessellation
        let token = beginIndicator()
        renderQueue.async { [weak self] in
            let started = DispatchTime.now()
            do {
                let render = try pipeline.render(
                    source: source, language: language, tessellationDeg: tessellation.deg)
                let ms = Double(DispatchTime.now().uptimeNanoseconds - started.uptimeNanoseconds) / 1e6
                DispatchQueue.main.async {
                    guard let self else { return }
                    self.endIndicator(token)
                    self.present(
                        render, ms: ms, for: doc, quality: .preview, stamp: stamp,
                        diagnostics: render.diagnostics)
                }
            } catch {
                DispatchQueue.main.async {
                    guard let self else { return }
                    self.endIndicator(token)
                    self.present(error: error, for: doc, stamp: stamp, diagnostics: error.diagnostics)
                }
            }
        }
    }

    private func present(
        _ render: Render, ms: Double, for doc: Document, quality: RenderQuality,
        stamp: Int? = nil, diagnostics: [DiagnosticItem] = []
    ) {
        if quality == .preview {
            guard let stamp, doc.generation.isCurrent(stamp) else { return }
            guard doc === activeDocument else { return }
        }
        doc.mesh = render.mesh
        doc.held = quality == .exact ? HeldRender(render, milliseconds: ms) : nil
        if doc === activeDocument {
            show(render.mesh)
            viewCommands.meshDidChange(render.mesh)
            let line = RenderStatus(render, quality: quality, milliseconds: ms)
            status.stringValue = line.text
            status.textColor = line.textColor
        }
        shellConsole.record(
            render, documentName: doc.name, textView: doc.textView,
            degradations: render.degradationDetails, diagnostics: diagnostics)
    }

    private func show(_ mesh: Mesh) {
        content.geometry = SceneGeometry.geometry(from: mesh)
        lastMesh = mesh
        exportButton?.isEnabled = !mesh.triangles.isEmpty
        orcaSlicerButton?.isEnabled = !mesh.triangles.isEmpty
        rebuildAxes(for: mesh)
        requestSceneDisplay()
    }

    private func clearMesh() {
        content.geometry = nil
        lastMesh = nil
        exportButton?.isEnabled = false
        orcaSlicerButton?.isEnabled = false
        rebuildAxes(for: nil)
        requestSceneDisplay()
    }

    private func present(
        error: Error, for doc: Document, action: String? = nil, stamp: Int? = nil,
        diagnostics: [DiagnosticItem] = []
    ) {
        if let stamp {
            guard doc.generation.isCurrent(stamp) else { return }
            guard doc === activeDocument else { return }
        }
        if doc === activeDocument {
            status.stringValue = action.map { "\($0) failed: \(error)" } ?? "\(error)"
            status.textColor = .systemRed
        }
        shellConsole.record(
            failure: error, documentName: doc.name, textView: doc.textView,
            diagnostics: diagnostics)
    }

    @discardableResult
    private func addDocument(
        _ language: DocumentLanguage, source: String, url: URL?, edited: Bool,
        suggestedName: String? = nil
    ) -> Document {
        let chat = ChatModel(binaries: harnessBinaries, mcpConfig: mcpConfig, initialURL: url)
        let doc = Document(
            language: language, source: source, url: url, chat: chat, suggestedName: suggestedName)
        chat.document = { [weak doc] in
            doc.map { ChatDocument(name: $0.name, url: $0.url, isEdited: $0.isEdited, language: $0.language) }
        }
        chat.prepareURL = { [weak self, weak doc] in
            guard let self, let doc else { return nil }
            if let url = doc.url { return url }
            do {
                let scratch = try doc.ensureScratchURL()
                try ModelFile.write(doc.source, to: scratch)
                self.autoReload.documentSaved(doc)
                return scratch
            } catch {
                self.report(error, while: "prepare scratch file")
                return nil
            }
        }
        chat.onSave = { [weak self, weak doc] in
            guard let self, let doc else { return }
            _ = self.save(doc)
        }
        chat.onRename = { [weak self, weak doc] oldURL, newURL in
            guard let self, let doc else { return }
            self.handleRename(doc, from: oldURL, to: newURL)
        }
        chat.onTurnFinished = { [weak self] in
            self?.autoReload.pollNow()
        }
        chat.additionalDirectories = { [weak self] in
            self?.chatAdditionalDirectories() ?? []
        }
        chat.onBeforeSend = { [weak self] in
            self?.refreshProjectIndex()
        }
        doc.textView.delegate = self
        doc.onTitleChange = { [weak self] document in
            self?.tabStrip.refresh(document)
            document.chat.refresh()
        }
        doc.isEdited = edited
        doc.refreshLabel()
        documents.append(doc)
        autoReload.documentAdded(doc)
        tabView.addTabViewItem(doc.tabItem)
        select(doc)
        return doc
    }

    private func withoutTabActivation(_ body: () -> Void) {
        suppressTabActivation = true
        defer { suppressTabActivation = false }
        body()
    }

    private func select(_ doc: Document) {
        viewCommands.captureCurrentView()
        withoutTabActivation {
            tabView.selectTabViewItem(doc.tabItem)
        }
        activate(doc)
    }

    private func activate(_ doc: Document) {
        cancelIndicator()
        tabStrip.show(documents, selected: doc)
        window.representedURL = doc.url
        window.title = doc.name
        window.isDocumentEdited = documents.contains { $0.isEdited }
        updateBadge(for: doc)
        viewCommands.restoreActiveView()
        if let held = doc.held {
            if let mesh = doc.mesh { show(mesh) } else { clearMesh() }
            status.stringValue = held.status.text
            status.textColor = held.status.textColor
        } else {
            if let mesh = doc.mesh { show(mesh) } else { clearMesh() }
            scheduleRenderAfterDebounce(doc)
        }
        shellConsole.refresh(textView: doc.textView, documentName: doc.name)
        FindBar.focus(doc.textView)
        autoReload.activate(doc)
        chatPane.show(doc.chat)
        if !chatPane.isHidden { chatPane.focusInput() }
        if let url = doc.url { remember(url) }
        refreshProjectIndex()
    }

    private func updateBadge(for doc: Document) {
        badge.show(doc.language, clickable: doc.language == .openscad)
        if doc.language == .openscad {
            badge.onClick = { [weak self] in self?.showBadgeMenu() }
        } else {
            badge.onClick = nil
        }
    }

    func tabView(_ tabView: NSTabView, willSelect tabViewItem: NSTabViewItem?) {
        guard !suppressTabActivation else { return }
        viewCommands.captureCurrentView()
    }

    func tabView(_ tabView: NSTabView, didSelect tabViewItem: NSTabViewItem?) {
        guard !suppressTabActivation else { return }
        guard let item = tabViewItem, let doc = document(for: item) else { return }
        activate(doc)
        chatPane.refresh()
    }

    @objc private func toggleChat() {
        showChat(chatPane.isHidden)
    }

    @objc private func switchMode(_ sender: NSSegmentedControl) {
        showChat(sender.selectedSegment == 0)
    }

    @objc private func selectTessellation(_ sender: NSSegmentedControl) {
        let presets = TessellationPreset.allCases
        let index = sender.selectedSegment
        guard presets.indices.contains(index) else { return }
        let selected = presets[index]
        guard selected != previewTessellation else { return }
        previewTessellation = selected
        scheduleRender()
    }

    private func showChat(_ chat: Bool) {
        chatPane.isHidden = !chat
        for view in editorViews { view.isHidden = chat }
        modeControl.selectedSegment = chat ? 0 : 1
        chatPane.refresh()
        if chat {
            chatPane.focusInput()
        } else if let doc = activeDocument {
            window.makeFirstResponder(doc.textView)
        }
    }

    private func showBadgeMenu() {
        guard let doc = activeDocument, doc.language == .openscad else { return }
        let menu = NSMenu()
        let convert = NSMenuItem(
            title: "Convert to OCAD", action: #selector(convertToOCAD), keyEquivalent: "")
        convert.target = self
        menu.addItem(convert)
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: badge.bounds.height), in: badge)
    }

    @objc private func convertToOCAD() {
        guard let doc = activeDocument, doc.language == .openscad else { return }
        guard let importer else {
            status.stringValue = "the OpenSCAD importer is not available"
            status.textColor = .systemRed
            return
        }
        let source = doc.source
        let base = doc.url?.deletingLastPathComponent()
        let from = doc.name
        let textView = doc.textView
        status.stringValue = "converting \(from)…"
        status.textColor = .secondaryLabelColor
        renderQueue.async { [weak self] in
            do {
                let output = try importer.model(source: source, baseDirectory: base)
                DispatchQueue.main.async {
                    guard let self else { return }
                    self.shellConsole.record(frontEnd: output, documentName: from)
                    let name = (from as NSString).deletingPathExtension + ".ocad"
                    self.addDocument(
                        .ocad, source: output.text, url: nil, edited: true, suggestedName: name)
                    self.status.stringValue = "converted \(from) to OCAD"
                    self.status.textColor = .secondaryLabelColor
                }
            } catch {
                let diagnostics = (error as? ScadImportError)?.diagnostics ?? []
                DispatchQueue.main.async {
                    guard let self else { return }
                    self.shellConsole.record(
                        failure: error, documentName: from, textView: textView,
                        diagnostics: diagnostics)
                    self.report(error, while: "convert \(from)")
                }
            }
        }
    }

    private func openSampleModel() {
        addDocument(.ocad, source: defaultModel, url: nil, edited: false)
    }

    @objc private func newModel() {
        addDocument(.ocad, source: "", url: nil, edited: false)
    }

    @objc private func newScadScript() {
        addDocument(.openscad, source: "", url: nil, edited: false)
    }

    @objc private func openModel() {
        let panel = NSOpenPanel()
        panel.title = "Open"
        panel.allowedContentTypes = Self.openContentTypes
        panel.allowsOtherFileTypes = true
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.beginSheetModal(for: window) { [weak self] response in
            guard response == .OK, let url = panel.url else { return }
            self?.open(url)
        }
    }

    @objc private func importStep() {
        let panel = NSOpenPanel()
        panel.title = "Import STEP"
        panel.allowedContentTypes = ["step", "stp"].compactMap { UTType(filenameExtension: $0) }
        panel.allowsOtherFileTypes = true
        panel.allowsMultipleSelection = false
        panel.canChooseDirectories = false
        panel.beginSheetModal(for: window) { [weak self] response in
            guard response == .OK, let url = panel.url else { return }
            let source = StepImport.wrapperModel(for: url)
            let name = StepImport.suggestedDocumentName(for: url)
            self?.addDocument(
                .ocad, source: source, url: nil, edited: true, suggestedName: name)
        }
    }

    @objc private func openRecent(_ sender: NSMenuItem) {
        guard let url = sender.representedObject as? URL else { return }
        open(url)
    }

    @objc private func clearRecents() {
        recentFiles.clear()
        NSDocumentController.shared.clearRecentDocuments(nil)
    }

    func open(_ url: URL) {
        if let existing = documents.first(where: {
            $0.url?.standardizedFileURL == url.standardizedFileURL
        }) {
            select(existing)
            return
        }
        do {
            let source = try ModelFile.read(url)
            let pristine = documents.filter { $0.url == nil && !$0.isEdited }
            addDocument(DocumentLanguage.of(url), source: source, url: url, edited: false)
            pristine.forEach { remove(document: $0) }
        } catch {
            recentFiles.remove(url)
            report(error, while: "open \(url.lastPathComponent)")
        }
    }

    @objc private func saveModel() {
        guard let doc = activeDocument else { return }
        if let url = doc.url { write(doc, to: url) } else { saveModelAs() }
    }

    @objc private func saveModelAs() {
        guard let doc = activeDocument else { return }
        let panel = savePanel(for: doc)
        panel.beginSheetModal(for: window) { [weak self] response in
            guard response == .OK, let url = panel.url else { return }
            self?.write(doc, to: url)
        }
    }

    private func savePanel(for doc: Document) -> NSSavePanel {
        let panel = NSSavePanel()
        panel.title = "Save \(doc.language.displayName) Document"
        panel.nameFieldStringValue = doc.name
        panel.allowedContentTypes = Self.saveContentTypes(for: doc.language)
        panel.allowsOtherFileTypes = true
        panel.canCreateDirectories = true
        return panel
    }

    @discardableResult
    private func write(_ doc: Document, to url: URL) -> Bool {
        do {
            try ModelFile.write(doc.source, to: url)
            doc.setURL(url)
            markEdited(doc, false)
            autoReload.documentSaved(doc)
            if doc === activeDocument {
                window.representedURL = url
                window.title = doc.name
            }
            remember(url)
            refreshProjectIndex()
            status.stringValue = "saved \(url.lastPathComponent)"
            status.textColor = .secondaryLabelColor
            return true
        } catch {
            report(error, while: "save")
            return false
        }
    }

    private func handleRename(_ doc: Document, from oldURL: URL, to newURL: URL) {
        guard let current = doc.watchURL,
            current.resolvingSymlinksInPath().path == oldURL.resolvingSymlinksInPath().path
        else { return }
        if let diskSource = try? ModelFile.read(newURL), diskSource != doc.source {
            doc.textView.string = diskSource
            if let storage = doc.textView.textStorage {
                SyntaxHighlighting.apply(to: storage, language: doc.language)
            }
        }
        if doc.url != nil {
            doc.chat.migrateSession(to: newURL)
            doc.setURL(newURL)
            markEdited(doc, false)
            remember(newURL)
            if doc === activeDocument {
                window.representedURL = newURL
                window.title = doc.name
            }
        } else {
            doc.renameScratch(to: newURL)
            markEdited(doc, !doc.source.isEmpty)
            if doc === activeDocument {
                window.title = doc.name
            }
        }
        autoReload.documentSaved(doc)
        refreshProjectIndex()
    }

    @objc private func closeTab() {
        guard let doc = activeDocument else { return }
        close(doc)
    }

    private func close(_ doc: Document) {
        if doc.isEdited {
            switch promptSave(doc) {
            case .cancel: return
            case .save: if !save(doc) { return }
            case .discard: break
            }
        }
        remove(document: doc)
    }

    private func remove(document doc: Document) {
        doc.chat.stop()
        doc.handle(event: .tabClose)
        doc.cleanupScratch()
        withoutTabActivation {
            tabView.removeTabViewItem(doc.tabItem)
        }
        documents.removeAll { $0 === doc }
        autoReload.documentClosed(doc)
        if documents.isEmpty {
            chatPane.show(nil)
            refreshProjectIndex()
            window.performClose(nil)
        } else if let active = activeDocument {
            activate(active)
        }
    }

    private func refreshProjectIndex() {
        let active = activeDocument
        let openDocs: [OpenDocumentSnapshot] = documents.compactMap { doc in
            guard let url = doc.watchURL else { return nil }
            let isScratch = doc.url == nil
            return OpenDocumentSnapshot(
                path: url.standardizedFileURL.path,
                name: doc.name,
                language: doc.language,
                isActive: doc === active,
                isEdited: doc.isEdited,
                isScratch: isScratch,
                buffer: (doc.isEdited || isScratch) ? doc.source : nil)
        }
        let snapshot = ProjectIndex.build(openDocuments: openDocs, recentURLs: recentFiles.existingURLs())
        try? ProjectIndex.write(snapshot, to: ProjectIndex.defaultURL)
    }

    private func chatAdditionalDirectories() -> [URL] {
        var dirs: [URL] = []
        for doc in documents {
            if let dir = doc.watchURL?.deletingLastPathComponent() {
                dirs.append(dir)
            }
        }
        for url in recentFiles.existingURLs() {
            dirs.append(url.deletingLastPathComponent())
        }
        let projectsDir = FileManager.default.homeDirectoryForCurrentUser
            .appendingPathComponent("Documents/OCAD/projects", isDirectory: true)
        var isDirectory: ObjCBool = false
        if FileManager.default.fileExists(atPath: projectsDir.path, isDirectory: &isDirectory),
            isDirectory.boolValue
        {
            dirs.append(projectsDir)
        }
        var seen: Set<String> = []
        return dirs.filter { seen.insert($0.standardizedFileURL.path).inserted }
    }

    private func save(_ doc: Document) -> Bool {
        if let url = doc.url { return write(doc, to: url) }
        let panel = savePanel(for: doc)
        guard panel.runModal() == .OK, let url = panel.url else { return false }
        return write(doc, to: url)
    }

    private func remember(_ url: URL) {
        recentFiles.add(url)
        NSDocumentController.shared.noteNewRecentDocumentURL(url)
    }

    private func markEdited(_ doc: Document, _ edited: Bool) {
        doc.isEdited = edited
        doc.refreshLabel()
        window.isDocumentEdited = documents.contains { $0.isEdited }
    }

    private func resolveUnsavedChanges() -> Bool {
        for doc in documents where doc.isEdited {
            switch promptSave(doc) {
            case .cancel:
                return false
            case .save:
                if !save(doc) { return false }
            case .discard:
                break
            }
        }
        return true
    }

    private func promptSave(_ doc: Document) -> SaveDecision {
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "Do you want to save the changes to “\(doc.name)”?"
        alert.informativeText = "Your changes will be lost if you don’t save them."
        alert.addButton(withTitle: "Save")
        alert.addButton(withTitle: "Don’t Save")
        alert.addButton(withTitle: "Cancel")
        switch alert.runModal() {
        case .alertFirstButtonReturn: return .save
        case .alertSecondButtonReturn: return .discard
        default: return .cancel
        }
    }

    private func report(_ error: Error, while doing: String) {
        status.stringValue = "\(doing) failed: \(error)"
        status.textColor = .systemRed
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = "Could not \(doing)"
        alert.informativeText = "\(error)"
        alert.addButton(withTitle: "OK")
        alert.runModal()
    }

    @objc private func exportSTL(_ sender: Any?) {
        guard pipeline != nil, let doc = activeDocument, let mesh = lastMesh,
            !mesh.triangles.isEmpty
        else {
            status.stringValue = "nothing to export yet"
            status.textColor = .systemOrange
            return
        }
        let panel = NSSavePanel()
        panel.title = "Export STL"
        panel.nameFieldStringValue = ((doc.name as NSString).deletingPathExtension as NSString).appendingPathExtension("stl") ?? "model.stl"
        panel.allowedContentTypes = [UTType(filenameExtension: "stl") ?? .data]
        panel.canCreateDirectories = true
        panel.beginSheetModal(for: window) { [weak self] response in
            guard response == .OK, let url = panel.url, let self else { return }
            self.export(doc, to: url)
        }
    }

    private func export(_ doc: Document, to url: URL) {
        guard let pipeline else { return }
        let source = doc.source
        let language = doc.language
        let heldMesh = doc.held != nil ? doc.mesh : nil
        status.stringValue = "exporting STL…"
        status.textColor = .secondaryLabelColor
        renderQueue.async { [weak self] in
            do {
                let mesh: Mesh
                if let heldMesh {
                    mesh = try pipeline.exportSTL(mesh: heldMesh, to: url)
                } else {
                    mesh = try pipeline.exportSTL(source: source, language: language, to: url)
                }
                DispatchQueue.main.async {
                    self?.status.stringValue =
                        "exported \(mesh.triangles.count) triangles to \(url.lastPathComponent)"
                    self?.status.textColor = .secondaryLabelColor
                }
            } catch {
                DispatchQueue.main.async { self?.report(error, while: "export") }
            }
        }
    }

    @objc private func exportSTEP(_ sender: Any?) {
        guard pipeline != nil, let doc = activeDocument, let mesh = lastMesh,
            !mesh.triangles.isEmpty
        else {
            status.stringValue = "nothing to export yet"
            status.textColor = .systemOrange
            return
        }
        let panel = NSSavePanel()
        panel.title = "Export STEP"
        panel.nameFieldStringValue =
            ((doc.name as NSString).deletingPathExtension as NSString).appendingPathExtension("step")
            ?? "model.step"
        panel.allowedContentTypes = ["step", "stp"].compactMap { UTType(filenameExtension: $0) }
        panel.canCreateDirectories = true
        panel.beginSheetModal(for: window) { [weak self] response in
            guard response == .OK, let url = panel.url, let self else { return }
            self.exportSTEP(doc, to: url)
        }
    }

    private func exportSTEP(_ doc: Document, to url: URL) {
        guard let pipeline else { return }
        let source = doc.source
        let language = doc.language
        status.stringValue = "exporting STEP…"
        status.textColor = .secondaryLabelColor
        renderQueue.async { [weak self] in
            do {
                let summary = try pipeline.exportSTEP(source: source, language: language, to: url)
                DispatchQueue.main.async {
                    let line = "exported STEP to \(url.lastPathComponent)"
                    if summary.degradations.isEmpty {
                        self?.status.stringValue = line
                        self?.status.textColor = .secondaryLabelColor
                    } else {
                        let degraded =
                            line + " — degraded: "
                            + summary.degradations.map(\.message).joined(separator: "; ")
                        self?.status.stringValue = degraded
                        self?.status.textColor = .systemOrange
                    }
                }
            } catch {
                DispatchQueue.main.async { self?.report(error, while: "export") }
            }
        }
    }

    @objc private func export3MF(_ sender: Any?) {
        guard let pipeline, let doc = activeDocument, let mesh = lastMesh,
            !mesh.triangles.isEmpty
        else {
            status.stringValue = "nothing to export yet"
            status.textColor = .systemOrange
            return
        }
        ThreeMFExportCommand.present(
            on: window, documentName: doc.name, source: doc.source, language: doc.language,
            pipeline: pipeline, queue: renderQueue,
            status: { [weak self] text, color in
                self?.status.stringValue = text
                self?.status.textColor = color
            },
            failure: { [weak self] error in self?.report(error, while: "export") })
    }

    @objc private func openInOrcaSlicer(_ sender: Any?) {
        guard let pipeline, let doc = activeDocument, let mesh = lastMesh,
            !mesh.triangles.isEmpty
        else {
            status.stringValue = "nothing to export yet"
            status.textColor = .systemOrange
            return
        }
        let heldMesh = doc.held != nil ? doc.mesh : nil
        OrcaSlicerCommand.run(
            documentName: doc.name,
            source: doc.source,
            language: doc.language,
            heldMesh: heldMesh,
            pipeline: pipeline,
            queue: renderQueue,
            status: { [weak self] text, color in
                self?.status.stringValue = text
                self?.status.textColor = color
            },
            failure: { [weak self] error in self?.report(error, while: "open in OrcaSlicer") })
    }

    @objc private func exactRender() {
        guard let pipeline, let doc = activeDocument,
            ExactRenderCommand.isEnabled(mesh: doc.mesh, held: doc.held)
        else { return }
        let source = doc.source
        let language = doc.language
        let token = beginIndicator()
        ExactRenderCommand.run(
            pipeline, source: source, language: language, on: renderQueue,
            completion: { [weak self] render, ms in
                guard let self else { return }
                self.endIndicator(token)
                self.present(
                    render, ms: ms, for: doc, quality: .exact,
                    diagnostics: render.diagnostics)
            },
            failure: { [weak self] error in
                guard let self else { return }
                self.endIndicator(token)
                self.present(
                    error: error, for: doc, action: "exact render",
                    diagnostics: error.diagnostics)
            })
    }

    @objc private func toggleAxes(_ sender: NSButton) {
        setAxesVisible(sender.state == .on)
    }

    @objc private func toggleAxesMenu() {
        setAxesVisible(!axesVisible)
    }

    private func setAxesVisible(_ visible: Bool) {
        axesVisible = visible
        axesButton?.state = visible ? .on : .off
        axesNode.isHidden = !visible
        if visible, let mesh = lastMesh { rebuildAxes(for: mesh) }
        requestSceneDisplay()
    }

    private func rebuildAxes(for mesh: Mesh?) {
        axesNode.isHidden = !axesVisible
        for child in axesNode.childNodes { child.removeFromParentNode() }
        guard axesVisible else { return }

        let half = mesh?.bounds.map { b in
            max(
                max(abs(b.min.x), abs(b.max.x)),
                max(max(abs(b.min.y), abs(b.max.y)), max(abs(b.min.z), abs(b.max.z))))
        } ?? 50
        let plan = Axes.plan(halfExtent: half)

        let length = plan.length
        axesNode.addChildNode(
            LineBuilder.node([SCNVector3(-length, 0, 0), SCNVector3(length, 0, 0)], color: .systemRed))
        axesNode.addChildNode(
            LineBuilder.node([SCNVector3(0, -length, 0), SCNVector3(0, length, 0)], color: .systemGreen))
        axesNode.addChildNode(
            LineBuilder.node([SCNVector3(0, 0, -length), SCNVector3(0, 0, length)], color: .systemBlue))

        let small: Float = 0.4
        let large: Float = 1.6
        var smallSegments: [SCNVector3] = []
        var largeSegments: [SCNVector3] = []
        for tick in plan.ticks {
            let s = tick.large ? large : small
            let o = tick.offset
            let marks = [
                SCNVector3(o, -s, 0), SCNVector3(o, s, 0),
                SCNVector3(-s, o, 0), SCNVector3(s, o, 0),
                SCNVector3(-s, 0, o), SCNVector3(s, 0, o),
            ]
            if tick.large { largeSegments.append(contentsOf: marks) }
            else { smallSegments.append(contentsOf: marks) }
        }
        axesNode.addChildNode(LineBuilder.node(smallSegments, color: NSColor(white: 0.45, alpha: 1)))
        axesNode.addChildNode(LineBuilder.node(largeSegments, color: NSColor(white: 0.75, alpha: 1)))

        let numberSize: CGFloat = 2.5

        let gap = large + 2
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

    @objc private func toggleGizmo(_ sender: NSButton) {
        setGizmoVisible(sender.state == .on)
    }

    @objc private func toggleGizmoMenu() {
        setGizmoVisible(!gizmoVisible)
    }

    private func setGizmoVisible(_ visible: Bool) {
        gizmoVisible = visible
        gizmoButton?.state = visible ? .on : .off
        gizmoView?.isHidden = !visible
        requestSceneDisplay()
    }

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
        node.constraints = [SCNBillboardConstraint()]
        return node
    }

    func renderer(_ renderer: SCNSceneRenderer, updateAtTime time: TimeInterval) {
        syncHeadlightAndGizmo()
    }

    func menuNeedsUpdate(_ menu: NSMenu) {
        if menu === kernelMenu {
            updateKernelMenu()
            return
        }
        guard menu === recentMenu else { return }
        menu.removeAllItems()

        let urls = recentFiles.urls
        if urls.isEmpty {
            let empty = NSMenuItem(title: "No Recent Models", action: nil, keyEquivalent: "")
            empty.isEnabled = false
            menu.addItem(empty)
        }
        for url in urls {
            let item = NSMenuItem(title: url.lastPathComponent, action: #selector(openRecent(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = url
            item.toolTip = url.path
            item.isEnabled = FileManager.default.fileExists(atPath: url.path)
            menu.addItem(item)
        }

        menu.addItem(.separator())
        let clear = NSMenuItem(title: "Clear Menu", action: #selector(clearRecents), keyEquivalent: "")
        clear.target = self
        clear.isEnabled = !urls.isEmpty
        menu.addItem(clear)
    }

    private func updateKernelMenu() {
        kernelMenu.removeAllItems()
        let choices = backends?.backends ?? []
        if choices.isEmpty {
            let unknown = NSMenuItem(
                title: "No backends reported", action: nil, keyEquivalent: "")
            unknown.isEnabled = false
            kernelMenu.addItem(unknown)
            return
        }
        for backend in choices {
            let item = NSMenuItem(
                title: Self.kernelTitle(backend), action: #selector(selectKernel(_:)),
                keyEquivalent: "")
            item.target = self
            item.representedObject = backend
            item.state = backend == activeBackend ? .on : .off
            kernelMenu.addItem(item)
        }
    }

    @objc private func selectKernel(_ sender: NSMenuItem) {
        guard let backend = sender.representedObject as? String else { return }
        selectedBackend = backend
        pipeline?.kernelBackend = backend
        for doc in documents { doc.handle(event: .backendChange) }
        shellConsole.record(backendChange: backend)
        scheduleRender()
    }
}

extension AppDelegate: ViewCommandsHost {
    var sceneViewport: SCNView { sceneView }
    var viewportCamera: SCNNode { cameraNode }
    var activeViewDocument: Document? { activeDocument }

    func viewState(of document: Document) -> ViewState { document.view }
    func setViewState(_ state: ViewState, of document: Document) { document.view = state }
}

final class InteractiveSCNView: SCNView {
    var onInteraction: (() -> Void)?

    override func mouseDown(with event: NSEvent) {
        onInteraction?()
        super.mouseDown(with: event)
    }

    override func mouseUp(with event: NSEvent) {
        onInteraction?()
        super.mouseUp(with: event)
    }

    override func mouseDragged(with event: NSEvent) {
        onInteraction?()
        super.mouseDragged(with: event)
    }

    override func rightMouseDragged(with event: NSEvent) {
        onInteraction?()
        super.rightMouseDragged(with: event)
    }

    override func otherMouseDragged(with event: NSEvent) {
        onInteraction?()
        super.otherMouseDragged(with: event)
    }

    override func scrollWheel(with event: NSEvent) {
        onInteraction?()
        super.scrollWheel(with: event)
    }

    override func magnify(with event: NSEvent) {
        onInteraction?()
        super.magnify(with: event)
    }

    override func rotate(with event: NSEvent) {
        onInteraction?()
        super.rotate(with: event)
    }
}

final class PassthroughSCNView: SCNView {
    override func hitTest(_ point: NSPoint) -> NSView? { nil }
}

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
        material.readsFromDepthBuffer = true
        material.writesToDepthBuffer = true
        text.materials = [material]

        let node = SCNNode(geometry: text)
        let box = text.boundingBox
        node.pivot = SCNMatrix4MakeTranslation(
            (box.min.x + box.max.x) / 2, (box.min.y + box.max.y) / 2, 0)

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
        material.diffuse.contents = NSColor(calibratedRed: 0.70, green: 0.76, blue: 0.78, alpha: 1)
        material.metalness.contents = 0.0
        material.roughness.contents = 0.5
        material.isDoubleSided = true
        geometry.materials = [material]
        return geometry
    }
}
