// Entry points for compose windows: new message, reply, forward, reopen a
// draft. Reply and forward need the body cached first, so they fetch it with
// `messageBody` (which downloads it if needed) before asking the core for the
// draft. The small "Reply or Reply to All?" / "Forward inline or as
// attachment?" prompts live here too.
import AppKit

@MainActor
final class ComposeCoordinator {
    static let shared = ComposeCoordinator()
    private var controllers: [ComposeWindowController] = []

    // MARK: Opening

    func open(_ draft: ComposeDraft) {
        if let id = draft.draftId, let existing = controllers.first(where: { $0.draft.draftId == id }) {
            existing.window?.makeKeyAndOrderFront(nil)
            return
        }
        let used = Set(controllers.map(\.cascadeIndex))
        let index = (0..<ComposeFrame.cascadeSlots).first { !used.contains($0) } ?? controllers.count % ComposeFrame.cascadeSlots
        let controller = ComposeWindowController(draft: draft, cascadeIndex: index)
        controller.onClosed = { [weak self] c in self?.controllers.removeAll { $0 === c } }
        controllers.append(controller)
        controller.showWindow(nil)
        if let window = controller.window {
            window.makeKeyAndOrderFront(nil)
        }
    }

    /// A blank message from `accountId` (else the first account).
    func newMessage(accountId: Int64?, window: NSWindow?) {
        guard let id = accountId ?? AppModel.shared.accounts.first?.id else {
            AppModel.shared.show(error: String(localized: "Add an account before writing a message."), window: window)
            return
        }
        let core = AppModel.shared.core
        Task {
            do { open(try await Task.detached { try core.newDraft(accountId: id) }.value) } catch { AppModel.shared.show(error: Describe.error(error), window: window) }
        }
    }

    func openDraft(id: Int64, window: NSWindow?) {
        let core = AppModel.shared.core
        Task {
            do { open(try await Task.detached { try core.openDraft(draftId: id) }.value) } catch { AppModel.shared.show(error: Describe.error(error), window: window) }
        }
    }

    /// Opens the draft behind a message of the Drafts mailbox, if it is one of ours.
    func openDraft(forMessage messageId: Int64, window: NSWindow?) {
        let core = AppModel.shared.core
        Task {
            if let id = try? await Task.detached(operation: { try core.draftForMessage(messageId: messageId) }).value {
                openDraft(id: id, window: window)
            } else {
                AppModel.shared.show(error: String(localized: "This draft was written by another program, so it cannot be edited here."), window: window)
            }
        }
    }

    func reply(messageId: Int64, replyAll: Bool, window: NSWindow?) {
        let core = AppModel.shared.core
        Task {
            do {
                _ = try await core.messageBody(messageId: messageId, allowRemoteOnce: false)
                open(try await Task.detached { try core.replyDraft(messageId: messageId, replyAll: replyAll) }.value)
            } catch { AppModel.shared.show(error: Describe.error(error), window: window) }
        }
    }

    func forward(messageId: Int64, asAttachment: Bool, window: NSWindow?) {
        let core = AppModel.shared.core
        Task {
            do {
                _ = try await core.messageBody(messageId: messageId, allowRemoteOnce: false)
                open(try await core.forwardDraft(messageId: messageId, asAttachment: asAttachment))
            } catch { AppModel.shared.show(error: Describe.error(error), window: window) }
        }
    }

    // MARK: Prompts (the `r` and `f` keys)

    /// `r`: asks Reply or Reply to All only when somebody else is on the message.
    func replyAsking(messageId: Int64, ownAddress: String, window: NSWindow?) {
        let core = AppModel.shared.core
        Task {
            do {
                let body = try await core.messageBody(messageId: messageId, allowRemoteOnce: false)
                var all = false
                if ReplyPlan.needsReplyAllPrompt(from: body.from, replyTo: body.replyTo, to: body.to, cc: body.cc, ownAddress: ownAddress) {
                    let alert = NSAlert()
                    alert.messageText = String(localized: "Reply to the sender only, or to everyone?")
                    alert.informativeText = String(localized: "This message was also sent to other people.")
                    alert.addButton(withTitle: String(localized: "Reply"))
                    alert.addButton(withTitle: String(localized: "Reply to All"))
                    alert.addButton(withTitle: String(localized: "Cancel"))
                    let response: NSApplication.ModalResponse
                    if let window { response = await alert.beginSheetModal(for: window) } else { response = alert.runModal() }
                    switch response {
                    case .alertFirstButtonReturn: all = false
                    case .alertSecondButtonReturn: all = true
                    default: return
                    }
                }
                reply(messageId: messageId, replyAll: all, window: window)
            } catch { AppModel.shared.show(error: Describe.error(error), window: window) }
        }
    }

    /// `f`: Forward inline or as an attachment.
    func forwardAsking(messageId: Int64, window: NSWindow?) {
        Task {
            let alert = NSAlert()
            alert.messageText = String(localized: "Forward inline, or as an attachment?")
            alert.informativeText = String(localized: "Inline quotes the message in the body. As an attachment sends the whole original message unchanged.")
            alert.addButton(withTitle: String(localized: "Forward Inline"))
            alert.addButton(withTitle: String(localized: "As Attachment"))
            alert.addButton(withTitle: String(localized: "Cancel"))
            let response: NSApplication.ModalResponse
            if let window { response = await alert.beginSheetModal(for: window) } else { response = alert.runModal() }
            switch response {
            case .alertFirstButtonReturn: forward(messageId: messageId, asAttachment: false, window: window)
            case .alertSecondButtonReturn: forward(messageId: messageId, asAttachment: true, window: window)
            default: break
            }
        }
    }
}
