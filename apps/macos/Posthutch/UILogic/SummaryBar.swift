// The Classic App one-line summary above the message list:
// "38 messages (1358 KB) — 3 unread — 1 selected (6.0 KB) — 0 deleted".
// Parts whose numbers the core does not provide are left out rather than guessed.
import Foundation

enum SummaryBar {
    /// 1 decimal for KB and above ("6.0 KB"), whole bytes below 1000.
    static func size(_ bytes: UInt64) -> String {
        let b = Double(bytes)
        if b < 1000 { return "\(bytes) bytes" }
        if b < 1_000_000 { return String(format: "%.1f KB", b / 1000) }
        if b < 1_000_000_000 { return String(format: "%.1f MB", b / 1_000_000) }
        return String(format: "%.1f GB", b / 1_000_000_000)
    }

    /// `totalBytes`, `unread` and `deleted` are nil when unknown (they are then not shown);
    /// `selectedBytes` is nil when some selected rows are not loaded yet.
    static func text(total: Int, totalBytes: UInt64? = nil, unread: UInt64? = nil, selected: Int,
                     selectedBytes: UInt64? = nil, deleted: Int? = nil) -> String {
        var parts: [String] = []
        var messages = total == 1 ? String(localized: "1 message") : String(localized: "\(total) messages")
        if let totalBytes { messages += " (\(size(totalBytes)))" }
        parts.append(messages)
        if let unread { parts.append(String(localized: "\(unread) unread")) }
        if selected > 0 {
            var sel = String(localized: "\(selected) selected")
            if let selectedBytes { sel += " (\(size(selectedBytes)))" }
            parts.append(sel)
        }
        if let deleted { parts.append(String(localized: "\(deleted) deleted")) }
        return parts.joined(separator: " \u{2014} ")
    }

    /// The Modern flat footer's centred line: "3 unread / 18 total" (the unread part is left out when unknown).
    static func compact(total: Int, unread: UInt64?) -> String {
        guard let unread else { return String(localized: "\(total) total") }
        return String(localized: "\(unread) unread / \(total) total")
    }
}

/// The main window title: "Home \u{2014} INBOX (3 unread)"; a smart mailbox has no account part.
enum WindowTitle {
    static func text(account: String?, mailbox: String, unread: UInt64) -> String {
        var title = account.map { "\($0) \u{2014} \(mailbox)" } ?? mailbox
        if unread > 0 { title += " " + String(localized: "(\(unread) unread)") }
        return title
    }
}
