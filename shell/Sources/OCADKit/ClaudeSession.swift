import Foundation

public enum ChatEvent: Equatable {
    case session(String)
    case text(String)
    case tool(id: String, name: String, detail: String?, input: String)
    case toolResult(id: String, output: String, isError: Bool)
    case finished(error: String?)
}

public enum ChatStream {
    public static func events(fromLine line: String) -> [ChatEvent] {
        guard let data = line.data(using: .utf8),
            let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { return [] }
        return events(fromObject: object)
    }

    static func events(fromObject object: [String: Any]) -> [ChatEvent] {
        guard let type = object["type"] as? String else { return [] }
        let content = (object["message"] as? [String: Any])?["content"] as? [[String: Any]] ?? []
        switch type {
        case "system":
            guard object["subtype"] as? String == "init", let id = object["session_id"] as? String
            else { return [] }
            return [.session(id)]
        case "assistant":
            return content.compactMap(event(fromBlock:))
        case "user":
            return content.compactMap(result(fromBlock:))
        case "result":
            let failed = (object["is_error"] as? Bool ?? false) || object["subtype"] as? String != "success"
            let reason = object["result"] as? String ?? object["subtype"] as? String ?? "failed"
            return [.finished(error: failed ? reason : nil)]
        default:
            return []
        }
    }

    private static func event(fromBlock block: [String: Any]) -> ChatEvent? {
        switch block["type"] as? String {
        case "text":
            guard let text = block["text"] as? String, !text.isEmpty else { return nil }
            return .text(text)
        case "tool_use":
            guard let id = block["id"] as? String, let name = block["name"] as? String else { return nil }
            let input = block["input"] as? [String: Any] ?? [:]
            return .tool(id: id, name: toolTitle(name), detail: detail(of: input), input: pretty(input))
        default:
            return nil
        }
    }

    static func result(fromBlock block: [String: Any]) -> ChatEvent? {
        guard block["type"] as? String == "tool_result", let id = block["tool_use_id"] as? String
        else { return nil }
        let output: String
        switch block["content"] {
        case let text as String:
            output = text
        case let parts as [[String: Any]]:
            output = parts.map { $0["text"] as? String ?? "[\($0["type"] as? String ?? "content")]" }
                .joined(separator: "\n")
        default:
            output = ""
        }
        return .toolResult(id: id, output: output, isError: block["is_error"] as? Bool ?? false)
    }

    private static func detail(of input: [String: Any]) -> String? {
        if let path = ["file_path", "path", "file", "model"].lazy.compactMap({ input[$0] as? String }).first {
            return URL(fileURLWithPath: path).lastPathComponent
        }
        return ["pattern", "query", "url"].lazy.compactMap { input[$0] as? String }.first
    }

    private static func pretty(_ input: [String: Any]) -> String {
        guard let data = try? JSONSerialization.data(
            withJSONObject: input, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
        else { return "" }
        return String(decoding: data, as: UTF8.self)
    }

    public static func toolTitle(_ name: String) -> String {
        name.hasPrefix("mcp__") ? (name.components(separatedBy: "__").last ?? name) : name
    }

    public static func renamePaths(from output: String) -> (oldURL: URL, newURL: URL)? {
        guard let data = output.data(using: .utf8),
            let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
            object["ok"] as? Bool == true,
            let oldPath = object["old_path"] as? String,
            let newPath = object["new_path"] as? String
        else { return nil }
        return (URL(fileURLWithPath: oldPath), URL(fileURLWithPath: newPath))
    }
}

public struct ToolCall: Equatable {
    public let id: String
    public let name: String
    public let detail: String?
    public let input: String
    public var output: String?
    public var isError = false
}

public struct ChatImage: Equatable, Identifiable, Sendable {
    public let id: UUID
    public let data: Data
    public let mediaType: String

    public init(id: UUID = UUID(), data: Data, mediaType: String) {
        self.id = id
        self.data = data
        self.mediaType = mediaType
    }
}

public struct ChatItem: Identifiable, Equatable {
    public enum Kind: Equatable {
        case user(String, images: [ChatImage] = [])
        case assistant(String)
        case tool(ToolCall)
        case note(String)
        case error(String)
    }

    public let id: Int
    public var kind: Kind
}

public struct ChatTranscript: Equatable {
    public static let hiddenTools: Set<String> = ["ToolSearch"]

    public private(set) var items: [ChatItem] = []

    public init() {}

    public mutating func add(_ kind: ChatItem.Kind) {
        items.append(ChatItem(id: items.count, kind: kind))
    }

    public mutating func apply(_ event: ChatEvent) {
        switch event {
        case .session:
            break
        case .text(let text):
            add(.assistant(text))
        case .tool(let id, let name, let detail, let input):
            guard !Self.hiddenTools.contains(name) else { return }
            add(.tool(ToolCall(id: id, name: name, detail: detail, input: input)))
        case .toolResult(let id, let output, let isError):
            guard let index = items.lastIndex(where: {
                if case .tool(let call) = $0.kind { return call.id == id }
                return false
            }), case .tool(var call) = items[index].kind
            else { return }
            call.output = output
            call.isError = isError
            items[index].kind = .tool(call)
        case .finished(let error):
            if let error { add(.error(error)) }
        }
    }

    public mutating func clear() {
        items = []
    }

    public func toolCall(id: String) -> ToolCall? {
        for item in items.reversed() {
            if case .tool(let call) = item.kind, call.id == id {
                return call
            }
        }
        return nil
    }

    public static func fromJSONL(_ content: String) -> ChatTranscript {
        var ordered: [[String: Any]] = []
        var byUUID: [String: [String: Any]] = [:]
        for rawLine in content.split(whereSeparator: \.isNewline) {
            guard let data = String(rawLine).data(using: .utf8),
                let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                object["isSidechain"] as? Bool != true
            else { continue }
            ordered.append(object)
            if let uuid = object["uuid"] as? String {
                byUUID[uuid] = object
            }
        }

        let chain = activeBranch(from: ordered, byUUID: byUUID)
        var transcript = ChatTranscript()
        for object in chain {
            guard object["isMeta"] as? Bool != true, let type = object["type"] as? String else { continue }
            switch type {
            case "assistant":
                for event in ChatStream.events(fromObject: object) {
                    transcript.apply(event)
                }
            case "user":
                applyUserRecord(object, to: &transcript)
            default:
                break
            }
        }
        return transcript
    }

    private static func activeBranch(
        from ordered: [[String: Any]], byUUID: [String: [String: Any]]
    ) -> [[String: Any]] {
        let leaf = ordered.last {
            guard let type = $0["type"] as? String else { return false }
            return (type == "user" || type == "assistant") && ($0["uuid"] as? String) != nil
        }
        guard let leaf, var currentUUID = leaf["uuid"] as? String else { return ordered }
        var chain: [[String: Any]] = []
        var visited: Set<String> = []
        while !visited.contains(currentUUID), let node = byUUID[currentUUID] {
            visited.insert(currentUUID)
            chain.append(node)
            guard let parentUUID = node["parentUuid"] as? String else { break }
            currentUUID = parentUUID
        }
        return chain.reversed()
    }

    private static func applyUserRecord(_ object: [String: Any], to transcript: inout ChatTranscript) {
        guard let message = object["message"] as? [String: Any], let content = message["content"] else { return }
        if let text = content as? String {
            if !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                transcript.add(.user(text))
            }
            return
        }
        guard let blocks = content as? [[String: Any]] else { return }
        var texts: [String] = []
        var images: [ChatImage] = []
        for block in blocks {
            switch block["type"] as? String {
            case "tool_result":
                if let event = ChatStream.result(fromBlock: block) {
                    transcript.apply(event)
                }
            case "text":
                if let text = block["text"] as? String, !text.isEmpty {
                    texts.append(text)
                }
            case "image":
                if let source = block["source"] as? [String: Any],
                    source["type"] as? String == "base64",
                    let mediaType = source["media_type"] as? String,
                    let encoded = source["data"] as? String,
                    let data = Data(base64Encoded: encoded)
                {
                    images.append(ChatImage(data: data, mediaType: mediaType))
                }
            default:
                break
            }
        }
        if !texts.isEmpty || !images.isEmpty {
            transcript.add(.user(texts.joined(separator: "\n"), images: images))
        }
    }
}

public enum ClaudeTurn {
    public static let allowedTools = "Read,Edit,Write,Glob,Grep,WebSearch,WebFetch,mcp__ocad__*"

    public static func arguments(
        resume: String?, systemPrompt: String, mcpConfig: String?, streamInput: Bool = false,
        additionalDirectories: [URL] = [], model: String? = nil, fileManager: FileManager = .default
    ) -> [String] {
        var args = [
            "-p", "--output-format", "stream-json", "--verbose",
            "--permission-mode", "dontAsk", "--allowedTools", allowedTools,
            "--strict-mcp-config", "--append-system-prompt", systemPrompt,
        ]
        if let model, !model.isEmpty { args += ["--model", model] }
        if streamInput { args += ["--input-format", "stream-json"] }
        if let mcpConfig { args += ["--mcp-config", mcpConfig] }
        if let resume { args += ["--resume", resume] }
        var seen: Set<String> = []
        for dir in additionalDirectories {
            let path = dir.standardizedFileURL.path
            var isDirectory: ObjCBool = false
            guard !seen.contains(path),
                fileManager.fileExists(atPath: path, isDirectory: &isDirectory),
                isDirectory.boolValue
            else { continue }
            seen.insert(path)
            args += ["--add-dir", path]
        }
        return args
    }

    public static func stdinData(prompt: String, images: [ChatImage]) -> Data? {
        if images.isEmpty { return Data(prompt.utf8) }
        var content: [[String: Any]] = images.map { image in
            [
                "type": "image",
                "source": [
                    "type": "base64",
                    "media_type": image.mediaType,
                    "data": image.data.base64EncodedString(),
                ],
            ]
        }
        if !prompt.isEmpty {
            content.append(["type": "text", "text": prompt])
        }
        let payload: [String: Any] = [
            "type": "user",
            "message": [
                "role": "user",
                "content": content,
            ],
        ]
        guard var data = try? JSONSerialization.data(withJSONObject: payload) else { return nil }
        data.append(0x0A)
        return data
    }

    public static func locate(
        environment: [String: String] = ProcessInfo.processInfo.environment,
        home: URL = FileManager.default.homeDirectoryForCurrentUser,
        isExecutable: (String) -> Bool = FileManager.default.isExecutableFile(atPath:)
    ) -> URL? {
        if let override = environment["OCAD_CLAUDE"] { return URL(fileURLWithPath: override) }
        let fixed = [
            home.appendingPathComponent(".local/bin/claude").path,
            home.appendingPathComponent(".claude/local/claude").path,
            "/opt/homebrew/bin/claude", "/usr/local/bin/claude",
        ]
        let onPath = (environment["PATH"] ?? "").split(separator: ":").map { "\($0)/claude" }
        return (fixed + onPath).first(where: isExecutable).map { URL(fileURLWithPath: $0) }
    }
}

open class ChatSession {
    public let harness: any ChatHarness
    private let binary: URL
    private let defaults: UserDefaults
    private var key: String?
    private var inMemorySessionID: String?
    private let lock = NSLock()
    private var process: Process?

    public static func key(for url: URL, harnessID: String) -> String {
        let path = url.standardizedFileURL.path
        if harnessID == "claude" {
            return "\(ClaudeSession.defaultKey).\(path)"
        }
        return "\(ClaudeSession.defaultKey).\(harnessID).\(path)"
    }

    public init(
        harness: any ChatHarness,
        binary: URL,
        defaults: UserDefaults = .standard,
        key: String? = ClaudeSession.defaultKey
    ) {
        self.harness = harness
        self.binary = binary
        self.defaults = defaults
        self.key = key
    }

    public var sessionID: String? {
        lock.lock()
        let currentKey = key
        let memID = inMemorySessionID
        lock.unlock()
        return currentKey.flatMap { defaults.string(forKey: $0) } ?? memID
    }

    public var isRunning: Bool {
        lock.lock()
        defer { lock.unlock() }
        return process != nil
    }

    public func rekey(_ key: String?) {
        lock.lock()
        self.key = key
        if key != nil { self.inMemorySessionID = nil }
        lock.unlock()
    }

    public func migrateKey(to newKey: String) {
        lock.lock()
        let oldKey = key
        let memID = inMemorySessionID
        let currentID = oldKey.flatMap { defaults.string(forKey: $0) } ?? memID
        if let currentID {
            defaults.set(currentID, forKey: newKey)
        }
        if let oldKey, oldKey != newKey {
            defaults.removeObject(forKey: oldKey)
        }
        key = newKey
        inMemorySessionID = nil
        lock.unlock()
    }

    public func reset() {
        stop()
        lock.lock()
        let currentKey = key
        inMemorySessionID = nil
        lock.unlock()
        if let currentKey { defaults.removeObject(forKey: currentKey) }
    }

    public func stop() {
        lock.lock()
        let running = process
        lock.unlock()
        running?.interrupt()
    }

    public func loadTranscript(
        in directory: URL?,
        fileManager: FileManager = .default
    ) -> ChatTranscript? {
        guard let sessionID else { return nil }
        return harness.loadTranscript(sessionID: sessionID, directory: directory, fileManager: fileManager)
    }

    public func send(
        _ prompt: String, images: [ChatImage] = [], in directory: URL, systemPrompt: String, mcpConfig: String?,
        additionalDirectories: [URL] = [], model: String? = nil,
        onEvent: @escaping (ChatEvent) -> Void
    ) throws {
        let process = Process()
        lock.lock()
        guard self.process == nil else {
            lock.unlock()
            return
        }
        let currentKey = key
        let resumeID = currentKey.flatMap { self.defaults.string(forKey: $0) } ?? inMemorySessionID
        self.process = process
        lock.unlock()

        let request = ChatTurnRequest(
            prompt: prompt,
            images: images,
            directory: directory,
            resumeSessionID: resumeID,
            systemPrompt: systemPrompt,
            mcpConfig: mcpConfig,
            additionalDirectories: additionalDirectories,
            model: model
        )
        let invocation = try harness.prepareTurn(request)

        process.executableURL = binary
        process.arguments = invocation.arguments
        process.currentDirectoryURL = directory
        if !invocation.environment.isEmpty {
            var env = ProcessInfo.processInfo.environment
            for (k, v) in invocation.environment { env[k] = v }
            process.environment = env
        }
        let stdinPipe = Pipe(), stdoutPipe = Pipe(), stderrPipe = Pipe()
        process.standardInput = stdinPipe
        process.standardOutput = stdoutPipe
        process.standardError = stderrPipe

        do {
            try process.run()
        } catch {
            invocation.cleanup()
            lock.lock()
            self.process = nil
            lock.unlock()
            throw error
        }
        if let inputData = invocation.stdinData {
            stdinPipe.fileHandleForWriting.write(inputData)
        }
        try? stdinPipe.fileHandleForWriting.close()

        var stderrData = Data()
        let stderrDone = DispatchGroup()
        stderrDone.enter()
        DispatchQueue.global(qos: .utility).async {
            stderrData = stderrPipe.fileHandleForReading.readDataToEndOfFile()
            stderrDone.leave()
        }
        let defaults = self.defaults
        let harness = self.harness
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let reader = FDReader(stdoutPipe.fileHandleForReading)
            var finishedEvent: ChatEvent?
            var recordedSessionID: String?
            while let line = reader.readLine() {
                for event in harness.parseEvents(fromLine: line) {
                    if case .session(let id) = event {
                        guard recordedSessionID != id else { continue }
                        recordedSessionID = id
                        if let currentKey {
                            defaults.set(id, forKey: currentKey)
                        } else {
                            self?.lock.lock()
                            self?.inMemorySessionID = id
                            self?.lock.unlock()
                        }
                    }
                    if case .finished = event {
                        finishedEvent = event
                    } else {
                        onEvent(event)
                    }
                }
            }
            process.waitUntilExit()
            stderrDone.wait()
            invocation.cleanup()
            self?.lock.lock()
            self?.process = nil
            self?.lock.unlock()
            if let finishedEvent {
                onEvent(finishedEvent)
            } else if process.terminationReason == .exit && process.terminationStatus == 0 {
                onEvent(.finished(error: nil))
            } else {
                let reason = String(decoding: stderrData, as: UTF8.self)
                    .trimmingCharacters(in: .whitespacesAndNewlines)
                onEvent(.finished(error: reason.isEmpty ? "stopped" : reason))
            }
        }
    }
}

public final class ClaudeSession: ChatSession {
    public static let defaultKey = "ocad.chatSession"

    public static func key(for url: URL) -> String {
        "\(defaultKey).\(url.standardizedFileURL.path)"
    }

    public static func allSessionIDs(defaults: UserDefaults = .standard) -> [String: String] {
        let prefix = "\(defaultKey)."
        var result: [String: String] = [:]
        for (key, value) in defaults.dictionaryRepresentation() {
            guard key.hasPrefix(prefix), let sessionID = value as? String, !sessionID.isEmpty else { continue }
            let rawPath = String(key.dropFirst(prefix.count))
            guard !rawPath.isEmpty, rawPath.hasPrefix("/") else { continue }
            let standardized = URL(fileURLWithPath: rawPath).standardizedFileURL.path
            result[standardized] = sessionID
        }
        return result
    }

    public static var defaultProjectsDirectory: URL {
        FileManager.default.homeDirectoryForCurrentUser.appendingPathComponent(".claude/projects", isDirectory: true)
    }

    public static func projectDirectoryName(for directory: URL) -> String {
        directory.standardizedFileURL.path.replacingOccurrences(of: "/", with: "-")
    }

    public static func transcriptFileURL(
        sessionID: String, directory: URL?,
        projectsRoot: URL = ClaudeSession.defaultProjectsDirectory,
        fileManager: FileManager = .default
    ) -> URL? {
        guard !sessionID.isEmpty, !sessionID.contains("/"), !sessionID.contains("..") else { return nil }
        let fileName = "\(sessionID).jsonl"
        if let directory {
            let candidates = [directory.standardizedFileURL, directory.resolvingSymlinksInPath()]
            for candidate in candidates {
                let encoded = projectDirectoryName(for: candidate)
                let fileURL = projectsRoot.appendingPathComponent(encoded, isDirectory: true)
                    .appendingPathComponent(fileName)
                if fileManager.fileExists(atPath: fileURL.path) {
                    return fileURL
                }
            }
        }
        guard let subdirs = try? fileManager.contentsOfDirectory(
            at: projectsRoot, includingPropertiesForKeys: [.isDirectoryKey], options: [.skipsHiddenFiles]
        ) else { return nil }
        for subdir in subdirs {
            let fileURL = subdir.appendingPathComponent(fileName)
            if fileManager.fileExists(atPath: fileURL.path) {
                return fileURL
            }
        }
        return nil
    }

    public init(binary: URL, defaults: UserDefaults = .standard, key: String? = ClaudeSession.defaultKey) {
        super.init(harness: ClaudeHarness(), binary: binary, defaults: defaults, key: key)
    }

    public func loadTranscript(
        in directory: URL?,
        projectsRoot: URL = ClaudeSession.defaultProjectsDirectory,
        fileManager: FileManager = .default
    ) -> ChatTranscript? {
        guard let sessionID,
            let fileURL = Self.transcriptFileURL(
                sessionID: sessionID, directory: directory, projectsRoot: projectsRoot, fileManager: fileManager),
            let content = try? String(contentsOf: fileURL, encoding: .utf8)
        else { return nil }
        let transcript = ChatTranscript.fromJSONL(content)
        return transcript.items.isEmpty ? nil : transcript
    }
}
