import Foundation

public struct ChatHarnessModel: Equatable, Hashable, Sendable, Identifiable {
    public let id: String
    public let displayName: String

    public init(id: String, displayName: String? = nil) {
        self.id = id
        self.displayName = displayName ?? id
    }
}

public struct ChatTurnRequest: Sendable {
    public let prompt: String
    public let images: [ChatImage]
    public let directory: URL
    public let resumeSessionID: String?
    public let systemPrompt: String
    public let mcpConfig: String?
    public let additionalDirectories: [URL]
    public let model: String?

    public init(
        prompt: String,
        images: [ChatImage] = [],
        directory: URL,
        resumeSessionID: String? = nil,
        systemPrompt: String,
        mcpConfig: String? = nil,
        additionalDirectories: [URL] = [],
        model: String? = nil
    ) {
        self.prompt = prompt
        self.images = images
        self.directory = directory
        self.resumeSessionID = resumeSessionID
        self.systemPrompt = systemPrompt
        self.mcpConfig = mcpConfig
        self.additionalDirectories = additionalDirectories
        self.model = model
    }
}

public struct ChatTurnInvocation: Sendable {
    public let arguments: [String]
    public let stdinData: Data?
    public let environment: [String: String]
    public let cleanup: @Sendable () -> Void

    public init(
        arguments: [String],
        stdinData: Data? = nil,
        environment: [String: String] = [:],
        cleanup: @escaping @Sendable () -> Void = {}
    ) {
        self.arguments = arguments
        self.stdinData = stdinData
        self.environment = environment
        self.cleanup = cleanup
    }
}

public protocol ChatHarness: Sendable {
    var id: String { get }
    var displayName: String { get }
    var installHint: String { get }
    var defaultModels: [ChatHarnessModel] { get }
    func locate(
        environment: [String: String],
        home: URL,
        isExecutable: (String) -> Bool
    ) -> URL?
    func listModelsArguments() -> [String]?
    func parseModels(fromOutput output: String) -> [ChatHarnessModel]
    func prepareTurn(_ request: ChatTurnRequest) throws -> ChatTurnInvocation
    func parseEvents(fromLine line: String) -> [ChatEvent]
    func loadTranscript(sessionID: String, directory: URL?, fileManager: FileManager) -> ChatTranscript?
}

public extension ChatHarness {
    var defaultModels: [ChatHarnessModel] {
        []
    }

    func locate() -> URL? {
        locate(
            environment: ProcessInfo.processInfo.environment,
            home: FileManager.default.homeDirectoryForCurrentUser,
            isExecutable: FileManager.default.isExecutableFile(atPath:)
        )
    }

    func listModelsArguments() -> [String]? {
        nil
    }

    func parseModels(fromOutput output: String) -> [ChatHarnessModel] {
        defaultModels
    }

    func discoverModels(binary: URL) -> [ChatHarnessModel] {
        guard let args = listModelsArguments() else { return defaultModels }
        let process = Process()
        process.executableURL = binary
        process.arguments = args
        let stdout = Pipe()
        process.standardOutput = stdout
        process.standardError = FileHandle.nullDevice
        process.standardInput = FileHandle.nullDevice
        do {
            try process.run()
        } catch {
            return defaultModels
        }
        let data = stdout.fileHandleForReading.readDataToEndOfFile()
        process.waitUntilExit()
        guard process.terminationStatus == 0,
            let output = String(data: data, encoding: .utf8)
        else { return defaultModels }
        let parsed = parseModels(fromOutput: output)
        return parsed.isEmpty ? defaultModels : parsed
    }

    func loadTranscript(sessionID: String, directory: URL?, fileManager: FileManager) -> ChatTranscript? {
        nil
    }
}

public enum ChatHarnessRegistry {
    public static let selectedHarnessKey = "ocad.chatHarness"

    public static func selectedModelKey(for harnessID: String) -> String {
        "ocad.chatModel.\(harnessID)"
    }

    public static let all: [any ChatHarness] = [
        ClaudeHarness(),
        AgyHarness(),
        OpenCodeHarness(),
    ]

    public static var defaultHarness: any ChatHarness {
        all[0]
    }

    public static func harness(id: String) -> (any ChatHarness)? {
        all.first { $0.id == id }
    }

    public static func locateAll(
        environment: [String: String] = ProcessInfo.processInfo.environment,
        home: URL = FileManager.default.homeDirectoryForCurrentUser,
        isExecutable: (String) -> Bool = FileManager.default.isExecutableFile(atPath:)
    ) -> [String: URL] {
        var result: [String: URL] = [:]
        for harness in all {
            if let url = harness.locate(environment: environment, home: home, isExecutable: isExecutable) {
                result[harness.id] = url
            }
        }
        return result
    }
}

enum HarnessHelpers {
    static func locateBinary(
        named binary: String,
        envOverride: String,
        extraFixedPaths: [String],
        environment: [String: String],
        isExecutable: (String) -> Bool
    ) -> URL? {
        if let override = environment[envOverride], !override.isEmpty {
            return URL(fileURLWithPath: override)
        }
        let onPath = (environment["PATH"] ?? "")
            .split(separator: ":")
            .map { "\($0)/\(binary)" }
        return (extraFixedPaths + onPath)
            .first(where: isExecutable)
            .map { URL(fileURLWithPath: $0) }
    }

    static func validAdditionalDirectories(
        _ directories: [URL],
        fileManager: FileManager = .default
    ) -> [String] {
        var seen: Set<String> = []
        var valid: [String] = []
        for dir in directories {
            let path = dir.standardizedFileURL.path
            var isDirectory: ObjCBool = false
            guard !seen.contains(path),
                fileManager.fileExists(atPath: path, isDirectory: &isDirectory),
                isDirectory.boolValue
            else { continue }
            seen.insert(path)
            valid.append(path)
        }
        return valid
    }

    static func promptWithSystemContext(_ request: ChatTurnRequest) -> String {
        guard request.resumeSessionID == nil, !request.systemPrompt.isEmpty else {
            return request.prompt
        }
        if request.prompt.isEmpty {
            return request.systemPrompt
        }
        return "\(request.systemPrompt)\n\n\(request.prompt)"
    }
}

public struct ClaudeHarness: ChatHarness {
    public let id = "claude"
    public let displayName = "Claude"
    public let installHint =
        "Claude Code isn't installed. Install it from claude.com/code, run `claude` once to sign in, then reopen OCAD."
    public let defaultModels: [ChatHarnessModel] = [
        ChatHarnessModel(id: "sonnet", displayName: "Sonnet"),
        ChatHarnessModel(id: "opus", displayName: "Opus"),
        ChatHarnessModel(id: "haiku", displayName: "Haiku"),
    ]

    public init() {}

    public func locate(
        environment: [String: String],
        home: URL,
        isExecutable: (String) -> Bool
    ) -> URL? {
        ClaudeTurn.locate(environment: environment, home: home, isExecutable: isExecutable)
    }

    public func prepareTurn(_ request: ChatTurnRequest) throws -> ChatTurnInvocation {
        let args = ClaudeTurn.arguments(
            resume: request.resumeSessionID,
            systemPrompt: request.systemPrompt,
            mcpConfig: request.mcpConfig,
            streamInput: !request.images.isEmpty,
            additionalDirectories: request.additionalDirectories,
            model: request.model
        )
        let stdin = ClaudeTurn.stdinData(prompt: request.prompt, images: request.images)
        return ChatTurnInvocation(arguments: args, stdinData: stdin)
    }

    public func parseEvents(fromLine line: String) -> [ChatEvent] {
        guard let data = line.data(using: .utf8),
            let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { return [] }
        if object["type"] is String {
            return ChatStream.events(fromObject: object)
        }
        guard let event = object["event"] as? String else { return [] }
        switch event {
        case "init":
            if let id = object["conversation_id"] as? String, !id.isEmpty {
                return [.session(id)]
            }
            return []
        case "text", "message":
            if let text = (object["text"] as? String) ?? (object["content"] as? String), !text.isEmpty {
                return [.text(text)]
            }
            return []
        case "tool_use":
            guard let name = (object["name"] as? String) ?? (object["tool"] as? String) else { return [] }
            let id = (object["id"] as? String) ?? (object["call_id"] as? String) ?? UUID().uuidString
            let input = object["input"] as? [String: Any] ?? [:]
            let inputData = try? JSONSerialization.data(
                withJSONObject: input, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
            let prettyInput = inputData.map { String(decoding: $0, as: UTF8.self) } ?? ""
            return [.tool(id: id, name: ChatStream.toolTitle(name), detail: nil, input: prettyInput)]
        case "tool_result":
            guard let id = (object["tool_use_id"] as? String) ?? (object["id"] as? String) else { return [] }
            let output = (object["output"] as? String) ?? (object["content"] as? String) ?? ""
            let isError = object["is_error"] as? Bool ?? false
            return [.toolResult(id: id, output: output, isError: isError)]
        case "result":
            var events: [ChatEvent] = []
            let result = object["result"] as? [String: Any] ?? [:]
            if let id = result["conversation_id"] as? String, !id.isEmpty {
                events.append(.session(id))
            }
            let status = (result["status"] as? String)?.uppercased()
            let finishedReason = (result["finished_reason"] as? String)?.lowercased()
            if status == "ERROR" || finishedReason == "error" {
                let message = (result["error"] as? String) ?? "failed"
                events.append(.finished(error: message))
            } else {
                if let response = result["response"] as? String, !response.isEmpty {
                    events.append(.text(response))
                }
                events.append(.finished(error: nil))
            }
            return events
        default:
            return []
        }
    }

    public func loadTranscript(sessionID: String, directory: URL?, fileManager: FileManager) -> ChatTranscript? {
        guard let fileURL = ClaudeSession.transcriptFileURL(
            sessionID: sessionID,
            directory: directory,
            projectsRoot: ClaudeSession.defaultProjectsDirectory,
            fileManager: fileManager
        ),
            let content = try? String(contentsOf: fileURL, encoding: .utf8)
        else { return nil }
        let transcript = ChatTranscript.fromJSONL(content)
        return transcript.items.isEmpty ? nil : transcript
    }
}

public struct AgyHarness: ChatHarness {
    public let id = "agy"
    public let displayName = "Agy"
    public let installHint =
        "Agy isn't installed. Install it and run `agy` once to sign in, then reopen OCAD."

    public init() {}

    public func locate(
        environment: [String: String],
        home: URL,
        isExecutable: (String) -> Bool
    ) -> URL? {
        HarnessHelpers.locateBinary(
            named: "agy",
            envOverride: "OCAD_AGY",
            extraFixedPaths: [
                home.appendingPathComponent(".local/bin/agy").path,
                "/opt/homebrew/bin/agy",
                "/usr/local/bin/agy",
            ],
            environment: environment,
            isExecutable: isExecutable
        )
    }

    public func listModelsArguments() -> [String]? {
        ["models"]
    }

    public func parseModels(fromOutput output: String) -> [ChatHarnessModel] {
        output
            .split(whereSeparator: \.isNewline)
            .compactMap { rawLine in
                let trimmed = rawLine.trimmingCharacters(in: .whitespacesAndNewlines)
                guard !trimmed.isEmpty else { return nil }
                if let range = trimmed.range(of: "\\t|\\s{2,}", options: .regularExpression) {
                    let id = String(trimmed[..<range.lowerBound]).trimmingCharacters(in: .whitespaces)
                    let name = String(trimmed[range.upperBound...]).trimmingCharacters(in: .whitespaces)
                    guard !id.isEmpty, !id.contains(where: \.isWhitespace) else { return nil }
                    return ChatHarnessModel(id: id, displayName: name.isEmpty ? id : name)
                }
                guard !trimmed.contains(where: \.isWhitespace) else { return nil }
                return ChatHarnessModel(id: trimmed)
            }
    }

    public func prepareTurn(_ request: ChatTurnRequest) throws -> ChatTurnInvocation {
        let prompt = HarnessHelpers.promptWithSystemContext(request)
        var args = [
            "--output-format", "stream-json",
            "--dangerously-skip-permissions",
        ]
        if let model = request.model, !model.isEmpty {
            args += ["--model", model]
        }
        if let resume = request.resumeSessionID {
            args += ["--resume", resume]
        }
        for path in HarnessHelpers.validAdditionalDirectories(request.additionalDirectories) {
            args += ["--add-dir", path]
        }
        let stdin: Data?
        if request.images.isEmpty {
            args.append("-p=\(prompt)")
            stdin = nil
        } else {
            args += ["--input-format", "stream-json", "-p="]
            stdin = ClaudeTurn.stdinData(prompt: prompt, images: request.images)
        }
        let isolatedHome = try Self.prepareIsolatedHome(mcpConfig: request.mcpConfig)
        return ChatTurnInvocation(
            arguments: args,
            stdinData: stdin,
            environment: ["HOME": isolatedHome.path],
            cleanup: {
                try? FileManager.default.removeItem(at: isolatedHome)
            }
        )
    }

    static func prepareIsolatedHome(
        mcpConfig: String?,
        realHome: URL = FileManager.default.homeDirectoryForCurrentUser,
        fileManager: FileManager = .default
    ) throws -> URL {
        let isolatedHome = fileManager.temporaryDirectory
            .appendingPathComponent("ocad-agy-home-\(UUID().uuidString)", isDirectory: true)
        let isolatedGemini = isolatedHome.appendingPathComponent(".gemini", isDirectory: true)
        let isolatedConfig = isolatedGemini.appendingPathComponent("config", isDirectory: true)
        try fileManager.createDirectory(at: isolatedConfig, withIntermediateDirectories: true)

        let realGemini = realHome.appendingPathComponent(".gemini", isDirectory: true)
        if let entries = try? fileManager.contentsOfDirectory(at: realGemini, includingPropertiesForKeys: nil) {
            for entry in entries where entry.lastPathComponent != "config" {
                let link = isolatedGemini.appendingPathComponent(entry.lastPathComponent)
                try? fileManager.createSymbolicLink(at: link, withDestinationURL: entry)
            }
        }
        let realConfig = realGemini.appendingPathComponent("config", isDirectory: true)
        if let entries = try? fileManager.contentsOfDirectory(at: realConfig, includingPropertiesForKeys: nil) {
            for entry in entries where entry.lastPathComponent != "mcp_config.json" {
                let link = isolatedConfig.appendingPathComponent(entry.lastPathComponent)
                try? fileManager.createSymbolicLink(at: link, withDestinationURL: entry)
            }
        }
        let mcpPayload = mcpConfig ?? #"{"mcpServers":{}}"#
        let mcpFile = isolatedConfig.appendingPathComponent("mcp_config.json")
        try mcpPayload.write(to: mcpFile, atomically: true, encoding: .utf8)
        return isolatedHome
    }

    public func parseEvents(fromLine line: String) -> [ChatEvent] {
        guard let data = line.data(using: .utf8),
            let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { return [] }
        if object["type"] is String {
            return ChatStream.events(fromObject: object)
        }
        guard let event = object["event"] as? String else { return [] }
        switch event {
        case "init":
            if let id = object["conversation_id"] as? String, !id.isEmpty {
                return [.session(id)]
            }
            return []
        case "text", "message":
            if let text = (object["text"] as? String) ?? (object["content"] as? String), !text.isEmpty {
                return [.text(text)]
            }
            return []
        case "tool_use":
            guard let name = (object["name"] as? String) ?? (object["tool"] as? String) else { return [] }
            let id = (object["id"] as? String) ?? (object["call_id"] as? String) ?? UUID().uuidString
            let input = object["input"] as? [String: Any] ?? [:]
            let inputData = try? JSONSerialization.data(
                withJSONObject: input, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
            let prettyInput = inputData.map { String(decoding: $0, as: UTF8.self) } ?? ""
            return [.tool(id: id, name: ChatStream.toolTitle(name), detail: nil, input: prettyInput)]
        case "tool_result":
            guard let id = (object["tool_use_id"] as? String) ?? (object["id"] as? String) else { return [] }
            let output = (object["output"] as? String) ?? (object["content"] as? String) ?? ""
            let isError = object["is_error"] as? Bool ?? false
            return [.toolResult(id: id, output: output, isError: isError)]
        case "result":
            var events: [ChatEvent] = []
            let result = object["result"] as? [String: Any] ?? [:]
            if let id = result["conversation_id"] as? String, !id.isEmpty {
                events.append(.session(id))
            }
            let status = (result["status"] as? String)?.uppercased()
            let finishedReason = (result["finished_reason"] as? String)?.lowercased()
            if status == "ERROR" || finishedReason == "error" {
                let message = (result["error"] as? String) ?? "failed"
                events.append(.finished(error: message))
            } else {
                if let response = result["response"] as? String, !response.isEmpty {
                    events.append(.text(response))
                }
                events.append(.finished(error: nil))
            }
            return events
        default:
            return []
        }
    }
}

public struct OpenCodeHarness: ChatHarness {
    public let id = "opencode"
    public let displayName = "OpenCode"
    public let installHint =
        "OpenCode isn't installed. Install it and run `opencode` once to sign in, then reopen OCAD."

    public init() {}

    public func locate(
        environment: [String: String],
        home: URL,
        isExecutable: (String) -> Bool
    ) -> URL? {
        HarnessHelpers.locateBinary(
            named: "opencode",
            envOverride: "OCAD_OPENCODE",
            extraFixedPaths: [
                home.appendingPathComponent(".local/bin/opencode").path,
                "/opt/homebrew/bin/opencode",
                "/usr/local/bin/opencode",
            ],
            environment: environment,
            isExecutable: isExecutable
        )
    }

    public func listModelsArguments() -> [String]? {
        ["models"]
    }

    public func parseModels(fromOutput output: String) -> [ChatHarnessModel] {
        output
            .split(whereSeparator: \.isNewline)
            .compactMap { rawLine in
                let trimmed = rawLine.trimmingCharacters(in: .whitespacesAndNewlines)
                guard !trimmed.isEmpty, !trimmed.contains(where: \.isWhitespace) else { return nil }
                return ChatHarnessModel(id: trimmed)
            }
    }

    public func prepareTurn(_ request: ChatTurnRequest) throws -> ChatTurnInvocation {
        var args = ["run", "--standalone", "--format", "json", "--auto"]
        if let model = request.model, !model.isEmpty {
            args += ["--model", model]
        }
        if let resume = request.resumeSessionID {
            args += ["--session", resume]
        }
        var tempFiles: [URL] = []
        for image in request.images {
            let ext = Self.fileExtension(for: image.mediaType)
            let tempURL = FileManager.default.temporaryDirectory
                .appendingPathComponent("ocad-opencode-\(UUID().uuidString).\(ext)")
            try image.data.write(to: tempURL, options: .atomic)
            tempFiles.append(tempURL)
            args += ["--file", tempURL.path]
        }
        let prompt = HarnessHelpers.promptWithSystemContext(request)
        if !prompt.isEmpty {
            args.append(prompt)
        }
        var env: [String: String] = [:]
        if let mcpConfig = request.mcpConfig, let openCodeConfig = Self.openCodeMCPConfig(from: mcpConfig) {
            env["OPENCODE_CONFIG_CONTENT"] = openCodeConfig
        }
        let filesToRemove = tempFiles
        return ChatTurnInvocation(
            arguments: args,
            stdinData: nil,
            environment: env,
            cleanup: {
                for url in filesToRemove {
                    try? FileManager.default.removeItem(at: url)
                }
            }
        )
    }

    public func parseEvents(fromLine line: String) -> [ChatEvent] {
        guard let data = line.data(using: .utf8),
            let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
        else { return [] }
        return Self.events(fromObject: object)
    }

    static func events(fromObject object: [String: Any]) -> [ChatEvent] {
        var events: [ChatEvent] = []
        if let sessionID = (object["sessionID"] as? String) ?? (object["session_id"] as? String),
            !sessionID.isEmpty
        {
            events.append(.session(sessionID))
        }
        guard let type = object["type"] as? String else { return events }
        let part = object["part"] as? [String: Any] ?? [:]
        switch type {
        case "text":
            if let text = part["text"] as? String, !text.isEmpty {
                events.append(.text(text))
            }
        case "tool_use":
            let callID = (part["callID"] as? String) ?? (part["id"] as? String) ?? UUID().uuidString
            let toolName = ChatStream.toolTitle((part["tool"] as? String) ?? "tool")
            let state = part["state"] as? [String: Any] ?? [:]
            let input = state["input"] as? [String: Any] ?? [:]
            let detail = Self.detail(of: input)
            let prettyInput = Self.pretty(input)
            events.append(.tool(id: callID, name: toolName, detail: detail, input: prettyInput))
            if let status = state["status"] as? String {
                if status == "completed" {
                    let output = state["output"] as? String ?? ""
                    events.append(.toolResult(id: callID, output: output, isError: false))
                } else if status == "error" {
                    let output = state["error"] as? String ?? ""
                    events.append(.toolResult(id: callID, output: output, isError: true))
                }
            }
        case "step_finish":
            if part["reason"] as? String == "stop" {
                events.append(.finished(error: nil))
            }
        case "error":
            let errorObj = object["error"] as? [String: Any]
            let dataObj = errorObj?["data"] as? [String: Any]
            let message = (dataObj?["message"] as? String)
                ?? (errorObj?["message"] as? String)
                ?? (object["message"] as? String)
                ?? "failed"
            events.append(.finished(error: message))
        default:
            break
        }
        return events
    }

    static func openCodeMCPConfig(from mcpConfig: String) -> String? {
        guard let data = mcpConfig.data(using: .utf8),
            let root = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
            let servers = root["mcpServers"] as? [String: Any]
        else { return nil }
        var mcp: [String: Any] = [:]
        for (name, rawServer) in servers {
            guard let server = rawServer as? [String: Any],
                let command = server["command"] as? String
            else { continue }
            let args = server["args"] as? [String] ?? []
            mcp[name] = [
                "type": "local",
                "command": [command] + args,
            ]
        }
        guard !mcp.isEmpty,
            let out = try? JSONSerialization.data(withJSONObject: ["mcp": mcp])
        else { return nil }
        return String(decoding: out, as: UTF8.self)
    }

    private static func fileExtension(for mediaType: String) -> String {
        switch mediaType.lowercased() {
        case "image/jpeg", "image/jpg":
            return "jpg"
        case "image/webp":
            return "webp"
        case "image/gif":
            return "gif"
        default:
            return "png"
        }
    }

    private static func detail(of input: [String: Any]) -> String? {
        if let path = ["filePath", "file_path", "path", "file", "model"].lazy.compactMap({ input[$0] as? String }).first {
            return URL(fileURLWithPath: path).lastPathComponent
        }
        return ["pattern", "query", "url", "command"].lazy.compactMap { input[$0] as? String }.first
    }

    private static func pretty(_ input: [String: Any]) -> String {
        guard let data = try? JSONSerialization.data(
            withJSONObject: input, options: [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes])
        else { return "" }
        return String(decoding: data, as: UTF8.self)
    }
}
