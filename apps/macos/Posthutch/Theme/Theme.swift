// The one source of truth for how the app looks. Every themed view reads its
// colours, fonts and row heights from here and re-applies itself when
// `.xmAppearanceChanged` is posted (no relaunch needed). Modern flat uses the
// palette in UILogic/Appearance.swift; Ultra Modern returns the system colours,
// which is exactly the look the app had before themes existed.
import AppKit

extension Notification.Name {
    static let xmAppearanceChanged = Notification.Name("posthutch.appearanceChanged")
}

@MainActor
final class Theme {
    static let shared = Theme()

    private(set) var settings: AppearanceSettings
    private let defaults: UserDefaults
    /// Off for the debug snapshot tool, which must not overwrite the user's choices.
    var persist = true

    init(defaults: UserDefaults = .standard) {
        self.defaults = defaults
        settings = AppearanceSettings.load(from: defaults)
    }

    /// Flat chrome driven by the palette: Modern flat and Classic App (Ultra Modern is the system look).
    var isModern: Bool { settings.theme != .ultraModern }
    /// The Classic App look (0.2): the Modern flat colours with a mailboxes drawer, classic button order and Lucida Grande.
    var isClassic: Bool { settings.theme == .classicApp }
    /// The folder icon set for the current theme (defaults to Heritage in Classic App and Flat in Modern flat).
    var effectiveFolderIcons: FolderIconSet { settings.folderIcons }

    /// Changes one or more settings, applies the app appearance, saves, and notifies every themed view.
    func update(_ change: (inout AppearanceSettings) -> Void) {
        let before = settings
        change(&settings)
        guard settings != before else { return }
        if persist { settings.save(to: defaults) }
        apply()
    }

    /// Pushes the mode to AppKit and tells the views. Call once at launch too.
    func apply() {
        switch settings.mode {
        case .light: NSApp?.appearance = NSAppearance(named: .aqua)
        case .dark: NSApp?.appearance = NSAppearance(named: .darkAqua)
        case .system: NSApp?.appearance = nil
        }
        NotificationCenter.default.post(name: .xmAppearanceChanged, object: nil)
    }

    // MARK: Colours

    /// A colour token. Modern flat resolves per appearance (light/dark) at draw time.
    func color(_ token: Token) -> NSColor {
        guard isModern else { return Self.system(token) }
        return NSColor(name: nil) { appearance in
            let dark = appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            return NSColor(Palette.forMode(dark: dark)[token])
        }
    }

    /// Ultra Modern: the system colours, as before themes existed.
    private static func system(_ token: Token) -> NSColor {
        switch token {
        case .windowBg, .chromeBg, .headerBg, .headerSortBg, .paneBg: return .windowBackgroundColor
        case .chromeBorder, .headerBorder, .hairline, .scrollDivider: return .separatorColor
        case .chromeText, .listText, .sourceText: return .labelColor
        case .sourceBg: return .clear
        case .sourceHeader, .listDim: return .secondaryLabelColor
        case .sourceSel, .listSel: return .selectedContentBackgroundColor
        case .sourceSelBlur, .listSelBlur: return .unemphasizedSelectedContentBackgroundColor
        case .sourceSelText, .listSelText: return .alternateSelectedControlTextColor
        case .listBg: return .controlBackgroundColor
        case .listAlt: return NSColor.alternatingContentBackgroundColors.last ?? .controlBackgroundColor
        case .listGrid: return .gridColor
        case .chromeTop, .chromeBottom, .titleTop, .titleMid, .titleBottom: return .windowBackgroundColor
        case .edge: return .separatorColor
        case .listSelTop: return .selectedContentBackgroundColor
        case .headerSortTop: return .windowBackgroundColor
        case .accent: return .controlAccentColor
        case .danger: return .systemRed
        case .pillBg: return .secondaryLabelColor
        case .scrollFill1, .scrollFill2, .scrollFill3, .scrollFill4: return .controlBackgroundColor
        case .scrollGlyphSoft, .scrollGlyphStrong: return .secondaryLabelColor
        }
    }

    /// The palette for the appearance a view is drawn in.
    func palette(for appearance: NSAppearance) -> Palette {
        Palette.forMode(dark: appearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua)
    }

    // MARK: Zoom

    /// A zoom choice as a percentage for `window`'s display (Automatic follows the screen's physical pixel width, ADR-0086).
    func resolvedZoom(_ choice: ZoomChoice, for window: NSWindow?) -> Int {
        let screen = window?.screen ?? NSScreen.main
        let pixels = ZoomChoice.pixelWidth(pointWidth: Double(screen?.frame.width ?? 0), backingScale: Double(screen?.backingScaleFactor ?? 1))
        return choice.resolved(displayPixelWidth: pixels)
    }

    // MARK: Text size

    var listFontSize: CGFloat { CGFloat(settings.textSize.fontSize) }
    var listRowHeight: CGFloat { CGFloat(settings.textSize.listRowHeight) }
    var sidebarRowHeight: CGFloat { CGFloat(settings.textSize.sidebarRowHeight) }
    /// Ultra Modern at the Medium size is today's layout, untouched.
    var usesDefaultSidebarRows: Bool { !isModern && settings.textSize == .medium }

    /// Coloured folder icon edge: 20pt at the Medium size (24pt rows), growing with the row height, never below 18pt.
    var folderIconSize: CGFloat { max(18, sidebarRowHeight - 4) }

    func listFont(bold: Bool = false) -> NSFont { uiFont(size: listFontSize, bold: bold) }

    /// Classic App uses Lucida Grande when installed, else the system font; the other themes use the system font.
    func uiFont(size: CGFloat, bold: Bool = false) -> NSFont {
        if isClassic, let lucida = NSFont(name: bold ? "LucidaGrande-Bold" : "LucidaGrande", size: size) { return lucida }
        return bold ? .boldSystemFont(ofSize: size) : .systemFont(ofSize: size)
    }

    /// The labels above a message (From:, To:, Date:, ...) in the flat looks: the Header labels size and weight
    /// from Settings (Medium and Bold by default). Ultra Modern keeps its 12pt medium labels.
    var headerLabelFont: NSFont {
        guard isModern else { return .systemFont(ofSize: 12, weight: .medium) }
        let size = CGFloat(settings.headerLabelSize.fontSize)
        let bold = settings.headerLabelWeight != .regular
        if isClassic, let lucida = NSFont(name: bold ? "LucidaGrande-Bold" : "LucidaGrande", size: size) { return lucida }
        switch settings.headerLabelWeight {
        case .regular: return .systemFont(ofSize: size)
        case .semibold: return .systemFont(ofSize: size, weight: .semibold)
        case .bold: return .systemFont(ofSize: size, weight: .bold)
        }
    }

    /// The lines beside those labels follow the same size (regular weight).
    var headerValueFont: NSFont { isModern ? uiFont(size: CGFloat(settings.headerLabelSize.fontSize)) : .systemFont(ofSize: 12) }

    /// Section-header font in the sidebar (Modern flat): small caps-style caption.
    var sectionHeaderFont: NSFont { .systemFont(ofSize: max(10, listFontSize - 2), weight: .semibold) }
}

/// A 1pt line that follows the theme (replaces `NSBox` separators).
final class HairlineView: NSView {
    private let token: Token
    private var observer: NSObjectProtocol?
    /// Draws nothing (and takes no height) in Ultra Modern, whose layout has no such line.
    var modernOnly = false

    init(token: Token = .chromeBorder) {
        self.token = token
        super.init(frame: .zero)
        setContentHuggingPriority(.required, for: .vertical)
        observer = NotificationCenter.default.addObserver(forName: .xmAppearanceChanged, object: nil, queue: .main) { [weak self] _ in
            self?.invalidateIntrinsicContentSize()
            self?.needsDisplay = true
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit { if let observer { NotificationCenter.default.removeObserver(observer) } }

    override var intrinsicContentSize: NSSize {
        NSSize(width: NSView.noIntrinsicMetric, height: modernOnly && !Theme.shared.isModern ? 0 : 1)
    }

    override func draw(_ dirtyRect: NSRect) {
        Theme.shared.color(token).setFill()
        bounds.fill()
    }
}

/// A plain view with a themed background colour (re-resolved on appearance and theme changes).
final class ThemedBackgroundView: NSView {
    var token: Token { didSet { refresh() } }
    private var observer: NSObjectProtocol?

    init(token: Token) {
        self.token = token
        super.init(frame: .zero)
        wantsLayer = true
        observer = NotificationCenter.default.addObserver(forName: .xmAppearanceChanged, object: nil, queue: .main) { [weak self] _ in
            self?.refresh()
        }
        refresh()
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit { if let observer { NotificationCenter.default.removeObserver(observer) } }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        refresh()
    }

    private func refresh() {
        let color = Theme.shared.color(token)
        effectiveAppearance.performAsCurrentDrawingAppearance { layer?.backgroundColor = color.cgColor }
    }
}

private extension NSColor {
    convenience init(_ rgb: RGB) {
        self.init(srgbRed: rgb.r, green: rgb.g, blue: rgb.b, alpha: rgb.a)
    }
}

extension NSColor {
    /// Bridges the pure palette values to AppKit (used by the icon and scroller drawing).
    static func xm(_ rgb: RGB) -> NSColor { NSColor(rgb) }
}
