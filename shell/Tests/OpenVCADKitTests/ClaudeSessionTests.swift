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
            .tool(name: "Edit", detail: "box.ocad"),
            .tool(name: "meshcheck", detail: nil),
            .finished(error: nil),
        ])
    }

    func testAFailedResultCarriesItsReason() {
        let line = #"{"type":"result","subtype":"error_max_turns","is_error":true,"session_id":"s"}"#
        XCTAssertEqual(ChatStream.events(fromLine: line), [.finished(error: "error_max_turns")])
    }

    func testArgumentsAllowOnlyFileToolsAndOpenVCADAndResume() {
        let args = ClaudeTurn.arguments(resume: "s-1", systemPrompt: "p", mcpConfig: "{}")
        XCTAssertEqual(args[args.firstIndex(of: "--permission-mode")! + 1], "dontAsk")
        XCTAssertEqual(args[args.firstIndex(of: "--allowedTools")! + 1], "Read,Edit,Write,Glob,Grep,WebSearch,WebFetch,mcp__openvcad__*")
        XCTAssertEqual(args[args.firstIndex(of: "--resume")! + 1], "s-1")
        XCTAssertFalse(ClaudeTurn.arguments(resume: nil, systemPrompt: "p", mcpConfig: nil).contains("--resume"))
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
}
