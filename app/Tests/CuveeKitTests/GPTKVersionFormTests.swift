import Testing

@testable import CuveeKit

// CrossOver's D3DMetal names its version as CodeWeavers write it; the window
// shows Apple's form, as the picker lists it, so one version never reads two
// ways.

@Test(arguments: [
    ("4.0b3", "4.0 beta 3"),
    ("4.0b12", "4.0 beta 12"),
    ("4b1", "4 beta 1"),
    ("4.0.1b2", "4.0.1 beta 2"),
])
func aCodeWeaversBetaReadsAsApplesBeta(_ read: String, _ shown: String) {
    #expect(GPTKVersion.applesForm(of: read) == shown)
}

@Test(arguments: ["3.0", "4.0 beta 3", "4.0b", "b3", "4.0b3x", ".0b3", "4..0b3", "4.0bb3", "4.0B3", ""])
func aVersionInAnyOtherShapeIsShownAsRead(_ read: String) {
    #expect(GPTKVersion.applesForm(of: read) == read)
}
