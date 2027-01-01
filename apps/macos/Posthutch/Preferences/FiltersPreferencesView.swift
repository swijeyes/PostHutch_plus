// Preferences: the Filters tab. An ordered list of simple rules per account:
// if From / To / Subject contains some text, then move to a folder, flag, or
// mark as read. Rules run on newly arrived mail only and never delete (ADR-0057).
// Validation mirrors the core's (UILogic/FilterForm.swift); the core's own
// refusals are shown inline too.
import SwiftUI

struct FiltersPreferencesView: View {
    @EnvironmentObject private var app: AppModel
    @State private var accountId: Int64?
    @State private var drafts: [FilterDraft] = []
    @State private var savedDrafts: [FilterDraft] = []
    @State private var error: String?
    @State private var message: String?

    private var targets: [MailboxInfo] {
        guard let id = accountId else { return [] }
        return FilterForm.moveTargets(accountId: id, mailboxes: app.mailboxes[id] ?? [])
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            if app.accounts.isEmpty {
                Text("Add an account to set up filters.").foregroundStyle(.secondary)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                HStack {
                    Picker("Account", selection: $accountId) {
                        ForEach(app.accounts, id: \.id) { Text($0.config.label).tag(Optional($0.id)) }
                    }
                    .accessibilityLabel(String(localized: "Filter account"))
                    Spacer()
                    Button { drafts.append(FilterDraft()); message = nil } label: { Label("Add Rule", systemImage: "plus") }
                        .accessibilityLabel(String(localized: "Add filter rule"))
                        .disabled(drafts.count >= FilterForm.maxRules)
                }
                Text(FilterForm.note).font(.caption).foregroundStyle(.secondary)
                if drafts.isEmpty {
                    Text("No filters. Add a rule to move, flag, or mark incoming mail as read.")
                        .foregroundStyle(.secondary).frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    ScrollView {
                        VStack(spacing: 8) {
                            ForEach(Array(drafts.enumerated()), id: \.element.id) { index, _ in
                                FilterRuleRow(draft: $drafts[index], index: index, count: drafts.count, targets: targets,
                                              onMove: { delta in drafts = FilterForm.moved(drafts, index: index, by: delta) },
                                              onDelete: { drafts.remove(at: index) })
                            }
                        }
                        .padding(.vertical, 2)
                    }
                    .themedScrollers()
                    Text("Rules run in order. The first matching Move wins; flag and mark-as-read rules all apply.")
                        .font(.caption).foregroundStyle(.secondary)
                }
                if let error {
                    Text(error).foregroundStyle(.red).accessibilityLabel(String(localized: "Filter error: \(error)"))
                }
                HStack {
                    if let message { Text(message).foregroundStyle(.secondary) }
                    Spacer()
                    Button("Revert") { drafts = savedDrafts; error = nil; message = nil }.disabled(drafts == savedDrafts)
                    Button("Save Filters") { save() }
                        .keyboardShortcut(.defaultAction)
                        .accessibilityLabel(String(localized: "Save filters"))
                }
            }
        }
        .padding(16)
        .onAppear { if accountId == nil { accountId = app.accounts.first?.id } else { load() } }
        .onChange(of: accountId) { _ in load() }
    }

    private func load() {
        error = nil
        message = nil
        guard let id = accountId else { return }
        let core = app.core
        Task {
            do {
                let rules = try await Task.detached { try core.filters(accountId: id) }.value
                guard accountId == id else { return }
                drafts = rules.map(FilterDraft.init(rule:))
                savedDrafts = drafts
                if drafts.contains(where: \.broken) {
                    error = String(localized: "Some rules lost their folder and cannot run. Choose a new action for them, then save.")
                }
            } catch {
                self.error = Describe.error(error)
            }
        }
    }

    private func save() {
        message = nil
        if let problem = FilterForm.validate(drafts, moveTargets: targets) {
            error = problem
            return
        }
        guard let id = accountId else { return }
        error = nil
        let rules = FilterForm.rules(drafts)
        let core = app.core
        let snapshot = drafts
        Task {
            do {
                try await Task.detached { try core.setFilters(accountId: id, rules: rules) }.value
                savedDrafts = snapshot
                message = String(localized: "Saved. Applies to new mail only.")
            } catch {
                self.error = Describe.error(error)
            }
        }
    }
}

private struct FilterRuleRow: View {
    @Binding var draft: FilterDraft
    let index: Int
    let count: Int
    let targets: [MailboxInfo]
    let onMove: (Int) -> Void
    let onDelete: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack {
                Toggle("Enabled", isOn: $draft.enabled).labelsHidden()
                    .accessibilityLabel(String(localized: "Rule \(index + 1) enabled"))
                Text("If")
                Picker("Field", selection: $draft.field) {
                    Text("From").tag(FilterField.from)
                    Text("To or Cc").tag(FilterField.to)
                    Text("Subject").tag(FilterField.subject)
                }
                .labelsHidden().frame(width: 100)
                .accessibilityLabel(String(localized: "Rule \(index + 1) field"))
                Text("contains")
                TextField("text", text: $draft.contains)
                    .accessibilityLabel(String(localized: "Rule \(index + 1) text to match"))
            }
            HStack {
                Text("then").padding(.leading, 22)
                Picker("Action", selection: $draft.kind) {
                    if draft.kind == nil { Text("Choose an action...").tag(FilterKind?.none) }
                    ForEach(FilterKind.allCases, id: \.self) { Text($0.title).tag(Optional($0)) }
                }
                .labelsHidden().frame(width: 170)
                .accessibilityLabel(String(localized: "Rule \(index + 1) action"))
                .onChange(of: draft.kind) { _ in if draft.kind != nil { draft.broken = false } }
                if draft.kind == .move {
                    Picker("Folder", selection: $draft.moveTarget) {
                        Text("Choose a folder...").tag(Int64?.none)
                        ForEach(targets, id: \.id) { box in
                            Text(box.path.isEmpty ? box.name : box.path.joined(separator: " / ")).tag(Optional(box.id))
                        }
                    }
                    .labelsHidden()
                    .accessibilityLabel(String(localized: "Rule \(index + 1) folder"))
                }
                Spacer()
                Button { onMove(-1) } label: { Image(systemName: "arrow.up") }
                    .disabled(index == 0).help("Move up")
                    .accessibilityLabel(String(localized: "Move rule \(index + 1) up"))
                Button { onMove(1) } label: { Image(systemName: "arrow.down") }
                    .disabled(index == count - 1).help("Move down")
                    .accessibilityLabel(String(localized: "Move rule \(index + 1) down"))
                Button(role: .destructive, action: onDelete) { Image(systemName: "trash") }
                    .help("Delete rule")
                    .accessibilityLabel(String(localized: "Delete rule \(index + 1)"))
            }
            if draft.broken {
                Text("This rule's folder was deleted. Choose a new action.").font(.caption).foregroundStyle(.red)
            }
        }
        .padding(8)
        .background(RoundedRectangle(cornerRadius: 6).fill(Color(nsColor: .controlBackgroundColor)))
        .overlay(RoundedRectangle(cornerRadius: 6).stroke(draft.broken ? Color.red : Color(nsColor: .separatorColor)))
        .opacity(draft.enabled ? 1 : 0.6)
    }
}

/// Preferences: new-mail notifications.
struct NotificationsPreferencesView: View {
    @AppStorage(NewMailNotifier.enabledKey) private var enabled = true
    @AppStorage(NewMailNotifier.detailsKey) private var showDetails = true
    @State private var denied = false

    var body: some View {
        Form {
            Section("New mail") {
                Toggle("Show notifications for new mail", isOn: $enabled)
                    .accessibilityLabel(String(localized: "Show notifications for new mail"))
                    .onChange(of: enabled) { on in
                        if on { Task { await AppModel.shared.notifier.requestAuthorization(); await refresh() } }
                    }
                Toggle("Show sender and subject", isOn: $showDetails)
                    .disabled(!enabled)
                    .accessibilityLabel(String(localized: "Show sender and subject in notifications"))
                Text("When off, a notification only says how many new messages arrived. Notifications can appear on a locked screen, so turn this off if others can see your Mac.")
                    .font(.caption).foregroundStyle(.secondary)
                Text("Posthutch+ never notifies about the mailbox you are looking at. The Dock badge shows unread mail in your Inboxes.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            if denied && enabled {
                Section {
                    Text("Notifications are turned off for Posthutch+ in System Settings.").foregroundStyle(.orange)
                    Button("Open Notification Settings...") {
                        if let url = URL(string: "x-apple.systempreferences:com.apple.Notifications-Settings.extension") { NSWorkspace.shared.open(url) }
                    }
                }
            }
        }
        .formStyle(.grouped)
        .task { await refresh() }
    }

    private func refresh() async {
        denied = await AppModel.shared.notifier.isDenied()
    }
}
