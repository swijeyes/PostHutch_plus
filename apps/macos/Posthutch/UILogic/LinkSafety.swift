// What to warn about before opening a link from a message (F-023, plan 9.3
// "show the real destination; warn on look-alikes"). Pure, so it is checked
// headlessly. The URL comes from hostile mail: the UI always shows the real
// destination, and these warnings explain why it might not be what it seems.
import Foundation

enum LinkWarning: Equatable {
    /// The host is written in punycode (`xn--`): it may imitate another name.
    case punycodeHost(String)
    /// The host mixes scripts (e.g. Latin with Cyrillic or Greek letters).
    case mixedScriptHost(String)
    /// The host is a bare IP address.
    case ipAddressHost(String)
    /// `https://bank.example@evil.example/` — the part before `@` is not the site.
    case credentialsInURL
    /// Unencrypted web link.
    case insecureHTTP
}

enum LinkSafety {
    /// The warnings for `url`, most serious first. Empty for an ordinary
    /// `https` link to a plain-ASCII or single-script host.
    static func warnings(for url: URL) -> [LinkWarning] {
        var out: [LinkWarning] = []
        if url.user != nil || url.password != nil { out.append(.credentialsInURL) }
        if let host = url.host?.lowercased(), !host.isEmpty {
            if host.split(separator: ".").contains(where: { $0.hasPrefix("xn--") }) {
                out.append(.punycodeHost(host))
            } else if isMixedScript(host) {
                out.append(.mixedScriptHost(host))
            }
            if isIPAddress(host) { out.append(.ipAddressHost(host)) }
        }
        if url.scheme?.lowercased() == "http" { out.append(.insecureHTTP) }
        return out
    }

    /// The destination as shown to the user: scheme, host, and path, with
    /// any userinfo dropped from view but reported by `warnings`.
    static func displayDestination(_ url: URL) -> String {
        guard var c = URLComponents(url: url, resolvingAgainstBaseURL: false) else { return url.absoluteString }
        c.user = nil
        c.password = nil
        let s = c.string ?? url.absoluteString
        return s.count > 300 ? String(s.prefix(300)) + "…" : s
    }

    enum Script: Hashable { case latin, cyrillic, greek, armenian, other }

    static func script(of scalar: Unicode.Scalar) -> Script? {
        switch scalar.value {
        case 0x30...0x39, 0x2D, 0x2E: return nil // digits, '-', '.' belong to every script
        case 0x41...0x5A, 0x61...0x7A, 0xC0...0x24F, 0x1E00...0x1EFF: return .latin
        case 0x370...0x3FF, 0x1F00...0x1FFF: return .greek
        case 0x400...0x52F, 0x2DE0...0x2DFF, 0xA640...0xA69F: return .cyrillic
        case 0x530...0x58F: return .armenian
        default: return .other
        }
    }

    /// More than one letter script within any single label of the host.
    static func isMixedScript(_ host: String) -> Bool {
        host.split(separator: ".").contains { label in
            Set(label.unicodeScalars.compactMap(script(of:))).count > 1
        }
    }

    static func isIPAddress(_ host: String) -> Bool {
        let h = host.trimmingCharacters(in: CharacterSet(charactersIn: "[]"))
        if h.contains(":") { return true } // IPv6 literal
        if !h.isEmpty && h.allSatisfy(\.isNumber) { return true } // 2130706433 = 127.0.0.1
        let parts = h.split(separator: ".", omittingEmptySubsequences: false)
        return parts.count == 4 && parts.allSatisfy { p in
            !p.isEmpty && p.count <= 3 && p.allSatisfy(\.isNumber) && (Int(p) ?? 256) <= 255
        }
    }
}
