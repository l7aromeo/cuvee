import CuveeIdentifiers
import XCTest

/// A CrossOver of a build Cuvee does not know yet: each part it leaves as
/// shipped is said once, in plain words, with the engine's reason kept for
/// the Log.
final class UnsupportedBuildTests: UITestCase {
    static let wine = "CrossOver 27.1's Wine: not supported yet, left as shipped."
    static let d3dmetal = "D3DMetal 3.0 (apple_gptk3): not supported yet, left as shipped."
    static let nvapi = "DXMT's NVAPI: not supported yet, left as shipped. It tells games RTX 4090."

    func testEachPartLeftAsShippedIsSaidOnceInPlainWords() throws {
        let app = try launchListed(["--sample=unsupportedBuild"], runners: ["CrossOver"])
        app.buttons.labeled("CrossOver").click()
        let card = app.descendants(matching: .any).identified(AccessibilityID.runnerGamesSee)
        XCTAssertTrue(card.waitForExistence(timeout: Self.timeout))
        let texts = card.staticTexts
        XCTAssertTrue(texts.showing(Self.nvapi).waitForExistence(timeout: Self.timeout))

        // One line per part, each once, though D3DMetal's DXGI and NVAPI
        // read one file and the DXMT bottle loads the runner's NVAPI.
        let lines = texts.allElementsBoundByIndex.compactMap { $0.value as? String }
        let plain = lines.filter { $0.contains("not supported yet") }
        XCTAssertEqual(plain, [Self.wine, Self.d3dmetal, Self.nvapi])
        // What DXMT's NVAPI tells is on its line only.
        XCTAssertEqual(lines.filter { $0.contains("It tells games RTX 4090") }, [Self.nvapi])
        // The engine's reasons, with their offsets, stay out of the card.
        XCTAssertEqual(lines.filter { $0.contains("0x") }, [])

        // The runner's row says its Wine in the same line.
        let wine = app.staticTexts.matching(NSPredicate(format: "value == %@", Self.wine))
        XCTAssertEqual(wine.count, 2, "the GPU identity row does not say the card's line")
    }
}
