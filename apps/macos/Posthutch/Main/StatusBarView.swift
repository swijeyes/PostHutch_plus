// Bottom bar: sync state, transient action results, and the certificate
// review button when a sync stopped on an untrusted or changed certificate.
import AppKit

@MainActor
final class StatusBarView: NSView {
    private let label = NSTextField(labelWithString: "")
    private let spinner = NSProgressIndicator()
    private let reviewButton = NSButton(title: String(localized: "Review Certificate..."), target: nil, action: nil)
    private let hintLabel = NSTextField(labelWithString: "")
    private let outboxButton = NSButton(title: "", target: nil, action: nil)
    private let countLabel = NSTextField(labelWithString: "")
    private var centreClearance: [NSLayoutConstraint] = []
    private var messageTimer: Timer?
    private var showingMessage = false
    /// Modern flat and Classic App show a centred totals line ("3 unread / 18 total", or the long Classic line).
    var centerText = "" { didSet { countLabel.stringValue = centerText; countLabel.setAccessibilityValue(centerText) } }
    private var toolsBar: MailboxToolsBar?
    private var toolsWidth: NSLayoutConstraint?
    private let toolsDivider = HairlineView(token: .hairline)
    private var stackLeading: NSLayoutConstraint?
    private var stackView: NSStackView?
    /// Width of the sidebar column; the folder tools sit in that much of the footer's left end.
    var sidebarWidth: CGFloat = 0 { didSet { layoutTools() } }
    var onShowOutbox: (() -> Void)?
    var onReviewCertificate: ((AccountInfo, SyncStatus) -> Void)?
    private var reviewTarget: (AccountInfo, SyncStatus)?

    override init(frame: NSRect) {
        super.init(frame: frame)
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false
        label.font = .systemFont(ofSize: 11)
        label.textColor = .secondaryLabelColor
        label.lineBreakMode = .byTruncatingTail
        reviewButton.controlSize = .small
        reviewButton.bezelStyle = .rounded
        reviewButton.target = self
        reviewButton.action = #selector(review)
        reviewButton.isHidden = true
        hintLabel.font = .systemFont(ofSize: 11)
        hintLabel.textColor = .tertiaryLabelColor
        hintLabel.lineBreakMode = .byTruncatingHead
        hintLabel.setContentCompressionResistancePriority(.defaultLow - 1, for: .horizontal)
        hintLabel.setAccessibilityLabel(String(localized: "Keyboard hints"))
        outboxButton.controlSize = .small
        outboxButton.bezelStyle = .rounded
        outboxButton.target = self
        outboxButton.action = #selector(showOutbox)
        outboxButton.isHidden = true
        let stack = NSStackView(views: [spinner, label, NSView(), hintLabel, outboxButton, reviewButton])
        stack.orientation = .horizontal
        stack.spacing = 6
        stack.edgeInsets = NSEdgeInsets(top: 3, left: 10, bottom: 3, right: 10)
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        stackView = stack
        let leading = stack.leadingAnchor.constraint(equalTo: leadingAnchor)
        stackLeading = leading
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: topAnchor),
            stack.bottomAnchor.constraint(equalTo: bottomAnchor),
            leading,
            stack.trailingAnchor.constraint(equalTo: trailingAnchor),
            heightAnchor.constraint(equalToConstant: 24),
        ])
        label.setAccessibilityLabel(String(localized: "Status"))
        countLabel.alignment = .center
        countLabel.setAccessibilityLabel(String(localized: "Message count"))
        countLabel.translatesAutoresizingMaskIntoConstraints = false
        countLabel.setContentCompressionResistancePriority(.defaultHigh, for: .horizontal)
        addSubview(countLabel)
        NSLayoutConstraint.activate([
            countLabel.centerXAnchor.constraint(equalTo: centerXAnchor),
            countLabel.centerYAnchor.constraint(equalTo: centerYAnchor),
        ])
        // Modern flat only: the status text and the hints truncate before they reach the centred count.
        label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let leftClear = label.trailingAnchor.constraint(lessThanOrEqualTo: countLabel.leadingAnchor, constant: -8)
        let rightClear = hintLabel.leadingAnchor.constraint(greaterThanOrEqualTo: countLabel.trailingAnchor, constant: 8)
        for c in [leftClear, rightClear] { c.priority = .defaultHigh }
        centreClearance = [leftClear, rightClear]
        wantsLayer = true
        NotificationCenter.default.addObserver(self, selector: #selector(applyTheme), name: .xmAppearanceChanged, object: nil)
        applyTheme()
        NotificationCenter.default.addObserver(self, selector: #selector(outboxChanged), name: .xmOutboxChanged, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(refreshHints), name: NSWindow.didBecomeKeyNotification, object: nil)
        refreshHints()
        NotificationCenter.default.addObserver(self, selector: #selector(syncChanged), name: .xmSyncStatusChanged, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(syncChanged), name: .xmAccountsChanged, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(messageChanged), name: .xmStatusMessage, object: nil)
        syncChanged()
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    /// Puts the folder tools (+ - gear) at the left end, as wide as the sidebar column.
    func install(tools: MailboxToolsBar) {
        toolsBar = tools
        tools.translatesAutoresizingMaskIntoConstraints = false
        toolsDivider.translatesAutoresizingMaskIntoConstraints = false
        addSubview(tools)
        addSubview(toolsDivider)
        let width = tools.widthAnchor.constraint(equalToConstant: 0)
        toolsWidth = width
        NSLayoutConstraint.activate([
            tools.leadingAnchor.constraint(equalTo: leadingAnchor),
            tools.topAnchor.constraint(equalTo: topAnchor),
            tools.bottomAnchor.constraint(equalTo: bottomAnchor),
            width,
            toolsDivider.leadingAnchor.constraint(equalTo: tools.trailingAnchor),
            toolsDivider.widthAnchor.constraint(equalToConstant: 1),
            toolsDivider.topAnchor.constraint(equalTo: topAnchor),
            toolsDivider.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        layoutTools()
    }

    private func layoutTools() {
        let show = Theme.shared.isModern && !Theme.shared.isClassic && sidebarWidth > 0
        toolsBar?.isHidden = !show
        toolsDivider.isHidden = !show
        toolsWidth?.constant = show ? sidebarWidth : 0
        stackLeading?.constant = show ? sidebarWidth + 1 : 0
    }

    /// Modern flat and Classic App: the mockup's light grey footer gradient.
    override func draw(_ dirtyRect: NSRect) {
        guard Theme.shared.isModern else { return }
        NSGradient(starting: Theme.shared.color(.chromeTop), ending: Theme.shared.color(.chromeBottom))?.draw(in: bounds, angle: isFlipped ? 90 : 270)
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        applyTheme()
    }

    @objc private func applyTheme() {
        let theme = Theme.shared
        // Modern flat: a flat chrome bar with the count centred. Ultra Modern: as before.
        // Classic App shows the count in its summary bar instead.
        let centred = theme.isModern
        countLabel.isHidden = !centred
        for c in centreClearance { c.isActive = centred }
        countLabel.font = .systemFont(ofSize: 11)
        countLabel.textColor = theme.color(.listDim)
        label.textColor = theme.isModern ? theme.color(.listDim) : .secondaryLabelColor
        hintLabel.textColor = theme.isModern ? theme.color(.listDim) : .tertiaryLabelColor
        refreshHints()
        needsDisplay = true
        layoutTools()
    }

    @objc private func syncChanged() {
        guard let model = AppModel.shared else { return }
        let statuses = model.aggregateStatuses
        if statuses.contains(where: { $0.phase == .syncing }) { spinner.startAnimation(nil) } else { spinner.stopAnimation(nil) }
        if !showingMessage {
            label.stringValue = Describe.syncLine(statuses, hasAccounts: !model.accounts.isEmpty)
        }
        reviewTarget = nil
        for status in statuses where Describe.certificate(status.failure) != nil {
            if let account = model.account(status.accountId) { reviewTarget = (account, status); break }
        }
        reviewButton.isHidden = reviewTarget == nil
    }

    @objc private func messageChanged() {
        guard let text = AppModel.shared.statusMessage else { return }
        showingMessage = true
        label.stringValue = text
        messageTimer?.invalidate()
        messageTimer = Timer.scheduledTimer(withTimeInterval: 6, repeats: false) { [weak self] _ in
            Task { @MainActor in
                self?.showingMessage = false
                self?.syncChanged()
            }
        }
    }

    @objc private func outboxChanged() {
        let n = AppModel.shared.outbox.attention.count
        outboxButton.isHidden = n == 0
        outboxButton.title = n == 1 ? String(localized: "1 message not sent...") : String(localized: "\(n) messages not sent...")
    }

    @objc private func showOutbox() { onShowOutbox?() }

    /// The hint line comes from the core's keymap, so it follows remaps and
    /// Pine-purist mode changes.
    @objc func refreshHints() {
        guard let model = AppModel.shared else { return }
        let theme = Theme.shared
        hintLabel.stringValue = theme.isModern ? KeyHints.flatLine(model.core.keymap(), classic: theme.isClassic) : KeyHints.line(model.core.keymap())
    }

    @objc private func review() {
        if let (account, status) = reviewTarget { onReviewCertificate?(account, status) }
    }
}
