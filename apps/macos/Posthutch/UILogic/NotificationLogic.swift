// Pure rules for new-mail notifications and the Dock badge: what the
// notification says (with and without sender/subject), when to suppress it, and
// the badge label.
import Foundation

struct NotificationContent: Equatable {
    var title: String
    var body: String
}

enum NotificationLogic {
    static let maxLineLength = 90

    /// The notification text. With `showDetails` off, only the count is shown
    /// (a lock screen can display notifications to anyone, ADR-0059).
    static func content(accountName: String, count: UInt64, previews: [NewMailPreview], showDetails: Bool) -> NotificationContent {
        let countText = count == 1 ? String(localized: "1 new message") : String(localized: "\(count) new messages")
        guard showDetails else { return NotificationContent(title: countText, body: "") }
        let lines = previews.map { line(from: $0.from, subject: $0.subject) }
        var body = lines.joined(separator: "\n")
        if count > UInt64(previews.count), !previews.isEmpty {
            let more = count - UInt64(previews.count)
            body += (body.isEmpty ? "" : "\n") + String(localized: "and \(more) more")
        }
        // Without previews the account name still says where the mail is.
        if lines.isEmpty { return NotificationContent(title: accountName.isEmpty ? countText : accountName, body: accountName.isEmpty ? "" : countText) }
        return NotificationContent(title: accountName.isEmpty ? countText : accountName, body: body)
    }

    private static func line(from: String, subject: String) -> String {
        let subj = subject.isEmpty ? String(localized: "(no subject)") : subject
        let text = from.isEmpty ? subj : "\(from): \(subj)"
        return text.count > maxLineLength ? String(text.prefix(maxLineLength - 1)) + "\u{2026}" : text
    }

    /// Never notify for a mailbox the user is already looking at: the app is
    /// frontmost, its main window is visible, and that mailbox is open.
    static func shouldNotify(enabled: Bool, appActive: Bool, mainWindowVisible: Bool, visibleMailboxId: Int64?, eventMailboxId: Int64) -> Bool {
        guard enabled else { return false }
        if appActive, mainWindowVisible, visibleMailboxId == eventMailboxId { return false }
        return true
    }

    /// Total unread across every account's Inbox.
    static func inboxUnread(_ mailboxes: [Int64: [MailboxInfo]]) -> UInt64 {
        mailboxes.values.reduce(0) { sum, boxes in sum + boxes.filter { $0.role == .inbox }.reduce(0) { $0 + $1.unread } }
    }

    /// The Dock badge text; nil clears it.
    static func badge(unread: UInt64) -> String? {
        switch unread {
        case 0: return nil
        case 1...9999: return String(unread)
        default: return "9999+"
        }
    }
}
