// Windowed access to a mailbox of any size. The list never holds more than
// `maxPages` pages of `pageSize` rows, whatever the mailbox size (plan:
// "never loading all rows"). Fetches run off the main actor.
import Foundation

@MainActor
final class RowPager<Row: Sendable> {
    typealias Fetch = @Sendable (_ offset: UInt64, _ limit: UInt32) throws -> [Row]

    let pageSize: Int
    let maxPages: Int
    private(set) var count = 0
    /// Called on the main actor with the row range whose data just arrived.
    var onPageLoaded: ((Range<Int>) -> Void)?
    var onError: ((Error) -> Void)?

    private var fetch: Fetch?
    private var pages: [Int: [Row]] = [:]
    private var loading: Set<Int> = []
    private var generation = 0
    private(set) var fetchCount = 0

    init(pageSize: Int = 100, maxPages: Int = 24) {
        self.pageSize = pageSize
        self.maxPages = maxPages
    }

    var loadedPageCount: Int { pages.count }

    /// Starts over for a new mailbox/sort/refresh. In-flight loads are dropped.
    func reset(count: Int, fetch: @escaping Fetch) {
        generation += 1
        pages.removeAll()
        loading.removeAll()
        self.count = count
        self.fetch = fetch
    }

    func row(at row: Int) -> Row? {
        guard row >= 0, row < count, let page = pages[row / pageSize] else { return nil }
        let i = row % pageSize
        return i < page.count ? page[i] : nil
    }

    /// Makes sure the page holding `row` (and the next one, for scrolling
    /// down) is loaded or loading.
    func request(row: Int) {
        guard row >= 0, row < count else { return }
        let page = row / pageSize
        load(page: page, around: page)
        if (page + 1) * pageSize < count { load(page: page + 1, around: page) }
    }

    private func load(page: Int, around centre: Int) {
        guard pages[page] == nil, !loading.contains(page), let fetch else { return }
        loading.insert(page)
        fetchCount += 1
        let gen = generation
        let size = pageSize
        Task { [weak self] in
            let result: Result<[Row], Error> = await Task.detached(priority: .userInitiated) {
                Result { try fetch(UInt64(page * size), UInt32(size)) }
            }.value
            guard let self, self.generation == gen else { return }
            self.loading.remove(page)
            switch result {
            case .success(let rows):
                self.pages[page] = rows
                self.evict(keepingNear: centre)
                let lower = page * size
                self.onPageLoaded?(lower..<min(lower + size, self.count))
            case .failure(let error):
                self.onError?(error)
            }
        }
    }

    private func evict(keepingNear centre: Int) {
        while pages.count > maxPages {
            guard let far = pages.keys.max(by: { abs($0 - centre) < abs($1 - centre) }) else { return }
            pages[far] = nil
        }
    }

    /// The summaries for arbitrary rows (e.g. after Select All), using cached
    /// pages where possible and fetching the rest off the main actor.
    func rows(forRows rows: IndexSet) async throws -> [Row] {
        guard let fetch else { return [] }
        let size = pageSize
        let wanted = rows.filter { $0 >= 0 && $0 < count }
        var out: [Int: Row] = [:]
        var missingPages: Set<Int> = []
        for row in wanted {
            if let s = self.row(at: row) { out[row] = s } else { missingPages.insert(row / size) }
        }
        if !missingPages.isEmpty {
            let fetched: [Int: [Row]] = try await Task.detached {
                var result: [Int: [Row]] = [:]
                for page in missingPages { result[page] = try fetch(UInt64(page * size), UInt32(size)) }
                return result
            }.value
            for row in wanted where out[row] == nil {
                if let page = fetched[row / size], row % size < page.count { out[row] = page[row % size] }
            }
        }
        return wanted.compactMap { out[$0] }
    }
}

/// The plain message list's pager.
typealias MessagePager = RowPager<MessageSummary>

extension RowPager where Row == MessageSummary {
    func summary(at row: Int) -> MessageSummary? { self.row(at: row) }
    func summaries(forRows rows: IndexSet) async throws -> [MessageSummary] { try await self.rows(forRows: rows) }
}
