// UI tests that need no mail server. Each launch uses a fresh throwaway data
// directory with in-memory secrets (debug-only `-XMUITestDataDir`); the seeded
// POP3 account points at a refused loopback port, so the main window has local
// folders but nothing is fetched. Run with `just test-ui` (needs a GUI session).
import XCTest

final class PosthutchUITests: XCTestCase {
    override func setUp() {
        continueAfterFailure = false
    }

    private func launch(seeded: Bool, dataDir: String? = nil, keepData: Bool = false) -> XCUIApplication {
        let app = XCUIApplication()
        app.launchArguments = ["-XMUITestDataDir", dataDir ?? "uitest-\(UUID().uuidString.prefix(8))"]
        if keepData { app.launchArguments += ["-XMUITestKeepDataDir", "YES"] }
        if seeded { app.launchArguments += ["-XMUITestSeedPop3", "YES"] }
        app.launch()
        return app
    }

    /// Finds an element by accessibility label or identifier, whatever its type.
    private func element(_ app: XCUIApplication, _ name: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label == %@ OR identifier == %@", name, name)).firstMatch
    }

    private func text(_ app: XCUIApplication, containing s: String) -> XCUIElement {
        app.staticTexts.matching(NSPredicate(format: "value CONTAINS %@ OR label CONTAINS %@", s, s)).firstMatch
    }

    /// Clicks the message list so it has keyboard focus.
    private func focusList(_ app: XCUIApplication) {
        let list = element(app, "Messages")
        XCTAssertTrue(list.waitForExistence(timeout: 15), "message list exists")
        list.click()
    }

    func testFirstRunShowsWizardWithEmptyDataDir() {
        let app = launch(seeded: false)
        XCTAssertTrue(text(app, containing: "Add an account").waitForExistence(timeout: 15))
    }

    func testPreferencesOpensWithCommandComma() {
        let app = launch(seeded: true)
        XCTAssertTrue(element(app, "Mailboxes").waitForExistence(timeout: 15))
        app.typeKey(",", modifierFlags: .command)
        XCTAssertTrue(app.windows["Settings"].waitForExistence(timeout: 10))
    }

    func testMainWindowShowsFolderTree() {
        let app = launch(seeded: true)
        XCTAssertTrue(element(app, "Mailboxes").waitForExistence(timeout: 15))
        XCTAssertTrue(element(app, "Messages").exists)
    }

    func testQuestionMarkWithListFocusedOpensCheatSheet() {
        let app = launch(seeded: true)
        focusList(app)
        app.typeText("?")
        XCTAssertTrue(text(app, containing: "Keyboard shortcuts").waitForExistence(timeout: 10))
    }

    func testCComposeOpensAndCompletionSurvivesEmptyAndShortInput() {
        let app = launch(seeded: true)
        focusList(app)
        app.typeText("c")
        let to = app.textFields["To"]
        XCTAssertTrue(to.waitForExistence(timeout: 10), "compose window opened")
        to.click()
        to.typeText("a")  // too short to complete
        to.typeText(XCUIKeyboardKey.delete.rawValue)
        to.typeText(XCUIKeyboardKey.delete.rawValue)  // empty field: nothing to complete
        to.typeText("zz")  // no known addresses: popup must not appear or crash
        sleep(1)  // past the completion debounce
        XCTAssertTrue(to.exists)
        XCTAssertEqual(to.value as? String, "zz")
    }

    func testPineKeysTypedInComposeFieldsDoNotTriggerCommands() {
        let app = launch(seeded: true)
        focusList(app)
        app.typeText("c")
        let to = app.textFields["To"]
        XCTAssertTrue(to.waitForExistence(timeout: 10))
        to.click()
        to.typeText("?dxcnj")
        XCTAssertEqual(to.value as? String, "?dxcnj")
        XCTAssertFalse(text(app, containing: "Keyboard shortcuts").exists, "cheat-sheet did not open")
        let subject = app.textFields["Subject"]
        subject.click()
        subject.typeText("dd?")
        XCTAssertEqual(subject.value as? String, "dd?")
        XCTAssertEqual(app.state, .runningForeground)
    }

    func testUndoWithNothingToUndoDoesNothingHarmful() {
        let app = launch(seeded: true)
        XCTAssertTrue(element(app, "Mailboxes").waitForExistence(timeout: 15))
        app.typeKey("z", modifierFlags: .command)
        XCTAssertEqual(app.state, .runningForeground)
        XCTAssertTrue(element(app, "Messages").exists)
    }

    // MARK: Phase 6: search, threaded view, filters
    //
    // The core has no insert API, so these tests run against the seeded, empty
    // POP3 INBOX: they check focus, typing, the empty state, inline errors and
    // Esc, not result rows (see docs/ESCALATIONS.md, "seed messages for UI tests").

    /// Focuses the list and presses `/`; returns the search field.
    private func focusSearchWithSlash(_ app: XCUIApplication) -> XCUIElement {
        XCTAssertTrue(text(app, containing: "No messages").waitForExistence(timeout: 20), "inbox opened")
        focusList(app)
        app.typeText("/")
        let field = element(app, "SearchField")
        XCTAssertTrue(field.waitForExistence(timeout: 10), "search field exists")
        return field
    }

    func testSlashFocusesSearchAndTypingFiltersTheList() {
        let app = launch(seeded: true)
        let field = focusSearchWithSlash(app)
        app.typeText("zzz")
        XCTAssertEqual(field.value as? String, "zzz", "the typed text went to the search field, not the list")
        XCTAssertTrue(text(app, containing: "No messages match").waitForExistence(timeout: 10), "list shows the search empty state")
    }

    func testBadSearchQueryShowsInlineErrorNotAnAlert() {
        let app = launch(seeded: true)
        _ = focusSearchWithSlash(app)
        app.typeText("is:bogus")
        XCTAssertTrue(text(app, containing: "Search problem").waitForExistence(timeout: 10), "inline query error")
        XCTAssertEqual(app.sheets.count, 0, "no alert sheet")
    }

    func testEscapeEndsSearchAndReturnsToTheMailbox() {
        let app = launch(seeded: true)
        let field = focusSearchWithSlash(app)
        app.typeText("zzz")
        XCTAssertTrue(text(app, containing: "No messages match").waitForExistence(timeout: 10))
        app.typeKey(XCUIKeyboardKey.escape.rawValue, modifierFlags: [])
        XCTAssertEqual(field.value as? String ?? "", "", "field cleared")
        XCTAssertFalse(text(app, containing: "No messages match").waitForExistence(timeout: 3), "search empty state gone")
        XCTAssertTrue(text(app, containing: "No messages").exists, "mailbox's own empty state is back")
    }

    func testSearchScopeControlOffersThreeScopes() {
        let app = launch(seeded: true)
        XCTAssertTrue(element(app, "Mailboxes").waitForExistence(timeout: 15))
        let scope = element(app, "SearchScope")
        XCTAssertTrue(scope.waitForExistence(timeout: 10), "scope control exists")
        scope.click()
        for title in ["This Mailbox", "This Account", "All Mail"] {
            XCTAssertTrue(app.menuItems[title].waitForExistence(timeout: 5), title)
        }
    }

    func testViewMenuHasThreadedToggle() {
        let app = launch(seeded: true)
        XCTAssertTrue(text(app, containing: "No messages").waitForExistence(timeout: 20))
        app.menuBars.menuBarItems["View"].click()
        let threaded = app.menuItems["Threaded"]
        XCTAssertTrue(threaded.waitForExistence(timeout: 5), "View > Threaded exists")
        XCTAssertTrue(threaded.isEnabled, "enabled with a mailbox open")
        threaded.click()
        XCTAssertTrue(text(app, containing: "Threaded view").waitForExistence(timeout: 10), "status explains threaded mode")
        XCTAssertEqual(app.state, .runningForeground)
    }

    func testFiltersTabOpensAndRefusesAnEmptyRule() {
        let app = launch(seeded: true)
        XCTAssertTrue(element(app, "Mailboxes").waitForExistence(timeout: 15))
        app.typeKey(",", modifierFlags: .command)
        let settings = app.windows["Settings"]
        XCTAssertTrue(settings.waitForExistence(timeout: 10))
        let tab = settings.toolbars.buttons["Filters"].firstMatch
        XCTAssertTrue(tab.waitForExistence(timeout: 10), "Filters tab")
        tab.click()
        XCTAssertTrue(settings.staticTexts.matching(NSPredicate(format: "value CONTAINS 'new mail only'")).firstMatch.waitForExistence(timeout: 10),
                      "the new-mail-only note is shown")
        settings.buttons["Add filter rule"].click()
        settings.buttons["Save filters"].click()
        XCTAssertTrue(settings.staticTexts.matching(NSPredicate(format: "value CONTAINS 'enter the text to look for'")).firstMatch.waitForExistence(timeout: 10),
                      "empty rule refused inline")
    }

    // MARK: Post-Phase-6 fixes: Tab order and remembered window sizes

    private func hasFocus(_ e: XCUIElement) -> Bool { (e.value(forKey: "hasKeyboardFocus") as? Bool) == true }

    private func waitForFocus(_ e: XCUIElement, _ what: String) {
        let ok = NSPredicate(format: "hasKeyboardFocus == true")
        let result = XCTWaiter().wait(for: [expectation(for: ok, evaluatedWith: e)], timeout: 5)
        XCTAssertEqual(result, .completed, what)
    }

    private func openCompose(_ app: XCUIApplication) -> XCUIElement {
        focusList(app)
        app.typeText("c")
        XCTAssertTrue(app.textFields["To"].waitForExistence(timeout: 10), "compose window opened")
        return app.windows.containing(.textField, identifier: "To").firstMatch
    }

    func testTabMovesThroughComposeFieldsAndShiftTabGoesBack() {
        let app = launch(seeded: true)
        _ = openCompose(app)
        app.textFields["To"].click()
        app.typeKey(XCUIKeyboardKey.tab.rawValue, modifierFlags: [])
        waitForFocus(app.textFields["Cc"], "Tab: To -> Cc")
        app.typeKey(XCUIKeyboardKey.tab.rawValue, modifierFlags: [])
        waitForFocus(app.textFields["Bcc"], "Tab: Cc -> Bcc")
        app.typeKey(XCUIKeyboardKey.tab.rawValue, modifierFlags: [])
        waitForFocus(app.textFields["Subject"], "Tab: Bcc -> Subject")
        app.typeKey(XCUIKeyboardKey.tab.rawValue, modifierFlags: [])
        waitForFocus(app.textViews["Message body"], "Tab: Subject -> body")
        app.typeKey(XCUIKeyboardKey.tab.rawValue, modifierFlags: [.shift])
        waitForFocus(app.textFields["Subject"], "Shift-Tab: body -> Subject")
        app.typeKey(XCUIKeyboardKey.tab.rawValue, modifierFlags: [.shift])
        waitForFocus(app.textFields["Bcc"], "Shift-Tab: Subject -> Bcc")
    }

    func testTabInBodyInsertsATabCharacter() {
        let app = launch(seeded: true)
        _ = openCompose(app)
        let body = app.textViews["Message body"]
        body.click()
        body.typeText("a")
        app.typeKey(XCUIKeyboardKey.tab.rawValue, modifierFlags: [])
        body.typeText("b")
        XCTAssertEqual(body.value as? String, "a\tb")
    }

    /// Drags the bottom-right corner of `window` by (dx, dy).
    private func resize(_ window: XCUIElement, dx: CGFloat, dy: CGFloat) {
        let corner = window.coordinate(withNormalizedOffset: CGVector(dx: 1, dy: 1)).withOffset(CGVector(dx: -2, dy: -2))
        corner.press(forDuration: 0.2, thenDragTo: corner.withOffset(CGVector(dx: dx, dy: dy)))
    }

    func testComposeWindowReopensAtItsLastSize() {
        let app = launch(seeded: true)
        var window = openCompose(app)
        resize(window, dx: -90, dy: 60)
        let size = window.frame.size
        app.typeKey("w", modifierFlags: .command)
        XCTAssertTrue(app.textFields["To"].waitForNonExistence(timeout: 10), "compose closed")
        window = openCompose(app)
        XCTAssertEqual(window.frame.size.width, size.width, accuracy: 2)
        XCTAssertEqual(window.frame.size.height, size.height, accuracy: 2)
    }

    func testMainWindowReopensAtItsSizeAfterRelaunch() {
        let dir = "uitest-keep-\(UUID().uuidString.prefix(8))"
        var app = launch(seeded: true, dataDir: dir)
        XCTAssertTrue(element(app, "Mailboxes").waitForExistence(timeout: 15))
        var window = app.windows.element(boundBy: 0)
        resize(window, dx: -70, dy: -50)
        let size = window.frame.size
        app.terminate()
        app = launch(seeded: true, dataDir: dir, keepData: true)
        XCTAssertTrue(element(app, "Mailboxes").waitForExistence(timeout: 15))
        window = app.windows.element(boundBy: 0)
        XCTAssertEqual(window.frame.size.width, size.width, accuracy: 2)
        XCTAssertEqual(window.frame.size.height, size.height, accuracy: 2)
    }

    // MARK: 0.2

    func testClassicThemeShowsMailboxesToggle() {
        let app = XCUIApplication()
        app.launchArguments = ["-XMUITestDataDir", "uitest-\(UUID().uuidString.prefix(8))", "-XMUITestSeedPop3", "YES",
                               "-PosthutchAppearanceTheme", "classicApp"]
        app.launch()
        XCTAssertTrue(app.buttons["Mailboxes"].waitForExistence(timeout: 15), "Classic App toolbar has the Mailboxes button")
    }

    func testRightClickOnListHeaderShowsColumnMenu() {
        let app = launch(seeded: true)
        let list = element(app, "Messages")
        XCTAssertTrue(list.waitForExistence(timeout: 15))
        let header = app.tables["Messages"].tableColumns.firstMatch
        if header.waitForExistence(timeout: 5) { header.rightClick() }
        XCTAssertTrue(app.menuItems["Number"].waitForExistence(timeout: 5), "column chooser lists Number")
        XCTAssertTrue(app.menuItems["Subject"].exists)
    }
}
