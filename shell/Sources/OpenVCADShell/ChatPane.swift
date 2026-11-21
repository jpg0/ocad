import AppKit
import OpenVCADKit

struct ChatDocument {
    let url: URL?
    let isEdited: Bool
    let language: DocumentLanguage
}

final class ChatPane: NSView, NSTextViewDelegate {
    static let toggleTitle = "Show Chat"
    static let toggleKeyEquivalent = "c"
    static let font = NSFont.monospacedSystemFont(ofSize: 12, weight: .regular)
    static let inputMaxLines: CGFloat = 8

    var document: () -> ChatDocument? = { nil }

    private let session: ClaudeSession?
    private let mcpConfig: String?
    private let transcriptScroll = NSTextView.scrollableTextView()
    private var transcript: NSTextView { transcriptScroll.documentView as! NSTextView }
    private let notice = NSTextField(wrappingLabelWithString: "")
    private let inputScroll = NSTextView.scrollableTextView()
    private var input: NSTextView { inputScroll.documentView as! NSTextView }
    private let placeholder = NSTextField(labelWithString: "Ask Claude to change this model…")
    private var inputHeight: NSLayoutConstraint!
    private let sendButton = NSButton(title: "Send", target: nil, action: nil)
    private var running = false

    init(session: ClaudeSession?, mcpConfig: String?) {
        self.session = session
        self.mcpConfig = mcpConfig
        super.init(frame: .zero)
        setup()
    }

    required init?(coder: NSCoder) { fatalError("ChatPane is built in code") }

    private func setup() {
        wantsLayer = true
        layer?.backgroundColor = Darcula.background.cgColor

        let title = NSTextField(labelWithString: "Claude")
        title.font = .systemFont(ofSize: 12, weight: .semibold)
        title.textColor = .secondaryLabelColor
        let newChat = NSButton(title: "New Chat", target: self, action: #selector(newChat))
        newChat.bezelStyle = .recessed
        newChat.controlSize = .small
        newChat.toolTip = "Forget this conversation and start a fresh one"
        let header = NSStackView(views: [title, NSView(), newChat])
        header.edgeInsets = NSEdgeInsets(top: 6, left: 10, bottom: 6, right: 10)

        let scroll = transcriptScroll
        scroll.drawsBackground = true
        scroll.backgroundColor = Darcula.background
        transcript.isEditable = false
        transcript.isRichText = true
        transcript.drawsBackground = true
        transcript.backgroundColor = Darcula.background
        transcript.textContainerInset = NSSize(width: 8, height: 6)
        transcript.setAccessibilityLabel("Chat transcript")

        notice.font = .systemFont(ofSize: 11, weight: .medium)
        notice.textColor = ReloadNotice.background
        notice.isHidden = true

        input.isRichText = false
        input.allowsUndo = true
        input.font = Self.font
        input.textColor = Darcula.foreground
        input.insertionPointColor = Darcula.caret
        input.backgroundColor = Darcula.selection.withAlphaComponent(0.25)
        input.drawsBackground = true
        input.isAutomaticQuoteSubstitutionEnabled = false
        input.isAutomaticDashSubstitutionEnabled = false
        input.textContainerInset = NSSize(width: 4, height: 4)
        input.delegate = self
        input.setAccessibilityLabel("Message to Claude")
        inputScroll.drawsBackground = false
        inputScroll.borderType = .bezelBorder
        inputScroll.hasVerticalScroller = false
        inputScroll.translatesAutoresizingMaskIntoConstraints = false
        inputHeight = inputScroll.heightAnchor.constraint(equalToConstant: Self.inputHeight(lines: 1))
        inputHeight.isActive = true
        placeholder.font = Self.font
        placeholder.textColor = .placeholderTextColor
        placeholder.translatesAutoresizingMaskIntoConstraints = false
        inputScroll.addSubview(placeholder)
        NSLayoutConstraint.activate([
            placeholder.leadingAnchor.constraint(equalTo: inputScroll.leadingAnchor, constant: 10),
            placeholder.topAnchor.constraint(equalTo: inputScroll.topAnchor, constant: 5),
        ])
        sendButton.target = self
        sendButton.action = #selector(sendOrStop)
        sendButton.keyEquivalent = ""
        let inputRow = NSStackView(views: [inputScroll, sendButton])
        inputRow.alignment = .bottom
        inputRow.edgeInsets = NSEdgeInsets(top: 6, left: 10, bottom: 8, right: 10)

        let stack = NSStackView(views: [header, scroll, notice, inputRow])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 0
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        for view in [header, scroll, inputRow] {
            view.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        }
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: topAnchor),
            stack.leadingAnchor.constraint(equalTo: leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: trailingAnchor),
            stack.bottomAnchor.constraint(equalTo: bottomAnchor),
            notice.leadingAnchor.constraint(equalTo: stack.leadingAnchor, constant: 10),
            notice.trailingAnchor.constraint(equalTo: stack.trailingAnchor, constant: -10),
        ])

        if session?.sessionID != nil { append("Continuing your previous chat.\n", color: Darcula.comment) }
        refresh()
    }

    func focusInput() {
        window?.makeFirstResponder(input)
    }

    func refresh() {
        let reason = blockReason()
        notice.stringValue = reason ?? ""
        notice.isHidden = reason == nil
        sendButton.title = running ? "Stop" : "Send"
        sendButton.isEnabled = running || reason == nil
    }

    private func blockReason() -> String? {
        guard session != nil else {
            return "Claude Code isn't installed. Install it from claude.com/code, run `claude` once to sign in, then reopen OpenVCAD."
        }
        guard let document = document() else { return "Open a model to chat about it." }
        guard document.url != nil else { return "Save this model (⌘S) so Claude can read it." }
        if document.isEdited { return "Save (⌘S) so Claude sees your changes." }
        return nil
    }

    private static func inputHeight(lines: CGFloat) -> CGFloat {
        let lineHeight = NSLayoutManager().defaultLineHeight(for: font)
        return ceil(lineHeight * lines) + 10
    }

    func textDidChange(_ notification: Notification) {
        resizeInput()
    }

    func textView(_ textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        guard selector == #selector(NSResponder.insertNewline(_:)) else { return false }
        let flags = NSApp.currentEvent?.modifierFlags ?? []
        if flags.contains(.shift) || flags.contains(.option) {
            textView.insertNewlineIgnoringFieldEditor(nil)
        } else if !running {
            sendOrStop()
        }
        return true
    }

    private func resizeInput() {
        placeholder.isHidden = !input.string.isEmpty
        guard let container = input.textContainer, let layout = input.layoutManager else { return }
        layout.ensureLayout(for: container)
        let needed = layout.usedRect(for: container).height + 10
        let limit = Self.inputHeight(lines: Self.inputMaxLines)
        inputHeight.constant = min(max(needed, Self.inputHeight(lines: 1)), limit)
        inputScroll.hasVerticalScroller = needed > limit
        input.scrollRangeToVisible(input.selectedRange())
    }

    @objc private func sendOrStop() {
        guard let session else { return }
        if running {
            session.stop()
            return
        }
        refresh()
        let prompt = input.string.trimmingCharacters(in: .whitespacesAndNewlines)
        guard blockReason() == nil, !prompt.isEmpty, let document = document(), let url = document.url
        else { return }
        append("\n› " + prompt + "\n", color: Darcula.function)
        do {
            try session.send(
                prompt, in: url.deletingLastPathComponent(),
                systemPrompt: Self.systemPrompt(for: url, language: document.language),
                mcpConfig: mcpConfig
            ) { [weak self] event in
                DispatchQueue.main.async { self?.handle(event) }
            }
        } catch {
            append("Could not start Claude: \(error.localizedDescription)\n", color: Darcula.keyword)
            return
        }
        input.string = ""
        resizeInput()
        running = true
        refresh()
    }

    private func handle(_ event: ChatEvent) {
        switch event {
        case .session:
            break
        case .text(let text):
            appendMarkdown(text + "\n")
        case .tool(let name, let detail):
            append("· " + name + (detail.map { " " + $0 } ?? "") + "\n", color: Darcula.comment)
        case .finished(let error):
            if let error { append("✕ " + error + "\n", color: Darcula.keyword) }
            running = false
            refresh()
        }
    }

    @objc private func newChat() {
        session?.reset()
        transcript.string = ""
        refresh()
    }

    private func appendMarkdown(_ text: String) {
        let styled = NSMutableAttributedString()
        for span in ChatMarkdown.spans(text) {
            var attributes: [NSAttributedString.Key: Any] = [
                .font: Self.font(for: span.style), .foregroundColor: Darcula.foreground,
            ]
            if span.style.contains(.code) { attributes[.foregroundColor] = Darcula.string }
            if span.style.contains(.strikethrough) {
                attributes[.strikethroughStyle] = NSUnderlineStyle.single.rawValue
            }
            if let link = span.link { attributes[.link] = link }
            styled.append(NSAttributedString(string: span.text, attributes: attributes))
        }
        transcript.textStorage?.append(styled)
        transcript.scrollToEndOfDocument(nil)
    }

    private static func font(for style: ChatSpan.Style) -> NSFont {
        let base = NSFont.monospacedSystemFont(
            ofSize: font.pointSize, weight: style.contains(.bold) ? .bold : .regular)
        guard style.contains(.italic) else { return base }
        return NSFontManager.shared.convert(base, toHaveTrait: .italicFontMask)
    }

    private func append(_ text: String, color: NSColor) {
        let attributed = NSAttributedString(
            string: text, attributes: [.font: Self.font, .foregroundColor: color])
        transcript.textStorage?.append(attributed)
        transcript.scrollToEndOfDocument(nil)
    }

    static func systemPrompt(for url: URL, language: DocumentLanguage) -> String {
        let kind = language == .openscad ? "an OpenSCAD script" : "an OpenVCAD Model (OCaml Modelling DSL)"
        return """
            You are the assistant inside the OpenVCAD desktop CAD app. The user's open document is \
            \(url.path), \(kind). Make the changes they ask for by editing that file directly; \
            the app reloads it and re-renders the preview as soon as you save. Check your work \
            with the openvcad tools (meshcheck first, then section, view or verify as fits) \
            before saying a change is done. Keep replies short: the chat pane is narrow.
            """
    }
}
