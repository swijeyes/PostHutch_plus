// Builds the sidebar tree for one account from the flat mailbox list.
import Foundation

final class MailboxNode {
    let title: String
    /// `nil` for a pure grouping folder that the server did not report as a mailbox.
    var mailbox: MailboxInfo?
    var children: [MailboxNode] = []
    init(title: String, mailbox: MailboxInfo? = nil) {
        self.title = title
        self.mailbox = mailbox
    }
}

enum MailboxTree {
    private static func rank(_ role: MailboxRole) -> Int {
        switch role {
        case .inbox: return 0
        case .drafts: return 1
        case .sent: return 2
        case .archive: return 3
        case .junk: return 4
        case .trash: return 5
        case .flagged: return 6
        case .all: return 7
        case .other: return 8
        }
    }

    static func build(_ boxes: [MailboxInfo]) -> [MailboxNode] {
        let root = MailboxNode(title: "")
        for box in boxes {
            let path = box.path.isEmpty ? [box.name] : box.path
            var node = root
            for (i, part) in path.enumerated() {
                if let existing = node.children.first(where: { $0.title == part }) {
                    node = existing
                } else {
                    let child = MailboxNode(title: part)
                    node.children.append(child)
                    node = child
                }
                if i == path.count - 1 { node.mailbox = box }
            }
        }
        sort(root)
        return root.children
    }

    private static func sort(_ node: MailboxNode) {
        node.children.sort { a, b in
            let ra = a.mailbox.map { rank($0.role) } ?? 9
            let rb = b.mailbox.map { rank($0.role) } ?? 9
            if ra != rb { return ra < rb }
            return a.title.localizedCaseInsensitiveCompare(b.title) == .orderedAscending
        }
        node.children.forEach(sort)
    }

    /// Every mailbox in display order, for menus.
    static func flatten(_ nodes: [MailboxNode]) -> [MailboxInfo] {
        nodes.flatMap { ($0.mailbox.map { [$0] } ?? []) + flatten($0.children) }
    }
}
