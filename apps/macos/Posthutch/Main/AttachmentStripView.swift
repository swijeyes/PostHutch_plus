// The attachment strip below a message body: one chip per file (type badge,
// name, size). A click (or Space/Return) asks to Save, which runs the existing
// save path including its warning for programs. Dragging a chip to the Finder
// uses a file promise, and the bytes reach the disk only through
// `AttachmentExport.write` with the name from `AttachmentExport.safeFilename`
// (ADR-0077). Programs and scripts are not offered for dragging; their chip says
// "use Save...".
import AppKit
import UniformTypeIdentifiers

/// Writes one attachment when the drop target asks for it. Called off the main
/// thread by AppKit, so it holds only immutable values.
private final class AttachmentPromise: NSObject, NSFilePromiseProviderDelegate, @unchecked Sendable {
    let core: PosthutchCore
    let messageId: Int64
    let index: UInt32
    let name: String
    private let queue: OperationQueue = {
        let q = OperationQueue()
        q.qualityOfService = .userInitiated
        q.maxConcurrentOperationCount = 1
        return q
    }()

    init(core: PosthutchCore, messageId: Int64, index: UInt32, name: String) {
        self.core = core
        self.messageId = messageId
        self.index = index
        self.name = name
    }

    func filePromiseProvider(_ provider: NSFilePromiseProvider, fileNameForType fileType: String) -> String { name }

    func operationQueue(for provider: NSFilePromiseProvider) -> OperationQueue { queue }

    func filePromiseProvider(_ provider: NSFilePromiseProvider, writePromiseTo url: URL, completionHandler: @escaping (Error?) -> Void) {
        do {
            let data = try core.attachmentData(messageId: messageId, index: index)
            // The bytes' own type is checked again: a drag never carries a program.
            guard AttachmentExport.mayDragOut(filename: name, contentType: data.contentType) else {
                throw CocoaError(.fileWriteNoPermission)
            }
            try AttachmentExport.write(data.data, to: url)
            completionHandler(nil)
        } catch {
            completionHandler(error)
        }
    }
}

@MainActor
private final class AttachmentChipView: NSView, NSDraggingSource {
    let model: AttachmentChipModel
    let info: AttachmentInfo
    private let promise: AttachmentPromise
    private var downPoint: NSPoint?
    private var dragging = false
    var onSave: ((UInt32) -> Void)?
    private var observer: NSObjectProtocol?

    /// The inline header form: a small type badge and the file name on one line, no frame (the mockup's header chips).
    private let compact: Bool

    init(info: AttachmentInfo, messageId: Int64, core: PosthutchCore, compact: Bool = false) {
        self.compact = compact
        self.info = info
        let name = AttachmentExport.safeFilename(info.filename)
        model = AttachmentChipModel.make(name: name, contentType: info.contentType, size: info.size,
                                         mayDragOut: AttachmentExport.mayDragOut(filename: name, contentType: info.contentType))
        promise = AttachmentPromise(core: core, messageId: messageId, index: info.index, name: name)
        super.init(frame: .zero)
        wantsLayer = true
        layer?.cornerRadius = 5
        layer?.borderWidth = compact ? 0 : 1
        translatesAutoresizingMaskIntoConstraints = false
        if compact { buildCompact() } else { build() }
        setAccessibilityRole(.button)
        setAccessibilityLabel("\(model.name), \(model.sizeText)")
        setAccessibilityHelp(model.caption)
        toolTip = model.canDragOut ? model.caption : String(localized: "Program or script \u{2014} use Save\u{2026}")
        refreshColors()
        observer = NotificationCenter.default.addObserver(forName: .xmAppearanceChanged, object: nil, queue: .main) { [weak self] _ in
            Task { @MainActor in self?.refreshColors() }
        }
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    deinit { if let observer { NotificationCenter.default.removeObserver(observer) } }

    private let nameLabel = NSTextField(labelWithString: "")
    private let captionLabel = NSTextField(labelWithString: "")
    private let badge = NSTextField(labelWithString: "")
    private let badgeBox = NSView()

    private func buildCompact() {
        badge.stringValue = Self.shortBadge(model.badge)
        badge.font = .systemFont(ofSize: 8, weight: .bold)
        badge.textColor = .white
        badge.alignment = .center
        badgeBox.wantsLayer = true
        badgeBox.layer?.cornerRadius = 2
        badgeBox.layer?.backgroundColor = NSColor(srgbRed: CGFloat((model.kind.badgeColor >> 16) & 0xff) / 255,
                                                  green: CGFloat((model.kind.badgeColor >> 8) & 0xff) / 255,
                                                  blue: CGFloat(model.kind.badgeColor & 0xff) / 255, alpha: 1).cgColor
        nameLabel.stringValue = model.name
        nameLabel.lineBreakMode = .byTruncatingMiddle
        for v in [badgeBox, nameLabel] { v.translatesAutoresizingMaskIntoConstraints = false; addSubview(v) }
        badge.translatesAutoresizingMaskIntoConstraints = false
        badgeBox.addSubview(badge)
        let trail = nameLabel.trailingAnchor.constraint(equalTo: trailingAnchor)
        trail.priority = .defaultHigh
        NSLayoutConstraint.activate([
            widthAnchor.constraint(lessThanOrEqualToConstant: 260),
            heightAnchor.constraint(equalToConstant: 18),
            badgeBox.leadingAnchor.constraint(equalTo: leadingAnchor),
            badgeBox.centerYAnchor.constraint(equalTo: centerYAnchor),
            badgeBox.heightAnchor.constraint(equalToConstant: 12),
            badge.leadingAnchor.constraint(equalTo: badgeBox.leadingAnchor, constant: 3),
            badge.trailingAnchor.constraint(equalTo: badgeBox.trailingAnchor, constant: -3),
            badge.centerYAnchor.constraint(equalTo: badgeBox.centerYAnchor),
            nameLabel.leadingAnchor.constraint(equalTo: badgeBox.trailingAnchor, constant: 4),
            nameLabel.centerYAnchor.constraint(equalTo: centerYAnchor),
            trail,
        ])
        nameLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    }

    /// "COMM" (a .command file) reads "CMD" in the small badge, as the mockup shows; other badges keep their first three letters.
    private static func shortBadge(_ badge: String) -> String { badge == "COMM" ? "CMD" : String(badge.prefix(3)) }

    private func build() {
        badge.stringValue = model.badge
        badge.font = .systemFont(ofSize: 8, weight: .bold)
        badge.textColor = .white
        badge.alignment = .center
        badgeBox.wantsLayer = true
        badgeBox.layer?.cornerRadius = 3
        badgeBox.layer?.backgroundColor = NSColor(srgbRed: CGFloat((model.kind.badgeColor >> 16) & 0xff) / 255,
                                                  green: CGFloat((model.kind.badgeColor >> 8) & 0xff) / 255,
                                                  blue: CGFloat(model.kind.badgeColor & 0xff) / 255, alpha: 1).cgColor
        nameLabel.stringValue = "\(model.name)  \(model.sizeText)"
        nameLabel.lineBreakMode = .byTruncatingMiddle
        captionLabel.stringValue = model.canDragOut ? model.caption : String(localized: "Program or script \u{2014} use Save\u{2026}")
        captionLabel.lineBreakMode = .byTruncatingTail
        for v in [badgeBox, nameLabel, captionLabel] { v.translatesAutoresizingMaskIntoConstraints = false; addSubview(v) }
        badge.translatesAutoresizingMaskIntoConstraints = false
        badgeBox.addSubview(badge)
        let trail = nameLabel.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -8)
        trail.priority = .defaultHigh
        NSLayoutConstraint.activate([
            widthAnchor.constraint(lessThanOrEqualToConstant: 280),
            heightAnchor.constraint(equalToConstant: 42),
            badgeBox.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 8),
            badgeBox.centerYAnchor.constraint(equalTo: centerYAnchor),
            badgeBox.widthAnchor.constraint(equalToConstant: 28),
            badgeBox.heightAnchor.constraint(equalToConstant: 28),
            badge.centerXAnchor.constraint(equalTo: badgeBox.centerXAnchor),
            badge.bottomAnchor.constraint(equalTo: badgeBox.bottomAnchor, constant: -3),
            nameLabel.leadingAnchor.constraint(equalTo: badgeBox.trailingAnchor, constant: 8),
            nameLabel.topAnchor.constraint(equalTo: topAnchor, constant: 6),
            trail,
            captionLabel.leadingAnchor.constraint(equalTo: nameLabel.leadingAnchor),
            captionLabel.topAnchor.constraint(equalTo: nameLabel.bottomAnchor, constant: 1),
            captionLabel.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -8),
        ])
        nameLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    }

    override var acceptsFirstResponder: Bool { true }
    override var focusRingMaskBounds: NSRect { bounds }
    override func drawFocusRingMask() { NSBezierPath(roundedRect: bounds, xRadius: 5, yRadius: 5).fill() }
    override func viewDidChangeEffectiveAppearance() { super.viewDidChangeEffectiveAppearance(); refreshColors() }

    private func refreshColors() {
        let theme = Theme.shared
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = compact ? nil : (dragging ? theme.color(.headerSortBg) : theme.color(.paneBg)).cgColor
            layer?.borderColor = theme.color(.chromeBorder).withAlphaComponent(0.6).cgColor
        }
        nameLabel.font = theme.uiFont(size: compact ? CGFloat(theme.settings.headerLabelSize.fontSize) : 11)
        nameLabel.textColor = compact && !model.canDragOut ? theme.color(.danger) : theme.color(.listText)
        captionLabel.font = theme.uiFont(size: 10)
        captionLabel.textColor = model.canDragOut ? theme.color(.listDim) : theme.color(.danger)
    }

    // MARK: Click = Save, drag = Finder

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        downPoint = event.locationInWindow
        dragging = false
    }

    override func mouseDragged(with event: NSEvent) {
        guard model.canDragOut, !dragging, let down = downPoint,
              hypot(event.locationInWindow.x - down.x, event.locationInWindow.y - down.y) > 4 else { return }
        dragging = true
        let fileType = UTType(filenameExtension: (model.name as NSString).pathExtension)?.identifier ?? UTType.data.identifier
        let provider = NSFilePromiseProvider(fileType: fileType, delegate: promise)
        let item = NSDraggingItem(pasteboardWriter: provider)
        item.setDraggingFrame(bounds, contents: snapshot())
        beginDraggingSession(with: [item], event: event, source: self)
        refreshColors()
    }

    override func mouseUp(with event: NSEvent) {
        defer { downPoint = nil }
        guard !dragging, bounds.contains(convert(event.locationInWindow, from: nil)) else { return }
        onSave?(info.index)
    }

    override func keyDown(with event: NSEvent) {
        if event.keyCode == 49 || event.keyCode == 36 { onSave?(info.index) } else { super.keyDown(with: event) }
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let menu = NSMenu()
        let save = NSMenuItem(title: String(localized: "Save\u{2026}"), action: #selector(saveFromMenu), keyEquivalent: "")
        save.target = self
        menu.addItem(save)
        return menu
    }

    @objc private func saveFromMenu() { onSave?(info.index) }

    private func snapshot() -> NSImage {
        let rep = bitmapImageRepForCachingDisplay(in: bounds)
        let image = NSImage(size: bounds.size)
        if let rep { cacheDisplay(in: bounds, to: rep); image.addRepresentation(rep) }
        return image
    }

    nonisolated func draggingSession(_ session: NSDraggingSession, sourceOperationMaskFor context: NSDraggingContext) -> NSDragOperation {
        context == .outsideApplication ? .copy : []
    }

    nonisolated func draggingSession(_ session: NSDraggingSession, endedAt screenPoint: NSPoint, operation: NSDragOperation) {
        Task { @MainActor in dragging = false; refreshColors() }
    }
}

/// The header's attachment row: one compact chip per file (click or Space to Save, drag to the Finder), same behaviour as the strip.
@MainActor
final class InlineAttachmentChips: NSStackView {
    var onSave: ((UInt32) -> Void)?

    init() {
        super.init(frame: .zero)
        orientation = .horizontal
        spacing = 12
        alignment = .centerY
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    func show(messageId: Int64, attachments: [AttachmentInfo], core: PosthutchCore) {
        arrangedSubviews.forEach { $0.removeFromSuperview() }
        for a in attachments {
            let chip = AttachmentChipView(info: a, messageId: messageId, core: core, compact: true)
            chip.onSave = { [weak self] index in self?.onSave?(index) }
            addArrangedSubview(chip)
        }
    }
}

@MainActor
final class AttachmentStripView: NSView {
    static let height: CGFloat = 96

    private let title = NSTextField(labelWithString: "")
    private let scroll = NSScrollView()
    private let row = NSStackView()
    private let rule = HairlineView(token: .hairline)
    /// Asks to save the attachment with this index (the existing Save path, with its warning for programs).
    var onSave: ((UInt32) -> Void)?

    override init(frame: NSRect) {
        super.init(frame: frame)
        title.translatesAutoresizingMaskIntoConstraints = false
        scroll.translatesAutoresizingMaskIntoConstraints = false
        rule.translatesAutoresizingMaskIntoConstraints = false
        row.orientation = .horizontal
        row.spacing = 8
        row.alignment = .centerY
        row.translatesAutoresizingMaskIntoConstraints = false
        scroll.documentView = row
        scroll.hasHorizontalScroller = true
        scroll.hasVerticalScroller = false
        scroll.drawsBackground = false
        scroll.horizontalScrollElasticity = .none
        scroll.setAccessibilityLabel(String(localized: "Attachments"))
        for v in [rule, title, scroll] { addSubview(v) }
        NSLayoutConstraint.activate([
            rule.topAnchor.constraint(equalTo: topAnchor),
            rule.leadingAnchor.constraint(equalTo: leadingAnchor),
            rule.trailingAnchor.constraint(equalTo: trailingAnchor),
            title.topAnchor.constraint(equalTo: rule.bottomAnchor, constant: 4),
            title.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 14),
            scroll.topAnchor.constraint(equalTo: title.bottomAnchor, constant: 3),
            scroll.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 14),
            scroll.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -14),
            scroll.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -4),
            row.heightAnchor.constraint(equalTo: scroll.contentView.heightAnchor),
            row.leadingAnchor.constraint(equalTo: scroll.contentView.leadingAnchor),
        ])
        NotificationCenter.default.addObserver(self, selector: #selector(applyTheme), name: .xmAppearanceChanged, object: nil)
        applyTheme()
    }

    required init?(coder: NSCoder) { fatalError("not used") }

    @objc private func applyTheme() {
        Theme.shared.style(scrollView: scroll)
        title.font = Theme.shared.uiFont(size: 11)
        title.textColor = Theme.shared.color(.listDim)
    }

    /// Shows one chip per non-inline attachment; hides the strip when there are none.
    func show(messageId: Int64, attachments: [AttachmentInfo], core: PosthutchCore) {
        row.arrangedSubviews.forEach { $0.removeFromSuperview() }
        isHidden = attachments.isEmpty
        guard !attachments.isEmpty else { return }
        for a in attachments {
            let chip = AttachmentChipView(info: a, messageId: messageId, core: core)
            chip.onSave = { [weak self] index in self?.onSave?(index) }
            row.addArrangedSubview(chip)
        }
        let count = attachments.count
        title.stringValue = count == 1
            ? String(localized: "1 attachment \u{00B7} drag to the Finder to save, or click to Save\u{2026}")
            : String(localized: "\(count) attachments \u{00B7} drag to the Finder to save, or click to Save\u{2026}")
    }
}
