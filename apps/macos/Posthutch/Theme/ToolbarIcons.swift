// Original flat toolbar icons, drawn in code with bezier paths so they are
// resolution-independent and follow light/dark. Each is a 24-unit design
// grid scaled to `ToolbarIcon.pointSize`. Ultra Modern keeps its SF Symbols.
// The artwork is our own; nothing is copied from any other app's icon set.
import AppKit

enum ToolbarIcon: CaseIterable {
    case delete, getMail, compose, reply, replyAll, forward, archive, flag, move, find, send, attach, saveDraft, outbox
    /// Message window and Classic App buttons (0.5: drawn in the Modern flat style, no separate Classic art).
    case mailboxes, showHeaders, rawSource, print

    /// Toolbar icon edge in points (same footprint as the system symbols they replace).
    static let pointSize: CGFloat = 22

    var title: String {
        switch self {
        case .delete: return String(localized: "Delete")
        case .getMail: return String(localized: "Get Mail")
        case .compose: return String(localized: "Compose")
        case .reply: return String(localized: "Reply")
        case .replyAll: return String(localized: "Reply All")
        case .forward: return String(localized: "Forward")
        case .archive: return String(localized: "Archive")
        case .flag: return String(localized: "Flag")
        case .move: return String(localized: "Move")
        case .find: return String(localized: "Find")
        case .send: return String(localized: "Send")
        case .attach: return String(localized: "Attach")
        case .saveDraft: return String(localized: "Save Draft")
        case .outbox: return String(localized: "Outbox")
        case .mailboxes: return String(localized: "Mailboxes")
        case .showHeaders: return String(localized: "Show All Headers")
        case .rawSource: return String(localized: "Raw Source")
        case .print: return String(localized: "Print")
        }
    }

    /// The SF Symbol Ultra Modern keeps (today's toolbar).
    var symbolName: String {
        switch self {
        case .delete: return "trash"
        case .getMail: return "arrow.clockwise"
        case .compose: return "square.and.pencil"
        case .reply: return "arrowshape.turn.up.left"
        case .replyAll: return "arrowshape.turn.up.left.2"
        case .forward: return "arrowshape.turn.up.right"
        case .archive: return "archivebox"
        case .flag: return "flag"
        case .move: return "folder"
        case .find: return "magnifyingglass"
        case .send: return "paperplane"
        case .attach: return "paperclip"
        case .saveDraft: return "square.and.arrow.down"
        case .outbox: return "tray.and.arrow.up"
        case .mailboxes: return "sidebar.left"
        case .showHeaders: return "list.bullet.rectangle"
        case .rawSource: return "chevron.left.forwardslash.chevron.right"
        case .print: return "printer"
        }
    }

    /// The mockup artwork id (Theme/MockupArt.swift) for the icons the agreed mockup draws; nil for the rest (drawn in code).
    var artId: String? {
        switch self {
        case .delete: return "t-del"
        case .getMail: return "t-get"
        case .compose: return "t-cmp"
        case .reply: return "t-rep"
        case .replyAll: return "t-rpa"
        case .forward: return "t-fwd"
        case .archive: return "t-arc"
        case .flag: return "t-flag"
        case .move: return "t-move"
        case .find: return "t-find"
        case .send: return "t-send"
        case .attach: return "t-clip"
        case .mailboxes: return "t-mbx"
        case .saveDraft, .outbox, .showHeaders, .rawSource, .print: return nil
        }
    }

    /// The icon for the current theme: flat colour art in Modern flat, the SF Symbol in Ultra Modern.
    @MainActor
    func image(label: String? = nil) -> NSImage {
        let spoken = label ?? title
        if !Theme.shared.isModern {
            return NSImage(systemSymbolName: symbolName, accessibilityDescription: spoken) ?? NSImage()
        }
        return flatImage(label: spoken)
    }

    /// The flat art regardless of theme (the icon sheet and tests use this).
    @MainActor
    func flatImage(label: String? = nil) -> NSImage {
        if let id = artId, let art = MockupArt.image(id, size: Self.pointSize, label: label ?? title) { return art }
        let size = NSSize(width: Self.pointSize, height: Self.pointSize)
        let icon = self
        let image = NSImage(size: size, flipped: true) { rect in
            let ctx = NSGraphicsContext.current
            ctx?.saveGraphicsState()
            defer { ctx?.restoreGraphicsState() }
            let xf = NSAffineTransform()
            xf.scaleX(by: rect.width / 24, yBy: rect.height / 24)
            xf.concat()
            let dark = NSAppearance.currentDrawing().bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            IconPainter(dark: dark).draw(icon)
            return true
        }
        image.isTemplate = false
        image.accessibilityDescription = label ?? title
        return image
    }
}

/// Draws one icon on the 24x24 grid (y down).
private struct IconPainter {
    let dark: Bool

    private func c(_ light: UInt32, _ darkValue: UInt32) -> NSColor {
        let v = dark ? darkValue : light
        return NSColor(srgbRed: CGFloat((v >> 16) & 0xff) / 255, green: CGFloat((v >> 8) & 0xff) / 255, blue: CGFloat(v & 0xff) / 255, alpha: 1)
    }

    // Flat palette (light, dark).
    private var red: NSColor { c(0xe5453b, 0xff6961) }
    private var blue: NSColor { c(0x0a84ff, 0x4da3ff) }
    private var blueDeep: NSColor { c(0x3d6fc4, 0x5b8fe0) }
    private var blueSoft: NSColor { c(0x8fc2ff, 0x6fa8f0) }
    private var green: NSColor { c(0x2fb457, 0x4cd37b) }
    private var orange: NSColor { c(0xff9f0a, 0xffb340) }
    private var amber: NSColor { c(0xc98a4b, 0xdba468) }
    private var amberDeep: NSColor { c(0x8f5f31, 0xb58350) }
    private var amberSoft: NSColor { c(0xe9bf8a, 0xf0c999) }
    private var ink: NSColor { c(0x3a3a3c, 0xd1d1d6) }
    private var slate: NSColor { c(0x6d7a93, 0x9aa6bd) }
    private var paper: NSColor { c(0xffffff, 0xf2f2f7) }
    private var paperEdge: NSColor { c(0xaeb4c2, 0x7a8190) }
    private var pink: NSColor { c(0xff8fa3, 0xff8fa3) }

    private func fill(_ path: NSBezierPath, _ color: NSColor) { color.setFill(); path.fill() }

    private func stroke(_ path: NSBezierPath, _ color: NSColor, _ width: CGFloat) {
        color.setStroke()
        path.lineWidth = width
        path.lineCapStyle = .round
        path.lineJoinStyle = .round
        path.stroke()
    }

    private func rr(_ x: CGFloat, _ y: CGFloat, _ w: CGFloat, _ h: CGFloat, _ r: CGFloat) -> NSBezierPath {
        NSBezierPath(roundedRect: NSRect(x: x, y: y, width: w, height: h), xRadius: r, yRadius: r)
    }

    private func poly(_ points: [(CGFloat, CGFloat)]) -> NSBezierPath {
        let p = NSBezierPath()
        for (i, pt) in points.enumerated() {
            if i == 0 { p.move(to: NSPoint(x: pt.0, y: pt.1)) } else { p.line(to: NSPoint(x: pt.0, y: pt.1)) }
        }
        p.close()
        return p
    }

    func draw(_ icon: ToolbarIcon) {
        switch icon {
        case .delete: delete()
        case .getMail: tray(arrowUp: false)
        case .outbox: tray(arrowUp: true)
        case .compose: compose()
        case .reply: replyArrow(color: blue, dx: 0, scale: 1)
        case .replyAll:
            replyArrow(color: blueSoft, dx: 0, scale: 0.8)
            replyArrow(color: blue, dx: 5, scale: 0.8)
        case .forward:
            let xf = NSAffineTransform(); xf.translateX(by: 24, yBy: 0); xf.scaleX(by: -1, yBy: 1); xf.concat()
            replyArrow(color: green, dx: 0, scale: 1)
        case .archive: archive()
        case .flag: flag()
        case .move: folder()
        case .find: find()
        case .send: send()
        case .attach: attach()
        case .saveDraft: floppy()
        case .mailboxes: mailboxes()
        case .showHeaders: showHeaders()
        case .rawSource: rawSource()
        case .print: printer()
        }
    }

    private func delete() {
        fill(NSBezierPath(ovalIn: NSRect(x: 1.5, y: 1.5, width: 21, height: 21)), red)
        fill(rr(6, 10.2, 12, 3.6, 1.8), .white)
    }

    private func tray(arrowUp: Bool) {
        let body = NSBezierPath()
        body.move(to: NSPoint(x: 2.5, y: 13)); body.line(to: NSPoint(x: 7, y: 13)); body.line(to: NSPoint(x: 8.3, y: 16.2))
        body.line(to: NSPoint(x: 15.7, y: 16.2)); body.line(to: NSPoint(x: 17, y: 13)); body.line(to: NSPoint(x: 21.5, y: 13))
        body.line(to: NSPoint(x: 21.5, y: 19)); body.curve(to: NSPoint(x: 19.5, y: 21), controlPoint1: NSPoint(x: 21.5, y: 20.1), controlPoint2: NSPoint(x: 20.6, y: 21))
        body.line(to: NSPoint(x: 4.5, y: 21)); body.curve(to: NSPoint(x: 2.5, y: 19), controlPoint1: NSPoint(x: 3.4, y: 21), controlPoint2: NSPoint(x: 2.5, y: 20.1))
        body.close()
        fill(body, blueDeep)
        let arrow: NSBezierPath
        let shaft: NSBezierPath
        if arrowUp {
            arrow = poly([(6.2, 7.2), (12, 1.5), (17.8, 7.2)]); shaft = rr(10.4, 6, 3.2, 8, 0.6)
            fill(shaft, orange); fill(arrow, orange)
        } else {
            arrow = poly([(6.2, 8.3), (17.8, 8.3), (12, 14.5)]); shaft = rr(10.4, 1.8, 3.2, 8, 0.6)
            fill(shaft, green); fill(arrow, green)
        }
    }

    private func compose() {
        fill(rr(3, 2.5, 15, 19, 2), paper)
        stroke(rr(3, 2.5, 15, 19, 2), paperEdge, 1.2)
        for y in [7.5, 11.0, 14.5] as [CGFloat] { stroke({ let p = NSBezierPath(); p.move(to: NSPoint(x: 6.5, y: y)); p.line(to: NSPoint(x: 14.5, y: y)); return p }(), paperEdge, 1.2) }
        let ctx = NSGraphicsContext.current
        ctx?.saveGraphicsState()
        let xf = NSAffineTransform(); xf.translateX(by: 16.5, yBy: 12.5); xf.rotate(byDegrees: 45); xf.concat()
        fill(rr(-1.9, -10, 3.8, 2.8, 1), pink)
        fill(NSBezierPath(rect: NSRect(x: -1.9, y: -7.4, width: 3.8, height: 1.6)), slate)
        fill(NSBezierPath(rect: NSRect(x: -1.9, y: -5.8, width: 3.8, height: 9.8)), orange)
        fill(poly([(-1.9, 4), (1.9, 4), (0, 8.2)]), amberSoft)
        fill(poly([(-0.75, 6.6), (0.75, 6.6), (0, 8.2)]), ink)
        ctx?.restoreGraphicsState()
    }

    private func replyArrow(color: NSColor, dx: CGFloat, scale: CGFloat) {
        let ctx = NSGraphicsContext.current
        ctx?.saveGraphicsState()
        let xf = NSAffineTransform(); xf.translateX(by: dx + (1 - scale) * 2, yBy: (1 - scale) * 8); xf.scaleX(by: scale, yBy: scale); xf.concat()
        let body = NSBezierPath()
        body.move(to: NSPoint(x: 20.5, y: 20)); body.curve(to: NSPoint(x: 10, y: 10.4), controlPoint1: NSPoint(x: 20.5, y: 13), controlPoint2: NSPoint(x: 16.5, y: 10.4))
        stroke(body, color, 3.4)
        fill(poly([(10.6, 4), (10.6, 16.8), (2.6, 10.4)]), color)
        ctx?.restoreGraphicsState()
    }

    private func archive() {
        fill(rr(4, 8.5, 16, 12, 2), amberSoft)
        fill(rr(2.5, 3.5, 19, 6, 1.6), amber)
        fill(rr(9, 12.2, 6, 2.6, 1.3), amberDeep)
    }

    private func flag() {
        fill(rr(4.2, 2.5, 2.2, 19, 1.1), ink)
        fill(poly([(6.4, 3.5), (20.5, 3.5), (16.8, 8.8), (20.5, 14), (6.4, 14)]), orange)
    }

    private func folder() {
        fill(rr(2.5, 4, 9, 6, 1.6), blueSoft)
        fill(rr(2.5, 7, 19, 13.5, 2), blue)
        fill(rr(6.5, 12.5, 7.5, 2.8, 1.2), .white)
        fill(poly([(12.8, 10.2), (18.2, 13.9), (12.8, 17.6)]), .white)
    }

    private func find() {
        let lens = NSBezierPath(ovalIn: NSRect(x: 3.6, y: 3.6, width: 12.8, height: 12.8))
        fill(lens, c(0xcfe6ff, 0x2b4a73))
        stroke(NSBezierPath(ovalIn: NSRect(x: 3.6, y: 3.6, width: 12.8, height: 12.8)), blueDeep, 2.6)
        let handle = NSBezierPath(); handle.move(to: NSPoint(x: 15, y: 15)); handle.line(to: NSPoint(x: 21, y: 21))
        stroke(handle, ink, 3.6)
    }

    private func send() {
        fill(poly([(2.5, 11.2), (21.5, 2.8), (16.6, 21), (11.8, 14.6)]), blue)
        fill(poly([(11.8, 14.6), (21.5, 2.8), (12.2, 20.5)]), blueDeep)
        let fold = NSBezierPath(); fold.move(to: NSPoint(x: 11.8, y: 14.6)); fold.line(to: NSPoint(x: 21.5, y: 2.8))
        stroke(fold, paper.withAlphaComponent(0.9), 1.1)
    }

    private func attach() {
        let p = NSBezierPath()
        p.move(to: NSPoint(x: 9.8, y: 8)); p.line(to: NSPoint(x: 9.8, y: 16.2))
        p.curve(to: NSPoint(x: 16.2, y: 16.2), controlPoint1: NSPoint(x: 9.8, y: 20.4), controlPoint2: NSPoint(x: 16.2, y: 20.4))
        p.line(to: NSPoint(x: 16.2, y: 6.5))
        p.curve(to: NSPoint(x: 7.6, y: 6.5), controlPoint1: NSPoint(x: 16.2, y: 1.6), controlPoint2: NSPoint(x: 7.6, y: 1.6))
        p.line(to: NSPoint(x: 7.6, y: 14.5))
        stroke(p, slate, 2.2)
    }

    private func floppy() {
        let body = NSBezierPath()
        body.move(to: NSPoint(x: 5, y: 2.5)); body.line(to: NSPoint(x: 18, y: 2.5)); body.line(to: NSPoint(x: 21.5, y: 6))
        body.line(to: NSPoint(x: 21.5, y: 19.5)); body.curve(to: NSPoint(x: 19.5, y: 21.5), controlPoint1: NSPoint(x: 21.5, y: 20.6), controlPoint2: NSPoint(x: 20.6, y: 21.5))
        body.line(to: NSPoint(x: 5, y: 21.5)); body.curve(to: NSPoint(x: 2.5, y: 19), controlPoint1: NSPoint(x: 3.6, y: 21.5), controlPoint2: NSPoint(x: 2.5, y: 20.4))
        body.line(to: NSPoint(x: 2.5, y: 5)); body.curve(to: NSPoint(x: 5, y: 2.5), controlPoint1: NSPoint(x: 2.5, y: 3.6), controlPoint2: NSPoint(x: 3.6, y: 2.5))
        body.close()
        fill(body, blueDeep)
        fill(rr(7, 2.5, 9, 5.6, 0.8), c(0xdde6f5, 0xcdd7ea))
        fill(rr(12.6, 3.5, 2, 3.4, 0.5), blueDeep)
        fill(rr(6, 12.5, 12, 9, 1), paper)
        for y in [15.2, 17.8] as [CGFloat] { stroke({ let q = NSBezierPath(); q.move(to: NSPoint(x: 8, y: y)); q.line(to: NSPoint(x: 16, y: y)); return q }(), paperEdge, 1.1) }
    }

    private func line(_ points: [(CGFloat, CGFloat)], _ color: NSColor, _ width: CGFloat) {
        let p = NSBezierPath()
        for (i, pt) in points.enumerated() {
            if i == 0 { p.move(to: NSPoint(x: pt.0, y: pt.1)) } else { p.line(to: NSPoint(x: pt.0, y: pt.1)) }
        }
        stroke(p, color, width)
    }

    /// A window with its folder list: the Mailboxes (drawer) button.
    private func mailboxes() {
        fill(rr(2.5, 3.5, 19, 17, 2.2), paper)
        fill(rr(2.5, 3.5, 7, 17, 2.2), blueSoft)
        fill(NSBezierPath(rect: NSRect(x: 7, y: 3.5, width: 2.5, height: 17)), blueSoft)
        stroke(rr(2.5, 3.5, 19, 17, 2.2), blueDeep, 1.5)
        line([(9.5, 3.8), (9.5, 20.2)], blueDeep, 1.3)
        for y in [8, 12, 16] as [CGFloat] { line([(12.5, y), (18.5, y)], paperEdge, 1.4) }
    }

    private func showHeaders() {
        fill(rr(3.5, 2.5, 17, 19, 2), paper)
        stroke(rr(3.5, 2.5, 17, 19, 2), paperEdge, 1.2)
        fill(rr(6, 5, 12, 5.5, 1), blueSoft)
        for y in [13.5, 16.5, 19] as [CGFloat] { line([(6.5, y), (17.5, y)], paperEdge, 1.2) }
    }

    private func rawSource() {
        fill(rr(3.5, 2.5, 17, 19, 2), paper)
        stroke(rr(3.5, 2.5, 17, 19, 2), paperEdge, 1.2)
        line([(9.5, 8.5), (6.5, 12), (9.5, 15.5)], blueDeep, 1.8)
        line([(14.5, 8.5), (17.5, 12), (14.5, 15.5)], blueDeep, 1.8)
        line([(13, 8), (11, 16)], slate, 1.5)
    }

    private func printer() {
        fill(rr(7, 2.5, 10, 6.5, 1), paper)
        stroke(rr(7, 2.5, 10, 6.5, 1), paperEdge, 1.2)
        fill(rr(2.5, 8.5, 19, 9, 2), slate)
        fill(rr(7, 14, 10, 7.5, 1), paper)
        stroke(rr(7, 14, 10, 7.5, 1), paperEdge, 1.2)
        fill(NSBezierPath(ovalIn: NSRect(x: 17.5, y: 10.5, width: 1.8, height: 1.8)), green)
    }
}
