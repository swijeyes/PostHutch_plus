// How an account is named wherever it is labelled (sidebar, Settings, the
// drawer, notifications, search results): the account name when there is one,
// else the email address. The From name (`displayName`) is a different thing
// and is never used as a label (ADR-0075).
import Foundation

extension AccountConfig {
    var label: String {
        if let name = accountName?.trimmingCharacters(in: .whitespaces), !name.isEmpty { return name }
        return email
    }
}
