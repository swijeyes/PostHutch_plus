// Bindings smoke test (`just check-bindings`): compiles the generated Swift
// bindings together with this file, links the Rust static library, and
// exercises the FFI from Swift: constructor, account CRUD, boundary
// validation errors, the paged list, the WebView policy, the observer, and
// the Phase 5 keymap and draft surface.
// Synthetic data only; secrets stay in memory (SecretBackend.inMemory).
import Foundation

func check(_ cond: Bool, _ what: String) {
    if !cond {
        FileHandle.standardError.write("bindings-smoke: FAILED: \(what)\n".data(using: .utf8)!)
        exit(1)
    }
}

final class Recorder: CoreObserver, @unchecked Sendable {
    private let lock = NSLock()
    private(set) var events: [CoreEvent] = []
    func onEvent(event: CoreEvent) {
        lock.lock(); events.append(event); lock.unlock()
    }
    var count: Int { lock.lock(); defer { lock.unlock() }; return events.count }
}

let dir = FileManager.default.temporaryDirectory
    .appendingPathComponent("posthutch-bindings-smoke-\(ProcessInfo.processInfo.processIdentifier)")
try? FileManager.default.removeItem(at: dir)
defer { try? FileManager.default.removeItem(at: dir) }

check(displayName() == "Posthutch+", "displayName")
let policy = webviewPolicy()
check(!policy.javascriptEnabled && !policy.persistentDataStore && !policy.fileUrlsAllowed, "webview policy")
check(policy.cidScheme == "cid", "cid scheme")

let core = try PosthutchCore(dataDir: dir.path, secrets: .inMemory)
let recorder = Recorder()
core.setObserver(observer: recorder)

let server = ServerSettings(host: "pop.example.com", port: 995, security: .implicitTls,
                            username: "user", pinnedCertSha256: nil)
let config = AccountConfig(kind: .pop3, email: "me@example.com", displayName: "Me", accountName: nil,
                           incoming: server, smtp: nil, pop3Retention: .deleteAfterDays(days: 14),
                           syncIntervalSecs: 120, imapPush: false)

let semaphore = DispatchSemaphore(value: 0)
var failure: String?
Task {
    do {
        // Boundary validation: CR/LF in the host is rejected, field named.
        var bad = config
        bad.incoming.host = "pop.example.com\r\nX"
        do {
            _ = try await core.addAccount(config: bad, password: nil)
            failure = "invalid host accepted"
        } catch FfiError.InvalidInput(let field) {
            if field != "host" { failure = "wrong field \(field)" }
        }
        let account = try await core.addAccount(config: config, password: "synthetic-pass")
        let boxes = try core.listMailboxes(accountId: account.id)
        if !boxes.contains(where: { $0.role == .trash }) { failure = "no local Trash" }
        let inbox = boxes.first(where: { $0.role == .inbox })!
        if try core.messageCount(mailboxId: inbox.id) != 0 { failure = "inbox not empty" }
        let rows = try core.messageWindow(mailboxId: inbox.id, sort: .dateDescending, offset: 0, limit: 50)
        if !rows.isEmpty { failure = "window not empty" }
        do {
            _ = try core.messageWindow(mailboxId: inbox.id, sort: .dateDescending, offset: 0, limit: 0)
            failure = "limit 0 accepted"
        } catch FfiError.InvalidInput { }
        // Phase 5 surface: keymap as core data, compose boundary, drafts.
        if core.resolveKey(key: "D") != .delete { failure = "resolveKey" }
        if !core.keymap().contains(where: { $0.command == .expunge && $0.keys == ["x"] }) {
            failure = "keymap cheat-sheet"
        }
        if core.corePolicy().sendUndoMaxSecs != 30 { failure = "core policy" }
        var draft = try core.newDraft(accountId: account.id)
        draft.subject = "Hi\r\nBcc: victim@example.com"
        do {
            _ = try await core.saveDraft(draft: draft)
            failure = "header injection accepted"
        } catch FfiError.InvalidInput(let field) {
            if field != "subject" { failure = "wrong field \(field)" }
        }
        draft.subject = "Draft from Swift"
        let saved = try await core.saveDraft(draft: draft)
        if try core.openDraft(draftId: saved.draftId!).subject != "Draft from Swift" {
            failure = "draft round trip"
        }
        try await core.removeAccount(accountId: account.id)
        if try !core.listAccounts().isEmpty { failure = "account not removed" }
    } catch {
        failure = "unexpected error \(error)"
    }
    semaphore.signal()
}
semaphore.wait()
check(failure == nil, failure ?? "")
for _ in 0..<100 where recorder.count == 0 { usleep(10_000) }
check(recorder.count > 0, "observer received events")
core.clearObserver()
print("bindings-smoke: OK (\(recorder.count) events)")
