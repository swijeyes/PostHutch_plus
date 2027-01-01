// SECURITY-SENSITIVE (Opus-tier edits only): the `cid:` scheme handler for
// the message WebView (plan 9.3). It serves only inline parts of the message
// currently shown, only allow-listed image types, with the canonical type
// chosen by the core, `nosniff`, and no caching. Anything else fails.
import WebKit

/// Supplies inline parts; the UI implements it on top of
/// `PosthutchCore.inlinePart(messageId:contentId:)` (a local, non-network call).
@MainActor
public protocol InlinePartProvider: AnyObject {
    func inlinePart(messageId: Int64, contentId: String) throws -> (mimeType: String, data: Data)?
}

@MainActor
public final class CIDSchemeHandler: NSObject, WKURLSchemeHandler {
    public weak var provider: InlinePartProvider?
    /// The message being displayed; parts of any other message are refused.
    public var currentMessageId: Int64?

    public override init() {
        super.init()
    }

    /// Extracts the Content-ID from a `cid:` URL (RFC 2392), or `nil`.
    public nonisolated static func contentId(from url: URL) -> String? {
        guard url.scheme?.lowercased() == "cid" else { return nil }
        let raw = (url as NSURL).resourceSpecifier ?? ""
        let decoded = raw.removingPercentEncoding ?? raw
        guard !decoded.isEmpty, decoded.count <= 998,
            decoded.unicodeScalars.allSatisfy({ !CharacterSet.controlCharacters.contains($0) && !CharacterSet.whitespacesAndNewlines.contains($0) })
        else { return nil }
        return decoded
    }

    public func webView(_ webView: WKWebView, start urlSchemeTask: WKURLSchemeTask) {
        guard let url = urlSchemeTask.request.url,
            let cid = Self.contentId(from: url),
            let messageId = currentMessageId,
            let provider,
            let part = try? provider.inlinePart(messageId: messageId, contentId: cid),
            MessageWebViewConfiguration.inlineMimeTypes.contains(part.mimeType),
            let response = HTTPURLResponse(
                url: url, statusCode: 200, httpVersion: "HTTP/1.1",
                headerFields: [
                    "Content-Type": part.mimeType,
                    "Content-Length": String(part.data.count),
                    "X-Content-Type-Options": "nosniff",
                    "Cache-Control": "no-store",
                ])
        else {
            urlSchemeTask.didFailWithError(URLError(.resourceUnavailable))
            return
        }
        urlSchemeTask.didReceive(response)
        urlSchemeTask.didReceive(part.data)
        urlSchemeTask.didFinish()
    }

    public func webView(_ webView: WKWebView, stop urlSchemeTask: WKURLSchemeTask) {
        // Responses are delivered synchronously in `start`; nothing to cancel.
    }
}
