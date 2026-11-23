import AppKit
import OpenVCADKit

enum ReloadNotice {
    static let background = NSColor(srgbRed: 0.70, green: 0.44, blue: 0.09, alpha: 0.95)

    static func text(for reason: AutoReloadNotice) -> String {
        switch reason {
        case .unsavedEdits:
            return "Changed on disk · your unsaved edits are kept — Save to overwrite"
        case .missing:
            return "No longer on disk · Save to recreate it"
        case .unreadable:
            return "Could not be read · Save to overwrite it"
        }
    }

    static func detail(for reason: AutoReloadNotice) -> String? {
        if case .unreadable(let message) = reason { return message }
        return nil
    }
}

final class ReloadNoticeView: NSView {
    private let label = NSTextField(labelWithString: "")
    private var reasons: [ObjectIdentifier: AutoReloadNotice] = [:]
    private var shown: ObjectIdentifier?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        build()
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
        build()
    }

    private func build() {
        wantsLayer = true
        layer?.cornerRadius = 6
        layer?.backgroundColor = ReloadNotice.background.cgColor
        isHidden = true
        label.font = .systemFont(ofSize: 11, weight: .medium)
        label.textColor = .white
        label.lineBreakMode = .byTruncatingTail
        label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        label.translatesAutoresizingMaskIntoConstraints = false
        addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 10),
            label.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10),
            label.centerYAnchor.constraint(equalTo: centerYAnchor),
            heightAnchor.constraint(equalToConstant: 22),
        ])
    }

    func set(_ reason: AutoReloadNotice?, for document: AnyObject) {
        let key = ObjectIdentifier(document)
        let changed = reasons[key] != reason
        reasons[key] = reason
        if key == shown && changed { render() }
    }

    func activate(_ document: AnyObject?) {
        let key = document.map(ObjectIdentifier.init)
        guard key != shown else { return }
        shown = key
        render()
    }

    func forget(_ document: AnyObject) {
        let key = ObjectIdentifier(document)
        reasons[key] = nil
        guard key == shown else { return }
        shown = nil
        render()
    }

    private func render() {
        guard let shown, let reason = reasons[shown] else {
            isHidden = true
            toolTip = nil
            return
        }
        label.stringValue = ReloadNotice.text(for: reason)
        toolTip = ReloadNotice.detail(for: reason)
        isHidden = false
    }
}

final class AutoReloadCoordinator: NSObject {
    private let window: NSWindow
    private let notice: ReloadNoticeView
    private let documents: () -> [Document]
    private let activeDocument: () -> Document?
    private let render: (Document) -> Void
    private var watchers: [ObjectIdentifier: FileWatcher] = [:]
    private var timer: Timer?

    init(
        window: NSWindow,
        noticeHost: NSView,
        documents: @escaping () -> [Document],
        activeDocument: @escaping () -> Document?,
        render: @escaping (Document) -> Void
    ) {
        self.window = window
        self.documents = documents
        self.activeDocument = activeDocument
        self.render = render
        notice = ReloadNoticeView()
        super.init()
        notice.translatesAutoresizingMaskIntoConstraints = false
        noticeHost.addSubview(notice)
        NSLayoutConstraint.activate([
            notice.topAnchor.constraint(equalTo: noticeHost.topAnchor, constant: 34),
            notice.trailingAnchor.constraint(equalTo: noticeHost.trailingAnchor, constant: -12),
            notice.leadingAnchor.constraint(
                greaterThanOrEqualTo: noticeHost.leadingAnchor, constant: 12),
            notice.widthAnchor.constraint(lessThanOrEqualTo: noticeHost.widthAnchor, constant: -24),
        ])
        NotificationCenter.default.addObserver(
            self, selector: #selector(applicationDidBecomeActive),
            name: NSApplication.didBecomeActiveNotification, object: nil)
        NotificationCenter.default.addObserver(
            self, selector: #selector(applicationWillResignActive),
            name: NSApplication.willResignActiveNotification, object: nil)
        if NSApp.isActive { start() }
    }

    deinit {
        stop()
        NotificationCenter.default.removeObserver(self)
    }

    func documentAdded(_ document: Document) {
        watch(document)
    }

    func documentSaved(_ document: Document) {
        watch(document)
    }

    func documentClosed(_ document: Document) {
        watchers[ObjectIdentifier(document)] = nil
        notice.forget(document)
    }

    func activate(_ document: Document?) {
        notice.activate(document)
    }

    func pollNow() {
        poll()
    }

    @objc private func applicationDidBecomeActive() {
        start()
        poll()
    }

    @objc private func applicationWillResignActive() {
        stop()
    }

    private func start() {
        guard timer == nil else { return }
        timer = Timer.scheduledTimer(withTimeInterval: AutoReload.pollInterval, repeats: true) {
            [weak self] _ in
            self?.poll()
        }
    }

    private func stop() {
        timer?.invalidate()
        timer = nil
    }

    private func watch(_ document: Document) {
        let key = ObjectIdentifier(document)
        notice.set(nil, for: document)
        guard let url = document.watchURL else {
            watchers[key] = nil
            return
        }
        watchers[key] = FileWatcher(url: url)
    }

    private func poll() {
        for document in documents() {
            guard let watcher = watchers[ObjectIdentifier(document)] else { continue }
            let isEdited = document.url == nil ? false : document.isEdited
            switch AutoReload.decide(isEdited: isEdited, report: watcher.poll()) {
            case .nothing:
                continue
            case .reload(let source):
                notice.set(nil, for: document)
                applyReload(document, source: source)
                watcher.commitBaseline()
            case .notice(let reason):
                notice.set(reason, for: document)
            }
        }
    }

    private func applyReload(_ document: Document, source: String) {
        document.textView.string = source
        if let storage = document.textView.textStorage {
            SyntaxHighlighting.apply(to: storage, language: document.language)
        }
        document.isEdited = document.url == nil ? !source.isEmpty : false
        document.refreshLabel()
        window.isDocumentEdited = documents().contains { $0.isEdited }
        render(document)
    }
}
