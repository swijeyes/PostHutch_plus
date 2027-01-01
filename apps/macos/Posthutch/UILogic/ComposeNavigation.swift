// Pure decisions for the compose window: what Tab / Shift-Tab do in each
// field, and where a new compose window goes. No AppKit types so
// `just check-ui-logic` can test them headless.
import CoreGraphics
import Foundation

enum ComposeTab {
    enum Field { case recipient, subject, body }
    enum Key { case tab, backtab, controlTab }
    enum Action: Equatable {
        /// Let the text view do what it normally does (a tab character in the body).
        case insertTab
        case next
        case previous
    }

    /// Standard compose behaviour: in the address and subject fields Tab and Shift-Tab
    /// move focus; in the body Tab types a tab character while Shift-Tab and
    /// Control-Tab leave it (Control-Tab goes forward). An open suggestion
    /// popup never swallows the key: with one highlighted it is accepted first
    /// (`acceptsSuggestion`), then focus moves on.
    static func action(field: Field, key: Key) -> Action {
        switch (field, key) {
        case (.body, .tab): return .insertTab
        case (_, .backtab): return .previous
        default: return .next
        }
    }

    /// Whether the popup's highlighted suggestion is taken before moving.
    static func acceptsSuggestion(highlighted: Bool) -> Bool { highlighted }
}

enum ComposeFrame {
    static let defaultSize = CGSize(width: 640, height: 560)
    static let step: CGFloat = 22
    static let cascadeSlots = 8

    /// Offset applied to the n-th simultaneously open compose window; wraps so
    /// windows never march off screen.
    static func cascadeOffset(index: Int) -> CGSize {
        let i = max(0, index) % cascadeSlots
        return CGSize(width: CGFloat(i) * step, height: -CGFloat(i) * step)
    }

    /// Frame for the n-th open window: the saved base frame (size and
    /// position of the first window) shifted by its cascade offset. AppKit
    /// coordinates (origin bottom-left, so "down" is negative y).
    static func frame(saved: CGRect?, index: Int, centeredIn area: CGRect) -> CGRect {
        var base = saved ?? CGRect(
            x: area.midX - defaultSize.width / 2, y: area.midY - defaultSize.height / 2,
            width: defaultSize.width, height: defaultSize.height)
        if base.width < 100 || base.height < 100 { base.size = defaultSize }
        let o = cascadeOffset(index: index)
        var f = base.offsetBy(dx: o.width, dy: o.height)
        // Keep it on screen: slide, then shrink if bigger than the screen.
        f.size.width = min(f.width, area.width)
        f.size.height = min(f.height, area.height)
        f.origin.x = min(max(f.origin.x, area.minX), area.maxX - f.width)
        f.origin.y = min(max(f.origin.y, area.minY), area.maxY - f.height)
        return f
    }

    /// The base frame to remember when the n-th window is at `current`:
    /// its cascade offset is undone so windows do not drift on each reopen.
    static func base(from current: CGRect, index: Int) -> CGRect {
        let o = cascadeOffset(index: index)
        return current.offsetBy(dx: -o.width, dy: -o.height)
    }
}
