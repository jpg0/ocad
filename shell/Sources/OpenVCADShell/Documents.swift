import AppKit
import OpenVCADKit

final class Document {
    let language: DocumentLanguage
    var url: URL?
    private(set) var scratchURL: URL?
    var isEdited = false
    var mesh: Mesh?
    var held: HeldRender?
    var generation = RenderGeneration()
    var view = ViewState()

    let textView: EditorTextView
    let scrollView: NSScrollView
    let tabItem: NSTabViewItem
    let chat: ChatModel

    var onTitleChange: ((Document) -> Void)?

    private var suggestedName: String?

    init(
        language: DocumentLanguage, source: String, url: URL?, chat: ChatModel,
        suggestedName: String? = nil
    ) {
        self.language = language
        self.url = url
        self.chat = chat
        self.suggestedName = suggestedName

        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.backgroundColor = Darcula.background
        scroll.drawsBackground = true

        let text = EditorTextView()
        text.isRichText = false
        text.allowsUndo = true
        text.isAutomaticQuoteSubstitutionEnabled = false
        text.isAutomaticDashSubstitutionEnabled = false
        text.isAutomaticTextReplacementEnabled = false
        text.isContinuousSpellCheckingEnabled = false
        text.font = SyntaxHighlighting.font
        text.backgroundColor = Darcula.background
        text.drawsBackground = true
        text.insertionPointColor = Darcula.caret
        text.selectedTextAttributes = [.backgroundColor: Darcula.selection]
        text.typingAttributes = SyntaxHighlighting.baseAttributes()
        FindBar.configure(text)
        text.string = source
        if let storage = text.textStorage { SyntaxHighlighting.apply(to: storage, language: language) }
        scroll.documentView = text

        textView = text
        scrollView = scroll
        tabItem = NSTabViewItem(identifier: UUID())
        tabItem.view = scroll
        refreshLabel()
    }

    var name: String { url?.lastPathComponent ?? suggestedName ?? language.defaultName }

    var watchURL: URL? { url ?? scratchURL }

    var title: String { (isEdited ? "• " : "") + name }

    var source: String { textView.string }

    func refreshLabel() {
        tabItem.label = title
        onTitleChange?(self)
    }

    func setURL(_ url: URL?) {
        self.url = url
        if url != nil { cleanupScratch() }
        suggestedName = nil
        refreshLabel()
    }

    func renameScratch(to url: URL) {
        scratchURL = url
        suggestedName = url.lastPathComponent
        refreshLabel()
    }

    func ensureScratchURL() throws -> URL {
        if let scratchURL { return scratchURL }
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("openvcad-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let file = dir.appendingPathComponent(name)
        scratchURL = file
        return file
    }

    func cleanupScratch() {
        guard let scratchURL else { return }
        try? FileManager.default.removeItem(at: scratchURL.deletingLastPathComponent())
        self.scratchURL = nil
    }

    func handle(event: HeldRenderEvent) {
        if event.clearsHeldRender {
            held = nil
        }
    }
}

final class EditorTextView: NSTextView {
    private let documentUndo = UndoManager()
    override var undoManager: UndoManager? { documentUndo }
}

final class BadgeView: NSView {
    private let label = NSTextField(labelWithString: "")
    private var clickable = false

    var onClick: (() -> Void)?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        setup()
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
        setup()
    }

    private func setup() {
        wantsLayer = true
        layer?.cornerRadius = 9
        alphaValue = 0.5
        label.font = .systemFont(ofSize: 11, weight: .bold)
        label.alignment = .center
        label.translatesAutoresizingMaskIntoConstraints = false
        addSubview(label)
        NSLayoutConstraint.activate([
            label.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 10),
            label.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10),
            label.centerYAnchor.constraint(equalTo: centerYAnchor),
            heightAnchor.constraint(equalToConstant: 20),
        ])
    }

    func show(_ language: DocumentLanguage, clickable: Bool) {
        label.stringValue = language.displayName
        switch language {
        case .openvcad:
            layer?.backgroundColor = Badge.openvcad.cgColor
            label.textColor = .white
        case .openscad:
            layer?.backgroundColor = Badge.openscad.cgColor
            label.textColor = .black
        }
        self.clickable = clickable
        window?.invalidateCursorRects(for: self)
    }

    override func mouseDown(with event: NSEvent) {
        if clickable { onClick?() } else { super.mouseDown(with: event) }
    }

    override func resetCursorRects() {
        if clickable { addCursorRect(bounds, cursor: .pointingHand) }
    }
}

enum Badge {
    static let openvcad = NSColor(srgbRed: 0.13, green: 0.45, blue: 0.60, alpha: 1)
    static let openscad = NSColor(srgbRed: 0.95, green: 0.81, blue: 0.19, alpha: 1)
}
