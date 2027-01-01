// Content of the main window: sidebar | list | viewer (or the viewer below the list) and the footer.
import AppKit

@MainActor
final class MainViewController: NSViewController {
    let sidebar = MailboxSidebarController()
    let list = MessageListController()
    let viewer = MessageViewController()
    private let status = StatusBarView()
    /// The Classic App drawer's folder list (a second instance; the split's sidebar is collapsed while Classic is on).
    private(set) lazy var drawerSidebar: MailboxSidebarController = makeDrawerSidebar()
    private var sidebarItem: NSSplitViewItem!
    private var listItem: NSSplitViewItem!
    private var viewerItem: NSSplitViewItem!
    private(set) var mainSplit = NSSplitViewController()
    private var rightSplit = NSSplitViewController()
    private var rightItem: NSSplitViewItem?
    private var readingPaneApplied: ReadingPane?
    /// The + / - / gear actions, shared by the footer strip and the Classic drawer's strip.
    private(set) var folderActions: MailboxFolderActions!
    /// The sidebar the current theme shows (the drawer's in Classic App).
    var activeSidebar: MailboxSidebarController { Theme.shared.isClassic ? drawerSidebar : sidebar }
    /// A mailbox was opened in the list (from either sidebar).
    var onMailboxShown: ((MailboxInfo?) -> Void)?
    private var selectedCount = 0
    private var selectedBytes: UInt64?

    override func loadView() {
        sidebar.onSelect = { [weak self] mailbox in if !Theme.shared.isClassic { self?.showMailbox(mailbox) } }
        sidebar.onSelectSmart = { [weak self] kind in if !Theme.shared.isClassic { self?.showSmart(kind) } }
        sidebar.onCountsChanged = { [weak self] in self?.updateSummary(); self?.onMailboxShown?(self?.list.currentMailbox) }
        folderActions = MailboxFolderActions(host: self) { [weak self] in self?.activeSidebar.selectedMailbox }
        list.onSelectionChanged = { [weak self] message, count in
            guard let self else { return }
            if let message {
                self.viewer.show(messageId: message.id)
                // Opening a message marks it read without an undo record (ADR-0042).
                if !message.flags.seen {
                    let core = AppModel.shared.core, id = message.id
                    Task.detached { try? core.markSeen(messageId: id) }
                }
            } else if count == 1 {
                // The selected row's data is still loading; keep what is shown.
            } else {
                self.viewer.showNothing(selectedCount: count)
            }
        }
        list.onRevealFailed = { [weak self] id in self?.viewer.show(messageId: id) }
        list.onCountChanged = { [weak self] _ in self?.updateSummary() }
        list.onSelectionSummary = { [weak self] count, bytes in
            self?.selectedCount = count
            self?.selectedBytes = bytes
            self?.updateSummary()
        }
        status.onShowOutbox = { NSApp.sendAction(#selector(MainWindowController.showOutbox(_:)), to: nil, from: nil) }
        status.onReviewCertificate = { [weak self] account, status in
            Task { await CertificatePrompt.review(account: account, status: status, window: self?.view.window) }
        }

        let split = mainSplit
        sidebarItem = NSSplitViewItem(sidebarWithViewController: sidebar)
        sidebarItem.minimumThickness = 180
        sidebarItem.maximumThickness = 420
        split.addSplitViewItem(sidebarItem)

        buildRightSplit(vertical: Theme.shared.settings.readingPane == .right)
        split.splitView.autosaveName = "PosthutchMainSplit"
        addChild(split)
        NotificationCenter.default.addObserver(self, selector: #selector(sidebarResized), name: NSSplitView.didResizeSubviewsNotification, object: split.splitView)

        let root = NSView()
        let separator = HairlineView()
        let topLine = HairlineView(token: .edge)
        topLine.modernOnly = true
        status.install(tools: folderActions.makeBar())
        for v in [topLine, split.view, separator, status] as [NSView] { v.translatesAutoresizingMaskIntoConstraints = false; root.addSubview(v) }
        NSLayoutConstraint.activate([
            topLine.topAnchor.constraint(equalTo: root.topAnchor),
            topLine.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            topLine.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            split.view.topAnchor.constraint(equalTo: topLine.bottomAnchor),
            split.view.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            split.view.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            separator.topAnchor.constraint(equalTo: split.view.bottomAnchor),
            separator.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            separator.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            status.topAnchor.constraint(equalTo: separator.bottomAnchor),
            status.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            status.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            status.trailingAnchor.constraint(equalTo: root.trailingAnchor),
        ])
        view = root
        NotificationCenter.default.addObserver(self, selector: #selector(themeChanged), name: .xmAppearanceChanged, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(mailboxesChanged), name: .xmMailboxesChanged, object: nil)
        applyLook()
    }

    private func showMailbox(_ mailbox: MailboxInfo?) {
        list.show(mailbox: mailbox)
        folderActions.refreshEnabled()
        onMailboxShown?(mailbox)
        updateSummary()
    }

    private func showSmart(_ kind: SmartMailboxKind) {
        list.show(smart: kind)
        folderActions.refreshEnabled()
        onMailboxShown?(nil)
        updateSummary()
    }

    private func makeDrawerSidebar() -> MailboxSidebarController {
        let drawer = MailboxSidebarController(drawer: true)
        drawer.onSelect = { [weak self] mailbox in if Theme.shared.isClassic { self?.showMailbox(mailbox) } }
        drawer.onSelectSmart = { [weak self] kind in if Theme.shared.isClassic { self?.showSmart(kind) } }
        drawer.onCountsChanged = { [weak self] in self?.updateSummary(); self?.onMailboxShown?(self?.list.currentMailbox) }
        return drawer
    }

    // MARK: Layout

    @objc private func themeChanged() { applyLook() }
    @objc private func mailboxesChanged() { updateSummary() }

    /// The footer's tools strip is as wide as the sidebar column; zero while the sidebar is folded away.
    @objc private func sidebarResized() {
        status.sidebarWidth = sidebarItem.isCollapsed ? 0 : sidebar.view.frame.width
    }

    /// Classic App: the split's sidebar folds away (the drawer holds the folders). Every theme: the
    /// reading pane sits right of the list or below it, per theme.
    private func applyLook() {
        let classic = Theme.shared.isClassic
        sidebarItem.isCollapsed = classic
        if classic { _ = drawerSidebar.view }
        applyReadingPane()
        sidebarResized()
        updateSummary()
    }

    /// Puts the list and the viewer in a new split (side by side, or one above the other), dropping the old one.
    private func buildRightSplit(vertical: Bool) {
        if let old = rightItem {
            for item in rightSplit.splitViewItems { rightSplit.removeSplitViewItem(item) }
            mainSplit.removeSplitViewItem(old)
        }
        rightSplit = NSSplitViewController()
        rightSplit.splitView.isVertical = vertical
        listItem = NSSplitViewItem(viewController: list)
        viewerItem = NSSplitViewItem(viewController: viewer)
        rightSplit.addSplitViewItem(listItem)
        rightSplit.addSplitViewItem(viewerItem)
        let item = NSSplitViewItem(viewController: rightSplit)
        rightItem = item
        mainSplit.addSplitViewItem(item)
    }

    /// 3 columns (viewer right of the list) or the viewer below the list. Each orientation keeps its own saved divider.
    private func applyReadingPane() {
        let pane = Theme.shared.settings.readingPane
        guard readingPaneApplied != pane else { return }
        readingPaneApplied = pane
        // A fresh split controller each time: flipping `isVertical` in place left stray dividers behind.
        buildRightSplit(vertical: pane == .right)
        let split = rightSplit.splitView
        listItem.minimumThickness = pane == .right ? 280 : 120
        viewerItem.minimumThickness = pane == .right ? 300 : 160
        let name = pane == .right ? "PosthutchRightSplitColumns" : "PosthutchRightSplit"
        let saved = UserDefaults.standard.object(forKey: "NSSplitView Subview Frames \(name)") != nil
        split.autosaveName = name
        if !saved {
            DispatchQueue.main.async { [weak self] in
                guard let split = self?.rightSplit.splitView else { return }
                split.layoutSubtreeIfNeeded()
                let extent = pane == .right ? split.bounds.width : split.bounds.height
                split.setPosition(extent * (pane == .right ? 0.46 : 0.48), ofDividerAt: 0)
            }
        }
    }

    /// The unread count shown for the open list: a smart mailbox's own, or the mailbox's from the core.
    var currentUnread: UInt64? {
        if let kind = list.smartKind { return activeSidebar.smartUnread(kind) }
        guard !list.searchActive, let snapshot = list.currentMailbox else { return nil }
        return (AppModel.shared.mailboxes[snapshot.accountId]?.first { $0.id == snapshot.id } ?? snapshot).unread
    }

    /// The footer's centred line: "3 unread / 18 total" (Modern flat); the long totals line (Classic App).
    private func updateSummary() {
        let theme = Theme.shared
        guard theme.isModern else { status.centerText = ""; return }
        let total = list.rowCount
        guard theme.isClassic else {
            status.centerText = SummaryBar.compact(total: total, unread: list.searchActive ? nil : currentUnread)
            return
        }
        // The agreed mockup's line: "18 messages \u{2014} 3 unread \u{2014} 1 selected (18.6 KB)" (no mailbox size, no deleted count).
        status.centerText = SummaryBar.text(total: total, unread: list.searchActive ? nil : currentUnread, selected: selectedCount,
                                            selectedBytes: selectedBytes)
    }
}
