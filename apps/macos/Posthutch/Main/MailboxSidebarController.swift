// Left pane: accounts with their mailbox trees (NSOutlineView source list).
import AppKit

extension Notification.Name {
    static let xmFolderColorsChanged = Notification.Name("posthutch.folderColorsChanged")
}

private final class AccountNode {
    let info: AccountInfo
    var children: [MailboxNode] = []
    init(_ info: AccountInfo) { self.info = info }
}

/// The "Smart Mailboxes" heading (Sidebar > Accounts and Smart Mailboxes) and its rows.
private final class SmartSectionNode {
    var children: [SmartNode] = SmartNode.all
}

private final class SmartNode {
    let kind: SmartMailboxKind
    var info: SmartMailboxInfo?
    init(_ kind: SmartMailboxKind) { self.kind = kind }

    static var all: [SmartNode] { [SmartNode(.allInboxes), SmartNode(.flagged), SmartNode(.unread)] }

    var title: String { SmartMailboxName.title(kind) }

    var symbol: String {
        switch kind {
        case .allInboxes: return "tray.2"
        case .flagged: return "flag"
        case .unread: return "envelope.badge"
        }
    }
}

@MainActor
final class MailboxSidebarController: NSViewController, NSOutlineViewDataSource, NSOutlineViewDelegate, NSMenuDelegate {
    private let outline = NSOutlineView()
    private let scroll = NSScrollView()
    private var accounts: [AccountNode] = []
    private var smartSection: SmartSectionNode?
    private var restoringSelection = false
    /// Mailbox currently being tinted via NSColorPanel.
    private var colorPanelMailboxId: Int64?

    /// The Classic App drawer's list (no column headers, flat folder icons). The same class serves the
    /// main-window sidebar in the other themes.
    let isDrawer: Bool

    init(drawer: Bool = false) {
        isDrawer = drawer
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Called with the selected mailbox, or nil when nothing is selected.
    var onSelect: ((MailboxInfo?) -> Void)?
    /// Called when a smart mailbox is selected instead.
    var onSelectSmart: ((SmartMailboxKind) -> Void)?
    private(set) var selectedMailbox: MailboxInfo?
    /// The smart mailbox selected, if any (`selectedMailbox` is nil then).
    private(set) var selectedSmart: SmartMailboxKind?
    /// Smart mailbox counts were (re)read; the footer and the window title follow.
    var onCountsChanged: (() -> Void)?

    /// The unread count of a smart mailbox, once read (nil when the section is off or not loaded yet).
    func smartUnread(_ kind: SmartMailboxKind) -> UInt64? { findSmart(kind)?.info?.unread }

    override func loadView() {
        let column = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("mailbox"))
        outline.addTableColumn(column)
        outline.outlineTableColumn = column
        outline.headerView = nil
        if isDrawer { outline.setAccessibilityIdentifier("MailboxDrawer") }
        outline.dataSource = self
        outline.delegate = self
        let contextMenu = NSMenu(title: String(localized: "Folder"))
        contextMenu.delegate = self
        outline.menu = contextMenu
        outline.setAccessibilityLabel(String(localized: "Mailboxes"))
        scroll.documentView = outline
        scroll.hasVerticalScroller = true
        view = scroll
        NotificationCenter.default.addObserver(self, selector: #selector(themeChanged), name: .xmAppearanceChanged, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(folderColorsChanged), name: .xmFolderColorsChanged, object: nil)
        applyTheme(reload: false)
        NotificationCenter.default.addObserver(self, selector: #selector(refresh), name: .xmAccountsChanged, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(refresh), name: .xmMailboxesChanged, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(smartChanged), name: .xmSmartMailboxesChanged, object: nil)
        refresh()
    }

    #if DEBUG
    /// The snapshot tool shows synthetic folders (one per role plus custom ones) under one account.
    func debugShowSamples(account: AccountInfo, mailboxes boxes: [MailboxInfo], select: Int64) {
        debugShowSamples(accounts: [(account, boxes)], select: select)
    }

    func debugShowSamples(accounts samples: [(AccountInfo, [MailboxInfo])], smart: [SmartMailboxInfo] = [], select: Int64?) {
        accounts = samples.map { info, boxes in
            let node = AccountNode(info)
            node.children = MailboxTree.build(boxes)
            return node
        }
        smartSection = Theme.shared.settings.sidebarContent == .withSmartMailboxes ? SmartSectionNode() : nil
        for node in smartSection?.children ?? [] { node.info = smart.first { $0.kind == node.kind } }
        restoringSelection = true
        reloadTree()
        if let select, let target = findNode(mailboxId: select) { outline.selectRowIndexes([outline.row(forItem: target)], byExtendingSelection: false) }
        else if select == nil, let first = smartSection?.children.first { outline.selectRowIndexes([outline.row(forItem: first)], byExtendingSelection: false) }
        restoringSelection = false
    }
    #endif

    // MARK: Theme

    @objc private func themeChanged() { applyTheme(reload: true) }
    @objc private func folderColorsChanged() {
        let selected = outline.selectedRowIndexes
        restoringSelection = true
        outline.reloadData()
        if !selected.isEmpty { outline.selectRowIndexes(selected, byExtendingSelection: false) }
        restoringSelection = false
    }

    private func applyTheme(reload: Bool) {
        let theme = Theme.shared
        if theme.isModern {
            outline.style = .plain
            outline.floatsGroupRows = false
            outline.indentationPerLevel = 12
            // The Classic drawer's list sits in a white well; the sidebar is the blue-grey source list.
            let background = theme.color(isDrawer ? .listBg : .sourceBg)
            outline.backgroundColor = background
            scroll.drawsBackground = true
            scroll.backgroundColor = background
        } else {
            outline.style = .sourceList
            outline.rowSizeStyle = .default
            outline.floatsGroupRows = true
            outline.indentationPerLevel = 14
            outline.backgroundColor = .clear
            scroll.drawsBackground = false
        }
        theme.style(scrollView: scroll)
        guard reload else { return }
        let wantsSmart = theme.settings.sidebarContent == .withSmartMailboxes
        if wantsSmart != (smartSection != nil) {
            smartSection = wantsSmart ? SmartSectionNode() : nil
            if wantsSmart { loadSmart() }
        }
        // The other sidebar may have been used meanwhile; the saved selection is the shared truth.
        let keep = AppModel.shared?.listState.selectedMailboxId ?? selectedMailbox?.id
        restoringSelection = true
        reloadTree()
        if let smart = selectedSmart, let node = findSmart(smart) {
            outline.selectRowIndexes([outline.row(forItem: node)], byExtendingSelection: false)
        } else if let keep, let node = findNode(mailboxId: keep) {
            let row = outline.row(forItem: node)
            if row >= 0 { outline.selectRowIndexes([row], byExtendingSelection: false) }
        }
        restoringSelection = false
    }

    private func reloadTree() {
        outline.reloadData()
        if let smartSection { outline.expandItem(smartSection) }
        accounts.forEach { outline.expandItem($0) }
    }

    func outlineView(_ outlineView: NSOutlineView, rowViewForItem item: Any) -> NSTableRowView? {
        guard Theme.shared.isModern else { return nil }
        let id = NSUserInterfaceItemIdentifier("flatSidebarRow")
        let view = (outlineView.makeView(withIdentifier: id, owner: self) as? FlatRowView) ?? { let v = FlatRowView(); v.identifier = id; v.isSidebar = true; return v }()
        return view
    }

    func outlineView(_ outlineView: NSOutlineView, heightOfRowByItem item: Any) -> CGFloat {
        isHeading(item) && Theme.shared.isModern ? Theme.shared.sidebarRowHeight + 2 : Theme.shared.sidebarRowHeight
    }

    private func isHeading(_ item: Any) -> Bool { item is AccountNode || item is SmartSectionNode }

    // MARK: Refresh

    @objc private func smartChanged() { loadSmart() }

    /// Smart mailbox totals and unread counts (a local read, off the main actor).
    private func loadSmart() {
        guard smartSection != nil, let core = AppModel.shared?.core else { return }
        Task {
            let infos = (try? await Task.detached { try core.smartMailboxes() }.value) ?? []
            guard let section = smartSection else { return }
            for node in section.children { node.info = infos.first { $0.kind == node.kind } }
            for node in section.children { outline.reloadItem(node) }
            onCountsChanged?()
        }
    }

    @objc private func refresh() {
        guard let model = AppModel.shared else { return }
        let previous = selectedMailbox?.id
        accounts = model.accounts.map { info in
            let node = AccountNode(info)
            node.children = MailboxTree.build(model.mailboxes[info.id] ?? [])
            return node
        }
        if Theme.shared.settings.sidebarContent == .withSmartMailboxes {
            if smartSection == nil { smartSection = SmartSectionNode() }
            loadSmart()
        } else {
            smartSection = nil
        }
        restoringSelection = true
        reloadTree()
        var restored: MailboxNode?
        if let previous { restored = findNode(mailboxId: previous) }
        if restored == nil, selectedSmart == nil, previous == nil || selectedMailbox == nil {
            // First load: the mailbox open when the app last quit, else the first account's inbox.
            if let saved = model.listState.selectedMailboxId { restored = findNode(mailboxId: saved) }
            // Wait for every account's folders before giving up on the saved one.
            let allLoaded = model.accounts.allSatisfy { model.mailboxes[$0.id] != nil }
            if restored == nil, model.listState.selectedMailboxId == nil || allLoaded { restored = accounts.lazy.compactMap { $0.children.first { $0.mailbox?.role == .inbox } }.first }
        }
        if let kind = selectedSmart, let node = findSmart(kind) {
            outline.selectRowIndexes([outline.row(forItem: node)], byExtendingSelection: false)
            restoringSelection = false
            return
        }
        if selectedSmart != nil { selectedSmart = nil }
        if let restored {
            expandAncestors(of: restored)
            let row = outline.row(forItem: restored)
            if row >= 0 { outline.selectRowIndexes([row], byExtendingSelection: false) }
        }
        restoringSelection = false
        let now = restored?.mailbox
        // Counts change on refresh; tell the list only when the mailbox itself changed.
        if now?.id != selectedMailbox?.id { selectedMailbox = now; onSelect?(now) } else { selectedMailbox = now }
    }

    /// Selects a mailbox by id (`g` go to folder); the list follows through `onSelect`.
    func select(mailboxId: Int64) {
        guard let node = findNode(mailboxId: mailboxId) else { return }
        expandAncestors(of: node)
        let row = outline.row(forItem: node)
        guard row >= 0 else { return }
        outline.selectRowIndexes([row], byExtendingSelection: false)
        outline.scrollRowToVisible(row)
    }

    /// Selects a smart mailbox row (when the sidebar shows them).
    func select(smart kind: SmartMailboxKind) {
        guard let node = findSmart(kind) else { return }
        let row = outline.row(forItem: node)
        guard row >= 0 else { return }
        outline.selectRowIndexes([row], byExtendingSelection: false)
    }

    private func findSmart(_ kind: SmartMailboxKind) -> SmartNode? { smartSection?.children.first { $0.kind == kind } }

    private func findNode(mailboxId: Int64) -> MailboxNode? {
        func search(_ nodes: [MailboxNode]) -> MailboxNode? {
            for n in nodes {
                if n.mailbox?.id == mailboxId { return n }
                if let f = search(n.children) { return f }
            }
            return nil
        }
        for a in accounts { if let f = search(a.children) { return f } }
        return nil
    }

    private func expandAncestors(of target: MailboxNode) {
        func path(_ nodes: [MailboxNode], _ trail: [MailboxNode]) -> [MailboxNode]? {
            for n in nodes {
                if n === target { return trail }
                if let p = path(n.children, trail + [n]) { return p }
            }
            return nil
        }
        for a in accounts { if let p = path(a.children, []) { p.forEach { outline.expandItem($0) } } }
    }

    // MARK: Data source

    func outlineView(_ outlineView: NSOutlineView, numberOfChildrenOfItem item: Any?) -> Int {
        switch item {
        case nil: return accounts.count + (smartSection == nil ? 0 : 1)
        case let s as SmartSectionNode: return s.children.count
        case let a as AccountNode: return a.children.count
        case let n as MailboxNode: return n.children.count
        default: return 0
        }
    }

    func outlineView(_ outlineView: NSOutlineView, child index: Int, ofItem item: Any?) -> Any {
        switch item {
        case let s as SmartSectionNode: return s.children[index]
        case let a as AccountNode: return a.children[index]
        case let n as MailboxNode: return n.children[index]
        default:
            if let smartSection { return index == 0 ? smartSection : accounts[index - 1] }
            return accounts[index]
        }
    }

    func outlineView(_ outlineView: NSOutlineView, isItemExpandable item: Any) -> Bool {
        if isHeading(item) { return true }
        return !((item as? MailboxNode)?.children.isEmpty ?? true)
    }

    func outlineView(_ outlineView: NSOutlineView, isGroupItem item: Any) -> Bool { isHeading(item) }

    func outlineView(_ outlineView: NSOutlineView, shouldSelectItem item: Any) -> Bool {
        item is SmartNode || (item as? MailboxNode)?.mailbox != nil
    }

    private static func symbol(_ role: MailboxRole) -> String {
        switch role {
        case .inbox: return "tray"
        case .drafts: return "doc"
        case .sent: return "paperplane"
        case .archive: return "archivebox"
        case .junk: return "xmark.bin"
        case .trash: return "trash"
        case .all: return "tray.full"
        case .flagged: return "flag"
        case .other: return "folder"
        }
    }

    func outlineView(_ outlineView: NSOutlineView, viewFor tableColumn: NSTableColumn?, item: Any) -> NSView? {
        let id = NSUserInterfaceItemIdentifier("cell")
        let cell = (outlineView.makeView(withIdentifier: id, owner: self) as? SidebarCell) ?? SidebarCell(identifier: id)
        switch item {
        case is SmartSectionNode:
            cell.configure(title: String(localized: "Smart Mailboxes"), icon: nil, coloredIcon: false, badge: 0, group: true)
        case let a as AccountNode:
            cell.configure(title: a.info.config.label, icon: nil, coloredIcon: false, badge: 0, group: true)
        case let smart as SmartNode:
            let image = NSImage(systemSymbolName: smart.symbol, accessibilityDescription: smart.title)
            cell.configure(title: smart.title, icon: image, coloredIcon: false, badge: smart.kind == .flagged ? 0 : (smart.info?.unread ?? 0), group: false)
        case let n as MailboxNode:
            // Icons follow the folder's effective role from the core (a re-assigned Trash/Archive/Junk changes it).
            let role = n.mailbox?.role ?? .other
            let theme = Theme.shared
            if theme.isModern {
                let path = (n.mailbox?.path.isEmpty == false ? n.mailbox?.path.joined(separator: "/") : n.mailbox?.name) ?? n.title
                let customColor = n.mailbox.flatMap { AppModel.shared?.listState.folderColor(mailboxId: $0.id) }
                let image = FolderIcon.image(role: role, path: path, set: theme.effectiveFolderIcons, customColor: customColor, size: theme.folderIconSize, label: n.title)
                cell.configure(title: n.title, icon: image, coloredIcon: true, badge: n.mailbox?.unread ?? 0, group: false)
            } else {
                let image = NSImage(systemSymbolName: Self.symbol(role), accessibilityDescription: n.title)
                cell.configure(title: n.title, icon: image, coloredIcon: false, badge: n.mailbox?.unread ?? 0, group: false)
            }
        default: break
        }
        return cell
    }

    // MARK: Folder Colour Context Menu

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        let row = outline.clickedRow
        guard row >= 0, let node = outline.item(atRow: row) as? MailboxNode, let box = node.mailbox else { return }
        guard Theme.shared.isModern, box.role == .other else { return }
        let current = AppModel.shared?.listState.folderColor(mailboxId: box.id)
        let header = NSMenuItem(title: String(localized: "Folder Colour"), action: nil, keyEquivalent: "")
        header.isEnabled = false
        menu.addItem(header)
        for preset in FolderColors.presets {
            let item = NSMenuItem(title: preset.name, action: #selector(pickPresetColor(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = FolderColorSelection(mailboxId: box.id, hex: preset.hex)
            item.image = Self.swatchImage(hex: preset.hex)
            item.state = current == preset.hex ? .on : .off
            menu.addItem(item)
        }
        menu.addItem(.separator())
        let custom = NSMenuItem(title: String(localized: "Custom Colour\u{2026}"), action: #selector(openCustomColorPanel(_:)), keyEquivalent: "")
        custom.target = self
        custom.representedObject = NSNumber(value: box.id)
        menu.addItem(custom)
        let reset = NSMenuItem(title: String(localized: "Reset to Default"), action: #selector(resetFolderColor(_:)), keyEquivalent: "")
        reset.target = self
        reset.representedObject = NSNumber(value: box.id)
        reset.isEnabled = current != nil
        menu.addItem(reset)
    }

    private final class FolderColorSelection: NSObject {
        let mailboxId: Int64
        let hex: UInt32
        init(mailboxId: Int64, hex: UInt32) { self.mailboxId = mailboxId; self.hex = hex }
    }

    private static func swatchImage(hex: UInt32) -> NSImage {
        let size = NSSize(width: 14, height: 14)
        let img = NSImage(size: size, flipped: false) { rect in
            let inset = rect.insetBy(dx: 1.5, dy: 1.5)
            let circle = NSBezierPath(ovalIn: inset)
            NSColor(srgbRed: CGFloat((hex >> 16) & 0xff) / 255, green: CGFloat((hex >> 8) & 0xff) / 255, blue: CGFloat(hex & 0xff) / 255, alpha: 1).setFill()
            circle.fill()
            NSColor.black.withAlphaComponent(0.25).setStroke()
            circle.lineWidth = 1
            circle.stroke()
            return true
        }
        img.isTemplate = false
        return img
    }

    @objc private func pickPresetColor(_ sender: NSMenuItem) {
        guard let sel = sender.representedObject as? FolderColorSelection else { return }
        AppModel.shared?.listState.setFolderColor(sel.hex, mailboxId: sel.mailboxId)
        NotificationCenter.default.post(name: .xmFolderColorsChanged, object: nil)
    }

    @objc private func resetFolderColor(_ sender: NSMenuItem) {
        guard let id = (sender.representedObject as? NSNumber)?.int64Value else { return }
        AppModel.shared?.listState.setFolderColor(nil, mailboxId: id)
        NotificationCenter.default.post(name: .xmFolderColorsChanged, object: nil)
    }

    @objc private func openCustomColorPanel(_ sender: NSMenuItem) {
        guard let id = (sender.representedObject as? NSNumber)?.int64Value else { return }
        colorPanelMailboxId = id
        let panel = NSColorPanel.shared
        panel.showsAlpha = false
        if let existing = AppModel.shared?.listState.folderColor(mailboxId: id) {
            panel.color = NSColor(srgbRed: CGFloat((existing >> 16) & 0xff) / 255, green: CGFloat((existing >> 8) & 0xff) / 255, blue: CGFloat(existing & 0xff) / 255, alpha: 1)
        }
        panel.setTarget(self)
        panel.setAction(#selector(colorPanelChanged(_:)))
        panel.orderFront(nil)
    }

    @objc private func colorPanelChanged(_ sender: NSColorPanel) {
        guard let id = colorPanelMailboxId, let rgb = sender.color.usingColorSpace(.sRGB) else { return }
        let r = UInt32((max(0, min(1, rgb.redComponent)) * 255).rounded())
        let g = UInt32((max(0, min(1, rgb.greenComponent)) * 255).rounded())
        let b = UInt32((max(0, min(1, rgb.blueComponent)) * 255).rounded())
        let hex = (r << 16) | (g << 8) | b
        AppModel.shared?.listState.setFolderColor(hex, mailboxId: id)
        NotificationCenter.default.post(name: .xmFolderColorsChanged, object: nil)
    }

    func outlineViewSelectionDidChange(_ notification: Notification) {
        guard !restoringSelection else { return }
        let item = outline.item(atRow: outline.selectedRow)
        if let smart = item as? SmartNode {
            selectedSmart = smart.kind
            selectedMailbox = nil
            onSelectSmart?(smart.kind)
            return
        }
        selectedSmart = nil
        let node = item as? MailboxNode
        selectedMailbox = node?.mailbox
        if let id = node?.mailbox?.id { AppModel.shared.listState.selectedMailboxId = id }
        onSelect?(node?.mailbox)
    }
}

private final class SidebarCell: NSTableCellView {
    private let icon = NSImageView()
    private let label = NSTextField(labelWithString: "")
    private let badge = UnreadBadgeView()
    private var unread: UInt64 = 0

    convenience init(identifier: NSUserInterfaceItemIdentifier) {
        self.init(frame: .zero)
        self.identifier = identifier
        label.lineBreakMode = .byTruncatingTail
        badge.setContentCompressionResistancePriority(.required, for: .horizontal)
        badge.setContentHuggingPriority(.required, for: .horizontal)
        for v in [icon, label, badge] { v.translatesAutoresizingMaskIntoConstraints = false; addSubview(v) }
        textField = label
        imageView = icon
        NSLayoutConstraint.activate([
            icon.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 2),
            icon.centerYAnchor.constraint(equalTo: centerYAnchor),
            icon.widthAnchor.constraint(equalToConstant: 16),
            icon.heightAnchor.constraint(equalToConstant: 16),
            label.leadingAnchor.constraint(equalTo: icon.trailingAnchor, constant: 6),
            label.centerYAnchor.constraint(equalTo: centerYAnchor),
            badge.leadingAnchor.constraint(greaterThanOrEqualTo: label.trailingAnchor, constant: 4),
            badge.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -6),
            badge.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
        // Fixed insets and widths must not be required: while the sidebar is
        // collapsed or being laid out at near-zero width they would force a
        // negative width ("Invalid view geometry").
        for c in constraints where c.firstAttribute != .centerY { c.priority = .defaultHigh }
        iconWidth = constraints.first { $0.firstAttribute == .width && $0.firstItem === icon }
        iconHeight = constraints.first { $0.firstAttribute == .height && $0.firstItem === icon }
        labelLeading = constraints.first { $0.firstItem === label && $0.firstAttribute == .leading }
    }

    private var isGroup = false
    private var coloredIcon = false
    private var iconWidth: NSLayoutConstraint?
    private var iconHeight: NSLayoutConstraint?
    private var labelLeading: NSLayoutConstraint?

    override var backgroundStyle: NSView.BackgroundStyle { didSet { refreshColors() } }

    private func refreshColors() {
        let theme = Theme.shared
        let selected = backgroundStyle == .emphasized && theme.isModern
        badge.update(count: unread, selected: selected, style: theme.settings.unreadCounts, fontSize: max(10, theme.listFontSize - 2.5))
        if !theme.isModern {
            label.textColor = .labelColor
            icon.contentTintColor = nil
            return
        }
        if coloredIcon { icon.contentTintColor = nil } else {
            icon.contentTintColor = selected ? theme.color(.sourceSelText) : theme.color(.accent)
        }
        label.textColor = selected ? theme.color(.sourceSelText) : theme.color(isGroup ? .sourceHeader : .sourceText)
    }

    func configure(title: String, icon image: NSImage?, coloredIcon colored: Bool, badge count: UInt64, group: Bool) {
        let theme = Theme.shared
        isGroup = group
        coloredIcon = colored
        unread = count
        let edge = colored ? theme.folderIconSize : 16
        iconWidth?.constant = edge
        iconHeight?.constant = edge
        // Modern flat: grey uppercase section headings with the disclosure triangle inline.
        label.stringValue = group && theme.isModern ? title.uppercased() : title
        icon.image = image
        icon.isHidden = image == nil
        labelLeading?.constant = image == nil ? -edge : 6
        if group && theme.isModern {
            label.font = theme.sectionHeaderFont
        } else {
            label.font = theme.listFont(bold: count > 0 && !group)
        }
        refreshColors()
        setAccessibilityLabel(count > 0 ? String(localized: "\(title), \(count) unread") : title)
    }
}
