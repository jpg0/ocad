import AppKit
import OpenVCADKit

final class ErrorCursor {
    private var lastJumped: [String: Marker] = [:]

    func reset(for documentName: String) {
        lastJumped[documentName] = nil
    }

    func clear() {
        lastJumped.removeAll()
    }

    func next(in markers: ErrorMarkers, for documentName: String) -> Marker? {
        guard let marker = markers.next(after: lastJumped[documentName], for: documentName) else {
            return nil
        }
        lastJumped[documentName] = marker
        return marker
    }
}

final class ShellConsole: NSObject, NSMenuItemValidation {
    static let toggleTitle = "Console"
    static let clearTitle = "Clear Console"
    static let clearKeyEquivalent = "k"
    static let jumpTitle = "Jump to Error"
    static let jumpKeyEquivalent = "j"

    let console = Console()
    let pane = ConsolePane()

    var activeDocumentName: (() -> String?)?
    var textViewForDocument: ((String) -> NSTextView?)?
    var activateDocument: ((String) -> Void)?

    private let markers = ErrorMarkers()
    private let editorMarkers = EditorMarkers()
    private let cursor = ErrorCursor()

    override init() {
        super.init()
        pane.canJump = { [weak self] entry in
            guard entry.position != nil else { return false }
            return self?.textViewForDocument?(entry.documentName) != nil
        }
        pane.onJump = { [weak self] entry in self?.jump(to: entry) }
        reload()
    }

    var isVisible: Bool {
        get { !pane.isHidden }
        set { pane.isHidden = !newValue }
    }

    var canJumpToError: Bool {
        guard let name = activeDocumentName?() else { return false }
        return markers.marker(for: name) != nil
    }

    func menuItems() -> [NSMenuItem] {
        let toggle = NSMenuItem(
            title: ShellConsole.toggleTitle, action: #selector(toggleConsole(_:)), keyEquivalent: "")
        toggle.target = self
        let clear = NSMenuItem(
            title: ShellConsole.clearTitle, action: #selector(clearConsole(_:)),
            keyEquivalent: ShellConsole.clearKeyEquivalent)
        clear.keyEquivalentModifierMask = .command
        clear.target = self
        let jump = NSMenuItem(
            title: ShellConsole.jumpTitle, action: #selector(jumpToError(_:)),
            keyEquivalent: ShellConsole.jumpKeyEquivalent)
        jump.keyEquivalentModifierMask = .command
        jump.target = self
        return [toggle, clear, jump]
    }

    func validateMenuItem(_ menuItem: NSMenuItem) -> Bool {
        switch menuItem.action {
        case #selector(toggleConsole(_:)):
            menuItem.state = isVisible ? .on : .off
        case #selector(clearConsole(_:)):
            return !console.isEmpty
        case #selector(jumpToError(_:)):
            return canJumpToError
        default:
            break
        }
        return true
    }

    @objc func toggleConsole(_ sender: Any?) {
        isVisible.toggle()
    }

    @objc func clearConsole(_ sender: Any?) {
        console.clear()
        cursor.clear()
        reload()
    }

    @objc func jumpToError(_ sender: Any?) {
        guard let name = activeDocumentName?(), let textView = textViewForDocument?(name) else {
            return
        }
        guard let marker = cursor.next(in: markers, for: name) else { return }
        select(marker.position.range(in: textView.string), in: textView)
    }

    func record(
        _ render: Render, documentName: String, textView: NSTextView,
        degradations: [Degradation] = [], diagnostics: [DiagnosticItem] = []
    ) {
        console.append(
            contentsOf: Console.entries(
                fidelity: render.fidelity, degradations: degradations, diagnostics: diagnostics,
                documentName: documentName))
        markers.record(success: documentName)
        cursor.reset(for: documentName)
        refresh(textView: textView, documentName: documentName)
        reload()
    }

    func record(
        failure error: Error, documentName: String, textView: NSTextView,
        diagnostics: [DiagnosticItem] = []
    ) {
        let entries = Console.entries(
            failure: error, diagnostics: diagnostics, documentName: documentName)
        console.append(contentsOf: entries)
        markers.record(failure: entries)
        refresh(textView: textView, documentName: documentName)
        reload()
    }

    func record(frontEnd output: ScadOutput, documentName: String) {
        console.append(
            contentsOf: Console.entries(
                diagnostics: output.diagnostics, documentName: documentName))
        reload()
    }

    func record(startupFailure message: String) {
        console.append(Console.entry(startupFailure: message))
        reload()
    }

    func record(backendChange backend: String?) {
        console.append(Console.entry(backendChange: backend))
        reload()
    }

    func record(missingBackend message: String) {
        console.append(Console.entry(missingBackend: message))
        reload()
    }

    func refresh(textView: NSTextView, documentName: String) {
        editorMarkers.apply(markers.marker(for: documentName), to: textView)
    }

    private func jump(to entry: ConsoleEntry) {
        guard let position = entry.position else { return }
        activateDocument?(entry.documentName)
        guard let textView = textViewForDocument?(entry.documentName) else { return }
        select(position.range(in: textView.string), in: textView)
    }

    private func select(_ range: NSRange?, in textView: NSTextView) {
        let target = range ?? NSRange(location: (textView.string as NSString).length, length: 0)
        textView.setSelectedRange(target)
        textView.scrollRangeToVisible(target)
        textView.window?.makeFirstResponder(textView)
    }

    private var lastShownSequence = 0

    private func reload() {
        pane.show(console.entries)
        let latest = console.entries.last?.sequence ?? 0
        if console.isEmpty {
            isVisible = false
        } else if latest > lastShownSequence {
            isVisible = true
        }
        lastShownSequence = latest
    }
}
