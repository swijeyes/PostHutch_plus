// Per-mailbox list state that survives launches: the threaded toggle (per
// mailbox), the search scope, and the selected mailbox. Window frame and split
// positions use AppKit's own autosave names.
import Foundation

struct ListStateStore {
    private let defaults: UserDefaults
    private static let threadedKey = "posthutch.list.threadedMailboxes"
    private static let scopeKey = "posthutch.search.scope"
    private static let mailboxKey = "posthutch.sidebar.selectedMailbox"
    /// Mailbox ids are small local integers; this bounds the stored list.
    static let maxThreaded = 1000

    init(defaults: UserDefaults) { self.defaults = defaults }

    private var threadedIds: [Int64] {
        (defaults.array(forKey: Self.threadedKey) as? [NSNumber])?.map(\.int64Value) ?? []
    }

    func isThreaded(mailboxId: Int64) -> Bool { threadedIds.contains(mailboxId) }

    func setThreaded(_ on: Bool, mailboxId: Int64) {
        var ids = threadedIds.filter { $0 != mailboxId }
        if on { ids.append(mailboxId) }
        defaults.set(ids.suffix(Self.maxThreaded).map { NSNumber(value: $0) }, forKey: Self.threadedKey)
    }

    // MARK: Visible columns (0.2), per mailbox

    private static let columnsKey = "posthutch.list.columns"

    /// The columns saved for a mailbox, or nil for "use the theme's defaults".
    func columns(mailboxId: Int64) -> ColumnSet? {
        let all = defaults.dictionary(forKey: Self.columnsKey) as? [String: [String]]
        return ColumnSet.restored(all?[String(mailboxId)])
    }

    func setColumns(_ set: ColumnSet, mailboxId: Int64) {
        var all = (defaults.dictionary(forKey: Self.columnsKey) as? [String: [String]]) ?? [:]
        all[String(mailboxId)] = set.stored
        // Bound the stored map; ids are small integers, so dropping the lowest ids drops the oldest.
        if all.count > Self.maxThreaded {
            for key in all.keys.compactMap(Int64.init).sorted().prefix(all.count - Self.maxThreaded) { all[String(key)] = nil }
        }
        defaults.set(all, forKey: Self.columnsKey)
    }

    // MARK: Custom folder colours, per mailbox

    private static let folderColorsKey = "posthutch.sidebar.folderColors"

    /// The custom 0xRRGGBB hex saved for a mailbox, or nil for the icon set's default colour.
    func folderColor(mailboxId: Int64) -> UInt32? {
        let all = defaults.dictionary(forKey: Self.folderColorsKey) as? [String: NSNumber]
        return all?[String(mailboxId)]?.uint32Value
    }

    func setFolderColor(_ hex: UInt32?, mailboxId: Int64) {
        var all = (defaults.dictionary(forKey: Self.folderColorsKey) as? [String: NSNumber]) ?? [:]
        if let hex {
            all[String(mailboxId)] = NSNumber(value: hex & 0x00ff_ffff)
        } else {
            all[String(mailboxId)] = nil
        }
        if all.count > Self.maxThreaded {
            for key in all.keys.compactMap(Int64.init).sorted().prefix(all.count - Self.maxThreaded) { all[String(key)] = nil }
        }
        defaults.set(all, forKey: Self.folderColorsKey)
    }

    var searchScope: SearchScopeChoice {
        get { SearchScopeChoice.restored(defaults.string(forKey: Self.scopeKey)) }
        nonmutating set { defaults.set(newValue.rawValue, forKey: Self.scopeKey) }
    }

    var selectedMailboxId: Int64? {
        get { (defaults.object(forKey: Self.mailboxKey) as? NSNumber)?.int64Value }
        nonmutating set {
            if let newValue { defaults.set(NSNumber(value: newValue), forKey: Self.mailboxKey) } else { defaults.removeObject(forKey: Self.mailboxKey) }
        }
    }
}
