// Whether a saved attachment could run code when opened (plan 9.3: warn
// before saving executable or script types; F-007). Pure, so it is checked
// headlessly. Both the file name and the sender-supplied content type are
// considered, and either one being risky is enough: a hostile sender
// controls both.
import Foundation
import UniformTypeIdentifiers

enum AttachmentRisk {
    /// Extensions that run, install, mount, or open something else, even when
    /// the system has no type for them.
    static let riskyExtensions: Set<String> = [
        "app", "command", "tool", "pkg", "mpkg", "dmg", "iso", "scpt", "scptd", "applescript",
        "jar", "terminal", "workflow", "action", "sh", "bash", "zsh", "csh", "ksh", "fish",
        "py", "rb", "pl", "php", "js", "jse", "mjs", "vbs", "vbe", "wsf", "ps1", "psm1",
        "bat", "cmd", "com", "exe", "msi", "scr", "cpl", "lnk", "url", "webloc", "inetloc",
        "fileloc", "dylib", "so", "kext", "plugin", "prefpane", "saver", "osax", "mobileconfig",
    ]

    static let riskyContentTypes: [String] = [
        "application/x-sh", "application/x-csh", "application/x-shellscript", "text/x-shellscript",
        "application/x-executable", "application/x-mach-binary", "application/x-msdownload",
        "application/x-msdos-program", "application/vnd.microsoft.portable-executable",
        "application/x-apple-diskimage", "application/java-archive", "application/x-python",
        "text/x-python", "application/x-perl", "text/x-perl", "application/x-ruby",
        "application/javascript", "text/javascript", "application/x-applescript",
        "application/x-ms-shortcut", "application/x-apple-aspen-config",
    ]

    static let riskyTypes: [UTType] = [
        .executable, .script, .shellScript, .applicationBundle, .application, .package, .diskImage,
        .unixExecutable, .bundle, .pluginBundle, .systemPreferencesPane,
    ]

    /// Every extension of the name, so `invoice.pdf.app` and `x.tar.sh` both
    /// count by their last component, and a trailing dot or space is ignored.
    static func isRisky(filename: String, contentType: String?) -> Bool {
        let trimmed = filename.trimmingCharacters(in: CharacterSet(charactersIn: ". ").union(.whitespacesAndNewlines))
        let ext = (trimmed as NSString).pathExtension.lowercased()
        if !ext.isEmpty {
            if riskyExtensions.contains(ext) { return true }
            if let type = UTType(filenameExtension: ext), riskyTypes.contains(where: { type.conforms(to: $0) }) { return true }
        }
        if let ct = contentType?.lowercased().split(separator: ";").first.map({ $0.trimmingCharacters(in: .whitespaces) }) {
            if riskyContentTypes.contains(ct) { return true }
            if let type = UTType(mimeType: ct), riskyTypes.contains(where: { type.conforms(to: $0) }) { return true }
        }
        return false
    }
}
