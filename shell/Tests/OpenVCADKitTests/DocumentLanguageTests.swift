import XCTest
@testable import OpenVCADKit

final class DocumentLanguageTests: XCTestCase {
    func testExtensionsAndNames() {
        XCTAssertEqual(DocumentLanguage.openvcad.fileExtension, "ocad")
        XCTAssertEqual(DocumentLanguage.openscad.fileExtension, "scad")
        XCTAssertEqual(DocumentLanguage.openvcad.displayName, "OpenVCAD")
        XCTAssertEqual(DocumentLanguage.openscad.displayName, "OpenSCAD")
        XCTAssertEqual(DocumentLanguage.openvcad.defaultName, "Untitled.ocad")
        XCTAssertEqual(DocumentLanguage.openscad.defaultName, "Untitled.scad")
    }

    func testLanguageIsDecidedByExtension() {
        XCTAssertEqual(DocumentLanguage.of(URL(fileURLWithPath: "/a/part.scad")), .openscad)
        XCTAssertEqual(DocumentLanguage.of(URL(fileURLWithPath: "/a/part.ocad")), .openvcad)
        XCTAssertEqual(DocumentLanguage.of(URL(fileURLWithPath: "/a/part.ml")), .openvcad)
        XCTAssertEqual(DocumentLanguage.of(URL(fileURLWithPath: "/a/notes.txt")), .openvcad)
        XCTAssertEqual(DocumentLanguage.of(URL(fileURLWithPath: "/a/PART.SCAD")), .openscad)
        XCTAssertEqual(DocumentLanguage.of(URL(fileURLWithPath: "/a/part")), .openvcad)
        XCTAssertEqual(DocumentLanguage.of(nil), .openvcad)
    }
}
