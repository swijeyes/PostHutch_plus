// Debug-only offscreen renderer behind `just snapshots`. Launched with
// `-XMSnapshotDir <name>` (plus the UI-test data-dir hooks), it lays out the
// main window, Settings > Appearance, the compose window and an icon sheet for
// each theme variant, writes PNGs into the app's temporary directory (the app is
// sandboxed), and quits. Compiled out of Release builds.
#if DEBUG
import AppKit
import SwiftUI

@MainActor
enum SnapshotRunner {
    static var requestedName: String? { UserDefaults.standard.string(forKey: "XMSnapshotDir") }

    /// Where PNGs go: <app temp dir>/<name>. The justfile copies them to build/snapshots.
    static func outputURL(_ name: String) -> URL {
        URL(fileURLWithPath: NSTemporaryDirectory(), isDirectory: true).appendingPathComponent(name, isDirectory: true)
    }

    private static let variants: [(name: String, theme: ThemeChoice, mode: ModeChoice)] = [
        ("modern-light", .modernFlat, .light),
        ("modern-dark", .modernFlat, .dark),
        ("ultra-light", .ultraModern, .light),
        ("ultra-dark", .ultraModern, .dark),
        ("classic-light", .classicApp, .light),
        ("classic-dark", .classicApp, .dark),
    ]

    static func run(name: String, main controller: MainWindowController) async {
        let dir = outputURL(name)
        try? FileManager.default.removeItem(at: dir)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        Theme.shared.persist = false
        guard let mainWindow = controller.window else { NSApp.terminate(nil); return }
        mainWindow.setContentSize(NSSize(width: 1180, height: 700))
        let content = controller.debugContent
        content.list.onSelectionChanged = nil
        content.list.showSamples(sampleRows(), select: 2)

        let compose = await makeCompose()
        let prefs = makePreferences()
        let tabbed = makeTabbedPreferences()
        let special = makeSpecialFolders()
        let sidebarSamples = sampleMailboxes()
        let sampleAccount = AppModel.shared.accounts.first
        let accountsPane = makeAccounts()
        // A named account, so the sidebar, drawer and Settings show the label rather than the email.
        if var named = sampleAccount?.config, let id = sampleAccount?.id {
            named.accountName = "Home"
            try? await AppModel.shared.updateAccount(id, config: named, password: nil)
        }

        for v in variants {
            Theme.shared.update { $0.theme = v.theme; $0.mode = v.mode; $0.scrollWeight = .light; $0.textSize = .medium; $0.readingPaneByTheme = [:]
                $0.scrollStyle = .aqua; $0.scrollArrows = .together; $0.unreadCounts = .pills; $0.toolbarLayout = .trackSidebar; $0.sidebarContent = .byAccount
                $0.messageZoom = .automatic; $0.composeZoom = .automatic; $0.headerLabelSize = .medium; $0.headerLabelWeight = .bold }
            await settle()
            await populate(content, sampleAccount: sampleAccount, boxes: sidebarSamples, smart: false)
            write(mainWindow, to: dir.appendingPathComponent("main-\(v.name).png"))
            write(accountsPane, to: dir.appendingPathComponent("settings-accounts-\(v.name).png"))
            if let compose { write(compose, to: dir.appendingPathComponent("compose-\(v.name).png")) }
            write(prefs, to: dir.appendingPathComponent("settings-appearance-\(v.name).png"))
            write(tabbed, to: dir.appendingPathComponent("settings-toolbar-\(v.name).png"))
            write(special, to: dir.appendingPathComponent("settings-special-folders-\(v.name).png"))
            // Reading pane the other way round, plain unread counts, and the smart-mailbox sidebar.
            let defaultPane = Theme.shared.settings.readingPane
            Theme.shared.update { $0.readingPane = defaultPane == .right ? .below : .right; $0.unreadCounts = .plain; $0.sidebarContent = .withSmartMailboxes }
            await settle()
            await populate(content, sampleAccount: sampleAccount, boxes: sidebarSamples, smart: true)
            write(mainWindow, to: dir.appendingPathComponent("main-\(v.name)-pane-\(defaultPane == .right ? "below" : "right")-plain-smart.png"))
            Theme.shared.update { $0.readingPane = defaultPane; $0.unreadCounts = .pills; $0.sidebarContent = .byAccount }
            if v.theme == .modernFlat {
                Theme.shared.update { $0.toolbarLayout = .oneRun }
                await settle()
                write(mainWindow, to: dir.appendingPathComponent("main-\(v.name)-toolbar-one-run.png"))
                Theme.shared.update { $0.toolbarLayout = .trackSidebar }
                // Header labels at the non-default settings.
                for (size, weight) in [(HeaderLabelSize.large, HeaderLabelWeight.regular), (.small, .semibold)] {
                    Theme.shared.update { $0.headerLabelSize = size; $0.headerLabelWeight = weight }
                    await settle()
                    write(mainWindow, to: dir.appendingPathComponent("main-\(v.name)-header-labels-\(size.rawValue)-\(weight.rawValue).png"))
                }
                Theme.shared.update { $0.headerLabelSize = .medium; $0.headerLabelWeight = .bold }
                for style in ScrollBarStyle.allCases where style != .aqua {
                    Theme.shared.update { $0.scrollStyle = style; $0.scrollArrows = style == .graphite ? .split : .together }
                    await settle()
                    await populate(content, sampleAccount: sampleAccount, boxes: sidebarSamples, smart: false)
                    write(mainWindow, to: dir.appendingPathComponent("main-\(v.name)-scroll-\(style.rawValue).png"))
                }
                Theme.shared.update { $0.scrollStyle = .aqua; $0.scrollArrows = .together }
            }
            if v.theme == .modernFlat, let sampleAccount {
                // The sidebar with both folder icon sets (and the Settings > Appearance picker, above).
                for set in FolderIconSet.allCases {
                    Theme.shared.update { $0.folderIcons = set }
                    await settle()
                    content.sidebar.debugShowSamples(account: sampleAccount, mailboxes: sidebarSamples, select: 1)
                    await settle()
                    write(mainWindow, to: dir.appendingPathComponent("main-\(v.name)-folders-\(set.rawValue).png"))
                    writeView(content.sidebar.view, to: dir.appendingPathComponent("sidebar-\(v.name)-\(set.rawValue).png"))
                }
                Theme.shared.update { $0.folderIcons = .flat }
            }
            if v.theme == .classicApp {
                await classicShots(v.name, dark: v.mode == .dark, controller: controller, mainWindow: mainWindow, dir: dir, account: sampleAccount)
            }
            // Raw source window: the scroll bar has its own gutter beside the text.
            let raw = MessageSourceWindowController.debugWindow(title: String(localized: "Raw Source"), text: sampleSource())
            raw.window?.setContentSize(NSSize(width: 560, height: 360))
            raw.window?.orderFront(nil)
            keep.append(raw)
            await settle()
            if let w = raw.window { write(w, to: dir.appendingPathComponent("raw-source-\(v.name).png")) }
            raw.window?.orderOut(nil)
            writeIconSheet(to: dir.appendingPathComponent("icons-\(v.name).png"), dark: v.mode == .dark, modern: v.theme == .modernFlat)
        }
        // Text-size and scroll-weight spot checks in Modern flat light.
        Theme.shared.update { $0.theme = .modernFlat; $0.mode = .light; $0.textSize = .extraLarge; $0.scrollWeight = .solid; $0.scrollStyle = .flat }
        await settle()
        await populate(content, sampleAccount: sampleAccount, boxes: sidebarSamples, smart: false)
        write(mainWindow, to: dir.appendingPathComponent("main-modern-light-xlarge-solid.png"))
        print("snapshots written to \(dir.path)")
        NSApp.terminate(nil)
    }

    /// Fills the list, the viewer and the sidebar with synthetic data.
    private static func populate(_ content: MainViewController, sampleAccount: AccountInfo?, boxes: [MailboxInfo], smart: Bool) async {
        content.list.showSamples(sampleRows(), select: 2)
        content.list.debugApplyDefaultWidths()
        content.viewer.debugShow(sampleBody())
        if let sampleAccount {
            // The real INBOX gets the sample's unread count, so the title, the footer and the sidebar read the same number.
            if let inbox = AppModel.shared.mailboxes[sampleAccount.id]?.first(where: { $0.role == .inbox }) {
                AppModel.shared.debugSetUnread(3, mailboxId: inbox.id)
            }
            let infos = [SmartMailboxInfo(kind: .allInboxes, total: 18, unread: 5), SmartMailboxInfo(kind: .flagged, total: 3, unread: 0), SmartMailboxInfo(kind: .unread, total: 5, unread: 5)]
            content.sidebar.debugShowSamples(accounts: [(sampleAccount, boxes)], smart: infos, select: smart ? nil : 1)
        }
        await settle()
        content.sidebar.onCountsChanged?()
        // The web view lays out asynchronously after a resize; show the body again once the panes have settled.
        content.viewer.debugShow(sampleBody())
        await settle()
    }

    private static func sampleSource() -> String {
        var lines = ["Return-Path: <chen.wei@example.net>", "Received: from mail.example.net by mx.example.com; Tue, 3 Nov 2026 09:14:02 +0000",
                     "From: Chen Wei <chen.wei@example.net>", "To: Sam Rivera <you@example.com>", "Subject: Trip photos", "MIME-Version: 1.0",
                     "Content-Type: text/html; charset=utf-8", ""]
        for i in 1...60 { lines.append("<p>Line \(i): a long line of source text that runs towards the scroll bar to show it never overlaps the characters.</p>") }
        return lines.joined(separator: "\n")
    }

    private static func settle() async {
        try? await Task.sleep(nanoseconds: 900_000_000)
    }

    private static func makeCompose() async -> NSWindow? {
        guard let id = AppModel.shared.accounts.first?.id else { return nil }
        let core = AppModel.shared.core
        guard var draft = try? await Task.detached(operation: { try core.newDraft(accountId: id) }).value else { return nil }
        draft.subject = "Quarterly planning notes"
        draft.body = "Hi team,\n\nHere is the agenda for Thursday.\n\n1. Roadmap review\n2. Open questions\n\nThanks,\nAlex\n"
        let controller = ComposeWindowController(draft: draft, cascadeIndex: 0)
        controller.window?.setContentSize(NSSize(width: 640, height: 480))
        controller.window?.orderFront(nil)
        keep.append(controller)
        return controller.window
    }

    private static var keep: [AnyObject] = []

    /// Settings > Accounts with the real model (the seeded account).
    private static func makeAccounts() -> NSWindow {
        let host = NSHostingController(rootView: AccountsPreferencesView().environmentObject(AppModel.shared))
        let window = NSWindow(contentViewController: host)
        window.title = String(localized: "Settings")
        window.styleMask = [.titled, .closable]
        window.orderFront(nil)
        keep.append(window)
        return window
    }

    /// Classic App only: the drawer open on each side and closed, the message window, and the column chooser.
    private static func classicShots(_ name: String, dark: Bool, controller: MainWindowController, mainWindow: NSWindow, dir: URL, account: AccountInfo?) async {
        let content = controller.debugContent
        if let account = AppModel.shared.accounts.first ?? account {
            var work = account
            work.id = 2
            work.config.accountName = "Work"
            content.drawerSidebar.debugShowSamples(accounts: [(account, classicSampleBoxes(account: 1)), (work, classicSampleBoxes(account: 2))], smart: [], select: 102)
        }
        for side in DrawerSide.allCases {
            Theme.shared.update { $0.drawerSide = side }
            await settle()
            content.list.showSamples(sampleRows(), select: 2)
            content.viewer.debugShow(sampleBody())
            await settle()
            if let drawer = controller.debugDrawer {
                writeComposite(main: mainWindow, drawer: drawer.debugContentView, width: drawer.debugWidth, side: side, dark: dark,
                               to: dir.appendingPathComponent("classic-drawer-\(side.rawValue)-open-\(name).png"))
            }
        }
        Theme.shared.update { $0.drawerSide = .right }
        controller.debugDrawer?.setOpen(false, animated: false)
        await settle()
        write(mainWindow, to: dir.appendingPathComponent("classic-drawer-closed-\(name).png"))
        controller.debugDrawer?.setOpen(true, animated: false)
        await settle()
        writeMenu(content.list.debugColumnMenu(), dark: dark, to: dir.appendingPathComponent("classic-column-menu-\(name).png"))
        let message = MessageWindowController(messageId: -1, load: false)
        message.debugShow(sampleBody())
        message.window?.setContentSize(NSSize(width: 760, height: 640))
        message.window?.orderFront(nil)
        keep.append(message)
        await settle()
        if let w = message.window { write(w, to: dir.appendingPathComponent("classic-message-\(name).png")) }
        message.window?.orderOut(nil)
    }

    private static func classicSampleBoxes(account: Int64) -> [MailboxInfo] {
        func box(_ id: Int64, _ path: [String], _ role: MailboxRole, total: UInt64, unread: UInt64 = 0) -> MailboxInfo {
            MailboxInfo(id: id + account * 100, accountId: account, name: path.joined(separator: "/"), path: path, role: role, total: total, unread: unread, sizeBytes: 0, deleted: 0)
        }
        return [box(1, ["Drafts"], .drafts, total: 0), box(2, ["INBOX"], .inbox, total: 12, unread: 3), box(3, ["Sent"], .sent, total: 0),
                box(4, ["Archive"], .archive, total: 38), box(5, ["Trash"], .trash, total: 0), box(6, ["Receipts"], .other, total: 12),
                box(7, ["Family"], .other, total: 4)]
    }

    /// The main window with the drawer panel drawn beside it (the panel is a separate child window).
    private static func writeComposite(main: NSWindow, drawer: NSView, width: CGFloat, side: DrawerSide, dark: Bool, to url: URL) {
        guard let mainView = main.contentView?.superview ?? main.contentView else { return }
        mainView.layoutSubtreeIfNeeded()
        drawer.layoutSubtreeIfNeeded()
        guard let mainRep = mainView.bitmapImageRepForCachingDisplay(in: mainView.bounds),
              let drawerRep = drawer.bitmapImageRepForCachingDisplay(in: drawer.bounds) else { return }
        mainView.cacheDisplay(in: mainView.bounds, to: mainRep)
        drawer.cacheDisplay(in: drawer.bounds, to: drawerRep)
        let mw = mainView.bounds.width, mh = mainView.bounds.height
        let canvas = NSImage(size: NSSize(width: mw + width, height: mh))
        canvas.lockFocus()
        (dark ? NSColor(srgbRed: 0.08, green: 0.09, blue: 0.11, alpha: 1) : NSColor(srgbRed: 0.95, green: 0.95, blue: 0.96, alpha: 1)).setFill()
        NSRect(x: 0, y: 0, width: mw + width, height: mh).fill()
        let mainX: CGFloat = side == .left ? width : 0
        let drawerX: CGFloat = side == .right ? mw : 0
        let topInset = main.frame.height - main.contentLayoutRect.maxY
        let drawerH = max(0, mh - topInset - CGFloat(DrawerGeometry.footerHeight))
        drawerRep.draw(in: NSRect(x: drawerX, y: CGFloat(DrawerGeometry.footerHeight), width: width, height: drawerH))
        mainRep.draw(in: NSRect(x: mainX, y: 0, width: mw, height: mh))
        canvas.unlockFocus()
        if let tiff = canvas.tiffRepresentation, let rep = NSBitmapImageRep(data: tiff) { savePNG(rep, to: url) }
    }

    /// The open column menu cannot be captured offscreen, so its items are drawn as a menu would show them.
    private final class MenuSheet: NSView {
        var items: [NSMenuItem] = []
        var dark = false
        override var isFlipped: Bool { true }
        override func draw(_ dirtyRect: NSRect) {
            (dark ? NSColor(srgbRed: 0.2, green: 0.2, blue: 0.21, alpha: 1) : NSColor(srgbRed: 0.98, green: 0.98, blue: 0.98, alpha: 1)).setFill()
            bounds.fill()
            NSColor.gray.setStroke()
            NSBezierPath(rect: bounds.insetBy(dx: 0.5, dy: 0.5)).stroke()
            for (i, item) in items.enumerated() {
                let y = 6 + CGFloat(i) * 20
                let color: NSColor = item.isEnabled ? (dark ? .white : .black) : .gray
                let attrs: [NSAttributedString.Key: Any] = [.font: NSFont.menuFont(ofSize: 13), .foregroundColor: color]
                if item.state == .on { ("\u{2713}" as NSString).draw(at: NSPoint(x: 10, y: y), withAttributes: attrs) }
                (item.title as NSString).draw(at: NSPoint(x: 28, y: y), withAttributes: attrs)
            }
        }
    }

    private static func writeMenu(_ menu: NSMenu, dark: Bool, to url: URL) {
        let sheet = MenuSheet(frame: NSRect(x: 0, y: 0, width: 200, height: 12 + CGFloat(menu.items.count) * 20))
        sheet.items = menu.items
        sheet.dark = dark
        guard let rep = sheet.bitmapImageRepForCachingDisplay(in: sheet.bounds) else { return }
        sheet.cacheDisplay(in: sheet.bounds, to: rep)
        savePNG(rep, to: url)
    }

    private static func sampleBody() -> MessageBody {
        let me = AddressInfo(name: "Sam Rivera", address: "you@example.com", suspiciousName: false)
        let from = AddressInfo(name: "Chen Wei", address: "chen.wei@example.net", suspiciousName: false)
        // The core's document builder is not exported over FFI and the harness cannot seed a stored message, so this
        // stand-in repeats the base stylesheet's body rule (posthutch-ffi webview.rs BASE_CSS, ADR-0091); keep them in step.
        let css = "html{color-scheme:light dark}body{font:13px/1.4 -apple-system,\"Helvetica Neue\",Helvetica,sans-serif;margin:12px;word-wrap:break-word;overflow-wrap:anywhere}"
        let html = "<!DOCTYPE html><html><head><meta charset=\"utf-8\"><style>\(css)</style></head><body><p>Hi Sam,</p><p>Here are a few photos from the coast walk, plus the route and the receipts for the cabin.</p><p>The trail was muddier than last year, but the view from the lighthouse made up for it. I've marked the turn we missed on the map.</p><p>Chen</p></body></html>"
        return MessageBody(id: -1, subject: "Trip photos", from: [from], to: [me], cc: [], replyTo: [], date: 1_794_000_000, documentHtml: html,
                           isHtml: true, remoteContent: .noneReferenced,
                           attachments: [AttachmentInfo(index: 0, filename: "route.gpx", contentType: "application/gpx+xml", size: 18_400, isInline: false),
                                         AttachmentInfo(index: 1, filename: "cabin-receipt.pdf", contentType: "application/pdf", size: 61_200, isInline: false),
                                         AttachmentInfo(index: 2, filename: "install.command", contentType: "application/x-sh", size: 900, isInline: false)])
    }

    /// Settings with the Appearance tab selected, tall enough to show the whole pane (the real window scrolls).
    private static func makePreferences() -> NSWindow {
        let normal = PreferencesWindowController.contentSize
        PreferencesWindowController.contentSize = NSSize(width: 720, height: 880)
        let controller = PreferencesWindowController()
        PreferencesWindowController.contentSize = normal
        controller.window?.setFrameAutosaveName("")
        controller.select(.appearance)
        controller.window?.orderFront(nil)
        keep.append(controller)
        return controller.window ?? NSWindow()
    }

    /// The Special Folders section on synthetic folders: automatic, a chosen folder, and a refusal message.
    private static func makeSpecialFolders() -> NSWindow {
        let boxes = sampleMailboxes()
        let specials = [
            SpecialFolder(role: .archive, mailboxId: 4, chosen: false, serverMailboxId: 4),
            SpecialFolder(role: .trash, mailboxId: 12, chosen: true, serverMailboxId: 6),
            SpecialFolder(role: .junk, mailboxId: nil, chosen: false, serverMailboxId: nil),
        ]
        let errors: [MailboxRole: String] = [.junk: SpecialFolderLogic.refusal(role: .junk, target: boxes.first { $0.id == 4 })]
        let view = Form { Section("Special Folders") { SpecialFoldersContent(boxes: boxes, specials: specials, errors: errors, onChoose: { _, _ in }) } }
            .formStyle(.grouped).frame(width: 520, height: 330)
        let window = NSWindow(contentViewController: NSHostingController(rootView: view))
        window.title = String(localized: "Settings")
        window.styleMask = [.titled, .closable]
        window.orderFront(nil)
        keep.append(window)
        return window
    }

    private static func sampleMailboxes() -> [MailboxInfo] {
        func box(_ id: Int64, _ path: [String], _ role: MailboxRole, unread: UInt64 = 0) -> MailboxInfo {
            MailboxInfo(id: id, accountId: 1, name: path.joined(separator: "/"), path: path, role: role, total: 40, unread: unread, sizeBytes: 0, deleted: 0)
        }
        return [box(1, ["INBOX"], .inbox, unread: 3), box(2, ["Drafts"], .drafts), box(3, ["Sent"], .sent), box(4, ["Archive"], .archive),
                box(5, ["Junk"], .junk, unread: 12), box(6, ["Trash"], .trash),
                box(7, ["Receipts"], .other), box(8, ["Family"], .other), box(9, ["Projects"], .other), box(10, ["Projects", "Alpha"], .other),
                box(11, ["Travel"], .other), box(12, ["Old Mail"], .other), box(13, ["School"], .other), box(14, ["Newsletters"], .other)]
    }

    /// The real Settings window (toolbar tabs), to check the tab bar sits below the title.
    private static func makeTabbedPreferences() -> NSWindow {
        let controller = PreferencesWindowController()
        controller.window?.setFrameAutosaveName("")
        controller.window?.orderFront(nil)
        keep.append(controller)
        return controller.window ?? NSWindow()
    }

    /// The whole window including its title bar and toolbar when the frame view can draw them.
    private static func write(_ window: NSWindow, to url: URL) {
        window.contentView?.layoutSubtreeIfNeeded()
        let target = window.contentView?.superview ?? window.contentView
        guard let view = target else { return }
        view.layoutSubtreeIfNeeded()
        invalidateScrollers(view)
        view.displayIfNeeded()
        guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return }
        view.cacheDisplay(in: view.bounds, to: rep)
        savePNG(rep, to: url)
    }

    /// Redraws every themed scroller (their layers can hold a picture from before the content was replaced).
    private static func invalidateScrollers(_ view: NSView) {
        if view is FlatScroller { view.needsDisplay = true }
        view.subviews.forEach(invalidateScrollers)
    }

    private static func writeView(_ view: NSView, to url: URL) {
        view.layoutSubtreeIfNeeded()
        view.displayIfNeeded()
        guard let rep = view.bitmapImageRepForCachingDisplay(in: view.bounds) else { return }
        view.cacheDisplay(in: view.bounds, to: rep)
        savePNG(rep, to: url)
    }

    private static func savePNG(_ rep: NSBitmapImageRep, to url: URL) {
        if let data = rep.representation(using: .png, properties: [:]) { try? data.write(to: url) }
    }

    // MARK: Icon sheet

    private final class IconSheet: NSView {
        var dark = false
        var modern = true
        override var isFlipped: Bool { true }
        override func draw(_ dirtyRect: NSRect) {
            (dark ? NSColor(srgbRed: 0.165, green: 0.165, blue: 0.173, alpha: 1) : NSColor(srgbRed: 0.925, green: 0.925, blue: 0.937, alpha: 1)).setFill()
            bounds.fill()
            let icons = ToolbarIcon.allCases
            let big: CGFloat = 66, cell: CGFloat = 92
            let appearance = NSAppearance(named: dark ? .darkAqua : .aqua) ?? NSApp.effectiveAppearance
            appearance.performAsCurrentDrawingAppearance {
                let attrs: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: 11), .foregroundColor: dark ? NSColor.white : NSColor.black]
                for (i, icon) in icons.enumerated() {
                    let x = 16 + CGFloat(i % 7) * cell, y = 14 + CGFloat(i / 7) * 118
                    let image = modern ? icon.flatImage() : (NSImage(systemSymbolName: icon.symbolName, accessibilityDescription: nil) ?? NSImage())
                    image.draw(in: NSRect(x: x, y: y, width: big, height: big))
                    (icon.title as NSString).draw(at: NSPoint(x: x, y: y + big + 6), withAttributes: attrs)
                    // Actual size, as the toolbar shows it.
                    image.draw(in: NSRect(x: x + big + 4, y: y + big - 22, width: 22, height: 22))
                }
            }
        }
    }

    private static func writeIconSheet(to url: URL, dark: Bool, modern: Bool) {
        let sheet = IconSheet(frame: NSRect(x: 0, y: 0, width: 16 + 7 * 92, height: 14 + 2 * 118))
        sheet.dark = dark
        sheet.modern = modern
        guard let rep = sheet.bitmapImageRepForCachingDisplay(in: sheet.bounds) else { return }
        sheet.cacheDisplay(in: sheet.bounds, to: rep)
        savePNG(rep, to: url)
    }

    // MARK: Sample data (synthetic)

    private static func sampleRows() -> [ListRow] {
        let now = Int64(Date().timeIntervalSince1970)
        let data: [(String, String, Bool, Bool, Bool, Int64)] = [
            ("Priya Raman", "Re: Quarterly planning notes", false, false, false, 600),
            ("Build Bot", "Nightly build 4182 passed", true, false, false, 3_900),
            ("Marcus Lindqvist", "Lunch on Friday?", false, true, false, 18_000),
            ("Dana Okafor", "Invoice 2026-0412 attached", true, false, true, 90_000),
            ("Library Services", "Your hold is ready for pickup", true, false, false, 130_000),
            ("Chen Wei", "Trip photos", false, false, false, 200_000),
            ("Rosa Alvarez", "Re: Garden club schedule", true, false, true, 300_000),
            ("Newsletter", "This week in open source", true, false, false, 400_000),
            ("Tom Hargreaves", "Meeting moved to 3pm", true, false, false, 520_000),
            ("Ines Duarte", "Draft of the proposal", true, true, false, 700_000),
            ("Support", "Your ticket has been updated", true, false, false, 900_000),
            ("Kwame Mensah", "Congratulations!", true, false, false, 1_200_000),
        ]
        return data.enumerated().map { i, d in
            let flags = Flags(seen: d.2, answered: d.4, flagged: d.3, draft: false, deleted: false, forwarded: false)
            let s = MessageSummary(id: Int64(i + 1), subject: d.1, fromName: d.0, fromAddress: "\(d.0.lowercased().replacingOccurrences(of: " ", with: "."))@example.com",
                                   date: now - d.5, size: UInt64(4_000 + i * 7_300), flags: flags, bodyCached: true, to: "you@example.com", hasAttachments: i % 4 == 2)
            return ListRow(summary: s)
        }
    }
}
#endif
