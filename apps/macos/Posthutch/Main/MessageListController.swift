// Middle pane: a virtualised message list. The table asks for `count` rows;
// row data comes from `RowPager` windows, loaded off the main thread, so memory
// and latency do not depend on the mailbox size. One list serves three modes:
// the plain mailbox (messageWindow), the threaded mailbox (threadWindow), and
// search results (searchWindow); they differ only in the count/window calls.
import AppKit

/// One list row: a message plus where it came from (search) and its thread depth.
struct ListRow: Sendable {
    var summary: MessageSummary
    var depth: UInt32 = 0
    /// Set for search results.
    var mailboxId: Int64?
    var accountId: Int64?
}

private final class ListTextCell: NSTableCellView {
    private var leading: NSLayoutConstraint?

    /// The colour when the row is not selected; white-on-accent applies when it is.
    var baseColor: NSColor = .labelColor { didSet { refreshColor() } }

    override var backgroundStyle: NSView.BackgroundStyle { didSet { refreshColor() } }

    func refreshColor() {
        let selected = backgroundStyle == .emphasized && Theme.shared.isModern
        textField?.textColor = selected ? Theme.shared.color(.listSelText) : baseColor
    }

    convenience init(identifier: NSUserInterfaceItemIdentifier) {
        self.init(frame: .zero)
        self.identifier = identifier
        let t = NSTextField(labelWithString: "")
        t.lineBreakMode = .byTruncatingTail
        t.translatesAutoresizingMaskIntoConstraints = false
        addSubview(t)
        textField = t
        let lead = t.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 2)
        // Not required: a column dragged very narrow must not produce a negative width.
        let trail = t.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -2)
        trail.priority = .defaultHigh
        leading = lead
        NSLayoutConstraint.activate([lead, trail, t.centerYAnchor.constraint(equalTo: centerYAnchor)])
    }

    func setIndent(_ points: CGFloat) { leading?.constant = 2 + points }
}

/// A table that offers key presses to the Pine keymap before its own handling.
final class KeyTable: NSTableView {
    /// Returns true if the key press was consumed.
    var onKeyDown: ((NSEvent) -> Bool)?

    override func keyDown(with event: NSEvent) {
        if onKeyDown?(event) == true { return }
        super.keyDown(with: event)
    }
}

@MainActor
final class MessageListController: NSViewController, NSTableViewDataSource, NSTableViewDelegate, NSMenuDelegate {
    private let table = KeyTable()
    private let pager = RowPager<ListRow>()
    private let emptyLabel = NSTextField(labelWithString: "")
    private let scroll = NSScrollView()
    /// Row count of the open mailbox or search, for the status bar.
    var onCountChanged: ((Int) -> Void)?
    private var mailbox: MailboxInfo?
    /// The open smart mailbox (0.5), if any: its rows come from every account's mailboxes, like a wide search.
    private(set) var smartKind: SmartMailboxKind?
    private var sort: SortOrder = .dateDescending
    private var selectionTimer: Timer?
    private var gate = StaleGate()
    /// The Threaded toggle for the open mailbox (persisted per mailbox).
    private(set) var threaded = false
    /// The active search, if any. Results replace the mailbox's messages.
    private var search: (query: String, choice: SearchScopeChoice)?
    private var sortPrototypes: [String: NSSortDescriptor] = [:]
    private var applyingMode = false
    private var adjustingColumns = false
    /// A message to select once the next reload finishes (a clicked notification).
    var pendingReveal: Int64?
    /// `pendingReveal` was not among the first rows; show it in the viewer anyway.
    var onRevealFailed: ((Int64) -> Void)?
    /// Zoom (`z`): show only unread or flagged messages.
    private(set) var filter: ListFilter = .all
    /// Messages chosen by criteria (`;`). Rows of a virtualised list cannot all
    /// be highlighted, so this set stands in for the row selection until the
    /// user selects, sorts, zooms, or the list reloads.
    private var explicitSelection: [Int64]?

    /// A keymap command was pressed while the list had focus.
    var onKeyCommand: ((KeymapCommand) -> Void)?
    /// Double-click on a row.
    var onOpenSelection: (() -> Void)?

    /// Selected row count and their total size (nil while some are not loaded), for the Classic summary bar.
    var onSelectionSummary: ((_ count: Int, _ bytes: UInt64?) -> Void)?
    /// Row count of the list right now (messages, threaded rows, or search hits).
    var rowCount: Int { pager.count }

    /// The single selected message (nil for none or several), debounced.
    var onSelectionChanged: ((MessageSummary?, _ selectedCount: Int) -> Void)?

    private static let todayFormat: DateFormatter = {
        let f = DateFormatter(); f.dateStyle = .none; f.timeStyle = .short; return f
    }()
    private static let dayFormat: DateFormatter = {
        let f = DateFormatter(); f.dateStyle = .short; f.timeStyle = .none; return f
    }()

    var selectedCount: Int { explicitSelection?.count ?? table.numberOfSelectedRows }
    var hasFocus: Bool { view.window?.firstResponder === table }
    var currentMailbox: MailboxInfo? { mailbox }
    var searchActive: Bool { search != nil }
    /// Rows may come from several mailboxes (search results and smart mailboxes).
    private var spansMailboxes: Bool { search != nil || smartKind != nil }
    /// Plain mailbox list: zoom and next-unread apply only here.
    var isPlain: Bool { !threaded && search == nil && smartKind == nil }
    /// The core can order this list by column (the plain list and smart mailboxes).
    private var sortable: Bool { !threaded && search == nil }

    /// True when every selected row is known to be in one mailbox (Move is refused for a mixed selection).
    var selectionInOneMailbox: Bool {
        guard spansMailboxes else { return true }
        var seen: Int64?
        for row in table.selectedRowIndexes {
            guard let id = pager.row(at: row)?.mailboxId else { return false }
            if let seen, seen != id { return false }
            seen = id
        }
        return explicitSelection == nil
    }

    /// The mailbox that actions on the selection apply to: for a search result
    /// that is the result's own mailbox, otherwise the open mailbox.
    var actionMailbox: MailboxInfo? {
        guard spansMailboxes, table.selectedRow >= 0, let hit = pager.row(at: table.selectedRow),
              let mid = hit.mailboxId, let aid = hit.accountId else { return mailbox }
        return AppModel.shared.mailboxes[aid]?.first { $0.id == mid } ?? mailbox
    }

    override func loadView() {
        func column(_ id: String, _ title: String, width: CGFloat, min: CGFloat, sortKey: String?) -> NSTableColumn {
            let c = NSTableColumn(identifier: NSUserInterfaceItemIdentifier(id))
            c.headerCell = FlatHeaderCell(textCell: title)
            c.title = title
            c.width = width
            c.minWidth = min
            // Only Subject stretches with the window; the other columns keep their width.
            c.resizingMask = .userResizingMask
            if let sortKey { c.sortDescriptorPrototype = NSSortDescriptor(key: sortKey, ascending: true) }
            return c
        }
        let flag = column("flag", "\u{2691}", width: 22, min: 22, sortKey: nil)
        flag.maxWidth = 22
        flag.headerToolTip = String(localized: "Flagged")
        flag.headerCell.setAccessibilityLabel(String(localized: "Flag"))
        table.addTableColumn(flag)
        let status = column("status", "", width: 22, min: 22, sortKey: nil)
        status.maxWidth = 22
        status.headerToolTip = String(localized: "Unread, flagged, answered")
        status.headerCell.setAccessibilityLabel(String(localized: "Status"))
        table.addTableColumn(status)
        table.addTableColumn(column("number", "#", width: 44, min: 30, sortKey: nil))
        table.addTableColumn(column("from", String(localized: "From"), width: 130, min: 80, sortKey: "from"))
        table.addTableColumn(column("to", String(localized: "To"), width: 180, min: 80, sortKey: nil))
        let subject = column("subject", String(localized: "Subject"), width: 360, min: 120, sortKey: "subject")
        subject.resizingMask = [.autoresizingMask, .userResizingMask]
        table.addTableColumn(subject)
        let mailboxColumn = column("mailbox", String(localized: "Mailbox"), width: 120, min: 60, sortKey: nil)
        mailboxColumn.isHidden = true
        table.addTableColumn(mailboxColumn)
        table.addTableColumn(column("date", String(localized: "Date"), width: 90, min: 80, sortKey: "date"))
        table.addTableColumn(column("size", String(localized: "Size"), width: 60, min: 44, sortKey: "size"))
        table.addTableColumn(column("account", String(localized: "Account"), width: 120, min: 60, sortKey: nil))
        let attachments = column("attachments", "\u{1F4CE}", width: 24, min: 24, sortKey: nil)
        attachments.maxWidth = 24
        attachments.headerToolTip = String(localized: "Has attachments")
        attachments.headerCell.setAccessibilityLabel(String(localized: "Attachments"))
        table.addTableColumn(attachments)
        for c in table.tableColumns { if let p = c.sortDescriptorPrototype { sortPrototypes[c.identifier.rawValue] = p } }
        table.sortDescriptors = [NSSortDescriptor(key: "date", ascending: false)]
        table.allowsMultipleSelection = true
        table.columnAutoresizingStyle = .noColumnAutoresizing
        table.headerView = FlatHeaderView()
        table.autosaveTableColumns = true
        applyLayout()
        let headerMenu = NSMenu(title: String(localized: "Columns"))
        headerMenu.delegate = self
        table.headerView?.menu = headerMenu
        table.dataSource = self
        table.delegate = self
        table.setAccessibilityLabel(String(localized: "Messages"))
        table.onKeyDown = { [weak self] event in self?.handleKey(event) ?? false }
        table.target = self
        table.doubleAction = #selector(rowDoubleClicked)

        emptyLabel.translatesAutoresizingMaskIntoConstraints = false
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.hasHorizontalScroller = true
        let container = NSView()
        scroll.translatesAutoresizingMaskIntoConstraints = false
        container.addSubview(scroll)
        container.addSubview(emptyLabel)
        NSLayoutConstraint.activate([
            scroll.topAnchor.constraint(equalTo: container.topAnchor),
            scroll.bottomAnchor.constraint(equalTo: container.bottomAnchor),
            scroll.leadingAnchor.constraint(equalTo: container.leadingAnchor),
            scroll.trailingAnchor.constraint(equalTo: container.trailingAnchor),
            emptyLabel.centerXAnchor.constraint(equalTo: container.centerXAnchor),
            emptyLabel.centerYAnchor.constraint(equalTo: container.centerYAnchor),
        ])
        view = container

        pager.onPageLoaded = { [weak self] range in self?.pageLoaded(range) }
        pager.onError = { [weak self] error in self?.emptyLabel.stringValue = Describe.error(error) }
        NotificationCenter.default.addObserver(self, selector: #selector(messagesChanged(_:)), name: .xmMessagesChanged, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(smartMailboxesChanged), name: .xmSmartMailboxesChanged, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(applyTheme), name: .xmAppearanceChanged, object: nil)
        applyTheme()
    }

    override func viewDidLayout() {
        super.viewDidLayout()
        updateHorizontalScroller(allowAutoFit: true)
        DispatchQueue.main.async { [weak self] in self?.updateHorizontalScroller(allowAutoFit: true) }
    }

    /// Total width required by all currently visible columns plus intercell spacing.
    /// Reading `table.frame.width` is unreliable because AppKit pins it to `scroll.contentView.bounds.width`
    /// once `hasHorizontalScroller` is false.
    private func visibleColumnsWidth() -> CGFloat {
        let spacing = table.intercellSpacing.width
        return table.tableColumns.reduce(0) { sum, col in
            col.isHidden ? sum : sum + col.width + spacing
        }
    }

    /// Shows the bottom horizontal scrollbar whenever visible columns exceed the viewport.
    /// In `fitThenScroll` mode (Option B), trims wide text columns down to readable minimums on resize
    /// before revealing the bar; manual column drags (`allowAutoFit == false`) are never fought.
    private func updateHorizontalScroller(allowAutoFit: Bool) {
        let available = scroll.contentView.bounds.width
        guard available > 1 else { return }
        if allowAutoFit, Theme.shared.settings.columnOverflow == .fitThenScroll {
            let floors: [(String, CGFloat)] = [("subject", 220), ("from", 140), ("to", 120), ("mailbox", 80), ("account", 80)]
            adjustingColumns = true
            defer { adjustingColumns = false }
            for (id, floor) in floors {
                let needed = visibleColumnsWidth()
                guard needed > available + 1 else { break }
                guard let column = table.tableColumn(withIdentifier: NSUserInterfaceItemIdentifier(id)), !column.isHidden else { continue }
                let minAllowed = max(column.minWidth, floor)
                if column.width > minAllowed {
                    column.width = max(minAllowed, column.width - (needed - available))
                }
            }
        }
        let needed = visibleColumnsWidth()
        let overflow = needed > available + 1
        if overflow != scroll.hasHorizontalScroller {
            scroll.hasHorizontalScroller = overflow
            Theme.shared.style(scrollView: scroll)
        }
        table.tile()
        if overflow {
            // Ensure the document view is wide enough for the clip view to scroll horizontally.
            if table.frame.width < needed {
                var f = table.frame
                f.size.width = needed
                table.frame = f
            }
            scroll.reflectScrolledClipView(scroll.contentView)
            scroll.horizontalScroller?.needsDisplay = true
        } else {
            scroll.contentView.scroll(to: NSPoint(x: 0, y: scroll.contentView.bounds.origin.y))
            scroll.reflectScrolledClipView(scroll.contentView)
        }
    }

    func tableViewColumnDidResize(_ notification: Notification) {
        guard !adjustingColumns else { return }
        updateHorizontalScroller(allowAutoFit: false)
    }

    // MARK: Columns (0.2)

    /// The visible columns for the open mailbox: its saved choice, else the theme's defaults.
    private(set) var columnSet = ColumnSet.defaults(classic: false)
    private var layoutIsClassic: Bool?

    /// Column order and widths are remembered per look; a look never opened before gets its default order.
    private func applyLayout() {
        let classic = Theme.shared.isClassic
        guard layoutIsClassic != classic else { return }
        layoutIsClassic = classic
        let name = classic ? "PosthutchMessageListClassic2" : "PosthutchMessageList"
        let hasSaved = UserDefaults.standard.object(forKey: "NSTableView Columns \(name)") != nil
        table.autosaveName = name
        if !hasSaved {
            var order = ListColumn.tableOrder(classic: classic).map(\.rawValue)
            if let i = order.firstIndex(of: "subject") { order.insert("mailbox", at: i + 1) }
            // Only columns the table has (To and Attachments are not built until the core provides them).
            order = order.filter { table.column(withIdentifier: NSUserInterfaceItemIdentifier($0)) >= 0 }
            for (target, id) in order.enumerated() {
                let current = table.column(withIdentifier: NSUserInterfaceItemIdentifier(id))
                if current >= 0, current != target { table.moveColumn(current, toColumn: target) }
            }
        }
        if !hasSaved { applyDefaultWidths() }
        columnSet = savedColumns()
        applyColumnVisibility()
    }

    /// Sensible first-run widths: narrow flag/status/#, Date about 90pt, From about 180pt; Subject takes the rest.
    private func applyDefaultWidths() {
        let widths: [String: CGFloat] = ["flag": 22, "status": 22, "number": 44, "date": 90, "from": 130, "to": 130, "size": 60, "account": 120, "mailbox": 120]
        for (id, w) in widths { table.tableColumn(withIdentifier: NSUserInterfaceItemIdentifier(id))?.width = w }
    }

    private func savedColumns() -> ColumnSet {
        mailbox.flatMap { AppModel.shared?.listState.columns(mailboxId: $0.id) }
            ?? ColumnSet.defaults(classic: Theme.shared.isClassic, sent: mailbox?.role == .sent)
    }

    private func applyColumnVisibility() {
        for c in table.tableColumns {
            guard let column = ListColumn(rawValue: c.identifier.rawValue) else { continue }
            c.isHidden = !columnSet.contains(column)
        }
        if let status = table.tableColumn(withIdentifier: NSUserInterfaceItemIdentifier("status")) { status.title = Theme.shared.isClassic ? "\u{25CF}" : "" }
        applyModeColumns()
        updateHorizontalScroller(allowAutoFit: true)
    }

    @objc private func toggleColumn(_ sender: NSMenuItem) {
        guard let raw = sender.representedObject as? String, let column = ListColumn(rawValue: raw), columnSet.canToggle(column) else { return }
        columnSet = columnSet.toggled(column)
        if let mailbox { AppModel.shared.listState.setColumns(columnSet, mailboxId: mailbox.id) }
        applyColumnVisibility()
        table.reloadData()
        updateHorizontalScroller(allowAutoFit: false)
    }

    // MARK: Theme

    @objc private func applyTheme() {
        let theme = Theme.shared
        applyLayout()
        table.backgroundColor = theme.color(.listBg)
        table.usesAlternatingRowBackgroundColors = !theme.isModern
        table.gridStyleMask = theme.isModern ? [.solidVerticalGridLineMask] : []
        table.gridColor = theme.color(.listGrid)
        table.rowHeight = theme.listRowHeight
        table.headerView?.frame.size.height = theme.isModern ? max(22, theme.listRowHeight + 2) : 28
        if let status = table.tableColumn(withIdentifier: NSUserInterfaceItemIdentifier("status")) { status.title = theme.isClassic ? "\u{25CF}" : "" }
        emptyLabel.textColor = theme.color(.listDim)
        emptyLabel.font = .systemFont(ofSize: theme.listFontSize)
        scroll.drawsBackground = true
        scroll.backgroundColor = theme.color(.listBg)
        theme.style(scrollView: scroll)
        updateHorizontalScroller(allowAutoFit: true)
        table.headerView?.needsDisplay = true
        guard table.numberOfRows > 0 else { return }
        table.noteHeightOfRows(withIndexesChanged: IndexSet(integersIn: 0..<table.numberOfRows))
        table.reloadData(forRowIndexes: IndexSet(integersIn: 0..<table.numberOfRows), columnIndexes: IndexSet(integersIn: 0..<table.numberOfColumns))
    }

    func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? {
        guard Theme.shared.isModern else { return nil }
        let id = NSUserInterfaceItemIdentifier("flatRow")
        let view = (tableView.makeView(withIdentifier: id, owner: self) as? FlatRowView) ?? { let v = FlatRowView(); v.identifier = id; return v }()
        view.alternate = row % 2 == 1
        return view
    }

    // MARK: Loading

    /// Shows a smart mailbox (All Inboxes, Flagged, Unread).
    func show(smart kind: SmartMailboxKind) {
        mailbox = nil
        smartKind = kind
        filter = .all
        threaded = false
        columnSet = savedColumns()
        applyColumnVisibility()
        applyMode()
        table.deselectAll(nil)
        reload(keepRow: nil)
    }

    func show(mailbox: MailboxInfo?) {
        self.mailbox = mailbox
        smartKind = nil
        filter = .all
        threaded = mailbox.map { AppModel.shared.listState.isThreaded(mailboxId: $0.id) } ?? false
        columnSet = savedColumns()
        applyColumnVisibility()
        applyMode()
        table.deselectAll(nil)
        reload(keepRow: nil)
    }

    /// Turns the Threaded view on or off for the open mailbox.
    func setThreaded(_ on: Bool) {
        guard let mailbox, threaded != on else { return }
        threaded = on
        AppModel.shared.listState.setThreaded(on, mailboxId: mailbox.id)
        filter = .all
        applyMode()
        table.deselectAll(nil)
        reload(keepRow: nil)
    }

    /// Starts, changes, or (with nil) ends a search. Results replace the list.
    func setSearch(query: String?, choice: SearchScopeChoice) {
        let new = query.map { (query: $0, choice: choice) }
        let wasActive = search != nil
        search = new
        if wasActive != (new != nil) { filter = .all }
        applyMode()
        table.deselectAll(nil)
        reload(keepRow: nil)
    }

    @objc private func messagesChanged(_ note: Notification) {
        guard let id = note.userInfo?["mailboxId"] as? Int64 else { return }
        guard spansMailboxes || id == mailbox?.id else { return }
        reload(keepRow: table.selectedRow >= 0 ? table.selectedRow : nil)
    }

    /// Smart mailbox counts changed: the open smart mailbox re-reads its rows.
    @objc private func smartMailboxesChanged() {
        guard smartKind != nil, search == nil else { return }
        reload(keepRow: table.selectedRow >= 0 ? table.selectedRow : nil)
    }

    /// Columns for the current mode: sorting only for the plain list (threads
    /// and search results have their own order), Mailbox column for wide searches.
    private func applyMode() {
        applyingMode = true
        defer { applyingMode = false }
        applyModeColumns()
        let plain = sortable
        for c in table.tableColumns {
            let key = c.identifier.rawValue
            if let proto = sortPrototypes[key] { c.sortDescriptorPrototype = plain ? proto : nil }
            if sortPrototypes[key] != nil {
                c.headerToolTip = plain ? nil : (search != nil
                    ? String(localized: "Search results are newest first; sorting is off.")
                    : String(localized: "Threads are ordered by newest activity; sorting is off."))
            }
        }
        if plain {
            let column = SortCycle.column(for: sort)
            table.sortDescriptors = [NSSortDescriptor(key: column.key, ascending: column.ascending)]
        } else {
            table.sortDescriptors = []
        }
    }

    /// The Mailbox column shows only for searches that span mailboxes.
    private func applyModeColumns() {
        table.tableColumn(withIdentifier: NSUserInterfaceItemIdentifier("mailbox"))?.isHidden = !((search?.choice.widerThanMailbox ?? false) || (smartKind != nil && search == nil))
    }

    private struct Source {
        var count: @Sendable () throws -> UInt64
        var fetch: RowPager<ListRow>.Fetch
    }

    private func makeSmartSource(_ kind: SmartMailboxKind) -> Source {
        let core = AppModel.shared.core
        let order = sort
        return Source(count: { try core.smartMailboxCount(kind: kind) },
                      fetch: { offset, limit in
                          try core.smartMailboxWindow(kind: kind, sort: order, offset: offset, limit: limit)
                              .map { ListRow(summary: $0.summary, depth: 0, mailboxId: $0.mailboxId, accountId: $0.accountId) }
                      })
    }

    private func makeSource(mailbox: MailboxInfo) -> Source? {
        let core = AppModel.shared.core
        let id = mailbox.id
        if let search {
            guard let scope = search.choice.scope(mailboxId: id, accountId: mailbox.accountId) else { return nil }
            let query = search.query
            return Source(count: { try core.searchCount(scope: scope, query: query) },
                          fetch: { offset, limit in
                              try core.searchWindow(scope: scope, query: query, offset: offset, limit: limit)
                                  .map { ListRow(summary: $0.summary, depth: 0, mailboxId: $0.mailboxId, accountId: $0.accountId) }
                          })
        }
        if threaded {
            return Source(count: { try core.threadCount(mailboxId: id) },
                          fetch: { offset, limit in
                              try core.threadWindow(mailboxId: id, offset: offset, limit: limit)
                                  .map { ListRow(summary: $0.summary, depth: $0.depth) }
                          })
        }
        let order = sort, zoom = filter
        return Source(count: { zoom == .all ? try core.messageCount(mailboxId: id) : try core.filteredMessageCount(mailboxId: id, filter: zoom) },
                      fetch: { offset, limit in
                          let rows = zoom == .all
                              ? try core.messageWindow(mailboxId: id, sort: order, offset: offset, limit: limit)
                              : try core.filteredMessageWindow(mailboxId: id, sort: order, filter: zoom, offset: offset, limit: limit)
                          return rows.map { ListRow(summary: $0) }
                      })
    }

    private func emptyText(zoom: ListFilter) -> String {
        if let search { return String(localized: "No messages match \"\(search.query)\".") }
        if zoom != .all { return String(localized: "No unread or flagged messages. Press z to show all.") }
        return String(localized: "No messages")
    }

    /// Re-reads the count and drops cached windows. `keepRow` re-selects the
    /// same position afterwards (the next message after a move or delete).
    private func reload(keepRow: Int?) {
        let generation = gate.begin()
        explicitSelection = nil
        let made: Source? = smartKind.flatMap { search == nil ? makeSmartSource($0) : nil } ?? mailbox.flatMap { makeSource(mailbox: $0) }
        guard let source = made else {
            pager.reset(count: 0) { _, _ in [] }
            table.reloadData()
            emptyLabel.stringValue = mailbox == nil && smartKind == nil ? "" : (search == nil ? "" : String(localized: "Open a mailbox to search it."))
            onCountChanged?(0)
            return
        }
        let zoom = filter
        Task {
            let result: Result<UInt64, Error> = await Task.detached { Result { try source.count() } }.value
            guard gate.isCurrent(generation) else { return }
            let count: UInt64
            switch result {
            case .success(let n): count = n
            case .failure(let error):
                // A bad query is shown inline in the list area, not as an alert.
                pager.reset(count: 0) { _, _ in [] }
                table.reloadData()
                emptyLabel.stringValue = search != nil ? SearchQuery.errorText(error) : Describe.error(error)
                notifySelection()
                return
            }
            pager.reset(count: Int(count), fetch: source.fetch)
            onCountChanged?(Int(count))
            table.reloadData()
            emptyLabel.stringValue = count == 0 ? emptyText(zoom: zoom) : ""
            if let keepRow, count > 0 {
                let row = min(keepRow, Int(count) - 1)
                table.selectRowIndexes([row], byExtendingSelection: false)
                table.scrollRowToVisible(row)
            } else {
                notifySelection()
            }
            if let id = pendingReveal {
                pendingReveal = nil
                Task { if await !reveal(messageId: id) { onRevealFailed?(id) } }
            }
        }
    }

    /// Re-reads the open mailbox (or search).
    func refresh() { reload(keepRow: nil) }

    private func pageLoaded(_ range: Range<Int>) {
        let rows = IndexSet(integersIn: range)
        if !table.selectedRowIndexes.isDisjoint(with: rows) { pushSummary() }
        table.reloadData(forRowIndexes: rows, columnIndexes: IndexSet(integersIn: 0..<table.numberOfColumns))
        // A selected row that was waiting for its data can now be shown.
        if let row = Optional(table.selectedRow), rows.contains(row), table.numberOfSelectedRows == 1 { notifySelection() }
    }

    // MARK: Column chooser (right-click on the header)

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        let title = menu.addItem(withTitle: String(localized: "Show Columns"), action: nil, keyEquivalent: "")
        title.isEnabled = false
        for column in ListColumn.offered {
            let item = NSMenuItem(title: column.menuTitle, action: #selector(toggleColumn(_:)), keyEquivalent: "")
            item.target = self
            item.representedObject = column.rawValue
            item.state = columnSet.contains(column) ? .on : .off
            item.isEnabled = columnSet.canToggle(column)
            menu.addItem(item)
        }
    }

    // MARK: Table

    func numberOfRows(in tableView: NSTableView) -> Int { pager.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard let column = tableColumn else { return nil }
        pager.request(row: row)
        let listRow = pager.row(at: row)
        let summary = listRow?.summary
        let id = column.identifier
        if id.rawValue == "flag" {
            let cell = (tableView.makeView(withIdentifier: id, owner: self) as? NSImageView) ?? {
                let v = NSImageView(); v.identifier = id; v.imageScaling = .scaleProportionallyDown; return v
            }()
            cell.image = summary?.flags.flagged == true ? NSImage(systemSymbolName: "flag.fill", accessibilityDescription: String(localized: "Flagged")) : nil
            cell.contentTintColor = .systemOrange
            cell.setAccessibilityLabel(String(localized: "Flag"))
            cell.setAccessibilityValue(summary?.flags.flagged == true ? String(localized: "Flagged") : "")
            return cell
        }
        if id.rawValue == "attachments" {
            let cell = (tableView.makeView(withIdentifier: id, owner: self) as? NSImageView) ?? {
                let v = NSImageView(); v.identifier = id; v.imageScaling = .scaleProportionallyDown; return v
            }()
            cell.image = summary?.hasAttachments == true ? NSImage(systemSymbolName: "paperclip", accessibilityDescription: String(localized: "Has attachments")) : nil
            cell.contentTintColor = Theme.shared.color(.listDim)
            cell.setAccessibilityLabel(String(localized: "Attachments"))
            cell.setAccessibilityValue(summary?.hasAttachments == true ? String(localized: "Has attachments") : "")
            return cell
        }
        if id.rawValue == "status" {
            let cell = (tableView.makeView(withIdentifier: id, owner: self) as? NSImageView) ?? {
                let v = NSImageView(); v.identifier = id; v.imageScaling = .scaleProportionallyDown; return v
            }()
            guard let s = summary else { cell.image = nil; return cell }
            var spoken: [String] = []
            if !s.flags.seen { spoken.append(String(localized: "Unread")) }
            if s.flags.flagged { spoken.append(String(localized: "Flagged")) }
            if s.flags.answered { spoken.append(String(localized: "Answered")) }
            cell.setAccessibilityLabel(String(localized: "Message status"))
            cell.setAccessibilityValue(spoken.joined(separator: ", "))
            if !s.flags.seen {
                cell.image = NSImage(systemSymbolName: "circle.fill", accessibilityDescription: String(localized: "Unread"))
                cell.contentTintColor = Theme.shared.color(.accent)
            } else if s.flags.flagged && !columnSet.contains(.flag) {
                cell.image = NSImage(systemSymbolName: "flag.fill", accessibilityDescription: String(localized: "Flagged"))
                cell.contentTintColor = .systemOrange
            } else if s.flags.answered {
                cell.image = NSImage(systemSymbolName: "arrowshape.turn.up.left", accessibilityDescription: String(localized: "Answered"))
                cell.contentTintColor = Theme.shared.color(.listDim)
            } else { cell.image = nil }
            return cell
        }
        let cell = (tableView.makeView(withIdentifier: id, owner: self) as? ListTextCell) ?? ListTextCell(identifier: id)
        cell.setIndent(id.rawValue == "subject" ? ThreadIndent.points(depth: listRow?.depth ?? 0) : 0)
        guard let s = summary, let field = cell.textField else {
            cell.textField?.stringValue = ""
            return cell
        }
        switch id.rawValue {
        case "from": field.stringValue = s.fromName.flatMap { $0.isEmpty ? nil : $0 } ?? s.fromAddress ?? ""
        case "subject": field.stringValue = s.subject.isEmpty ? String(localized: "(no subject)") : s.subject
        case "mailbox": field.stringValue = listRow.map(mailboxTitle) ?? ""
        case "to": field.stringValue = s.to ?? ""
        case "number": field.stringValue = String(row + 1)
        case "account": field.stringValue = (listRow?.accountId ?? mailbox?.accountId).flatMap { AppModel.shared.account($0)?.config.label } ?? ""
        case "date": field.stringValue = s.date.map(Self.format) ?? ""
        case "size": field.stringValue = ByteCountFormatter.string(fromByteCount: Int64(s.size), countStyle: .file)
        default: break
        }
        field.font = Theme.shared.listFont(bold: !s.flags.seen)
        field.alignment = id.rawValue == "date" || id.rawValue == "size" || id.rawValue == "number" ? .right : .natural
        cell.baseColor = Theme.shared.color(id.rawValue == "from" || id.rawValue == "to" || id.rawValue == "subject" || Theme.shared.isClassic ? .listText : .listDim)
        cell.refreshColor()
        return cell
    }

    private func mailboxTitle(_ row: ListRow) -> String {
        guard let aid = row.accountId, let mid = row.mailboxId else { return "" }
        let name = AppModel.shared.mailboxes[aid]?.first { $0.id == mid }?.name ?? ""
        let model = AppModel.shared!
        guard model.accounts.count > 1, let account = model.account(aid) else { return name }
        return "\(account.config.label): \(name)"
    }

    private static func format(_ unix: Int64) -> String {
        let date = Date(timeIntervalSince1970: TimeInterval(unix))
        return Calendar.current.isDateInToday(date) ? todayFormat.string(from: date) : dayFormat.string(from: date)
    }

    func tableView(_ tableView: NSTableView, sortDescriptorsDidChange oldDescriptors: [NSSortDescriptor]) {
        guard !applyingMode, sortable, let d = tableView.sortDescriptors.first, let key = d.key else { return }
        sort = SortCycle.order(key: key, ascending: d.ascending)
        table.deselectAll(nil)
        reload(keepRow: nil)
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        explicitSelection = nil
        selectionTimer?.invalidate()
        // Debounce so arrowing quickly through the list does not fetch a body per row.
        selectionTimer = Timer.scheduledTimer(withTimeInterval: 0.12, repeats: false) { [weak self] _ in
            Task { @MainActor in self?.notifySelection() }
        }
    }

    private func pushSummary() {
        let rows = table.selectedRowIndexes
        var bytes: UInt64? = explicitSelection == nil ? 0 : nil
        for row in rows {
            guard let size = pager.row(at: row)?.summary.size else { bytes = nil; break }
            bytes = bytes.map { $0 + size }
        }
        onSelectionSummary?(selectedCount, bytes)
    }

    private func notifySelection() {
        pushSummary()
        let count = selectedCount
        let single = count == 1 && explicitSelection == nil ? pager.row(at: table.selectedRow)?.summary : nil
        onSelectionChanged?(single, count)
    }

    /// Message ids for the current selection, including rows never scrolled
    /// into view (Select All on a huge mailbox).
    func selectedMessageIds() async -> [Int64] {
        if let explicitSelection { return explicitSelection }
        let rows = table.selectedRowIndexes
        guard !rows.isEmpty else { return [] }
        return ((try? await pager.rows(forRows: rows)) ?? []).map(\.summary.id)
    }

    // MARK: Keymap support

    private func handleKey(_ event: NSEvent) -> Bool {
        guard let window = view.window else { return false }
        let responder = window.firstResponder
        guard KeyGate.mayDispatch(listHasFocus: responder === table, textInputActive: responder is NSText,
                                  sheetAttached: window.attachedSheet != nil, composeWindow: window is ComposeWindow) else { return false }
        let f = event.modifierFlags
        let press = KeyPress(characters: event.characters ?? "", keyCode: event.keyCode, shift: f.contains(.shift),
                             command: f.contains(.command), control: f.contains(.control), option: f.contains(.option))
        guard let name = KeyGate.keyName(press), let command = AppModel.shared.core.resolveKey(key: name) else { return false }
        onKeyCommand?(command)
        return true
    }

    @objc private func rowDoubleClicked() {
        if table.clickedRow >= 0 { onOpenSelection?() }
    }

    func focus() { view.window?.makeFirstResponder(table) }

    /// Selects a message by id (a clicked notification) by scanning the first
    /// ten pages, where new mail sits. False when it is not found there.
    func reveal(messageId: Int64) async -> Bool {
        let limit = min(pager.count, pager.pageSize * 10)
        guard limit > 0 else { return false }
        let wanted = Array(0..<limit)
        guard let rows = try? await pager.rows(forRows: IndexSet(integersIn: 0..<limit)), rows.count == wanted.count,
              let index = rows.firstIndex(where: { $0.summary.id == messageId }) else { return false }
        let row = wanted[index]
        table.selectRowIndexes([row], byExtendingSelection: false)
        table.scrollRowToVisible(row)
        return true
    }

    /// Moves the single selection by `delta` rows (clamped).
    func moveSelection(by delta: Int) {
        guard pager.count > 0 else { return }
        let current = delta >= 0 ? (table.selectedRowIndexes.last ?? -1) : (table.selectedRowIndexes.first ?? pager.count)
        let target = min(max(current + delta, 0), pager.count - 1)
        table.selectRowIndexes([target], byExtendingSelection: false)
        table.scrollRowToVisible(target)
    }

    /// One screenful up or down.
    func movePage(_ direction: Int) {
        let visible = table.rows(in: table.visibleRect).length
        moveSelection(by: direction * max(1, visible - 1))
    }

    func selectAllRows() { table.selectAll(nil) }

    /// Replaces the row selection with messages found by criteria.
    func select(messageIds: [Int64]) {
        table.deselectAll(nil)
        explicitSelection = messageIds.isEmpty ? nil : messageIds
        notifySelection()
    }

    /// The next unread message after the selection (Tab).
    func jumpToNextUnread() async -> Bool {
        guard let mailbox, isPlain else { return false }
        let core = AppModel.shared.core
        let after: UInt64? = table.selectedRow >= 0 ? UInt64(table.selectedRow) : nil
        let id = mailbox.id, order = sort, zoom = filter
        let offset = try? await Task.detached { try core.nextUnread(mailboxId: id, sort: order, filter: zoom, afterOffset: after) }.value
        guard let offset, mailbox.id == self.mailbox?.id else { return false }
        let row = Int(offset)
        table.selectRowIndexes([row], byExtendingSelection: false)
        table.scrollRowToVisible(row)
        return true
    }

    /// Toggles zoom; returns true when zoomed in.
    func toggleZoom() -> Bool {
        guard isPlain else { return false }
        filter = filter == .all ? .unreadOrFlagged : .all
        table.deselectAll(nil)
        reload(keepRow: nil)
        return filter != .all
    }

    /// Moves to the next sort order (`$`); returns it.
    func cycleSort() -> SortOrder {
        guard isPlain else { return sort }
        let next = SortCycle.next(after: sort)
        let column = SortCycle.column(for: next)
        // The delegate picks the change up and reloads.
        table.sortDescriptors = [NSSortDescriptor(key: column.key, ascending: column.ascending)]
        return next
    }

    override func keyDown(with event: NSEvent) {
        // Backspace / forward delete delete the selection (through the same confirmation path).
        if event.charactersIgnoringModifiers == String(UnicodeScalar(NSDeleteCharacter)!)
            || event.charactersIgnoringModifiers == String(UnicodeScalar(NSBackspaceCharacter)!) {
            NSApp.sendAction(Selector(("deleteMessages:")), to: nil, from: self)
        } else {
            super.keyDown(with: event)
        }
    }
    #if DEBUG
    /// Snapshot tool only: the first-run column widths, whatever earlier runs saved.
    func debugApplyDefaultWidths() { applyDefaultWidths() }

    /// Snapshot tool only: the header's column menu, built exactly as a right-click builds it.
    func debugColumnMenu() -> NSMenu {
        let menu = NSMenu(title: String(localized: "Columns"))
        menuNeedsUpdate(menu)
        return menu
    }

    /// Snapshot tool only (`just snapshots`): shows made-up rows without touching the core.
    func showSamples(_ rows: [ListRow], select: Int?) {
        let copy = rows
        pager.reset(count: copy.count) { offset, limit in
            Array(copy.dropFirst(Int(offset)).prefix(Int(limit)))
        }
        emptyLabel.stringValue = ""
        onCountChanged?(copy.count)
        table.reloadData()
        if let select { table.selectRowIndexes([select], byExtendingSelection: false) }
    }
    #endif
}
