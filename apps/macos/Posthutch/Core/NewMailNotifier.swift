// New-mail notifications (UNUserNotificationCenter) and the Dock badge. What to
// say and when to stay quiet is decided by `NotificationLogic` (UILogic); this
// file only talks to the system. Local notifications only: nothing leaves the Mac.
import AppKit
import UserNotifications

extension Notification.Name {
    /// A notification was clicked. userInfo: "mailboxId": Int64, "messageId": Int64.
    static let xmOpenMessage = Notification.Name("posthutch.openMessage")
}

@MainActor
final class NewMailNotifier: NSObject, UNUserNotificationCenterDelegate {
    static let enabledKey = "posthutch.notifications.enabled"
    static let detailsKey = "posthutch.notifications.showDetails"

    /// On by default; sender and subject are shown by default (ADR-0059).
    static var enabled: Bool { UserDefaults.standard.object(forKey: enabledKey) as? Bool ?? true }
    static var showDetails: Bool { UserDefaults.standard.object(forKey: detailsKey) as? Bool ?? true }

    /// UI tests and headless runs never touch the system notification centre.
    var inert = false
    /// The mailbox open in the visible main window, or nil when none is visible.
    var visibleMailboxId: (() -> Int64?)?
    private var requested = false

    func start() {
        guard !inert else { return }
        UNUserNotificationCenter.current().delegate = self
    }

    /// Asks for permission once per launch, a few seconds after an account
    /// exists (not at first launch, before there is any mail to announce).
    func requestAuthorizationSoon() {
        guard !inert, !requested, Self.enabled else { return }
        requested = true
        Task {
            try? await Task.sleep(nanoseconds: 4_000_000_000)
            await requestAuthorization()
        }
    }

    func requestAuthorization() async {
        guard !inert else { return }
        let center = UNUserNotificationCenter.current()
        let settings = await center.notificationSettings()
        guard settings.authorizationStatus == .notDetermined else { return }
        _ = try? await center.requestAuthorization(options: [.alert, .badge])
    }

    /// True when the user has refused notifications in System Settings.
    func isDenied() async -> Bool {
        guard !inert else { return false }
        return await UNUserNotificationCenter.current().notificationSettings().authorizationStatus == .denied
    }

    func handle(accountName: String, mailboxId: Int64, count: UInt64, previews: [NewMailPreview]) {
        guard !inert else { return }
        let visible = visibleMailboxId?()
        guard NotificationLogic.shouldNotify(enabled: Self.enabled, appActive: NSApp.isActive, mainWindowVisible: visible != nil,
                                             visibleMailboxId: visible, eventMailboxId: mailboxId) else { return }
        let text = NotificationLogic.content(accountName: accountName, count: count, previews: previews, showDetails: Self.showDetails)
        let content = UNMutableNotificationContent()
        content.title = text.title
        content.body = text.body
        content.threadIdentifier = "mailbox-\(mailboxId)"
        var info: [String: Any] = ["mailboxId": mailboxId]
        if let first = previews.first { info["messageId"] = first.messageId }
        content.userInfo = info
        let request = UNNotificationRequest(identifier: "newmail-\(UUID().uuidString)", content: content, trigger: nil)
        UNUserNotificationCenter.current().add(request) { _ in }
    }

    func updateBadge(mailboxes: [Int64: [MailboxInfo]]) {
        NSApp.dockTile.badgeLabel = NotificationLogic.badge(unread: NotificationLogic.inboxUnread(mailboxes))
    }

    // MARK: UNUserNotificationCenterDelegate

    /// Shown even while the app is frontmost: `handle` already suppressed the
    /// case where the user is looking at that mailbox.
    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, willPresent notification: UNNotification,
                                            withCompletionHandler completionHandler: @escaping (UNNotificationPresentationOptions) -> Void) {
        completionHandler([.banner, .list])
    }

    nonisolated func userNotificationCenter(_ center: UNUserNotificationCenter, didReceive response: UNNotificationResponse,
                                            withCompletionHandler completionHandler: @escaping () -> Void) {
        let info = response.notification.request.content.userInfo
        let mailboxId = (info["mailboxId"] as? NSNumber)?.int64Value
        let messageId = (info["messageId"] as? NSNumber)?.int64Value
        completionHandler()
        guard let mailboxId else { return }
        Task { @MainActor in
            var userInfo: [String: Any] = ["mailboxId": mailboxId]
            if let messageId { userInfo["messageId"] = messageId }
            NotificationCenter.default.post(name: .xmOpenMessage, object: nil, userInfo: userInfo)
        }
    }
}
