// The app's single owner of the Rust core. Everything the UI reads or does
// goes through here: it hops core events to the main thread, keeps the
// account / mailbox / sync caches, and runs actions through the core's
// destructive-action policy.
import AppKit
import Combine

extension Notification.Name {
    static let xmAccountsChanged = Notification.Name("posthutch.accountsChanged")
    static let xmMailboxesChanged = Notification.Name("posthutch.mailboxesChanged")
    /// userInfo["mailboxId"]: Int64
    static let xmMessagesChanged = Notification.Name("posthutch.messagesChanged")
    /// Smart mailbox totals/unread counts may have changed (0.5): re-read
    /// `core.smartMailboxes()` and the open smart mailbox's window.
    static let xmSmartMailboxesChanged = Notification.Name("posthutch.smartMailboxesChanged")
    static let xmSyncStatusChanged = Notification.Name("posthutch.syncStatusChanged")
    static let xmStatusMessage = Notification.Name("posthutch.statusMessage")
    /// The outbox or drafts list changed (a send was queued, failed, or retried).
    static let xmOutboxChanged = Notification.Name("posthutch.outboxChanged")
    /// The core reported an outbox/drafts change (userInfo["accountId"]: Int64).
    /// OutboxMonitor reacts by re-reading, then posts `xmOutboxChanged`.
    static let xmOutboxEvent = Notification.Name("posthutch.outboxEvent")
}

/// Receives core events on a background thread and hands them to the main actor.
private final class EventBridge: CoreObserver, @unchecked Sendable {
    func onEvent(event: CoreEvent) {
        Task { @MainActor in AppModel.shared?.handle(event) }
    }
}

@MainActor
final class AppModel: ObservableObject {
    /// Set once at launch by the app delegate.
    static var shared: AppModel!

    /// The product name, from the core's constant.
    static let productName = displayName()

    let core: PosthutchCore
    @Published private(set) var accounts: [AccountInfo] = []
    @Published private(set) var statuses: [Int64: SyncStatus] = [:]
    private(set) var mailboxes: [Int64: [MailboxInfo]] = [:]
    /// Last transient message (action result), shown in the status bar.
    private(set) var statusMessage: String?

    /// Outbox and drafts, refreshed while the app runs.
    let outbox = OutboxMonitor()
    /// New-mail notifications and the Dock badge.
    let notifier = NewMailNotifier()
    /// Threaded toggle per mailbox, search scope, selected mailbox.
    let listState: ListStateStore
    /// Known correspondents for address completion.
    let addresses = AddressDirectory()
    /// Core limits (undo depth, confirmation threshold, attachment sizes, ...).
    var policy: CorePolicy { core.corePolicy() }

    private let bridge = EventBridge()

    init() throws {
        let fm = FileManager.default
        let appSupport = try fm.url(for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
        var dir = appSupport.appendingPathComponent(systemId(), isDirectory: true)
        var secrets: SecretBackend = .keychain
        var prefs = UserDefaults.standard
        var uiTesting = false
        var useDefaultDir = true
        #if DEBUG
        // Development and UI-test hooks (debug builds only): a throwaway data
        // directory and an in-memory secret store.
        if let override = ProcessInfo.processInfo.environment["POSTHUTCH_DEBUG_DATA_DIR"] {
            dir = URL(fileURLWithPath: override, isDirectory: true)
            useDefaultDir = false
        }
        // XCUITest hook: `-XMUITestDataDir <name>` uses a fresh, empty directory
        // named <name> inside the app's own temporary directory (the app is
        // sandboxed) with in-memory secrets. Only the data location changes;
        // TLS and trust are untouched. Debug builds only.
        if let name = UserDefaults.standard.string(forKey: "XMUITestDataDir"), Self.isSafeDirectoryName(name) {
            let url = URL(fileURLWithPath: NSTemporaryDirectory(), isDirectory: true).appendingPathComponent(name, isDirectory: true)
            // `-XMUITestKeepDataDir YES` keeps the directory so a test can quit and relaunch.
            if !UserDefaults.standard.bool(forKey: "XMUITestKeepDataDir") { try? fm.removeItem(at: url) }
            dir = url
            secrets = .inMemory
            // Restored list state must not leak between UI-test launches, and no
            // permission prompt may block a test.
            UserDefaults.standard.removePersistentDomain(forName: "posthutch.uitest")
            prefs = UserDefaults(suiteName: "posthutch.uitest") ?? prefs
            uiTesting = true
            useDefaultDir = false
        }
        if ProcessInfo.processInfo.environment["POSTHUTCH_DEBUG_SECRETS"] == "memory" { secrets = .inMemory }
        #endif
        if useDefaultDir {
            LegacyMigration.migrateDataDirectory(in: appSupport, newName: systemId(), defaults: prefs, fileManager: fm) {
                guard let probe = try? PosthutchCore(dataDir: dir.path, secrets: secrets) else { return false }
                return ((try? probe.listAccounts()) ?? []).isEmpty
            }
        }
        listState = ListStateStore(defaults: prefs)
        notifier.inert = uiTesting
        core = try PosthutchCore(dataDir: dir.path, secrets: secrets)
        core.setObserver(observer: bridge)
    }

    deinit { core.clearObserver() }

    #if DEBUG
    private static func isSafeDirectoryName(_ name: String) -> Bool {
        !name.isEmpty && name.count <= 64 && name.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") }
    }
    #endif

    /// Tells the core how to style the message body's scroll bar from the app's settings (a closed enum;
    /// ADR-0082). `messageBody` results are styled at fetch time, so callers re-request a shown message.
    func applyBodyScroller() {
        let s = Theme.shared.settings
        let style: ScrollerStyle = s.scrollStyle == .aqua ? .aqua : s.scrollStyle == .graphite ? .graphite : .flat
        let weight: ScrollerWeight
        switch s.scrollWeight {
        case .lightest: weight = .lightest
        case .light: weight = .light
        case .medium: weight = .medium
        case .solid: weight = .solid
        }
        let scheme: ScrollerScheme = s.mode == .light ? .light : s.mode == .dark ? .dark : .auto
        let arrows: ScrollerArrows = s.scrollArrows == .split ? .split : .together
        let wanted = BodyScroller(style: style, weight: weight, scheme: scheme, arrows: arrows)
        if bodyScrollerApplied != wanted {
            core.setBodyScroller(scroller: wanted)
            bodyScrollerApplied = wanted
        }
    }

    private var bodyScrollerApplied: BodyScroller? { didSet { bodyScrollerStamp += 1 } }
    /// Bumps each time the body scroller changed, so each viewer knows whether to re-request.
    private(set) var bodyScrollerStamp = 0

    /// Loads local state and starts syncing every account.
    func start() {
        applyBodyScroller()
        reloadAccounts()
        for account in accounts { syncNow(account.id) }
        outbox.start()
        notifier.start()
    }

    // MARK: - Events

    fileprivate func handle(_ event: CoreEvent) {
        switch event {
        case .accountsChanged:
            reloadAccounts()
        case .mailboxesChanged(let accountId):
            reloadMailboxes(accountId)
        case .messagesChanged(let mailboxId):
            NotificationCenter.default.post(name: .xmMessagesChanged, object: self, userInfo: ["mailboxId": mailboxId])
            // Unread counts live with the mailbox list.
            if let account = mailboxes.first(where: { $0.value.contains { $0.id == mailboxId } })?.key {
                reloadMailboxes(account)
            }
        case .syncStatusChanged(let status):
            statuses[status.accountId] = status
            NotificationCenter.default.post(name: .xmSyncStatusChanged, object: self)
        case .outboxChanged(let accountId):
            NotificationCenter.default.post(name: .xmOutboxEvent, object: self, userInfo: ["accountId": accountId])
        case .newMail(let accountId, let mailboxId, let count, let previews):
            let name = account(accountId)?.config.label ?? ""
            notifier.handle(accountName: name, mailboxId: mailboxId, count: count, previews: previews)
        case .smartMailboxesChanged:
            NotificationCenter.default.post(name: .xmSmartMailboxesChanged, object: self)
        }
    }

    // MARK: - Accounts and mailboxes (local reads, off the main actor)

    func reloadAccounts() {
        let core = core
        Task {
            let list = (try? await Task.detached { try core.listAccounts() }.value) ?? []
            accounts = list
            if !list.isEmpty { notifier.requestAuthorizationSoon() }
            let ids = Set(list.map(\.id))
            mailboxes = mailboxes.filter { ids.contains($0.key) }
            statuses = statuses.filter { ids.contains($0.key) }
            for id in ids {
                if statuses[id] == nil { statuses[id] = core.syncStatus(accountId: id) }
                reloadMailboxes(id)
            }
            NotificationCenter.default.post(name: .xmAccountsChanged, object: self)
        }
    }

    func reloadMailboxes(_ accountId: Int64) {
        let core = core
        Task {
            guard let list = try? await Task.detached(operation: { try core.listMailboxes(accountId: accountId) }).value else { return }
            mailboxes[accountId] = list
            notifier.updateBadge(mailboxes: mailboxes)
            NotificationCenter.default.post(name: .xmMailboxesChanged, object: self, userInfo: ["accountId": accountId])
        }
    }

    #if DEBUG
    /// Snapshot tool only: gives a real mailbox a made-up unread count so title, footer and sidebar agree.
    func debugSetUnread(_ unread: UInt64, mailboxId: Int64) {
        for (account, list) in mailboxes {
            guard let i = list.firstIndex(where: { $0.id == mailboxId }) else { continue }
            mailboxes[account]?[i].unread = unread
        }
    }
    #endif

    func account(_ id: Int64) -> AccountInfo? { accounts.first { $0.id == id } }

    func syncNow(_ accountId: Int64) {
        let core = core
        Task.detached { try? core.syncNow(accountId: accountId) }
    }

    func syncAll() { accounts.forEach { syncNow($0.id) } }

    var aggregateStatuses: [SyncStatus] { accounts.compactMap { statuses[$0.id] } }

    // MARK: - Account management (async core calls)

    func addAccount(_ config: AccountConfig, password: String) async throws -> AccountInfo {
        let info = try await core.addAccount(config: config, password: password.isEmpty ? nil : password)
        reloadAccounts()
        syncNow(info.id)
        return info
    }

    func updateAccount(_ id: Int64, config: AccountConfig, password: String?) async throws {
        _ = try await core.updateAccount(accountId: id, config: config)
        if let password, !password.isEmpty { try await core.setAccountPassword(accountId: id, password: password) }
        reloadAccounts()
    }

    func removeAccount(_ id: Int64) async throws {
        core.stopSync(accountId: id)
        try await core.removeAccount(accountId: id)
        reloadAccounts()
    }

    /// Pins a certificate the user has just approved, then syncs again.
    func pin(accountId: Int64, fingerprint: String) async throws {
        _ = try await core.pinCertificate(accountId: accountId, sha256Hex: fingerprint)
        reloadAccounts()
        syncNow(accountId)
    }

    func postStatusMessage(_ text: String?) {
        statusMessage = text
        NotificationCenter.default.post(name: .xmStatusMessage, object: self)
    }
}
