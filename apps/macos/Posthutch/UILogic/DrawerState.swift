// Classic App mailboxes drawer: remembered open/closed state and width, and the
// geometry of the slide-out panel next to the main window. Pure, so the clamping
// and the left/right/closed frames are checked headlessly.
import Foundation

struct DrawerState: Equatable, Sendable {
    static let minWidth = 180.0
    static let maxWidth = 420.0
    static let defaultWidth = 260.0

    var isOpen = true
    var width = defaultWidth

    static func clamp(_ w: Double) -> Double {
        guard w.isFinite else { return defaultWidth }
        return min(max(w, minWidth), maxWidth)
    }

    private static let openKey = "posthutch.drawer.open"
    private static let widthKey = "posthutch.drawer.width"

    static func load(from defaults: UserDefaults) -> DrawerState {
        var s = DrawerState()
        if defaults.object(forKey: openKey) != nil { s.isOpen = defaults.bool(forKey: openKey) }
        if let w = defaults.object(forKey: widthKey) as? Double { s.width = clamp(w) }
        return s
    }

    func save(to defaults: UserDefaults) {
        defaults.set(isOpen, forKey: Self.openKey)
        defaults.set(Self.clamp(width), forKey: Self.widthKey)
    }
}

enum DrawerGeometry {
    /// Height of the window footer (the status bar and its rule); the drawer stops above it.
    static let footerHeight = 25.0

    /// The panel frame in screen coordinates (y up). It starts below the toolbar (`contentTopInset` is the
    /// distance from the window's top edge down to the content area) and stops above the footer, so it reads
    /// as attached beside the window's content, not as full window height. `revealed` runs 0 (tucked behind
    /// the window) to 1 (fully out), which is the slide animation's range.
    static func frame(window: CGRect, contentTopInset: Double, width: Double, side: DrawerSide, revealed: Double) -> CGRect {
        let w = DrawerState.clamp(width)
        let r = min(max(revealed, 0), 1)
        let y = window.minY + footerHeight
        let h = max(0, window.height - max(0, contentTopInset) - footerHeight)
        switch side {
        case .right: return CGRect(x: window.maxX - w * (1 - r), y: y, width: w, height: h)
        case .left: return CGRect(x: window.minX - w * r, y: y, width: w, height: h)
        }
    }

    /// The width a drag of the panel's outer edge to `edgeX` (screen x) gives.
    static func width(dragTo edgeX: Double, window: CGRect, side: DrawerSide) -> Double {
        DrawerState.clamp(side == .right ? edgeX - window.maxX : window.minX - edgeX)
    }
}
