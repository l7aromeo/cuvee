// Presses sidebar rows of Cuvee's window through the accessibility API, as
// VoiceOver does, and checks that each press selects its row.
//
// Usage: ax-probe <path to the Cuvee executable> <row label>...
//
// It launches the executable with --sample, so no runner or bottle is
// touched, presses each row named in turn and quits the app. It exits 1 when
// a row is missing, offers no press action or is not selected after it, and
// 2 when it cannot run: the process running it must be trusted under
// Privacy & Security > Accessibility.

import AppKit
import ApplicationServices

/// How long the app gets to show its window, and each row in it.
let windowWait: TimeInterval = 20
/// How long a pressed row gets to become the selected one.
let selectionWait: TimeInterval = 2
/// How often a wait looks again.
let poll: TimeInterval = 0.2
/// The accessibility label the sidebar's container carries.
let sidebarLabel = "Sidebar"

func fail(_ message: String, code: Int32) -> Never {
    FileHandle.standardError.write(Data("ax-probe: \(message)\n".utf8))
    exit(code)
}

func attribute(_ element: AXUIElement, _ name: String) -> AnyObject? {
    var value: AnyObject?
    return AXUIElementCopyAttributeValue(element, name as CFString, &value) == .success ? value : nil
}

func children(_ element: AXUIElement) -> [AXUIElement] {
    attribute(element, kAXChildrenAttribute) as? [AXUIElement] ?? []
}

func label(_ element: AXUIElement) -> String? {
    attribute(element, kAXDescriptionAttribute) as? String
}

/// The first element under `root`, itself included, that `matches`.
func first(under root: AXUIElement, where matches: (AXUIElement) -> Bool) -> AXUIElement? {
    if matches(root) { return root }
    for child in children(root) {
        if let found = first(under: child, where: matches) { return found }
    }
    return nil
}

/// Asks `read` again until it answers or `timeout` passes.
func waitFor<T>(_ timeout: TimeInterval, _ read: () -> T?) -> T? {
    let end = Date().addingTimeInterval(timeout)
    repeat {
        if let value = read() { return value }
        RunLoop.current.run(until: Date().addingTimeInterval(poll))
    } while Date() < end
    return nil
}

let arguments = CommandLine.arguments.dropFirst()
guard let executable = arguments.first, arguments.count > 1 else {
    fail("usage: ax-probe <path to the Cuvee executable> <row label>...", code: 2)
}
guard AXIsProcessTrusted() else {
    fail(
        "this process is not trusted for accessibility. Allow the app running it under System Settings > "
            + "Privacy & Security > Accessibility, then run it again.", code: 2)
}

let app = Process()
app.executableURL = URL(filePath: executable)
app.arguments = ["--sample"]
do { try app.run() } catch { fail("could not launch \(executable): \(error.localizedDescription)", code: 2) }
defer { app.terminate() }

let element = AXUIElementCreateApplication(app.processIdentifier)
// A window on another Space is not listed, so the app is brought forward.
_ = waitFor(windowWait) { NSRunningApplication(processIdentifier: app.processIdentifier) }?.activate()
let sidebar = waitFor(windowWait) { () -> AXUIElement? in
    guard let window = attribute(element, kAXFocusedWindowAttribute) else { return nil }
    // The cast cannot fail: the attribute holds an element.
    return first(under: window as! AXUIElement) { label($0) == sidebarLabel }
}
guard let sidebar else {
    app.terminate()
    fail("the window's sidebar did not appear within \(Int(windowWait)) seconds", code: 2)
}

var failed = false
for row in arguments.dropFirst() {
    // Runner rows appear once the sample engine has answered.
    let button = waitFor(windowWait) {
        first(under: sidebar) { label($0) == row && attribute($0, kAXRoleAttribute) as? String == kAXButtonRole }
    }
    guard let button else {
        print("FAIL \(row): no such row")
        failed = true
        continue
    }
    var names: CFArray?
    AXUIElementCopyActionNames(button, &names)
    guard (names as? [String] ?? []).contains(kAXPressAction) else {
        print("FAIL \(row): offers no press action")
        failed = true
        continue
    }
    AXUIElementPerformAction(button, kAXPressAction as CFString)
    let selected = waitFor(selectionWait) { attribute(button, kAXSelectedAttribute) as? Bool == true ? true : nil }
    if selected == nil {
        print("FAIL \(row): pressed, but not selected")
        failed = true
    } else {
        print("ok   \(row)")
    }
}
app.terminate()
exit(failed ? 1 : 0)
