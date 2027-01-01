// A stack view with a translucent system-colour background that follows the
// appearance. A layer's `cgColor` is resolved once, so a plain
// `layer.backgroundColor = color.cgColor` keeps the colours of whichever
// appearance was active when it was set (wrong after a light/dark switch).
import AppKit

final class TintedStackView: NSStackView {
    var tint: NSColor = .clear { didSet { refreshTint() } }
    /// When set, the tint is re-read from here on every theme change (Modern flat tokens).
    var tintProvider: (() -> NSColor)? {
        didSet {
            refreshTint()
            if observer == nil {
                observer = NotificationCenter.default.addObserver(forName: .xmAppearanceChanged, object: nil, queue: .main) { [weak self] _ in
                    self?.refreshTint()
                }
            }
        }
    }
    private var observer: NSObjectProtocol?

    deinit { if let observer { NotificationCenter.default.removeObserver(observer) } }

    override init(frame: NSRect) {
        super.init(frame: frame)
        wantsLayer = true
    }

    required init?(coder: NSCoder) { super.init(coder: coder); wantsLayer = true }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        refreshTint()
    }

    private func refreshTint() {
        let color = tintProvider?() ?? tint
        effectiveAppearance.performAsCurrentDrawingAppearance { layer?.backgroundColor = color.cgColor }
    }
}
