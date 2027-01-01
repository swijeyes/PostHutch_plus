// The flat toolbar's button (Modern flat and Classic App): the mockup icon with its label underneath, no bezel,
// normal-weight label text, and a recessed "pressed" state for toggles (the Mailboxes drawer button). The
// system toolbar draws its own glass bezels and greyed labels, which the agreed mockup does not have, so the
// flat looks use this view for every button and the toolbar runs icon-only.
import AppKit

@MainActor
final class ToolbarButton: NSControl {
    private let icon: NSImage
    private let title: String
    /// Toggle buttons show recessed while on.
    var isOn = false { didSet { needsDisplay = true } }
    /// Shown instead of sending the action (the Move button's mailbox menu).
    var menuProvider: (() -> NSMenu)?
    private var storedTag = 0
    override var tag: Int { get { storedTag } set { storedTag = newValue } }
    private var pressed = false { didSet { needsDisplay = true } }
    private var observer: NSObjectProtocol?

    static let iconSize: CGFloat = 30

    override var isEnabled: Bool { didSet { needsDisplay = true } }
    override var isFlipped: Bool { true }

    init(title: String, icon: NSImage, identifier: String? = nil) {
        self.title = title
        self.icon = icon
        super.init(frame: .zero)
        setAccessibilityRole(.button)
        setAccessibilityLabel(title)
        if let identifier { setAccessibilityIdentifier(identifier) }
        observer = NotificationCenter.default.addObserver(forName: .xmAppearanceChanged, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.invalidateIntrinsicContentSize(); self?.needsDisplay = true }
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit { if let observer { NotificationCenter.default.removeObserver(observer) } }

    private var labelFont: NSFont { Theme.shared.uiFont(size: 11) }

    override var intrinsicContentSize: NSSize {
        let w = (title as NSString).size(withAttributes: [.font: labelFont]).width
        return NSSize(width: max(54, ceil(w) + 12), height: Self.iconSize + 18)
    }

    override func draw(_ dirtyRect: NSRect) {
        let dark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        if isOn || pressed {
            let well = NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 0.5), xRadius: 5, yRadius: 5)
            NSColor.black.withAlphaComponent(dark ? 0.35 : (pressed && !isOn ? 0.16 : 0.10)).setFill()
            well.fill()
            // The inner top shadow that makes it look pushed in.
            NSGraphicsContext.saveGraphicsState()
            well.addClip()
            NSColor.black.withAlphaComponent(0.22).setFill()
            NSRect(x: bounds.minX, y: 0.5, width: bounds.width, height: 2).fill()
            NSGraphicsContext.restoreGraphicsState()
        }
        let alpha: CGFloat = isEnabled ? 1 : 0.45
        let iconRect = NSRect(x: (bounds.width - Self.iconSize) / 2, y: 1, width: Self.iconSize, height: Self.iconSize)
        icon.draw(in: iconRect, from: .zero, operation: .sourceOver, fraction: alpha, respectFlipped: true, hints: nil)
        let style = NSMutableParagraphStyle()
        style.alignment = .center
        style.lineBreakMode = .byClipping
        let color = Theme.shared.color(.chromeText).withAlphaComponent(isEnabled ? 1 : 0.5)
        let attrs: [NSAttributedString.Key: Any] = [.font: labelFont, .foregroundColor: color, .paragraphStyle: style]
        (title as NSString).draw(in: NSRect(x: 0, y: Self.iconSize + 3, width: bounds.width, height: 14), withAttributes: attrs)
    }

    override func mouseDown(with event: NSEvent) {
        guard isEnabled else { return }
        pressed = true
        defer { pressed = false }
        if let menu = menuProvider?() {
            menu.popUp(positioning: nil, at: NSPoint(x: 0, y: bounds.height), in: self)
            return
        }
        // Track until the button goes up; fire only when released inside.
        while let next = window?.nextEvent(matching: [.leftMouseUp, .leftMouseDragged]) {
            let inside = bounds.contains(convert(next.locationInWindow, from: nil))
            pressed = inside
            if next.type == .leftMouseUp {
                if inside, let action { NSApp.sendAction(action, to: target, from: self) }
                return
            }
        }
    }

    override func accessibilityPerformPress() -> Bool {
        guard isEnabled, let action else { return false }
        return NSApp.sendAction(action, to: target, from: self)
    }
}

/// A toolbar item whose enabled state comes from `validate` (the system only validates items without a view).
@MainActor
final class FlatToolbarItem: NSToolbarItem {
    var validator: ((Selector) -> Bool)?

    override func validate() {
        guard let button = view as? ToolbarButton, let action = button.action else { super.validate(); return }
        button.isEnabled = validator?(action) ?? true
    }
}

/// The thin engraved line between toolbar groups (dark line with a light line beside it).
@MainActor
final class ToolbarSeparatorView: NSView {
    override var isFlipped: Bool { true }
    override var intrinsicContentSize: NSSize { NSSize(width: 17, height: ToolbarButton.iconSize + 12) }

    override func draw(_ dirtyRect: NSRect) {
        let dark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        let x = (bounds.width / 2).rounded(.down)
        NSColor.black.withAlphaComponent(dark ? 0.6 : 0.22).setFill()
        NSRect(x: x, y: 3, width: 1, height: bounds.height - 6).fill()
        NSColor.white.withAlphaComponent(dark ? 0.08 : 0.5).setFill()
        NSRect(x: x + 1, y: 3, width: 1, height: bounds.height - 6).fill()
    }
}
