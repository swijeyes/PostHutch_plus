// The toolbar's search field and scope control. Typing is debounced; Return
// searches at once; Esc or clearing the field ends the search and returns to the
// mailbox. The decisions (debounce, stale-drop, scope mapping) live in
// UILogic/SearchLogic.swift; the list does the off-main-thread querying.
import AppKit

@MainActor
final class SearchToolbar: NSObject, NSSearchFieldDelegate {
    static let searchItemId = NSToolbarItem.Identifier("search")
    static let scopeItemId = NSToolbarItem.Identifier("searchScope")

    /// The field and scope popup sit in small containers with their own caption underneath, so the flat looks can
    /// draw the mockup's normal-weight "Scope" / "Search" labels (the toolbar's own labels are off there).
    let searchItem = NSToolbarItem(itemIdentifier: SearchToolbar.searchItemId)
    let scopeItem = NSToolbarItem(itemIdentifier: SearchToolbar.scopeItemId)
    private let popup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let searchField = NSSearchField()
    private let searchCaption = NSTextField(labelWithString: "")
    private let scopeCaption = NSTextField(labelWithString: "")
    private var gate = StaleGate()

    /// The query (nil when empty or ended) and scope to show; called on the main actor.
    var onChange: ((String?, SearchScopeChoice) -> Void)?
    /// Esc was pressed: hand focus back to the list.
    var onEscape: (() -> Void)?

    private var field: NSSearchField { searchField }

    private(set) var choice: SearchScopeChoice {
        didSet { AppModel.shared.listState.searchScope = choice }
    }

    override init() {
        choice = AppModel.shared.listState.searchScope
        super.init()
        field.delegate = self
        field.placeholderString = String(localized: "Search")
        field.setAccessibilityLabel(String(localized: "Search"))
        field.setAccessibilityIdentifier("SearchField")
        field.sendsSearchStringImmediately = false
        field.toolTip = String(localized: "Search mail. Press / to focus. Operators: from: to: subject: before: after: is:unread is:flagged")
        searchItem.label = String(localized: "Search")
        searchItem.toolTip = field.toolTip
        field.target = self
        field.action = #selector(fieldAction(_:))
        searchItem.isBordered = false
        scopeItem.isBordered = false
        searchItem.autovalidates = false
        searchItem.isEnabled = true
        scopeItem.isEnabled = true
        scopeItem.autovalidates = false
        searchItem.view = Self.stack(field, caption: searchCaption, minWidth: 150, maxWidth: 300)

        for c in SearchScopeChoice.allCases { popup.addItem(withTitle: c.title) }
        popup.selectItem(at: SearchScopeChoice.allCases.firstIndex(of: choice) ?? 0)
        popup.target = self
        popup.action = #selector(scopeChanged(_:))
        popup.setAccessibilityLabel(String(localized: "Search scope"))
        popup.setAccessibilityIdentifier("SearchScope")
        scopeItem.view = Self.stack(popup, caption: scopeCaption, minWidth: 100, maxWidth: 130)
        scopeItem.label = String(localized: "Scope")
        scopeItem.toolTip = String(localized: "Where to search")
    }

    private static func stack(_ control: NSView, caption: NSTextField, minWidth: CGFloat, maxWidth: CGFloat) -> NSView {
        let box = NSView()
        control.translatesAutoresizingMaskIntoConstraints = false
        caption.translatesAutoresizingMaskIntoConstraints = false
        caption.alignment = .center
        caption.isSelectable = false
        box.addSubview(control)
        box.addSubview(caption)
        let wide = box.widthAnchor.constraint(equalToConstant: maxWidth)
        wide.priority = .defaultLow
        NSLayoutConstraint.activate([
            control.topAnchor.constraint(equalTo: box.topAnchor, constant: 4),
            control.leadingAnchor.constraint(equalTo: box.leadingAnchor),
            control.trailingAnchor.constraint(equalTo: box.trailingAnchor),
            caption.topAnchor.constraint(equalTo: control.bottomAnchor, constant: 3),
            caption.leadingAnchor.constraint(equalTo: box.leadingAnchor),
            caption.trailingAnchor.constraint(equalTo: box.trailingAnchor),
            box.heightAnchor.constraint(equalToConstant: 52),
            box.widthAnchor.constraint(greaterThanOrEqualToConstant: minWidth),
            box.widthAnchor.constraint(lessThanOrEqualToConstant: maxWidth),
            wide,
        ])
        return box
    }

    /// Placeholder and captions for the current look. Flat looks draw their own captions (normal-weight text);
    /// Ultra Modern leaves them to the toolbar's labels.
    func applyLook(classic: Bool, flat: Bool) {
        let name = classic ? String(localized: "Find in header") : String(localized: "Search")
        searchItem.label = name
        field.placeholderString = name
        for (caption, text) in [(searchCaption, String(localized: "Search")), (scopeCaption, String(localized: "Scope"))] {
            caption.stringValue = flat ? text : ""
            caption.isHidden = !flat
            caption.font = Theme.shared.uiFont(size: 11)
            caption.textColor = Theme.shared.color(.chromeText)
        }
    }

    var isSearching: Bool { SearchQuery.normalised(field.stringValue) != nil }

    /// `/` and Cmd-F.
    func focus() {
        field.window?.makeFirstResponder(field)
    }

    /// Empties the field and ends any search.
    func clear() {
        gate.invalidate()
        field.stringValue = ""
        onChange?(nil, choice)
    }

    // MARK: Events

    func controlTextDidChange(_ obj: Notification) {
        let token = gate.begin()
        Task { [weak self] in
            try? await Task.sleep(nanoseconds: UInt64(SearchQuery.debounce * 1_000_000_000))
            guard let self, self.gate.isCurrent(token) else { return }
            self.fire()
        }
    }

    /// Return searches now; the cancel button and Esc clear.
    @objc private func fieldAction(_ sender: Any?) {
        gate.invalidate()
        fire()
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        if commandSelector == #selector(NSResponder.cancelOperation(_:)) {
            clear()
            onEscape?()
            return true
        }
        return false
    }

    @objc private func scopeChanged(_ sender: NSPopUpButton) {
        let all = SearchScopeChoice.allCases
        guard all.indices.contains(sender.indexOfSelectedItem) else { return }
        choice = all[sender.indexOfSelectedItem]
        if isSearching { gate.invalidate(); fire() }
    }

    private func fire() { onChange?(SearchQuery.normalised(field.stringValue), choice) }
}
