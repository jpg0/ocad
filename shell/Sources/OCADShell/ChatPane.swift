import AppKit
import MarkdownUI
import OCADKit
import SwiftUI
import UniformTypeIdentifiers

struct ChatDocument {
    let name: String
    let url: URL?
    let isEdited: Bool
    let language: DocumentLanguage
}

final class ChatModel: ObservableObject {
    @Published var transcript = ChatTranscript()
    @Published var draft = ""
    @Published var attachments: [ChatImage] = []
    @Published var running = false
    @Published var notice: String?
    @Published var focusRequest = 0
    @Published var documentName = ""
    @Published var languageName = ""
    @Published var needsSave = false
    @Published var selectedHarnessID: String
    @Published var selectedModels: [String: String]
    @Published private(set) var modelsByHarness: [String: [ChatHarnessModel]]

    var document: () -> ChatDocument? = { nil }
    var prepareURL: (() -> URL?)?
    var onSave: (() -> Void)?
    var onRename: ((_ oldURL: URL, _ newURL: URL) -> Void)?
    var onTurnFinished: (() -> Void)?
    var additionalDirectories: () -> [URL] = { [] }
    var onBeforeSend: (() -> Void)?

    let availableHarnesses: [any ChatHarness]
    private let binaries: [String: URL]
    private let mcpConfig: String?
    private let defaults: UserDefaults
    private var sessions: [String: ChatSession] = [:]
    private var boundURL: URL?

    init(
        harnesses: [any ChatHarness] = ChatHarnessRegistry.all,
        binaries: [String: URL],
        mcpConfig: String?,
        initialURL: URL? = nil,
        defaults: UserDefaults = .standard
    ) {
        self.availableHarnesses = harnesses
        self.binaries = binaries
        self.mcpConfig = mcpConfig
        self.defaults = defaults
        self.boundURL = initialURL
        let savedID = defaults.string(forKey: ChatHarnessRegistry.selectedHarnessKey)
        if let savedID, harnesses.contains(where: { $0.id == savedID }) {
            self.selectedHarnessID = savedID
        } else {
            self.selectedHarnessID = harnesses.first?.id ?? ChatHarnessRegistry.defaultHarness.id
        }
        var initialModels: [String: [ChatHarnessModel]] = [:]
        var initialSelectedModels: [String: String] = [:]
        for harness in harnesses {
            initialModels[harness.id] = harness.defaultModels
            if let savedModel = defaults.string(forKey: ChatHarnessRegistry.selectedModelKey(for: harness.id)),
                !savedModel.isEmpty
            {
                initialSelectedModels[harness.id] = savedModel
            }
        }
        self.modelsByHarness = initialModels
        self.selectedModels = initialSelectedModels
        restoreTranscript(in: initialURL?.deletingLastPathComponent())
        discoverModels()
    }

    var selectedHarness: any ChatHarness {
        availableHarnesses.first { $0.id == selectedHarnessID } ?? ChatHarnessRegistry.defaultHarness
    }

    func models(for harnessID: String) -> [ChatHarnessModel] {
        modelsByHarness[harnessID] ?? []
    }

    func selectedModelID(for harnessID: String) -> String? {
        guard let id = selectedModels[harnessID], !id.isEmpty else { return nil }
        return id
    }

    var selectedModelID: String? {
        selectedModelID(for: selectedHarnessID)
    }

    var selectedModelDisplayName: String? {
        guard let id = selectedModelID else { return nil }
        return models(for: selectedHarnessID).first(where: { $0.id == id })?.displayName ?? id
    }

    var harnessButtonTitle: String {
        if let modelName = selectedModelDisplayName {
            return "\(selectedHarness.displayName) · \(modelName)"
        }
        return selectedHarness.displayName
    }

    func selectModel(_ modelID: String?, for harnessID: String) {
        guard !running else { return }
        if let modelID, !modelID.isEmpty {
            selectedModels[harnessID] = modelID
            defaults.set(modelID, forKey: ChatHarnessRegistry.selectedModelKey(for: harnessID))
        } else {
            selectedModels.removeValue(forKey: harnessID)
            defaults.removeObject(forKey: ChatHarnessRegistry.selectedModelKey(for: harnessID))
        }
    }

    private func discoverModels() {
        for harness in availableHarnesses {
            guard harness.listModelsArguments() != nil, let binary = binaries[harness.id] else { continue }
            DispatchQueue.global(qos: .utility).async { [weak self] in
                let discovered = harness.discoverModels(binary: binary)
                guard !discovered.isEmpty else { return }
                DispatchQueue.main.async {
                    self?.modelsByHarness[harness.id] = discovered
                }
            }
        }
    }

    private func session(for harness: any ChatHarness) -> ChatSession? {
        if let existing = sessions[harness.id] {
            return existing
        }
        guard let binary = binaries[harness.id] else { return nil }
        let key = boundURL.map { ChatSession.key(for: $0, harnessID: harness.id) }
        let created = ChatSession(harness: harness, binary: binary, defaults: defaults, key: key)
        sessions[harness.id] = created
        return created
    }

    private var activeSession: ChatSession? {
        session(for: selectedHarness)
    }

    func selectHarness(id: String) {
        guard !running, id != selectedHarnessID, availableHarnesses.contains(where: { $0.id == id }) else { return }
        selectedHarnessID = id
        defaults.set(id, forKey: ChatHarnessRegistry.selectedHarnessKey)
        transcript.clear()
        attachments = []
        restoreTranscript(in: boundURL?.deletingLastPathComponent())
        refresh()
    }

    var canSend: Bool {
        notice == nil && (!draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || !attachments.isEmpty)
    }

    func addAttachments(_ images: [ChatImage]) {
        guard !images.isEmpty else { return }
        attachments.append(contentsOf: images)
    }

    func removeAttachment(id: UUID) {
        attachments.removeAll { $0.id == id }
    }

    func pickImages() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.image]
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.begin { [weak self] response in
            guard response == .OK else { return }
            let images = panel.urls.compactMap(ChatImageEncoder.make(from:))
            DispatchQueue.main.async {
                self?.addAttachments(images)
            }
        }
    }

    func stop() {
        activeSession?.stop()
    }

    func refresh() {
        let doc = document()
        documentName = doc?.name ?? ""
        languageName = doc?.language.displayName ?? ""
        if doc?.url != boundURL {
            boundURL = doc?.url
            for session in sessions.values {
                session.rekey(doc?.url.map { ChatSession.key(for: $0, harnessID: session.harness.id) })
            }
            if transcript.items.isEmpty {
                restoreTranscript(in: doc?.url?.deletingLastPathComponent())
            }
        }
        notice = blockReason()
        needsSave = activeSession != nil && doc != nil && doc?.url != nil && doc?.isEdited == true
    }

    private func restoreTranscript(in directory: URL?) {
        guard let session = activeSession, session.sessionID != nil else { return }
        if let restored = session.loadTranscript(in: directory) {
            transcript = restored
        } else {
            transcript.add(.note("Continuing your previous chat."))
        }
    }

    private func blockReason() -> String? {
        guard activeSession != nil else {
            return selectedHarness.installHint
        }
        guard let document = document() else { return "Open a model to chat about it." }
        if document.url != nil && document.isEdited { return "Save (⌘S) so \(selectedHarness.displayName) sees your changes." }
        return nil
    }

    func sendOrStop() {
        guard let session = activeSession else { return }
        if running {
            session.stop()
            return
        }
        refresh()
        let prompt = draft.trimmingCharacters(in: .whitespacesAndNewlines)
        let images = attachments
        guard notice == nil, !prompt.isEmpty || !images.isEmpty, let document = document(),
            let url = prepareURL?() ?? document.url
        else { return }
        transcript.add(.user(prompt, images: images))
        onBeforeSend?()
        do {
            try session.send(
                prompt, images: images, in: url.deletingLastPathComponent(),
                systemPrompt: ChatPane.systemPrompt(for: url, language: document.language),
                mcpConfig: mcpConfig,
                additionalDirectories: additionalDirectories(),
                model: selectedModelID
            ) { [weak self] event in
                DispatchQueue.main.async { self?.handle(event) }
            }
        } catch {
            transcript.add(.error("Could not start \(selectedHarness.displayName): \(error.localizedDescription)"))
            return
        }
        draft = ""
        attachments = []
        running = true
    }

    private func handle(_ event: ChatEvent) {
        transcript.apply(event)
        if case .toolResult(let id, let output, let isError) = event, !isError,
            let call = transcript.toolCall(id: id), call.name == "rename",
            let (oldURL, newURL) = ChatStream.renamePaths(from: output)
        {
            onRename?(oldURL, newURL)
        }
        if case .finished = event {
            running = false
            onTurnFinished?()
            refresh()
        }
    }

    func migrateSession(to url: URL) {
        boundURL = url
        for session in sessions.values {
            session.migrateKey(to: ChatSession.key(for: url, harnessID: session.harness.id))
        }
    }

    func newChat() {
        activeSession?.reset()
        transcript.clear()
        attachments = []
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
        let kind = language == .openscad ? "an OpenSCAD script" : "an OCAD Model (OCaml Modelling DSL)"
        return """
            You are the assistant inside the OCAD desktop CAD app. The user's open document is \
            \(url.path), \(kind). Make the changes they ask for by editing that file directly; \
            the app reloads it and re-renders the preview as soon as you save. If the open file is \
            named Untitled (e.g. Untitled.ml or Untitled.scad) and you first design a model in it, \
            proactively call the `rename` tool with a short, descriptive filename (keeping the \
            extension) and use the returned path for subsequent edits and checks; also use `rename` \
            whenever the user asks to rename the file. Before writing or restructuring a model, call the \
            `dsl_guide` tool. Check your work \
            with the ocad tools (meshcheck first, then section, view or verify as fits) \
            before saying a change is done. When the user wants to slice or prepare a print, \
            use the orca_* tools (orca_send_model, orca_plate, orca_presets, orca_config, \
            orca_slice, orca_preview, orca_printer) to hand off to the running OrcaSlicer MCP \
            build, leaving the final Print click to the user in OrcaSlicer. You can also inspect \
            other OCAD project files and their associated chats (read-only) using \
            list_projects, read_project_file, read_chat, and search_chats when referencing prior \
            models or techniques, while keeping edits focused on the active document. Keep replies \
            short: the chat pane is narrow.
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

    static let markdownTheme = Theme.gitHub
        .text {
            ForegroundColor(foreground)
            BackgroundColor(nil)
            FontSize(13)
        }
        .code {
            FontFamilyVariant(.monospaced)
            FontSize(.em(0.92))
            ForegroundColor(code)
            BackgroundColor(Color.black.opacity(0.2))
        }
        .link {
            ForegroundColor(accent)
        }
        .heading1 { configuration in
            VStack(alignment: .leading, spacing: 0) {
                configuration.label
                    .relativePadding(.bottom, length: .em(0.25))
                    .relativeLineSpacing(.em(0.125))
                    .markdownMargin(top: 10, bottom: 6)
                    .markdownTextStyle {
                        FontWeight(.semibold)
                        FontSize(.em(1.45))
                    }
                Divider().overlay(stroke)
            }
        }
        .heading2 { configuration in
            VStack(alignment: .leading, spacing: 0) {
                configuration.label
                    .relativePadding(.bottom, length: .em(0.2))
                    .relativeLineSpacing(.em(0.125))
                    .markdownMargin(top: 10, bottom: 6)
                    .markdownTextStyle {
                        FontWeight(.semibold)
                        FontSize(.em(1.25))
                    }
                Divider().overlay(stroke)
            }
        }
        .heading3 { configuration in
            configuration.label
                .relativeLineSpacing(.em(0.125))
                .markdownMargin(top: 8, bottom: 4)
                .markdownTextStyle {
                    FontWeight(.semibold)
                    FontSize(.em(1.12))
                }
        }
        .heading4 { configuration in
            configuration.label
                .relativeLineSpacing(.em(0.125))
                .markdownMargin(top: 8, bottom: 4)
                .markdownTextStyle {
                    FontWeight(.semibold)
                }
        }
        .heading5 { configuration in
            configuration.label
                .relativeLineSpacing(.em(0.125))
                .markdownMargin(top: 6, bottom: 4)
                .markdownTextStyle {
                    FontWeight(.semibold)
                    FontSize(.em(0.92))
                }
        }
        .heading6 { configuration in
            configuration.label
                .relativeLineSpacing(.em(0.125))
                .markdownMargin(top: 6, bottom: 4)
                .markdownTextStyle {
                    FontWeight(.semibold)
                    FontSize(.em(0.88))
                    ForegroundColor(muted)
                }
        }
        .paragraph { configuration in
            configuration.label
                .fixedSize(horizontal: false, vertical: true)
                .relativeLineSpacing(.em(0.2))
                .markdownMargin(top: 0, bottom: 8)
        }
        .blockquote { configuration in
            HStack(spacing: 0) {
                RoundedRectangle(cornerRadius: 2)
                    .fill(stroke)
                    .frame(width: 3)
                configuration.label
                    .markdownTextStyle { ForegroundColor(muted) }
                    .padding(.leading, 10)
            }
            .fixedSize(horizontal: false, vertical: true)
            .markdownMargin(top: 0, bottom: 8)
        }
        .codeBlock { configuration in
            ScrollView(.horizontal, showsIndicators: false) {
                configuration.label
                    .fixedSize(horizontal: false, vertical: true)
                    .relativeLineSpacing(.em(0.2))
                    .markdownTextStyle {
                        FontFamilyVariant(.monospaced)
                        FontSize(.em(0.92))
                        ForegroundColor(code)
                    }
                    .padding(8)
            }
            .textSelection(.enabled)
            .background(RoundedRectangle(cornerRadius: 6).fill(Color.black.opacity(0.25)))
            .markdownMargin(top: 0, bottom: 8)
        }
        .table { configuration in
            configuration.label
                .fixedSize(horizontal: false, vertical: true)
                .markdownTableBorderStyle(.init(color: stroke))
                .markdownTableBackgroundStyle(.alternatingRows(Color.clear, raised))
                .markdownMargin(top: 0, bottom: 8)
        }
        .thematicBreak {
            Divider()
                .overlay(stroke)
                .markdownMargin(top: 10, bottom: 10)
        }
}

struct ChatView: View {
    @ObservedObject var model: ChatModel
    @FocusState private var inputFocused: Bool
    @State private var isDropTargeted = false
    @State private var pasteMonitor: Any?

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
        .overlay(
            RoundedRectangle(cornerRadius: 8)
                .stroke(ChatStyle.accent, lineWidth: 2)
                .padding(4)
                .opacity(isDropTargeted ? 0.8 : 0)
        )
        .onDrop(of: [.image, .fileURL], isTargeted: $isDropTargeted) { providers in
            ChatImageEncoder.fromDrop(providers) { images in
                model.addAttachments(images)
            }
        }
        .onChange(of: model.focusRequest) { _ in inputFocused = true }
        .onAppear { installPasteMonitor() }
        .onDisappear { removePasteMonitor() }
    }

    private func installPasteMonitor() {
        guard pasteMonitor == nil else { return }
        pasteMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { event in
            guard inputFocused,
                event.modifierFlags.intersection(.deviceIndependentFlagsMask) == .command,
                event.charactersIgnoringModifiers?.lowercased() == "v"
            else { return event }
            let images = ChatImageEncoder.fromPasteboard()
            guard !images.isEmpty else { return event }
            model.addAttachments(images)
            return nil
        }
    }

    private func removePasteMonitor() {
        if let monitor = pasteMonitor {
            NSEvent.removeMonitor(monitor)
            pasteMonitor = nil
        }
    }

    private var header: some View {
        HStack(spacing: 6) {
            Text(model.documentName.isEmpty ? model.selectedHarness.displayName : model.documentName)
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
            Menu {
                ForEach(model.availableHarnesses, id: \.id) { harness in
                    Button {
                        model.selectHarness(id: harness.id)
                    } label: {
                        if harness.id == model.selectedHarnessID {
                            Label(harness.displayName, systemImage: "checkmark")
                        } else {
                            Text(harness.displayName)
                        }
                    }
                }
                Divider()
                Menu {
                    Button {
                        model.selectModel(nil, for: model.selectedHarnessID)
                    } label: {
                        if model.selectedModelID == nil {
                            Label("Default", systemImage: "checkmark")
                        } else {
                            Text("Default")
                        }
                    }
                    let models = model.models(for: model.selectedHarnessID)
                    if !models.isEmpty {
                        Divider()
                        ForEach(models) { item in
                            Button {
                                model.selectModel(item.id, for: model.selectedHarnessID)
                            } label: {
                                if model.selectedModelID == item.id {
                                    Label(item.displayName, systemImage: "checkmark")
                                } else {
                                    Text(item.displayName)
                                }
                            }
                        }
                    }
                } label: {
                    if let name = model.selectedModelDisplayName {
                        Text("Model: \(name)")
                    } else {
                        Text("Model")
                    }
                }
            } label: {
                HStack(spacing: 3) {
                    Text(model.harnessButtonTitle)
                    Image(systemName: "chevron.up.chevron.down")
                        .font(.system(size: 9))
                }
            }
            .menuStyle(.borderlessButton)
            .fixedSize()
            .controlSize(.small)
            .disabled(model.running)
            .help("Switch chat harness")
            .accessibilityLabel("Chat harness")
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
        VStack(alignment: .leading, spacing: 8) {
            if !model.attachments.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(model.attachments) { image in
                            ZStack(alignment: .topTrailing) {
                                ChatThumbnailView(image: image, size: 52)
                                Button {
                                    model.removeAttachment(id: image.id)
                                } label: {
                                    Image(systemName: "xmark.circle.fill")
                                        .font(.system(size: 14))
                                        .foregroundColor(ChatStyle.foreground)
                                        .background(Circle().fill(ChatStyle.background))
                                }
                                .buttonStyle(.borderless)
                                .offset(x: 4, y: -4)
                                .accessibilityLabel("Remove image")
                            }
                            .padding(.top, 4)
                            .padding(.trailing, 4)
                        }
                    }
                }
            }
            HStack(alignment: .bottom, spacing: 8) {
                Button(action: model.pickImages) {
                    Image(systemName: "plus.circle.fill")
                        .font(.system(size: 20))
                }
                .buttonStyle(.borderless)
                .foregroundColor(model.notice == nil ? ChatStyle.muted : ChatStyle.muted.opacity(0.4))
                .disabled(model.notice != nil)
                .help("Attach image")
                .accessibilityLabel("Attach image")
                TextField("Ask \(model.selectedHarness.displayName) to change this model…", text: $model.draft, axis: .vertical)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13))
                    .lineLimit(1...8)
                    .focused($inputFocused)
                    .onSubmit { model.sendOrStop() }
                    .accessibilityLabel("Message to \(model.selectedHarness.displayName)")
                Button(action: model.sendOrStop) {
                    Image(systemName: model.running ? "stop.circle.fill" : "arrow.up.circle.fill")
                        .font(.system(size: 20))
                }
                .buttonStyle(.borderless)
                .foregroundColor(model.running ? ChatStyle.error : (model.canSend ? ChatStyle.accent : ChatStyle.muted))
                .disabled(!model.running && !model.canSend)
                .help(model.running ? "Stop \(model.selectedHarness.displayName)" : "Send (Return). Option-Return adds a line.")
                .accessibilityLabel(model.running ? "Stop" : "Send")
            }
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
        case .user(let text, let images):
            VStack(alignment: .trailing, spacing: 6) {
                if !images.isEmpty {
                    HStack(spacing: 6) {
                        ForEach(images) { image in
                            ChatThumbnailView(image: image, size: 88)
                        }
                    }
                }
                if !text.isEmpty {
                    Text(text)
                        .font(.system(size: 13))
                        .foregroundColor(ChatStyle.foreground)
                        .textSelection(.enabled)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 7)
                        .background(RoundedRectangle(cornerRadius: 8).fill(ChatStyle.accent.opacity(0.14)))
                }
            }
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

    var body: some View {
        Markdown(text)
            .markdownTheme(ChatStyle.markdownTheme)
            .textSelection(.enabled)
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

private struct ChatThumbnailView: View {
    let image: ChatImage
    let size: CGFloat

    var body: some View {
        Group {
            if let nsImage = NSImage(data: image.data) {
                Image(nsImage: nsImage)
                    .resizable()
                    .scaledToFill()
            } else {
                Image(systemName: "photo")
                    .foregroundColor(ChatStyle.muted)
            }
        }
        .frame(width: size, height: size)
        .clipShape(RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).stroke(ChatStyle.stroke))
    }
}

private enum ChatImageEncoder {
    static let maxBytes = 3_500_000
    static let maxDimension: CGFloat = 2048

    static func make(from url: URL) -> ChatImage? {
        guard let data = try? Data(contentsOf: url) else { return nil }
        if let mediaType = supportedMediaType(for: UTType(filenameExtension: url.pathExtension)),
            data.count <= maxBytes
        {
            return ChatImage(data: data, mediaType: mediaType)
        }
        guard let image = NSImage(data: data) else { return nil }
        return make(from: image)
    }

    static func make(from image: NSImage) -> ChatImage? {
        let scaled = downscaled(image)
        guard let tiff = scaled.tiffRepresentation,
            let rep = NSBitmapImageRep(data: tiff)
        else { return nil }
        if let png = rep.representation(using: .png, properties: [:]), png.count <= maxBytes {
            return ChatImage(data: png, mediaType: "image/png")
        }
        for quality in [0.85, 0.7, 0.5] {
            if let jpeg = rep.representation(using: .jpeg, properties: [.compressionFactor: quality]),
                jpeg.count <= maxBytes
            {
                return ChatImage(data: jpeg, mediaType: "image/jpeg")
            }
        }
        return nil
    }

    static func fromPasteboard(_ pasteboard: NSPasteboard = .general) -> [ChatImage] {
        if let urls = pasteboard.readObjects(
            forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]
        {
            let imageURLs = urls.filter {
                UTType(filenameExtension: $0.pathExtension)?.conforms(to: .image) == true
            }
            if !imageURLs.isEmpty {
                return imageURLs.compactMap(make(from:))
            }
        }
        if let images = pasteboard.readObjects(forClasses: [NSImage.self]) as? [NSImage] {
            return images.compactMap(make(from:))
        }
        return []
    }

    static func fromDrop(_ providers: [NSItemProvider], completion: @escaping ([ChatImage]) -> Void) -> Bool {
        let supported = providers.filter {
            $0.hasItemConformingToTypeIdentifier(UTType.image.identifier)
                || $0.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier)
        }
        guard !supported.isEmpty else { return false }
        let group = DispatchGroup()
        let lock = NSLock()
        var collected: [ChatImage] = []

        func append(_ image: ChatImage?) {
            guard let image else { return }
            lock.lock()
            collected.append(image)
            lock.unlock()
        }

        for provider in supported {
            if provider.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                group.enter()
                provider.loadItem(forTypeIdentifier: UTType.fileURL.identifier) { item, _ in
                    defer { group.leave() }
                    let url: URL?
                    if let data = item as? Data {
                        url = URL(dataRepresentation: data, relativeTo: nil)
                    } else {
                        url = item as? URL
                    }
                    if let url { append(make(from: url)) }
                }
            } else if provider.hasItemConformingToTypeIdentifier(UTType.image.identifier) {
                group.enter()
                provider.loadDataRepresentation(forTypeIdentifier: UTType.image.identifier) { data, _ in
                    defer { group.leave() }
                    if let data, let image = NSImage(data: data) {
                        append(make(from: image))
                    }
                }
            }
        }

        group.notify(queue: .main) {
            completion(collected)
        }
        return true
    }

    private static func supportedMediaType(for type: UTType?) -> String? {
        guard let type else { return nil }
        if type.conforms(to: .png) { return "image/png" }
        if type.conforms(to: .jpeg) { return "image/jpeg" }
        if type.conforms(to: .gif) { return "image/gif" }
        if type.conforms(to: .webP) { return "image/webp" }
        return nil
    }

    private static func downscaled(_ image: NSImage) -> NSImage {
        let size = image.size
        let longest = max(size.width, size.height)
        guard longest > maxDimension, longest > 0 else { return image }
        let scale = maxDimension / longest
        let targetSize = NSSize(width: floor(size.width * scale), height: floor(size.height * scale))
        let result = NSImage(size: targetSize)
        result.lockFocus()
        image.draw(in: NSRect(origin: .zero, size: targetSize))
        result.unlockFocus()
        return result
    }
}
