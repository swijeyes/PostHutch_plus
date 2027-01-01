// First-run (and "Add Account") wizard, shown as a sheet. Defaults to implicit
// TLS; STARTTLS is an explicit choice; nothing is guessed from the address.
import AppKit
import Combine
import SwiftUI

@MainActor
private final class WizardModel: ObservableObject {
    enum Phase: Equatable { case editing, connecting, connected, failed(String) }
    @Published var step = 0
    @Published var phase: Phase = .editing
    @Published var message: String?
    @Published var password = ""
    let form = AccountForm()
    private(set) var createdId: Int64?
    private var formChanges: AnyCancellable?
    private var awaitingTrust = false
    /// `SyncStatus.attempt` before the sync this wizard asked for; only a higher attempt is its outcome.
    private var baselineAttempt: UInt64 = 0

    init() {
        // Re-render the wizard when any form field changes.
        formChanges = form.objectWillChange.sink { [weak self] _ in self?.objectWillChange.send() }
    }

    var stepProblem: String? {
        switch step {
        case 0: return form.emailProblem
        case 1: return form.incomingProblem ?? form.smtpProblem
        default: return nil
        }
    }

    func connect() async {
        message = nil
        do {
            let config = try form.config()
            let app = AppModel.shared!
            if let id = createdId {
                try await app.updateAccount(id, config: config, password: password)
                baselineAttempt = app.core.syncStatus(accountId: id).attempt
                app.syncNow(id)
            } else {
                baselineAttempt = 0  // a new account has never synced
                createdId = try await app.addAccount(config, password: password).id
            }
            phase = .connecting
            // The outcome may already have arrived while the account was being saved.
            if let id = createdId { await handle(app.core.syncStatus(accountId: id)) }
        } catch let error as FormError {
            phase = .failed(error.message)
        } catch {
            phase = .failed(Describe.error(error))
        }
    }

    func handle(_ status: SyncStatus) async {
        guard phase == .connecting, status.accountId == createdId else { return }
        switch SyncOutcome.decide(baseline: baselineAttempt, status: status) {
        case .pending:
            return
        case .succeeded:
            phase = .connected
        case .failed:
            if let cert = Describe.certificate(status.failure) {
                guard !awaitingTrust else { return }
                awaitingTrust = true
                defer { awaitingTrust = false }
                let approved = await CertificatePrompt.ask(
                    host: form.host, fingerprint: cert.fingerprint, isChange: cert.isChange, window: NSApp.keyWindow)
                if approved, let id = createdId {
                    // The pin starts a new sync; this failure must not be handled twice.
                    baselineAttempt = status.attempt
                    do { try await AppModel.shared.pin(accountId: id, fingerprint: cert.fingerprint) } catch {
                        phase = .failed(Describe.error(error))
                    }
                } else {
                    phase = .failed("The certificate was not trusted, so Posthutch+ did not connect.")
                }
            } else {
                phase = .failed(status.failure.map(Describe.failure) ?? "The connection failed.")
            }
        }
    }

    /// Abandoning a half-set-up account removes it again.
    func cancel() async {
        if let id = createdId, phase != .connected { try? await AppModel.shared.removeAccount(id) }
    }
}

struct SetupWizardView: View {
    let onDone: () -> Void
    @StateObject private var model = WizardModel()
    @EnvironmentObject private var app: AppModel

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(title).font(.title2.bold())
            Form {
                switch model.step {
                case 0: accountStep
                case 1: serversStep
                default: connectStep
                }
            }
            .formStyle(.grouped)
            if let problem = model.stepProblem, model.step < 2, shownProblem { Text(problem).foregroundStyle(.red).font(.callout) }
            HStack {
                Button("Cancel") { Task { await model.cancel(); onDone() } }.keyboardShortcut(.cancelAction)
                Spacer()
                if model.step > 0, model.phase != .connected {
                    Button("Back") { model.step -= 1; model.phase = .editing }.disabled(model.phase == .connecting)
                }
                primaryButton
            }
        }
        .padding(20)
        .frame(width: 520, height: 520)
        .onReceive(app.$statuses) { statuses in
            for status in statuses.values { Task { await model.handle(status) } }
        }
    }

    @State private var shownProblem = false

    private var title: String {
        switch model.step {
        case 0: return String(localized: "Add an account to \(AppModel.productName)")
        case 1: return String(localized: "Mail servers")
        default: return String(localized: "Connect")
        }
    }

    @ViewBuilder private var accountStep: some View {
        Picker("Account type", selection: Binding(get: { model.form.kind }, set: { model.form.choose(kind: $0) })) {
            Text("IMAP").tag(AccountKind.imap)
            Text("POP3").tag(AccountKind.pop3)
        }
        .pickerStyle(.segmented)
        TextField("Email address", text: Binding(get: { model.form.email }, set: { model.form.email = $0; model.form.emailChanged() }))
        TextField("Account name (optional)", text: Binding(get: { model.form.accountName }, set: { model.form.accountName = $0 }), prompt: Text("Shown in the mailbox list"))
        TextField("Your name (optional)", text: Binding(get: { model.form.displayName }, set: { model.form.displayName = $0 }))
        Text("Server settings are never guessed. You will enter them next, from your provider's instructions.")
            .font(.caption).foregroundStyle(.secondary)
    }

    @ViewBuilder private var serversStep: some View {
        Section("Incoming (\(model.form.kind == .imap ? "IMAP" : "POP3"))") {
            IncomingServerFields(form: model.form)
            RetentionFields(form: model.form)
        }
        Section("Outgoing") { OutgoingServerFields(form: model.form) }
    }

    @ViewBuilder private var connectStep: some View {
        switch model.phase {
        case .editing, .failed:
            SecureField("Password", text: $model.password)
            Text("The password is stored in your keychain and never leaves this Mac except to log in to your mail server.")
                .font(.caption).foregroundStyle(.secondary)
            if case .failed(let text) = model.phase { Text(text).foregroundStyle(.red) }
        case .connecting:
            HStack { ProgressView().controlSize(.small); Text(verbatim: String(localized: "Connecting to \(model.form.host)...")) }
        case .connected:
            Label("Connected. Your mail is syncing.", systemImage: "checkmark.circle.fill").foregroundStyle(.green)
        }
    }

    @ViewBuilder private var primaryButton: some View {
        switch (model.step, model.phase) {
        case (_, .connected):
            Button("Done") { onDone() }.keyboardShortcut(.defaultAction)
        case (2, .connecting):
            Button("Connect") {}.disabled(true)
        case (2, _):
            Button("Connect") { Task { await model.connect() } }.keyboardShortcut(.defaultAction)
        default:
            Button("Continue") {
                if model.stepProblem == nil { shownProblem = false; model.step += 1 } else { shownProblem = true }
            }.keyboardShortcut(.defaultAction)
        }
    }
}
