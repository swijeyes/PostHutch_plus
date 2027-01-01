// A read-only window with a message's headers or raw source as plain text
// (message window: Show All Headers, Raw Source). The text comes from the core
// already cleaned and bounded (`messageSource`); it is shown in a non-editable,
// selectable, monospaced NSTextView as a plain string. Nothing here parses it as
// HTML or attributed text, and the WKWebView is never involved.
import AppKit

@MainActor
final class MessageSourceWindowController: NSWindowController, NSWindowDelegate {
    private static var open: [String: MessageSourceWindowController] = [:]
    private let key: String
    private let textView = NSTextView()
    private var scrollView: NSScrollView?
    private var observer: NSObjectProtocol?

    /// Opens (or raises) the window for this message and kind.
    static func show(messageId: Int64, headersOnly: Bool, title: String, from parent: NSWindow?) {
        let key = "\(messageId)-\(headersOnly)"
        if let existing = open[key] {
            existing.window?.makeKeyAndOrderFront(nil)
            return
        }
        let controller = MessageSourceWindowController(key: key, title: title)
        open[key] = controller
        if let parent { controller.window?.setFrameOrigin(NSPoint(x: parent.frame.minX + 40, y: parent.frame.minY - 20)) }
        controller.showWindow(nil)
        controller.load(messageId: messageId, headersOnly: headersOnly)
    }

    #if DEBUG
    /// Snapshot tool only: a window showing fixed text without the core.
    static func debugWindow(title: String, text: String) -> MessageSourceWindowController {
        let controller = MessageSourceWindowController(key: "debug-\(title)", title: title)
        controller.textView.string = text
        return controller
    }
    #endif

    private init(key: String, title: String) {
        self.key = key
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 720, height: 560),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        window.title = title
        window.minSize = NSSize(width: 360, height: 240)
        window.isReleasedWhenClosed = false
        super.init(window: window)
        window.delegate = self
        let scroll = NSScrollView()
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = false
        textView.isEditable = false
        textView.isSelectable = true
        textView.isRichText = false
        textView.importsGraphics = false
        textView.isAutomaticLinkDetectionEnabled = false
        textView.font = .monospacedSystemFont(ofSize: 12, weight: .regular)
        textView.textContainerInset = NSSize(width: 8, height: 8)
        textView.isVerticallyResizable = true
        textView.isHorizontallyResizable = false
        textView.autoresizingMask = [.width]
        textView.textContainer?.widthTracksTextView = true
        textView.backgroundColor = Theme.shared.color(.listBg)
        textView.textColor = Theme.shared.color(.listText)
        textView.setAccessibilityLabel(title)
        scroll.documentView = textView
        window.contentView = scroll
        scrollView = scroll
        applyTheme()
        observer = NotificationCenter.default.addObserver(forName: .xmAppearanceChanged, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.applyTheme() }
        }
        textView.string = String(localized: "Loading\u{2026}")
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit { if let observer { NotificationCenter.default.removeObserver(observer) } }

    /// The bar has its own gutter beside the text (never drawn over it), in every theme.
    private func applyTheme() {
        let theme = Theme.shared
        textView.backgroundColor = theme.color(.listBg)
        textView.textColor = theme.color(.listText)
        guard let scrollView else { return }
        scrollView.drawsBackground = true
        scrollView.backgroundColor = theme.color(.listBg)
        theme.style(scrollView: scrollView, alwaysGutter: true)
    }

    private func load(messageId: Int64, headersOnly: Bool) {
        let core = AppModel.shared.core
        Task {
            do {
                // The source is served from the stored body; make sure it is there first.
                _ = try await core.messageBody(messageId: messageId, allowRemoteOnce: false)
                let text = try await Task.detached { try core.messageSource(messageId: messageId, headersOnly: headersOnly) }.value
                textView.string = text
            } catch {
                textView.string = Describe.error(error)
            }
        }
    }

    func windowWillClose(_ notification: Notification) { Self.open[key] = nil }
}
