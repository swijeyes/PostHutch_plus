// Preferences: signature editor, send-undo delay, and Pine-purist mode.
// Values live in the core (`signature`, `sendUndoDelay`, `pinePuristMode`);
// this view only edits them.
import SwiftUI

struct ComposingPreferencesView: View {
    @EnvironmentObject private var app: AppModel
    @State private var accountId: Int64?
    @State private var signature = ""
    @State private var savedSignature = ""
    @State private var delay: Double = 5
    @State private var message: String?
    @State private var error: String?

    private var policy: CorePolicy { app.policy }
    private var signatureBytes: Int { signature.utf8.count }
    private var tooLong: Bool { signatureBytes > Int(policy.maxSignatureBytes) }

    var body: some View {
        Form {
            Section("Signature") {
                if app.accounts.isEmpty {
                    Text("Add an account to set a signature.").foregroundStyle(.secondary)
                } else {
                    Picker("Account", selection: $accountId) {
                        ForEach(app.accounts, id: \.id) { Text($0.config.label).tag(Optional($0.id)) }
                    }
                    TextEditor(text: $signature)
                        .font(.system(.body, design: .monospaced))
                        .frame(height: 110)
                        .overlay(RoundedRectangle(cornerRadius: 4).stroke(.separator))
                        .accessibilityLabel(String(localized: "Signature"))
                    HStack {
                        Text("\(signatureBytes) of \(policy.maxSignatureBytes) bytes")
                            .font(.caption).foregroundStyle(tooLong ? .red : .secondary)
                        Spacer()
                        if let message { Text(message).font(.caption).foregroundStyle(.secondary) }
                        Button("Save Signature") { saveSignature() }.disabled(tooLong || signature == savedSignature)
                    }
                    Text("The signature is added to new messages, replies, and forwards of this account.")
                        .font(.caption).foregroundStyle(.secondary)
                }
            }
            Section("Sending") {
                VStack(alignment: .leading) {
                    HStack {
                        Text("Undo send")
                        Text("0").font(.caption).foregroundStyle(.secondary)
                        Slider(value: $delay, in: 0...Double(policy.sendUndoMaxSecs), step: 1) { editing in
                            if !editing { commitDelay() }
                        }
                        Text("\(policy.sendUndoMaxSecs) s").font(.caption).foregroundStyle(.secondary)
                    }
                    .accessibilityValue(delayText)
                    Text(delayText).font(.caption).foregroundStyle(.secondary)
                }
            }
            if let error { Text(error).foregroundStyle(.red) }
        }
        .formStyle(.grouped)
        .onAppear {
            delay = Double(app.core.sendUndoDelay())
            if accountId == nil { accountId = app.accounts.first?.id }
            loadSignature()
        }
        .onChange(of: accountId) { _ in loadSignature() }
    }

    private var delayText: String {
        let n = Int(delay)
        return n == 0 ? "Messages are sent immediately; there is no time to undo." : "Messages wait \(n) second\(n == 1 ? "" : "s") before sending, so you can cancel."
    }

    private func loadSignature() {
        message = nil
        guard let id = accountId else { return }
        let text = (try? app.core.signature(accountId: id)) ?? nil
        signature = text ?? ""
        savedSignature = signature
    }

    private func saveSignature() {
        guard let id = accountId else { return }
        error = nil
        let trimmed = signature.trimmingCharacters(in: .whitespacesAndNewlines)
        do {
            try app.core.setSignature(accountId: id, signature: trimmed.isEmpty ? nil : signature)
            savedSignature = signature
            message = "Saved"
        } catch {
            self.error = Describe.error(error)
        }
    }

    private func commitDelay() {
        error = nil
        do { try app.core.setSendUndoDelay(seconds: UInt32(delay)) } catch { self.error = Describe.error(error) }
    }
}

struct KeysPreferencesView: View {
    @EnvironmentObject private var app: AppModel
    @State private var purist = false
    @State private var error: String?

    var body: some View {
        Form {
            Section("Message list keys") {
                Toggle("Pine-purist mode", isOn: Binding(
                    get: { purist },
                    set: { on in
                        do { try app.core.setPinePuristMode(on: on); purist = on; error = nil } catch { self.error = Describe.error(error) }
                    }))
                Text("Off (default): d moves messages to Trash and x does nothing special. On: d only marks messages as deleted and x permanently removes them, as in Pine. Removing messages is always confirmed.")
                    .font(.caption).foregroundStyle(.secondary)
                Text("Press ? in the message list to see every key. Keys can be changed in keymap.toml.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if let error { Text(error).foregroundStyle(.red) }
        }
        .formStyle(.grouped)
        .onAppear { purist = app.core.pinePuristMode() }
    }
}
