// The message list's columns and which are visible (0.2 column chooser).
// Pure Foundation so the defaults, the "keep From or Subject" rule and the
// stored form are checked headlessly. The visible set is saved per mailbox
// with the rest of the per-mailbox list state (ListState.swift).
import Foundation

enum ListColumn: String, CaseIterable, Sendable {
    case flag, status, number, date, from, to, subject, size, account, attachments

    var menuTitle: String {
        switch self {
        case .flag: return String(localized: "Flag")
        case .status: return String(localized: "Status (Unread)")
        case .number: return String(localized: "Number")
        case .date: return String(localized: "Date")
        case .from: return String(localized: "From")
        case .to: return String(localized: "To")
        case .subject: return String(localized: "Subject")
        case .size: return String(localized: "Size")
        case .account: return String(localized: "Account")
        case .attachments: return String(localized: "Attachments")
        }
    }

    /// Whether the data behind the column reaches the UI (every column does since ADR-0079:
    /// `MessageSummary.to` and `.hasAttachments`). Kept as the one switch for a column the core cannot fill.
    var isAvailable: Bool {
        true
    }

    /// The columns the chooser offers, in menu order.
    static var offered: [ListColumn] { allCases.filter(\.isAvailable) }

    /// Left-to-right order of the table: Date after Subject in both looks, as the agreed mockup shows
    /// (an earlier 0.5 build put it before From in Classic App).
    static func tableOrder(classic: Bool) -> [ListColumn] {
        [.flag, .status, .number, .from, .to, .subject, .date, .size, .account, .attachments]
    }
}

struct ColumnSet: Equatable, Sendable {
    private(set) var visible: Set<ListColumn>

    /// Modern flat and Ultra Modern: status, From, Subject, Date (Size is off by default, as in the mockup); Classic App adds Flag and Number.
    /// A Sent mailbox shows To where other mailboxes show From.
    static func defaults(classic: Bool, sent: Bool = false) -> ColumnSet {
        var v: Set<ListColumn> = classic
            ? [.flag, .status, .number, .date, .from, .subject]
            : [.status, .from, .subject, .date]
        if sent { v.remove(.from); v.insert(.to) }
        return ColumnSet(visible: v)
    }

    /// Normalises a set: unavailable columns are dropped, and From/Subject cannot both be missing.
    init(visible: Set<ListColumn>) {
        var v = visible.filter(\.isAvailable)
        if !v.contains(.from), !v.contains(.subject) { v.insert(.subject) }
        self.visible = v
    }

    func contains(_ c: ListColumn) -> Bool { visible.contains(c) }

    /// False for the last of From/Subject: at least one of them always stays.
    func canToggle(_ c: ListColumn) -> Bool {
        guard c.isAvailable else { return false }
        if visible.contains(c), c == .from || c == .subject {
            return visible.contains(c == .from ? .subject : .from)
        }
        return true
    }

    /// The set with `c` flipped; unchanged when the rule forbids it.
    func toggled(_ c: ListColumn) -> ColumnSet {
        guard canToggle(c) else { return self }
        var v = visible
        if v.contains(c) { v.remove(c) } else { v.insert(c) }
        return ColumnSet(visible: v)
    }

    /// Stored form: the raw names, in canonical order (stable on disk).
    var stored: [String] { ListColumn.allCases.filter { visible.contains($0) }.map(\.rawValue) }

    /// Unknown names are ignored; nil when nothing usable was stored.
    static func restored(_ names: [String]?) -> ColumnSet? {
        guard let names else { return nil }
        let set = Set(names.compactMap(ListColumn.init(rawValue:)))
        return set.isEmpty ? nil : ColumnSet(visible: set)
    }
}
