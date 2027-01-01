// SECURITY-SENSITIVE (Opus-tier edits only): the WebView hardening contract,
// plan Section 9.3. `scripts/check-webview-hardening.sh` (run by `just ci`)
// greps this directory for forbidden settings and runs a runtime check of the
// configuration built here.
//
// Rules enforced on the Swift side (the core builds the document, including
// the Content-Security-Policy meta tag, from the sanitised model only):
//  - JavaScript off (`allowsContentJavaScript = false`; no user scripts, no
//    script message handlers).
//  - Non-persistent data store: no cookies, local storage, or cache on disk.
//  - No `file://`: documents are loaded with `loadHTMLString(_:baseURL: nil)`
//    only; every navigation except that initial load is cancelled.
//  - `cid:` URLs are served by `CIDSchemeHandler` from the current message's
//    allow-listed inline images only.
//  - Remote content is blocked by default by a content rule list (on top of
//    the CSP and the sanitiser), lifted only for an explicit per-message or
//    per-sender opt-in; even then, no cookies and no referrer.
//  - No pop-up windows, no fullscreen, no AirPlay, media needs a user action.
import WebKit

/// Builds the one `WKWebViewConfiguration` used for message bodies.
@MainActor
public enum MessageWebViewConfiguration {
    /// The custom scheme for inline parts (matches `webview_policy().cid_scheme`).
    public static let cidScheme = "cid"

    /// Canonical inline image types the `cid:` handler may serve (matches
    /// `webview_policy().inline_mime_types`).
    public static let inlineMimeTypes: Set<String> = [
        "image/bmp", "image/gif", "image/jpeg", "image/png", "image/webp",
    ]

    /// URL schemes a clicked link may be handed to the system for (after the
    /// UI showed the real destination); never opened inside the WebView.
    public static let openableLinkSchemes: Set<String> = ["http", "https", "mailto"]

    /// A hardened configuration with `cidHandler` registered for `cid:`.
    public static func make(cidHandler: CIDSchemeHandler) -> WKWebViewConfiguration {
        let config = WKWebViewConfiguration()

        // No persistent state: cookies, local storage, caches live in memory
        // for this configuration only.
        config.websiteDataStore = WKWebsiteDataStore.nonPersistent()

        // JavaScript off for page content; no user scripts or handlers.
        let page = WKWebpagePreferences()
        page.allowsContentJavaScript = false
        config.defaultWebpagePreferences = page
        config.userContentController = WKUserContentController()
        config.preferences.javaScriptCanOpenWindowsAutomatically = false

        // Nothing that escapes the view or plays by itself.
        config.preferences.isElementFullscreenEnabled = false
        config.preferences.isFraudulentWebsiteWarningEnabled = true
        config.mediaTypesRequiringUserActionForPlayback = .all
        config.allowsAirPlayForMediaPlayback = false
        config.suppressesIncrementalRendering = true

        config.setURLSchemeHandler(cidHandler, forURLScheme: cidScheme)
        return config
    }
}

/// Content rule lists: block every remote and `file:` load by default; with
/// an explicit opt-in, still block `file:` and strip cookies.
@MainActor
public enum MessageWebViewContentRules {
    static let blockRemoteIdentifier = "org.posthutch.desktop.webview.block-remote"
    static let allowRemoteIdentifier = "org.posthutch.desktop.webview.allow-remote"

    static let blockRemoteRules = """
    [
      {"trigger": {"url-filter": "^https?:"}, "action": {"type": "block"}},
      {"trigger": {"url-filter": "^wss?:"}, "action": {"type": "block"}},
      {"trigger": {"url-filter": "^file:"}, "action": {"type": "block"}},
      {"trigger": {"url-filter": "^ftp:"}, "action": {"type": "block"}}
    ]
    """

    static let allowRemoteRules = """
    [
      {"trigger": {"url-filter": "^file:"}, "action": {"type": "block"}},
      {"trigger": {"url-filter": "^wss?:"}, "action": {"type": "block"}},
      {"trigger": {"url-filter": ".*"}, "action": {"type": "block-cookies"}}
    ]
    """

    /// Compiles both rule lists (cached by WebKit after the first time).
    public static func compile(
        completion: @escaping @MainActor (_ block: WKContentRuleList?, _ allow: WKContentRuleList?) -> Void
    ) {
        guard let store = WKContentRuleListStore.default() else {
            completion(nil, nil)
            return
        }
        store.compileContentRuleList(
            forIdentifier: blockRemoteIdentifier, encodedContentRuleList: blockRemoteRules
        ) { block, _ in
            store.compileContentRuleList(
                forIdentifier: allowRemoteIdentifier, encodedContentRuleList: allowRemoteRules
            ) { allow, _ in
                MainActor.assumeIsolated { completion(block, allow) }
            }
        }
    }
}
