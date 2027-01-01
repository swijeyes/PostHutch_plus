// Runtime check of the message WebView hardening (`just check-webview`).
// Compiled together with apps/macos/Posthutch/WebView/*.swift; fails (exit 1)
// if JavaScript is enabled, the data store is persistent, the cid: handler
// is missing, a non-initial navigation is allowed, or a script in a loaded
// document runs. Synthetic content only; no network is needed.
import AppKit
import Network
import WebKit

@MainActor
func fail(_ what: String) -> Never {
    FileHandle.standardError.write("webview-check: FAILED: \(what)\n".data(using: .utf8)!)
    exit(1)
}

@MainActor
final class FakeParts: InlinePartProvider {
    var requests: [(Int64, String)] = []
    func inlinePart(messageId: Int64, contentId: String) throws -> (mimeType: String, data: Data)? {
        requests.append((messageId, contentId))
        if contentId == "logo@x" { return ("image/png", Data([0x89, 0x50, 0x4E, 0x47])) }
        if contentId == "page@x" { return ("text/html", Data("<script>x()</script>".utf8)) }
        return nil
    }
}

@MainActor
func runChecks() {
    // 1. Static configuration.
    let handler = CIDSchemeHandler()
    let config = MessageWebViewConfiguration.make(cidHandler: handler)
    if config.websiteDataStore.isPersistent { fail("data store is persistent") }
    if config.defaultWebpagePreferences.allowsContentJavaScript { fail("JavaScript enabled") }
    if config.preferences.javaScriptCanOpenWindowsAutomatically { fail("JS may open windows") }
    if !config.userContentController.userScripts.isEmpty { fail("user scripts present") }
    if config.urlSchemeHandler(forURLScheme: "cid") == nil { fail("no cid: handler") }
    if config.allowsAirPlayForMediaPlayback { fail("AirPlay allowed") }

    // 2. Navigation policy: only one initial about:blank load.
    let policy = MessageWebViewNavigationPolicy()
    var opened: [URL] = []
    policy.onOpenLink = { opened.append($0) }
    let blank = URL(string: "about:blank")!
    if policy.decide(url: blank, navigationType: .other, isMainFrame: true) != .cancel {
        fail("load allowed without prepareForLoad")
    }
    policy.prepareForLoad()
    if policy.decide(url: blank, navigationType: .other, isMainFrame: true) != .allow {
        fail("initial load refused")
    }
    if policy.decide(url: blank, navigationType: .other, isMainFrame: true) != .cancel {
        fail("second load allowed")
    }
    for (u, type) in [
        ("https://example.com/", WKNavigationType.linkActivated),
        ("file:///etc/passwd", .other),
        ("javascript:alert(1)", .linkActivated),
        ("https://example.com/", .formSubmitted),
        ("https://example.com/", .other),
    ] {
        if policy.decide(url: URL(string: u), navigationType: type, isMainFrame: true) != .cancel {
            fail("navigation allowed: \(u)")
        }
    }
    if opened.map(\.absoluteString) != ["https://example.com/"] {
        fail("link hand-off wrong: \(opened)")
    }
    if MessageWebViewNavigationPolicy.isOpenable(URL(string: "file:///x")!) { fail("file openable") }

    // 3. cid: parsing.
    if CIDSchemeHandler.contentId(from: URL(string: "cid:logo@x")!) != "logo@x" { fail("cid parse") }
    if CIDSchemeHandler.contentId(from: URL(string: "https://x/cid:a")!) != nil { fail("non-cid accepted") }
    if CIDSchemeHandler.contentId(from: URL(string: "cid:a%0D%0Ab")!) != nil { fail("CRLF cid accepted") }

    // 4. Live load: scripts do not run; cid: serves allow-listed images only,
    //    and only for the current message.
    let parts = FakeParts()
    let controller = MessageWebViewController()
    controller.cidHandler.provider = parts
    let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 400, height: 300),
                          styleMask: [.borderless], backing: .buffered, defer: true)
    window.contentViewController = controller
    let doc = """
    <!DOCTYPE html><html><head><title>original</title></head><body>
    <script>document.title = 'pwned';</script>
    <img src="cid:logo@x"><img src="cid:page@x"><p>hi</p></body></html>
    """
    controller.show(document: doc, messageId: 42, remoteAllowed: false)
    let deadline = Date().addingTimeInterval(15)
    while Date() < deadline {
        RunLoop.main.run(until: Date().addingTimeInterval(0.05))
        if parts.requests.count >= 2 && !controller.webView.isLoading { break }
    }
    if controller.webView.title == "pwned" { fail("script executed") }
    if controller.webView.title != "original" { fail("document did not load (title \(controller.webView.title ?? "nil"))") }
    if !parts.requests.allSatisfy({ $0.0 == 42 }) { fail("cid request for another message") }
    if !parts.requests.contains(where: { $0.1 == "logo@x" }) { fail("cid: image not requested") }
    let cidCount = parts.requests.count

    // 4b. Zoom (0.5): clamped to 50...300 %, applied as pageZoom, kept across
    //     loads, and it never re-enables anything.
    let unloaded = MessageWebViewController()
    unloaded.setZoom(150)
    if unloaded.webView?.pageZoom ?? 1.5 != 1.5 || unloaded.zoomPercent != 150 { fail("zoom before load") }
    _ = unloaded.view
    if unloaded.webView.pageZoom != 1.5 { fail("zoom set before the view loaded was lost") }
    for (asked, expect) in [(500, 300), (10, 50), (-1, 50), (Int.max, 300), (125, 125), (100, 100)] {
        controller.setZoom(asked)
        if controller.zoomPercent != expect || abs(controller.webView.pageZoom - CGFloat(expect) / 100) > 0.0001 {
            fail("zoom \(asked) gave \(controller.zoomPercent) / \(controller.webView.pageZoom)")
        }
    }
    controller.setZoom(200)
    controller.show(document: "<!DOCTYPE html><html><head><title>zoomed</title></head><body><p>x</p></body></html>", messageId: 42, remoteAllowed: false)
    let zoomDeadline = Date().addingTimeInterval(10)
    while controller.webView.title != "zoomed" && Date() < zoomDeadline { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
    if controller.webView.pageZoom != 2.0 { fail("zoom lost across a load") }
    if controller.webView.configuration.defaultWebpagePreferences.allowsContentJavaScript { fail("JavaScript enabled after zoom") }
    controller.setZoom(100)

    // 5. Zero network (Phase 8 #6, F-014): a hostile document whose every
    //    reference points at a local request logger must cause no connection
    //    while remote content is blocked: once raw (the WebView layer alone),
    //    once behind the production CSP. A positive control with remote
    //    content allowed proves the logger sees loads.
    let logger = RequestLogger()
    guard let port = logger.start() else { fail("request logger: could not listen on loopback") }
    let base = "http://127.0.0.1:\(port)"
    let vectors = """
    <img src="\(base)/img"><img srcset="\(base)/srcset 1x"><picture><source srcset="\(base)/picture"><img src="cid:none@x"></picture>
    <link rel="stylesheet" href="\(base)/css"><link rel="preconnect" href="\(base)/"><link rel="prefetch" href="\(base)/prefetch">
    <link rel="icon" href="\(base)/icon"><style>@import url("\(base)/import"); body { background: url("\(base)/bg"); }
    @font-face { font-family: x; src: url("\(base)/font"); } p { font-family: x; } input[value^="a"] { background: url("\(base)/exfil"); }</style>
    <meta http-equiv="refresh" content="0;url=\(base)/refresh0"><meta http-equiv="refresh" content="1;url=\(base)/refresh1">
    <div style="background-image:url('\(base)/style')">x</div><table background="\(base)/table"><tr><td>t</td></tr></table>
    <video poster="\(base)/poster" src="\(base)/video" autoplay></video><audio src="\(base)/audio" autoplay></audio>
    <iframe src="\(base)/iframe"></iframe><iframe srcdoc="<img src='\(base)/srcdoc'>"></iframe>
    <object data="\(base)/object"></object><embed src="\(base)/embed">
    <svg><image href="\(base)/svgimage"/><use href="\(base)/svguse#x"/></svg>
    <form action="\(base)/form"><input type="image" src="\(base)/inputimage"><input value="abc"></form>
    <a ping="\(base)/ping" href="https://link.invalid/">link</a><p>body</p>
    """
    let csp = "default-src 'none'; img-src cid: data:; style-src 'none'; script-src 'none'; object-src 'none'; frame-src 'none'; child-src 'none'; font-src 'none'; media-src 'none'; connect-src 'none'; form-action 'none'; base-uri 'none'"
    let raw = "<!DOCTYPE html><html><head><title>zero</title></head><body background=\"\(base)/bodybg\">\(vectors)</body></html>"
    let withCSP = "<!DOCTYPE html><html><head><meta http-equiv=\"Content-Security-Policy\" content=\"\(csp)\"><title>zero</title></head><body>\(vectors)</body></html>"
    func settle(seconds: TimeInterval) {
        let end = Date().addingTimeInterval(seconds)
        while Date() < end { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
    }
    let openedBefore = opened.count
    for (label, doc) in [("raw", raw), ("csp", withCSP)] {
        controller.show(document: doc, messageId: 42, remoteAllowed: false)
        let deadline = Date().addingTimeInterval(15)
        while controller.webView.isLoading && Date() < deadline { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
        settle(seconds: 3) // delayed refresh, lazy images
        if logger.connections != 0 { fail("\(label): \(logger.connections) network connection(s) with remote content blocked") }
    }
    if opened.count != openedBefore { fail("a document opened a link by itself") }
    controller.show(document: "<!DOCTYPE html><html><body><img src=\"\(base)/control\"></body></html>", messageId: 42, remoteAllowed: true)
    let controlDeadline = Date().addingTimeInterval(5)
    while logger.connections == 0 && Date() < controlDeadline { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
    if logger.connections == 0 { fail("positive control: the logger saw no load with remote content allowed") }
    logger.stop()
    print("webview-check: OK (\(cidCount) cid requests; 0 connections blocked-raw and blocked-csp; control \(logger.connections))")
}

/// Counts TCP connections to a loopback port (each is closed at once).
final class RequestLogger {
    private var listener: NWListener?
    private let lock = NSLock()
    private var count = 0
    var connections: Int { lock.lock(); defer { lock.unlock() }; return count }

    /// The listening port, or nil if the logger could not start.
    func start() -> UInt16? {
        let params = NWParameters.tcp
        params.requiredLocalEndpoint = .hostPort(host: "127.0.0.1", port: .any)
        guard let l = try? NWListener(using: params) else { return nil }
        l.newConnectionHandler = { [weak self] conn in
            guard let self else { return }
            self.lock.lock(); self.count += 1; self.lock.unlock()
            conn.cancel()
        }
        let ready = DispatchSemaphore(value: 0)
        l.stateUpdateHandler = { if case .ready = $0 { ready.signal() } }
        l.start(queue: .global())
        if ready.wait(timeout: .now() + 5) == .timedOut { return nil }
        listener = l
        return l.port?.rawValue
    }

    func stop() { listener?.cancel() }
}

let app = NSApplication.shared
app.setActivationPolicy(.prohibited)
MainActor.assumeIsolated { runChecks() }
