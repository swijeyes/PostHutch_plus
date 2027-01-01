//! Shared attachment risk classification and magic-byte verification.
//!
//! Centralises risky-file checks (filename + MIME type) and inline-image / PDF
//! magic-byte sniffing in the Rust core so every frontend (macOS, Qt, Windows)
//! enforces identical security policy.

/// Extensions that can execute code, run scripts, mount disk images, trigger
/// macros, or open active web content when saved and launched by the OS.
const RISKY_EXTENSIONS: &[&str] = &[
    // macOS bundles, installers, scripts & disk images
    "app",
    "command",
    "tool",
    "pkg",
    "mpkg",
    "dmg",
    "iso",
    "img",
    "sparseimage",
    "sparsebundle",
    "scpt",
    "scptd",
    "applescript",
    "terminal",
    "workflow",
    "action",
    "dylib",
    "kext",
    "plugin",
    "prefpane",
    "saver",
    "osax",
    "mobileconfig",
    "webloc",
    "inetloc",
    "fileloc",
    // Cross-platform & Unix scripts / binaries
    "jar",
    "jnlp",
    "sh",
    "bash",
    "zsh",
    "csh",
    "ksh",
    "fish",
    "py",
    "pyw",
    "rb",
    "pl",
    "php",
    "phtml",
    "js",
    "jse",
    "mjs",
    "cjs",
    "so",
    // Windows executables, scripts, shortcuts & virtual disks
    "exe",
    "msi",
    "msp",
    "com",
    "bat",
    "cmd",
    "scr",
    "cpl",
    "pif",
    "vbs",
    "vbe",
    "wsf",
    "wsh",
    "ps1",
    "psm1",
    "psd1",
    "hta",
    "chm",
    "lnk",
    "url",
    "dll",
    "reg",
    "inf",
    "vhd",
    "vhdx",
    // Macro-enabled Office & OneNote formats
    "docm",
    "dotm",
    "xlsm",
    "xltm",
    "xlam",
    "pptm",
    "potm",
    "ppam",
    "ppsm",
    "sldm",
    "one",
    // Active web/XML formats that run scripts when opened locally in a browser
    "html",
    "htm",
    "xhtml",
    "mht",
    "mhtml",
    "svg",
    "svgz",
];

/// MIME types considered risky regardless of filename.
const RISKY_CONTENT_TYPES: &[&str] = &[
    "application/x-sh",
    "application/x-csh",
    "application/x-shellscript",
    "text/x-shellscript",
    "application/x-executable",
    "application/x-mach-binary",
    "application/x-msdownload",
    "application/x-msdos-program",
    "application/x-dosexec",
    "application/vnd.microsoft.portable-executable",
    "application/x-apple-diskimage",
    "application/x-iso9660-image",
    "application/java-archive",
    "application/x-java-jnlp-file",
    "application/x-python",
    "text/x-python",
    "application/x-perl",
    "text/x-perl",
    "application/x-ruby",
    "application/x-php",
    "text/x-php",
    "application/x-httpd-php",
    "application/javascript",
    "text/javascript",
    "application/x-javascript",
    "application/x-applescript",
    "application/x-ms-shortcut",
    "application/x-apple-aspen-config",
    "application/hta",
    "application/vnd.ms-htmlhelp",
    "application/vnd.ms-word.document.macroenabled.12",
    "application/vnd.ms-word.template.macroenabled.12",
    "application/vnd.ms-excel.sheet.macroenabled.12",
    "application/vnd.ms-excel.template.macroenabled.12",
    "application/vnd.ms-excel.addin.macroenabled.12",
    "application/vnd.ms-powerpoint.presentation.macroenabled.12",
    "application/vnd.ms-powerpoint.template.macroenabled.12",
    "application/vnd.ms-powerpoint.slideshow.macroenabled.12",
    "image/svg+xml",
    "text/html",
    "application/xhtml+xml",
];

/// Returns `true` if the attachment's filename or declared MIME type indicates
/// an executable, script, disk image, shortcut, macro document, or active web
/// format that should trigger an explicit security warning before saving.
#[must_use]
pub fn is_risky_attachment(filename: Option<&str>, content_type: &str) -> bool {
    if let Some(raw_name) = filename {
        let trimmed = raw_name.trim_matches(|c: char| c.is_whitespace() || c == '.');
        if let Some((_, ext)) = trimmed.rsplit_once('.') {
            let ext_lower = ext.to_ascii_lowercase();
            if RISKY_EXTENSIONS.contains(&ext_lower.as_str()) {
                return true;
            }
        }
    }

    let base_ct = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    RISKY_CONTENT_TYPES.contains(&base_ct.as_str())
}

/// Sniffs the leading magic bytes of `data` and returns the canonical safe
/// inline image MIME type (`image/png`, `image/jpeg`, `image/gif`,
/// `image/webp`, `image/bmp`), or `None` if the bytes do not match a permitted
/// raster image format.
#[must_use]
pub fn sniff_inline_image_mime(data: &[u8]) -> Option<&'static str> {
    if data.len() >= 8 && data.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if data.len() >= 3 && data.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if data.len() >= 6 && (data.starts_with(b"GIF87a") || data.starts_with(b"GIF89a")) {
        return Some("image/gif");
    }
    if data.len() >= 12 && data.starts_with(b"RIFF") && data.get(8..12) == Some(b"WEBP") {
        return Some("image/webp");
    }
    if data.len() >= 2 && data.starts_with(b"BM") {
        return Some("image/bmp");
    }
    None
}

/// Returns `true` if `data` carries a valid `%PDF-` signature within the first
/// 1024 bytes (per PDF 1.7 Section 7.5.2).
#[must_use]
pub fn is_valid_pdf_magic(data: &[u8]) -> bool {
    let window = data.get(..data.len().min(1024)).unwrap_or(data);
    window.windows(5).any(|w| w == b"%PDF-")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flags_risky_extensions_and_trailing_dots() {
        assert!(is_risky_attachment(Some("invoice.php"), "text/plain"));
        assert!(is_risky_attachment(
            Some("report.pdf.exe. "),
            "application/octet-stream"
        ));
        assert!(is_risky_attachment(
            Some("setup.dmg"),
            "application/octet-stream"
        ));
        assert!(is_risky_attachment(
            Some("budget.xlsm"),
            "application/octet-stream"
        ));
        assert!(is_risky_attachment(
            Some("diagram.svg"),
            "application/octet-stream"
        ));
        assert!(!is_risky_attachment(Some("photo.png"), "image/png"));
        assert!(!is_risky_attachment(Some("receipt.pdf"), "application/pdf"));
    }

    #[test]
    fn flags_risky_mime_types() {
        assert!(is_risky_attachment(
            Some("innocent.txt"),
            "application/x-php"
        ));
        assert!(is_risky_attachment(None, "image/svg+xml; charset=utf-8"));
        assert!(is_risky_attachment(Some("doc"), "text/html"));
    }

    #[test]
    fn sniffs_only_real_raster_images() {
        assert_eq!(
            sniff_inline_image_mime(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, 0]),
            Some("image/png")
        );
        assert_eq!(
            sniff_inline_image_mime(&[0xFF, 0xD8, 0xFF, 0xE0]),
            Some("image/jpeg")
        );
        assert_eq!(sniff_inline_image_mime(b"GIF89a..."), Some("image/gif"));
        assert_eq!(
            sniff_inline_image_mime(b"RIFF1234WEBP..."),
            Some("image/webp")
        );
        assert_eq!(sniff_inline_image_mime(b"BM\x00\x00"), Some("image/bmp"));
        assert_eq!(sniff_inline_image_mime(b"<svg onload=alert(1)>"), None);
        assert_eq!(
            sniff_inline_image_mime(b"<?php system($_GET['x']); ?>"),
            None
        );
    }

    #[test]
    fn checks_pdf_magic() {
        assert!(is_valid_pdf_magic(b"%PDF-1.7\n..."));
        assert!(!is_valid_pdf_magic(b"<html>not a pdf</html>"));
    }
}
