// Form fields shared by the setup wizard and the Preferences editor.
import SwiftUI

struct SecurityPicker: View {
    let title: String
    let selection: ConnectionSecurity
    let onChange: (ConnectionSecurity) -> Void

    var body: some View {
        Picker(title, selection: Binding(get: { selection }, set: onChange)) {
            Text("TLS (recommended)").tag(ConnectionSecurity.implicitTls)
            Text("STARTTLS (upgrade after connecting)").tag(ConnectionSecurity.startTls)
        }
        .pickerStyle(.radioGroup)
    }
}

struct IncomingServerFields: View {
    @ObservedObject var form: AccountForm

    var body: some View {
        TextField("Server", text: $form.host, prompt: Text(form.kind == .imap ? "imap.example.com" : "pop.example.com"))
            .textContentType(.none)
        TextField("Port", text: $form.portText).frame(maxWidth: 140)
        SecurityPicker(title: "Security", selection: form.security) { form.choose(security: $0) }
        Text("TLS encrypts from the first byte. Choose STARTTLS only if your provider requires it; the connection is refused if the server will not upgrade. Posthutch+ never falls back to an unencrypted connection.")
            .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
        TextField("User name", text: Binding(get: { form.username }, set: { form.username = $0; form.usernameEdited = true }))
    }
}

struct OutgoingServerFields: View {
    @ObservedObject var form: AccountForm

    var body: some View {
        Toggle("Set up the outgoing (SMTP) server", isOn: $form.smtpEnabled)
        if form.smtpEnabled {
            TextField("SMTP server", text: $form.smtpHost, prompt: Text("smtp.example.com"))
            TextField("Port", text: $form.smtpPortText).frame(maxWidth: 140)
            SecurityPicker(title: "Security", selection: form.smtpSecurity) { form.chooseSmtp(security: $0) }
            TextField("User name", text: $form.smtpUsername, prompt: Text("Same as incoming"))
        }
    }
}

struct RetentionFields: View {
    @ObservedObject var form: AccountForm

    var body: some View {
        if form.kind == .pop3 {
            Picker("Server copies", selection: $form.retentionMode) {
                ForEach(RetentionMode.allCases) { Text($0.rawValue).tag($0) }
            }
            if form.retentionMode == .afterDays {
                Stepper("Delete after \(form.retentionDays) days", value: $form.retentionDays, in: 1...365)
            }
        }
    }
}
