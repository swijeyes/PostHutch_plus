// Settings > Accounts > Special Folders: which folder is the account's Archive,
// Trash and Junk. "Automatic" follows the server; the core refuses unsafe
// choices and the reason is shown under the pop-up (UILogic/SpecialFolders.swift).
import AppKit
import SwiftUI

/// The three pop-ups, driven entirely by its inputs (the snapshot tool feeds it synthetic folders).
struct SpecialFoldersContent: View {
    let boxes: [MailboxInfo]
    let specials: [SpecialFolder]
    let errors: [MailboxRole: String]
    let onChoose: (MailboxRole, Int64?) -> Void
    var iconSet: FolderIconSet = Theme.shared.settings.folderIcons

    var body: some View {
        ForEach(SpecialFolderLogic.roles, id: \.self) { role in
            if let special = specials.first(where: { $0.role == role }) {
                VStack(alignment: .leading, spacing: 4) {
                    LabeledContent(SpecialFolderLogic.roleName(role)) {
                        SpecialFolderPopUp(role: role, special: special, boxes: boxes, iconSet: iconSet) { onChoose(role, $0) }
                            .frame(width: 280, height: 24)
                    }
                    if let error = errors[role] {
                        Text(error).font(.caption).foregroundStyle(.red).fixedSize(horizontal: false, vertical: true)
                            .accessibilityLabel(error)
                    }
                    if role == .trash {
                        Text(SpecialFolderLogic.trashNote).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    }
                }
            }
        }
    }
}

/// Loads the choices from the core, applies a pick, refreshes on `mailboxesChanged`.
struct SpecialFoldersSection: View {
    let accountId: Int64
    @EnvironmentObject private var app: AppModel
    @State private var specials: [SpecialFolder] = []
    @State private var errors: [MailboxRole: String] = [:]

    private var boxes: [MailboxInfo] { app.mailboxes[accountId] ?? [] }

    var body: some View {
        SpecialFoldersContent(boxes: boxes, specials: specials, errors: errors, onChoose: choose)
            .task { await reload() }
            .onReceive(NotificationCenter.default.publisher(for: .xmMailboxesChanged)) { note in
                if let id = note.userInfo?["accountId"] as? Int64, id != accountId { return }
                Task { await reload() }
            }
            .onReceive(NotificationCenter.default.publisher(for: .xmAppearanceChanged)) { _ in Task { await reload() } }
    }

    private func reload() async {
        let core = app.core, id = accountId
        if let list = try? await Task.detached(operation: { try core.specialFolders(accountId: id) }).value { specials = list }
    }

    private func choose(_ role: MailboxRole, _ mailboxId: Int64?) {
        errors[role] = nil
        let core = app.core, id = accountId
        Task {
            do {
                try await Task.detached { try core.setSpecialFolder(accountId: id, role: role, mailboxId: mailboxId) }.value
            } catch FfiError.InvalidInput(_) {
                errors[role] = SpecialFolderLogic.refusal(role: role, target: boxes.first { $0.id == mailboxId })
            } catch {
                errors[role] = Describe.error(error)
            }
            await reload() // a refused pick must snap back to what the core really uses
        }
    }
}

/// An NSPopUpButton so each item can carry the folder's coloured icon and its hierarchy indent.
private struct SpecialFolderPopUp: NSViewRepresentable {
    let role: MailboxRole
    let special: SpecialFolder
    let boxes: [MailboxInfo]
    let iconSet: FolderIconSet
    let onPick: (Int64?) -> Void

    final class Coordinator: NSObject {
        var items: [SpecialFolderLogic.Item] = []
        var iconSet = FolderIconSet.flat
        var onPick: (Int64?) -> Void = { _ in }
        @objc func picked(_ sender: NSPopUpButton) {
            let i = sender.indexOfSelectedItem
            guard items.indices.contains(i), items[i].selectable else { return }
            onPick(items[i].mailboxId)
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> NSPopUpButton {
        let popUp = NSPopUpButton(frame: .zero, pullsDown: false)
        popUp.target = context.coordinator
        popUp.action = #selector(Coordinator.picked(_:))
        popUp.menu?.autoenablesItems = false
        popUp.setAccessibilityLabel(SpecialFolderLogic.roleName(role))
        popUp.setAccessibilityIdentifier("SpecialFolder\(SpecialFolderLogic.roleName(role))")
        return popUp
    }

    func updateNSView(_ popUp: NSPopUpButton, context: Context) {
        context.coordinator.onPick = onPick
        let items = SpecialFolderLogic.items(for: special, boxes: boxes)
        if items != context.coordinator.items || iconSet != context.coordinator.iconSet || popUp.numberOfItems == 0 {
            context.coordinator.items = items
            context.coordinator.iconSet = iconSet
            popUp.removeAllItems()
            for item in items {
                let menuItem = NSMenuItem(title: item.title, action: nil, keyEquivalent: "")
                menuItem.indentationLevel = item.indent
                menuItem.isEnabled = item.selectable
                if !item.isAutomatic || item.role != .other {
                    menuItem.image = FolderIcon.image(role: item.role, path: item.path, set: iconSet, size: 16, label: item.title)
                }
                popUp.menu?.addItem(menuItem)
            }
        }
        popUp.selectItem(at: SpecialFolderLogic.selectedIndex(items, special: special))
    }
}
