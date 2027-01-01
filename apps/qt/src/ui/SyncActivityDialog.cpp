#include "SyncActivityDialog.h"

#include "theme/Appearance.h"
#include "theme/Palette.h"

#include <QCloseEvent>
#include <QDateTime>
#include <QFrame>
#include <QHBoxLayout>
#include <QHideEvent>
#include <QLabel>
#include <QProgressBar>
#include <QPushButton>
#include <QScrollArea>
#include <QSettings>
#include <QVBoxLayout>

namespace posthutch {

namespace {

QString qssColor(const QColor &c) {
    if (c.alpha() == 255) {
        return c.name(QColor::HexRgb);
    }
    return QStringLiteral("rgba(%1, %2, %3, %4)")
        .arg(c.red())
        .arg(c.green())
        .arg(c.blue())
        .arg(c.alphaF(), 0, 'f', 3);
}

QString formatDurationSecs(qint64 secs) {
    if (secs < 0) {
        return QString();
    }
    if (secs < 60) {
        return QStringLiteral("%1s").arg(secs);
    }
    const qint64 mins = secs / 60;
    const qint64 rem = secs % 60;
    if (mins < 60) {
        return rem > 0
                   ? QStringLiteral("%1m %2s").arg(mins).arg(rem)
                   : QStringLiteral("%1m").arg(mins);
    }
    const qint64 hrs = mins / 60;
    const qint64 remMins = mins % 60;
    return remMins > 0
               ? QStringLiteral("%1h %2m").arg(hrs).arg(remMins)
               : QStringLiteral("%1h").arg(hrs);
}

QString phaseDisplayText(const QString &phase) {
    if (phase == QLatin1String("syncing")) return QObject::tr("Syncing");
    if (phase == QLatin1String("failed")) return QObject::tr("Failed");
    if (phase == QLatin1String("stopped")) return QObject::tr("Stopped");
    return QObject::tr("Idle");
}

} // namespace

SyncActivityDialog::SyncActivityDialog(QWidget *parent)
    : QDialog(parent, Qt::Tool | Qt::WindowTitleHint | Qt::WindowCloseButtonHint) {
    setWindowTitle(tr("Sync Activity"));
    setModal(false);
    setMinimumSize(440, 300);
    resize(480, 360);
    {
        QSettings qs;
        const QByteArray geom = qs.value(QLatin1String("window/syncActivityGeometry")).toByteArray();
        if (!geom.isEmpty()) {
            restoreGeometry(geom);
        }
    }

    auto *root = new QVBoxLayout(this);
    root->setContentsMargins(0, 0, 0, 0);
    root->setSpacing(0);

    // Header summary
    m_headerFrame = new QFrame(this);
    auto *hdrLayout = new QVBoxLayout(m_headerFrame);
    hdrLayout->setContentsMargins(16, 14, 16, 12);
    hdrLayout->setSpacing(6);

    auto *hdrTop = new QHBoxLayout();
    hdrTop->setContentsMargins(0, 0, 0, 0);
    hdrTop->setSpacing(8);
    m_overallSummaryLabel = new QLabel(tr("All accounts up to date"), m_headerFrame);
    m_overallEtaLabel = new QLabel(m_headerFrame);
    m_overallEtaLabel->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
    hdrTop->addWidget(m_overallSummaryLabel, 1);
    hdrTop->addWidget(m_overallEtaLabel, 0);

    m_overallProgress = new QProgressBar(m_headerFrame);
    m_overallProgress->setRange(0, 100);
    m_overallProgress->setValue(100);
    m_overallProgress->setTextVisible(false);
    m_overallProgress->setFixedHeight(8);

    hdrLayout->addLayout(hdrTop);
    hdrLayout->addWidget(m_overallProgress);
    root->addWidget(m_headerFrame);

    // Scrollable account cards
    m_scrollArea = new QScrollArea(this);
    m_scrollArea->setWidgetResizable(true);
    m_scrollArea->setFrameShape(QFrame::NoFrame);
    m_scrollArea->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);

    m_cardsContainer = new QWidget(m_scrollArea);
    m_cardsLayout = new QVBoxLayout(m_cardsContainer);
    m_cardsLayout->setContentsMargins(14, 12, 14, 12);
    m_cardsLayout->setSpacing(10);

    m_emptyLabel = new QLabel(tr("No accounts configured."), m_cardsContainer);
    m_emptyLabel->setAlignment(Qt::AlignCenter);
    m_cardsLayout->addWidget(m_emptyLabel);
    m_cardsLayout->addStretch(1);

    m_scrollArea->setWidget(m_cardsContainer);
    root->addWidget(m_scrollArea, 1);

    // Footer buttons
    m_footerFrame = new QFrame(this);
    auto *ftrLayout = new QHBoxLayout(m_footerFrame);
    ftrLayout->setContentsMargins(16, 10, 16, 10);
    ftrLayout->setSpacing(8);

    m_stopSyncBtn = new QPushButton(tr("Stop Sync"), m_footerFrame);
    m_stopSyncBtn->setEnabled(false);
    m_syncAllBtn = new QPushButton(tr("Sync All Now"), m_footerFrame);
    m_closeBtn = new QPushButton(tr("Close"), m_footerFrame);
    m_closeBtn->setDefault(true);

    ftrLayout->addStretch(1);
    ftrLayout->addWidget(m_stopSyncBtn);
    ftrLayout->addWidget(m_syncAllBtn);
    ftrLayout->addWidget(m_closeBtn);
    root->addWidget(m_footerFrame);

    connect(m_stopSyncBtn, &QPushButton::clicked, this, &SyncActivityDialog::stopAllRequested);
    connect(m_syncAllBtn, &QPushButton::clicked, this, &SyncActivityDialog::syncAllRequested);
    connect(m_closeBtn, &QPushButton::clicked, this, &QDialog::close);

    applyTheme();
}

void SyncActivityDialog::updateProgress(const QVector<AccountSyncProgress> &items,
                                        const QString &overallSummary,
                                        int overallPercent,
                                        qint64 overallEtaSecs) {
    m_items = items;
    m_overallSummary = overallSummary;
    m_overallPercent = overallPercent;
    m_overallEtaSecs = overallEtaSecs;

    rebuildCardsIfNeeded(items);
    updateHeaderLabels();

    for (const AccountSyncProgress &item : items) {
        auto it = m_cards.find(item.accountId);
        if (it != m_cards.end()) {
            updateCardContent(it.value(), item);
            styleCard(it.value(), item);
        }
    }

    m_emptyLabel->setVisible(items.isEmpty());
}

void SyncActivityDialog::rebuildCardsIfNeeded(const QVector<AccountSyncProgress> &items) {
    QVector<qint64> nextOrder;
    nextOrder.reserve(items.size());
    for (const AccountSyncProgress &item : items) {
        nextOrder.push_back(item.accountId);
    }

    if (nextOrder == m_cardOrder) {
        return;
    }

    // Remove old cards
    for (auto it = m_cards.begin(); it != m_cards.end(); ++it) {
        if (it.value().frame) {
            m_cardsLayout->removeWidget(it.value().frame);
            it.value().frame->deleteLater();
        }
    }
    m_cards.clear();
    m_cardOrder = nextOrder;

    int insertIndex = 0;
    for (const AccountSyncProgress &item : items) {
        AccountCard card;
        card.frame = new QFrame(m_cardsContainer);
        auto *cardLayout = new QVBoxLayout(card.frame);
        cardLayout->setContentsMargins(12, 10, 12, 10);
        cardLayout->setSpacing(6);

        auto *topRow = new QHBoxLayout();
        topRow->setContentsMargins(0, 0, 0, 0);
        topRow->setSpacing(8);
        card.nameLabel = new QLabel(card.frame);
        card.badgeLabel = new QLabel(card.frame);
        card.badgeLabel->setAlignment(Qt::AlignCenter);
        topRow->addWidget(card.nameLabel, 1);
        topRow->addWidget(card.badgeLabel, 0);

        card.progressBar = new QProgressBar(card.frame);
        card.progressBar->setTextVisible(false);
        card.progressBar->setFixedHeight(7);

        auto *bottomRow = new QHBoxLayout();
        bottomRow->setContentsMargins(0, 0, 0, 0);
        bottomRow->setSpacing(8);
        card.detailLabel = new QLabel(card.frame);
        card.detailLabel->setWordWrap(true);
        card.metaLabel = new QLabel(card.frame);
        card.metaLabel->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
        bottomRow->addWidget(card.detailLabel, 1);
        bottomRow->addWidget(card.metaLabel, 0);

        cardLayout->addLayout(topRow);
        cardLayout->addWidget(card.progressBar);
        cardLayout->addLayout(bottomRow);

        m_cardsLayout->insertWidget(insertIndex++, card.frame);
        m_cards.insert(item.accountId, card);
    }
}

void SyncActivityDialog::updateHeaderLabels() {
    bool anySyncing = false;
    bool anyFailed = false;
    qint64 maxElapsed = 0;
    for (const AccountSyncProgress &item : m_items) {
        if (item.phase == QLatin1String("syncing")) {
            anySyncing = true;
            maxElapsed = qMax(maxElapsed, item.elapsedSecs);
        } else if (item.phase == QLatin1String("failed")) {
            anyFailed = true;
        }
    }

    if (m_stopSyncBtn) {
        m_stopSyncBtn->setEnabled(anySyncing);
    }

    if (!m_overallSummary.isEmpty()) {
        m_overallSummaryLabel->setText(m_overallSummary);
    } else if (anySyncing) {
        m_overallSummaryLabel->setText(tr("Syncing…"));
    } else if (anyFailed) {
        m_overallSummaryLabel->setText(tr("Sync completed with errors"));
    } else {
        m_overallSummaryLabel->setText(tr("All accounts up to date"));
    }

    if (anySyncing) {
        if (m_overallPercent >= 0) {
            m_overallProgress->setRange(0, 100);
            m_overallProgress->setValue(qBound(0, m_overallPercent, 100));
        } else {
            m_overallProgress->setRange(0, 0);
        }

        QStringList parts;
        if (m_overallPercent >= 0) {
            parts.append(QStringLiteral("%1%").arg(qBound(0, m_overallPercent, 100)));
        }
        parts.append(tr("Elapsed %1").arg(formatDurationSecs(maxElapsed)));
        if (m_overallEtaSecs >= 0) {
            parts.append(tr("ETA ~%1").arg(formatDurationSecs(m_overallEtaSecs)));
        }
        m_overallEtaLabel->setText(parts.join(QStringLiteral(" \u00b7 ")));
    } else {
        m_overallProgress->setRange(0, 100);
        m_overallProgress->setValue(anyFailed ? 0 : 100);
        m_overallEtaLabel->setText(anyFailed ? tr("Check account details") : QString());
    }
}

void SyncActivityDialog::updateCardContent(AccountCard &card, const AccountSyncProgress &item) {
    card.nameLabel->setText(item.accountName.isEmpty() ? tr("Account") : item.accountName);
    card.badgeLabel->setText(phaseDisplayText(item.phase));

    const bool isSyncing = (item.phase == QLatin1String("syncing"));
    const bool isFailed = (item.phase == QLatin1String("failed"));

    if (isSyncing) {
        if (item.percent >= 0) {
            card.progressBar->setRange(0, 100);
            card.progressBar->setValue(qBound(0, item.percent, 100));
        } else {
            card.progressBar->setRange(0, 0);
        }
    } else {
        card.progressBar->setRange(0, 100);
        card.progressBar->setValue(isFailed ? 0 : 100);
    }

    QString detail = item.detailText;
    if (detail.isEmpty()) {
        if (isSyncing) {
            detail = tr("Syncing folders & messages\u2026");
        } else if (isFailed) {
            detail = tr("Sync failed");
        } else if (item.phase == QLatin1String("stopped")) {
            detail = tr("Sync stopped");
        } else if (item.lastSuccessEpoch > 0) {
            const QDateTime dt = QDateTime::fromSecsSinceEpoch(item.lastSuccessEpoch).toLocalTime();
            detail = tr("Last synced %1").arg(dt.toString(QStringLiteral("h:mm AP")));
        } else {
            detail = tr("Not synced yet");
        }
    }

    QStringList extras;
    if (item.pendingActions > 0) {
        extras.append(tr("%1 pending").arg(item.pendingActions));
    }
    if (item.failedActions > 0) {
        extras.append(tr("%1 failed action(s)").arg(item.failedActions));
    }
    if (!extras.isEmpty()) {
        detail += QStringLiteral(" \u00b7 ") + extras.join(QStringLiteral(", "));
    }
    card.detailLabel->setText(detail);

    if (isSyncing) {
        QStringList metaParts;
        if (item.attempt > 1) {
            metaParts.append(tr("Attempt %1").arg(item.attempt));
        }
        if (item.percent >= 0) {
            metaParts.append(QStringLiteral("%1%").arg(qBound(0, item.percent, 100)));
        }
        if (item.elapsedSecs >= 0) {
            metaParts.append(formatDurationSecs(item.elapsedSecs));
        }
        if (item.etaSecs >= 0) {
            metaParts.append(tr("ETA ~%1").arg(formatDurationSecs(item.etaSecs)));
        }
        card.metaLabel->setText(metaParts.join(QStringLiteral(" \u00b7 ")));
    } else if (item.attempt > 1 && isFailed) {
        card.metaLabel->setText(tr("Attempt %1").arg(item.attempt));
    } else {
        card.metaLabel->clear();
    }
}

void SyncActivityDialog::styleCard(AccountCard &card, const AccountSyncProgress &item) {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);
    const int radius = (s.theme == ThemeChoice::ClassicApp) ? 0 : 8;
    const int barRadius = (s.theme == ThemeChoice::ClassicApp) ? 0 : 3;

    const bool isSyncing = (item.phase == QLatin1String("syncing"));
    const bool isFailed = (item.phase == QLatin1String("failed"));

    QColor badgeBg = c.chipBg;
    QColor badgeFg = c.dim;
    QColor badgeBorder = c.chipBorder;
    QColor chunkColor = c.accent;

    if (isSyncing) {
        badgeBg = c.accentSoft;
        badgeFg = c.accent;
        badgeBorder = c.accent;
        chunkColor = c.accent;
    } else if (isFailed) {
        badgeBg = c.dangerBg;
        badgeFg = c.danger;
        badgeBorder = c.dangerBorder;
        chunkColor = c.danger;
    } else if (item.phase == QLatin1String("idle")) {
        chunkColor = c.accent;
    } else {
        chunkColor = c.muted;
    }

    card.frame->setStyleSheet(
        QStringLiteral("QFrame { background: %1; border: 1px solid %2; border-radius: %3px; }")
            .arg(qssColor(c.contentBg))
            .arg(qssColor(c.border))
            .arg(radius));

    card.nameLabel->setStyleSheet(
        QStringLiteral("font-size: 12.5px; font-weight: 600; color: %1; border: none; background: transparent;")
            .arg(qssColor(c.text)));

    card.badgeLabel->setStyleSheet(
        QStringLiteral("font-size: 10px; font-weight: 600; color: %1; background: %2;"
                       "border: 1px solid %3; border-radius: %4px; padding: 1px 7px;")
            .arg(qssColor(badgeFg))
            .arg(qssColor(badgeBg))
            .arg(qssColor(badgeBorder))
            .arg(s.theme == ThemeChoice::ClassicApp ? 0 : 8));

    card.progressBar->setStyleSheet(
        QStringLiteral("QProgressBar { background: %1; border: 1px solid %2; border-radius: %3px; }"
                       "QProgressBar::chunk { background: %4; border-radius: %5px; }")
            .arg(qssColor(c.contentAlt))
            .arg(qssColor(c.hairline))
            .arg(barRadius)
            .arg(qssColor(chunkColor))
            .arg(qMax(0, barRadius - 1)));

    card.detailLabel->setStyleSheet(
        QStringLiteral("font-size: 11px; color: %1; border: none; background: transparent;")
            .arg(qssColor(isFailed ? c.danger : c.dim)));

    card.metaLabel->setStyleSheet(
        QStringLiteral("font-size: 10.5px; color: %1; border: none; background: transparent;")
            .arg(qssColor(c.muted)));
}

void SyncActivityDialog::applyTheme() {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);
    const int barRadius = (s.theme == ThemeChoice::ClassicApp) ? 0 : 4;

    setStyleSheet(QStringLiteral("QDialog { background: %1; color: %2; }")
                      .arg(qssColor(c.chromeSolid))
                      .arg(qssColor(c.text)));

    m_headerFrame->setStyleSheet(
        QStringLiteral("QFrame { background: qlineargradient(x1:0,y1:0,x2:0,y2:1, stop:0 %1, stop:1 %2);"
                       "border-bottom: 1px solid %3; }")
            .arg(qssColor(c.chromeTop))
            .arg(qssColor(c.chromeBot))
            .arg(qssColor(c.border)));

    m_overallSummaryLabel->setStyleSheet(
        QStringLiteral("font-size: 13px; font-weight: 600; color: %1; border: none; background: transparent;")
            .arg(qssColor(c.text)));

    m_overallEtaLabel->setStyleSheet(
        QStringLiteral("font-size: 11px; color: %1; border: none; background: transparent;")
            .arg(qssColor(c.dim)));

    m_overallProgress->setStyleSheet(
        QStringLiteral("QProgressBar { background: %1; border: 1px solid %2; border-radius: %3px; }"
                       "QProgressBar::chunk { background: %4; border-radius: %5px; }")
            .arg(qssColor(c.contentBg))
            .arg(qssColor(c.border))
            .arg(barRadius)
            .arg(qssColor(c.accent))
            .arg(qMax(0, barRadius - 1)));

    m_scrollArea->setStyleSheet(QStringLiteral("QScrollArea { background: %1; border: none; }")
                                    .arg(qssColor(c.contentAlt)));
    m_cardsContainer->setStyleSheet(QStringLiteral("background: %1;").arg(qssColor(c.contentAlt)));

    m_emptyLabel->setStyleSheet(
        QStringLiteral("font-size: 12px; color: %1; background: transparent; padding: 24px;")
            .arg(qssColor(c.muted)));

    m_footerFrame->setStyleSheet(
        QStringLiteral("QFrame { background: %1; border-top: 1px solid %2; }")
            .arg(qssColor(c.chromeMid))
            .arg(qssColor(c.border)));

    const int btnRadius = (s.theme == ThemeChoice::ClassicApp) ? 0 : 6;
    const QString btnStyle = QStringLiteral(
        "QPushButton { background: %1; color: %2; border: 1px solid %3; border-radius: %4px;"
        "padding: 5px 14px; font-size: 12px; font-weight: 500; }"
        "QPushButton:hover { background: %5; }"
        "QPushButton:pressed { background: %6; }"
        "QPushButton:disabled { color: %7; background: %8; }")
        .arg(qssColor(c.face))
        .arg(qssColor(c.text))
        .arg(qssColor(c.border))
        .arg(btnRadius)
        .arg(qssColor(c.inactiveSel))
        .arg(qssColor(c.facePressed))
        .arg(qssColor(c.muted))
        .arg(qssColor(c.contentAlt));

    m_stopSyncBtn->setStyleSheet(btnStyle);
    m_syncAllBtn->setStyleSheet(btnStyle);
    m_closeBtn->setStyleSheet(btnStyle);

    for (const AccountSyncProgress &item : m_items) {
        auto it = m_cards.find(item.accountId);
        if (it != m_cards.end()) {
            styleCard(it.value(), item);
        }
    }
}

void SyncActivityDialog::closeEvent(QCloseEvent *event) {
    QSettings().setValue(QLatin1String("window/syncActivityGeometry"), saveGeometry());
    QDialog::closeEvent(event);
}

void SyncActivityDialog::hideEvent(QHideEvent *event) {
    if (isVisible() || !geometry().isNull()) {
        QSettings().setValue(QLatin1String("window/syncActivityGeometry"), saveGeometry());
    }
    QDialog::hideEvent(event);
}

} // namespace posthutch
