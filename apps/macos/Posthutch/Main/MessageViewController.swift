// Right pane: header block, remote-content banner, attachment menu, and the
// hardened WebView. The body is shown only through
// `MessageWebViewController.show(document:messageId:remoteAllowed:)`.
import AppKit

@MainActor
private final class CoreInlineParts: InlinePartProvider {
    let core: PosthutchCore
    init(core: PosthutchCore) { self.core = core }
    func inlinePart(messageId: Int64, contentId: String) throws -> (mimeType: String, data: Data)? {
        guard let part = try core.inlinePart(messageId: messageId, contentId: contentId) else { return nil }
        return (part.mimeType, part.data)
    }
}

@MainActor
final class MessageViewController: NSViewController {
    private let web = MessageWebViewController()
    private lazy var inlineParts = CoreInlineParts(core: AppModel.shared.core)

    private let subjectLabel = NSTextField(wrappingLabelWithString: "")
    private let envelope = NSImageView()
    private let warningLabel = NSTextField(wrappingLabelWithString: "")
    private let strip = AttachmentStripView()
    /// Flat looks: attachments sit in the header as small chips (the strip below the body is Ultra Modern's).
    private let inlineChips = InlineAttachmentChips()
    private let titleRule = HairlineView(token: .hairline)
    private let zoomBadge = NSTextField(labelWithString: "")
    private let zoomBadgeBox = NSView()
    private var stripHeight: NSLayoutConstraint!
    /// The label column (From / To / Date / Subject / Attachments) under the subject line.
    private let headerGrid = NSGridView()
    private var headerRows: [(label: NSTextField, value: NSTextField)] = []
    private let banner = TintedStackView()
    private let bannerLabel = NSTextField(labelWithString: "")
    private let placeholder = NSTextField(wrappingLabelWithString: "")
    private let header = TintedStackView()

    /// A hidden header still has its height; the placeholder state pins the separator to the top instead.
    private var sepBelowBanner: NSLayoutConstraint!
    private var sepAtTop: NSLayoutConstraint!
    /// Separator right under the header when the remote-content banner is hidden (a hidden banner keeps its
    /// layout height, which left a blank band under the header).
    private var sepBelowHeader: NSLayoutConstraint!
    private var headerCollapsed = true
    private func collapseHeader(_ on: Bool) {
        headerCollapsed = on
        updateSeparator()
    }

    private func updateSeparator() {
        sepBelowBanner.isActive = false; sepAtTop.isActive = false; sepBelowHeader.isActive = false
        (headerCollapsed ? sepAtTop : (banner.isHidden ? sepBelowHeader : sepBelowBanner)).isActive = true
    }

    /// The zoom the settings resolve to for this window's display; Zoom In/Out change `zoomPercent` until the default changes.
    private var lastDefaultZoom: Int?
    private var screenObserver: NSObjectProtocol?
    var zoomPercent: Int { web.zoomPercent }

    /// Applies the Messages zoom default (Settings) when it resolved to a different value than last time.
    func refreshDefaultZoom() {
        let wanted = Theme.shared.resolvedZoom(Theme.shared.settings.messageZoom, for: view.window)
        guard wanted != lastDefaultZoom else { return }
        lastDefaultZoom = wanted
        web.setZoom(wanted)
        updateZoomBadge()
    }

    /// View > Zoom In / Zoom Out (+1 / -1) and Actual Size (0): this viewer only, the saved default is untouched.
    func zoom(step: Int) {
        web.setZoom(step == 0 ? 100 : ZoomChoice.step(from: web.zoomPercent, by: step))
        updateZoomBadge()
    }

    /// The small "110%" pill at the header's right (flat looks).
    private func updateZoomBadge() {
        zoomBadge.stringValue = "\(web.zoomPercent)%"
        zoomBadgeBox.isHidden = !Theme.shared.isModern || current == nil
    }

    override func viewDidAppear() {
        super.viewDidAppear()
        refreshDefaultZoom()
        if screenObserver == nil, let window = view.window {
            // Automatic is re-evaluated when the window moves to another screen.
            screenObserver = NotificationCenter.default.addObserver(forName: NSWindow.didChangeScreenNotification, object: window, queue: .main) { [weak self] _ in
                Task { @MainActor in self?.refreshDefaultZoom() }
            }
        }
    }

    private var token = 0
    private var current: MessageBody?
    /// Called each time a message is shown (the message window titles itself from it).
    var onShown: ((MessageBody) -> Void)?
    var shownMessageId: Int64? { current?.id }

    override func loadView() {
        let root = ThemedBackgroundView(token: .paneBg)
        view = root
        addChild(web)
        web.cidHandler.provider = inlineParts
        // Links never open by themselves: the user sees the real destination
        // and any look-alike warning first (F-023).
        web.navigationPolicy.onOpenLink = { [weak self] url in self?.confirmOpenLink(url) }

        subjectLabel.font = .boldSystemFont(ofSize: 18)
        subjectLabel.maximumNumberOfLines = 3
        subjectLabel.isSelectable = true
        subjectLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        envelope.image = NSImage(systemSymbolName: "envelope.fill", accessibilityDescription: nil)
        envelope.symbolConfiguration = NSImage.SymbolConfiguration(pointSize: 18, weight: .regular)
        envelope.setContentHuggingPriority(.required, for: .horizontal)
        for _ in 0..<6 {
            let label = NSTextField(labelWithString: "")
            label.alignment = .right
            label.font = .systemFont(ofSize: 12, weight: .medium)
            let value = NSTextField(labelWithString: "")
            value.lineBreakMode = .byTruncatingTail
            value.isSelectable = true
            value.font = .systemFont(ofSize: 12)
            value.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
            headerRows.append((label, value))
            headerGrid.addRow(with: [label, value])
        }
        // Row 6 holds the chips (no label), row 5 the plain "Attachments:" text of Ultra Modern.
        headerGrid.row(at: 5).cell(at: 1).contentView = inlineChips
        headerRows[5].value.isHidden = true
        inlineChips.onSave = { [weak self] index in self?.saveAttachment(index: index) }
        headerGrid.column(at: 0).xPlacement = .trailing
        headerGrid.column(at: 0).width = 88
        headerGrid.column(at: 1).xPlacement = .leading
        headerGrid.rowSpacing = 3
        headerGrid.columnSpacing = 8
        warningLabel.font = .systemFont(ofSize: 12)
        warningLabel.textColor = .systemOrange
        warningLabel.isHidden = true
        strip.onSave = { [weak self] index in self?.saveAttachment(index: index) }
        strip.isHidden = true
        strip.translatesAutoresizingMaskIntoConstraints = false

        let titleRow = NSStackView(views: [envelope, subjectLabel])
        titleRow.orientation = .horizontal
        titleRow.alignment = .firstBaseline
        titleRow.spacing = 8
        header.orientation = .vertical
        header.alignment = .leading
        header.spacing = 8
        header.edgeInsets = NSEdgeInsets(top: 12, left: 16, bottom: 10, right: 16)
        titleRule.translatesAutoresizingMaskIntoConstraints = false
        for v in [titleRow, titleRule, headerGrid, warningLabel] { header.addArrangedSubview(v) }
        titleRule.widthAnchor.constraint(equalTo: header.widthAnchor).isActive = true
        titleRow.trailingAnchor.constraint(lessThanOrEqualTo: header.trailingAnchor, constant: -16).isActive = true
        headerGrid.trailingAnchor.constraint(lessThanOrEqualTo: header.trailingAnchor, constant: -16).isActive = true
        header.translatesAutoresizingMaskIntoConstraints = false

        bannerLabel.font = .systemFont(ofSize: 12)
        let once = NSButton(title: String(localized: "Load Remote Content"), target: self, action: #selector(loadRemoteOnce))
        let always = NSButton(title: String(localized: "Always for This Sender"), target: self, action: #selector(alwaysForSender))
        for b in [once, always] { b.controlSize = .small; b.bezelStyle = .rounded }
        banner.orientation = .horizontal
        banner.spacing = 8
        banner.edgeInsets = NSEdgeInsets(top: 4, left: 14, bottom: 4, right: 14)
        [bannerLabel, once, always].forEach(banner.addArrangedSubview)
        banner.isHidden = true
        banner.wantsLayer = true
        banner.tint = NSColor.systemYellow.withAlphaComponent(0.15)
        banner.translatesAutoresizingMaskIntoConstraints = false

        let separator = HairlineView(token: .hairline)
        sepBelowBanner = separator.topAnchor.constraint(equalTo: banner.bottomAnchor)
        sepAtTop = separator.topAnchor.constraint(equalTo: root.topAnchor)
        sepBelowHeader = separator.topAnchor.constraint(equalTo: header.bottomAnchor)
        separator.translatesAutoresizingMaskIntoConstraints = false
        web.view.translatesAutoresizingMaskIntoConstraints = false
        placeholder.alignment = .center
        placeholder.textColor = .secondaryLabelColor
        placeholder.translatesAutoresizingMaskIntoConstraints = false

        zoomBadge.translatesAutoresizingMaskIntoConstraints = false
        zoomBadgeBox.translatesAutoresizingMaskIntoConstraints = false
        zoomBadgeBox.wantsLayer = true
        zoomBadgeBox.layer?.cornerRadius = 8
        zoomBadgeBox.layer?.borderWidth = 1
        zoomBadgeBox.addSubview(zoomBadge)
        zoomBadgeBox.setAccessibilityLabel(String(localized: "Zoom"))
        [header, banner, separator, web.view, strip, placeholder, zoomBadgeBox].forEach(root.addSubview)
        NSLayoutConstraint.activate([
            zoomBadge.leadingAnchor.constraint(equalTo: zoomBadgeBox.leadingAnchor, constant: 6),
            zoomBadge.trailingAnchor.constraint(equalTo: zoomBadgeBox.trailingAnchor, constant: -6),
            zoomBadge.topAnchor.constraint(equalTo: zoomBadgeBox.topAnchor, constant: 1),
            zoomBadge.bottomAnchor.constraint(equalTo: zoomBadgeBox.bottomAnchor, constant: -1),
            zoomBadgeBox.topAnchor.constraint(equalTo: root.topAnchor, constant: 8),
            zoomBadgeBox.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -22),
        ])
        stripHeight = strip.heightAnchor.constraint(equalToConstant: 0)
        NSLayoutConstraint.activate([
            header.topAnchor.constraint(equalTo: root.topAnchor),
            header.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            header.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            banner.topAnchor.constraint(equalTo: header.bottomAnchor),
            banner.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            banner.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            sepBelowBanner,
            separator.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            separator.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            web.view.topAnchor.constraint(equalTo: separator.bottomAnchor),
            web.view.bottomAnchor.constraint(equalTo: strip.topAnchor),
            strip.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            strip.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            strip.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            stripHeight,
            web.view.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            web.view.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            placeholder.centerXAnchor.constraint(equalTo: root.centerXAnchor),
            placeholder.centerYAnchor.constraint(equalTo: root.centerYAnchor),
            placeholder.widthAnchor.constraint(lessThanOrEqualTo: root.widthAnchor, constant: -40),
        ])
        header.tintProvider = { Theme.shared.isModern ? Theme.shared.color(.paneBg) : .clear }
        NotificationCenter.default.addObserver(self, selector: #selector(applyTheme), name: .xmAppearanceChanged, object: nil)
        applyTheme()
        showPlaceholder(String(localized: "No message selected"))
    }

    /// Flat header colours in Modern flat; the system colours in Ultra Modern.
    @objc private func applyTheme() {
        let theme = Theme.shared
        subjectLabel.textColor = theme.color(.listText)
        if !theme.isModern { envelope.contentTintColor = theme.color(.accent) }
        for row in headerRows {
            row.label.textColor = theme.color(.listDim)
            row.value.textColor = theme.color(.listText)
            row.label.font = theme.headerLabelFont
            row.value.font = theme.headerValueFont
        }
        let flat = theme.isModern
        titleRule.isHidden = !flat
        zoomBadgeBox.isHidden = !flat || current == nil
        subjectLabel.font = theme.uiFont(size: flat ? 17 : 18, bold: true)
        if flat {
            envelope.image = MockupArt.image("env", size: 34, label: nil)
            envelope.symbolConfiguration = nil
            envelope.contentTintColor = nil
            envelope.setFrameSize(NSSize(width: 34, height: 26))
        } else {
            envelope.image = NSImage(systemSymbolName: "envelope.fill", accessibilityDescription: nil)
            envelope.symbolConfiguration = NSImage.SymbolConfiguration(pointSize: 18, weight: .regular)
        }
        zoomBadge.font = .systemFont(ofSize: 10)
        zoomBadge.textColor = theme.color(.listDim)
        view.effectiveAppearance.performAsCurrentDrawingAppearance { zoomBadgeBox.layer?.borderColor = theme.color(.headerBorder).cgColor }
        updateZoomBadge()
        placeholder.textColor = theme.color(.listDim)
        if view.window != nil { refreshDefaultZoom() }
        if let body = current { applyHeader(body) }
        // The core styles the body's scroll bar at fetch time: re-request the shown message when the look changed.
        if let model = AppModel.shared, current != nil {
            let before = bodyScrollerStamp
            model.applyBodyScroller()
            bodyScrollerStamp = model.bodyScrollerStamp
            if before != bodyScrollerStamp, let id = current?.id { show(messageId: id, force: true) }
        }
    }

    private lazy var bodyScrollerStamp = AppModel.shared?.bodyScrollerStamp ?? 0

    // MARK: Showing

    func showNothing(selectedCount: Int) {
        token += 1
        current = nil
        showPlaceholder(selectedCount > 1 ? String(localized: "\(selectedCount) messages selected") : String(localized: "No message selected"))
    }

    private func showPlaceholder(_ text: String) {
        web.clear()
        header.isHidden = true
        strip.isHidden = true
        stripHeight.constant = 0
        collapseHeader(true)
        banner.isHidden = true
        web.view.isHidden = true
        placeholder.stringValue = text
        placeholder.isHidden = false
    }

    func show(messageId: Int64, force: Bool = false) {
        // A list refresh re-selects the same message; do not reload it.
        if !force, current?.id == messageId, !web.view.isHidden { return }
        token += 1
        let mine = token
        let core = AppModel.shared.core
        Task {
            do {
                let body = try await core.messageBody(messageId: messageId, allowRemoteOnce: false)
                guard mine == token else { return }
                display(body)
            } catch {
                guard mine == token else { return }
                showPlaceholder(Describe.error(error))
            }
        }
    }

    private func display(_ body: MessageBody) {
        current = body
        placeholder.isHidden = true
        header.isHidden = false
        collapseHeader(false)
        web.view.isHidden = false

        applyHeader(body)
        onShown?(body)

        let attachments = body.attachments.filter { !$0.isInline }
        let inline = Theme.shared.isModern
        strip.show(messageId: body.id, attachments: inline ? [] : attachments, core: AppModel.shared.core)
        stripHeight.constant = inline || attachments.isEmpty ? 0 : AttachmentStripView.height
        inlineChips.show(messageId: body.id, attachments: inline ? attachments : [], core: AppModel.shared.core)
        updateZoomBadge()

        var remoteAllowed = false
        banner.isHidden = true
        switch body.remoteContent {
        case .blocked(let count):
            bannerLabel.stringValue = String(localized: "\(count) remote item\(count == 1 ? "" : "s") blocked to protect your privacy.")
            banner.isHidden = false
        case .allowedForMessage, .allowedForSender:
            remoteAllowed = true
        case .noneReferenced:
            break
        }
        updateSeparator()
        web.show(document: body.documentHtml, messageId: body.id, remoteAllowed: remoteAllowed)
    }

    /// Fills the header: envelope and large subject, then the label column.
    private func applyHeader(_ body: MessageBody) {
        let subject = body.subject.isEmpty ? String(localized: "(no subject)") : body.subject
        let to = Self.format(body.to) + (body.cc.isEmpty ? "" : String(localized: "   Cc: ") + Self.format(body.cc))
        let date = body.date.map { Date(timeIntervalSince1970: TimeInterval($0)) }
        subjectLabel.stringValue = subject
        let attachments = body.attachments.filter { !$0.isInline }
        let values: [(String, String)] = [
            (String(localized: "From:"), Self.format(body.from)),
            (String(localized: "To:"), to),
            (String(localized: "Date:"), date.map { Self.dateFormatter.string(from: $0) } ?? ""),
            (String(localized: "Subject:"), subject),
            (String(localized: "Attachments:"), attachments.map { $0.filename ?? String(localized: "attachment") }.joined(separator: ", ")),
        ]
        let flat = Theme.shared.isModern
        for (i, row) in headerRows.enumerated() where i < values.count {
            row.label.stringValue = values[i].0
            row.value.stringValue = values[i].1
            // Flat looks drop the plain Attachments line (the chips replace it) and Ultra Modern keeps it.
            headerGrid.row(at: i).isHidden = values[i].1.isEmpty || (flat && i == 4)
        }
        headerRows[5].label.stringValue = ""
        headerGrid.row(at: 5).isHidden = !flat || attachments.isEmpty

        var warnings: [String] = []
        if body.from.contains(where: \.suspiciousName) {
            warnings.append(String(localized: "The sender's display name looks like a different email address. Check the real address above."))
        }
        if let reply = body.replyTo.first, let from = body.from.first, reply.address.lowercased() != from.address.lowercased() {
            warnings.append(String(localized: "Replies go to \(reply.address), not the sender."))
        }
        warningLabel.stringValue = warnings.joined(separator: "\n")
        warningLabel.isHidden = warnings.isEmpty
    }

    #if DEBUG
    /// Snapshot tool only: shows a made-up message without the core.
    func debugShow(_ body: MessageBody) { display(body) }
    #endif

    private static let dateFormatter: DateFormatter = {
        let f = DateFormatter(); f.dateStyle = .medium; f.timeStyle = .short; return f
    }()

    private static func format(_ addresses: [AddressInfo]) -> String {
        addresses.map { a in
            if let n = a.name, !n.isEmpty { return "\(n) <\(a.address)>" }
            return a.address
        }.joined(separator: ", ")
    }

    // MARK: Actions

    @objc private func loadRemoteOnce() {
        guard let id = current?.id else { return }
        let core = AppModel.shared.core
        token += 1
        let mine = token
        Task {
            guard let body = try? await core.messageBody(messageId: id, allowRemoteOnce: true), mine == token else { return }
            display(body)
        }
    }

    @objc private func alwaysForSender() {
        guard let id = current?.id else { return }
        let core = AppModel.shared.core
        do { try core.setRemoteContentForSender(messageId: id, allowed: true) } catch {
            AppModel.shared.show(error: Describe.error(error), window: view.window)
            return
        }
        show(messageId: id, force: true)
    }

    /// Shows where a link really goes, with any warnings, before handing it
    /// to the system. Cancel is the default button.
    private func confirmOpenLink(_ url: URL) {
        guard MessageWebViewNavigationPolicy.isOpenable(url), let window = view.window else { return }
        let warnings = LinkSafety.warnings(for: url)
        let alert = NSAlert()
        alert.alertStyle = warnings.isEmpty ? .informational : .critical
        alert.messageText = warnings.isEmpty ? String(localized: "Open this link?") : String(localized: "This link may not go where it seems.")
        var lines = [LinkSafety.displayDestination(url)]
        for w in warnings {
            switch w {
            case .credentialsInURL: lines.append(String(localized: "The text before “@” is not the website; the real site is shown above."))
            case .punycodeHost(let h): lines.append(String(localized: "The address uses look-alike characters (\(h))."))
            case .mixedScriptHost(let h): lines.append(String(localized: "The address mixes alphabets, a common disguise (\(h))."))
            case .ipAddressHost(let h): lines.append(String(localized: "The link goes to a bare network address (\(h)), not a named website."))
            case .insecureHTTP: lines.append(String(localized: "The connection will not be encrypted."))
            }
        }
        alert.informativeText = lines.joined(separator: "\n\n")
        alert.addButton(withTitle: String(localized: "Cancel"))
        alert.addButton(withTitle: String(localized: "Open Link"))
        alert.beginSheetModal(for: window) { response in
            if response == .alertSecondButtonReturn { NSWorkspace.shared.open(url) }
        }
    }

    /// Asks before saving an attachment that could run code. Cancel is the
    /// default button.
    private func confirmRiskySave(name: String, window: NSWindow) async -> Bool {
        let alert = NSAlert()
        alert.alertStyle = .critical
        alert.messageText = String(localized: "“\(name)” may be a program, script, or installer.")
        alert.informativeText = String(localized: "Opening it could run code from the sender. Save it only if you trust the sender and expected this file.")
        alert.addButton(withTitle: String(localized: "Cancel"))
        alert.addButton(withTitle: String(localized: "Save Anyway"))
        alert.buttons[1].hasDestructiveAction = true
        return await alert.beginSheetModal(for: window) == .alertSecondButtonReturn
    }

    /// The attachment chips ask to save by index; this is the same path the menu used.
    private func saveAttachment(index: UInt32) {
        let item = NSMenuItem()
        item.tag = Int(index)
        saveAttachment(item)
    }

    @objc private func saveAttachment(_ sender: NSMenuItem) {
        guard let id = current?.id, let window = view.window else { return }
        let index = UInt32(sender.tag)
        let core = AppModel.shared.core
        Task {
            do {
                let data = try await Task.detached { try core.attachmentData(messageId: id, index: index) }.value
                let name = AttachmentExport.safeFilename(data.filename)
                // Plan 9.3 / F-007: warn before saving anything that could run code.
                if AttachmentRisk.isRisky(filename: name, contentType: data.contentType) {
                    guard await confirmRiskySave(name: name, window: window) else { return }
                }
                let panel = NSSavePanel()
                panel.nameFieldStringValue = name
                guard await panel.beginSheetModal(for: window) == .OK, let url = panel.url else { return }
                try AttachmentExport.write(data.data, to: url)
            } catch {
                AppModel.shared.show(error: Describe.error(error), window: window)
            }
        }
    }
}
