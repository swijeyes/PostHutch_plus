// Entry point for the Posthutch+ AppKit shell.
//
// Pure AppKit (no storyboard, no SwiftUI App lifecycle): a `main.swift` lets us
// own the NSApplication bootstrap explicitly.
import AppKit

let app = NSApplication.shared
let delegate = AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
