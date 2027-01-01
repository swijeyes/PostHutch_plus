// SwiftUI lists and scroll views (Settings, sheets, the Outbox) are NSScrollViews underneath.
// `.themedScrollers()` finds the one behind the view it is attached to and gives it the
// themed bars through `Theme.style(scrollView:)`, again on every appearance change.
import AppKit
import SwiftUI

private final class ScrollerFinderView: NSView {
    private var observer: NSObjectProtocol?

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        restyleSoon()
        if observer == nil {
            observer = NotificationCenter.default.addObserver(forName: .xmAppearanceChanged, object: nil, queue: .main) { [weak self] _ in
                Task { @MainActor in self?.restyle() }
            }
        }
    }

    deinit { if let observer { NotificationCenter.default.removeObserver(observer) } }

    func restyleSoon() { DispatchQueue.main.async { [weak self] in Task { @MainActor in self?.restyle() } } }

    /// The nearest scroll view that is an ancestor of this view or inside one of its ancestors.
    private func restyle() {
        var ancestor: NSView? = superview
        while let current = ancestor {
            if let scroll = current as? NSScrollView ?? Self.firstScrollView(in: current) {
                Theme.shared.style(scrollView: scroll, alwaysGutter: true)
                return
            }
            ancestor = current.superview
        }
    }

    private static func firstScrollView(in view: NSView) -> NSScrollView? {
        var queue = view.subviews
        while !queue.isEmpty {
            let v = queue.removeFirst()
            if let s = v as? NSScrollView { return s }
            queue.append(contentsOf: v.subviews)
        }
        return nil
    }
}

private struct ThemedScrollers: NSViewRepresentable {
    func makeNSView(context: Context) -> NSView { ScrollerFinderView() }
    func updateNSView(_ view: NSView, context: Context) { (view as? ScrollerFinderView)?.restyleSoon() }
}

extension View {
    /// Styles the enclosing AppKit scroll view with the theme's scroll bars.
    func themedScrollers() -> some View { background(ThemedScrollers().frame(width: 0, height: 0)) }
}
