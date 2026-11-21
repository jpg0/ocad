import Foundation

public enum ChatEvent: Equatable {
    case session(String)
    case text(String)
    case tool(name: String, detail: String?)
    case finished(error: String?)
}

public enum ChatStream {
    public static func events(fromLine line: String) -> [ChatEvent] {
        guard let data = line.data(using: .utf8),
            let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
            let type = object["type"] as? String
        else { return [] }
        switch type {
        case "system":
            guard object["subtype"] as? String == "init", let id = object["session_id"] as? String
            else { return [] }
            return [.session(id)]
        case "assistant":
            let message = object["message"] as? [String: Any]
            let content = message?["content"] as? [[String: Any]] ?? []
            return content.compactMap(event(fromBlock:))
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
            guard let name = block["name"] as? String else { return nil }
            let input = block["input"] as? [String: Any] ?? [:]
            let detail = ["file_path", "path", "pattern", "file"].lazy
                .compactMap { input[$0] as? String }.first
                .map { URL(fileURLWithPath: $0).lastPathComponent }
            return .tool(name: toolTitle(name), detail: detail)
        default:
            return nil
        }
    }

    public static func toolTitle(_ name: String) -> String {
        name.hasPrefix("mcp__") ? String(name.split(separator: "_").last ?? Substring(name)) : name
    }
}

public enum ClaudeTurn {
    public static let allowedTools = "Read,Edit,Write,Glob,Grep,WebSearch,WebFetch,mcp__openvcad__*"

    public static func arguments(resume: String?, systemPrompt: String, mcpConfig: String?) -> [String] {
        var args = [
            "-p", "--output-format", "stream-json", "--verbose",
            "--permission-mode", "dontAsk", "--allowedTools", allowedTools,
            "--strict-mcp-config", "--append-system-prompt", systemPrompt,
        ]
        if let mcpConfig { args += ["--mcp-config", mcpConfig] }
        if let resume { args += ["--resume", resume] }
        return args
    }

    public static func locate(
        environment: [String: String] = ProcessInfo.processInfo.environment,
        home: URL = FileManager.default.homeDirectoryForCurrentUser,
        isExecutable: (String) -> Bool = FileManager.default.isExecutableFile(atPath:)
    ) -> URL? {
        if let override = environment["OPENVCAD_CLAUDE"] { return URL(fileURLWithPath: override) }
        let fixed = [
            home.appendingPathComponent(".local/bin/claude").path,
            home.appendingPathComponent(".claude/local/claude").path,
            "/opt/homebrew/bin/claude", "/usr/local/bin/claude",
        ]
        let onPath = (environment["PATH"] ?? "").split(separator: ":").map { "\($0)/claude" }
        return (fixed + onPath).first(where: isExecutable).map { URL(fileURLWithPath: $0) }
    }
}

public final class ClaudeSession {
    public static let defaultKey = "openvcad.chatSession"

    private let binary: URL
    private let defaults: UserDefaults
    private let key: String
    private let lock = NSLock()
    private var process: Process?

    public init(binary: URL, defaults: UserDefaults = .standard, key: String = ClaudeSession.defaultKey) {
        self.binary = binary
        self.defaults = defaults
        self.key = key
    }

    public var sessionID: String? { defaults.string(forKey: key) }

    public var isRunning: Bool {
        lock.lock()
        defer { lock.unlock() }
        return process != nil
    }

    public func reset() {
        stop()
        defaults.removeObject(forKey: key)
    }

    public func stop() {
        lock.lock()
        let running = process
        lock.unlock()
        running?.interrupt()
    }

    public func send(
        _ prompt: String, in directory: URL, systemPrompt: String, mcpConfig: String?,
        onEvent: @escaping (ChatEvent) -> Void
    ) throws {
        let process = Process()
        process.executableURL = binary
        process.arguments = ClaudeTurn.arguments(
            resume: sessionID, systemPrompt: systemPrompt, mcpConfig: mcpConfig)
        process.currentDirectoryURL = directory
        let stdinPipe = Pipe(), stdoutPipe = Pipe(), stderrPipe = Pipe()
        process.standardInput = stdinPipe
        process.standardOutput = stdoutPipe
        process.standardError = stderrPipe

        lock.lock()
        guard self.process == nil else {
            lock.unlock()
            return
        }
        self.process = process
        lock.unlock()

        do {
            try process.run()
        } catch {
            lock.lock()
            self.process = nil
            lock.unlock()
            throw error
        }
        stdinPipe.fileHandleForWriting.write(Data(prompt.utf8))
        try? stdinPipe.fileHandleForWriting.close()

        var stderrData = Data()
        let stderrDone = DispatchGroup()
        stderrDone.enter()
        DispatchQueue.global(qos: .utility).async {
            stderrData = stderrPipe.fileHandleForReading.readDataToEndOfFile()
            stderrDone.leave()
        }
        let defaults = self.defaults, key = self.key
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let reader = FDReader(stdoutPipe.fileHandleForReading)
            var finished = false
            while let line = reader.readLine() {
                for event in ChatStream.events(fromLine: line) {
                    if case .session(let id) = event { defaults.set(id, forKey: key) }
                    if case .finished = event { finished = true }
                    onEvent(event)
                }
            }
            process.waitUntilExit()
            stderrDone.wait()
            if !finished {
                let reason = String(decoding: stderrData, as: UTF8.self)
                    .trimmingCharacters(in: .whitespacesAndNewlines)
                onEvent(.finished(error: reason.isEmpty ? "stopped" : reason))
            }
            self?.lock.lock()
            self?.process = nil
            self?.lock.unlock()
        }
    }
}
