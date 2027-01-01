#include "SnapshotRunner.h"

#include "MailboxDrawer.h"
#include "MainWindow.h"
#include "PreferencesDialog.h"
#include "theme/Appearance.h"

#include <QApplication>
#include <QCoreApplication>
#include <QDir>
#include <QElapsedTimer>
#include <QEventLoop>
#include <QPainter>
#include <QPixmap>
#include <QTimer>

namespace posthutch {

namespace {

void pumpEvents(int ms = 250) {
    QElapsedTimer timer;
    timer.start();
    while (timer.elapsed() < ms) {
        QCoreApplication::processEvents(QEventLoop::AllEvents, 20);
        QEventLoop loop;
        QTimer::singleShot(25, &loop, &QEventLoop::quit);
        loop.exec();
    }
    QCoreApplication::processEvents(QEventLoop::AllEvents, 50);
}

bool saveGrab(QWidget *w, const QString &path, int waitMs = 450) {
    if (!w) return false;
    pumpEvents(waitMs);
    const QPixmap pm = w->grab();
    return pm.save(path, "PNG");
}

} // namespace

int runSnapshots(MainWindow &win, const QString &outDir) {
    QDir dir;
    if (!dir.mkpath(outDir)) {
        return 1;
    }

    auto &tm = ThemeManager::instance();
    const AppearanceSettings original = tm.settings();

    win.resize(1360, 760);
    win.loadSampleSnapshotState();
    win.show();
    pumpEvents(250);

    struct Shot {
        const char *filename;
        ThemeChoice theme;
        ModeChoice mode;
        bool drawerOpen;
    };

    const Shot mainShots[] = {
        { "qt-classic-light.png",      ThemeChoice::ClassicApp,  ModeChoice::Light, true },
        { "qt-classic-dark.png",       ThemeChoice::ClassicApp,  ModeChoice::Dark,  true },
        { "qt-modern-flat-light.png",  ThemeChoice::ModernFlat,  ModeChoice::Light, false },
        { "qt-modern-flat-dark.png",   ThemeChoice::ModernFlat,  ModeChoice::Dark,  false },
        { "qt-ultra-modern-light.png", ThemeChoice::UltraModern, ModeChoice::Light, false },
        { "qt-ultra-modern-dark.png",  ThemeChoice::UltraModern, ModeChoice::Dark,  false },
    };

    int failures = 0;
    for (const auto &shot : mainShots) {
        AppearanceSettings next;
        next.theme = shot.theme;
        next.mode = shot.mode;
        next.iconStyle = ToolbarIconStyle::SoftDuotone;
        next.drawerSide = DrawerSide::Right;
        next.readingPane = AppearanceSettings::defaultReadingPaneForTheme(shot.theme);
        next.readingPaneCustomized = false;
        next.unreadCountStyle = UnreadCountStyle::Pills;
        next.textSize = TextSizeChoice::Medium;

        tm.setSettings(next, false);
        win.setDrawerOpen(shot.drawerOpen);
        win.setActivePane(MainWindow::ActivePane::List);

        const QString path = QDir(outDir).filePath(QLatin1String(shot.filename));
        if (shot.theme == ThemeChoice::ClassicApp && shot.drawerOpen && win.drawer()) {
            pumpEvents(450);
            const QPixmap winPm = win.grab();
            const QPixmap drawerPm = win.drawer()->grab();
            const qreal dpr = winPm.devicePixelRatio();
            const int totalW = winPm.width() + drawerPm.width();
            const int totalH = winPm.height();
            QPixmap combined(totalW, totalH);
            combined.setDevicePixelRatio(dpr);
            combined.fill(Qt::transparent);

            const int yOffsetPx = qMax(0, static_cast<int>((win.drawer()->geometry().top() - win.frameGeometry().top()) * dpr));
            QPainter painter(&combined);
            if (next.drawerSide == DrawerSide::Left) {
                painter.drawPixmap(QPointF(0, yOffsetPx / dpr), drawerPm);
                painter.drawPixmap(QPointF(drawerPm.width() / dpr, 0), winPm);
            } else {
                painter.drawPixmap(QPointF(0, 0), winPm);
                painter.drawPixmap(QPointF(winPm.width() / dpr, yOffsetPx / dpr), drawerPm);
            }
            painter.end();

            if (!combined.save(path, "PNG")) {
                ++failures;
            }
        } else if (!saveGrab(&win, path)) {
            ++failures;
        }
    }

    // Settings Accounts tab snapshot (verify + Add / - Remove buttons & alignment)
    PreferencesDialog prefs(nullptr, &win);
    prefs.resize(780, 680);
    prefs.selectTab(0);
    prefs.show();
    {
        AppearanceSettings next;
        next.theme = ThemeChoice::ModernFlat;
        next.mode = ModeChoice::Light;
        tm.setSettings(next, false);
        if (!saveGrab(&prefs, QDir(outDir).filePath(QStringLiteral("qt-settings-accounts-light.png")))) {
            ++failures;
        }
    }

    // Settings Appearance tab snapshots
    prefs.selectTab(1);

    const ModeChoice prefModes[] = { ModeChoice::Light, ModeChoice::Dark };
    const char *prefNames[] = { "qt-settings-appearance-light.png", "qt-settings-appearance-dark.png" };
    for (int i = 0; i < 2; ++i) {
        AppearanceSettings next;
        next.theme = ThemeChoice::ModernFlat;
        next.mode = prefModes[i];
        next.iconStyle = ToolbarIconStyle::SoftDuotone;
        next.drawerSide = DrawerSide::Right;
        next.readingPane = ReadingPane::Right;
        next.unreadCountStyle = UnreadCountStyle::Pills;
        next.textSize = TextSizeChoice::Medium;

        tm.setSettings(next, false);
        prefs.applyTheme();

        const QString path = QDir(outDir).filePath(QLatin1String(prefNames[i]));
        if (!saveGrab(&prefs, path)) {
            ++failures;
        }
    }
    prefs.hide();

    tm.setSettings(original, false);
    return failures == 0 ? 0 : 2;
}

} // namespace posthutch
