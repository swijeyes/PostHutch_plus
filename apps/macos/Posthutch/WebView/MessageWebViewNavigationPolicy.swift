// SECURITY-SENSITIVE (Opus-tier edits only): navigation and window policy for
// the message WebView (plan 9.3). Everything except the initial
// `loadHTMLString(_:baseURL: nil)` load is cancelled; clicked links are never
// followed inside the view, only handed to `onOpenLink` (which must show the
// real destination before opening it with the system).
import WebKit

@MainActor
public final class MessageWebViewNavigationPolicy: NSObject, WKNavigationDelegate, WKUIDelegate {
    /// Called with an http/https/mailto URL the user clicked. The UI shows the
    /// real destination (and a warning when the link text differs) first.
    public var onOpenLink: ((URL) -> Void)?

    private var initialLoadPending = false

    /// Arms the policy for exactly one initial document load.
    public func prepareForLoad() {
        initialLoadPending = true
    }

    /// Whether a URL may be handed to the system after confirmation.
    public nonisolated static func isOpenable(_ url: URL) -> Bool {
        guard let scheme = url.scheme?.lowercased() else { return false }
        return MessageWebViewPolicyConstants.openableLinkSchemes.contains(scheme)
    }

    /// The decision for one navigation; exposed for tests.
    public func decide(
        url: URL?, navigationType: WKNavigationType, isMainFrame: Bool
    ) -> WKNavigationActionPolicy {
        if initialLoadPending, navigationType == .other, isMainFrame,
            url?.absoluteString == "about:blank"
        {
            initialLoadPending = false
            return .allow
        }
        if navigationType == .linkActivated, let url, Self.isOpenable(url) {
            onOpenLink?(url)
        }
        return .cancel
    }

    public func webView(
        _ webView: WKWebView,
        decidePolicyFor navigationAction: WKNavigationAction,
        decisionHandler: @escaping @MainActor @Sendable (WKNavigationActionPolicy) -> Void
    ) {
        decisionHandler(
            decide(
                url: navigationAction.request.url,
                navigationType: navigationAction.navigationType,
                isMainFrame: navigationAction.targetFrame?.isMainFrame ?? false
            ))
    }

    /// No pop-up windows: `target=_blank` links go through `onOpenLink`.
    public func webView(
        _ webView: WKWebView,
        createWebViewWith configuration: WKWebViewConfiguration,
        for navigationAction: WKNavigationAction,
        windowFeatures: WKWindowFeatures
    ) -> WKWebView? {
        if navigationAction.navigationType == .linkActivated,
            let url = navigationAction.request.url, Self.isOpenable(url)
        {
            onOpenLink?(url)
        }
        return nil
    }
}

/// Non-isolated copies of the constants used from non-isolated contexts.
public enum MessageWebViewPolicyConstants {
    public static let openableLinkSchemes: Set<String> = ["http", "https", "mailto"]
}
