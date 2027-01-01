#include "MailboxDrawer.h"

#include "MailboxSidebar.h"
#include "../theme/Appearance.h"
#include "../theme/Palette.h"

#include <QAction>
#include <QFrame>
#include <QHBoxLayout>
#include <QLabel>
#include <QMenu>
#include <QMouseEvent>
#include <QPainter>
#include <QToolButton>
#include <QVBoxLayout>

#include <algorithm>

namespace posthutch {

namespace {
constexpr int kMinDrawerWidth = 160;
constexpr int kMaxDrawerWidth = 440;
constexpr int kResizeHitZonePx = 7;
} // namespace

MailboxDrawer::MailboxDrawer(QWidget *parent)
    : QWidget(parent, Qt::Tool | Qt::FramelessWindowHint) {
    setObjectName(QStringLiteral("MailboxDrawer"));
    setAttribute(Qt::WA_StyledBackground, true);
    setFocusPolicy(Qt::ClickFocus);
    setMouseTracking(true);
    setMinimumWidth(kMinDrawerWidth);
    setMaximumWidth(kMaxDrawerWidth);
    setDrawerWidth(ThemeManager::instance().settings().drawerWidth);

    auto *outer = new QVBoxLayout(this);
    outer->setContentsMargins(10, 10, 10, 8);
    outer->setSpacing(5);

    auto *hdrRow = new QHBoxLayout();
    hdrRow->setContentsMargins(2, 0, 2, 0);
    hdrRow->setSpacing(4);

    m_titleLabel = new QLabel(QStringLiteral("MAILBOXES"), this);
    m_countLabel = new QLabel(QStringLiteral("0 accounts"), this);
    hdrRow->addWidget(m_titleLabel);
    hdrRow->addStretch(1);
    hdrRow->addWidget(m_countLabel);
    outer->addLayout(hdrRow);

    m_well = new QFrame(this);
    m_well->setObjectName(QStringLiteral("MailboxDrawerWell"));
    auto *wellLayout = new QVBoxLayout(m_well);
    wellLayout->setContentsMargins(1, 1, 1, 1);
    wellLayout->setSpacing(0);

    m_sidebar = new MailboxSidebar(true, m_well);
    wellLayout->addWidget(m_sidebar);
    outer->addWidget(m_well, 1);

    auto *tools = new QHBoxLayout();
    tools->setContentsMargins(0, 1, 0, 0);
    tools->setSpacing(4);

    m_addBtn = new QToolButton(this);
    m_addBtn->setText(QStringLiteral("+"));
    m_addBtn->setToolTip(QStringLiteral("New Folder"));
    m_addBtn->setFixedSize(26, 22);

    m_deleteBtn = new QToolButton(this);
    m_deleteBtn->setText(QStringLiteral("−"));
    m_deleteBtn->setToolTip(QStringLiteral("Delete Folder"));
    m_deleteBtn->setFixedSize(26, 22);

    m_gearBtn = new QToolButton(this);
    m_gearBtn->setText(QStringLiteral("⚙ ▾"));
    m_gearBtn->setToolTip(QStringLiteral("Mailbox Actions"));
    m_gearBtn->setFixedHeight(22);
    m_gearBtn->setMinimumWidth(38);
    m_gearBtn->setPopupMode(QToolButton::InstantPopup);

    auto *gearMenu = new QMenu(m_gearBtn);
    auto *newAct = gearMenu->addAction(QStringLiteral("New Folder…"));
    auto *delAct = gearMenu->addAction(QStringLiteral("Delete Folder"));
    m_gearBtn->setMenu(gearMenu);

    connect(newAct, &QAction::triggered, this, &MailboxDrawer::addFolderRequested);
    connect(delAct, &QAction::triggered, this, &MailboxDrawer::deleteFolderRequested);
    connect(m_addBtn, &QToolButton::clicked, this, &MailboxDrawer::addFolderRequested);
    connect(m_deleteBtn, &QToolButton::clicked, this, &MailboxDrawer::deleteFolderRequested);
    connect(m_sidebar, &MailboxSidebar::addFolderRequested, this, &MailboxDrawer::addFolderRequested);
    connect(m_sidebar, &MailboxSidebar::deleteFolderRequested, this, &MailboxDrawer::deleteFolderRequested);

    tools->addWidget(m_addBtn);
    tools->addWidget(m_deleteBtn);
    tools->addWidget(m_gearBtn);
    tools->addStretch(1);
    outer->addLayout(tools);

    applyTheme();
}

MailboxSidebar *MailboxDrawer::sidebar() const {
    return m_sidebar;
}

void MailboxDrawer::setAccountCount(int count) {
    if (!m_countLabel) {
        return;
    }
    const int safeCount = count < 0 ? 0 : count;
    m_countLabel->setText(safeCount == 1
                              ? QStringLiteral("1 account")
                              : QStringLiteral("%1 accounts").arg(safeCount));
}

void MailboxDrawer::setPaneActive(bool active) {
    m_paneActive = active;
    if (m_sidebar) {
        m_sidebar->setPaneActive(active);
    }
    update();
}

void MailboxDrawer::setDrawerSide(bool leftSide) {
    if (m_leftSide == leftSide) {
        return;
    }
    m_leftSide = leftSide;
    applyTheme();
}

void MailboxDrawer::setDrawerWidth(int width) {
    const int clamped = std::clamp(width, kMinDrawerWidth, kMaxDrawerWidth);
    resize(clamped, height());
}

bool MailboxDrawer::isInResizeZone(const QPoint &pos) const {
    if (m_leftSide) {
        return pos.x() <= kResizeHitZonePx;
    }
    return pos.x() >= width() - kResizeHitZonePx;
}

void MailboxDrawer::mousePressEvent(QMouseEvent *event) {
    if (event->button() == Qt::LeftButton && isInResizeZone(event->position().toPoint())) {
        m_resizing = true;
        m_resizeStartGlobalX = event->globalPosition().toPoint().x();
        m_resizeStartWidth = width();
        setCursor(Qt::SizeHorCursor);
        event->accept();
        return;
    }
    QWidget::mousePressEvent(event);
}

void MailboxDrawer::mouseMoveEvent(QMouseEvent *event) {
    if (m_resizing) {
        const int dx = event->globalPosition().toPoint().x() - m_resizeStartGlobalX;
        const int rawWidth = m_leftSide ? (m_resizeStartWidth - dx) : (m_resizeStartWidth + dx);
        const int newWidth = std::clamp(rawWidth, kMinDrawerWidth, kMaxDrawerWidth);
        if (newWidth != width()) {
            resize(newWidth, height());
            emit drawerWidthChanged(newWidth);
        }
        event->accept();
        return;
    }
    if (isInResizeZone(event->position().toPoint())) {
        setCursor(Qt::SizeHorCursor);
    } else {
        unsetCursor();
    }
    QWidget::mouseMoveEvent(event);
}

void MailboxDrawer::mouseReleaseEvent(QMouseEvent *event) {
    if (m_resizing && event->button() == Qt::LeftButton) {
        m_resizing = false;
        if (!isInResizeZone(event->position().toPoint())) {
            unsetCursor();
        }
        event->accept();
        return;
    }
    QWidget::mouseReleaseEvent(event);
}

void MailboxDrawer::leaveEvent(QEvent *event) {
    if (!m_resizing) {
        unsetCursor();
    }
    QWidget::leaveEvent(event);
}

void MailboxDrawer::paintEvent(QPaintEvent *) {
    const auto &settings = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens tokens = colorTokens(settings.theme, dark);

    QPainter p(this);
    p.setRenderHint(QPainter::Antialiasing, false);

    // Fill interior chrome background
    p.fillRect(rect(), tokens.chromeSolid);

    // Option A — Crisp 2 px Hairline Frame with sharp 0 px corners:
    // 1 px outer hairline + 2 px tinted rim + 1 px inner keyline.
    const QColor outerLine = dark ? QColor(0x11, 0x13, 0x18) : QColor(0x68, 0x72, 0x83);
    const QColor rimFill   = dark ? QColor(0x2b, 0x30, 0x3a) : QColor(0xcf, 0xd5, 0xdf);
    const QColor innerLine = dark ? QColor(0x42, 0x49, 0x57) : QColor(0x9e, 0xa7, 0xb7);
    const QColor seamLine  = dark ? QColor(0x16, 0x19, 0x20) : QColor(0x7d, 0x86, 0x97);

    const QRect r = rect();
    // 2 px rim band around the outer edges
    p.setPen(QPen(rimFill, 2));
    p.setBrush(Qt::NoBrush);
    p.drawRect(r.adjusted(1, 1, -2, -2));

    // 1 px crisp outer hairline
    p.setPen(QPen(outerLine, 1));
    p.drawRect(r.adjusted(0, 0, -1, -1));

    // 1 px inner keyline framing the drawer interior
    p.setPen(QPen(innerLine, 1));
    p.drawRect(r.adjusted(3, 3, -4, -4));

    // Extra crisp seam along the edge touching the main window
    p.setPen(QPen(seamLine, 1));
    if (m_leftSide) {
        p.drawLine(r.right(), r.top(), r.right(), r.bottom());
    } else {
        p.drawLine(r.left(), r.top(), r.left(), r.bottom());
    }
}

void MailboxDrawer::applyTheme() {
    const auto &settings = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens tokens = colorTokens(settings.theme, dark);

    const QString outerHex = dark ? QStringLiteral("#181b20") : QStringLiteral("#8c95a6");
    const QString seamHex = dark ? QStringLiteral("#383e4a") : QStringLiteral("#9aa3b2");
    const QString borderLeft = m_leftSide
                                   ? QStringLiteral("2px solid %1").arg(outerHex)
                                   : QStringLiteral("1px solid %1").arg(seamHex);
    const QString borderRight = m_leftSide
                                    ? QStringLiteral("1px solid %1").arg(seamHex)
                                    : QStringLiteral("2px solid %1").arg(outerHex);

    setStyleSheet(QStringLiteral(
        "QWidget#MailboxDrawer {"
        "  background: %1;"
        "  border-top: 2px solid %2;"
        "  border-right: %9;"
        "  border-bottom: 2px solid %2;"
        "  border-left: %10;"
        "  border-radius: 0px;"
        "}"
        "QFrame#MailboxDrawerWell {"
        "  background: %3;"
        "  border-top: 1px solid %4;"
        "  border-left: 1px solid %4;"
        "  border-right: 1px solid %5;"
        "  border-bottom: 1px solid %5;"
        "}"
        "QWidget#MailboxDrawer QToolButton {"
        "  background: %6;"
        "  color: %7;"
        "  font-size: 12px;"
        "  font-weight: 600;"
        "  border-top: 1px solid %5;"
        "  border-left: 1px solid %5;"
        "  border-right: 1px solid %4;"
        "  border-bottom: 1px solid %4;"
        "  border-radius: 0px;"
        "  padding: 0 5px;"
        "}"
        "QWidget#MailboxDrawer QToolButton:pressed {"
        "  background: %8;"
        "  border-top: 1px solid %4;"
        "  border-left: 1px solid %4;"
        "  border-right: 1px solid %5;"
        "  border-bottom: 1px solid %5;"
        "}"
        "QWidget#MailboxDrawer QToolButton::menu-indicator { image: none; width: 0px; }"
    ).arg(tokens.chromeSolid.name(QColor::HexRgb),
          outerHex,
          tokens.sidebarBg.name(QColor::HexRgb),
          tokens.bevelLo.name(QColor::HexRgb),
          tokens.bevelHi.name(QColor::HexRgb),
          tokens.face.name(QColor::HexRgb),
          tokens.text.name(QColor::HexRgb),
          tokens.facePressed.name(QColor::HexRgb),
          borderRight,
          borderLeft));

    const QString labelStyle = QStringLiteral(
        "color: %1; font-size: 10.5px; font-weight: 700; letter-spacing: 0.4px;"
    ).arg(tokens.dim.name(QColor::HexRgb));
    m_titleLabel->setStyleSheet(labelStyle);
    m_countLabel->setStyleSheet(QStringLiteral(
        "color: %1; font-size: 10.5px; font-weight: 600;"
    ).arg(tokens.dim.name(QColor::HexRgb)));

    if (m_sidebar) {
        m_sidebar->applyTheme();
    }
}

} // namespace posthutch
