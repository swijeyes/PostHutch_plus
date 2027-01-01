// The Classic App mailboxes drawer: the folder list in its own panel
// attached to the main window's side, below the toolbar and above the footer. A ~8pt lip in the window's
// gradient frames a sunken white well; the + / - / gear strip sits along the bottom of the lip. It is a
// child window ordered below the main window, so opening it slides it out from behind the edge and it
// moves with the window. Open/closed and width are remembered (UILogic/DrawerState.swift); the
// side follows Settings > Appearance live. The panel only hosts the drawer
// sidebar; selecting a mailbox goes through the same `onSelect` path as the
// ordinary sidebar.
import AppKit

private final class DrawerPanel: NSPanel {
    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }
}

/// A thin strip on the drawer's outer edge that resizes it by dragging.
private final class DrawerResizeHandle: NSView {
    var onDrag: ((_ screenX: Double) -> Void)?
    var onEnd: (() -> Void)?

    override func resetCursorRects() { addCursorRect(bounds, cursor: .resizeLeftRight) }
    override func mouseDown(with event: NSEvent) {}
    override func mouseDragged(with event: NSEvent) { onDrag?(Double(NSEvent.mouseLocation.x)) }
    override func mouseUp(with event: NSEvent) { onEnd?() }
    override var mouseDownCanMoveWindow: Bool { false }
}

@MainActor
final class MailboxDrawerController: NSObject {
    let sidebar: MailboxSidebarController
    private let panel: DrawerPanel
    private let handle = DrawerResizeHandle()
    private let container = DrawerFrameView()
    private let well = DrawerWellView()
    private let tools: MailboxToolsBar
    private weak var parent: NSWindow?
    private(set) var state: DrawerState
    private var side: DrawerSide = .right
    private var attached = false
    private var observers: [NSObjectProtocol] = []
    private var handleConstraints: [NSLayoutConstraint] = []
    private let defaults: UserDefaults
    /// Fires after the open/closed state changes (the toolbar button follows it).
    var onStateChanged: (() -> Void)?

    init(parent: NSWindow, sidebar: MailboxSidebarController, tools: MailboxToolsBar, defaults: UserDefaults = .standard) {
        self.parent = parent
        self.sidebar = sidebar
        self.tools = tools
        self.defaults = defaults
        state = DrawerState.load(from: defaults)
        panel = DrawerPanel(contentRect: NSRect(x: 0, y: 0, width: 260, height: 400), styleMask: [.borderless], backing: .buffered, defer: true)
        super.init()
        panel.isReleasedWhenClosed = false
        panel.isOpaque = false
        panel.backgroundColor = .clear
        panel.hasShadow = true
        panel.setAccessibilityLabel(String(localized: "Mailboxes drawer"))
        buildContent()
        observers.append(NotificationCenter.default.addObserver(forName: NSWindow.didResizeNotification, object: parent, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.reposition(animated: false) }
        })
        observers.append(NotificationCenter.default.addObserver(forName: .xmAppearanceChanged, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.applyChrome() }
        })
    }

    deinit { observers.forEach(NotificationCenter.default.removeObserver) }

    var isOpen: Bool { attached && state.isOpen }

    /// The lip around the well (points); the bottom lip also holds the tools strip.
    private static let lip: CGFloat = 8
    private static let toolsHeight: CGFloat = 26

    private func buildContent() {
        container.wantsLayer = true
        container.layer?.borderWidth = 1
        container.layer?.cornerRadius = 8
        container.layer?.masksToBounds = true
        for v in [sidebar.view, well, tools, handle] as [NSView] { v.translatesAutoresizingMaskIntoConstraints = false }
        well.addSubview(sidebar.view)
        container.addSubview(well)
        container.addSubview(tools)
        container.addSubview(handle)
        let lip = Self.lip
        NSLayoutConstraint.activate([
            well.topAnchor.constraint(equalTo: container.topAnchor, constant: lip),
            well.leadingAnchor.constraint(equalTo: container.leadingAnchor, constant: lip),
            well.trailingAnchor.constraint(equalTo: container.trailingAnchor, constant: -lip),
            well.bottomAnchor.constraint(equalTo: container.bottomAnchor, constant: -(lip + Self.toolsHeight)),
            sidebar.view.topAnchor.constraint(equalTo: well.topAnchor, constant: 1),
            sidebar.view.bottomAnchor.constraint(equalTo: well.bottomAnchor, constant: -1),
            sidebar.view.leadingAnchor.constraint(equalTo: well.leadingAnchor, constant: 1),
            sidebar.view.trailingAnchor.constraint(equalTo: well.trailingAnchor, constant: -1),
            tools.leadingAnchor.constraint(equalTo: container.leadingAnchor, constant: lip - 2),
            tools.trailingAnchor.constraint(equalTo: container.trailingAnchor, constant: -lip),
            tools.topAnchor.constraint(equalTo: well.bottomAnchor),
            tools.heightAnchor.constraint(equalToConstant: Self.toolsHeight),
            handle.topAnchor.constraint(equalTo: container.topAnchor),
            handle.bottomAnchor.constraint(equalTo: container.bottomAnchor),
            handle.widthAnchor.constraint(equalToConstant: 6),
        ])
        handle.onDrag = { [weak self] x in self?.drag(toScreenX: x) }
        handle.onEnd = { [weak self] in
            guard let self else { return }
            self.state.save(to: self.defaults)
        }
        tools.bezelled = true
        panel.contentView = container
        applyChrome()
    }

    private func applyChrome() {
        container.effectiveAppearance.performAsCurrentDrawingAppearance {
            container.layer?.borderColor = Theme.shared.color(.edge).cgColor
        }
        container.needsDisplay = true
        well.refreshColors()
        // Round only the outer corners: the inner edge is tucked against the window.
        container.layer?.maskedCorners = side == .right
            ? [.layerMaxXMinYCorner, .layerMaxXMaxYCorner]
            : [.layerMinXMinYCorner, .layerMinXMaxYCorner]
        handleConstraints.forEach { $0.isActive = false }
        handleConstraints = [side == .right ? handle.trailingAnchor.constraint(equalTo: container.trailingAnchor)
                                            : handle.leadingAnchor.constraint(equalTo: container.leadingAnchor)]
        handleConstraints.forEach { $0.isActive = true }
    }

    /// The panel frame for a slide position: below the toolbar, above the footer.
    private func frame(revealed: Double) -> CGRect {
        guard let parent else { return .zero }
        let topInset = Double(parent.frame.height - parent.contentLayoutRect.maxY)
        return DrawerGeometry.frame(window: parent.frame, contentTopInset: topInset, width: state.width, side: side, revealed: revealed)
    }

    // MARK: Attach / detach (the theme switches the drawer on and off)

    func attach(side: DrawerSide) {
        guard let parent else { return }
        self.side = side
        applyChrome()
        if !attached {
            attached = true
            parent.addChildWindow(panel, ordered: .below)
        }
        panel.setFrame(frame(revealed: state.isOpen ? 1 : 0), display: true)
        panel.orderFront(nil)
        if !state.isOpen { panel.orderOut(nil) }
        onStateChanged?()
    }

    func detach() {
        guard attached, let parent else { return }
        attached = false
        parent.removeChildWindow(panel)
        panel.orderOut(nil)
        onStateChanged?()
    }

    /// Live switch from Settings: the panel hops to the other edge.
    func setSide(_ new: DrawerSide) {
        guard attached, new != side else { return }
        attach(side: new)
    }

    // MARK: Slide

    func toggle() { setOpen(!state.isOpen, animated: true) }

    func setOpen(_ open: Bool, animated: Bool) {
        guard attached, let parent else { state.isOpen = open; state.save(to: defaults); return }
        state.isOpen = open
        state.save(to: defaults)
        let target = frame(revealed: open ? 1 : 0)
        if open {
            // Start tucked behind the window, then slide out.
            panel.setFrame(frame(revealed: 0), display: false)
            if !parent.childWindows.orEmpty.contains(panel) { parent.addChildWindow(panel, ordered: .below) }
            panel.orderFront(nil)
        }
        onStateChanged?()
        guard animated, !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion else {
            panel.setFrame(target, display: true)
            if !open { panel.orderOut(nil) }
            return
        }
        NSAnimationContext.runAnimationGroup({ ctx in
            ctx.duration = 0.2
            ctx.timingFunction = CAMediaTimingFunction(name: .easeOut)
            panel.animator().setFrame(target, display: true)
        }, completionHandler: { [weak self] in
            Task { @MainActor in if self?.state.isOpen == false { self?.panel.orderOut(nil) } }
        })
    }

    private func reposition(animated: Bool) {
        guard attached, state.isOpen, let parent else { return }
        panel.setFrame(frame(revealed: 1), display: true)
    }

    private func drag(toScreenX x: Double) {
        guard attached, let parent else { return }
        state.width = DrawerGeometry.width(dragTo: x, window: parent.frame, side: side)
        reposition(animated: false)
    }

    #if DEBUG
    /// The panel's content, for the snapshot tool (a child window is not part of the main window's bitmap).
    var debugContentView: NSView { container }
    var debugWidth: CGFloat { CGFloat(state.width) }
    #endif
}

private extension Optional where Wrapped == [NSWindow] {
    var orEmpty: [NSWindow] { self ?? [] }
}

/// The drawer's frame: the window's chrome gradient behind the lip.
private final class DrawerFrameView: NSView {
    override var isFlipped: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        let theme = Theme.shared
        // The mockup's drawer frame: classic grey, lighter in the middle, left to right.
        NSGradient(colors: [theme.color(.titleMid), theme.color(.titleTop), theme.color(.titleMid)], atLocations: [0, 0.5, 1], colorSpace: .sRGB)?.draw(in: bounds, angle: 0)
    }

    override func viewDidChangeEffectiveAppearance() { super.viewDidChangeEffectiveAppearance(); needsDisplay = true }
}

/// The sunken white well: a 1px border and a soft inner shadow along the top and the leading edge.
private final class DrawerWellView: NSView {
    private let shadowTop = CAGradientLayer()
    private let shadowSide = CAGradientLayer()

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
        layer?.borderWidth = 1
        layer?.cornerRadius = 3
        layer?.masksToBounds = true
        for g in [shadowTop, shadowSide] { g.zPosition = 10 }
        shadowSide.startPoint = CGPoint(x: 0, y: 0.5)
        shadowSide.endPoint = CGPoint(x: 1, y: 0.5)
        layer?.addSublayer(shadowTop)
        layer?.addSublayer(shadowSide)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override func layout() {
        super.layout()
        shadowTop.frame = CGRect(x: 0, y: bounds.height - 7, width: bounds.width, height: 7)
        shadowSide.frame = CGRect(x: 0, y: 0, width: 6, height: bounds.height)
    }

    override func viewDidChangeEffectiveAppearance() { super.viewDidChangeEffectiveAppearance(); refreshColors() }

    func refreshColors() {
        let theme = Theme.shared
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = theme.color(.listBg).cgColor
            layer?.borderColor = theme.color(.edge).cgColor
            let dark = NSColor.black.withAlphaComponent(0.2).cgColor, clear = NSColor.black.withAlphaComponent(0).cgColor
            shadowTop.colors = [clear, dark]
            shadowSide.colors = [NSColor.black.withAlphaComponent(0.1).cgColor, clear]
        }
    }
}
