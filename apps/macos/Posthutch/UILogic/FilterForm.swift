// Filter editor logic: the draft a row of the Filters tab edits, validation
// that mirrors the core's limits (the core still has the final word), the
// list of legal move targets, and reordering.
import Foundation

enum FilterKind: Equatable, CaseIterable {
    case move, flag, markRead

    var title: String {
        switch self {
        case .move: return String(localized: "Move to folder")
        case .flag: return String(localized: "Flag")
        case .markRead: return String(localized: "Mark as read")
        }
    }
}

struct FilterDraft: Identifiable, Equatable {
    let id: UUID
    var enabled: Bool
    var field: FilterField
    var contains: String
    /// nil: no action chosen yet, or the rule's folder was deleted (`broken`).
    var kind: FilterKind?
    var moveTarget: Int64?
    /// The core returned this rule without an action: its folder is gone.
    var broken: Bool

    init(id: UUID = UUID(), enabled: Bool = true, field: FilterField = .from, contains: String = "", kind: FilterKind? = .move, moveTarget: Int64? = nil, broken: Bool = false) {
        self.id = id; self.enabled = enabled; self.field = field; self.contains = contains
        self.kind = kind; self.moveTarget = moveTarget; self.broken = broken
    }

    init(rule: FilterRule) {
        self.id = UUID()
        self.enabled = rule.enabled
        self.field = rule.field
        self.contains = rule.contains
        switch rule.action {
        case .move(let box)?: kind = .move; moveTarget = box; broken = false
        case .flag?: kind = .flag; moveTarget = nil; broken = false
        case .markRead?: kind = .markRead; moveTarget = nil; broken = false
        case nil: kind = nil; moveTarget = nil; broken = true
        }
    }

    /// The core rule, or nil while the action is incomplete.
    var rule: FilterRule? {
        let action: FilterAction
        switch kind {
        case .move?: guard let target = moveTarget else { return nil }; action = .move(mailboxId: target)
        case .flag?: action = .flag
        case .markRead?: action = .markRead
        case nil: return nil
        }
        return FilterRule(enabled: enabled, field: field, contains: contains, action: action)
    }
}

enum FilterForm {
    static let maxRules = 100
    static let maxContainsBytes = 256

    static let note = String(localized: "Applies to new mail only. Filters never delete messages.")

    /// First problem found, phrased for inline display; nil when the list can be saved.
    static func validate(_ drafts: [FilterDraft], moveTargets: [MailboxInfo]) -> String? {
        if drafts.count > maxRules { return String(localized: "At most \(maxRules) rules are allowed.") }
        let legal = Set(moveTargets.map(\.id))
        for (i, d) in drafts.enumerated() {
            let n = i + 1
            let text = d.contains.trimmingCharacters(in: .whitespacesAndNewlines)
            if text.isEmpty { return String(localized: "Rule \(n): enter the text to look for.") }
            if d.contains.utf8.count > maxContainsBytes { return String(localized: "Rule \(n): the text is too long (\(maxContainsBytes) bytes at most).") }
            if d.contains.unicodeScalars.contains(where: { $0.value < 0x20 || $0.value == 0x7F }) {
                return String(localized: "Rule \(n): the text cannot contain control characters.")
            }
            if d.broken && d.kind == nil { return String(localized: "Rule \(n): its folder was deleted. Choose a new action.") }
            guard let kind = d.kind else { return String(localized: "Rule \(n): choose what to do.") }
            if kind == .move {
                guard let target = d.moveTarget else { return String(localized: "Rule \(n): choose a folder.") }
                if !legal.contains(target) { return String(localized: "Rule \(n): choose a different folder. Trash and Inbox are not allowed.") }
            }
        }
        return nil
    }

    /// Folders a rule may move to: this account's, except Trash and the Inbox.
    static func moveTargets(accountId: Int64, mailboxes: [MailboxInfo]) -> [MailboxInfo] {
        MailboxTree.flatten(MailboxTree.build(mailboxes.filter { $0.accountId == accountId }))
            .filter { $0.role != .trash && $0.role != .inbox }
    }

    /// Core rules for a validated list (empty if any draft is incomplete).
    static func rules(_ drafts: [FilterDraft]) -> [FilterRule] {
        let rules = drafts.compactMap(\.rule)
        return rules.count == drafts.count ? rules : []
    }

    /// Moves the rule at `index` by `delta` positions (clamped); unchanged for a bad index.
    static func moved(_ drafts: [FilterDraft], index: Int, by delta: Int) -> [FilterDraft] {
        guard drafts.indices.contains(index) else { return drafts }
        let target = min(max(index + delta, 0), drafts.count - 1)
        guard target != index else { return drafts }
        var out = drafts
        out.insert(out.remove(at: index), at: target)
        return out
    }
}
