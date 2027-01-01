// One-time migration from the pre-rebrand XMailPlus identifiers to Posthutch.
// Runs before Theme.shared or AppModel reads UserDefaults or opens the SQLite store,
// so existing users keep their accounts, mail database, appearance preferences,
// window frames and column widths across the rename.
import Foundation

enum LegacyMigration {
    static let prefsMigratedKey = "posthutch.migratedFromXMailPlus.prefs"
    static let storeMigratedKey = "posthutch.migratedFromXMailPlus.store"

    /// Maps a legacy XMailPlus UserDefaults key to its Posthutch equivalent, or nil if not a legacy key.
    static func mappedPreferenceKey(_ key: String) -> String? {
        if key.hasPrefix("xmailplus.") {
            return "posthutch." + key.dropFirst("xmailplus.".count)
        }
        if key.contains("XMailPlus") {
            return key.replacingOccurrences(of: "XMailPlus", with: "Posthutch")
        }
        return nil
    }

    /// Copies legacy XMailPlus* / xmailplus.* preference keys to their Posthutch equivalents once.
    /// Leaves the original keys untouched as a backup.
    static func migratePreferences(defaults: UserDefaults) {
        guard !defaults.bool(forKey: prefsMigratedKey) else { return }
        let all = defaults.dictionaryRepresentation()
        var copiedAny = false
        for (oldKey, value) in all {
            guard let newKey = mappedPreferenceKey(oldKey), newKey != oldKey else { continue }
            // Preserve the existing XMailPlus value over any default written during an unmigrated launch.
            defaults.set(value, forKey: newKey)
            copiedAny = true
        }
        if copiedAny {
            defaults.set(true, forKey: prefsMigratedKey)
        } else {
            // Fresh install with no XMailPlus keys: mark done so we never scan again.
            defaults.set(true, forKey: prefsMigratedKey)
        }
    }

    /// Copies `appSupport/xmailplus` to `appSupport/posthutch` when the legacy database exists
    /// and the new directory is absent or has no accounts (`newStoreIsEmpty`).
    /// Leaves `appSupport/xmailplus` intact as a safety backup.
    @discardableResult
    static func migrateDataDirectory(
        in appSupport: URL,
        newName: String,
        defaults: UserDefaults,
        fileManager: FileManager = .default,
        newStoreIsEmpty: () -> Bool
    ) -> Bool {
        guard !defaults.bool(forKey: storeMigratedKey) else { return false }
        let oldDir = appSupport.appendingPathComponent("xmailplus", isDirectory: true)
        let newDir = appSupport.appendingPathComponent(newName, isDirectory: true)
        let oldDb = oldDir.appendingPathComponent("index.sqlite")
        guard fileManager.fileExists(atPath: oldDb.path) else {
            defaults.set(true, forKey: storeMigratedKey)
            return false
        }
        let newExists = fileManager.fileExists(atPath: newDir.path)
        if newExists {
            guard newStoreIsEmpty() else {
                defaults.set(true, forKey: storeMigratedKey)
                return false
            }
            do {
                try fileManager.removeItem(at: newDir)
            } catch {
                return false
            }
        }
        do {
            try fileManager.copyItem(at: oldDir, to: newDir)
            defaults.set(true, forKey: storeMigratedKey)
            return true
        } catch {
            return false
        }
    }
}
