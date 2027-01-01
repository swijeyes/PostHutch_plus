// A message in its own window (Classic App: double-click a message). The window
// hosts the same `MessageViewController` as the preview pane, so the hardened
// WebView, the link confirmation, remote-content blocking, the attachment chips
// and Save... warnings are all the ones the main window uses; nothing here
// renders mail itself. Its toolbar acts on this one message through the same
// confirmation paths as the main window (`AppModel.run`, `ComposeCoordinator`).
// Show All Headers and Raw Source open read-only plain-text windows; Print is not built yet and stays disabled.
import AppKit

@MainActor
final class MessageWindowController: NSWindowController, NSToolbarDelegate, NSWindowDelegate, NSToolbarItemValidation {
    private static var open: [Int64: MessageWindowController] = [:]
    private static var cascade = 0

    let messageId: Int64
    private let viewer = MessageViewController()

    private enum Item {
        static let delete = NSToolbarItem.Identifier("msgDelete")
        static let reply = NSToolbarItem.Identifier("msgReply")
        static let forward = NSToolbarItem.Identifier("msgForward")
        static let headers = NSToolbarItem.Identifier("msgHeaders")
        static let raw = NSToolbarItem.Identifier("msgRaw")
        static let print = NSToolbarItem.Identifier("msgPrint")
    }

    /// Opens (or raises) the window for a message; also marks it read, as previewing does.
    static func show(messageId: Int64, from parent: NSWindow?) {
        if let existing = open[messageId] {
            existing.window?.makeKeyAndOrderFront(nil)
            return
        }
        let controller = MessageWindowController(messageId: messageId)
        open[messageId] = controller
        if let parent {
            var origin = NSPoint(x: parent.frame.minX + 60, y: parent.frame.maxY - 60 - (controller.window?.frame.height ?? 700))
            origin.x += CGFloat(cascade % 5) * 24
            origin.y -= CGFloat(cascade % 5) * 24
            cascade += 1
            controller.window?.setFrameOrigin(origin)
        } else {
            controller.window?.center()
        }
        controller.showWindow(nil)
        let core = AppModel.shared.core
        Task.detached { try? core.markSeen(messageId: messageId) }
    }

    init(messageId: Int64, load: Bool = true) {
        self.messageId = messageId
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 760, height: 700),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        window.minSize = NSSize(width: 480, height: 360)
        window.isReleasedWhenClosed = false
        window.title = AppModel.productName
        super.init(window: window)
        window.delegate = self
        window.contentViewController = viewer
        window.setContentSize(NSSize(width: 760, height: 700))
        let toolbar = NSToolbar(identifier: "PosthutchMessageToolbar")
        toolbar.delegate = self
        toolbar.displayMode = .iconAndLabel
        window.toolbar = toolbar
        NotificationCenter.default.addObserver(self, selector: #selector(applyTheme), name: .xmAppearanceChanged, object: nil)
        applyTheme()
        viewer.onShown = { [weak self] body in
            let date = body.date.map { Self.titleDate.string(from: Date(timeIntervalSince1970: TimeInterval($0))) }
            let subject = body.subject.isEmpty ? String(localized: "(no subject)") : body.subject
            self?.window?.title = date.map { "\(subject) \u{2014} \($0)" } ?? subject
        }
        if load { viewer.show(messageId: messageId) }
    }

    #if DEBUG
    /// Snapshot tool only.
    func debugShow(_ body: MessageBody) { viewer.debugShow(body) }
    #endif

    required init?(coder: NSCoder) { fatalError("not used") }

    private static let titleDate: DateFormatter = {
        let f = DateFormatter(); f.dateStyle = .short; f.timeStyle = .none; return f
    }()

    @objc private func applyTheme() {
        guard let window else { return }
        let theme = Theme.shared
        window.titlebarAppearsTransparent = theme.isModern
        window.backgroundColor = theme.isModern ? theme.color(.chromeBg) : .windowBackgroundColor
        for item in window.toolbar?.items ?? [] {
            guard let icon = Self.icon(for: item.itemIdentifier) else { continue }
            item.image = icon.image(label: item.label)
        }
    }

    func windowWillClose(_ notification: Notification) {
        Self.open[messageId] = nil
    }

    // MARK: Toolbar

    private static func icon(for id: NSToolbarItem.Identifier) -> ToolbarIcon? {
        switch id {
        case Item.delete: return .delete
        case Item.reply: return .reply
        case Item.forward: return .forward
        case Item.headers: return .showHeaders
        case Item.raw: return .rawSource
        case Item.print: return .print
        default: return nil
        }
    }

    private static let ids: [NSToolbarItem.Identifier] = [Item.delete, Item.reply, Item.forward, Item.headers, Item.raw, Item.print]

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] { Self.ids }
    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] { Self.ids }

    func toolbar(_ toolbar: NSToolbar, itemForItemIdentifier id: NSToolbarItem.Identifier, willBeInsertedIntoToolbar flag: Bool) -> NSToolbarItem? {
        guard let icon = Self.icon(for: id) else { return nil }
        let titles: [NSToolbarItem.Identifier: String] = [
            Item.delete: String(localized: "Delete"), Item.reply: String(localized: "Reply"), Item.forward: String(localized: "Forward"),
            Item.headers: String(localized: "Show All Headers"), Item.raw: String(localized: "Raw Source"), Item.print: String(localized: "Print"),
        ]
        let actions: [NSToolbarItem.Identifier: Selector] = [
            Item.delete: #selector(deleteMessage(_:)), Item.reply: #selector(replyMessage(_:)), Item.forward: #selector(forwardMessage(_:)),
            Item.headers: #selector(showHeaders(_:)), Item.raw: #selector(showRawSource(_:)), Item.print: #selector(notBuilt(_:)),
        ]
        let item = NSToolbarItem(itemIdentifier: id)
        item.label = titles[id] ?? ""
        item.toolTip = Self.implemented(id) ? titles[id] : String(localized: "\(titles[id] ?? "") is not available yet.")
        item.image = icon.image(label: item.label)
        item.target = self
        item.action = actions[id]
        return item
    }

    private static func implemented(_ id: NSToolbarItem.Identifier) -> Bool { id != Item.print }

    func validateToolbarItem(_ item: NSToolbarItem) -> Bool { Self.implemented(item.itemIdentifier) }

    // MARK: Actions

    @objc private func notBuilt(_ sender: Any?) {}

    @objc func zoomInContent(_ sender: Any?) { viewer.zoom(step: 1) }
    @objc func zoomOutContent(_ sender: Any?) { viewer.zoom(step: -1) }
    @objc func zoomActualSize(_ sender: Any?) { viewer.zoom(step: 0) }

    @objc private func showHeaders(_ sender: Any?) {
        MessageSourceWindowController.show(messageId: messageId, headersOnly: true, title: String(localized: "All Headers"), from: window)
    }

    @objc private func showRawSource(_ sender: Any?) {
        MessageSourceWindowController.show(messageId: messageId, headersOnly: false, title: String(localized: "Raw Source"), from: window)
    }

    @objc private func replyMessage(_ sender: Any?) {
        ComposeCoordinator.shared.reply(messageId: messageId, replyAll: false, window: window)
    }

    @objc private func forwardMessage(_ sender: Any?) {
        ComposeCoordinator.shared.forward(messageId: messageId, asAttachment: false, window: window)
    }

    /// Goes through the same confirmation and undo path as the main window; the window closes only when the delete went through.
    @objc private func deleteMessage(_ sender: Any?) {
        let id = messageId
        Task {
            if await AppModel.shared.run(.delete, ids: [id], destination: nil, window: window) { window?.close() }
        }
    }
}
