// Appearance settings and the colour tokens behind them (Settings > Appearance).
// Pure Foundation so the headless check can verify the palettes, the contrast
// of every text/background pair, and the persistence round trip. AppKit maps
// these to NSColor in Theme/Theme.swift; nothing else hard-codes a colour.
import Foundation

/// The three looks. `ultraModern` is the system look the app shipped with;
/// `classicApp` (0.2) is the grey-gradient, drawer-based look of old desktop mail clients.
enum ThemeChoice: String, CaseIterable, Sendable {
    case modernFlat, ultraModern, classicApp
}

/// Which edge of the main window the Classic App mailboxes drawer slides out from.
enum DrawerSide: String, CaseIterable, Sendable {
    case left, right
}

/// Light, dark, or follow the system. Applies to both themes.
enum ModeChoice: String, CaseIterable, Sendable {
    case light, dark, system
}

/// Scroll-bar arrow-button weight, lightest to solid (Modern flat only).
enum ScrollWeight: Int, CaseIterable, Sendable {
    case lightest = 1, light, medium, solid
}

/// Scroll-bar look (0.5). Aqua is the muted blue gel of Mac OS X 10.x; Flat is the weight-tinted flat bar.
enum ScrollBarStyle: String, CaseIterable, Sendable {
    case aqua, graphite, flat
}

/// Where the two scroll-bar arrow buttons sit: both at the bottom/right end, or one at each end.
enum ScrollArrowPlacement: String, CaseIterable, Sendable {
    case together, split
}

/// How unread counts are drawn in the sidebar and the drawer.
enum UnreadCountStyle: String, CaseIterable, Sendable {
    case pills, plain
}

/// Modern flat toolbar: buttons that follow the sidebar divider, or one left-packed run.
enum ToolbarLayout: String, CaseIterable, Sendable {
    case trackSidebar, oneRun
}

/// Where the message is shown relative to the list.
enum ReadingPane: String, CaseIterable, Sendable {
    case right, below

    /// Classic App reads below the list (as the old client did); the other looks use three columns.
    static func defaultFor(_ theme: ThemeChoice) -> ReadingPane { theme == .classicApp ? .below : .right }
}

/// How the message list handles columns wider than the viewport (Settings > Appearance).
enum ColumnOverflowMode: String, CaseIterable, Sendable {
    /// Preserve column widths and show the horizontal scrollbar whenever columns exceed the viewport (default).
    case scroll
    /// Trim Subject and From down to readable minimums on resize so Date stays visible; scroll horizontally if columns still overflow.
    case fitThenScroll
}

/// What the sidebar lists.
enum SidebarContent: String, CaseIterable, Sendable {
    case byAccount, withSmartMailboxes
}

/// Message and compose zoom. `automatic` resolves from the display width (ADR-0086).
enum ZoomChoice: Equatable, Sendable {
    case automatic
    case percent(Int)

    /// The percentages the menus and the settings offer, in order.
    static let steps = [75, 90, 100, 110, 125, 150, 175, 200]
    /// A screen counts as "2K or wider" from this many physical pixels across.
    static let wideScreenPixels = 2048.0

    /// Automatic: 110% on screens 2K or wider, else 100%.
    static func automaticPercent(displayPixelWidth: Double) -> Int { displayPixelWidth >= wideScreenPixels ? 110 : 100 }

    /// Physical pixel width of a screen: frame width in points times the backing scale.
    static func pixelWidth(pointWidth: Double, backingScale: Double) -> Double { pointWidth * max(1, backingScale) }

    func resolved(displayPixelWidth: Double) -> Int {
        switch self {
        case .automatic: return Self.automaticPercent(displayPixelWidth: displayPixelWidth)
        case .percent(let p): return p
        }
    }

    /// The next step above or below `current` (clamped to the ends); `current` need not be a step.
    static func step(from current: Int, by direction: Int) -> Int {
        if direction > 0 { return steps.first { $0 > current } ?? steps[steps.count - 1] }
        return steps.last { $0 < current } ?? steps[0]
    }

    /// Stored as 0 for Automatic, else the percentage; unknown values are Automatic.
    var stored: Int {
        switch self {
        case .automatic: return 0
        case .percent(let p): return p
        }
    }

    init(stored: Int) { self = Self.steps.contains(stored) ? .percent(stored) : .automatic }
}

/// Unread-count text for the sidebar and drawer: nothing for zero.
enum UnreadCount {
    static func text(_ count: UInt64) -> String? { count == 0 ? nil : String(count) }
}

/// Text size of the message list and the sidebar. `medium` is the system size.
enum TextSizeChoice: String, CaseIterable, Sendable {
    case small, medium, large, extraLarge

    var fontSize: Double {
        switch self {
        case .small: return 11
        case .medium: return 13
        case .large: return 15
        case .extraLarge: return 17
        }
    }

    /// Message-list row height; 20 at the system size, as before.
    var listRowHeight: Double { (fontSize * 1.55).rounded() }
    var sidebarRowHeight: Double { listRowHeight + 4 }
}

/// Size of the labels above a message (From:, To:, Date:, Subject:, Attachments:) and of the lines beside them.
/// `medium` is the default, one point larger than the 12pt of 0.5.
enum HeaderLabelSize: String, CaseIterable, Sendable {
    case small, medium, large

    var fontSize: Double {
        switch self {
        case .small: return 12
        case .medium: return 13
        case .large: return 14
        }
    }
}

/// Weight of the header labels. Bold by default.
enum HeaderLabelWeight: String, CaseIterable, Sendable {
    case regular, semibold, bold
}

struct AppearanceSettings: Equatable, Sendable {
    var theme: ThemeChoice = .modernFlat
    var mode: ModeChoice = .system
    var scrollWeight: ScrollWeight = .light
    var textSize: TextSizeChoice = .medium
    /// Remembered per theme; defaults to Flat in Modern flat and Heritage in Classic App.
    var folderIconsByTheme: [ThemeChoice: FolderIconSet] = [:]
    /// Classic App only; Right by default.
    var drawerSide: DrawerSide = .right
    var scrollStyle: ScrollBarStyle = .aqua
    var scrollArrows: ScrollArrowPlacement = .together
    var columnOverflow: ColumnOverflowMode = .scroll
    var unreadCounts: UnreadCountStyle = .pills
    var toolbarLayout: ToolbarLayout = .trackSidebar
    /// Remembered per theme; a theme not in the table uses `ReadingPane.defaultFor`.
    var readingPaneByTheme: [ThemeChoice: ReadingPane] = [:]
    var sidebarContent: SidebarContent = .byAccount
    var messageZoom: ZoomChoice = .automatic
    var composeZoom: ZoomChoice = .automatic
    var headerLabelSize: HeaderLabelSize = .medium
    var headerLabelWeight: HeaderLabelWeight = .bold

    /// The folder icon set for the current theme.
    var folderIcons: FolderIconSet {
        get { folderIconsByTheme[theme] ?? FolderIconSet.defaultFor(theme) }
        set { folderIconsByTheme[theme] = newValue }
    }

    /// The reading-pane position for the current theme.
    var readingPane: ReadingPane {
        get { readingPaneByTheme[theme] ?? ReadingPane.defaultFor(theme) }
        set { readingPaneByTheme[theme] = newValue }
    }

    /// UserDefaults keys, in one place.
    enum Keys {
        static let theme = "PosthutchAppearanceTheme"
        static let mode = "PosthutchAppearanceMode"
        static let scrollWeight = "PosthutchAppearanceScrollWeight"
        static let textSize = "PosthutchAppearanceTextSize"
        static let folderIcons = "PosthutchAppearanceFolderIcons"
        static func folderIcons(_ theme: ThemeChoice) -> String { "PosthutchAppearanceFolderIcons.\(theme.rawValue)" }
        static let drawerSide = "PosthutchAppearanceDrawerSide"
        static let scrollStyle = "PosthutchAppearanceScrollStyle"
        static let scrollArrows = "PosthutchAppearanceScrollArrows"
        static let columnOverflow = "PosthutchAppearanceColumnOverflow"
        static let unreadCounts = "PosthutchAppearanceUnreadCounts"
        static let toolbarLayout = "PosthutchAppearanceToolbarLayout"
        static let sidebarContent = "PosthutchAppearanceSidebarContent"
        static let messageZoom = "PosthutchAppearanceMessageZoom"
        static let composeZoom = "PosthutchAppearanceComposeZoom"
        static let headerLabelSize = "PosthutchAppearanceHeaderLabelSize"
        static let headerLabelWeight = "PosthutchAppearanceHeaderLabelWeight"
        static func readingPane(_ theme: ThemeChoice) -> String { "PosthutchAppearanceReadingPane.\(theme.rawValue)" }
    }

    /// Unknown or missing values fall back to the defaults.
    static func load(from defaults: UserDefaults) -> AppearanceSettings {
        var s = AppearanceSettings()
        if let raw = defaults.string(forKey: Keys.theme), let v = ThemeChoice(rawValue: raw) { s.theme = v }
        if let raw = defaults.string(forKey: Keys.mode), let v = ModeChoice(rawValue: raw) { s.mode = v }
        if let v = ScrollWeight(rawValue: defaults.integer(forKey: Keys.scrollWeight)) { s.scrollWeight = v }
        if let raw = defaults.string(forKey: Keys.textSize), let v = TextSizeChoice(rawValue: raw) { s.textSize = v }
        // Legacy single key migrates to Modern flat when the per-theme key is absent.
        if let raw = defaults.string(forKey: Keys.folderIcons), let v = FolderIconSet(rawValue: raw) { s.folderIconsByTheme[.modernFlat] = v }
        for theme in ThemeChoice.allCases {
            if let raw = defaults.string(forKey: Keys.folderIcons(theme)), let v = FolderIconSet(rawValue: raw) { s.folderIconsByTheme[theme] = v }
        }
        if let raw = defaults.string(forKey: Keys.drawerSide), let v = DrawerSide(rawValue: raw) { s.drawerSide = v }
        if let raw = defaults.string(forKey: Keys.scrollStyle), let v = ScrollBarStyle(rawValue: raw) { s.scrollStyle = v }
        if let raw = defaults.string(forKey: Keys.scrollArrows), let v = ScrollArrowPlacement(rawValue: raw) { s.scrollArrows = v }
        if let raw = defaults.string(forKey: Keys.columnOverflow), let v = ColumnOverflowMode(rawValue: raw) { s.columnOverflow = v }
        if let raw = defaults.string(forKey: Keys.unreadCounts), let v = UnreadCountStyle(rawValue: raw) { s.unreadCounts = v }
        if let raw = defaults.string(forKey: Keys.toolbarLayout), let v = ToolbarLayout(rawValue: raw) { s.toolbarLayout = v }
        if let raw = defaults.string(forKey: Keys.sidebarContent), let v = SidebarContent(rawValue: raw) { s.sidebarContent = v }
        if let raw = defaults.string(forKey: Keys.headerLabelSize), let v = HeaderLabelSize(rawValue: raw) { s.headerLabelSize = v }
        if let raw = defaults.string(forKey: Keys.headerLabelWeight), let v = HeaderLabelWeight(rawValue: raw) { s.headerLabelWeight = v }
        s.messageZoom = ZoomChoice(stored: defaults.integer(forKey: Keys.messageZoom))
        s.composeZoom = ZoomChoice(stored: defaults.integer(forKey: Keys.composeZoom))
        for theme in ThemeChoice.allCases {
            if let raw = defaults.string(forKey: Keys.readingPane(theme)), let v = ReadingPane(rawValue: raw) { s.readingPaneByTheme[theme] = v }
        }
        return s
    }

    func save(to defaults: UserDefaults) {
        defaults.set(theme.rawValue, forKey: Keys.theme)
        defaults.set(mode.rawValue, forKey: Keys.mode)
        defaults.set(scrollWeight.rawValue, forKey: Keys.scrollWeight)
        defaults.set(textSize.rawValue, forKey: Keys.textSize)
        if let modernSet = folderIconsByTheme[.modernFlat] { defaults.set(modernSet.rawValue, forKey: Keys.folderIcons) } else { defaults.removeObject(forKey: Keys.folderIcons) }
        for theme in ThemeChoice.allCases {
            if let v = folderIconsByTheme[theme] { defaults.set(v.rawValue, forKey: Keys.folderIcons(theme)) } else { defaults.removeObject(forKey: Keys.folderIcons(theme)) }
        }
        defaults.set(drawerSide.rawValue, forKey: Keys.drawerSide)
        defaults.set(scrollStyle.rawValue, forKey: Keys.scrollStyle)
        defaults.set(scrollArrows.rawValue, forKey: Keys.scrollArrows)
        defaults.set(columnOverflow.rawValue, forKey: Keys.columnOverflow)
        defaults.set(unreadCounts.rawValue, forKey: Keys.unreadCounts)
        defaults.set(toolbarLayout.rawValue, forKey: Keys.toolbarLayout)
        defaults.set(sidebarContent.rawValue, forKey: Keys.sidebarContent)
        defaults.set(headerLabelSize.rawValue, forKey: Keys.headerLabelSize)
        defaults.set(headerLabelWeight.rawValue, forKey: Keys.headerLabelWeight)
        defaults.set(messageZoom.stored, forKey: Keys.messageZoom)
        defaults.set(composeZoom.stored, forKey: Keys.composeZoom)
        for theme in ThemeChoice.allCases {
            if let v = readingPaneByTheme[theme] { defaults.set(v.rawValue, forKey: Keys.readingPane(theme)) } else { defaults.removeObject(forKey: Keys.readingPane(theme)) }
        }
    }
}

struct RGB: Equatable, Sendable {
    var r: Double, g: Double, b: Double, a: Double

    init(_ hex: UInt32, alpha: Double = 1) {
        r = Double((hex >> 16) & 0xff) / 255
        g = Double((hex >> 8) & 0xff) / 255
        b = Double(hex & 0xff) / 255
        a = alpha
    }

    /// WCAG relative luminance.
    var luminance: Double {
        func lin(_ c: Double) -> Double { c <= 0.03928 ? c / 12.92 : pow((c + 0.055) / 1.055, 2.4) }
        return 0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
    }

    /// WCAG contrast ratio, 1...21.
    static func contrast(_ a: RGB, _ b: RGB) -> Double {
        let (hi, lo) = a.luminance >= b.luminance ? (a.luminance, b.luminance) : (b.luminance, a.luminance)
        return (hi + 0.05) / (lo + 0.05)
    }
}

/// Semantic colour tokens (the Modern flat palette, from XTunes+ flat-light and flat-dark; Modern flat and Classic App share it).
enum Token: CaseIterable, Sendable {
    case windowBg, chromeBg, chromeBorder, chromeText
    case sourceBg, sourceHeader, sourceText, sourceSel, sourceSelBlur, sourceSelText
    case listBg, listAlt, listText, listDim, listGrid, listSel, listSelBlur, listSelText
    case headerBg, headerSortBg, headerBorder
    /// Background of the viewer pane (white in Modern flat; the system window colour in Ultra Modern).
    case paneBg
    case accent, danger, hairline
    /// The unread-count pill (white text on blue-grey).
    case pillBg
    /// Top and bottom of the chrome gradient (toolbar bands, footer bars, the drawer lip).
    case chromeTop, chromeBottom
    /// The title bar and toolbar gradient (the agreed mockup's Aqua grey): top, where the toolbar starts, bottom; and its bottom edge line.
    case titleTop, titleMid, titleBottom, edge
    /// Lighter top of the list selection gradient and of the sorted column header gradient.
    case listSelTop, headerSortTop
    case scrollFill1, scrollFill2, scrollFill3, scrollFill4, scrollGlyphSoft, scrollGlyphStrong, scrollDivider
}

struct Palette: Sendable {
    private let colors: [Token: RGB]
    subscript(_ t: Token) -> RGB { colors[t] ?? RGB(0xff00ff) }

    func scrollFill(_ w: ScrollWeight) -> RGB {
        switch w {
        case .lightest: return self[.scrollFill1]
        case .light: return self[.scrollFill2]
        case .medium: return self[.scrollFill3]
        case .solid: return self[.scrollFill4]
        }
    }

    func scrollGlyph(_ w: ScrollWeight) -> RGB { w.rawValue <= 2 ? self[.scrollGlyphSoft] : self[.scrollGlyphStrong] }

    static func forMode(dark: Bool) -> Palette { dark ? dark_ : light_ }

    // Values follow XTunes+ app.css. Three deliberate departures for WCAG AA
    // (4.5:1 body text): the selection fill is #0071e3 (white on #0a84ff is
    // 3.7:1), and the dim/section-header grey is #636366 in light mode (#98989d in dark).
    private static let light_ = Palette(colors: [
        .windowBg: RGB(0xf4f5f7), .chromeBg: RGB(0xececef), .chromeBorder: RGB(0xd2d2d7), .chromeText: RGB(0x333333),
        .sourceBg: RGB(0xdfe5ed), .sourceHeader: RGB(0x5a5f68), .sourceText: RGB(0x1d1d1f),
        .sourceSel: RGB(0x4f75ac), .sourceSelBlur: RGB(0xc2c4ca), .sourceSelText: RGB(0xffffff),
        .listBg: RGB(0xffffff), .listAlt: RGB(0xf4f6fb), .listText: RGB(0x1d1d1f), .listDim: RGB(0x636366),
        .listGrid: RGB(0xececf0), .listSel: RGB(0x3b73cb), .listSelTop: RGB(0x6e9fe3), .headerSortTop: RGB(0xcfe0f8), .listSelBlur: RGB(0xd4d4da), .listSelText: RGB(0xffffff),
        .headerBg: RGB(0xf4f5f7), .headerSortBg: RGB(0x9dbbe8), .headerBorder: RGB(0xd8d8dd), .paneBg: RGB(0xffffff),
        .accent: RGB(0x0a84ff), .danger: RGB(0xd7372f), .hairline: RGB(0xe2e2e6), .pillBg: RGB(0x62728d), .chromeTop: RGB(0xfbfbfb), .chromeBottom: RGB(0xe3e3e3),
        .titleTop: RGB(0xeeeeee), .titleMid: RGB(0xdadada), .titleBottom: RGB(0xc4c4c4), .edge: RGB(0x8f8f8f),
        .scrollFill1: RGB(0xdcebff), .scrollFill2: RGB(0xb6daff), .scrollFill3: RGB(0x78bbff), .scrollFill4: RGB(0x0a84ff),
        .scrollGlyphSoft: RGB(0x0a84ff), .scrollGlyphStrong: RGB(0xffffff), .scrollDivider: RGB(0x000000, alpha: 0.14),
    ])

    private static let dark_ = Palette(colors: [
        .windowBg: RGB(0x1c1c1e), .chromeBg: RGB(0x2a2a2c), .chromeBorder: RGB(0x0c0c0d), .chromeText: RGB(0xd8d8dc),
        .sourceBg: RGB(0x202022), .sourceHeader: RGB(0x98989d), .sourceText: RGB(0xe5e5ea),
        .sourceSel: RGB(0x3d4b62), .sourceSelBlur: RGB(0x3a3a3c), .sourceSelText: RGB(0xffffff),
        .listBg: RGB(0x1c1c1e), .listAlt: RGB(0x242426), .listText: RGB(0xe5e5ea), .listDim: RGB(0x98989d),
        .listGrid: RGB(0x2f2f31), .listSel: RGB(0x244f96), .listSelTop: RGB(0x2f63b7), .headerSortTop: RGB(0x3f5578), .listSelBlur: RGB(0x3a3a3c), .listSelText: RGB(0xffffff),
        .headerBg: RGB(0x2a2a2c), .headerSortBg: RGB(0x33476a), .headerBorder: RGB(0x0c0c0d), .paneBg: RGB(0x1c1c1e),
        .accent: RGB(0x0a84ff), .danger: RGB(0xff6961), .hairline: RGB(0x333336), .pillBg: RGB(0x56647c), .chromeTop: RGB(0x333336), .chromeBottom: RGB(0x2a2a2d),
        .titleTop: RGB(0x3b3b3e), .titleMid: RGB(0x2f2f32), .titleBottom: RGB(0x252528), .edge: RGB(0x111111),
        .scrollFill1: RGB(0x363638), .scrollFill2: RGB(0x505053), .scrollFill3: RGB(0x7b7b7f), .scrollFill4: RGB(0xc9c9cf),
        .scrollGlyphSoft: RGB(0xe9e9ee), .scrollGlyphStrong: RGB(0x1c1c1e), .scrollDivider: RGB(0xffffff, alpha: 0.16),
    ])
}

enum ContrastAudit {
    /// WCAG AA for body text.
    static let minimum = 4.5

    /// Every (text, background) pair the themed views draw. Names are for the failure report.
    static let pairs: [(String, Token, Token)] = [
        ("list text / list", .listText, .listBg), ("list text / alternate row", .listText, .listAlt),
        ("dim text / list", .listDim, .listBg), ("dim text / alternate row", .listDim, .listAlt),
        ("list text / unfocused selection", .listText, .listSelBlur),
        ("selected text / selection", .listSelText, .listSel),
        ("column header text / header", .listText, .headerBg), ("column header text / sorted header", .listText, .headerSortBg),
        ("dim text / header", .listDim, .headerBg),
        ("sidebar text / sidebar", .sourceText, .sourceBg), ("section header / sidebar", .sourceHeader, .sourceBg),
        ("sidebar text / unfocused selection", .sourceText, .sourceSelBlur),
        ("selected text / sidebar selection", .sourceSelText, .sourceSel),
        ("pill text / pill", .listSelText, .pillBg),
        ("toolbar text / toolbar", .chromeText, .chromeBg), ("dim text / status bar", .listDim, .chromeBg),
        ("text / window", .listText, .windowBg), ("danger / list", .danger, .listBg),
    ]

    /// Failing pairs (empty when both modes pass), as "mode: pair = ratio".
    static func failures() -> [String] {
        var out: [String] = []
        for dark in [false, true] {
            let p = Palette.forMode(dark: dark)
            for (name, fg, bg) in pairs {
                let r = RGB.contrast(p[fg], p[bg])
                if r < minimum { out.append("\(dark ? "dark" : "light"): \(name) = \(String(format: "%.2f", r))") }
            }
        }
        return out
    }
}
