// The agreed-mockup artwork (plan/ui mockup, 0.5 round 4): toolbar, preferences-tab and mailbox glyphs as SVG, rendered
// by AppKit as resolution-independent vector images. Colours are fixed (the same art is used in light and dark), as in the mockup.
// The artwork is our own; nothing is copied from any other app's icon set.
import AppKit

enum MockupArt {
    /// The SVG body (inside `<svg>`) and view box for a mockup symbol id ("t-get", "s-in", "env", ...).
    static let symbols: [String: (box: String, body: String)] = [
        "t-get": ("0 0 30 30", ##"<path d="M4 17h7l2 3h4l2-3h7v8H4z" fill="#5b7fb8" stroke="#2d4a78"/><path d="M15 3v12m-5-5 5 5 5-5" stroke="#2f8a3c" stroke-width="2.6" fill="none"/>"##),
        "t-cmp": ("0 0 30 30", ##"<rect x="3" y="7" width="22" height="16" rx="1.5" fill="#f4f7fb" stroke="#7a8aa3"/><path d="M3 8l11 8 11-8" fill="none" stroke="#7a8aa3"/><path d="M14 20 26 6l3 2.5-12 14-4 1.3z" fill="#e2a43a" stroke="#7a5512"/>"##),
        "t-rep": ("0 0 30 30", ##"<path d="M13 6 3 14l10 8v-5c7 0 11 2 14 7-1-8-6-13-14-13z" fill="#4e86da" stroke="#234f94"/>"##),
        "t-rpa": ("0 0 30 30", ##"<path d="M10 7 2 14l8 7" fill="none" stroke="#234f94" stroke-width="2"/><path d="M16 6 7 14l9 8v-5c6 0 9 2 12 7-1-8-5-13-12-13z" fill="#4e86da" stroke="#234f94"/>"##),
        "t-fwd": ("0 0 30 30", ##"<path d="M17 6l10 8-10 8v-5c-7 0-11 2-14 7 1-8 6-13 14-13z" fill="#3ea152" stroke="#1e6330"/>"##),
        "t-arc": ("0 0 30 30", ##"<rect x="4" y="6" width="22" height="6" rx="1" fill="#c99a62" stroke="#7a5326"/><path d="M6 12h18v12H6z" fill="#d9ae78" stroke="#7a5326"/><rect x="12" y="15" width="6" height="2.5" rx="1" fill="#7a5326"/>"##),
        "t-flag": ("0 0 30 30", ##"<path d="M8 4v23" stroke="#555" stroke-width="2"/><path d="M9 5c5-2 8 3 15 0v11c-7 3-10-2-15 0z" fill="#e53b30" stroke="#8d1d18"/>"##),
        "t-move": ("0 0 30 30", ##"<path d="M3 8h9l2 2h13v15H3z" fill="#f0c564" stroke="#9a7420"/><path d="M10 17h9m-3-3 3 3-3 3" stroke="#2d5aa0" stroke-width="2.2" fill="none"/>"##),
        "t-del": ("0 0 30 30", ##"<path d="M7 9h16l-1.5 17h-13z" fill="#a9b1bb" stroke="#5a6470"/><rect x="5" y="6" width="20" height="3" rx="1" fill="#8d97a3" stroke="#5a6470"/><path d="M12 12v11m3-11v11m3-11v11" stroke="#5a6470"/>"##),
        "t-mbx": ("0 0 30 30", ##"<rect x="3" y="9" width="24" height="16" rx="2" fill="#6fa0e6" stroke="#2d5aa0"/><rect x="3" y="6" width="10" height="5" rx="1" fill="#6fa0e6" stroke="#2d5aa0"/>"##),
        "t-find": ("0 0 30 30", ##"<circle cx="13" cy="13" r="8" fill="#dbe8fb" stroke="#2d5aa0" stroke-width="2.4"/><path d="M19 19l8 8" stroke="#2d5aa0" stroke-width="3.6"/>"##),
        "t-send": ("0 0 30 30", ##"<path d="M3 15 27 4l-6 22-6-7-4 6v-9z" fill="#4e86da" stroke="#234f94"/>"##),
        "t-clip": ("0 0 30 30", ##"<path d="M20 9v11a5 5 0 0 1-10 0V7a3.5 3.5 0 0 1 7 0v12a2 2 0 0 1-4 0V9" fill="none" stroke="#5a6470" stroke-width="2"/>"##),
        "t-acct": ("0 0 30 30", ##"<circle cx="15" cy="11" r="5.5" fill="#8fb0dd" stroke="#3f628f"/><path d="M5 26c1-6 5-9 10-9s9 3 10 9z" fill="#8fb0dd" stroke="#3f628f"/>"##),
        "t-look": ("0 0 30 30", ##"<rect x="3" y="5" width="24" height="18" rx="2" fill="#eef3fa" stroke="#5a6470"/><rect x="3" y="5" width="8" height="18" fill="#b9cbe4" stroke="#5a6470"/><path d="M13 10h11M13 14h11M13 18h8" stroke="#8a96a6"/>"##),
        "t-filt": ("0 0 30 30", ##"<path d="M4 5h22l-8 10v9l-6 3V15z" fill="#c9d4e2" stroke="#5a6470"/>"##),
        "s-in": ("0 0 16 16", ##"<path d="M1 8h4l1 2h4l1-2h4v6H1z" fill="#4f86d8" stroke="#2a5296"/><path d="M8 1v6M5.5 4.5 8 7l2.5-2.5" stroke="#2a5296" stroke-width="1.6" fill="none"/>"##),
        "s-dr": ("0 0 16 16", ##"<rect x="2" y="1" width="11" height="14" fill="#fff8d0" stroke="#a69544"/><path d="M4.5 5h6M4.5 8h6M4.5 11h4" stroke="#b9a95a"/>"##),
        "s-se": ("0 0 16 16", ##"<path d="M1 8 15 2l-3 12-4-4-2 4V9z" fill="#4fb35f" stroke="#256b31"/>"##),
        "s-ar": ("0 0 16 16", ##"<rect x="1.5" y="2" width="13" height="4" fill="#c99a62" stroke="#7a5326"/><rect x="2.5" y="6" width="11" height="8" fill="#d9ae78" stroke="#7a5326"/>"##),
        "s-tr": ("0 0 16 16", ##"<path d="M4 4h8l-1 11H5z" fill="#c9ced6" stroke="#5a6470"/><rect x="2.5" y="2.5" width="11" height="2" fill="#a6aeb8" stroke="#5a6470"/>"##),
        "s-fo": ("0 0 16 16", ##"<path d="M1 3.5h5l1.5 1.5H15v9H1z" fill="#7aa7e9" stroke="#00000059"/>"##),
        "s-fl": ("0 0 16 16", ##"<path d="M3 1v14" stroke="#555" stroke-width="1.4"/><path d="M3.5 2c3-1.3 5 2 9 0v7c-4 2-6-1.3-9 0z" fill="#e53b30" stroke="#8d1d18"/>"##),
        "s-un": ("0 0 16 16", ##"<rect x="1" y="3.5" width="14" height="10" rx="1" fill="#eef3fa" stroke="#6b7c96"/><path d="M1 4l7 5 7-5" fill="none" stroke="#6b7c96"/><circle cx="13" cy="4" r="2.6" fill="#3a7be0"/>"##),
        "env": ("0 0 34 26", ##"<rect x="1" y="1" width="32" height="24" rx="2" fill="#eef3fa" stroke="#6b84a8"/><path d="M1 2l16 12L33 2" fill="none" stroke="#6b84a8" stroke-width="1.3"/>"##),
    ]

    private static var cache: [String: NSImage] = [:]

    /// The vector image for `id` at `size` points square (nil for an unknown id). `tint` replaces the folder fill (`s-fo` only).
    @MainActor
    static func image(_ id: String, size: CGFloat, tint: String? = nil, label: String? = nil) -> NSImage? {
        let key = "\(id)|\(size)|\(tint ?? "")"
        if let hit = cache[key] { hit.accessibilityDescription = label; return hit }
        guard let sym = symbols[id] else { return nil }
        var body = sym.body
        if let tint { body = body.replacingOccurrences(of: "#7aa7e9", with: tint) }
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"\(sym.box)\" width=\"\(size)\" height=\"\(size)\">\(body)</svg>"
        guard let data = svg.data(using: .utf8), let image = NSImage(data: data) else { return nil }
        image.size = NSSize(width: size, height: size)
        image.isTemplate = false
        image.accessibilityDescription = label
        cache[key] = image
        return image
    }
}
