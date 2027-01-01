#include "MessageViewer.h"

#include "../core/CoreBridge.h"
#include "../platform/MacWindowChrome.h"
#include "../theme/Appearance.h"
#include "../theme/IconSet.h"
#include "../theme/Palette.h"
#include "../theme/PosthutchScrollBar.h"

#include <QBuffer>
#include <QClipboard>
#include <QCryptographicHash>
#include <QDesktopServices>
#include <QDialog>
#include <QEvent>
#include <QFileInfo>
#include <QFont>
#include <QFrame>
#include <QGridLayout>
#include <QGuiApplication>
#include <QHBoxLayout>
#include <QLabel>
#include <QMessageBox>
#include <QMouseEvent>
#include <QPainter>
#include <QPainterPath>
#include <QPixmap>
#include <QPlainTextEdit>
#include <QPrintDialog>
#include <QPrinter>
#include <QPushButton>
#include <QRegularExpression>
#include <QSettings>
#include <QStackedLayout>
#include <QStackedWidget>
#include <QTextDocumentFragment>
#include <QTimer>
#include <QUrl>
#include <QVBoxLayout>
#include <QWebEnginePage>
#include <QWebEngineProfile>
#include <QWebEngineScript>
#include <QWebEngineSettings>
#include <QWebEngineUrlRequestInfo>
#include <QWebEngineUrlRequestInterceptor>
#include <QWebEngineUrlRequestJob>
#include <QWebEngineUrlSchemeHandler>
#include <QWebEngineView>

#include <functional>

namespace posthutch {

namespace {

class CidSchemeHandler : public QWebEngineUrlSchemeHandler {
public:
    CidSchemeHandler(CoreBridge *core, qint64 *currentMessageId, QObject *parent = nullptr)
        : QWebEngineUrlSchemeHandler(parent), m_core(core), m_currentMessageId(currentMessageId) {}

    void requestStarted(QWebEngineUrlRequestJob *job) override {
        if (!m_core || !m_core->isOpen() || !m_currentMessageId || *m_currentMessageId <= 0) {
            job->fail(QWebEngineUrlRequestJob::UrlNotFound);
            return;
        }
        const QUrl url = job->requestUrl();
        QString cid = url.path();
        if (cid.isEmpty()) {
            cid = url.host();
        }
        if (cid.startsWith(QLatin1Char('<')) && cid.endsWith(QLatin1Char('>'))) {
            cid = cid.mid(1, cid.size() - 2);
        }
        if (cid.isEmpty()) {
            job->fail(QWebEngineUrlRequestJob::UrlInvalid);
            return;
        }

        const InlinePartData part = m_core->inlinePart(*m_currentMessageId, cid);
        if (!part.found || part.data.isEmpty()) {
            job->fail(QWebEngineUrlRequestJob::UrlNotFound);
            return;
        }

        auto *buf = new QBuffer(job);
        buf->setData(part.data);
        buf->open(QIODevice::ReadOnly);
        const QByteArray mime = part.mimeType.isEmpty()
                                    ? QByteArrayLiteral("application/octet-stream")
                                    : part.mimeType.toUtf8();
        job->reply(mime, buf);
    }

private:
    CoreBridge *m_core = nullptr;
    qint64 *m_currentMessageId = nullptr;
};

class SafeWebEngineUrlRequestInterceptor : public QWebEngineUrlRequestInterceptor {
public:
    explicit SafeWebEngineUrlRequestInterceptor(const bool *remoteAllowedFlag, QObject *parent = nullptr)
        : QWebEngineUrlRequestInterceptor(parent), m_remoteAllowed(remoteAllowedFlag) {}

    void interceptRequest(QWebEngineUrlRequestInfo &info) override {
        const QUrl url = info.requestUrl();
        const QString scheme = url.scheme().toLower();

        if (scheme == QLatin1String("cid") ||
            scheme == QLatin1String("data") ||
            scheme == QLatin1String("about")) {
            return;
        }

        // Unconditionally block local file, ftp, websocket and unknown schemes.
        if (scheme != QLatin1String("http") && scheme != QLatin1String("https")) {
            info.block(true);
            return;
        }

        // Block all remote subresource requests unless the user explicitly
        // opted in for this message or sender.
        if (!m_remoteAllowed || !(*m_remoteAllowed)) {
            info.block(true);
            return;
        }

        // Even when remote images are explicitly allowed, strip Cookie and
        // Referer headers so senders cannot correlate sessions or leak context.
        info.setHttpHeader(QByteArrayLiteral("Cookie"), QByteArray());
        info.setHttpHeader(QByteArrayLiteral("Referer"), QByteArray());
    }

private:
    const bool *m_remoteAllowed = nullptr;
};

QStringList analyzeLinkWarnings(const QUrl &url) {
    QStringList warnings;
    if (!url.userName().isEmpty() || !url.password().isEmpty()) {
        warnings.append(QObject::tr("This link contains credentials before '@' — the real destination host is %1.")
                            .arg(url.host()));
    }
    const QString host = url.host().toLower();
    if (!host.isEmpty()) {
        const QStringList labels = host.split(QLatin1Char('.'), Qt::SkipEmptyParts);
        bool hasPunycode = false;
        bool hasMixedScript = false;
        for (const QString &lbl : labels) {
            if (lbl.startsWith(QLatin1String("xn--"))) {
                hasPunycode = true;
            }
            bool hasLatin = false;
            bool hasCyrillic = false;
            bool hasGreek = false;
            for (const QChar ch : lbl) {
                const ushort u = ch.unicode();
                if ((u >= 0x41 && u <= 0x5A) || (u >= 0x61 && u <= 0x7A) || (u >= 0xC0 && u <= 0x24F)) {
                    hasLatin = true;
                } else if (u >= 0x400 && u <= 0x52F) {
                    hasCyrillic = true;
                } else if (u >= 0x370 && u <= 0x3FF) {
                    hasGreek = true;
                }
            }
            if ((hasLatin && hasCyrillic) || (hasLatin && hasGreek) || (hasCyrillic && hasGreek)) {
                hasMixedScript = true;
            }
        }
        if (hasPunycode) {
            warnings.append(QObject::tr("Internationalised (punycode) domain — verify it is not imitating a trusted site."));
        } else if (hasMixedScript) {
            warnings.append(QObject::tr("Domain mixes alphabets (possible lookalike / homograph spoofing)."));
        }

        // Bare IP address check (IPv4, IPv6, or decimal integer IP).
        const QString bare = host.startsWith(QLatin1Char('[')) && host.endsWith(QLatin1Char(']'))
                                 ? host.mid(1, host.size() - 2)
                                 : host;
        bool allDigits = !bare.isEmpty();
        for (const QChar ch : bare) {
            if (!ch.isDigit()) { allDigits = false; break; }
        }
        bool isIpv4 = false;
        if (labels.size() == 4) {
            isIpv4 = true;
            for (const QString &p : labels) {
                bool ok = false;
                int v = p.toInt(&ok);
                if (!ok || v < 0 || v > 255) { isIpv4 = false; break; }
            }
        }
        if (bare.contains(QLatin1Char(':')) || allDigits || isIpv4) {
            warnings.append(QObject::tr("Destination is a raw IP address rather than a named domain."));
        }
    }
    if (url.scheme().toLower() == QLatin1String("http")) {
        warnings.append(QObject::tr("Unencrypted HTTP link (not HTTPS)."));
    }
    return warnings;
}

QPixmap makeExternalLinkGlobeBadge(ThemeChoice theme, bool dark, qreal dpr) {
    constexpr int kSize = 40;
    const qreal scale = dpr < 1.0 ? 1.0 : dpr;
    QPixmap pm(qRound(kSize * scale), qRound(kSize * scale));
    pm.setDevicePixelRatio(scale);
    pm.fill(Qt::transparent);

    QPainter p(&pm);
    p.setRenderHint(QPainter::Antialiasing, true);

    const ColorTokens c = colorTokens(theme, dark);
    const QColor blue = c.accent.isValid() ? c.accent : QColor(0x0A, 0x66, 0xE6);

    if (theme == ThemeChoice::ClassicApp) {
        // Beveled square tile
        const QRectF r(0.5, 0.5, kSize - 1.0, kSize - 1.0);
        p.fillRect(r, dark ? QColor(0x3A, 0x3D, 0x42) : QColor(0xE8, 0xEB, 0xEF));
        p.setPen(QPen(dark ? QColor(0x60, 0x65, 0x6D) : QColor(0xFF, 0xFF, 0xFF), 1.0));
        p.drawLine(r.topLeft(), r.topRight());
        p.drawLine(r.topLeft(), r.bottomLeft());
        p.setPen(QPen(dark ? QColor(0x1E, 0x20, 0x24) : QColor(0x9A, 0xA0, 0xA8), 1.0));
        p.drawLine(r.bottomLeft(), r.bottomRight());
        p.drawLine(r.topRight(), r.bottomRight());
    } else if (theme == ThemeChoice::ModernFlat) {
        // Rounded blue-tinted badge
        const QRectF r(0.5, 0.5, kSize - 1.0, kSize - 1.0);
        p.setPen(QPen(dark ? QColor(0x3B, 0x6E, 0xB8, 120) : QColor(0x93, 0xBC, 0xF7, 160), 1.0));
        p.setBrush(dark ? QColor(0x1E, 0x3A, 0x5F) : QColor(0xDF, 0xEC, 0xFF));
        p.drawRoundedRect(r, 9.0, 9.0);
    } else {
        // UltraModern soft glass badge
        const QRectF r(0.5, 0.5, kSize - 1.0, kSize - 1.0);
        p.setPen(QPen(dark ? QColor(0x5A, 0x9C, 0xFF, 110) : QColor(0xB8, 0xD4, 0xFE, 180), 1.0));
        p.setBrush(dark ? QColor(0x1A, 0x38, 0x66, 200) : QColor(0xDB, 0xEC, 0xFF, 230));
        p.drawRoundedRect(r, 11.0, 11.0);
    }

    // Globe wireframe glyph
    const QPointF center(kSize / 2.0, kSize / 2.0);
    constexpr qreal kRadius = 9.5;
    QPen globePen(dark ? QColor(0x6E, 0xAD, 0xFF) : blue, 1.6);
    globePen.setCapStyle(Qt::RoundCap);
    globePen.setJoinStyle(Qt::RoundJoin);
    p.setPen(globePen);
    p.setBrush(Qt::NoBrush);

    p.drawEllipse(center, kRadius, kRadius);
    // Meridian ellipse
    p.drawEllipse(center, kRadius * 0.48, kRadius);
    // Equator
    p.drawLine(QPointF(center.x() - kRadius + 0.5, center.y()),
               QPointF(center.x() + kRadius - 0.5, center.y()));
    // Subtle latitude curves
    p.drawLine(QPointF(center.x() - kRadius * 0.82, center.y() - kRadius * 0.46),
               QPointF(center.x() + kRadius * 0.82, center.y() - kRadius * 0.46));
    p.drawLine(QPointF(center.x() - kRadius * 0.82, center.y() + kRadius * 0.46),
               QPointF(center.x() + kRadius * 0.82, center.y() + kRadius * 0.46));

    return pm;
}

bool confirmOpenExternalLink(QWidget *parent, const QUrl &url, const QString &scheme) {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ThemeChoice theme = s.theme;
    const ColorTokens c = colorTokens(theme, dark);
    const bool isMailto = (scheme == QLatin1String("mailto"));
    const bool isHttps = (scheme == QLatin1String("https"));

    QDialog dlg(parent);
    dlg.setWindowTitle(QObject::tr("Open External Link"));
    dlg.setModal(true);
    dlg.setMinimumWidth(500);
    dlg.resize(500, 0);

    QString dlgBg;
    QString domainBg;
    QString domainBorder;
    QString domainFg;
    int domainRadius = 6;
    int urlRadius = 6;
    int btnRadius = 6;

    if (theme == ThemeChoice::ClassicApp) {
        dlgBg = dark ? QStringLiteral("#2D2F33") : QStringLiteral("#D8DCE2");
        domainBg = dark ? QStringLiteral("#36393F") : QStringLiteral("#ECEFF3");
        domainBorder = dark ? QStringLiteral("#555961") : QStringLiteral("#A5ABB4");
        domainFg = c.text.name();
        domainRadius = 0;
        urlRadius = 0;
        btnRadius = 0;
    } else if (theme == ThemeChoice::ModernFlat) {
        dlgBg = dark ? QStringLiteral("#26282C") : QStringLiteral("#F5F6F8");
        domainBg = dark ? QStringLiteral("#1E2024") : QStringLiteral("#FFFFFF");
        domainBorder = dark ? QStringLiteral("#42464E") : QStringLiteral("#D4D8DF");
        domainFg = c.text.name();
        domainRadius = 6;
        urlRadius = 6;
        btnRadius = 6;
    } else {
        dlgBg = dark ? QStringLiteral("#23252A") : QStringLiteral("#FFFFFF");
        domainBg = dark ? QStringLiteral("rgba(45,108,223,0.18)") : QStringLiteral("#EEF5FF");
        domainBorder = dark ? QStringLiteral("rgba(100,160,255,0.35)") : QStringLiteral("#CBE0FF");
        domainFg = dark ? QStringLiteral("#7BB4FF") : QStringLiteral("#0B63E5");
        domainRadius = 10;
        urlRadius = 10;
        btnRadius = 14;
    }

    const QString urlBg = dark ? QStringLiteral("#181A1E") : QStringLiteral("#FFFFFF");
    const QString urlBorder = (theme == ThemeChoice::ClassicApp)
        ? (dark ? QStringLiteral("#50545C") : QStringLiteral("#9FA6B0"))
        : (dark ? QStringLiteral("#3E424A") : QStringLiteral("#D4D8DF"));
    const QString subtitleFg = dark ? QStringLiteral("#A5ABB5") : QStringLiteral("#555E6B");
    const QString primaryBg = dark ? QStringLiteral("#1A73E8") : QStringLiteral("#0A66E6");
    const QString primaryHover = dark ? QStringLiteral("#2E81EE") : QStringLiteral("#0959C8");
    const QString secBg = (theme == ThemeChoice::ClassicApp)
        ? (dark ? QStringLiteral("#3B3E45") : QStringLiteral("#E6E9EE"))
        : (dark ? QStringLiteral("#32353C") : QStringLiteral("#FFFFFF"));
    const QString secBorder = (theme == ThemeChoice::ClassicApp)
        ? (dark ? QStringLiteral("#5C616B") : QStringLiteral("#969DA7"))
        : (dark ? QStringLiteral("#4A4F59") : QStringLiteral("#CBD0D8"));
    const QString secHover = dark ? QStringLiteral("#3E424A") : QStringLiteral("#EEF1F5");

    dlg.setStyleSheet(QStringLiteral(
        "QDialog { background: %1; color: %2; }"
        "QLabel#extLinkTitle { font-size: 14pt; font-weight: 700; color: %2; background: transparent; }"
        "QLabel#extLinkSub { font-size: 10pt; color: %3; background: transparent; }"
        "QFrame#extLinkDomainBox { background: %4; border: 1px solid %5; border-radius: %6px; }"
        "QLabel#extLinkHost { font-size: 11.5pt; font-weight: 700; color: %7; background: transparent; }"
        "QPlainTextEdit#extLinkUrlBox { background: %8; border: 1px solid %9; border-radius: %10px; padding: 6px 8px; color: %2; }"
        "QPushButton#extLinkSecondary { background: %11; border: 1px solid %12; border-radius: %13px; padding: 6px 14px; font-weight: 600; color: %2; }"
        "QPushButton#extLinkSecondary:hover { background: %14; }"
        "QPushButton#extLinkPrimary { background: %15; border: 1px solid %15; border-radius: %13px; padding: 6px 16px; font-weight: 600; color: #FFFFFF; }"
        "QPushButton#extLinkPrimary:hover { background: %16; border-color: %16; }"
    ).arg(dlgBg,
          c.text.name(),
          subtitleFg,
          domainBg,
          domainBorder,
          QString::number(domainRadius),
          domainFg,
          urlBg,
          urlBorder,
          QString::number(urlRadius),
          secBg,
          secBorder,
          QString::number(btnRadius),
          secHover,
          primaryBg,
          primaryHover));

    auto *root = new QVBoxLayout(&dlg);
    root->setContentsMargins(20, 18, 20, 18);
    root->setSpacing(14);

    // Header row: globe icon badge + title & subtitle
    auto *headerRow = new QHBoxLayout();
    headerRow->setSpacing(12);

    auto *iconLabel = new QLabel(&dlg);
    iconLabel->setFixedSize(40, 40);
    iconLabel->setPixmap(makeExternalLinkGlobeBadge(theme, dark, dlg.devicePixelRatioF()));
    headerRow->addWidget(iconLabel, 0, Qt::AlignTop);

    auto *titleCol = new QVBoxLayout();
    titleCol->setContentsMargins(0, 0, 0, 0);
    titleCol->setSpacing(3);

    auto *titleLabel = new QLabel(
        isMailto ? QObject::tr("Open email link?")
                 : QObject::tr("Open link in your default browser?"),
        &dlg);
    titleLabel->setObjectName(QStringLiteral("extLinkTitle"));
    titleCol->addWidget(titleLabel);

    auto *subLabel = new QLabel(
        QObject::tr("Verify the destination domain before opening external links from email messages."),
        &dlg);
    subLabel->setObjectName(QStringLiteral("extLinkSub"));
    subLabel->setWordWrap(true);
    titleCol->addWidget(subLabel);

    headerRow->addLayout(titleCol, 1);
    root->addLayout(headerRow);

    // Destination domain row
    auto *domainBox = new QFrame(&dlg);
    domainBox->setObjectName(QStringLiteral("extLinkDomainBox"));
    auto *domainLayout = new QHBoxLayout(domainBox);
    domainLayout->setContentsMargins(12, 9, 10, 9);
    domainLayout->setSpacing(10);

    QUrl safeDisplayUrl = url;
    safeDisplayUrl.setUserInfo(QString());
    const QString hostText = safeDisplayUrl.host().isEmpty() ? safeDisplayUrl.toDisplayString() : safeDisplayUrl.host();
    auto *hostLabel = new QLabel(hostText, domainBox);
    hostLabel->setObjectName(QStringLiteral("extLinkHost"));
    hostLabel->setTextInteractionFlags(Qt::TextSelectableByMouse);
    hostLabel->setMinimumWidth(0);
    domainLayout->addWidget(hostLabel, 1);

    QString badgeText;
    QString badgeBg;
    QString badgeBorder;
    QString badgeFg;
    if (isHttps) {
        badgeText = QStringLiteral("HTTPS");
        badgeBg = dark ? QStringLiteral("#1B3B28") : QStringLiteral("#E3F5E8");
        badgeBorder = dark ? QStringLiteral("#2F7D4C") : QStringLiteral("#8FD1A5");
        badgeFg = dark ? QStringLiteral("#7CE0A0") : QStringLiteral("#166534");
    } else if (isMailto) {
        badgeText = QStringLiteral("MAILTO");
        badgeBg = dark ? QStringLiteral("#1B3452") : QStringLiteral("#E3F0FF");
        badgeBorder = dark ? QStringLiteral("#3B6EB8") : QStringLiteral("#93C0F8");
        badgeFg = dark ? QStringLiteral("#85BEFF") : QStringLiteral("#0B55B8");
    } else {
        badgeText = QStringLiteral("HTTP");
        badgeBg = dark ? QStringLiteral("#423015") : QStringLiteral("#FFF4DC");
        badgeBorder = dark ? QStringLiteral("#9A6B1C") : QStringLiteral("#F0C265");
        badgeFg = dark ? QStringLiteral("#F7C96B") : QStringLiteral("#9A5B00");
    }

    auto *schemeBadge = new QLabel(badgeText, domainBox);
    schemeBadge->setStyleSheet(QStringLiteral(
        "QLabel { background: %1; border: 1px solid %2; border-radius: %3px; "
        "color: %4; font-size: 9pt; font-weight: 700; padding: 2px 7px; }")
        .arg(badgeBg,
             badgeBorder,
             QString::number(theme == ThemeChoice::ClassicApp ? 2 : 5),
             badgeFg));
    domainLayout->addWidget(schemeBadge, 0, Qt::AlignRight | Qt::AlignVCenter);
    root->addWidget(domainBox);

    // LinkSafety phishing / spoofing warnings
    const QStringList linkWarnings = analyzeLinkWarnings(url);
    if (!linkWarnings.isEmpty()) {
        auto *warnBox = new QFrame(&dlg);
        warnBox->setStyleSheet(QStringLiteral(
            "QFrame { background: %1; border: 1px solid %2; border-radius: 6px; padding: 6px 8px; }")
            .arg(dark ? QStringLiteral("#3D2415") : QStringLiteral("#FFF3E0"),
                 dark ? QStringLiteral("#B45309") : QStringLiteral("#F59E0B")));
        auto *wl = new QVBoxLayout(warnBox);
        wl->setContentsMargins(8, 6, 8, 6);
        wl->setSpacing(4);
        for (const QString &w : linkWarnings) {
            auto *wLbl = new QLabel(QStringLiteral("\u26A0 %1").arg(w), warnBox);
            wLbl->setWordWrap(true);
            wLbl->setStyleSheet(QStringLiteral(
                "color: %1; font-size: 11px; font-weight: 600; background: transparent; border: none;")
                .arg(dark ? QStringLiteral("#FCD34D") : QStringLiteral("#92400E")));
            wl->addWidget(wLbl);
        }
        root->addWidget(warnBox);
    }

    // Full scrollable URL box (never clips long tracking URLs)
    const QString displayUrl = safeDisplayUrl.toDisplayString();
    auto *urlEdit = new QPlainTextEdit(&dlg);
    urlEdit->setObjectName(QStringLiteral("extLinkUrlBox"));
    urlEdit->setReadOnly(true);
    urlEdit->setWordWrapMode(QTextOption::WrapAnywhere);
    urlEdit->setFixedHeight(84);
    urlEdit->setPlainText(displayUrl);
    QFont monoFont(QStringLiteral("Menlo"));
    monoFont.setStyleHint(QFont::Monospace);
    monoFont.setFamilies({QStringLiteral("SF Mono"), QStringLiteral("Menlo"), QStringLiteral("Courier New")});
    monoFont.setPointSize(11);
    urlEdit->setFont(monoFont);
    root->addWidget(urlEdit);

    // Bottom button row
    auto *btnRow = new QHBoxLayout();
    btnRow->setContentsMargins(0, 2, 0, 0);
    btnRow->setSpacing(8);

    auto *copyBtn = new QPushButton(QObject::tr("Copy Link"), &dlg);
    copyBtn->setObjectName(QStringLiteral("extLinkSecondary"));
    copyBtn->setAutoDefault(false);
    QObject::connect(copyBtn, &QPushButton::clicked, &dlg, [copyBtn, displayUrl]() {
        if (QClipboard *cb = QGuiApplication::clipboard()) {
            cb->setText(displayUrl);
        }
        copyBtn->setText(QObject::tr("Copied!"));
        QTimer::singleShot(1500, copyBtn, [copyBtn]() {
            copyBtn->setText(QObject::tr("Copy Link"));
        });
    });
    btnRow->addWidget(copyBtn);

    btnRow->addStretch(1);

    auto *cancelBtn = new QPushButton(QObject::tr("Cancel"), &dlg);
    cancelBtn->setObjectName(QStringLiteral("extLinkSecondary"));
    cancelBtn->setAutoDefault(false);
    QObject::connect(cancelBtn, &QPushButton::clicked, &dlg, &QDialog::reject);
    btnRow->addWidget(cancelBtn);

    auto *openBtn = new QPushButton(QObject::tr("Open in Browser"), &dlg);
    openBtn->setObjectName(QStringLiteral("extLinkPrimary"));
    openBtn->setDefault(true);
    openBtn->setAutoDefault(true);
    QObject::connect(openBtn, &QPushButton::clicked, &dlg, &QDialog::accept);
    btnRow->addWidget(openBtn);

    root->addLayout(btnRow);

    return dlg.exec() == QDialog::Accepted;
}

class SafeWebEnginePage : public QWebEnginePage {
public:
    explicit SafeWebEnginePage(QWebEngineProfile *profile, QWidget *dialogParent, QObject *parent = nullptr)
        : QWebEnginePage(profile, parent), m_dialogParent(dialogParent) {}

protected:
    bool acceptNavigationRequest(const QUrl &url, NavigationType type, bool isMainFrame) override {
        const QString scheme = url.scheme().toLower();

        if (type == NavigationTypeLinkClicked) {
            const bool allowedExternal = (scheme == QLatin1String("http") ||
                                          scheme == QLatin1String("https") ||
                                          scheme == QLatin1String("mailto"));
            if (!allowedExternal) {
                QMessageBox::warning(
                    m_dialogParent,
                    QStringLiteral("Blocked Link"),
                    QStringLiteral("For your security, Posthutch+ refused to open an unsupported link scheme:\n\n%1")
                        .arg(url.toDisplayString()));
                return false;
            }

            if (confirmOpenExternalLink(m_dialogParent, url, scheme)) {
                QDesktopServices::openUrl(url);
            }
            return false;
        }

        if (scheme == QLatin1String("cid") || scheme == QLatin1String("about")) {
            return true;
        }

        // Programmatic setHtml() / setContent() navigates the main frame via a
        // data: URL (never NavigationTypeLinkClicked, which is handled above).
        if (isMainFrame && scheme == QLatin1String("data")) {
            return true;
        }

        return false;
    }

    QWebEnginePage *createWindow(WebWindowType type) override {
        Q_UNUSED(type);
        return nullptr;
    }

private:
    QWidget *m_dialogParent = nullptr;
};

void clearHeaderLayout(QLayout *layout) {
    if (!layout) {
        return;
    }
    while (QLayoutItem *item = layout->takeAt(0)) {
        if (QWidget *w = item->widget()) {
            w->hide();
            w->deleteLater();
        } else if (QLayout *sub = item->layout()) {
            clearHeaderLayout(sub);
        }
        delete item;
    }
}

class AttachmentChipFrame : public QFrame {
public:
    using ClickHandler = std::function<void()>;

    explicit AttachmentChipFrame(ClickHandler onClick, QWidget *parent = nullptr)
        : QFrame(parent), m_onClick(std::move(onClick)) {
        setCursor(Qt::PointingHandCursor);
    }

protected:
    void mouseReleaseEvent(QMouseEvent *event) override {
        if (event->button() == Qt::LeftButton && rect().contains(event->pos()) && m_onClick) {
            m_onClick();
        }
        QFrame::mouseReleaseEvent(event);
    }

private:
    ClickHandler m_onClick;
};

} // namespace

MessageViewer::MessageViewer(CoreBridge *core, QWidget *parent)
    : QWidget(parent), m_core(core) {
    auto *outer = new QHBoxLayout(this);
    outer->setContentsMargins(0, 0, 0, 0);
    outer->setSpacing(0);

    m_stack = new QStackedWidget(this);
    if (auto *sl = qobject_cast<QStackedLayout *>(m_stack->layout())) {
        // Keep m_messagePane (and its QWebEngineView) realized at launch so Qt
        // creates the top-level NSWindow with a GPU-backed surface from the
        // start instead of tearing down and recreating it on first message click.
        sl->setStackingMode(QStackedLayout::StackAll);
    }

    // Page 0: Message view (Header + WebEngine)
    m_messagePane = new QWidget(m_stack);
    auto *msgLayout = new QVBoxLayout(m_messagePane);
    msgLayout->setContentsMargins(0, 0, 0, 0);
    msgLayout->setSpacing(0);

    m_headerWidget = new QFrame(m_messagePane);
    m_headerWidget->setObjectName(QStringLiteral("MessageViewerHeader"));
    m_headerWidget->installEventFilter(this);
    msgLayout->addWidget(m_headerWidget);

    // Off-the-record WebEngine profile (no storage name) with hardened settings
    // and a network-layer URL request interceptor for defense-in-depth.
    m_profile = new QWebEngineProfile(this);
    m_profile->setPersistentCookiesPolicy(QWebEngineProfile::NoPersistentCookies);
    m_profile->setHttpCacheType(QWebEngineProfile::NoCache);
    m_profile->setUrlRequestInterceptor(
        new SafeWebEngineUrlRequestInterceptor(&m_remoteAllowedFlag, m_profile));
    m_profile->installUrlSchemeHandler(
        QByteArrayLiteral("cid"),
        new CidSchemeHandler(m_core, &m_currentCidMessageId, m_profile));

    m_webView = new QWebEngineView(m_messagePane);
    auto *page = new SafeWebEnginePage(m_profile, this, m_webView);
    QWebEngineSettings *ws = page->settings();
    ws->setAttribute(QWebEngineSettings::JavascriptEnabled, false);
    ws->setAttribute(QWebEngineSettings::PluginsEnabled, false);
    ws->setAttribute(QWebEngineSettings::LocalContentCanAccessRemoteUrls, false);
    ws->setAttribute(QWebEngineSettings::LocalContentCanAccessFileUrls, false);
    ws->setAttribute(QWebEngineSettings::JavascriptCanOpenWindows, false);
    ws->setAttribute(QWebEngineSettings::JavascriptCanAccessClipboard, false);
    ws->setAttribute(QWebEngineSettings::AllowRunningInsecureContent, false);
    ws->setAttribute(QWebEngineSettings::WebGLEnabled, false);
    ws->setAttribute(QWebEngineSettings::ShowScrollBars, false);
    m_webView->setPage(page);
    m_webView->setZoomFactor(m_zoomPercent / 100.0);
    m_webView->installEventFilter(this);
    if (m_webView->focusProxy()) {
        m_webView->focusProxy()->installEventFilter(this);
    }

    connect(page, &QWebEnginePage::contentsSizeChanged, this, [this](const QSizeF &) {
        syncScrollBarFromPage();
    });
    connect(page, &QWebEnginePage::scrollPositionChanged, this, [this](const QPointF &) {
        syncScrollBarFromPage();
    });

    msgLayout->addWidget(m_webView, 1);
    m_stack->addWidget(m_messagePane);

    // Page 1: Empty placeholder
    m_emptyPane = new QWidget(m_stack);
    m_emptyPane->setAutoFillBackground(true);
    auto *emptyLayout = new QVBoxLayout(m_emptyPane);
    emptyLayout->setContentsMargins(24, 24, 24, 24);
    m_emptyLabel = new QLabel(QStringLiteral("No message selected"), m_emptyPane);
    m_emptyLabel->setAlignment(Qt::AlignCenter);
    emptyLayout->addWidget(m_emptyLabel);
    m_emptyPane->installEventFilter(this);
    m_stack->addWidget(m_emptyPane);

    outer->addWidget(m_stack, 1);

    // Always-visible themed scrollbar beside the viewer pane
    m_scrollBar = new PosthutchScrollBar(Qt::Vertical, this);
    m_scrollBar->setPaneActive(false);
    m_scrollBar->setRange(0, 100);
    m_scrollBar->setPageStep(82);
    m_scrollBar->setValue(0);
    m_scrollBar->installEventFilter(this);
    connect(m_scrollBar, &QScrollBar::valueChanged, this, [this](int val) {
        if (m_syncingScrollBar || !m_webView || !m_webView->page()) {
            return;
        }
        if (!m_paneActive) {
            emit paneFocused();
        }
        m_webView->page()->runJavaScript(
            QStringLiteral("window.scrollTo(0, %1);").arg(val),
            QWebEngineScript::ApplicationWorld);
    });
    outer->addWidget(m_scrollBar);

    m_zoomPercent = ThemeManager::instance().settings().viewerZoomPercent();
    m_webView->setZoomFactor(m_zoomPercent / 100.0);

    showEmpty(QStringLiteral("Select a message to read"));
    applyTheme();
}

MessageViewer::~MessageViewer() = default;

void MessageViewer::setPaneActive(bool active) {
    m_paneActive = active;
    if (m_scrollBar) {
        m_scrollBar->setPaneActive(active);
    }
    update();
}

void MessageViewer::showMessage(const ViewerMessage &msg) {
    m_hasMessage = true;
    m_currentMessage = msg;
    m_currentCidMessageId = msg.id;
    m_remoteAllowedFlag = msg.remoteAllowed;
    m_pdfPreviewOptIn = false;
    m_messagePane->setEnabled(true);
    m_stack->setCurrentWidget(m_messagePane);
    m_emptyPane->hide();
    m_messagePane->show();
    m_messagePane->raise();
    rebuildHeader();
    renderDocumentHtml();
}

void MessageViewer::showSampleMessage() {
    ViewerMessage msg;
    msg.id = 6;
    msg.subject = QStringLiteral("Trip photos");
    msg.fromDisplay = QStringLiteral("Chen Wei <chen.wei@example.net>");
    msg.toDisplay = QStringLiteral("Sam Rivera <you@example.com>");
    msg.dateDisplay = QStringLiteral("Nov 6, 2026 at 4:20 PM");
    msg.documentHtml = QStringLiteral(
        "<p>Hi Sam,</p>"
        "<p>Here are a few photos from the coast walk, plus the route and the receipts for the cabin.</p>"
        "<p>The trail was muddier than last year, but the view from the lighthouse made up for it. "
        "I've marked the turn we missed on the map.</p>"
        "<p>Chen</p>");
    msg.attachments = {
        {0, QStringLiteral("route.gpx"), QStringLiteral("application/gpx+xml"), 18432, false},
        {1, QStringLiteral("cabin-receipt.pdf"), QStringLiteral("application/pdf"), 245760, false},
        {2, QStringLiteral("install.command"), QStringLiteral("application/x-shellscript"), 4096, true},
    };
    showMessage(msg);
}

void MessageViewer::showEmpty(const QString &placeholder) {
    m_hasMessage = false;
    m_currentCidMessageId = 0;
    m_emptyPlaceholder = placeholder;
    m_emptyLabel->setText(placeholder);
    m_messagePane->setEnabled(false);
    m_stack->setCurrentWidget(m_emptyPane);
    m_emptyPane->show();
    m_emptyPane->raise();
    if (m_scrollBar) {
        m_scrollBar->setRange(0, 100);
        m_scrollBar->setPageStep(82);
        m_scrollBar->setValue(0);
    }
}

void MessageViewer::applyTheme() {
    const auto &settings = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens tokens = colorTokens(settings.theme, dark);

    setStyleSheet(QStringLiteral("MessageViewer { background: %1; }").arg(tokens.contentBg.name(QColor::HexRgb)));
    m_emptyPane->setStyleSheet(QStringLiteral("background: %1;").arg(tokens.contentBg.name(QColor::HexRgb)));
    m_emptyLabel->setStyleSheet(QStringLiteral("color: %1; font-size: 14px;").arg(tokens.muted.name(QColor::HexRgb)));

    if (m_scrollBar) {
        m_scrollBar->setPaneActive(m_paneActive);
        m_scrollBar->update();
    }

    if (m_webView && m_webView->page()) {
        m_webView->page()->setBackgroundColor(tokens.contentBg);
    }

    if (m_hasMessage) {
        rebuildHeader();
        renderDocumentHtml();
    }
}

void MessageViewer::setZoomPercent(int percent) {
    m_zoomPercent = qBound(50, percent, 250);
    if (m_webView) {
        m_webView->setZoomFactor(m_zoomPercent / 100.0);
    }
    if (m_hasMessage) {
        rebuildHeader();
    }
}

int MessageViewer::zoomPercent() const {
    return m_zoomPercent;
}

void MessageViewer::printMessage() {
    if (!m_hasMessage || !m_webView) {
        return;
    }

    auto *printer = new QPrinter(QPrinter::HighResolution);
    printer->setDocName(m_currentMessage.subject.isEmpty() ? tr("Message") : m_currentMessage.subject);

    QPrintDialog dlg(printer, this);
    if (dlg.exec() != QDialog::Accepted) {
        delete printer;
        return;
    }

    connect(
        m_webView,
        &QWebEngineView::printFinished,
        this,
        [printer](bool) { delete printer; },
        Qt::SingleShotConnection);
    m_webView->print(printer);
}

bool MessageViewer::eventFilter(QObject *watched, QEvent *event) {
    if (watched == m_webView &&
        (event->type() == QEvent::ChildAdded || event->type() == QEvent::ChildPolished)) {
        if (QWidget *fp = m_webView->focusProxy()) {
            fp->installEventFilter(this);
        }
        for (QObject *child : m_webView->children()) {
            if (child && child->isWidgetType()) {
                child->installEventFilter(this);
            }
        }
    }
    if (watched == m_webView ||
        watched == m_headerWidget ||
        watched == m_emptyPane ||
        watched == m_scrollBar ||
        (m_webView && (watched == m_webView->focusProxy() || watched->parent() == m_webView))) {
        const QEvent::Type t = event->type();
        if (t == QEvent::MouseButtonPress ||
            t == QEvent::Wheel ||
            t == QEvent::NativeGesture) {
            if (!m_paneActive) {
                emit paneFocused();
            }
        }
    }
    return QWidget::eventFilter(watched, event);
}

void MessageViewer::rebuildHeader() {
    if (QLayout *oldLayout = m_headerWidget->layout()) {
        clearHeaderLayout(oldLayout);
        delete oldLayout;
    }

    const auto &settings = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens tokens = colorTokens(settings.theme, dark);
    const ThemeChoice theme = settings.theme;

    const auto makeAttachmentIconPixmap = [dark](const QString &badge,
                                                 bool risky,
                                                 bool isPdf,
                                                 bool isImage,
                                                 const ColorTokens &tok,
                                                 qreal dpr) -> QPixmap {
        constexpr int kW = 34;
        constexpr int kH = 40;
        const qreal scale = dpr > 0.0 ? dpr : 1.0;
        QPixmap pm(qRound(kW * scale), qRound(kH * scale));
        pm.setDevicePixelRatio(scale);
        pm.fill(Qt::transparent);

        QPainter p(&pm);
        p.setRenderHint(QPainter::Antialiasing, true);

        const QColor pageFill = dark ? QColor(0x2E, 0x32, 0x3A) : QColor(0xFF, 0xFF, 0xFF);
        const QColor pageBorder = dark ? QColor(0x5E, 0x65, 0x73) : QColor(0xA7, 0xB0, 0xBD);
        const QColor foldFill = dark ? QColor(0x3F, 0x45, 0x52) : QColor(0xE6, 0xEA, 0xF0);

        constexpr qreal fold = 9.0;
        QPainterPath page;
        page.moveTo(3.5, 1.5);
        page.lineTo(kW - 3.5 - fold, 1.5);
        page.lineTo(kW - 3.5, 1.5 + fold);
        page.lineTo(kW - 3.5, kH - 1.5);
        page.lineTo(3.5, kH - 1.5);
        page.closeSubpath();

        p.setPen(QPen(pageBorder, 1.1));
        p.setBrush(pageFill);
        p.drawPath(page);

        // Folded corner triangle
        QPainterPath corner;
        corner.moveTo(kW - 3.5 - fold, 1.5);
        corner.lineTo(kW - 3.5 - fold, 1.5 + fold);
        corner.lineTo(kW - 3.5, 1.5 + fold);
        corner.closeSubpath();
        p.setBrush(foldFill);
        p.drawPath(corner);

        // Subtle document lines
        p.setPen(QPen(dark ? QColor(0x50, 0x57, 0x64) : QColor(0xD8, 0xDE, 0xE6), 1.2));
        p.drawLine(QPointF(8.0, 12.0), QPointF(kW - 14.0, 12.0));
        p.drawLine(QPointF(8.0, 16.0), QPointF(kW - 8.5, 16.0));

        // Colored extension ribbon across lower half
        QColor ribbonBg = tok.pillBg.isValid() ? tok.pillBg : QColor(0x5B, 0x6B, 0x82);
        if (risky) {
            ribbonBg = QColor(0xDC, 0x26, 0x26);
        } else if (isPdf) {
            ribbonBg = QColor(0xC8, 0x23, 0x18);
        } else if (isImage) {
            ribbonBg = QColor(0x0D, 0x7A, 0x9E);
        }

        const QRectF ribbon(1.5, kH - 17.5, kW - 3.0, 13.0);
        p.setPen(Qt::NoPen);
        p.setBrush(ribbonBg);
        p.drawRoundedRect(ribbon, 2.5, 2.5);

        QFont bf;
        bf.setPixelSize(badge.size() > 3 ? 8 : 9);
        bf.setBold(true);
        p.setFont(bf);
        p.setPen(Qt::white);
        p.drawText(ribbon, Qt::AlignCenter, badge.left(4));

        return pm;
    };

    const auto makeChip = [this, theme, &tokens, dark, &makeAttachmentIconPixmap](const AttachmentChipInfo &chip) -> QWidget * {
        const qint64 msgId = m_currentMessage.id;
        const int idx = chip.index;
        const QString fname = chip.filename;

        auto *chipFrame = new AttachmentChipFrame([this, msgId, idx, fname]() {
            emit saveAttachmentRequested(msgId, idx, fname);
        }, m_headerWidget);
        chipFrame->setObjectName(QStringLiteral("AttachmentChip"));
        chipFrame->setToolTip(tr("Click to save %1 (%2)").arg(chip.filename, formatFileSize(chip.size)));

        const QString badge = shortExtBadge(chip.filename, chip.contentType);
        const bool isPdf = (badge == QLatin1String("PDF"));
        const bool isImage = chip.contentType.startsWith(QLatin1String("image/"), Qt::CaseInsensitive) ||
                             badge == QLatin1String("PNG") || badge == QLatin1String("JPG") ||
                             badge == QLatin1String("JPEG") || badge == QLatin1String("GIF") ||
                             badge == QLatin1String("WEBP");

        auto *hl = new QHBoxLayout(chipFrame);
        hl->setContentsMargins(theme == ThemeChoice::UltraModern ? 10 : 8, 6,
                               theme == ThemeChoice::UltraModern ? 12 : 10, 6);
        hl->setSpacing(9);
        hl->setSizeConstraint(QLayout::SetFixedSize);

        auto *iconLbl = new QLabel(chipFrame);
        iconLbl->setFixedSize(34, 40);
        iconLbl->setPixmap(makeAttachmentIconPixmap(badge, chip.risky, isPdf, isImage, tokens, devicePixelRatioF()));
        iconLbl->setStyleSheet(QStringLiteral("background: transparent; border: none;"));
        hl->addWidget(iconLbl, 0, Qt::AlignVCenter);

        auto *textCol = new QVBoxLayout();
        textCol->setContentsMargins(0, 0, 0, 0);
        textCol->setSpacing(2);

        auto *nameLbl = new QLabel(chip.filename, chipFrame);
        nameLbl->setSizePolicy(QSizePolicy::Maximum, QSizePolicy::Fixed);
        nameLbl->setStyleSheet(QStringLiteral(
            "color: %1; font-size: 12.5px; font-weight: 600; background: transparent; border: none;"
        ).arg((chip.risky ? tokens.danger : tokens.text).name(QColor::HexRgb)));
        textCol->addWidget(nameLbl);

        auto *szLbl = new QLabel(formatFileSize(chip.size), chipFrame);
        szLbl->setSizePolicy(QSizePolicy::Fixed, QSizePolicy::Fixed);
        szLbl->setStyleSheet(QStringLiteral(
            "color: %1; font-size: 10.5px; background: transparent; border: none;"
        ).arg(tokens.muted.name(QColor::HexRgb)));
        textCol->addWidget(szLbl);

        hl->addLayout(textCol);

        auto cssColor = [](const QColor &c) -> QString {
            if (c.alpha() < 255) {
                return QStringLiteral("rgba(%1,%2,%3,%4)")
                    .arg(c.red()).arg(c.green()).arg(c.blue())
                    .arg(QString::number(c.alphaF(), 'f', 3));
            }
            return c.name(QColor::HexRgb);
        };

        if (theme == ThemeChoice::ClassicApp) {
            chipFrame->setStyleSheet(QStringLiteral(
                "QFrame#AttachmentChip { background: %1; border-top: 1px solid %2; border-left: 1px solid %2; "
                "border-right: 1px solid %3; border-bottom: 1px solid %3; border-radius: 0px; }"
            ).arg(tokens.face.name(QColor::HexRgb),
                  tokens.bevelHi.name(QColor::HexRgb),
                  tokens.bevelLo.name(QColor::HexRgb)));
        } else if (theme == ThemeChoice::ModernFlat) {
            const QString brd = chip.risky ? tokens.danger.name(QColor::HexRgb) : tokens.border.name(QColor::HexRgb);
            chipFrame->setStyleSheet(QStringLiteral(
                "QFrame#AttachmentChip { background: %1; border: 1px solid %2; border-radius: 7px; }"
            ).arg(tokens.contentBg.name(QColor::HexRgb), brd));
        } else {
            const QString bg = cssColor(chip.risky ? tokens.dangerBg : tokens.chipBg);
            const QString brd = cssColor(chip.risky ? tokens.dangerBorder : tokens.chipBorder);
            chipFrame->setStyleSheet(QStringLiteral(
                "QFrame#AttachmentChip { background: %1; border: 1px solid %2; border-radius: 10px; }"
            ).arg(bg, brd));
        }

        chipFrame->setMinimumHeight(52);
        chipFrame->setSizePolicy(QSizePolicy::Maximum, QSizePolicy::Fixed);
        return chipFrame;
    };

    const auto makeRemoteImagesBar = [this, theme, &tokens, dark]() -> QFrame * {
        auto *bar = new QFrame(m_headerWidget);
        bar->setObjectName(QStringLiteral("RemoteImagesBar"));

        auto *hl = new QHBoxLayout(bar);
        hl->setContentsMargins(10, 6, 8, 6);
        hl->setSpacing(8);

        auto *msgLbl = new QLabel(
            QString::fromUtf8("\xF0\x9F\x94\x92  %1")
                .arg(tr("Remote images blocked (%1)").arg(m_currentMessage.blockedRemoteImagesCount)),
            bar);
        msgLbl->setStyleSheet(
            QStringLiteral("color: %1; font-size: 11.5px; font-weight: 500; background: transparent; border: none;")
                .arg(tokens.text.name(QColor::HexRgb)));
        hl->addWidget(msgLbl);
        hl->addStretch(1);

        const qint64 msgId = m_currentMessage.id;

        auto *loadBtn = new QPushButton(tr("Load Images"), bar);
        loadBtn->setCursor(Qt::PointingHandCursor);
        loadBtn->setFocusPolicy(Qt::NoFocus);
        connect(loadBtn, &QPushButton::clicked, this, [this, msgId]() {
            emit loadRemoteImagesRequested(msgId);
        });

        auto *allowBtn = new QPushButton(tr("Always Allow Sender"), bar);
        allowBtn->setCursor(Qt::PointingHandCursor);
        allowBtn->setFocusPolicy(Qt::NoFocus);
        connect(allowBtn, &QPushButton::clicked, this, [this, msgId]() {
            emit alwaysAllowSenderImagesRequested(msgId);
        });

        const QString btnBg = tokens.contentBg.name(QColor::HexRgb);
        const QString btnFg = tokens.text.name(QColor::HexRgb);
        const QString btnBorder = tokens.border.name(QColor::HexRgb);
        const QString btnHover = dark ? QStringLiteral("rgba(255,255,255,0.10)") : QStringLiteral("rgba(0,0,0,0.06)");

        if (theme == ThemeChoice::ClassicApp) {
            bar->setStyleSheet(QStringLiteral(
                "QFrame#RemoteImagesBar { background: %1; border-top: 1px solid %2; border-left: 1px solid %2; "
                "border-right: 1px solid %3; border-bottom: 1px solid %3; border-radius: 0px; }"
            ).arg(tokens.face.name(QColor::HexRgb),
                  tokens.bevelHi.name(QColor::HexRgb),
                  tokens.bevelLo.name(QColor::HexRgb)));
            const QString classicBtnStyle = QStringLiteral(
                "QPushButton { background: %1; color: %2; font-size: 11px; font-weight: 600; "
                "padding: 3px 10px; border-top: 1px solid %3; border-left: 1px solid %3; "
                "border-right: 1px solid %4; border-bottom: 1px solid %4; border-radius: 0px; }"
                "QPushButton:pressed { border-top: 1px solid %4; border-left: 1px solid %4; "
                "border-right: 1px solid %3; border-bottom: 1px solid %3; }"
            ).arg(tokens.face.name(QColor::HexRgb),
                  btnFg,
                  tokens.bevelHi.name(QColor::HexRgb),
                  tokens.bevelLo.name(QColor::HexRgb));
            loadBtn->setStyleSheet(classicBtnStyle);
            allowBtn->setStyleSheet(classicBtnStyle);
        } else {
            const int radius = (theme == ThemeChoice::UltraModern) ? 8 : 5;
            bar->setStyleSheet(QStringLiteral(
                "QFrame#RemoteImagesBar { background: %1; border: 1px solid %2; border-radius: %3px; }"
            ).arg(tokens.chipBg.name(QColor::HexRgb),
                  tokens.chipBorder.name(QColor::HexRgb),
                  QString::number(radius)));
            const QString flatBtnStyle = QStringLiteral(
                "QPushButton { background: %1; color: %2; font-size: 11px; font-weight: 600; "
                "padding: 3px 10px; border: 1px solid %3; border-radius: %4px; }"
                "QPushButton:hover { background: %5; }"
            ).arg(btnBg,
                  btnFg,
                  btnBorder,
                  QString::number(theme == ThemeChoice::UltraModern ? 6 : 4),
                  btnHover);
            loadBtn->setStyleSheet(flatBtnStyle);
            allowBtn->setStyleSheet(flatBtnStyle);
        }

        hl->addWidget(loadBtn);
        hl->addWidget(allowBtn);
        return bar;
    };

    if (theme == ThemeChoice::UltraModern) {
        m_headerWidget->setStyleSheet(QStringLiteral(
            "QFrame#MessageViewerHeader { background: %1; border-bottom: 1px solid %2; }"
        ).arg(tokens.contentBg.name(QColor::HexRgb),
              tokens.hairline.name(QColor::HexRgb)));

        auto *vl = new QVBoxLayout(m_headerWidget);
        vl->setContentsMargins(24, 18, 24, 14);
        vl->setSpacing(10);

        auto *top = new QHBoxLayout();
        top->setSpacing(12);

        auto *avatar = new QLabel(initialsFromDisplay(m_currentMessage.fromDisplay), m_headerWidget);
        avatar->setFixedSize(36, 36);
        avatar->setAlignment(Qt::AlignCenter);
        avatar->setStyleSheet(QStringLiteral(
            "background: %1; color: %2; font-size: 13px; font-weight: 600; border-radius: 18px;"
        ).arg(tokens.avatarBg.name(QColor::HexRgb),
              tokens.avatarFg.name(QColor::HexRgb)));
        top->addWidget(avatar, 0, Qt::AlignTop);

        auto *mid = new QVBoxLayout();
        mid->setSpacing(2);
        auto *subj = new QLabel(m_currentMessage.subject, m_headerWidget);
        subj->setStyleSheet(QStringLiteral("color: %1; font-size: 17px; font-weight: 600;")
                                .arg(tokens.text.name(QColor::HexRgb)));
        auto *sender = new QLabel(m_currentMessage.fromDisplay, m_headerWidget);
        sender->setStyleSheet(QStringLiteral("color: %1; font-size: 12.5px;")
                                  .arg(tokens.text.name(QColor::HexRgb)));
        auto *toLbl = new QLabel(QStringLiteral("To: %1").arg(m_currentMessage.toDisplay), m_headerWidget);
        toLbl->setStyleSheet(QStringLiteral("color: %1; font-size: 12px;")
                                 .arg(tokens.dim.name(QColor::HexRgb)));
        mid->addWidget(subj);
        mid->addWidget(sender);
        mid->addWidget(toLbl);
        top->addLayout(mid, 1);

        auto *right = new QVBoxLayout();
        right->setSpacing(5);
        right->setAlignment(Qt::AlignTop | Qt::AlignRight);
        auto *dateLbl = new QLabel(m_currentMessage.dateDisplay, m_headerWidget);
        dateLbl->setStyleSheet(QStringLiteral("color: %1; font-size: 11.5px;")
                                   .arg(tokens.dim.name(QColor::HexRgb)));
        auto *zoomPill = new QLabel(QStringLiteral("%1%").arg(m_zoomPercent), m_headerWidget);
        zoomPill->setAlignment(Qt::AlignCenter);
        zoomPill->setStyleSheet(QStringLiteral(
            "color: %1; background: %2; border: 1px solid %3; border-radius: 9px; "
            "font-size: 10.5px; font-weight: 500; padding: 1px 8px;"
        ).arg(tokens.dim.name(QColor::HexRgb),
              tokens.chipBg.name(QColor::HexRgb),
              tokens.chipBorder.name(QColor::HexRgb)));
        right->addWidget(dateLbl, 0, Qt::AlignRight);
        right->addWidget(zoomPill, 0, Qt::AlignRight);
        top->addLayout(right);
        vl->addLayout(top);

        if (!m_currentMessage.attachments.isEmpty()) {
            auto *chips = new QHBoxLayout();
            chips->setContentsMargins(48, 0, 0, 0);
            chips->setSpacing(8);
            for (const auto &att : m_currentMessage.attachments) {
                chips->addWidget(makeChip(att));
            }
            chips->addStretch(1);
            vl->addLayout(chips);
        }
        if (m_currentMessage.suspiciousFrom) {
            auto *spoofBar = new QLabel(
                tr("\u26A0 Sender display name contains a different email address — verify the real sender carefully."),
                m_headerWidget);
            spoofBar->setWordWrap(true);
            spoofBar->setStyleSheet(QStringLiteral(
                "background: %1; color: %2; border: 1px solid %3; border-radius: 6px; "
                "padding: 5px 10px; font-size: 11.5px; font-weight: 600;")
                .arg(dark ? QStringLiteral("#3D1E1E") : QStringLiteral("#FEE2E2"),
                     dark ? QStringLiteral("#FCA5A5") : QStringLiteral("#991B1B"),
                     dark ? QStringLiteral("#991B1B") : QStringLiteral("#F87171")));
            vl->addWidget(spoofBar);
        }
        if (m_currentMessage.blockedRemoteImagesCount > 0) {
            vl->addWidget(makeRemoteImagesBar());
        }
        return;
    }

    // ClassicApp & ModernFlat shared structured header well
    m_headerWidget->setStyleSheet(QStringLiteral(
        "QFrame#MessageViewerHeader { background: %1; border-bottom: 1px solid %2; }"
    ).arg(tokens.headerWell.name(QColor::HexRgb),
          tokens.border.name(QColor::HexRgb)));

    auto *vl = new QVBoxLayout(m_headerWidget);
    vl->setContentsMargins(theme == ThemeChoice::ClassicApp ? 16 : 18,
                           theme == ThemeChoice::ClassicApp ? 10 : 13,
                           theme == ThemeChoice::ClassicApp ? 16 : 18,
                           theme == ThemeChoice::ClassicApp ? 11 : 12);
    vl->setSpacing(8);

    auto *subjRow = new QHBoxLayout();
    subjRow->setSpacing(8);

    auto *envLbl = new QLabel(m_headerWidget);
    const QIcon envIcon = IconSet::envelopeSmallIcon(tokens.dim, tokens.contentBg, 18);
    envLbl->setPixmap(envIcon.pixmap(18, 18));
    subjRow->addWidget(envLbl);

    auto *subjLbl = new QLabel(m_currentMessage.subject, m_headerWidget);
    subjLbl->setStyleSheet(QStringLiteral("color: %1; font-size: %2px; font-weight: 700;")
                               .arg(tokens.text.name(QColor::HexRgb),
                                    theme == ThemeChoice::ClassicApp ? QStringLiteral("16") : QStringLiteral("17")));
    subjRow->addWidget(subjLbl, 1);

    auto *zoomTag = new QLabel(QStringLiteral("%1%").arg(m_zoomPercent), m_headerWidget);
    if (theme == ThemeChoice::ClassicApp) {
        zoomTag->setStyleSheet(QStringLiteral(
            "color: %1; font-size: 10.5px; font-weight: 600; padding: 1px 6px; "
            "border-top: 1px solid %2; border-left: 1px solid %2; "
            "border-right: 1px solid %3; border-bottom: 1px solid %3;"
        ).arg(tokens.dim.name(QColor::HexRgb),
              tokens.bevelLo.name(QColor::HexRgb),
              tokens.bevelHi.name(QColor::HexRgb)));
    } else {
        zoomTag->setStyleSheet(QStringLiteral(
            "color: %1; background: %2; border: 1px solid %3; border-radius: 9px; "
            "font-size: 10.5px; font-weight: 600; padding: 1px 8px;"
        ).arg(tokens.dim.name(QColor::HexRgb),
              tokens.contentBg.name(QColor::HexRgb),
              tokens.border.name(QColor::HexRgb)));
    }
    subjRow->addWidget(zoomTag);
    vl->addLayout(subjRow);

    auto *sep = new QFrame(m_headerWidget);
    sep->setFrameShape(QFrame::HLine);
    sep->setFixedHeight(1);
    sep->setStyleSheet(QStringLiteral("background: %1; border: none;")
                           .arg((theme == ThemeChoice::ClassicApp ? tokens.border : tokens.hairline).name(QColor::HexRgb)));
    vl->addWidget(sep);

    auto *grid = new QGridLayout();
    grid->setHorizontalSpacing(10);
    grid->setVerticalSpacing(3);
    grid->setColumnMinimumWidth(0, 70);
    grid->setColumnStretch(1, 1);

    const QString keyStyle = QStringLiteral("color: %1; font-size: 12px; font-weight: 700;")
                                 .arg(tokens.dim.name(QColor::HexRgb));
    const QString valStyle = QStringLiteral("color: %1; font-size: 12px;")
                                 .arg(tokens.text.name(QColor::HexRgb));

    auto addRow = [&](int row, const QString &k, const QString &v) {
        auto *kl = new QLabel(k, m_headerWidget);
        kl->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
        kl->setStyleSheet(keyStyle);
        auto *vlbl = new QLabel(v, m_headerWidget);
        vlbl->setTextInteractionFlags(Qt::TextSelectableByMouse);
        vlbl->setStyleSheet(valStyle);
        grid->addWidget(kl, row, 0);
        grid->addWidget(vlbl, row, 1);
    };

    addRow(0, QStringLiteral("From:"), m_currentMessage.fromDisplay);
    addRow(1, QStringLiteral("To:"), m_currentMessage.toDisplay);
    addRow(2, QStringLiteral("Date:"), m_currentMessage.dateDisplay);

    if (!m_currentMessage.attachments.isEmpty()) {
        auto *kl = new QLabel(QStringLiteral("Attach:"), m_headerWidget);
        kl->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
        kl->setStyleSheet(keyStyle);
        grid->addWidget(kl, 3, 0);

        auto *chipsWrap = new QHBoxLayout();
        chipsWrap->setSpacing(6);
        chipsWrap->setContentsMargins(0, 2, 0, 0);
        for (const auto &att : m_currentMessage.attachments) {
            chipsWrap->addWidget(makeChip(att));
        }
        chipsWrap->addStretch(1);
        grid->addLayout(chipsWrap, 3, 1);
    }

    vl->addLayout(grid);

    if (m_currentMessage.suspiciousFrom) {
        auto *spoofBar = new QLabel(
            tr("\u26A0 Sender display name contains a different email address — verify the real sender carefully."),
            m_headerWidget);
        spoofBar->setWordWrap(true);
        spoofBar->setStyleSheet(QStringLiteral(
            "background: %1; color: %2; border: 1px solid %3; border-radius: 4px; "
            "padding: 5px 10px; font-size: 11.5px; font-weight: 600;")
            .arg(dark ? QStringLiteral("#3D1E1E") : QStringLiteral("#FEE2E2"),
                 dark ? QStringLiteral("#FCA5A5") : QStringLiteral("#991B1B"),
                 dark ? QStringLiteral("#991B1B") : QStringLiteral("#F87171")));
        vl->addWidget(spoofBar);
    }

    if (m_currentMessage.blockedRemoteImagesCount > 0) {
        vl->addWidget(makeRemoteImagesBar());
    }
}

void MessageViewer::renderDocumentHtml() {
    if (!m_webView) {
        return;
    }
    const auto &settings = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens tokens = colorTokens(settings.theme, dark);
    if (m_webView->page()) {
        m_webView->page()->setBackgroundColor(tokens.contentBg);
    }

    // Plain Text Only (Strict Security Mode): bypass HTML rendering entirely
    // and show escaped plain text inside a CSP-locked <pre> document.
    const bool plainTextOnly = QSettings().value(QStringLiteral("security/plainTextOnly"), false).toBool();
    QString fullHtml;
    if (plainTextOnly) {
        const QString plain = QTextDocumentFragment::fromHtml(m_currentMessage.documentHtml).toPlainText();
        fullHtml = wrapHtmlForTheme(
            QStringLiteral("<pre style=\"white-space:pre-wrap;font:12.5px ui-monospace,Menlo,monospace;\">%1</pre>")
                .arg(plain.toHtmlEscaped()));
    } else {
        fullHtml = wrapHtmlForTheme(m_currentMessage.documentHtml);
    }

    // Inline PDF rasterization is strictly opt-in (never zero-click on untrusted
    // mail) and verifies %PDF- magic bytes before invoking CoreGraphics.
    if (!plainTextOnly && m_pdfPreviewOptIn && m_core && m_core->isOpen() &&
        m_currentMessage.id > 0 && !m_currentMessage.attachments.isEmpty()) {
        QString pdfSection;
        int renderedPdfCount = 0;
        for (const auto &att : m_currentMessage.attachments) {
            if (renderedPdfCount >= 4) break;
            const bool isPdf = att.contentType.contains(QLatin1String("pdf"), Qt::CaseInsensitive) ||
                               att.filename.endsWith(QLatin1String(".pdf"), Qt::CaseInsensitive);
            if (!isPdf || att.size == 0 || att.size > 25 * 1024 * 1024) {
                continue;
            }
            const AttachmentData data = m_core->attachmentData(m_currentMessage.id, static_cast<uint32_t>(att.index));
            if (!data.ok || data.data.isEmpty() || !isValidPdfMagic(data.data)) {
                continue;
            }
            int totalPages = 0;
            const QVector<QByteArray> pngPages = renderPdfPagesToPng(data.data, 5, 900, &totalPages);
            if (pngPages.isEmpty()) {
                continue;
            }
            ++renderedPdfCount;
            const QString safeName = att.filename.toHtmlEscaped();
            for (int pi = 0; pi < pngPages.size(); ++pi) {
                const QString b64 = QString::fromLatin1(pngPages.at(pi).toBase64());
                const QString caption = (totalPages > 1)
                    ? QStringLiteral("%1 (Page %2 of %3)").arg(safeName).arg(pi + 1).arg(totalPages)
                    : safeName;
                pdfSection += QStringLiteral(
                    "<figure><img src=\"data:image/png;base64,%1\" alt=\"%2\"><figcaption>%3</figcaption></figure>"
                ).arg(b64, safeName, caption);
            }
            if (totalPages > pngPages.size()) {
                pdfSection += QStringLiteral("<p>%1</p>")
                    .arg(tr("Showing first %1 of %2 pages of %3. Click the attachment chip above to save the full PDF.")
                             .arg(pngPages.size())
                             .arg(totalPages)
                             .arg(safeName)
                             .toHtmlEscaped());
            }
        }
        if (!pdfSection.isEmpty()) {
            const QString block = QStringLiteral("<div class=\"xm-att-pdf\">%1</div>").arg(pdfSection);
            const qsizetype bodyEnd = fullHtml.lastIndexOf(QLatin1String("</body>"), -1, Qt::CaseInsensitive);
            if (bodyEnd >= 0) {
                fullHtml.insert(bodyEnd, block);
            } else {
                fullHtml.append(block);
            }
        }
    }

    m_webView->setContent(
        fullHtml.toUtf8(),
        QStringLiteral("text/html;charset=utf-8"),
        QUrl(QStringLiteral("about:blank")));
    m_webView->setZoomFactor(m_zoomPercent / 100.0);
}

void MessageViewer::syncScrollBarFromPage() {
    if (!m_webView || !m_scrollBar) {
        return;
    }
    const QWebEnginePage *page = m_webView->page();
    if (!page) {
        return;
    }
    const qreal contentH = page->contentsSize().height();
    const qreal viewH = m_webView->height();
    m_syncingScrollBar = true;
    if (contentH <= viewH || contentH <= 0.0) {
        m_scrollBar->setRange(0, 100);
        m_scrollBar->setPageStep(82);
        m_scrollBar->setValue(0);
        m_syncingScrollBar = false;
        return;
    }
    const int maxVal = qMax(1, static_cast<int>(contentH - viewH));
    m_scrollBar->setRange(0, maxVal);
    m_scrollBar->setPageStep(static_cast<int>(viewH));
    m_scrollBar->setValue(qBound(0, static_cast<int>(page->scrollPosition().y()), maxVal));
    m_syncingScrollBar = false;
}

QString MessageViewer::wrapHtmlForTheme(const QString &innerHtml) const {
    const auto &settings = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens tokens = colorTokens(settings.theme, dark);
    const int padLeft = (settings.theme == ThemeChoice::UltraModern) ? 72 : 22;
    const QString colorScheme = dark ? QStringLiteral("dark") : QStringLiteral("light");

    const QString trimmed = innerHtml.trimmed();
    if (trimmed.startsWith(QLatin1String("<!doctype"), Qt::CaseInsensitive) ||
        trimmed.startsWith(QLatin1String("<html"), Qt::CaseInsensitive)) {
        // Core documents from posthutch-ffi already carry a hash-pinned CSP
        // stylesheet; return them unmodified so no extra header text or
        // CSP-blocked tags are injected into the message body.
        return innerHtml;
    }

    const QString css = QStringLiteral(
        ":root { color-scheme: %5; }"
        "html, body {"
        "  margin: 0; padding: 18px 24px 24px %1px;"
        "  background: %2; color: %3;"
        "  font-family: -apple-system, 'SF Pro Text', 'Helvetica Neue', Helvetica, Arial, sans-serif;"
        "  font-size: 13.5px; line-height: 1.58;"
        "}"
        "p { margin: 0 0 13px 0; max-width: 580px; }"
        "a { color: %4; }"
        "pre { white-space: pre-wrap; font: 12.5px ui-monospace, Menlo, monospace; margin: 0; }"
        "::-webkit-scrollbar { display: none !important; width: 0 !important; height: 0 !important; }"
    ).arg(QString::number(padLeft),
          tokens.contentBg.name(QColor::HexRgb),
          tokens.text.name(QColor::HexRgb),
          tokens.accent.name(QColor::HexRgb),
          colorScheme);

    const QString styleHash = QString::fromLatin1(
        QCryptographicHash::hash(css.toUtf8(), QCryptographicHash::Sha256).toBase64());

    return QStringLiteral(
        "<!DOCTYPE html><html><head><meta charset='utf-8'>"
        "<meta http-equiv='Content-Security-Policy' content=\"default-src 'none'; img-src cid: data:; "
        "style-src 'sha256-%1'; script-src 'none'; object-src 'none'; frame-src 'none'; "
        "connect-src 'none'; form-action 'none'; base-uri 'none';\">"
        "<meta name='referrer' content='no-referrer'>"
        "<style>%2</style></head><body>%3</body></html>"
    ).arg(styleHash, css, innerHtml);
}

QString MessageViewer::initialsFromDisplay(const QString &fromDisplay) {
    QString name = fromDisplay.section(QLatin1Char('<'), 0, 0).trimmed();
    if (name.isEmpty()) {
        name = fromDisplay.trimmed();
    }
    const QStringList parts = name.split(QRegularExpression(QStringLiteral("\\s+")), Qt::SkipEmptyParts);
    if (parts.isEmpty()) {
        return QStringLiteral("?");
    }
    if (parts.size() == 1) {
        return parts[0].left(2).toUpper();
    }
    return QStringLiteral("%1%2").arg(parts.first().left(1), parts.last().left(1)).toUpper();
}

QString MessageViewer::formatFileSize(quint64 bytes) {
    if (bytes < 1024) {
        return QStringLiteral("%1 B").arg(bytes);
    }
    if (bytes < 1024 * 1024) {
        return QStringLiteral("%1 KB").arg(qRound(bytes / 1024.0));
    }
    return QStringLiteral("%1 MB").arg(bytes / (1024.0 * 1024.0), 0, 'f', 1);
}

QString MessageViewer::shortExtBadge(const QString &filename, const QString &contentType) {
    const QString ext = QFileInfo(filename).suffix().toUpper();
    if (ext == QLatin1String("COMMAND")) {
        return QStringLiteral("CMD");
    }
    if (!ext.isEmpty() && ext.size() <= 4) {
        return ext;
    }
    if (contentType.contains(QLatin1String("pdf"), Qt::CaseInsensitive)) {
        return QStringLiteral("PDF");
    }
    return QStringLiteral("FILE");
}

} // namespace posthutch
