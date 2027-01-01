// Sidebar folder icons, drawn in code (resolution independent, light/dark aware)
// from SVG path data on a 32x32 grid, like Theme/ToolbarIcons.swift but with a
// tiny path parser so the approved artwork stays a readable list of shapes.
// Two sets: "Flat" (classic shapes, flat fills, thin darker outline) and
// "Classic" (the same objects with a soft highlight and details). Our own art;
// nothing is copied from any other app. The colour choices live in UILogic/FolderIcons.swift.
import AppKit

enum FolderIcon {
    static let defaultPointSize: CGFloat = 20

    /// The icon for a folder's effective role. `path` (the folder's name/path) picks a custom folder's colour
    /// unless `customColor` is explicitly set by the user.
    static func image(role: MailboxRole, path: String, set: FolderIconSet, customColor: UInt32? = nil, size: CGFloat = defaultPointSize, label: String? = nil) -> NSImage {
        let layers = FolderArt.layers(role: role, path: path, set: set, customColor: customColor)
        let image = NSImage(size: NSSize(width: size, height: size), flipped: true) { rect in
            let ctx = NSGraphicsContext.current
            ctx?.saveGraphicsState()
            defer { ctx?.restoreGraphicsState() }
            let xf = NSAffineTransform()
            xf.scaleX(by: rect.width / 32, yBy: rect.height / 32)
            xf.concat()
            let dark = NSAppearance.currentDrawing().bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            for layer in layers { layer.draw(dark: dark) }
            return true
        }
        image.isTemplate = false
        image.accessibilityDescription = label
        return image
    }
}

extension FolderIcon {
    /// The account root in the Classic drawer: a grey server/mailbox tray (approved mockup).
    static func accountImage(size: CGFloat, label: String) -> NSImage {
        let layers = [FolderLayer(d: "M5 6h22v16H5zM2 24h28", fill: 0xc9cfd8, stroke: 0x5f6b7a, width: 1.6)]
        let image = NSImage(size: NSSize(width: size, height: size), flipped: true) { rect in
            let ctx = NSGraphicsContext.current
            ctx?.saveGraphicsState()
            defer { ctx?.restoreGraphicsState() }
            let xf = NSAffineTransform()
            xf.scaleX(by: rect.width / 32, yBy: rect.height / 32)
            xf.concat()
            let dark = NSAppearance.currentDrawing().bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            for layer in layers { layer.draw(dark: dark) }
            return true
        }
        image.isTemplate = false
        image.accessibilityDescription = label
        return image
    }
}

/// One shape: SVG path data plus solid or gradient fill and/or stroke (0xRRGGBB, light-mode values).
struct FolderLayer {
    var d: String
    var fill: UInt32?
    var fillAlpha: CGFloat = 1
    var gradient: (start: UInt32, end: UInt32, horizontal: Bool)?
    var stroke: UInt32?
    var strokeAlpha: CGFloat = 1
    var width: CGFloat = 1.2

    func draw(dark: Bool) {
        let path = SVGPath.bezier(d)
        func color(_ hex: UInt32, _ alpha: CGFloat) -> NSColor {
            let v = dark ? FolderColors.darkVariant(hex) : hex
            return NSColor(srgbRed: CGFloat((v >> 16) & 0xff) / 255, green: CGFloat((v >> 8) & 0xff) / 255, blue: CGFloat(v & 0xff) / 255, alpha: alpha)
        }
        if let g = gradient, let nsGrad = NSGradient(starting: color(g.start, fillAlpha), ending: color(g.end, fillAlpha)) {
            let bounds = path.bounds
            if bounds.width > 0, bounds.height > 0 {
                NSGraphicsContext.saveGraphicsState()
                path.addClip()
                if g.horizontal {
                    nsGrad.draw(from: NSPoint(x: bounds.minX, y: bounds.midY), to: NSPoint(x: bounds.maxX, y: bounds.midY), options: [])
                } else {
                    nsGrad.draw(from: NSPoint(x: bounds.midX, y: bounds.minY), to: NSPoint(x: bounds.midX, y: bounds.maxY), options: [])
                }
                NSGraphicsContext.restoreGraphicsState()
            }
        } else if let fill {
            color(fill, fillAlpha).setFill()
            path.fill()
        }
        if let stroke {
            color(stroke, strokeAlpha).setStroke()
            path.lineWidth = width
            path.lineCapStyle = .round
            path.lineJoinStyle = .round
            path.stroke()
        }
    }
}

/// The shapes for each role in each set (32x32 grid, y down).
enum FolderArt {
    private static let folderBack = "M3 9a2 2 0 0 1 2-2h7l2 3h13a2 2 0 0 1 2 2v13a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"
    private static let folderFront = "M3 13h26v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"
    private static let folderGloss = "M3 13h26v2H3z"
    private static let trayTop = "M7 8h18l3 9H4z"
    private static let trayFront = "M4 17h7l2 3h6l2-3h7v8a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z"
    private static let trayLow = "M4 18h7l2 3h6l2-3h7v7a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z"
    private static let basket = "M7 9h18l-2 18H9z"

    private static func rect(_ x: Double, _ y: Double, _ w: Double, _ h: Double, _ r: Double) -> String {
        "M\(x + r) \(y)h\(w - 2 * r)a\(r) \(r) 0 0 1 \(r) \(r)v\(h - 2 * r)a\(r) \(r) 0 0 1 -\(r) \(r)h-\(w - 2 * r)a\(r) \(r) 0 0 1 -\(r) -\(r)v-\(h - 2 * r)a\(r) \(r) 0 0 1 \(r) -\(r)z"
    }

    static func layers(role: MailboxRole, path: String, set: FolderIconSet, customColor: UInt32? = nil) -> [FolderLayer] {
        switch set {
        case .flat: return flat(role, path, customColor)
        case .classic: return classic(role, path, customColor)
        case .heritage: return heritage(role, customColor)
        }
    }

    // MARK: Flat (C3)

    private static func flat(_ role: MailboxRole, _ path: String, _ customColor: UInt32?) -> [FolderLayer] {
        switch role {
        case .inbox: return flatTray(top: 0x8fb8f2, topEdge: 0x1f56b3, front: 0x2f6fd6, edge: 0x1a4a9c)
        case .all: return flatTray(top: 0xb4bcf7, topEdge: 0x3a449e, front: 0x6f7de0, edge: 0x3a449e)
        case .drafts:
            return [FolderLayer(d: rect(7, 4, 18, 24, 2), fill: 0xffe27a, stroke: 0xb58900),
                    FolderLayer(d: "M10 11h12M10 15h12M10 19h7", stroke: 0xb58900, width: 1.4)]
        case .sent:
            return [FolderLayer(d: "M3 15 29 4 22 28l-6-8z", fill: 0x5cc777, stroke: 0x1e7b36),
                    FolderLayer(d: "M16 20 29 4", stroke: 0x1e7b36)]
        case .archive:
            return [FolderLayer(d: rect(6, 13, 20, 14, 1.5), fill: 0xe3b77e, stroke: 0x7a4a1e),
                    FolderLayer(d: rect(4, 6, 24, 7, 1.5), fill: 0xc08546, stroke: 0x7a4a1e),
                    FolderLayer(d: "M13 17h6", stroke: 0x7a4a1e, width: 2)]
        case .junk:
            return [FolderLayer(d: folderBack, fill: 0xffb366, stroke: 0xa85406),
                    FolderLayer(d: "M16 15v6M16 23.5v.2", stroke: 0xa85406, width: 2.4)]
        case .trash:
            return [FolderLayer(d: basket, fill: 0xff7a7c, stroke: 0xa51d20),
                    FolderLayer(d: "M12.5 12l.8 12M16 12v12M19.5 12l-.8 12", stroke: 0xa51d20, width: 1.1),
                    FolderLayer(d: rect(5, 6, 22, 4, 2), fill: 0xe5383b, stroke: 0xa51d20)]
        case .flagged:
            return [FolderLayer(d: "M8 5h17l-4 5.5 4 5.5H8z", fill: 0xffb340, stroke: 0xa85406),
                    FolderLayer(d: "M8 4v24", stroke: 0xa85406, width: 1.8)]
        case .other:
            let s = customColor.map(FolderColors.customSwatch(baseHex:)) ?? FolderColors.swatch(forFolder: path)
            return [FolderLayer(d: folderBack, fill: s.fill, stroke: s.back)]
        }
    }

    private static func flatTray(top: UInt32, topEdge: UInt32, front: UInt32, edge: UInt32) -> [FolderLayer] {
        [FolderLayer(d: trayTop, fill: top, stroke: topEdge), FolderLayer(d: trayFront, fill: front, stroke: edge)]
    }

    // MARK: Classic (C1)

    private static func classic(_ role: MailboxRole, _ path: String, _ customColor: UInt32?) -> [FolderLayer] {
        switch role {
        case .inbox, .all:
            let all = role == .all
            return [FolderLayer(d: trayTop, fill: all ? 0xb4bcf7 : 0x8fb8f2),
                    FolderLayer(d: rect(10, 9, 12, 8, 1), fill: 0xffffff),
                    FolderLayer(d: trayFront, fill: all ? 0x3a449e : 0x1f56b3),
                    FolderLayer(d: "M4 17h7l2 3h6l2-3h7v2H4z", fill: 0xffffff, fillAlpha: 0.3)]
        case .drafts:
            return [FolderLayer(d: rect(7, 4, 18, 24, 2), fill: 0xffd84d),
                    FolderLayer(d: "M8.5 4h15A1.5 1.5 0 0 1 25 5.5V8H7V5.5A1.5 1.5 0 0 1 8.5 4z", fill: 0xe0a800),
                    FolderLayer(d: "M10 13h12M10 17h12M10 21h7", stroke: 0xb58900, width: 1.4),
                    FolderLayer(d: "M19 27l8-8 2.5 2.5-8 8-3.5 1z", fill: 0x8e5cd9)]
        case .sent:
            return [FolderLayer(d: "M3 15 29 4 22 28l-6-8z", fill: 0x34a853),
                    FolderLayer(d: "M16 20 29 4 12 18z", fill: 0xbfe8c8),
                    FolderLayer(d: "M12 18l4 2-3 5z", fill: 0x1e7b36)]
        case .archive:
            return [FolderLayer(d: rect(6, 13, 20, 14, 1.5), fill: 0xd9a466),
                    FolderLayer(d: rect(4, 6, 24, 7, 1.5), fill: 0xa86b32),
                    FolderLayer(d: rect(4, 6, 24, 2.5, 1.2), fill: 0xffffff, fillAlpha: 0.3),
                    FolderLayer(d: rect(12.5, 16, 7, 3, 1.5), fill: 0x7a4a1e)]
        case .junk:
            return classicFolder(back: 0xc2620a, front: 0xff9f43)
                + [FolderLayer(d: "M16 16v5M16 23.5v.2", stroke: 0xffffff, width: 2.6)]
        case .trash:
            return [FolderLayer(d: basket, fill: 0xe5383b),
                    FolderLayer(d: "M12 12l1 13M16 12v13M20 12l-1 13M8.6 16h14.8M9.1 21h13.8", stroke: 0xffffff, width: 1.1),
                    FolderLayer(d: rect(5, 6, 22, 4, 2), fill: 0xa51d20)]
        case .flagged:
            return [FolderLayer(d: "M8 5h17l-4 5.5 4 5.5H8z", fill: 0xff9f43),
                    FolderLayer(d: "M8 4v24", stroke: 0xa85406, width: 1.8)]
        case .other:
            let s = customColor.map(FolderColors.customSwatch(baseHex:)) ?? FolderColors.swatch(forFolder: path)
            return classicFolder(back: s.back, front: s.front)
        }
    }

    // MARK: Heritage (GNUstep Inbox cubby + paper/silver roles + sky-blue gradient folders)

    private static func ellipse(_ cx: Double, _ cy: Double, _ rx: Double, _ ry: Double) -> String {
        "M\(cx - rx) \(cy)a\(rx) \(ry) 0 1 0 \(2 * rx) 0a\(rx) \(ry) 0 1 0 -\(2 * rx) 0z"
    }

    private static func heritage(_ role: MailboxRole, _ customColor: UInt32?) -> [FolderLayer] {
        switch role {
        case .inbox:
            return [
                FolderLayer(d: rect(4, 5, 24, 22, 2.2), fill: 0xcfa14c, stroke: 0x7a5718, width: 1.3),
                FolderLayer(d: rect(6.5, 7.5, 19, 10, 1), fill: 0x8c6620),
                FolderLayer(d: rect(8.5, 9, 15, 3, 0.6), fill: 0xffffff, stroke: 0xb59b65, width: 0.6),
                FolderLayer(d: rect(8.5, 13, 15, 3.5, 0.6), fill: 0xffffff, stroke: 0xb59b65, width: 0.6),
                FolderLayer(d: "M4 18h7l2 2.8h6l2-2.8h7v7a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z", fill: 0xe6c273, stroke: 0x7a5718, width: 1.2),
            ]
        case .all:
            return [
                FolderLayer(d: rect(4, 5, 24, 22, 2.2), fill: 0x8fb3de, stroke: 0x3b6496, width: 1.3),
                FolderLayer(d: rect(6.5, 7.5, 19, 10, 1), fill: 0x557dad),
                FolderLayer(d: rect(8.5, 9, 15, 3, 0.6), fill: 0xffffff, stroke: 0x7fa2cc, width: 0.6),
                FolderLayer(d: rect(8.5, 13, 15, 3.5, 0.6), fill: 0xffffff, stroke: 0x7fa2cc, width: 0.6),
                FolderLayer(d: "M4 18h7l2 2.8h6l2-2.8h7v7a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z", fill: 0xb8d4f2, stroke: 0x3b6496, width: 1.2),
            ]
        case .drafts:
            return [
                FolderLayer(d: "M7 4h12l6 6v18H7z", gradient: (0xffffff, 0xe6e8ec, false), stroke: 0x7c8490, width: 1.2),
                FolderLayer(d: "M19 4v6h6", fill: 0xd3d7de, stroke: 0x7c8490, width: 1.1),
                FolderLayer(d: "M10.5 14h11M10.5 18h11M10.5 22h7", stroke: 0x98a0ad, width: 1.2),
            ]
        case .sent:
            return [
                FolderLayer(d: "M3 14.5 29 5 21.5 27 15 19.5z", fill: 0xffffff, stroke: 0x626b78, width: 1.25),
                FolderLayer(d: "M15 19.5 29 5 11.5 17.5z", fill: 0xcfd5de),
                FolderLayer(d: "M11.5 17.5 15 19.5 12.8 25z", fill: 0x9aa3b0, stroke: 0x626b78, width: 1.0),
                FolderLayer(d: "M15 19.5 29 5", stroke: 0x626b78, width: 1.1),
            ]
        case .archive:
            return [
                FolderLayer(d: rect(6, 13, 20, 14, 1.5), fill: 0xcfa96b, stroke: 0x7d5c28, width: 1.2),
                FolderLayer(d: rect(4, 6.5, 24, 6.8, 1.5), fill: 0xebd7b2, stroke: 0x7d5c28, width: 1.2),
                FolderLayer(d: rect(12, 16.5, 8, 3, 1), fill: 0xffffff, stroke: 0x7d5c28, width: 1.0),
            ]
        case .junk:
            return [
                FolderLayer(d: "M9 6h14l2 4v16.5a1.5 1.5 0 0 1-1.5 1.5h-15A1.5 1.5 0 0 1 7 26.5V10z", fill: 0xd69c4f, stroke: 0x824f16, width: 1.2),
                FolderLayer(d: "M9 6h14l-1.5 4h-11z", fill: 0xf0c88a, stroke: 0x824f16, width: 1.1),
                FolderLayer(d: "M16 14v5.5M16 22.8v.4", stroke: 0x824f16, width: 2.3),
            ]
        case .trash:
            return [
                FolderLayer(d: "M7.5 10h17l-2.2 17a1.5 1.5 0 0 1-1.5 1.3h-9.6a1.5 1.5 0 0 1-1.5-1.3z", gradient: (0xd8dde4, 0x9aa2af, true), stroke: 0x59616d, width: 1.2),
                FolderLayer(d: "M12.2 12.5l.8 13M16 12.5v13M19.8 12.5l-.8 13M8.8 16.5h14.4M9.4 21.5h13.2", stroke: 0x59616d, strokeAlpha: 0.55, width: 1.0),
                FolderLayer(d: ellipse(16, 9.5, 9.5, 2.6), fill: 0xe2e6ec, stroke: 0x59616d, width: 1.2),
                FolderLayer(d: ellipse(16, 9.5, 6.2, 1.2), fill: 0x8e96a3),
            ]
        case .flagged:
            return [
                FolderLayer(d: "M8 5h17l-4 5.5 4 5.5H8z", fill: 0xe89a40, stroke: 0x8f4e0c, width: 1.2),
                FolderLayer(d: "M8 4v24", stroke: 0x8f4e0c, width: 1.8),
            ]
        case .other:
            let t = FolderColors.heritageTones(baseHex: customColor)
            return [
                FolderLayer(d: folderBack, fill: t.tab, stroke: t.stroke, width: 1.2),
                FolderLayer(d: "M3 12.5h26v12.5a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z", gradient: (t.top, t.bottom, false), stroke: t.stroke, width: 1.2),
                FolderLayer(d: "M4.2 13.7h23.6", stroke: 0xffffff, strokeAlpha: 0.55, width: 1.0),
            ]
        }
    }

    private static func classicFolder(back: UInt32, front: UInt32) -> [FolderLayer] {
        [FolderLayer(d: folderBack, fill: back), FolderLayer(d: folderFront, fill: front),
         FolderLayer(d: folderGloss, fill: 0xffffff, fillAlpha: 0.3)]
    }

    /// The Outbox is not a mailbox role; it has its own icon (the Outbox row, if shown).
    static func outbox(set: FolderIconSet) -> [FolderLayer] {
        if set == .flat {
            return [FolderLayer(d: "M4 18h7l2 3h6l2-3h7v7a2 2 0 0 1-2 2H6a2 2 0 0 1-2-2z", fill: 0xa3afbf, stroke: 0x3e4752),
                    FolderLayer(d: "M16 17V5M11 10l5-5 5 5", stroke: 0xe67700, width: 2.6)]
        }
        return [FolderLayer(d: trayLow, fill: 0x5f6b7a), FolderLayer(d: "M4 18h7l2 3h6l2-3h7v2H4z", fill: 0xffffff, fillAlpha: 0.3),
                FolderLayer(d: "M16 17V5M11 10l5-5 5 5", stroke: 0xff8c00, width: 3)]
    }
}

// MARK: - SVG path data -> NSBezierPath

/// Just enough SVG: M L H V C A Z (absolute and relative), implicit repeats.
enum SVGPath {
    static func bezier(_ d: String) -> NSBezierPath {
        let path = NSBezierPath()
        var tokens = Tokens(Array(d.unicodeScalars))
        var cur = CGPoint.zero, start = CGPoint.zero
        var cmd: Character = "M"
        while true {
            if let next = tokens.peekCommand() { tokens.skipCommand(); cmd = next } else if !tokens.hasNumber { break }
            let rel = cmd.isLowercase
            switch Character(cmd.uppercased()) {
            case "M":
                guard let x = tokens.number(), let y = tokens.number() else { return path }
                cur = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
                start = cur
                path.move(to: cur)
                cmd = rel ? "l" : "L" // further pairs are line-tos
            case "L":
                guard let x = tokens.number(), let y = tokens.number() else { return path }
                cur = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
                path.line(to: cur)
            case "H":
                guard let x = tokens.number() else { return path }
                cur.x = rel ? cur.x + x : x
                path.line(to: cur)
            case "V":
                guard let y = tokens.number() else { return path }
                cur.y = rel ? cur.y + y : y
                path.line(to: cur)
            case "C":
                guard let a = tokens.number(), let b = tokens.number(), let c = tokens.number(), let e = tokens.number(),
                      let x = tokens.number(), let y = tokens.number() else { return path }
                let o = rel ? cur : .zero
                path.curve(to: CGPoint(x: o.x + x, y: o.y + y), controlPoint1: CGPoint(x: o.x + a, y: o.y + b), controlPoint2: CGPoint(x: o.x + c, y: o.y + e))
                cur = CGPoint(x: o.x + x, y: o.y + y)
            case "A":
                guard let rx = tokens.number(), let ry = tokens.number(), let rot = tokens.number(), let large = tokens.number(),
                      let sweep = tokens.number(), let x = tokens.number(), let y = tokens.number() else { return path }
                let end = rel ? CGPoint(x: cur.x + x, y: cur.y + y) : CGPoint(x: x, y: y)
                arc(path, from: cur, to: end, rx: rx, ry: ry, rotation: rot, large: large != 0, sweep: sweep != 0)
                cur = end
            case "Z":
                path.close()
                cur = start
            default: return path
            }
        }
        return path
    }

    /// SVG elliptical arc (endpoint form) as cubic segments of at most 90 degrees.
    private static func arc(_ path: NSBezierPath, from p0: CGPoint, to p1: CGPoint, rx rx0: Double, ry ry0: Double, rotation: Double, large: Bool, sweep: Bool) {
        var rx = abs(rx0), ry = abs(ry0)
        guard rx > 0, ry > 0, p0 != p1 else { path.line(to: p1); return }
        let phi = rotation * .pi / 180, cp = cos(phi), sp = sin(phi)
        let dx = (p0.x - p1.x) / 2, dy = (p0.y - p1.y) / 2
        let x1 = cp * dx + sp * dy, y1 = -sp * dx + cp * dy
        let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry)
        if lambda > 1 { rx *= lambda.squareRoot(); ry *= lambda.squareRoot() }
        let num = rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1
        let den = rx * rx * y1 * y1 + ry * ry * x1 * x1
        var coef = den == 0 ? 0 : (max(0, num / den)).squareRoot()
        if large == sweep { coef = -coef }
        let cxp = coef * rx * y1 / ry, cyp = -coef * ry * x1 / rx
        let cx = cp * cxp - sp * cyp + (p0.x + p1.x) / 2, cy = sp * cxp + cp * cyp + (p0.y + p1.y) / 2
        func angle(_ ux: Double, _ uy: Double) -> Double { atan2(uy, ux) }
        let theta1 = angle((x1 - cxp) / rx, (y1 - cyp) / ry)
        var delta = angle((-x1 - cxp) / rx, (-y1 - cyp) / ry) - theta1
        if sweep, delta < 0 { delta += 2 * .pi }
        if !sweep, delta > 0 { delta -= 2 * .pi }
        let segments = max(1, Int((abs(delta) / (.pi / 2)).rounded(.up)))
        let step = delta / Double(segments)
        let t = 4.0 / 3.0 * tan(step / 4)
        var a = theta1
        func point(_ ang: Double) -> CGPoint {
            let ex = rx * cos(ang), ey = ry * sin(ang)
            return CGPoint(x: cp * ex - sp * ey + cx, y: sp * ex + cp * ey + cy)
        }
        func deriv(_ ang: Double) -> CGPoint {
            let ex = -rx * sin(ang), ey = ry * cos(ang)
            return CGPoint(x: cp * ex - sp * ey, y: sp * ex + cp * ey)
        }
        for _ in 0..<segments {
            let b = a + step
            let s = point(a), e = point(b), ds = deriv(a), de = deriv(b)
            path.curve(to: e, controlPoint1: CGPoint(x: s.x + t * ds.x, y: s.y + t * ds.y), controlPoint2: CGPoint(x: e.x - t * de.x, y: e.y - t * de.y))
            a = b
        }
    }

    private struct Tokens {
        let s: [Unicode.Scalar]
        var i = 0
        init(_ s: [Unicode.Scalar]) { self.s = s }

        private mutating func skipSeparators() {
            while i < s.count, s[i] == " " || s[i] == "," || s[i] == "\n" { i += 1 }
        }

        mutating func peekCommand() -> Character? {
            skipSeparators()
            guard i < s.count, CharacterSet.letters.contains(s[i]) else { return nil }
            return Character(s[i])
        }

        mutating func skipCommand() { i += 1 }

        var hasNumber: Bool {
            mutating get {
                skipSeparators()
                guard i < s.count else { return false }
                return s[i] == "-" || s[i] == "." || ("0"..."9").contains(s[i])
            }
        }

        mutating func number() -> Double? {
            skipSeparators()
            let begin = i
            if i < s.count, s[i] == "-" || s[i] == "+" { i += 1 }
            var seenDot = false
            while i < s.count {
                if ("0"..."9").contains(s[i]) { i += 1 } else if s[i] == ".", !seenDot { seenDot = true; i += 1 } else { break }
            }
            guard i > begin else { return nil }
            return Double(String(String.UnicodeScalarView(s[begin..<i])))
        }
    }
}
