// The account editing model shared by the setup wizard and Preferences:
// defaults, validation, and conversion to the core's `AccountConfig`.
import Foundation

enum RetentionMode: String, CaseIterable, Identifiable {
    case afterDays = "Delete from server after a number of days"
    case immediately = "Delete from server right after download"
    case never = "Leave on the server"
    var id: String { rawValue }
}

struct FormError: Error, Equatable { let message: String }

final class AccountForm: ObservableObject {
    @Published var kind: AccountKind = .imap
    @Published var email = ""
    @Published var displayName = ""
    /// The account's label (0.2), separate from the From name.
    @Published var accountName = ""

    @Published var host = ""
    @Published var portText = "993"
    /// Defaults to implicit TLS; STARTTLS only when the user picks it.
    @Published var security: ConnectionSecurity = .implicitTls
    @Published var username = ""
    @Published var usernameEdited = false

    @Published var smtpEnabled = false
    @Published var smtpHost = ""
    @Published var smtpPortText = "465"
    @Published var smtpSecurity: ConnectionSecurity = .implicitTls
    @Published var smtpUsername = ""

    @Published var retentionMode: RetentionMode = .afterDays
    @Published var retentionDays = 14

    /// Approved certificate pins; carried through edits, never typed in.
    @Published var pinned: String?
    @Published var smtpPinned: String?

    init() {}

    init(from info: AccountInfo) {
        let c = info.config
        kind = c.kind
        email = c.email
        displayName = c.displayName ?? ""
        accountName = c.accountName ?? ""
        host = c.incoming.host
        portText = String(c.incoming.port)
        security = c.incoming.security
        username = c.incoming.username
        usernameEdited = true
        pinned = c.incoming.pinnedCertSha256
        if let smtp = c.smtp {
            smtpEnabled = true
            smtpHost = smtp.host
            smtpPortText = String(smtp.port)
            smtpSecurity = smtp.security
            smtpUsername = smtp.username
            smtpPinned = smtp.pinnedCertSha256
        }
        switch c.pop3Retention {
        case .deleteImmediately: retentionMode = .immediately
        case .deleteAfterDays(let d): retentionMode = .afterDays; retentionDays = Int(d)
        case .never: retentionMode = .never
        }
    }

    static func defaultPort(kind: AccountKind, security: ConnectionSecurity) -> UInt16 {
        switch (kind, security) {
        case (.imap, .implicitTls): return 993
        case (.imap, .startTls): return 143
        case (.pop3, .implicitTls): return 995
        case (.pop3, .startTls): return 110
        }
    }

    static func defaultSmtpPort(security: ConnectionSecurity) -> UInt16 {
        security == .implicitTls ? 465 : 587
    }

    /// Switches the security mode, moving the port only if it still holds the
    /// default for the previous mode (never overwrites a custom port).
    func choose(security new: ConnectionSecurity) {
        if portText == String(Self.defaultPort(kind: kind, security: security)) {
            portText = String(Self.defaultPort(kind: kind, security: new))
        }
        security = new
    }

    func chooseSmtp(security new: ConnectionSecurity) {
        if smtpPortText == String(Self.defaultSmtpPort(security: smtpSecurity)) {
            smtpPortText = String(Self.defaultSmtpPort(security: new))
        }
        smtpSecurity = new
    }

    func choose(kind new: AccountKind) {
        if portText == String(Self.defaultPort(kind: kind, security: security)) {
            portText = String(Self.defaultPort(kind: new, security: security))
        }
        kind = new
    }

    func emailChanged() {
        if !usernameEdited { username = email }
    }

    private static func clean(_ s: String) -> String { s.trimmingCharacters(in: .whitespaces) }

    private static func validHost(_ h: String) -> Bool {
        !h.isEmpty && h.count <= 253
            && h.unicodeScalars.allSatisfy { !CharacterSet.whitespacesAndNewlines.contains($0) && !CharacterSet.controlCharacters.contains($0) }
    }

    private static func port(_ s: String) -> UInt16? {
        guard let p = UInt16(clean(s)), p > 0 else { return nil }
        return p
    }

    var emailProblem: String? {
        let e = Self.clean(email)
        guard let at = e.firstIndex(of: "@"), at != e.startIndex, e.index(after: at) != e.endIndex,
            !e.contains(" "), e.filter({ $0 == "@" }).count == 1
        else { return "Enter a valid email address." }
        return nil
    }

    var incomingProblem: String? {
        if !Self.validHost(Self.clean(host)) { return "Enter the server name." }
        if Self.port(portText) == nil { return "The port must be a number from 1 to 65535." }
        if Self.clean(username).isEmpty { return "Enter the user name." }
        return nil
    }

    var smtpProblem: String? {
        guard smtpEnabled else { return nil }
        if !Self.validHost(Self.clean(smtpHost)) { return "Enter the outgoing server name." }
        if Self.port(smtpPortText) == nil { return "The outgoing port must be a number from 1 to 65535." }
        return nil
    }

    func config() throws -> AccountConfig {
        if let p = emailProblem ?? incomingProblem ?? smtpProblem { throw FormError(message: p) }
        let incoming = ServerSettings(
            host: Self.clean(host), port: Self.port(portText) ?? 0, security: security,
            username: Self.clean(username), pinnedCertSha256: pinned)
        var smtp: ServerSettings?
        if smtpEnabled {
            let user = Self.clean(smtpUsername)
            smtp = ServerSettings(
                host: Self.clean(smtpHost), port: Self.port(smtpPortText) ?? 0, security: smtpSecurity,
                username: user.isEmpty ? Self.clean(username) : user, pinnedCertSha256: smtpPinned)
        }
        let retention: Pop3Retention
        switch retentionMode {
        case .immediately: retention = .deleteImmediately
        case .never: retention = .never
        case .afterDays: retention = .deleteAfterDays(days: UInt32(max(1, min(retentionDays, 3650))))
        }
        let name = Self.clean(displayName)
        let label = Self.clean(accountName)
        return AccountConfig(
            kind: kind, email: Self.clean(email), displayName: name.isEmpty ? nil : name,
            accountName: label.isEmpty ? nil : label,
            incoming: incoming, smtp: smtp, pop3Retention: retention,
            syncIntervalSecs: 120, imapPush: kind == .imap)
    }
}
