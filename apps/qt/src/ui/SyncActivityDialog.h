#pragma once

#include <QDialog>
#include <QHash>
#include <QString>
#include <QVector>

class QFrame;
class QLabel;
class QProgressBar;
class QPushButton;
class QScrollArea;
class QVBoxLayout;
class QWidget;

namespace posthutch {

struct AccountSyncProgress {
    qint64 accountId = 0;
    QString accountName;
    QString phase; // "syncing", "idle", "failed", "stopped"
    int percent = -1; // 0..100, or -1 for indeterminate
    qint64 elapsedSecs = 0;
    qint64 etaSecs = -1; // >= 0 when ETA is known/estimated, -1 if unknown
    qint64 lastSuccessEpoch = 0;
    quint64 pendingActions = 0;
    quint64 failedActions = 0;
    quint64 attempt = 0;
    QString detailText;
};

class SyncActivityDialog : public QDialog {
    Q_OBJECT

public:
    explicit SyncActivityDialog(QWidget *parent = nullptr);
    ~SyncActivityDialog() override = default;

    void updateProgress(const QVector<AccountSyncProgress> &items,
                        const QString &overallSummary,
                        int overallPercent,
                        qint64 overallEtaSecs);
    void applyTheme();

signals:
    void syncAllRequested();
    void stopAllRequested();

protected:
    void closeEvent(QCloseEvent *event) override;
    void hideEvent(QHideEvent *event) override;

private:
    struct AccountCard {
        QFrame *frame = nullptr;
        QLabel *nameLabel = nullptr;
        QLabel *badgeLabel = nullptr;
        QProgressBar *progressBar = nullptr;
        QLabel *detailLabel = nullptr;
        QLabel *metaLabel = nullptr;
    };

    void rebuildCardsIfNeeded(const QVector<AccountSyncProgress> &items);
    void styleCard(AccountCard &card, const AccountSyncProgress &item);
    void updateCardContent(AccountCard &card, const AccountSyncProgress &item);
    void updateHeaderLabels();

    QFrame *m_headerFrame = nullptr;
    QLabel *m_overallSummaryLabel = nullptr;
    QLabel *m_overallEtaLabel = nullptr;
    QProgressBar *m_overallProgress = nullptr;

    QScrollArea *m_scrollArea = nullptr;
    QWidget *m_cardsContainer = nullptr;
    QVBoxLayout *m_cardsLayout = nullptr;
    QLabel *m_emptyLabel = nullptr;

    QFrame *m_footerFrame = nullptr;
    QPushButton *m_stopSyncBtn = nullptr;
    QPushButton *m_syncAllBtn = nullptr;
    QPushButton *m_closeBtn = nullptr;

    QVector<AccountSyncProgress> m_items;
    QVector<qint64> m_cardOrder;
    QHash<qint64, AccountCard> m_cards;

    QString m_overallSummary;
    int m_overallPercent = -1;
    qint64 m_overallEtaSecs = -1;
};

} // namespace posthutch
