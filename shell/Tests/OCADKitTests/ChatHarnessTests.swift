import XCTest
@testable import OCADKit

private struct MockHarness: ChatHarness {
    let id = "mock"
    let displayName = "Mock"
    let installHint = "Install mock."

    func locate(environment: [String: String], home: URL, isExecutable: (String) -> Bool) -> URL? {
        nil
    }

    func prepareTurn(_ request: ChatTurnRequest) throws -> ChatTurnInvocation {
        var args = ["--mock"]
        if let model = request.model {
            args += ["--model", model]
        }
        if let resume = request.resumeSessionID {
            args += ["--resume", resume]
        }
        return ChatTurnInvocation(
            arguments: args,
            stdinData: Data(request.prompt.utf8),
            environment: ["MOCK_ENV": "1"]
        )
    }

    func parseEvents(fromLine line: String) -> [ChatEvent] {
        if line == "SESSION:m-1" { return [.session("m-1")] }
        if line.hasPrefix("TEXT:") { return [.text(String(line.dropFirst(5)))] }
        return []
    }
}

final class ChatHarnessTests: XCTestCase {
    func testRegistryContainsAllThreeHarnessesInOrder() {
        XCTAssertEqual(ChatHarnessRegistry.all.map(\.id), ["claude", "agy", "opencode"])
        XCTAssertEqual(ChatHarnessRegistry.defaultHarness.id, "claude")
        XCTAssertEqual(ChatHarnessRegistry.harness(id: "agy")?.displayName, "Agy")
        XCTAssertEqual(ChatHarnessRegistry.harness(id: "opencode")?.displayName, "OpenCode")
        XCTAssertNil(ChatHarnessRegistry.harness(id: "unknown"))
    }

    func testAgyAndOpenCodeLocateWithOverridesAndFallbacks() {
        let home = URL(fileURLWithPath: "/h")
        let agy = AgyHarness()
        let opencode = OpenCodeHarness()

        XCTAssertEqual(
            agy.locate(environment: ["OCAD_AGY": "/custom/agy"], home: home) { _ in false }?.path,
            "/custom/agy"
        )
        XCTAssertEqual(
            agy.locate(environment: ["PATH": "/p"], home: home) { $0 == "/h/.local/bin/agy" || $0 == "/p/agy" }?.path,
            "/h/.local/bin/agy"
        )
        XCTAssertEqual(
            opencode.locate(environment: ["OCAD_OPENCODE": "/custom/opencode"], home: home) { _ in false }?.path,
            "/custom/opencode"
        )
        XCTAssertEqual(
            opencode.locate(environment: ["PATH": "/p"], home: home) { $0 == "/opt/homebrew/bin/opencode" }?.path,
            "/opt/homebrew/bin/opencode"
        )
    }

    func testAgyPrepareTurnPrependsSystemPromptOnlyOnFirstTurn() throws {
        let agy = AgyHarness()
        let dir = FileManager.default.temporaryDirectory
        let first = try agy.prepareTurn(ChatTurnRequest(
            prompt: "make a cube",
            directory: dir,
            resumeSessionID: nil,
            systemPrompt: "SYS",
            mcpConfig: #"{"mcpServers":{"ocad":{"command":"/bin/ocad-mcp"}}}"#
        ))
        XCTAssertTrue(first.arguments.contains("--output-format"))
        XCTAssertTrue(first.arguments.contains("stream-json"))
        XCTAssertFalse(first.arguments.contains("--settings"))
        XCTAssertFalse(first.arguments.contains("--resume"))
        XCTAssertNil(first.stdinData)
        XCTAssertTrue(first.arguments.contains("-p=SYS\n\nmake a cube"))
        let isolatedHome = try XCTUnwrap(first.environment["HOME"])
        let mcpFile = URL(fileURLWithPath: isolatedHome).appendingPathComponent(".gemini/config/mcp_config.json")
        XCTAssertEqual(
            try String(contentsOf: mcpFile, encoding: .utf8),
            #"{"mcpServers":{"ocad":{"command":"/bin/ocad-mcp"}}}"#
        )
        first.cleanup()
        XCTAssertFalse(FileManager.default.fileExists(atPath: isolatedHome))

        let resumed = try agy.prepareTurn(ChatTurnRequest(
            prompt: "make it taller",
            directory: dir,
            resumeSessionID: "agy-1",
            systemPrompt: "SYS",
            mcpConfig: nil
        ))
        defer { resumed.cleanup() }
        XCTAssertTrue(resumed.arguments.contains("--resume"))
        XCTAssertTrue(resumed.arguments.contains("agy-1"))
        XCTAssertNil(resumed.stdinData)
        XCTAssertTrue(resumed.arguments.contains("-p=make it taller"))

        let image = ChatImage(data: Data([0x89, 0x50, 0x4E, 0x47]), mediaType: "image/png")
        let withImage = try agy.prepareTurn(ChatTurnRequest(
            prompt: "check",
            images: [image],
            directory: dir,
            resumeSessionID: nil,
            systemPrompt: "SYS",
            mcpConfig: nil
        ))
        defer { withImage.cleanup() }
        XCTAssertTrue(withImage.arguments.contains("--input-format"))
        XCTAssertTrue(withImage.arguments.contains("-p="))
        XCTAssertNotNil(withImage.stdinData)
    }

    func testOpenCodePrepareTurnWritesTempImagesConvertsMCPAndCleansUp() throws {
        let opencode = OpenCodeHarness()
        let dir = FileManager.default.temporaryDirectory
        let image = ChatImage(data: Data([0x89, 0x50, 0x4E, 0x47]), mediaType: "image/png")
        let mcp = #"{"mcpServers":{"ocad":{"command":"/usr/local/bin/ocad-mcp","args":["--engine","/e"]}}}"#

        let invocation = try opencode.prepareTurn(ChatTurnRequest(
            prompt: "check this",
            images: [image],
            directory: dir,
            resumeSessionID: "oc-1",
            systemPrompt: "SYS",
            mcpConfig: mcp
        ))
        XCTAssertEqual(invocation.arguments.prefix(5), ["run", "--standalone", "--format", "json", "--auto"])
        XCTAssertTrue(invocation.arguments.contains("--session"))
        XCTAssertTrue(invocation.arguments.contains("oc-1"))
        let fileFlagIndex = try XCTUnwrap(invocation.arguments.firstIndex(of: "--file"))
        let imagePath = invocation.arguments[fileFlagIndex + 1]
        XCTAssertTrue(FileManager.default.fileExists(atPath: imagePath))
        XCTAssertEqual(invocation.arguments.last, "check this")

        let configString = try XCTUnwrap(invocation.environment["OPENCODE_CONFIG_CONTENT"])
        let configData = try XCTUnwrap(configString.data(using: .utf8))
        let json = try XCTUnwrap(JSONSerialization.jsonObject(with: configData) as? [String: Any])
        let mcpSection = try XCTUnwrap(json["mcp"] as? [String: Any])
        let ocad = try XCTUnwrap(mcpSection["ocad"] as? [String: Any])
        XCTAssertEqual(ocad["type"] as? String, "local")
        XCTAssertEqual(ocad["command"] as? [String], ["/usr/local/bin/ocad-mcp", "--engine", "/e"])

        invocation.cleanup()
        XCTAssertFalse(FileManager.default.fileExists(atPath: imagePath))
    }

    func testAgyParseEventsMapsInitAndResult() {
        let agy = AgyHarness()
        let initLine = #"{"event":"init","conversation_id":"conv-1"}"#
        XCTAssertEqual(agy.parseEvents(fromLine: initLine), [.session("conv-1")])

        let okLine = #"{"event":"result","result":{"conversation_id":"conv-1","status":"SUCCESS","response":"ok","finished_reason":"stop"}}"#
        XCTAssertEqual(agy.parseEvents(fromLine: okLine), [.session("conv-1"), .text("ok"), .finished(error: nil)])

        let errLine = #"{"event":"result","result":{"conversation_id":"","status":"ERROR","error":"bad model","finished_reason":"error"}}"#
        XCTAssertEqual(agy.parseEvents(fromLine: errLine), [.finished(error: "bad model")])
    }

    func testOpenCodeParseEventsMapsSessionTextToolAndFinish() {
        let opencode = OpenCodeHarness()
        let lines = [
            #"{"type":"step_start","sessionID":"ses_123"}"#,
            #"{"type":"text","sessionID":"ses_123","part":{"text":"Hello"}}"#,
            #"{"type":"tool_use","sessionID":"ses_123","part":{"callID":"c1","tool":"mcp__ocad__meshcheck","state":{"status":"completed","input":{"file":"/a/b.ml"},"output":"ok"}}}"#,
            #"{"type":"step_finish","sessionID":"ses_123","part":{"reason":"stop"}}"#,
        ]
        let events = lines.flatMap(opencode.parseEvents(fromLine:))
        XCTAssertTrue(events.contains(.session("ses_123")))
        XCTAssertTrue(events.contains(.text("Hello")))
        XCTAssertTrue(events.contains(.toolResult(id: "c1", output: "ok", isError: false)))
        XCTAssertTrue(events.contains(.finished(error: nil)))
    }

    func testChatSessionKeysIsolatePerHarnessAndPreserveClaudeLegacyKey() {
        let url = URL(fileURLWithPath: "/tmp/parts/bracket.ml")
        XCTAssertEqual(ChatSession.key(for: url, harnessID: "claude"), ClaudeSession.key(for: url))
        XCTAssertEqual(ChatSession.key(for: url, harnessID: "agy"), "ocad.chatSession.agy./tmp/parts/bracket.ml")
        XCTAssertEqual(ChatSession.key(for: url, harnessID: "opencode"), "ocad.chatSession.opencode./tmp/parts/bracket.ml")
    }

    func testChatSessionRunsCustomPluggedHarness() throws {
        let suite = "ocad.tests.mockharness.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }

        let script = FileManager.default.temporaryDirectory
            .appendingPathComponent("fake-mock-\(UUID().uuidString).sh")
        try """
        #!/bin/sh
        cat >/dev/null
        echo "SESSION:m-1"
        echo "TEXT:env=$MOCK_ENV"
        """.write(to: script, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)
        defer { try? FileManager.default.removeItem(at: script) }

        let url = URL(fileURLWithPath: "/tmp/parts/box.ml")
        let session = ChatSession(
            harness: MockHarness(),
            binary: script,
            defaults: defaults,
            key: ChatSession.key(for: url, harnessID: "mock")
        )
        let done = expectation(description: "done")
        var events: [ChatEvent] = []
        try session.send("hi", in: FileManager.default.temporaryDirectory, systemPrompt: "p", mcpConfig: nil) {
            events.append($0)
            if case .finished = $0 { done.fulfill() }
        }
        wait(for: [done], timeout: 10)
        XCTAssertEqual(events, [.session("m-1"), .text("env=1"), .finished(error: nil)])
        XCTAssertEqual(session.sessionID, "m-1")
    }

    func testHarnessesForwardModelArgumentWhenProvided() throws {
        let dir = FileManager.default.temporaryDirectory
        let claudeArgs = try ClaudeHarness().prepareTurn(ChatTurnRequest(
            prompt: "hi",
            directory: dir,
            systemPrompt: "SYS",
            model: "opus"
        )).arguments
        XCTAssertTrue(claudeArgs.contains("--model"))
        XCTAssertTrue(claudeArgs.contains("opus"))

        let agyArgs = try AgyHarness().prepareTurn(ChatTurnRequest(
            prompt: "hi",
            directory: dir,
            systemPrompt: "SYS",
            model: "gemini-4-neon-high"
        )).arguments
        XCTAssertTrue(agyArgs.contains("--model"))
        XCTAssertTrue(agyArgs.contains("gemini-4-neon-high"))

        let openCodeArgs = try OpenCodeHarness().prepareTurn(ChatTurnRequest(
            prompt: "hi",
            directory: dir,
            systemPrompt: "SYS",
            model: "opencode/big-pickle"
        )).arguments
        XCTAssertTrue(openCodeArgs.contains("--model"))
        XCTAssertTrue(openCodeArgs.contains("opencode/big-pickle"))
    }

    func testParseModelsForAgyAndOpenCode() {
        let agyOutput = """
        Fetching available models...
        gemini-4-neon-high\tGemini 4 Neon (High)
        claude-opus-5-5-medium         Claude Opus 5.5 (Medium)

        """
        XCTAssertEqual(AgyHarness().parseModels(fromOutput: agyOutput), [
            ChatHarnessModel(id: "gemini-4-neon-high", displayName: "Gemini 4 Neon (High)"),
            ChatHarnessModel(id: "claude-opus-5-5-medium", displayName: "Claude Opus 5.5 (Medium)"),
        ])

        let openCodeOutput = """
        opencode/big-pickle
        lmstudio/google/gemma-4-26b-a4b-qat

        """
        XCTAssertEqual(OpenCodeHarness().parseModels(fromOutput: openCodeOutput), [
            ChatHarnessModel(id: "opencode/big-pickle"),
            ChatHarnessModel(id: "lmstudio/google/gemma-4-26b-a4b-qat"),
        ])
    }

    func testDiscoverModelsRunsHarnessModelsSubcommand() throws {
        let script = FileManager.default.temporaryDirectory
            .appendingPathComponent("fake-agy-\(UUID().uuidString).sh")
        try """
        #!/bin/sh
        if [ "$1" = "models" ]; then
            echo "gemini-4-neon-high             Gemini 4 Neon (High)"
            echo "claude-sonnet-5-5-high         Claude Sonnet 5.5 (High)"
        fi
        """.write(to: script, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)
        defer { try? FileManager.default.removeItem(at: script) }

        let models = AgyHarness().discoverModels(binary: script)
        XCTAssertEqual(models, [
            ChatHarnessModel(id: "gemini-4-neon-high", displayName: "Gemini 4 Neon (High)"),
            ChatHarnessModel(id: "claude-sonnet-5-5-high", displayName: "Claude Sonnet 5.5 (High)"),
        ])
    }
}
