import AppKit

// A plain AppKit executable as the Shell (ADR-0001). No storyboard: the window
// is built in code so the app is a single `swift run`.
let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
