// The unread count in the sidebar and the drawer: a small white-on-blue-grey pill (inverse when the
// row is selected) or a plain bold number, per Settings > Appearance > Unread counts. Zero draws nothing.
import AppKit

final class UnreadBadgeView: NSView {
    private var text: String?
    private var selected = false
    private var plain = false
    private var fontSize: CGFloat = 10.5

    override var isFlipped: Bool { true }

    /// `count` zero (or nil text) hides the badge and gives it no width.
    func update(count: UInt64, selected: Bool, style: UnreadCountStyle, fontSize: CGFloat) {
        text = UnreadCount.text(count)
        self.selected = selected
        plain = style == .plain
        self.fontSize = fontSize
        isHidden = text == nil
        invalidateIntrinsicContentSize()
        needsDisplay = true
    }

    private var font: NSFont { .systemFont(ofSize: fontSize, weight: plain ? .bold : .semibold) }

    override var intrinsicContentSize: NSSize {
        guard let text else { return NSSize(width: 0, height: 0) }
        let w = (text as NSString).size(withAttributes: [.font: font]).width.rounded(.up)
        return plain ? NSSize(width: w, height: 15) : NSSize(width: max(18, w + 11), height: 15)
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let text else { return }
        let theme = Theme.shared
        let textColor: NSColor
        if plain {
            textColor = selected ? theme.color(.sourceSelText) : theme.color(.sourceHeader)
        } else {
            let fill = selected ? theme.color(.sourceSelText) : theme.color(.pillBg)
            fill.setFill()
            NSBezierPath(roundedRect: bounds, xRadius: bounds.height / 2, yRadius: bounds.height / 2).fill()
            textColor = selected ? theme.color(.sourceSel) : theme.color(.listSelText)
        }
        let attrs: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: textColor]
        let size = (text as NSString).size(withAttributes: attrs)
        (text as NSString).draw(at: NSPoint(x: (bounds.width - size.width) / 2, y: (bounds.height - size.height) / 2), withAttributes: attrs)
    }
}
