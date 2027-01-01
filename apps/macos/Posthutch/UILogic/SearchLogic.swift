// Pure decisions for search: scope mapping, query normalisation, stale-result
// dropping, and the text shown for a bad query. No AppKit, so
// `scripts/swift/ui-logic-check` can test it headlessly.
import Foundation

/// The scope control's three choices (toolbar popup).
enum SearchScopeChoice: String, CaseIterable {
    case mailbox, account, everywhere

    var title: String {
        switch self {
        case .mailbox: return String(localized: "This Mailbox")
        case .account: return String(localized: "This Account")
        case .everywhere: return String(localized: "All Mail")
        }
    }

    /// True when results can come from more than the open mailbox, so the list
    /// shows a Mailbox column.
    var widerThanMailbox: Bool { self != .mailbox }

    /// The core scope for the open mailbox, or nil when the choice needs a
    /// mailbox or account and none is open.
    func scope(mailboxId: Int64?, accountId: Int64?) -> SearchScope? {
        switch self {
        case .mailbox: return mailboxId.map { .mailbox(mailboxId: $0) }
        case .account: return accountId.map { .account(accountId: $0) }
        case .everywhere: return .everywhere
        }
    }

    /// Reads a stored raw value; anything unknown restores the default.
    static func restored(_ raw: String?) -> SearchScopeChoice { raw.flatMap(SearchScopeChoice.init(rawValue:)) ?? .mailbox }
}

enum SearchQuery {
    /// Wait this long after the last keystroke before searching.
    static let debounce: TimeInterval = 0.25

    /// The text to search for, or nil when there is nothing to search (blank).
    /// Surrounding whitespace is dropped; the core parses the operators.
    static func normalised(_ raw: String) -> String? {
        let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : trimmed
    }

    /// Inline text for a failed search. A bad query's reason comes from the core.
    static func errorText(_ error: Error) -> String {
        if case FfiError.InvalidInput(let field) = error {
            return String(localized: "Search problem: \(field)")
        }
        return Describe.error(error)
    }
}

/// Generation counter for debounce and stale-result dropping: every new request
/// calls `begin()`; a finished request is applied only if `isCurrent`.
struct StaleGate {
    private(set) var generation = 0

    mutating func begin() -> Int {
        generation += 1
        return generation
    }

    /// Cancels everything in flight without starting anything new.
    mutating func invalidate() { generation += 1 }

    func isCurrent(_ token: Int) -> Bool { token == generation }
}
