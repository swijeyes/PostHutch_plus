// The Preferences window: a tab view controller whose tabs host the SwiftUI preference views, switched from a
// toolbar of icon-and-label buttons (the selected one shown recessed, as in the agreed mockup). The buttons are
// the same `ToolbarButton`s as the main window's. (A SwiftUI TabView drew its tab bar up into the title bar on
// current macOS, and the system toolbar-style tabs draw glass bezels.)
import AppKit
import SwiftUI

@MainActor
final class PreferencesWindowController: NSWindowController, NSToolbarDelegate {
    static var contentSize = NSSize(width: 720, height: 560)

    /// The tabs in order.
    enum Tab: Int, CaseIterable { case accounts, appearance, composing, filters, notifications, keys }

    private var tabs: NSTabViewController { contentViewController as! NSTabViewController } // swiftlint:disable:this force_cast
    private let toolbar = NSToolbar(identifier: "PosthutchPreferencesToolbar")
    private var buttons: [Tab: ToolbarButton] = [:]

    private static func id(_ tab: Tab) -> NSToolbarItem.Identifier { NSToolbarItem.Identifier("prefs.\(tab.rawValue)") }

    private static func title(_ tab: Tab) -> String {
        switch tab {
        case .accounts: return String(localized: "Accounts")
        case .appearance: return String(localized: "Appearance")
        case .composing: return String(localized: "Composing")
        case .filters: return String(localized: "Filters")
        case .notifications: return String(localized: "Notifications")
        case .keys: return String(localized: "Keys")
        }
    }

    /// The mockup's artwork for the four tabs it draws; the other two get matching coloured symbols.
    private static func icon(_ tab: Tab) -> NSImage {
        let size = ToolbarButton.iconSize
        switch tab {
        case .accounts: return MockupArt.image("t-acct", size: size) ?? NSImage()
        case .appearance: return MockupArt.image("t-look", size: size) ?? NSImage()
        case .composing: return MockupArt.image("t-cmp", size: size) ?? NSImage()
        case .filters: return MockupArt.image("t-filt", size: size) ?? NSImage()
        case .notifications: return symbol("bell.fill", [NSColor(srgbRed: 0.91, green: 0.64, blue: 0.23, alpha: 1)], size)
        case .keys: return symbol("keyboard.fill", [NSColor(srgbRed: 0.42, green: 0.47, blue: 0.55, alpha: 1)], size)
        }
    }

    private static func symbol(_ name: String, _ colors: [NSColor], _ size: CGFloat) -> NSImage {
        let config = NSImage.SymbolConfiguration(pointSize: size * 0.8, weight: .regular).applying(.init(paletteColors: colors))
        let image = NSImage(systemSymbolName: name, accessibilityDescription: nil)?.withSymbolConfiguration(config) ?? NSImage()
        image.isTemplate = false
        return image
    }

    func select(_ tab: Tab) {
        guard tabs.tabViewItems.indices.contains(tab.rawValue) else { return }
        tabs.selectedTabViewItemIndex = tab.rawValue
        for (t, b) in buttons { b.isOn = t == tab }
    }

    convenience init() {
        let window = NSWindow(contentViewController: Self.makeTabController())
        window.title = String(localized: "Settings")
        window.styleMask = [.titled, .closable]
        window.toolbarStyle = .preference
        // New name: a frame saved by the old TabView layout must not be restored.
        window.setFrameAutosaveName("PosthutchPreferencesTabs")
        self.init(window: window)
        toolbar.delegate = self
        toolbar.displayMode = .iconOnly
        window.toolbar = toolbar
        NotificationCenter.default.addObserver(self, selector: #selector(applyLook), name: .xmAppearanceChanged, object: nil)
        applyLook()
        select(.accounts)
    }

    @objc private func applyLook() {
        guard let window else { return }
        window.titlebarAppearsTransparent = Theme.shared.isModern
        ChromeBackground.apply(to: window, enabled: Theme.shared.isModern)
    }

    static func makeTabController() -> NSTabViewController {
        let tabs = NSTabViewController()
        tabs.tabStyle = .unspecified
        func add<V: View>(_ tab: Tab, _ view: V) {
            let host = NSHostingController(
                rootView: view.environmentObject(AppModel.shared).frame(width: contentSize.width, height: contentSize.height)
                    .background(Color(nsColor: Theme.shared.color(.chromeBg))))
            host.title = String(localized: "Settings")
            host.preferredContentSize = contentSize
            let item = NSTabViewItem(viewController: host)
            item.label = title(tab)
            tabs.addTabViewItem(item)
        }
        add(.accounts, AccountsPreferencesView())
        add(.appearance, AppearancePreferencesView())
        add(.composing, ComposingPreferencesView())
        add(.filters, FiltersPreferencesView())
        add(.notifications, NotificationsPreferencesView())
        add(.keys, KeysPreferencesView())
        return tabs
    }

    // MARK: Toolbar

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [.flexibleSpace] + Tab.allCases.map(Self.id) + [.flexibleSpace]
    }

    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] { toolbarDefaultItemIdentifiers(toolbar) }

    func toolbar(_ toolbar: NSToolbar, itemForItemIdentifier itemIdentifier: NSToolbarItem.Identifier, willBeInsertedIntoToolbar flag: Bool) -> NSToolbarItem? {
        guard let tab = Tab.allCases.first(where: { Self.id($0) == itemIdentifier }) else { return nil }
        let title = Self.title(tab)
        let button = ToolbarButton(title: title, icon: Self.icon(tab), identifier: "PreferencesTab.\(title)")
        button.isOn = tabs.selectedTabViewItemIndex == tab.rawValue
        button.target = self
        button.action = #selector(tabClicked(_:))
        button.tag = tab.rawValue
        buttons[tab] = button
        let item = NSToolbarItem(itemIdentifier: itemIdentifier)
        item.view = button
        item.label = title
        item.isBordered = false
        return item
    }

    @objc private func tabClicked(_ sender: ToolbarButton) {
        guard let tab = Tab(rawValue: sender.tag) else { return }
        select(tab)
    }
}
