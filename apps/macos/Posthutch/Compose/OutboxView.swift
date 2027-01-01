// Outbox and drafts sheet: failures with a Retry button, the untrusted SMTP
// certificate prompt (the certificate is pinned only after the user approves
// the fingerprint), cancelling a queued message, and reopening or discarding
// drafts.
import AppKit
import SwiftUI

struct OutboxView: View {
    let onDone: () -> Void
    @State private var entries: [OutboxEntry] = []
    @State private var drafts: [DraftSummary] = []
    @State private var error: String?
    @State private var discarding: DraftSummary?

    private var model: AppModel { AppModel.shared }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Outbox and Drafts").font(.title3.bold())
            List {
                Section("Outbox") {
                    if entries.isEmpty { Text("Nothing is waiting to be sent.").foregroundStyle(.secondary) }
                    ForEach(entries, id: \.id) { entry in outboxRow(entry) }
                }
                Section("Drafts") {
                    if drafts.isEmpty { Text("No saved drafts.").foregroundStyle(.secondary) }
                    ForEach(drafts, id: \.draftId) { draft in draftRow(draft) }
                }
            }
            .themedScrollers()
            if let error { Text(error).foregroundStyle(.red).font(.caption) }
            HStack { Spacer(); Button("Done", action: onDone).keyboardShortcut(.cancelAction) }
        }
        .padding(16)
        .frame(width: 600, height: 460)
        .onAppear(perform: reload)
        .onReceive(NotificationCenter.default.publisher(for: .xmOutboxChanged)) { _ in reload() }
        .confirmationDialog("Discard this draft?", isPresented: Binding(get: { discarding != nil }, set: { if !$0 { discarding = nil } })) {
            Button("Discard Draft", role: .destructive) {
                if let d = discarding { Task { await run { try await model.outbox.discard(draftId: d.draftId) } } }
            }
        } message: { Text("The draft is deleted from this Mac and from the server's Drafts folder.") }
    }

    private func reload() {
        entries = model.outbox.entries.filter { $0.state != .sent }
        drafts = model.outbox.drafts
        model.outbox.refresh()
    }

    private func outboxRow(_ e: OutboxEntry) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            HStack {
                Text(e.subject.isEmpty ? "(no subject)" : e.subject).bold().lineLimit(1)
                Spacer()
                Text("\(e.recipientCount) recipient\(e.recipientCount == 1 ? "" : "s")").font(.caption).foregroundStyle(.secondary)
            }
            Text(Describe.outbox(e)).font(.caption).foregroundStyle(e.state == .failed ? .red : .secondary)
            HStack {
                if Describe.certificate(e.failure) != nil {
                    Button(Describe.certificate(e.failure)?.isChange == true ? "Review Changed Certificate..." : "Review Certificate...") {
                        Task { await reviewCertificate(e) }
                    }
                }
                if e.state == .queued, e.failure != nil {
                    Button("Retry Now") { Task { await run { try await model.outbox.retry(accountId: e.accountId) } } }
                }
                if e.state == .queued {
                    Button("Cancel Send") {
                        Task {
                            if await !model.outbox.cancel(outboxId: e.id) { error = "Too late to cancel: sending has started." }
                        }
                    }
                }
            }
            .controlSize(.small)
        }
        .padding(.vertical, 2)
    }

    private func draftRow(_ d: DraftSummary) -> some View {
        HStack {
            VStack(alignment: .leading) {
                Text(d.subject.isEmpty ? "(no subject)" : d.subject).lineLimit(1)
                Text(d.recipients.isEmpty ? "No recipients" : d.recipients).font(.caption).foregroundStyle(.secondary).lineLimit(1)
            }
            Spacer()
            Button("Edit") { onDone(); ComposeCoordinator.shared.openDraft(id: d.draftId, window: nil) }
            Button("Discard...", role: .destructive) { discarding = d }
        }
        .controlSize(.small)
    }

    private func run(_ work: () async throws -> Void) async {
        error = nil
        do { try await work() } catch { self.error = Describe.error(error) }
    }

    private func reviewCertificate(_ e: OutboxEntry) async {
        guard let cert = Describe.certificate(e.failure), let account = model.account(e.accountId) else { return }
        let host = account.config.smtp?.host ?? account.config.incoming.host
        guard await CertificatePrompt.ask(host: host, fingerprint: cert.fingerprint, isChange: cert.isChange, window: nil) else { return }
        await run { try await model.outbox.pinAndRetry(accountId: e.accountId, fingerprint: cert.fingerprint) }
    }
}
