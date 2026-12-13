import AppKit
import Testing

@testable import CuveeKit

/// Counts the presses of the buttons it is the target of.
@MainActor
private final class Presses: NSObject {
    var count = 0
    @objc func press() { count += 1 }
}

/// A window holding `text`, focused, and a button answering `key`, as a
/// sheet's Agree answers Return and its Cancel Esc.
@MainActor
private func sheet(with text: NSTextView, buttonKey key: String) -> (NSWindow, Presses) {
    let window = NSWindow(
        contentRect: NSRect(x: 0, y: 0, width: 300, height: 200), styleMask: [.titled], backing: .buffered,
        defer: true)
    let presses = Presses()
    let button = NSButton(title: "Answer", target: presses, action: #selector(Presses.press))
    button.keyEquivalent = key
    text.isEditable = false
    text.isSelectable = true
    text.string = "Made-up licence"
    let stack = NSStackView(views: [text, button])
    stack.orientation = .vertical
    window.contentView = stack
    window.makeFirstResponder(text)
    return (window, presses)
}

@MainActor
private func press(_ key: String, keyCode: UInt16, in text: NSTextView, of window: NSWindow) throws {
    let event = NSEvent.keyEvent(
        with: .keyDown, location: .zero, modifierFlags: [], timestamp: 0, windowNumber: window.windowNumber,
        context: nil, characters: key, charactersIgnoringModifiers: key, isARepeat: false, keyCode: keyCode)
    text.keyDown(with: try #require(event))
}

/// Return, the keypad's Enter and Esc, with their key codes.
private let buttonKeys: [(key: String, keyCode: UInt16)] = [("\r", 36), ("\u{3}", 76), ("\u{1b}", 53)]

@Test(arguments: buttonKeys)
@MainActor func aKeyTheSheetsButtonsAnswerReachesThemFromTheTextAndLeavesItFocused(key: String, keyCode: UInt16) throws
{
    let text = SheetTextView(frame: NSRect(x: 0, y: 0, width: 200, height: 100))
    let (window, presses) = sheet(with: text, buttonKey: key)
    try press(key, keyCode: keyCode, in: text, of: window)
    #expect(presses.count == 1)
    #expect(window.firstResponder === text)
}

/// Another key stays with the text, where a button answering it is not
/// pressed.
@Test @MainActor func otherKeysStayWithTheText() throws {
    let text = SheetTextView(frame: NSRect(x: 0, y: 0, width: 200, height: 100))
    let (window, presses) = sheet(with: text, buttonKey: "a")
    try press("a", keyCode: 0, in: text, of: window)
    #expect(presses.count == 0)
}

/// The sheet's text is one: what makes Return answer the sheet.
@Test @MainActor func theSheetsScrollingTextIsOne() {
    #expect(SheetTextView.scrollableTextView().documentView is SheetTextView)
}
