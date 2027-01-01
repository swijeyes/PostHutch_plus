#pragma once

#include <QHash>
#include <QJsonArray>
#include <QPoint>
#include <QSet>
#include <QString>
#include <QWidget>

class QTreeWidget;
class QTreeWidgetItem;

namespace posthutch {

class PosthutchScrollBar;

class MailboxSidebar : public QWidget {
    Q_OBJECT

public:
    static constexpr qint64 kSmartFlaggedMailboxId = -1001;

    explicit MailboxSidebar(bool isDrawer = false, QWidget *parent = nullptr);

    void setPaneActive(bool active);
    void setAccountsAndMailboxes(const QJsonArray &accounts,
                                 const QHash<qint64, QJsonArray> &mailboxesByAccount);
    void setSmartMailboxes(const QJsonArray &smartMailboxes);
    void setSampleData(bool multiAccount = false);
    void applyTheme();

    qint64 selectedMailboxId() const;
    qint64 selectedAccountId() const;
    QString selectedMailboxName() const;
    quint64 selectedMailboxUnread() const;

signals:
    void mailboxSelected(qint64 accountId, qint64 mailboxId, const QString &name, quint64 unread);
    void paneFocused();
    void addFolderRequested();
    void deleteFolderRequested();
    void renameAccountRequested(qint64 accountId);
    void syncAccountRequested(qint64 accountId);
    void emptyMailboxRequested(qint64 accountId, qint64 mailboxId, QString mailboxName);

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    void rebuildIconsAndMetrics();
    void rebuildTree(bool preserveSelection);
    void loadCollapsedFolders();
    void saveCollapsedFolders() const;
    QString folderCollapseKey(qint64 accountId, const QString &fullPath) const;
    void toggleItemExpanded(QTreeWidgetItem *item);
    void onCurrentItemChanged(QTreeWidgetItem *current, QTreeWidgetItem *previous);
    void onItemClicked(QTreeWidgetItem *item, int column);
    void onItemDoubleClicked(QTreeWidgetItem *item, int column);
    void onCustomContextMenuRequested(const QPoint &pos);
    QTreeWidgetItem *addSectionHeader(const QString &title, qint64 accountId = -1);
    QTreeWidgetItem *addMailboxRow(QTreeWidgetItem *parent,
                                   qint64 accountId,
                                   qint64 mailboxId,
                                   const QString &name,
                                   const QString &role,
                                   quint64 unread,
                                   const QString &displayName = QString(),
                                   bool isFavoriteRow = false,
                                   int depth = 0,
                                   bool isContainer = false);

    bool m_isDrawer = false;
    bool m_paneActive = false;
    bool m_suppressSelectionSignal = false;
    bool m_usingSampleData = false;
    bool m_sampleMultiAccount = false;

    QJsonArray m_accounts;
    QHash<qint64, QJsonArray> m_mailboxesByAccount;
    QSet<QString> m_collapsedFolders;
    quint64 m_flaggedTotal = 0;

    QTreeWidget *m_tree = nullptr;
    PosthutchScrollBar *m_scrollBar = nullptr;

    qint64 m_selectedAccountId = -1;
    qint64 m_selectedMailboxId = -1;
    bool m_selectedInFavorites = false;
    QString m_selectedMailboxName;
    quint64 m_selectedMailboxUnread = 0;
};

} // namespace posthutch
