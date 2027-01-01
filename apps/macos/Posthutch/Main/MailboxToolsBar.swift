// The + / - / gear strip under the folder list: New Folder, Delete Folder, and a menu with Special
// Folders, Filters and Sync Now. It sits in the window footer under the sidebar column (Modern flat) or
// along the bottom of the Classic drawer. `MailboxFolderActions` does the work for both strips: it asks
// the core to create or delete a folder (online only), shows the core's refusal reasons, and asks for
// confirmation, through the core's own `userConfirmed` gate, before deleting a folder that holds messages.
import AppKit
import SwiftUI

/// Pure sheet content: asks for a folder name (and the account when the selection does not decide it).
struct NewFolderSheet: View {
    struct AccountChoice: Hashable { var id: Int64; var label: String }
    let accounts: [AccountChoice]
    /// "Inside INBOX" for an IMAP parent folder, nil for the account's top level.
    let parentName: String?
    let onDone: ((accountId: Int64, name: String)?) -> Void
    @State private var name = ""
    @State private var account: Int64

    init(accounts: [AccountChoice], initialAccount: Int64, parentName: String?, onDone: @escaping ((accountId: Int64, name: String)?) -> Void) {
        self.accounts = accounts
        self.parentName = parentName
        self.onDone = onDone
        _account = State(initialValue: initialAccount)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("New Folder").font(.headline)
            if accounts.count > 1 {
                Picker("Account", selection: $account) {
                    ForEach(accounts, id: \.id) { Text($0.label).tag($0.id) }
                }
            }
            TextField("Folder name", text: $name).onSubmit(done)
            if let parentName { Text("Inside \u{201C}\(parentName)\u{201D}").font(.caption).foregroundStyle(.secondary) }
            HStack {
                Spacer()
                Button("Cancel") { onDone(nil) }.keyboardShortcut(.cancelAction)
                Button("Create", action: done).keyboardShortcut(.defaultAction).disabled(name.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(16)
        .frame(width: 340)
    }

    private func done() { onDone((account, name)) }
}

/// One cell of the + / - / gear strip, drawn as the mockup shows it: a text glyph in a cell (footer: a hairline on the
/// right) or in a bezelled square button (Classic drawer).
@MainActor
final class ToolCellButton: NSButton {
    let glyph: String
    let glyphSize: CGFloat
    var bezelled = false { didSet { needsDisplay = true } }
    override var isEnabled: Bool { didSet { needsDisplay = true } }

    init(glyph: String, size: CGFloat) {
        self.glyph = glyph
        glyphSize = size
        super.init(frame: .zero)
        isBordered = false
        title = ""
        setButtonType(.momentaryChange)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    override var intrinsicContentSize: NSSize { NSSize(width: glyph.count > 1 ? 40 : 32, height: bezelled ? 20 : 24) }

    override func draw(_ dirtyRect: NSRect) {
        let theme = Theme.shared
        let down = isHighlighted
        if bezelled {
            let rect = bounds.insetBy(dx: 0.5, dy: 0.5)
            let path = NSBezierPath(roundedRect: rect, xRadius: 3, yRadius: 3)
            NSGradient(starting: theme.color(down ? .chromeBottom : .chromeTop), ending: theme.color(down ? .chromeTop : .chromeBottom))?.draw(in: path, angle: -90)
            theme.color(.edge).setStroke()
            path.lineWidth = 1
            path.stroke()
        } else {
            if down { NSColor.black.withAlphaComponent(0.08).setFill(); bounds.fill() }
            theme.color(.listGrid).setFill()
            NSRect(x: bounds.maxX - 1, y: 0, width: 1, height: bounds.height).fill()
        }
        let attrs: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: glyphSize), .foregroundColor: theme.color(.chromeText).withAlphaComponent(isEnabled ? 1 : 0.35)]
        let size = (glyph as NSString).size(withAttributes: attrs)
        (glyph as NSString).draw(at: NSPoint(x: (bounds.width - size.width) / 2, y: (bounds.height - size.height) / 2 - (bezelled ? 0 : 0.5)), withAttributes: attrs)
    }
}

@MainActor
final class MailboxToolsBar: NSView {
    private let add = ToolCellButton(glyph: "+", size: 15)
    private let remove = ToolCellButton(glyph: "\u{2212}", size: 15)
    private let gear = ToolCellButton(glyph: "\u{2699}\u{FE0E} \u{25BE}", size: 12)
    private let stack = NSStackView()
    var onAdd: (() -> Void)?
    var onRemove: (() -> Void)?
    var gearMenu: (() -> NSMenu)?
    /// The drawer's strip: separate bezelled buttons; the footer's strip is a row of ruled cells.
    var bezelled = false {
        didSet {
            for b in [add, remove, gear] { b.bezelled = bezelled; b.invalidateIntrinsicContentSize() }
            stack.spacing = bezelled ? 4 : 0
        }
    }

    override init(frame: NSRect) {
        super.init(frame: frame)
        func configure(_ b: ToolCellButton, _ label: String, _ action: Selector, id: String) {
            b.toolTip = label
            b.setAccessibilityLabel(label)
            b.setAccessibilityIdentifier(id)
            b.target = self
            b.action = action
            b.translatesAutoresizingMaskIntoConstraints = false
        }
        configure(add, String(localized: "New Folder"), #selector(addPressed), id: "NewFolderButton")
        configure(remove, String(localized: "Delete Folder"), #selector(removePressed), id: "DeleteFolderButton")
        configure(gear, String(localized: "Mailbox actions"), #selector(gearPressed(_:)), id: "MailboxActionsButton")
        for b in [add, remove, gear] { stack.addArrangedSubview(b) }
        stack.orientation = .horizontal
        stack.spacing = 0
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: leadingAnchor),
            stack.topAnchor.constraint(equalTo: topAnchor),
            stack.bottomAnchor.constraint(equalTo: bottomAnchor),
            stack.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor),
        ])
        NotificationCenter.default.addObserver(self, selector: #selector(applyTheme), name: .xmAppearanceChanged, object: nil)
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    @objc private func applyTheme() { for b in [add, remove, gear] { b.needsDisplay = true } }

    func setRemoveEnabled(_ on: Bool) { remove.isEnabled = on }

    @objc private func addPressed() { onAdd?() }
    @objc private func removePressed() { onRemove?() }
    @objc private func gearPressed(_ sender: NSButton) {
        guard let menu = gearMenu?() else { return }
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: sender.bounds.height + 2), in: sender)
    }
}

@MainActor
final class MailboxFolderActions: NSObject {
    private weak var host: NSViewController?
    private let selected: () -> MailboxInfo?
    private var bars: [WeakBar] = []
    private struct WeakBar { weak var bar: MailboxToolsBar? }

    init(host: NSViewController, selected: @escaping () -> MailboxInfo?) {
        self.host = host
        self.selected = selected
        super.init()
        NotificationCenter.default.addObserver(self, selector: #selector(refreshEnabled), name: .xmMailboxesChanged, object: nil)
    }

    func makeBar() -> MailboxToolsBar {
        let bar = MailboxToolsBar()
        bar.onAdd = { [weak self] in Task { await self?.addFolder() } }
        bar.onRemove = { [weak self] in Task { await self?.deleteFolder() } }
        bar.gearMenu = { [weak self] in self?.makeGearMenu() ?? NSMenu() }
        bars.append(WeakBar(bar: bar))
        bar.setRemoveEnabled(false)
        return bar
    }

    /// The minus button follows the core's answer for the selected folder (Inbox and special folders are refused).
    @objc func refreshEnabled() {
        bars.removeAll { $0.bar == nil }
        var enabled = false
        if let box = selected(), let core = AppModel.shared?.core {
            do { enabled = try core.mailboxDeleteRefusal(mailboxId: box.id) == nil } catch { enabled = false }
        }
        for b in bars { b.bar?.setRemoveEnabled(enabled) }
    }

    private var window: NSWindow? { host?.view.window }

    private func addFolder() async {
        guard let host, let model = AppModel.shared, !model.accounts.isEmpty else { return }
        let box = selected()
        let accounts = model.accounts.map { NewFolderSheet.AccountChoice(id: $0.id, label: $0.config.label) }
        let initial = box?.accountId ?? model.accounts[0].id
        let imapParent = box.flatMap { b in model.account(b.accountId)?.config.kind == .imap ? b : nil }
        let picked: (accountId: Int64, name: String)? = await presentSheet(over: host) { finish in
            AnyView(NewFolderSheet(accounts: accounts, initialAccount: initial, parentName: imapParent?.name, onDone: finish))
        }
        guard let picked else { return }
        let parent = imapParent?.accountId == picked.accountId ? imapParent?.id : nil
        do {
            _ = try await model.core.createMailbox(accountId: picked.accountId, parentMailboxId: parent, name: picked.name)
            model.reloadMailboxes(picked.accountId)
        } catch {
            model.show(error: Describe.error(error), window: window)
        }
    }

    /// The destructive part (confirmation and the core call) lives in Core/AppModelActions.swift (ADR-0047).
    private func deleteFolder() async {
        guard let model = AppModel.shared, let box = selected() else { return }
        await model.deleteFolder(box, window: window)
    }

    private func makeGearMenu() -> NSMenu {
        let menu = NSMenu()
        for (title, action) in [(String(localized: "Special Folders\u{2026}"), #selector(openSpecialFolders)),
                                (String(localized: "Filters\u{2026}"), #selector(openFilters)),
                                (String(localized: "Sync Now"), #selector(syncNow))] {
            let item = menu.addItem(withTitle: title, action: action, keyEquivalent: "")
            item.target = self
        }
        return menu
    }

    @objc private func openSpecialFolders() { (NSApp.delegate as? AppDelegate)?.showPreferences(tab: .accounts) }
    @objc private func openFilters() { (NSApp.delegate as? AppDelegate)?.showPreferences(tab: .filters) }
    @objc private func syncNow() { AppModel.shared.syncAll() }
}
