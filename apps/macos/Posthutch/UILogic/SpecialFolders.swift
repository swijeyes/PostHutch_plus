// Pure logic for Settings > Accounts > Special Folders (ADR-0072/0073): building
// the pop-up items for Archive, Trash and Junk and turning the core's refusal
// into a sentence. The core decides what is allowed; this only explains it.
import Foundation

enum SpecialFolderLogic {
    /// The roles the user can assign, in display order.
    static let roles: [MailboxRole] = [.archive, .trash, .junk]

    struct Item: Equatable {
        var title: String
        /// `nil` for "Automatic" and for grouping folders the server did not report as mailboxes.
        var mailboxId: Int64?
        var indent: Int
        var role: MailboxRole
        /// Folder path for the icon colour (custom folders only).
        var path: String
        var isAutomatic: Bool
        var selectable: Bool
    }

    static func roleName(_ role: MailboxRole) -> String {
        switch role {
        case .archive: return String(localized: "Archive")
        case .trash: return String(localized: "Trash")
        case .junk: return String(localized: "Junk")
        case .inbox: return String(localized: "Inbox")
        case .sent: return String(localized: "Sent")
        case .drafts: return String(localized: "Drafts")
        case .all: return String(localized: "All Mail")
        case .flagged: return String(localized: "Flagged")
        case .other: return String(localized: "Folder")
        }
    }

    /// "Automatic (Archive)" with the server's folder name, or "Automatic (none)".
    static func automaticTitle(server: MailboxInfo?) -> String {
        guard let server else { return String(localized: "Automatic (none)") }
        let name = server.path.isEmpty ? server.name : server.path.joined(separator: "/")
        return String(localized: "Automatic (\(name))")
    }

    /// Automatic first, then every folder in sidebar order, indented by hierarchy.
    static func items(for special: SpecialFolder, boxes: [MailboxInfo]) -> [Item] {
        let server = special.serverMailboxId.flatMap { id in boxes.first { $0.id == id } }
        var out = [Item(title: automaticTitle(server: server), mailboxId: nil, indent: 0, role: server?.role ?? .other,
                        path: "", isAutomatic: true, selectable: true)]
        func walk(_ nodes: [MailboxNode], _ depth: Int) {
            for node in nodes {
                let box = node.mailbox
                out.append(Item(title: node.title, mailboxId: box?.id, indent: depth, role: box?.role ?? .other,
                                path: box.map { $0.path.isEmpty ? $0.name : $0.path.joined(separator: "/") } ?? node.title,
                                isAutomatic: false, selectable: box != nil))
                walk(node.children, depth + 1)
            }
        }
        walk(MailboxTree.build(boxes), 0)
        return out
    }

    /// The index to select: the chosen folder, else "Automatic".
    static func selectedIndex(_ items: [Item], special: SpecialFolder) -> Int {
        guard special.chosen, let id = special.mailboxId, let i = items.firstIndex(where: { $0.mailboxId == id }) else { return 0 }
        return i
    }

    /// Why the core refused `target` for `role` (it reports only InvalidInput). Mirrors its rules so the
    /// message names the real reason; unknown cases get a generic sentence.
    static func refusal(role: MailboxRole, target: MailboxInfo?) -> String {
        let wanted = roleName(role)
        guard let target else { return String(localized: "That folder can't be used as your \(wanted).") }
        switch target.role {
        case .archive, .trash, .junk where target.role != role:
            let held = roleName(target.role)
            return String(localized: "That folder is already your \(held) — choose another \(held) first.")
        case .inbox, .sent, .drafts:
            let held = roleName(target.role)
            return String(localized: "Your \(held) folder can't also be your \(wanted).")
        case .all where role == .trash:
            return String(localized: "All Mail can't be your Trash — deleting there would remove mail everywhere.")
        default:
            return String(localized: "That folder can't be used as your \(wanted).")
        }
    }

    /// The note under the Trash pop-up.
    static var trashNote: String {
        String(localized: "Messages you delete go here. Deleting inside this folder removes them permanently (always confirmed).")
    }
}
