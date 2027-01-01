// Keeps the outbox and the drafts list fresh for the Outbox sheet and the
// status bar. The core fires `outboxChanged` (ADR-0049); this re-reads the
// affected account off the main thread (both reads are local). There is no
// poll: one safety refresh runs when the app becomes active.
import AppKit

@MainActor
final class OutboxMonitor {
    private(set) var entries: [OutboxEntry] = []
    private(set) var drafts: [DraftSummary] = []
    private var started = false
    /// Accounts whose lists must be re-read; coalesces bursts of events.
    private var dirty: Set<Int64> = []
    private var refreshing = false

    /// Rows the user should look at: given up, or waiting to retry after a failure.
    var attention: [OutboxEntry] { entries.filter(Describe.outboxNeedsAttention) }

    func start() {
        guard !started else { return }
        started = true
        let center = NotificationCenter.default
        center.addObserver(forName: .xmOutboxEvent, object: nil, queue: .main) { [weak self] note in
            let id = note.userInfo?["accountId"] as? Int64
            Task { @MainActor in self?.refresh(accountIds: id.map { [$0] }) }
        }
        center.addObserver(forName: NSApplication.didBecomeActiveNotification, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.refresh() }
        }
        refresh()
    }

    /// Re-reads the given accounts (all when nil).
    func refresh(accountIds: [Int64]? = nil) {
        guard let model = AppModel.shared else { return }
        dirty.formUnion(accountIds ?? model.accounts.map(\.id))
        guard !refreshing else { return }
        refreshing = true
        let core = model.core
        Task {
            // Loop until no event arrived during a read, so none is lost.
            while !dirty.isEmpty {
                let ids = dirty
                dirty = []
                let result = await Task.detached { () -> [Int64: ([OutboxEntry], [DraftSummary])] in
                    var out: [Int64: ([OutboxEntry], [DraftSummary])] = [:]
                    for id in ids { out[id] = ((try? core.outbox(accountId: id)) ?? [], (try? core.listDrafts(accountId: id)) ?? []) }
                    return out
                }.value
                var changed = false
                let known = Set(AppModel.shared?.accounts.map(\.id) ?? [])
                for (id, lists) in result {
                    let newEntries = entries.filter { $0.accountId != id } + lists.0
                    let newDrafts = drafts.filter { $0.accountId != id } + lists.1
                    if newEntries != entries || newDrafts != drafts { entries = newEntries; drafts = newDrafts; changed = true }
                }
                // Forget accounts that no longer exist.
                if !known.isEmpty {
                    let keptEntries = entries.filter { known.contains($0.accountId) }
                    let keptDrafts = drafts.filter { known.contains($0.accountId) }
                    if keptEntries != entries || keptDrafts != drafts { entries = keptEntries; drafts = keptDrafts; changed = true }
                }
                if changed { NotificationCenter.default.post(name: .xmOutboxChanged, object: self) }
            }
            refreshing = false
        }
    }

    func retry(accountId: Int64) async throws {
        let core = AppModel.shared.core
        try await Task.detached { try core.retryOutbox(accountId: accountId) }.value
        refresh()
    }

    /// Withdraws a queued message. False once sending has started.
    func cancel(outboxId: Int64) async -> Bool {
        let core = AppModel.shared.core
        let ok = (try? await Task.detached { try core.cancelSend(outboxId: outboxId) }.value) ?? false
        refresh()
        return ok
    }

    func discard(draftId: Int64) async throws {
        let core = AppModel.shared.core
        try await Task.detached { try core.discardDraft(draftId: draftId) }.value
        refresh()
    }

    /// Pins the SMTP certificate the user approved, then retries.
    func pinAndRetry(accountId: Int64, fingerprint: String) async throws {
        let core = AppModel.shared.core
        _ = try await core.pinSmtpCertificate(accountId: accountId, sha256Hex: fingerprint)
        try await retry(accountId: accountId)
        AppModel.shared.reloadAccounts()
    }
}
