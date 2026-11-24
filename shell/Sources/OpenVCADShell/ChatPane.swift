import AppKit
import OpenVCADKit
import SwiftUI

struct ChatDocument {
    let name: String
    let url: URL?
    let isEdited: Bool
    let language: DocumentLanguage
}

final class ChatModel: ObservableObject {
    @Published var transcript = ChatTranscript()
    @Published var draft = ""
    @Published var running = false
    @Published var notice: String?
    @Published var focusRequest = 0
    @Published var documentName = ""
    @Published var languageName = ""
    @Published var needsSave = false

    var document: () -> ChatDocument? = { nil }
    var prepareURL: (() -> URL?)?
    var onSave: (() -> Void)?
    var onTurnFinished: (() -> Void)?

    private let session: ClaudeSession?
    private let mcpConfig: String?
    private var boundURL: URL?

    init(session: ClaudeSession?, mcpConfig: String?, initialURL: URL? = nil) {
        self.session = session
        self.mcpConfig = mcpConfig
        self.boundURL = initialURL
        if session?.sessionID != nil { transcript.add(.note("Continuing your previous chat.")) }
    }

    var canSend: Bool { notice == nil && !draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty }

    func stop() {
        session?.stop()
    }

    func refresh() {
        let doc = document()
        documentName = doc?.name ?? ""
        languageName = doc?.language.displayName ?? ""
        if doc?.url != boundURL {
            boundURL = doc?.url
            session?.rekey(doc?.url.map(ClaudeSession.key(for:)))
            if transcript.items.isEmpty && session?.sessionID != nil {
                transcript.add(.note("Continuing your previous chat."))
            }
        }
        notice = blockReason()
        needsSave = session != nil && doc != nil && doc?.url != nil && doc?.isEdited == true
    }

    private func blockReason() -> String? {
        guard session != nil else {
            return "Claude Code isn't installed. Install it from claude.com/code, run `claude` once to sign in, then reopen OpenVCAD."
        }
        guard let document = document() else { return "Open a model to chat about it." }
        if document.url != nil && document.isEdited { return "Save (⌘S) so Claude sees your changes." }
        return nil
    }

    func sendOrStop() {
        guard let session else { return }
        if running {
            session.stop()
            return
        }
        refresh()
        let prompt = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        guard notice == nil, !prompt.isEmpty, let document = document(),
            let url = prepareURL?() ?? document.url
        else { return }
        transcript.add(.user(prompt))
        do {
            try session.send(
                prompt, in: url.deletingLastPathComponent(),
                systemPrompt: ChatPane.systemPrompt(for: url, language: document.language),
                mcpConfig: mcpConfig
            ) { [weak self] event in
                DispatchQueue.main.async { self?.handle(event) }
            }
        } catch {
            transcript.add(.error("Could not start Claude: \(error.localizedDescription)"))
            return
        }
        draft = ""
        running = true
    }

    private func handle(_ event: ChatEvent) {
        transcript.apply(event)
        if case .finished = event {
            running = false
            onTurnFinished?()
            refresh()
        }
    }

    func newChat() {
        session?.reset()
        transcript.clear()
        refresh()
    }
}

private final class ChatPaneHost: ObservableObject {
    @Published var active: ChatModel?
}

private struct ChatHostView: View {
    @ObservedObject var host: ChatPaneHost

    var body: some View {
        if let model = host.active {
            ChatView(model: model)
        } else {
            ChatStyle.background
        }
    }
}

final class ChatPane: NSView {
    static let toggleTitle = "Show Chat"
    static let toggleKeyEquivalent = "c"

    private let host = ChatPaneHost()

    init() {
        super.init(frame: .zero)
        let hostingView = NSHostingView(rootView: ChatHostView(host: host))
        hostingView.translatesAutoresizingMaskIntoConstraints = false
        addSubview(hostingView)
        NSLayoutConstraint.activate([
            hostingView.topAnchor.constraint(equalTo: topAnchor),
            hostingView.leadingAnchor.constraint(equalTo: leadingAnchor),
            hostingView.trailingAnchor.constraint(equalTo: trailingAnchor),
            hostingView.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
    }

    required init?(coder: NSCoder) { fatalError("ChatPane is built in code") }

    func show(_ model: ChatModel?) {
        host.active = model
        model?.refresh()
    }

    func focusInput() {
        host.active?.focusRequest += 1
    }

    func refresh() {
        host.active?.refresh()
    }

    static func systemPrompt(for url: URL, language: DocumentLanguage) -> String {
        let kind = language == .openscad ? "an OpenSCAD script" : "an OpenVCAD Model (OCaml Modelling DSL)"
        return """
            You are the assistant inside the OpenVCAD desktop CAD app. The user's open document is \
            \(url.path), \(kind). Make the changes they ask for by editing that file directly; \
            the app reloads it and re-renders the preview as soon as you save. Check your work \
            with the openvcad tools (meshcheck first, then section, view or verify as fits) \
            before saying a change is done. When the user wants to slice or prepare a print, \
            use the orca_* tools (orca_send_model, orca_plate, orca_presets, orca_config, \
            orca_slice, orca_preview, orca_printer) to hand off to the running OrcaSlicer MCP \
            build, leaving the final Print click to the user in OrcaSlicer. Keep replies short: \
            the chat pane is narrow.
            """
    }
}

private enum ChatStyle {
    static let background = Color(nsColor: Darcula.background)
    static let foreground = Color(nsColor: Darcula.foreground)
    static let code = Color(nsColor: Darcula.string)
    static let muted = Color(nsColor: Darcula.comment)
    static let error = Color(nsColor: Darcula.keyword)
    static let accent = Color(nsColor: Darcula.function)
    static let raised = Color.white.opacity(0.05)
    static let stroke = Color.white.opacity(0.12)
    static let mono = Font.system(size: 12, design: .monospaced)
}

struct ChatView: View {
    @ObservedObject var model: ChatModel
    @FocusState private var inputFocused: Bool

    var body: some View {
        VStack(spacing: 0) {
            header
            Divider()
            transcript
            if let notice = model.notice {
                HStack(spacing: 8) {
                    Text(notice)
                        .font(.system(size: 11, weight: .medium))
                        .foregroundColor(Color(nsColor: ReloadNotice.background))
                        .frame(maxWidth: .infinity, alignment: .leading)
                    if model.needsSave {
                        Button("Save") { model.onSave?() }
                            .buttonStyle(.borderless)
                            .controlSize(.small)
                            .foregroundColor(ChatStyle.accent)
                    }
                }
                .padding(.horizontal, 12)
                .padding(.top, 6)
            }
            input
        }
        .background(ChatStyle.background)
        .onChange(of: model.focusRequest) { _ in inputFocused = true }
    }

    private var header: some View {
        HStack(spacing: 6) {
            Text(model.documentName.isEmpty ? "Claude" : model.documentName)
                .font(.system(size: 12, weight: .semibold))
                .foregroundColor(ChatStyle.foreground)
                .lineLimit(1)
                .truncationMode(.middle)
            if !model.languageName.isEmpty {
                Text(model.languageName)
                    .font(.system(size: 11))
                    .foregroundColor(ChatStyle.muted)
            }
            Spacer()
            Button("New Chat") { model.newChat() }
                .buttonStyle(.borderless)
                .controlSize(.small)
                .help("Forget this conversation and start a fresh one")
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 7)
    }

    private var transcript: some View {
        ScrollViewReader { proxy in
            ScrollView {
                VStack(alignment: .leading, spacing: 10) {
                    ForEach(model.transcript.items) { item in
                        ChatItemView(item: item).id(item.id)
                    }
                    if model.running {
                        HStack(spacing: 6) {
                            ProgressView().controlSize(.small)
                            Text("Working…").font(.system(size: 11)).foregroundColor(ChatStyle.muted)
                        }
                        .id(-1)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(12)
            }
            .onChange(of: model.transcript.items) { items in
                withAnimation(.easeOut(duration: 0.15)) { proxy.scrollTo(items.last?.id, anchor: .bottom) }
            }
            .onChange(of: model.running) { running in
                if running { proxy.scrollTo(-1, anchor: .bottom) }
            }
        }
    }

    private var input: some View {
        HStack(alignment: .bottom, spacing: 8) {
            TextField("Ask Claude to change this model…", text: $model.draft, axis: .vertical)
                .textFieldStyle(.plain)
                .font(.system(size: 13))
                .lineLimit(1...8)
                .focused($inputFocused)
                .onSubmit { model.sendOrStop() }
                .accessibilityLabel("Message to Claude")
            Button(action: model.sendOrStop) {
                Image(systemName: model.running ? "stop.circle.fill" : "arrow.up.circle.fill")
                    .font(.system(size: 20))
            }
            .buttonStyle(.borderless)
            .foregroundColor(model.running ? ChatStyle.error : (model.canSend ? ChatStyle.accent : ChatStyle.muted))
            .disabled(!model.running && !model.canSend)
            .help(model.running ? "Stop Claude" : "Send (Return). Option-Return adds a line.")
            .accessibilityLabel(model.running ? "Stop" : "Send")
        }
        .padding(.horizontal, 10)
        .padding(.vertical, 8)
        .background(RoundedRectangle(cornerRadius: 10).fill(ChatStyle.raised))
        .overlay(RoundedRectangle(cornerRadius: 10).stroke(inputFocused ? ChatStyle.accent.opacity(0.6) : ChatStyle.stroke))
        .padding(10)
    }
}

private struct ChatItemView: View {
    let item: ChatItem

    var body: some View {
        switch item.kind {
        case .user(let text):
            Text(text)
                .font(.system(size: 13))
                .foregroundColor(ChatStyle.foreground)
                .textSelection(.enabled)
                .padding(.horizontal, 10)
                .padding(.vertical, 7)
                .background(RoundedRectangle(cornerRadius: 8).fill(ChatStyle.accent.opacity(0.14)))
                .frame(maxWidth: .infinity, alignment: .trailing)
        case .assistant(let text):
            MarkdownView(text: text)
        case .tool(let call):
            ToolCallView(call: call)
        case .note(let text):
            Text(text).font(.system(size: 11)).foregroundColor(ChatStyle.muted)
        case .error(let text):
            Label(text, systemImage: "exclamationmark.triangle.fill")
                .font(.system(size: 12))
                .foregroundColor(ChatStyle.error)
                .textSelection(.enabled)
        }
    }
}

private struct MarkdownView: View {
    let text: String

    private enum Block: Identifiable {
        case prose(Int, AttributedString)
        case code(Int, String)
        var id: Int {
            switch self {
            case .prose(let id, _), .code(let id, _): return id
            }
        }
    }

    private var blocks: [Block] {
        var blocks: [Block] = []
        var prose = AttributedString()
        func flush() {
            while let last = prose.characters.last, last.isNewline {
                prose.characters.removeLast()
            }
            if !String(prose.characters).trimmingCharacters(in: .whitespaces).isEmpty {
                blocks.append(.prose(blocks.count, prose))
            }
            prose = AttributedString()
        }
        for span in ChatMarkdown.spans(text) {
            if span.style.contains(.codeBlock) {
                flush()
                blocks.append(.code(blocks.count, span.text.trimmingCharacters(in: .newlines)))
                continue
            }
            var run = AttributedString(span.text)
            var font = span.style.contains(.code) ? ChatStyle.mono : Font.system(size: 13)
            if span.style.contains(.bold) { font = font.bold() }
            if span.style.contains(.italic) { font = font.italic() }
            run.font = font
            run.foregroundColor = span.style.contains(.code) ? ChatStyle.code : ChatStyle.foreground
            if span.style.contains(.strikethrough) { run.strikethroughStyle = .single }
            if let link = span.link {
                run.link = link
                run.foregroundColor = ChatStyle.accent
                run.underlineStyle = .single
            }
            prose += run
        }
        flush()
        return blocks
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            ForEach(blocks) { block in
                switch block {
                case .prose(_, let text):
                    Text(text).textSelection(.enabled).fixedSize(horizontal: false, vertical: true)
                case .code(_, let code):
                    ScrollView(.horizontal, showsIndicators: false) {
                        Text(code).font(ChatStyle.mono).foregroundColor(ChatStyle.code).textSelection(.enabled)
                            .padding(8)
                    }
                    .background(RoundedRectangle(cornerRadius: 6).fill(Color.black.opacity(0.25)))
                }
            }
        }
    }
}

private struct ToolCallView: View {
    static let outputLimit = 4000

    let call: ToolCall
    @State private var expanded = false

    var body: some View {
        DisclosureGroup(isExpanded: $expanded) {
            VStack(alignment: .leading, spacing: 6) {
                if !["", "{}", "{\n\n}"].contains(call.input) {
                    section("Input", call.input)
                }
                if let output = call.output {
                    section(call.isError ? "Error" : "Result", Self.clipped(output))
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .padding(.top, 4)
        } label: {
            HStack(spacing: 6) {
                status
                Text(call.name).font(.system(size: 12, weight: .semibold)).foregroundColor(ChatStyle.foreground)
                if let detail = call.detail {
                    Text(detail).font(ChatStyle.mono).foregroundColor(ChatStyle.muted)
                        .lineLimit(1).truncationMode(.middle)
                }
            }
            .contentShape(Rectangle())
            .onTapGesture { withAnimation(.easeOut(duration: 0.12)) { expanded.toggle() } }
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .background(RoundedRectangle(cornerRadius: 6).fill(ChatStyle.raised))
    }

    @ViewBuilder private var status: some View {
        if call.output == nil {
            ProgressView().controlSize(.mini)
        } else if call.isError {
            Image(systemName: "xmark.circle.fill").foregroundColor(ChatStyle.error).font(.system(size: 11))
        } else {
            Image(systemName: "checkmark.circle.fill").foregroundColor(ChatStyle.code).font(.system(size: 11))
        }
    }

    private func section(_ title: String, _ body: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(title).font(.system(size: 10, weight: .semibold)).foregroundColor(ChatStyle.muted)
            Text(body).font(.system(size: 11, design: .monospaced)).foregroundColor(ChatStyle.foreground)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
        }
    }

    private static func clipped(_ text: String) -> String {
        guard text.count > outputLimit else { return text }
        return String(text.prefix(outputLimit)) + "\n… \(text.count - outputLimit) more characters"
    }
}
