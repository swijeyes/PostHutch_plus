// Headless checks for the AppKit shell's pure logic (`just check-ui-logic`):
// account form defaults and validation, mailbox tree, fingerprint display,
// and the windowed message pager over a simulated 100k-row mailbox.
// Synthetic data only.
import Foundation

var failures = 0
func check(_ cond: Bool, _ what: String) {
    if !cond {
        FileHandle.standardError.write("ui-logic-check: FAILED: \(what)\n".data(using: .utf8)!)
        failures += 1
    }
}

// Appearance: defaults, persistence, palette completeness, WCAG AA contrast.
do {
    let d = AppearanceSettings()
    check(d.theme == .modernFlat && d.mode == .system && d.textSize == .medium && d.scrollWeight == .light, "appearance defaults: Modern flat, system, medium")
    let suite = UserDefaults(suiteName: "posthutch.ui-logic-check.appearance")!
    suite.removePersistentDomain(forName: "posthutch.ui-logic-check.appearance")
    check(AppearanceSettings.load(from: suite) == d, "empty defaults load as the defaults")
    let custom = AppearanceSettings(theme: .ultraModern, mode: .dark, scrollWeight: .solid, textSize: .extraLarge)
    custom.save(to: suite)
    check(AppearanceSettings.load(from: suite) == custom, "appearance round trip")
    suite.set("bogus", forKey: AppearanceSettings.Keys.theme); suite.set(99, forKey: AppearanceSettings.Keys.scrollWeight)
    let tolerant = AppearanceSettings.load(from: suite)
    check(tolerant.theme == .modernFlat && tolerant.scrollWeight == .light, "unknown stored values fall back")
    suite.removePersistentDomain(forName: "posthutch.ui-logic-check.appearance")
    check(TextSizeChoice.medium.listRowHeight == 20, "medium text keeps today's 20pt rows")
    check(TextSizeChoice.allCases.map(\.listRowHeight) == TextSizeChoice.allCases.map(\.listRowHeight).sorted(), "row height grows with text size")
    for dark in [false, true] {
        let p = Palette.forMode(dark: dark)
        for t in Token.allCases { check(p[t] != RGB(0xff00ff), "palette (dark \(dark)) defines \(t)") }
    }
    check(RGB.contrast(RGB(0x000000), RGB(0xffffff)) > 20.9, "contrast of black on white is 21:1")
    for f in ContrastAudit.failures() { check(false, "contrast below 4.5:1 -> \(f)") }
}

// 0.5: reading pane per theme, zoom resolution, unread counts, scroll-bar colours, settings round trip.
do {
    check(ReadingPane.defaultFor(.modernFlat) == .right && ReadingPane.defaultFor(.ultraModern) == .right && ReadingPane.defaultFor(.classicApp) == .below, "reading pane defaults per theme")
    var s = AppearanceSettings()
    check(s.readingPane == .right, "Modern flat reads right of the list by default")
    s.theme = .classicApp
    check(s.readingPane == .below, "Classic App reads below the list by default")
    s.readingPane = .right
    s.theme = .modernFlat
    check(s.readingPane == .right, "Modern flat is unaffected by Classic's choice")
    s.readingPane = .below
    s.theme = .classicApp
    check(s.readingPane == .right, "Classic keeps its own remembered choice")
    s.theme = .modernFlat
    check(s.readingPane == .below, "Modern flat keeps its own remembered choice")

    check(ZoomChoice.automaticPercent(displayPixelWidth: 2047) == 100 && ZoomChoice.automaticPercent(displayPixelWidth: 2048) == 110, "automatic zoom is 110% from 2048 physical pixels")
    check(ZoomChoice.pixelWidth(pointWidth: 1440, backingScale: 2) == 2880 && ZoomChoice.automaticPercent(displayPixelWidth: 2880) == 110, "retina 1440pt is 2880 pixels, so 110%")
    check(ZoomChoice.automaticPercent(displayPixelWidth: ZoomChoice.pixelWidth(pointWidth: 1280, backingScale: 1)) == 100, "1280x800 at 1x is 100%")
    check(ZoomChoice.automatic.resolved(displayPixelWidth: 3000) == 110 && ZoomChoice.percent(150).resolved(displayPixelWidth: 1000) == 150, "explicit zoom wins over the display")
    check(ZoomChoice.step(from: 100, by: 1) == 110 && ZoomChoice.step(from: 100, by: -1) == 90 && ZoomChoice.step(from: 200, by: 1) == 200 && ZoomChoice.step(from: 75, by: -1) == 75, "zoom steps clamp at the ends")
    check(ZoomChoice.step(from: 105, by: 1) == 110 && ZoomChoice.step(from: 105, by: -1) == 100, "zoom steps from a value between steps")
    check(ZoomChoice(stored: 0) == .automatic && ZoomChoice(stored: 125) == .percent(125) && ZoomChoice(stored: 133) == .automatic, "stored zoom decodes, unknown is Automatic")

    check(UnreadCount.text(0) == nil && UnreadCount.text(3) == "3" && UnreadCount.text(1234) == "1234", "unread counts hide zero")

    let suite = UserDefaults(suiteName: "posthutch.ui-logic-check.polish")!
    suite.removePersistentDomain(forName: "posthutch.ui-logic-check.polish")
    let fresh = AppearanceSettings.load(from: suite)
    check(fresh.scrollStyle == .aqua && fresh.scrollArrows == .together && fresh.unreadCounts == .pills && fresh.toolbarLayout == .trackSidebar
          && fresh.sidebarContent == .byAccount && fresh.messageZoom == .automatic && fresh.composeZoom == .automatic, "0.5 settings default for existing users")
    var custom = AppearanceSettings()
    custom.scrollStyle = .graphite; custom.scrollArrows = .split; custom.unreadCounts = .plain; custom.toolbarLayout = .oneRun
    custom.sidebarContent = .withSmartMailboxes; custom.messageZoom = .percent(125); custom.composeZoom = .percent(90)
    custom.readingPaneByTheme = [.modernFlat: .below, .classicApp: .right]
    custom.save(to: suite)
    check(AppearanceSettings.load(from: suite) == custom, "0.5 settings round trip")
    suite.set("bogus", forKey: AppearanceSettings.Keys.scrollStyle); suite.set("bogus", forKey: AppearanceSettings.Keys.readingPane(.modernFlat)); suite.set(7, forKey: AppearanceSettings.Keys.messageZoom)
    let tolerant = AppearanceSettings.load(from: suite)
    check(tolerant.scrollStyle == .aqua && tolerant.readingPaneByTheme[.modernFlat] == nil && tolerant.messageZoom == .automatic, "bad stored 0.5 values fall back")
    // Header labels (0.5, ADR-0093): Medium (13pt) and Bold by default; round trip; bad values fall back.
    check(fresh.headerLabelSize == .medium && fresh.headerLabelWeight == .bold && HeaderLabelSize.medium.fontSize == 13
          && HeaderLabelSize.small.fontSize == 12 && HeaderLabelSize.large.fontSize == 14, "header labels default to Medium (13pt) and Bold")
    var labels = AppearanceSettings()
    labels.headerLabelSize = .large; labels.headerLabelWeight = .regular
    labels.save(to: suite)
    check(AppearanceSettings.load(from: suite) == labels, "header label settings round trip")
    suite.set("bogus", forKey: AppearanceSettings.Keys.headerLabelSize); suite.set("bogus", forKey: AppearanceSettings.Keys.headerLabelWeight)
    let badLabels = AppearanceSettings.load(from: suite)
    check(badLabels.headerLabelSize == .medium && badLabels.headerLabelWeight == .bold, "bad stored header label values fall back")
    suite.removePersistentDomain(forName: "posthutch.ui-logic-check.polish")

    // Scroll-bar colours: six gel stops for Aqua and Graphite, 1px border, dim glyph alpha.
    let p = Palette.forMode(dark: false)
    for style in [ScrollBarStyle.aqua, .graphite] {
        for dark in [false, true] {
            let look = ScrollerColors.look(style, dark: dark, flatFill: p.scrollFill(.light), flatGlyph: p.scrollGlyph(.light))
            check(look.fill.count == 6 && look.fill.first?.at == 0 && look.fill.last?.at == 1 && look.border != nil, "\(style) dark \(dark) has six stops and a border")
        }
    }
    check(ScrollerColors.look(.aqua, dark: false, flatFill: p.scrollFill(.light), flatGlyph: p.scrollGlyph(.light)).fill[0].color == RGB(0x6a8ec2), "aqua light starts at #6a8ec2")
    check(ScrollerColors.look(.flat, dark: false, flatFill: p.scrollFill(.solid), flatGlyph: p.scrollGlyph(.solid)).border == nil, "flat has no outline")
    check(ScrollerColors.flatKnob(p) == RGB(0x78bbff) && ScrollerColors.flatKnob(Palette.forMode(dark: true)) == RGB(0x7b7b7f), "flat knob matches the accent fill")
    check(ScrollerColors.thickness == 15 && ScrollerColors.disabledGlyphAlpha == 0.35, "scroller metrics")
    check(Token.allCases.contains(.chromeTop) && Palette.forMode(dark: true)[.chromeBottom] != RGB(0xff00ff), "chrome gradient tokens exist in both modes")
}

do {
    check(WindowTitle.text(account: "Home", mailbox: "INBOX", unread: 3) == "Home \u{2014} INBOX (3 unread)", "window title: account, mailbox and unread")
    check(WindowTitle.text(account: nil, mailbox: "All Inboxes", unread: 5) == "All Inboxes (5 unread)", "window title: smart mailbox")
    check(WindowTitle.text(account: "Home", mailbox: "Sent", unread: 0) == "Home \u{2014} Sent", "window title: no unread suffix at zero")
    check(SummaryBar.compact(total: 18, unread: 3) == "3 unread / 18 total" && SummaryBar.compact(total: 18, unread: nil) == "18 total", "compact footer text")
}

do {
    let track = ToolbarPlan.items(modern: true, classic: false, layout: .trackSidebar)
    check(track == ["sync", "compose", "track", "reply", "replyAll", "forward", "|", "archive", "flag", "move", "delete", "flex", "scope", "search"], "Modern flat toolbar tracks the sidebar divider")
    let run = ToolbarPlan.items(modern: true, classic: false, layout: .oneRun)
    check(run.first == "sync" && !run.contains("track") && run.filter { $0 == "|" }.count == 2, "Modern flat One run has separators and no tracking item")
    check(ToolbarPlan.items(modern: true, classic: true, layout: .trackSidebar) == ["delete", "sync", "mailboxes", "|", "compose", "reply", "forward", "|", "find", "flex", "scope", "search"], "Classic toolbar follows the GNUMail order")
    let ultra = ToolbarPlan.items(modern: false, classic: false, layout: .oneRun)
    check(ultra.filter { $0 == "flex" }.count == 1 && ultra.firstIndex(of: "flex") == ultra.count - 3, "Ultra Modern is left-packed with one flexible space before the search")
    for layout in ToolbarLayout.allCases { for (m, c) in [(true, false), (true, true), (false, false)] {
        let plan = ToolbarPlan.items(modern: m, classic: c, layout: layout)
        check(plan.suffix(2) == ["scope", "search"] && Set(plan.filter { $0 != "|" }).count == plan.filter { $0 != "|" }.count, "toolbar plan ends with scope and search, no duplicates")
    } }
}

do {
    check(!ScrollerKnob.shows(contentLength: 300, viewLength: 300) && !ScrollerKnob.shows(contentLength: 100, viewLength: 300), "no knob when the content fits")
    check(ScrollerKnob.shows(contentLength: 301, viewLength: 300), "knob when the content is longer than the view")
    check(!ScrollerKnob.shows(contentLength: 300.3, viewLength: 300), "sub-point overflow draws no knob")
    check(!ScrollerKnob.shows(contentLength: 500, viewLength: 0) && !ScrollerKnob.shows(contentLength: .nan, viewLength: 300), "degenerate sizes draw no knob")
}

// Folder icons: appearance key, per-theme defaults, custom colours, dark variants.
do {
    check(AppearanceSettings().folderIcons == .flat, "Modern flat folder icons default to Flat")
    var classicDefault = AppearanceSettings()
    classicDefault.theme = .classicApp
    check(classicDefault.folderIcons == .heritage, "Classic App folder icons default to Heritage")
    check(AppearanceSettings().columnOverflow == .scroll, "list columns default to Scroll horizontally")
    let suite = UserDefaults(suiteName: "posthutch.ui-logic-check.folders")!
    suite.removePersistentDomain(forName: "posthutch.ui-logic-check.folders")
    var s = AppearanceSettings()
    s.folderIcons = .classic
    s.columnOverflow = .fitThenScroll
    s.save(to: suite)
    let loaded = AppearanceSettings.load(from: suite)
    check(loaded.folderIcons == .classic, "folder icon set round trip")
    check(loaded.columnOverflow == .fitThenScroll, "column overflow mode round trip")
    suite.removeObject(forKey: AppearanceSettings.Keys.folderIcons(.modernFlat))
    suite.set("bogus", forKey: AppearanceSettings.Keys.folderIcons)
    check(AppearanceSettings.load(from: suite).folderIcons == .flat, "unknown folder icon set falls back to Flat")
    suite.set("bogus", forKey: AppearanceSettings.Keys.columnOverflow)
    check(AppearanceSettings.load(from: suite).columnOverflow == .scroll, "unknown column overflow falls back to scroll")
    let listState = ListStateStore(defaults: suite)
    check(listState.folderColor(mailboxId: 42) == nil, "custom folder colour defaults to nil")
    listState.setFolderColor(0x8ec282, mailboxId: 42)
    check(listState.folderColor(mailboxId: 42) == 0x8ec282, "custom folder colour round trip")
    listState.setFolderColor(nil, mailboxId: 42)
    check(listState.folderColor(mailboxId: 42) == nil, "custom folder colour resets to nil")
    suite.removePersistentDomain(forName: "posthutch.ui-logic-check.folders")
    check(FolderColors.heritageTones(baseHex: nil) == FolderColors.heritageDefault, "Heritage default is sky blue")
    check(FolderColors.heritageTones(baseHex: 0x123456).bottom == 0x123456, "arbitrary custom colour preserves base hex")
    check(FolderColors.presets.count == 8, "eight folder colour presets")
    check(FolderColors.stableHash("Receipts") == FolderColors.stableHash("Receipts"), "hash is deterministic")
    check(FolderColors.swatch(forFolder: "Receipts") == FolderColors.swatch(forFolder: "RECEIPTS"), "colour ignores case")
    check(FolderColors.palette.count == 8 && Set(FolderColors.palette.map(\.fill)).count == 8, "eight distinct swatches")
    let names = ["Receipts", "Family", "Old Mail", "Projects", "Travel", "School", "Newsletters", "Work", "Bills", "Taxes", "Photos", "Recipes"]
    let used = Set(names.map { FolderColors.swatch(forFolder: $0).name })
    check(used.count >= 5, "custom folders spread over the palette (\(used.count) of 8 for 12 names)")
    check(FolderColors.darkVariant(0xffffff) == 0xffffff && FolderColors.darkVariant(0x000000) > 0x000000, "dark variant lightens, white stays white")
    check(FolderColors.mix(0x000000, with: 0xffffff, amount: 0.5) == 0x808080, "mix blends")
}

// Legacy XMailPlus -> Posthutch preference and data directory migration.
do {
    check(LegacyMigration.mappedPreferenceKey("XMailPlusAppearanceTheme") == "PosthutchAppearanceTheme", "maps XMailPlus appearance key")
    check(LegacyMigration.mappedPreferenceKey("NSWindow Frame XMailPlusMainWindow") == "NSWindow Frame PosthutchMainWindow", "maps XMailPlus window frame key")
    check(LegacyMigration.mappedPreferenceKey("xmailplus.drawer.width") == "posthutch.drawer.width", "maps xmailplus lowercase key")
    check(LegacyMigration.mappedPreferenceKey("PosthutchAppearanceTheme") == nil, "ignores already-migrated key")

    let suite = UserDefaults(suiteName: "posthutch.ui-logic-check.migration")!
    suite.removePersistentDomain(forName: "posthutch.ui-logic-check.migration")
    suite.set("classicApp", forKey: "XMailPlusAppearanceTheme")
    suite.set(150, forKey: "XMailPlusAppearanceMessageZoom")
    suite.set(4, forKey: "xmailplus.sidebar.selectedMailbox")
    LegacyMigration.migratePreferences(defaults: suite)
    check(suite.string(forKey: "PosthutchAppearanceTheme") == "classicApp", "migrated appearance theme")
    check(suite.integer(forKey: "PosthutchAppearanceMessageZoom") == 150, "migrated message zoom")
    check(suite.integer(forKey: "posthutch.sidebar.selectedMailbox") == 4, "migrated selected mailbox")
    // Subsequent changes must not be overwritten on future launches.
    suite.set("modernFlat", forKey: "PosthutchAppearanceTheme")
    LegacyMigration.migratePreferences(defaults: suite)
    check(suite.string(forKey: "PosthutchAppearanceTheme") == "modernFlat", "migration runs only once")

    let tmp = URL(fileURLWithPath: NSTemporaryDirectory(), isDirectory: true).appendingPathComponent("posthutch-mig-\(UUID().uuidString)", isDirectory: true)
    let fm = FileManager.default
    let oldDir = tmp.appendingPathComponent("xmailplus", isDirectory: true)
    let newDir = tmp.appendingPathComponent("posthutch", isDirectory: true)
    try? fm.createDirectory(at: oldDir, withIntermediateDirectories: true)
    try? Data("real-db".utf8).write(to: oldDir.appendingPathComponent("index.sqlite"))
    try? fm.createDirectory(at: newDir, withIntermediateDirectories: true)
    try? Data("empty-db".utf8).write(to: newDir.appendingPathComponent("index.sqlite"))
    let migrated = LegacyMigration.migrateDataDirectory(in: tmp, newName: "posthutch", defaults: suite, fileManager: fm) { true }
    check(migrated, "replaces empty posthutch store with legacy xmailplus store")
    let copied = try? String(contentsOf: newDir.appendingPathComponent("index.sqlite"), encoding: .utf8)
    check(copied == "real-db", "copied legacy sqlite database")
    check(fm.fileExists(atPath: oldDir.appendingPathComponent("index.sqlite").path), "kept legacy xmailplus dir as backup")
    try? fm.removeItem(at: tmp)
    suite.removePersistentDomain(forName: "posthutch.ui-logic-check.migration")
}

// Special folders: pop-up items and refusal text.
do {
    func box(_ id: Int64, _ path: [String], _ role: MailboxRole) -> MailboxInfo {
        MailboxInfo(id: id, accountId: 1, name: path.joined(separator: "/"), path: path, role: role, total: 0, unread: 0, sizeBytes: 0, deleted: 0)
    }
    let boxes = [box(1, ["INBOX"], .inbox), box(2, ["Archive"], .archive), box(3, ["Trash"], .trash), box(4, ["Work"], .other),
                 box(5, ["Work", "Clients"], .other), box(6, ["Stuff"], .other), box(7, ["All Mail"], .all)]
    let auto = SpecialFolder(role: .archive, mailboxId: 2, chosen: false, serverMailboxId: 2)
    let items = SpecialFolderLogic.items(for: auto, boxes: boxes)
    check(items.first?.isAutomatic == true && items.first?.title == "Automatic (Archive)", "automatic names the server folder")
    check(items.count == boxes.count + 1, "automatic plus every folder")
    check(items.first { $0.title == "Clients" }?.indent == 1, "child folders are indented")
    check(SpecialFolderLogic.selectedIndex(items, special: auto) == 0, "not chosen selects Automatic")
    let chosen = SpecialFolder(role: .archive, mailboxId: 6, chosen: true, serverMailboxId: 2)
    let chosenItems = SpecialFolderLogic.items(for: chosen, boxes: boxes)
    check(chosenItems[SpecialFolderLogic.selectedIndex(chosenItems, special: chosen)].mailboxId == 6, "chosen folder is selected")
    let none = SpecialFolder(role: .junk, mailboxId: nil, chosen: false, serverMailboxId: nil)
    check(SpecialFolderLogic.items(for: none, boxes: boxes).first?.title == "Automatic (none)", "no server folder reads Automatic (none)")
    check(SpecialFolderLogic.refusal(role: .trash, target: boxes[1]) == "That folder is already your Archive \u{2014} choose another Archive first.", "refusal names the role the folder holds")
    check(SpecialFolderLogic.refusal(role: .archive, target: boxes[0]).contains("Inbox"), "refusal for the Inbox")
    check(SpecialFolderLogic.refusal(role: .trash, target: boxes[6]).contains("All Mail"), "refusal for All Mail as Trash")
    check(SpecialFolderLogic.refusal(role: .junk, target: nil).contains("Junk"), "refusal without a target is generic")
    check(SpecialFolderLogic.trashNote.contains("always confirmed"), "trash note says deletes are confirmed")
}

// Fingerprint display.
check(Describe.fingerprint("ab12cd") == "AB:12:CD", "fingerprint grouping")
check(Describe.fingerprint("AB:12:cd") == "AB:12:CD", "fingerprint idempotent")

// Account form: implicit TLS is the default; STARTTLS needs an explicit choice.
let form = AccountForm()
check(form.security == .implicitTls && form.portText == "993", "default is implicit TLS / 993")
form.choose(kind: .pop3)
check(form.portText == "995", "pop3 default port follows kind")
form.choose(security: .startTls)
check(form.security == .startTls && form.portText == "110", "explicit STARTTLS moves default port")
form.portText = "2525"
form.choose(security: .implicitTls)
check(form.portText == "2525", "custom port is never overwritten")
form.email = "a@example.com"; form.emailChanged()
check(form.username == "a@example.com", "username follows email until edited")
do {
    _ = try form.config()
    check(false, "empty host rejected")
} catch { check((error as? FormError)?.message == "Enter the server name.", "empty host message") }
form.host = "mail.example.com\r\nX"
do { _ = try form.config(); check(false, "CRLF host rejected") } catch {}
form.host = "mail.example.com"
if let cfg = try? form.config() {
    check(cfg.incoming.security == .implicitTls && cfg.incoming.port == 2525 && cfg.smtp == nil, "config built")
} else { check(false, "valid form builds") }
form.email = "nope"
check(form.emailProblem != nil, "bad email rejected")

// Mailbox tree.
func box(_ id: Int64, _ name: String, _ path: [String], _ role: MailboxRole) -> MailboxInfo {
    MailboxInfo(id: id, accountId: 1, name: name, path: path, role: role, total: 0, unread: 0, sizeBytes: 0, deleted: 0)
}
let tree = MailboxTree.build([
    box(1, "Work/Zed", ["Work", "Zed"], .other), box(2, "Trash", ["Trash"], .trash),
    box(3, "INBOX", ["INBOX"], .inbox), box(4, "Work/Alpha", ["Work", "Alpha"], .other),
])
check(tree.map(\.title) == ["INBOX", "Trash", "Work"], "role order then folders: \(tree.map(\.title))")
check(tree.last?.mailbox == nil && tree.last?.children.map(\.title) == ["Alpha", "Zed"], "grouping folder and sorted children")
check(MailboxTree.flatten(tree).map(\.id) == [3, 2, 4, 1], "flatten order")


// Recipient parsing and formatting.
let parsed = Recipients.parse("Ann Lee <ann@example.com>, bob@example.com; \"Doe, Jane\" <jane@example.com>,  ")
check(parsed.count == 3, "three recipients (\(parsed.count))")
check(parsed.first == ComposeAddress(name: "Ann Lee", address: "ann@example.com"), "name and address")
check(parsed.dropFirst().first == ComposeAddress(name: nil, address: "bob@example.com"), "bare address")
check(parsed.last == ComposeAddress(name: "Doe, Jane", address: "jane@example.com"), "quoted name keeps its comma")
check(Recipients.parse(Recipients.format(parsed)) == parsed, "format then parse round-trips")
check(Recipients.format(parsed.last!) == "\"Doe, Jane\" <jane@example.com>", "comma in name is quoted")
check(Recipients.parse("a@example.com\r\nBcc: evil@example.com").first?.address.contains("\n") == false, "CRLF never survives parsing")
check(Recipients.parse("<x@example.com>") == [ComposeAddress(name: nil, address: "x@example.com")], "angle-only address")
check(Recipients.parse("   ").isEmpty && Recipients.parse(", ;").isEmpty, "blank fields are empty")
check(Recipients.isComplete("a@b.example") && Recipients.isComplete("a@localhost"), "complete addresses")
for bad in ["bob", "bob@", "@example.com", "a@@b", "a b@example.com", "a@b>", "a@example.com.", "a@.example.com"] {
    check(!Recipients.isComplete(bad), "incomplete: \(bad)")
}
check(Recipients.incomplete(Recipients.parse("ok@example.com, bob")) == ["bob"], "half-typed address found")
let typed = "ann@example.com, Jo"
check((typed as NSString).substring(with: Recipients.activeTokenRange(in: typed, caret: typed.utf16.count)) == "Jo", "active token after comma")
let quoted = "\"Doe, Ja"
check((quoted as NSString).substring(with: Recipients.activeTokenRange(in: quoted, caret: quoted.utf16.count)) == "\"Doe, Ja", "comma inside quotes stays in the token")
check(Recipients.activeTokenRange(in: "a@b.c, ", caret: 7).length == 0, "nothing typed after the separator")

// Sync outcome after a request: only a higher attempt than the baseline counts.
func syncStatus(_ phase: SyncPhase, attempt: UInt64, success: Int64? = nil, failure: FailureKind? = nil) -> SyncStatus {
    SyncStatus(accountId: 1, phase: phase, lastSuccess: success, failure: failure, pendingActions: 0, failedActions: 0, attempt: attempt)
}
check(SyncOutcome.decide(baseline: 3, status: syncStatus(.failed, attempt: 3)) == .pending, "stale failure from the old attempt is ignored")
check(SyncOutcome.decide(baseline: 3, status: syncStatus(.idle, attempt: 3, success: 5)) == .pending, "stale success from the old attempt is ignored")
check(SyncOutcome.decide(baseline: 3, status: syncStatus(.syncing, attempt: 4)) == .pending, "running attempt is pending")
check(SyncOutcome.decide(baseline: 3, status: syncStatus(.failed, attempt: 4)) == .failed, "new failure reported")
check(SyncOutcome.decide(baseline: 3, status: syncStatus(.idle, attempt: 4, success: 9)) == .succeeded, "new success reported")
check(SyncOutcome.decide(baseline: 0, status: syncStatus(.idle, attempt: 1, success: nil)) == .pending, "idle without a success is not success")
check(SyncOutcome.decide(baseline: 0, status: syncStatus(.stopped, attempt: 1)) == .pending, "stopped is pending")

// Attachment size gating happens before the file is read.
let mib: UInt64 = 1 << 20
check(AttachmentGate.check(fileSize: 5 * Int64(mib), existingTotal: 0, maxEach: 25 * mib, maxTotal: 40 * mib) == .ok, "small file ok")
check(AttachmentGate.check(fileSize: 26 * Int64(mib), existingTotal: 0, maxEach: 25 * mib, maxTotal: 40 * mib) == .tooLarge(limit: 25 * mib), "too large alone")
check(AttachmentGate.check(fileSize: 20 * Int64(mib), existingTotal: 25 * mib, maxEach: 25 * mib, maxTotal: 40 * mib) == .totalTooLarge(limit: 40 * mib), "too large with the others")
check(AttachmentGate.check(fileSize: 0, existingTotal: 0, maxEach: 1, maxTotal: 1) == .empty, "empty file")
check(AttachmentGate.check(fileSize: nil, existingTotal: 0, maxEach: 1, maxTotal: 1) == .unreadable, "unknown size is refused, not read")
check(AttachmentGate.check(fileSize: 1, existingTotal: 99 * mib, maxEach: 25 * mib, maxTotal: 40 * mib) == .totalTooLarge(limit: 40 * mib), "total already over the limit")
check(AttachmentGate.contentType(forFilename: "Report.PDF") == "application/pdf", "type by extension")
check(AttachmentGate.contentType(forFilename: "x.weird") == "application/octet-stream", "unknown type")
check(AttachmentGate.message(.tooLarge(limit: 25 * mib), filename: "a.zip")?.contains("a.zip") == true, "size message names the file")

// Send-undo countdown.
let t0 = Date(timeIntervalSince1970: 1_000)
check(SendHold.secondsRemaining(sendAt: 1_005, now: t0) == 5, "5 s left")
check(SendHold.secondsRemaining(sendAt: 1_000, now: t0.addingTimeInterval(0.4)) == 0 && !SendHold.isHeld(sendAt: 1_000, now: t0), "no hold")
check(SendHold.secondsRemaining(sendAt: 1_002, now: t0.addingTimeInterval(0.4)) == 2, "rounds up")
check(SendHold.banner(secondsRemaining: 1).contains("1 second.") , "singular banner")

// Key gating: only plain keys, only while the list has focus.
func press(_ chars: String, code: UInt16 = 0, shift: Bool = false, command: Bool = false, control: Bool = false, option: Bool = false) -> KeyPress {
    KeyPress(characters: chars, keyCode: code, shift: shift, command: command, control: control, option: option)
}
check(KeyGate.keyName(press("d")) == "d", "plain key")
check(KeyGate.keyName(press("?", shift: true)) == "?" && KeyGate.keyName(press("*", shift: true)) == "*", "shifted punctuation")
check(KeyGate.keyName(press("d", command: true)) == nil && KeyGate.keyName(press("d", control: true)) == nil && KeyGate.keyName(press("d", option: true)) == nil, "menu shortcuts are not keymap keys")
check(KeyGate.keyName(press("\t", code: 48)) == "Tab" && KeyGate.keyName(press(" ", code: 49)) == "Space", "named keys")
check(KeyGate.keyName(press("", code: 125)) == "Down" && KeyGate.keyName(press("", code: 126)) == "Up", "arrows")
check(KeyGate.keyName(press("", code: 125, shift: true)) == nil, "shift-arrow keeps extending the selection")
check(KeyGate.keyName(press("")) == nil && KeyGate.keyName(press("é")) == nil && KeyGate.keyName(press("dd")) == nil && KeyGate.keyName(press("\u{7f}")) == nil, "non-keys")
check(KeyGate.mayDispatch(listHasFocus: true, textInputActive: false, sheetAttached: false, composeWindow: false), "list focus dispatches")
check(!KeyGate.mayDispatch(listHasFocus: false, textInputActive: false, sheetAttached: false, composeWindow: false), "no focus, no dispatch")
check(!KeyGate.mayDispatch(listHasFocus: true, textInputActive: true, sheetAttached: false, composeWindow: false), "typing never dispatches")
check(!KeyGate.mayDispatch(listHasFocus: true, textInputActive: false, sheetAttached: true, composeWindow: false), "sheet blocks dispatch")
check(!KeyGate.mayDispatch(listHasFocus: true, textInputActive: false, sheetAttached: false, composeWindow: true), "compose window blocks dispatch")

// Cheat-sheet and hints come from the core's keymap data.
let coreMap = {
    // Real core data through the FFI-free path: build entries like keymap() does.
    func e(_ c: KeymapCommand, _ title: String, _ cat: CommandCategory, _ keys: [String], sel: Bool = false, purist: Bool = false) -> KeymapEntry {
        KeymapEntry(command: c, id: title.lowercased(), title: title, description: "d", category: cat, keys: keys, actsOnSelection: sel, pinePuristOnly: purist, coreAction: true)
    }
    return [e(.delete, "Delete", .destructive, ["d"], sel: true), e(.expunge, "Expunge", .destructive, ["x"], purist: true),
            e(.reply, "Reply", .compose, ["r"]), e(.zoom, "Zoom", .view, []), e(.cheatSheet, "Help", .view, ["?"])]
}()
check(KeyHints.line(coreMap) == "d Delete   r Reply   ? Help", "hint line skips unbound commands: \(KeyHints.line(coreMap))")
let sheet = CheatSheet.sections(coreMap, purist: false)
check(sheet.map(\.title) == ["Delete and move", "Compose", "View"], "sections in order, empty ones dropped")
check(sheet.first?.rows.last?.note == "Only in Pine-purist mode (off)" && sheet.first?.rows.first?.note == "Acts on the whole selection", "notes")
check(sheet.last?.rows.first?.keys == "unbound", "unbound shown")
check(CheatSheet.sections(coreMap, purist: true).first?.rows.last?.note == "Pine-purist mode", "purist note when on")
let liveDir = NSTemporaryDirectory() + "posthutch-ui-logic-\(ProcessInfo.processInfo.processIdentifier)"
defer { try? FileManager.default.removeItem(atPath: liveDir) }
let liveCore = try PosthutchCore(dataDir: liveDir, secrets: .inMemory)
let live = liveCore.keymap()
check(live.count >= 21 && KeyHints.line(live).contains("Delete"), "live core keymap feeds the hint line")
check(CheatSheet.sections(live, purist: false).reduce(0, { $0 + $1.rows.count }) == live.count, "every command is on the cheat-sheet")

// Sort cycling.
check(SortCycle.next(after: .dateDescending) == .dateAscending && SortCycle.next(after: .sizeDescending) == .dateDescending, "sort cycles and wraps")
for o in SortCycle.order { let c = SortCycle.column(for: o); check(SortCycle.order(key: c.key, ascending: c.ascending) == o, "sort round-trip \(o)") }

// Reply vs reply-all prompt.
func addr(_ a: String) -> AddressInfo { AddressInfo(name: nil, address: a, suspiciousName: false) }
check(!ReplyPlan.needsReplyAllPrompt(from: [addr("a@x.org")], replyTo: [], to: [addr("me@x.org")], cc: [], ownAddress: "ME@x.org"), "one-to-one reply: no prompt")
check(ReplyPlan.needsReplyAllPrompt(from: [addr("a@x.org")], replyTo: [], to: [addr("me@x.org"), addr("b@x.org")], cc: [], ownAddress: "me@x.org"), "another recipient: prompt")
check(ReplyPlan.needsReplyAllPrompt(from: [addr("a@x.org")], replyTo: [], to: [addr("me@x.org")], cc: [addr("c@x.org")], ownAddress: "me@x.org"), "cc: prompt")
check(!ReplyPlan.needsReplyAllPrompt(from: [addr("a@x.org")], replyTo: [addr("list@x.org")], to: [addr("list@x.org"), addr("me@x.org")], cc: [], ownAddress: "me@x.org"), "reply-to is the only other: no prompt")

// Selection criteria form.
check(CriteriaForm().criteria() == nil, "empty criteria select nothing")
check(CriteriaForm(from: " ann ", subject: "", flag: nil).criteria()?.from == "ann", "criteria trimmed")
check(CriteriaForm(from: "", subject: "", flag: .unread).criteria()?.flag == .unread, "flag alone is a criterion")

// Outbox text.
let failedEntry = OutboxEntry(id: 1, accountId: 1, subject: "s", recipientCount: 1, state: .failed, attempts: 3, nextAttemptAt: 0, createdAt: 0, sentAt: nil, failure: .authentication)
check(Describe.outbox(failedEntry).contains("rejected") && Describe.outboxNeedsAttention(failedEntry), "failed outbox row")
let waiting = OutboxEntry(id: 2, accountId: 1, subject: "s", recipientCount: 1, state: .queued, attempts: 0, nextAttemptAt: 0, createdAt: 0, sentAt: nil, failure: nil)
check(!Describe.outboxNeedsAttention(waiting) && Describe.outbox(waiting) == "Waiting to send", "held outbox row is not a failure")

// Search: scope mapping, query normalisation, stale-result gate, error text.
check(SearchScopeChoice.mailbox.scope(mailboxId: 7, accountId: 2) == .mailbox(mailboxId: 7), "mailbox scope")
check(SearchScopeChoice.account.scope(mailboxId: 7, accountId: 2) == .account(accountId: 2), "account scope")
check(SearchScopeChoice.everywhere.scope(mailboxId: nil, accountId: nil) == .everywhere, "everywhere needs no mailbox")
check(SearchScopeChoice.mailbox.scope(mailboxId: nil, accountId: nil) == nil, "mailbox scope without a mailbox")
check(!SearchScopeChoice.mailbox.widerThanMailbox && SearchScopeChoice.account.widerThanMailbox && SearchScopeChoice.everywhere.widerThanMailbox, "mailbox column rule")
check(SearchScopeChoice.restored("bogus") == .mailbox && SearchScopeChoice.restored("everywhere") == .everywhere && SearchScopeChoice.restored(nil) == .mailbox, "scope restore")
check(SearchQuery.normalised("   ") == nil && SearchQuery.normalised("") == nil, "blank query is no search")
check(SearchQuery.normalised("  from:ann hello \n") == "from:ann hello", "query trimmed")
check(SearchQuery.errorText(FfiError.InvalidInput(field: "date must be YYYY-MM-DD")).contains("date must be YYYY-MM-DD"), "query error shows the core's reason")
var gate = StaleGate()
let first = gate.begin(), second = gate.begin()
check(!gate.isCurrent(first) && gate.isCurrent(second), "stale result dropped, newest kept")
gate.invalidate()
check(!gate.isCurrent(second), "invalidate drops everything in flight")

// Threaded indentation is capped.
check(ThreadIndent.points(depth: 0) == 0 && ThreadIndent.points(depth: 2) == 24, "indent steps")
check(ThreadIndent.points(depth: 32) == ThreadIndent.points(depth: 6) && ThreadIndent.points(depth: 32) <= 72, "indent capped")

// Notifications and badge.
func preview(_ id: Int64, _ from: String, _ subject: String) -> NewMailPreview { NewMailPreview(messageId: id, from: from, subject: subject) }
let two = [preview(1, "Ann", "Lunch"), preview(2, "Bob", "")]
let detailed = NotificationLogic.content(accountName: "Work", count: 5, previews: two, showDetails: true)
check(detailed.title == "Work" && detailed.body == "Ann: Lunch\nBob: (no subject)\nand 3 more", "detailed notification: \(detailed)")
let hidden = NotificationLogic.content(accountName: "Work", count: 5, previews: two, showDetails: false)
check(hidden.title == "5 new messages" && hidden.body == "" && !hidden.title.contains("Ann"), "count-only notification leaks nothing")
check(NotificationLogic.content(accountName: "", count: 1, previews: [], showDetails: false).title == "1 new message", "singular count")
let long = NotificationLogic.content(accountName: "W", count: 1, previews: [preview(1, "A", String(repeating: "x", count: 500))], showDetails: true)
check(long.body.count <= NotificationLogic.maxLineLength, "long subject clipped")
check(!NotificationLogic.shouldNotify(enabled: false, appActive: false, mainWindowVisible: false, visibleMailboxId: nil, eventMailboxId: 1), "disabled: never")
check(!NotificationLogic.shouldNotify(enabled: true, appActive: true, mainWindowVisible: true, visibleMailboxId: 1, eventMailboxId: 1), "frontmost with that mailbox: suppressed")
check(NotificationLogic.shouldNotify(enabled: true, appActive: true, mainWindowVisible: true, visibleMailboxId: 2, eventMailboxId: 1), "other mailbox open: notify")
check(NotificationLogic.shouldNotify(enabled: true, appActive: false, mainWindowVisible: true, visibleMailboxId: 1, eventMailboxId: 1), "app in background: notify")
check(NotificationLogic.shouldNotify(enabled: true, appActive: true, mainWindowVisible: false, visibleMailboxId: 1, eventMailboxId: 1), "window hidden: notify")
func inbox(_ id: Int64, _ acct: Int64, _ unread: UInt64, _ role: MailboxRole) -> MailboxInfo {
    MailboxInfo(id: id, accountId: acct, name: "n\(id)", path: ["n\(id)"], role: role, total: 0, unread: unread, sizeBytes: 0, deleted: 0)
}
check(NotificationLogic.inboxUnread([1: [inbox(1, 1, 3, .inbox), inbox(2, 1, 9, .other)], 2: [inbox(3, 2, 4, .inbox)]]) == 7, "badge counts Inboxes only")
check(NotificationLogic.badge(unread: 0) == nil && NotificationLogic.badge(unread: 12) == "12" && NotificationLogic.badge(unread: 99999) == "9999+", "badge label")

// Filter form.
let accountBoxes = [inbox(1, 1, 0, .inbox), inbox(2, 1, 0, .trash), inbox(3, 1, 0, .other), inbox(4, 2, 0, .other), inbox(5, 1, 0, .archive)]
let targets = FilterForm.moveTargets(accountId: 1, mailboxes: accountBoxes)
check(Set(targets.map(\.id)) == [3, 5], "move targets exclude Trash, Inbox and other accounts: \(targets.map(\.id))")
check(FilterForm.validate([FilterDraft()], moveTargets: targets)?.contains("Rule 1") == true, "empty rule refused")
check(FilterForm.validate([FilterDraft(contains: "  ")], moveTargets: targets) != nil, "blank text refused")
check(FilterForm.validate([FilterDraft(contains: "x", kind: .move, moveTarget: nil)], moveTargets: targets) != nil, "move needs a folder")
check(FilterForm.validate([FilterDraft(contains: "x", kind: .move, moveTarget: 2)], moveTargets: targets) != nil, "Trash target refused")
check(FilterForm.validate([FilterDraft(contains: "x", kind: .move, moveTarget: 3), FilterDraft(contains: "y", kind: .flag)], moveTargets: targets) == nil, "valid list")
check(FilterForm.validate([FilterDraft(contains: String(repeating: "a", count: 257), kind: .flag)], moveTargets: targets) != nil, "too long refused")
check(FilterForm.validate([FilterDraft(contains: "a\nb", kind: .flag)], moveTargets: targets) != nil, "control char refused")
let brokenDraft = FilterDraft(rule: FilterRule(enabled: true, field: .subject, contains: "x", action: nil))
check(brokenDraft.broken && brokenDraft.kind == nil && brokenDraft.rule == nil, "nil action loads as broken")
check(FilterForm.validate([brokenDraft], moveTargets: targets)?.contains("deleted") == true, "broken rule requires editing")
let roundTrip = FilterDraft(rule: FilterRule(enabled: false, field: .to, contains: "z", action: .move(mailboxId: 3)))
check(roundTrip.rule == FilterRule(enabled: false, field: .to, contains: "z", action: .move(mailboxId: 3)), "rule round-trips")
let ordered = [FilterDraft(contains: "a"), FilterDraft(contains: "b"), FilterDraft(contains: "c")]
check(FilterForm.moved(ordered, index: 2, by: -1).map(\.contains) == ["a", "c", "b"], "move up")
check(FilterForm.moved(ordered, index: 0, by: -1).map(\.contains) == ["a", "b", "c"], "move up at top is a no-op")
check(FilterForm.moved(ordered, index: 0, by: 5).map(\.contains) == ["b", "c", "a"], "move clamps")
check(FilterForm.moved(ordered, index: 9, by: 1) == ordered, "bad index is a no-op")

// Persisted list state.
let suite = "posthutch.uilogic.check"
UserDefaults.standard.removePersistentDomain(forName: suite)
if let defaults = UserDefaults(suiteName: suite) {
    let store = ListStateStore(defaults: defaults)
    check(!store.isThreaded(mailboxId: 4) && store.searchScope == .mailbox && store.selectedMailboxId == nil, "state defaults")
    store.setThreaded(true, mailboxId: 4); store.setThreaded(true, mailboxId: 9)
    check(store.isThreaded(mailboxId: 4) && store.isThreaded(mailboxId: 9) && !store.isThreaded(mailboxId: 5), "threaded is per mailbox")
    store.setThreaded(false, mailboxId: 4)
    check(!store.isThreaded(mailboxId: 4) && store.isThreaded(mailboxId: 9), "threaded off")
    store.searchScope = .everywhere; store.selectedMailboxId = 9
    check(ListStateStore(defaults: defaults).searchScope == .everywhere && ListStateStore(defaults: defaults).selectedMailboxId == 9, "scope and mailbox persist")
    store.selectedMailboxId = nil
    check(store.selectedMailboxId == nil, "mailbox cleared")
    UserDefaults.standard.removePersistentDomain(forName: suite)
} else { check(false, "defaults suite") }

// Pager over 100k rows.
let total = 100_000
final class Counter: @unchecked Sendable {
    let lock = NSLock(); var maxLimit: UInt32 = 0; var calls = 0
    func note(_ l: UInt32) { lock.lock(); maxLimit = max(maxLimit, l); calls += 1; lock.unlock() }
}
let counter = Counter()
func fakeFetch(_ offset: UInt64, _ limit: UInt32) -> [MessageSummary] {
    counter.note(limit)
    let end = min(Int(offset) + Int(limit), total)
    return (Int(offset)..<max(Int(offset), end)).map { i in
        MessageSummary(id: Int64(i), subject: "s\(i)", fromName: nil, fromAddress: "a@example.com", date: nil, size: 1,
                       flags: Flags(seen: false, answered: false, flagged: false, draft: false, deleted: false, forwarded: false),
                       bodyCached: false, to: nil, hasAttachments: false)
    }
}

// Compose Tab handling and frame cascade.
check(ComposeTab.action(field: .recipient, key: .tab) == .next, "tab in To moves on")
check(ComposeTab.action(field: .subject, key: .backtab) == .previous, "shift-tab in Subject goes back")
check(ComposeTab.action(field: .body, key: .tab) == .insertTab, "tab in body inserts a tab")
check(ComposeTab.action(field: .body, key: .backtab) == .previous, "shift-tab leaves body")
check(ComposeTab.action(field: .body, key: .controlTab) == .next, "ctrl-tab leaves body")
check(ComposeTab.acceptsSuggestion(highlighted: true) && !ComposeTab.acceptsSuggestion(highlighted: false), "accept only a highlighted suggestion")
let screenArea = CGRect(x: 0, y: 0, width: 1440, height: 900)
let centredFrame = ComposeFrame.frame(saved: nil, index: 0, centeredIn: screenArea)
check(centredFrame.size == ComposeFrame.defaultSize && centredFrame.midX == screenArea.midX, "first compose window is centredFrame at default size")
let savedFrame = CGRect(x: 100, y: 200, width: 800, height: 600)
check(ComposeFrame.frame(saved: savedFrame, index: 0, centeredIn: screenArea) == savedFrame, "saved frame reused")
let cascaded = ComposeFrame.frame(saved: savedFrame, index: 1, centeredIn: screenArea)
check(cascaded.size == savedFrame.size && cascaded.minX == 122 && cascaded.minY == 178, "cascaded window cascades down-right")
check(ComposeFrame.base(from: cascaded, index: 1) == savedFrame, "base undoes the cascade")
check(ComposeFrame.cascadeOffset(index: ComposeFrame.cascadeSlots) == .zero, "cascade wraps")
let huge = ComposeFrame.frame(saved: CGRect(x: 5000, y: 5000, width: 3000, height: 3000), index: 0, centeredIn: screenArea)
check(screenArea.contains(huge), "offscreen/oversize frame is pulled onto the screenArea")

// LinkSafety (F-023): look-alike and disguised destinations are flagged;
// ordinary https links and single-script IDNs are not.
func linkWarnings(_ s: String) -> [LinkWarning] { LinkSafety.warnings(for: URL(string: s)!) }
check(linkWarnings("https://example.com/path").isEmpty, "plain https link has no warning")
check(linkWarnings("http://example.com").contains(.insecureHTTP), "http flagged")
check(linkWarnings("https://xn--pple-43d.com/").contains(.punycodeHost("xn--pple-43d.com")), "punycode host flagged")
check(linkWarnings("https://bank.example@evil.example/").first == .credentialsInURL, "userinfo trick flagged first")
check(linkWarnings("https://192.168.1.10/").contains(.ipAddressHost("192.168.1.10")), "IPv4 host flagged")
check(linkWarnings("https://2130706433/").contains(.ipAddressHost("2130706433")), "integer IP flagged")
check(LinkSafety.isMixedScript("p\u{430}ypal.com") && !LinkSafety.isMixedScript("paypal.com") && !LinkSafety.isMixedScript("\u{43F}\u{440}\u{438}\u{43C}\u{435}\u{440}.\u{440}\u{444}"), "mixed script only when scripts mix")
check(LinkSafety.displayDestination(URL(string: "https://bank.example@evil.example/x")!) == "https://evil.example/x", "userinfo hidden from the shown destination")

// AttachmentRisk (F-007): executables, scripts, installers, and disk images
// warn; documents do not. Name or content type alone is enough.
for name in ["Invoice.pdf.app", "run.sh", "setup.PKG", "x.command", "tool.exe", "a.scpt", "img.dmg", "evil.webloc", "cfg.mobileconfig", "s.py.", "payload.jar"] {
    check(AttachmentRisk.isRisky(filename: name, contentType: "application/octet-stream"), "risky name \(name)")
}
for (name, type) in [("report.pdf", "application/pdf"), ("photo.jpg", "image/jpeg"), ("notes.txt", "text/plain"), ("data.csv", "text/csv"), ("", "application/pdf")] {
    check(!AttachmentRisk.isRisky(filename: name, contentType: type), "benign \(name) \(type)")
}
check(AttachmentRisk.isRisky(filename: "readme.txt", contentType: "application/x-sh; charset=utf-8"), "risky content type wins over a benign name")
check(AttachmentRisk.isRisky(filename: "noext", contentType: "application/x-msdownload"), "risky content type without an extension")

// 0.2: Classic App theme, drawer side, column chooser, summary bar, drawer state, attachment chips.
do {
    check(ThemeChoice.allCases.count == 3 && ThemeChoice(rawValue: "classicApp") == .classicApp, "three themes")
    check(AppearanceSettings().drawerSide == .right, "drawer side defaults to Right")
    let suite = UserDefaults(suiteName: "posthutch.ui-logic-check.classic")!
    suite.removePersistentDomain(forName: "posthutch.ui-logic-check.classic")
    var a = AppearanceSettings(); a.theme = .classicApp; a.drawerSide = .left
    a.save(to: suite)
    let back = AppearanceSettings.load(from: suite)
    check(back.theme == .classicApp && back.drawerSide == .left, "classic theme and drawer side round trip")
    suite.set("bogus", forKey: AppearanceSettings.Keys.drawerSide)
    check(AppearanceSettings.load(from: suite).drawerSide == .right, "unknown drawer side falls back to Right")

    // Columns.
    check(ColumnSet.defaults(classic: false).stored == ["status", "date", "from", "subject"], "modern default columns are today's list")
    check(ColumnSet.defaults(classic: true).contains(.number) && ColumnSet.defaults(classic: true).contains(.flag), "classic shows Flag and Number by default")
    check(ListColumn.offered.contains(.to) && ListColumn.offered.contains(.attachments), "To and Attachments are offered")
    check(ListColumn.offered.count == 10, "ten columns offered")
    check(ColumnSet.defaults(classic: false, sent: true).contains(.to) && !ColumnSet.defaults(classic: false, sent: true).contains(.from), "Sent shows To instead of From")
    check(ListColumn.tableOrder(classic: true).count == ListColumn.allCases.count && Set(ListColumn.tableOrder(classic: false)).count == ListColumn.allCases.count, "table orders list every column once")
    var cols = ColumnSet.defaults(classic: false)
    cols = cols.toggled(.number)
    check(cols.contains(.number), "toggle shows a column")
    cols = cols.toggled(.from)
    check(!cols.contains(.from) && cols.contains(.subject), "From can be hidden while Subject stays")
    check(!cols.canToggle(.subject) && cols.toggled(.subject) == cols, "the last of From/Subject cannot be hidden")
    check(ColumnSet(visible: [.size]).contains(.subject), "a set with neither From nor Subject gets Subject")
    check(ColumnSet(visible: [.from, .to, .attachments]).stored == ["from", "to", "attachments"], "To and Attachments are kept")
    check(ColumnSet.restored(["bogus"]) == nil && ColumnSet.restored(nil) == nil, "nothing usable stored means defaults")
    check(ColumnSet.restored(["date", "bogus", "from"])?.stored == ["date", "from"], "stored names restore, unknown ones ignored")
    let ls = ListStateStore(defaults: suite)
    check(ls.columns(mailboxId: 5) == nil, "no columns stored yet")
    ls.setColumns(ColumnSet(visible: [.date, .from, .account]), mailboxId: 5)
    ls.setColumns(ColumnSet(visible: [.subject]), mailboxId: 6)
    check(ls.columns(mailboxId: 5)?.stored == ["date", "from", "account"] && ls.columns(mailboxId: 6)?.stored == ["subject"], "columns persist per mailbox")
    suite.removePersistentDomain(forName: "posthutch.ui-logic-check.classic")

    // Summary bar.
    check(SummaryBar.size(6_000) == "6.0 KB" && SummaryBar.size(1_358_000) == "1.4 MB" && SummaryBar.size(12) == "12 bytes", "summary sizes")
    check(SummaryBar.text(total: 38, totalBytes: 1_358_000, unread: 3, selected: 1, selectedBytes: 6_000, deleted: 0)
        == "38 messages (1.4 MB) \u{2014} 3 unread \u{2014} 1 selected (6.0 KB) \u{2014} 0 deleted", "full summary line")
    check(SummaryBar.text(total: 1, unread: 0, selected: 0) == "1 message \u{2014} 0 unread", "summary leaves out what is unknown or empty")

    // Drawer.
    var drawer = DrawerState()
    check(drawer.isOpen && drawer.width == 260, "drawer defaults: open, 260pt")
    let dsuite = UserDefaults(suiteName: "posthutch.ui-logic-check.drawer")!
    dsuite.removePersistentDomain(forName: "posthutch.ui-logic-check.drawer")
    drawer.isOpen = false; drawer.width = 300
    drawer.save(to: dsuite)
    check(DrawerState.load(from: dsuite) == drawer, "drawer state round trip")
    dsuite.set(9999.0, forKey: "posthutch.drawer.width")
    check(DrawerState.load(from: dsuite).width == DrawerState.maxWidth, "stored drawer width is clamped")
    dsuite.removePersistentDomain(forName: "posthutch.ui-logic-check.drawer")
    check(DrawerState.clamp(10) == 180 && DrawerState.clamp(.nan) == 260, "drawer width bounds")
    let win = CGRect(x: 100, y: 100, width: 800, height: 600)
    let right = DrawerGeometry.frame(window: win, contentTopInset: 78, width: 260, side: .right, revealed: 1)
    check(right.minX == win.maxX && right.width == 260 && right.minY == 125 && right.maxY == win.maxY - 78, "right drawer sits beside the window, below the toolbar and above the footer")
    check(right.height == 600 - 78 - 25, "drawer height is the content area less the footer")
    check(DrawerGeometry.frame(window: win, contentTopInset: 78, width: 260, side: .right, revealed: 0).minX == win.maxX - 260, "closed right drawer is tucked behind the window")
    let left = DrawerGeometry.frame(window: win, contentTopInset: 78, width: 260, side: .left, revealed: 1)
    check(left.maxX == win.minX, "left drawer sits beside the window")
    check(DrawerGeometry.frame(window: CGRect(x: 0, y: 0, width: 800, height: 50), contentTopInset: 78, width: 260, side: .left, revealed: 1).height == 0, "drawer height never goes negative")
    check(DrawerGeometry.width(dragTo: win.maxX + 300, window: win, side: .right) == 300 && DrawerGeometry.width(dragTo: win.minX - 300, window: win, side: .left) == 300, "dragging the outer edge sets the width")

    // Attachment chips: the drag decision is passed in, never recomputed.
    let pdf = AttachmentChipModel.make(name: "cabin-receipt.pdf", contentType: "application/pdf", size: 61_000, mayDragOut: true)
    check(pdf.kind == .pdf && pdf.badge == "PDF" && pdf.canDragOut && pdf.sizeText == "61.0 KB", "pdf chip")
    let cmd = AttachmentChipModel.make(name: "install.command", contentType: nil, size: 100, mayDragOut: false)
    check(!cmd.canDragOut && cmd.kind == .program && cmd.caption.contains("use Save"), "a program chip cannot be dragged and says to use Save")
    check(AttachmentChipModel.make(name: "noext", contentType: nil, size: 1, mayDragOut: true).badge == "FILE", "no extension shows FILE")
    check(AttachmentChipModel.kind(filename: "x", contentType: "image/png") == .image, "kind from content type")
    // The wrappers agree with AttachmentRisk for the names the chip logic is fed.
    check(AttachmentRisk.isRisky(filename: "install.command", contentType: nil) && !AttachmentRisk.isRisky(filename: "route.gpx", contentType: nil), "risk and chip eligibility agree")
}

Task { @MainActor in
    let pager = MessagePager(pageSize: 100, maxPages: 8)
    var loaded = 0
    pager.onPageLoaded = { _ in loaded += 1 }
    pager.reset(count: total, fetch: fakeFetch)
    check(pager.summary(at: 5) == nil, "unloaded row is nil")
    for step in stride(from: 0, to: total, by: 7_919) {
        pager.request(row: step)
        try? await Task.sleep(nanoseconds: 2_000_000)
    }
    try? await Task.sleep(nanoseconds: 100_000_000)
    check(pager.loadedPageCount <= 8, "page cache bounded (\(pager.loadedPageCount))")
    check(counter.maxLimit <= 100, "no fetch larger than a page (\(counter.maxLimit))")
    check(loaded > 10, "pages delivered")
    pager.request(row: 54_321)
    try? await Task.sleep(nanoseconds: 100_000_000)
    check(pager.summary(at: 54_321)?.id == 54_321, "row maps to the right message")
    let chosen = try? await pager.summaries(forRows: IndexSet([3, 99_999, 54_321]))
    check(chosen?.map(\.id).sorted() == [3, 54_321, 99_999], "arbitrary rows resolved")
    // A reset drops stale in-flight loads.
    pager.reset(count: 10, fetch: fakeFetch)
    check(pager.loadedPageCount == 0 && pager.count == 10, "reset clears")
    if failures == 0 { print("ui-logic-check: ok") }
    exit(failures == 0 ? 0 : 1)
}
RunLoop.main.run()
