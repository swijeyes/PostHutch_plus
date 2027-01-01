// SECURITY-SENSITIVE (Opus-tier edits only): the one way the UI shows a
// message body. It owns a WKWebView built from `MessageWebViewConfiguration`,
// loads only the core-built document with `baseURL: nil`, and switches the
// remote-content rule list per message.
import AppKit
import WebKit

@MainActor
public final class MessageWebViewController: NSViewController {
    public let cidHandler = CIDSchemeHandler()
    public let navigationPolicy = MessageWebViewNavigationPolicy()
    public private(set) var webView: WKWebView!

    private var blockRemote: WKContentRuleList?
    private var allowRemote: WKContentRuleList?
    private var pending: (document: String, messageId: Int64, remoteAllowed: Bool)?

    /// Allowed message zoom, in percent (0.5).
    public static let zoomRange: ClosedRange<Int> = 50...300
    /// The current message zoom, in percent (100 = actual size).
    public private(set) var zoomPercent: Int = 100

    /// Clamps a zoom request to `zoomRange`.
    public static func clampZoom(_ percent: Int) -> Int {
        min(max(percent, zoomRange.lowerBound), zoomRange.upperBound)
    }

    /// Zooms the message body (text and images) to `percent`, clamped to
    /// 50...300, via `WKWebView.pageZoom`. Kept across messages shown in
    /// this controller. Only changes the zoom factor: no script, no
    /// configuration change, the document and its CSP are untouched.
    public func setZoom(_ percent: Int) {
        zoomPercent = Self.clampZoom(percent)
        webView?.pageZoom = CGFloat(zoomPercent) / 100
    }

    public override func loadView() {
        let config = MessageWebViewConfiguration.make(cidHandler: cidHandler)
        let webView = WKWebView(frame: .zero, configuration: config)
        webView.navigationDelegate = navigationPolicy
        webView.uiDelegate = navigationPolicy
        webView.allowsBackForwardNavigationGestures = false
        webView.allowsMagnification = true
        webView.pageZoom = CGFloat(zoomPercent) / 100
        self.webView = webView
        view = webView
        MessageWebViewContentRules.compile { [weak self] block, allow in
            guard let self else { return }
            self.blockRemote = block
            self.allowRemote = allow
            if let p = self.pending {
                self.pending = nil
                self.show(document: p.document, messageId: p.messageId, remoteAllowed: p.remoteAllowed)
            }
        }
    }

    /// Shows a document built by the core (`MessageBody.documentHtml`).
    /// `remoteAllowed` must mirror the `MessageBody.remoteContent` state the
    /// core reported for this document. Until the rule lists are compiled the
    /// load is deferred (fail closed, never shown unblocked).
    public func show(document: String, messageId: Int64, remoteAllowed: Bool) {
        _ = view
        guard let blockRemote, let allowRemote else {
            pending = (document, messageId, remoteAllowed)
            return
        }
        let controller = webView.configuration.userContentController
        controller.removeAllContentRuleLists()
        controller.add(remoteAllowed ? allowRemote : blockRemote)
        cidHandler.currentMessageId = messageId
        navigationPolicy.prepareForLoad()
        webView.pageZoom = CGFloat(zoomPercent) / 100
        webView.loadHTMLString(document, baseURL: nil)
    }

    /// Clears the view (no message selected).
    public func clear() {
        cidHandler.currentMessageId = nil
        navigationPolicy.prepareForLoad()
        webView?.loadHTMLString("", baseURL: nil)
    }
}
