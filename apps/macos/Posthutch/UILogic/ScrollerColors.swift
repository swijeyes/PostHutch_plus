// Scroll-bar colours for the three styles (Settings > Appearance > Scroll bars).
// Pure values: AppKit draws them in Theme/FlatScroller.swift, the debug swatches
// and the headless check read the same numbers. Aqua and Graphite are muted,
// Mac OS X 10.x style gels; Flat is the accent-filled bar of Modern flat.
import Foundation

struct GradientStop: Equatable, Sendable {
    var at: Double
    var color: RGB
}

/// Everything needed to paint one style in one appearance.
struct ScrollerLook: Equatable, Sendable {
    /// Horizontal gradient across the knob and the arrow buttons (they share one fill).
    var fill: [GradientStop]
    /// 1pt outline of the knob and buttons; nil for Flat.
    var border: RGB?
    /// Arrow glyph colour.
    var glyph: RGB
}

/// Whether a bar has anything to scroll: the knob is drawn and the arrows are live only then.
/// AppKit reports "nothing to scroll" inconsistently for legacy scrollers (knobProportion 0 or 1, enabled or not),
/// so the decision comes from the lengths themselves.
enum ScrollerKnob {
    static func shows(contentLength: Double, viewLength: Double) -> Bool {
        contentLength.isFinite && viewLength.isFinite && viewLength > 0 && contentLength > viewLength + 0.5
    }
}

enum ScrollerColors {
    private static func stops(_ pairs: [(Double, UInt32)]) -> [GradientStop] { pairs.map { GradientStop(at: $0.0, color: RGB($0.1)) } }
    private static let positions = [0, 0.24, 0.42, 0.58, 0.82, 1]

    private static func six(_ hex: [UInt32]) -> [GradientStop] { zip(positions, hex).map { GradientStop(at: $0, color: RGB($1)) } }

    /// The look for `style`. `flatFill`/`flatGlyph` come from the palette and the weight (Flat only).
    static func look(_ style: ScrollBarStyle, dark: Bool, flatFill: RGB, flatGlyph: RGB) -> ScrollerLook {
        switch (style, dark) {
        case (.aqua, false):
            return ScrollerLook(fill: six([0x6a8ec2, 0x93b3dd, 0xd3e2f4, 0xb3cbea, 0x87a8d6, 0x6d90c3]), border: RGB(0x5a7bab), glyph: RGB(0x2a4670))
        case (.aqua, true):
            return ScrollerLook(fill: six([0x3d5a86, 0x56769f, 0x8aa6cb, 0x6e8db7, 0x4f6d98, 0x3f5c88]), border: RGB(0x22385a), glyph: RGB(0xeaf1fb))
        case (.graphite, false):
            return ScrollerLook(fill: six([0x6f7782, 0x959ca6, 0xd6dade, 0xb5bbc3, 0x8c949e, 0x727a85]), border: RGB(0x5d646d), glyph: RGB(0x2b3036))
        case (.graphite, true):
            return ScrollerLook(fill: six([0x45494f, 0x5d636a, 0x8f959c, 0x737980, 0x585e65, 0x474b51]), border: RGB(0x202326), glyph: RGB(0xeceef0))
        case (.flat, _):
            return ScrollerLook(fill: [GradientStop(at: 0, color: flatFill), GradientStop(at: 1, color: flatFill)], border: nil, glyph: flatGlyph)
        }
    }

    /// The track: a gradient across the bar and a 1pt border on the content side.
    static func track(dark: Bool) -> (fill: [GradientStop], border: RGB) {
        dark ? (stops([(0, 0x1a1a1c), (0.5, 0x2a2a2d), (1, 0x1a1a1c)]), RGB(0x0d0d0e))
             : (stops([(0, 0xdedede), (0.5, 0xf7f7f7), (1, 0xdedede)]), RGB(0xb9b9b9))
    }

    /// Glyph opacity of the arrow buttons when there is nothing to scroll.
    static let disabledGlyphAlpha = 0.35
    static let thickness = 15.0
    static let knobInset = 2.0

    /// Flat style's knob: the accent-filled colour matching the arrow buttons (#78bbff light, #7b7b7f dark).
    static func flatKnob(_ p: Palette) -> RGB { p.scrollFill(.medium) }
}
