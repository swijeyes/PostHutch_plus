// Pure logic behind the Pine-style keys: which key presses may reach the
// keymap, how the cheat-sheet and the status-bar hint are built from the
// core's `keymap()` data, and small helpers for the commands the UI carries
// out itself. The keys themselves are never hard-coded here; they come from
// the core.
import Foundation

/// A key press reduced to what the keymap needs (no AppKit types).
struct KeyPress: Equatable {
    var characters: String
    var keyCode: UInt16
    var shift = false
    var command = false
    var control = false
    var option = false
}

enum KeyGate {
    /// The name `resolveKey` understands for this press, or nil when it is not a
    /// keymap key. Command, Control, and Option never make a keymap key (they
    /// are for menu shortcuts), and an arrow with Shift keeps extending the
    /// selection natively.
    static func keyName(_ press: KeyPress) -> String? {
        if press.command || press.control || press.option { return nil }
        switch press.keyCode {
        case 48: return press.shift ? nil : "Tab"
        case 49: return press.shift ? nil : "Space"
        case 125: return press.shift ? nil : "Down"
        case 126: return press.shift ? nil : "Up"
        default: break
        }
        let scalars = Array(press.characters.unicodeScalars)
        guard scalars.count == 1, let s = scalars.first, s.isASCII, s.value > 0x20, s.value < 0x7F else { return nil }
        return String(s)
    }

    /// Keys reach the keymap only while the message list itself has focus: not
    /// while a text field is being edited, a sheet is up, or the compose
    /// window is the key window.
    static func mayDispatch(listHasFocus: Bool, textInputActive: Bool, sheetAttached: Bool, composeWindow: Bool) -> Bool {
        listHasFocus && !textInputActive && !sheetAttached && !composeWindow
    }
}

enum KeyHints {
    /// The commands whose keys the status bar advertises, in order.
    static let featured: [KeymapCommand] = [.delete, .undelete, .reply, .forward, .compose, .nextUnread, .cheatSheet]

    /// `d Delete   u Undelete   r Reply ...` built from the active keymap;
    /// unbound commands are skipped.
    static func line(_ entries: [KeymapEntry]) -> String {
        line(entries, featured: featured, separator: "   ")
    }

    /// The flat looks' shorter line, as the mockup shows it: "d Delete \u{00B7} r Reply \u{00B7} c Compose \u{00B7} ? Help"
    /// (Classic App: "d Delete \u{00B7} ? Help").
    static func flatLine(_ entries: [KeymapEntry], classic: Bool) -> String {
        line(entries, featured: classic ? [.delete, .cheatSheet] : [.delete, .reply, .compose, .cheatSheet], separator: " \u{00B7} ")
    }

    private static func line(_ entries: [KeymapEntry], featured: [KeymapCommand], separator: String) -> String {
        featured.compactMap { command -> String? in
            guard let e = entries.first(where: { $0.command == command }), let key = e.keys.first else { return nil }
            return "\(key) \(e.title)"
        }.joined(separator: separator)
    }
}

enum CheatSheet {
    struct Row: Equatable { var keys: String; var title: String; var detail: String; var note: String? }
    struct Section: Equatable { var title: String; var rows: [Row] }

    static let order: [CommandCategory] = [.destructive, .flags, .compose, .navigation, .selection, .view]

    static func title(_ c: CommandCategory) -> String {
        switch c {
        case .destructive: return "Delete and move"
        case .flags: return "Flags"
        case .compose: return "Compose"
        case .navigation: return "Move around"
        case .selection: return "Select"
        case .view: return "View"
        }
    }

    static func sections(_ entries: [KeymapEntry], purist: Bool) -> [Section] {
        order.compactMap { category in
            let rows = entries.filter { $0.category == category }.map { e -> Row in
                var note: String?
                if e.pinePuristOnly { note = purist ? "Pine-purist mode" : "Only in Pine-purist mode (off)" }
                else if e.actsOnSelection { note = "Acts on the whole selection" }
                return Row(keys: e.keys.isEmpty ? "unbound" : e.keys.joined(separator: " or "), title: e.title, detail: e.description, note: note)
            }
            return rows.isEmpty ? nil : Section(title: title(category), rows: rows)
        }
    }
}

enum SortCycle {
    static let order: [SortOrder] = [
        .dateDescending, .dateAscending, .fromAscending, .fromDescending,
        .subjectAscending, .subjectDescending, .sizeAscending, .sizeDescending,
    ]

    static func next(after current: SortOrder) -> SortOrder {
        let i = order.firstIndex(of: current) ?? 0
        return order[(i + 1) % order.count]
    }

    /// The column key and direction for the table header (`date`, `from`, ...).
    static func column(for order: SortOrder) -> (key: String, ascending: Bool) {
        switch order {
        case .dateDescending: return ("date", false)
        case .dateAscending: return ("date", true)
        case .fromAscending: return ("from", true)
        case .fromDescending: return ("from", false)
        case .subjectAscending: return ("subject", true)
        case .subjectDescending: return ("subject", false)
        case .sizeAscending: return ("size", true)
        case .sizeDescending: return ("size", false)
        }
    }

    static func order(key: String, ascending: Bool) -> SortOrder {
        switch (key, ascending) {
        case ("from", true): return .fromAscending
        case ("from", false): return .fromDescending
        case ("subject", true): return .subjectAscending
        case ("subject", false): return .subjectDescending
        case ("size", true): return .sizeAscending
        case ("size", false): return .sizeDescending
        case ("date", true): return .dateAscending
        default: return .dateDescending
        }
    }

    static func label(_ order: SortOrder) -> String {
        let (key, asc) = column(for: order)
        return "\(key) \(asc ? "ascending" : "descending")"
    }
}

enum ReplyPlan {
    /// `r` asks "Reply or Reply to All?" only when there is somebody else to
    /// include: a To/Cc address that is neither the account's own nor the one
    /// a plain reply already goes to.
    static func needsReplyAllPrompt(from: [AddressInfo], replyTo: [AddressInfo], to: [AddressInfo], cc: [AddressInfo], ownAddress: String) -> Bool {
        let own = ownAddress.lowercased()
        let primary = (replyTo.first ?? from.first)?.address.lowercased()
        return (to + cc).contains { a in
            let x = a.address.lowercased()
            return x != own && x != primary
        }
    }
}

/// The `;` prompt: free-text matches plus a flag state; an empty form selects
/// nothing.
struct CriteriaForm {
    var from = ""
    var subject = ""
    var flag: FlagCriterion?

    func criteria() -> SelectionCriteria? {
        let f = from.trimmingCharacters(in: .whitespacesAndNewlines)
        let s = subject.trimmingCharacters(in: .whitespacesAndNewlines)
        if f.isEmpty && s.isEmpty && flag == nil { return nil }
        return SelectionCriteria(from: f.isEmpty ? nil : f, subject: s.isEmpty ? nil : s, since: nil, before: nil, flag: flag)
    }
}
