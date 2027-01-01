// The explicit fingerprint prompt (plan 9.1). A certificate is pinned only
// after the user reads the SHA-256 and approves; Cancel is the default.
import AppKit

@MainActor
enum CertificatePrompt {
    /// Shows the fingerprint and returns true only if the user chose to trust it.
    static func ask(host: String, fingerprint: String, isChange: Bool, window: NSWindow?) async -> Bool {
        let alert = NSAlert()
        alert.alertStyle = .critical
        if isChange {
            alert.messageText = String(localized: "The certificate for \(host) has changed")
            alert.informativeText = String(localized: "This can mean the server was reconfigured, or that someone is intercepting the connection. Only continue if the server's administrator confirms this new SHA-256 fingerprint.")
        } else {
            alert.messageText = String(localized: "\(host) presented a certificate your Mac does not trust")
            alert.informativeText = String(localized: "Compare this SHA-256 fingerprint with the one your mail provider or administrator published. Only trust it if it matches exactly.")
        }
        let field = NSTextField(wrappingLabelWithString: Describe.fingerprint(fingerprint))
        field.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        field.isSelectable = true
        field.frame = NSRect(x: 0, y: 0, width: 380, height: 52)
        alert.accessoryView = field
        alert.addButton(withTitle: String(localized: "Do Not Trust"))
        alert.addButton(withTitle: isChange ? String(localized: "Replace Pinned Certificate") : String(localized: "Trust This Certificate"))
        alert.buttons[1].hasDestructiveAction = true
        let response: NSApplication.ModalResponse
        if let window { response = await alert.beginSheetModal(for: window) } else { response = alert.runModal() }
        return response == .alertSecondButtonReturn
    }

    /// Runs the prompt for an account's current failure and pins on approval.
    static func review(account: AccountInfo, status: SyncStatus, window: NSWindow?) async {
        guard let cert = Describe.certificate(status.failure) else { return }
        guard await ask(host: account.config.incoming.host, fingerprint: cert.fingerprint, isChange: cert.isChange, window: window) else { return }
        do {
            try await AppModel.shared.pin(accountId: account.id, fingerprint: cert.fingerprint)
        } catch {
            AppModel.shared.show(error: Describe.error(error), window: window)
        }
    }
}
