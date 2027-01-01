// The main window: three panes, toolbar, and the responder-chain actions the
// menus and toolbar send (sync, mark, flag, move, archive, delete, undo).
import AppKit
import SwiftUI

@MainActor
final class MainWindowController: NSWindowController, NSToolbarDelegate, NSMenuItemValidation, NSMenuDelegate {
    private let content = MainViewController()
    private let searchToolbar = SearchToolbar()
    #if DEBUG
    /// The snapshot tool lays out and fills these (`just snapshots`).
    var debugContent: MainViewController { content }
    var debugDrawer: MailboxDrawerController? { drawer }
    func debugRefreshChrome() { applyTheme() }
    #endif

    private enum Item {
        static let compose = NSToolbarItem.Identifier("compose")
        static let sync = NSToolbarItem.Identifier("sync")
        static let archive = NSToolbarItem.Identifier("archive")
        static let move = NSToolbarItem.Identifier("move")
        static let delete = NSToolbarItem.Identifier("delete")
        static let flag = NSToolbarItem.Identifier("flag")
        static let reply = NSToolbarItem.Identifier("reply")
        static let replyAll = NSToolbarItem.Identifier("replyAll")
        static let forward = NSToolbarItem.Identifier("forward")
        static let mailboxes = NSToolbarItem.Identifier("mailboxes")
        static let find = NSToolbarItem.Identifier("find")
        static let track = NSToolbarItem.Identifier("trackSidebar")
    }

    /// The Classic App mailboxes drawer, created the first time that theme is on.
    private var drawer: MailboxDrawerController?

    /// Which flat icon each toolbar item shows (Ultra Modern uses the matching SF Symbol).
    private static let icons: [NSToolbarItem.Identifier: ToolbarIcon] = [
        Item.compose: .compose, Item.sync: .getMail, Item.reply: .reply, Item.replyAll: .replyAll, Item.forward: .forward,
        Item.flag: .flag, Item.archive: .archive, Item.move: .move, Item.delete: .delete, Item.mailboxes: .mailboxes, Item.find: .find,
    ]
    private var toolbar: NSToolbar?
    /// Whether the toolbar's items were last built as flat buttons (so a theme change rebuilds them).
    private var builtFlat: Bool?

    convenience init() {
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1180, height: 760),
            styleMask: [.titled, .closable, .miniaturizable, .resizable],
            backing: .buffered, defer: false)
        window.title = AppModel.productName
        window.toolbarStyle = .expanded
        window.minSize = NSSize(width: 820, height: 480)
        self.init(window: window)
        // The saved frame is read before anything can overwrite it: assigning
        // the content view controller resizes the window, and while an
        // autosave name is set that resize would be saved over the user's
        // frame. So: content first, restore, and only then turn autosave on.
        shouldCascadeWindows = false
        window.contentViewController = content
        let toolbar = NSToolbar(identifier: "PosthutchMainToolbar")
        toolbar.delegate = self
        window.toolbar = toolbar
        self.toolbar = toolbar
        NotificationCenter.default.addObserver(self, selector: #selector(applyTheme), name: .xmAppearanceChanged, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(syncChrome), name: NSWindow.didResizeNotification, object: window)
        applyTheme()
        if !window.setFrameUsingName("PosthutchMainWindow") { window.center() }
        window.setFrameAutosaveName("PosthutchMainWindow")
        content.list.onKeyCommand = { [weak self] command in self?.dispatch(command) }
        content.list.onOpenSelection = { [weak self] in self?.openSelection() }
        content.onMailboxShown = { [weak self] _ in self?.updateTitle() }
        NotificationCenter.default.addObserver(self, selector: #selector(refreshTitle), name: .xmMailboxesChanged, object: nil)
        searchToolbar.onChange = { [weak self] query, choice in self?.content.list.setSearch(query: query, choice: choice) }
        searchToolbar.onEscape = { [weak self] in self?.content.list.focus() }
        AppModel.shared.notifier.visibleMailboxId = { [weak self] in
            guard let window = self?.window, window.isVisible, !window.isMiniaturized else { return nil }
            return self?.currentMailbox?.id
        }
        NotificationCenter.default.addObserver(self, selector: #selector(openMessageRequested(_:)), name: .xmOpenMessage, object: nil)
    }

    @objc private func syncChrome() {
        guard let window else { return }
        ChromeBackground.apply(to: window, enabled: Theme.shared.isModern)
    }

    @objc private func refreshTitle() { updateTitle() }

    override func showWindow(_ sender: Any?) {
        super.showWindow(sender)
        applyDrawer()
    }

    // MARK: Toolbar

    private static let plainItems: [String: NSToolbarItem.Identifier] = [
        "sync": Item.sync, "compose": Item.compose, "reply": Item.reply, "replyAll": Item.replyAll, "forward": Item.forward,
        "archive": Item.archive, "flag": Item.flag, "move": Item.move, "delete": Item.delete, "mailboxes": Item.mailboxes,
        "find": Item.find, "flex": .flexibleSpace, "scope": SearchToolbar.scopeItemId, "search": SearchToolbar.searchItemId,
        "track": Item.track,
    ]

    /// The toolbar for the current look (`ToolbarPlan`): expanded style, labelled buttons packed to the left.
    private func plannedIdentifiers() -> [NSToolbarItem.Identifier] {
        let theme = Theme.shared
        var separators = 0
        return ToolbarPlan.items(modern: theme.isModern, classic: theme.isClassic, layout: theme.settings.toolbarLayout).compactMap { name in
            if name == "|" {
                guard theme.isModern else { return .space }
                separators += 1
                return NSToolbarItem.Identifier("flatSeparator\(separators)")
            }
            return Self.plainItems[name]
        }
    }

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] { plannedIdentifiers() }

    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] { plannedIdentifiers() }

    func toolbar(_ toolbar: NSToolbar, itemForItemIdentifier id: NSToolbarItem.Identifier, willBeInsertedIntoToolbar flag: Bool) -> NSToolbarItem? {
        let flat = Theme.shared.isModern
        func make(_ title: String, _ icon: ToolbarIcon, _ action: Selector, tip: String? = nil) -> NSToolbarItem {
            if flat { return flatItem(title, icon, action, tip: tip) }
            let item = NSToolbarItem(itemIdentifier: id)
            item.label = title
            item.toolTip = tip ?? title
            item.image = icon.image(label: title)
            item.target = nil // first responder chain reaches this controller
            item.action = action
            return item
        }
        func flatItem(_ title: String, _ icon: ToolbarIcon, _ action: Selector, tip: String?) -> FlatToolbarItem {
            let item = FlatToolbarItem(itemIdentifier: id)
            let button = ToolbarButton(title: title, icon: MockupArt.image(icon.artId ?? "", size: ToolbarButton.iconSize, label: title) ?? icon.flatImage(label: title), identifier: id.rawValue)
            button.action = action
            button.target = nil
            item.view = button
            item.label = title
            item.paletteLabel = title
            item.toolTip = tip ?? title
            item.isBordered = false
            item.validator = { [weak self] action in self?.isEnabled(action) ?? true }
            return item
        }
        let classic = Theme.shared.isClassic
        if id.rawValue.hasPrefix("flatSeparator") {
            let item = NSToolbarItem(itemIdentifier: id)
            item.view = ToolbarSeparatorView()
            item.isBordered = false
            return item
        }
        switch id {
        case SearchToolbar.searchItemId: return searchToolbar.searchItem
        case SearchToolbar.scopeItemId: return searchToolbar.scopeItem
        case Item.track:
            return NSTrackingSeparatorToolbarItem(identifier: id, splitView: content.mainSplit.splitView, dividerIndex: 0)
        case Item.compose: return classic ? make(String(localized: "Compose"), .compose, #selector(newMessage(_:)), tip: String(localized: "New Message"))
                                          : make(flat ? String(localized: "Compose") : String(localized: "New Message"), .compose, #selector(newMessage(_:)), tip: String(localized: "New Message"))
        case Item.sync: return flat || !classic ? make(String(localized: "Get Mail"), .getMail, #selector(syncNow(_:)))
                                                  : make(String(localized: "Get"), .getMail, #selector(syncNow(_:)), tip: String(localized: "Get Mail"))
        case Item.reply: return make(String(localized: "Reply"), .reply, #selector(replyToMessage(_:)))
        case Item.replyAll: return make(String(localized: "Reply All"), .replyAll, #selector(replyToAll(_:)))
        case Item.forward: return make(String(localized: "Forward"), .forward, #selector(forwardInline(_:)))
        case Item.flag: return make(String(localized: "Flag"), .flag, #selector(flagMessages(_:)))
        case Item.archive: return make(String(localized: "Archive"), .archive, #selector(archiveMessages(_:)))
        case Item.delete: return make(String(localized: "Delete"), .delete, #selector(deleteMessages(_:)))
        case Item.find: return make(String(localized: "Find"), .find, #selector(focusSearch(_:)), tip: String(localized: "Find in header"))
        case Item.mailboxes where flat:
            let item = flatItem(String(localized: "Mailboxes"), .mailboxes, #selector(toggleMailboxes(_:)), tip: String(localized: "Show or hide the mailboxes drawer"))
            (item.view as? ToolbarButton)?.isOn = drawer?.isOpen == true
            return item
        case Item.move where flat:
            let item = flatItem(String(localized: "Move"), .move, #selector(moveToMailbox(_:)), tip: String(localized: "Move to Mailbox"))
            let menu = NSMenu()
            menu.delegate = self
            (item.view as? ToolbarButton)?.menuProvider = { menu }
            return item
        case Item.mailboxes:
            // A push-on/push-off button: it shows pressed while the drawer is out.
            let item = NSToolbarItem(itemIdentifier: id)
            item.label = String(localized: "Mailboxes")
            item.toolTip = String(localized: "Show or hide the mailboxes drawer")
            let button = NSButton(image: ToolbarIcon.mailboxes.image(label: item.label), target: nil, action: #selector(toggleMailboxes(_:)))
            button.setButtonType(.pushOnPushOff)
            button.bezelStyle = .texturedRounded
            button.imagePosition = .imageOnly
            button.state = drawer?.isOpen == true ? .on : .off
            button.setAccessibilityLabel(item.label)
            button.setAccessibilityIdentifier("MailboxesButton")
            item.view = button
            return item
        case Item.move:
            let item = NSMenuToolbarItem(itemIdentifier: id)
            item.label = String(localized: "Move")
            item.toolTip = String(localized: "Move to Mailbox")
            item.image = ToolbarIcon.move.image(label: String(localized: "Move"))
            item.showsIndicator = true
            let menu = NSMenu()
            menu.delegate = self
            item.menu = menu
            return item
        default: return nil
        }
    }

    /// Expanded toolbar (title on its own centred line, labelled buttons left-aligned under it) in every
    /// theme, with the Modern flat colours in Modern flat and Classic App and the system look in Ultra Modern.
    @objc private func applyTheme() {
        let theme = Theme.shared
        guard let window else { return }
        window.titlebarAppearsTransparent = theme.isModern
        window.toolbarStyle = .expanded
        // The flat looks draw their own labels (ToolbarButton); Ultra Modern keeps the system's.
        toolbar?.displayMode = theme.isModern ? .iconOnly : .iconAndLabel
        let wanted = plannedIdentifiers()
        let flatBuilt = builtFlat != theme.isModern
        builtFlat = theme.isModern
        if let toolbar, flatBuilt || toolbar.items.map(\.itemIdentifier) != wanted {
            while !toolbar.items.isEmpty { toolbar.removeItem(at: 0) }
            for (i, id) in wanted.enumerated() { toolbar.insertItem(withItemIdentifier: id, at: i) }
        }
        searchToolbar.applyLook(classic: theme.isClassic, flat: theme.isModern)
        for item in toolbar?.items ?? [] where !(item.view is ToolbarButton) {
            guard let icon = Self.icons[item.itemIdentifier] else { continue }
            item.image = icon.image(label: item.label)
            if item.itemIdentifier == Item.mailboxes, let button = item.view as? NSButton { button.image = icon.image(label: item.label) }
        }
        ChromeBackground.apply(to: window, enabled: theme.isModern)
        applyDrawer()
        updateTitle()
    }

    /// Attaches the drawer in Classic App (on the chosen side, live) and detaches it otherwise.
    private func applyDrawer() {
        guard let window, window.isVisible else { return }
        if Theme.shared.isClassic {
            if drawer == nil {
                let d = MailboxDrawerController(parent: window, sidebar: content.drawerSidebar, tools: content.folderActions.makeBar())
                d.onStateChanged = { [weak self] in self?.refreshMailboxesButton() }
                drawer = d
            }
            drawer?.attach(side: Theme.shared.settings.drawerSide)
        } else {
            drawer?.detach()
        }
    }

    private func refreshMailboxesButton() {
        guard Theme.shared.isClassic, let item = toolbar?.items.first(where: { $0.itemIdentifier == Item.mailboxes }) else { return }
        (item.view as? NSButton)?.state = drawer?.isOpen == true ? .on : .off
        (item.view as? ToolbarButton)?.isOn = drawer?.isOpen == true
    }

    /// Whether the main-window action `action` is available now (flat toolbar buttons ask this).
    func isEnabled(_ action: Selector) -> Bool {
        let probe = NSMenuItem(title: "", action: action, keyEquivalent: "")
        return validateMenuItem(probe)
    }

    /// "Home \u{2014} INBOX (3 unread)" for a mailbox, "All Inboxes (5 unread)" for a smart mailbox.
    func updateTitle() {
        guard let window else { return }
        defer { syncChrome() }
        let list = content.list
        if let kind = list.smartKind {
            window.title = WindowTitle.text(account: nil, mailbox: SmartMailboxName.title(kind), unread: content.currentUnread ?? 0)
        } else if let snapshot = currentMailbox, let account = AppModel.shared.account(snapshot.accountId) {
            let box = AppModel.shared.mailboxes[snapshot.accountId]?.first { $0.id == snapshot.id } ?? snapshot
            window.title = WindowTitle.text(account: account.config.label, mailbox: box.name, unread: box.unread)
        } else {
            window.title = AppModel.productName
        }
    }

    /// View > Show/Hide Mailboxes and the Mailboxes toolbar button (Classic App).
    @objc func toggleMailboxes(_ sender: Any?) {
        guard Theme.shared.isClassic else { return }
        drawer?.toggle()
    }

    // MARK: Selection helpers

    private var currentMailbox: MailboxInfo? { content.list.currentMailbox }
    /// The mailbox that actions on the selection apply to (a search result's own mailbox).
    private var actionMailbox: MailboxInfo? { content.list.actionMailbox }
    /// The account of the open mailbox, for "New Message" from anywhere.
    var currentAccountId: Int64? { currentMailbox?.accountId }
    private var hasSelection: Bool { content.list.selectedCount > 0 }

    private func hasArchive(for mailbox: MailboxInfo) -> Bool {
        AppModel.shared.mailboxes[mailbox.accountId]?.contains { $0.role == .archive } ?? false
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(syncNow(_:)), #selector(addAccount(_:)), #selector(newMessage(_:)), #selector(showOutbox(_:)),
            #selector(showCheatSheet(_:)), #selector(focusSearch(_:)): return true
        case #selector(zoomInContent(_:)): return content.viewer.zoomPercent < ZoomChoice.steps[ZoomChoice.steps.count - 1]
        case #selector(zoomOutContent(_:)): return content.viewer.zoomPercent > ZoomChoice.steps[0]
        case #selector(zoomActualSize(_:)): return true
        case #selector(toggleMailboxes(_:)):
            item.title = drawer?.isOpen == true ? String(localized: "Hide Mailboxes") : String(localized: "Show Mailboxes")
            return Theme.shared.isClassic
        case #selector(toggleThreaded(_:)):
            item.state = content.list.threaded ? .on : .off
            return currentMailbox != nil && !content.list.searchActive
        case #selector(replyToMessage(_:)), #selector(replyToAll(_:)), #selector(forwardInline(_:)), #selector(forwardAsAttachment(_:)):
            return content.list.selectedCount == 1
        case #selector(markRead(_:)), #selector(markUnread(_:)), #selector(flagMessages(_:)), #selector(unflagMessages(_:)),
            #selector(deleteMessages(_:)):
            return hasSelection
        case #selector(archiveMessages(_:)):
            // Gap: archive fails when the server has no Archive folder; offer it only when there is one.
            guard hasSelection else { return false }
            // A smart mailbox mixes accounts; the core archives each message in its own account.
            if content.list.smartKind != nil { return true }
            guard let box = actionMailbox else { return false }
            return box.role != .archive && hasArchive(for: box)
        case #selector(moveToMailbox(_:)): return hasSelection && content.list.selectionInOneMailbox
        case NSSelectorFromString("undo:"): return AppModel.shared.canUndo()
        default: return true
        }
    }

    // MARK: Actions

    @objc func syncNow(_ sender: Any?) { AppModel.shared.syncAll() }

    // View > Zoom In / Zoom Out / Actual Size: the reading pane of this window only.
    @objc func zoomInContent(_ sender: Any?) { content.viewer.zoom(step: 1) }
    @objc func zoomOutContent(_ sender: Any?) { content.viewer.zoom(step: -1) }
    @objc func zoomActualSize(_ sender: Any?) { content.viewer.zoom(step: 0) }

    @objc func focusSearch(_ sender: Any?) { searchToolbar.focus() }

    /// View > Threaded: per mailbox; sorting is off while on.
    @objc func toggleThreaded(_ sender: Any?) {
        let list = content.list
        guard currentMailbox != nil, !list.searchActive else { return }
        list.setThreaded(!list.threaded)
        AppModel.shared.postStatusMessage(list.threaded
            ? String(localized: "Threaded view: conversations are ordered by newest activity, so sorting is off.")
            : String(localized: "Threaded view off."))
    }

    /// A clicked notification: open that mailbox and select the first previewed message.
    @objc private func openMessageRequested(_ note: Notification) {
        guard let mailboxId = note.userInfo?["mailboxId"] as? Int64 else { return }
        NSApp.activate(ignoringOtherApps: true)
        window?.deminiaturize(nil)
        window?.makeKeyAndOrderFront(nil)
        searchToolbar.clear()
        let list = content.list
        list.pendingReveal = note.userInfo?["messageId"] as? Int64
        if content.sidebar.selectedMailbox?.id == mailboxId { list.refresh() } else { content.sidebar.select(mailboxId: mailboxId) }
    }

    @objc func addAccount(_ sender: Any?) { presentWizard() }

    @objc func markRead(_ sender: Any?) { perform(.markRead) }
    @objc func markUnread(_ sender: Any?) { perform(.markUnread) }
    @objc func flagMessages(_ sender: Any?) { perform(.flag) }
    @objc func unflagMessages(_ sender: Any?) { perform(.unflag) }
    @objc func archiveMessages(_ sender: Any?) { perform(.archive) }
    @objc func deleteMessages(_ sender: Any?) { perform(.delete) }

    @objc func moveToMailbox(_ sender: NSMenuItem) {
        guard let id = sender.representedObject as? Int64 else { return }
        perform(.move, destination: id)
    }

    // MARK: Compose entry points (menus and toolbar; the keys go through `dispatch`)

    @objc func newMessage(_ sender: Any?) { ComposeCoordinator.shared.newMessage(accountId: currentMailbox?.accountId, window: window) }
    @objc func replyToMessage(_ sender: Any?) { withSingleMessage { ComposeCoordinator.shared.reply(messageId: $0, replyAll: false, window: self.window) } }
    @objc func replyToAll(_ sender: Any?) { withSingleMessage { ComposeCoordinator.shared.reply(messageId: $0, replyAll: true, window: self.window) } }
    @objc func forwardInline(_ sender: Any?) { withSingleMessage { ComposeCoordinator.shared.forward(messageId: $0, asAttachment: false, window: self.window) } }
    @objc func forwardAsAttachment(_ sender: Any?) { withSingleMessage { ComposeCoordinator.shared.forward(messageId: $0, asAttachment: true, window: self.window) } }

    @objc func showOutbox(_ sender: Any?) {
        AppModel.shared.outbox.refresh()
        var host: NSViewController?
        host = NSHostingController(rootView: OutboxView(onDone: { if let host { self.content.dismiss(host) } }))
        if let host, content.presentedViewControllers?.isEmpty != false { content.presentAsSheet(host) }
    }

    @objc func showCheatSheet(_ sender: Any?) { Task { await presentCheatSheet() } }

    /// Runs `body` with the one selected message; explains when there is not exactly one.
    private func withSingleMessage(_ body: @escaping (Int64) -> Void) {
        Task {
            let ids = await content.list.selectedMessageIds()
            guard ids.count == 1, let id = ids.first else {
                AppModel.shared.postStatusMessage(String(localized: "Select one message first."))
                return
            }
            body(id)
        }
    }

    /// Double-click: a draft reopens for editing; in Classic App any other message opens in its own window.
    private func openSelection() {
        if currentMailbox?.role == .drafts {
            withSingleMessage { ComposeCoordinator.shared.openDraft(forMessage: $0, window: self.window) }
        } else if Theme.shared.isClassic {
            withSingleMessage { MessageWindowController.show(messageId: $0, from: self.window) }
        }
    }

    @objc func undo(_ sender: Any?) {
        Task { await AppModel.shared.undoLast(window: window) }
    }

    private func perform(_ action: MessageAction, destination: Int64? = nil) {
        Task {
            let ids = await content.list.selectedMessageIds()
            await AppModel.shared.run(action, ids: ids, destination: destination, window: window)
        }
    }

    // MARK: Pine keys (dispatched by the message list only while it has focus)

    private func dispatch(_ command: KeymapCommand) {
        let list = content.list
        let model = AppModel.shared!
        Task {
            switch command {
            case .nextMessage: list.moveSelection(by: 1)
            case .previousMessage: list.moveSelection(by: -1)
            case .pageDown: list.movePage(1)
            case .pageUp: list.movePage(-1)
            case .nextUnread:
                guard list.isPlain else { model.postStatusMessage(String(localized: "Next unread works in the plain mailbox list, not in threaded view or search.")); return }
                if !(await list.jumpToNextUnread()) { model.postStatusMessage(String(localized: "No more unread messages here.")) }
            case .selectAll: list.selectAllRows()
            case .selectByCriteria: await selectByCriteria()
            case .zoom:
                guard list.isPlain else { model.postStatusMessage(String(localized: "Zoom works in the plain mailbox list, not in threaded view or search.")); return }
                let on = list.toggleZoom()
                model.postStatusMessage(on ? String(localized: "Showing only unread or flagged messages. Press z to show all.") : String(localized: "Showing all messages."))
            case .cycleSort:
                guard list.isPlain else { model.postStatusMessage(String(localized: "Sorting is off in threaded view and search results.")); return }
                model.postStatusMessage(String(localized: "Sorted by ") + SortCycle.label(list.cycleSort()) + ".")
            case .cheatSheet: await presentCheatSheet()
            case .focusSearch: searchToolbar.focus()
            case .goToFolder: await goToFolder()
            case .compose: newMessage(nil)
            case .reply: await replyKey()
            case .forward: await forwardKey()
            case .delete, .undelete, .archive, .toggleFlag:
                let ids = await list.selectedMessageIds()
                await model.runCommand(command, target: .messages(ids: ids), window: window)
            case .expunge:
                guard !list.searchActive else { model.postStatusMessage(String(localized: "Open the mailbox to expunge it; search results span mailboxes.")); return }
                guard let box = currentMailbox else { return }
                await model.runCommand(command, target: .mailbox(mailboxId: box.id), window: window)
            case .saveToFolder:
                let ids = await list.selectedMessageIds()
                guard list.selectionInOneMailbox else {
                    model.postStatusMessage(String(localized: "Messages from different mailboxes cannot be moved together."))
                    return
                }
                guard !ids.isEmpty, let box = actionMailbox else { return }
                let options = folderOptions(accountId: box.accountId).filter { $0.id != box.id }
                if let destination = await chooseFolder(title: String(localized: "Save to folder"), options: options) {
                    await model.runCommand(command, target: .messages(ids: ids), destination: destination, window: window)
                }
            }
        }
    }

    private func replyKey() async {
        let ids = await content.list.selectedMessageIds()
        // The message's own mailbox (a search result may be in another
        // account), so "you" is the account the message belongs to (F-012).
        guard ids.count == 1, let id = ids.first, let box = actionMailbox ?? currentMailbox else {
            AppModel.shared.postStatusMessage(String(localized: "Select one message to reply to."))
            return
        }
        let own = AppModel.shared.account(box.accountId)?.config.email ?? ""
        ComposeCoordinator.shared.replyAsking(messageId: id, ownAddress: own, window: window)
    }

    private func forwardKey() async {
        let ids = await content.list.selectedMessageIds()
        guard ids.count == 1, let id = ids.first else {
            AppModel.shared.postStatusMessage(String(localized: "Select one message to forward."))
            return
        }
        ComposeCoordinator.shared.forwardAsking(messageId: id, window: window)
    }

    private func selectByCriteria() async {
        guard let box = currentMailbox else { return }
        let picked: SelectionCriteria? = await presentSheet(over: content) { finish in AnyView(CriteriaSheetView(onPick: finish)) }
        guard let criteria = picked else { return }
        let core = AppModel.shared.core, id = box.id
        do {
            let ids = try await Task.detached { try core.selectMessages(mailboxId: id, criteria: criteria) }.value
            content.list.select(messageIds: ids)
            AppModel.shared.postStatusMessage(ids.isEmpty ? String(localized: "No messages match.") : String(localized: "Selected \(Describe.messages(UInt64(ids.count))). Act on them with the keys or the Message menu."))
        } catch {
            AppModel.shared.show(error: Describe.error(error), window: window)
        }
        content.list.focus()
    }

    private func folderOptions(accountId: Int64? = nil) -> [FolderOption] {
        let model = AppModel.shared!
        let ids = accountId.map { [$0] } ?? model.accounts.map(\.id)
        let prefixed = accountId == nil && model.accounts.count > 1
        return ids.flatMap { id -> [FolderOption] in
            let owner = model.account(id)?.config.label ?? ""
            return MailboxTree.flatten(MailboxTree.build(model.mailboxes[id] ?? [])).map { box in
                let path = box.path.isEmpty ? box.name : box.path.joined(separator: " / ")
                return FolderOption(id: box.id, title: prefixed ? "\(owner): \(path)" : path)
            }
        }
    }

    private func chooseFolder(title: String, options: [FolderOption]) async -> Int64? {
        let picked: Int64? = await presentSheet(over: content) { finish in AnyView(FolderChooserView(title: title, options: options, onPick: finish)) }
        content.list.focus()
        return picked
    }

    private func goToFolder() async {
        if let id = await chooseFolder(title: String(localized: "Go to folder"), options: folderOptions()) { content.sidebar.select(mailboxId: id) }
        content.list.focus()
    }

    private func presentCheatSheet() async {
        let core = AppModel.shared.core
        let entries = core.keymap(), purist = core.pinePuristMode()
        let _: Bool? = await presentSheet(over: content) { finish in
            AnyView(CheatSheetView(entries: entries, purist: purist, onDone: { finish(true) }))
        }
        content.list.focus()
    }

    // MARK: Move menu (built from the current account's mailboxes)

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        guard content.list.selectionInOneMailbox else {
            let note = menu.addItem(withTitle: String(localized: "Messages from different mailboxes cannot be moved together."), action: nil, keyEquivalent: "")
            note.isEnabled = false
            return
        }
        guard let box = actionMailbox else { return }
        let nodes = MailboxTree.build(AppModel.shared.mailboxes[box.accountId] ?? [])
        for target in MailboxTree.flatten(nodes) where target.id != box.id {
            let item = NSMenuItem(title: target.path.isEmpty ? target.name : target.path.joined(separator: " / "),
                                  action: #selector(moveToMailbox(_:)), keyEquivalent: "")
            item.representedObject = target.id
            menu.addItem(item)
        }
    }

    // MARK: Wizard

    func presentWizard() {
        var host: NSViewController?
        let view = SetupWizardView(onDone: { [weak self] in
            if let host { self?.content.dismiss(host) }
        })
        host = NSHostingController(rootView: view.environmentObject(AppModel.shared))
        if let host { content.presentAsSheet(host) }
    }
}
