#include "MessageListView.h"

#include "../theme/Appearance.h"
#include "../theme/IconSet.h"
#include "../theme/Palette.h"
#include "../theme/PosthutchScrollBar.h"

#include <QAbstractTableModel>
#include <QAction>
#include <QDate>
#include <QDateTime>
#include <QEvent>
#include <QFontMetrics>
#include <QHeaderView>
#include <QItemSelectionModel>
#include <QKeyEvent>
#include <QLinearGradient>
#include <QMenu>
#include <QPainter>
#include <QPainterPath>
#include <QResizeEvent>
#include <QScrollBar>
#include <QSet>
#include <QSettings>
#include <QSignalBlocker>
#include <QStyledItemDelegate>
#include <QTableView>
#include <QTime>
#include <QVBoxLayout>
#include <algorithm>

namespace posthutch {

namespace {

enum Column {
    ColFlag = 0,
    ColStatus = 1,
    ColNumber = 2,
    ColFrom = 3,
    ColSubject = 4,
    ColDate = 5,
    ColSize = 6,
    ColAttachment = 7,
    ColCount = 8
};

const char *kSettingsColumnsCustomized = "messageList/columnsCustomized";
const char *kSettingsHeaderState = "messageList/headerState";

QString columnMenuTitle(int col) {
    switch (col) {
    case ColFlag:       return QStringLiteral("Flag");
    case ColStatus:     return QStringLiteral("Status");
    case ColNumber:     return QStringLiteral("Number");
    case ColFrom:       return QStringLiteral("From");
    case ColSubject:    return QStringLiteral("Subject");
    case ColDate:       return QStringLiteral("Date");
    case ColSize:       return QStringLiteral("Size");
    case ColAttachment: return QStringLiteral("Attachments");
    default:            return {};
    }
}

QString formatMessageSize(quint64 bytes) {
    if (bytes < 1000) {
        return QStringLiteral("%1 B").arg(bytes);
    }
    const double kb = bytes / 1000.0;
    if (kb < 1000.0) {
        if (kb < 10.0) {
            return QStringLiteral("%1 KB").arg(QString::number(kb, 'f', 1));
        }
        return QStringLiteral("%1 KB").arg(qRound(kb));
    }
    const double mb = kb / 1000.0;
    if (mb < 1000.0) {
        if (mb < 100.0) {
            return QStringLiteral("%1 MB").arg(QString::number(mb, 'f', 1));
        }
        return QStringLiteral("%1 MB").arg(qRound(mb));
    }
    const double gb = mb / 1000.0;
    return QStringLiteral("%1 GB").arg(QString::number(gb, 'f', 1));
}

void drawPaperclipIcon(QPainter *painter, const QRect &rect, const QColor &color) {
    painter->save();
    painter->setRenderHint(QPainter::Antialiasing, true);
    QPen pen(color, 1.25, Qt::SolidLine, Qt::RoundCap, Qt::RoundJoin);
    painter->setPen(pen);
    painter->setBrush(Qt::NoBrush);

    const qreal cx = rect.center().x();
    const qreal cy = rect.center().y();
    painter->translate(cx, cy);
    painter->rotate(-45.0);

    QPainterPath path;
    path.moveTo(-4.0, 1.5);
    path.lineTo(3.2, 1.5);
    path.arcTo(QRectF(1.2, -2.5, 4.0, 4.0), -90.0, 180.0);
    path.lineTo(-3.6, -2.5);
    path.arcTo(QRectF(-5.6, -2.5, 4.0, 4.0), 90.0, 180.0);
    path.lineTo(2.4, 0.2);
    path.arcTo(QRectF(1.4, -1.6, 2.0, 1.8), -90.0, 180.0);
    path.lineTo(-2.8, -1.6);

    painter->drawPath(path);
    painter->restore();
}

} // namespace

class MessageListModel : public QAbstractTableModel {
    Q_OBJECT

public:
    explicit MessageListModel(QObject *parent = nullptr) : QAbstractTableModel(parent) {}

    void setRows(const QVector<MessageRow> &rows) {
        beginResetModel();
        m_rows = rows;
        endResetModel();
    }

    void setShowRecipientColumn(bool showTo) {
        if (m_showRecipientColumn == showTo) {
            return;
        }
        m_showRecipientColumn = showTo;
        emit headerDataChanged(Qt::Horizontal, ColFrom, ColFrom);
        if (!m_rows.isEmpty()) {
            emit dataChanged(index(0, ColFrom), index(m_rows.size() - 1, ColFrom), {Qt::DisplayRole});
        }
    }

    bool showRecipientColumn() const { return m_showRecipientColumn; }

    const QVector<MessageRow> &rows() const { return m_rows; }

    const MessageRow *rowAt(int row) const {
        if (row < 0 || row >= m_rows.size()) {
            return nullptr;
        }
        return &m_rows[row];
    }

    int rowCount(const QModelIndex &parent = QModelIndex()) const override {
        if (parent.isValid()) {
            return 0;
        }
        return m_rows.size();
    }

    int columnCount(const QModelIndex &parent = QModelIndex()) const override {
        if (parent.isValid()) {
            return 0;
        }
        return ColCount;
    }

    QVariant data(const QModelIndex &index, int role = Qt::DisplayRole) const override {
        if (!index.isValid() || index.row() < 0 || index.row() >= m_rows.size()) {
            return {};
        }
        const MessageRow &r = m_rows[index.row()];
        if (role == Qt::DisplayRole) {
            switch (index.column()) {
            case ColNumber:
                return QString::number(r.number);
            case ColFrom:
                if (m_showRecipientColumn && !r.toDisplay.isEmpty()) {
                    return r.toDisplay;
                }
                return r.fromName.isEmpty() ? r.fromAddress : r.fromName;
            case ColSubject:
                return r.subject;
            case ColDate:
                return r.dateDisplay;
            case ColSize:
                return formatMessageSize(r.size);
            default:
                return {};
            }
        }
        if (role == Qt::UserRole) {
            return r.id;
        }
        return {};
    }

    QVariant headerData(int section, Qt::Orientation orientation, int role = Qt::DisplayRole) const override {
        if (orientation != Qt::Horizontal || role != Qt::DisplayRole) {
            return {};
        }
        switch (section) {
        case ColFlag:
            return QStringLiteral("⚑");
        case ColStatus:
            return QStringLiteral("●");
        case ColNumber:
            return QStringLiteral("#");
        case ColFrom:
            return m_showRecipientColumn ? QStringLiteral("To") : QStringLiteral("From");
        case ColSubject:
            return QStringLiteral("Subject");
        case ColDate:
            return QStringLiteral("Date");
        case ColSize:
            return QStringLiteral("Size");
        case ColAttachment:
            return QStringLiteral("Attachments");
        default:
            return {};
        }
    }

    void sort(int column, Qt::SortOrder order = Qt::AscendingOrder) override {
        if (m_rows.isEmpty()) {
            return;
        }
        layoutAboutToBeChanged();
        std::stable_sort(m_rows.begin(), m_rows.end(), [this, column, order](const MessageRow &a, const MessageRow &b) {
            bool less = false;
            switch (column) {
            case ColFlag:
                less = a.flagged < b.flagged;
                break;
            case ColStatus:
                less = a.seen < b.seen;
                break;
            case ColNumber:
                less = a.number < b.number;
                break;
            case ColFrom: {
                const QString af = (m_showRecipientColumn && !a.toDisplay.isEmpty())
                                       ? a.toDisplay
                                       : (a.fromName.isEmpty() ? a.fromAddress : a.fromName);
                const QString bf = (m_showRecipientColumn && !b.toDisplay.isEmpty())
                                       ? b.toDisplay
                                       : (b.fromName.isEmpty() ? b.fromAddress : b.fromName);
                less = af.compare(bf, Qt::CaseInsensitive) < 0;
                break;
            }
            case ColSubject:
                less = a.subject.compare(b.subject, Qt::CaseInsensitive) < 0;
                break;
            case ColSize:
                less = a.size < b.size;
                break;
            case ColAttachment:
                less = a.hasAttachments < b.hasAttachments;
                break;
            case ColDate:
            default:
                less = a.dateEpoch < b.dateEpoch;
                break;
            }
            return (order == Qt::AscendingOrder) ? less : !less;
        });
        layoutChanged();
    }

private:
    QVector<MessageRow> m_rows;
    bool m_showRecipientColumn = false;
};

class MessageListHeaderView : public QHeaderView {
public:
    explicit MessageListHeaderView(Qt::Orientation orientation, QWidget *parent = nullptr)
        : QHeaderView(orientation, parent) {
        setSectionsClickable(true);
        setHighlightSections(false);
        setDefaultAlignment(Qt::AlignLeft | Qt::AlignVCenter);
    }

    QSize sizeHint() const override {
        const auto &settings = ThemeManager::instance().settings();
        QSize s = QHeaderView::sizeHint();
        if (settings.theme == ThemeChoice::UltraModern) {
            s.setHeight(26);
        } else if (settings.theme == ThemeChoice::ModernFlat) {
            s.setHeight(23);
        } else {
            s.setHeight(22);
        }
        return s;
    }

protected:
    void paintSection(QPainter *painter, const QRect &rect, int logicalIndex) const override {
        if (!rect.isValid()) {
            return;
        }
        painter->save();
        painter->setRenderHint(QPainter::Antialiasing, false);

        const auto &settings = ThemeManager::instance().settings();
        const bool dark = ThemeManager::instance().isDark();
        const ColorTokens tokens = colorTokens(settings.theme, dark);
        const bool sorted = (sortIndicatorSection() == logicalIndex);

        if (settings.theme == ThemeChoice::ClassicApp) {
            if (sorted) {
                QLinearGradient grad(rect.topLeft(), rect.bottomLeft());
                grad.setColorAt(0.0, tokens.colSortTop);
                grad.setColorAt(1.0, tokens.colSortBot);
                painter->fillRect(rect, grad);
            } else {
                painter->fillRect(rect, tokens.chromeSolid);
            }
            painter->setPen(tokens.bevelHi);
            painter->drawLine(rect.left(), rect.top(), rect.right() - 1, rect.top());
            painter->drawLine(rect.left(), rect.top(), rect.left(), rect.bottom() - 1);
            painter->setPen(tokens.bevelLo);
            painter->drawLine(rect.right(), rect.top(), rect.right(), rect.bottom());
            painter->setPen(tokens.bevelDeep);
            painter->drawLine(rect.left(), rect.bottom(), rect.right(), rect.bottom());
        } else if (settings.theme == ThemeChoice::ModernFlat) {
            QLinearGradient grad(rect.topLeft(), rect.bottomLeft());
            if (sorted) {
                grad.setColorAt(0.0, tokens.colSortTop);
                grad.setColorAt(1.0, tokens.colSortBot);
            } else {
                grad.setColorAt(0.0, tokens.colTop);
                grad.setColorAt(1.0, tokens.colBot);
            }
            painter->fillRect(rect, grad);
            painter->setPen(tokens.hairline);
            painter->drawLine(rect.right(), rect.top() + 2, rect.right(), rect.bottom() - 2);
            painter->setPen(tokens.border);
            painter->drawLine(rect.left(), rect.bottom(), rect.right(), rect.bottom());
        } else {
            // UltraModern
            painter->fillRect(rect, tokens.contentAlt);
            painter->setPen(tokens.border);
            painter->drawLine(rect.left(), rect.bottom(), rect.right(), rect.bottom());
        }

        const QString title = model() ? model()->headerData(logicalIndex, Qt::Horizontal, Qt::DisplayRole).toString()
                                      : QString();

        QFont f = font();
        f.setPointSizeF(11.0);
        f.setWeight(QFont::DemiBold);
        painter->setFont(f);
        painter->setPen((settings.theme == ThemeChoice::UltraModern && !sorted) ? tokens.dim : tokens.text);

        if (logicalIndex == ColFlag || logicalIndex == ColStatus) {
            if (settings.theme == ThemeChoice::ClassicApp) {
                painter->drawText(rect, Qt::AlignCenter, title);
            }
        } else if (logicalIndex == ColAttachment) {
            const QColor iconColor = (settings.theme == ThemeChoice::UltraModern && !sorted) ? tokens.dim : tokens.text;
            const QRect iconRect(rect.center().x() - 6, rect.center().y() - 6, 12, 12);
            drawPaperclipIcon(painter, iconRect, iconColor);
            if (sorted) {
                const QString arrow = (sortIndicatorOrder() == Qt::AscendingOrder)
                                          ? QStringLiteral("▴")
                                          : QStringLiteral("▾");
                f.setPointSizeF(8.0);
                painter->setFont(f);
                painter->drawText(rect.adjusted(0, 0, -2, 0), Qt::AlignRight | Qt::AlignVCenter, arrow);
            }
        } else if (logicalIndex == ColNumber) {
            painter->drawText(rect.adjusted(4, 0, -6, 0), Qt::AlignRight | Qt::AlignVCenter, title);
        } else if (logicalIndex == ColDate || logicalIndex == ColSize) {
            if (sorted) {
                const QString arrow = (sortIndicatorOrder() == Qt::AscendingOrder)
                                          ? QStringLiteral("▴")
                                          : QStringLiteral("▾");
                painter->drawText(rect.adjusted(6, 0, -18, 0), Qt::AlignRight | Qt::AlignVCenter, title);
                f.setPointSizeF(9.0);
                painter->setFont(f);
                painter->drawText(rect.adjusted(0, 0, -6, 0), Qt::AlignRight | Qt::AlignVCenter, arrow);
            } else {
                painter->drawText(rect.adjusted(6, 0, -7, 0), Qt::AlignRight | Qt::AlignVCenter, title);
            }
        } else {
            const QRect textRect = rect.adjusted(7, 0, sorted ? -18 : -6, 0);
            painter->drawText(textRect, Qt::AlignLeft | Qt::AlignVCenter, title);
            if (sorted) {
                const QString arrow = (sortIndicatorOrder() == Qt::AscendingOrder)
                                          ? QStringLiteral("▴")
                                          : QStringLiteral("▾");
                f.setPointSizeF(9.0);
                painter->setFont(f);
                painter->drawText(rect.adjusted(0, 0, -6, 0), Qt::AlignRight | Qt::AlignVCenter, arrow);
            }
        }

        painter->restore();
    }
};

class MessageListDelegate : public QStyledItemDelegate {
public:
    explicit MessageListDelegate(MessageListModel *model, QHeaderView *header, QObject *parent = nullptr)
        : QStyledItemDelegate(parent), m_model(model), m_header(header) {}

    void setPaneActive(bool active) { m_paneActive = active; }

    void paint(QPainter *painter,
               const QStyleOptionViewItem &option,
               const QModelIndex &index) const override {
        painter->save();
        painter->setRenderHint(QPainter::Antialiasing, true);
        painter->setRenderHint(QPainter::TextAntialiasing, true);

        const auto &settings = ThemeManager::instance().settings();
        const bool dark = ThemeManager::instance().isDark();
        const ColorTokens tokens = colorTokens(settings.theme, dark);
        const MessageRow *row = m_model->rowAt(index.row());
        const bool selected = (option.state & QStyle::State_Selected) != 0;
        const bool unread = row ? !row->seen : false;
        const QRect r = option.rect;

        // Background
        if (settings.theme == ThemeChoice::UltraModern) {
            // Fill base row color first
            const bool alt = (index.row() % 2 == 1);
            painter->fillRect(r, alt ? tokens.contentAlt : tokens.contentBg);

            if (selected) {
                int firstVis = -1;
                int lastVis = -1;
                if (m_header) {
                    for (int v = 0; v < m_header->count(); ++v) {
                        const int logIdx = m_header->logicalIndex(v);
                        if (!m_header->isSectionHidden(logIdx)) {
                            if (firstVis == -1) {
                                firstVis = v;
                            }
                            lastVis = v;
                        }
                    }
                }
                const int curVis = m_header ? m_header->visualIndex(index.column()) : index.column();
                const bool isFirstCol = (curVis == firstVis);
                const bool isLastCol = (curVis == lastVis);
                const QColor selColor = m_paneActive ? tokens.activeSel : tokens.inactiveSel;
                QRect pillRect = r.adjusted(isFirstCol ? 4 : 0, 1, isLastCol ? -4 : 0, -1);
                painter->setPen(Qt::NoPen);
                painter->setBrush(selColor);
                if (isFirstCol && isLastCol) {
                    painter->drawRoundedRect(pillRect, 7.0, 7.0);
                } else if (isFirstCol || isLastCol) {
                    painter->drawRoundedRect(pillRect, 7.0, 7.0);
                    if (isFirstCol) {
                        painter->fillRect(QRect(pillRect.right() - 7, pillRect.top(), 8, pillRect.height()),
                                          selColor);
                    }
                    if (isLastCol) {
                        painter->fillRect(QRect(pillRect.left(), pillRect.top(), 8, pillRect.height()),
                                          selColor);
                    }
                } else {
                    painter->fillRect(pillRect, selColor);
                }
            }
        } else {
            if (selected) {
                if (m_paneActive) {
                    QLinearGradient grad(r.topLeft(), r.bottomLeft());
                    grad.setColorAt(0.0, tokens.activeSelTop);
                    grad.setColorAt(1.0, tokens.activeSel);
                    painter->fillRect(r, grad);
                    painter->setPen(tokens.activeSel);
                    painter->drawLine(r.left(), r.bottom(), r.right(), r.bottom());
                } else {
                    painter->fillRect(r, tokens.inactiveSel);
                    painter->setPen(tokens.hairline);
                    painter->drawLine(r.left(), r.bottom(), r.right(), r.bottom());
                }
            } else {
                const bool alt = (index.row() % 2 == 1);
                painter->fillRect(r, alt ? tokens.contentAlt : tokens.contentBg);
                painter->setPen(tokens.hairline);
                painter->drawLine(r.left(), r.bottom(), r.right(), r.bottom());
            }
        }

        if (!row) {
            painter->restore();
            return;
        }

        QColor fg = tokens.text;
        QColor dateFg = (settings.theme == ThemeChoice::ClassicApp) ? tokens.text : tokens.dim;
        if (selected) {
            fg = m_paneActive ? tokens.activeSelFg : tokens.inactiveSelFg;
            dateFg = m_paneActive ? QColor(255, 255, 255, 230) : tokens.inactiveSelFg;
        }

        // Icon columns
        if (index.column() == ColFlag) {
            if (settings.theme == ThemeChoice::ClassicApp) {
                if (row->flagged) {
                    const QIcon flag = IconSet::flagSmallIcon(12);
                    const QRect ir(r.center().x() - 6, r.center().y() - 6, 12, 12);
                    flag.paint(painter, ir, Qt::AlignCenter);
                }
            } else {
                // ModernFlat / UltraModern combine unread dot, flag, replied in first column
                if (unread && row->flagged) {
                    const QIcon flag = IconSet::flagSmallIcon(12);
                    if (r.width() >= 24) {
                        const int d = 6;
                        painter->setPen(Qt::NoPen);
                        painter->setBrush(selected && m_paneActive ? QColor(255, 255, 255) : tokens.accent);
                        painter->drawEllipse(QRectF(r.left() + 3.0, r.center().y() - d / 2.0, d, d));
                        const QRect ir(r.right() - 14, r.center().y() - 6, 12, 12);
                        flag.paint(painter, ir, Qt::AlignCenter);
                    } else {
                        const QRect ir(r.center().x() - 6, r.center().y() - 6, 12, 12);
                        flag.paint(painter, ir, Qt::AlignCenter);
                    }
                } else if (unread) {
                    const int d = 7;
                    painter->setPen(Qt::NoPen);
                    painter->setBrush(selected && m_paneActive ? QColor(255, 255, 255) : tokens.accent);
                    painter->drawEllipse(QRectF(r.center().x() - d / 2.0, r.center().y() - d / 2.0, d, d));
                } else if (row->flagged) {
                    const QIcon flag = IconSet::flagSmallIcon(12);
                    const QRect ir(r.center().x() - 6, r.center().y() - 6, 12, 12);
                    flag.paint(painter, ir, Qt::AlignCenter);
                } else if (row->answered) {
                    const QIcon rep = IconSet::repliedSmallIcon(fg, 12);
                    const QRect ir(r.center().x() - 6, r.center().y() - 6, 12, 12);
                    rep.paint(painter, ir, Qt::AlignCenter);
                }
            }
            painter->restore();
            return;
        }

        if (index.column() == ColStatus) {
            if (settings.theme == ThemeChoice::ClassicApp) {
                if (unread) {
                    const int d = 7;
                    painter->setPen(Qt::NoPen);
                    painter->setBrush(selected && m_paneActive ? QColor(255, 255, 255) : tokens.accent);
                    painter->drawEllipse(QRectF(r.center().x() - d / 2.0, r.center().y() - d / 2.0, d, d));
                } else if (row->answered) {
                    const QIcon rep = IconSet::repliedSmallIcon(fg, 12);
                    const QRect ir(r.center().x() - 6, r.center().y() - 6, 12, 12);
                    rep.paint(painter, ir, Qt::AlignCenter);
                }
            }
            painter->restore();
            return;
        }

        if (index.column() == ColAttachment) {
            if (row->hasAttachments) {
                const QColor clipColor = selected ? fg : ((settings.theme == ThemeChoice::ClassicApp) ? tokens.text : tokens.dim);
                const QRect ir(r.center().x() - 6, r.center().y() - 6, 12, 12);
                drawPaperclipIcon(painter, ir, clipColor);
            }
            painter->restore();
            return;
        }

        // Text columns
        QFont f = option.font;
        f.setPointSizeF(settings.messageListFontPointSize());
        if (unread && (index.column() == ColFrom || index.column() == ColSubject || settings.theme == ThemeChoice::ClassicApp)) {
            f.setWeight(settings.theme == ThemeChoice::UltraModern ? QFont::DemiBold : QFont::Bold);
        } else {
            f.setWeight(QFont::Normal);
        }
        if ((index.column() == ColDate || index.column() == ColSize) && settings.theme != ThemeChoice::ClassicApp) {
            f.setPointSizeF(qMax(10.0, settings.messageListFontPointSize() - 0.5));
        }
        painter->setFont(f);

        if (index.column() == ColNumber) {
            painter->setPen(fg);
            const QRect tr = r.adjusted(4, 0, -6, 0);
            painter->drawText(tr, Qt::AlignRight | Qt::AlignVCenter, QString::number(row->number));
        } else if (index.column() == ColDate) {
            painter->setPen(dateFg);
            const QRect tr = r.adjusted(4, 0, -7, 0);
            painter->drawText(tr, Qt::AlignRight | Qt::AlignVCenter, row->dateDisplay);
        } else if (index.column() == ColSize) {
            painter->setPen(dateFg);
            const QRect tr = r.adjusted(4, 0, -7, 0);
            painter->drawText(tr, Qt::AlignRight | Qt::AlignVCenter, formatMessageSize(row->size));
        } else {
            painter->setPen(fg);
            const QString text = index.data(Qt::DisplayRole).toString();
            const QRect tr = r.adjusted(7, 0, -6, 0);
            const QString elided = painter->fontMetrics().elidedText(text, Qt::ElideRight, tr.width());
            painter->drawText(tr, Qt::AlignLeft | Qt::AlignVCenter, elided);
        }

        painter->restore();
    }

private:
    MessageListModel *m_model = nullptr;
    QHeaderView *m_header = nullptr;
    bool m_paneActive = false;
};

MessageListView::MessageListView(QWidget *parent)
    : QWidget(parent) {
    auto *layout = new QVBoxLayout(this);
    layout->setContentsMargins(0, 2, 0, 0); // Room for 2px top active focus bar
    layout->setSpacing(0);

    m_model = new MessageListModel(this);
    m_table = new QTableView(this);
    m_table->setModel(m_model);
    m_table->setFrameShape(QFrame::NoFrame);
    m_table->setShowGrid(false);
    m_table->setAlternatingRowColors(false);
    m_table->setSelectionBehavior(QAbstractItemView::SelectRows);
    m_table->setSelectionMode(QAbstractItemView::ExtendedSelection);
    m_table->setEditTriggers(QAbstractItemView::NoEditTriggers);
    m_table->setSortingEnabled(true);
    m_table->setHorizontalScrollBarPolicy(Qt::ScrollBarAsNeeded);
    m_table->setHorizontalScrollMode(QAbstractItemView::ScrollPerPixel);
    m_table->setVerticalScrollBarPolicy(Qt::ScrollBarAlwaysOn);
    m_table->setWordWrap(false);
    m_table->setTabKeyNavigation(false);
    m_table->verticalHeader()->setVisible(false);
    m_table->setContextMenuPolicy(Qt::CustomContextMenu);

    m_scrollBar = new PosthutchScrollBar(Qt::Vertical, m_table);
    m_scrollBar->setPaneActive(false);
    m_table->setVerticalScrollBar(m_scrollBar);

    m_hScrollBar = new PosthutchScrollBar(Qt::Horizontal, m_table);
    m_hScrollBar->setPaneActive(false);
    m_table->setHorizontalScrollBar(m_hScrollBar);

    m_header = new MessageListHeaderView(Qt::Horizontal, m_table);
    m_header->setStretchLastSection(false);
    m_header->setSectionResizeMode(QHeaderView::Interactive);
    m_header->setSectionsMovable(true);
    m_header->setFirstSectionMovable(true);
    m_header->setContextMenuPolicy(Qt::CustomContextMenu);
    m_header->setSortIndicator(ColDate, Qt::DescendingOrder);
    m_table->setHorizontalHeader(m_header);

    m_delegate = new MessageListDelegate(m_model, m_header, m_table);
    m_table->setItemDelegate(m_delegate);

    connect(m_header, &QWidget::customContextMenuRequested,
            this, &MessageListView::showHeaderContextMenu);
    connect(m_table, &QWidget::customContextMenuRequested,
            this, &MessageListView::showRowContextMenu);
    connect(m_header, &QHeaderView::sectionMoved,
            this, [this](int, int, int) {
                if (!m_restoringColumns) {
                    saveColumnState();
                    m_table->viewport()->update();
                }
            });
    connect(m_header, &QHeaderView::sectionResized,
            this, [this](int, int, int) {
                if (!m_restoringColumns) {
                    saveColumnState();
                }
            });

    m_table->installEventFilter(this);
    m_table->viewport()->installEventFilter(this);
    if (m_scrollBar) {
        m_scrollBar->installEventFilter(this);
    }

    connect(m_table->selectionModel(), &QItemSelectionModel::selectionChanged,
            this, [this]() { emitSelectionState(); });
    connect(m_table->selectionModel(), &QItemSelectionModel::currentRowChanged,
            this, [this](const QModelIndex &current, const QModelIndex &) {
                if (current.isValid()) {
                    if (const MessageRow *row = m_model->rowAt(current.row())) {
                        emit messageSelected(row->id);
                    }
                }
            });
    connect(m_table, &QTableView::clicked,
            this, [this](const QModelIndex &index) {
                if (index.isValid() && index.column() == ColFlag) {
                    if (const MessageRow *row = m_model->rowAt(index.row())) {
                        emit flagToggleRequested(row->id);
                    }
                }
            });
    connect(m_table, &QTableView::doubleClicked,
            this, [this](const QModelIndex &index) {
                if (index.isValid()) {
                    if (const MessageRow *row = m_model->rowAt(index.row())) {
                        emit messageDoubleClicked(row->id);
                    }
                }
            });

    layout->addWidget(m_table);
    restoreColumnState();
    applyTheme();
}

void MessageListView::setPaneActive(bool active) {
    m_paneActive = active;
    if (m_scrollBar) {
        m_scrollBar->setPaneActive(active);
    }
    if (m_hScrollBar) {
        m_hScrollBar->setPaneActive(active);
    }
    if (m_delegate) {
        m_delegate->setPaneActive(active);
    }
    m_table->viewport()->update();
    update();
}

void MessageListView::setMessages(const QVector<MessageRow> &rows, bool preserveSelection) {
    QSet<qint64> prevSelectedIds;
    qint64 prevCurrentId = 0;
    int prevScrollValue = 0;
    if (preserveSelection && m_table && m_table->selectionModel()) {
        for (qint64 id : selectedMessageIds()) {
            prevSelectedIds.insert(id);
        }
        prevCurrentId = currentMessageId();
        if (QScrollBar *vbar = m_table->verticalScrollBar()) {
            prevScrollValue = vbar->value();
        }
    }

    m_model->setRows(rows);

    if (preserveSelection && m_table && m_table->selectionModel() && (!prevSelectedIds.isEmpty() || prevCurrentId > 0)) {
        const int col = firstVisibleColumn();
        QItemSelectionModel *sel = m_table->selectionModel();
        const QSignalBlocker blocker(sel);
        int restoredCurrentRow = -1;
        int firstSelectedRow = -1;
        for (int r = 0; r < rows.size(); ++r) {
            const qint64 id = rows[r].id;
            if (prevSelectedIds.contains(id)) {
                sel->select(m_model->index(r, col), QItemSelectionModel::Select | QItemSelectionModel::Rows);
                if (firstSelectedRow < 0) {
                    firstSelectedRow = r;
                }
            }
            if (id == prevCurrentId) {
                restoredCurrentRow = r;
            }
        }
        if (restoredCurrentRow >= 0) {
            sel->setCurrentIndex(m_model->index(restoredCurrentRow, col), QItemSelectionModel::NoUpdate);
        } else if (firstSelectedRow >= 0) {
            sel->setCurrentIndex(m_model->index(firstSelectedRow, col), QItemSelectionModel::NoUpdate);
        }
        if (QScrollBar *vbar = m_table->verticalScrollBar()) {
            vbar->setValue(qBound(vbar->minimum(), prevScrollValue, vbar->maximum()));
        }
    }

    emitSelectionState();
}

void MessageListView::setShowRecipientColumn(bool showTo) {
    m_model->setShowRecipientColumn(showTo);
    m_header->viewport()->update();
    m_table->viewport()->update();
}

void MessageListView::setSpamMailbox(bool isSpam) {
    m_isSpamMailbox = isSpam;
}

void MessageListView::setSampleData() {
    const qint64 base = QDateTime(QDate(2026, 11, 29), QTime(15, 2)).toSecsSinceEpoch();
    QVector<MessageRow> rows = {
        {1,  1,  QStringLiteral("Priya Raman"),      QStringLiteral("priya@example.org"),   QStringLiteral("you@example.org"), QStringLiteral("Re: Quarterly planning notes"),   QStringLiteral("3:02 PM"),  base,             14200, false, false, false, false},
        {2,  2,  QStringLiteral("Build Bot"),        QStringLiteral("ci@example.org"),      QStringLiteral("you@example.org"), QStringLiteral("Nightly build 4182 passed"),      QStringLiteral("2:07 PM"),  base - 3300,       5400, true,  false, false, false},
        {3,  3,  QStringLiteral("Marcus Lindqvist"), QStringLiteral("marcus@example.net"),  QStringLiteral("you@example.org"), QStringLiteral("Lunch on Friday?"),               QStringLiteral("10:12 AM"), base - 17400,     18600, false, true,  false, false},
        {4,  4,  QStringLiteral("Dana Okafor"),      QStringLiteral("dana@example.com"),    QStringLiteral("you@example.org"), QStringLiteral("Invoice 2026-0412 attached"),     QStringLiteral("11/28/26"), base - 86400,     42100, true,  false, true,  true},
        {5,  5,  QStringLiteral("Library Services"), QStringLiteral("holds@library.org"),   QStringLiteral("you@example.org"), QStringLiteral("Your hold is ready for pickup"),  QStringLiteral("11/28/26"), base - 95000,      8200, true,  false, false, false},
        {6,  6,  QStringLiteral("Chen Wei"),         QStringLiteral("chen.wei@example.net"),QStringLiteral("you@example.org"), QStringLiteral("Trip photos"),                    QStringLiteral("11/27/26"), base - 172800,   325000, false, false, false, true},
        {7,  7,  QStringLiteral("Rosa Alvarez"),     QStringLiteral("rosa@example.org"),    QStringLiteral("you@example.org"), QStringLiteral("Re: Garden club schedule"),       QStringLiteral("11/26/26"), base - 259200,    11400, true,  false, true,  false},
        {8,  8,  QStringLiteral("Newsletter"),       QStringLiteral("digest@oss.org"),      QStringLiteral("you@example.org"), QStringLiteral("This week in open source"),       QStringLiteral("11/25/26"), base - 345600,    28900, true,  false, false, false},
        {9,  9,  QStringLiteral("Tom Hargreaves"),   QStringLiteral("tom@example.com"),     QStringLiteral("you@example.org"), QStringLiteral("Meeting moved to 3pm"),           QStringLiteral("11/23/26"), base - 518400,     6300, true,  false, false, false},
        {10, 10, QStringLiteral("Ines Duarte"),      QStringLiteral("ines@example.net"),    QStringLiteral("you@example.org"), QStringLiteral("Draft of the proposal"),          QStringLiteral("11/21/26"), base - 691200,    64000, true,  true,  false, true},
        {11, 11, QStringLiteral("Support"),          QStringLiteral("support@example.com"), QStringLiteral("you@example.org"), QStringLiteral("Your ticket has been updated"),   QStringLiteral("11/19/26"), base - 864000,     9100, true,  false, false, false},
        {12, 12, QStringLiteral("Kwame Mensah"),     QStringLiteral("kwame@example.org"),   QStringLiteral("you@example.org"), QStringLiteral("Congratulations!"),               QStringLiteral("11/15/26"), base - 1209600,    4800, true,  false, false, false},
    };
    setMessages(rows);

    if (m_model->rowCount() > 2) {
        const QModelIndex idx = m_model->index(2, firstVisibleColumn());
        m_table->setCurrentIndex(idx);
        m_table->selectionModel()->select(idx, QItemSelectionModel::ClearAndSelect | QItemSelectionModel::Rows);
        emit messageSelected(rows[2].id);
        emitSelectionState();
    }
}

void MessageListView::applyTheme() {
    const auto &settings = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens tokens = colorTokens(settings.theme, dark);

    const QString bgHex = tokens.contentBg.name(QColor::HexRgb);
    m_table->setStyleSheet(QStringLiteral(
        "QTableView { background: %1; border: none; outline: 0; }"
    ).arg(bgHex));

    int rowHeight = settings.messageListRowHeight();
    if (settings.theme == ThemeChoice::ClassicApp) {
        rowHeight = qMax(21, rowHeight - 2);
    } else if (settings.theme == ThemeChoice::UltraModern) {
        rowHeight = qMax(28, rowHeight + 4);
    } else {
        rowHeight = qMax(23, rowHeight);
    }
    m_table->verticalHeader()->setDefaultSectionSize(rowHeight);

    applyColumnVisibilityAndWidths();
    autoFitColumnsIfNeeded();

    if (m_scrollBar) {
        m_scrollBar->setPaneActive(m_paneActive);
        m_scrollBar->update();
    }
    if (m_hScrollBar) {
        m_hScrollBar->setPaneActive(m_paneActive);
        m_hScrollBar->update();
    }
    m_header->viewport()->update();
    m_table->viewport()->update();
    update();
}

void MessageListView::resizeEvent(QResizeEvent *event) {
    QWidget::resizeEvent(event);
    autoFitColumnsIfNeeded();
}

void MessageListView::autoFitColumnsIfNeeded() {
    if (!m_table || !m_header) {
        return;
    }
    const auto &settings = ThemeManager::instance().settings();
    if (settings.columnOverflow != ColumnOverflowMode::FitThenScroll) {
        return;
    }
    const int available = m_table->viewport()->width();
    if (available <= 40) {
        return;
    }
    auto visibleWidth = [this]() {
        int total = 0;
        for (int col = 0; col < ColCount; ++col) {
            if (!m_table->isColumnHidden(col)) {
                total += m_table->columnWidth(col);
            }
        }
        return total;
    };
    int excess = visibleWidth() - available;
    if (excess <= 1) {
        return;
    }
    const bool prevRestoring = m_restoringColumns;
    m_restoringColumns = true;
    struct FloorSpec {
        int col;
        int minWidth;
    };
    static constexpr FloorSpec kFloors[] = {
        { ColSubject, 220 },
        { ColFrom,    140 },
    };
    for (const auto &spec : kFloors) {
        if (excess <= 0) break;
        if (m_table->isColumnHidden(spec.col)) continue;
        const int cur = m_table->columnWidth(spec.col);
        if (cur > spec.minWidth) {
            const int take = qMin(excess, cur - spec.minWidth);
            m_table->setColumnWidth(spec.col, cur - take);
            excess -= take;
        }
    }
    m_restoringColumns = prevRestoring;
}

QVector<qint64> MessageListView::selectedMessageIds() const {
    QVector<qint64> ids;
    const auto indexes = m_table->selectionModel()->selectedRows();
    for (const QModelIndex &idx : indexes) {
        if (const MessageRow *row = m_model->rowAt(idx.row())) {
            ids.append(row->id);
        }
    }
    return ids;
}

qint64 MessageListView::currentMessageId() const {
    if (!m_table || !m_model) {
        return 0;
    }
    const QModelIndex cur = m_table->currentIndex();
    if (cur.isValid()) {
        if (const MessageRow *row = m_model->rowAt(cur.row())) {
            return row->id;
        }
    }
    const auto selected = m_table->selectionModel() ? m_table->selectionModel()->selectedRows() : QModelIndexList{};
    if (!selected.isEmpty()) {
        if (const MessageRow *row = m_model->rowAt(selected.first().row())) {
            return row->id;
        }
    }
    return 0;
}

int MessageListView::rowCount() const {
    return m_model->rowCount();
}

int MessageListView::selectedCount() const {
    return m_table->selectionModel()->selectedRows().size();
}

quint64 MessageListView::selectedBytes() const {
    quint64 total = 0;
    const auto indexes = m_table->selectionModel()->selectedRows();
    for (const QModelIndex &idx : indexes) {
        if (const MessageRow *row = m_model->rowAt(idx.row())) {
            total += row->size;
        }
    }
    return total;
}

int MessageListView::currentRow() const {
    if (!m_table) {
        return -1;
    }
    const QModelIndex cur = m_table->currentIndex();
    if (cur.isValid()) {
        return cur.row();
    }
    const auto selected = m_table->selectionModel() ? m_table->selectionModel()->selectedRows() : QModelIndexList{};
    return selected.isEmpty() ? -1 : selected.first().row();
}

void MessageListView::selectRowAt(int row) {
    if (!m_table || !m_model || m_model->rowCount() == 0) {
        return;
    }
    const int clamped = qBound(0, row, m_model->rowCount() - 1);
    const QModelIndex idx = m_model->index(clamped, firstVisibleColumn());
    m_table->setCurrentIndex(idx);
    m_table->selectionModel()->select(idx, QItemSelectionModel::ClearAndSelect | QItemSelectionModel::Rows);
    m_table->scrollTo(idx);
    emitSelectionState();
}

void MessageListView::focusList() {
    if (m_table) {
        m_table->setFocus(Qt::OtherFocusReason);
    }
}

void MessageListView::selectNext() {
    if (m_model->rowCount() == 0) {
        return;
    }
    const int cur = m_table->currentIndex().isValid() ? m_table->currentIndex().row() : -1;
    const int next = qMin(m_model->rowCount() - 1, cur + 1);
    const QModelIndex idx = m_model->index(next, firstVisibleColumn());
    m_table->setCurrentIndex(idx);
    m_table->selectionModel()->select(idx, QItemSelectionModel::ClearAndSelect | QItemSelectionModel::Rows);
    m_table->scrollTo(idx);
}

void MessageListView::selectPrevious() {
    if (m_model->rowCount() == 0) {
        return;
    }
    const int cur = m_table->currentIndex().isValid() ? m_table->currentIndex().row() : 1;
    const int prev = qMax(0, cur - 1);
    const QModelIndex idx = m_model->index(prev, firstVisibleColumn());
    m_table->setCurrentIndex(idx);
    m_table->selectionModel()->select(idx, QItemSelectionModel::ClearAndSelect | QItemSelectionModel::Rows);
    m_table->scrollTo(idx);
}

void MessageListView::paintEvent(QPaintEvent *event) {
    QWidget::paintEvent(event);
    QPainter p(this);
    const auto &settings = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens tokens = colorTokens(settings.theme, dark);
    if (m_paneActive) {
        p.fillRect(0, 0, width(), 2, tokens.accent);
    } else {
        p.fillRect(0, 0, width(), 2, tokens.contentBg);
    }
}

bool MessageListView::eventFilter(QObject *watched, QEvent *event) {
    if (watched == m_table || watched == m_table->viewport() || watched == m_scrollBar) {
        const QEvent::Type t = event->type();
        if (t == QEvent::FocusIn ||
            t == QEvent::MouseButtonPress ||
            t == QEvent::Wheel ||
            t == QEvent::NativeGesture) {
            if (!m_paneActive) {
                emit paneFocused();
            }
        }
        if (watched == m_table && event->type() == QEvent::KeyPress) {
            auto *ke = static_cast<QKeyEvent *>(event);
            const QString text = ke->text();
            if (text == QLatin1String("d")) {
                emit keyCommandTriggered(QStringLiteral("delete"));
                return true;
            }
            if (text == QLatin1String("r")) {
                emit keyCommandTriggered(QStringLiteral("reply"));
                return true;
            }
            if (text == QLatin1String("f")) {
                emit keyCommandTriggered(QStringLiteral("forward"));
                return true;
            }
            if (text == QLatin1String("c")) {
                emit keyCommandTriggered(QStringLiteral("compose"));
                return true;
            }
            if (text == QLatin1String("/")) {
                emit keyCommandTriggered(QStringLiteral("search"));
                return true;
            }
            if (text == QLatin1String("?")) {
                emit keyCommandTriggered(QStringLiteral("help"));
                return true;
            }
            if (text == QLatin1String("j")) {
                selectNext();
                return true;
            }
            if (text == QLatin1String("k")) {
                selectPrevious();
                return true;
            }
        }
    }
    return QWidget::eventFilter(watched, event);
}

void MessageListView::emitSelectionState() {
    emit selectionChanged(selectedCount(), selectedBytes());
}

void MessageListView::applyColumnVisibilityAndWidths() {
    if (m_columnsCustomized) {
        updateColumnResizeModes();
        return;
    }

    const bool prevRestoring = m_restoringColumns;
    m_restoringColumns = true;

    const auto &settings = ThemeManager::instance().settings();
    const bool classic = (settings.theme == ThemeChoice::ClassicApp);

    // Default visibility:
    // Classic App: Flag, Status, Number, Attachment, From, Subject, Date visible; Size hidden
    // Modern Flat & Ultra Modern: Flag, Attachment, From, Subject, Date visible; Status, Number, Size hidden
    m_table->setColumnHidden(ColFlag, false);
    m_table->setColumnHidden(ColStatus, !classic);
    m_table->setColumnHidden(ColNumber, !classic);
    m_table->setColumnHidden(ColFrom, false);
    m_table->setColumnHidden(ColSubject, false);
    m_table->setColumnHidden(ColDate, false);
    m_table->setColumnHidden(ColSize, true);
    m_table->setColumnHidden(ColAttachment, false);

    updateColumnResizeModes();

    if (classic) {
        m_table->setColumnWidth(ColFlag, 24);
        m_table->setColumnWidth(ColStatus, 24);
        m_table->setColumnWidth(ColNumber, 36);
        m_table->setColumnWidth(ColFrom, 175);
        m_table->setColumnWidth(ColSubject, 360);
        m_table->setColumnWidth(ColDate, 94);
        m_table->setColumnWidth(ColSize, 68);
        m_table->setColumnWidth(ColAttachment, 24);
    } else if (settings.theme == ThemeChoice::UltraModern) {
        m_table->setColumnWidth(ColFlag, 28);
        m_table->setColumnWidth(ColStatus, 24);
        m_table->setColumnWidth(ColNumber, 38);
        m_table->setColumnWidth(ColFrom, 132);
        m_table->setColumnWidth(ColSubject, 260);
        m_table->setColumnWidth(ColDate, 78);
        m_table->setColumnWidth(ColSize, 68);
        m_table->setColumnWidth(ColAttachment, 24);
    } else {
        m_table->setColumnWidth(ColFlag, 26);
        m_table->setColumnWidth(ColStatus, 24);
        m_table->setColumnWidth(ColNumber, 38);
        m_table->setColumnWidth(ColFrom, 134);
        m_table->setColumnWidth(ColSubject, 260);
        m_table->setColumnWidth(ColDate, 78);
        m_table->setColumnWidth(ColSize, 68);
        m_table->setColumnWidth(ColAttachment, 24);
    }

    m_restoringColumns = prevRestoring;
}

void MessageListView::updateColumnResizeModes() {
    const bool prevRestoring = m_restoringColumns;
    m_restoringColumns = true;

    m_header->setMinimumSectionSize(20);
    m_header->setStretchLastSection(false);
    for (int col = 0; col < ColCount; ++col) {
        m_header->setSectionResizeMode(col, QHeaderView::Interactive);
    }

    m_restoringColumns = prevRestoring;
}

void MessageListView::showHeaderContextMenu(const QPoint &pos) {
    QMenu menu(this);
    const int visCount = visibleColumnCount();

    for (int col = 0; col < ColCount; ++col) {
        QAction *action = menu.addAction(columnMenuTitle(col));
        action->setCheckable(true);
        const bool isVisible = !m_table->isColumnHidden(col);
        action->setChecked(isVisible);
        if (isVisible && visCount <= 1) {
            action->setEnabled(false);
        }
        connect(action, &QAction::toggled, this, [this, col](bool checked) {
            if (!checked && visibleColumnCount() <= 1) {
                return;
            }
            const bool prevRestoring = m_restoringColumns;
            m_restoringColumns = true;
            m_table->setColumnHidden(col, !checked);
            if (checked && m_table->columnWidth(col) < 16) {
                switch (col) {
                case ColFlag:
                case ColStatus:
                case ColAttachment:
                    m_table->setColumnWidth(col, 24);
                    break;
                case ColNumber:
                    m_table->setColumnWidth(col, 38);
                    break;
                case ColSize:
                    m_table->setColumnWidth(col, 68);
                    break;
                case ColDate:
                    m_table->setColumnWidth(col, 86);
                    break;
                default:
                    m_table->setColumnWidth(col, 134);
                    break;
                }
            }
            updateColumnResizeModes();
            m_restoringColumns = prevRestoring;

            saveColumnState();
            m_header->viewport()->update();
            m_table->viewport()->update();
        });
    }

    menu.addSeparator();
    QAction *resetAction = menu.addAction(QStringLiteral("Reset Columns to Default"));
    connect(resetAction, &QAction::triggered, this, &MessageListView::resetColumnsToDefault);

    menu.exec(m_header->mapToGlobal(pos));
}

void MessageListView::showRowContextMenu(const QPoint &pos) {
    const QModelIndex idx = m_table->indexAt(pos);
    if (!idx.isValid()) {
        return;
    }
    if (!m_table->selectionModel()->isRowSelected(idx.row(), QModelIndex())) {
        m_table->setCurrentIndex(idx);
        m_table->selectionModel()->select(idx, QItemSelectionModel::ClearAndSelect | QItemSelectionModel::Rows);
    }

    QMenu menu(this);
    QAction *openWinAct = menu.addAction(QStringLiteral("Open in New Window"));
    menu.addSeparator();
    QAction *replyAct = menu.addAction(QStringLiteral("Reply"));
    QAction *replyAllAct = menu.addAction(QStringLiteral("Reply All"));
    QAction *forwardAct = menu.addAction(QStringLiteral("Forward"));
    menu.addSeparator();
    QAction *notSpamAct = m_isSpamMailbox ? menu.addAction(QStringLiteral("Mark as Not Spam")) : nullptr;
    const auto selectedRows = m_table->selectionModel()->selectedRows();
    bool anyFlagged = false;
    bool anyUnflagged = false;
    for (const QModelIndex &selIdx : selectedRows) {
        if (const MessageRow *r = m_model->rowAt(selIdx.row())) {
            if (r->flagged) {
                anyFlagged = true;
            } else {
                anyUnflagged = true;
            }
        }
    }
    QString flagLabel = QStringLiteral("Flag");
    if (anyFlagged && !anyUnflagged) {
        flagLabel = QStringLiteral("Unflag");
    } else if (anyFlagged && anyUnflagged) {
        flagLabel = QStringLiteral("Flag / Unflag");
    }
    QAction *flagAct = menu.addAction(flagLabel);
    QAction *moveAct = menu.addAction(QStringLiteral("Move to Folder…"));
    QAction *archiveAct = menu.addAction(QStringLiteral("Archive"));
    menu.addSeparator();
    QAction *saveAsAct = menu.addAction(QStringLiteral("Save Message As…"));
    QAction *printAct = menu.addAction(QStringLiteral("Print…"));
    menu.addSeparator();
    QAction *deleteAct = menu.addAction(QStringLiteral("Delete"));

    QAction *chosen = menu.exec(m_table->viewport()->mapToGlobal(pos));
    if (!chosen) {
        return;
    }
    if (chosen == openWinAct) {
        if (const MessageRow *row = m_model->rowAt(idx.row())) {
            emit messageDoubleClicked(row->id);
        }
    } else if (chosen == replyAct) {
        emit keyCommandTriggered(QStringLiteral("reply"));
    } else if (chosen == replyAllAct) {
        emit keyCommandTriggered(QStringLiteral("reply_all"));
    } else if (chosen == forwardAct) {
        emit keyCommandTriggered(QStringLiteral("forward"));
    } else if (notSpamAct && chosen == notSpamAct) {
        emit keyCommandTriggered(QStringLiteral("not_spam"));
    } else if (chosen == flagAct) {
        emit keyCommandTriggered(QStringLiteral("flag"));
    } else if (chosen == moveAct) {
        emit keyCommandTriggered(QStringLiteral("move"));
    } else if (chosen == archiveAct) {
        emit keyCommandTriggered(QStringLiteral("archive"));
    } else if (chosen == saveAsAct) {
        emit keyCommandTriggered(QStringLiteral("save_as"));
    } else if (chosen == printAct) {
        emit keyCommandTriggered(QStringLiteral("print"));
    } else if (chosen == deleteAct) {
        emit keyCommandTriggered(QStringLiteral("delete"));
    }
}

void MessageListView::saveColumnState() {
    if (m_restoringColumns) {
        return;
    }
    m_columnsCustomized = true;
    QSettings settings;
    settings.setValue(QLatin1String(kSettingsColumnsCustomized), true);
    settings.setValue(QLatin1String(kSettingsHeaderState), m_header->saveState());
}

void MessageListView::restoreColumnState() {
    QSettings settings;
    if (!settings.value(QLatin1String(kSettingsColumnsCustomized), false).toBool()) {
        m_columnsCustomized = false;
        return;
    }
    const QByteArray state = settings.value(QLatin1String(kSettingsHeaderState)).toByteArray();
    if (state.isEmpty()) {
        m_columnsCustomized = false;
        return;
    }
    const bool prevRestoring = m_restoringColumns;
    m_restoringColumns = true;
    const bool ok = m_header->restoreState(state);
    m_header->setSectionsMovable(true);
    m_header->setFirstSectionMovable(true);
    m_header->setSectionsClickable(true);
    m_header->setStretchLastSection(false);
    m_restoringColumns = prevRestoring;

    if (ok && visibleColumnCount() > 0) {
        m_columnsCustomized = true;
        updateColumnResizeModes();
    } else {
        m_columnsCustomized = false;
    }
}

void MessageListView::resetColumnsToDefault() {
    const bool prevRestoring = m_restoringColumns;
    m_restoringColumns = true;

    QSettings settings;
    settings.remove(QLatin1String(kSettingsColumnsCustomized));
    settings.remove(QLatin1String(kSettingsHeaderState));
    m_columnsCustomized = false;

    for (int logical = 0; logical < ColCount; ++logical) {
        const int curVisual = m_header->visualIndex(logical);
        if (curVisual != logical) {
            m_header->moveSection(curVisual, logical);
        }
    }

    m_header->setSortIndicator(ColDate, Qt::DescendingOrder);
    m_restoringColumns = prevRestoring;

    applyColumnVisibilityAndWidths();
    m_header->viewport()->update();
    m_table->viewport()->update();
}

int MessageListView::firstVisibleColumn() const {
    for (int v = 0; v < m_header->count(); ++v) {
        const int logIdx = m_header->logicalIndex(v);
        if (!m_table->isColumnHidden(logIdx)) {
            return logIdx;
        }
    }
    return ColFrom;
}

int MessageListView::visibleColumnCount() const {
    int count = 0;
    for (int col = 0; col < ColCount; ++col) {
        if (!m_table->isColumnHidden(col)) {
            ++count;
        }
    }
    return count;
}

} // namespace posthutch

#include "MessageListView.moc"
