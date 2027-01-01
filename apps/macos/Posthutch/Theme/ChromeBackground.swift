// The flat looks' title bar and toolbar background: the mockup's light Aqua grey gradient (dark variant in dark
// mode), supplied as the window's background colour (a pattern image the height of the title bar plus toolbar,
// anchored at the window's top). The title bar is transparent, so it shows through; the panes cover the rest.
// (A custom view inserted into the window's frame view crashed WebKit's layer-tree hosting, so none is used.)
import AppKit

@MainActor
enum ChromeBackground {
    /// Sets (or clears) the gradient background for `window`, sized to the current title bar + toolbar height.
    static func apply(to window: NSWindow, enabled: Bool) {
        guard enabled else { window.backgroundColor = .windowBackgroundColor; return }
        let height = max(1, (window.frame.height - window.contentLayoutRect.height).rounded())
        let theme = Theme.shared
        let image = NSImage(size: NSSize(width: 2, height: height), flipped: true) { rect in
            let colors = [theme.color(.titleTop), theme.color(.titleMid), theme.color(.titleBottom)]
            let split = min(0.5, 28 / rect.height)
            NSGradient(colors: colors, atLocations: [0, split, 1], colorSpace: .sRGB)?.draw(in: rect, angle: 90)
            return true
        }
        window.backgroundColor = NSColor(patternImage: image)
    }
}
