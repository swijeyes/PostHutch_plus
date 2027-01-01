// Presentation model for the attachment strip's file chips: icon kind and badge
// by type, size text, and whether the chip may be dragged to the Finder. The
// drag decision itself is `AttachmentExport.mayDragOut` (ADR-0077); the view
// passes its answer in, so this stays pure and never second-guesses it.
import Foundation

enum AttachmentKind: String, Sendable {
    case image, pdf, archive, audio, video, text, document, spreadsheet, program, other

    /// Badge colour (0xRRGGBB) behind the extension label.
    var badgeColor: UInt32 {
        switch self {
        case .image: return 0x2f6fd6
        case .pdf: return 0xe5383b
        case .archive: return 0x8a6d3b
        case .audio: return 0x8e44ad
        case .video: return 0xc0562a
        case .text: return 0x5f6b7a
        case .document: return 0x1a73e8
        case .spreadsheet: return 0x2fa84f
        case .program: return 0x5f6b7a
        case .other: return 0x6e7681
        }
    }
}

struct AttachmentChipModel: Equatable, Sendable {
    var name: String
    var sizeText: String
    var badge: String
    var kind: AttachmentKind
    var canDragOut: Bool
    /// The line under the name: how to get the file out, or why dragging is off.
    var caption: String

    static func kind(filename: String, contentType: String?) -> AttachmentKind {
        let ext = (filename as NSString).pathExtension.lowercased()
        let ct = contentType?.lowercased() ?? ""
        switch ext {
        case "png", "jpg", "jpeg", "gif", "webp", "bmp", "heic", "tif", "tiff", "svg": return .image
        case "pdf": return .pdf
        case "zip", "gz", "tgz", "tar", "7z", "rar", "bz2", "xz": return .archive
        case "mp3", "m4a", "wav", "aac", "flac", "ogg": return .audio
        case "mp4", "mov", "m4v", "avi", "mkv", "webm": return .video
        case "txt", "md", "csv", "log", "gpx", "json", "xml", "html", "htm", "rtf": return .text
        case "doc", "docx", "odt", "pages", "ppt", "pptx", "key": return .document
        case "xls", "xlsx", "ods", "numbers": return .spreadsheet
        default: break
        }
        if ct.hasPrefix("image/") { return .image }
        if ct == "application/pdf" { return .pdf }
        if ct.hasPrefix("audio/") { return .audio }
        if ct.hasPrefix("video/") { return .video }
        if ct.hasPrefix("text/") { return .text }
        return .other
    }

    /// `name` is already the cleaned file name (`AttachmentExport.safeFilename`);
    /// `mayDragOut` is `AttachmentExport.mayDragOut` for it.
    static func make(name: String, contentType: String?, size: UInt64, mayDragOut: Bool) -> AttachmentChipModel {
        var k = kind(filename: name, contentType: contentType)
        if !mayDragOut { k = .program }
        let ext = (name as NSString).pathExtension.uppercased()
        let badge = ext.isEmpty ? "FILE" : String(ext.prefix(4))
        let sizeText = SummaryBar.size(size)
        let caption = mayDragOut
            ? String(localized: "Drag to the Finder, or Save\u{2026}")
            : String(localized: "Program or script \u{2014} use Save\u{2026}")
        return AttachmentChipModel(name: name, sizeText: sizeText, badge: badge, kind: k, canDragOut: mayDragOut, caption: caption)
    }
}
