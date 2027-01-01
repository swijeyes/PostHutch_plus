#include "core/CoreBridge.h"
#include "theme/Appearance.h"
#include "theme/Palette.h"
#include "ui/MainWindow.h"
#include "ui/SnapshotRunner.h"

#include <QApplication>
#include <QCommandLineOption>
#include <QCommandLineParser>
#include <QDir>
#include <QFileInfo>
#include <QFont>
#include <QJsonArray>
#include <QJsonObject>
#include <QJsonValue>
#include <QMessageBox>
#include <QSettings>
#include <QStandardPaths>
#include <QWebEngineUrlScheme>

int main(int argc, char *argv[]) {
    // Enable shared OpenGL/RHI contexts before QApplication for Qt WebEngine.
    QCoreApplication::setAttribute(Qt::AA_ShareOpenGLContexts);

    // Register custom cid: URL scheme BEFORE constructing QApplication.
    QWebEngineUrlScheme cidScheme(QByteArrayLiteral("cid"));
    cidScheme.setSyntax(QWebEngineUrlScheme::Syntax::Path);
    cidScheme.setFlags(QWebEngineUrlScheme::LocalScheme |
                       QWebEngineUrlScheme::LocalAccessAllowed |
                       QWebEngineUrlScheme::ContentSecurityPolicyIgnored);
    QWebEngineUrlScheme::registerScheme(cidScheme);

    QApplication app(argc, argv);
#ifdef Q_OS_MACOS
    // Closing the main window hides it instead of quitting the application.
    app.setQuitOnLastWindowClosed(false);
#endif
    app.setFont(QFont(QStringLiteral("Helvetica Neue"), 12));
    app.setApplicationName(QStringLiteral("Posthutch"));
    app.setApplicationDisplayName(QStringLiteral("Posthutch+"));
    app.setOrganizationName(QStringLiteral("Posthutch"));
    app.setOrganizationDomain(QStringLiteral("org.posthutch.desktop"));

    QCommandLineParser parser;
    parser.setApplicationDescription(QStringLiteral("Posthutch+ Qt 6 Desktop Client"));
    parser.addHelpOption();

    QCommandLineOption snapshotsOpt(QStringLiteral("snapshots"),
                                    QStringLiteral("Render theme snapshots to <dir> and exit."),
                                    QStringLiteral("dir"));
    QCommandLineOption dataDirOpt(QStringLiteral("data-dir"),
                                  QStringLiteral("Path to the Posthutch+ data directory."),
                                  QStringLiteral("dir"));
    parser.addOption(snapshotsOpt);
    parser.addOption(dataDirOpt);
    parser.process(app);

    const bool snapshotMode = parser.isSet(snapshotsOpt);
    const QString snapshotDir = parser.value(snapshotsOpt);

    auto findLegacyDataDir = []() -> QString {
        const QString genericData =
            QStandardPaths::writableLocation(QStandardPaths::GenericDataLocation);
        const QStringList legacyCandidates = {
            QDir(genericData).filePath(QStringLiteral("XMailPlus")),
            QDir(genericData).filePath(QStringLiteral("XMailPlus/XMailPlus")),
            QDir(genericData).filePath(QStringLiteral("xmailplus")),
            QDir::home().filePath(QStringLiteral("Library/Containers/org.example.xmailplus/Data/Library/Application Support/xmailplus")),
            QDir::home().filePath(QStringLiteral("Library/Containers/org.example.xmailplus/Data/Library/Application Support/XMailPlus")),
        };
        for (const QString &candidate : legacyCandidates) {
            if (QFileInfo::exists(QDir(candidate).filePath(QStringLiteral("index.sqlite")))) {
                return candidate;
            }
        }
        return QString();
    };

    const bool explicitDataDir = !parser.value(dataDirOpt).isEmpty();
    QString dataDir = parser.value(dataDirOpt);
    if (dataDir.isEmpty()) {
        if (snapshotMode) {
            dataDir = QDir::temp().filePath(QStringLiteral("posthutch-qt-snapshots"));
        } else {
            dataDir = QStandardPaths::writableLocation(QStandardPaths::AppDataLocation);
            // Preserve existing XMail+ accounts & local mail store seamlessly on upgrade.
            if (!QFileInfo::exists(QDir(dataDir).filePath(QStringLiteral("index.sqlite")))) {
                const QString legacyDir = findLegacyDataDir();
                if (!legacyDir.isEmpty()) {
                    dataDir = legacyDir;
                }
            }
        }
    }
    QDir().mkpath(dataDir);

    // Store all UI settings in a portable file inside Posthutch's own data
    // directory (<dataDir>/Posthutch/Posthutch.ini) instead of macOS plist
    // domains, so bundle ID or org-domain changes never orphan user settings.
    QSettings::setDefaultFormat(QSettings::IniFormat);
    QSettings::setPath(QSettings::IniFormat, QSettings::UserScope, dataDir);

    if (!snapshotMode) {
        QSettings currentSettings;
        const int schemaVer = currentSettings.value(QStringLiteral("settings_schema_version"), 0).toInt();
        if (schemaVer < 1) {
            // Migrate once from any previous native macOS plist / QSettings store,
            // preferring the most recent Posthutch domain first.
            const QList<QPair<QString, QString>> legacyDomains = {
                { QStringLiteral("org.posthutch.desktop"), QStringLiteral("Posthutch") },
                { QStringLiteral("org.example.xmailplus"), QStringLiteral("Posthutch") },
                { QStringLiteral("org.example.xmailplus"), QStringLiteral("XMailPlus") },
                { QStringLiteral("XMailPlus"), QStringLiteral("XMailPlus") },
            };
            for (const auto &dom : legacyDomains) {
                const QSettings nativeLegacy(QSettings::NativeFormat, QSettings::UserScope, dom.first, dom.second);
                const QStringList keys = nativeLegacy.allKeys();
                if (!keys.isEmpty()) {
                    for (const QString &key : keys) {
                        if (!currentSettings.contains(key)) {
                            currentSettings.setValue(key, nativeLegacy.value(key));
                        }
                    }
                    // If we found a rich user store (e.g. theme + window/toolbar keys),
                    // stop falling back to older legacy domains.
                    if (keys.contains(QStringLiteral("appearance/theme")) ||
                        keys.contains(QStringLiteral("appearance.theme"))) {
                        break;
                    }
                }
            }
            currentSettings.setValue(QStringLiteral("settings_schema_version"), 1);
            currentSettings.sync();
        }
    }

    // Apply initial theme palette and stylesheet.
    auto &tm = posthutch::ThemeManager::instance();
    const bool dark = tm.isDark();
    app.setPalette(posthutch::buildQPalette(tm.settings(), dark));
    app.setStyleSheet(posthutch::buildAppStyleSheet(tm.settings(), dark));

    posthutch::CoreBridge core;
    QString err;
    bool coreOk = core.open(dataDir, snapshotMode, &err);

    // Even if Posthutch's default DB already exists with 0 accounts, fall back
    // to an existing legacy XMail+ database if one is present.
    if (coreOk && !snapshotMode && !explicitDataDir) {
        QString listErr;
        const QJsonValue acctsVal = core.call(QStringLiteral("list_accounts"), QJsonObject(), &listErr);
        const QJsonArray accts = acctsVal.isArray()
                                     ? acctsVal.toArray()
                                     : acctsVal.toObject().value(QStringLiteral("accounts")).toArray();
        if (accts.isEmpty()) {
            const QString legacyDir = findLegacyDataDir();
            if (!legacyDir.isEmpty() && QDir(legacyDir).canonicalPath() != QDir(dataDir).canonicalPath()) {
                core.close();
                err.clear();
                if (core.open(legacyDir, false, &err)) {
                    dataDir = legacyDir;
                } else {
                    coreOk = core.open(dataDir, false, &err);
                }
            }
        }
    }

    if (!coreOk && !snapshotMode) {
        QMessageBox::warning(nullptr,
                             QStringLiteral("Posthutch+"),
                             QStringLiteral("Could not open mail core:\n%1").arg(err));
    }

    posthutch::MainWindow win(coreOk ? &core : nullptr);

    if (snapshotMode) {
        return posthutch::runSnapshots(win, snapshotDir);
    }

#ifdef Q_OS_MACOS
    class DockReopenFilter : public QObject {
    public:
        explicit DockReopenFilter(posthutch::MainWindow *mainWin, QObject *parent = nullptr)
            : QObject(parent), m_mainWin(mainWin) {}
    protected:
        bool eventFilter(QObject *obj, QEvent *ev) override {
            if (ev && ev->type() == QEvent::ApplicationActivate && m_mainWin && !m_mainWin->isVisible()) {
                bool anyOtherVisible = false;
                for (QWidget *w : QApplication::topLevelWidgets()) {
                    if (w && w != m_mainWin && w->isVisible() &&
                        w->windowType() != Qt::Tool && w->windowType() != Qt::ToolTip &&
                        w->windowType() != Qt::Popup) {
                        anyOtherVisible = true;
                        break;
                    }
                }
                if (!anyOtherVisible) {
                    m_mainWin->showNormal();
                    m_mainWin->raise();
                    m_mainWin->activateWindow();
                }
            }
            return QObject::eventFilter(obj, ev);
        }
    private:
        posthutch::MainWindow *m_mainWin = nullptr;
    };
    DockReopenFilter reopenFilter(&win);
    app.installEventFilter(&reopenFilter);
#endif

    win.show();
    return app.exec();
}
