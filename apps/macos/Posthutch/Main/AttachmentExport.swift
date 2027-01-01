// The one way an attachment reaches the disk (F-007, 0.2 drag-out). Save…
// and dragging to the Finder both go through here so they cannot drift
// apart: atomic write, then the quarantine mark (a file that cannot be
// marked is removed), and a cleaned file name. Programs and scripts are
// never offered for dragging, because a drag cannot stop to ask; they go
// through Save…, which warns first.
import AppKit

enum AttachmentExport {
    /// The last path component of a hostile name, trimmed; "attachment" when nothing is left.
    static func safeFilename(_ raw: String?) -> String {
        let name = (raw.map { ($0 as NSString).lastPathComponent } ?? "")
            .trimmingCharacters(in: CharacterSet(charactersIn: "./ ").union(.whitespacesAndNewlines))
        return name.isEmpty ? "attachment" : name
    }

    /// Whether the attachment may be dragged straight to the Finder.
    static func mayDragOut(filename: String, contentType: String?) -> Bool {
        !AttachmentRisk.isRisky(filename: filename, contentType: contentType)
    }

    /// Writes `data` to `url` and marks it as downloaded by this app, so
    /// Gatekeeper checks it when opened. On any failure nothing is left.
    static func write(_ data: Data, to url: URL) throws {
        try data.write(to: url, options: .atomic)
        do {
            var values = URLResourceValues()
            values.quarantineProperties = [
                kLSQuarantineAgentNameKey as String: displayName(),
                kLSQuarantineTypeKey as String: kLSQuarantineTypeOtherAttachment as String,
            ]
            var target = url
            try target.setResourceValues(values)
        } catch {
            try? FileManager.default.removeItem(at: url)
            throw error
        }
    }
}
