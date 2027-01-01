import AppKit

/// Application delegate: starts the core, builds the menus, opens the main
/// window, and shows the setup wizard on first run.
final class AppDelegate: NSObject, NSApplicationDelegate, NSMenuItemValidation {
    private var mainWindowController: MainWindowController?
    private var preferences: PreferencesWindowController?

    @MainActor
    func applicationDidFinishLaunching(_ notification: Notification) {
        // Restore pre-rebrand XMailPlus preferences before Theme.shared or AppModel reads UserDefaults.
        LegacyMigration.migratePreferences(defaults: .standard)
        do {
            AppModel.shared = try AppModel()
        } catch {
            NSLog("%@", "core open failed: \(Describe.error(error)) / \(error)")
            let alert = NSAlert()
            alert.alertStyle = .critical
            alert.messageText = String(localized: "\(displayName()) could not open its mail store")
            alert.informativeText = Describe.error(error)
            alert.runModal()
            NSApp.terminate(nil)
            return
        }
        #if DEBUG
        // UI tests only: with a throwaway data dir (-XMUITestDataDir) and
        // -XMUITestSeedPop3, create a POP3 account on a refused loopback port
        // so the main window has folders without any mail server.
        if UserDefaults.standard.string(forKey: "XMUITestDataDir") != nil, UserDefaults.standard.bool(forKey: "XMUITestSeedPop3") {
            let core = AppModel.shared.core
            Task { @MainActor in
                let server = ServerSettings(host: "127.0.0.1", port: 1, security: .implicitTls, username: "uitest", pinnedCertSha256: nil)
                let config = AccountConfig(kind: .pop3, email: "uitest@example.com", displayName: "UI Test", accountName: nil, incoming: server, smtp: nil, pop3Retention: .never)
                if ((try? core.listAccounts()) ?? []).isEmpty { _ = try? await core.addAccount(config: config, password: "unused") }
                finishLaunching()
            }
            return
        }
        #endif
        finishLaunching()
    }

    @MainActor
    private func finishLaunching() {
        Theme.shared.apply()
        let controller = MainWindowController()
        mainWindowController = controller
        buildMainMenu(mover: controller)
        controller.showWindow(nil)
        NSApp.activate(ignoringOtherApps: true)
        AppModel.shared.start()
        #if DEBUG
        if let name = SnapshotRunner.requestedName {
            Task { @MainActor in
                try? await Task.sleep(nanoseconds: 1_500_000_000)
                await SnapshotRunner.run(name: name, main: controller)
            }
            return
        }
        #endif
        if AppModel.shared.accounts.isEmpty, ((try? AppModel.shared.core.listAccounts()) ?? []).isEmpty {
            controller.presentWizard()
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    /// File > New Message works from any window.
    @MainActor
    @objc func newMessage(_ sender: Any?) {
        ComposeCoordinator.shared.newMessage(accountId: mainWindowController?.currentAccountId, window: NSApp.keyWindow)
    }

    @MainActor
    @objc func showPreferences(_ sender: Any?) { showPreferences(tab: nil) }

    /// Opens Settings, on a given tab when asked (the mailbox gear menu).
    @MainActor
    func showPreferences(tab: PreferencesWindowController.Tab?) {
        if preferences == nil { preferences = PreferencesWindowController() }
        if let tab { preferences?.select(tab) }
        preferences?.showWindow(nil)
        preferences?.window?.makeKeyAndOrderFront(nil)
    }

    // MARK: - View menu (layout settings)

    @MainActor @objc func setReadingPane(_ sender: NSMenuItem) { Theme.shared.update { $0.readingPane = sender.tag == 0 ? .right : .below } }
    @MainActor @objc func setSidebarContent(_ sender: NSMenuItem) { Theme.shared.update { $0.sidebarContent = sender.tag == 0 ? .byAccount : .withSmartMailboxes } }
    @MainActor @objc func setUnreadStyle(_ sender: NSMenuItem) { Theme.shared.update { $0.unreadCounts = sender.tag == 0 ? .pills : .plain } }

    @MainActor
    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        let s = Theme.shared.settings
        switch item.action {
        case #selector(setReadingPane(_:))?: item.state = (s.readingPane == .right) == (item.tag == 0) ? .on : .off
        case #selector(setSidebarContent(_:))?: item.state = (s.sidebarContent == .byAccount) == (item.tag == 0) ? .on : .off
        case #selector(setUnreadStyle(_:))?: item.state = (s.unreadCounts == .pills) == (item.tag == 0) ? .on : .off
        default: break
        }
        return true
    }

    // MARK: - Menu

    @MainActor
    private func buildMainMenu(mover: MainWindowController) {
        let name = displayName()
        let mainMenu = NSMenu()

        func add(_ menu: NSMenu, _ title: String, _ action: Selector?, _ key: String = "",
                 _ mods: NSEvent.ModifierFlags = [.command], target: AnyObject? = nil, enabled: Bool = true) {
            let item = menu.addItem(withTitle: title, action: enabled ? action : nil, keyEquivalent: key)
            item.keyEquivalentModifierMask = key.isEmpty ? [] : mods
            item.target = target
        }
        func submenu(_ title: String) -> NSMenu {
            let item = NSMenuItem()
            mainMenu.addItem(item)
            let menu = NSMenu(title: title)
            item.submenu = menu
            return menu
        }

        let app = submenu(name)
        add(app, String(localized: "About \(name)"), #selector(NSApplication.orderFrontStandardAboutPanel(_:)))
        app.addItem(.separator())
        add(app, String(localized: "Settings..."), #selector(showPreferences(_:)), ",", target: self)
        app.addItem(.separator())
        add(app, String(localized: "Hide \(name)"), #selector(NSApplication.hide(_:)), "h")
        add(app, String(localized: "Quit \(name)"), #selector(NSApplication.terminate(_:)), "q")

        let file = submenu(String(localized: "File"))
        add(file, String(localized: "New Message"), #selector(newMessage(_:)), "n", target: self)
        add(file, String(localized: "Add Account..."), #selector(MainWindowController.addAccount(_:)), "")
        add(file, String(localized: "Get Mail"), #selector(MainWindowController.syncNow(_:)), "n", [.command, .shift])
        file.addItem(.separator())
        add(file, String(localized: "Close Window"), #selector(NSWindow.performClose(_:)), "w")

        let edit = submenu(String(localized: "Edit"))
        add(edit, String(localized: "Undo"), NSSelectorFromString("undo:"), "z")
        edit.addItem(.separator())
        add(edit, String(localized: "Cut"), #selector(NSText.cut(_:)), "x")
        add(edit, String(localized: "Copy"), #selector(NSText.copy(_:)), "c")
        add(edit, String(localized: "Paste"), #selector(NSText.paste(_:)), "v")
        add(edit, String(localized: "Select All"), #selector(NSResponder.selectAll(_:)), "a")

        let message = submenu(String(localized: "Message"))
        add(message, String(localized: "Mark as Read"), #selector(MainWindowController.markRead(_:)), "u", [.command, .shift])
        add(message, String(localized: "Mark as Unread"), #selector(MainWindowController.markUnread(_:)), "u", [.command, .shift, .option])
        add(message, String(localized: "Flag"), #selector(MainWindowController.flagMessages(_:)), "l", [.command, .shift])
        add(message, String(localized: "Remove Flag"), #selector(MainWindowController.unflagMessages(_:)), "l", [.command, .shift, .option])
        message.addItem(.separator())
        add(message, String(localized: "Archive"), #selector(MainWindowController.archiveMessages(_:)), "e", [.command, .control])
        let move = message.addItem(withTitle: String(localized: "Move To"), action: nil, keyEquivalent: "")
        let moveMenu = NSMenu(title: String(localized: "Move To"))
        moveMenu.delegate = mover
        move.submenu = moveMenu
        add(message, String(localized: "Delete"), #selector(MainWindowController.deleteMessages(_:)), String(UnicodeScalar(NSBackspaceCharacter)!), [.command])
        message.addItem(.separator())
        // Not built yet; listed so the gaps are visible rather than hidden.
        add(message, String(localized: "View Source"), nil, enabled: false)

        let mailbox = submenu(String(localized: "Mailbox"))
        add(mailbox, String(localized: "New Folder..."), nil, enabled: false)
        add(mailbox, String(localized: "Search..."), #selector(MainWindowController.focusSearch(_:)), "f")

        let view = submenu(String(localized: "View"))
        add(view, String(localized: "Show Mailboxes"), #selector(MainWindowController.toggleMailboxes(_:)), "m", [.command, .shift])
        add(view, String(localized: "Threaded"), #selector(MainWindowController.toggleThreaded(_:)), "t", [.command, .control])
        view.addItem(.separator())
        func choice(_ title: String, in menu: NSMenu, _ action: Selector, _ tag: Int, _ key: String = "", _ mods: NSEvent.ModifierFlags = [.command]) {
            let item = menu.addItem(withTitle: title, action: action, keyEquivalent: key)
            item.keyEquivalentModifierMask = key.isEmpty ? [] : mods
            item.target = self
            item.tag = tag
        }
        func submenu(of parent: NSMenu, _ title: String) -> NSMenu {
            let item = parent.addItem(withTitle: title, action: nil, keyEquivalent: "")
            let menu = NSMenu(title: title)
            item.submenu = menu
            return menu
        }
        let pane = submenu(of: view, String(localized: "Reading Pane"))
        choice(String(localized: "Right of List"), in: pane, #selector(setReadingPane(_:)), 0, "1", [.command, .option])
        choice(String(localized: "Below List"), in: pane, #selector(setReadingPane(_:)), 1, "2", [.command, .option])
        let sidebar = submenu(of: view, String(localized: "Sidebar"))
        choice(String(localized: "By Account"), in: sidebar, #selector(setSidebarContent(_:)), 0)
        choice(String(localized: "With Smart Mailboxes"), in: sidebar, #selector(setSidebarContent(_:)), 1)
        let counts = submenu(of: view, String(localized: "Unread Counts"))
        choice(String(localized: "As Pills"), in: counts, #selector(setUnreadStyle(_:)), 0)
        choice(String(localized: "Plain"), in: counts, #selector(setUnreadStyle(_:)), 1)
        view.addItem(.separator())
        // Zoom acts on the key window only (a message window, the reading pane, or a compose window).
        add(view, String(localized: "Zoom In"), NSSelectorFromString("zoomInContent:"), "+", [.command])
        add(view, String(localized: "Zoom Out"), NSSelectorFromString("zoomOutContent:"), "-", [.command])
        add(view, String(localized: "Actual Size"), NSSelectorFromString("zoomActualSize:"), "0", [.command])

        // The list handles "?" itself while it has focus; no key equivalent here,
        // so typing "?" in a text field never opens the sheet.
        let help = submenu(String(localized: "Help"))
        add(help, String(localized: "Keyboard Shortcuts"), #selector(MainWindowController.showCheatSheet(_:)), "")
        NSApp.helpMenu = help

        let window = submenu(String(localized: "Window"))
        add(window, String(localized: "Minimize"), #selector(NSWindow.performMiniaturize(_:)), "m")
        add(window, String(localized: "Zoom"), #selector(NSWindow.performZoom(_:)))
        window.addItem(.separator())
        add(window, String(localized: "Outbox and Drafts..."), #selector(MainWindowController.showOutbox(_:)), "o", [.command, .option])

        NSApp.mainMenu = mainMenu
        NSApp.windowsMenu = window
    }
}
