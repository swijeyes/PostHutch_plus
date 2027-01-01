#include "MessageWindow.h"

#include "MessageViewer.h"
#include "core/CoreBridge.h"
#include "theme/Appearance.h"
#include "theme/IconSet.h"
#include "theme/Palette.h"

#include <QAction>
#include <QApplication>
#include <QCloseEvent>
#include <QDateTime>
#include <QJsonArray>
#include <QJsonObject>
#include <QKeySequence>
#include <QSettings>
#include <QShortcut>
#include <QStringList>
#include <QToolBar>

namespace posthutch {

namespace {

constexpr const char *kMessageGeometryKey = "window/messageGeometry";

QString formatMessageViewerDate(qint64 epochSecs) {
    if (epochSecs <= 0) {
        return QString();
    }
    const QDateTime dt = QDateTime::fromSecsSinceEpoch(epochSecs).toLocalTime();
    if (!dt.isValid()) {
        return QString();
    }
    return dt.toString(QStringLiteral("MMM d, yyyy 'at' h:mm AP"));
}

QString formatMessageAddressList(const QJsonArray &arr) {
    QStringList parts;
    parts.reserve(arr.size());
    for (const QJsonValue &v : arr) {
        const QJsonObject obj = v.toObject();
        const QString name = obj.value(QStringLiteral("name")).toString().trimmed();
        const QString addr = obj.value(QStringLiteral("address")).toString().trimmed();
        if (!name.isEmpty() && !addr.isEmpty()) {
            parts.append(QStringLiteral("%1 <%2>").arg(name, addr));
        } else if (!addr.isEmpty()) {
            parts.append(addr);
        } else if (!name.isEmpty()) {
            parts.append(name);
        }
    }
    return parts.join(QStringLiteral(", "));
}

bool isRiskyFilename(const QString &filename) {
    const QString lower = filename.toLower();
    static const QStringList kRiskyExts = {
        QStringLiteral(".command"),
        QStringLiteral(".sh"),
        QStringLiteral(".app"),
        QStringLiteral(".dmg"),
        QStringLiteral(".pkg"),
        QStringLiteral(".exe"),
        QStringLiteral(".bat"),
        QStringLiteral(".scr"),
        QStringLiteral(".js"),
        QStringLiteral(".vbs"),
        QStringLiteral(".jar"),
    };
    for (const QString &ext : kRiskyExts) {
        if (lower.endsWith(ext)) {
            return true;
        }
    }
    return false;
}

} // namespace

MessageWindow::MessageWindow(CoreBridge *core,
                             qint64 messageId,
                             int customZoomPercent,
                             QWidget *parent,
                             qint64 accountId)
    : QMainWindow(parent)
    , m_core(core)
    , m_messageId(messageId)
    , m_accountId(accountId)
    , m_customZoomPercent(customZoomPercent) {
    setAttribute(Qt::WA_DeleteOnClose, true);
    setWindowTitle(tr("Message"));
    resize(820, 640);
    setMinimumSize(520, 380);

    QSettings qs;
    const QByteArray geom = qs.value(QLatin1String(kMessageGeometryKey)).toByteArray();
    if (!geom.isEmpty()) {
        restoreGeometry(geom);
    }

    // Cascade slightly when another MessageWindow is already visible
    bool hasVisibleSibling = false;
    for (QWidget *w : QApplication::topLevelWidgets()) {
        if (w != this && w->isVisible() && qobject_cast<MessageWindow *>(w)) {
            hasVisibleSibling = true;
            break;
        }
    }
    if (hasVisibleSibling) {
        move(x() + 24, y() + 24);
    }

    m_toolbar = new QToolBar(this);
    m_toolbar->setMovable(false);
    m_toolbar->setFloatable(false);
    m_toolbar->setToolButtonStyle(Qt::ToolButtonTextBesideIcon);
    m_toolbar->setIconSize(QSize(18, 18));

    m_replyAction = m_toolbar->addAction(tr("Reply"));
    m_replyAllAction = m_toolbar->addAction(tr("Reply All"));
    m_forwardAction = m_toolbar->addAction(tr("Forward"));
    m_archiveAction = m_toolbar->addAction(tr("Archive"));
    m_flagAction = m_toolbar->addAction(tr("Flag"));
    m_toolbar->addSeparator();
    m_saveAsAction = m_toolbar->addAction(tr("Save As\u2026"));
    m_saveAsAction->setShortcut(QKeySequence::Save);
    m_printAction = m_toolbar->addAction(tr("Print\u2026"));
    m_printAction->setShortcut(QKeySequence::Print);
    m_toolbar->addSeparator();
    m_deleteAction = m_toolbar->addAction(tr("Delete"));

    connect(m_replyAction, &QAction::triggered, this, [this]() { emitAction(QStringLiteral("reply")); });
    connect(m_replyAllAction, &QAction::triggered, this, [this]() { emitAction(QStringLiteral("reply_all")); });
    connect(m_forwardAction, &QAction::triggered, this, [this]() { emitAction(QStringLiteral("forward")); });
    connect(m_archiveAction, &QAction::triggered, this, [this]() {
        emitAction(QStringLiteral("archive"));
        close();
    });
    connect(m_flagAction, &QAction::triggered, this, [this]() {
        const QString act = m_isFlagged ? QStringLiteral("unflag") : QStringLiteral("flag");
        m_isFlagged = !m_isFlagged;
        if (m_flagAction) {
            m_flagAction->setText(m_isFlagged ? tr("Unflag") : tr("Flag"));
        }
        emitAction(act);
    });
    connect(m_saveAsAction, &QAction::triggered, this, [this]() {
        if (m_viewer && m_viewer->hasMessage()) {
            emit saveMessageRequested(m_messageId, m_viewer->currentSubject());
        }
    });
    connect(m_printAction, &QAction::triggered, this, [this]() {
        if (m_viewer) {
            m_viewer->printMessage();
        }
    });
    connect(m_deleteAction, &QAction::triggered, this, [this]() {
        emitAction(QStringLiteral("delete"));
        close();
    });

    addToolBar(Qt::TopToolBarArea, m_toolbar);

    m_viewer = new MessageViewer(m_core, this);
    m_viewer->setPaneActive(true);
    if (m_customZoomPercent > 0) {
        m_viewer->setZoomPercent(m_customZoomPercent);
    }
    setCentralWidget(m_viewer);

    connect(m_viewer, &MessageViewer::saveAttachmentRequested,
            this, [this](qint64 msgId, int idx, const QString &filename) {
                emit attachmentSaveRequested(msgId, idx, filename);
            });
    connect(m_viewer, &MessageViewer::loadRemoteImagesRequested,
            this, [this](qint64) {
                loadMessage(true);
            });
    connect(m_viewer, &MessageViewer::alwaysAllowSenderImagesRequested,
            this, [this](qint64 msgId) {
                if (!m_core || !m_core->isOpen() || msgId <= 0) {
                    return;
                }
                QJsonObject params;
                params.insert(QStringLiteral("message_id"), msgId);
                params.insert(QStringLiteral("allowed"), true);
                m_core->callAsync(
                    QStringLiteral("set_remote_content_for_sender"),
                    params,
                    this,
                    [this](const QJsonValue &, const QString &) {
                        loadMessage(true);
                    });
            });
    connect(&ThemeManager::instance(), &ThemeManager::appearanceChanged,
            this, &MessageWindow::applyTheme);

    applyTheme();

    new QShortcut(QKeySequence::Close, this, this, &QWidget::close, Qt::WidgetWithChildrenShortcut);

    if (m_core && m_core->isOpen() && m_messageId > 0) {
        loadMessage();
    }
}

void MessageWindow::showViewerMessage(const ViewerMessage &msg) {
    if (msg.id > 0) {
        m_messageId = msg.id;
    }
    setWindowTitle(msg.subject.isEmpty() ? tr("Message") : msg.subject);
    m_viewer->showMessage(msg);
}

void MessageWindow::applyTheme() {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);

    setStyleSheet(QStringLiteral(
        "QMainWindow { background: %1; color: %2; }"
        "QToolBar { background: %3; border: none; border-bottom: 1px solid %4; padding: 4px 8px; spacing: 6px; }"
        "QToolBar QToolButton { color: %2; padding: 4px 8px; border-radius: 5px; }"
        "QToolBar QToolButton:hover { background: %5; }"
    ).arg(c.contentBg.name(),
          c.text.name(),
          c.chromeBot.name(),
          c.border.name(),
          dark ? QStringLiteral("rgba(255,255,255,0.08)") : QStringLiteral("rgba(0,0,0,0.06)")));

    m_replyAction->setIcon(IconSet::toolbarIcon(ToolbarIconId::Reply, s.theme, s.iconStyle, dark, 18));
    m_replyAllAction->setIcon(IconSet::toolbarIcon(ToolbarIconId::ReplyAll, s.theme, s.iconStyle, dark, 18));
    m_forwardAction->setIcon(IconSet::toolbarIcon(ToolbarIconId::Forward, s.theme, s.iconStyle, dark, 18));
    m_archiveAction->setIcon(IconSet::toolbarIcon(ToolbarIconId::Archive, s.theme, s.iconStyle, dark, 18));
    m_flagAction->setIcon(IconSet::toolbarIcon(ToolbarIconId::Flag, s.theme, s.iconStyle, dark, 18));
    m_deleteAction->setIcon(IconSet::toolbarIcon(ToolbarIconId::Delete, s.theme, s.iconStyle, dark, 18));

    if (m_viewer) {
        m_viewer->applyTheme();
        if (m_customZoomPercent > 0) {
            m_viewer->setZoomPercent(m_customZoomPercent);
        }
    }
}

void MessageWindow::closeEvent(QCloseEvent *event) {
    QSettings qs;
    qs.setValue(QLatin1String(kMessageGeometryKey), saveGeometry());
    QMainWindow::closeEvent(event);
}

void MessageWindow::loadMessage(bool forceAllowRemote) {
    if (!m_core || !m_core->isOpen() || m_messageId <= 0) {
        return;
    }

    m_viewer->showEmpty(tr("Loading message..."));

    const bool acctAllowRemote = (m_accountId > 0) &&
        QSettings().value(QStringLiteral("accounts/allowRemoteImages_%1").arg(m_accountId), false).toBool();

    QJsonObject params;
    params.insert(QStringLiteral("message_id"), m_messageId);
    params.insert(QStringLiteral("allow_remote_once"), forceAllowRemote || acctAllowRemote);
    const qint64 msgId = m_messageId;

    m_core->callAsync(
        QStringLiteral("message_body"),
        params,
        this,
        [this, msgId](const QJsonValue &res, const QString &err) {
            if (!err.isEmpty()) {
                m_viewer->showEmpty(tr("Could not load message: %1").arg(err));
                return;
            }
            if (!res.isObject()) {
                return;
            }

            const QJsonObject obj = res.toObject();
            ViewerMessage vm;
            vm.id = msgId;
            vm.subject = obj.value(QStringLiteral("subject")).toString();
            const QJsonArray fromArr = obj.value(QStringLiteral("from")).toArray();
            vm.fromDisplay = formatMessageAddressList(fromArr);
            for (const QJsonValue &fv : fromArr) {
                if (fv.toObject().value(QStringLiteral("suspicious_name")).toBool(false)) {
                    vm.suspiciousFrom = true;
                    break;
                }
            }
            vm.toDisplay = formatMessageAddressList(obj.value(QStringLiteral("to")).toArray());
            const QJsonValue dateVal = obj.value(QStringLiteral("date"));
            if (dateVal.isDouble()) {
                vm.dateDisplay = formatMessageViewerDate(dateVal.toInteger());
            }
            vm.documentHtml = obj.value(QStringLiteral("document_html")).toString();

            const QJsonValue rcVal = obj.value(QStringLiteral("remote_content"));
            if (rcVal.isObject()) {
                vm.blockedRemoteImagesCount = rcVal.toObject().value(QStringLiteral("blocked")).toObject().value(QStringLiteral("count")).toInt(0);
            } else if (rcVal.isString()) {
                const QString rcs = rcVal.toString();
                vm.remoteAllowed = (rcs == QLatin1String("allowed_for_message") ||
                                    rcs == QLatin1String("allowed_for_sender"));
            }

            const QJsonArray atts = obj.value(QStringLiteral("attachments")).toArray();
            for (int i = 0; i < atts.size(); ++i) {
                const QJsonObject a = atts.at(i).toObject();
                AttachmentChipInfo info;
                info.index = a.value(QStringLiteral("index")).toInt(i);
                info.filename = a.value(QStringLiteral("filename")).toString();
                info.contentType = a.value(QStringLiteral("content_type")).toString();
                info.size = static_cast<quint64>(a.value(QStringLiteral("size")).toInteger());
                info.risky = a.value(QStringLiteral("is_risky")).toBool(false) ||
                             isRiskyFilename(info.filename);
                vm.attachments.push_back(info);
            }

            const QJsonObject flagsObj = obj.value(QStringLiteral("flags")).toObject();
            if (!flagsObj.isEmpty()) {
                m_isFlagged = flagsObj.value(QStringLiteral("flagged")).toBool(false);
                if (m_flagAction) {
                    m_flagAction->setText(m_isFlagged ? tr("Unflag") : tr("Flag"));
                }
            }

            setWindowTitle(vm.subject.isEmpty() ? tr("Message") : vm.subject);
            m_viewer->showMessage(vm);
        });
}

void MessageWindow::emitAction(const QString &action) {
    emit messageActionRequested(m_messageId, action);
}

} // namespace posthutch
