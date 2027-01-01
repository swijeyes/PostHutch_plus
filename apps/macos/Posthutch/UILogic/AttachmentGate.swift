// Attachment limits checked before a file is read. The FFI copies the bytes
// in before the core can check their size, so the UI compares the file's
// size on disk with `corePolicy()` first.
import Foundation

enum AttachmentCheck: Equatable {
    case ok
    case unreadable
    case empty
    case tooLarge(limit: UInt64)
    case totalTooLarge(limit: UInt64)
}

enum AttachmentGate {
    static func check(fileSize: Int64?, existingTotal: UInt64, maxEach: UInt64, maxTotal: UInt64) -> AttachmentCheck {
        guard let fileSize, fileSize >= 0 else { return .unreadable }
        if fileSize == 0 { return .empty }
        let size = UInt64(fileSize)
        if size > maxEach { return .tooLarge(limit: maxEach) }
        if existingTotal > maxTotal || size > maxTotal - existingTotal { return .totalTooLarge(limit: maxTotal) }
        return .ok
    }

    static func check(fileSize: Int64?, existing: [AttachmentRef], policy: CorePolicy) -> AttachmentCheck {
        check(fileSize: fileSize, existingTotal: existing.reduce(0) { $0 + $1.size },
              maxEach: policy.maxAttachmentBytes, maxTotal: policy.maxTotalAttachmentBytes)
    }

    static func message(_ result: AttachmentCheck, filename: String) -> String? {
        func size(_ n: UInt64) -> String { ByteCountFormatter.string(fromByteCount: Int64(clamping: n), countStyle: .file) }
        switch result {
        case .ok: return nil
        case .unreadable: return "\"\(filename)\" could not be read."
        case .empty: return "\"\(filename)\" is empty."
        case .tooLarge(let limit): return "\"\(filename)\" is too large. One attachment can be at most \(size(limit))."
        case .totalTooLarge(let limit): return "\"\(filename)\" does not fit. A message can carry at most \(size(limit)) of attachments."
        }
    }

    private static let types: [String: String] = [
        "txt": "text/plain", "md": "text/markdown", "csv": "text/csv", "html": "text/html", "htm": "text/html",
        "pdf": "application/pdf", "zip": "application/zip", "json": "application/json",
        "png": "image/png", "jpg": "image/jpeg", "jpeg": "image/jpeg", "gif": "image/gif", "heic": "image/heic",
        "doc": "application/msword", "xls": "application/vnd.ms-excel",
        "docx": "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xlsx": "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "pptx": "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "mp3": "audio/mpeg", "mp4": "video/mp4", "mov": "video/quicktime",
    ]

    /// A plain `type/subtype` guess from the extension; anything unknown is
    /// `application/octet-stream`. The core validates it again.
    static func contentType(forFilename name: String) -> String {
        types[(name as NSString).pathExtension.lowercased()] ?? "application/octet-stream"
    }
}
