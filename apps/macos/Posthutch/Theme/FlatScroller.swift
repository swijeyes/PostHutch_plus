// The themed scroll bars (Modern flat and Classic App; Ultra Modern keeps the
// system scrollers). One class draws both orientations in three styles:
// Aqua (muted blue gel, default), Graphite and Flat (accent-filled, weighted
// arrow buttons). The track and both arrow buttons are always visible; the knob
// shows only when there is something to scroll, and the arrows dim and ignore
// clicks otherwise. Arrows sit together at the end or one at each end
// (Settings > Appearance). Colours come from UILogic/ScrollerColors.swift.
import AppKit

final class FlatScroller: NSScroller {
    private var observer: NSObjectProtocol?
    private var repeatTimer: Timer?

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        observeTheme()
    }

    required init?(coder: NSCoder) { super.init(coder: coder); observeTheme() }

    deinit { NotificationCenter.default.removeObserver(self); if let observer { NotificationCenter.default.removeObserver(observer) } }

    private func observeTheme() {
        observer = NotificationCenter.default.addObserver(forName: .xmAppearanceChanged, object: nil, queue: .main) { [weak self] _ in
            self?.needsDisplay = true
        }
    }

    /// AppKit invalidates only the part of a bar that changed (a knob edge); the knob appears and disappears with the
    /// content size, so the whole bar is always redrawn.
    override func setNeedsDisplay(_ invalidRect: NSRect) { super.setNeedsDisplay(bounds) }

    override func viewDidMoveToSuperview() {
        super.viewDidMoveToSuperview()
        // The document or the visible area resized: whether there is anything to scroll may have changed.
        guard let scroll = superview as? NSScrollView else { return }
        for v in [scroll.contentView, scroll.documentView].compactMap({ $0 }) {
            v.postsFrameChangedNotifications = true
            v.postsBoundsChangedNotifications = true
            NotificationCenter.default.addObserver(self, selector: #selector(contentGeometryChanged), name: NSView.frameDidChangeNotification, object: v)
            NotificationCenter.default.addObserver(self, selector: #selector(contentGeometryChanged), name: NSView.boundsDidChangeNotification, object: v)
        }
    }

    @objc private func contentGeometryChanged() { needsDisplay = true }

    override class var isCompatibleWithOverlayScrollers: Bool { false }
    override class func scrollerWidth(for controlSize: NSControl.ControlSize, scrollerStyle: NSScroller.Style) -> CGFloat { CGFloat(ScrollerColors.thickness) }

    // MARK: Geometry

    private var thickness: CGFloat { CGFloat(ScrollerColors.thickness) }
    private var isHorizontal: Bool { bounds.width > bounds.height }
    private var along: CGFloat { isHorizontal ? bounds.width : bounds.height }
    private var split: Bool { Theme.shared.settings.scrollArrows == .split }
    /// Content to scroll: the knob is drawn and the arrows are live.
    private var canScroll: Bool {
        guard let scroll = superview as? NSScrollView, let doc = scroll.documentView else { return isEnabled && knobProportion > 0 && knobProportion < 1 }
        let clip = scroll.contentView.bounds.size, content = doc.frame.size
        return isHorizontal ? ScrollerKnob.shows(contentLength: Double(content.width), viewLength: Double(clip.width))
                            : ScrollerKnob.shows(contentLength: Double(content.height), viewLength: Double(clip.height))
    }

    /// A rect `length` long, starting `start` from the top (vertical) or the left (horizontal).
    private func rect(start: CGFloat, length: CGFloat, inset: CGFloat = 0) -> NSRect {
        if isHorizontal { return NSRect(x: start, y: inset, width: length, height: bounds.height - 2 * inset) }
        let y = isFlipped ? start : bounds.height - start - length
        return NSRect(x: inset, y: y, width: bounds.width - 2 * inset, height: length)
    }

    override func rect(for part: NSScroller.Part) -> NSRect {
        let slotLength = max(0, along - 2 * thickness)
        let slotStart = split ? thickness : 0
        switch part {
        case .knobSlot: return rect(start: slotStart, length: slotLength)
        case .decrementLine: return rect(start: split ? 0 : slotLength, length: thickness)
        case .incrementLine: return rect(start: along - thickness, length: thickness)
        case .knob:
            let inset = CGFloat(ScrollerColors.knobInset)
            let length = min(slotLength, max(24, slotLength * knobProportion))
            let travel = max(0, slotLength - length)
            return rect(start: slotStart + travel * CGFloat(doubleValue), length: length, inset: inset)
        default: return .zero
        }
    }

    // MARK: Arrow buttons (AppKit no longer hit-tests the deprecated arrow parts)

    override func mouseDown(with event: NSEvent) {
        let point = convert(event.locationInWindow, from: nil)
        let back = rect(for: .decrementLine).contains(point), forward = rect(for: .incrementLine).contains(point)
        guard back || forward else { return super.mouseDown(with: event) }
        guard canScroll else { return }
        step(forward: forward)
        repeatTimer?.invalidate()
        repeatTimer = Timer.scheduledTimer(withTimeInterval: 0.4, repeats: false) { [weak self] _ in
            Task { @MainActor in
                guard let self else { return }
                self.repeatTimer = Timer.scheduledTimer(withTimeInterval: 0.05, repeats: true) { [weak self] _ in
                    Task { @MainActor in self?.step(forward: forward) }
                }
            }
        }
    }

    override func mouseUp(with event: NSEvent) {
        repeatTimer?.invalidate()
        repeatTimer = nil
        super.mouseUp(with: event)
    }

    private func step(forward: Bool) {
        guard let scroll = superview as? NSScrollView else { return }
        let clip = scroll.contentView
        let doc = scroll.documentView?.frame.size ?? .zero
        var origin = clip.bounds.origin
        if isHorizontal {
            origin.x += scroll.horizontalLineScroll * (forward ? 1 : -1)
            origin.x = max(0, min(origin.x, doc.width - clip.bounds.width))
        } else {
            origin.y += scroll.verticalLineScroll * (forward ? 1 : -1) * (clip.isFlipped ? 1 : -1)
            origin.y = max(0, min(origin.y, doc.height - clip.bounds.height))
        }
        clip.scroll(to: origin)
        scroll.reflectScrolledClipView(clip)
    }

    // MARK: Drawing

    private func gradient(_ stops: [GradientStop]) -> NSGradient? {
        NSGradient(colors: stops.map { NSColor.xm($0.color) }, atLocations: stops.map { CGFloat($0.at) }, colorSpace: .sRGB)
    }

    /// Fills `rect` with a gradient running across the bar's thickness. `NSGradient.draw(from:to:)` fills the whole
    /// clip, not a rect, so the rect is applied as a clip.
    private func fillAcross(_ rect: NSRect, _ stops: [GradientStop]) {
        guard let g = gradient(stops) else { return }
        NSGraphicsContext.saveGraphicsState()
        NSBezierPath(rect: rect).addClip()
        if isHorizontal {
            let top = isFlipped ? rect.minY : rect.maxY, bottom = isFlipped ? rect.maxY : rect.minY
            g.draw(from: NSPoint(x: rect.midX, y: top), to: NSPoint(x: rect.midX, y: bottom), options: [])
        } else {
            g.draw(from: NSPoint(x: rect.minX, y: rect.midY), to: NSPoint(x: rect.maxX, y: rect.midY), options: [])
        }
        NSGraphicsContext.restoreGraphicsState()
    }

    override func draw(_ dirtyRect: NSRect) {
        let theme = Theme.shared
        let s = theme.settings
        let dark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        let p = Palette.forMode(dark: dark)
        let look = ScrollerColors.look(s.scrollStyle, dark: dark, flatFill: p.scrollFill(s.scrollWeight), flatGlyph: p.scrollGlyph(s.scrollWeight))
        drawTrack(dark: dark)
        let scrollable = canScroll
        if scrollable {
            let knobStops = s.scrollStyle == .flat ? [GradientStop(at: 0, color: ScrollerColors.flatKnob(p)), GradientStop(at: 1, color: ScrollerColors.flatKnob(p))] : look.fill
            drawKnob(rect(for: .knob), stops: knobStops, border: look.border)
        }
        drawArrow(.decrementLine, back: true, look: look, scrollable: scrollable)
        drawArrow(.incrementLine, back: false, look: look, scrollable: scrollable)
    }

    private func drawTrack(dark: Bool) {
        let track = ScrollerColors.track(dark: dark)
        fillAcross(bounds, track.fill)
        NSColor.xm(track.border).setFill()
        // The 1px border sits on the content side: left of a vertical bar, top of a horizontal one.
        if isHorizontal {
            NSRect(x: 0, y: isFlipped ? 0 : bounds.height - 1, width: bounds.width, height: 1).fill()
        } else {
            NSRect(x: 0, y: 0, width: 1, height: bounds.height).fill()
        }
    }

    private func drawKnob(_ knob: NSRect, stops: [GradientStop], border: RGB?) {
        guard knob.width > 0, knob.height > 0 else { return }
        let radius = min(knob.width, knob.height) / 2
        let path = NSBezierPath(roundedRect: knob, xRadius: radius, yRadius: radius)
        NSGraphicsContext.saveGraphicsState()
        path.addClip()
        fillAcross(knob, stops)
        // Subtle highlight along the leading edge of the knob.
        let highlight = isHorizontal
            ? NSRect(x: knob.minX, y: isFlipped ? knob.minY : knob.midY, width: knob.width, height: knob.height / 2)
            : NSRect(x: knob.minX, y: knob.minY, width: knob.width / 2, height: knob.height)
        NSColor.white.withAlphaComponent(0.16).setFill()
        highlight.fill()
        NSGraphicsContext.restoreGraphicsState()
        if let border {
            NSColor.xm(border).setStroke()
            let outline = NSBezierPath(roundedRect: knob.insetBy(dx: 0.5, dy: 0.5), xRadius: radius - 0.5, yRadius: radius - 0.5)
            outline.lineWidth = 1
            outline.stroke()
        }
    }

    private func drawArrow(_ part: NSScroller.Part, back: Bool, look: ScrollerLook, scrollable: Bool) {
        let r = rect(for: part)
        fillAcross(r, look.fill)
        if let border = look.border {
            NSColor.xm(border).setStroke()
            let outline = NSBezierPath(rect: r.insetBy(dx: 0.5, dy: 0.5))
            outline.lineWidth = 1
            outline.stroke()
        } else {
            NSColor.black.withAlphaComponent(0.14).setFill()
            if isHorizontal { NSRect(x: back ? r.maxX - 0.5 : r.minX, y: r.minY, width: 0.5, height: r.height).fill() }
            else { NSRect(x: r.minX, y: r.minY, width: r.width, height: 0.5).fill() }
        }
        // The direction the arrow points, in view coordinates.
        let dx: CGFloat = isHorizontal ? (back ? -1 : 1) : 0
        let dy: CGFloat = isHorizontal ? 0 : (back ? 1 : -1) * (isFlipped ? -1 : 1)
        let c = NSPoint(x: r.midX, y: r.midY)
        let tip = NSPoint(x: c.x + dx * 3, y: c.y + dy * 3)
        let baseCentre = NSPoint(x: c.x - dx * 2.7, y: c.y - dy * 2.7)
        let tri = NSBezierPath()
        tri.move(to: tip)
        tri.line(to: NSPoint(x: baseCentre.x + dy * 3.6, y: baseCentre.y + dx * 3.6))
        tri.line(to: NSPoint(x: baseCentre.x - dy * 3.6, y: baseCentre.y - dx * 3.6))
        tri.close()
        NSColor.xm(look.glyph).withAlphaComponent(scrollable ? 1 : CGFloat(ScrollerColors.disabledGlyphAlpha)).setFill()
        tri.fill()
    }
}

/// The square where a horizontal and a vertical themed bar meet.
final class ScrollerCornerView: NSView {
    override var isFlipped: Bool { true }

    override func draw(_ dirtyRect: NSRect) {
        let dark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        let track = ScrollerColors.track(dark: dark)
        // NSGradient.draw(from:to:) fills the whole clip, so clip to this square first (it painted a full-height band otherwise).
        NSGraphicsContext.saveGraphicsState()
        NSBezierPath(rect: bounds).addClip()
        NSGradient(colors: track.fill.map { NSColor.xm($0.color) }, atLocations: track.fill.map { CGFloat($0.at) }, colorSpace: .sRGB)?
            .draw(from: NSPoint(x: bounds.minX, y: bounds.midY), to: NSPoint(x: bounds.maxX, y: bounds.midY), options: [])
        NSGraphicsContext.restoreGraphicsState()
        NSColor.xm(track.border).setFill()
        NSRect(x: 0, y: 0, width: 1, height: bounds.height).fill()
        NSRect(x: 0, y: 0, width: bounds.width, height: 1).fill()
    }
}

extension Theme {
    /// The single entry point that gives a scroll view its scrollers for the current theme: themed bars
    /// in Modern flat and Classic App, the system ones in Ultra Modern. Set `hasHorizontalScroller`
    /// before calling to get the horizontal variant. Themed bars are always legacy-style, so the bar has
    /// its own gutter and never overlaps content. `alwaysGutter` extends that to Ultra Modern (text
    /// windows, where an overlay bar would cover the text). Call again on `.xmAppearanceChanged`.
    func style(scrollView: NSScrollView, alwaysGutter: Bool = false) {
        let horizontal = scrollView.hasHorizontalScroller
        if isModern {
            scrollView.scrollerStyle = .legacy
            scrollView.autohidesScrollers = false
            if !(scrollView.verticalScroller is FlatScroller) { scrollView.verticalScroller = FlatScroller() }
            if horizontal, !(scrollView.horizontalScroller is FlatScroller) { scrollView.horizontalScroller = FlatScroller() }
        } else {
            if scrollView.verticalScroller is FlatScroller { scrollView.verticalScroller = NSScroller() }
            if scrollView.horizontalScroller is FlatScroller { scrollView.horizontalScroller = NSScroller() }
            scrollView.autohidesScrollers = true
            scrollView.scrollerStyle = alwaysGutter ? .legacy : NSScroller.preferredScrollerStyle
        }
        ScrollCorner.update(scrollView, themed: isModern)
    }
}

/// Keeps one themed corner square over a scroll view's bottom-right while both bars show.
@MainActor
private enum ScrollCorner {
    static func update(_ scrollView: NSScrollView, themed: Bool) {
        let existing = scrollView.subviews.first { $0 is ScrollerCornerView } as? ScrollerCornerView
        guard themed, scrollView.hasHorizontalScroller, scrollView.hasVerticalScroller else {
            existing?.removeFromSuperview()
            return
        }
        let corner = existing ?? { let v = ScrollerCornerView(); scrollView.addSubview(v); return v }()
        let side = CGFloat(ScrollerColors.thickness)
        corner.frame = NSRect(x: scrollView.bounds.maxX - side, y: scrollView.isFlipped ? scrollView.bounds.maxY - side : 0, width: side, height: side)
        corner.autoresizingMask = scrollView.isFlipped ? [.minXMargin, .minYMargin] : [.minXMargin, .maxYMargin]
        corner.needsDisplay = true
    }
}
