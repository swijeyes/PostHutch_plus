// Recipient fields: parsing "Name <a@b>, c@d" text into the core's
// `ComposeAddress` values, formatting them back, and finding the token being
// typed for address completion. Pure functions (no AppKit) so
// `scripts/swift/ui-logic-check` can test them headlessly.
//
// The core is the authority on what a valid address is (`send_message` rejects
// the rest). This layer only splits text and catches the obvious mistakes
// early so the user sees them next to the field they typed in.
import Foundation

enum Recipients {
    /// Most characters kept from one pasted name or address; the core caps
    /// them again.
    private static let maxPiece = 512

    // MARK: Parsing

    /// Splits on commas and semicolons that are outside quotes and `<...>`.
    static func split(_ text: String) -> [String] {
        var pieces: [String] = []
        var current = ""
        var inQuote = false
        var escaped = false
        var depth = 0
        for ch in text {
            if escaped { current.append(ch); escaped = false; continue }
            switch ch {
            case "\\" where inQuote:
                escaped = true; current.append(ch)
            case "\"":
                inQuote.toggle(); current.append(ch)
            case "<" where !inQuote:
                depth += 1; current.append(ch)
            case ">" where !inQuote:
                depth = max(0, depth - 1); current.append(ch)
            case ",", ";":
                if inQuote || depth > 0 { current.append(ch) } else { pieces.append(current); current = "" }
            default:
                current.append(ch)
            }
        }
        pieces.append(current)
        return pieces.map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }.filter { !$0.isEmpty }
    }

    /// Parses a field's text. Half-typed addresses are kept as typed (a saved
    /// draft may hold them); `incomplete` finds them before sending.
    static func parse(_ text: String) -> [ComposeAddress] {
        split(text).map(parsePiece)
    }

    private static func parsePiece(_ piece: String) -> ComposeAddress {
        let clean = stripControls(piece)
        if clean.hasSuffix(">"), let open = clean.lastIndex(of: "<") {
            let address = String(clean[clean.index(after: open)..<clean.index(before: clean.endIndex)])
                .trimmingCharacters(in: .whitespaces)
            let name = unquote(String(clean[clean.startIndex..<open]).trimmingCharacters(in: .whitespaces))
            return ComposeAddress(name: name.isEmpty ? nil : String(name.prefix(maxPiece)), address: String(address.prefix(maxPiece)))
        }
        return ComposeAddress(name: nil, address: String(clean.prefix(maxPiece)))
    }

    private static func unquote(_ s: String) -> String {
        guard s.count >= 2, s.hasPrefix("\""), s.hasSuffix("\"") else { return s }
        var out = ""
        var escaped = false
        for ch in s.dropFirst().dropLast() {
            if escaped { out.append(ch); escaped = false } else if ch == "\\" { escaped = true } else { out.append(ch) }
        }
        return out
    }

    /// Control characters (CR, LF, NUL, ...) never belong in a header value;
    /// a pasted one becomes a space instead of reaching the core.
    static func stripControls(_ s: String) -> String {
        String(s.unicodeScalars.map { $0.properties.generalCategory == .control ? " " : Character($0) })
    }

    // MARK: Formatting

    static func format(_ list: [ComposeAddress]) -> String { list.map(format).joined(separator: ", ") }

    static func format(_ a: ComposeAddress) -> String {
        guard let name = a.name, !name.isEmpty else { return a.address }
        let special = CharacterSet(charactersIn: ",;<>\"@()[]:\\")
        if name.rangeOfCharacter(from: special) != nil {
            let escaped = name.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"")
            return "\"\(escaped)\" <\(a.address)>"
        }
        return "\(name) <\(a.address)>"
    }

    // MARK: Checking

    /// `local@domain`: one `@`, both sides non-empty, no whitespace, controls,
    /// quotes, commas, or angle brackets, at most 254 characters.
    static func isComplete(_ address: String) -> Bool {
        guard address.utf8.count <= 254 else { return false }
        let parts = address.split(separator: "@", omittingEmptySubsequences: false)
        guard parts.count == 2, !parts[0].isEmpty, !parts[1].isEmpty else { return false }
        let banned = CharacterSet.whitespacesAndNewlines.union(.controlCharacters).union(CharacterSet(charactersIn: "<>\",;"))
        return address.rangeOfCharacter(from: banned) == nil && !parts[1].hasPrefix(".") && !parts[1].hasSuffix(".")
    }

    /// The addresses (as typed) that are not complete yet.
    static func incomplete(_ list: [ComposeAddress]) -> [String] {
        list.map(\.address).filter { !isComplete($0) }
    }

    // MARK: Completion

    /// The UTF-16 range of the recipient being typed: from just after the last
    /// separator before `caret` (skipping spaces) to the caret.
    static func activeTokenRange(in text: String, caret: Int) -> NSRange {
        let ns = text as NSString
        let end = min(max(0, caret), ns.length)
        var start = end
        var inQuote = false
        // Walk back to the separator, tracking quotes so "Doe, Jane" stays one token.
        var i = end
        var quotes = 0
        while i > 0 { if ns.character(at: i - 1) == 0x22 { quotes += 1 }; i -= 1 }
        inQuote = quotes % 2 == 1
        var j = end
        while j > 0 {
            let c = ns.character(at: j - 1)
            if c == 0x22 { inQuote.toggle() }
            if (c == 0x2C || c == 0x3B) && !inQuote { break }
            j -= 1
        }
        start = j
        while start < end, ns.character(at: start) == 0x20 { start += 1 }
        return NSRange(location: start, length: end - start)
    }
}
