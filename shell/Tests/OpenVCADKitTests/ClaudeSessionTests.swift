import XCTest
@testable import OpenVCADKit

final class ClaudeSessionTests: XCTestCase {
    private let transcript = [
        #"{"type":"system","subtype":"init","session_id":"s-1","cwd":"/x"}"#,
        #"{"type":"assistant","message":{"role":"assistant","content":[{"type":"text","text":"hi"}]},"session_id":"s-1"}"#,
        #"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Edit","input":{"file_path":"/m/box.ocad","old_string":"a","new_string":"b"}}]},"session_id":"s-1"}"#,
        #"{"type":"assistant","message":{"role":"assistant","content":[{"type":"tool_use","id":"t2","name":"mcp__openvcad__meshcheck","input":{"model":"box.ocad"}}]},"session_id":"s-1"}"#,
        #"{"type":"user","message":{"role":"user","content":[{"tool_use_id":"t1","type":"tool_result","content":"ok"}]},"session_id":"s-1"}"#,
        #"{"type":"rate_limit_event","rate_limit_info":{"status":"allowed"},"session_id":"s-1"}"#,
        #"{"type":"result","subtype":"success","is_error":false,"result":"done","session_id":"s-1"}"#,
        "not json",
    ]

    func testDecodesTheEventsTheChatShows() {
        let events = transcript.flatMap(ChatStream.events(fromLine:))
        XCTAssertEqual(events, [
            .session("s-1"),
            .text("hi"),
            .tool(id: "t1", name: "Edit", detail: "box.ocad",
                  input: "{\n  \"file_path\" : \"/m/box.ocad\",\n  \"new_string\" : \"b\",\n  \"old_string\" : \"a\"\n}"),
            .tool(id: "t2", name: "meshcheck", detail: "box.ocad", input: "{\n  \"model\" : \"box.ocad\"\n}"),
            .toolResult(id: "t1", output: "ok", isError: false),
            .finished(error: nil),
        ])
    }

    func testToolResultsFillInTheirCallAndHiddenToolsStayOut() {
        var chat = ChatTranscript()
        chat.add(.user("widen it"))
        let lines = [
            #"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"s","name":"ToolSearch","input":{}}]}}"#,
            #"{"type":"assistant","message":{"content":[{"type":"tool_use","id":"t1","name":"WebSearch","input":{"query":"m3 nut"}}]}}"#,
            #"{"type":"user","message":{"content":[{"type":"tool_result","tool_use_id":"t1","is_error":true,"content":[{"type":"text","text":"blocked"},{"type":"image"}]}]}}"#,
            #"{"type":"assistant","message":{"content":[{"type":"text","text":"done"}]}}"#,
        ]
        for event in lines.flatMap(ChatStream.events(fromLine:)) { chat.apply(event) }
        XCTAssertEqual(chat.items.map(\.kind), [
            .user("widen it"),
            .tool(ToolCall(id: "t1", name: "WebSearch", detail: "m3 nut",
                           input: "{\n  \"query\" : \"m3 nut\"\n}", output: "blocked\n[image]", isError: true)),
            .assistant("done"),
        ])
        XCTAssertEqual(chat.items.map(\.id), [0, 1, 2])
    }

    func testAFailedResultCarriesItsReason() {
        let line = #"{"type":"result","subtype":"error_max_turns","is_error":true,"session_id":"s"}"#
        XCTAssertEqual(ChatStream.events(fromLine: line), [.finished(error: "error_max_turns")])
    }

    func testToolTitlePreservesUnderscoresInMcpToolName() {
        XCTAssertEqual(ChatStream.toolTitle("mcp__openvcad__orca_send_model"), "orca_send_model")
        XCTAssertEqual(ChatStream.toolTitle("mcp__openvcad__meshcheck"), "meshcheck")
        XCTAssertEqual(ChatStream.toolTitle("Edit"), "Edit")
    }

    func testArgumentsAllowOnlyFileToolsAndOpenVCADAndResume() {
        let args = ClaudeTurn.arguments(resume: "s-1", systemPrompt: "p", mcpConfig: "{}")
        XCTAssertEqual(args[args.firstIndex(of: "--permission-mode")! + 1], "dontAsk")
        XCTAssertEqual(args[args.firstIndex(of: "--allowedTools")! + 1], "Read,Edit,Write,Glob,Grep,WebSearch,WebFetch,mcp__openvcad__*")
        XCTAssertEqual(args[args.firstIndex(of: "--resume")! + 1], "s-1")
        XCTAssertFalse(ClaudeTurn.arguments(resume: nil, systemPrompt: "p", mcpConfig: nil).contains("--resume"))
    }

    func testArgumentsAppendUniqueExistingAdditionalDirectories() throws {
        let tempRoot = FileManager.default.temporaryDirectory
            .appendingPathComponent("add-dir-test-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempRoot, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempRoot) }

        let dirA = tempRoot.appendingPathComponent("a", isDirectory: true)
        let dirB = tempRoot.appendingPathComponent("b", isDirectory: true)
        let fileC = tempRoot.appendingPathComponent("c.ml")
        let missing = tempRoot.appendingPathComponent("missing", isDirectory: true)
        try FileManager.default.createDirectory(at: dirA, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: dirB, withIntermediateDirectories: true)
        try Data().write(to: fileC)

        let args = ClaudeTurn.arguments(
            resume: nil,
            systemPrompt: "p",
            mcpConfig: nil,
            additionalDirectories: [dirA, dirA.appendingPathComponent("."), dirB, fileC, missing]
        )

        var added: [String] = []
        for (index, arg) in args.enumerated() where arg == "--add-dir" && index + 1 < args.count {
            added.append(args[index + 1])
        }
        XCTAssertEqual(added, [dirA.standardizedFileURL.path, dirB.standardizedFileURL.path])
    }

    func testLocatePrefersTheOverrideThenKnownPlacesThenPath() {
        let home = URL(fileURLWithPath: "/h")
        XCTAssertEqual(
            ClaudeTurn.locate(environment: ["OPENVCAD_CLAUDE": "/o/claude"], home: home) { _ in false }?.path,
            "/o/claude")
        XCTAssertEqual(
            ClaudeTurn.locate(environment: ["PATH": "/p"], home: home) { $0 == "/h/.local/bin/claude" || $0 == "/p/claude" }?.path,
            "/h/.local/bin/claude")
        XCTAssertEqual(
            ClaudeTurn.locate(environment: ["PATH": "/a:/p"], home: home) { $0 == "/p/claude" }?.path,
            "/p/claude")
        XCTAssertNil(ClaudeTurn.locate(environment: [:], home: home) { _ in false })
    }

    func testAProcessThatPrintsNoResultFinishesWithItsStderr() throws {
        let defaults = UserDefaults(suiteName: "ClaudeSessionTests")!
        defaults.removePersistentDomain(forName: "ClaudeSessionTests")
        let script = FileManager.default.temporaryDirectory.appendingPathComponent("fake-claude-\(UUID()).sh")
        try """
        #!/bin/sh
        cat >/dev/null
        echo '{"type":"system","subtype":"init","session_id":"fake-1"}'
        echo 'not logged in' >&2
        exit 1
        """.write(to: script, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)

        let session = ClaudeSession(binary: script, defaults: defaults)
        let done = expectation(description: "finished")
        var events: [ChatEvent] = []
        try session.send("hello", in: FileManager.default.temporaryDirectory, systemPrompt: "p", mcpConfig: nil) {
            events.append($0)
            if case .finished = $0 { done.fulfill() }
        }
        wait(for: [done], timeout: 10)
        XCTAssertEqual(events, [.session("fake-1"), .finished(error: "not logged in")])
        XCTAssertEqual(session.sessionID, "fake-1")
    }

    func testSessionsAreIsolatedPerDocumentURLAndRekeyOnSave() throws {
        let suite = "ClaudeSessionIsolationTests"
        let defaults = UserDefaults(suiteName: suite)!
        defaults.removePersistentDomain(forName: suite)
        defer { defaults.removePersistentDomain(forName: suite) }

        let urlA = URL(fileURLWithPath: "/tmp/parts/bracket.ml")
        let urlADot = URL(fileURLWithPath: "/tmp/parts/./sub/../bracket.ml")
        let urlB = URL(fileURLWithPath: "/tmp/parts/lid.ml")
        XCTAssertEqual(ClaudeSession.key(for: urlA), ClaudeSession.key(for: urlADot))
        XCTAssertNotEqual(ClaudeSession.key(for: urlA), ClaudeSession.key(for: urlB))

        func makeFakeClaude(sessionID: String) throws -> URL {
            let script = FileManager.default.temporaryDirectory
                .appendingPathComponent("fake-claude-\(sessionID)-\(UUID()).sh")
            try """
            #!/bin/sh
            cat >/dev/null
            echo '{"type":"system","subtype":"init","session_id":"\(sessionID)"}'
            echo '{"type":"result","subtype":"success","is_error":false,"result":"ok"}'
            """.write(to: script, atomically: true, encoding: .utf8)
            try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)
            return script
        }

        let scriptA = try makeFakeClaude(sessionID: "sess-a")
        let scriptB = try makeFakeClaude(sessionID: "sess-b")
        defer {
            try? FileManager.default.removeItem(at: scriptA)
            try? FileManager.default.removeItem(at: scriptB)
        }

        let sessionA = ClaudeSession(binary: scriptA, defaults: defaults, key: ClaudeSession.key(for: urlA))
        let sessionB = ClaudeSession(binary: scriptB, defaults: defaults, key: ClaudeSession.key(for: urlB))

        let doneA = expectation(description: "done A")
        try sessionA.send("hi", in: FileManager.default.temporaryDirectory, systemPrompt: "p", mcpConfig: nil) {
            if case .finished = $0 { doneA.fulfill() }
        }
        let doneB = expectation(description: "done B")
        try sessionB.send("hi", in: FileManager.default.temporaryDirectory, systemPrompt: "p", mcpConfig: nil) {
            if case .finished = $0 { doneB.fulfill() }
        }
        wait(for: [doneA, doneB], timeout: 10)

        XCTAssertEqual(sessionA.sessionID, "sess-a")
        XCTAssertEqual(sessionB.sessionID, "sess-b")

        sessionA.reset()
        XCTAssertNil(sessionA.sessionID)
        XCTAssertEqual(sessionB.sessionID, "sess-b")

        let untitled = ClaudeSession(binary: scriptB, defaults: defaults, key: nil)
        XCTAssertNil(untitled.sessionID)
        untitled.rekey(ClaudeSession.key(for: urlB))
        XCTAssertEqual(untitled.sessionID, "sess-b")
    }

    func testUntitledSessionTracksSessionIDInMemoryUntilResetOrRekey() throws {
        let suite = "openvcad.tests.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }

        let argsFile = FileManager.default.temporaryDirectory
            .appendingPathComponent("fake-claude-args-\(UUID().uuidString).txt")
        let script = FileManager.default.temporaryDirectory
            .appendingPathComponent("fake-claude-mem-\(UUID().uuidString).sh")
        try """
        #!/bin/sh
        printf '%s\\n' "$@" >> "\(argsFile.path)"
        echo '{"type":"system","subtype":"init","session_id":"mem-sess-1"}'
        echo '{"type":"result","subtype":"success","is_error":false,"session_id":"mem-sess-1"}'
        """.write(to: script, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)
        defer {
            try? FileManager.default.removeItem(at: script)
            try? FileManager.default.removeItem(at: argsFile)
        }

        let session = ClaudeSession(binary: script, defaults: defaults, key: nil)
        XCTAssertNil(session.sessionID)

        let first = expectation(description: "first")
        try session.send("hi", in: FileManager.default.temporaryDirectory, systemPrompt: "p", mcpConfig: nil) {
            if case .finished = $0 { first.fulfill() }
        }
        wait(for: [first], timeout: 10)
        XCTAssertEqual(session.sessionID, "mem-sess-1")

        let second = expectation(description: "second")
        try session.send("again", in: FileManager.default.temporaryDirectory, systemPrompt: "p", mcpConfig: nil) {
            if case .finished = $0 { second.fulfill() }
        }
        wait(for: [second], timeout: 10)
        let args = try String(contentsOf: argsFile, encoding: .utf8)
        XCTAssertTrue(args.contains("mem-sess-1"))

        session.reset()
        XCTAssertNil(session.sessionID)

        let third = expectation(description: "third")
        try session.send("fresh", in: FileManager.default.temporaryDirectory, systemPrompt: "p", mcpConfig: nil) {
            if case .finished = $0 { third.fulfill() }
        }
        wait(for: [third], timeout: 10)
        XCTAssertEqual(session.sessionID, "mem-sess-1")

        let savedURL = URL(fileURLWithPath: "/tmp/saved.ocad")
        session.rekey(ClaudeSession.key(for: savedURL))
        XCTAssertNil(session.sessionID)
    }

    func testStreamInputArgumentsAndStdinPayloadForImages() throws {
        XCTAssertFalse(
            ClaudeTurn.arguments(resume: nil, systemPrompt: "p", mcpConfig: nil, streamInput: false)
                .contains("--input-format"))
        let streamArgs = ClaudeTurn.arguments(resume: nil, systemPrompt: "p", mcpConfig: nil, streamInput: true)
        XCTAssertEqual(streamArgs[streamArgs.firstIndex(of: "--input-format")! + 1], "stream-json")

        XCTAssertEqual(ClaudeTurn.stdinData(prompt: "hello", images: []), Data("hello".utf8))

        let image = ChatImage(data: Data([0x89, 0x50, 0x4E, 0x47]), mediaType: "image/png")
        let payloadData = try XCTUnwrap(ClaudeTurn.stdinData(prompt: "make this", images: [image]))
        XCTAssertEqual(payloadData.last, 0x0A)
        let json = try XCTUnwrap(
            JSONSerialization.jsonObject(with: payloadData.dropLast()) as? [String: Any])
        XCTAssertEqual(json["type"] as? String, "user")
        let message = try XCTUnwrap(json["message"] as? [String: Any])
        XCTAssertEqual(message["role"] as? String, "user")
        let content = try XCTUnwrap(message["content"] as? [[String: Any]])
        XCTAssertEqual(content.count, 2)
        XCTAssertEqual(content[0]["type"] as? String, "image")
        let source = try XCTUnwrap(content[0]["source"] as? [String: Any])
        XCTAssertEqual(source["type"] as? String, "base64")
        XCTAssertEqual(source["media_type"] as? String, "image/png")
        XCTAssertEqual(source["data"] as? String, image.data.base64EncodedString())
        XCTAssertEqual(content[1]["type"] as? String, "text")
        XCTAssertEqual(content[1]["text"] as? String, "make this")

        let imageOnlyData = try XCTUnwrap(ClaudeTurn.stdinData(prompt: "", images: [image]))
        let imageOnlyJSON = try XCTUnwrap(
            JSONSerialization.jsonObject(with: imageOnlyData.dropLast()) as? [String: Any])
        let imageOnlyContent = try XCTUnwrap(
            (imageOnlyJSON["message"] as? [String: Any])?["content"] as? [[String: Any]])
        XCTAssertEqual(imageOnlyContent.count, 1)
        XCTAssertEqual(imageOnlyContent[0]["type"] as? String, "image")
    }

    func testSendWithImagesUsesStreamInputAndWritesJSONToStdin() throws {
        let suite = "openvcad.tests.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }

        let stdinFile = FileManager.default.temporaryDirectory
            .appendingPathComponent("fake-claude-stdin-\(UUID().uuidString).json")
        let argsFile = FileManager.default.temporaryDirectory
            .appendingPathComponent("fake-claude-img-args-\(UUID().uuidString).txt")
        let script = FileManager.default.temporaryDirectory
            .appendingPathComponent("fake-claude-img-\(UUID().uuidString).sh")
        try """
        #!/bin/sh
        printf '%s\\n' "$@" > "\(argsFile.path)"
        cat > "\(stdinFile.path)"
        echo '{"type":"system","subtype":"init","session_id":"img-1"}'
        echo '{"type":"result","subtype":"success","is_error":false,"result":"ok"}'
        """.write(to: script, atomically: true, encoding: .utf8)
        try FileManager.default.setAttributes([.posixPermissions: 0o755], ofItemAtPath: script.path)
        defer {
            try? FileManager.default.removeItem(at: script)
            try? FileManager.default.removeItem(at: argsFile)
            try? FileManager.default.removeItem(at: stdinFile)
        }

        let session = ClaudeSession(binary: script, defaults: defaults)
        let image = ChatImage(data: Data([1, 2, 3]), mediaType: "image/jpeg")
        let done = expectation(description: "finished")
        try session.send("look", images: [image], in: FileManager.default.temporaryDirectory, systemPrompt: "p", mcpConfig: nil) {
            if case .finished = $0 { done.fulfill() }
        }
        wait(for: [done], timeout: 10)

        let args = try String(contentsOf: argsFile, encoding: .utf8)
        XCTAssertTrue(args.contains("--input-format\nstream-json"))
        let stdinText = try String(contentsOf: stdinFile, encoding: .utf8)
        XCTAssertTrue(stdinText.contains("\"type\":\"image\""))
        XCTAssertTrue(stdinText.contains("\"text\":\"look\""))
    }

    func testFromJSONLRestoresActiveBranchAndSkipsMetaAndSidechain() {
        let imageBase64 = Data([0x89, 0x50, 0x4E, 0x47]).base64EncodedString()
        let jsonl = """
        {"type":"summary","summary":"old summary","leafUuid":"u-1"}
        {"type":"user","uuid":"u-meta","isMeta":true,"message":{"role":"user","content":"harness prompt"}}
        {"type":"user","uuid":"u-1","parentUuid":null,"message":{"role":"user","content":"make a box"}}
        {"type":"assistant","uuid":"a-dead","parentUuid":"u-1","message":{"role":"assistant","content":[{"type":"text","text":"abandoned reply"}]}}
        {"type":"assistant","uuid":"a-1","parentUuid":"u-1","message":{"role":"assistant","content":[{"type":"tool_use","id":"t1","name":"Edit","input":{"file_path":"/m/box.ml"}}]}}
        {"type":"user","uuid":"u-side","parentUuid":"a-1","isSidechain":true,"message":{"role":"user","content":"sidechain"}}
        {"type":"user","uuid":"u-2","parentUuid":"a-1","message":{"role":"user","content":[{"type":"tool_result","tool_use_id":"t1","content":"updated"}]}}
        {"type":"assistant","uuid":"a-2","parentUuid":"u-2","message":{"role":"assistant","content":[{"type":"text","text":"Done."}]}}
        {"type":"user","uuid":"u-3","parentUuid":"a-2","message":{"role":"user","content":[{"type":"image","source":{"type":"base64","media_type":"image/png","data":"\(imageBase64)"}},{"type":"text","text":"check this"}]}}
        not-json
        """

        let transcript = ChatTranscript.fromJSONL(jsonl)
        XCTAssertEqual(transcript.items.count, 4)
        XCTAssertEqual(transcript.items[0].kind, .user("make a box"))
        XCTAssertEqual(
            transcript.items[1].kind,
            .tool(ToolCall(
                id: "t1", name: "Edit", detail: "box.ml",
                input: "{\n  \"file_path\" : \"/m/box.ml\"\n}", output: "updated", isError: false)))
        XCTAssertEqual(transcript.items[2].kind, .assistant("Done."))
        if case .user(let text, let images) = transcript.items[3].kind {
            XCTAssertEqual(text, "check this")
            XCTAssertEqual(images.count, 1)
            XCTAssertEqual(images[0].mediaType, "image/png")
            XCTAssertEqual(images[0].data, Data([0x89, 0x50, 0x4E, 0x47]))
        } else {
            XCTFail("Expected user item with image")
        }
    }

    func testLoadTranscriptFindsEncodedProjectDirectoryAndFallsBackToScan() throws {
        let suite = "openvcad.tests.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }

        let root = FileManager.default.temporaryDirectory.appendingPathComponent("claude-projects-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: root) }

        let docDir = URL(fileURLWithPath: "/tmp/models/gearbox")
        let key = ClaudeSession.key(for: docDir.appendingPathComponent("gear.ml"))
        defaults.set("sess-123", forKey: key)

        let session = ClaudeSession(binary: URL(fileURLWithPath: "/usr/bin/true"), defaults: defaults, key: key)
        XCTAssertNil(session.loadTranscript(in: docDir, projectsRoot: root))

        let encodedDir = root.appendingPathComponent(ClaudeSession.projectDirectoryName(for: docDir))
        try FileManager.default.createDirectory(at: encodedDir, withIntermediateDirectories: true)
        let jsonlFile = encodedDir.appendingPathComponent("sess-123.jsonl")
        try #"{"type":"user","uuid":"u1","message":{"role":"user","content":"hello"}}"#
            .appending("\n")
            .write(to: jsonlFile, atomically: true, encoding: .utf8)

        let loaded = session.loadTranscript(in: docDir, projectsRoot: root)
        XCTAssertEqual(loaded?.items.map(\.kind), [.user("hello")])

        let movedLoaded = session.loadTranscript(in: URL(fileURLWithPath: "/tmp/somewhere-else"), projectsRoot: root)
        XCTAssertEqual(movedLoaded?.items.map(\.kind), [.user("hello")])
    }

    func testRenamePathsAndToolCallLookupAndMigrateKey() {
        let valid = #"{"ok":true,"old_path":"/a/Untitled.ml","new_path":"/a/bracket.ml","name":"bracket.ml"}"#
        let parsed = ChatStream.renamePaths(from: valid)
        XCTAssertEqual(parsed?.oldURL.path, "/a/Untitled.ml")
        XCTAssertEqual(parsed?.newURL.path, "/a/bracket.ml")
        XCTAssertNil(ChatStream.renamePaths(from: #"{"ok":false}"#))
        XCTAssertNil(ChatStream.renamePaths(from: "not json"))

        var transcript = ChatTranscript()
        transcript.apply(.tool(id: "t-rename", name: "rename", detail: "Untitled.ml", input: "{}"))
        XCTAssertEqual(transcript.toolCall(id: "t-rename")?.name, "rename")
        XCTAssertNil(transcript.toolCall(id: "missing"))

        let suite = "openvcad.tests.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }

        let oldKey = ClaudeSession.key(for: URL(fileURLWithPath: "/a/Untitled.ml"))
        let newKey = ClaudeSession.key(for: URL(fileURLWithPath: "/a/bracket.ml"))
        defaults.set("sess-rename", forKey: oldKey)

        let session = ClaudeSession(binary: URL(fileURLWithPath: "/usr/bin/true"), defaults: defaults, key: oldKey)
        session.migrateKey(to: newKey)

        XCTAssertEqual(session.sessionID, "sess-rename")
        XCTAssertEqual(defaults.string(forKey: newKey), "sess-rename")
        XCTAssertNil(defaults.string(forKey: oldKey))
    }
}
