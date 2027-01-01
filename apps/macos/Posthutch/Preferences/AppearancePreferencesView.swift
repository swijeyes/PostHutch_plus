// Settings > Appearance: theme, mode, scroll bars, unread counts, text size, toolbar, layout and zoom. Every change
// applies live through `Theme.shared` (no relaunch) and is saved.
import AppKit
import SwiftUI

struct AppearancePreferencesView: View {
    @State private var settings = Theme.shared.settings
    @Environment(\.colorScheme) private var scheme

    private func change(_ edit: @escaping (inout AppearanceSettings) -> Void) {
        Theme.shared.update(edit)
        settings = Theme.shared.settings
    }

    var body: some View {
        ScrollView { content }
            .background(Color(nsColor: Theme.shared.color(.chromeBg)))
            .themedScrollers()
            .onReceive(NotificationCenter.default.publisher(for: .xmAppearanceChanged)) { _ in settings = Theme.shared.settings }
    }

    private var content: some View {
        VStack(alignment: .leading, spacing: 18) {
            Grid(alignment: .topLeading, horizontalSpacing: 14, verticalSpacing: 14) {
                GridRow {
                    label("Theme")
                    Picker("Theme", selection: Binding(get: { settings.theme }, set: { v in change { $0.theme = v } })) {
                        Text("Modern flat").tag(ThemeChoice.modernFlat)
                        Text("Classic App").tag(ThemeChoice.classicApp)
                        Text("Ultra Modern").tag(ThemeChoice.ultraModern)
                    }
                    .pickerStyle(.radioGroup).horizontalRadioGroupLayout().labelsHidden()
                    .accessibilityLabel(String(localized: "Theme"))
                }
                GridRow {
                    label("Drawer side")
                    VStack(alignment: .leading, spacing: 5) {
                        Picker("Drawer side", selection: Binding(get: { settings.drawerSide }, set: { v in change { $0.drawerSide = v } })) {
                            Text("Left").tag(DrawerSide.left)
                            Text("Right").tag(DrawerSide.right)
                        }
                        .pickerStyle(.radioGroup).horizontalRadioGroupLayout().labelsHidden()
                        .accessibilityLabel(String(localized: "Drawer side"))
                        .disabled(settings.theme != .classicApp)
                        .opacity(settings.theme == .classicApp ? 1 : 0.45)
                        if settings.theme != .classicApp { caption("The mailboxes drawer belongs to the Classic App theme.") }
                    }
                }
                GridRow {
                    label("Mode")
                    WidePopup(items: [(String(localized: "Light"), ModeChoice.light), (String(localized: "Dark"), .dark), (String(localized: "Match System"), .system)],
                              selection: Binding(get: { settings.mode }, set: { v in change { $0.mode = v } }), accessibilityLabel: String(localized: "Mode"))
                }
                GridRow {
                    label("Folder icons")
                    VStack(alignment: .leading, spacing: 5) {
                        Picker("Folder icons", selection: Binding(get: { settings.folderIcons }, set: { v in change { $0.folderIcons = v } })) {
                            Text("Flat").tag(FolderIconSet.flat)
                            Text("Classic").tag(FolderIconSet.classic)
                            Text("Heritage").tag(FolderIconSet.heritage)
                        }
                        .pickerStyle(.radioGroup).horizontalRadioGroupLayout().labelsHidden()
                        .accessibilityLabel(String(localized: "Folder icons"))
                        .disabled(settings.theme == .ultraModern)
                        .opacity(settings.theme == .ultraModern ? 0.45 : 1)
                        caption(settings.theme == .ultraModern
                                ? "Ultra Modern keeps the system SF Symbols."
                                : "Remembered for each theme. Defaults: Heritage in Classic App, Flat in Modern flat. Right-click any custom folder to set its colour.")
                    }
                }
                GridRow {
                    label("Scroll bars")
                    VStack(alignment: .leading, spacing: 6) {
                        HStack(spacing: 12) {
                            WidePopup(items: [(String(localized: "Blue Gel"), ScrollBarStyle.aqua), (String(localized: "Neutral Grey"), .graphite), (String(localized: "Flat"), .flat)],
                                      selection: Binding(get: { settings.scrollStyle }, set: { v in change { $0.scrollStyle = v } }), accessibilityLabel: String(localized: "Scroll bar style"))
                            WidePopup(items: [(String(localized: "Arrows together"), ScrollArrowPlacement.together), (String(localized: "Arrows at each end"), .split)],
                                      selection: Binding(get: { settings.scrollArrows }, set: { v in change { $0.scrollArrows = v } }), accessibilityLabel: String(localized: "Scroll bar arrows"))
                        }
                        .disabled(settings.theme == .ultraModern)
                        .opacity(settings.theme == .ultraModern ? 0.45 : 1)
                        if settings.scrollStyle == .flat, settings.theme != .ultraModern {
                            HStack(spacing: 10) {
                                ForEach(ScrollWeight.allCases, id: \.self) { weight in
                                    ScrollSwatch(weight: weight, selected: settings.scrollWeight == weight, dark: scheme == .dark) {
                                        change { $0.scrollWeight = weight }
                                    }
                                }
                            }
                        }
                        caption(settings.theme == .ultraModern ? "Ultra Modern keeps the system scroll bars."
                                : settings.scrollStyle == .flat ? "Flat bars use the weight below for the knob and arrow buttons."
                                : "The knob and arrow buttons share the same colour.")
                    }
                }
                GridRow {
                    label("List columns")
                    VStack(alignment: .leading, spacing: 5) {
                        Picker("List columns", selection: Binding(get: { settings.columnOverflow }, set: { v in change { $0.columnOverflow = v } })) {
                            Text("Scroll horizontally").tag(ColumnOverflowMode.scroll)
                            Text("Auto-fit before scrolling").tag(ColumnOverflowMode.fitThenScroll)
                        }
                        .pickerStyle(.radioGroup).horizontalRadioGroupLayout().labelsHidden()
                        .accessibilityLabel(String(localized: "List columns"))
                        caption("Scroll horizontally keeps column widths and shows a horizontal scroll bar when columns overflow. Auto-fit trims Subject and From first so Date stays visible on narrower screens.")
                    }
                }
                GridRow {
                    label("Unread counts")
                    VStack(alignment: .leading, spacing: 6) {
                        Picker("Unread counts", selection: Binding(get: { settings.unreadCounts }, set: { v in change { $0.unreadCounts = v } })) {
                            Text("Pills").tag(UnreadCountStyle.pills)
                            Text("Plain").tag(UnreadCountStyle.plain)
                        }
                        .pickerStyle(.radioGroup).horizontalRadioGroupLayout().labelsHidden()
                        .accessibilityLabel(String(localized: "Unread counts"))
                        HStack(spacing: 10) {
                            countPreview
                            caption("Shown next to mailboxes in the sidebar and drawer.")
                        }
                    }
                }
                GridRow {
                    label("Text size")
                    HStack(spacing: 12) {
                        Picker("Text size", selection: Binding(get: { settings.textSize }, set: { v in change { $0.textSize = v } })) {
                            Text("Small").tag(TextSizeChoice.small)
                            Text("Medium").tag(TextSizeChoice.medium)
                            Text("Large").tag(TextSizeChoice.large)
                            Text("X-Large").tag(TextSizeChoice.extraLarge)
                        }
                        .labelsHidden().frame(width: 150)
                        .accessibilityLabel(String(localized: "Text size"))
                        caption("Message list and sidebar")
                    }
                }
                GridRow {
                    label("Header labels")
                    VStack(alignment: .leading, spacing: 5) {
                        HStack(spacing: 12) {
                            Picker("Size", selection: Binding(get: { settings.headerLabelSize }, set: { v in change { $0.headerLabelSize = v } })) {
                                Text("Small").tag(HeaderLabelSize.small)
                                Text("Medium").tag(HeaderLabelSize.medium)
                                Text("Large").tag(HeaderLabelSize.large)
                            }
                            .labelsHidden().frame(width: 150).accessibilityLabel(String(localized: "Header label size"))
                            Picker("Weight", selection: Binding(get: { settings.headerLabelWeight }, set: { v in change { $0.headerLabelWeight = v } })) {
                                Text("Regular").tag(HeaderLabelWeight.regular)
                                Text("Semibold").tag(HeaderLabelWeight.semibold)
                                Text("Bold").tag(HeaderLabelWeight.bold)
                            }
                            .labelsHidden().frame(width: 150).accessibilityLabel(String(localized: "Header label weight"))
                        }
                        .disabled(settings.theme == .ultraModern)
                        .opacity(settings.theme == .ultraModern ? 0.45 : 1)
                        caption(settings.theme == .ultraModern ? "Header labels apply to Modern flat and Classic App."
                                : "From, To, Date and other labels above a message.")
                    }
                }
                GridRow {
                    label("Toolbar")
                    VStack(alignment: .leading, spacing: 5) {
                        Picker("Toolbar", selection: Binding(get: { settings.toolbarLayout }, set: { v in change { $0.toolbarLayout = v } })) {
                            Text("Track sidebar").tag(ToolbarLayout.trackSidebar)
                            Text("One run").tag(ToolbarLayout.oneRun)
                        }
                        .pickerStyle(.radioGroup).horizontalRadioGroupLayout().labelsHidden()
                        .accessibilityLabel(String(localized: "Toolbar"))
                        .disabled(settings.theme != .modernFlat)
                        .opacity(settings.theme == .modernFlat ? 1 : 0.45)
                        caption("Track sidebar keeps Get Mail and Compose above the sidebar, and the other buttons start at the message list. Modern flat only.")
                    }
                }
                GridRow { groupHeading("Layout") }
                GridRow {
                    label("Reading pane")
                    VStack(alignment: .leading, spacing: 5) {
                        WidePopup(items: [(String(localized: "Right of list (3 columns)"), ReadingPane.right), (String(localized: "Below list"), .below)],
                                  selection: Binding(get: { settings.readingPane }, set: { v in change { $0.readingPane = v } }), accessibilityLabel: String(localized: "Reading pane"))
                        (Text("Remembered for each theme. Defaults: ") + Text("Right").foregroundColor(.primary) + Text(" in Modern flat, ")
                            + Text("Below list").foregroundColor(.primary) + Text(" in Classic App."))
                            .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
                    }
                }
                GridRow {
                    label("Sidebar")
                    Picker("Sidebar", selection: Binding(get: { settings.sidebarContent }, set: { v in change { $0.sidebarContent = v } })) {
                        Text("By account").tag(SidebarContent.byAccount)
                        Text("Accounts and Smart Mailboxes").tag(SidebarContent.withSmartMailboxes)
                    }
                    .pickerStyle(.radioGroup).horizontalRadioGroupLayout().labelsHidden()
                    .accessibilityLabel(String(localized: "Sidebar"))
                }
                GridRow { groupHeading("Zoom") }
                GridRow {
                    label("Messages")
                    VStack(alignment: .leading, spacing: 5) {
                        zoomPicker("Messages zoom", settings.messageZoom) { v in change { $0.messageZoom = v } }
                        caption("Reading pane and message windows.")
                    }
                }
                GridRow {
                    label("Compose")
                    VStack(alignment: .leading, spacing: 5) {
                        zoomPicker("Compose zoom", settings.composeZoom) { v in change { $0.composeZoom = v } }
                        caption("New messages, replies and forwards.")
                        zoomFootnote.padding(.top, 6)
                    }
                }
            }
            Spacer(minLength: 0)
        }
        .padding(.horizontal, 26).padding(.vertical, 20)
        .frame(maxWidth: .infinity, alignment: .topLeading)
    }

    private func caption(_ key: LocalizedStringKey) -> some View {
        Text(key).font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
    }

    /// The live preview of the unread-count style: "INBOX" with a pill or a plain bold number.
    private var countPreview: some View {
        HStack(spacing: 6) {
            Text("INBOX").font(.system(size: 11.5))
            if settings.unreadCounts == .pills {
                Text("3").font(.system(size: 10.5, weight: .bold)).foregroundStyle(.white)
                    .padding(.horizontal, 6).padding(.vertical, 0.5)
                    .background(Capsule().fill(Color(nsColor: Theme.shared.color(.pillBg))))
            } else {
                Text("3").font(.system(size: 11.5, weight: .bold))
            }
        }
        .padding(.horizontal, 6).padding(.vertical, 1)
        .background(RoundedRectangle(cornerRadius: 4).fill(Color(nsColor: Theme.shared.color(.sourceBg))))
        .overlay(RoundedRectangle(cornerRadius: 4).stroke(Color.secondary.opacity(0.35), lineWidth: 1))
        .accessibilityHidden(true)
    }

    /// This display's width in physical pixels, height, and what Automatic zoom resolves to on it.
    private var displayInfo: (w: Int, h: Int, percent: Int) {
        let screen = NSApp.keyWindow?.screen ?? NSScreen.main
        let scale = screen?.backingScaleFactor ?? 1
        let w = Double(screen?.frame.width ?? 0) * Double(scale), h = Double(screen?.frame.height ?? 0) * Double(scale)
        return (Int(w), Int(h), ZoomChoice.automaticPercent(displayPixelWidth: w))
    }

    private func zoomPicker(_ name: String, _ value: ZoomChoice, set: @escaping (ZoomChoice) -> Void) -> some View {
        WidePopup(items: [(String(localized: "Automatic (\(displayInfo.percent)%)"), 0)] + ZoomChoice.steps.map { ("\($0)%", $0) },
                  selection: Binding(get: { value.stored }, set: { set(ZoomChoice(stored: $0)) }), accessibilityLabel: name)
    }

    /// "Automatic is 110% on displays 2K or wider ... This display is W x H pixels, so Automatic is 110%. ..."
    private var zoomFootnote: some View {
        let d = displayInfo
        return (Text("Automatic is 110% on displays 2K or wider and 100% otherwise. This display is \(d.w) \u{00D7} \(d.h) pixels, so Automatic is ")
            + Text("\(d.percent)%").foregroundColor(.primary)
            + Text(". \u{2318}+ and \u{2318}\u{2212} zoom a single window without changing these defaults."))
            .font(.caption).foregroundStyle(.secondary).fixedSize(horizontal: false, vertical: true)
    }

    /// A small group heading with a rule, spanning the grid.
    private func groupHeading(_ key: LocalizedStringKey) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Divider()
            Text(key).font(.caption).fontWeight(.bold).foregroundStyle(.secondary).textCase(.uppercase).tracking(0.5)
        }
        .gridCellColumns(2)
        .padding(.top, 4)
    }

    private func label(_ key: LocalizedStringKey) -> some View {
        Text(key).fontWeight(.bold).gridColumnAlignment(.trailing)
    }
}

/// One clickable scroll-bar preview: a flat track, a knob, and the arrow buttons at the weight's fill.
private struct ScrollSwatch: View {
    let weight: ScrollWeight
    let selected: Bool
    let dark: Bool
    let action: () -> Void

    private var name: String {
        switch weight {
        case .lightest: return String(localized: "Lightest")
        case .light: return String(localized: "Light")
        case .medium: return String(localized: "Medium")
        case .solid: return String(localized: "Solid")
        }
    }

    private var p: Palette { Palette.forMode(dark: dark) }

    var body: some View {
        Button(action: action) {
            VStack(spacing: 5) {
                Canvas { ctx, size in
                    let p = Palette.forMode(dark: dark)
                    func color(_ rgb: RGB) -> Color { Color(.sRGB, red: rgb.r, green: rgb.g, blue: rgb.b, opacity: rgb.a) }
                    let track = ScrollerColors.track(dark: dark)
                    let barWidth: CGFloat = 16, x = (size.width - barWidth) / 2
                    ctx.fill(Path(CGRect(x: x, y: 4, width: barWidth, height: size.height - 8)), with: .color(color(track.fill[1].color)))
                    ctx.fill(Path(roundedRect: CGRect(x: x + 2, y: 8, width: barWidth - 4, height: 24), cornerRadius: 6), with: .color(color(ScrollerColors.flatKnob(p))))
                    let fill = color(p.scrollFill(weight)), glyph = color(p.scrollGlyph(weight))
                    for i in 0..<2 {
                        let r = CGRect(x: x, y: size.height - 4 - barWidth * CGFloat(2 - i), width: barWidth, height: barWidth)
                        ctx.fill(Path(r), with: .color(fill))
                        var tri = Path()
                        if i == 0 { tri.move(to: CGPoint(x: r.midX, y: r.midY - 3)); tri.addLine(to: CGPoint(x: r.midX - 3.5, y: r.midY + 3)); tri.addLine(to: CGPoint(x: r.midX + 3.5, y: r.midY + 3)) }
                        else { tri.move(to: CGPoint(x: r.midX, y: r.midY + 3)); tri.addLine(to: CGPoint(x: r.midX - 3.5, y: r.midY - 3)); tri.addLine(to: CGPoint(x: r.midX + 3.5, y: r.midY - 3)) }
                        tri.closeSubpath()
                        ctx.fill(tri, with: .color(glyph))
                    }
                }
                .frame(width: 44, height: 70)
                Text(name).font(.caption).fontWeight(selected ? .semibold : .regular).foregroundStyle(selected ? .primary : .secondary)
            }
            .padding(6)
            .background(RoundedRectangle(cornerRadius: 8).fill(Color(nsColor: .controlBackgroundColor)))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(selected ? Color(.sRGB, red: p[.accent].r, green: p[.accent].g, blue: p[.accent].b) : Color.secondary.opacity(0.35), lineWidth: selected ? 2 : 1))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(String(localized: "Scroll bar style \(name)"))
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// A pop-up button that fills the width it is given (a SwiftUI menu Picker keeps its natural width on macOS).
struct WidePopup<Value: Hashable>: NSViewRepresentable {
    let items: [(title: String, value: Value)]
    @Binding var selection: Value
    var accessibilityLabel: String

    func makeNSView(context: Context) -> NSPopUpButton {
        let button = NSPopUpButton(frame: .zero, pullsDown: false)
        button.target = context.coordinator
        button.action = #selector(Coordinator.changed(_:))
        button.setContentHuggingPriority(.defaultLow, for: .horizontal)
        button.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        button.setAccessibilityLabel(accessibilityLabel)
        return button
    }

    func updateNSView(_ button: NSPopUpButton, context: Context) {
        context.coordinator.parent = self
        if button.itemTitles != items.map(\.title) {
            button.removeAllItems()
            button.addItems(withTitles: items.map(\.title))
        }
        if let index = items.firstIndex(where: { $0.value == selection }) { button.selectItem(at: index) }
    }

    func sizeThatFits(_ proposal: ProposedViewSize, nsView: NSPopUpButton, context: Context) -> CGSize? {
        CGSize(width: proposal.width ?? nsView.intrinsicContentSize.width, height: nsView.intrinsicContentSize.height)
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    final class Coordinator: NSObject {
        var parent: WidePopup
        init(_ parent: WidePopup) { self.parent = parent }
        @objc func changed(_ sender: NSPopUpButton) {
            let i = sender.indexOfSelectedItem
            if parent.items.indices.contains(i) { parent.selection = parent.items[i].value }
        }
    }
}
