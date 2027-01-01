// The compose window (AppKit): To/Cc/Bcc with address completion, subject,
// plain-text body, attachments, Save Draft, and Send with the send-undo
// banner. All mail logic is the core's; this file only collects what the user
// typed into a `ComposeDraft` and shows what the core says.
//
// Threading: every core call is awaited (async FFI) or run detached; the
// main thread never blocks on the network.
import AppKit

/// Cmd-Z cancels a held send instead of undoing text while the banner shows.
final class ComposeWindow: NSWindow {
    /// Returns true if it cancelled a held send (the key press is consumed).
    var cancelHeldSend: (() -> Bool)?
    /// Cmd-Return while the toolbar (not the bottom button) carries Send; true if it sent.
    var sendRequested: (() -> Bool)?
    /// Files dropped from the Finder anywhere on the window (0.2). The controller stages them
    /// through the same path, size gate and errors as the Attach picker.
    var onFileDrop: (([URL]) -> Void)?

    static func fileURLs(in info: NSDraggingInfo) -> [URL] {
        (info.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL]) ?? []
    }

    func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        Self.fileURLs(in: sender).isEmpty ? [] : .copy
    }

    func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        let urls = Self.fileURLs(in: sender)
        guard !urls.isEmpty else { return false }
        onFileDrop?(urls)
        return true
    }

    override func performKeyEquivalent(with event: NSEvent) -> Bool {
        let mods = event.modifierFlags.intersection(.deviceIndependentFlagsMask)
        if mods == .command, event.charactersIgnoringModifiers == "z", cancelHeldSend?() == true { return true }
        if mods == .command, event.keyCode == 36 || event.keyCode == 76, sendRequested?() == true { return true }
        return super.performKeyEquivalent(with: event)
    }
}

/// The body text view would insert a dropped file's path as text; a file drop attaches it instead.
private final class ComposeBodyTextView: NSTextView {
    var onFileDrop: (([URL]) -> Void)?

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        ComposeWindow.fileURLs(in: sender).isEmpty ? super.draggingEntered(sender) : .copy
    }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        let urls = ComposeWindow.fileURLs(in: sender)
        guard !urls.isEmpty else { return super.performDragOperation(sender) }
        onFileDrop?(urls)
        return true
    }
}

/// Field editor for the recipient fields: completion works on the address
/// being typed (after the last comma), not on the whole field.
private final class RecipientFieldEditor: NSTextView {
    var onFileDrop: (([URL]) -> Void)?

    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        ComposeWindow.fileURLs(in: sender).isEmpty ? super.draggingEntered(sender) : .copy
    }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        let urls = ComposeWindow.fileURLs(in: sender)
        guard !urls.isEmpty else { return super.performDragOperation(sender) }
        onFileDrop?(urls)
        return true
    }

    /// Set by the controller: moves focus after a suggestion was chosen with Tab / Shift-Tab.
    var leaveAfterCompletion: ((_ backwards: Bool) -> Void)?

    override var rangeForUserCompletion: NSRange {
        Recipients.activeTokenRange(in: string, caret: selectedRange().location)
    }

    /// Tab in the suggestion popup accepts the highlighted suggestion (the
    /// default handling) and then moves on, as it does with no popup (ADR-0065).
    override func insertCompletion(_ word: String, forPartialWordRange charRange: NSRange, movement: Int, isFinal flag: Bool) {
        super.insertCompletion(word, forPartialWordRange: charRange, movement: movement, isFinal: flag)
        guard flag, movement == NSTabTextMovement || movement == NSBacktabTextMovement else { return }
        leaveAfterCompletion?(movement == NSBacktabTextMovement)
    }
}

@MainActor
final class ComposeWindowController: NSWindowController, NSWindowDelegate, NSTextFieldDelegate, NSTextViewDelegate, NSToolbarDelegate {
    private(set) var draft: ComposeDraft

    private let fromPopup = NSPopUpButton()
    private let fromLabel = NSTextField(labelWithString: "")
    private let toField = NSTextField()
    private let ccField = NSTextField()
    private let bccField = NSTextField()
    private let subjectField = NSTextField()
    private let bodyView = ComposeBodyTextView()
    private let attachmentStack = NSStackView()
    private let statusLabel = NSTextField(labelWithString: "")
    private let zoomLabel = NSTextField(labelWithString: "")
    private var composeZoom = 100
    private var lastDefaultZoom: Int?
    private var screenObserver: NSObjectProtocol?
    private let attachButton = NSButton(title: String(localized: "Attach..."), target: nil, action: nil)
    private let saveButton = NSButton(title: String(localized: "Save Draft"), target: nil, action: nil)
    private let sendButton = NSButton(title: String(localized: "Send"), target: nil, action: nil)
    private let banner = TintedStackView()
    private let bannerLabel = NSTextField(labelWithString: "")
    private let bodyScroll = NSScrollView()
    private let rootBackground = ThemedBackgroundView(token: .windowBg)
    /// Modern flat shows Send / Attach / Save Draft as flat-icon toolbar items and hides the bottom buttons.
    private var toolbarItems: [NSToolbarItem.Identifier: NSToolbarItem] = [:]
    private let recipientEditor = RecipientFieldEditor()

    private struct Snapshot: Equatable {
        var to, cc, bcc, subject, body: String
        var attachments: [Int64]
    }
    private var saved: Snapshot
    private var initialBody: String
    private var accountPickable: Bool

    private struct Hold { var outboxId: Int64; var sendAt: Int64; var timer: Timer; var cancelling = false }
    private var hold: Hold?
    private var busy = false
    private var allowClose = false
    private var suppressCompletion = false
    private var completionTask: Task<Void, Never>?

    /// Set by the coordinator to forget this window when it closes.
    var onClosed: ((ComposeWindowController) -> Void)?

    /// Which of the simultaneously open compose windows this is (0 = first);
    /// it decides the cascade offset.
    let cascadeIndex: Int
    private var persistFrame = false
    private var lastTabEvent: TimeInterval = -1
    private static let frameKey = "PosthutchComposeFrame"

    init(draft: ComposeDraft, cascadeIndex: Int = 0) {
        self.cascadeIndex = cascadeIndex
        self.draft = draft
        self.initialBody = draft.body
        self.saved = Snapshot(to: Recipients.format(draft.to), cc: Recipients.format(draft.cc), bcc: Recipients.format(draft.bcc),
                              subject: draft.subject, body: draft.body, attachments: draft.attachments.map(\.id))
        self.accountPickable = draft.draftId == nil && draft.inReplyTo == nil && draft.subject.isEmpty && draft.to.isEmpty
        let window = ComposeWindow(contentRect: NSRect(x: 0, y: 0, width: 640, height: 560),
                                   styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        window.minSize = NSSize(width: 460, height: 360)
        window.isReleasedWhenClosed = false
        super.init(window: window)
        window.delegate = self
        window.cancelHeldSend = { [weak self] in self?.cancelHeldSend() ?? false }
        // Files dragged in from the Finder attach, wherever on the window they land.
        let dropped: ([URL]) -> Void = { [weak self] urls in
            guard let self, self.hold == nil else { return }
            Task { await self.stage(urls) }
        }
        window.onFileDrop = dropped
        bodyView.onFileDrop = dropped
        recipientEditor.onFileDrop = dropped
        window.registerForDraggedTypes([.fileURL])
        buildContent(in: window)
        fill()
        // One shared size for every compose window (the AppKit autosave name
        // would refuse a second live window), cascaded by `cascadeIndex`.
        let area = (NSScreen.main ?? NSScreen.screens.first)?.visibleFrame ?? NSRect(x: 0, y: 0, width: 1440, height: 900)
        var savedFrame: NSRect?
        if let string = UserDefaults.standard.string(forKey: Self.frameKey) {
            let r = NSRectFromString(string)
            if r.width > 0, r.height > 0 { savedFrame = r }
        }
        window.setFrame(ComposeFrame.frame(saved: savedFrame, index: cascadeIndex, centeredIn: area), display: false)
        persistFrame = true
    }

    private func rememberFrame() {
        guard persistFrame, let window else { return }
        let base = ComposeFrame.base(from: window.frame, index: cascadeIndex)
        UserDefaults.standard.set(NSStringFromRect(base), forKey: Self.frameKey)
    }

    func windowDidResize(_ notification: Notification) { rememberFrame() }
    func windowDidMove(_ notification: Notification) { rememberFrame() }

    required init?(coder: NSCoder) { fatalError("not used") }

    // MARK: Layout

    private func buildContent(in window: NSWindow) {
        func label(_ s: String) -> NSTextField {
            let l = NSTextField(labelWithString: s)
            l.alignment = .right
            l.textColor = .secondaryLabelColor
            l.widthAnchor.constraint(equalToConstant: 62).isActive = true
            return l
        }
        func row(_ title: String, _ view: NSView) -> NSStackView {
            let r = NSStackView(views: [label(title), view])
            r.orientation = .horizontal
            r.alignment = .firstBaseline
            r.spacing = 8
            return r
        }
        for (field, name) in [(toField, String(localized: "To")), (ccField, String(localized: "Cc")), (bccField, String(localized: "Bcc")), (subjectField, String(localized: "Subject"))] {
            field.delegate = self
            field.usesSingleLineMode = true
            field.lineBreakMode = .byTruncatingTail
            field.setAccessibilityLabel(name)
            field.cell?.isScrollable = true
        }
        subjectField.placeholderString = String(localized: "Subject")
        fromPopup.target = self
        fromPopup.action = #selector(accountChanged(_:))
        fromPopup.setAccessibilityLabel(String(localized: "From"))
        fromLabel.lineBreakMode = .byTruncatingTail
        let fromRow = row(String(localized: "From:"), accountPickable ? fromPopup : fromLabel)

        attachmentStack.orientation = .vertical
        attachmentStack.alignment = .leading
        attachmentStack.spacing = 2

        bodyView.isRichText = false
        bodyView.allowsUndo = true
        bodyView.isAutomaticQuoteSubstitutionEnabled = false
        bodyView.isAutomaticDashSubstitutionEnabled = false
        bodyView.isAutomaticTextReplacementEnabled = false
        bodyView.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        bodyView.textContainerInset = NSSize(width: 8, height: 8)
        bodyView.isVerticallyResizable = true
        bodyView.isHorizontallyResizable = false
        bodyView.autoresizingMask = [.width]
        bodyView.textContainer?.widthTracksTextView = true
        bodyView.delegate = self
        bodyView.setAccessibilityLabel(String(localized: "Message body"))
        let scroll = bodyScroll
        scroll.documentView = bodyView
        scroll.hasVerticalScroller = true
        scroll.borderType = .bezelBorder

        bannerLabel.lineBreakMode = .byTruncatingTail
        let cancel = NSButton(title: String(localized: "Cancel Send"), target: self, action: #selector(cancelSendPressed))
        cancel.setAccessibilityLabel(String(localized: "Cancel send"))
        banner.setViews([NSImageView(image: NSImage(systemSymbolName: "paperplane", accessibilityDescription: String(localized: "Sending")) ?? NSImage()), bannerLabel, NSView(), cancel], in: .leading)
        banner.orientation = .horizontal
        banner.edgeInsets = NSEdgeInsets(top: 6, left: 10, bottom: 6, right: 10)
        banner.wantsLayer = true
        banner.tint = NSColor.controlAccentColor.withAlphaComponent(0.15)
        banner.layer?.cornerRadius = 6
        banner.isHidden = true
        banner.setAccessibilityLabel(String(localized: "Send undo"))

        statusLabel.textColor = .secondaryLabelColor
        statusLabel.font = .systemFont(ofSize: 11)
        statusLabel.lineBreakMode = .byTruncatingTail
        attachButton.target = self; attachButton.action = #selector(attach(_:))
        saveButton.target = self; saveButton.action = #selector(saveDraftPressed(_:))
        sendButton.target = self; sendButton.action = #selector(send(_:))
        sendButton.keyEquivalent = "\r"
        sendButton.keyEquivalentModifierMask = [.command]
        sendButton.bezelStyle = .rounded
        zoomLabel.font = .systemFont(ofSize: 11)
        zoomLabel.textColor = .secondaryLabelColor
        zoomLabel.setAccessibilityLabel(String(localized: "Zoom"))
        let buttons = NSStackView(views: [attachButton, saveButton, statusLabel, NSView(), zoomLabel, sendButton])
        buttons.orientation = .horizontal
        buttons.spacing = 8

        let stack = NSStackView(views: [banner, fromRow, row(String(localized: "To:"), toField), row(String(localized: "Cc:"), ccField), row(String(localized: "Bcc:"), bccField),
                                        row(String(localized: "Subject:"), subjectField), attachmentStack, scroll, buttons])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 6
        stack.edgeInsets = NSEdgeInsets(top: 10, left: 12, bottom: 10, right: 12)
        stack.translatesAutoresizingMaskIntoConstraints = false
        let root = rootBackground
        root.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: root.topAnchor), stack.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: root.leadingAnchor), stack.trailingAnchor.constraint(equalTo: root.trailingAnchor),
        ])
        // Full-width rows.
        for v in stack.arrangedSubviews where v !== attachmentStack {
            v.trailingAnchor.constraint(equalTo: stack.trailingAnchor, constant: -12).isActive = true
        }
        scroll.heightAnchor.constraint(greaterThanOrEqualToConstant: 160).isActive = true
        window.contentView = root
        window.initialFirstResponder = draft.to.isEmpty ? toField : bodyView
        // Explicit key view loop: To, Cc, Bcc, Subject, Body, back to To. The
        // stack view does not provide one and AppKit does not guess it.
        window.autorecalculatesKeyViewLoop = false
        let loop: [NSView] = [toField, ccField, bccField, subjectField, bodyView]
        for (a, b) in zip(loop, loop.dropFirst()) { a.nextKeyView = b }
        bodyView.nextKeyView = toField
        recipientEditor.leaveAfterCompletion = { [weak self] backwards in self?.moveFocus(backwards: backwards) }
        let toolbar = NSToolbar(identifier: "PosthutchComposeToolbar")
        toolbar.delegate = self
        window.toolbar = toolbar
        (window as? ComposeWindow)?.sendRequested = { [weak self] in
            guard let self, self.sendButton.isHidden, self.sendButton.isEnabled else { return false }
            self.send(nil)
            return true
        }
        NotificationCenter.default.addObserver(self, selector: #selector(applyTheme), name: .xmAppearanceChanged, object: nil)
        applyTheme()
    }

    // MARK: Theme and toolbar

    private enum ToolItem {
        static let send = NSToolbarItem.Identifier("composeSend")
        static let attach = NSToolbarItem.Identifier("composeAttach")
        static let save = NSToolbarItem.Identifier("composeSaveDraft")
    }

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] { [ToolItem.send, ToolItem.attach, ToolItem.save] }
    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] { toolbarDefaultItemIdentifiers(toolbar) }

    func toolbar(_ toolbar: NSToolbar, itemForItemIdentifier id: NSToolbarItem.Identifier, willBeInsertedIntoToolbar flag: Bool) -> NSToolbarItem? {
        let table: [NSToolbarItem.Identifier: (ToolbarIcon, String, Selector)] = [
            ToolItem.send: (.send, String(localized: "Send"), #selector(send(_:))),
            ToolItem.attach: (.attach, String(localized: "Attach"), #selector(attach(_:))),
            ToolItem.save: (.saveDraft, String(localized: "Save Draft"), #selector(saveDraftPressed(_:))),
        ]
        guard let (icon, title, action) = table[id] else { return nil }
        let item = NSToolbarItem(itemIdentifier: id)
        item.label = title
        item.toolTip = title
        item.image = icon.image(label: title)
        item.target = self
        item.action = action
        toolbarItems[id] = item
        return item
    }

    @objc private func applyTheme() {
        let theme = Theme.shared
        guard let window else { return }
        let modern = theme.isModern
        window.titlebarAppearsTransparent = modern
        window.backgroundColor = modern ? theme.color(.chromeBg) : .windowBackgroundColor
        window.toolbar?.isVisible = modern
        window.toolbar?.displayMode = .iconAndLabel
        for b in [attachButton, saveButton, sendButton] { b.isHidden = modern }
        for (id, item) in toolbarItems {
            let icon: ToolbarIcon = id == ToolItem.send ? .send : id == ToolItem.attach ? .attach : .saveDraft
            item.image = icon.image(label: item.label)
        }
        bodyView.backgroundColor = theme.color(.listBg)
        bodyView.textColor = theme.color(.listText)
        bodyView.insertionPointColor = theme.color(.listText)
        bodyScroll.borderType = modern ? .lineBorder : .bezelBorder
        bodyScroll.backgroundColor = theme.color(.listBg)
        theme.style(scrollView: bodyScroll, alwaysGutter: true)
        refreshDefaultZoom()
        watchScreen()
    }

    private func fill() {
        toField.stringValue = Recipients.format(draft.to)
        ccField.stringValue = Recipients.format(draft.cc)
        bccField.stringValue = Recipients.format(draft.bcc)
        subjectField.stringValue = draft.subject
        bodyView.string = draft.body
        // Replies start with the caret above the quoted text.
        bodyView.setSelectedRange(NSRange(location: 0, length: 0))
        let accounts = AppModel.shared.accounts
        fromPopup.removeAllItems()
        for a in accounts {
            fromPopup.addItem(withTitle: a.config.email)
            fromPopup.lastItem?.tag = Int(truncatingIfNeeded: a.id)
        }
        fromPopup.selectItem(withTag: Int(truncatingIfNeeded: draft.accountId))
        fromLabel.stringValue = AppModel.shared.account(draft.accountId)?.config.email ?? ""
        rebuildAttachments()
        updateTitle()
    }

    private func updateTitle() {
        let s = subjectField.stringValue.trimmingCharacters(in: .whitespaces)
        window?.title = s.isEmpty ? String(localized: "New Message") : s
    }

    // MARK: Collecting

    private func collect() -> ComposeDraft {
        var d = draft
        d.to = Recipients.parse(toField.stringValue)
        d.cc = Recipients.parse(ccField.stringValue)
        d.bcc = Recipients.parse(bccField.stringValue)
        d.subject = Recipients.stripControls(subjectField.stringValue)
        d.body = bodyView.string
        return d
    }

    private func snapshot() -> Snapshot {
        Snapshot(to: Recipients.format(Recipients.parse(toField.stringValue)), cc: Recipients.format(Recipients.parse(ccField.stringValue)),
                 bcc: Recipients.format(Recipients.parse(bccField.stringValue)), subject: subjectField.stringValue,
                 body: bodyView.string, attachments: draft.attachments.map(\.id))
    }

    private var isDirty: Bool { snapshot() != saved }

    private func setEditable(_ on: Bool) {
        for f in [toField, ccField, bccField, subjectField] { f.isEditable = on }
        bodyView.isEditable = on
        fromPopup.isEnabled = on
        for b in [attachButton, saveButton, sendButton] { b.isEnabled = on }
        for item in toolbarItems.values { item.isEnabled = on }
        attachmentStack.arrangedSubviews.forEach { ($0 as? NSStackView)?.arrangedSubviews.compactMap { $0 as? NSButton }.forEach { $0.isEnabled = on } }
    }

    private func say(_ text: String) { statusLabel.stringValue = text }

    // MARK: Zoom

    /// Scales the body text to `percent` (the font size; the window and the fields keep their size).
    private func setComposeZoom(_ percent: Int) {
        composeZoom = min(max(percent, 50), 300)
        bodyView.font = .monospacedSystemFont(ofSize: 13 * CGFloat(composeZoom) / 100, weight: .regular)
        // Shown only when not 100%.
        zoomLabel.stringValue = composeZoom == 100 ? "" : "\(composeZoom)%"
    }

    /// Applies the Compose zoom default when it resolved to a different value than last time.
    private func refreshDefaultZoom() {
        let wanted = Theme.shared.resolvedZoom(Theme.shared.settings.composeZoom, for: window)
        guard wanted != lastDefaultZoom else { return }
        lastDefaultZoom = wanted
        setComposeZoom(wanted)
    }

    @objc func zoomInContent(_ sender: Any?) { setComposeZoom(ZoomChoice.step(from: composeZoom, by: 1)) }
    @objc func zoomOutContent(_ sender: Any?) { setComposeZoom(ZoomChoice.step(from: composeZoom, by: -1)) }
    @objc func zoomActualSize(_ sender: Any?) { setComposeZoom(100) }

    private func watchScreen() {
        guard screenObserver == nil, let window else { return }
        screenObserver = NotificationCenter.default.addObserver(forName: NSWindow.didChangeScreenNotification, object: window, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.refreshDefaultZoom() }
        }
    }

    // MARK: Account

    @objc private func accountChanged(_ sender: NSPopUpButton) {
        guard let item = sender.selectedItem else { return }
        let id = Int64(item.tag)
        guard id != draft.accountId else { return }
        let untouched = bodyView.string == initialBody
        draft.accountId = id
        guard untouched else { return }
        // Still the blank body: take the new account's signature.
        let core = AppModel.shared.core
        Task {
            if let fresh = try? await Task.detached(operation: { try core.newDraft(accountId: id) }).value, bodyView.string == initialBody {
                initialBody = fresh.body
                bodyView.string = fresh.body
                bodyView.setSelectedRange(NSRange(location: 0, length: 0))
                saved.body = fresh.body
            }
        }
    }

    // MARK: Attachments

    private func rebuildAttachments() {
        attachmentStack.arrangedSubviews.forEach { $0.removeFromSuperview() }
        for a in draft.attachments {
            let size = ByteCountFormatter.string(fromByteCount: Int64(clamping: a.size), countStyle: .file)
            let name = NSTextField(labelWithString: "\(a.filename)  (\(size))")
            name.lineBreakMode = .byTruncatingMiddle
            let remove = NSButton(image: NSImage(systemSymbolName: "xmark.circle.fill", accessibilityDescription: String(localized: "Remove \(a.filename)")) ?? NSImage(),
                                  target: self, action: #selector(removeAttachment(_:)))
            remove.isBordered = false
            remove.tag = Int(truncatingIfNeeded: a.id)
            let icon = NSImageView(image: NSImage(systemSymbolName: "paperclip", accessibilityDescription: String(localized: "Attachment")) ?? NSImage())
            let r = NSStackView(views: [icon, name, remove])
            r.spacing = 4
            attachmentStack.addArrangedSubview(r)
        }
        attachmentStack.isHidden = draft.attachments.isEmpty
    }

    @objc private func removeAttachment(_ sender: NSButton) {
        draft.attachments.removeAll { Int(truncatingIfNeeded: $0.id) == sender.tag }
        rebuildAttachments()
    }

    @objc private func attach(_ sender: Any?) {
        guard let window else { return }
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.canChooseDirectories = false
        panel.canChooseFiles = true
        panel.prompt = String(localized: "Attach")
        panel.beginSheetModal(for: window) { [weak self] response in
            guard response == .OK, let self else { return }
            let urls = panel.urls
            Task { await self.stage(urls) }
        }
    }

    /// Checks each file's size against the core's limits BEFORE reading it,
    /// then stages it. Problems are collected and shown once.
    private func stage(_ urls: [URL]) async {
        let core = AppModel.shared.core
        let policy = core.corePolicy()
        var problems: [String] = []
        for url in urls {
            let name = url.lastPathComponent
            let values = try? url.resourceValues(forKeys: [.fileSizeKey, .isRegularFileKey])
            guard values?.isRegularFile == true else { problems.append(String(localized: "\"\(name)\" is not a regular file.")); continue }
            let size = values?.fileSize.map(Int64.init)
            let verdict = AttachmentGate.check(fileSize: size, existing: draft.attachments, policy: policy)
            if let text = AttachmentGate.message(verdict, filename: name) { problems.append(text); continue }
            say(String(localized: "Adding \(name)..."))
            do {
                let data = try await Task.detached { try Data(contentsOf: url, options: .mappedIfSafe) }.value
                // The file may have grown between the size check and the read.
                let again = AttachmentGate.check(fileSize: Int64(data.count), existing: draft.attachments, policy: policy)
                if let text = AttachmentGate.message(again, filename: name) { problems.append(text); continue }
                let ref = try await core.stageAttachment(filename: name, contentType: AttachmentGate.contentType(forFilename: name), data: data)
                draft.attachments.append(ref)
                rebuildAttachments()
            } catch {
                problems.append("\"\(name)\": " + Describe.error(error))
            }
        }
        say("")
        if !problems.isEmpty { AppModel.shared.show(error: problems.joined(separator: "\n"), window: window) }
    }

    // MARK: Saving

    @objc private func saveDraftPressed(_ sender: Any?) { Task { _ = await saveDraft() } }

    @discardableResult
    private func saveDraft() async -> Bool {
        guard !busy else { return false }
        busy = true
        defer { busy = false }
        let d = collect()
        do {
            let result = try await AppModel.shared.core.saveDraft(draft: d)
            draft.draftId = result.draftId
            saved = snapshot()
            say(String(localized: "Draft saved"))
            AppModel.shared.outbox.refresh()
            return true
        } catch {
            AppModel.shared.show(error: Describe.error(error), window: window)
            return false
        }
    }

    // MARK: Sending

    @objc private func send(_ sender: Any?) {
        guard hold == nil, !busy else { return }
        let d = collect()
        let all = d.to + d.cc + d.bcc
        if all.isEmpty {
            AppModel.shared.show(error: String(localized: "Add at least one recipient."), window: window)
            window?.makeFirstResponder(toField)
            return
        }
        let bad = Recipients.incomplete(all)
        if !bad.isEmpty {
            let list = bad.prefix(3).map { "\"\($0)\"" }.joined(separator: ", ")
            let verb = bad.count == 1 ? String(localized: "is not a complete email address") : String(localized: "are not complete email addresses")
            AppModel.shared.show(error: String(localized: "\(list) \(verb). Use the form name@example.com."), window: window)
            return
        }
        Task {
            if d.subject.trimmingCharacters(in: .whitespaces).isEmpty, !(await confirmEmptySubject()) { return }
            await perform(send: d)
        }
    }

    private func confirmEmptySubject() async -> Bool {
        guard let window else { return false }
        let alert = NSAlert()
        alert.messageText = String(localized: "Send without a subject?")
        alert.informativeText = String(localized: "This message has no subject.")
        alert.addButton(withTitle: String(localized: "Cancel"))
        alert.addButton(withTitle: String(localized: "Send Anyway"))
        return await alert.beginSheetModal(for: window) == .alertSecondButtonReturn
    }

    private func perform(send d: ComposeDraft) async {
        busy = true
        setEditable(false)
        say(String(localized: "Queuing..."))
        do {
            let receipt = try await AppModel.shared.core.sendMessage(draft: d)
            draft = d
            draft.draftId = receipt.draftId
            saved = snapshot()
            AppModel.shared.outbox.refresh()
            busy = false
            if SendHold.isHeld(sendAt: receipt.sendAt, now: Date()) {
                beginHold(outboxId: receipt.outboxId, sendAt: receipt.sendAt)
            } else {
                finish(message: String(localized: "Sending message..."))
            }
        } catch {
            busy = false
            setEditable(true)
            say("")
            AppModel.shared.show(error: Describe.error(error), window: window)
        }
    }

    private func beginHold(outboxId: Int64, sendAt: Int64) {
        let timer = Timer.scheduledTimer(withTimeInterval: 0.25, repeats: true) { [weak self] _ in
            Task { @MainActor in self?.tickHold() }
        }
        hold = Hold(outboxId: outboxId, sendAt: sendAt, timer: timer)
        banner.isHidden = false
        say("")
        tickHold()
    }

    private func tickHold() {
        guard let h = hold else { return }
        let left = SendHold.secondsRemaining(sendAt: h.sendAt, now: Date())
        if left == 0 {
            h.timer.invalidate()
            hold = nil
            finish(message: String(localized: "Sending message..."))
        } else {
            bannerLabel.stringValue = SendHold.banner(secondsRemaining: left)
        }
    }

    @objc private func cancelSendPressed() { _ = cancelHeldSend() }

    /// Cancels the held send (button or Cmd-Z). Returns true if there was one.
    private func cancelHeldSend() -> Bool {
        guard var h = hold, !h.cancelling else { return hold != nil }
        h.cancelling = true
        hold = h
        Task {
            let withdrawn = await AppModel.shared.outbox.cancel(outboxId: h.outboxId)
            hold?.timer.invalidate()
            hold = nil
            banner.isHidden = true
            if withdrawn {
                setEditable(true)
                say(String(localized: "Send cancelled. Your message is still here."))
                window?.makeFirstResponder(bodyView)
            } else {
                // Sending already started: it may be on the wire and cannot be recalled.
                finish(message: String(localized: "Too late to cancel: the message was already being sent."))
            }
        }
        return true
    }

    /// Closes the window after the message is handed to the sender task.
    private func finish(message: String) {
        AppModel.shared.postStatusMessage(message)
        allowClose = true
        window?.close()
    }

    // MARK: Closing

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        if allowClose || hold != nil || !isDirty { return true }
        let alert = NSAlert()
        alert.messageText = String(localized: "Save this message as a draft?")
        alert.informativeText = draft.draftId == nil ? String(localized: "Discarding loses what you typed.") : String(localized: "Discarding also deletes the saved draft.")
        alert.addButton(withTitle: String(localized: "Save Draft"))
        alert.addButton(withTitle: String(localized: "Cancel"))
        alert.addButton(withTitle: String(localized: "Discard"))
        alert.beginSheetModal(for: sender) { [weak self] response in
            guard let self else { return }
            switch response {
            case .alertFirstButtonReturn:
                Task { if await self.saveDraft() { self.allowClose = true; self.window?.close() } }
            case .alertThirdButtonReturn:
                Task {
                    if let id = self.draft.draftId { try? await AppModel.shared.outbox.discard(draftId: id) }
                    self.allowClose = true
                    self.window?.close()
                }
            default: break
            }
        }
        return false
    }

    func windowWillClose(_ notification: Notification) {
        completionTask?.cancel()
        hold?.timer.invalidate()
        onClosed?(self)
    }

    // MARK: Text delegates

    func controlTextDidChange(_ obj: Notification) {
        guard let field = obj.object as? NSTextField else { return }
        if field === subjectField { updateTitle(); return }
        defer { suppressCompletion = false }
        guard !suppressCompletion, let editor = field.currentEditor() as? NSTextView else { return }
        let range = Recipients.activeTokenRange(in: editor.string, caret: editor.selectedRange().location)
        completionTask?.cancel()
        guard range.length >= 2 else { return }
        let prefix = (editor.string as NSString).substring(with: range)
        let accountId = draft.accountId
        // Debounced: wait for a pause in typing, ask the core off the main
        // thread, and show the popup only if the token is still the same.
        completionTask = Task { [weak editor] in
            try? await Task.sleep(nanoseconds: 150_000_000)
            guard !Task.isCancelled, let directory = AppModel.shared?.addresses else { return }
            guard let found = await directory.query(accountId: accountId, prefix: prefix), !found.isEmpty else { return }
            guard !Task.isCancelled, let editor, editor.window?.firstResponder === editor else { return }
            let now = Recipients.activeTokenRange(in: editor.string, caret: editor.selectedRange().location)
            guard now.length >= 2, (editor.string as NSString).substring(with: now) == prefix else { return }
            editor.complete(nil)
        }
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        if selector == #selector(NSResponder.deleteBackward(_:)) || selector == #selector(NSResponder.deleteForward(_:)) { suppressCompletion = true }
        // Every address field and the subject: Tab / Shift-Tab always move focus.
        let key: ComposeTab.Key?
        if selector == #selector(NSResponder.insertTab(_:)) { key = .tab }
        else if selector == #selector(NSResponder.insertBacktab(_:)) { key = .backtab }
        else { key = nil }
        guard let key else { return false }
        let field: ComposeTab.Field = control === subjectField ? .subject : .recipient
        completionTask?.cancel()
        return perform(ComposeTab.action(field: field, key: key), from: control)
    }

    /// The body: Tab types a tab (default), Shift-Tab and Control-Tab leave it.
    func textView(_ textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        guard textView === bodyView else { return false }
        let key: ComposeTab.Key
        if selector == #selector(NSResponder.insertBacktab(_:)) { key = .backtab }
        else if selector == #selector(NSResponder.insertTabIgnoringFieldEditor(_:)) { key = .controlTab }
        else { return false }
        return perform(ComposeTab.action(field: .body, key: key), from: bodyView)
    }

    private func perform(_ action: ComposeTab.Action, from view: NSView) -> Bool {
        switch action {
        case .insertTab: return false
        case .next: moveFocus(backwards: false, from: view)
        case .previous: moveFocus(backwards: true, from: view)
        }
        return true
    }

    /// Moves focus along the key view loop, once per key event (the completion
    /// popup and the command path can both see the same Tab press).
    private func moveFocus(backwards: Bool, from view: NSView? = nil) {
        guard let window else { return }
        let stamp = NSApp.currentEvent?.timestamp ?? -1
        if stamp >= 0, stamp == lastTabEvent { return }
        lastTabEvent = stamp
        let origin: NSView? = view ?? [toField, ccField, bccField, subjectField].first { $0.currentEditor() != nil }
        guard let origin else { return }
        if backwards { window.selectKeyView(preceding: origin) } else { window.selectKeyView(following: origin) }
    }

    func control(_ control: NSControl, textView: NSTextView, completions words: [String],
                 forPartialWordRange charRange: NSRange, indexOfSelectedItem index: UnsafeMutablePointer<Int>) -> [String] {
        let prefix = (textView.string as NSString).substring(with: charRange)
        index.pointee = -1
        return AppModel.shared.addresses.cached(prefix: prefix).map(Recipients.format)
    }

    func windowWillReturnFieldEditor(_ sender: NSWindow, to client: Any?) -> Any? {
        guard let field = client as? NSTextField, [toField, ccField, bccField].contains(where: { $0 === field }) else { return nil }
        recipientEditor.isFieldEditor = true
        return recipientEditor
    }
}
