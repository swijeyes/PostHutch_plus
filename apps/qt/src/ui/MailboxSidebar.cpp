#include "MailboxSidebar.h"

#include "../theme/Appearance.h"
#include "../theme/IconSet.h"
#include "../theme/Palette.h"
#include "../theme/PosthutchScrollBar.h"

#include <QColorDialog>
#include <QEvent>
#include <QFont>
#include <QFontMetrics>
#include <QHeaderView>
#include <QJsonObject>
#include <QLinearGradient>
#include <QMenu>
#include <QMouseEvent>
#include <QPainter>
#include <QPainterPath>
#include <QPen>
#include <QSettings>
#include <QStyledItemDelegate>
#include <QTreeWidget>
#include <QVBoxLayout>

#include <algorithm>
#include <functional>

namespace posthutch {

namespace {

enum ItemRole {
    RoleIsHeader = Qt::UserRole + 1,
    RoleAccountId = Qt::UserRole + 2,
    RoleMailboxId = Qt::UserRole + 3,
    RoleMailboxName = Qt::UserRole + 4,
    RoleMailboxRole = Qt::UserRole + 5,
    RoleUnreadCount = Qt::UserRole + 6,
    RoleIsFavoriteRow = Qt::UserRole + 7,
    RoleDepth = Qt::UserRole + 8,
    RoleFullPath = Qt::UserRole + 9,
    RoleIsContainer = Qt::UserRole + 10
};

struct FlatMailbox {
    qint64 accountId = -1;
    QString accountName;
    qint64 mailboxId = -1;
    QString name;
    QString role;
    quint64 unread = 0;
};

struct FolderNode {
    QString leafName;
    QString fullPath;
    bool hasMailbox = false;
    FlatMailbox mailbox;
    QVector<FolderNode *> children;
    QHash<QString, FolderNode *> childMap; // lowercase segment -> child node

    ~FolderNode() {
        qDeleteAll(children);
    }
};

int standardFolderRank(const QString &role, const QString &name) {
    const QString r = role.trimmed().toLower();
    const QString n = name.trimmed().toLower();
    if (r == QLatin1String("inbox") || n == QLatin1String("inbox")) {
        return 0;
    }
    if (r == QLatin1String("drafts") || n == QLatin1String("drafts")) {
        return 1;
    }
    if (r == QLatin1String("sent") || n == QLatin1String("sent") || n == QLatin1String("sent mail")) {
        return 2;
    }
    if (r == QLatin1String("archive") || n == QLatin1String("archive") || n == QLatin1String("all mail")) {
        return 3;
    }
    if (r == QLatin1String("junk") || r == QLatin1String("spam") || n == QLatin1String("junk") || n == QLatin1String("spam")) {
        return 4;
    }
    if (r == QLatin1String("trash") || r == QLatin1String("bin") || n == QLatin1String("trash") || n == QLatin1String("deleted")) {
        return 5;
    }
    return -1;
}

QChar detectHierarchyDelimiter(const QVector<FlatMailbox> &mboxes) {
    for (const FlatMailbox &fm : mboxes) {
        if (fm.name.contains(QLatin1Char('/'))) {
            return QLatin1Char('/');
        }
    }
    for (const FlatMailbox &fm : mboxes) {
        if (standardFolderRank(fm.role, fm.name) >= 0) {
            continue;
        }
        if (fm.name.contains(QLatin1Char('.'))) {
            return QLatin1Char('.');
        }
    }
    return QChar();
}

QRect disclosureChevronRect(const QRect &rowRect, int depth, ThemeChoice theme, bool isDrawer) {
    const int baseLeft = (theme == ThemeChoice::UltraModern) ? 12 : (isDrawer ? 10 : 12);
    const int indentStep = (theme == ThemeChoice::UltraModern) ? 14 : 13;
    const int chevronW = 14;
    const int x = rowRect.left() + baseLeft + depth * indentStep;
    return QRect(x, rowRect.top(), chevronW, rowRect.height());
}

QString resolveAccountName(const QJsonObject &acc, qint64 accId) {
    const QJsonObject cfg = acc.value(QStringLiteral("config")).toObject();
    QString accName = cfg.value(QStringLiteral("account_name")).toString().trimmed();
    if (accName.isEmpty()) {
        accName = cfg.value(QStringLiteral("email")).toString().trimmed();
    }
    if (accName.isEmpty()) {
        accName = cfg.value(QStringLiteral("display_name")).toString().trimmed();
    }
    if (accName.isEmpty()) {
        accName = acc.value(QStringLiteral("account_name")).toString().trimmed();
    }
    if (accName.isEmpty()) {
        accName = acc.value(QStringLiteral("name")).toString().trimmed();
    }
    if (accName.isEmpty()) {
        accName = acc.value(QStringLiteral("label")).toString().trimmed();
    }
    if (accName.isEmpty()) {
        accName = acc.value(QStringLiteral("displayName")).toString().trimmed();
    }
    if (accName.isEmpty()) {
        accName = acc.value(QStringLiteral("display_name")).toString().trimmed();
    }
    if (accName.isEmpty()) {
        accName = acc.value(QStringLiteral("email")).toString().trimmed();
    }
    if (accName.isEmpty()) {
        accName = QStringLiteral("Account %1").arg(accId);
    }
    return accName;
}

FolderIconId resolveFolderIcon(const QString &role, const QString &name) {
    const QString r = role.trimmed().toLower();
    const QString n = name.trimmed().toLower();
    if (r == QLatin1String("inbox") || n == QLatin1String("inbox")) {
        return FolderIconId::Inbox;
    }
    if (r == QLatin1String("drafts") || n == QLatin1String("drafts")) {
        return FolderIconId::Drafts;
    }
    if (r == QLatin1String("sent") || n == QLatin1String("sent") || n == QLatin1String("sent mail")) {
        return FolderIconId::Sent;
    }
    if (r == QLatin1String("archive") || n == QLatin1String("archive") || n == QLatin1String("all mail")) {
        return FolderIconId::Archive;
    }
    if (r == QLatin1String("junk") || r == QLatin1String("spam") || n == QLatin1String("junk") || n == QLatin1String("spam")) {
        return FolderIconId::Junk;
    }
    if (r == QLatin1String("trash") || r == QLatin1String("bin") || n == QLatin1String("trash") || n == QLatin1String("deleted")) {
        return FolderIconId::Trash;
    }
    return FolderIconId::Custom;
}

class MailboxItemDelegate : public QStyledItemDelegate {
public:
    explicit MailboxItemDelegate(QTreeWidget *tree, bool isDrawer, QObject *parent = nullptr)
        : QStyledItemDelegate(parent), m_tree(tree), m_isDrawer(isDrawer) {}

    void setPaneActive(bool active) { m_paneActive = active; }

    QSize sizeHint(const QStyleOptionViewItem &option, const QModelIndex &index) const override {
        const auto &settings = ThemeManager::instance().settings();
        const bool isHeader = index.data(RoleIsHeader).toBool();
        if (isHeader) {
            const qreal hdrPt = qMax(9.5, settings.sidebarTextSize - 1.5);
            int h = qMax(22, qRound(hdrPt) + 12);
            if (settings.theme == ThemeChoice::UltraModern && !m_isDrawer) {
                h += 4;
            }
            return QSize(option.rect.width(), h);
        }
        int rowH = qMax(settings.sidebarTextSize + 11, settings.sidebarIconSize + 9);
        if (settings.theme == ThemeChoice::UltraModern && !m_isDrawer) {
            rowH += 4;
        }
        return QSize(option.rect.width(), rowH);
    }

    void paint(QPainter *painter,
               const QStyleOptionViewItem &option,
               const QModelIndex &index) const override {
        painter->save();
        painter->setRenderHint(QPainter::Antialiasing, true);
        painter->setRenderHint(QPainter::TextAntialiasing, true);

        const auto &settings = ThemeManager::instance().settings();
        const bool dark = ThemeManager::instance().isDark();
        const ColorTokens tokens = colorTokens(settings.theme, dark);
        const bool isHeader = index.data(RoleIsHeader).toBool();
        const QRect r = option.rect;

        if (isHeader) {
            const QString title = index.data(Qt::DisplayRole).toString();
            const QTreeWidgetItem *item = m_tree->itemFromIndex(index);
            const bool expanded = item ? item->isExpanded() : true;

            QFont f = option.font;
            f.setPointSizeF(qMax(9.5, settings.sidebarTextSize - 1.5));
            f.setWeight((settings.theme == ThemeChoice::UltraModern) ? QFont::DemiBold : QFont::Bold);
            f.setLetterSpacing(QFont::PercentageSpacing, 104.0);
            painter->setFont(f);
            painter->setPen(tokens.sidebarHdr);

            const int leftPad = (settings.theme == ThemeChoice::UltraModern) ? 14 : (m_isDrawer ? 8 : 12);
            const QString chevron = expanded ? QStringLiteral("▾") : QStringLiteral("▸");
            if (settings.theme == ThemeChoice::UltraModern) {
                QRect textRect = r.adjusted(leftPad, 2, -16, 0);
                painter->drawText(textRect, Qt::AlignLeft | Qt::AlignVCenter, title);
                painter->drawText(r.adjusted(leftPad, 2, -14, 0), Qt::AlignRight | Qt::AlignVCenter, chevron);
            } else {
                const QRect textRect = r.adjusted(leftPad, 2, -8, 0);
                painter->drawText(textRect, Qt::AlignLeft | Qt::AlignVCenter,
                                  QStringLiteral("%1 %2").arg(chevron, title));
            }
            painter->restore();
            return;
        }

        const bool selected = (option.state & QStyle::State_Selected) != 0;
        const bool hovered = (option.state & QStyle::State_MouseOver) != 0;
        const QString name = index.data(RoleMailboxName).toString();
        const QString displayText = index.data(Qt::DisplayRole).toString().isEmpty()
                                      ? name
                                      : index.data(Qt::DisplayRole).toString();
        const QString role = index.data(RoleMailboxRole).toString();
        const quint64 unread = index.data(RoleUnreadCount).toULongLong();
        const bool isFavoriteRow = index.data(RoleIsFavoriteRow).toBool();
        const int depth = index.data(RoleDepth).toInt();
        const QTreeWidgetItem *item = m_tree->itemFromIndex(index);
        const bool hasChildren = item && item->childCount() > 0;
        const bool expanded = item ? item->isExpanded() : true;

        // Selection / hover background
        QRect bgRect = r;
        if (settings.theme == ThemeChoice::UltraModern) {
            bgRect = r.adjusted(6, 1, -6, -1);
            if (selected) {
                painter->setPen(Qt::NoPen);
                painter->setBrush(m_paneActive ? tokens.activeSel : tokens.inactiveSel);
                painter->drawRoundedRect(bgRect, 8.0, 8.0);
            } else if (hovered) {
                QColor hoverCol = dark ? QColor(255, 255, 255, 16) : QColor(0, 0, 0, 12);
                painter->setPen(Qt::NoPen);
                painter->setBrush(hoverCol);
                painter->drawRoundedRect(bgRect, 8.0, 8.0);
            }
        } else {
            if (selected) {
                if (m_paneActive) {
                    QLinearGradient grad(r.topLeft(), r.bottomLeft());
                    grad.setColorAt(0.0, tokens.activeSelTop);
                    grad.setColorAt(1.0, tokens.activeSel);
                    painter->fillRect(r, grad);
                } else {
                    painter->fillRect(r, tokens.inactiveSel);
                }
            } else if (hovered) {
                QColor hoverCol = dark ? QColor(255, 255, 255, 14) : QColor(0, 0, 0, 10);
                painter->fillRect(r, hoverCol);
            }
        }

        // Disclosure chevron & icon
        int iconLeft = 0;
        if (isFavoriteRow) {
            const int leftPad = (settings.theme == ThemeChoice::UltraModern) ? 16 : (m_isDrawer ? 16 : 18);
            iconLeft = r.left() + leftPad;
        } else {
            const QRect chevRect = disclosureChevronRect(r, depth, settings.theme, m_isDrawer);
            if (hasChildren) {
                const QPointF c = chevRect.center();
                QPainterPath path;
                if (expanded) {
                    path.moveTo(c.x() - 3.2, c.y() - 1.6);
                    path.lineTo(c.x(), c.y() + 2.0);
                    path.lineTo(c.x() + 3.2, c.y() - 1.6);
                } else {
                    path.moveTo(c.x() - 1.6, c.y() - 3.2);
                    path.lineTo(c.x() + 2.0, c.y());
                    path.lineTo(c.x() - 1.6, c.y() + 3.2);
                }
                const QColor chevColor = (selected && m_paneActive) ? tokens.activeSelFg
                                       : selected ? tokens.inactiveSelFg
                                       : tokens.sidebarHdr;
                painter->setPen(QPen(chevColor, 1.5, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin));
                painter->setBrush(Qt::NoBrush);
                painter->drawPath(path);
            }
            iconLeft = chevRect.right() + 2;
        }

        const int iconSize = settings.sidebarIconSize;
        const QRect iconRect(iconLeft,
                             r.top() + (r.height() - iconSize) / 2,
                             iconSize,
                             iconSize);
        if (role == QLatin1String("flagged")) {
            const QIcon icon = IconSet::flagSmallIcon(iconSize);
            icon.paint(painter, iconRect, Qt::AlignCenter);
        } else {
            const FolderIconId fid = resolveFolderIcon(role, name);
            const qint64 mbId = index.data(RoleMailboxId).toLongLong();
            const QString customColor = (fid == FolderIconId::Custom)
                                            ? ThemeManager::instance().customFolderColor(mbId)
                                            : QString();
            const QIcon icon = IconSet::folderIcon(fid, settings.theme, dark, name, iconSize, settings.folderIcons, customColor);
            icon.paint(painter, iconRect, Qt::AlignCenter);
        }

        // Text color
        QColor textColor = tokens.text;
        if (selected) {
            textColor = m_paneActive ? tokens.activeSelFg : tokens.inactiveSelFg;
        }

        // Unread badge metrics
        int rightReserved = (settings.theme == ThemeChoice::UltraModern) ? 16 : 10;
        QRect badgeRect;
        QString unreadText;
        if (unread > 0) {
            unreadText = QString::number(unread);
            QFont bf = option.font;
            bf.setPointSizeF(qMax(9.5, settings.sidebarTextSize - 2.0));
            bf.setWeight((settings.theme == ThemeChoice::UltraModern) ? QFont::DemiBold : QFont::Bold);
            const QFontMetrics bfm(bf);
            const int tw = bfm.horizontalAdvance(unreadText);

            if (settings.unreadCountStyle == UnreadCountStyle::Pills) {
                const int bw = qMax(20, tw + 12);
                const int bh = qMax(16, settings.sidebarTextSize + 4);
                badgeRect = QRect(r.right() - rightReserved - bw,
                                  r.top() + (r.height() - bh) / 2,
                                  bw,
                                  bh);
                rightReserved += bw + 8;

                QColor pillBg = tokens.pillBg;
                QColor pillFg = tokens.pillFg;
                if (selected && m_paneActive) {
                    pillBg = QColor(255, 255, 255, 225);
                    pillFg = tokens.activeSel;
                }
                painter->setPen(Qt::NoPen);
                painter->setBrush(pillBg);
                painter->drawRoundedRect(badgeRect, bh / 2.0, bh / 2.0);
                painter->setFont(bf);
                painter->setPen(pillFg);
                painter->drawText(badgeRect, Qt::AlignCenter, unreadText);
            } else {
                const int bw = tw + 4;
                badgeRect = QRect(r.right() - rightReserved - bw,
                                  r.top(),
                                  bw,
                                  r.height());
                rightReserved += bw + 8;

                painter->setFont(bf);
                painter->setPen(selected && m_paneActive ? tokens.activeSelFg : tokens.dim);
                painter->drawText(badgeRect, Qt::AlignRight | Qt::AlignVCenter, unreadText);
            }
        }

        // Folder name
        QFont f = option.font;
        f.setPointSizeF(static_cast<qreal>(settings.sidebarTextSize));
        if (selected) {
            f.setWeight(QFont::DemiBold);
        } else {
            f.setWeight(QFont::Normal);
        }
        painter->setFont(f);
        painter->setPen(textColor);

        const int textLeft = iconRect.right() + ((settings.theme == ThemeChoice::UltraModern) ? 9 : 7);
        const QRect textRect(textLeft, r.top(), r.right() - rightReserved - textLeft, r.height());
        const QString elided = painter->fontMetrics().elidedText(displayText, Qt::ElideRight, textRect.width());
        painter->drawText(textRect, Qt::AlignLeft | Qt::AlignVCenter, elided);

        painter->restore();
    }

private:
    QTreeWidget *m_tree = nullptr;
    bool m_isDrawer = false;
    bool m_paneActive = false;
};

} // namespace

MailboxSidebar::MailboxSidebar(bool isDrawer, QWidget *parent)
    : QWidget(parent), m_isDrawer(isDrawer) {
    auto *layout = new QVBoxLayout(this);
    layout->setContentsMargins(0, 0, 0, 0);
    layout->setSpacing(0);

    m_tree = new QTreeWidget(this);
    m_tree->setHeaderHidden(true);
    m_tree->setIndentation(0);
    m_tree->setRootIsDecorated(false);
    m_tree->setUniformRowHeights(false);
    m_tree->setAnimated(false);
    m_tree->setExpandsOnDoubleClick(false);
    m_tree->setFrameShape(QFrame::NoFrame);
    m_tree->setSelectionMode(QAbstractItemView::SingleSelection);
    m_tree->setSelectionBehavior(QAbstractItemView::SelectRows);
    m_tree->setHorizontalScrollBarPolicy(Qt::ScrollBarAlwaysOff);
    m_tree->setVerticalScrollBarPolicy(Qt::ScrollBarAlwaysOn);
    m_tree->setMouseTracking(true);
    m_tree->viewport()->setMouseTracking(true);
    m_tree->setContextMenuPolicy(Qt::CustomContextMenu);

    m_scrollBar = new PosthutchScrollBar(Qt::Vertical, m_tree);
    m_scrollBar->setPaneActive(false);
    m_tree->setVerticalScrollBar(m_scrollBar);

    auto *delegate = new MailboxItemDelegate(m_tree, m_isDrawer, m_tree);
    m_tree->setItemDelegate(delegate);

    m_tree->installEventFilter(this);
    m_tree->viewport()->installEventFilter(this);

    connect(m_tree, &QTreeWidget::currentItemChanged,
            this, &MailboxSidebar::onCurrentItemChanged);
    connect(m_tree, &QTreeWidget::itemClicked,
            this, &MailboxSidebar::onItemClicked);
    connect(m_tree, &QTreeWidget::itemDoubleClicked,
            this, &MailboxSidebar::onItemDoubleClicked);
    connect(m_tree, &QTreeWidget::customContextMenuRequested,
            this, &MailboxSidebar::onCustomContextMenuRequested);
    connect(&ThemeManager::instance(), &ThemeManager::appearanceChanged,
            this, [this]() {
                if (m_usingSampleData || !m_accounts.isEmpty()) {
                    rebuildTree(true);
                }
                rebuildIconsAndMetrics();
            });

    loadCollapsedFolders();
    layout->addWidget(m_tree);
    applyTheme();
}

void MailboxSidebar::setPaneActive(bool active) {
    m_paneActive = active;
    if (m_scrollBar) {
        m_scrollBar->setPaneActive(active);
    }
    if (auto *delegate = dynamic_cast<MailboxItemDelegate *>(m_tree->itemDelegate())) {
        delegate->setPaneActive(active);
    }
    m_tree->viewport()->update();
}

void MailboxSidebar::setAccountsAndMailboxes(const QJsonArray &accounts,
                                             const QHash<qint64, QJsonArray> &mailboxesByAccount) {
    m_usingSampleData = false;
    m_accounts = accounts;
    m_mailboxesByAccount = mailboxesByAccount;
    rebuildTree(false);
}

void MailboxSidebar::setSmartMailboxes(const QJsonArray &smartMailboxes) {
    quint64 flaggedTotal = 0;
    for (const QJsonValue &v : smartMailboxes) {
        const QJsonObject obj = v.toObject();
        if (obj.value(QStringLiteral("kind")).toString() == QLatin1String("flagged")) {
            flaggedTotal = obj.value(QStringLiteral("total")).toVariant().toULongLong();
            break;
        }
    }
    m_flaggedTotal = flaggedTotal;
    rebuildTree(true);
}

void MailboxSidebar::setSampleData(bool multiAccount) {
    m_usingSampleData = true;
    m_sampleMultiAccount = multiAccount;
    m_accounts = QJsonArray();
    m_mailboxesByAccount.clear();
    m_flaggedTotal = 2;
    rebuildTree(false);
}

void MailboxSidebar::rebuildTree(bool preserveSelection) {
    const qint64 prevMailboxId = m_selectedMailboxId;
    const bool prevInFavorites = m_selectedInFavorites;

    m_suppressSelectionSignal = true;
    m_tree->clear();

    QVector<QPair<QString, qint64>> accountHeaders; // (displayName, accountId)
    QHash<qint64, QVector<FlatMailbox>> grouped;
    QHash<qint64, FlatMailbox> byMailboxId;
    QHash<QString, int> nameCounts;

    if (m_usingSampleData) {
        auto pushSample = [&](qint64 accId, const QString &accName, qint64 mbId,
                              const QString &name, const QString &role, quint64 unread) {
            FlatMailbox fm{accId, accName, mbId, name, role, unread};
            grouped[accId].append(fm);
            byMailboxId.insert(mbId, fm);
            nameCounts[name.trimmed().toLower()] += 1;
        };

        accountHeaders.append({QStringLiteral("Home"), 1});
        pushSample(1, QStringLiteral("Home"), 101, QStringLiteral("INBOX"), QStringLiteral("inbox"), 3);
        pushSample(1, QStringLiteral("Home"), 102, QStringLiteral("Drafts"), QStringLiteral("drafts"), 0);
        pushSample(1, QStringLiteral("Home"), 103, QStringLiteral("Sent"), QStringLiteral("sent"), 0);
        pushSample(1, QStringLiteral("Home"), 104, QStringLiteral("Archive"), QStringLiteral("archive"), 0);
        if (m_sampleMultiAccount) {
            pushSample(1, QStringLiteral("Home"), 105, QStringLiteral("Trash"), QStringLiteral("trash"), 0);
            pushSample(1, QStringLiteral("Home"), 106, QStringLiteral("Family"), QString(), 0);
            pushSample(1, QStringLiteral("Home"), 107, QStringLiteral("Receipts"), QString(), 0);

            accountHeaders.append({QStringLiteral("Work"), 2});
            pushSample(2, QStringLiteral("Work"), 201, QStringLiteral("INBOX"), QStringLiteral("inbox"), 3);
            pushSample(2, QStringLiteral("Work"), 202, QStringLiteral("Drafts"), QStringLiteral("drafts"), 0);
            pushSample(2, QStringLiteral("Work"), 203, QStringLiteral("Sent"), QStringLiteral("sent"), 0);
            pushSample(2, QStringLiteral("Work"), 204, QStringLiteral("Archive"), QStringLiteral("archive"), 0);
            pushSample(2, QStringLiteral("Work"), 205, QStringLiteral("Trash"), QStringLiteral("trash"), 0);
            pushSample(2, QStringLiteral("Work"), 206, QStringLiteral("Family"), QString(), 0);
            pushSample(2, QStringLiteral("Work"), 207, QStringLiteral("Receipts"), QString(), 0);
        } else {
            pushSample(1, QStringLiteral("Home"), 105, QStringLiteral("Junk"), QStringLiteral("junk"), 12);
            pushSample(1, QStringLiteral("Home"), 106, QStringLiteral("Trash"), QStringLiteral("trash"), 0);

            accountHeaders.append({QStringLiteral("Folders"), -1});
            pushSample(1, QStringLiteral("Folders"), 111, QStringLiteral("Family"), QString(), 0);
            pushSample(1, QStringLiteral("Folders"), 112, QStringLiteral("Newsletters"), QString(), 0);
            pushSample(1, QStringLiteral("Folders"), 113, QStringLiteral("Old Mail"), QString(), 0);
            pushSample(1, QStringLiteral("Folders"), 114, QStringLiteral("Projects"), QString(), 0);
            pushSample(1, QStringLiteral("Folders"), 115, QStringLiteral("Receipts"), QString(), 0);
            pushSample(1, QStringLiteral("Folders"), 116, QStringLiteral("School"), QString(), 0);
            pushSample(1, QStringLiteral("Folders"), 117, QStringLiteral("Travel"), QString(), 0);
        }
    } else {
        for (const QJsonValue &accVal : m_accounts) {
            const QJsonObject acc = accVal.toObject();
            const qint64 accId = acc.value(QStringLiteral("id")).toVariant().toLongLong();
            const QString accName = resolveAccountName(acc, accId);
            accountHeaders.append({accName, accId});

            const QJsonArray mboxes = m_mailboxesByAccount.value(accId);
            for (const QJsonValue &mbVal : mboxes) {
                const QJsonObject mb = mbVal.toObject();
                const qint64 mbId = mb.value(QStringLiteral("id")).toVariant().toLongLong();
                QString mbName = mb.value(QStringLiteral("name")).toString();
                if (mbName.isEmpty()) {
                    mbName = mb.value(QStringLiteral("displayName")).toString();
                }
                if (mbName.isEmpty()) {
                    mbName = mb.value(QStringLiteral("display_name")).toString();
                }
                QString role = mb.value(QStringLiteral("role")).toString();
                if (role.isEmpty()) {
                    role = mb.value(QStringLiteral("specialUse")).toString();
                }
                if (role.isEmpty()) {
                    role = mb.value(QStringLiteral("special_use")).toString();
                }
                quint64 unread = 0;
                if (mb.contains(QStringLiteral("unread"))) {
                    unread = mb.value(QStringLiteral("unread")).toVariant().toULongLong();
                } else if (mb.contains(QStringLiteral("unreadCount"))) {
                    unread = mb.value(QStringLiteral("unreadCount")).toVariant().toULongLong();
                } else if (mb.contains(QStringLiteral("unread_count"))) {
                    unread = mb.value(QStringLiteral("unread_count")).toVariant().toULongLong();
                }

                FlatMailbox fm{accId, accName, mbId, mbName, role, unread};
                grouped[accId].append(fm);
                byMailboxId.insert(mbId, fm);
                nameCounts[mbName.trimmed().toLower()] += 1;
            }
        }
    }

    QTreeWidgetItem *preservedItem = nullptr;
    QTreeWidgetItem *preservedFallback = nullptr;
    QTreeWidgetItem *firstInbox = nullptr;
    QTreeWidgetItem *firstMailbox = nullptr;

    // Favorite folders section above the account list
    const auto &settings = ThemeManager::instance().settings();
    if (settings.showFavorites && !settings.favoriteMailboxIds.isEmpty()) {
        QVector<FlatMailbox> favRows;
        for (qint64 favId : settings.favoriteMailboxIds) {
            if (byMailboxId.contains(favId)) {
                favRows.append(byMailboxId.value(favId));
            }
        }
        if (!favRows.isEmpty()) {
            QTreeWidgetItem *favHdr = addSectionHeader(QStringLiteral("FAVORITES"), -1);
            for (const FlatMailbox &fm : favRows) {
                QString disp = fm.name;
                if (nameCounts.value(fm.name.trimmed().toLower()) > 1 && !fm.accountName.isEmpty()) {
                    disp = QStringLiteral("%1 — %2").arg(fm.name, fm.accountName);
                }
                QTreeWidgetItem *row = addMailboxRow(favHdr, fm.accountId, fm.mailboxId,
                                                     fm.name, fm.role, fm.unread, disp, true);
                if (preserveSelection && fm.mailboxId == prevMailboxId) {
                    if (prevInFavorites) {
                        preservedItem = row;
                    } else if (!preservedFallback) {
                        preservedFallback = row;
                    }
                }
                if (!firstMailbox) {
                    firstMailbox = row;
                }
                if (!firstInbox && resolveFolderIcon(fm.role, fm.name) == FolderIconId::Inbox) {
                    firstInbox = row;
                }
            }
            favHdr->setExpanded(true);
        }
    }

    // Smart Mailboxes section immediately below Favorites
    {
        QTreeWidgetItem *smartHdr = addSectionHeader(tr("SMART MAILBOXES"), -1);
        QTreeWidgetItem *flaggedRow = addMailboxRow(smartHdr,
                                                    -1,
                                                    kSmartFlaggedMailboxId,
                                                    QStringLiteral("Flagged"),
                                                    QStringLiteral("flagged"),
                                                    m_flaggedTotal,
                                                    tr("Flagged"),
                                                    true);
        if (preserveSelection && prevMailboxId == kSmartFlaggedMailboxId) {
            preservedItem = flaggedRow;
        }
        smartHdr->setExpanded(true);
    }

    auto populateAccountTree = [&](QTreeWidgetItem *hdr, qint64 sectionAccId, const QVector<FlatMailbox> &mboxes) {
        const QChar delim = detectHierarchyDelimiter(mboxes);
        FolderNode root;

        for (const FlatMailbox &fm : mboxes) {
            if (fm.name.isEmpty()) {
                continue;
            }
            QStringList parts;
            if (!delim.isNull()) {
                parts = fm.name.split(delim, Qt::SkipEmptyParts);
            }
            if (parts.isEmpty()) {
                parts.append(fm.name);
            }

            FolderNode *cur = &root;
            QString runningPath;
            for (int i = 0; i < parts.size(); ++i) {
                const QString &seg = parts.at(i);
                const QString segKey = seg.toLower();
                if (!runningPath.isEmpty()) {
                    runningPath.append(delim);
                }
                runningPath.append(seg);

                FolderNode *next = cur->childMap.value(segKey, nullptr);
                if (!next) {
                    next = new FolderNode();
                    next->leafName = seg;
                    next->fullPath = runningPath;
                    cur->children.append(next);
                    cur->childMap.insert(segKey, next);
                }
                cur = next;
            }
            cur->hasMailbox = true;
            cur->mailbox = fm;
            cur->fullPath = fm.name;
            cur->leafName = parts.last();
        }

        std::function<void(FolderNode *, int)> sortChildren = [&](FolderNode *node, int depth) {
            std::sort(node->children.begin(), node->children.end(),
                      [depth](const FolderNode *a, const FolderNode *b) {
                          if (depth == 0) {
                              const int ra = a->hasMailbox ? standardFolderRank(a->mailbox.role, a->mailbox.name) : -1;
                              const int rb = b->hasMailbox ? standardFolderRank(b->mailbox.role, b->mailbox.name) : -1;
                              if (ra >= 0 && rb >= 0 && ra != rb) {
                                  return ra < rb;
                              }
                              if (ra >= 0 && rb < 0) {
                                  return true;
                              }
                              if (ra < 0 && rb >= 0) {
                                  return false;
                              }
                          }
                          const int cmp = QString::compare(a->leafName, b->leafName, Qt::CaseInsensitive);
                          if (cmp != 0) {
                              return cmp < 0;
                          }
                          return a->fullPath < b->fullPath;
                      });
            for (FolderNode *child : node->children) {
                sortChildren(child, depth + 1);
            }
        };
        sortChildren(&root, 0);

        std::function<void(QTreeWidgetItem *, const FolderNode *, int)> emitChildren =
            [&](QTreeWidgetItem *parentItem, const FolderNode *node, int depth) {
                for (const FolderNode *child : node->children) {
                    const qint64 rowAccId = child->hasMailbox ? child->mailbox.accountId : sectionAccId;
                    const qint64 rowMbId = child->hasMailbox ? child->mailbox.mailboxId : -1;
                    const QString rowName = child->hasMailbox ? child->mailbox.name : child->fullPath;
                    const QString rowRole = child->hasMailbox ? child->mailbox.role : QString();
                    const quint64 rowUnread = child->hasMailbox ? child->mailbox.unread : 0;

                    QTreeWidgetItem *row = addMailboxRow(parentItem,
                                                         rowAccId,
                                                         rowMbId,
                                                         rowName,
                                                         rowRole,
                                                         rowUnread,
                                                         child->leafName,
                                                         false,
                                                         depth,
                                                         !child->hasMailbox);
                    if (child->hasMailbox) {
                        if (preserveSelection && child->mailbox.mailboxId == prevMailboxId) {
                            if (!prevInFavorites) {
                                preservedItem = row;
                            } else if (!preservedFallback) {
                                preservedFallback = row;
                            }
                        }
                        if (!firstMailbox) {
                            firstMailbox = row;
                        }
                        if (!firstInbox && resolveFolderIcon(child->mailbox.role, child->mailbox.name) == FolderIconId::Inbox) {
                            firstInbox = row;
                        }
                    }

                    if (!child->children.isEmpty()) {
                        emitChildren(row, child, depth + 1);
                        const QString key = folderCollapseKey(rowAccId, child->fullPath);
                        row->setExpanded(!m_collapsedFolders.contains(key));
                    }
                }
            };
        emitChildren(hdr, &root, 0);
    };

    for (const auto &ah : accountHeaders) {
        const QString &accName = ah.first;
        const qint64 accId = ah.second;
        QTreeWidgetItem *hdr = addSectionHeader(accName.toUpper(), accId);

        if (m_usingSampleData && !m_sampleMultiAccount && accId == -1) {
            QVector<FlatMailbox> customFolders;
            for (const FlatMailbox &fm : grouped.value(1)) {
                if (fm.mailboxId >= 111) {
                    customFolders.append(fm);
                }
            }
            populateAccountTree(hdr, 1, customFolders);
        } else {
            populateAccountTree(hdr, accId, grouped.value(accId));
        }
        hdr->setExpanded(true);
    }

    QTreeWidgetItem *toSelect = preservedItem ? preservedItem
                              : preservedFallback ? preservedFallback
                              : firstInbox ? firstInbox
                              : firstMailbox;
    if (toSelect) {
        m_tree->setCurrentItem(toSelect);
        m_selectedAccountId = toSelect->data(0, RoleAccountId).toLongLong();
        m_selectedMailboxId = toSelect->data(0, RoleMailboxId).toLongLong();
        m_selectedInFavorites = toSelect->data(0, RoleIsFavoriteRow).toBool();
        m_selectedMailboxName = toSelect->data(0, RoleMailboxName).toString();
        m_selectedMailboxUnread = toSelect->data(0, RoleUnreadCount).toULongLong();
    } else {
        m_selectedAccountId = -1;
        m_selectedMailboxId = -1;
        m_selectedInFavorites = false;
        m_selectedMailboxName.clear();
        m_selectedMailboxUnread = 0;
    }

    m_suppressSelectionSignal = false;
    m_tree->viewport()->update();
}

void MailboxSidebar::applyTheme() {
    const auto &settings = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens tokens = colorTokens(settings.theme, dark);

    const QString bgHex = tokens.sidebarBg.name(QColor::HexRgb);
    m_tree->setStyleSheet(QStringLiteral(
        "QTreeWidget { background: %1; border: none; outline: 0; padding-top: 4px; }"
        "QTreeWidget::item { background: transparent; border: none; }"
    ).arg(bgHex));

    setStyleSheet(QStringLiteral("MailboxSidebar { background: %1; }").arg(bgHex));

    if (m_scrollBar) {
        m_scrollBar->setPaneActive(m_paneActive);
        m_scrollBar->update();
    }
    rebuildIconsAndMetrics();
}

qint64 MailboxSidebar::selectedMailboxId() const {
    return m_selectedMailboxId;
}

qint64 MailboxSidebar::selectedAccountId() const {
    return m_selectedAccountId;
}

QString MailboxSidebar::selectedMailboxName() const {
    return m_selectedMailboxName;
}

quint64 MailboxSidebar::selectedMailboxUnread() const {
    return m_selectedMailboxUnread;
}

bool MailboxSidebar::eventFilter(QObject *watched, QEvent *event) {
    if (watched == m_tree || watched == m_tree->viewport()) {
        if (event->type() == QEvent::FocusIn) {
            emit paneFocused();
        } else if (event->type() == QEvent::MouseButtonPress) {
            emit paneFocused();
            if (watched == m_tree->viewport()) {
                auto *me = static_cast<QMouseEvent *>(event);
                if (me->button() == Qt::LeftButton) {
                    QTreeWidgetItem *item = m_tree->itemAt(me->pos());
                    if (item && !item->data(0, RoleIsHeader).toBool()
                        && !item->data(0, RoleIsFavoriteRow).toBool()
                        && item->childCount() > 0) {
                        const auto &settings = ThemeManager::instance().settings();
                        const QRect itemRect = m_tree->visualItemRect(item);
                        const int depth = item->data(0, RoleDepth).toInt();
                        const QRect chevHit = disclosureChevronRect(itemRect, depth, settings.theme, m_isDrawer)
                                                  .adjusted(-4, 0, 4, 0);
                        if (chevHit.contains(me->pos())) {
                            toggleItemExpanded(item);
                            return true;
                        }
                    }
                }
            }
        }
    }
    return QWidget::eventFilter(watched, event);
}

void MailboxSidebar::loadCollapsedFolders() {
    QSettings settings;
    const QStringList list = settings.value(QStringLiteral("sidebar/collapsedFolders")).toStringList();
    m_collapsedFolders = QSet<QString>(list.begin(), list.end());
}

void MailboxSidebar::saveCollapsedFolders() const {
    QSettings settings;
    QStringList list(m_collapsedFolders.begin(), m_collapsedFolders.end());
    list.sort();
    settings.setValue(QStringLiteral("sidebar/collapsedFolders"), list);
}

QString MailboxSidebar::folderCollapseKey(qint64 accountId, const QString &fullPath) const {
    return QStringLiteral("%1:%2").arg(accountId).arg(fullPath);
}

void MailboxSidebar::toggleItemExpanded(QTreeWidgetItem *item) {
    if (!item) {
        return;
    }
    const bool newExpanded = !item->isExpanded();
    item->setExpanded(newExpanded);
    if (!item->data(0, RoleIsHeader).toBool()) {
        const qint64 accId = item->data(0, RoleAccountId).toLongLong();
        const QString fullPath = item->data(0, RoleFullPath).toString();
        if (!fullPath.isEmpty()) {
            const QString key = folderCollapseKey(accId, fullPath);
            if (newExpanded) {
                m_collapsedFolders.remove(key);
            } else {
                m_collapsedFolders.insert(key);
            }
            saveCollapsedFolders();
        }
    }
    m_tree->viewport()->update();
}

void MailboxSidebar::rebuildIconsAndMetrics() {
    m_tree->doItemsLayout();
    m_tree->viewport()->update();
}

void MailboxSidebar::onCurrentItemChanged(QTreeWidgetItem *current, QTreeWidgetItem *previous) {
    Q_UNUSED(previous);
    if (!current || current->data(0, RoleIsHeader).toBool()
        || current->data(0, RoleIsContainer).toBool()) {
        return;
    }
    m_selectedAccountId = current->data(0, RoleAccountId).toLongLong();
    m_selectedMailboxId = current->data(0, RoleMailboxId).toLongLong();
    m_selectedInFavorites = current->data(0, RoleIsFavoriteRow).toBool();
    m_selectedMailboxName = current->data(0, RoleMailboxName).toString();
    m_selectedMailboxUnread = current->data(0, RoleUnreadCount).toULongLong();

    if (!m_suppressSelectionSignal) {
        emit mailboxSelected(m_selectedAccountId, m_selectedMailboxId,
                             m_selectedMailboxName, m_selectedMailboxUnread);
    }
}

void MailboxSidebar::onItemClicked(QTreeWidgetItem *item, int column) {
    Q_UNUSED(column);
    if (!item) {
        return;
    }
    if (item->data(0, RoleIsHeader).toBool()) {
        toggleItemExpanded(item);
        return;
    }
    if (item->data(0, RoleIsContainer).toBool()) {
        emit paneFocused();
        toggleItemExpanded(item);
        return;
    }
    emit paneFocused();

    const qint64 accId = item->data(0, RoleAccountId).toLongLong();
    const qint64 mbId = item->data(0, RoleMailboxId).toLongLong();
    const bool inFav = item->data(0, RoleIsFavoriteRow).toBool();
    const QString mbName = item->data(0, RoleMailboxName).toString();
    const quint64 unread = item->data(0, RoleUnreadCount).toULongLong();

    const bool changed = (m_tree->currentItem() != item) || (m_selectedMailboxId != mbId);
    m_suppressSelectionSignal = true;
    m_tree->setCurrentItem(item);
    item->setSelected(true);
    m_suppressSelectionSignal = false;

    m_selectedAccountId = accId;
    m_selectedMailboxId = mbId;
    m_selectedInFavorites = inFav;
    m_selectedMailboxName = mbName;
    m_selectedMailboxUnread = unread;

    if (changed || m_isDrawer) {
        emit mailboxSelected(m_selectedAccountId, m_selectedMailboxId,
                             m_selectedMailboxName, m_selectedMailboxUnread);
    }
    m_tree->viewport()->update();
}

void MailboxSidebar::onItemDoubleClicked(QTreeWidgetItem *item, int column) {
    Q_UNUSED(column);
    if (!item || item->data(0, RoleIsHeader).toBool()
        || item->data(0, RoleIsFavoriteRow).toBool()) {
        return;
    }
    if (item->childCount() > 0) {
        toggleItemExpanded(item);
    }
}

void MailboxSidebar::onCustomContextMenuRequested(const QPoint &pos) {
    QTreeWidgetItem *item = m_tree->itemAt(pos);
    if (!item) {
        return;
    }
    const bool isHeader = item->data(0, RoleIsHeader).toBool();
    if (isHeader) {
        const qint64 accId = item->data(0, RoleAccountId).toLongLong();
        if (accId <= 0) {
            return;
        }
        QMenu menu(this);
        QAction *renameAct = menu.addAction(tr("Rename Account..."));
        QAction *syncAct = menu.addAction(tr("Sync Account"));
        QAction *chosen = menu.exec(m_tree->viewport()->mapToGlobal(pos));
        if (chosen == renameAct) {
            emit renameAccountRequested(accId);
        } else if (chosen == syncAct) {
            emit syncAccountRequested(accId);
        }
        return;
    }

    if (item->data(0, RoleIsContainer).toBool()) {
        QMenu menu(this);
        QAction *toggleAct = menu.addAction(item->isExpanded() ? tr("Collapse") : tr("Expand"));
        if (menu.exec(m_tree->viewport()->mapToGlobal(pos)) == toggleAct) {
            toggleItemExpanded(item);
        }
        return;
    }

    const qint64 accId = item->data(0, RoleAccountId).toLongLong();
    const qint64 mbId = item->data(0, RoleMailboxId).toLongLong();
    if (mbId == kSmartFlaggedMailboxId) {
        return;
    }
    const QString mbName = item->data(0, RoleMailboxName).toString();
    const QString roleLower = item->data(0, RoleMailboxRole).toString().trimmed().toLower();
    const QString nameLower = mbName.trimmed().toLower();
    const bool isFav = ThemeManager::instance().isFavoriteMailbox(mbId);

    QMenu menu(this);
    QAction *favAct = menu.addAction(isFav ? tr("Remove from Favorites") : tr("Add to Favorites"));

    const FolderIconId fid = resolveFolderIcon(roleLower, mbName);
    QMap<QAction *, QString> colorActions;
    QAction *customColorAct = nullptr;
    QAction *resetColorAct = nullptr;
    if (fid == FolderIconId::Custom) {
        menu.addSeparator();
        QMenu *colorMenu = menu.addMenu(tr("Folder Colour"));
        const QString currentHex = ThemeManager::instance().customFolderColor(mbId);

        struct Preset {
            const char *name;
            const char *hex;
        };
        static constexpr Preset kPresets[] = {
            { "Sky",      "#7bb3eb" },
            { "Manila",   "#e0be72" },
            { "Sage",     "#8ec282" },
            { "Teal",     "#6cc2bd" },
            { "Rose",     "#df92a8" },
            { "Lavender", "#9d98db" },
            { "Amber",    "#e6a85c" },
            { "Slate",    "#98a2b0" },
        };
        auto makeSwatchIcon = [](const QColor &c) {
            QPixmap pm(14, 14);
            pm.fill(Qt::transparent);
            QPainter p(&pm);
            p.setRenderHint(QPainter::Antialiasing, true);
            p.setBrush(c);
            p.setPen(QPen(QColor(0, 0, 0, 70), 1.0));
            p.drawEllipse(QRectF(1.5, 1.5, 11.0, 11.0));
            p.end();
            return QIcon(pm);
        };
        for (const auto &preset : kPresets) {
            const QString hex = QLatin1String(preset.hex);
            QAction *act = colorMenu->addAction(makeSwatchIcon(QColor(hex)), tr(preset.name));
            act->setCheckable(true);
            act->setChecked(currentHex == hex);
            colorActions.insert(act, hex);
        }
        colorMenu->addSeparator();
        customColorAct = colorMenu->addAction(tr("Custom Colour…"));
        resetColorAct = colorMenu->addAction(tr("Reset to Default"));
        resetColorAct->setEnabled(!currentHex.isEmpty());
    }

    QAction *emptyAct = nullptr;
    if (roleLower == QLatin1String("trash") ||
        nameLower == QLatin1String("trash") ||
        nameLower == QLatin1String("bin") ||
        nameLower == QLatin1String("deleted")) {
        menu.addSeparator();
        emptyAct = menu.addAction(tr("Empty Trash…"));
    } else if (roleLower == QLatin1String("junk") ||
               roleLower == QLatin1String("spam") ||
               nameLower == QLatin1String("spam") ||
               nameLower == QLatin1String("junk")) {
        menu.addSeparator();
        emptyAct = menu.addAction(tr("Empty Spam…"));
    }

    QAction *chosen = menu.exec(m_tree->viewport()->mapToGlobal(pos));
    if (chosen == favAct) {
        ThemeManager::instance().toggleFavoriteMailbox(mbId);
    } else if (colorActions.contains(chosen)) {
        ThemeManager::instance().setCustomFolderColor(mbId, colorActions.value(chosen));
    } else if (customColorAct && chosen == customColorAct) {
        const QString existing = ThemeManager::instance().customFolderColor(mbId);
        const QColor initial = existing.isEmpty() ? QColor(QStringLiteral("#7bb3eb")) : QColor(existing);
        const QColor picked = QColorDialog::getColor(initial, this, tr("Choose Folder Colour"));
        if (picked.isValid()) {
            ThemeManager::instance().setCustomFolderColor(mbId, picked.name(QColor::HexRgb));
        }
    } else if (resetColorAct && chosen == resetColorAct) {
        ThemeManager::instance().setCustomFolderColor(mbId, QString());
    } else if (emptyAct && chosen == emptyAct) {
        emit emptyMailboxRequested(accId, mbId, mbName);
    }
}

QTreeWidgetItem *MailboxSidebar::addSectionHeader(const QString &title, qint64 accountId) {
    auto *item = new QTreeWidgetItem(m_tree);
    item->setText(0, title);
    item->setData(0, RoleIsHeader, true);
    item->setData(0, RoleAccountId, accountId);
    item->setFlags(Qt::ItemIsEnabled);
    return item;
}

QTreeWidgetItem *MailboxSidebar::addMailboxRow(QTreeWidgetItem *parent,
                                               qint64 accountId,
                                               qint64 mailboxId,
                                               const QString &name,
                                               const QString &role,
                                               quint64 unread,
                                               const QString &displayName,
                                               bool isFavoriteRow,
                                               int depth,
                                               bool isContainer) {
    auto *item = new QTreeWidgetItem(parent);
    item->setText(0, displayName.isEmpty() ? name : displayName);
    item->setToolTip(0, name);
    item->setData(0, RoleIsHeader, false);
    item->setData(0, RoleAccountId, accountId);
    item->setData(0, RoleMailboxId, mailboxId);
    item->setData(0, RoleMailboxName, name);
    item->setData(0, RoleMailboxRole, role);
    item->setData(0, RoleUnreadCount, unread);
    item->setData(0, RoleIsFavoriteRow, isFavoriteRow);
    item->setData(0, RoleDepth, depth);
    item->setData(0, RoleFullPath, name);
    item->setData(0, RoleIsContainer, isContainer);
    item->setFlags(isContainer ? Qt::ItemIsEnabled : (Qt::ItemIsEnabled | Qt::ItemIsSelectable));
    return item;
}

} // namespace posthutch
