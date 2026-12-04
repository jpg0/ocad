import AppKit

let app = NSApplication.shared
if let icon = AppIcon.image() { app.applicationIconImage = icon }
let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
