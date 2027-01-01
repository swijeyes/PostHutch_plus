// Preferences: the Accounts tab. Add (through the wizard), edit, set password,
// review/pin certificate, remove.
import AppKit
import SwiftUI

struct AccountsPreferencesView: View {
    @EnvironmentObject private var app: AppModel
    @State private var selection: Int64?
    @State private var showWizard = false

    var body: some View {
        HStack(spacing: 0) {
            VStack(spacing: 0) {
                List(app.accounts, id: \.id, selection: $selection) { account in
                    VStack(alignment: .leading) {
                        Text(account.config.label).lineLimit(1)
                        Text(account.config.label == account.config.email ? (account.config.kind == .imap ? "IMAP" : "POP3") : "\(account.config.email) · \(account.config.kind == .imap ? "IMAP" : "POP3")")
                            .font(.caption).foregroundStyle(.secondary).lineLimit(1)
                    }
                    .tag(account.id)
                }
                .themedScrollers()
                Divider()
                HStack {
                    Button { showWizard = true } label: { Image(systemName: "plus") }.help("Add an account")
                        .accessibilityLabel(String(localized: "Add an account"))
                    Spacer()
                }
                .padding(6)
            }
            .frame(width: 190)
            Divider()
            Group {
                if let id = selection, let account = app.account(id) {
                    AccountEditorView(account: account, onRemoved: { selection = nil }).id(account.id)
                } else {
                    Text(app.accounts.isEmpty ? "No accounts yet. Click + to add one." : "Select an account.")
                        .foregroundStyle(.secondary).frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
        .frame(width: 720, height: 560)
        .sheet(isPresented: $showWizard) {
            SetupWizardView(onDone: { showWizard = false }).environmentObject(app)
        }
        .onAppear { if selection == nil { selection = app.accounts.first?.id } }
    }
}

struct AccountEditorView: View {
    let account: AccountInfo
    let onRemoved: () -> Void
    @EnvironmentObject private var app: AppModel
    @StateObject private var form = AccountForm()
    @State private var loaded = false
    @State private var password = ""
    @State private var error: String?
    @State private var saved = false
    @State private var confirmRemove = false

    private var status: SyncStatus? { app.statuses[account.id] }

    var body: some View {
        Form {
            Section("Account") {
                LabeledContent("Type", value: form.kind == .imap ? "IMAP" : "POP3")
                TextField("Email address", text: $form.email)
                TextField("Account name", text: $form.accountName, prompt: Text("Shown in the mailbox list"))
                TextField("Your name (shown in From)", text: $form.displayName, prompt: Text("Name recipients see"))
            }
            Section("Incoming") {
                IncomingServerFields(form: form)
                RetentionFields(form: form)
            }
            Section("Outgoing") { OutgoingServerFields(form: form) }
            Section("Special Folders") { SpecialFoldersSection(accountId: account.id) }
            Section("Password") {
                SecureField("New password", text: $password, prompt: Text("Leave empty to keep the current one"))
            }
            Section("Certificate") {
                if let pin = form.pinned {
                    Text("Pinned SHA-256").font(.caption).foregroundStyle(.secondary)
                    Text(Describe.fingerprint(pin)).font(.system(size: 11, design: .monospaced)).textSelection(.enabled)
                    Button("Remove Pin") { form.pinned = nil; Task { await save() } }
                } else {
                    Text("Using your Mac's trusted certificate roots.").font(.caption).foregroundStyle(.secondary)
                }
                if let cert = Describe.certificate(status?.failure) {
                    Button(cert.isChange ? "Review Changed Certificate..." : "Review Certificate...") {
                        if let status { Task { await CertificatePrompt.review(account: account, status: status, window: NSApp.keyWindow) } }
                    }
                }
            }
            Section("Status") {
                Text(Describe.syncLine([status].compactMap { $0 }, hasAccounts: true))
                Button("Sync Now") { app.syncNow(account.id) }
            }
            if let error { Text(error).foregroundStyle(.red) }
            HStack {
                Button("Remove Account...", role: .destructive) { confirmRemove = true }
                Spacer()
                if saved { Text("Saved").foregroundStyle(.secondary) }
                Button("Save") { Task { await save() } }.keyboardShortcut(.defaultAction)
            }
        }
        .formStyle(.grouped)
        .onAppear {
            guard !loaded else { return }
            loaded = true
            let fresh = AccountForm(from: account)
            form.kind = fresh.kind; form.email = fresh.email; form.displayName = fresh.displayName; form.accountName = fresh.accountName
            form.host = fresh.host; form.portText = fresh.portText; form.security = fresh.security
            form.username = fresh.username; form.usernameEdited = true; form.pinned = fresh.pinned
            form.smtpEnabled = fresh.smtpEnabled; form.smtpHost = fresh.smtpHost; form.smtpPortText = fresh.smtpPortText
            form.smtpSecurity = fresh.smtpSecurity; form.smtpUsername = fresh.smtpUsername; form.smtpPinned = fresh.smtpPinned
            form.retentionMode = fresh.retentionMode; form.retentionDays = fresh.retentionDays
        }
        .confirmationDialog("Remove \(account.config.email)?", isPresented: $confirmRemove) {
            Button("Remove Account and Local Mail", role: .destructive) {
                Task {
                    do { try await app.removeAccount(account.id); onRemoved() } catch { self.error = Describe.error(error) }
                }
            }
        } message: {
            Text("This deletes the downloaded mail and the stored password on this Mac. Mail on the server is not touched.")
        }
    }

    private func save() async {
        error = nil
        saved = false
        do {
            let config = try form.config()
            try await app.updateAccount(account.id, config: config, password: password)
            password = ""
            saved = true
            app.syncNow(account.id)
        } catch let e as FormError {
            error = e.message
        } catch {
            self.error = Describe.error(error)
        }
    }
}
