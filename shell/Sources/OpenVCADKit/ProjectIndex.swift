import Foundation

public struct OpenDocumentSnapshot: Equatable {
    public let path: String
    public let name: String
    public let language: DocumentLanguage
    public let isActive: Bool
    public let isEdited: Bool
    public let isScratch: Bool
    public let buffer: String?

    public init(
        path: String,
        name: String,
        language: DocumentLanguage,
        isActive: Bool,
        isEdited: Bool,
        isScratch: Bool,
        buffer: String? = nil
    ) {
        self.path = path
        self.name = name
        self.language = language
        self.isActive = isActive
        self.isEdited = isEdited
        self.isScratch = isScratch
        self.buffer = buffer
    }
}

public typealias ProjectIndexInput = OpenDocumentSnapshot

public struct ProjectIndexEntry: Codable, Equatable {
    public let path: String
    public let name: String
    public let language: String
    public let open: Bool
    public let active: Bool
    public let isEdited: Bool
    public let isScratch: Bool
    public let recent: Bool
    public let sessionID: String?
    public let transcriptPath: String?
    public let buffer: String?

    enum CodingKeys: String, CodingKey {
        case path
        case name
        case language
        case open
        case active
        case isEdited = "is_edited"
        case isScratch = "is_scratch"
        case recent
        case sessionID = "session_id"
        case transcriptPath = "transcript_path"
        case buffer
    }

    public init(
        path: String,
        name: String,
        language: String,
        open: Bool,
        active: Bool,
        isEdited: Bool,
        isScratch: Bool,
        recent: Bool,
        sessionID: String?,
        transcriptPath: String?,
        buffer: String?
    ) {
        self.path = path
        self.name = name
        self.language = language
        self.open = open
        self.active = active
        self.isEdited = isEdited
        self.isScratch = isScratch
        self.recent = recent
        self.sessionID = sessionID
        self.transcriptPath = transcriptPath
        self.buffer = buffer
    }
}

public struct ProjectIndexSnapshot: Codable, Equatable {
    public let version: Int
    public let updatedAt: String
    public let projects: [ProjectIndexEntry]

    enum CodingKeys: String, CodingKey {
        case version
        case updatedAt = "updated_at"
        case projects
    }

    public init(version: Int = 1, updatedAt: String, projects: [ProjectIndexEntry]) {
        self.version = version
        self.updatedAt = updatedAt
        self.projects = projects
    }
}

public enum ProjectIndex {
    public static var defaultURL: URL {
        let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
            ?? FileManager.default.temporaryDirectory
        return base.appendingPathComponent("OpenVCAD/projects-index.json")
    }

    public static func build(
        openDocuments: [OpenDocumentSnapshot],
        recentURLs: [URL],
        defaults: UserDefaults = .standard,
        projectsRoot: URL = ClaudeSession.defaultProjectsDirectory,
        fileManager: FileManager = .default
    ) -> ProjectIndexSnapshot {
        let sessionIDs = ClaudeSession.allSessionIDs(defaults: defaults)
        let recentPaths = Set(
            recentURLs
                .map { $0.standardizedFileURL.path }
                .filter { fileManager.fileExists(atPath: $0) }
        )

        var entries: [ProjectIndexEntry] = []
        var seen: Set<String> = []

        func transcriptPath(for sessionID: String?, filePath: String) -> String? {
            guard let sessionID else { return nil }
            let directory = URL(fileURLWithPath: filePath).deletingLastPathComponent()
            return ClaudeSession.transcriptFileURL(
                sessionID: sessionID, directory: directory, projectsRoot: projectsRoot, fileManager: fileManager
            )?.path
        }

        for doc in openDocuments {
            let path = URL(fileURLWithPath: doc.path).standardizedFileURL.path
            guard seen.insert(path).inserted else { continue }
            let sessionID = sessionIDs[path]
            entries.append(ProjectIndexEntry(
                path: path,
                name: doc.name,
                language: doc.language.rawValue,
                open: true,
                active: doc.isActive,
                isEdited: doc.isEdited,
                isScratch: doc.isScratch,
                recent: recentPaths.contains(path),
                sessionID: sessionID,
                transcriptPath: transcriptPath(for: sessionID, filePath: path),
                buffer: (doc.isEdited || doc.isScratch) ? doc.buffer : nil
            ))
        }

        for url in recentURLs {
            let standardized = url.standardizedFileURL
            let path = standardized.path
            guard fileManager.fileExists(atPath: path), seen.insert(path).inserted else { continue }
            let sessionID = sessionIDs[path]
            entries.append(ProjectIndexEntry(
                path: path,
                name: standardized.lastPathComponent,
                language: DocumentLanguage.of(standardized).rawValue,
                open: false,
                active: false,
                isEdited: false,
                isScratch: false,
                recent: true,
                sessionID: sessionID,
                transcriptPath: transcriptPath(for: sessionID, filePath: path),
                buffer: nil
            ))
        }

        for path in sessionIDs.keys.sorted() {
            guard fileManager.fileExists(atPath: path), seen.insert(path).inserted else { continue }
            let url = URL(fileURLWithPath: path)
            let sessionID = sessionIDs[path]
            entries.append(ProjectIndexEntry(
                path: path,
                name: url.lastPathComponent,
                language: DocumentLanguage.of(url).rawValue,
                open: false,
                active: false,
                isEdited: false,
                isScratch: false,
                recent: false,
                sessionID: sessionID,
                transcriptPath: transcriptPath(for: sessionID, filePath: path),
                buffer: nil
            ))
        }

        let formatter = ISO8601DateFormatter()
        return ProjectIndexSnapshot(
            version: 1,
            updatedAt: formatter.string(from: Date()),
            projects: entries
        )
    }

    public static func write(
        _ snapshot: ProjectIndexSnapshot,
        to url: URL,
        fileManager: FileManager = .default
    ) throws {
        let parent = url.deletingLastPathComponent()
        try fileManager.createDirectory(at: parent, withIntermediateDirectories: true)
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.prettyPrinted, .sortedKeys, .withoutEscapingSlashes]
        let data = try encoder.encode(snapshot)
        try data.write(to: url, options: .atomic)
    }
}
