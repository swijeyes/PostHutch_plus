// Which toolbar buttons each look shows, and in what order (0.5). Plain strings so the headless check can
// verify every layout; Main/MainWindowController.swift maps them to toolbar items.
//   "|" a thin separator   "track" the divider-tracking separator (the items after it start at the
//   list's left edge)   "flex" flexible space.
import Foundation

enum ToolbarPlan {
    static func items(modern: Bool, classic: Bool, layout: ToolbarLayout) -> [String] {
        if classic {
            // Classic order. Addresses is left out: there is no address book yet (ADR-0078).
            return ["delete", "sync", "mailboxes", "|", "compose", "reply", "forward", "|", "find", "flex", "scope", "search"]
        }
        if modern {
            let tail = ["reply", "replyAll", "forward", "|", "archive", "flag", "move", "delete", "flex", "scope", "search"]
            return layout == .trackSidebar ? ["sync", "compose", "track"] + tail : ["sync", "compose", "|"] + tail
        }
        // Ultra Modern: left-packed, search at the far right.
        return ["compose", "sync", "reply", "replyAll", "forward", "flag", "archive", "move", "delete", "flex", "scope", "search"]
    }
}

/// Display names of the smart mailboxes.
enum SmartMailboxName {
    static func title(_ kind: SmartMailboxKind) -> String {
        switch kind {
        case .allInboxes: return String(localized: "All Inboxes")
        case .flagged: return String(localized: "Flagged")
        case .unread: return String(localized: "Unread")
        }
    }
}
