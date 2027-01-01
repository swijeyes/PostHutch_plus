// Message actions: ask the core's policy (`assessAction`), show the
// confirmation sheet when it says so, perform, and keep Cmd-Z wired to
// `undoLast`. The UI never decides what is destructive; the core does.
import AppKit

extension AppModel {
    /// Runs `action` on `ids`. Returns true if it was performed.
    @discardableResult
    func run(_ action: MessageAction, ids: [Int64], destination: Int64? = nil, window: NSWindow?) async -> Bool {
        guard !ids.isEmpty else { return false }
        let core = core
        do {
            let assessment = try await Task.detached { try core.assessAction(action: action, messageIds: ids, destinationMailboxId: destination) }.value
            var confirmed = false
            if assessment.requiresConfirmation {
                guard await confirm(assessment, window: window) else { return false }
                confirmed = true
            }
            return try await perform(action, ids: ids, destination: destination, confirmed: confirmed)
        } catch FfiError.ConfirmationRequired {
            // The core demanded confirmation we did not anticipate (the
            // mailbox changed between assess and perform). Ask the core again
            // so the sheet describes what will really happen, and stop if it
            // cannot say.
            guard let assessment = try? await Task.detached(operation: {
                try core.assessAction(action: action, messageIds: ids, destinationMailboxId: destination)
            }).value, await confirm(assessment, window: window) else { return false }
            do {
                return try await perform(action, ids: ids, destination: destination, confirmed: true)
            } catch {
                show(error: Describe.error(error), window: window)
                return false
            }
        } catch FfiError.NotFound where action == .archive {
            postStatusMessage(nil)
            show(error: String(localized: "This account has no Archive folder on the server, so messages cannot be archived."), window: window)
            return false
        } catch {
            show(error: Describe.error(error), window: window)
            return false
        }
    }

    private func perform(_ action: MessageAction, ids: [Int64], destination: Int64?, confirmed: Bool) async throws -> Bool {
        let core = core
        let outcome = try await Task.detached {
            try core.performAction(action: action, messageIds: ids, destinationMailboxId: destination, userConfirmed: confirmed)
        }.value
        let verb: String
        switch action {
        case .markRead: verb = String(localized: "Marked as read")
        case .markUnread: verb = String(localized: "Marked as unread")
        case .flag: verb = String(localized: "Flagged")
        case .unflag: verb = String(localized: "Unflagged")
        case .move: verb = String(localized: "Moved")
        case .archive: verb = String(localized: "Archived")
        case .delete: verb = String(localized: "Deleted")
        }
        postStatusMessage(String(localized: "\(verb) \(Describe.messages(outcome.affected)).") + (outcome.undoToken != nil ? " " + String(localized: "Undo with Cmd-Z.") : ""))
        return true
    }

    /// Runs a keymap command the core carries out (`d`, `u`, `a`, `s`, `*`, `x`)
    /// through the same assess / confirm / perform path as the menus.
    @discardableResult
    func runCommand(_ command: KeymapCommand, target: CommandTarget, destination: Int64? = nil, window: NSWindow?) async -> Bool {
        let core = core
        do {
            let assessment = try await Task.detached {
                try core.assessCommand(command: command, target: target, destinationMailboxId: destination)
            }.value
            var confirmed = false
            if assessment.requiresConfirmation {
                guard await confirm(assessment, window: window) else { return false }
                confirmed = true
            }
            let outcome = try await Task.detached {
                try core.performCommand(command: command, target: target, destinationMailboxId: destination, userConfirmed: confirmed)
            }.value
            postStatusMessage(String(localized: "\(Describe.commandVerb(command)) \(Describe.messages(outcome.affected)).") + (outcome.undoToken != nil ? " " + String(localized: "Undo with Cmd-Z.") : ""))
            return true
        } catch FfiError.NotFound where command == .archive {
            show(error: String(localized: "This account has no Archive folder on the server, so messages cannot be archived."), window: window)
            return false
        } catch {
            show(error: Describe.error(error), window: window)
            return false
        }
    }

    func canUndo() -> Bool { core.canUndo() }

    func undoLast(window: NSWindow?) async {
        let core = core
        do {
            let outcome = try await Task.detached { try core.undoLast() }.value
            var text = String(localized: "Restored \(Describe.messages(outcome.restored)).")
            if outcome.notRestorable > 0 { text += " " + String(localized: "\(Describe.messages(outcome.notRestorable)) could not be restored.") }
            postStatusMessage(text)
        } catch {
            show(error: Describe.error(error), window: window)
        }
    }

    // MARK: - Sheets

    func confirm(_ a: ActionAssessment, window: NSWindow?) async -> Bool {
        let alert = NSAlert()
        alert.alertStyle = a.destructive ? .warning : .informational
        let what = Describe.messages(a.count)
        switch a.effect {
        case .deletePermanently:
            alert.messageText = String(localized: "Permanently delete \(what)?")
            alert.informativeText = String(localized: "This removes them from the server and cannot be undone.")
            alert.addButton(withTitle: String(localized: "Cancel"))
            alert.addButton(withTitle: String(localized: "Delete Permanently"))
        case .moveToTrash:
            alert.messageText = String(localized: "Move \(what) to Trash?")
            alert.informativeText = String(localized: "You can undo this with Cmd-Z.")
            alert.addButton(withTitle: String(localized: "Cancel"))
            alert.addButton(withTitle: String(localized: "Move to Trash"))
        case .markDeleted:
            alert.messageText = String(localized: "Mark \(what) as deleted?")
            alert.informativeText = String(localized: "They stay in the mailbox, struck out, until you expunge with x.")
            alert.addButton(withTitle: String(localized: "Cancel"))
            alert.addButton(withTitle: String(localized: "Mark as Deleted"))
        default:
            alert.messageText = String(localized: "Move \(what)?")
            alert.informativeText = String(localized: "You can undo this with Cmd-Z.")
            alert.addButton(withTitle: String(localized: "Cancel"))
            alert.addButton(withTitle: String(localized: "Move"))
        }
        // Cancel is the default button; the destructive choice is never Return.
        alert.buttons[1].hasDestructiveAction = a.effect == .deletePermanently
        let response: NSApplication.ModalResponse
        if let window { response = await alert.beginSheetModal(for: window) } else { response = alert.runModal() }
        return response == .alertSecondButtonReturn
    }

    /// Deletes a folder (sidebar/drawer "−"). The core decides: an empty folder goes at once; a folder
    /// holding mail (or whose server count is unknown) answers `ConfirmationRequired`, and only after
    /// the user confirms is the call repeated with `userConfirmed: true`. Never undoable (ADR-0081/0085).
    func deleteFolder(_ box: MailboxInfo, window: NSWindow?) async {
        do {
            try await core.deleteMailbox(mailboxId: box.id, userConfirmed: false)
            reloadMailboxes(box.accountId)
        } catch FfiError.ConfirmationRequired(let count) {
            guard await confirmFolderDelete(box, messages: count, window: window) else { return }
            do {
                try await core.deleteMailbox(mailboxId: box.id, userConfirmed: true)
                reloadMailboxes(box.accountId)
            } catch {
                show(error: Describe.error(error), window: window)
            }
        } catch {
            show(error: Describe.error(error), window: window)
        }
    }

    /// "Delete “X” and its N messages? This can't be undone." Cancel is the default button.
    private func confirmFolderDelete(_ box: MailboxInfo, messages: UInt64, window: NSWindow?) async -> Bool {
        let alert = NSAlert()
        alert.alertStyle = .critical
        alert.messageText = messages == 1
            ? String(localized: "Delete \u{201C}\(box.name)\u{201D} and the messages in it? This can't be undone.")
            : String(localized: "Delete \u{201C}\(box.name)\u{201D} and its \(messages) messages? This can't be undone.")
        alert.addButton(withTitle: String(localized: "Cancel"))
        alert.addButton(withTitle: String(localized: "Delete Folder"))
        alert.buttons[1].hasDestructiveAction = true
        guard let window else { return alert.runModal() == .alertSecondButtonReturn }
        return await alert.beginSheetModal(for: window) == .alertSecondButtonReturn
    }

    func show(error text: String, window: NSWindow?) {
        let alert = NSAlert()
        alert.alertStyle = .warning
        alert.messageText = text
        alert.addButton(withTitle: String(localized: "OK"))
        if let window { alert.beginSheetModal(for: window) } else { alert.runModal() }
    }
}
