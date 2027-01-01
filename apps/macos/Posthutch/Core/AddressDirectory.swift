// Address completion for the compose window. Candidates come from the core's
// `known_addresses` (ADR-0048): people the user wrote to first, then senders;
// own and invalid addresses are already dropped and names display-cleaned.
// Queries run off the main thread; a newer query makes older answers stale.
// Suggestions are always shown as `Name <address>` (Recipients.format), so a
// poisoned display name never hides the real address (THREAT_MODEL, address-
// completion poisoning).
import AppKit

@MainActor
final class AddressDirectory {
    /// Counts queries; an answer for an older count is dropped.
    private var generation = 0
    private var cache: [String: [ComposeAddress]] = [:]

    static let limit: UInt32 = 8

    /// The last answer for this prefix, for AppKit's synchronous completion callback.
    func cached(prefix: String) -> [ComposeAddress] { cache[Self.key(prefix)] ?? [] }

    /// Asks the core; nil when a newer query started meanwhile (stale) or the query failed.
    func query(accountId: Int64, prefix: String) async -> [ComposeAddress]? {
        let key = Self.key(prefix)
        guard !key.isEmpty, let core = AppModel.shared?.core else { return nil }
        generation += 1
        let mine = generation
        let limit = Self.limit
        let found = try? await Task.detached { try core.knownAddresses(accountId: accountId, prefix: key, limit: limit) }.value
        guard mine == generation, let found else { return nil }
        if cache.count > 64 { cache.removeAll() }
        cache[key] = found
        return found
    }

    /// Drops the pending answer, e.g. when the field loses focus.
    func cancel() { generation += 1 }

    private static func key(_ prefix: String) -> String { prefix.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }
}
