#include "MainWindow.h"

#include "ComposeDialog.h"
#include "MailboxDrawer.h"
#include "MailboxSidebar.h"
#include "MessageListView.h"
#include "MessageViewer.h"
#include "MessageWindow.h"
#include "PreferencesDialog.h"
#include "SyncActivityDialog.h"
#include "ToolbarCustomizeDialog.h"
#include "core/CoreBridge.h"
#include "platform/MacWindowChrome.h"
#include "theme/Appearance.h"
#include "theme/IconSet.h"
#include "theme/ClassicSplitter.h"
#include "theme/Palette.h"

#include <QAction>
#include <QActionGroup>
#include <QApplication>
#include <QCloseEvent>
#include <QComboBox>
#include <QDate>
#include <QDateTime>
#include <QDialog>
#include <QDir>
#include <QEvent>
#include <QFile>
#include <QFileDialog>
#include <QFileInfo>
#include <QFrame>
#include <QGuiApplication>
#include <QHBoxLayout>
#include <QInputDialog>
#include <QJsonArray>
#include <QJsonObject>
#include <QKeySequence>
#include <QLabel>
#include <QLineEdit>
#include <QLocale>
#include <QMenu>
#include <QMenuBar>
#include <QMessageBox>
#include <QPushButton>
#include <QMouseEvent>
#include <QPainter>
#include <QHideEvent>
#include <QMoveEvent>
#include <QPointer>
#include <QProgressBar>
#include <QResizeEvent>
#include <QSaveFile>
#include <QScreen>
#include <QSettings>
#include <QShortcut>
#include <QShowEvent>
#include <QStandardPaths>
#include <QTimer>
#include <QToolButton>
#include <QVBoxLayout>
#include <QWindow>

#include <memory>

namespace posthutch {

namespace {

constexpr const char *kZoomSettingsKey = "appearance/messageZoomPercent";

class ToolbarDividerWidget : public QWidget {
public:
    ToolbarDividerWidget(bool classic, bool ultra, QWidget *parent = nullptr)
        : QWidget(parent), m_classic(classic), m_ultra(ultra) {
        setAttribute(Qt::WA_TranslucentBackground, true);
        if (m_classic) {
            setFixedSize(2, 42);
        } else {
            setFixedSize(1, m_ultra ? 20 : 26);
        }
    }

protected:
    void paintEvent(QPaintEvent *) override {
        QPainter p(this);
        const auto &s = ThemeManager::instance().settings();
        const bool dark = ThemeManager::instance().isDark();
        if (m_classic) {
            const ColorTokens c = colorTokens(s.theme, dark);
            p.fillRect(0, 0, 1, height(), c.bevelLo.darker(115));
            p.fillRect(1, 0, 1, height(), c.bevelHi.lighter(110));
        } else {
            const QColor lineColor = dark ? QColor(255, 255, 255, 55) : QColor(0, 0, 0, 52);
            p.fillRect(0, 0, 1, height(), lineColor);
        }
    }

private:
    bool m_classic = false;
    bool m_ultra = false;
};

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

QString formatBytes(quint64 bytes) {
    if (bytes < 1024) {
        return QStringLiteral("%1 B").arg(bytes);
    }
    if (bytes < 1024 * 1024) {
        return QStringLiteral("%1 KB").arg(static_cast<double>(bytes) / 1024.0, 0, 'f', 1);
    }
    return QStringLiteral("%1 MB").arg(static_cast<double>(bytes) / (1024.0 * 1024.0), 0, 'f', 1);
}

QString formatElapsedSecs(qint64 secs) {
    const qint64 clamped = qMax<qint64>(0, secs);
    if (clamped < 60) {
        return QStringLiteral("%1s").arg(clamped);
    }
    const qint64 mins = clamped / 60;
    const qint64 rem = clamped % 60;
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

QString formatEtaSecs(qint64 secs) {
    const qint64 clamped = qMax<qint64>(1, secs);
    if (clamped < 60) {
        return QStringLiteral("~%1s").arg(clamped);
    }
    const qint64 mins = clamped / 60;
    const qint64 rem = clamped % 60;
    if (mins < 60) {
        return rem > 0
                   ? QStringLiteral("~%1m %2s").arg(mins).arg(rem)
                   : QStringLiteral("~%1m").arg(mins);
    }
    const qint64 hrs = mins / 60;
    const qint64 remMins = mins % 60;
    return remMins > 0
               ? QStringLiteral("~%1h %2m").arg(hrs).arg(remMins)
               : QStringLiteral("~%1h").arg(hrs);
}

QString formatListDate(qint64 epochSecs) {
    if (epochSecs <= 0) {
        return QString();
    }
    const QDateTime dt = QDateTime::fromSecsSinceEpoch(epochSecs).toLocalTime();
    if (!dt.isValid()) {
        return QString();
    }
    if (dt.date() == QDate::currentDate()) {
        return dt.toString(QStringLiteral("h:mm AP"));
    }
    return dt.toString(QStringLiteral("M/d/yy"));
}

QString formatViewerDate(qint64 epochSecs) {
    if (epochSecs <= 0) {
        return QString();
    }
    const QDateTime dt = QDateTime::fromSecsSinceEpoch(epochSecs).toLocalTime();
    if (!dt.isValid()) {
        return QString();
    }
    return dt.toString(QStringLiteral("MMM d, yyyy 'at' h:mm AP"));
}

QString formatAddressList(const QJsonArray &arr) {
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

bool isRiskyAttachmentFilename(const QString &filename) {
    QString trimmed = filename.trimmed();
    while (trimmed.endsWith(QLatin1Char('.')) || trimmed.endsWith(QLatin1Char(' '))) {
        trimmed.chop(1);
    }
    const QString lower = trimmed.toLower();
    static const QStringList kRiskyExts = {
        QStringLiteral(".command"), QStringLiteral(".sh"), QStringLiteral(".bash"), QStringLiteral(".zsh"),
        QStringLiteral(".app"), QStringLiteral(".dmg"), QStringLiteral(".pkg"), QStringLiteral(".mpkg"),
        QStringLiteral(".iso"), QStringLiteral(".img"), QStringLiteral(".scpt"), QStringLiteral(".applescript"),
        QStringLiteral(".workflow"), QStringLiteral(".terminal"), QStringLiteral(".mobileconfig"),
        QStringLiteral(".webloc"), QStringLiteral(".exe"), QStringLiteral(".msi"), QStringLiteral(".bat"),
        QStringLiteral(".cmd"), QStringLiteral(".com"), QStringLiteral(".scr"), QStringLiteral(".cpl"),
        QStringLiteral(".hta"), QStringLiteral(".chm"), QStringLiteral(".lnk"), QStringLiteral(".url"),
        QStringLiteral(".js"), QStringLiteral(".jse"), QStringLiteral(".mjs"), QStringLiteral(".vbs"),
        QStringLiteral(".vbe"), QStringLiteral(".wsf"), QStringLiteral(".ps1"), QStringLiteral(".psm1"),
        QStringLiteral(".php"), QStringLiteral(".phtml"), QStringLiteral(".py"), QStringLiteral(".rb"),
        QStringLiteral(".pl"), QStringLiteral(".jar"), QStringLiteral(".jnlp"), QStringLiteral(".docm"),
        QStringLiteral(".xlsm"), QStringLiteral(".pptm"), QStringLiteral(".one"), QStringLiteral(".svg"),
        QStringLiteral(".html"), QStringLiteral(".htm"), QStringLiteral(".xhtml"), QStringLiteral(".mhtml"),
    };
    for (const QString &ext : kRiskyExts) {
        if (lower.endsWith(ext)) {
            return true;
        }
    }
    return false;
}

QString formatFailureKind(const QJsonValue &failure) {
    if (failure.isString()) {
        return failure.toString();
    }
    if (failure.isObject()) {
        const QJsonObject obj = failure.toObject();
        const QStringList keys = obj.keys();
        if (!keys.isEmpty()) {
            return keys.first();
        }
    }
    return QStringLiteral("error");
}

MessageRow parseMessageSummary(const QJsonObject &obj, int rowNum) {
    MessageRow r;
    r.id = obj.value(QStringLiteral("id")).toInteger();
    r.number = rowNum;
    r.fromName = obj.value(QStringLiteral("from_name")).toString();
    r.fromAddress = obj.value(QStringLiteral("from_address")).toString();
    r.toDisplay = obj.value(QStringLiteral("to")).toString();
    r.subject = obj.value(QStringLiteral("subject")).toString();
    const QJsonValue dateVal = obj.value(QStringLiteral("date"));
    if (dateVal.isDouble()) {
        r.dateEpoch = dateVal.toInteger();
        r.dateDisplay = formatListDate(r.dateEpoch);
    }
    r.size = static_cast<quint64>(obj.value(QStringLiteral("size")).toInteger());
    const QJsonObject flags = obj.value(QStringLiteral("flags")).toObject();
    r.seen = flags.value(QStringLiteral("seen")).toBool(true);
    r.flagged = flags.value(QStringLiteral("flagged")).toBool(false);
    r.answered = flags.value(QStringLiteral("answered")).toBool(false);
    r.hasAttachments = obj.value(QStringLiteral("has_attachments")).toBool(false);
    return r;
}

void clearLayout(QLayout *layout) {
    if (!layout) return;
    while (QLayoutItem *item = layout->takeAt(0)) {
        if (QWidget *w = item->widget()) {
            w->hide();
            w->deleteLater();
        } else if (QLayout *child = item->layout()) {
            clearLayout(child);
        }
        delete item;
    }
}

} // namespace

MainWindow::MainWindow(CoreBridge *core, QWidget *parent)
    : QMainWindow(parent)
    , m_core(core) {
#if QT_VERSION >= QT_VERSION_CHECK(6, 9, 0)
    setAttribute(Qt::WA_ContentsMarginsRespectsSafeArea, false);
#endif
    setContentsMargins(0, 0, 0, 0);
    resize(1360, 760);
    setMinimumSize(960, 600);

    QSettings qs;
    m_customZoomPercent = qs.value(QLatin1String(kZoomSettingsKey), 0).toInt();

    m_syncTickTimer = new QTimer(this);
    m_syncTickTimer->setInterval(1000);
    connect(m_syncTickTimer, &QTimer::timeout, this, &MainWindow::updateSyncFooter);

    buildMenuBar();
    buildCentralUi();

    if (m_core) {
        connect(m_core, &CoreBridge::coreEventReceived, this, &MainWindow::onCoreEvent);
    }
    connect(&ThemeManager::instance(), &ThemeManager::appearanceChanged, this, &MainWindow::applyTheme);

    applyTheme();
    setActivePane(ActivePane::List);

    if (m_core && m_core->isOpen()) {
        refreshFromCore();
    } else {
        m_viewer->showEmpty(tr("Select a message to read."));
    }
}

void MainWindow::buildMenuBar() {
    auto *mb = menuBar();

    // File menu
    QMenu *fileMenu = mb->addMenu(tr("&File"));
    auto *actNew = fileMenu->addAction(tr("New Message..."), this, [this]() { openCompose(); });
    actNew->setShortcut(QKeySequence::New);
    auto *actGetMail = fileMenu->addAction(tr("Get Mail"), this, &MainWindow::triggerSync);
    actGetMail->setShortcut(QKeySequence(QStringLiteral("Ctrl+Shift+N")));
    fileMenu->addSeparator();
    auto *actSaveAs = fileMenu->addAction(tr("Save Message As\u2026"), this, &MainWindow::saveSelectedMessageAs);
    actSaveAs->setShortcut(QKeySequence::Save);
    auto *actPrint = fileMenu->addAction(tr("Print\u2026"), this, &MainWindow::printSelectedMessage);
    actPrint->setShortcut(QKeySequence::Print);
    fileMenu->addSeparator();
    auto *actAbout = fileMenu->addAction(tr("About Posthutch+"), this, []() { showMacAboutPanel(); });
    actAbout->setMenuRole(QAction::AboutRole);
    auto *actPrefs = fileMenu->addAction(tr("Settings..."), this, [this]() { openPreferences(0); });
    actPrefs->setShortcut(QKeySequence::Preferences);
    actPrefs->setMenuRole(QAction::PreferencesRole);
    fileMenu->addSeparator();
    auto *actCloseWin = fileMenu->addAction(tr("Close Window"), this, [this]() {
        if (QWidget *active = QApplication::activeWindow()) {
            active->close();
        } else {
            close();
        }
    });
    actCloseWin->setShortcut(QKeySequence::Close);

    // Edit menu
    QMenu *editMenu = mb->addMenu(tr("&Edit"));
    auto *actUndo = editMenu->addAction(tr("Undo"));
    actUndo->setShortcut(QKeySequence::Undo);
    actUndo->setEnabled(false);
    editMenu->addSeparator();
    auto *actFind = editMenu->addAction(tr("Find"), this, [this]() {
        if (m_searchEdit) {
            m_searchEdit->setFocus();
            m_searchEdit->selectAll();
        }
    });
    actFind->setShortcut(QKeySequence::Find);

    // View menu
    QMenu *viewMenu = mb->addMenu(tr("&View"));
    m_actToggleMailboxes = viewMenu->addAction(tr("Show Mailboxes Drawer"), this, [this]() {
        setDrawerOpen(!m_drawerOpen);
    });
    m_actToggleMailboxes->setCheckable(true);
    m_actToggleMailboxes->setChecked(m_drawerOpen);

    viewMenu->addSeparator();
    auto *themeGroup = new QActionGroup(this);
    m_actThemeClassic = viewMenu->addAction(tr("Classic App"), this, []() {
        ThemeManager::instance().setTheme(ThemeChoice::ClassicApp);
    });
    m_actThemeClassic->setCheckable(true);
    m_actThemeModern = viewMenu->addAction(tr("Modern Flat"), this, []() {
        ThemeManager::instance().setTheme(ThemeChoice::ModernFlat);
    });
    m_actThemeModern->setCheckable(true);
    m_actThemeUltra = viewMenu->addAction(tr("Ultra Modern"), this, []() {
        ThemeManager::instance().setTheme(ThemeChoice::UltraModern);
    });
    m_actThemeUltra->setCheckable(true);
    themeGroup->addAction(m_actThemeClassic);
    themeGroup->addAction(m_actThemeModern);
    themeGroup->addAction(m_actThemeUltra);

    viewMenu->addSeparator();
    auto *layoutGroup = new QActionGroup(this);
    m_actLayoutColumns = viewMenu->addAction(tr("Columns (Message List Left, Message Right)"), this, []() {
        ThemeManager::instance().setReadingPane(ReadingPane::Right);
    });
    m_actLayoutColumns->setCheckable(true);
    m_actLayoutHorizontal = viewMenu->addAction(tr("Horizontal (Message List Above Message)"), this, []() {
        ThemeManager::instance().setReadingPane(ReadingPane::Below);
    });
    m_actLayoutHorizontal->setCheckable(true);
    layoutGroup->addAction(m_actLayoutColumns);
    layoutGroup->addAction(m_actLayoutHorizontal);

    viewMenu->addSeparator();
    auto *actZoomIn = viewMenu->addAction(tr("Zoom In"), this, [this]() {
        if (auto *compose = qobject_cast<ComposeDialog *>(QApplication::activeWindow())) {
            compose->zoomInBody();
            return;
        }
        const int next = qMin(250, m_viewer->zoomPercent() + 10);
        m_customZoomPercent = next;
        m_viewer->setZoomPercent(next);
    });
    actZoomIn->setShortcut(QKeySequence::ZoomIn);
    auto *actZoomOut = viewMenu->addAction(tr("Zoom Out"), this, [this]() {
        if (auto *compose = qobject_cast<ComposeDialog *>(QApplication::activeWindow())) {
            compose->zoomOutBody();
            return;
        }
        const int next = qMax(50, m_viewer->zoomPercent() - 10);
        m_customZoomPercent = next;
        m_viewer->setZoomPercent(next);
    });
    actZoomOut->setShortcut(QKeySequence::ZoomOut);
    auto *actActualSize = viewMenu->addAction(tr("Actual Size"), this, [this]() {
        if (auto *compose = qobject_cast<ComposeDialog *>(QApplication::activeWindow())) {
            compose->resetZoomBody();
            return;
        }
        m_customZoomPercent = 100;
        m_viewer->setZoomPercent(100);
    });
    actActualSize->setShortcut(QKeySequence(QStringLiteral("Ctrl+0")));

    // Mailbox menu
    QMenu *mailboxMenu = mb->addMenu(tr("&Mailbox"));
    mailboxMenu->addAction(tr("Empty Trash\u2026"), this, [this]() { emptyFolderByRole(QStringLiteral("trash")); });
    mailboxMenu->addAction(tr("Empty Spam\u2026"), this, [this]() { emptyFolderByRole(QStringLiteral("junk")); });

    // Message menu
    QMenu *msgMenu = mb->addMenu(tr("&Message"));
    auto *actReply = msgMenu->addAction(tr("Reply"), this, [this]() { triggerMessageAction(QStringLiteral("reply")); });
    actReply->setShortcut(QKeySequence(QStringLiteral("R")));
    auto *actReplyAll = msgMenu->addAction(tr("Reply All"), this, [this]() { triggerMessageAction(QStringLiteral("reply_all")); });
    actReplyAll->setShortcut(QKeySequence(QStringLiteral("Shift+R")));
    auto *actForward = msgMenu->addAction(tr("Forward"), this, [this]() { triggerMessageAction(QStringLiteral("forward")); });
    actForward->setShortcut(QKeySequence(QStringLiteral("F")));
    msgMenu->addSeparator();
    auto *actFlag = msgMenu->addAction(tr("Flag / Unflag"), this, &MainWindow::toggleFlag);
    actFlag->setShortcut(QKeySequence(QStringLiteral("Ctrl+Shift+L")));
    auto *actArchive = msgMenu->addAction(tr("Archive"), this, [this]() { triggerMessageAction(QStringLiteral("archive")); });
    actArchive->setShortcut(QKeySequence(QStringLiteral("A")));
    msgMenu->addAction(tr("Mark as Not Spam"), this, [this]() { triggerMessageAction(QStringLiteral("not_spam")); });
    msgMenu->addSeparator();
    msgMenu->addAction(tr("Save Message As\u2026"), this, &MainWindow::saveSelectedMessageAs);
    msgMenu->addAction(tr("Print\u2026"), this, &MainWindow::printSelectedMessage);
    msgMenu->addSeparator();
    auto *actDelete = msgMenu->addAction(tr("Delete"), this, [this]() { triggerMessageAction(QStringLiteral("delete")); });
    actDelete->setShortcut(QKeySequence(QStringLiteral("D")));

    // Window menu
    m_windowMenu = mb->addMenu(tr("&Window"));
    connect(m_windowMenu, &QMenu::aboutToShow, this, &MainWindow::rebuildWindowMenu);
    rebuildWindowMenu();
}

void MainWindow::rebuildWindowMenu() {
    if (!m_windowMenu) {
        return;
    }
    m_windowMenu->clear();
    m_windowMenu->addAction(tr("Main Window"), this, [this]() {
        if (isMinimized()) {
            showNormal();
        } else if (!isVisible()) {
            show();
        }
        raise();
        activateWindow();
    });
    m_windowMenu->addAction(tr("Sync Activity\u2026"), this, &MainWindow::openSyncActivityDialog);
    m_windowMenu->addSeparator();

    QWidget *active = QApplication::activeWindow();
    const QWidgetList topLevel = QApplication::topLevelWidgets();
    for (QWidget *w : topLevel) {
        if (!w || !w->isVisible()) {
            continue;
        }
        if (qobject_cast<MailboxDrawer *>(w)) {
            continue;
        }
        const Qt::WindowType type = w->windowType();
        if (type == Qt::ToolTip || type == Qt::Popup) {
            continue;
        }
        if (!qobject_cast<QMainWindow *>(w) && !qobject_cast<QDialog *>(w)) {
            continue;
        }
        const QString title = w->windowTitle().isEmpty() ? tr("Untitled Window") : w->windowTitle();
        QAction *act = m_windowMenu->addAction(title);
        act->setCheckable(true);
        act->setChecked(w == active);
        QPointer<QWidget> target(w);
        connect(act, &QAction::triggered, this, [target]() {
            if (target) {
                if (target->isMinimized()) {
                    target->showNormal();
                }
                target->raise();
                target->activateWindow();
            }
        });
    }
}

void MainWindow::showEvent(QShowEvent *event) {
    QMainWindow::showEvent(event);
    configureMacWindowChrome(this, true);
    setMacWindowSharpCorners(this, ThemeManager::instance().settings().theme == ThemeChoice::ClassicApp);
    if (!m_macChromeConfigured) {
        if (!m_sampleMode) {
            QSettings qs;
            const QRect savedRect = qs.value(QLatin1String("window/mainRect")).toRect();
            if (savedRect.isValid() && savedRect.width() >= minimumWidth() && savedRect.height() >= minimumHeight()) {
                QScreen *scr = QGuiApplication::screenAt(savedRect.center());
                if (!scr) scr = screen() ? screen() : QGuiApplication::primaryScreen();
                QRect r = savedRect;
                if (scr) {
                    const QRect avail = scr->availableGeometry();
                    r.setWidth(qMin(r.width(), avail.width()));
                    r.setHeight(qMin(r.height(), avail.height()));
                    if (r.top() <= avail.top() + 4) {
                        r.moveTop(avail.top());
                    } else if (r.bottom() > avail.bottom()) {
                        r.moveBottom(avail.bottom());
                    }
                    if (r.left() < avail.left()) {
                        r.moveLeft(avail.left());
                    } else if (r.right() > avail.right()) {
                        r.moveRight(avail.right());
                    }
                }
                setGeometry(r);
            }
        }
        m_macChromeConfigured = true;
    }
    repositionDrawer();
}

void MainWindow::hideEvent(QHideEvent *event) {
    QMainWindow::hideEvent(event);
    if (m_drawer && m_drawer->isVisible()) {
        detachMacChildWindow(this, m_drawer);
        m_drawer->hide();
    }
}

void MainWindow::closeEvent(QCloseEvent *event) {
    if (!m_sampleMode && m_macChromeConfigured) {
        QSettings().setValue(QLatin1String("window/mainRect"), normalGeometry());
    }
#ifdef Q_OS_MACOS
    if (!QApplication::closingDown()) {
        if (m_drawer && m_drawer->isVisible()) {
            detachMacChildWindow(this, m_drawer);
            m_drawer->hide();
        }
        hide();
        event->ignore();
        return;
    }
#endif
    QMainWindow::closeEvent(event);
}

void MainWindow::moveEvent(QMoveEvent *event) {
    QMainWindow::moveEvent(event);
    repositionDrawer();
    if (!m_sampleMode && m_macChromeConfigured && isVisible() && !isMaximized() && !isFullScreen()) {
        QSettings().setValue(QLatin1String("window/mainRect"), geometry());
    }
}

void MainWindow::resizeEvent(QResizeEvent *event) {
    QMainWindow::resizeEvent(event);
    repositionDrawer();
    if (!m_sampleMode && m_macChromeConfigured && isVisible() && !isMaximized() && !isFullScreen()) {
        QSettings().setValue(QLatin1String("window/mainRect"), geometry());
    }
}

void MainWindow::changeEvent(QEvent *event) {
    QMainWindow::changeEvent(event);
    if (event->type() == QEvent::WinIdChange) {
        configureMacWindowChrome(this, true);
    setMacWindowSharpCorners(this, ThemeManager::instance().settings().theme == ThemeChoice::ClassicApp);
        QTimer::singleShot(0, this, [this]() {
            configureMacWindowChrome(this, true);
    setMacWindowSharpCorners(this, ThemeManager::instance().settings().theme == ThemeChoice::ClassicApp);
            repositionDrawer();
        });
    } else if (event->type() == QEvent::WindowStateChange) {
        if (ThemeManager::instance().settings().theme == ThemeChoice::ClassicApp &&
            m_drawerOpen && isMaximized()) {
            QTimer::singleShot(0, this, [this]() { fitClassicMaximizedWithDrawer(); });
        }
    }
}

bool MainWindow::eventFilter(QObject *watched, QEvent *event) {
    if (event->type() == QEvent::MouseButtonDblClick) {
        if (watched == m_syncProgress || watched == m_footerSyncLabel) {
            openSyncActivityDialog();
            return true;
        }
    }
    if (event->type() == QEvent::MouseButtonPress) {
        if (watched == m_chromeBar || watched == m_titleBar || watched == m_titleLabel ||
            watched == m_toolbarBar || watched == m_ultraSidebarTop ||
            watched == m_ultraTitleCluster || watched == m_ultraTitleLabel ||
            watched == m_ultraSubLabel) {
            auto *me = static_cast<QMouseEvent *>(event);
            if (me->button() == Qt::LeftButton) {
#ifdef Q_OS_MACOS
                performMacWindowDrag(this);
                return true;
#else
                if (windowHandle()) {
                    windowHandle()->startSystemMove();
                    return true;
                }
#endif
            }
        }
    }
    return QMainWindow::eventFilter(watched, event);
}

namespace {

class MainWindowFrameWidget : public QWidget {
public:
    explicit MainWindowFrameWidget(QWidget *parent = nullptr) : QWidget(parent) {}

protected:
    void paintEvent(QPaintEvent *) override {
        const auto &s = ThemeManager::instance().settings();
        const bool dark = ThemeManager::instance().isDark();
        const bool classic = (s.theme == ThemeChoice::ClassicApp);

        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing, false);

        QColor rimFill;
        QColor outerLine;
        QColor innerLine;
        if (classic) {
            rimFill   = dark ? QColor(0x2b, 0x30, 0x3a) : QColor(0xd0, 0xd6, 0xe0);
            outerLine = dark ? QColor(0x11, 0x13, 0x18) : QColor(0x68, 0x72, 0x83);
            innerLine = dark ? QColor(0x42, 0x49, 0x57) : QColor(0x9e, 0xa7, 0xb7);
        } else if (s.theme == ThemeChoice::ModernFlat) {
            rimFill   = dark ? QColor(0x27, 0x2b, 0x34) : QColor(0xd6, 0xdc, 0xe5);
            outerLine = dark ? QColor(0x15, 0x18, 0x1e) : QColor(0x8e, 0x98, 0xa8);
            innerLine = dark ? QColor(0x3c, 0x42, 0x4e) : QColor(0xb4, 0xbd, 0xcb);
        } else {
            rimFill   = dark ? QColor(0x23, 0x28, 0x33) : QColor(0xe1, 0xe7, 0xf2);
            outerLine = dark ? QColor(0x15, 0x19, 0x22) : QColor(0x95, 0xa5, 0xbf);
            innerLine = dark ? QColor(0x38, 0x41, 0x52) : QColor(0xbc, 0xc9, 0xde);
        }

        const QRect r = rect();
        p.fillRect(r, rimFill);

        // 1 px crisp outer hairline
        p.setPen(QPen(outerLine, 1));
        p.setBrush(Qt::NoBrush);
        p.drawRect(r.adjusted(0, 0, -1, -1));

        // 1 px crisp inner keyline framing the content
        const int inset = classic ? 3 : 2;
        p.setPen(QPen(innerLine, 1));
        p.drawRect(r.adjusted(inset, inset, -inset - 1, -inset - 1));
    }
};

QWidget *buildClassicTrafficLights(QWidget *parent, QMainWindow *win) {
    auto *wrap = new QWidget(parent);
    wrap->setFixedWidth(68);
    auto *hl = new QHBoxLayout(wrap);
    hl->setContentsMargins(10, 0, 4, 0);
    hl->setSpacing(7);

    auto makeDot = [wrap](const QString &fill, const QString &border, const QString &hoverFill, const QString &tip) {
        auto *btn = new QToolButton(wrap);
        btn->setFixedSize(12, 12);
        btn->setToolTip(tip);
        btn->setCursor(Qt::ArrowCursor);
        btn->setFocusPolicy(Qt::NoFocus);
        btn->setStyleSheet(QStringLiteral(
            "QToolButton { background: %1; border: 1px solid %2; border-radius: 6px; padding: 0; }"
            "QToolButton:hover { background: %3; }"
        ).arg(fill, border, hoverFill));
        return btn;
    };

    auto *closeBtn = makeDot(QStringLiteral("#ff5f57"), QStringLiteral("#d9413a"), QStringLiteral("#e54840"), QObject::tr("Close"));
    auto *minBtn   = makeDot(QStringLiteral("#febc2e"), QStringLiteral("#d69817"), QStringLiteral("#e5a820"), QObject::tr("Minimize"));
    auto *zoomBtn  = makeDot(QStringLiteral("#28c840"), QStringLiteral("#1ca330"), QStringLiteral("#1fb335"), QObject::tr("Zoom"));

    QObject::connect(closeBtn, &QToolButton::clicked, win, &QWidget::close);
    QObject::connect(minBtn, &QToolButton::clicked, win, &QWidget::showMinimized);
    QObject::connect(zoomBtn, &QToolButton::clicked, win, [win]() {
        if (win->isMaximized()) {
            win->showNormal();
        } else {
            win->showMaximized();
        }
    });

    hl->addWidget(closeBtn);
    hl->addWidget(minBtn);
    hl->addWidget(zoomBtn);
    hl->addStretch(1);
    return wrap;
}

} // namespace

void MainWindow::buildCentralUi() {
    m_rootWidget = new MainWindowFrameWidget(this);
    m_rootWidget->setObjectName(QStringLiteral("MainWindowRoot"));
    m_rootWidget->setContentsMargins(0, 0, 0, 0);
    m_rootLayout = new QVBoxLayout(m_rootWidget);
    m_rootLayout->setContentsMargins(4, 4, 4, 4);
    m_rootLayout->setSpacing(0);
    setCentralWidget(m_rootWidget);

    // Continuous top chrome container (Classic App & Modern Flat)
    m_chromeBar = new QFrame(m_rootWidget);
    m_chromeBar->setObjectName(QStringLiteral("chromeBar"));
    m_chromeBar->setContentsMargins(0, 0, 0, 0);
    m_chromeLayout = new QVBoxLayout(m_chromeBar);
    m_chromeLayout->setContentsMargins(0, 0, 0, 0);
    m_chromeLayout->setSpacing(0);

    m_titleBar = new QFrame(m_chromeBar);
    m_titleBar->setObjectName(QStringLiteral("titleBar"));
    m_titleBar->setContentsMargins(0, 0, 0, 0);
    auto *titleLayout = new QHBoxLayout(m_titleBar);
    titleLayout->setContentsMargins(0, 0, 0, 0);
    titleLayout->setSpacing(0);
    m_classicTrafficLights = buildClassicTrafficLights(m_titleBar, this);
    m_classicTitleRightSpacer = new QWidget(m_titleBar);
    m_classicTitleRightSpacer->setFixedWidth(68);
    m_titleLabel = new QLabel(QStringLiteral("Posthutch+"), m_titleBar);
    m_titleLabel->setAlignment(Qt::AlignCenter);
    titleLayout->addWidget(m_classicTrafficLights, 0, Qt::AlignVCenter);
    titleLayout->addWidget(m_titleLabel, 1);
    titleLayout->addWidget(m_classicTitleRightSpacer, 0, Qt::AlignVCenter);
    m_chromeLayout->addWidget(m_titleBar);

    // Top custom themed toolbar (lives in m_chromeLayout for Classic/Modern,
    // or at the top of m_rightColumnLayout for Ultra Modern)
    m_toolbarBar = new QFrame(m_chromeBar);
    m_toolbarBar->setObjectName(QStringLiteral("toolbarBar"));
    m_toolbarBar->setContextMenuPolicy(Qt::CustomContextMenu);
    connect(m_toolbarBar, &QWidget::customContextMenuRequested,
            this, &MainWindow::showMainToolbarContextMenu);
    m_toolbarLayout = new QHBoxLayout(m_toolbarBar);
    m_toolbarLayout->setContentsMargins(10, 0, 10, 0);
    m_toolbarLayout->setSpacing(4);
    m_chromeLayout->addWidget(m_toolbarBar);

    m_rootLayout->addWidget(m_chromeBar);

    // Main body row (holds Classic Drawer + main splitter)
    m_bodyRow = new QWidget(m_rootWidget);
    m_bodyRowLayout = new QHBoxLayout(m_bodyRow);
    m_bodyRowLayout->setContentsMargins(0, 0, 0, 0);
    m_bodyRowLayout->setSpacing(0);

    // Sidebar container for Modern Flat & Ultra Modern
    m_sidebarContainer = new QWidget(m_bodyRow);
    m_sidebarContainer->setObjectName(QStringLiteral("SidebarContainer"));
    m_sidebarContainer->setAttribute(Qt::WA_StyledBackground, true);
    m_sidebarContainerLayout = new QVBoxLayout(m_sidebarContainer);
    m_sidebarContainerLayout->setContentsMargins(0, 0, 0, 0);
    m_sidebarContainerLayout->setSpacing(0);

    m_ultraSidebarTop = new QFrame(m_sidebarContainer);
    m_ultraSidebarTop->setObjectName(QStringLiteral("ultraSidebarTop"));
    m_ultraSidebarTop->setFixedHeight(52);
    m_sidebarContainerLayout->addWidget(m_ultraSidebarTop);

    m_sidebar = new MailboxSidebar(false, m_sidebarContainer);
    m_sidebarContainerLayout->addWidget(m_sidebar, 1);

    // Right column holds toolbar (Ultra Modern) + content splitter
    m_rightColumn = new QWidget(m_bodyRow);
    m_rightColumnLayout = new QVBoxLayout(m_rightColumn);
    m_rightColumnLayout->setContentsMargins(0, 0, 0, 0);
    m_rightColumnLayout->setSpacing(0);

    // Content panes
    m_messageList = new MessageListView(m_rightColumn);
    m_viewer = new MessageViewer(m_core, m_rightColumn);

    m_contentSplitter = new ClassicSplitter(Qt::Horizontal, m_rightColumn);
    m_contentSplitter->addWidget(m_messageList);
    m_contentSplitter->addWidget(m_viewer);
    m_contentSplitter->setStretchFactor(0, 2);
    m_contentSplitter->setStretchFactor(1, 3);
    m_contentSplitter->setChildrenCollapsible(false);
    m_rightColumnLayout->addWidget(m_contentSplitter, 1);

    // Allow macOS Delete (Backspace) and Forward Delete to delete selected
    // messages whenever focus is in the message list or reading pane (never
    // interfering with the search box or dialogs).
    for (Qt::Key k : {Qt::Key_Backspace, Qt::Key_Delete}) {
        auto *delShortcut = new QShortcut(QKeySequence(k), m_contentSplitter);
        delShortcut->setContext(Qt::WidgetWithChildrenShortcut);
        connect(delShortcut, &QShortcut::activated, this, [this]() {
            if (m_messageList && m_messageList->selectedCount() > 0) {
                triggerMessageAction(QStringLiteral("delete"));
            }
        });
    }

    m_mainSplitter = new ClassicSplitter(Qt::Horizontal, m_bodyRow);
    m_mainSplitter->addWidget(m_sidebarContainer);
    m_mainSplitter->addWidget(m_rightColumn);
    m_mainSplitter->setStretchFactor(0, 0);
    m_mainSplitter->setStretchFactor(1, 1);
    m_mainSplitter->setChildrenCollapsible(false);
    m_mainSplitter->setSizes({224, 1136});

    // Classic App external flyout drawer (Qt::Tool window attached on macOS)
    m_drawer = new MailboxDrawer(this);

    m_bodyRowLayout->addWidget(m_mainSplitter, 1);
    m_rootLayout->addWidget(m_bodyRow, 1);

    // Allow dragging the window from empty chrome areas
    m_chromeBar->installEventFilter(this);
    m_titleBar->installEventFilter(this);
    m_titleLabel->installEventFilter(this);
    m_toolbarBar->installEventFilter(this);
    m_ultraSidebarTop->installEventFilter(this);

    // Footer status bar
    m_footerBar = new QFrame(m_rootWidget);
    auto *footerLayout = new QHBoxLayout(m_footerBar);
    footerLayout->setContentsMargins(0, 0, 0, 0);
    footerLayout->setSpacing(0);

    m_footerSidebarStrip = new QFrame(m_footerBar);
    m_footerSidebarStrip->setFixedWidth(224);
    auto *sbStripLayout = new QHBoxLayout(m_footerSidebarStrip);
    sbStripLayout->setContentsMargins(8, 0, 8, 0);
    sbStripLayout->setSpacing(4);
    auto *addBtn = new QToolButton(m_footerSidebarStrip);
    addBtn->setText(QStringLiteral("+"));
    addBtn->setAutoRaise(true);
    auto *delBtn = new QToolButton(m_footerSidebarStrip);
    delBtn->setText(QStringLiteral("\u2212"));
    delBtn->setAutoRaise(true);
    auto *gearBtn = new QToolButton(m_footerSidebarStrip);
    gearBtn->setText(QStringLiteral("\u2699 \u25be"));
    gearBtn->setAutoRaise(true);
    sbStripLayout->addWidget(addBtn);
    sbStripLayout->addWidget(delBtn);
    sbStripLayout->addWidget(gearBtn);
    sbStripLayout->addStretch();
    footerLayout->addWidget(m_footerSidebarStrip);

    auto *footerMain = new QWidget(m_footerBar);
    auto *footerMainLayout = new QHBoxLayout(footerMain);
    footerMainLayout->setContentsMargins(12, 0, 12, 0);
    footerMainLayout->setSpacing(6);
    m_syncProgress = new QProgressBar(footerMain);
    m_syncProgress->setRange(0, 0);
    m_syncProgress->setTextVisible(false);
    m_syncProgress->setFixedSize(72, 14);
    m_syncProgress->setToolTip(tr("Double-click to view sync progress & ETA"));
    m_syncProgress->setCursor(Qt::PointingHandCursor);
    m_syncProgress->installEventFilter(this);
    m_syncProgress->hide();
    m_footerSyncLabel = new QLabel(m_syncStatus, footerMain);
    m_footerSyncLabel->setToolTip(tr("Double-click to view sync progress & ETA"));
    m_footerSyncLabel->setCursor(Qt::PointingHandCursor);
    m_footerSyncLabel->installEventFilter(this);
    m_footerCenterLabel = new QLabel(footerMain);
    m_footerHintLabel = new QLabel(tr("d Delete \u00b7 r Reply \u00b7 c Compose \u00b7 ? Help"), footerMain);
    footerMainLayout->addWidget(m_syncProgress);
    footerMainLayout->addWidget(m_footerSyncLabel);
    footerMainLayout->addStretch();
    footerMainLayout->addWidget(m_footerCenterLabel);
    footerMainLayout->addStretch();
    footerMainLayout->addWidget(m_footerHintLabel);
    footerLayout->addWidget(footerMain, 1);

    m_rootLayout->addWidget(m_footerBar);

    // Wire signals
    connect(addBtn, &QToolButton::clicked, this, &MainWindow::addFolder);
    connect(delBtn, &QToolButton::clicked, this, &MainWindow::deleteFolder);
    connect(gearBtn, &QToolButton::clicked, this, [this]() { openPreferences(0); });

    auto connectSidebar = [this](MailboxSidebar *sb) {
        connect(sb, &MailboxSidebar::mailboxSelected, this, &MainWindow::onMailboxSelected);
        connect(sb, &MailboxSidebar::paneFocused, this, [this]() { setActivePane(ActivePane::Sidebar); });
        connect(sb, &MailboxSidebar::addFolderRequested, this, &MainWindow::addFolder);
        connect(sb, &MailboxSidebar::deleteFolderRequested, this, &MainWindow::deleteFolder);
        connect(sb, &MailboxSidebar::emptyMailboxRequested, this, &MainWindow::emptyMailbox);
        connect(sb, &MailboxSidebar::renameAccountRequested, this, &MainWindow::renameAccount);
        connect(sb, &MailboxSidebar::syncAccountRequested, this, &MainWindow::syncAccount);
    };
    connectSidebar(m_sidebar);
    connectSidebar(m_drawer->sidebar());
    connect(m_drawer, &MailboxDrawer::addFolderRequested, this, &MainWindow::addFolder);
    connect(m_drawer, &MailboxDrawer::deleteFolderRequested, this, &MainWindow::deleteFolder);
    connect(m_drawer, &MailboxDrawer::drawerWidthChanged, this, [this](int w) {
        const int clamped = qBound(160, w, 440);
        auto &s = const_cast<AppearanceSettings &>(ThemeManager::instance().settings());
        s.drawerWidth = clamped;
        s.save();
        repositionDrawer();
    });

    connect(m_messageList, &MessageListView::messageSelected, this, &MainWindow::onMessageSelected);
    connect(m_messageList, &MessageListView::messageDoubleClicked, this, &MainWindow::openMessageInNewWindow);
    connect(m_messageList, &MessageListView::flagToggleRequested, this, [this](qint64 msgId) {
        if (!m_core || !m_core->isOpen() || msgId <= 0) return;
        const bool currentlyFlagged = m_flaggedByMessageId.value(msgId, false);
        QJsonArray arr;
        arr.append(msgId);
        QJsonObject params;
        params.insert(QStringLiteral("action"), currentlyFlagged ? QStringLiteral("unflag") : QStringLiteral("flag"));
        params.insert(QStringLiteral("message_ids"), arr);
        params.insert(QStringLiteral("destination_mailbox_id"), QJsonValue::Null);
        params.insert(QStringLiteral("user_confirmed"), true);
        m_core->callAsync(
            QStringLiteral("perform_action"),
            params,
            this,
            [this, msgId, currentlyFlagged](const QJsonValue &, const QString &err) {
                if (!err.isEmpty()) {
                    QMessageBox::warning(this, tr("Action Failed"), err);
                    return;
                }
                m_flaggedByMessageId.insert(msgId, !currentlyFlagged);
                onMailboxSelected(m_currentAccountId, m_currentMailboxId, m_currentMailboxName, m_currentMailboxUnread);
            });
    });
    connect(m_messageList, &MessageListView::selectionChanged, this, &MainWindow::onSelectionChanged);
    connect(m_messageList, &MessageListView::keyCommandTriggered, this, &MainWindow::onKeyCommand);
    connect(m_messageList, &MessageListView::paneFocused, this, [this]() { setActivePane(ActivePane::List); });

    connect(m_viewer, &MessageViewer::saveAttachmentRequested, this, &MainWindow::onSaveAttachment);
    connect(m_viewer, &MessageViewer::loadRemoteImagesRequested, this, [this](qint64 msgId) {
        loadMessageBody(msgId, true);
    });
    connect(m_viewer, &MessageViewer::alwaysAllowSenderImagesRequested, this, [this](qint64 msgId) {
        if (!m_core || !m_core->isOpen() || msgId <= 0) return;
        QJsonObject params;
        params.insert(QStringLiteral("message_id"), msgId);
        params.insert(QStringLiteral("allowed"), true);
        m_core->callAsync(
            QStringLiteral("set_remote_content_for_sender"),
            params,
            this,
            [this, msgId](const QJsonValue &, const QString &) {
                loadMessageBody(msgId, true);
            });
    });
    connect(m_viewer, &MessageViewer::paneFocused, this, [this]() { setActivePane(ActivePane::Viewer); });
}

QToolButton *MainWindow::makeClassicButton(const QString &text, int iconId, bool wide, bool checked) {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);

    auto *btn = new QToolButton(m_toolbarBar);
    btn->setText(text);
    btn->setIcon(IconSet::toolbarIcon(static_cast<ToolbarIconId>(iconId), s.theme, s.iconStyle, dark, 24));
    btn->setIconSize(QSize(24, 24));
    btn->setToolButtonStyle(Qt::ToolButtonTextUnderIcon);
    btn->setFixedSize(wide ? 60 : 54, 48);
    btn->setFocusPolicy(Qt::NoFocus);
    btn->setCheckable(checked);
    btn->setChecked(checked);

    QString style;
    if (checked) {
        style = QStringLiteral(
            "QToolButton { background: %1; border-top: 1px solid %2; border-left: 1px solid %2;"
            "border-right: 1px solid %3; border-bottom: 1px solid %3; border-radius: 0px;"
            "font-size: 10px; font-weight: 600; color: %4; padding: 2px; }")
            .arg(dark ? QStringLiteral("rgba(0,0,0,0.28)") : QStringLiteral("rgba(0,0,0,0.08)"))
            .arg(qssColor(c.bevelLo))
            .arg(qssColor(c.bevelHi))
            .arg(qssColor(c.text));
    } else {
        style = QStringLiteral(
            "QToolButton { background: transparent; border: 1px solid transparent; border-radius: 0px;"
            "font-size: 10px; font-weight: 500; color: %1; padding: 2px; }"
            "QToolButton:hover { background: %2; }"
            "QToolButton:pressed { background: %3; border-top: 1px solid %4; border-left: 1px solid %4;"
            "border-right: 1px solid %5; border-bottom: 1px solid %5; }")
            .arg(qssColor(c.text))
            .arg(dark ? QStringLiteral("rgba(255,255,255,0.08)") : QStringLiteral("rgba(255,255,255,0.35)"))
            .arg(qssColor(c.facePressed))
            .arg(qssColor(c.bevelLo))
            .arg(qssColor(c.bevelHi));
    }
    btn->setStyleSheet(style);
    return btn;
}

QToolButton *MainWindow::makeModernButton(const QString &text, int iconId) {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);

    auto *btn = new QToolButton(m_toolbarBar);
    btn->setText(text);
    btn->setIcon(IconSet::toolbarIcon(static_cast<ToolbarIconId>(iconId), s.theme, s.iconStyle, dark, 24));
    btn->setIconSize(QSize(24, 24));
    btn->setToolButtonStyle(Qt::ToolButtonTextUnderIcon);
    btn->setMinimumSize(54, 48);
    btn->setFixedHeight(48);
    btn->setFocusPolicy(Qt::NoFocus);
    btn->setStyleSheet(
        QStringLiteral(
            "QToolButton { background: transparent; border: 1px solid transparent; border-radius: 6px;"
            "font-size: 10px; font-weight: 500; color: %1; padding: 3px 6px 2px; }"
            "QToolButton:hover { background: %2; border-color: %3; }"
            "QToolButton:pressed { background: %4; }")
            .arg(qssColor(c.text))
            .arg(dark ? QStringLiteral("rgba(255,255,255,0.08)") : QStringLiteral("rgba(255,255,255,0.45)"))
            .arg(qssColor(c.hairline))
            .arg(dark ? QStringLiteral("rgba(0,0,0,0.22)") : QStringLiteral("rgba(0,0,0,0.08)")));
    return btn;
}

QToolButton *MainWindow::makeUltraIconButton(const QString &tooltip, int iconId, bool primary) {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);

    auto *btn = new QToolButton(m_toolbarBar);
    btn->setToolTip(tooltip);
    btn->setIcon(IconSet::toolbarIcon(static_cast<ToolbarIconId>(iconId), ThemeChoice::UltraModern, s.iconStyle, dark, 16));
    btn->setIconSize(QSize(16, 16));
    btn->setFixedSize(28, 28);
    btn->setFocusPolicy(Qt::NoFocus);
    btn->setStyleSheet(
        QStringLiteral(
            "QToolButton { background: %1; border: none; border-radius: 14px; }"
            "QToolButton:hover { background: %2; }"
            "QToolButton:pressed { background: %3; }")
            .arg(primary ? qssColor(c.accentSoft) : QStringLiteral("transparent"))
            .arg(qssColor(c.inactiveSel))
            .arg(qssColor(c.facePressed)));
    return btn;
}

QWidget *MainWindow::makeToolbarSeparator(bool classic) {
    const auto &s = ThemeManager::instance().settings();
    const bool ultra = (s.theme == ThemeChoice::UltraModern);
    return new ToolbarDividerWidget(classic, ultra, m_toolbarBar);
}

void MainWindow::updateChromePlacement() {
    const bool isUltra = ThemeManager::instance().settings().theme == ThemeChoice::UltraModern;

    if (isUltra) {
        m_chromeLayout->removeWidget(m_toolbarBar);
        m_chromeBar->hide();
        m_toolbarBar->setParent(m_rightColumn);
        m_rightColumnLayout->insertWidget(0, m_toolbarBar);
        m_toolbarBar->show();
    } else {
        m_rightColumnLayout->removeWidget(m_toolbarBar);
        m_toolbarBar->setParent(m_chromeBar);
        m_chromeLayout->addWidget(m_toolbarBar);
        m_chromeBar->show();
        m_toolbarBar->show();
    }
}

void MainWindow::rebuildTitleBar() {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);

    if (s.theme == ThemeChoice::ClassicApp) {
        m_chromeBar->setStyleSheet(
            QStringLiteral("QFrame#chromeBar { background: %1; border-bottom: 1px solid %2; }")
                .arg(qssColor(c.chromeSolid))
                .arg(qssColor(c.bevelDeep)));
        m_titleBar->setFixedHeight(28);
        m_titleBar->setStyleSheet(
            QStringLiteral("QFrame#titleBar { background: qlineargradient(x1:0,y1:0,x2:0,y2:1, stop:0 %1, stop:1 %2);"
                           "border-bottom: 1px solid %3; }")
                .arg(qssColor(c.chromeTop))
                .arg(qssColor(c.chromeMid))
                .arg(qssColor(c.bevelLo)));
        m_titleLabel->setStyleSheet(
            QStringLiteral("font-size: 12.5px; font-weight: 600; color: %1; background: transparent; border: none;")
                .arg(qssColor(c.text)));
    } else if (s.theme == ThemeChoice::ModernFlat) {
        m_chromeBar->setStyleSheet(
            QStringLiteral("QFrame#chromeBar { background: qlineargradient(x1:0,y1:0,x2:0,y2:1, stop:0 %1, stop:0.36 %2, stop:1 %3);"
                           "border-bottom: 1px solid %4; }")
                .arg(qssColor(c.chromeTop))
                .arg(qssColor(c.chromeMid))
                .arg(qssColor(c.chromeBot))
                .arg(qssColor(c.border)));
        m_titleBar->setFixedHeight(28);
        m_titleBar->setStyleSheet(QStringLiteral("QFrame#titleBar { background: transparent; border: none; }"));
        m_titleLabel->setStyleSheet(
            QStringLiteral("font-size: 12.5px; font-weight: 600; color: %1; background: transparent; border: none;")
                .arg(qssColor(c.text)));
    }
}

void MainWindow::rebuildSidebarTopBar() {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);

    const bool isUltra = s.theme == ThemeChoice::UltraModern;
    m_ultraSidebarTop->setVisible(isUltra);
    if (!isUltra) return;

    m_ultraSidebarTop->setFixedHeight(52);
    if (!m_ultraSidebarTop->layout()) {
        new QHBoxLayout(m_ultraSidebarTop);
    }
    auto *lay = qobject_cast<QHBoxLayout *>(m_ultraSidebarTop->layout());
    clearLayout(lay);
    lay->setContentsMargins(76, 0, 12, 0);
    lay->setSpacing(6);

    m_ultraSidebarTop->setStyleSheet(
        QStringLiteral("QFrame#ultraSidebarTop { background: %1; border-right: 1px solid %2; border-bottom: none; }")
            .arg(qssColor(c.sidebarBg))
            .arg(qssColor(c.border)));

    lay->addStretch(1);

    auto *getBtn = makeUltraIconButton(tr("Get Mail"), static_cast<int>(ToolbarIconId::GetMail), false);
    getBtn->setParent(m_ultraSidebarTop);
    getBtn->setFixedSize(28, 28);
    auto *compBtn = makeUltraIconButton(tr("Compose"), static_cast<int>(ToolbarIconId::Compose), true);
    compBtn->setParent(m_ultraSidebarTop);
    compBtn->setFixedSize(28, 28);
    connect(getBtn, &QToolButton::clicked, this, &MainWindow::triggerSync);
    connect(compBtn, &QToolButton::clicked, this, [this]() { openCompose(); });
    lay->addWidget(getBtn);
    lay->addWidget(compBtn);
}

QString MainWindow::mainToolbarSettingsKey() const {
    const auto theme = ThemeManager::instance().settings().theme;
    if (theme == ThemeChoice::ClassicApp) {
        return QStringLiteral("toolbar/mainOrder_classic");
    }
    if (theme == ThemeChoice::UltraModern) {
        return QStringLiteral("toolbar/mainOrder_ultra");
    }
    return QStringLiteral("toolbar/mainOrder_modern");
}

QStringList MainWindow::defaultMainToolbarOrder() const {
    const auto theme = ThemeManager::instance().settings().theme;
    if (theme == ThemeChoice::ClassicApp) {
        return {
            QStringLiteral("delete"),
            QStringLiteral("archive"),
            QStringLiteral("flag"),
            QStringLiteral("get_mail"),
            QStringLiteral("mailboxes"),
            QStringLiteral("compose"),
            QStringLiteral("reply"),
            QStringLiteral("forward"),
        };
    }
    if (theme == ThemeChoice::UltraModern) {
        return {
            QStringLiteral("compose"),
            QStringLiteral("get_mail"),
            QStringLiteral("reply"),
            QStringLiteral("reply_all"),
            QStringLiteral("forward"),
            QStringLiteral("archive"),
            QStringLiteral("flag"),
            QStringLiteral("move"),
            QStringLiteral("delete"),
        };
    }
    return {
        QStringLiteral("get_mail"),
        QStringLiteral("compose"),
        QStringLiteral("reply"),
        QStringLiteral("reply_all"),
        QStringLiteral("forward"),
        QStringLiteral("archive"),
        QStringLiteral("flag"),
        QStringLiteral("move"),
        QStringLiteral("delete"),
    };
}

QStringList MainWindow::currentMainToolbarOrder() const {
    QSettings qs;
    const QStringList saved = qs.value(mainToolbarSettingsKey()).toStringList();
    if (!saved.isEmpty()) {
        return saved;
    }
    return defaultMainToolbarOrder();
}

void MainWindow::triggerMainToolbarAction(const QString &id) {
    if (id == QLatin1String("get_mail")) triggerSync();
    else if (id == QLatin1String("compose")) openCompose();
    else if (id == QLatin1String("mailboxes")) setDrawerOpen(!m_drawerOpen);
    else if (id == QLatin1String("reply")) triggerMessageAction(QStringLiteral("reply"));
    else if (id == QLatin1String("reply_all")) triggerMessageAction(QStringLiteral("reply_all"));
    else if (id == QLatin1String("forward")) triggerMessageAction(QStringLiteral("forward"));
    else if (id == QLatin1String("archive")) triggerMessageAction(QStringLiteral("archive"));
    else if (id == QLatin1String("flag")) toggleFlag();
    else if (id == QLatin1String("move")) triggerMessageAction(QStringLiteral("move"));
    else if (id == QLatin1String("delete")) triggerMessageAction(QStringLiteral("delete"));
    else if (id == QLatin1String("print")) printSelectedMessage();
    else if (id == QLatin1String("save_as")) saveSelectedMessageAs();
}

void MainWindow::showMainToolbarContextMenu(const QPoint &pos) {
    QMenu menu(this);
    QAction *editAct = menu.addAction(tr("Edit Toolbar\u2026"));
    QAction *resetAct = menu.addAction(tr("Reset Toolbar to Default"));
    QAction *chosen = menu.exec(m_toolbarBar->mapToGlobal(pos));
    if (chosen == editAct) {
        openCustomizeMainToolbar();
    } else if (chosen == resetAct) {
        resetMainToolbarToDefault();
    }
}

void MainWindow::openCustomizeMainToolbar() {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    QVector<ToolbarItemSpec> allItems = {
        { QStringLiteral("get_mail"), tr("Get Mail"), IconSet::toolbarIcon(ToolbarIconId::GetMail, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("compose"), tr("Compose"), IconSet::toolbarIcon(ToolbarIconId::Compose, s.theme, s.iconStyle, dark, 18) },
    };
    if (s.theme == ThemeChoice::ClassicApp) {
        allItems.append({ QStringLiteral("mailboxes"), tr("Mailboxes"), IconSet::toolbarIcon(ToolbarIconId::Mailboxes, s.theme, s.iconStyle, dark, 18) });
    }
    allItems.append({
        { QStringLiteral("reply"), tr("Reply"), IconSet::toolbarIcon(ToolbarIconId::Reply, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("reply_all"), tr("Reply All"), IconSet::toolbarIcon(ToolbarIconId::ReplyAll, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("forward"), tr("Forward"), IconSet::toolbarIcon(ToolbarIconId::Forward, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("archive"), tr("Archive"), IconSet::toolbarIcon(ToolbarIconId::Archive, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("flag"), tr("Flag"), IconSet::toolbarIcon(ToolbarIconId::Flag, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("move"), tr("Move"), IconSet::toolbarIcon(ToolbarIconId::Move, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("delete"), tr("Delete"), IconSet::toolbarIcon(ToolbarIconId::Delete, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("print"), tr("Print"), IconSet::toolbarIcon(ToolbarIconId::Find, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("save_as"), tr("Save As"), IconSet::toolbarIcon(ToolbarIconId::Archive, s.theme, s.iconStyle, dark, 18) },
    });

    ToolbarCustomizeDialog dlg(
        tr("Edit Toolbar"),
        allItems,
        currentMainToolbarOrder(),
        defaultMainToolbarOrder(),
        this);
    if (dlg.exec() == QDialog::Accepted) {
        QSettings().setValue(mainToolbarSettingsKey(), dlg.selectedOrder());
        rebuildToolbar();
    }
}

void MainWindow::resetMainToolbarToDefault() {
    QSettings().remove(mainToolbarSettingsKey());
    rebuildToolbar();
}

void MainWindow::rebuildToolbar() {
    clearLayout(m_toolbarLayout);
    m_ultraTitleCluster = nullptr;
    m_ultraTitleLabel = nullptr;
    m_ultraSubLabel = nullptr;
    m_scopeCombo = nullptr;
    m_searchEdit = nullptr;

    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);
    const QStringList order = currentMainToolbarOrder();

    struct ItemMeta {
        QString label;
        ToolbarIconId icon;
        bool wide = false;
        int group = 0; // 0 = mail, 1 = reply, 2 = actions, 3 = misc
    };
    auto metaFor = [](const QString &id) -> ItemMeta {
        if (id == QLatin1String("get_mail")) return { QObject::tr("Get Mail"), ToolbarIconId::GetMail, false, 0 };
        if (id == QLatin1String("compose")) return { QObject::tr("Compose"), ToolbarIconId::Compose, false, 0 };
        if (id == QLatin1String("mailboxes")) return { QObject::tr("Mailboxes"), ToolbarIconId::Mailboxes, true, 0 };
        if (id == QLatin1String("reply")) return { QObject::tr("Reply"), ToolbarIconId::Reply, false, 1 };
        if (id == QLatin1String("reply_all")) return { QObject::tr("Reply All"), ToolbarIconId::ReplyAll, false, 1 };
        if (id == QLatin1String("forward")) return { QObject::tr("Forward"), ToolbarIconId::Forward, false, 1 };
        if (id == QLatin1String("archive")) return { QObject::tr("Archive"), ToolbarIconId::Archive, false, 2 };
        if (id == QLatin1String("flag")) return { QObject::tr("Flag"), ToolbarIconId::Flag, false, 2 };
        if (id == QLatin1String("move")) return { QObject::tr("Move"), ToolbarIconId::Move, false, 2 };
        if (id == QLatin1String("delete")) return { QObject::tr("Delete"), ToolbarIconId::Delete, false, 2 };
        if (id == QLatin1String("print")) return { QObject::tr("Print"), ToolbarIconId::Find, false, 3 };
        if (id == QLatin1String("save_as")) return { QObject::tr("Save As"), ToolbarIconId::Archive, false, 3 };
        return { QString(), ToolbarIconId::Find, false, -1 };
    };

    if (s.theme == ThemeChoice::ClassicApp) {
        m_toolbarBar->setFixedHeight(64);
        m_toolbarLayout->setContentsMargins(10, 0, 10, 0);
        m_toolbarLayout->setSpacing(4);
        m_toolbarBar->setStyleSheet(
            QStringLiteral("QFrame#toolbarBar { background: %1; border-top: 1px solid %2; border-bottom: none; }")
                .arg(qssColor(c.chromeSolid))
                .arg(qssColor(c.bevelHi)));
        m_toolbarBar->setObjectName(QStringLiteral("toolbarBar"));

        int lastGroup = -1;
        for (const QString &id : order) {
            if (id == QLatin1String(ToolbarCustomizeDialog::kDividerId)) {
                m_toolbarLayout->addSpacing(4);
                m_toolbarLayout->addWidget(makeToolbarSeparator(true), 0, Qt::AlignVCenter);
                m_toolbarLayout->addSpacing(4);
                lastGroup = -1;
                continue;
            }
            if (id == QLatin1String(ToolbarCustomizeDialog::kSpacerId)) {
                m_toolbarLayout->addStretch(1);
                lastGroup = -1;
                continue;
            }
            const ItemMeta meta = metaFor(id);
            if (meta.group < 0) continue;
            if (lastGroup >= 0 && meta.group != lastGroup) {
                m_toolbarLayout->addSpacing(4);
                m_toolbarLayout->addWidget(makeToolbarSeparator(true), 0, Qt::AlignVCenter);
                m_toolbarLayout->addSpacing(4);
            }
            const bool isMailboxes = (id == QLatin1String("mailboxes"));
            auto *btn = makeClassicButton(meta.label, static_cast<int>(meta.icon), meta.wide, isMailboxes && m_drawerOpen);
            connect(btn, &QToolButton::clicked, this, [this, id]() { triggerMainToolbarAction(id); });
            m_toolbarLayout->addWidget(btn);
            lastGroup = meta.group;
        }
        m_toolbarLayout->addStretch();

        m_scopeCombo = new QComboBox(m_toolbarBar);
        m_scopeCombo->addItems({ tr("This Mailbox"), tr("All Mailboxes"), tr("From"), tr("Subject") });
        m_scopeCombo->setSizeAdjustPolicy(QComboBox::AdjustToContents);
        m_scopeCombo->setMinimumContentsLength(13);

        m_searchEdit = new QLineEdit(m_toolbarBar);
        m_searchEdit->setPlaceholderText(tr("Find in header"));
        m_searchEdit->setFixedSize(196, 24);
        m_searchEdit->setText(m_searchQuery);
        m_searchEdit->setStyleSheet(
            QStringLiteral("QLineEdit { background: %1; border-top: 1px solid %2; border-left: 1px solid %2;"
                           "border-right: 1px solid %3; border-bottom: 1px solid %3; border-radius: 0px;"
                           "padding: 0 8px; font-size: 11px; color: %4; }")
                .arg(qssColor(c.contentBg))
                .arg(qssColor(c.bevelLo))
                .arg(qssColor(c.bevelHi))
                .arg(qssColor(c.text)));

        m_toolbarLayout->addWidget(m_scopeCombo);
        m_toolbarLayout->addSpacing(4);
        m_toolbarLayout->addWidget(m_searchEdit);
    } else if (s.theme == ThemeChoice::ModernFlat) {
        m_toolbarBar->setFixedHeight(54);
        m_toolbarLayout->setContentsMargins(12, 0, 12, 4);
        m_toolbarLayout->setSpacing(2);
        m_toolbarBar->setObjectName(QStringLiteral("toolbarBar"));
        m_toolbarBar->setStyleSheet(QStringLiteral("QFrame#toolbarBar { background: transparent; border: none; }"));

        int lastGroup = -1;
        for (const QString &id : order) {
            if (id == QLatin1String(ToolbarCustomizeDialog::kDividerId)) {
                m_toolbarLayout->addSpacing(6);
                m_toolbarLayout->addWidget(makeToolbarSeparator(false), 0, Qt::AlignVCenter);
                m_toolbarLayout->addSpacing(6);
                lastGroup = -1;
                continue;
            }
            if (id == QLatin1String(ToolbarCustomizeDialog::kSpacerId)) {
                m_toolbarLayout->addStretch(1);
                lastGroup = -1;
                continue;
            }
            if (id == QLatin1String("mailboxes")) continue;
            const ItemMeta meta = metaFor(id);
            if (meta.group < 0) continue;
            if (lastGroup >= 0 && meta.group != lastGroup) {
                m_toolbarLayout->addSpacing(6);
                m_toolbarLayout->addWidget(makeToolbarSeparator(false), 0, Qt::AlignVCenter);
                m_toolbarLayout->addSpacing(6);
            }
            auto *btn = makeModernButton(meta.label, static_cast<int>(meta.icon));
            connect(btn, &QToolButton::clicked, this, [this, id]() { triggerMainToolbarAction(id); });
            m_toolbarLayout->addWidget(btn);
            lastGroup = meta.group;
        }
        m_toolbarLayout->addStretch(1);

        // Scope + Search with captions underneath, tightly grouped on the far right
        auto *scopeCol = new QWidget(m_toolbarBar);
        auto *scopeLay = new QVBoxLayout(scopeCol);
        scopeLay->setContentsMargins(0, 2, 0, 0);
        scopeLay->setSpacing(2);
        m_scopeCombo = new QComboBox(scopeCol);
        m_scopeCombo->addItems({ tr("This Mailbox"), tr("All Mailboxes"), tr("From"), tr("Subject") });
        m_scopeCombo->setSizeAdjustPolicy(QComboBox::AdjustToContents);
        m_scopeCombo->setMinimumContentsLength(13);
        auto *scopeCap = new QLabel(tr("Scope"), scopeCol);
        scopeCap->setAlignment(Qt::AlignCenter);
        scopeCap->setStyleSheet(QStringLiteral("font-size: 10px; color: %1; background: transparent;").arg(qssColor(c.dim)));
        scopeLay->addWidget(m_scopeCombo);
        scopeLay->addWidget(scopeCap);

        auto *searchCol = new QWidget(m_toolbarBar);
        searchCol->setFixedWidth(204);
        auto *searchLay = new QVBoxLayout(searchCol);
        searchLay->setContentsMargins(0, 2, 0, 0);
        searchLay->setSpacing(2);
        m_searchEdit = new QLineEdit(searchCol);
        m_searchEdit->setPlaceholderText(tr("Search"));
        m_searchEdit->setFixedHeight(24);
        m_searchEdit->setText(m_searchQuery);
        m_searchEdit->setStyleSheet(
            QStringLiteral("QLineEdit { background: %1; border: 1px solid %2; border-radius: 12px; padding: 0 10px; font-size: 11px; color: %3; }")
                .arg(qssColor(c.contentBg))
                .arg(qssColor(c.border))
                .arg(qssColor(c.text)));
        auto *searchCap = new QLabel(tr("Search"), searchCol);
        searchCap->setAlignment(Qt::AlignCenter);
        searchCap->setStyleSheet(QStringLiteral("font-size: 10px; color: %1; background: transparent;").arg(qssColor(c.dim)));
        searchLay->addWidget(m_searchEdit);
        searchLay->addWidget(searchCap);

        m_toolbarLayout->addWidget(scopeCol);
        m_toolbarLayout->addSpacing(8);
        m_toolbarLayout->addWidget(searchCol);
    } else {
        // Ultra Modern single-height glass-pill toolbar
        m_toolbarBar->setFixedHeight(52);
        m_toolbarLayout->setContentsMargins(14, 0, 14, 0);
        m_toolbarLayout->setSpacing(8);
        m_toolbarBar->setObjectName(QStringLiteral("toolbarBar"));
        m_toolbarBar->setStyleSheet(
            QStringLiteral("QFrame#toolbarBar { background: %1; border-bottom: 1px solid %2; }")
                .arg(qssColor(c.chromeTop))
                .arg(qssColor(c.border)));

        auto *titleCluster = new QWidget(m_toolbarBar);
        m_ultraTitleCluster = titleCluster;
        auto *tcLay = new QVBoxLayout(titleCluster);
        tcLay->setContentsMargins(0, 0, 10, 0);
        tcLay->setSpacing(1);
        const bool isEmptyState = m_accounts.isEmpty() && !m_sampleMode;
        auto *tMain = new QLabel(isEmptyState ? QStringLiteral("Posthutch+") : m_currentMailboxName, titleCluster);
        m_ultraTitleLabel = tMain;
        tMain->setStyleSheet(QStringLiteral("font-size: 13px; font-weight: 700; color: %1; background: transparent;").arg(qssColor(c.text)));
        auto *tSub = new QLabel(isEmptyState
                                    ? tr("No accounts")
                                    : tr("%1 \u00b7 %2 unread").arg(m_currentAccountName).arg(m_currentMailboxUnread),
                                titleCluster);
        m_ultraSubLabel = tSub;
        tSub->setStyleSheet(QStringLiteral("font-size: 10.5px; color: %1; background: transparent;").arg(qssColor(c.dim)));
        tcLay->addWidget(tMain);
        tcLay->addWidget(tSub);
        titleCluster->setMinimumWidth(120);
        titleCluster->installEventFilter(this);
        tMain->installEventFilter(this);
        tSub->installEventFilter(this);
        m_toolbarLayout->addWidget(titleCluster, 0, Qt::AlignVCenter);

        auto makePillGroup = [this, &c]() {
            auto *g = new QFrame(m_toolbarBar);
            g->setFixedHeight(34);
            g->setStyleSheet(
                QStringLiteral("QFrame { background: %1; border: 1px solid %2; border-radius: 17px; }")
                    .arg(qssColor(c.glass))
                    .arg(qssColor(c.border)));
            auto *gl = new QHBoxLayout(g);
            gl->setContentsMargins(4, 2, 4, 2);
            gl->setSpacing(2);
            return g;
        };

        QFrame *currentPill = nullptr;
        QHBoxLayout *pillLay = nullptr;
        int lastGroup = -1;
        for (const QString &id : order) {
            if (id == QLatin1String(ToolbarCustomizeDialog::kDividerId)) {
                if (currentPill) {
                    m_toolbarLayout->addWidget(currentPill, 0, Qt::AlignVCenter);
                    currentPill = nullptr;
                    pillLay = nullptr;
                }
                m_toolbarLayout->addSpacing(2);
                m_toolbarLayout->addWidget(makeToolbarSeparator(false), 0, Qt::AlignVCenter);
                m_toolbarLayout->addSpacing(2);
                lastGroup = -1;
                continue;
            }
            if (id == QLatin1String(ToolbarCustomizeDialog::kSpacerId)) {
                if (currentPill) {
                    m_toolbarLayout->addWidget(currentPill, 0, Qt::AlignVCenter);
                    currentPill = nullptr;
                    pillLay = nullptr;
                }
                m_toolbarLayout->addStretch(1);
                lastGroup = -1;
                continue;
            }
            if (id == QLatin1String("mailboxes")) continue;
            const ItemMeta meta = metaFor(id);
            if (meta.group < 0) continue;
            if (!currentPill || meta.group != lastGroup) {
                if (currentPill) {
                    m_toolbarLayout->addWidget(currentPill, 0, Qt::AlignVCenter);
                }
                currentPill = makePillGroup();
                pillLay = qobject_cast<QHBoxLayout *>(currentPill->layout());
            }
            const bool primary = (id == QLatin1String("compose"));
            auto *btn = makeUltraIconButton(meta.label, static_cast<int>(meta.icon), primary);
            connect(btn, &QToolButton::clicked, this, [this, id]() { triggerMainToolbarAction(id); });
            pillLay->addWidget(btn);
            lastGroup = meta.group;
        }
        if (currentPill) {
            m_toolbarLayout->addWidget(currentPill, 0, Qt::AlignVCenter);
        }

        m_toolbarLayout->addStretch();

        m_scopeCombo = new QComboBox(m_toolbarBar);
        m_scopeCombo->addItems({ tr("This Mailbox"), tr("All Mailboxes"), tr("From"), tr("Subject") });
        m_scopeCombo->setSizeAdjustPolicy(QComboBox::AdjustToContents);
        m_scopeCombo->setMinimumContentsLength(13);

        m_searchEdit = new QLineEdit(m_toolbarBar);
        m_searchEdit->setPlaceholderText(tr("Search"));
        m_searchEdit->setFixedSize(210, 28);
        m_searchEdit->setText(m_searchQuery);
        m_searchEdit->setStyleSheet(
            QStringLiteral("QLineEdit { background: %1; border: 1px solid %2; border-radius: 14px; padding: 0 12px; font-size: 12px; color: %3; }")
                .arg(qssColor(c.glass))
                .arg(qssColor(c.border))
                .arg(qssColor(c.text)));

        m_toolbarLayout->addWidget(m_scopeCombo, 0, Qt::AlignVCenter);
        m_toolbarLayout->addWidget(m_searchEdit, 0, Qt::AlignVCenter);
    }

    if (m_searchEdit) {
        connect(m_searchEdit, &QLineEdit::returnPressed, this, &MainWindow::runSearch);
        connect(m_searchEdit, &QLineEdit::textChanged, this, [this](const QString &t) { m_searchQuery = t; });
    }
}

void MainWindow::rebuildFooter() {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);
    const bool isClassic = s.theme == ThemeChoice::ClassicApp;
    const bool isUltra = s.theme == ThemeChoice::UltraModern;

    m_footerBar->setFixedHeight(isClassic ? 24 : (isUltra ? 28 : 25));
    m_footerBar->setObjectName(QStringLiteral("footerBar"));
    m_footerBar->setStyleSheet(
        QStringLiteral("QFrame#footerBar { background: qlineargradient(x1:0,y1:0,x2:0,y2:1, stop:0 %1, stop:1 %2);"
                       "border-top: 1px solid %3; }")
            .arg(qssColor(c.chromeTop))
            .arg(qssColor(c.chromeBot))
            .arg(qssColor(isClassic ? c.bevelDeep : c.border)));

    m_footerSidebarStrip->setVisible(!isClassic);
    m_footerSidebarStrip->setStyleSheet(
        QStringLiteral(
            "QFrame { border-right: 1px solid %1; }"
            "QToolButton { background: transparent; color: %2; border: none; border-radius: 3px; padding: 1px 5px; font-size: 12px; }"
            "QToolButton:hover { background: %3; }")
            .arg(qssColor(c.border))
            .arg(qssColor(c.text))
            .arg(dark ? QStringLiteral("rgba(255,255,255,0.10)") : QStringLiteral("rgba(0,0,0,0.08)")));

    m_footerSyncLabel->setStyleSheet(QStringLiteral("color: %1; font-size: 11px;").arg(qssColor(c.dim)));
    m_footerCenterLabel->setStyleSheet(QStringLiteral("color: %1; font-size: 11px; font-weight: 600;").arg(qssColor(c.text)));
    m_footerHintLabel->setStyleSheet(QStringLiteral("color: %1; font-size: 11px;").arg(qssColor(c.muted)));
    if (m_syncProgress) {
        m_syncProgress->setStyleSheet(
            QStringLiteral(
                "QProgressBar { background: %1; border: 1px solid %2; border-radius: 3px; }"
                "QProgressBar::chunk { background: %3; border-radius: 2px; }")
                .arg(qssColor(c.contentBg))
                .arg(qssColor(c.border))
                .arg(qssColor(c.accent)));
    }
}

void MainWindow::repositionDrawer() {
    if (!m_drawer) {
        return;
    }
    const auto &s = ThemeManager::instance().settings();
    const bool shouldShow = (s.theme == ThemeChoice::ClassicApp) && m_drawerOpen && isVisible();
    if (!shouldShow) {
        if (m_drawer->isVisible()) {
            detachMacChildWindow(this, m_drawer);
            m_drawer->hide();
        }
        return;
    }

    const QRect fg = frameGeometry();
    const int topChromeHeight = (m_chromeBar && m_chromeBar->isVisible()) ? m_chromeBar->height() : 92;
    const int footerHeight = (m_footerBar && m_footerBar->isVisible()) ? m_footerBar->height() : 24;
    int drawerWidth = qBound(160, s.drawerWidth, 440);
    const int y = fg.top() + topChromeHeight;
    const int h = qMax(180, height() - topChromeHeight - footerHeight);
    int x = (s.drawerSide == DrawerSide::Right)
                ? (fg.right() + 1)
                : (fg.left() - drawerWidth);

    QScreen *scr = screen() ? screen() : QGuiApplication::primaryScreen();
    if (scr) {
        const QRect avail = scr->availableGeometry();
        if (s.drawerSide == DrawerSide::Right) {
            if (x + drawerWidth > avail.right() + 1) {
                drawerWidth = qMax(160, avail.right() + 1 - x);
                if (x + drawerWidth > avail.right() + 1) {
                    x = qMax(avail.left(), avail.right() + 1 - drawerWidth);
                }
            }
        } else {
            if (x < avail.left()) {
                drawerWidth = qMax(160, fg.left() - avail.left());
                x = qMax(avail.left(), fg.left() - drawerWidth);
            }
        }
    }

    m_drawer->setDrawerSide(s.drawerSide == DrawerSide::Left);
    m_drawer->setDrawerWidth(drawerWidth);
    m_drawer->setGeometry(x, y, drawerWidth, h);
    if (!m_drawer->isVisible()) {
        m_drawer->show();
    }
    attachMacChildWindow(this, m_drawer);
}

void MainWindow::fitClassicMaximizedWithDrawer() {
    const auto &s = ThemeManager::instance().settings();
    if (s.theme != ThemeChoice::ClassicApp || !m_drawerOpen || !isMaximized()) {
        return;
    }

    QScreen *scr = screen() ? screen() : QGuiApplication::primaryScreen();
    const QRect avail = scr ? scr->availableGeometry() : QRect(0, 0, 1440, 900);
    const int drawerW = qBound(160, s.drawerWidth, 440);
    const int targetMainW = qMax(480, avail.width() - drawerW);

    setWindowState(windowState() & ~Qt::WindowMaximized);
    if (s.drawerSide == DrawerSide::Right) {
        setGeometry(avail.left(), avail.top(), targetMainW, avail.height());
    } else {
        setGeometry(avail.left() + drawerW, avail.top(), targetMainW, avail.height());
    }
    repositionDrawer();
}

void MainWindow::updateSplittersForTheme() {
    const auto &s = ThemeManager::instance().settings();
    const bool isClassic = s.theme == ThemeChoice::ClassicApp;

    m_contentSplitter->setOrientation(s.readingPane == ReadingPane::Below ? Qt::Vertical : Qt::Horizontal);
    if (s.readingPane == ReadingPane::Below) {
        m_contentSplitter->setSizes({274, 380});
    } else {
        m_contentSplitter->setSizes({472, 660});
    }

    if (isClassic) {
        m_sidebarContainer->hide();
    } else {
        m_sidebarContainer->show();
        m_mainSplitter->setSizes({228, 1132});
    }
}

void MainWindow::applyTheme() {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();

    qApp->setFont(QFont(QStringLiteral("Helvetica Neue"), s.baseFontPointSize()));
    qApp->setPalette(buildQPalette(s, dark));
    qApp->setStyleSheet(buildAppStyleSheet(s, dark));

    if (m_actThemeClassic) m_actThemeClassic->setChecked(s.theme == ThemeChoice::ClassicApp);
    if (m_actThemeModern) m_actThemeModern->setChecked(s.theme == ThemeChoice::ModernFlat);
    if (m_actThemeUltra) m_actThemeUltra->setChecked(s.theme == ThemeChoice::UltraModern);
    if (m_actLayoutColumns) m_actLayoutColumns->setChecked(s.readingPane == ReadingPane::Right);
    if (m_actLayoutHorizontal) m_actLayoutHorizontal->setChecked(s.readingPane == ReadingPane::Below);
    if (m_actToggleMailboxes) {
        m_actToggleMailboxes->setEnabled(s.theme == ThemeChoice::ClassicApp);
        m_actToggleMailboxes->setChecked(m_drawerOpen);
    }

    updateChromePlacement();
    rebuildTitleBar();
    rebuildSidebarTopBar();
    rebuildToolbar();
    rebuildFooter();
    updateSplittersForTheme();

    // Option A — Crisp Hairline Frame: sharp 0 px square edges in Classic App
    // (borderless NSWindow + custom traffic lights), macOS default rounded
    // edges in Modern Flat and Ultra Modern.
    const bool classic = (s.theme == ThemeChoice::ClassicApp);
    setMacWindowSharpCorners(this, classic);
    if (m_classicTrafficLights) {
        m_classicTrafficLights->setVisible(classic);
    }
    if (m_titleBar && m_titleBar->layout()) {
        if (classic) {
            m_titleBar->layout()->setContentsMargins(0, 0, 0, 0);
        } else {
            m_titleBar->layout()->setContentsMargins(72, 0, 72, 0);
        }
    }
    if (m_classicTitleRightSpacer) {
        m_classicTitleRightSpacer->setVisible(classic);
    }
    if (m_rootLayout) {
        const int pad = classic ? 4 : 3;
        m_rootLayout->setContentsMargins(pad, pad, pad, pad);
    }
    if (m_rootWidget) {
        m_rootWidget->setStyleSheet(QString());
        m_rootWidget->update();
    }
    if (m_sidebarContainer) {
        if (!classic) {
            const QString sep = (s.theme == ThemeChoice::UltraModern)
                                    ? (dark ? QStringLiteral("#3a4252") : QStringLiteral("#cbd6e8"))
                                    : (dark ? QStringLiteral("#393e48") : QStringLiteral("#cfd5e0"));
            m_sidebarContainer->setStyleSheet(QStringLiteral(
                "QWidget#SidebarContainer { border-right: 2px solid %1; }"
            ).arg(sep));
        } else {
            m_sidebarContainer->setStyleSheet(QString());
        }
    }

    m_sidebar->applyTheme();
    m_drawer->applyTheme();
    m_messageList->applyTheme();
    m_viewer->applyTheme();
    if (m_syncActivityDialog) {
        m_syncActivityDialog->applyTheme();
    }

    const int zoom = (m_customZoomPercent > 0) ? m_customZoomPercent : s.viewerZoomPercent();
    m_viewer->setZoomPercent(zoom);

    setActivePane(m_activePane);
    updateWindowTitleAndSummary();
    updateDockBadge();
    repositionDrawer();
}

void MainWindow::setDrawerOpen(bool open) {
    m_drawerOpen = open;
    if (m_actToggleMailboxes) {
        m_actToggleMailboxes->setChecked(open);
    }
    if (ThemeManager::instance().settings().theme == ThemeChoice::ClassicApp) {
        rebuildToolbar();
        repositionDrawer();
    }
}

void MainWindow::setActivePane(ActivePane pane) {
    m_activePane = pane;
    m_sidebar->setPaneActive(pane == ActivePane::Sidebar);
    m_drawer->setPaneActive(pane == ActivePane::Sidebar);
    m_messageList->setPaneActive(pane == ActivePane::List);
    m_viewer->setPaneActive(pane == ActivePane::Viewer);
}

void MainWindow::updateWindowTitleAndSummary() {
    const QString title = (m_accounts.isEmpty() && !m_sampleMode)
                              ? QStringLiteral("Posthutch+")
                              : tr("%1 \u2014 %2 (%3 unread)")
                                    .arg(m_currentAccountName, m_currentMailboxName)
                                    .arg(m_currentMailboxUnread);
    setWindowTitle(title);
    if (m_titleLabel) {
        m_titleLabel->setText(title);
    }
    if (m_footerSyncLabel) {
        m_footerSyncLabel->setText(m_syncStatus);
    }
    if (m_footerCenterLabel) {
        const int total = m_messageList->rowCount();
        const int selCount = m_messageList->selectedCount();
        const quint64 selBytes = m_messageList->selectedBytes();
        if (ThemeManager::instance().settings().theme == ThemeChoice::ClassicApp) {
            m_footerCenterLabel->setText(
                tr("%1 messages \u2014 %2 unread \u2014 %3 selected (%4)")
                    .arg(total)
                    .arg(m_currentMailboxUnread)
                    .arg(selCount)
                    .arg(formatBytes(selBytes)));
        } else {
            m_footerCenterLabel->setText(tr("%1 unread / %2 total").arg(m_currentMailboxUnread).arg(total));
        }
    }
    updateDockBadge();
}

void MainWindow::updateDockBadge() {
    if (m_sampleMode || !ThemeManager::instance().settings().showDockUnreadBadge) {
        setMacDockBadgeCount(0);
        return;
    }
    quint64 inboxUnread = 0;
    for (auto it = m_mailboxesByAccount.constBegin(); it != m_mailboxesByAccount.constEnd(); ++it) {
        for (const QJsonValue &mv : it.value()) {
            const QJsonObject mo = mv.toObject();
            const QString role = mo.value(QStringLiteral("role")).toString().trimmed().toLower();
            const QString name = mo.value(QStringLiteral("name")).toString().trimmed().toLower();
            if (role == QLatin1String("inbox") || name == QLatin1String("inbox")) {
                inboxUnread += static_cast<quint64>(qMax<qint64>(0, mo.value(QStringLiteral("unread")).toInteger()));
            }
        }
    }
    setMacDockBadgeCount(inboxUnread);
}

void MainWindow::loadSampleSnapshotState() {
    m_sampleMode = true;
    ++m_refreshToken;
    ++m_listLoadToken;
    ++m_bodyLoadToken;
    m_currentAccountName = QStringLiteral("Home");
    m_currentMailboxName = QStringLiteral("INBOX");
    m_currentMailboxUnread = 3;
    m_syncStatus = tr("Not synced yet");

    m_sidebar->setSampleData(false);
    m_drawer->sidebar()->setSampleData(true);
    m_drawer->setAccountCount(2);
    m_messageList->setSampleData();
    m_viewer->showSampleMessage();
    setActivePane(ActivePane::List);
    rebuildToolbar();
    updateWindowTitleAndSummary();
}

QString MainWindow::accountDisplayName(qint64 accountId) const {
    for (const QJsonValue &v : m_accounts) {
        const QJsonObject obj = v.toObject();
        if (obj.value(QStringLiteral("id")).toInteger() == accountId) {
            const QJsonObject cfg = obj.value(QStringLiteral("config")).toObject();
            const QString acctName = cfg.value(QStringLiteral("account_name")).toString().trimmed();
            if (!acctName.isEmpty()) {
                return acctName;
            }
            const QString email = cfg.value(QStringLiteral("email")).toString().trimmed();
            if (!email.isEmpty()) {
                return email;
            }
            break;
        }
    }
    return QStringLiteral("Account");
}

void MainWindow::updateSyncFooter() {
    const QDateTime now = QDateTime::currentDateTimeUtc();
    QStringList syncingNames;
    QString failedText;
    qint64 latestSuccess = 0;

    QVector<qint64> orderedIds;
    for (const QJsonValue &v : m_accounts) {
        const qint64 acctId = v.toObject().value(QStringLiteral("id")).toInteger();
        if (acctId > 0 && !orderedIds.contains(acctId)) {
            orderedIds.push_back(acctId);
        }
    }
    for (auto it = m_syncStatuses.constBegin(); it != m_syncStatuses.constEnd(); ++it) {
        if (it.key() > 0 && !orderedIds.contains(it.key())) {
            orderedIds.push_back(it.key());
        }
    }

    QVector<AccountSyncProgress> items;
    items.reserve(orderedIds.size());
    int syncingPercentSum = 0;
    int syncingPercentCount = 0;
    bool anyIndeterminate = false;
    qint64 overallEtaSecs = -1;
    qint64 maxSyncElapsedSecs = 0;
    quint64 syncingTotalMsgs = 0;
    quint64 maxSyncAttempt = 0;
    const QLocale locale;

    for (qint64 acctId : orderedIds) {
        const QJsonObject st = m_syncStatuses.value(acctId);
        const QString phase = st.value(QStringLiteral("phase")).toString(QStringLiteral("idle"));
        const QString name = accountDisplayName(acctId);

        AccountSyncProgress prog;
        prog.accountId = acctId;
        prog.accountName = name;
        prog.phase = phase;
        prog.pendingActions = static_cast<quint64>(st.value(QStringLiteral("pending_actions")).toInteger());
        prog.failedActions = static_cast<quint64>(st.value(QStringLiteral("failed_actions")).toInteger());
        prog.attempt = static_cast<quint64>(st.value(QStringLiteral("attempt")).toInteger());

        const QJsonValue lsVal = st.value(QStringLiteral("last_success"));
        if (lsVal.isDouble()) {
            prog.lastSuccessEpoch = lsVal.toInteger();
            latestSuccess = qMax(latestSuccess, prog.lastSuccessEpoch);
        }

        if (phase == QLatin1String("syncing")) {
            syncingNames.append(name);
            maxSyncAttempt = qMax(maxSyncAttempt, prog.attempt);
            if (!m_syncStartedAt.contains(acctId)) {
                m_syncStartedAt.insert(acctId, now);
            }
            const qint64 elapsed = qMax<qint64>(0, m_syncStartedAt.value(acctId).secsTo(now));
            maxSyncElapsedSecs = qMax(maxSyncElapsedSecs, elapsed);

            quint64 totalMsgs = 0;
            const QJsonArray mbs = m_mailboxesByAccount.value(acctId);
            for (const QJsonValue &mv : mbs) {
                totalMsgs += static_cast<quint64>(qMax<qint64>(0, mv.toObject().value(QStringLiteral("total")).toInteger()));
            }
            syncingTotalMsgs += totalMsgs;
            const QString msgsText = locale.toString(totalMsgs);
            const QString elapsedText = formatElapsedSecs(elapsed);

            const bool hasPriorDuration = m_lastSyncDurationSecs.contains(acctId);
            const qint64 priorDuration = hasPriorDuration ? qMax<qint64>(3, m_lastSyncDurationSecs.value(acctId)) : 0;

            prog.elapsedSecs = elapsed;

            if (hasPriorDuration && elapsed <= priorDuration) {
                const double timeRatio = qMin(1.0, static_cast<double>(elapsed) / static_cast<double>(priorDuration));
                const int eventDenom = qMax(2, static_cast<int>(mbs.size()));
                const double eventRatio = qMin(1.0, static_cast<double>(m_syncProgressEvents.value(acctId, 0)) / static_cast<double>(eventDenom));
                const double combined = qMax(timeRatio * 0.92, 0.55 * timeRatio + 0.45 * eventRatio);
                const int pct = qBound(5, static_cast<int>(qRound(combined * 100.0)), 95);
                const qint64 etaSecs = qMax<qint64>(1, priorDuration - elapsed);

                prog.percent = pct;
                prog.etaSecs = etaSecs;
                prog.detailText = totalMsgs > 0
                                      ? tr("Syncing\u2026 %1 messages").arg(msgsText)
                                      : tr("Syncing folders & messages\u2026");

                syncingPercentSum += pct;
                ++syncingPercentCount;
                overallEtaSecs = qMax(overallEtaSecs, etaSecs);
            } else {
                prog.percent = -1;
                prog.etaSecs = -1;
                anyIndeterminate = true;
                if (!hasPriorDuration) {
                    prog.detailText = totalMsgs > 0
                                          ? tr("Initial sync \u00b7 %1 messages synced \u00b7 %2 elapsed").arg(msgsText, elapsedText)
                                          : tr("Initial sync \u00b7 %1 elapsed").arg(elapsedText);
                } else {
                    prog.detailText = totalMsgs > 0
                                          ? tr("Syncing\u2026 %1 messages \u00b7 %2 elapsed \u00b7 Estimating\u2026").arg(msgsText, elapsedText)
                                          : tr("Syncing\u2026 %1 elapsed \u00b7 Estimating\u2026").arg(elapsedText);
                }
            }
        } else if (phase == QLatin1String("failed")) {
            const QString reason = formatFailureKind(st.value(QStringLiteral("failure")));
            if (failedText.isEmpty()) {
                failedText = tr("Sync failed (%1): %2").arg(reason, name);
            }
            prog.percent = 0;
            prog.detailText = tr("Failed: %1").arg(reason);
        } else if (phase == QLatin1String("stopped")) {
            prog.percent = 0;
            prog.detailText = tr("Sync stopped");
        } else {
            prog.percent = 100;
            if (prog.lastSuccessEpoch > 0) {
                const QDateTime dt = QDateTime::fromSecsSinceEpoch(prog.lastSuccessEpoch).toLocalTime();
                prog.detailText = tr("Last synced %1").arg(dt.toString(QStringLiteral("h:mm AP")));
            } else {
                prog.detailText = tr("Not synced yet");
            }
        }

        items.push_back(prog);
    }

    const bool isSyncing = !syncingNames.isEmpty();
    const int overallPercent = (isSyncing && !anyIndeterminate && syncingPercentCount > 0)
                                   ? (syncingPercentSum / syncingPercentCount)
                                   : (isSyncing ? -1 : (failedText.isEmpty() ? 100 : 0));
    if (anyIndeterminate) {
        overallEtaSecs = -1;
    }

    if (m_syncTickTimer) {
        if (isSyncing && !m_syncTickTimer->isActive()) {
            m_syncTickTimer->start();
        } else if (!isSyncing && m_syncTickTimer->isActive()) {
            m_syncTickTimer->stop();
        }
    }

    if (isSyncing && (!m_lastMailboxRefreshAt.isValid() || m_lastMailboxRefreshAt.secsTo(now) >= 5)) {
        refreshMailboxesQuietly();
    }

    if (m_syncProgress) {
        m_syncProgress->setVisible(isSyncing);
        if (isSyncing) {
            if (overallPercent >= 0) {
                m_syncProgress->setRange(0, 100);
                m_syncProgress->setValue(qBound(0, overallPercent, 100));
            } else {
                m_syncProgress->setRange(0, 0);
            }
        }
    }

    QString overallSummary;
    if (isSyncing) {
        const QString retryTag = (maxSyncAttempt > 1)
                                     ? tr(" (retry #%1)").arg(maxSyncAttempt)
                                     : QString();
        if (overallPercent >= 0) {
            QStringList suffix;
            suffix.append(QStringLiteral("%1%").arg(overallPercent));
            if (overallEtaSecs >= 0) {
                suffix.append(tr("ETA %1").arg(formatEtaSecs(overallEtaSecs)));
            }
            const QString tail = QStringLiteral(" ") + suffix.join(QStringLiteral(" \u00b7 "));
            if (syncingNames.size() == 1) {
                m_syncStatus = tr("Syncing %1\u2026%2%3").arg(syncingNames.first(), retryTag, tail);
                overallSummary = tr("Syncing %1\u2026").arg(syncingNames.first());
            } else {
                m_syncStatus = tr("Syncing %1 accounts\u2026%2%3").arg(syncingNames.size()).arg(retryTag, tail);
                overallSummary = tr("Syncing %1 accounts\u2026").arg(syncingNames.size());
            }
        } else {
            const QString elapsedText = formatElapsedSecs(maxSyncElapsedSecs);
            if (syncingNames.size() == 1) {
                if (syncingTotalMsgs > 0) {
                    m_syncStatus = tr("Syncing %1\u2026%2 %3 messages \u00b7 %4 elapsed")
                                       .arg(syncingNames.first(), retryTag, locale.toString(syncingTotalMsgs), elapsedText);
                } else {
                    m_syncStatus = tr("Syncing %1\u2026%2 %3 elapsed")
                                       .arg(syncingNames.first(), retryTag, elapsedText);
                }
                overallSummary = tr("Syncing %1\u2026").arg(syncingNames.first());
            } else {
                if (syncingTotalMsgs > 0) {
                    m_syncStatus = tr("Syncing %1 accounts\u2026%2 %3 messages \u00b7 %4 elapsed")
                                       .arg(syncingNames.size())
                                       .arg(retryTag, locale.toString(syncingTotalMsgs), elapsedText);
                } else {
                    m_syncStatus = tr("Syncing %1 accounts\u2026%2 %3 elapsed")
                                       .arg(syncingNames.size())
                                       .arg(retryTag, elapsedText);
                }
                overallSummary = tr("Syncing %1 accounts\u2026").arg(syncingNames.size());
            }
        }
    } else if (!failedText.isEmpty()) {
        m_syncStatus = failedText;
        overallSummary = tr("Sync completed with errors");
    } else if (latestSuccess > 0) {
        const QDateTime dt = QDateTime::fromSecsSinceEpoch(latestSuccess).toLocalTime();
        m_syncStatus = tr("Synced \u00b7 %1").arg(dt.toString(QStringLiteral("h:mm AP")));
        overallSummary = tr("All accounts up to date");
    } else {
        if (m_syncStatus.isEmpty()) {
            m_syncStatus = tr("Not synced yet");
        }
        overallSummary = tr("All accounts up to date");
    }

    if (m_syncActivityDialog && m_syncActivityDialog->isVisible()) {
        m_syncActivityDialog->updateProgress(items, overallSummary, overallPercent, overallEtaSecs);
    }

    updateWindowTitleAndSummary();
}

void MainWindow::fetchSmartMailboxes() {
    if (m_sampleMode || !m_core || !m_core->isOpen()) return;
    m_core->callAsync(
        QStringLiteral("list_smart_mailboxes"),
        QJsonObject{},
        this,
        [this](const QJsonValue &res, const QString &err) {
            if (!err.isEmpty() || !res.isArray()) return;
            m_smartMailboxes = res.toArray();
            if (m_currentMailboxId == MailboxSidebar::kSmartFlaggedMailboxId) {
                for (const QJsonValue &v : m_smartMailboxes) {
                    const QJsonObject obj = v.toObject();
                    if (obj.value(QStringLiteral("kind")).toString() == QLatin1String("flagged")) {
                        m_currentMailboxUnread = obj.value(QStringLiteral("total")).toVariant().toULongLong();
                        break;
                    }
                }
            }
            if (m_sidebar) {
                m_sidebar->setSmartMailboxes(m_smartMailboxes);
            }
            if (m_drawer && m_drawer->sidebar()) {
                m_drawer->sidebar()->setSmartMailboxes(m_smartMailboxes);
            }
            updateWindowTitleAndSummary();
        });
}

void MainWindow::refreshMailboxesQuietly() {
    if (!m_core || !m_core->isOpen() || m_mailboxRefreshInFlight || m_accounts.isEmpty()) return;

    fetchSmartMailboxes();

    QVector<qint64> acctIds;
    acctIds.reserve(m_accounts.size());
    for (const QJsonValue &v : m_accounts) {
        const qint64 acctId = v.toObject().value(QStringLiteral("id")).toInteger();
        if (acctId > 0) {
            acctIds.push_back(acctId);
        }
    }
    if (acctIds.isEmpty()) return;

    m_mailboxRefreshInFlight = true;
    m_lastMailboxRefreshAt = QDateTime::currentDateTimeUtc();

    auto remaining = std::make_shared<int>(acctIds.size());
    auto updated = std::make_shared<QHash<qint64, QJsonArray>>();

    for (qint64 acctId : acctIds) {
        QJsonObject params;
        params.insert(QStringLiteral("account_id"), acctId);
        m_core->callAsync(
            QStringLiteral("list_mailboxes"),
            params,
            this,
            [this, acctId, remaining, updated](const QJsonValue &mbVal, const QString &err) {
                if (err.isEmpty()) {
                    const QJsonArray mbs = mbVal.isArray()
                                               ? mbVal.toArray()
                                               : mbVal.toObject().value(QStringLiteral("mailboxes")).toArray();
                    updated->insert(acctId, mbs);
                }
                if (--(*remaining) > 0) return;

                m_mailboxRefreshInFlight = false;
                if (updated->isEmpty()) return;

                for (auto it = updated->constBegin(); it != updated->constEnd(); ++it) {
                    m_mailboxesByAccount.insert(it.key(), it.value());
                    if (it.key() == m_currentAccountId) {
                        for (const QJsonValue &mv : it.value()) {
                            const QJsonObject mo = mv.toObject();
                            if (mo.value(QStringLiteral("id")).toInteger() == m_currentMailboxId) {
                                m_currentMailboxUnread = static_cast<quint64>(mo.value(QStringLiteral("unread")).toInteger());
                                break;
                            }
                        }
                    }
                }
                m_sidebar->setAccountsAndMailboxes(m_accounts, m_mailboxesByAccount);
                m_drawer->sidebar()->setAccountsAndMailboxes(m_accounts, m_mailboxesByAccount);
                updateWindowTitleAndSummary();
            });
    }
}

void MainWindow::refreshFromCore() {
    if (!m_core || !m_core->isOpen()) return;
    m_sampleMode = false;

    fetchSmartMailboxes();

    const quint64 token = ++m_refreshToken;
    const qint64 prevAccountId = m_currentAccountId;
    const qint64 prevMailboxId = m_currentMailboxId;

    m_core->callAsync(
        QStringLiteral("list_accounts"),
        QJsonObject{},
        this,
        [this, token, prevAccountId, prevMailboxId](const QJsonValue &acctsVal, const QString &err) {
            if (token != m_refreshToken || !m_core || !m_core->isOpen()) return;
            if (!err.isEmpty()) {
                m_syncStatus = tr("Error: %1").arg(err);
                updateWindowTitleAndSummary();
                return;
            }

            const QJsonArray accounts = acctsVal.isArray()
                                            ? acctsVal.toArray()
                                            : acctsVal.toObject().value(QStringLiteral("accounts")).toArray();

            if (accounts.isEmpty()) {
                m_accounts = accounts;
                m_mailboxesByAccount.clear();
                m_syncStatuses.clear();
                m_sidebar->setAccountsAndMailboxes(m_accounts, m_mailboxesByAccount);
                m_drawer->sidebar()->setAccountsAndMailboxes(m_accounts, m_mailboxesByAccount);
                m_drawer->setAccountCount(0);
                m_currentAccountId = -1;
                m_currentMailboxId = -1;
                m_currentMailboxName = QStringLiteral("INBOX");
                m_currentMailboxUnread = 0;
                m_currentAccountName = QStringLiteral("Home");
                m_messageList->setMessages({});
                m_viewer->showEmpty(tr("Add an account in Settings to get started."));
                updateSyncFooter();
                return;
            }

            struct RefreshState {
                QJsonArray accounts;
                QHash<qint64, QJsonArray> mailboxes;
                QHash<qint64, QJsonObject> statuses;
                int pending = 0;
            };
            auto state = std::make_shared<RefreshState>();
            state->accounts = accounts;
            state->pending = accounts.size() * 2;

            auto finalizeIfDone = [this, token, prevAccountId, prevMailboxId, state]() {
                if (token != m_refreshToken) return;
                if (--state->pending > 0) return;

                m_accounts = state->accounts;
                m_mailboxesByAccount = state->mailboxes;
                m_syncStatuses = state->statuses;

                qint64 firstInboxAccountId = -1;
                qint64 firstInboxMailboxId = -1;
                QString firstInboxName;
                quint64 firstInboxUnread = 0;
                bool foundInbox = false;
                bool prevMailboxStillExists = (prevMailboxId == MailboxSidebar::kSmartFlaggedMailboxId);

                for (const QJsonValue &v : m_accounts) {
                    const qint64 acctId = v.toObject().value(QStringLiteral("id")).toInteger();
                    const QJsonArray mbs = m_mailboxesByAccount.value(acctId);
                    for (const QJsonValue &mv : mbs) {
                        const QJsonObject mo = mv.toObject();
                        const qint64 mbId = mo.value(QStringLiteral("id")).toInteger();
                        const QString mbName = mo.value(QStringLiteral("name")).toString();
                        const QString mbRole = mo.value(QStringLiteral("role")).toString();
                        const quint64 mbUnread = static_cast<quint64>(mo.value(QStringLiteral("unread")).toInteger());
                        if (acctId == prevAccountId && mbId == prevMailboxId) {
                            prevMailboxStillExists = true;
                            m_currentMailboxName = mbName;
                            m_currentMailboxUnread = mbUnread;
                        }
                        if (!foundInbox && (mbRole == QLatin1String("inbox") || firstInboxMailboxId <= 0)) {
                            firstInboxAccountId = acctId;
                            firstInboxMailboxId = mbId;
                            firstInboxName = mbName;
                            firstInboxUnread = mbUnread;
                            if (mbRole == QLatin1String("inbox")) {
                                foundInbox = true;
                            }
                        }
                    }
                }

                m_sidebar->setAccountsAndMailboxes(m_accounts, m_mailboxesByAccount);
                m_drawer->sidebar()->setAccountsAndMailboxes(m_accounts, m_mailboxesByAccount);
                m_drawer->setAccountCount(m_accounts.size());
                updateDockBadge();

                if (prevMailboxStillExists) {
                    m_currentAccountName = accountDisplayName(m_currentAccountId);
                } else if (m_currentMailboxId <= 0 && firstInboxMailboxId > 0) {
                    onMailboxSelected(firstInboxAccountId, firstInboxMailboxId, firstInboxName, firstInboxUnread);
                }

                updateSyncFooter();
                if (!m_sampleMode && !m_accounts.isEmpty() && !m_initialSyncDone) {
                    m_initialSyncDone = true;
                    for (const QJsonValue &v : m_accounts) {
                        const QJsonObject obj = v.toObject();
                        const qint64 acctId = obj.value(QStringLiteral("id")).toInteger();
                        if (acctId <= 0) continue;
                        const QJsonObject cfg = obj.value(QStringLiteral("config")).isObject()
                                                    ? obj.value(QStringLiteral("config")).toObject()
                                                    : obj;
                        const int syncSecs = cfg.value(QStringLiteral("sync_interval_secs")).toInt(120);
                        const QString kind = cfg.value(QStringLiteral("kind")).toString(QStringLiteral("imap"));
                        const bool imapPush = (kind == QLatin1String("imap")) && cfg.value(QStringLiteral("imap_push")).toBool(true);
                        if (syncSecs > 0 || imapPush) {
                            syncAccount(acctId);
                        }
                    }
                }
            };

            for (const QJsonValue &v : accounts) {
                const qint64 acctId = v.toObject().value(QStringLiteral("id")).toInteger();
                QJsonObject params;
                params.insert(QStringLiteral("account_id"), acctId);

                m_core->callAsync(
                    QStringLiteral("list_mailboxes"),
                    params,
                    this,
                    [acctId, state, finalizeIfDone](const QJsonValue &mbVal, const QString &mbErr) {
                        if (mbErr.isEmpty()) {
                            const QJsonArray mbs = mbVal.isArray()
                                                       ? mbVal.toArray()
                                                       : mbVal.toObject().value(QStringLiteral("mailboxes")).toArray();
                            state->mailboxes.insert(acctId, mbs);
                        }
                        finalizeIfDone();
                    });

                m_core->callAsync(
                    QStringLiteral("sync_status"),
                    params,
                    this,
                    [acctId, state, finalizeIfDone](const QJsonValue &stVal, const QString &stErr) {
                        if (stErr.isEmpty() && stVal.isObject()) {
                            state->statuses.insert(acctId, stVal.toObject());
                        }
                        finalizeIfDone();
                    });
            }
        });
}

void MainWindow::onCoreEvent(const QJsonObject &event) {
    const QString type = event.value(QStringLiteral("type")).toString();
    if (type == QLatin1String("sync_status_changed")) {
        const QJsonObject status = event.value(QStringLiteral("status")).toObject();
        const qint64 acctId = status.value(QStringLiteral("account_id")).toInteger();
        if (acctId > 0) {
            const QString prevPhase = m_syncStatuses.value(acctId).value(QStringLiteral("phase")).toString();
            const QString nextPhase = status.value(QStringLiteral("phase")).toString();
            const QDateTime now = QDateTime::currentDateTimeUtc();
            if (nextPhase == QLatin1String("syncing")) {
                if (prevPhase != QLatin1String("syncing") || !m_syncStartedAt.contains(acctId)) {
                    m_syncStartedAt.insert(acctId, now);
                    m_syncProgressEvents.insert(acctId, 0);
                }
            } else if (nextPhase == QLatin1String("idle") || nextPhase == QLatin1String("failed") || nextPhase == QLatin1String("stopped")) {
                if (nextPhase == QLatin1String("idle") && prevPhase == QLatin1String("syncing") && m_syncStartedAt.contains(acctId)) {
                    const qint64 elapsed = qMax<qint64>(3, m_syncStartedAt.value(acctId).secsTo(now));
                    m_lastSyncDurationSecs.insert(acctId, elapsed);
                }
                m_syncStartedAt.remove(acctId);
                m_syncProgressEvents.remove(acctId);
            }
            m_syncStatuses.insert(acctId, status);
        }
        updateSyncFooter();
    } else if (type == QLatin1String("accounts_changed") || type == QLatin1String("mailboxes_changed")) {
        if (type == QLatin1String("mailboxes_changed")) {
            const qint64 acctId = event.value(QStringLiteral("account_id")).toInteger();
            if (acctId > 0 && m_syncStartedAt.contains(acctId)) {
                m_syncProgressEvents[acctId] = m_syncProgressEvents.value(acctId, 0) + 1;
            } else {
                for (auto it = m_syncStartedAt.constBegin(); it != m_syncStartedAt.constEnd(); ++it) {
                    m_syncProgressEvents[it.key()] = m_syncProgressEvents.value(it.key(), 0) + 1;
                }
            }
        }
        refreshFromCore();
    } else if (type == QLatin1String("messages_changed") || type == QLatin1String("new_mail")) {
        const qint64 mbId = event.value(QStringLiteral("mailbox_id")).toInteger();
        qint64 acctId = event.value(QStringLiteral("account_id")).toInteger();
        if (acctId <= 0 && mbId > 0) {
            for (auto it = m_mailboxesByAccount.constBegin(); it != m_mailboxesByAccount.constEnd(); ++it) {
                for (const QJsonValue &mv : it.value()) {
                    if (mv.toObject().value(QStringLiteral("id")).toInteger() == mbId) {
                        acctId = it.key();
                        break;
                    }
                }
                if (acctId > 0) break;
            }
        }
        if (acctId > 0 && m_syncStartedAt.contains(acctId)) {
            m_syncProgressEvents[acctId] = m_syncProgressEvents.value(acctId, 0) + 1;
            updateSyncFooter();
        }
        if (mbId == m_currentMailboxId && m_currentMailboxId > 0) {
            onMailboxSelected(m_currentAccountId, m_currentMailboxId, m_currentMailboxName, m_currentMailboxUnread);
        }
        refreshMailboxesQuietly();
    } else if (type == QLatin1String("smart_mailboxes_changed")) {
        fetchSmartMailboxes();
        if (m_currentMailboxId == MailboxSidebar::kSmartFlaggedMailboxId) {
            onMailboxSelected(-1, MailboxSidebar::kSmartFlaggedMailboxId, QStringLiteral("Flagged"), m_currentMailboxUnread);
        }
    }
}

void MainWindow::onMailboxSelected(qint64 accountId, qint64 mailboxId, const QString &name, quint64 unread) {
    const bool sameMailbox = (accountId == m_currentAccountId && mailboxId == m_currentMailboxId);
    if (!sameMailbox) {
        m_pendingSelectRowAfterReload = -1;
    }
    m_currentAccountId = accountId;
    m_currentMailboxId = mailboxId;
    m_currentMailboxName = name;
    m_currentMailboxUnread = unread;

    if (mailboxId == MailboxSidebar::kSmartFlaggedMailboxId) {
        m_currentAccountName = tr("Smart Mailboxes");
        m_messageList->setShowRecipientColumn(false);
        m_messageList->setSpamMailbox(false);
        updateWindowTitleAndSummary();
        if (ThemeManager::instance().settings().theme == ThemeChoice::UltraModern) {
            rebuildToolbar();
        }
        if (m_sampleMode || !m_core || !m_core->isOpen()) return;

        const quint64 token = ++m_listLoadToken;
        QJsonObject params;
        params.insert(QStringLiteral("kind"), QStringLiteral("flagged"));
        params.insert(QStringLiteral("sort"), QStringLiteral("date_descending"));
        params.insert(QStringLiteral("offset"), 0);
        params.insert(QStringLiteral("limit"), 500);
        m_core->callAsync(
            QStringLiteral("smart_mailbox_window"),
            params,
            this,
            [this, token, sameMailbox](const QJsonValue &res, const QString &err) {
                if (token != m_listLoadToken) return;
                if (!err.isEmpty() || !res.isArray()) return;

                const QJsonArray arr = res.toArray();
                QVector<MessageRow> rows;
                rows.reserve(arr.size());
                m_seenByMessageId.clear();
                m_flaggedByMessageId.clear();
                int num = 1;
                for (const QJsonValue &v : arr) {
                    const QJsonObject summary = v.toObject().value(QStringLiteral("summary")).toObject();
                    const MessageRow r = parseMessageSummary(summary, num++);
                    m_seenByMessageId.insert(r.id, r.seen);
                    m_flaggedByMessageId.insert(r.id, r.flagged);
                    rows.push_back(r);
                }
                const bool preserveSel = sameMailbox && m_pendingSelectRowAfterReload < 0;
                m_messageList->setMessages(rows, preserveSel);
                if (m_pendingSelectRowAfterReload >= 0) {
                    const int targetRow = m_pendingSelectRowAfterReload;
                    m_pendingSelectRowAfterReload = -1;
                    if (!rows.isEmpty()) {
                        m_messageList->selectRowAt(targetRow);
                    } else {
                        m_viewer->showEmpty(tr("No flagged messages."));
                    }
                    setActivePane(ActivePane::List);
                    m_messageList->focusList();
                }
                updateWindowTitleAndSummary();
            });
        return;
    }

    m_currentAccountName = accountDisplayName(accountId);

    QString mbRole;
    const QJsonArray acctMbs = m_mailboxesByAccount.value(accountId);
    for (const QJsonValue &mv : acctMbs) {
        const QJsonObject mo = mv.toObject();
        if (mo.value(QStringLiteral("id")).toInteger() == mailboxId) {
            mbRole = mo.value(QStringLiteral("role")).toString().trimmed().toLower();
            break;
        }
    }
    const QString lowerName = name.trimmed().toLower();
    const bool isSentOrDrafts =
        mbRole == QLatin1String("sent") || mbRole == QLatin1String("drafts") ||
        lowerName == QLatin1String("sent") || lowerName == QLatin1String("sent items") ||
        lowerName == QLatin1String("sent mail") || lowerName == QLatin1String("drafts") ||
        lowerName.endsWith(QLatin1String("/sent")) || lowerName.endsWith(QLatin1String("/sent items")) ||
        lowerName.endsWith(QLatin1String("/drafts"));
    const qint64 customSpamId = configuredSpecialMailboxId(accountId, QStringLiteral("spam"));
    const bool isSpam =
        (customSpamId > 0 && mailboxId == customSpamId) ||
        mbRole == QLatin1String("junk") || mbRole == QLatin1String("spam") ||
        lowerName == QLatin1String("spam") || lowerName == QLatin1String("junk") ||
        lowerName.endsWith(QLatin1String("/spam")) || lowerName.endsWith(QLatin1String("/junk"));
    m_messageList->setShowRecipientColumn(isSentOrDrafts);
    m_messageList->setSpamMailbox(isSpam);

    updateWindowTitleAndSummary();
    if (ThemeManager::instance().settings().theme == ThemeChoice::UltraModern) {
        rebuildToolbar();
    }

    if (m_sampleMode || !m_core || !m_core->isOpen() || mailboxId <= 0) return;

    const quint64 token = ++m_listLoadToken;
    QJsonObject params;
    params.insert(QStringLiteral("mailbox_id"), mailboxId);
    params.insert(QStringLiteral("sort"), QStringLiteral("date_descending"));
    params.insert(QStringLiteral("offset"), 0);
    params.insert(QStringLiteral("limit"), 500);
    m_core->callAsync(
        QStringLiteral("message_window"),
        params,
        this,
        [this, token, sameMailbox](const QJsonValue &res, const QString &err) {
            if (token != m_listLoadToken) return;
            if (!err.isEmpty() || !res.isArray()) return;

            const QJsonArray arr = res.toArray();
            QVector<MessageRow> rows;
            rows.reserve(arr.size());
            m_seenByMessageId.clear();
            m_flaggedByMessageId.clear();
            int num = 1;
            for (const QJsonValue &v : arr) {
                const MessageRow r = parseMessageSummary(v.toObject(), num++);
                m_seenByMessageId.insert(r.id, r.seen);
                m_flaggedByMessageId.insert(r.id, r.flagged);
                rows.push_back(r);
            }
            const bool preserveSel = sameMailbox && m_pendingSelectRowAfterReload < 0;
            m_messageList->setMessages(rows, preserveSel);
            if (m_pendingSelectRowAfterReload >= 0) {
                const int targetRow = m_pendingSelectRowAfterReload;
                m_pendingSelectRowAfterReload = -1;
                if (!rows.isEmpty()) {
                    m_messageList->selectRowAt(targetRow);
                } else {
                    m_viewer->showEmpty(tr("No messages in this mailbox."));
                }
                setActivePane(ActivePane::List);
                m_messageList->focusList();
            }
            updateWindowTitleAndSummary();
        });
}

void MainWindow::onMessageSelected(qint64 messageId) {
    loadMessageBody(messageId, false);
}

void MainWindow::loadMessageBody(qint64 messageId, bool forceAllowRemote) {
    if (m_sampleMode || !m_core || !m_core->isOpen() || messageId <= 0) return;

    const quint64 token = ++m_bodyLoadToken;
    m_viewer->showEmpty(tr("Loading message..."));

    const bool acctAllowRemote = QSettings().value(
        QStringLiteral("accounts/allowRemoteImages_%1").arg(m_currentAccountId), false).toBool();

    QJsonObject params;
    params.insert(QStringLiteral("message_id"), messageId);
    params.insert(QStringLiteral("allow_remote_once"), forceAllowRemote || acctAllowRemote);
    m_core->callAsync(
        QStringLiteral("message_body"),
        params,
        this,
        [this, messageId, token](const QJsonValue &res, const QString &err) {
            if (token != m_bodyLoadToken) return;
            if (!err.isEmpty()) {
                m_viewer->showEmpty(tr("Could not load message: %1").arg(err));
                return;
            }
            if (!res.isObject()) return;

            const QJsonObject obj = res.toObject();
            ViewerMessage vm;
            vm.id = messageId;
            vm.subject = obj.value(QStringLiteral("subject")).toString();
            const QJsonArray fromArr = obj.value(QStringLiteral("from")).toArray();
            vm.fromDisplay = formatAddressList(fromArr);
            for (const QJsonValue &fv : fromArr) {
                if (fv.toObject().value(QStringLiteral("suspicious_name")).toBool(false)) {
                    vm.suspiciousFrom = true;
                    break;
                }
            }
            vm.toDisplay = formatAddressList(obj.value(QStringLiteral("to")).toArray());
            const QJsonValue dateVal = obj.value(QStringLiteral("date"));
            if (dateVal.isDouble()) {
                vm.dateDisplay = formatViewerDate(dateVal.toInteger());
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
                             isRiskyAttachmentFilename(info.filename);
                vm.attachments.push_back(info);
            }

            m_viewer->showMessage(vm);

            if (!m_seenByMessageId.value(messageId, true)) {
                m_seenByMessageId.insert(messageId, true);
                QJsonObject seenParams;
                seenParams.insert(QStringLiteral("message_id"), messageId);
                m_core->callAsync(QStringLiteral("mark_seen"), seenParams, this, nullptr);
            }
        });
}

void MainWindow::onSelectionChanged(int, quint64) {
    updateWindowTitleAndSummary();
}

void MainWindow::openMessageInNewWindow(qint64 messageId) {
    if (messageId <= 0) return;

    auto *win = new MessageWindow(m_core, messageId, m_customZoomPercent, nullptr, m_currentAccountId);
    connect(win, &MessageWindow::attachmentSaveRequested,
            this, &MainWindow::onSaveAttachment);
    connect(win, &MessageWindow::saveMessageRequested,
            this, &MainWindow::saveMessageAs);
    connect(win, &MessageWindow::messageActionRequested,
            this, [this](qint64 msgId, const QString &action) {
                if (!m_core || !m_core->isOpen()) {
                    return;
                }
                if (action == QLatin1String("forward")) {
                    QJsonObject params;
                    params.insert(QStringLiteral("message_id"), msgId);
                    params.insert(QStringLiteral("as_attachment"), false);
                    m_core->callAsync(
                        QStringLiteral("forward_draft"),
                        params,
                        this,
                        [this](const QJsonValue &res, const QString &err) {
                            if (!err.isEmpty() || !res.isObject()) {
                                openCompose();
                                return;
                            }
                            openCompose(res.toObject());
                        });
                } else if (action == QLatin1String("reply") || action == QLatin1String("reply_all")) {
                    QJsonObject params;
                    params.insert(QStringLiteral("message_id"), msgId);
                    params.insert(QStringLiteral("reply_all"), action == QLatin1String("reply_all"));
                    m_core->callAsync(
                        QStringLiteral("reply_draft"),
                        params,
                        this,
                        [this](const QJsonValue &res, const QString &err) {
                            if (!err.isEmpty() || !res.isObject()) {
                                openCompose();
                                return;
                            }
                            openCompose(res.toObject());
                        });
                } else if (action == QLatin1String("archive")) {
                    QJsonArray arr;
                    arr.append(msgId);
                    const qint64 customArchiveId = configuredSpecialMailboxId(m_currentAccountId, QStringLiteral("archive"));
                    QJsonObject params;
                    params.insert(QStringLiteral("action"), customArchiveId > 0 ? QStringLiteral("move") : QStringLiteral("archive"));
                    params.insert(QStringLiteral("message_ids"), arr);
                    params.insert(QStringLiteral("destination_mailbox_id"), customArchiveId > 0 ? QJsonValue(customArchiveId) : QJsonValue::Null);
                    params.insert(QStringLiteral("user_confirmed"), true);
                    m_core->callAsync(
                        QStringLiteral("perform_action"),
                        params,
                        this,
                        [this](const QJsonValue &, const QString &err) {
                            if (!err.isEmpty()) {
                                QMessageBox::warning(this, tr("Action Failed"), err);
                                return;
                            }
                            onMailboxSelected(m_currentAccountId, m_currentMailboxId, m_currentMailboxName, m_currentMailboxUnread);
                            if (m_currentAccountId > 0) {
                                syncAccount(m_currentAccountId);
                            }
                        });
                } else if (action == QLatin1String("flag") || action == QLatin1String("unflag")) {
                    QJsonArray arr;
                    arr.append(msgId);
                    QJsonObject params;
                    params.insert(QStringLiteral("action"), action);
                    params.insert(QStringLiteral("message_ids"), arr);
                    params.insert(QStringLiteral("destination_mailbox_id"), QJsonValue::Null);
                    params.insert(QStringLiteral("user_confirmed"), true);
                    m_core->callAsync(
                        QStringLiteral("perform_action"),
                        params,
                        this,
                        [this, msgId, action](const QJsonValue &, const QString &err) {
                            if (!err.isEmpty()) {
                                QMessageBox::warning(this, tr("Action Failed"), err);
                                return;
                            }
                            m_flaggedByMessageId.insert(msgId, action == QLatin1String("flag"));
                            onMailboxSelected(m_currentAccountId, m_currentMailboxId, m_currentMailboxName, m_currentMailboxUnread);
                        });
                } else if (action == QLatin1String("delete")) {
                    QJsonArray arr;
                    arr.append(msgId);
                    QJsonObject params;
                    params.insert(QStringLiteral("action"), QStringLiteral("delete"));
                    params.insert(QStringLiteral("message_ids"), arr);
                    params.insert(QStringLiteral("destination_mailbox_id"), QJsonValue::Null);
                    params.insert(QStringLiteral("user_confirmed"), true);
                    m_core->callAsync(
                        QStringLiteral("perform_action"),
                        params,
                        this,
                        [this](const QJsonValue &, const QString &err) {
                            if (!err.isEmpty()) {
                                QMessageBox::warning(this, tr("Action Failed"), err);
                                return;
                            }
                            onMailboxSelected(m_currentAccountId, m_currentMailboxId, m_currentMailboxName, m_currentMailboxUnread);
                            if (m_currentAccountId > 0) {
                                syncAccount(m_currentAccountId);
                            }
                        });
                }
            });

    win->show();
    win->raise();
    win->activateWindow();
}

void MainWindow::onKeyCommand(const QString &cmd) {
    if (cmd == QLatin1String("next")) m_messageList->selectNext();
    else if (cmd == QLatin1String("prev")) m_messageList->selectPrevious();
    else if (cmd == QLatin1String("delete")) triggerMessageAction(QStringLiteral("delete"));
    else if (cmd == QLatin1String("reply")) triggerMessageAction(QStringLiteral("reply"));
    else if (cmd == QLatin1String("reply_all")) triggerMessageAction(QStringLiteral("reply_all"));
    else if (cmd == QLatin1String("forward")) triggerMessageAction(QStringLiteral("forward"));
    else if (cmd == QLatin1String("compose")) openCompose();
    else if (cmd == QLatin1String("archive")) triggerMessageAction(QStringLiteral("archive"));
    else if (cmd == QLatin1String("move")) triggerMessageAction(QStringLiteral("move"));
    else if (cmd == QLatin1String("not_spam")) triggerMessageAction(QStringLiteral("not_spam"));
    else if (cmd == QLatin1String("flag")) toggleFlag();
    else if (cmd == QLatin1String("save_as")) saveSelectedMessageAs();
    else if (cmd == QLatin1String("print")) printSelectedMessage();
}

void MainWindow::onSaveAttachment(qint64 messageId, int attachmentIndex, const QString &filename) {
    if (!m_core || !m_core->isOpen()) return;

    QString err;
    const AttachmentData data = m_core->attachmentData(messageId, static_cast<uint32_t>(attachmentIndex), &err);
    if (!err.isEmpty() || !data.ok) {
        QMessageBox::warning(this, tr("Save Attachment Failed"), err.isEmpty() ? tr("Unknown error") : err);
        return;
    }

    const QString effectiveName = filename.trimmed().isEmpty()
                                      ? (data.filename.trimmed().isEmpty() ? QStringLiteral("attachment") : data.filename.trimmed())
                                      : filename.trimmed();

    // Consult the authoritative Rust core risk classifier before saving.
    bool risky = isRiskyAttachmentFilename(effectiveName);
    {
        QJsonObject riskParams;
        riskParams.insert(QStringLiteral("filename"), effectiveName);
        riskParams.insert(QStringLiteral("content_type"), data.mimeType);
        QString riskErr;
        const QJsonValue riskRes = m_core->call(QStringLiteral("is_risky_attachment"), riskParams, &riskErr);
        if (riskErr.isEmpty() && riskRes.isObject()) {
            risky = risky || riskRes.toObject().value(QStringLiteral("risky")).toBool(false);
        }
    }

    if (risky) {
        QMessageBox warn(this);
        warn.setIcon(QMessageBox::Warning);
        warn.setWindowTitle(tr("Potentially Unsafe Attachment"));
        warn.setText(tr("“%1” is an executable, script, macro document or active file.").arg(effectiveName));
        warn.setInformativeText(tr("Opening files of this type from an email can run code or install malware on your computer. Only save it if you trust the sender and expected this file."));
        QPushButton *saveAnyway = warn.addButton(tr("Save Anyway"), QMessageBox::DestructiveRole);
        QPushButton *cancelBtn = warn.addButton(QMessageBox::Cancel);
        warn.setDefaultButton(cancelBtn);
        warn.exec();
        if (warn.clickedButton() != static_cast<QAbstractButton *>(saveAnyway)) {
            return;
        }
    }

    QSettings qs;
    QString baseDir = qs.value(QStringLiteral("general/attachmentsDir")).toString().trimmed();
    if (baseDir.isEmpty() || !QDir(baseDir).exists()) {
        baseDir = QStandardPaths::writableLocation(QStandardPaths::DownloadLocation);
    }
    const QString initialPath = baseDir.isEmpty() ? effectiveName : QDir(baseDir).filePath(effectiveName);
    const QString dest = QFileDialog::getSaveFileName(this, tr("Save Attachment"), initialPath);
    if (dest.isEmpty()) return;

    // Atomic write so a partial file is never left behind, then apply OS quarantine.
    QSaveFile file(dest);
    if (!file.open(QIODevice::WriteOnly)) {
        QMessageBox::warning(this, tr("Save Attachment Failed"), file.errorString());
        return;
    }
    if (file.write(data.data) != data.data.size() || !file.commit()) {
        QMessageBox::warning(this, tr("Save Attachment Failed"), file.errorString());
        return;
    }

    QString qErr;
    if (!applyMacQuarantineToFile(dest, &qErr)) {
        QFile::remove(dest);
        QMessageBox::warning(
            this,
            tr("Security Quarantine Failed"),
            tr("The attachment was removed because Posthutch+ could not mark it with the system download quarantine attribute:\n\n%1")
                .arg(qErr));
        return;
    }
}

void MainWindow::openPreferences(int tabIndex) {
    if (!m_prefsDialog) {
        m_prefsDialog = new PreferencesDialog(m_core, this);
        connect(m_prefsDialog, &PreferencesDialog::messageZoomChanged, this, [this](int zoomPercent) {
            m_customZoomPercent = zoomPercent;
            const int resolved = (zoomPercent > 0) ? zoomPercent : ThemeManager::instance().settings().viewerZoomPercent();
            m_viewer->setZoomPercent(resolved);
        });
        connect(m_prefsDialog, &PreferencesDialog::accountsChanged, this, [this]() {
            refreshFromCore();
            if (m_sampleMode || !m_core || !m_core->isOpen()) return;
            m_core->callAsync(
                QStringLiteral("list_accounts"),
                QJsonObject(),
                this,
                [this](const QJsonValue &val, const QString &err) {
                    if (!err.isEmpty()) return;
                    const QJsonArray accounts = val.isArray()
                                                    ? val.toArray()
                                                    : val.toObject().value(QStringLiteral("accounts")).toArray();
                    for (const QJsonValue &v : accounts) {
                        const QJsonObject obj = v.toObject();
                        const qint64 acctId = obj.value(QStringLiteral("id")).toInteger();
                        if (acctId <= 0) continue;
                        const QJsonObject cfg = obj.value(QStringLiteral("config")).isObject()
                                                    ? obj.value(QStringLiteral("config")).toObject()
                                                    : obj;
                        const int syncSecs = cfg.value(QStringLiteral("sync_interval_secs")).toInt(120);
                        const QString kind = cfg.value(QStringLiteral("kind")).toString(QStringLiteral("imap"));
                        const bool imapPush = (kind == QLatin1String("imap")) && cfg.value(QStringLiteral("imap_push")).toBool(true);
                        if (!(syncSecs > 0 || imapPush)) continue;
                        const bool hasStatus = m_syncStatuses.contains(acctId);
                        const QString phase = m_syncStatuses.value(acctId).value(QStringLiteral("phase")).toString();
                        if (!hasStatus || phase == QLatin1String("stopped")) {
                            syncAccount(acctId);
                        }
                    }
                });
        });
    }
    m_prefsDialog->selectTab(tabIndex);
    m_prefsDialog->refreshAccounts();
    m_prefsDialog->show();
    m_prefsDialog->raise();
    m_prefsDialog->activateWindow();
}

void MainWindow::openSyncActivityDialog() {
    if (!m_syncActivityDialog) {
        m_syncActivityDialog = new SyncActivityDialog(this);
        connect(m_syncActivityDialog, &SyncActivityDialog::syncAllRequested, this, &MainWindow::triggerSync);
        connect(m_syncActivityDialog, &SyncActivityDialog::stopAllRequested, this, &MainWindow::stopAllSync);
    }
    m_syncActivityDialog->applyTheme();
    m_syncActivityDialog->show();
    updateSyncFooter();
    m_syncActivityDialog->raise();
    m_syncActivityDialog->activateWindow();
}

void MainWindow::openCompose(const QJsonObject &draft) {
    auto *dlg = new ComposeDialog(m_core, m_currentAccountId, draft, m_accounts, this);
    dlg->setAttribute(Qt::WA_DeleteOnClose);
    dlg->show();
}

void MainWindow::syncAccount(qint64 accountId) {
    if (!m_core || !m_core->isOpen() || accountId <= 0) return;
    m_syncStartedAt.insert(accountId, QDateTime::currentDateTimeUtc());
    m_syncProgressEvents.insert(accountId, 0);
    QJsonObject pending = m_syncStatuses.value(accountId);
    pending.insert(QStringLiteral("account_id"), accountId);
    pending.insert(QStringLiteral("phase"), QStringLiteral("syncing"));
    m_syncStatuses.insert(accountId, pending);
    updateSyncFooter();

    QJsonObject params;
    params.insert(QStringLiteral("account_id"), accountId);
    m_core->callAsync(
        QStringLiteral("sync_now"),
        params,
        this,
        [this, accountId](const QJsonValue &, const QString &err) {
            if (!err.isEmpty()) {
                m_syncStartedAt.remove(accountId);
                m_syncProgressEvents.remove(accountId);
                QJsonObject failed = m_syncStatuses.value(accountId);
                failed.insert(QStringLiteral("account_id"), accountId);
                failed.insert(QStringLiteral("phase"), QStringLiteral("failed"));
                failed.insert(QStringLiteral("failure"), err);
                m_syncStatuses.insert(accountId, failed);
                updateSyncFooter();
            }
        });
}

void MainWindow::triggerSync() {
    if (!m_core || !m_core->isOpen()) return;
    if (m_accounts.isEmpty()) {
        m_syncStatus = tr("No accounts configured");
        updateWindowTitleAndSummary();
        return;
    }

    const QDateTime now = QDateTime::currentDateTimeUtc();
    int count = 0;
    for (const QJsonValue &v : m_accounts) {
        const qint64 acctId = v.toObject().value(QStringLiteral("id")).toInteger();
        if (acctId <= 0) continue;
        ++count;
        m_syncStartedAt.insert(acctId, now);
        m_syncProgressEvents.insert(acctId, 0);
        QJsonObject pending = m_syncStatuses.value(acctId);
        pending.insert(QStringLiteral("account_id"), acctId);
        pending.insert(QStringLiteral("phase"), QStringLiteral("syncing"));
        m_syncStatuses.insert(acctId, pending);
        QJsonObject params;
        params.insert(QStringLiteral("account_id"), acctId);
        m_core->callAsync(
            QStringLiteral("sync_now"),
            params,
            this,
            [this, acctId](const QJsonValue &, const QString &err) {
                if (!err.isEmpty()) {
                    m_syncStartedAt.remove(acctId);
                    m_syncProgressEvents.remove(acctId);
                    QJsonObject failed = m_syncStatuses.value(acctId);
                    failed.insert(QStringLiteral("account_id"), acctId);
                    failed.insert(QStringLiteral("phase"), QStringLiteral("failed"));
                    failed.insert(QStringLiteral("failure"), err);
                    m_syncStatuses.insert(acctId, failed);
                    updateSyncFooter();
                }
            });
    }

    if (count > 0) {
        updateSyncFooter();
    }
}

void MainWindow::stopAllSync() {
    if (!m_core || !m_core->isOpen()) return;

    QVector<qint64> targetIds;
    for (auto it = m_syncStatuses.constBegin(); it != m_syncStatuses.constEnd(); ++it) {
        const qint64 acctId = it.key();
        if (acctId <= 0) continue;
        if (it.value().value(QStringLiteral("phase")).toString() == QLatin1String("syncing")) {
            targetIds.push_back(acctId);
        }
    }

    if (targetIds.isEmpty()) {
        for (const QJsonValue &v : m_accounts) {
            const qint64 acctId = v.toObject().value(QStringLiteral("id")).toInteger();
            if (acctId > 0 && !targetIds.contains(acctId)) {
                targetIds.push_back(acctId);
            }
        }
    }

    for (qint64 acctId : targetIds) {
        QJsonObject params;
        params.insert(QStringLiteral("account_id"), acctId);
        m_core->callAsync(
            QStringLiteral("stop_sync"),
            params,
            this,
            [](const QJsonValue &, const QString &) {});

        m_syncStartedAt.remove(acctId);
        m_syncProgressEvents.remove(acctId);

        QJsonObject stopped = m_syncStatuses.value(acctId);
        stopped.insert(QStringLiteral("account_id"), acctId);
        stopped.insert(QStringLiteral("phase"), QStringLiteral("stopped"));
        m_syncStatuses.insert(acctId, stopped);
    }

    if (!targetIds.isEmpty()) {
        updateSyncFooter();
    }
}

void MainWindow::renameAccount(qint64 accountId) {
    if (!m_core || !m_core->isOpen() || accountId <= 0) return;

    QJsonObject config;
    bool found = false;
    for (const QJsonValue &v : m_accounts) {
        const QJsonObject obj = v.toObject();
        if (obj.value(QStringLiteral("id")).toInteger() == accountId) {
            config = obj.value(QStringLiteral("config")).toObject();
            found = true;
            break;
        }
    }
    if (!found) return;

    const QString currentName = config.value(QStringLiteral("account_name")).toString().trimmed();
    bool ok = false;
    const QString newName = QInputDialog::getText(
        this,
        tr("Rename Account"),
        tr("Account name:"),
        QLineEdit::Normal,
        currentName.isEmpty() ? config.value(QStringLiteral("email")).toString() : currentName,
        &ok).trimmed();
    if (!ok || newName.isEmpty() || newName == currentName) return;

    config.insert(QStringLiteral("account_name"), newName);
    QJsonObject params;
    params.insert(QStringLiteral("account_id"), accountId);
    params.insert(QStringLiteral("config"), config);
    m_core->callAsync(
        QStringLiteral("update_account"),
        params,
        this,
        [this](const QJsonValue &, const QString &err) {
            if (!err.isEmpty()) {
                QMessageBox::warning(this, tr("Rename Account Failed"), err);
                return;
            }
            refreshFromCore();
        });
}

void MainWindow::triggerMessageAction(const QString &action) {
    const auto ids = m_messageList->selectedMessageIds();
    if (action == QLatin1String("reply") || action == QLatin1String("reply_all") || action == QLatin1String("forward")) {
        if (ids.isEmpty() || !m_core || !m_core->isOpen()) {
            openCompose();
            return;
        }
        const qint64 msgId = ids.first();
        if (action == QLatin1String("forward")) {
            QJsonObject params;
            params.insert(QStringLiteral("message_id"), msgId);
            params.insert(QStringLiteral("as_attachment"), false);
            m_core->callAsync(
                QStringLiteral("forward_draft"),
                params,
                this,
                [this](const QJsonValue &res, const QString &err) {
                    if (!err.isEmpty() || !res.isObject()) {
                        openCompose();
                        return;
                    }
                    openCompose(res.toObject());
                });
        } else {
            QJsonObject params;
            params.insert(QStringLiteral("message_id"), msgId);
            params.insert(QStringLiteral("reply_all"), action == QLatin1String("reply_all"));
            m_core->callAsync(
                QStringLiteral("reply_draft"),
                params,
                this,
                [this](const QJsonValue &res, const QString &err) {
                    if (!err.isEmpty() || !res.isObject()) {
                        openCompose();
                        return;
                    }
                    openCompose(res.toObject());
                });
        }
        return;
    }

    if (ids.isEmpty() || !m_core || !m_core->isOpen()) return;

    QString actualAction = action;
    QJsonValue destMailboxId = QJsonValue::Null;
    if (action == QLatin1String("archive")) {
        const qint64 customArchiveId = configuredSpecialMailboxId(m_currentAccountId, QStringLiteral("archive"));
        if (customArchiveId > 0) {
            actualAction = QStringLiteral("move");
            destMailboxId = customArchiveId;
        }
    } else if (action == QLatin1String("delete")) {
        const qint64 customTrashId = configuredSpecialMailboxId(m_currentAccountId, QStringLiteral("trash"));
        if (customTrashId > 0 && customTrashId != m_currentMailboxId) {
            actualAction = QStringLiteral("move");
            destMailboxId = customTrashId;
        }
    } else if (action == QLatin1String("not_spam")) {
        const QJsonArray mbs = m_mailboxesByAccount.value(m_currentAccountId);
        qint64 inboxId = -1;
        for (const QJsonValue &mv : mbs) {
            const QJsonObject mo = mv.toObject();
            const QString mrole = mo.value(QStringLiteral("role")).toString().trimmed().toLower();
            const QString mname = mo.value(QStringLiteral("name")).toString().trimmed().toLower();
            if (mrole == QLatin1String("inbox") || mname == QLatin1String("inbox")) {
                inboxId = mo.value(QStringLiteral("id")).toInteger();
                break;
            }
        }
        if (inboxId <= 0) {
            QMessageBox::information(this, tr("Mark as Not Spam"), tr("No Inbox folder found for this account."));
            return;
        }
        actualAction = QStringLiteral("move");
        destMailboxId = inboxId;
    } else if (action == QLatin1String("move")) {
        const QJsonArray mbs = m_mailboxesByAccount.value(m_currentAccountId);
        QStringList labels;
        QVector<qint64> mbIds;
        for (const QJsonValue &mv : mbs) {
            const QJsonObject mo = mv.toObject();
            const qint64 mid = mo.value(QStringLiteral("id")).toInteger();
            const QString mname = mo.value(QStringLiteral("name")).toString();
            if (mid > 0 && mid != m_currentMailboxId && !mname.isEmpty()) {
                labels.append(mname);
                mbIds.append(mid);
            }
        }
        if (labels.isEmpty()) {
            QMessageBox::information(this, tr("Move Message"), tr("No other folders available in this account."));
            return;
        }
        bool ok = false;
        const QString chosen = QInputDialog::getItem(this, tr("Move Message"), tr("Destination folder:"), labels, 0, false, &ok);
        if (!ok) return;
        const int idx = labels.indexOf(chosen);
        if (idx < 0 || idx >= mbIds.size()) return;
        destMailboxId = mbIds.at(idx);
    }

    QJsonArray arr;
    for (qint64 id : ids) arr.append(id);
    QJsonObject params;
    params.insert(QStringLiteral("action"), actualAction);
    params.insert(QStringLiteral("message_ids"), arr);
    params.insert(QStringLiteral("destination_mailbox_id"), destMailboxId);
    params.insert(QStringLiteral("user_confirmed"), true);

    const int rowBeforeAction = m_messageList->currentRow();
    const bool advanceSelection =
        (actualAction == QLatin1String("delete") ||
         actualAction == QLatin1String("archive") ||
         actualAction == QLatin1String("move"));

    const bool syncImmediately = (action == QLatin1String("delete"));
    const qint64 acctIdForSync = m_currentAccountId;

    m_core->callAsync(
        QStringLiteral("perform_action"),
        params,
        this,
        [this, rowBeforeAction, advanceSelection, syncImmediately, acctIdForSync](const QJsonValue &, const QString &err) {
            if (!err.isEmpty()) {
                QMessageBox::warning(this, tr("Action Failed"), err);
                return;
            }
            if (advanceSelection && rowBeforeAction >= 0) {
                m_pendingSelectRowAfterReload = rowBeforeAction;
            }
            onMailboxSelected(m_currentAccountId, m_currentMailboxId, m_currentMailboxName, m_currentMailboxUnread);
            if (syncImmediately && acctIdForSync > 0) {
                syncAccount(acctIdForSync);
            }
        });
}

void MainWindow::toggleFlag() {
    const auto ids = m_messageList->selectedMessageIds();
    if (ids.isEmpty() || !m_core || !m_core->isOpen()) return;

    bool allFlagged = true;
    for (qint64 id : ids) {
        if (!m_flaggedByMessageId.value(id, false)) {
            allFlagged = false;
            break;
        }
    }
    triggerMessageAction(allFlagged ? QStringLiteral("unflag") : QStringLiteral("flag"));
}

void MainWindow::printSelectedMessage() {
    if (m_viewer && m_viewer->hasMessage()) {
        m_viewer->printMessage();
    }
}

void MainWindow::saveSelectedMessageAs() {
    if (m_viewer && m_viewer->hasMessage()) {
        saveMessageAs(m_viewer->currentMessageId(), m_viewer->currentSubject());
        return;
    }
    const auto ids = m_messageList ? m_messageList->selectedMessageIds() : QVector<qint64>{};
    if (!ids.isEmpty()) {
        saveMessageAs(ids.first(), QString());
    }
}

void MainWindow::saveMessageAs(qint64 messageId, const QString &subjectHint) {
    if (!m_core || !m_core->isOpen() || messageId <= 0) {
        return;
    }

    QString safeName;
    safeName.reserve(subjectHint.size());
    for (const QChar ch : subjectHint) {
        const ushort code = ch.unicode();
        if (code < 0x20 || code == 0x7f ||
            ch == QLatin1Char('/') || ch == QLatin1Char('\\') ||
            ch == QLatin1Char(':') || ch == QLatin1Char('*') ||
            ch == QLatin1Char('?') || ch == QLatin1Char('"') ||
            ch == QLatin1Char('<') || ch == QLatin1Char('>') ||
            ch == QLatin1Char('|')) {
            safeName.append(QLatin1Char(' '));
        } else {
            safeName.append(ch);
        }
    }
    safeName = safeName.simplified();
    while (safeName.endsWith(QLatin1Char('.'))) {
        safeName.chop(1);
    }
    if (safeName.isEmpty()) {
        safeName = QStringLiteral("message");
    }

    QString defaultDir = QStandardPaths::writableLocation(QStandardPaths::DownloadLocation);
    if (defaultDir.isEmpty()) {
        defaultDir = QDir::homePath();
    }

    QString selectedFilter;
    const QString chosenPath = QFileDialog::getSaveFileName(
        this,
        tr("Save Message As"),
        defaultDir + QLatin1Char('/') + safeName + QStringLiteral(".eml"),
        tr("Email Message (*.eml);;Outlook Message (*.msg)"),
        &selectedFilter);
    if (chosenPath.isEmpty()) {
        return;
    }

    QString finalPath = chosenPath;
    QString format;
    if (finalPath.endsWith(QLatin1String(".msg"), Qt::CaseInsensitive) ||
        (!finalPath.endsWith(QLatin1String(".eml"), Qt::CaseInsensitive) &&
         selectedFilter.contains(QLatin1String(".msg"), Qt::CaseInsensitive))) {
        format = QStringLiteral("msg");
        if (!finalPath.endsWith(QLatin1String(".msg"), Qt::CaseInsensitive)) {
            finalPath += QStringLiteral(".msg");
        }
    } else {
        format = QStringLiteral("eml");
        if (!finalPath.endsWith(QLatin1String(".eml"), Qt::CaseInsensitive)) {
            finalPath += QStringLiteral(".eml");
        }
    }

    QJsonObject params;
    params.insert(QStringLiteral("message_id"), messageId);
    params.insert(QStringLiteral("format"), format);

    m_core->callAsync(
        QStringLiteral("export_message"),
        params,
        this,
        [this, finalPath](const QJsonValue &res, const QString &err) {
            if (!err.isEmpty()) {
                QMessageBox::warning(this, tr("Save Message Failed"), err);
                return;
            }
            if (!res.isObject()) {
                QMessageBox::warning(this, tr("Save Message Failed"), tr("Unexpected response from mail core."));
                return;
            }
            const QString b64 = res.toObject().value(QStringLiteral("bytes_base64")).toString();
            const QByteArray bytes = QByteArray::fromBase64(b64.toLatin1());
            if (bytes.isEmpty() && !b64.isEmpty()) {
                QMessageBox::warning(this, tr("Save Message Failed"), tr("Failed to decode exported message data."));
                return;
            }

            bool saved = false;
            QString writeErr;
            QSaveFile saveFile(finalPath);
            if (saveFile.open(QIODevice::WriteOnly)) {
                if (saveFile.write(bytes) == bytes.size() && saveFile.commit()) {
                    saved = true;
                } else {
                    writeErr = saveFile.errorString();
                    saveFile.cancelWriting();
                }
            } else {
                QFile file(finalPath);
                if (file.open(QIODevice::WriteOnly)) {
                    if (file.write(bytes) == bytes.size()) {
                        saved = true;
                    } else {
                        writeErr = file.errorString();
                    }
                    file.close();
                } else {
                    writeErr = file.errorString();
                }
            }

            if (!saved) {
                QMessageBox::warning(this, tr("Save Message Failed"), writeErr);
                return;
            }

            m_syncStatus = tr("Saved message to %1").arg(QFileInfo(finalPath).fileName());
            updateWindowTitleAndSummary();
        });
}

void MainWindow::runSearch() {
    if (!m_core || !m_core->isOpen()) return;
    const QString q = m_searchEdit ? m_searchEdit->text().trimmed() : m_searchQuery.trimmed();
    if (q.isEmpty()) {
        onMailboxSelected(m_currentAccountId, m_currentMailboxId, m_currentMailboxName, m_currentMailboxUnread);
        return;
    }

    const quint64 token = ++m_listLoadToken;
    QJsonObject params;
    if (m_scopeCombo && m_scopeCombo->currentIndex() == 0 && m_currentMailboxId > 0) {
        QJsonObject mbObj;
        mbObj.insert(QStringLiteral("mailbox_id"), m_currentMailboxId);
        QJsonObject scopeObj;
        scopeObj.insert(QStringLiteral("mailbox"), mbObj);
        params.insert(QStringLiteral("scope"), scopeObj);
    } else {
        params.insert(QStringLiteral("scope"), QStringLiteral("everywhere"));
    }
    params.insert(QStringLiteral("query"), q);
    params.insert(QStringLiteral("offset"), 0);
    params.insert(QStringLiteral("limit"), 200);

    m_core->callAsync(
        QStringLiteral("search_window"),
        params,
        this,
        [this, token](const QJsonValue &res, const QString &err) {
            if (token != m_listLoadToken) return;
            if (!err.isEmpty() || !res.isArray()) return;

            const QJsonArray arr = res.toArray();
            QVector<MessageRow> rows;
            rows.reserve(arr.size());
            m_seenByMessageId.clear();
            m_flaggedByMessageId.clear();
            int num = 1;
            for (const QJsonValue &v : arr) {
                const QJsonObject hit = v.toObject();
                const QJsonObject summary = hit.value(QStringLiteral("summary")).toObject();
                const MessageRow r = parseMessageSummary(summary, num++);
                m_seenByMessageId.insert(r.id, r.seen);
                m_flaggedByMessageId.insert(r.id, r.flagged);
                rows.push_back(r);
            }
            m_messageList->setMessages(rows, m_pendingSelectRowAfterReload < 0);
            if (m_pendingSelectRowAfterReload >= 0) {
                const int targetRow = m_pendingSelectRowAfterReload;
                m_pendingSelectRowAfterReload = -1;
                if (!rows.isEmpty()) {
                    m_messageList->selectRowAt(targetRow);
                } else {
                    m_viewer->showEmpty(tr("No messages in this mailbox."));
                }
                setActivePane(ActivePane::List);
                m_messageList->focusList();
            }
            updateWindowTitleAndSummary();
        });
}

void MainWindow::addFolder() {
    if (!m_core || !m_core->isOpen() || m_currentAccountId <= 0) return;
    bool ok = false;
    const QString name = QInputDialog::getText(this, tr("New Folder"), tr("Folder name:"), QLineEdit::Normal, {}, &ok).trimmed();
    if (!ok || name.isEmpty()) return;

    QJsonObject params;
    params.insert(QStringLiteral("account_id"), m_currentAccountId);
    params.insert(QStringLiteral("name"), name);
    m_core->callAsync(
        QStringLiteral("create_mailbox"),
        params,
        this,
        [this](const QJsonValue &, const QString &err) {
            if (!err.isEmpty()) {
                QMessageBox::warning(this, tr("Create Folder Failed"), err);
                return;
            }
            refreshFromCore();
        });
}

void MainWindow::deleteFolder() {
    if (!m_core || !m_core->isOpen() || m_currentMailboxId <= 0) return;
    if (QMessageBox::question(this, tr("Delete Folder"),
                              tr("Delete folder \"%1\"?").arg(m_currentMailboxName)) != QMessageBox::Yes) {
        return;
    }
    QJsonObject params;
    params.insert(QStringLiteral("mailbox_id"), m_currentMailboxId);
    m_core->callAsync(
        QStringLiteral("delete_mailbox"),
        params,
        this,
        [this](const QJsonValue &, const QString &err) {
            if (!err.isEmpty()) {
                QMessageBox::warning(this, tr("Delete Folder Failed"), err);
                return;
            }
            refreshFromCore();
        });
}

qint64 MainWindow::configuredSpecialMailboxId(qint64 accountId, const QString &kind) const {
    if (accountId <= 0 || kind.isEmpty()) {
        return -1;
    }
    const qint64 id = QSettings().value(
        QStringLiteral("accounts/%1Mailbox_%2").arg(kind).arg(accountId), 0).toLongLong();
    if (id <= 0) {
        return -1;
    }
    const QJsonArray mbs = m_mailboxesByAccount.value(accountId);
    for (const QJsonValue &mv : mbs) {
        if (mv.toObject().value(QStringLiteral("id")).toInteger() == id) {
            return id;
        }
    }
    return -1;
}

void MainWindow::emptyFolderByRole(const QString &role) {
    const QString targetRole = role.trimmed().toLower();
    const bool isTrash = (targetRole == QLatin1String("trash"));
    const QJsonArray mbs = m_mailboxesByAccount.value(m_currentAccountId);
    const qint64 configuredId = configuredSpecialMailboxId(
        m_currentAccountId, isTrash ? QStringLiteral("trash") : QStringLiteral("spam"));
    if (configuredId > 0) {
        for (const QJsonValue &mv : mbs) {
            const QJsonObject mo = mv.toObject();
            if (mo.value(QStringLiteral("id")).toInteger() == configuredId) {
                emptyMailbox(m_currentAccountId, configuredId, mo.value(QStringLiteral("name")).toString());
                return;
            }
        }
    }
    for (const QJsonValue &mv : mbs) {
        const QJsonObject mo = mv.toObject();
        const qint64 mbId = mo.value(QStringLiteral("id")).toInteger();
        const QString mbName = mo.value(QStringLiteral("name")).toString();
        const QString mbRole = mo.value(QStringLiteral("role")).toString().trimmed().toLower();
        const QString lowerName = mbName.trimmed().toLower();

        bool match = false;
        if (isTrash) {
            match = (mbRole == QLatin1String("trash")) ||
                    (lowerName == QLatin1String("trash")) ||
                    lowerName.endsWith(QLatin1String("/trash"));
        } else {
            match = (mbRole == QLatin1String("junk") || mbRole == QLatin1String("spam")) ||
                    (lowerName == QLatin1String("spam") || lowerName == QLatin1String("junk")) ||
                    lowerName.endsWith(QLatin1String("/spam")) ||
                    lowerName.endsWith(QLatin1String("/junk"));
        }
        if (match && mbId > 0) {
            emptyMailbox(m_currentAccountId, mbId, mbName);
            return;
        }
    }

    QMessageBox::information(
        this,
        isTrash ? tr("Empty Trash") : tr("Empty Spam"),
        isTrash ? tr("No Trash folder found for this account.")
                : tr("No Spam/Junk folder found for this account."));
}

void MainWindow::emptyMailbox(qint64 accountId, qint64 mailboxId, const QString &name) {
    Q_UNUSED(accountId);
    if (!m_core || !m_core->isOpen() || mailboxId <= 0) return;

    if (QMessageBox::question(
            this,
            tr("Empty %1").arg(name),
            tr("Permanently delete all messages in \"%1\"?").arg(name)) != QMessageBox::Yes) {
        return;
    }

    QJsonObject winParams;
    winParams.insert(QStringLiteral("mailbox_id"), mailboxId);
    winParams.insert(QStringLiteral("sort"), QStringLiteral("date_descending"));
    winParams.insert(QStringLiteral("offset"), 0);
    winParams.insert(QStringLiteral("limit"), 10000);

    m_core->callAsync(
        QStringLiteral("message_window"),
        winParams,
        this,
        [this, mailboxId, name](const QJsonValue &res, const QString &err) {
            if (!err.isEmpty()) {
                QMessageBox::warning(this, tr("Empty %1 Failed").arg(name), err);
                return;
            }
            if (!res.isArray()) return;

            QJsonArray msgIds;
            const QJsonArray arr = res.toArray();
            for (const QJsonValue &v : arr) {
                const qint64 id = v.toObject().value(QStringLiteral("id")).toInteger();
                if (id > 0) {
                    msgIds.append(id);
                }
            }
            if (msgIds.isEmpty()) return;

            QJsonObject actParams;
            actParams.insert(QStringLiteral("action"), QStringLiteral("delete"));
            actParams.insert(QStringLiteral("message_ids"), msgIds);
            actParams.insert(QStringLiteral("destination_mailbox_id"), QJsonValue::Null);
            actParams.insert(QStringLiteral("user_confirmed"), true);

            m_core->callAsync(
                QStringLiteral("perform_action"),
                actParams,
                this,
                [this, mailboxId, name](const QJsonValue &, const QString &actErr) {
                    if (!actErr.isEmpty()) {
                        QMessageBox::warning(this, tr("Empty %1 Failed").arg(name), actErr);
                        return;
                    }
                    if (mailboxId == m_currentMailboxId) {
                        onMailboxSelected(m_currentAccountId, m_currentMailboxId, m_currentMailboxName, 0);
                    }
                    refreshFromCore();
                });
        });
}

} // namespace posthutch
