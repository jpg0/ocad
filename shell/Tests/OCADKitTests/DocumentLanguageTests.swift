import XCTest
@testable import OCADKit

final class DocumentLanguageTests: XCTestCase {
    func testExtensionsAndNames() {
        XCTAssertEqual(DocumentLanguage.ocad.fileExtension, "ocad")
        XCTAssertEqual(DocumentLanguage.openscad.fileExtension, "scad")
        XCTAssertEqual(DocumentLanguage.ocad.displayName, "OCAD")
        XCTAssertEqual(DocumentLanguage.openscad.displayName, "OpenSCAD")
        XCTAssertEqual(DocumentLanguage.ocad.defaultName, "Untitled.ocad")
        XCTAssertEqual(DocumentLanguage.openscad.defaultName, "Untitled.scad")
    }

    func testLanguageIsDecidedByExtension() {
        XCTAssertEqual(DocumentLanguage.of(URL(fileURLWithPath: "/a/part.scad")), .openscad)
        XCTAssertEqual(DocumentLanguage.of(URL(fileURLWithPath: "/a/part.ocad")), .ocad)
        XCTAssertEqual(DocumentLanguage.of(URL(fileURLWithPath: "/a/part.ml")), .ocad)
        XCTAssertEqual(DocumentLanguage.of(URL(fileURLWithPath: "/a/notes.txt")), .ocad)
        XCTAssertEqual(DocumentLanguage.of(URL(fileURLWithPath: "/a/PART.SCAD")), .openscad)
        XCTAssertEqual(DocumentLanguage.of(URL(fileURLWithPath: "/a/part")), .ocad)
        XCTAssertEqual(DocumentLanguage.of(nil), .ocad)
    }
}
