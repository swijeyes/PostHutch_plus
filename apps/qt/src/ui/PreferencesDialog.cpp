#include "PreferencesDialog.h"

#include "core/CoreBridge.h"
#include "platform/MacWindowChrome.h"
#include "theme/IconSet.h"
#include "theme/Palette.h"
#include "theme/PosthutchScrollBar.h"

#include <QAbstractSpinBox>
#include <QButtonGroup>
#include <QCheckBox>
#include <QCloseEvent>
#include <QComboBox>
#include <QDialogButtonBox>
#include <QDir>
#include <QFileDialog>
#include <QFontDialog>
#include <QFormLayout>
#include <QFrame>
#include <QGridLayout>
#include <QGroupBox>
#include <QGuiApplication>
#include <QHBoxLayout>
#include <QHideEvent>
#include <QJsonArray>
#include <QJsonObject>
#include <QLabel>
#include <QLineEdit>
#include <QListWidget>
#include <QMessageBox>
#include <QMouseEvent>
#include <QPainter>
#include <QPainterPath>
#include <QPlainTextEdit>
#include <QPointer>
#include <QPushButton>
#include <QRadioButton>
#include <QScreen>
#include <QScrollArea>
#include <QSettings>
#include <QSlider>
#include <QSpinBox>
#include <QSplitter>
#include <QStackedWidget>
#include <QStandardPaths>
#include <QToolButton>
#include <QVBoxLayout>

namespace posthutch {

namespace {

constexpr const char *kMessageZoomSettingsKey = "appearance/messageZoomPercent";
constexpr const char *kComposeZoomSettingsKey = "appearance/composeZoomPercent";

// Prevents mouse-wheel / trackpad scrolling over a QScrollArea from silently
// mutating QSpinBox (e.g. IMAP/SMTP ports), QComboBox or QSlider values unless
// the control was explicitly focused by clicking into it.
class WheelGuardFilter : public QObject {
public:
    explicit WheelGuardFilter(QObject *parent = nullptr) : QObject(parent) {}

protected:
    bool eventFilter(QObject *obj, QEvent *ev) override {
        if (ev->type() == QEvent::Wheel) {
            if (auto *w = qobject_cast<QWidget *>(obj)) {
                if (!w->hasFocus()) {
                    ev->ignore();
                    return true;
                }
            }
        }
        return QObject::eventFilter(obj, ev);
    }
};

void installWheelGuard(QWidget *root) {
    if (!root) return;
    QObject *guard = root->findChild<QObject *>(QStringLiteral("posthutchWheelGuard"));
    if (!guard) {
        guard = new WheelGuardFilter(root);
        guard->setObjectName(QStringLiteral("posthutchWheelGuard"));
    }
    auto protect = [guard](QWidget *w) {
        if (!w || w->property("posthutchWheelGuarded").toBool()) return;
        w->setProperty("posthutchWheelGuarded", true);
        w->setFocusPolicy(Qt::StrongFocus);
        w->installEventFilter(guard);
    };
    for (QAbstractSpinBox *sb : root->findChildren<QAbstractSpinBox *>()) protect(sb);
    for (QComboBox *cb : root->findChildren<QComboBox *>()) protect(cb);
    for (QSlider *sl : root->findChildren<QSlider *>()) protect(sl);
}
constexpr const char *kPinePuristKey = "composing/pinePuristMode";
constexpr const char *kUndoDelayKey = "composing/sendUndoDelaySecs";
constexpr const char *kUseMacContactsKey = "composing/useMacContacts";
constexpr const char *kDefaultFontFamilyKey = "composing/defaultFontFamily";
constexpr const char *kDefaultFontSizeKey = "composing/defaultFontSize";
constexpr const char *kDefaultFontBoldKey = "composing/defaultFontBold";
constexpr const char *kDefaultFontItalicKey = "composing/defaultFontItalic";
constexpr const char *kPrependSigSepKey = "composing/prependSignatureSeparator";
constexpr const char *kSpellCheckEnabledKey = "composing/spellCheckEnabled";
constexpr const char *kSignatureKeyPrefix = "composing/signature_account_";
constexpr int kMaxSignatureBytes = 2048;
constexpr int kMaxUndoDelaySecs = 30;
constexpr int kMaxFilterRules = 64;

const QVector<ToolbarIconId> &previewIconIds() {
    static const QVector<ToolbarIconId> ids = {
        ToolbarIconId::GetMail,
        ToolbarIconId::Compose,
        ToolbarIconId::Reply,
        ToolbarIconId::ReplyAll,
        ToolbarIconId::Forward,
        ToolbarIconId::Archive,
        ToolbarIconId::Flag,
        ToolbarIconId::Move,
        ToolbarIconId::Delete,
        ToolbarIconId::Mailboxes,
        ToolbarIconId::Find,
    };
    return ids;
}

const QVector<int> &zoomSteps() {
    static const QVector<int> steps = {
        50, 60, 67, 75, 80, 85, 90, 95, 100, 105, 110, 115, 120, 125, 133, 140, 150, 165, 175, 190, 200, 225, 250
    };
    return steps;
}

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

int automaticZoomPercent(QWidget *w) {
    QScreen *screen = (w && w->screen()) ? w->screen() : QGuiApplication::primaryScreen();
    if (!screen) return 100;
    const qreal pw = screen->geometry().width() * screen->devicePixelRatio();
    return pw >= 2000.0 ? 110 : 100;
}

int automaticComposeZoomPercent(const QWidget *w) {
    QScreen *screen = (w && w->screen()) ? w->screen() : QGuiApplication::primaryScreen();
    if (!screen) return 100;
    const qreal pw = screen->geometry().width() * screen->devicePixelRatio();
    return pw >= 2048.0 ? 120 : 100;
}

QString displaySizeInfo(QWidget *w, int *outW = nullptr, int *outH = nullptr) {
    QScreen *screen = (w && w->screen()) ? w->screen() : QGuiApplication::primaryScreen();
    if (!screen) {
        if (outW) *outW = 0;
        if (outH) *outH = 0;
        return QStringLiteral("100%");
    }
    const qreal dpr = screen->devicePixelRatio();
    const int pw = qRound(screen->geometry().width() * dpr);
    const int ph = qRound(screen->geometry().height() * dpr);
    if (outW) *outW = pw;
    if (outH) *outH = ph;
    return QStringLiteral("%1%").arg(pw >= 2000 ? 110 : 100);
}

QPixmap drawTabIcon(int tabIndex, bool dark, qreal dpr) {
    const int size = 24;
    const qreal scale = dpr > 0.0 ? dpr : 1.0;
    QPixmap pm(qRound(size * scale), qRound(size * scale));
    pm.setDevicePixelRatio(scale);
    pm.fill(Qt::transparent);

    QPainter p(&pm);
    p.setRenderHint(QPainter::Antialiasing, true);
    p.scale(24.0 / 28.0, 24.0 / 28.0);

    const QColor ink = dark ? QColor(220, 224, 232) : QColor(68, 76, 88);
    const QColor blue(64, 128, 220);
    const QColor gold(232, 164, 58);
    const QColor teal(56, 162, 152);
    const QColor violet(134, 102, 212);
    const QColor slate = dark ? QColor(150, 162, 180) : QColor(108, 120, 140);

    switch (tabIndex) {
    case 0: { // Accounts: person / badge
        p.setPen(Qt::NoPen);
        p.setBrush(blue.lighter(dark ? 110 : 155));
        p.drawEllipse(QRectF(3, 3, 22, 22));
        p.setBrush(blue);
        p.drawEllipse(QRectF(10, 7.5, 8, 8));
        QPainterPath body;
        body.arcTo(QRectF(6.5, 16, 15, 11), 0, 180);
        body.closeSubpath();
        p.drawPath(body);
        break;
    }
    case 1: { // Appearance: palette / swatches
        p.setPen(QPen(violet, 1.6));
        p.setBrush(violet.lighter(dark ? 115 : 168));
        p.drawRoundedRect(QRectF(3.5, 4.5, 21, 19), 5, 5);
        p.setPen(Qt::NoPen);
        p.setBrush(QColor(224, 92, 92));
        p.drawEllipse(QRectF(7.5, 8.5, 5.2, 5.2));
        p.setBrush(gold);
        p.drawEllipse(QRectF(15.3, 8.5, 5.2, 5.2));
        p.setBrush(teal);
        p.drawEllipse(QRectF(7.5, 15.3, 5.2, 5.2));
        p.setBrush(blue);
        p.drawEllipse(QRectF(15.3, 15.3, 5.2, 5.2));
        break;
    }
    case 2: { // Composing: pencil over sheet
        p.setPen(QPen(ink, 1.4));
        p.setBrush(dark ? QColor(52, 56, 66) : QColor(255, 255, 255));
        p.drawRoundedRect(QRectF(4.5, 4, 15, 20), 2.5, 2.5);
        p.setPen(QPen(ink.lighter(dark ? 110 : 160), 1.2));
        p.drawLine(QPointF(7.5, 9), QPointF(16.5, 9));
        p.drawLine(QPointF(7.5, 13), QPointF(15, 13));
        p.drawLine(QPointF(7.5, 17), QPointF(13, 17));
        p.setPen(QPen(QColor(222, 138, 44), 3.0, Qt::SolidLine, Qt::RoundCap));
        p.drawLine(QPointF(13.5, 20.5), QPointF(23.5, 9.5));
        p.setPen(QPen(ink, 1.2, Qt::SolidLine, Qt::RoundCap));
        p.drawPoint(QPointF(12.2, 22));
        break;
    }
    case 3: { // Filters: funnel
        QPainterPath funnel;
        funnel.moveTo(4, 6);
        funnel.lineTo(24, 6);
        funnel.lineTo(16.5, 15);
        funnel.lineTo(16.5, 22.5);
        funnel.lineTo(11.5, 20.5);
        funnel.lineTo(11.5, 15);
        funnel.closeSubpath();
        p.setPen(QPen(teal, 1.5, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
        p.setBrush(teal.lighter(dark ? 110 : 162));
        p.drawPath(funnel);
        break;
    }
    case 4: { // Notifications: bell
        QPainterPath bell;
        bell.moveTo(14, 4.5);
        bell.cubicTo(9, 4.5, 7, 8.5, 7, 13.5);
        bell.lineTo(5, 18.5);
        bell.lineTo(23, 18.5);
        bell.lineTo(21, 13.5);
        bell.cubicTo(21, 8.5, 19, 4.5, 14, 4.5);
        p.setPen(QPen(gold.darker(120), 1.4, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
        p.setBrush(gold);
        p.drawPath(bell);
        p.setBrush(gold.darker(130));
        p.drawEllipse(QRectF(11.5, 19.5, 5, 3.8));
        break;
    }
    case 5: { // Keys: keyboard
        p.setPen(QPen(slate.darker(dark ? 80 : 120), 1.4));
        p.setBrush(slate.lighter(dark ? 115 : 155));
        p.drawRoundedRect(QRectF(2.5, 7, 23, 14), 3, 3);
        p.setPen(Qt::NoPen);
        p.setBrush(dark ? QColor(235, 240, 248) : QColor(255, 255, 255));
        for (int i = 0; i < 4; ++i) {
            p.drawRoundedRect(QRectF(5.5 + i * 4.5, 10, 3, 2.8), 0.6, 0.6);
        }
        p.drawRoundedRect(QRectF(7.5, 14.8, 13, 3), 0.8, 0.8);
        break;
    }
    default:
        break;
    }
    return pm;
}

QPixmap drawScrollSwatchPixmap(ScrollWeight weight, bool dark, qreal dpr) {
    const int w = 44;
    const int h = 64;
    const qreal scale = dpr > 0.0 ? dpr : 1.0;
    QPixmap pm(qRound(w * scale), qRound(h * scale));
    pm.setDevicePixelRatio(scale);
    pm.fill(Qt::transparent);

    QPainter p(&pm);
    p.setRenderHint(QPainter::Antialiasing, true);

    const ColorTokens c = colorTokens(ThemeChoice::ModernFlat, dark);
    const qreal barW = 16.0;
    const qreal x = (w - barW) / 2.0;

    // Track
    p.setPen(QPen(c.sbTrackBorder, 0.8));
    p.setBrush(c.sbTrack);
    p.drawRect(QRectF(x, 4, barW, h - 8));

    // Knob
    p.setPen(QPen(c.sbActiveThumbBorder, 0.8));
    p.setBrush(c.sbActiveThumb);
    p.drawRoundedRect(QRectF(x + 2, 8, barW - 4, 20), 5, 5);

    // Flat arrow button fills scaled by weight
    QColor btnFill;
    QColor glyphColor;
    const int lvl = static_cast<int>(weight);
    if (dark) {
        switch (lvl) {
        case 1: btnFill = QColor(58, 62, 70); glyphColor = QColor(175, 182, 194); break;
        case 2: btnFill = QColor(78, 84, 96); glyphColor = QColor(208, 214, 224); break;
        case 3: btnFill = QColor(108, 118, 134); glyphColor = QColor(235, 240, 248); break;
        case 4: default: btnFill = QColor(148, 160, 178); glyphColor = QColor(22, 26, 32); break;
        }
    } else {
        switch (lvl) {
        case 1: btnFill = QColor(238, 241, 245); glyphColor = QColor(110, 118, 130); break;
        case 2: btnFill = QColor(218, 224, 232); glyphColor = QColor(74, 82, 96); break;
        case 3: btnFill = QColor(186, 196, 210); glyphColor = QColor(42, 48, 58); break;
        case 4: default: btnFill = QColor(124, 136, 154); glyphColor = QColor(255, 255, 255); break;
        }
    }

    for (int i = 0; i < 2; ++i) {
        const QRectF r(x, h - 4 - barW * (2 - i), barW, barW);
        p.setPen(QPen(c.sbTrackBorder, 0.7));
        p.setBrush(btnFill);
        p.drawRect(r);

        QPainterPath tri;
        const QPointF center = r.center();
        if (i == 0) {
            tri.moveTo(center.x(), center.y() - 3.0);
            tri.lineTo(center.x() - 3.5, center.y() + 2.5);
            tri.lineTo(center.x() + 3.5, center.y() + 2.5);
        } else {
            tri.moveTo(center.x(), center.y() + 3.0);
            tri.lineTo(center.x() - 3.5, center.y() - 2.5);
            tri.lineTo(center.x() + 3.5, center.y() - 2.5);
        }
        tri.closeSubpath();
        p.setPen(Qt::NoPen);
        p.setBrush(glyphColor);
        p.drawPath(tri);
    }
    return pm;
}

class ClickableCard : public QFrame {
public:
    explicit ClickableCard(QRadioButton *targetRadio, QWidget *parent = nullptr)
        : QFrame(parent)
        , m_radio(targetRadio) {
        setCursor(Qt::PointingHandCursor);
    }

protected:
    void mousePressEvent(QMouseEvent *event) override {
        if (event->button() == Qt::LeftButton && m_radio && m_radio->isEnabled()) {
            m_radio->click();
        }
        QFrame::mousePressEvent(event);
    }

private:
    QRadioButton *m_radio = nullptr;
};

QLabel *makeCaption(const QString &text, QWidget *parent) {
    auto *lbl = new QLabel(text, parent);
    lbl->setWordWrap(true);
    QFont f = lbl->font();
    f.setPointSizeF(qMax(10.0, f.pointSizeF() - 1.5));
    lbl->setFont(f);
    lbl->setProperty("posthutchCaption", true);
    return lbl;
}

QLabel *makeRowLabel(const QString &text, QWidget *parent) {
    auto *lbl = new QLabel(text, parent);
    QFont f = lbl->font();
    f.setBold(true);
    lbl->setFont(f);
    lbl->setFixedWidth(140);
    lbl->setAlignment(Qt::AlignRight | Qt::AlignTop);
    return lbl;
}

void configureFormLayout(QFormLayout *form) {
    form->setLabelAlignment(Qt::AlignRight | Qt::AlignVCenter);
    form->setFieldGrowthPolicy(QFormLayout::ExpandingFieldsGrow);
    form->setHorizontalSpacing(12);
    form->setVerticalSpacing(8);
}

} // namespace

QString PreferencesDialog::AccountEntry::label() const {
    const QString acctName = config.value(QStringLiteral("account_name")).toString().trimmed();
    if (!acctName.isEmpty()) return acctName;
    return email();
}

QString PreferencesDialog::AccountEntry::email() const {
    return config.value(QStringLiteral("email")).toString();
}

QString PreferencesDialog::AccountEntry::kind() const {
    return config.value(QStringLiteral("kind")).toString(QStringLiteral("imap"));
}

PreferencesDialog::PreferencesDialog(CoreBridge *core, QWidget *parent)
    : QDialog(parent)
    , m_core(core) {
    setWindowTitle(tr("Settings"));
    resize(780, 660);
    setMinimumSize(680, 540);
    {
        QSettings qs;
        const QByteArray geom = qs.value(QLatin1String("window/prefsGeometry")).toByteArray();
        if (!geom.isEmpty()) {
            restoreGeometry(geom);
        }
    }

    auto *root = new QVBoxLayout(this);
    root->setContentsMargins(0, 0, 0, 0);
    root->setSpacing(0);

    root->addWidget(buildToolbarBar());

    m_stack = new QStackedWidget(this);
    m_stack->addWidget(buildAccountsTab());      // 0: Accounts
    m_stack->addWidget(buildAppearanceTab());    // 1: Appearance
    m_stack->addWidget(buildComposingTab());     // 2: Composing
    m_stack->addWidget(buildFiltersTab());       // 3: Filters
    m_stack->addWidget(buildNotificationsTab()); // 4: Notifications
    m_stack->addWidget(buildKeysTab());          // 5: Keys
    root->addWidget(m_stack, 1);

    m_bottomLine = new QFrame(this);
    m_bottomLine->setFixedHeight(1);
    root->addWidget(m_bottomLine);

    auto *footer = new QWidget(this);
    auto *footerLayout = new QHBoxLayout(footer);
    footerLayout->setContentsMargins(16, 12, 16, 12);
    footerLayout->addStretch();
    auto *buttons = new QDialogButtonBox(QDialogButtonBox::Close, footer);
    connect(buttons, &QDialogButtonBox::rejected, this, &QDialog::accept);
    connect(buttons, &QDialogButtonBox::accepted, this, &QDialog::accept);
    footerLayout->addWidget(buttons);
    root->addWidget(footer);

    selectTab(TabAccounts);
    syncControlsFromSettings();
    applyTheme();
    refreshAccounts();
    loadPinePuristMode();

    connect(&ThemeManager::instance(), &ThemeManager::appearanceChanged, this, [this]() {
        syncControlsFromSettings();
        applyTheme();
    });
}

QWidget *PreferencesDialog::buildToolbarBar() {
    m_tabBar = new QWidget(this);
    m_tabBar->setObjectName(QStringLiteral("prefsToolbarBar"));

    auto *barLayout = new QHBoxLayout(m_tabBar);
    barLayout->setContentsMargins(12, 8, 12, 8);
    barLayout->setSpacing(4);
    barLayout->addStretch();

    m_tabGroup = new QButtonGroup(this);
    m_tabGroup->setExclusive(true);

    const QStringList titles = {
        tr("Accounts"),
        tr("Appearance"),
        tr("Composing"),
        tr("Filters"),
        tr("Notifications"),
        tr("Keys"),
    };

    for (int i = 0; i < titles.size(); ++i) {
        auto *btn = new QToolButton(m_tabBar);
        btn->setText(titles[i]);
        btn->setToolButtonStyle(Qt::ToolButtonTextUnderIcon);
        btn->setIconSize(QSize(24, 24));
        btn->setFixedSize(78, 54);
        btn->setCheckable(true);
        btn->setAutoRaise(false);
        btn->setFocusPolicy(Qt::NoFocus);
        btn->setCursor(Qt::PointingHandCursor);
        m_tabGroup->addButton(btn, i);
        m_tabButtons.push_back(btn);
        barLayout->addWidget(btn);

        connect(btn, &QToolButton::clicked, this, [this, i]() {
            selectTab(i);
        });
    }

    barLayout->addStretch();
    return m_tabBar;
}

void PreferencesDialog::selectTab(int index) {
    if (!m_stack || index < 0 || index >= m_stack->count()) return;
    m_stack->setCurrentIndex(index);
    for (int i = 0; i < m_tabButtons.size(); ++i) {
        m_tabButtons[i]->setChecked(i == index);
    }
    if (index == TabComposing) {
        populateAccountCombos();
        loadSignatureForSelectedAccount();
    } else if (index == TabFilters) {
        populateAccountCombos();
        loadFiltersForSelectedAccount();
    } else if (index == TabKeys) {
        loadPinePuristMode();
    }
    refreshTabBarStyle();
}

// ============================================================================
// Tab 0: Accounts
// ============================================================================

QWidget *PreferencesDialog::buildAccountsTab() {
    auto *page = new QWidget(this);
    auto *outer = new QHBoxLayout(page);
    outer->setContentsMargins(0, 0, 0, 0);
    outer->setSpacing(0);

    // Left account list pane
    auto *leftPane = new QWidget(page);
    leftPane->setFixedWidth(224);
    auto *leftLayout = new QVBoxLayout(leftPane);
    leftLayout->setContentsMargins(0, 0, 0, 0);
    leftLayout->setSpacing(0);

    // Neat account count header
    auto *leftHeader = new QWidget(leftPane);
    auto *leftHeaderLayout = new QHBoxLayout(leftHeader);
    leftHeaderLayout->setContentsMargins(10, 8, 10, 6);
    m_accountsStatus = new QLabel(tr("0 accounts"), leftHeader);
    QFont statusFont = m_accountsStatus->font();
    statusFont.setPointSizeF(qMax(10.0, statusFont.pointSizeF() - 1.5));
    statusFont.setBold(true);
    m_accountsStatus->setFont(statusFont);
    leftHeaderLayout->addWidget(m_accountsStatus);
    leftHeaderLayout->addStretch();
    leftLayout->addWidget(leftHeader);

    auto *leftTopSep = new QFrame(leftPane);
    leftTopSep->setFrameShape(QFrame::HLine);
    leftTopSep->setFixedHeight(1);
    leftLayout->addWidget(leftTopSep);

    m_accountsList = new QListWidget(leftPane);
    m_accountsList->setFrameShape(QFrame::NoFrame);
    m_accountsList->setAlternatingRowColors(true);
    leftLayout->addWidget(m_accountsList, 1);

    auto *leftSep = new QFrame(leftPane);
    leftSep->setFrameShape(QFrame::HLine);
    leftSep->setFixedHeight(1);
    leftLayout->addWidget(leftSep);

    auto *leftBar = new QHBoxLayout();
    leftBar->setContentsMargins(8, 8, 8, 8);
    leftBar->setSpacing(8);
    m_addAccountBtn = new QPushButton(tr("+ Add"), leftPane);
    m_addAccountBtn->setToolTip(tr("Add an account"));
    m_addAccountBtn->setCursor(Qt::PointingHandCursor);
    m_listRemoveAccountBtn = new QPushButton(QStringLiteral("− Remove"), leftPane);
    m_listRemoveAccountBtn->setToolTip(tr("Remove selected account"));
    m_listRemoveAccountBtn->setCursor(Qt::PointingHandCursor);
    m_listRemoveAccountBtn->setEnabled(false);
    leftBar->addWidget(m_addAccountBtn, 1);
    leftBar->addWidget(m_listRemoveAccountBtn, 1);
    leftLayout->addLayout(leftBar);

    outer->addWidget(leftPane);

    auto *vSep = new QFrame(page);
    vSep->setFrameShape(QFrame::VLine);
    outer->addWidget(vSep);

    // Right editor pane
    m_editorPane = new QWidget(page);
    auto *rightOuter = new QVBoxLayout(m_editorPane);
    rightOuter->setContentsMargins(0, 0, 0, 0);
    rightOuter->setSpacing(0);

    m_editorStack = new QStackedWidget(m_editorPane);

    auto *emptyPage = new QWidget(m_editorStack);
    auto *emptyLayout = new QVBoxLayout(emptyPage);
    emptyLayout->setContentsMargins(24, 24, 24, 24);
    m_editorEmptyLabel = new QLabel(tr("No accounts yet. Click + Add to add one."), emptyPage);
    m_editorEmptyLabel->setAlignment(Qt::AlignCenter);
    m_editorEmptyLabel->setProperty("posthutchCaption", true);
    emptyLayout->addWidget(m_editorEmptyLabel, 1);
    m_editorStack->addWidget(emptyPage);

    auto *editorScroll = new QScrollArea(m_editorStack);
    editorScroll->setWidgetResizable(true);
    editorScroll->setFrameShape(QFrame::NoFrame);
    auto *editorSb = new PosthutchScrollBar(Qt::Vertical, editorScroll);
    editorSb->setPaneActive(true);
    editorScroll->setVerticalScrollBar(editorSb);

    m_editorFormWrap = new QWidget(editorScroll);
    auto *ev = new QVBoxLayout(m_editorFormWrap);
    ev->setContentsMargins(18, 16, 18, 16);
    ev->setSpacing(12);

    // Account section
    auto *acctGroup = new QGroupBox(tr("Account"), m_editorFormWrap);
    auto *acctForm = new QFormLayout(acctGroup);
    configureFormLayout(acctForm);
    m_acctTypeValue = new QLabel(tr("IMAP"), acctGroup);
    m_acctEmail = new QLineEdit(acctGroup);
    m_acctName = new QLineEdit(acctGroup);
    m_acctName->setPlaceholderText(tr("Shown in the mailbox list"));
    m_acctDisplayName = new QLineEdit(acctGroup);
    m_acctDisplayName->setPlaceholderText(tr("Name recipients see in From"));
    acctForm->addRow(tr("Type:"), m_acctTypeValue);
    acctForm->addRow(tr("Email address:"), m_acctEmail);
    acctForm->addRow(tr("Account name:"), m_acctName);
    acctForm->addRow(tr("Your name:"), m_acctDisplayName);
    ev->addWidget(acctGroup);

    // Incoming section
    auto *inGroup = new QGroupBox(tr("Incoming Server"), m_editorFormWrap);
    auto *inForm = new QFormLayout(inGroup);
    configureFormLayout(inForm);
    m_inHost = new QLineEdit(inGroup);
    auto *inPortRow = new QHBoxLayout();
    m_inPort = new QSpinBox(inGroup);
    m_inPort->setRange(1, 65535);
    m_inPort->setValue(993);
    m_inSecurity = new QComboBox(inGroup);
    m_inSecurity->addItem(tr("SSL/TLS (Implicit)"), QStringLiteral("implicit_tls"));
    m_inSecurity->addItem(tr("STARTTLS"), QStringLiteral("start_tls"));
    inPortRow->addWidget(m_inPort);
    inPortRow->addWidget(m_inSecurity, 1);
    m_inUser = new QLineEdit(inGroup);
    inForm->addRow(tr("Server:"), m_inHost);
    inForm->addRow(tr("Port / TLS:"), inPortRow);
    inForm->addRow(tr("Username:"), m_inUser);

    m_popRetentionRow = new QWidget(inGroup);
    auto *retLayout = new QHBoxLayout(m_popRetentionRow);
    retLayout->setContentsMargins(0, 0, 0, 0);
    m_popRetentionMode = new QComboBox(m_popRetentionRow);
    m_popRetentionMode->addItem(tr("Leave on server"), QStringLiteral("never"));
    m_popRetentionMode->addItem(tr("Delete after days"), QStringLiteral("delete_after_days"));
    m_popRetentionMode->addItem(tr("Delete immediately"), QStringLiteral("delete_immediately"));
    m_popRetentionDays = new QSpinBox(m_popRetentionRow);
    m_popRetentionDays->setRange(1, 3650);
    m_popRetentionDays->setValue(14);
    m_popRetentionDays->setSuffix(tr(" days"));
    retLayout->addWidget(m_popRetentionMode, 1);
    retLayout->addWidget(m_popRetentionDays);
    inForm->addRow(tr("POP3 retention:"), m_popRetentionRow);
    ev->addWidget(inGroup);

    // Sync section
    auto *syncGroup = new QGroupBox(tr("Sync"), m_editorFormWrap);
    auto *syncForm = new QFormLayout(syncGroup);
    configureFormLayout(syncForm);
    auto *syncRow = new QHBoxLayout();
    m_syncCadenceCombo = new QComboBox(syncGroup);
    m_syncCadenceCombo->addItem(tr("Every 1 minute"), 60);
    m_syncCadenceCombo->addItem(tr("Every 2 minutes (Default)"), 120);
    m_syncCadenceCombo->addItem(tr("Every 5 minutes"), 300);
    m_syncCadenceCombo->addItem(tr("Every 10 minutes"), 600);
    m_syncCadenceCombo->addItem(tr("Every 15 minutes"), 900);
    m_syncCadenceCombo->addItem(tr("Every 30 minutes"), 1800);
    m_syncCadenceCombo->addItem(tr("Every hour"), 3600);
    m_syncCadenceCombo->addItem(tr("Custom..."), -1);
    m_syncCadenceCombo->addItem(tr("Manually"), 0);
    m_syncCadenceCombo->setCurrentIndex(m_syncCadenceCombo->findData(120));
    m_syncCustomMinutes = new QSpinBox(syncGroup);
    m_syncCustomMinutes->setRange(1, 1440);
    m_syncCustomMinutes->setValue(2);
    m_syncCustomMinutes->setSuffix(tr(" min"));
    m_syncCustomMinutes->setVisible(false);
    m_syncCustomMinutes->setEnabled(false);
    syncRow->addWidget(m_syncCadenceCombo, 1);
    syncRow->addWidget(m_syncCustomMinutes);
    syncForm->addRow(tr("Check for new messages:"), syncRow);

    m_imapPushWrap = new QWidget(syncGroup);
    auto *imapPushLayout = new QVBoxLayout(m_imapPushWrap);
    imapPushLayout->setContentsMargins(0, 4, 0, 0);
    imapPushLayout->setSpacing(2);
    m_imapPushCheck = new QCheckBox(tr("Use IMAP Push (IDLE) for instant INBOX updates"), m_imapPushWrap);
    m_imapPushCaption = makeCaption(
        tr("Keeps an IMAP IDLE connection open for instant INBOX delivery (works with FastMail, Gmail and Dovecot). Other folders still sync on the cadence above."),
        m_imapPushWrap);
    imapPushLayout->addWidget(m_imapPushCheck);
    imapPushLayout->addWidget(m_imapPushCaption);
    syncForm->addRow(QString(), m_imapPushWrap);
    ev->addWidget(syncGroup);

    // Outgoing section
    auto *outGroup = new QGroupBox(tr("Outgoing Server (SMTP)"), m_editorFormWrap);
    auto *outLayout = new QVBoxLayout(outGroup);
    m_smtpEnabled = new QCheckBox(tr("Enable outgoing SMTP"), outGroup);
    outLayout->addWidget(m_smtpEnabled);
    m_smtpFields = new QWidget(outGroup);
    auto *smtpForm = new QFormLayout(m_smtpFields);
    configureFormLayout(smtpForm);
    smtpForm->setContentsMargins(0, 4, 0, 0);
    m_smtpHost = new QLineEdit(m_smtpFields);
    auto *smtpPortRow = new QHBoxLayout();
    m_smtpPort = new QSpinBox(m_smtpFields);
    m_smtpPort->setRange(1, 65535);
    m_smtpPort->setValue(587);
    m_smtpSecurity = new QComboBox(m_smtpFields);
    m_smtpSecurity->addItem(tr("STARTTLS"), QStringLiteral("start_tls"));
    m_smtpSecurity->addItem(tr("SSL/TLS (Implicit)"), QStringLiteral("implicit_tls"));
    smtpPortRow->addWidget(m_smtpPort);
    smtpPortRow->addWidget(m_smtpSecurity, 1);
    m_smtpUser = new QLineEdit(m_smtpFields);
    smtpForm->addRow(tr("Server:"), m_smtpHost);
    smtpForm->addRow(tr("Port / TLS:"), smtpPortRow);
    smtpForm->addRow(tr("Username:"), m_smtpUser);
    outLayout->addWidget(m_smtpFields);
    ev->addWidget(outGroup);

    // Password section
    auto *pwGroup = new QGroupBox(tr("Password"), m_editorFormWrap);
    auto *pwForm = new QFormLayout(pwGroup);
    configureFormLayout(pwForm);
    m_newPassword = new QLineEdit(pwGroup);
    m_newPassword->setEchoMode(QLineEdit::Password);
    m_newPassword->setPlaceholderText(tr("Leave empty to keep the current one"));
    pwForm->addRow(tr("New password:"), m_newPassword);
    ev->addWidget(pwGroup);

    // Privacy section
    auto *privacyGroup = new QGroupBox(tr("Privacy"), m_editorFormWrap);
    auto *privacyLayout = new QVBoxLayout(privacyGroup);
    m_acctLoadRemoteImages = new QCheckBox(
        tr("Automatically load linked remote images for this account"), privacyGroup);
    privacyLayout->addWidget(m_acctLoadRemoteImages);
    ev->addWidget(privacyGroup);

    // Special Folders section
    auto *specialFoldersGroup = new QGroupBox(tr("Special Folders"), m_editorFormWrap);
    auto *specialFoldersForm = new QFormLayout(specialFoldersGroup);
    configureFormLayout(specialFoldersForm);
    m_acctArchiveFolderCombo = new QComboBox(specialFoldersGroup);
    m_acctSpamFolderCombo = new QComboBox(specialFoldersGroup);
    m_acctTrashFolderCombo = new QComboBox(specialFoldersGroup);
    specialFoldersForm->addRow(tr("Archive:"), m_acctArchiveFolderCombo);
    specialFoldersForm->addRow(tr("Spam / Junk:"), m_acctSpamFolderCombo);
    specialFoldersForm->addRow(tr("Trash:"), m_acctTrashFolderCombo);
    ev->addWidget(specialFoldersGroup);

    // Actions row
    m_editorFeedback = new QLabel(m_editorFormWrap);
    m_editorFeedback->setWordWrap(true);
    ev->addWidget(m_editorFeedback);

    auto *actionRow = new QHBoxLayout();
    m_removeAccountBtn = new QPushButton(tr("Remove Account..."), m_editorFormWrap);
    m_syncAccountBtn = new QPushButton(tr("Sync Now"), m_editorFormWrap);
    m_saveAccountBtn = new QPushButton(tr("Save"), m_editorFormWrap);
    actionRow->addWidget(m_removeAccountBtn);
    actionRow->addStretch();
    actionRow->addWidget(m_syncAccountBtn);
    actionRow->addWidget(m_saveAccountBtn);
    ev->addLayout(actionRow);
    ev->addStretch();

    editorScroll->setWidget(m_editorFormWrap);
    m_editorStack->addWidget(editorScroll);
    rightOuter->addWidget(m_editorStack, 1);
    outer->addWidget(m_editorPane, 1);

    connect(m_addAccountBtn, &QPushButton::clicked, this, &PreferencesDialog::openAddAccountDialog);
    connect(m_listRemoveAccountBtn, &QPushButton::clicked, this, &PreferencesDialog::removeSelectedAccount);
    connect(m_accountsList, &QListWidget::currentRowChanged, this, &PreferencesDialog::loadAccountIntoEditor);
    connect(m_smtpEnabled, &QCheckBox::toggled, m_smtpFields, &QWidget::setEnabled);
    connect(m_popRetentionMode, &QComboBox::currentIndexChanged, this, [this]() {
        const bool isDays = m_popRetentionMode->currentData().toString() == QLatin1String("delete_after_days");
        m_popRetentionDays->setEnabled(isDays);
    });
    connect(m_syncCadenceCombo, &QComboBox::currentIndexChanged, this, [this]() {
        const bool isCustom = m_syncCadenceCombo->currentData().toInt() == -1;
        m_syncCustomMinutes->setVisible(isCustom);
        m_syncCustomMinutes->setEnabled(isCustom);
    });
    connect(m_saveAccountBtn, &QPushButton::clicked, this, &PreferencesDialog::saveSelectedAccount);
    connect(m_syncAccountBtn, &QPushButton::clicked, this, &PreferencesDialog::syncSelectedAccount);
    connect(m_removeAccountBtn, &QPushButton::clicked, this, &PreferencesDialog::removeSelectedAccount);
    connect(m_acctLoadRemoteImages, &QCheckBox::toggled, this, [this](bool checked) {
        if (m_updatingControls || m_editingAccountId <= 0) {
            return;
        }
        QSettings().setValue(
            QStringLiteral("accounts/allowRemoteImages_%1").arg(m_editingAccountId), checked);
    });
    auto connectSpecialFolderCombo = [this](QComboBox *combo, const QString &keyPrefix) {
        connect(combo, &QComboBox::currentIndexChanged, this, [this, combo, keyPrefix](int) {
            if (m_updatingControls || m_editingAccountId <= 0) {
                return;
            }
            const qint64 mbId = combo->currentData().toLongLong();
            QSettings().setValue(keyPrefix.arg(m_editingAccountId), mbId);
        });
    };
    connectSpecialFolderCombo(m_acctArchiveFolderCombo, QStringLiteral("accounts/archiveMailbox_%1"));
    connectSpecialFolderCombo(m_acctSpamFolderCombo, QStringLiteral("accounts/spamMailbox_%1"));
    connectSpecialFolderCombo(m_acctTrashFolderCombo, QStringLiteral("accounts/trashMailbox_%1"));

    clearAccountEditor();
    return page;
}

// ============================================================================
// Tab 1: Appearance
// ============================================================================

QWidget *PreferencesDialog::buildAppearanceTab() {
    auto *scroll = new QScrollArea(this);
    scroll->setWidgetResizable(true);
    scroll->setFrameShape(QFrame::NoFrame);
    auto *scrollBar = new PosthutchScrollBar(Qt::Vertical, scroll);
    scrollBar->setPaneActive(true);
    scroll->setVerticalScrollBar(scrollBar);
    scroll->setVerticalScrollBarPolicy(Qt::ScrollBarAlwaysOn);

    auto *page = new QWidget(scroll);
    auto *grid = new QGridLayout(page);
    grid->setContentsMargins(24, 18, 24, 20);
    grid->setHorizontalSpacing(16);
    grid->setVerticalSpacing(14);
    grid->setColumnMinimumWidth(0, 140);
    grid->setColumnStretch(1, 1);

    int r = 0;

    // Theme
    grid->addWidget(makeRowLabel(tr("Theme"), page), r, 0);
    auto *themeRow = new QHBoxLayout();
    themeRow->setSpacing(16);
    m_themeModern = new QRadioButton(tr("Modern Flat"), page);
    m_themeClassic = new QRadioButton(tr("Classic App"), page);
    m_themeUltra = new QRadioButton(tr("Ultra Modern"), page);
    auto *themeBtns = new QButtonGroup(this);
    themeBtns->addButton(m_themeModern);
    themeBtns->addButton(m_themeClassic);
    themeBtns->addButton(m_themeUltra);
    themeRow->addWidget(m_themeModern);
    themeRow->addWidget(m_themeClassic);
    themeRow->addWidget(m_themeUltra);
    themeRow->addStretch();
    grid->addLayout(themeRow, r++, 1);

    // Classic color scheme
    grid->addWidget(makeRowLabel(tr("Classic color scheme"), page), r, 0);
    auto *classicSchemeWrap = new QVBoxLayout();
    classicSchemeWrap->setSpacing(4);
    m_classicSchemeCombo = new QComboBox(page);
    m_classicSchemeCombo->addItem(tr("Modern Aluminium (Default)"), static_cast<int>(ClassicColorScheme::ModernAluminium));
    m_classicSchemeCombo->addItem(tr("Cool Mist Slate"), static_cast<int>(ClassicColorScheme::CoolMistSlate));
    m_classicSchemeCombo->addItem(tr("Slate Grey"), static_cast<int>(ClassicColorScheme::StudioGraphite));
    m_classicSchemeCombo->setMaximumWidth(280);
    classicSchemeWrap->addWidget(m_classicSchemeCombo);
    m_classicSchemeCaption = makeCaption(tr("Applies when Classic App is selected."), page);
    classicSchemeWrap->addWidget(m_classicSchemeCaption);
    grid->addLayout(classicSchemeWrap, r++, 1);

    // Drawer side
    grid->addWidget(makeRowLabel(tr("Drawer side"), page), r, 0);
    auto *drawerWrap = new QVBoxLayout();
    drawerWrap->setSpacing(4);
    auto *drawerRow = new QHBoxLayout();
    drawerRow->setSpacing(16);
    m_drawerLeft = new QRadioButton(tr("Left"), page);
    m_drawerRight = new QRadioButton(tr("Right"), page);
    auto *drawerBtns = new QButtonGroup(this);
    drawerBtns->addButton(m_drawerLeft);
    drawerBtns->addButton(m_drawerRight);
    drawerRow->addWidget(m_drawerLeft);
    drawerRow->addWidget(m_drawerRight);
    drawerRow->addStretch();
    drawerWrap->addLayout(drawerRow);
    m_drawerCaption = makeCaption(tr("The mailboxes drawer belongs to the Classic App theme."), page);
    drawerWrap->addWidget(m_drawerCaption);
    grid->addLayout(drawerWrap, r++, 1);

    // Mode
    grid->addWidget(makeRowLabel(tr("Mode"), page), r, 0);
    m_modeCombo = new QComboBox(page);
    m_modeCombo->addItem(tr("Light"), static_cast<int>(ModeChoice::Light));
    m_modeCombo->addItem(tr("Dark"), static_cast<int>(ModeChoice::Dark));
    m_modeCombo->addItem(tr("Match System"), static_cast<int>(ModeChoice::System));
    m_modeCombo->setMaximumWidth(240);
    grid->addWidget(m_modeCombo, r++, 1);

    // Toolbar icons (with live SVG preview strips)
    grid->addWidget(makeRowLabel(tr("Toolbar icons"), page), r, 0);
    m_iconGroup = new QGroupBox(tr("Classic App && Modern Flat"), page);
    auto *iconLayout = new QVBoxLayout(m_iconGroup);
    iconLayout->setSpacing(7);
    auto *iconBtnGroup = new QButtonGroup(this);

    struct OptionSpec {
        ToolbarIconStyle style;
        QString label;
    };
    const QVector<OptionSpec> options = {
        { ToolbarIconStyle::PostalHeritage, tr("Postal Heritage (Classic Default)") },
        { ToolbarIconStyle::MutedStationery, tr("Muted Stationery") },
        { ToolbarIconStyle::SnowLeopardClassic, tr("Classic") },
        { ToolbarIconStyle::MutedEditorial, tr("Muted Editorial") },
        { ToolbarIconStyle::SoftDuotone, tr("Soft Duotone Tint (Modern Flat Default)") },
        { ToolbarIconStyle::ArchitecturalLine, tr("Architectural Line") },
    };

    const auto &ids = previewIconIds();
    for (const auto &opt : options) {
        IconOptionRow row;
        row.style = opt.style;
        row.radio = new QRadioButton(opt.label, m_iconGroup);
        iconBtnGroup->addButton(row.radio);

        auto *card = new ClickableCard(row.radio, m_iconGroup);
        row.card = card;
        auto *cardLayout = new QVBoxLayout(card);
        cardLayout->setContentsMargins(10, 6, 10, 6);
        cardLayout->setSpacing(4);
        cardLayout->addWidget(row.radio);

        row.strip = new QWidget(card);
        auto *stripLayout = new QHBoxLayout(row.strip);
        stripLayout->setContentsMargins(8, 4, 8, 4);
        stripLayout->setSpacing(12);
        for (int i = 0; i < ids.size(); ++i) {
            auto *lbl = new QLabel(row.strip);
            lbl->setFixedSize(22, 22);
            lbl->setAlignment(Qt::AlignCenter);
            stripLayout->addWidget(lbl);
            row.iconLabels.push_back(lbl);
        }
        stripLayout->addStretch();
        cardLayout->addWidget(row.strip);
        iconLayout->addWidget(card);

        const ToolbarIconStyle chosenStyle = opt.style;
        connect(row.radio, &QRadioButton::toggled, this, [this, chosenStyle](bool checked) {
            if (!m_updatingControls && checked) {
                ThemeManager::instance().setIconStyle(chosenStyle);
            }
        });
        m_iconRows.push_back(row);
    }
    m_iconCaption = makeCaption(tr("Toolbar icon sets apply to Classic App and Modern Flat."), m_iconGroup);
    iconLayout->addWidget(m_iconCaption);
    grid->addWidget(m_iconGroup, r++, 1);

    // Folder icons
    grid->addWidget(makeRowLabel(tr("Folder icons"), page), r, 0);
    auto *folderWrap = new QVBoxLayout();
    folderWrap->setSpacing(4);
    auto *folderRow = new QHBoxLayout();
    folderRow->setSpacing(16);
    m_folderFlat = new QRadioButton(tr("Flat"), page);
    m_folderClassic = new QRadioButton(tr("Classic"), page);
    m_folderHeritage = new QRadioButton(tr("Heritage"), page);
    auto *folderBtns = new QButtonGroup(this);
    folderBtns->addButton(m_folderFlat);
    folderBtns->addButton(m_folderClassic);
    folderBtns->addButton(m_folderHeritage);
    folderRow->addWidget(m_folderFlat);
    folderRow->addWidget(m_folderClassic);
    folderRow->addWidget(m_folderHeritage);
    folderRow->addStretch();
    folderWrap->addLayout(folderRow);
    m_folderCaption = makeCaption(QString(), page);
    folderWrap->addWidget(m_folderCaption);
    grid->addLayout(folderWrap, r++, 1);

    // Scroll bars
    grid->addWidget(makeRowLabel(tr("Scroll bars"), page), r, 0);
    auto *scrollWrap = new QVBoxLayout();
    scrollWrap->setSpacing(6);
    auto *scrollTopRow = new QHBoxLayout();
    scrollTopRow->setSpacing(12);
    m_scrollStyleCombo = new QComboBox(page);
    m_scrollStyleCombo->addItem(tr("Blue Gel"), static_cast<int>(ScrollBarStyle::Aqua));
    m_scrollStyleCombo->addItem(tr("Neutral Grey"), static_cast<int>(ScrollBarStyle::Graphite));
    m_scrollStyleCombo->addItem(tr("Flat"), static_cast<int>(ScrollBarStyle::Flat));
    m_scrollArrowsCombo = new QComboBox(page);
    m_scrollArrowsCombo->addItem(tr("Arrows together"), static_cast<int>(ScrollArrowPlacement::Together));
    m_scrollArrowsCombo->addItem(tr("Arrows at each end"), static_cast<int>(ScrollArrowPlacement::Split));
    scrollTopRow->addWidget(m_scrollStyleCombo);
    scrollTopRow->addWidget(m_scrollArrowsCombo);
    scrollTopRow->addStretch();
    scrollWrap->addLayout(scrollTopRow);

    m_scrollSwatchRow = new QWidget(page);
    auto *swatchLayout = new QHBoxLayout(m_scrollSwatchRow);
    swatchLayout->setContentsMargins(0, 2, 0, 2);
    swatchLayout->setSpacing(10);
    struct SwatchSpec {
        ScrollWeight weight;
        QString label;
    };
    const QVector<SwatchSpec> swatchSpecs = {
        { ScrollWeight::Lightest, tr("Lightest") },
        { ScrollWeight::Light, tr("Light") },
        { ScrollWeight::Medium, tr("Medium") },
        { ScrollWeight::Solid, tr("Solid") },
    };
    for (const auto &spec : swatchSpecs) {
        auto *btn = new QToolButton(m_scrollSwatchRow);
        btn->setText(spec.label);
        btn->setToolButtonStyle(Qt::ToolButtonTextUnderIcon);
        btn->setIconSize(QSize(44, 64));
        btn->setCheckable(true);
        btn->setCursor(Qt::PointingHandCursor);
        btn->setMinimumWidth(68);
        swatchLayout->addWidget(btn);

        const ScrollWeight w = spec.weight;
        connect(btn, &QToolButton::clicked, this, [this, w]() {
            if (!m_updatingControls) {
                ThemeManager::instance().setScrollWeight(w);
            }
        });
        m_scrollSwatches.push_back({ spec.weight, btn });
    }
    swatchLayout->addStretch();
    scrollWrap->addWidget(m_scrollSwatchRow);

    m_scrollCaption = makeCaption(QString(), page);
    scrollWrap->addWidget(m_scrollCaption);
    grid->addLayout(scrollWrap, r++, 1);

    // List columns overflow behaviour (Option A default vs Option B)
    grid->addWidget(makeRowLabel(tr("List columns"), page), r, 0);
    auto *colOverflowWrap = new QVBoxLayout();
    colOverflowWrap->setSpacing(4);
    auto *colOverflowRow = new QHBoxLayout();
    colOverflowRow->setSpacing(16);
    m_colOverflowScroll = new QRadioButton(tr("Scroll horizontally"), page);
    m_colOverflowFit = new QRadioButton(tr("Auto-fit before scrolling"), page);
    auto *colOverflowBtns = new QButtonGroup(this);
    colOverflowBtns->addButton(m_colOverflowScroll);
    colOverflowBtns->addButton(m_colOverflowFit);
    colOverflowRow->addWidget(m_colOverflowScroll);
    colOverflowRow->addWidget(m_colOverflowFit);
    colOverflowRow->addStretch();
    colOverflowWrap->addLayout(colOverflowRow);
    colOverflowWrap->addWidget(makeCaption(
        tr("Scroll horizontally keeps column widths and shows a horizontal scroll bar when columns overflow. Auto-fit trims Subject and From first so Date stays visible on narrower screens."),
        page));
    grid->addLayout(colOverflowWrap, r++, 1);

    // Unread counts with live INBOX [3] preview
    grid->addWidget(makeRowLabel(tr("Unread counts"), page), r, 0);
    auto *unreadWrap = new QVBoxLayout();
    unreadWrap->setSpacing(6);
    auto *unreadRadioRow = new QHBoxLayout();
    unreadRadioRow->setSpacing(16);
    m_unreadPills = new QRadioButton(tr("Pills"), page);
    m_unreadPlain = new QRadioButton(tr("Plain"), page);
    auto *unreadBtns = new QButtonGroup(this);
    unreadBtns->addButton(m_unreadPills);
    unreadBtns->addButton(m_unreadPlain);
    unreadRadioRow->addWidget(m_unreadPills);
    unreadRadioRow->addWidget(m_unreadPlain);
    unreadRadioRow->addStretch();
    unreadWrap->addLayout(unreadRadioRow);

    auto *previewLine = new QHBoxLayout();
    previewLine->setSpacing(10);
    m_unreadPreviewBox = new QWidget(page);
    auto *pvLayout = new QHBoxLayout(m_unreadPreviewBox);
    pvLayout->setContentsMargins(8, 3, 8, 3);
    pvLayout->setSpacing(8);
    auto *inboxLbl = new QLabel(tr("INBOX"), m_unreadPreviewBox);
    QFont inboxFont = inboxLbl->font();
    inboxFont.setPointSizeF(11.0);
    inboxLbl->setFont(inboxFont);
    m_unreadPreviewBadge = new QLabel(tr("3"), m_unreadPreviewBox);
    pvLayout->addWidget(inboxLbl);
    pvLayout->addWidget(m_unreadPreviewBadge);
    previewLine->addWidget(m_unreadPreviewBox);
    previewLine->addWidget(makeCaption(tr("Shown next to mailboxes in the sidebar and drawer."), page), 1);
    unreadWrap->addLayout(previewLine);
    grid->addLayout(unreadWrap, r++, 1);

    // Text size
    grid->addWidget(makeRowLabel(tr("Text size"), page), r, 0);
    auto *sizeRow = new QHBoxLayout();
    sizeRow->setSpacing(12);
    m_textSizeCombo = new QComboBox(page);
    m_textSizeCombo->addItem(tr("Small"), static_cast<int>(TextSizeChoice::Small));
    m_textSizeCombo->addItem(tr("Medium"), static_cast<int>(TextSizeChoice::Medium));
    m_textSizeCombo->addItem(tr("Large"), static_cast<int>(TextSizeChoice::Large));
    m_textSizeCombo->addItem(tr("X-Large"), static_cast<int>(TextSizeChoice::ExtraLarge));
    m_textSizeCombo->setMinimumWidth(160);
    sizeRow->addWidget(m_textSizeCombo);
    sizeRow->addWidget(makeCaption(tr("Message list and sidebar"), page), 1);
    grid->addLayout(sizeRow, r++, 1);

    // Header labels
    grid->addWidget(makeRowLabel(tr("Header labels"), page), r, 0);
    auto *hdrWrap = new QVBoxLayout();
    hdrWrap->setSpacing(4);
    auto *hdrRow = new QHBoxLayout();
    hdrRow->setSpacing(12);
    m_headerLabelSizeCombo = new QComboBox(page);
    m_headerLabelSizeCombo->addItem(tr("Small"), static_cast<int>(HeaderLabelSize::Small));
    m_headerLabelSizeCombo->addItem(tr("Medium"), static_cast<int>(HeaderLabelSize::Medium));
    m_headerLabelSizeCombo->addItem(tr("Large"), static_cast<int>(HeaderLabelSize::Large));
    m_headerLabelSizeCombo->setMinimumWidth(140);
    m_headerLabelWeightCombo = new QComboBox(page);
    m_headerLabelWeightCombo->addItem(tr("Regular"), static_cast<int>(HeaderLabelWeight::Regular));
    m_headerLabelWeightCombo->addItem(tr("Semibold"), static_cast<int>(HeaderLabelWeight::Semibold));
    m_headerLabelWeightCombo->addItem(tr("Bold"), static_cast<int>(HeaderLabelWeight::Bold));
    m_headerLabelWeightCombo->setMinimumWidth(140);
    hdrRow->addWidget(m_headerLabelSizeCombo);
    hdrRow->addWidget(m_headerLabelWeightCombo);
    hdrRow->addStretch();
    hdrWrap->addLayout(hdrRow);
    m_headerLabelCaption = makeCaption(QString(), page);
    hdrWrap->addWidget(m_headerLabelCaption);
    grid->addLayout(hdrWrap, r++, 1);

    // Toolbar layout
    grid->addWidget(makeRowLabel(tr("Toolbar"), page), r, 0);
    auto *tbWrap = new QVBoxLayout();
    tbWrap->setSpacing(4);
    auto *tbRow = new QHBoxLayout();
    tbRow->setSpacing(16);
    m_toolbarTrackSidebar = new QRadioButton(tr("Track sidebar"), page);
    m_toolbarOneRun = new QRadioButton(tr("One run"), page);
    auto *tbBtns = new QButtonGroup(this);
    tbBtns->addButton(m_toolbarTrackSidebar);
    tbBtns->addButton(m_toolbarOneRun);
    tbRow->addWidget(m_toolbarTrackSidebar);
    tbRow->addWidget(m_toolbarOneRun);
    tbRow->addStretch();
    tbWrap->addLayout(tbRow);
    m_toolbarCaption = makeCaption(tr("Track sidebar keeps Get Mail and Compose above the sidebar, and the other buttons start at the message list. Modern Flat only."), page);
    tbWrap->addWidget(m_toolbarCaption);
    grid->addLayout(tbWrap, r++, 1);

    // Layout heading
    auto *layoutSep = new QFrame(page);
    layoutSep->setFrameShape(QFrame::HLine);
    grid->addWidget(layoutSep, r++, 0, 1, 2);
    auto *layoutHeading = new QLabel(tr("LAYOUT"), page);
    QFont hf = layoutHeading->font();
    hf.setBold(true);
    hf.setPointSizeF(qMax(10.0, hf.pointSizeF() - 1.5));
    layoutHeading->setFont(hf);
    layoutHeading->setProperty("posthutchCaption", true);
    grid->addWidget(layoutHeading, r++, 0, 1, 2);

    // Message layout (Reading pane)
    grid->addWidget(makeRowLabel(tr("Message layout"), page), r, 0);
    auto *paneWrap = new QVBoxLayout();
    paneWrap->setSpacing(4);
    m_paneCombo = new QComboBox(page);
    m_paneCombo->addItem(tr("Columns (message list left, message right)"), static_cast<int>(ReadingPane::Right));
    m_paneCombo->addItem(tr("Horizontal (message list above message)"), static_cast<int>(ReadingPane::Below));
    m_paneCombo->setMaximumWidth(320);
    paneWrap->addWidget(m_paneCombo);
    paneWrap->addWidget(makeCaption(tr("Remembered separately for Classic, Modern Flat and Ultra Modern. Defaults: horizontal in Classic; columns in Modern Flat and Ultra Modern."), page));
    grid->addLayout(paneWrap, r++, 1);

    // Sidebar content
    grid->addWidget(makeRowLabel(tr("Sidebar"), page), r, 0);
    auto *sbRow = new QHBoxLayout();
    sbRow->setSpacing(16);
    m_sidebarByAccount = new QRadioButton(tr("By account"), page);
    m_sidebarWithSmart = new QRadioButton(tr("Accounts and Smart Mailboxes"), page);
    auto *sbBtns = new QButtonGroup(this);
    sbBtns->addButton(m_sidebarByAccount);
    sbBtns->addButton(m_sidebarWithSmart);
    sbRow->addWidget(m_sidebarByAccount);
    sbRow->addWidget(m_sidebarWithSmart);
    sbRow->addStretch();
    grid->addLayout(sbRow, r++, 1);

    // Dock icon badge
    grid->addWidget(makeRowLabel(tr("Dock badge"), page), r, 0);
    auto *badgeWrap = new QVBoxLayout();
    badgeWrap->setSpacing(4);
    m_showDockBadgeCheck = new QCheckBox(tr("Show unread INBOX count on app icon"), page);
    badgeWrap->addWidget(m_showDockBadgeCheck);
    grid->addLayout(badgeWrap, r++, 1);

    // Favorites
    grid->addWidget(makeRowLabel(tr("Favorites"), page), r, 0);
    auto *favWrap = new QVBoxLayout();
    favWrap->setSpacing(4);
    m_showFavoritesCheck = new QCheckBox(tr("Show Favorite folders above account list"), page);
    favWrap->addWidget(m_showFavoritesCheck);
    favWrap->addWidget(makeCaption(tr("Right-click any folder in the sidebar to add or remove it from Favorites."), page));
    grid->addLayout(favWrap, r++, 1);

    // Sidebar text size
    grid->addWidget(makeRowLabel(tr("Sidebar text size"), page), r, 0);
    auto *sbTextRow = new QHBoxLayout();
    m_sidebarTextSizeSpin = new QSpinBox(page);
    m_sidebarTextSizeSpin->setRange(10, 18);
    m_sidebarTextSizeSpin->setValue(12);
    m_sidebarTextSizeSpin->setSuffix(tr(" pt"));
    m_sidebarTextSizeSpin->setMinimumWidth(100);
    sbTextRow->addWidget(m_sidebarTextSizeSpin);
    sbTextRow->addStretch();
    grid->addLayout(sbTextRow, r++, 1);

    // Sidebar icon size
    grid->addWidget(makeRowLabel(tr("Sidebar icon size"), page), r, 0);
    auto *sbIconRow = new QHBoxLayout();
    m_sidebarIconSizeSpin = new QSpinBox(page);
    m_sidebarIconSizeSpin->setRange(12, 24);
    m_sidebarIconSizeSpin->setValue(18);
    m_sidebarIconSizeSpin->setSuffix(tr(" px"));
    m_sidebarIconSizeSpin->setMinimumWidth(100);
    sbIconRow->addWidget(m_sidebarIconSizeSpin);
    sbIconRow->addStretch();
    grid->addLayout(sbIconRow, r++, 1);

    // Zoom heading
    auto *zoomSep = new QFrame(page);
    zoomSep->setFrameShape(QFrame::HLine);
    grid->addWidget(zoomSep, r++, 0, 1, 2);
    auto *zoomHeading = new QLabel(tr("ZOOM"), page);
    zoomHeading->setFont(hf);
    zoomHeading->setProperty("posthutchCaption", true);
    grid->addWidget(zoomHeading, r++, 0, 1, 2);

    int dispW = 0;
    int dispH = 0;
    const QString autoPct = displaySizeInfo(this, &dispW, &dispH);
    const int autoComposePct = automaticComposeZoomPercent(this);

    // Message zoom
    grid->addWidget(makeRowLabel(tr("Messages"), page), r, 0);
    auto *msgZoomWrap = new QVBoxLayout();
    msgZoomWrap->setSpacing(4);
    m_messageZoomCombo = new QComboBox(page);
    m_messageZoomCombo->addItem(tr("Automatic (%1)").arg(autoPct), 0);
    for (int z : zoomSteps()) {
        m_messageZoomCombo->addItem(tr("%1%").arg(z), z);
    }
    m_messageZoomCombo->setMaximumWidth(240);
    msgZoomWrap->addWidget(m_messageZoomCombo);
    msgZoomWrap->addWidget(makeCaption(tr("Reading pane and message windows."), page));
    grid->addLayout(msgZoomWrap, r++, 1);

    // Compose zoom
    grid->addWidget(makeRowLabel(tr("Compose"), page), r, 0);
    auto *cmpZoomWrap = new QVBoxLayout();
    cmpZoomWrap->setSpacing(4);
    m_composeZoomCombo = new QComboBox(page);
    m_composeZoomCombo->addItem(tr("Automatic (%1%)").arg(autoComposePct), 0);
    for (int z : zoomSteps()) {
        m_composeZoomCombo->addItem(tr("%1%").arg(z), z);
    }
    m_composeZoomCombo->setMaximumWidth(240);
    cmpZoomWrap->addWidget(m_composeZoomCombo);
    cmpZoomWrap->addWidget(makeCaption(tr("New messages, replies and forwards."), page));
    cmpZoomWrap->addWidget(makeCaption(
        tr("Automatic is 110% for Messages and 120% for Compose on displays 2K or wider (100% otherwise). This display is %1 × %2 pixels.")
            .arg(dispW).arg(dispH),
        page));
    grid->addLayout(cmpZoomWrap, r++, 1);

    grid->setRowStretch(r, 1);
    scroll->setWidget(page);

    // Connections
    connect(m_themeClassic, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setTheme(ThemeChoice::ClassicApp);
    });
    connect(m_themeModern, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setTheme(ThemeChoice::ModernFlat);
    });
    connect(m_themeUltra, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setTheme(ThemeChoice::UltraModern);
    });
    connect(m_classicSchemeCombo, &QComboBox::currentIndexChanged, this, [this](int idx) {
        if (!m_updatingControls && idx >= 0) {
            ThemeManager::instance().setClassicColorScheme(
                static_cast<ClassicColorScheme>(m_classicSchemeCombo->itemData(idx).toInt()));
        }
    });
    connect(m_drawerLeft, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setDrawerSide(DrawerSide::Left);
    });
    connect(m_drawerRight, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setDrawerSide(DrawerSide::Right);
    });
    connect(m_modeCombo, &QComboBox::currentIndexChanged, this, [this](int idx) {
        if (!m_updatingControls && idx >= 0) {
            ThemeManager::instance().setMode(static_cast<ModeChoice>(m_modeCombo->itemData(idx).toInt()));
        }
    });
    connect(m_folderFlat, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setFolderIcons(FolderIconSet::Flat);
    });
    connect(m_folderClassic, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setFolderIcons(FolderIconSet::Classic);
    });
    connect(m_folderHeritage, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setFolderIcons(FolderIconSet::Heritage);
    });
    connect(m_colOverflowScroll, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setColumnOverflow(ColumnOverflowMode::Scroll);
    });
    connect(m_colOverflowFit, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setColumnOverflow(ColumnOverflowMode::FitThenScroll);
    });
    connect(m_scrollStyleCombo, &QComboBox::currentIndexChanged, this, [this](int idx) {
        if (!m_updatingControls && idx >= 0) {
            ThemeManager::instance().setScrollStyle(static_cast<ScrollBarStyle>(m_scrollStyleCombo->itemData(idx).toInt()));
        }
    });
    connect(m_scrollArrowsCombo, &QComboBox::currentIndexChanged, this, [this](int idx) {
        if (!m_updatingControls && idx >= 0) {
            ThemeManager::instance().setScrollArrows(static_cast<ScrollArrowPlacement>(m_scrollArrowsCombo->itemData(idx).toInt()));
        }
    });
    connect(m_unreadPills, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setUnreadCountStyle(UnreadCountStyle::Pills);
    });
    connect(m_unreadPlain, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setUnreadCountStyle(UnreadCountStyle::Plain);
    });
    connect(m_textSizeCombo, &QComboBox::currentIndexChanged, this, [this](int idx) {
        if (!m_updatingControls && idx >= 0) {
            ThemeManager::instance().setTextSize(static_cast<TextSizeChoice>(m_textSizeCombo->itemData(idx).toInt()));
        }
    });
    connect(m_headerLabelSizeCombo, &QComboBox::currentIndexChanged, this, [this](int idx) {
        if (!m_updatingControls && idx >= 0) {
            ThemeManager::instance().setHeaderLabelSize(static_cast<HeaderLabelSize>(m_headerLabelSizeCombo->itemData(idx).toInt()));
        }
    });
    connect(m_headerLabelWeightCombo, &QComboBox::currentIndexChanged, this, [this](int idx) {
        if (!m_updatingControls && idx >= 0) {
            ThemeManager::instance().setHeaderLabelWeight(static_cast<HeaderLabelWeight>(m_headerLabelWeightCombo->itemData(idx).toInt()));
        }
    });
    connect(m_toolbarTrackSidebar, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setToolbarLayout(ToolbarLayout::TrackSidebar);
    });
    connect(m_toolbarOneRun, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setToolbarLayout(ToolbarLayout::OneRun);
    });
    connect(m_paneCombo, &QComboBox::currentIndexChanged, this, [this](int idx) {
        if (!m_updatingControls && idx >= 0) {
            ThemeManager::instance().setReadingPane(static_cast<ReadingPane>(m_paneCombo->itemData(idx).toInt()));
        }
    });
    connect(m_sidebarByAccount, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setSidebarContent(SidebarContent::ByAccount);
    });
    connect(m_sidebarWithSmart, &QRadioButton::toggled, this, [this](bool on) {
        if (!m_updatingControls && on) ThemeManager::instance().setSidebarContent(SidebarContent::WithSmartMailboxes);
    });
    connect(m_showDockBadgeCheck, &QCheckBox::toggled, this, [this](bool on) {
        if (!m_updatingControls) ThemeManager::instance().setShowDockUnreadBadge(on);
    });
    connect(m_showFavoritesCheck, &QCheckBox::toggled, this, [this](bool on) {
        if (!m_updatingControls) ThemeManager::instance().setShowFavorites(on);
    });
    connect(m_sidebarTextSizeSpin, &QSpinBox::valueChanged, this, [this](int val) {
        if (!m_updatingControls) ThemeManager::instance().setSidebarTextSize(val);
    });
    connect(m_sidebarIconSizeSpin, &QSpinBox::valueChanged, this, [this](int val) {
        if (!m_updatingControls) ThemeManager::instance().setSidebarIconSize(val);
    });
    connect(m_messageZoomCombo, &QComboBox::currentIndexChanged, this, [this](int idx) {
        if (!m_updatingControls && idx >= 0) {
            const int zoom = m_messageZoomCombo->itemData(idx).toInt();
            QSettings qs;
            qs.setValue(QLatin1String(kMessageZoomSettingsKey), zoom);
            emit messageZoomChanged(zoom == 0 ? automaticZoomPercent(this) : zoom);
        }
    });
    connect(m_composeZoomCombo, &QComboBox::currentIndexChanged, this, [this](int idx) {
        if (!m_updatingControls && idx >= 0) {
            const int zoom = m_composeZoomCombo->itemData(idx).toInt();
            QSettings qs;
            qs.setValue(QLatin1String(kComposeZoomSettingsKey), zoom);
            ThemeManager::instance().setComposeZoomPercent(zoom);
            emit composeZoomChanged(zoom == 0 ? automaticComposeZoomPercent(this) : zoom);
        }
    });

    return scroll;
}

// ============================================================================
// Tab 2: Composing
// ============================================================================

QWidget *PreferencesDialog::buildComposingTab() {
    auto *scroll = new QScrollArea(this);
    scroll->setWidgetResizable(true);
    scroll->setFrameShape(QFrame::NoFrame);
    auto *sb = new PosthutchScrollBar(Qt::Vertical, scroll);
    sb->setPaneActive(true);
    scroll->setVerticalScrollBar(sb);

    auto *page = new QWidget(scroll);
    auto *layout = new QVBoxLayout(page);
    layout->setContentsMargins(24, 20, 24, 20);
    layout->setSpacing(16);

    QSettings qs;

    auto *sigGroup = new QGroupBox(tr("Signature"), page);
    auto *sigLayout = new QVBoxLayout(sigGroup);
    sigLayout->setSpacing(10);

    m_composeNoAccountsLabel = makeCaption(tr("Add an account to set a signature."), sigGroup);
    sigLayout->addWidget(m_composeNoAccountsLabel);

    m_composeSigArea = new QWidget(sigGroup);
    auto *sigAreaLayout = new QVBoxLayout(m_composeSigArea);
    sigAreaLayout->setContentsMargins(0, 0, 0, 0);
    sigAreaLayout->setSpacing(8);

    auto *acctForm = new QFormLayout();
    configureFormLayout(acctForm);
    m_composeAccountCombo = new QComboBox(m_composeSigArea);
    acctForm->addRow(tr("Account:"), m_composeAccountCombo);
    sigAreaLayout->addLayout(acctForm);

    m_signatureEdit = new QPlainTextEdit(m_composeSigArea);
    m_signatureEdit->setPlaceholderText(tr("Your Name"));
    QFont mono(QStringLiteral("Menlo"));
    mono.setStyleHint(QFont::Monospace);
    m_signatureEdit->setFont(mono);
    m_signatureEdit->setFixedHeight(110);
    sigAreaLayout->addWidget(m_signatureEdit);

    m_prependSigSepCheck = new QCheckBox(tr("Add \"--\" separator before signature"), m_composeSigArea);
    m_prependSigSepCheck->setChecked(qs.value(QLatin1String(kPrependSigSepKey), false).toBool());
    sigAreaLayout->addWidget(m_prependSigSepCheck);

    auto *sigFooter = new QHBoxLayout();
    m_signatureBytesLabel = makeCaption(QString(), m_composeSigArea);
    m_signatureStatusLabel = makeCaption(QString(), m_composeSigArea);
    m_saveSignatureBtn = new QPushButton(tr("Save Signature"), m_composeSigArea);
    sigFooter->addWidget(m_signatureBytesLabel);
    sigFooter->addStretch();
    sigFooter->addWidget(m_signatureStatusLabel);
    sigFooter->addWidget(m_saveSignatureBtn);
    sigAreaLayout->addLayout(sigFooter);

    sigAreaLayout->addWidget(makeCaption(tr("The signature is added to new messages, replies and forwards of this account."), m_composeSigArea));
    sigLayout->addWidget(m_composeSigArea);
    layout->addWidget(sigGroup);

    auto *sendGroup = new QGroupBox(tr("Sending & Spelling"), page);
    auto *sendLayout = new QVBoxLayout(sendGroup);
    sendLayout->setSpacing(8);

    const int initialDelay = qBound(0, qs.value(QLatin1String(kUndoDelayKey), 5).toInt(), kMaxUndoDelaySecs);
    auto *sliderRow = new QHBoxLayout();
    sliderRow->addWidget(new QLabel(tr("Undo send"), sendGroup));
    sliderRow->addWidget(makeCaption(tr("0"), sendGroup));
    m_undoDelaySlider = new QSlider(Qt::Horizontal, sendGroup);
    m_undoDelaySlider->setRange(0, kMaxUndoDelaySecs);
    m_undoDelaySlider->setSingleStep(1);
    m_undoDelaySlider->setPageStep(5);
    m_undoDelaySlider->setValue(initialDelay);
    sliderRow->addWidget(m_undoDelaySlider, 1);
    sliderRow->addWidget(makeCaption(tr("%1 s").arg(kMaxUndoDelaySecs), sendGroup));
    sendLayout->addLayout(sliderRow);

    m_undoDelayDesc = makeCaption(QString(), sendGroup);
    sendLayout->addWidget(m_undoDelayDesc);

    m_spellCheckCheck = new QCheckBox(tr("Check spelling while typing"), sendGroup);
    m_spellCheckCheck->setChecked(qs.value(QLatin1String(kSpellCheckEnabledKey), true).toBool());
    sendLayout->addWidget(m_spellCheckCheck);
    layout->addWidget(sendGroup);

    auto *fontGroup = new QGroupBox(tr("Default Font"), page);
    auto *fontLayout = new QVBoxLayout(fontGroup);
    fontLayout->setSpacing(6);
    auto *fontRow = new QHBoxLayout();
    fontRow->setSpacing(10);
    m_composeFontLabel = new QLabel(fontGroup);
    auto *chooseFontBtn = new QPushButton(tr("Choose Font\u2026"), fontGroup);
    auto *resetFontBtn = new QPushButton(tr("Reset"), fontGroup);
    fontRow->addWidget(m_composeFontLabel, 1);
    fontRow->addWidget(chooseFontBtn);
    fontRow->addWidget(resetFontBtn);
    fontLayout->addLayout(fontRow);
    fontLayout->addWidget(makeCaption(tr("Font and size used for new messages, replies and forwards."), fontGroup));
    layout->addWidget(fontGroup);

    connect(chooseFontBtn, &QPushButton::clicked, this, [this]() {
        QSettings s;
        const QString savedFamily = s.value(QLatin1String(kDefaultFontFamilyKey)).toString().trimmed();
        const int savedSize = s.value(QLatin1String(kDefaultFontSizeKey), 13).toInt();
        const bool savedBold = s.value(QLatin1String(kDefaultFontBoldKey), false).toBool();
        const bool savedItalic = s.value(QLatin1String(kDefaultFontItalicKey), false).toBool();
        QFont initial = font();
        if (!savedFamily.isEmpty()) {
            initial.setFamily(savedFamily);
        }
        initial.setPointSize(savedSize > 0 ? savedSize : 13);
        initial.setBold(savedBold);
        initial.setItalic(savedItalic);

        QPointer<PreferencesDialog> self(this);
        showMacFontPanel(initial, [self](const QFont &chosen) {
            QSettings qs;
            qs.setValue(QLatin1String(kDefaultFontFamilyKey), chosen.family());
            const int pt = chosen.pointSizeF() > 0.0
                               ? qRound(chosen.pointSizeF())
                               : (chosen.pointSize() > 0 ? chosen.pointSize() : 13);
            qs.setValue(QLatin1String(kDefaultFontSizeKey), qBound(8, pt, 72));
            qs.setValue(QLatin1String(kDefaultFontBoldKey), chosen.bold());
            qs.setValue(QLatin1String(kDefaultFontItalicKey), chosen.italic());
            qs.sync();
            if (self) {
                self->updateComposeFontLabel();
            }
        });
    });
    connect(resetFontBtn, &QPushButton::clicked, this, [this]() {
        QSettings s;
        s.remove(QLatin1String(kDefaultFontFamilyKey));
        s.setValue(QLatin1String(kDefaultFontSizeKey), 13);
        s.remove(QLatin1String(kDefaultFontBoldKey));
        s.remove(QLatin1String(kDefaultFontItalicKey));
        s.sync();
        updateComposeFontLabel();
    });
    updateComposeFontLabel();

    // Compose format default + Plain Text Only strict viewing security toggle
    auto *formatSecurityGroup = new QGroupBox(tr("Compose Format & Reading Security"), page);
    auto *fsLayout = new QVBoxLayout(formatSecurityGroup);
    fsLayout->setSpacing(8);

    auto *fmtRow = new QHBoxLayout();
    fmtRow->setSpacing(8);
    fmtRow->addWidget(new QLabel(tr("Default compose format:"), formatSecurityGroup));
    auto *defaultFmtCombo = new QComboBox(formatSecurityGroup);
    defaultFmtCombo->addItem(tr("Rich Text (default)"), QStringLiteral("rich"));
    defaultFmtCombo->addItem(tr("Plain Text"), QStringLiteral("plain"));
    defaultFmtCombo->addItem(tr("HTML"), QStringLiteral("html"));
    const QString savedFmt = qs.value(QStringLiteral("compose/defaultFormat"), QStringLiteral("rich")).toString();
    const int fmtIdx = defaultFmtCombo->findData(savedFmt);
    defaultFmtCombo->setCurrentIndex(fmtIdx >= 0 ? fmtIdx : 0);
    connect(defaultFmtCombo, &QComboBox::currentIndexChanged, this, [defaultFmtCombo](int idx) {
        QSettings s;
        s.setValue(QStringLiteral("compose/defaultFormat"), defaultFmtCombo->itemData(idx).toString());
    });
    fmtRow->addWidget(defaultFmtCombo);
    fmtRow->addStretch(1);
    fsLayout->addLayout(fmtRow);

    auto *plainOnlyCheck = new QCheckBox(
        tr("Plain Text Only viewing mode (strict security — bypasses HTML rendering for received messages)"),
        formatSecurityGroup);
    plainOnlyCheck->setChecked(qs.value(QStringLiteral("security/plainTextOnly"), false).toBool());
    connect(plainOnlyCheck, &QCheckBox::toggled, this, [](bool checked) {
        QSettings s;
        s.setValue(QStringLiteral("security/plainTextOnly"), checked);
    });
    fsLayout->addWidget(plainOnlyCheck);
    layout->addWidget(formatSecurityGroup);

    auto *contactsGroup = new QGroupBox(tr("Address Book"), page);
    auto *contactsLayout = new QVBoxLayout(contactsGroup);
    contactsLayout->setSpacing(8);

    m_useMacContactsCheck = new QCheckBox(tr("Use macOS Address Book for recipient autocomplete and picker"), contactsGroup);
    m_useMacContactsCheck->setChecked(qs.value(QLatin1String(kUseMacContactsKey), true).toBool());
    contactsLayout->addWidget(m_useMacContactsCheck);

    auto *contactsStatusRow = new QHBoxLayout();
    contactsStatusRow->setSpacing(10);
    m_checkContactsBtn = new QPushButton(tr("Check Access"), contactsGroup);
    m_contactsStatusLabel = makeCaption(macContactsAccessStatus(), contactsGroup);
    contactsStatusRow->addWidget(m_checkContactsBtn);
    contactsStatusRow->addWidget(m_contactsStatusLabel, 1);
    contactsLayout->addLayout(contactsStatusRow);
    layout->addWidget(contactsGroup);

    auto *attachGroup = new QGroupBox(tr("Attachments"), page);
    auto *attachLayout = new QVBoxLayout(attachGroup);
    attachLayout->setSpacing(6);
    auto *attachRow = new QHBoxLayout();
    attachRow->setSpacing(8);
    m_attachmentsDirEdit = new QLineEdit(attachGroup);
    m_attachmentsDirEdit->setPlaceholderText(QStandardPaths::writableLocation(QStandardPaths::DownloadLocation));
    auto refreshAttachEdit = [this]() {
        QSettings s;
        QString dir = s.value(QStringLiteral("general/attachmentsDir")).toString().trimmed();
        if (dir.isEmpty()) {
            dir = QStandardPaths::writableLocation(QStandardPaths::DownloadLocation);
        }
        m_attachmentsDirEdit->setText(dir);
    };
    auto *chooseAttachDirBtn = new QPushButton(tr("Choose Folder\u2026"), attachGroup);
    auto *resetAttachDirBtn = new QPushButton(tr("Reset"), attachGroup);
    attachRow->addWidget(m_attachmentsDirEdit, 1);
    attachRow->addWidget(chooseAttachDirBtn);
    attachRow->addWidget(resetAttachDirBtn);
    attachLayout->addLayout(attachRow);
    attachLayout->addWidget(makeCaption(tr("Default folder proposed when saving message attachments (defaults to ~/Downloads)."), attachGroup));
    layout->addWidget(attachGroup);

    connect(m_attachmentsDirEdit, &QLineEdit::editingFinished, this, [this]() {
        QSettings s;
        const QString entered = m_attachmentsDirEdit->text().trimmed();
        const QString downloads = QStandardPaths::writableLocation(QStandardPaths::DownloadLocation);
        if (entered.isEmpty() || entered == downloads) {
            s.remove(QStringLiteral("general/attachmentsDir"));
            m_attachmentsDirEdit->setText(downloads);
        } else {
            s.setValue(QStringLiteral("general/attachmentsDir"), entered);
        }
    });
    connect(chooseAttachDirBtn, &QPushButton::clicked, this, [this, refreshAttachEdit]() {
        QSettings s;
        QString startDir = s.value(QStringLiteral("general/attachmentsDir")).toString().trimmed();
        if (startDir.isEmpty() || !QDir(startDir).exists()) {
            startDir = QStandardPaths::writableLocation(QStandardPaths::DownloadLocation);
        }
        const QString chosen = QFileDialog::getExistingDirectory(this, tr("Choose Default Attachments Folder"), startDir);
        if (!chosen.isEmpty()) {
            s.setValue(QStringLiteral("general/attachmentsDir"), chosen);
            refreshAttachEdit();
        }
    });
    connect(resetAttachDirBtn, &QPushButton::clicked, this, [refreshAttachEdit]() {
        QSettings s;
        s.remove(QStringLiteral("general/attachmentsDir"));
        refreshAttachEdit();
    });
    refreshAttachEdit();

    layout->addStretch();

    connect(m_composeAccountCombo, &QComboBox::currentIndexChanged, this, [this]() {
        loadSignatureForSelectedAccount();
    });
    connect(m_signatureEdit, &QPlainTextEdit::textChanged, this, [this]() {
        m_signatureStatusLabel->clear();
        updateSignatureByteCount();
    });
    connect(m_prependSigSepCheck, &QCheckBox::toggled, this, [](bool on) {
        QSettings s;
        s.setValue(QLatin1String(kPrependSigSepKey), on);
    });
    connect(m_saveSignatureBtn, &QPushButton::clicked, this, &PreferencesDialog::saveSignatureForSelectedAccount);
    connect(m_undoDelaySlider, &QSlider::valueChanged, this, [this](int val) {
        QSettings s;
        s.setValue(QLatin1String(kUndoDelayKey), val);
        updateUndoDelayLabel();
    });
    connect(m_spellCheckCheck, &QCheckBox::toggled, this, [](bool on) {
        QSettings s;
        s.setValue(QLatin1String(kSpellCheckEnabledKey), on);
    });
    connect(m_useMacContactsCheck, &QCheckBox::toggled, this, [](bool on) {
        QSettings s;
        s.setValue(QLatin1String(kUseMacContactsKey), on);
    });
    connect(m_checkContactsBtn, &QPushButton::clicked, this, [this]() {
        QString status;
        fetchMacContacts(true, &status);
        m_contactsStatusLabel->setText(status);
    });

    updateSignatureByteCount();
    updateUndoDelayLabel();
    installWheelGuard(page);
    scroll->setWidget(page);
    return scroll;
}

// ============================================================================
// Tab 3: Filters
// ============================================================================

QWidget *PreferencesDialog::buildFiltersTab() {
    auto *page = new QWidget(this);
    auto *layout = new QVBoxLayout(page);
    layout->setContentsMargins(20, 18, 20, 16);
    layout->setSpacing(10);

    auto *topRow = new QHBoxLayout();
    auto *filterAcctForm = new QFormLayout();
    configureFormLayout(filterAcctForm);
    m_filterAccountCombo = new QComboBox(page);
    filterAcctForm->addRow(tr("Account:"), m_filterAccountCombo);
    topRow->addLayout(filterAcctForm, 1);
    m_addFilterBtn = new QPushButton(tr("+ Add Rule"), page);
    topRow->addWidget(m_addFilterBtn);
    layout->addLayout(topRow);

    layout->addWidget(makeCaption(tr("Rules run on newly arrived mail only and never delete messages."), page));

    m_filtersEmptyLabel = new QLabel(tr("No filters. Add a rule to move, flag or mark incoming mail as read."), page);
    m_filtersEmptyLabel->setAlignment(Qt::AlignCenter);
    layout->addWidget(m_filtersEmptyLabel, 1);

    m_filtersScroll = new QScrollArea(page);
    m_filtersScroll->setWidgetResizable(true);
    m_filtersScroll->setFrameShape(QFrame::NoFrame);
    auto *sb = new PosthutchScrollBar(Qt::Vertical, m_filtersScroll);
    sb->setPaneActive(true);
    m_filtersScroll->setVerticalScrollBar(sb);

    m_filtersListWidget = new QWidget(m_filtersScroll);
    m_filtersListLayout = new QVBoxLayout(m_filtersListWidget);
    m_filtersListLayout->setContentsMargins(0, 2, 0, 2);
    m_filtersListLayout->setSpacing(8);
    m_filtersListLayout->addStretch();
    m_filtersScroll->setWidget(m_filtersListWidget);
    layout->addWidget(m_filtersScroll, 1);

    layout->addWidget(makeCaption(tr("Rules run in order. The first matching Move wins; flag and mark-as-read rules all apply."), page));

    m_filtersFeedback = makeCaption(QString(), page);
    layout->addWidget(m_filtersFeedback);

    auto *bottomRow = new QHBoxLayout();
    bottomRow->addStretch();
    m_revertFiltersBtn = new QPushButton(tr("Revert"), page);
    m_saveFiltersBtn = new QPushButton(tr("Save Filters"), page);
    bottomRow->addWidget(m_revertFiltersBtn);
    bottomRow->addWidget(m_saveFiltersBtn);
    layout->addLayout(bottomRow);

    connect(m_filterAccountCombo, &QComboBox::currentIndexChanged, this, [this]() {
        loadFiltersForSelectedAccount();
    });
    connect(m_addFilterBtn, &QPushButton::clicked, this, [this]() {
        if (m_filterDrafts.size() >= kMaxFilterRules) return;
        m_filterDrafts.push_back(FilterDraft{});
        m_filtersFeedback->clear();
        rebuildFilterRows();
    });
    connect(m_revertFiltersBtn, &QPushButton::clicked, this, [this]() {
        m_filterDrafts = m_savedFilterDrafts;
        m_filtersFeedback->clear();
        rebuildFilterRows();
    });
    connect(m_saveFiltersBtn, &QPushButton::clicked, this, &PreferencesDialog::saveFiltersForSelectedAccount);

    rebuildFilterRows();
    return page;
}

// ============================================================================
// Tab 4: Notifications
// ============================================================================

QWidget *PreferencesDialog::buildNotificationsTab() {
    auto *page = new QWidget(this);
    auto *layout = new QVBoxLayout(page);
    layout->setContentsMargins(24, 20, 24, 20);
    layout->setSpacing(14);

    auto *group = new QGroupBox(tr("New Mail"), page);
    auto *gl = new QVBoxLayout(group);
    gl->setSpacing(10);

    m_notifEnabledCheck = new QCheckBox(tr("Show notifications for new mail"), group);
    m_notifDetailsCheck = new QCheckBox(tr("Show sender and subject"), group);
    gl->addWidget(m_notifEnabledCheck);
    gl->addWidget(m_notifDetailsCheck);
    gl->addWidget(makeCaption(tr("When off, a notification only says how many new messages arrived. Notifications can appear on a locked screen, so turn this off if others can see your computer."), group));
    gl->addWidget(makeCaption(tr("Posthutch+ never notifies about the mailbox you are looking at. The Dock badge shows unread mail in your Inboxes."), group));
    layout->addWidget(group);
    layout->addStretch();

    connect(m_notifEnabledCheck, &QCheckBox::toggled, this, [this](bool on) {
        if (!m_updatingControls) {
            ThemeManager::instance().setNotificationsEnabled(on);
        }
        m_notifDetailsCheck->setEnabled(on);
    });
    connect(m_notifDetailsCheck, &QCheckBox::toggled, this, [this](bool on) {
        if (!m_updatingControls) {
            ThemeManager::instance().setNotificationsShowDetails(on);
        }
    });

    return page;
}

// ============================================================================
// Tab 5: Keys
// ============================================================================

QWidget *PreferencesDialog::buildKeysTab() {
    auto *page = new QWidget(this);
    auto *layout = new QVBoxLayout(page);
    layout->setContentsMargins(24, 20, 24, 20);
    layout->setSpacing(14);

    auto *group = new QGroupBox(tr("Message List Keys"), page);
    auto *gl = new QVBoxLayout(group);
    gl->setSpacing(10);

    m_pinePuristCheck = new QCheckBox(tr("Mark-then-expunge mode"), group);
    gl->addWidget(m_pinePuristCheck);
    gl->addWidget(makeCaption(tr("Off (default): d moves messages to Trash and x does nothing special. On: d only marks messages as deleted and x permanently removes them. Removing messages is always confirmed."), group));
    gl->addWidget(makeCaption(tr("Press ? in the message list to see every key. Keys can be changed in keymap.toml."), group));
    layout->addWidget(group);

    m_keysErrorLabel = makeCaption(QString(), page);
    layout->addWidget(m_keysErrorLabel);
    layout->addStretch();

    connect(m_pinePuristCheck, &QCheckBox::toggled, this, [this](bool on) {
        if (m_updatingControls) return;
        m_keysErrorLabel->clear();
        QSettings qs;
        qs.setValue(QLatin1String(kPinePuristKey), on);
        if (m_core && m_core->isOpen()) {
            QString err;
            QJsonObject params;
            params.insert(QStringLiteral("on"), on);
            m_core->call(QStringLiteral("set_pine_purist_mode"), params, &err);
            if (!err.isEmpty()) {
                m_keysErrorLabel->setText(tr("Core error: %1").arg(err));
            }
        }
    });

    return page;
}

// ============================================================================
// Theme & Live Sync
// ============================================================================

void PreferencesDialog::syncControlsFromSettings() {
    m_updatingControls = true;
    const auto &s = ThemeManager::instance().settings();

    m_themeClassic->setChecked(s.theme == ThemeChoice::ClassicApp);
    m_themeModern->setChecked(s.theme == ThemeChoice::ModernFlat);
    m_themeUltra->setChecked(s.theme == ThemeChoice::UltraModern);

    if (m_classicSchemeCombo) {
        if (const int idx = m_classicSchemeCombo->findData(static_cast<int>(s.classicColorScheme)); idx >= 0) {
            m_classicSchemeCombo->setCurrentIndex(idx);
        }
    }

    m_drawerLeft->setChecked(s.drawerSide == DrawerSide::Left);
    m_drawerRight->setChecked(s.drawerSide == DrawerSide::Right);

    if (const int idx = m_modeCombo->findData(static_cast<int>(s.mode)); idx >= 0) {
        m_modeCombo->setCurrentIndex(idx);
    }

    for (const auto &row : m_iconRows) {
        if (row.radio) row.radio->setChecked(row.style == s.iconStyle);
    }

    m_folderFlat->setChecked(s.folderIcons == FolderIconSet::Flat);
    m_folderClassic->setChecked(s.folderIcons == FolderIconSet::Classic);
    m_folderHeritage->setChecked(s.folderIcons == FolderIconSet::Heritage);

    if (m_colOverflowScroll && m_colOverflowFit) {
        m_colOverflowScroll->setChecked(s.columnOverflow == ColumnOverflowMode::Scroll);
        m_colOverflowFit->setChecked(s.columnOverflow == ColumnOverflowMode::FitThenScroll);
    }

    if (const int idx = m_scrollStyleCombo->findData(static_cast<int>(s.scrollStyle)); idx >= 0) {
        m_scrollStyleCombo->setCurrentIndex(idx);
    }
    if (const int idx = m_scrollArrowsCombo->findData(static_cast<int>(s.scrollArrows)); idx >= 0) {
        m_scrollArrowsCombo->setCurrentIndex(idx);
    }
    for (const auto &sw : m_scrollSwatches) {
        sw.button->setChecked(sw.weight == s.scrollWeight);
    }

    m_unreadPills->setChecked(s.unreadCountStyle == UnreadCountStyle::Pills);
    m_unreadPlain->setChecked(s.unreadCountStyle == UnreadCountStyle::Plain);

    if (const int idx = m_textSizeCombo->findData(static_cast<int>(s.textSize)); idx >= 0) {
        m_textSizeCombo->setCurrentIndex(idx);
    }
    if (const int idx = m_headerLabelSizeCombo->findData(static_cast<int>(s.headerLabelSize)); idx >= 0) {
        m_headerLabelSizeCombo->setCurrentIndex(idx);
    }
    if (const int idx = m_headerLabelWeightCombo->findData(static_cast<int>(s.headerLabelWeight)); idx >= 0) {
        m_headerLabelWeightCombo->setCurrentIndex(idx);
    }

    m_toolbarTrackSidebar->setChecked(s.toolbarLayout == ToolbarLayout::TrackSidebar);
    m_toolbarOneRun->setChecked(s.toolbarLayout == ToolbarLayout::OneRun);

    if (const int idx = m_paneCombo->findData(static_cast<int>(s.readingPane)); idx >= 0) {
        m_paneCombo->setCurrentIndex(idx);
    }
    m_sidebarByAccount->setChecked(s.sidebarContent == SidebarContent::ByAccount);
    m_sidebarWithSmart->setChecked(s.sidebarContent == SidebarContent::WithSmartMailboxes);
    if (m_showDockBadgeCheck) {
        m_showDockBadgeCheck->setChecked(s.showDockUnreadBadge);
    }
    if (m_showFavoritesCheck) {
        m_showFavoritesCheck->setChecked(s.showFavorites);
    }
    if (m_sidebarTextSizeSpin) {
        m_sidebarTextSizeSpin->setValue(s.sidebarTextSize);
    }
    if (m_sidebarIconSizeSpin) {
        m_sidebarIconSizeSpin->setValue(s.sidebarIconSize);
    }

    QSettings qs;
    const int msgZoom = qs.value(QLatin1String(kMessageZoomSettingsKey), 0).toInt();
    if (const int idx = m_messageZoomCombo->findData(msgZoom); idx >= 0) {
        m_messageZoomCombo->setCurrentIndex(idx);
    }
    if (const int idx = m_composeZoomCombo->findData(s.composeZoomPercent); idx >= 0) {
        m_composeZoomCombo->setCurrentIndex(idx);
    }

    m_notifEnabledCheck->setChecked(s.notificationsEnabled);
    m_notifDetailsCheck->setChecked(s.notificationsShowDetails);
    m_notifDetailsCheck->setEnabled(s.notificationsEnabled);

    updateConditionalControls();
    m_updatingControls = false;
}

void PreferencesDialog::updateConditionalControls() {
    const auto &s = ThemeManager::instance().settings();
    const bool isClassic = (s.theme == ThemeChoice::ClassicApp);
    const bool isModern = (s.theme == ThemeChoice::ModernFlat);
    const bool isUltra = (s.theme == ThemeChoice::UltraModern);

    if (m_classicSchemeCombo) m_classicSchemeCombo->setEnabled(isClassic);
    if (m_classicSchemeCaption) m_classicSchemeCaption->setVisible(!isClassic);

    m_drawerLeft->setEnabled(isClassic);
    m_drawerRight->setEnabled(isClassic);
    m_drawerCaption->setVisible(!isClassic);

    if (m_iconGroup) m_iconGroup->setEnabled(!isUltra);
    if (m_iconCaption) m_iconCaption->setVisible(isUltra);

    m_folderFlat->setEnabled(!isUltra);
    m_folderClassic->setEnabled(!isUltra);
    m_folderHeritage->setEnabled(!isUltra);
    if (isUltra) {
        m_folderCaption->setText(tr("Ultra Modern uses thin line folder icons."));
        m_folderCaption->setVisible(true);
    } else {
        m_folderCaption->setText(tr("Remembered for each theme. Defaults: Heritage in Classic App, Flat in Modern Flat. Right-click any custom folder to set its colour."));
        m_folderCaption->setVisible(true);
    }

    m_scrollStyleCombo->setEnabled(!isUltra);
    m_scrollArrowsCombo->setEnabled(!isUltra);
    m_scrollSwatchRow->setVisible(!isUltra && s.scrollStyle == ScrollBarStyle::Flat);
    if (isUltra) {
        m_scrollCaption->setText(tr("Ultra Modern keeps the system scroll bars."));
    } else if (s.scrollStyle == ScrollBarStyle::Flat) {
        m_scrollCaption->setText(tr("Flat bars use the weight above for the knob and arrow buttons."));
    } else {
        m_scrollCaption->setText(tr("The knob and arrow buttons share the same colour."));
    }

    m_headerLabelSizeCombo->setEnabled(!isUltra);
    m_headerLabelWeightCombo->setEnabled(!isUltra);
    m_headerLabelCaption->setText(isUltra
        ? tr("Header labels apply to Modern Flat and Classic App.")
        : tr("From, To, Date and other labels above a message."));

    m_toolbarTrackSidebar->setEnabled(isModern);
    m_toolbarOneRun->setEnabled(isModern);
}

void PreferencesDialog::refreshTabBarStyle() {
    if (!m_tabBar) return;
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);
    const qreal dpr = devicePixelRatioF();

    m_tabBar->setStyleSheet(
        QStringLiteral("#prefsToolbarBar { background: qlineargradient(x1:0,y1:0,x2:0,y2:1, stop:0 %1, stop:0.5 %2, stop:1 %3);"
                       "border-bottom: 1px solid %4; }")
            .arg(qssColor(c.chromeTop))
            .arg(qssColor(c.chromeMid))
            .arg(qssColor(c.chromeBot))
            .arg(qssColor(c.hairline)));

    const int radius = (s.theme == ThemeChoice::ClassicApp) ? 0 : 7;
    for (int i = 0; i < m_tabButtons.size(); ++i) {
        QToolButton *btn = m_tabButtons[i];
        btn->setIcon(QIcon(drawTabIcon(i, dark, dpr)));
        const bool active = btn->isChecked();
        if (active) {
            btn->setStyleSheet(
                QStringLiteral("QToolButton { background: %1; border: 1px solid %2; border-radius: %3px;"
                               "color: %4; padding: 4px 2px; font-size: 10.5px; font-weight: 600; }")
                    .arg(qssColor(c.accentSoft))
                    .arg(qssColor(c.accent))
                    .arg(radius)
                    .arg(qssColor(c.text)));
        } else {
            btn->setStyleSheet(
                QStringLiteral("QToolButton { background: transparent; border: 1px solid transparent;"
                               "border-radius: %1px; color: %2; padding: 4px 2px; font-size: 10.5px; }"
                               "QToolButton:hover { background: %3; }")
                    .arg(radius)
                    .arg(qssColor(c.dim))
                    .arg(qssColor(c.headerWell)));
        }
    }
}

void PreferencesDialog::refreshIconPreviews() {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);
    const ThemeChoice previewTheme = (s.theme == ThemeChoice::UltraModern)
                                       ? ThemeChoice::ModernFlat
                                       : s.theme;
    const auto &ids = previewIconIds();
    const qreal dpr = devicePixelRatioF();

    for (const auto &row : m_iconRows) {
        const bool selected = (row.style == s.iconStyle);
        if (row.card) {
            row.card->setStyleSheet(
                QStringLiteral("QFrame { background: %1; border: 1px solid %2; border-radius: %3px; }")
                    .arg(qssColor(selected ? c.accentSoft : c.headerWell))
                    .arg(qssColor(selected ? c.accent : c.border))
                    .arg(s.theme == ThemeChoice::ClassicApp ? 0 : 6));
        }
        if (row.strip) {
            row.strip->setStyleSheet(
                QStringLiteral("background: qlineargradient(x1:0,y1:0,x2:0,y2:1, stop:0 %1, stop:0.4 %2, stop:1 %3);"
                               "border: 1px solid %4; border-radius: %5px;")
                    .arg(qssColor(c.chromeTop))
                    .arg(qssColor(c.chromeMid))
                    .arg(qssColor(c.chromeBot))
                    .arg(qssColor(c.hairline))
                    .arg(s.theme == ThemeChoice::ClassicApp ? 0 : 4));
        }
        for (int i = 0; i < row.iconLabels.size() && i < ids.size(); ++i) {
            row.iconLabels[i]->setPixmap(
                IconSet::toolbarPixmap(ids[i], previewTheme, row.style, dark, 20, dpr));
        }
    }
}

void PreferencesDialog::refreshUnreadPreview() {
    if (!m_unreadPreviewBox || !m_unreadPreviewBadge) return;
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);

    m_unreadPreviewBox->setStyleSheet(
        QStringLiteral("background: %1; border: 1px solid %2; border-radius: 4px;")
            .arg(qssColor(c.sidebarBg))
            .arg(qssColor(c.border)));

    if (s.unreadCountStyle == UnreadCountStyle::Pills) {
        m_unreadPreviewBadge->setStyleSheet(
            QStringLiteral("background: %1; color: %2; border-radius: 8px; padding: 0px 6px;"
                           "font-size: 10px; font-weight: bold; border: none;")
                .arg(qssColor(c.pillBg))
                .arg(qssColor(c.pillFg)));
    } else {
        m_unreadPreviewBadge->setStyleSheet(
            QStringLiteral("background: transparent; color: %1; font-size: 11px; font-weight: bold; border: none;")
                .arg(qssColor(c.text)));
    }
}

void PreferencesDialog::refreshScrollSwatches() {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);
    const qreal dpr = devicePixelRatioF();

    for (const auto &sw : m_scrollSwatches) {
        sw.button->setIcon(QIcon(drawScrollSwatchPixmap(sw.weight, dark, dpr)));
        const bool selected = (sw.weight == s.scrollWeight);
        sw.button->setStyleSheet(
            QStringLiteral("QToolButton { background: %1; border: %2px solid %3; border-radius: 7px;"
                           "padding: 5px; color: %4; font-size: 11px; }")
                .arg(qssColor(c.contentBg))
                .arg(selected ? 2 : 1)
                .arg(qssColor(selected ? c.accent : c.border))
                .arg(qssColor(selected ? c.text : c.dim)));
    }
}

void PreferencesDialog::applyTheme() {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);

    setPalette(buildQPalette(s, dark));
    refreshTabBarStyle();
    refreshIconPreviews();
    refreshUnreadPreview();
    refreshScrollSwatches();
    updateConditionalControls();

    const QList<QComboBox *> combos = findChildren<QComboBox *>();
    for (QComboBox *cb : combos) {
        cb->setSizeAdjustPolicy(QComboBox::AdjustToContents);
    }
    installWheelGuard(this);

    const QList<QLabel *> labels = findChildren<QLabel *>();
    for (QLabel *lbl : labels) {
        if (lbl->property("posthutchCaption").toBool()) {
            lbl->setStyleSheet(QStringLiteral("color: %1;").arg(qssColor(c.dim)));
        }
    }
    if (m_accountsStatus) {
        m_accountsStatus->setStyleSheet(QStringLiteral("color: %1;").arg(qssColor(c.dim)));
    }
    if (m_bottomLine) {
        m_bottomLine->setStyleSheet(QStringLiteral("background: %1; border: none;").arg(qssColor(c.hairline)));
    }
    const int btnRadius = (s.theme == ThemeChoice::ClassicApp) ? 0 : 5;
    if (m_addAccountBtn) {
        m_addAccountBtn->setStyleSheet(
            QStringLiteral("QPushButton { background: %1; color: %2; border: 1px solid %3; border-radius: %4px;"
                           "padding: 4px 10px; font-size: 12px; font-weight: 600; }"
                           "QPushButton:hover { border-color: %5; }")
                .arg(qssColor(c.accentSoft))
                .arg(qssColor(c.text))
                .arg(qssColor(c.accent))
                .arg(btnRadius)
                .arg(qssColor(c.accent)));
    }
    if (m_listRemoveAccountBtn) {
        m_listRemoveAccountBtn->setStyleSheet(
            QStringLiteral("QPushButton { background: %1; color: %2; border: 1px solid %3; border-radius: %4px;"
                           "padding: 4px 10px; font-size: 12px; font-weight: 600; }"
                           "QPushButton:hover:enabled { background: %5; }"
                           "QPushButton:disabled { color: %6; border-color: %7; background: transparent; }")
                .arg(qssColor(c.contentBg))
                .arg(qssColor(c.text))
                .arg(qssColor(c.border))
                .arg(btnRadius)
                .arg(qssColor(c.headerWell))
                .arg(qssColor(c.dim))
                .arg(qssColor(c.hairline)));
    }
}

// ============================================================================
// Accounts Logic
// ============================================================================

void PreferencesDialog::refreshAccounts() {
    m_accounts.clear();
    if (m_accountsList) m_accountsList->clear();

    if (!m_core || !m_core->isOpen()) {
        if (m_accountsStatus) m_accountsStatus->setText(tr("Core closed"));
        clearAccountEditor();
        populateAccountCombos();
        return;
    }

    QString err;
    const QJsonValue res = m_core->call(QStringLiteral("list_accounts"), QJsonObject{}, &err);
    if (!err.isEmpty()) {
        if (m_accountsStatus) m_accountsStatus->setText(tr("Error"));
        clearAccountEditor();
        populateAccountCombos();
        return;
    }

    const QJsonArray arr = res.isArray() ? res.toArray() : res.toObject().value(QStringLiteral("accounts")).toArray();
    for (const QJsonValue &v : arr) {
        const QJsonObject obj = v.toObject();
        AccountEntry entry;
        entry.id = obj.value(QStringLiteral("id")).toInteger();
        if (obj.contains(QStringLiteral("config")) && obj.value(QStringLiteral("config")).isObject()) {
            entry.config = obj.value(QStringLiteral("config")).toObject();
        } else {
            entry.config = obj;
        }
        m_accounts.push_back(entry);

        const QString proto = entry.kind().toUpper();
        auto *item = new QListWidgetItem(
            QStringLiteral("%1\n%2 · %3").arg(entry.label(), entry.email(), proto),
            m_accountsList);
        item->setData(Qt::UserRole, entry.id);
    }

    if (m_accountsStatus) {
        const int n = m_accounts.size();
        m_accountsStatus->setText(n == 1 ? tr("1 account") : tr("%1 accounts").arg(n));
    }

    if (!m_accounts.isEmpty() && m_accountsList) {
        m_accountsList->setCurrentRow(0);
    } else {
        clearAccountEditor();
    }
    populateAccountCombos();
}

void PreferencesDialog::clearAccountEditor() {
    m_editingAccountId = 0;
    if (m_syncCadenceCombo) {
        const int defaultIdx = m_syncCadenceCombo->findData(120);
        if (defaultIdx >= 0) m_syncCadenceCombo->setCurrentIndex(defaultIdx);
    }
    if (m_syncCustomMinutes) {
        m_syncCustomMinutes->setVisible(false);
        m_syncCustomMinutes->setEnabled(false);
        m_syncCustomMinutes->setValue(2);
    }
    if (m_imapPushCheck) m_imapPushCheck->setChecked(true);
    if (m_imapPushWrap) m_imapPushWrap->setVisible(true);
    if (m_acctLoadRemoteImages) {
        const bool wasUpdating = m_updatingControls;
        m_updatingControls = true;
        m_acctLoadRemoteImages->setChecked(false);
        m_acctLoadRemoteImages->setEnabled(false);
        m_updatingControls = wasUpdating;
    }
    auto resetSpecialCombo = [this](QComboBox *combo) {
        if (!combo) return;
        const bool wasUpdating = m_updatingControls;
        m_updatingControls = true;
        combo->clear();
        combo->addItem(tr("Automatic (detect by role)"), QVariant::fromValue<qint64>(0));
        combo->setCurrentIndex(0);
        combo->setEnabled(false);
        m_updatingControls = wasUpdating;
    };
    resetSpecialCombo(m_acctArchiveFolderCombo);
    resetSpecialCombo(m_acctSpamFolderCombo);
    resetSpecialCombo(m_acctTrashFolderCombo);
    if (m_editorStack) m_editorStack->setCurrentIndex(0);
    if (m_listRemoveAccountBtn) m_listRemoveAccountBtn->setEnabled(false);
}

void PreferencesDialog::loadAccountIntoEditor(int row) {
    if (row < 0 || row >= m_accounts.size()) {
        clearAccountEditor();
        return;
    }
    const AccountEntry &a = m_accounts[row];
    m_editingAccountId = a.id;
    if (m_editorStack) m_editorStack->setCurrentIndex(1);
    if (m_listRemoveAccountBtn) m_listRemoveAccountBtn->setEnabled(true);
    m_editorFeedback->clear();

    const bool isPop = (a.kind() == QLatin1String("pop3"));
    m_acctTypeValue->setText(isPop ? tr("POP3") : tr("IMAP"));
    m_acctEmail->setText(a.email());
    m_acctName->setText(a.config.value(QStringLiteral("account_name")).toString());
    m_acctDisplayName->setText(a.config.value(QStringLiteral("display_name")).toString());

    const QJsonObject inc = a.config.value(QStringLiteral("incoming")).toObject();
    m_inHost->setText(inc.value(QStringLiteral("host")).toString());
    m_inPort->setValue(inc.value(QStringLiteral("port")).toInt(isPop ? 995 : 993));
    if (const int idx = m_inSecurity->findData(inc.value(QStringLiteral("security")).toString(QStringLiteral("implicit_tls"))); idx >= 0) {
        m_inSecurity->setCurrentIndex(idx);
    }
    m_inUser->setText(inc.value(QStringLiteral("username")).toString());

    m_popRetentionRow->setVisible(isPop);
    const QJsonValue retVal = a.config.value(QStringLiteral("pop3_retention"));
    if (retVal.isObject() && retVal.toObject().contains(QStringLiteral("delete_after_days"))) {
        m_popRetentionMode->setCurrentIndex(m_popRetentionMode->findData(QStringLiteral("delete_after_days")));
        m_popRetentionDays->setValue(retVal.toObject().value(QStringLiteral("delete_after_days")).toObject().value(QStringLiteral("days")).toInt(14));
        m_popRetentionDays->setEnabled(true);
    } else if (retVal.toString() == QLatin1String("delete_immediately")) {
        m_popRetentionMode->setCurrentIndex(m_popRetentionMode->findData(QStringLiteral("delete_immediately")));
        m_popRetentionDays->setEnabled(false);
    } else {
        m_popRetentionMode->setCurrentIndex(m_popRetentionMode->findData(QStringLiteral("never")));
        m_popRetentionDays->setEnabled(false);
    }

    if (m_syncCadenceCombo && m_syncCustomMinutes) {
        const int secs = a.config.value(QStringLiteral("sync_interval_secs")).toInt(120);
        const int presetIdx = m_syncCadenceCombo->findData(secs);
        if (presetIdx >= 0 && secs >= 0) {
            m_syncCadenceCombo->setCurrentIndex(presetIdx);
            m_syncCustomMinutes->setVisible(false);
            m_syncCustomMinutes->setEnabled(false);
        } else {
            const int customIdx = m_syncCadenceCombo->findData(-1);
            m_syncCadenceCombo->setCurrentIndex(customIdx);
            m_syncCustomMinutes->setVisible(true);
            m_syncCustomMinutes->setEnabled(true);
            m_syncCustomMinutes->setValue(qBound(1, qRound(secs / 60.0), 1440));
        }
    }
    if (m_imapPushWrap) {
        m_imapPushWrap->setVisible(!isPop);
    }
    if (m_imapPushCheck) {
        m_imapPushCheck->setChecked(!isPop && a.config.value(QStringLiteral("imap_push")).toBool(true));
    }

    const QJsonValue smtpVal = a.config.value(QStringLiteral("smtp"));
    const bool hasSmtp = smtpVal.isObject();
    m_smtpEnabled->setChecked(hasSmtp);
    m_smtpFields->setEnabled(hasSmtp);
    if (hasSmtp) {
        const QJsonObject smtp = smtpVal.toObject();
        m_smtpHost->setText(smtp.value(QStringLiteral("host")).toString());
        m_smtpPort->setValue(smtp.value(QStringLiteral("port")).toInt(587));
        if (const int idx = m_smtpSecurity->findData(smtp.value(QStringLiteral("security")).toString(QStringLiteral("start_tls"))); idx >= 0) {
            m_smtpSecurity->setCurrentIndex(idx);
        }
        m_smtpUser->setText(smtp.value(QStringLiteral("username")).toString());
    } else {
        m_smtpHost->clear();
        m_smtpPort->setValue(587);
        m_smtpUser->clear();
    }
    m_newPassword->clear();

    if (m_acctLoadRemoteImages) {
        const bool wasUpdating = m_updatingControls;
        m_updatingControls = true;
        const bool allowRemote = QSettings().value(
            QStringLiteral("accounts/allowRemoteImages_%1").arg(a.id), false).toBool();
        m_acctLoadRemoteImages->setEnabled(true);
        m_acctLoadRemoteImages->setChecked(allowRemote);
        m_updatingControls = wasUpdating;
    }

    auto initSpecialCombo = [this](QComboBox *combo) {
        if (!combo) return;
        const bool wasUpdating = m_updatingControls;
        m_updatingControls = true;
        combo->clear();
        combo->addItem(tr("Automatic (detect by role)"), QVariant::fromValue<qint64>(0));
        combo->setCurrentIndex(0);
        combo->setEnabled(false);
        m_updatingControls = wasUpdating;
    };
    initSpecialCombo(m_acctArchiveFolderCombo);
    initSpecialCombo(m_acctSpamFolderCombo);
    initSpecialCombo(m_acctTrashFolderCombo);

    if (m_core && m_core->isOpen() && a.id > 0) {
        const qint64 accountId = a.id;
        QJsonObject params;
        params.insert(QStringLiteral("account_id"), accountId);
        m_core->callAsync(
            QStringLiteral("list_mailboxes"),
            params,
            this,
            [this, accountId](const QJsonValue &res, const QString &err) {
                if (m_editingAccountId != accountId) {
                    return;
                }
                const QJsonArray mbs = err.isEmpty()
                    ? (res.isArray() ? res.toArray() : res.toObject().value(QStringLiteral("mailboxes")).toArray())
                    : QJsonArray();
                QSettings qs;
                auto populate = [this, &mbs, &qs, accountId](QComboBox *combo, const QString &keyPrefix) {
                    if (!combo) return;
                    const bool wasUpdating = m_updatingControls;
                    m_updatingControls = true;
                    combo->clear();
                    combo->addItem(tr("Automatic (detect by role)"), QVariant::fromValue<qint64>(0));
                    for (const QJsonValue &v : mbs) {
                        const QJsonObject obj = v.toObject();
                        const qint64 mbId = obj.value(QStringLiteral("id")).toInteger();
                        const QString name = obj.value(QStringLiteral("name")).toString();
                        if (mbId > 0 && !name.isEmpty()) {
                            combo->addItem(name, QVariant::fromValue<qint64>(mbId));
                        }
                    }
                    const qint64 savedId = qs.value(keyPrefix.arg(accountId), 0).toLongLong();
                    const int idx = combo->findData(QVariant::fromValue<qint64>(savedId));
                    combo->setCurrentIndex(idx >= 0 ? idx : 0);
                    combo->setEnabled(true);
                    m_updatingControls = wasUpdating;
                };
                populate(m_acctArchiveFolderCombo, QStringLiteral("accounts/archiveMailbox_%1"));
                populate(m_acctSpamFolderCombo, QStringLiteral("accounts/spamMailbox_%1"));
                populate(m_acctTrashFolderCombo, QStringLiteral("accounts/trashMailbox_%1"));
            });
    }
}

QJsonObject PreferencesDialog::buildConfigFromEditor(bool *ok, QString *errOut) const {
    const QString email = m_acctEmail->text().trimmed();
    const QString inHost = m_inHost->text().trimmed();
    if (email.isEmpty() || inHost.isEmpty()) {
        if (ok) *ok = false;
        if (errOut) *errOut = tr("Email address and incoming server are required.");
        return {};
    }

    const bool isPop = (m_acctTypeValue->text().compare(tr("POP3"), Qt::CaseInsensitive) == 0);
    QJsonObject inc;
    inc.insert(QStringLiteral("host"), inHost);
    inc.insert(QStringLiteral("port"), m_inPort->value());
    inc.insert(QStringLiteral("security"), m_inSecurity->currentData().toString());
    inc.insert(QStringLiteral("username"), m_inUser->text().trimmed().isEmpty() ? email : m_inUser->text().trimmed());

    QJsonObject cfg;
    cfg.insert(QStringLiteral("kind"), isPop ? QStringLiteral("pop3") : QStringLiteral("imap"));
    cfg.insert(QStringLiteral("email"), email);
    cfg.insert(QStringLiteral("account_name"), m_acctName->text().trimmed().isEmpty() ? QJsonValue::Null : QJsonValue(m_acctName->text().trimmed()));
    cfg.insert(QStringLiteral("display_name"), m_acctDisplayName->text().trimmed().isEmpty() ? QJsonValue::Null : QJsonValue(m_acctDisplayName->text().trimmed()));
    cfg.insert(QStringLiteral("incoming"), inc);

    if (m_smtpEnabled->isChecked() && !m_smtpHost->text().trimmed().isEmpty()) {
        QJsonObject smtp;
        smtp.insert(QStringLiteral("host"), m_smtpHost->text().trimmed());
        smtp.insert(QStringLiteral("port"), m_smtpPort->value());
        smtp.insert(QStringLiteral("security"), m_smtpSecurity->currentData().toString());
        smtp.insert(QStringLiteral("username"), m_smtpUser->text().trimmed().isEmpty() ? email : m_smtpUser->text().trimmed());
        cfg.insert(QStringLiteral("smtp"), smtp);
    } else {
        cfg.insert(QStringLiteral("smtp"), QJsonValue::Null);
    }

    const QString retMode = m_popRetentionMode->currentData().toString();
    if (retMode == QLatin1String("delete_immediately")) {
        cfg.insert(QStringLiteral("pop3_retention"), QStringLiteral("delete_immediately"));
    } else if (retMode == QLatin1String("delete_after_days")) {
        QJsonObject d;
        d.insert(QStringLiteral("days"), m_popRetentionDays->value());
        QJsonObject obj;
        obj.insert(QStringLiteral("delete_after_days"), d);
        cfg.insert(QStringLiteral("pop3_retention"), obj);
    } else {
        cfg.insert(QStringLiteral("pop3_retention"), QStringLiteral("never"));
    }

    int syncSecs = m_syncCadenceCombo ? m_syncCadenceCombo->currentData().toInt() : 120;
    if (syncSecs < 0) {
        syncSecs = (m_syncCustomMinutes ? m_syncCustomMinutes->value() : 2) * 60;
    }
    cfg.insert(QStringLiteral("sync_interval_secs"), syncSecs);
    cfg.insert(QStringLiteral("imap_push"), !isPop && m_imapPushCheck && m_imapPushCheck->isChecked());

    if (ok) *ok = true;
    return cfg;
}

void PreferencesDialog::saveSelectedAccount() {
    if (!m_core || !m_core->isOpen() || m_editingAccountId == 0) return;
    bool ok = false;
    QString err;
    const QJsonObject cfg = buildConfigFromEditor(&ok, &err);
    if (!ok) {
        m_editorFeedback->setText(err);
        return;
    }

    const qint64 keepId = m_editingAccountId;
    const QString pw = m_newPassword->text();

    if (m_acctLoadRemoteImages) {
        QSettings().setValue(
            QStringLiteral("accounts/allowRemoteImages_%1").arg(keepId),
            m_acctLoadRemoteImages->isChecked());
    }

    QJsonObject params;
    params.insert(QStringLiteral("account_id"), keepId);
    params.insert(QStringLiteral("config"), cfg);

    if (m_saveAccountBtn) m_saveAccountBtn->setEnabled(false);
    m_editorFeedback->setText(tr("Saving..."));

    auto finishSave = [this, keepId]() {
        if (m_saveAccountBtn) m_saveAccountBtn->setEnabled(true);
        m_editorFeedback->setText(tr("Saved."));
        refreshAccounts();
        for (int i = 0; i < m_accounts.size(); ++i) {
            if (m_accounts[i].id == keepId) {
                m_accountsList->setCurrentRow(i);
                break;
            }
        }
        emit accountsChanged();
    };

    m_core->callAsync(
        QStringLiteral("update_account"),
        params,
        this,
        [this, keepId, pw, finishSave](const QJsonValue &, const QString &updateErr) {
            if (!updateErr.isEmpty()) {
                if (m_saveAccountBtn) m_saveAccountBtn->setEnabled(true);
                m_editorFeedback->setText(tr("Save failed: %1").arg(updateErr));
                return;
            }

            if (!pw.isEmpty()) {
                QJsonObject pwParams;
                pwParams.insert(QStringLiteral("account_id"), keepId);
                pwParams.insert(QStringLiteral("password"), pw);
                m_core->callAsync(
                    QStringLiteral("set_account_password"),
                    pwParams,
                    this,
                    [this, finishSave](const QJsonValue &, const QString &pwErr) {
                        if (!pwErr.isEmpty()) {
                            if (m_saveAccountBtn) m_saveAccountBtn->setEnabled(true);
                            m_editorFeedback->setText(tr("Password update failed: %1").arg(pwErr));
                            return;
                        }
                        m_newPassword->clear();
                        finishSave();
                    });
                return;
            }

            finishSave();
        });
}

void PreferencesDialog::syncSelectedAccount() {
    if (!m_core || !m_core->isOpen() || m_editingAccountId == 0) return;
    QJsonObject params;
    params.insert(QStringLiteral("account_id"), m_editingAccountId);
    if (m_syncAccountBtn) m_syncAccountBtn->setEnabled(false);
    m_editorFeedback->setText(tr("Starting sync..."));
    m_core->callAsync(
        QStringLiteral("sync_now"),
        params,
        this,
        [this](const QJsonValue &, const QString &err) {
            if (m_syncAccountBtn) m_syncAccountBtn->setEnabled(true);
            m_editorFeedback->setText(err.isEmpty() ? tr("Sync started.") : tr("Sync failed: %1").arg(err));
        });
}

void PreferencesDialog::openAddAccountDialog() {
    if (!m_core || !m_core->isOpen()) {
        QMessageBox::information(this, tr("Add Account"), tr("The mail core is not open."));
        return;
    }

    QDialog dlg(this);
    dlg.setWindowTitle(tr("Add Account"));
    dlg.setMinimumWidth(460);
    auto *form = new QFormLayout(&dlg);
    configureFormLayout(form);

    auto *nameEdit = new QLineEdit(&dlg);
    auto *emailEdit = new QLineEdit(&dlg);
    auto *protoCombo = new QComboBox(&dlg);
    protoCombo->addItem(tr("IMAP"), QStringLiteral("imap"));
    protoCombo->addItem(tr("POP3"), QStringLiteral("pop3"));

    auto *incomingHost = new QLineEdit(&dlg);
    auto *incomingPort = new QSpinBox(&dlg);
    incomingPort->setRange(1, 65535);
    incomingPort->setValue(993);

    auto *smtpHost = new QLineEdit(&dlg);
    auto *smtpPort = new QSpinBox(&dlg);
    smtpPort->setRange(1, 65535);
    smtpPort->setValue(587);

    auto *userEdit = new QLineEdit(&dlg);
    auto *passEdit = new QLineEdit(&dlg);
    passEdit->setEchoMode(QLineEdit::Password);

    connect(protoCombo, &QComboBox::currentIndexChanged, &dlg, [protoCombo, incomingPort]() {
        incomingPort->setValue(protoCombo->currentData().toString() == QLatin1String("pop3") ? 995 : 993);
    });

    form->addRow(tr("Account Name:"), nameEdit);
    form->addRow(tr("Email Address:"), emailEdit);
    form->addRow(tr("Protocol:"), protoCombo);
    form->addRow(tr("Incoming Host:"), incomingHost);
    form->addRow(tr("Incoming Port:"), incomingPort);
    form->addRow(tr("SMTP Host:"), smtpHost);
    form->addRow(tr("SMTP Port:"), smtpPort);
    form->addRow(tr("Username:"), userEdit);
    form->addRow(tr("Password:"), passEdit);

    auto *btns = new QDialogButtonBox(QDialogButtonBox::Ok | QDialogButtonBox::Cancel, &dlg);
    connect(btns, &QDialogButtonBox::accepted, &dlg, &QDialog::accept);
    connect(btns, &QDialogButtonBox::rejected, &dlg, &QDialog::reject);
    form->addRow(btns);

    installWheelGuard(&dlg);
    if (dlg.exec() != QDialog::Accepted) return;

    const QString email = emailEdit->text().trimmed();
    const QString inHost = incomingHost->text().trimmed();
    if (email.isEmpty() || inHost.isEmpty()) {
        QMessageBox::warning(this, tr("Add Account"), tr("Email address and incoming host are required."));
        return;
    }

    const QString user = userEdit->text().trimmed().isEmpty() ? email : userEdit->text().trimmed();
    QJsonObject inc;
    inc.insert(QStringLiteral("host"), inHost);
    inc.insert(QStringLiteral("port"), incomingPort->value());
    inc.insert(QStringLiteral("security"), QStringLiteral("implicit_tls"));
    inc.insert(QStringLiteral("username"), user);

    QJsonObject cfg;
    const bool isPop = (protoCombo->currentData().toString() == QLatin1String("pop3"));
    cfg.insert(QStringLiteral("kind"), protoCombo->currentData().toString());
    cfg.insert(QStringLiteral("email"), email);
    cfg.insert(QStringLiteral("account_name"), nameEdit->text().trimmed().isEmpty() ? QJsonValue::Null : QJsonValue(nameEdit->text().trimmed()));
    cfg.insert(QStringLiteral("display_name"), QJsonValue::Null);
    cfg.insert(QStringLiteral("incoming"), inc);
    cfg.insert(QStringLiteral("pop3_retention"), QStringLiteral("never"));
    cfg.insert(QStringLiteral("sync_interval_secs"), 120);
    cfg.insert(QStringLiteral("imap_push"), !isPop);

    if (!smtpHost->text().trimmed().isEmpty()) {
        QJsonObject smtp;
        smtp.insert(QStringLiteral("host"), smtpHost->text().trimmed());
        smtp.insert(QStringLiteral("port"), smtpPort->value());
        smtp.insert(QStringLiteral("security"), QStringLiteral("start_tls"));
        smtp.insert(QStringLiteral("username"), user);
        cfg.insert(QStringLiteral("smtp"), smtp);
    }

    QJsonObject params;
    params.insert(QStringLiteral("config"), cfg);
    if (!passEdit->text().isEmpty()) {
        params.insert(QStringLiteral("password"), passEdit->text());
    }

    if (m_addAccountBtn) m_addAccountBtn->setEnabled(false);
    if (m_accountsStatus) m_accountsStatus->setText(tr("Adding..."));

    m_core->callAsync(
        QStringLiteral("add_account"),
        params,
        this,
        [this](const QJsonValue &addedVal, const QString &err) {
            if (m_addAccountBtn) m_addAccountBtn->setEnabled(true);
            if (!err.isEmpty()) {
                QMessageBox::warning(this, tr("Add Account Failed"), err);
                refreshAccounts();
                return;
            }

            const qint64 newAcctId = addedVal.toObject().value(QStringLiteral("id")).toInteger();
            if (newAcctId > 0) {
                QJsonObject syncParams;
                syncParams.insert(QStringLiteral("account_id"), newAcctId);
                m_core->callAsync(QStringLiteral("sync_now"), syncParams, this, nullptr);
            }

            refreshAccounts();
            emit accountsChanged();
        });
}

void PreferencesDialog::removeSelectedAccount() {
    if (!m_core || !m_core->isOpen() || m_editingAccountId == 0) return;
    if (QMessageBox::question(
            this,
            tr("Remove Account"),
            tr("Remove this account and its locally downloaded mail?\n\nMail on the server is not touched.")) != QMessageBox::Yes) {
        return;
    }

    QJsonObject params;
    params.insert(QStringLiteral("account_id"), m_editingAccountId);
    if (m_removeAccountBtn) m_removeAccountBtn->setEnabled(false);
    if (m_listRemoveAccountBtn) m_listRemoveAccountBtn->setEnabled(false);
    m_editorFeedback->setText(tr("Removing..."));

    m_core->callAsync(
        QStringLiteral("remove_account"),
        params,
        this,
        [this](const QJsonValue &, const QString &err) {
            if (m_removeAccountBtn) m_removeAccountBtn->setEnabled(true);
            if (m_listRemoveAccountBtn) m_listRemoveAccountBtn->setEnabled(true);
            if (!err.isEmpty()) {
                m_editorFeedback->setText(tr("Remove failed: %1").arg(err));
                QMessageBox::warning(this, tr("Remove Account Failed"), err);
                return;
            }

            refreshAccounts();
            emit accountsChanged();
        });
}

// ============================================================================
// Composing Logic
// ============================================================================

void PreferencesDialog::populateAccountCombos() {
    const bool hasAccounts = !m_accounts.isEmpty();

    if (m_composeNoAccountsLabel && m_composeSigArea) {
        m_composeNoAccountsLabel->setVisible(!hasAccounts);
        m_composeSigArea->setVisible(hasAccounts);
    }

    if (m_composeAccountCombo) {
        const qint64 prev = m_composeAccountCombo->currentData().toLongLong();
        m_composeAccountCombo->blockSignals(true);
        m_composeAccountCombo->clear();
        for (const auto &a : m_accounts) {
            m_composeAccountCombo->addItem(a.label(), a.id);
        }
        if (const int idx = m_composeAccountCombo->findData(prev); idx >= 0) {
            m_composeAccountCombo->setCurrentIndex(idx);
        }
        m_composeAccountCombo->blockSignals(false);
    }

    if (m_filterAccountCombo) {
        const qint64 prev = m_filterAccountCombo->currentData().toLongLong();
        m_filterAccountCombo->blockSignals(true);
        m_filterAccountCombo->clear();
        for (const auto &a : m_accounts) {
            m_filterAccountCombo->addItem(a.label(), a.id);
        }
        if (const int idx = m_filterAccountCombo->findData(prev); idx >= 0) {
            m_filterAccountCombo->setCurrentIndex(idx);
        }
        m_filterAccountCombo->blockSignals(false);
        m_addFilterBtn->setEnabled(hasAccounts);
        m_saveFiltersBtn->setEnabled(hasAccounts);
    }
}

void PreferencesDialog::loadSignatureForSelectedAccount() {
    if (!m_composeAccountCombo || !m_signatureEdit) return;
    const qint64 id = m_composeAccountCombo->currentData().toLongLong();
    QSettings qs;
    m_savedSignature = qs.value(QStringLiteral("%1%2").arg(QLatin1String(kSignatureKeyPrefix)).arg(id)).toString();
    m_signatureEdit->setPlainText(m_savedSignature);
    m_signatureStatusLabel->clear();
    updateSignatureByteCount();
}

void PreferencesDialog::saveSignatureForSelectedAccount() {
    if (!m_composeAccountCombo || !m_signatureEdit) return;
    const qint64 id = m_composeAccountCombo->currentData().toLongLong();
    const QString text = m_signatureEdit->toPlainText();
    if (text.toUtf8().size() > kMaxSignatureBytes) return;

    QSettings qs;
    qs.setValue(QStringLiteral("%1%2").arg(QLatin1String(kSignatureKeyPrefix)).arg(id), text);
    m_savedSignature = text;
    m_signatureStatusLabel->setText(tr("Saved"));
    updateSignatureByteCount();
}

void PreferencesDialog::updateSignatureByteCount() {
    if (!m_signatureEdit || !m_signatureBytesLabel || !m_saveSignatureBtn) return;
    const int bytes = m_signatureEdit->toPlainText().toUtf8().size();
    const bool tooLong = bytes > kMaxSignatureBytes;
    m_signatureBytesLabel->setText(tr("%1 of %2 bytes").arg(bytes).arg(kMaxSignatureBytes));
    m_saveSignatureBtn->setEnabled(!tooLong && m_signatureEdit->toPlainText() != m_savedSignature);
}

void PreferencesDialog::updateUndoDelayLabel() {
    if (!m_undoDelaySlider || !m_undoDelayDesc) return;
    const int n = m_undoDelaySlider->value();
    if (n == 0) {
        m_undoDelayDesc->setText(tr("Messages are sent immediately; there is no time to undo."));
    } else {
        m_undoDelayDesc->setText(tr("Messages wait %1 second%2 before sending, so you can cancel.")
                                     .arg(n).arg(n == 1 ? QString() : QStringLiteral("s")));
    }
}

void PreferencesDialog::updateComposeFontLabel() {
    if (!m_composeFontLabel) return;
    QSettings qs;
    const QString family = qs.value(QLatin1String(kDefaultFontFamilyKey)).toString().trimmed();
    const int size = qs.value(QLatin1String(kDefaultFontSizeKey), 13).toInt();
    const bool bold = qs.value(QLatin1String(kDefaultFontBoldKey), false).toBool();
    const bool italic = qs.value(QLatin1String(kDefaultFontItalicKey), false).toBool();
    const QString displayFamily = family.isEmpty() ? font().family() : family;
    const int displaySize = size > 0 ? size : 13;
    QFont preview = m_composeFontLabel->font();
    preview.setFamily(displayFamily);
    preview.setPointSize(displaySize);
    preview.setBold(bold);
    preview.setItalic(italic);
    m_composeFontLabel->setFont(preview);
    QString styleSuffix;
    if (bold && italic) styleSuffix = tr(" Bold Italic");
    else if (bold) styleSuffix = tr(" Bold");
    else if (italic) styleSuffix = tr(" Italic");
    m_composeFontLabel->setText(tr("%1%2, %3 pt").arg(displayFamily, styleSuffix).arg(displaySize));
}

// ============================================================================
// Filters Logic
// ============================================================================

void PreferencesDialog::fetchMailboxesForAccount(qint64 accountId) {
    m_filterMoveTargets.clear();
    if (!m_core || !m_core->isOpen() || accountId == 0) return;

    QJsonObject params;
    params.insert(QStringLiteral("account_id"), accountId);
    QString err;
    const QJsonValue res = m_core->call(QStringLiteral("list_mailboxes"), params, &err);
    if (!err.isEmpty() || !res.isArray()) return;

    for (const QJsonValue &v : res.toArray()) {
        const QJsonObject obj = v.toObject();
        MailboxEntry entry;
        entry.id = obj.value(QStringLiteral("id")).toInteger();
        QStringList parts;
        for (const QJsonValue &pv : obj.value(QStringLiteral("path")).toArray()) {
            parts.push_back(pv.toString());
        }
        entry.label = parts.isEmpty() ? obj.value(QStringLiteral("name")).toString() : parts.join(QStringLiteral(" / "));
        m_filterMoveTargets.push_back(entry);
    }
}

void PreferencesDialog::loadFiltersForSelectedAccount() {
    m_filterDrafts.clear();
    m_savedFilterDrafts.clear();
    m_filtersFeedback->clear();
    if (!m_filterAccountCombo || m_filterAccountCombo->count() == 0) {
        rebuildFilterRows();
        return;
    }

    const qint64 accountId = m_filterAccountCombo->currentData().toLongLong();
    fetchMailboxesForAccount(accountId);

    if (m_core && m_core->isOpen()) {
        QJsonObject params;
        params.insert(QStringLiteral("account_id"), accountId);
        QString err;
        const QJsonValue res = m_core->call(QStringLiteral("filters"), params, &err);
        if (!err.isEmpty()) {
            m_filtersFeedback->setText(tr("Could not load filters: %1").arg(err));
        } else if (res.isArray()) {
            for (const QJsonValue &v : res.toArray()) {
                const QJsonObject obj = v.toObject();
                FilterDraft d;
                d.enabled = obj.value(QStringLiteral("enabled")).toBool(true);
                d.field = obj.value(QStringLiteral("field")).toString(QStringLiteral("from"));
                d.contains = obj.value(QStringLiteral("contains")).toString();
                const QJsonValue act = obj.value(QStringLiteral("action"));
                if (act.isString()) {
                    d.actionKind = act.toString();
                } else if (act.isObject() && act.toObject().contains(QStringLiteral("move"))) {
                    d.actionKind = QStringLiteral("move");
                    d.moveMailboxId = act.toObject().value(QStringLiteral("move")).toObject().value(QStringLiteral("mailbox_id")).toInteger();
                }
                m_filterDrafts.push_back(d);
            }
        }
    }
    m_savedFilterDrafts = m_filterDrafts;
    rebuildFilterRows();
}

void PreferencesDialog::rebuildFilterRows() {
    if (!m_filtersListLayout) return;

    while (m_filtersListLayout->count() > 0) {
        QLayoutItem *item = m_filtersListLayout->takeAt(0);
        if (item->widget()) {
            delete item->widget();
        }
        delete item;
    }

    const bool hasRules = !m_filterDrafts.isEmpty();
    m_filtersEmptyLabel->setVisible(!hasRules);
    if (m_filtersScroll) m_filtersScroll->setVisible(hasRules);

    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);

    for (int i = 0; i < m_filterDrafts.size(); ++i) {
        auto *card = new QFrame(m_filtersListWidget);
        card->setStyleSheet(
            QStringLiteral("QFrame { background: %1; border: 1px solid %2; border-radius: 6px; }")
                .arg(qssColor(c.contentBg))
                .arg(qssColor(c.border)));
        auto *cv = new QVBoxLayout(card);
        cv->setContentsMargins(10, 8, 10, 8);
        cv->setSpacing(6);

        // Top row: enabled, If [field] contains [text]
        auto *top = new QHBoxLayout();
        auto *enabledCheck = new QCheckBox(card);
        enabledCheck->setChecked(m_filterDrafts[i].enabled);
        top->addWidget(enabledCheck);
        top->addWidget(new QLabel(tr("If"), card));
        auto *fieldCombo = new QComboBox(card);
        fieldCombo->addItem(tr("From"), QStringLiteral("from"));
        fieldCombo->addItem(tr("To or Cc"), QStringLiteral("to"));
        fieldCombo->addItem(tr("Subject"), QStringLiteral("subject"));
        if (const int fi = fieldCombo->findData(m_filterDrafts[i].field); fi >= 0) {
            fieldCombo->setCurrentIndex(fi);
        }
        top->addWidget(fieldCombo);
        top->addWidget(new QLabel(tr("contains"), card));
        auto *containsEdit = new QLineEdit(m_filterDrafts[i].contains, card);
        containsEdit->setPlaceholderText(tr("text to match"));
        top->addWidget(containsEdit, 1);
        cv->addLayout(top);

        // Bottom row: then [action] [folder], Up, Down, Delete
        auto *bot = new QHBoxLayout();
        bot->addSpacing(22);
        bot->addWidget(new QLabel(tr("then"), card));
        auto *actionCombo = new QComboBox(card);
        actionCombo->addItem(tr("Choose an action..."), QString());
        actionCombo->addItem(tr("Move to folder"), QStringLiteral("move"));
        actionCombo->addItem(tr("Flag"), QStringLiteral("flag"));
        actionCombo->addItem(tr("Mark as read"), QStringLiteral("mark_read"));
        if (const int ai = actionCombo->findData(m_filterDrafts[i].actionKind); ai >= 0) {
            actionCombo->setCurrentIndex(ai);
        }
        bot->addWidget(actionCombo);

        auto *folderCombo = new QComboBox(card);
        folderCombo->addItem(tr("Choose a folder..."), 0LL);
        for (const auto &mb : m_filterMoveTargets) {
            folderCombo->addItem(mb.label, mb.id);
        }
        if (const int mi = folderCombo->findData(m_filterDrafts[i].moveMailboxId); mi >= 0) {
            folderCombo->setCurrentIndex(mi);
        }
        folderCombo->setVisible(m_filterDrafts[i].actionKind == QLatin1String("move"));
        bot->addWidget(folderCombo, 1);

        bot->addStretch();
        auto *upBtn = new QPushButton(tr("↑"), card);
        upBtn->setFixedWidth(28);
        upBtn->setEnabled(i > 0);
        auto *downBtn = new QPushButton(tr("↓"), card);
        downBtn->setFixedWidth(28);
        downBtn->setEnabled(i < m_filterDrafts.size() - 1);
        auto *delBtn = new QPushButton(tr("Delete"), card);
        bot->addWidget(upBtn);
        bot->addWidget(downBtn);
        bot->addWidget(delBtn);
        cv->addLayout(bot);

        connect(enabledCheck, &QCheckBox::toggled, this, [this, i](bool on) {
            if (i < m_filterDrafts.size()) m_filterDrafts[i].enabled = on;
        });
        connect(fieldCombo, &QComboBox::currentIndexChanged, this, [this, i, fieldCombo]() {
            if (i < m_filterDrafts.size()) m_filterDrafts[i].field = fieldCombo->currentData().toString();
        });
        connect(containsEdit, &QLineEdit::textChanged, this, [this, i](const QString &t) {
            if (i < m_filterDrafts.size()) m_filterDrafts[i].contains = t;
        });
        connect(actionCombo, &QComboBox::currentIndexChanged, this, [this, i, actionCombo, folderCombo]() {
            if (i < m_filterDrafts.size()) {
                m_filterDrafts[i].actionKind = actionCombo->currentData().toString();
                folderCombo->setVisible(m_filterDrafts[i].actionKind == QLatin1String("move"));
            }
        });
        connect(folderCombo, &QComboBox::currentIndexChanged, this, [this, i, folderCombo]() {
            if (i < m_filterDrafts.size()) m_filterDrafts[i].moveMailboxId = folderCombo->currentData().toLongLong();
        });
        connect(upBtn, &QPushButton::clicked, this, [this, i]() {
            if (i > 0 && i < m_filterDrafts.size()) {
                m_filterDrafts.swapItemsAt(i, i - 1);
                rebuildFilterRows();
            }
        });
        connect(downBtn, &QPushButton::clicked, this, [this, i]() {
            if (i >= 0 && i + 1 < m_filterDrafts.size()) {
                m_filterDrafts.swapItemsAt(i, i + 1);
                rebuildFilterRows();
            }
        });
        connect(delBtn, &QPushButton::clicked, this, [this, i]() {
            if (i >= 0 && i < m_filterDrafts.size()) {
                m_filterDrafts.removeAt(i);
                rebuildFilterRows();
            }
        });

        m_filtersListLayout->addWidget(card);
    }
    m_filtersListLayout->addStretch();
    installWheelGuard(this);
}

void PreferencesDialog::saveFiltersForSelectedAccount() {
    if (!m_core || !m_core->isOpen() || !m_filterAccountCombo || m_filterAccountCombo->count() == 0) {
        m_filtersFeedback->setText(tr("Open the mail core with an account to save filters."));
        return;
    }

    QJsonArray rules;
    for (int i = 0; i < m_filterDrafts.size(); ++i) {
        const auto &d = m_filterDrafts[i];
        if (d.contains.trimmed().isEmpty()) {
            m_filtersFeedback->setText(tr("Rule %1 needs text to match.").arg(i + 1));
            return;
        }
        QJsonObject r;
        r.insert(QStringLiteral("enabled"), d.enabled);
        r.insert(QStringLiteral("field"), d.field);
        r.insert(QStringLiteral("contains"), d.contains.trimmed());
        if (d.actionKind == QLatin1String("move")) {
            if (d.moveMailboxId == 0) {
                m_filtersFeedback->setText(tr("Rule %1 needs a destination folder.").arg(i + 1));
                return;
            }
            QJsonObject m;
            m.insert(QStringLiteral("mailbox_id"), d.moveMailboxId);
            QJsonObject act;
            act.insert(QStringLiteral("move"), m);
            r.insert(QStringLiteral("action"), act);
        } else if (d.actionKind == QLatin1String("flag") || d.actionKind == QLatin1String("mark_read")) {
            r.insert(QStringLiteral("action"), d.actionKind);
        } else {
            m_filtersFeedback->setText(tr("Rule %1 needs an action.").arg(i + 1));
            return;
        }
        rules.push_back(r);
    }

    QJsonObject params;
    params.insert(QStringLiteral("account_id"), m_filterAccountCombo->currentData().toLongLong());
    params.insert(QStringLiteral("rules"), rules);
    QString err;
    m_core->call(QStringLiteral("set_filters"), params, &err);
    if (!err.isEmpty()) {
        m_filtersFeedback->setText(tr("Save failed: %1").arg(err));
        return;
    }
    m_savedFilterDrafts = m_filterDrafts;
    m_filtersFeedback->setText(tr("Saved. Applies to new mail only."));
}

// ============================================================================
// Keys Logic
// ============================================================================

void PreferencesDialog::loadPinePuristMode() {
    if (!m_pinePuristCheck) return;
    m_updatingControls = true;
    bool on = false;
    if (m_core && m_core->isOpen()) {
        QString err;
        const QJsonValue res = m_core->call(QStringLiteral("pine_purist_mode"), QJsonObject{}, &err);
        if (err.isEmpty() && res.isBool()) {
            on = res.toBool();
        }
    } else {
        QSettings qs;
        on = qs.value(QLatin1String(kPinePuristKey), false).toBool();
    }
    m_pinePuristCheck->setChecked(on);
    m_updatingControls = false;
}

void PreferencesDialog::closeEvent(QCloseEvent *event) {
    QSettings().setValue(QLatin1String("window/prefsGeometry"), saveGeometry());
    QDialog::closeEvent(event);
}

void PreferencesDialog::hideEvent(QHideEvent *event) {
    if (isVisible() || !geometry().isNull()) {
        QSettings().setValue(QLatin1String("window/prefsGeometry"), saveGeometry());
    }
    QDialog::hideEvent(event);
}

} // namespace posthutch
