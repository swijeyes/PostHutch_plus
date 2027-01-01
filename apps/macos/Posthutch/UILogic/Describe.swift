// Human-readable text for core errors and values. Pure functions, no AppKit,
// so `scripts/swift/ui-logic-check` can test them headlessly.
import Foundation

enum Describe {
    static func failure(_ kind: FailureKind) -> String {
        switch kind {
        case .network: return "Cannot reach the server. Check the network and the server address."
        case .untrustedCertificate: return "The server's certificate is not trusted."
        case .pinMismatch: return "The server's certificate changed since you approved it."
        case .tlsDowngradeRefused: return "The server did not offer a secure connection, so Posthutch+ refused to continue."
        case .tls: return "The secure connection failed."
        case .authentication: return "The server rejected the user name or password."
        case .missingPassword: return "No password is stored for this account."
        case .protocol: return "The server sent something unexpected."
        case .refused: return "The server refused the request."
        case .unsupported: return "The server does not support a required feature."
        case .storage: return "The local mail store failed."
        case .keychain: return "The keychain could not be used."
        case .other: return "Something went wrong."
        }
    }

    static func error(_ error: Error) -> String {
        guard let ffi = error as? FfiError else { return error.localizedDescription }
        switch ffi {
        case .InvalidInput(let field): return "\"\(field)\" is not valid."
        case .NotFound(let what): return "Not found: \(what)."
        case .ConfirmationRequired(let count): return "Confirmation is required for \(count) messages."
        case .UndoUnavailable: return "There is nothing to undo."
        case .BodyUnavailable: return "This message is not downloaded and the server cannot be reached."
        case .MessageTooLarge: return "This message is too large to display."
        case .Failed(let kind): return failure(kind)
        case .MailboxRefused(let reason): return mailboxRefusal(reason)
        case .Internal: return "An internal error occurred."
        }
    }

    /// Why a folder could not be created or deleted (0.5).
    static func mailboxRefusal(_ reason: MailboxRefusal) -> String {
        switch reason {
        case .invalidName(let problem):
            switch problem {
            case .empty: return "Enter a name for the folder."
            case .tooLong: return "The folder name is too long."
            case .controlCharacter: return "The folder name contains invisible or control characters."
            case .reservedCharacter: return "The folder name contains a character that cannot be used (such as / * % or a leading # or ~)."
            case .reservedName: return "That folder name is reserved."
            }
        case .alreadyExists: return "A folder with that name already exists."
        case .protectedFolder: return "The Inbox and special folders cannot be deleted."
        case .hasSubfolders: return "Delete the folders inside it first."
        case .pendingChanges: return "Changes to this folder are still being sent to the server. Try again in a moment."
        case .nestingUnsupported: return "Folders cannot be placed inside this folder."
        }
    }

    /// `ab12cd...` -> `AB:12:CD:...` for comparing against what the server
    /// operator publishes.
    static func fingerprint(_ hex: String) -> String {
        let clean = hex.filter { $0.isHexDigit }.uppercased()
        var out: [String] = []
        var index = clean.startIndex
        while index < clean.endIndex {
            let next = clean.index(index, offsetBy: 2, limitedBy: clean.endIndex) ?? clean.endIndex
            out.append(String(clean[index..<next]))
            index = next
        }
        return out.joined(separator: ":")
    }

    static func messages(_ n: UInt64) -> String { n == 1 ? "1 message" : "\(n) messages" }

    /// The certificate fingerprint a failure carries, if any, and whether it
    /// replaces an existing pin.
    static func certificate(_ kind: FailureKind?) -> (fingerprint: String, isChange: Bool)? {
        switch kind {
        case .untrustedCertificate(let fp?): return (fp, false)
        case .pinMismatch(let fp): return (fp, true)
        default: return nil
        }
    }

    static func syncLine(_ statuses: [SyncStatus], hasAccounts: Bool, now: Date = Date()) -> String {
        guard hasAccounts else { return "No accounts" }
        if statuses.contains(where: { $0.phase == .syncing }) { return "Syncing..." }
        if let bad = statuses.first(where: { $0.phase == .failed }) {
            return "Sync failed: " + (bad.failure.map(failure) ?? "unknown error")
        }
        let pending = statuses.reduce(0) { $0 + $1.pendingActions }
        let failed = statuses.reduce(0) { $0 + $1.failedActions }
        var line = "Up to date"
        if let last = statuses.compactMap({ $0.lastSuccess }).max() {
            let f = DateFormatter()
            f.timeStyle = .short
            f.dateStyle = Calendar.current.isDate(Date(timeIntervalSince1970: TimeInterval(last)), inSameDayAs: now) ? .none : .short
            line += " (last sync " + f.string(from: Date(timeIntervalSince1970: TimeInterval(last))) + ")"
        } else {
            line = "Not synced yet"
        }
        if pending > 0 { line += ", \(pending) change\(pending == 1 ? "" : "s") waiting for the server" }
        if failed > 0 { line += ", \(failed) refused by the server" }
        return line
    }

    // MARK: Outbox and commands

    /// One outbox row for the Outbox sheet.
    static func outbox(_ e: OutboxEntry) -> String {
        switch e.state {
        case .queued:
            if let failure = e.failure { return "Waiting to retry: " + self.failure(failure) }
            return "Waiting to send"
        case .sending: return "Sending..."
        case .sent: return "Sent"
        case .failed: return "Not sent: " + (e.failure.map(self.failure) ?? "the server refused the message") + " The message is back in your drafts."
        }
    }

    /// Whether the status bar should call attention to this outbox row.
    static func outboxNeedsAttention(_ e: OutboxEntry) -> Bool {
        e.state == .failed || (e.state == .queued && e.failure != nil)
    }

    static func commandVerb(_ command: KeymapCommand) -> String {
        switch command {
        case .delete: return "Deleted"
        case .undelete: return "Restored"
        case .archive: return "Archived"
        case .saveToFolder: return "Moved"
        case .toggleFlag: return "Toggled the flag on"
        case .expunge: return "Permanently removed"
        default: return "Changed"
        }
    }
}
