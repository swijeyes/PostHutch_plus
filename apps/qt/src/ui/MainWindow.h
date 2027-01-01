#pragma once

#include <QDateTime>
#include <QHash>
#include <QJsonArray>
#include <QJsonObject>
#include <QMainWindow>
#include <QString>
#include <QVector>

class QAction;
class QCloseEvent;
class QComboBox;
class QEvent;
class QFrame;
class QHBoxLayout;
class QHideEvent;
class QLabel;
class QLineEdit;
class QMenu;
class QMoveEvent;
class QProgressBar;
class QResizeEvent;
class QShowEvent;
class QTimer;
class QToolButton;
class QVBoxLayout;
class QWidget;

namespace posthutch {

class CoreBridge;
class MailboxDrawer;
class MailboxSidebar;
class MessageListView;
class MessageViewer;
class ClassicSplitter;
class PreferencesDialog;
class SyncActivityDialog;

class MainWindow : public QMainWindow {
    Q_OBJECT

public:
    enum class ActivePane {
        Sidebar,
        List,
        Viewer
    };

    explicit MainWindow(CoreBridge *core, QWidget *parent = nullptr);
    ~MainWindow() override = default;

    void refreshFromCore();
    void loadSampleSnapshotState();
    void setDrawerOpen(bool open);
    bool isDrawerOpen() const { return m_drawerOpen; }
    MailboxDrawer *drawer() const { return m_drawer; }
    void setActivePane(ActivePane pane);
    void applyTheme();
    void openPreferences(int tabIndex = 0);
    void openSyncActivityDialog();

protected:
    void showEvent(QShowEvent *event) override;
    void hideEvent(QHideEvent *event) override;
    void closeEvent(QCloseEvent *event) override;
    void moveEvent(QMoveEvent *event) override;
    void resizeEvent(QResizeEvent *event) override;
    void changeEvent(QEvent *event) override;
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    void buildMenuBar();
    void rebuildWindowMenu();
    void buildCentralUi();
    void updateChromePlacement();
    void repositionDrawer();
    void fitClassicMaximizedWithDrawer();
    void rebuildTitleBar();
    void rebuildToolbar();
    void rebuildSidebarTopBar();
    void rebuildFooter();
    QString mainToolbarSettingsKey() const;
    QStringList defaultMainToolbarOrder() const;
    QStringList currentMainToolbarOrder() const;
    void showMainToolbarContextMenu(const QPoint &pos);
    void openCustomizeMainToolbar();
    void resetMainToolbarToDefault();
    void triggerMainToolbarAction(const QString &id);
    void updateWindowTitleAndSummary();
    void updateDockBadge();
    void updateSplittersForTheme();
    void onCoreEvent(const QJsonObject &event);

    void onMailboxSelected(qint64 accountId, qint64 mailboxId, const QString &name, quint64 unread);
    void onMessageSelected(qint64 messageId);
    void loadMessageBody(qint64 messageId, bool forceAllowRemote);
    void openMessageInNewWindow(qint64 messageId);
    void onSelectionChanged(int count, quint64 totalBytes);
    void onKeyCommand(const QString &cmd);
    void onSaveAttachment(qint64 messageId, int attachmentIndex, const QString &filename);

    void openCompose(const QJsonObject &draft = {});
    void triggerSync();
    void stopAllSync();
    void syncAccount(qint64 accountId);
    void renameAccount(qint64 accountId);
    void updateSyncFooter();
    QString accountDisplayName(qint64 accountId) const;
    void fetchSmartMailboxes();
    void refreshMailboxesQuietly();
    void triggerMessageAction(const QString &action);
    void toggleFlag();
    void printSelectedMessage();
    void saveSelectedMessageAs();
    void saveMessageAs(qint64 messageId, const QString &subjectHint);
    void runSearch();
    void addFolder();
    void deleteFolder();
    void emptyMailbox(qint64 accountId, qint64 mailboxId, const QString &name);
    void emptyFolderByRole(const QString &role);
    qint64 configuredSpecialMailboxId(qint64 accountId, const QString &kind) const;

    QToolButton *makeClassicButton(const QString &text, int iconId, bool wide = false, bool checked = false);
    QToolButton *makeModernButton(const QString &text, int iconId);
    QToolButton *makeUltraIconButton(const QString &tooltip, int iconId, bool primary = false);
    QWidget *makeToolbarSeparator(bool classic);

    CoreBridge *m_core = nullptr;
    bool m_sampleMode = false;
    bool m_drawerOpen = true;
    int m_customZoomPercent = 0; // 0 = automatic from text size
    ActivePane m_activePane = ActivePane::List;

    qint64 m_currentAccountId = -1;
    qint64 m_currentMailboxId = -1;
    QString m_currentMailboxName = QStringLiteral("INBOX");
    quint64 m_currentMailboxUnread = 0;
    QString m_currentAccountName = QStringLiteral("Home");
    QString m_syncStatus = QStringLiteral("Not synced yet");
    QString m_searchQuery;

    // Top-level chrome
    QWidget *m_rootWidget = nullptr;
    QVBoxLayout *m_rootLayout = nullptr;
    QFrame *m_chromeBar = nullptr;
    QVBoxLayout *m_chromeLayout = nullptr;
    QFrame *m_titleBar = nullptr;
    QWidget *m_classicTrafficLights = nullptr;
    QWidget *m_classicTitleRightSpacer = nullptr;
    QLabel *m_titleLabel = nullptr;
    QFrame *m_toolbarBar = nullptr;
    QHBoxLayout *m_toolbarLayout = nullptr;

    // Main workspace row (handles Classic drawer Left/Right placement)
    QWidget *m_bodyRow = nullptr;
    QHBoxLayout *m_bodyRowLayout = nullptr;

    // Sidebar container (Modern Flat & Ultra Modern)
    QWidget *m_sidebarContainer = nullptr;
    QVBoxLayout *m_sidebarContainerLayout = nullptr;
    QFrame *m_ultraSidebarTop = nullptr;
    MailboxSidebar *m_sidebar = nullptr;

    // Right column (holds toolbar in Ultra Modern + content splitter)
    QWidget *m_rightColumn = nullptr;
    QVBoxLayout *m_rightColumnLayout = nullptr;

    // Classic drawer
    MailboxDrawer *m_drawer = nullptr;

    // Splitters + content panes
    ClassicSplitter *m_mainSplitter = nullptr;
    ClassicSplitter *m_contentSplitter = nullptr;
    MessageListView *m_messageList = nullptr;
    MessageViewer *m_viewer = nullptr;

    bool m_macChromeConfigured = false;

    // Search widgets inside toolbar
    QWidget *m_ultraTitleCluster = nullptr;
    QLabel *m_ultraTitleLabel = nullptr;
    QLabel *m_ultraSubLabel = nullptr;
    QComboBox *m_scopeCombo = nullptr;
    QLineEdit *m_searchEdit = nullptr;

    // Footer status bar
    QFrame *m_footerBar = nullptr;
    QFrame *m_footerSidebarStrip = nullptr;
    QProgressBar *m_syncProgress = nullptr;
    QLabel *m_footerSyncLabel = nullptr;
    QLabel *m_footerCenterLabel = nullptr;
    QLabel *m_footerHintLabel = nullptr;

    // Menu actions synced with state
    QAction *m_actToggleMailboxes = nullptr;
    QAction *m_actThemeClassic = nullptr;
    QAction *m_actThemeModern = nullptr;
    QAction *m_actThemeUltra = nullptr;
    QAction *m_actLayoutColumns = nullptr;
    QAction *m_actLayoutHorizontal = nullptr;

    QMenu *m_windowMenu = nullptr;
    PreferencesDialog *m_prefsDialog = nullptr;
    SyncActivityDialog *m_syncActivityDialog = nullptr;
    QTimer *m_syncTickTimer = nullptr;
    QHash<qint64, QDateTime> m_syncStartedAt;
    QHash<qint64, qint64> m_lastSyncDurationSecs;
    QHash<qint64, int> m_syncProgressEvents;
    QDateTime m_lastMailboxRefreshAt;
    bool m_mailboxRefreshInFlight = false;
    QHash<qint64, QJsonArray> m_mailboxesByAccount;
    QJsonArray m_smartMailboxes;
    QHash<qint64, QJsonObject> m_syncStatuses;
    QHash<qint64, bool> m_seenByMessageId;
    QHash<qint64, bool> m_flaggedByMessageId;
    bool m_initialSyncDone = false;
    QJsonArray m_accounts;
    quint64 m_bodyLoadToken = 0;
    quint64 m_listLoadToken = 0;
    quint64 m_refreshToken = 0;
    int m_pendingSelectRowAfterReload = -1;
};

} // namespace posthutch
