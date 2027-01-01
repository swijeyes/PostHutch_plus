// Pure logic behind the sidebar folder icons: which icon set is chosen, which
// colour a custom folder gets (a stable hash, so a folder keeps its colour), and
// the dark-mode colour derivation. The drawing is in Theme/FolderIcons.swift.
import Foundation

/// Settings > Appearance > Folder icons. Applies to Modern flat and Classic App; Ultra Modern keeps SF Symbols.
enum FolderIconSet: String, CaseIterable, Sendable {
    /// Classic shapes, flat fills, thin darker outline (default in Modern flat).
    case flat
    /// The same objects with a soft highlight and details (Inbox letter, Drafts pencil).
    case classic
    /// GNUstep-inspired Inbox cubby, paper Drafts/Sent, kraft Archive, paper-bag Junk, silver Trash and sky-blue folders (default in Classic App).
    case heritage

    /// Default icon set for each theme: Heritage in Classic App, Flat in Modern flat.
    static func defaultFor(_ theme: ThemeChoice) -> FolderIconSet { theme == .classicApp ? .heritage : .flat }
}

/// Curated presets for custom folder colours (right-click folder > Folder Colour).
struct FolderColorPreset: Equatable, Sendable {
    let id: String
    let name: String
    /// Base RGB hex used to derive gradient top, bottom, tab and stroke colours.
    let hex: UInt32
}

enum FolderColors {
    /// One custom-folder colour: `fill` is the flat fill, `back` the darker back/outline, `front` the
    /// brighter classic front. Chosen to stay clear of the role colours (blue, yellow, green, brown, orange, red, slate).
    struct Swatch: Equatable, Sendable {
        let name: String
        let fill: UInt32
        let back: UInt32
        let front: UInt32
    }

    /// Derived tones for the Heritage gradient folder (top highlight, bottom fill, back tab and outline stroke).
    struct HeritageTones: Equatable, Sendable {
        let top: UInt32
        let bottom: UInt32
        let tab: UInt32
        let stroke: UInt32
    }

    /// Default Option 3 sky-blue folder tones for the Heritage set.
    static let heritageDefault = HeritageTones(top: 0xd4e8fc, bottom: 0x7bb3eb, tab: 0xa6cff5, stroke: 0x4273ad)

    /// Harmonious presets shown in the right-click Folder Colour picker.
    static let presets: [FolderColorPreset] = [
        FolderColorPreset(id: "sky", name: "Sky", hex: 0x7bb3eb),
        FolderColorPreset(id: "manila", name: "Manila", hex: 0xe0be72),
        FolderColorPreset(id: "sage", name: "Sage", hex: 0x8ec282),
        FolderColorPreset(id: "teal", name: "Teal", hex: 0x6cc2bd),
        FolderColorPreset(id: "rose", name: "Rose", hex: 0xdf92a8),
        FolderColorPreset(id: "lavender", name: "Lavender", hex: 0x9d98db),
        FolderColorPreset(id: "amber", name: "Amber", hex: 0xe6a85c),
        FolderColorPreset(id: "slate", name: "Slate", hex: 0x98a2b0),
    ]

    /// Derives cohesive Heritage gradient tones from any user-selected base RGB hex.
    static func heritageTones(baseHex: UInt32?) -> HeritageTones {
        guard let hex = baseHex else { return heritageDefault }
        // Exact curated values for the presets; smooth algorithmic derivation for arbitrary custom colours.
        switch hex {
        case 0x7bb3eb: return heritageDefault
        case 0xe0be72: return HeritageTones(top: 0xfdf2d2, bottom: 0xe0be72, tab: 0xebd08f, stroke: 0x947432)
        case 0x8ec282: return HeritageTones(top: 0xdaf0d5, bottom: 0x8ec282, tab: 0xb3d9aa, stroke: 0x47753d)
        case 0x6cc2bd: return HeritageTones(top: 0xcfeef0, bottom: 0x6cc2bd, tab: 0x9bd9d5, stroke: 0x2e7874)
        case 0xdf92a8: return HeritageTones(top: 0xf7dce4, bottom: 0xdf92a8, tab: 0xebb8c7, stroke: 0x8f455b)
        case 0x9d98db: return HeritageTones(top: 0xe2e0f7, bottom: 0x9d98db, tab: 0xc0bce8, stroke: 0x555091)
        case 0xe6a85c: return HeritageTones(top: 0xfce8cc, bottom: 0xe6a85c, tab: 0xf2c68f, stroke: 0x945a1a)
        case 0x98a2b0: return HeritageTones(top: 0xdfe3ea, bottom: 0x98a2b0, tab: 0xbcc3ce, stroke: 0x545d6b)
        default:
            return HeritageTones(
                top: mix(hex, with: 0xffffff, amount: 0.52),
                bottom: hex,
                tab: mix(hex, with: 0xffffff, amount: 0.28),
                stroke: mix(hex, with: 0x1a1a1f, amount: 0.42)
            )
        }
    }

    /// Derives a Flat/Classic swatch from a custom base RGB hex.
    static func customSwatch(baseHex: UInt32) -> Swatch {
        Swatch(
            name: "custom",
            fill: mix(baseHex, with: 0xffffff, amount: 0.12),
            back: mix(baseHex, with: 0x1a1a1f, amount: 0.42),
            front: baseHex
        )
    }

    static let palette: [Swatch] = [
        Swatch(name: "teal", fill: 0x5fd3d6, back: 0x066567, front: 0x3cc6c9),
        Swatch(name: "pink", fill: 0xf78fb3, back: 0xa61e4d, front: 0xf06595),
        Swatch(name: "purple", fill: 0xb79af0, back: 0x5e3a9e, front: 0x9b72e3),
        Swatch(name: "lime", fill: 0xb5dd6a, back: 0x4c7a12, front: 0x8cc63f),
        Swatch(name: "magenta", fill: 0xe79bf2, back: 0x8a2a9b, front: 0xd36be3),
        Swatch(name: "mint", fill: 0x7fe3c0, back: 0x0f7a5a, front: 0x4cd0a5),
        Swatch(name: "indigo", fill: 0x9fa8f5, back: 0x3a449e, front: 0x7683e8),
        Swatch(name: "cyan", fill: 0x7fd3f0, back: 0x0b6a8c, front: 0x3fb8e0),
    ]

    /// FNV-1a over the UTF-8 bytes: stable across launches and platforms (Swift's `hashValue` is not).
    static func stableHash(_ text: String) -> UInt32 {
        var h: UInt32 = 2_166_136_261
        for byte in text.utf8 { h = (h ^ UInt32(byte)) &* 16_777_619 }
        // Final avalanche (murmur3 fmix32): FNV's low bits alone cluster for short names.
        h ^= h >> 16; h = h &* 0x85eb_ca6b; h ^= h >> 13; h = h &* 0xc2b2_ae35; h ^= h >> 16
        return h
    }

    /// The swatch for a custom folder, by its case-folded path so renaming case does not recolour it.
    static func swatch(forFolder path: String) -> Swatch {
        palette[Int(stableHash(path.lowercased()) % UInt32(palette.count))]
    }

    /// Dark-mode variant: lighter fills, outlines lifted so they still read on a dark sidebar.
    static func darkVariant(_ hex: UInt32, lift: Double = 0.16) -> UInt32 { mix(hex, with: 0xffffff, amount: lift) }

    /// Linear blend of two 0xRRGGBB colours (amount 0 = `a`, 1 = `b`).
    static func mix(_ a: UInt32, with b: UInt32, amount: Double) -> UInt32 {
        func ch(_ shift: UInt32) -> UInt32 {
            let x = Double((a >> shift) & 0xff), y = Double((b >> shift) & 0xff)
            return UInt32((x + (y - x) * amount).rounded()) & 0xff
        }
        return (ch(16) << 16) | (ch(8) << 8) | ch(0)
    }
}
