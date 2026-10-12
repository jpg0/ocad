import XCTest
@testable import OpenVCADKit

/// Reading and writing a Model's source as a UTF-8 `.ml` file.
final class ModelFileTests: XCTestCase {
    private var url: URL!

    override func setUp() {
        super.setUp()
        url = FileManager.default.temporaryDirectory
            .appendingPathComponent("\(UUID().uuidString).ml")
    }

    override func tearDown() {
        try? FileManager.default.removeItem(at: url)
        super.tearDown()
    }

    func testNewModelsAreNamedOcad() {
        XCTAssertEqual(ModelFile.fileExtension, "ocad")
        XCTAssertEqual(ModelFile.defaultName, "Untitled.ocad")
    }

    func testRoundTrip() throws {
        let source = """
        (* A Model. *)
        cube ~size:(v 20. 20. 20.) ()
        -- cylinder ~radius:5. ~height:40. ()
        """
        try ModelFile.write(source, to: url)
        XCTAssertEqual(try ModelFile.read(url), source)
    }

    func testWritingReplacesAnExistingFile() throws {
        try ModelFile.write("first", to: url)
        try ModelFile.write("second", to: url)
        XCTAssertEqual(try ModelFile.read(url), "second")
    }

    func testReadingAFileThatIsNotUTF8Throws() throws {
        try Data([0xFF, 0xFE, 0x00]).write(to: url)
        XCTAssertThrowsError(try ModelFile.read(url)) { error in
            XCTAssertEqual("\(error)", "\(url.lastPathComponent) is not UTF-8 text")
        }
    }

    func testReadingAMissingFileThrows() {
        XCTAssertThrowsError(try ModelFile.read(url))
    }
}
