import XCTest
@testable import OpenVCADKit

final class ProjectIndexTests: XCTestCase {
    func testAllSessionIDsFiltersPrefixAndStandardizesPaths() {
        let suite = "openvcad.tests.allSessionIDs.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }

        defaults.set("sess-1", forKey: "openvcad.chatSession./tmp/parts/./box.ml")
        defaults.set("sess-2", forKey: "openvcad.chatSession./tmp/parts/lid.scad")
        defaults.set("other", forKey: "openvcad.recents")
        defaults.set("", forKey: "openvcad.chatSession./tmp/parts/empty.ml")

        let sessions = ClaudeSession.allSessionIDs(defaults: defaults)
        XCTAssertEqual(sessions, [
            "/tmp/parts/box.ml": "sess-1",
            "/tmp/parts/lid.scad": "sess-2",
        ])
    }

    func testBuildMergesOpenRecentsAndSessionFilesWithTranscriptResolution() throws {
        let suite = "openvcad.tests.projectIndex.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        defer { defaults.removePersistentDomain(forName: suite) }

        let tempRoot = FileManager.default.temporaryDirectory
            .appendingPathComponent("project-index-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: tempRoot, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tempRoot) }

        let projectsDir = tempRoot.appendingPathComponent("models", isDirectory: true)
        try FileManager.default.createDirectory(at: projectsDir, withIntermediateDirectories: true)
        let openSavedURL = projectsDir.appendingPathComponent("bracket.ml")
        let openEditedURL = projectsDir.appendingPathComponent("plate.scad")
        let scratchURL = tempRoot.appendingPathComponent("Untitled.ml")
        let recentOnlyURL = projectsDir.appendingPathComponent("recent.ml")
        let sessionOnlyURL = projectsDir.appendingPathComponent("old.ml")
        let missingRecentURL = projectsDir.appendingPathComponent("missing.ml")
        let missingSessionURL = projectsDir.appendingPathComponent("deleted.ml")

        for url in [openSavedURL, openEditedURL, scratchURL, recentOnlyURL, sessionOnlyURL] {
            try "cube ~size:(v 1. 1. 1.) ()".write(to: url, atomically: true, encoding: .utf8)
        }

        defaults.set("sess-bracket", forKey: ClaudeSession.key(for: openSavedURL))
        defaults.set("sess-old", forKey: ClaudeSession.key(for: sessionOnlyURL))
        defaults.set("sess-deleted", forKey: ClaudeSession.key(for: missingSessionURL))

        let claudeProjectsRoot = tempRoot.appendingPathComponent("claude-projects", isDirectory: true)
        let encodedProjectDir = claudeProjectsRoot.appendingPathComponent(
            ClaudeSession.projectDirectoryName(for: projectsDir), isDirectory: true)
        try FileManager.default.createDirectory(at: encodedProjectDir, withIntermediateDirectories: true)
        let bracketTranscript = encodedProjectDir.appendingPathComponent("sess-bracket.jsonl")
        let oldTranscript = encodedProjectDir.appendingPathComponent("sess-old.jsonl")
        try "{}\n".write(to: bracketTranscript, atomically: true, encoding: .utf8)
        try "{}\n".write(to: oldTranscript, atomically: true, encoding: .utf8)

        let openDocs = [
            OpenDocumentSnapshot(
                path: openSavedURL.path,
                name: "bracket.ml",
                language: .openvcad,
                isActive: true,
                isEdited: false,
                isScratch: false,
                buffer: "should not appear"
            ),
            OpenDocumentSnapshot(
                path: openEditedURL.path,
                name: "plate.scad",
                language: .openscad,
                isActive: false,
                isEdited: true,
                isScratch: false,
                buffer: "cube([2, 2, 2]);"
            ),
            OpenDocumentSnapshot(
                path: scratchURL.path,
                name: "Untitled.ml",
                language: .openvcad,
                isActive: false,
                isEdited: false,
                isScratch: true,
                buffer: "sphere ~radius:5. ()"
            ),
        ]

        let snapshot = ProjectIndex.build(
            openDocuments: openDocs,
            recentURLs: [openSavedURL, recentOnlyURL, missingRecentURL],
            defaults: defaults,
            projectsRoot: claudeProjectsRoot
        )

        XCTAssertEqual(snapshot.version, 1)
        XCTAssertFalse(snapshot.updatedAt.isEmpty)
        XCTAssertEqual(snapshot.projects.count, 5)

        let byPath = Dictionary(uniqueKeysWithValues: snapshot.projects.map { ($0.path, $0) })

        let bracket = try XCTUnwrap(byPath[openSavedURL.standardizedFileURL.path])
        XCTAssertTrue(bracket.open)
        XCTAssertTrue(bracket.active)
        XCTAssertFalse(bracket.isEdited)
        XCTAssertFalse(bracket.isScratch)
        XCTAssertTrue(bracket.recent)
        XCTAssertEqual(bracket.language, "openvcad")
        XCTAssertEqual(bracket.sessionID, "sess-bracket")
        XCTAssertEqual(bracket.transcriptPath, bracketTranscript.path)
        XCTAssertNil(bracket.buffer)

        let plate = try XCTUnwrap(byPath[openEditedURL.standardizedFileURL.path])
        XCTAssertTrue(plate.open)
        XCTAssertFalse(plate.active)
        XCTAssertTrue(plate.isEdited)
        XCTAssertFalse(plate.isScratch)
        XCTAssertFalse(plate.recent)
        XCTAssertEqual(plate.language, "openscad")
        XCTAssertEqual(plate.buffer, "cube([2, 2, 2]);")

        let scratch = try XCTUnwrap(byPath[scratchURL.standardizedFileURL.path])
        XCTAssertTrue(scratch.open)
        XCTAssertTrue(scratch.isScratch)
        XCTAssertEqual(scratch.buffer, "sphere ~radius:5. ()")

        let recent = try XCTUnwrap(byPath[recentOnlyURL.standardizedFileURL.path])
        XCTAssertFalse(recent.open)
        XCTAssertFalse(recent.active)
        XCTAssertTrue(recent.recent)
        XCTAssertNil(recent.sessionID)
        XCTAssertNil(recent.buffer)

        let old = try XCTUnwrap(byPath[sessionOnlyURL.standardizedFileURL.path])
        XCTAssertFalse(old.open)
        XCTAssertFalse(old.recent)
        XCTAssertEqual(old.sessionID, "sess-old")
        XCTAssertEqual(old.transcriptPath, oldTranscript.path)
        XCTAssertNil(old.buffer)

        XCTAssertNil(byPath[missingRecentURL.standardizedFileURL.path])
        XCTAssertNil(byPath[missingSessionURL.standardizedFileURL.path])
    }

    func testWriteCreatesParentDirectoriesAndEncodesSnakeCaseKeys() throws {
        let tempRoot = FileManager.default.temporaryDirectory
            .appendingPathComponent("project-index-write-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: tempRoot) }

        let targetURL = tempRoot.appendingPathComponent("nested/dir/projects-index.json")
        let entry = ProjectIndexEntry(
            path: "/tmp/box.ml",
            name: "box.ml",
            language: "openvcad",
            open: true,
            active: true,
            isEdited: true,
            isScratch: false,
            recent: true,
            sessionID: "sess-1",
            transcriptPath: "/tmp/sess-1.jsonl",
            buffer: "cube ~size:(v 10. 10. 10.) ()"
        )
        let snapshot = ProjectIndexSnapshot(updatedAt: "2026-12-01T00:00:00Z", projects: [entry])

        try ProjectIndex.write(snapshot, to: targetURL)

        let data = try Data(contentsOf: targetURL)
        let jsonObject = try XCTUnwrap(try JSONSerialization.jsonObject(with: data) as? [String: Any])
        XCTAssertEqual(jsonObject["version"] as? Int, 1)
        XCTAssertEqual(jsonObject["updated_at"] as? String, "2026-12-01T00:00:00Z")
        let projects = try XCTUnwrap(jsonObject["projects"] as? [[String: Any]])
        XCTAssertEqual(projects.count, 1)
        XCTAssertEqual(projects[0]["is_edited"] as? Bool, true)
        XCTAssertEqual(projects[0]["is_scratch"] as? Bool, false)
        XCTAssertEqual(projects[0]["session_id"] as? String, "sess-1")
        XCTAssertEqual(projects[0]["transcript_path"] as? String, "/tmp/sess-1.jsonl")

        let decoded = try JSONDecoder().decode(ProjectIndexSnapshot.self, from: data)
        XCTAssertEqual(decoded, snapshot)
    }
}
