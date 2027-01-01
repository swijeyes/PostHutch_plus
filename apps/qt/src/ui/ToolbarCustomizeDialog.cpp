#include "ToolbarCustomizeDialog.h"

#include "theme/Appearance.h"
#include "theme/Palette.h"

#include <QAbstractItemView>
#include <QDialogButtonBox>
#include <QFrame>
#include <QHBoxLayout>
#include <QLabel>
#include <QListWidget>
#include <QListWidgetItem>
#include <QPushButton>
#include <QSet>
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

constexpr int kItemIdRole = Qt::UserRole + 1;

} // namespace

ToolbarCustomizeDialog::ToolbarCustomizeDialog(const QString &title,
                                               const QVector<ToolbarItemSpec> &allItems,
                                               const QStringList &currentOrder,
                                               const QStringList &defaultOrder,
                                               QWidget *parent)
    : QDialog(parent)
    , m_allItems(allItems)
    , m_defaultOrder(defaultOrder) {
    setWindowTitle(title);
    setModal(true);
    resize(580, 420);
    setMinimumSize(500, 340);

    auto *root = new QVBoxLayout(this);
    root->setContentsMargins(16, 14, 16, 14);
    root->setSpacing(12);

    m_introLabel = new QLabel(
        tr("Add, remove or drag buttons to rearrange the toolbar."),
        this);
    m_introLabel->setWordWrap(true);
    root->addWidget(m_introLabel);

    auto *listsRow = new QHBoxLayout();
    listsRow->setSpacing(10);

    // Left: Available Buttons
    auto *availCol = new QVBoxLayout();
    availCol->setSpacing(6);
    m_availableHeader = new QLabel(tr("Available Buttons"), this);
    m_availableList = new QListWidget(this);
    m_availableList->setIconSize(QSize(18, 18));
    m_availableList->setSelectionMode(QAbstractItemView::SingleSelection);
    m_availableList->setAlternatingRowColors(true);
    availCol->addWidget(m_availableHeader);
    availCol->addWidget(m_availableList, 1);
    listsRow->addLayout(availCol, 1);

    // Center: Add / Remove / Up / Down controls
    auto *midCol = new QVBoxLayout();
    midCol->setSpacing(6);
    midCol->addStretch(1);

    m_addBtn = new QPushButton(tr("Add \u2192"), this);
    m_removeBtn = new QPushButton(tr("\u2190 Remove"), this);
    m_upBtn = new QPushButton(tr("Move Up"), this);
    m_downBtn = new QPushButton(tr("Move Down"), this);

    for (QPushButton *b : { m_addBtn, m_removeBtn, m_upBtn, m_downBtn }) {
        b->setMinimumWidth(104);
        b->setAutoDefault(false);
        midCol->addWidget(b);
    }
    midCol->addSpacing(8);
    midCol->addStretch(1);
    listsRow->addLayout(midCol, 0);

    // Right: Active Toolbar Buttons (drag-and-drop reorderable)
    auto *activeCol = new QVBoxLayout();
    activeCol->setSpacing(6);
    m_activeHeader = new QLabel(tr("Toolbar Buttons"), this);
    m_activeList = new QListWidget(this);
    m_activeList->setIconSize(QSize(18, 18));
    m_activeList->setSelectionMode(QAbstractItemView::SingleSelection);
    m_activeList->setDragEnabled(true);
    m_activeList->setAcceptDrops(true);
    m_activeList->setDropIndicatorShown(true);
    m_activeList->setDefaultDropAction(Qt::MoveAction);
    m_activeList->setDragDropMode(QAbstractItemView::InternalMove);
    m_activeList->setAlternatingRowColors(true);
    activeCol->addWidget(m_activeHeader);
    activeCol->addWidget(m_activeList, 1);
    listsRow->addLayout(activeCol, 1);

    root->addLayout(listsRow, 1);

    // Bottom buttons
    auto *footer = new QHBoxLayout();
    footer->setSpacing(8);
    m_resetBtn = new QPushButton(tr("Reset to Default"), this);
    m_resetBtn->setAutoDefault(false);
    footer->addWidget(m_resetBtn);
    footer->addStretch(1);

    m_cancelBtn = new QPushButton(tr("Cancel"), this);
    m_cancelBtn->setAutoDefault(false);
    m_doneBtn = new QPushButton(tr("Done"), this);
    m_doneBtn->setDefault(true);
    footer->addWidget(m_cancelBtn);
    footer->addWidget(m_doneBtn);
    root->addLayout(footer);

    populateLists(currentOrder);
    updateButtonStates();
    applyTheme();

    connect(m_addBtn, &QPushButton::clicked, this, &ToolbarCustomizeDialog::addSelected);
    connect(m_removeBtn, &QPushButton::clicked, this, &ToolbarCustomizeDialog::removeSelected);
    connect(m_upBtn, &QPushButton::clicked, this, &ToolbarCustomizeDialog::moveUp);
    connect(m_downBtn, &QPushButton::clicked, this, &ToolbarCustomizeDialog::moveDown);
    connect(m_resetBtn, &QPushButton::clicked, this, &ToolbarCustomizeDialog::resetToDefault);
    connect(m_cancelBtn, &QPushButton::clicked, this, &QDialog::reject);
    connect(m_doneBtn, &QPushButton::clicked, this, &QDialog::accept);

    connect(m_availableList, &QListWidget::itemDoubleClicked, this, [this](QListWidgetItem *) {
        addSelected();
    });
    connect(m_activeList, &QListWidget::itemDoubleClicked, this, [this](QListWidgetItem *) {
        removeSelected();
    });
    connect(m_availableList, &QListWidget::currentRowChanged, this, [this](int) {
        updateButtonStates();
    });
    connect(m_activeList, &QListWidget::currentRowChanged, this, [this](int) {
        updateButtonStates();
    });
    connect(m_activeList->model(), &QAbstractItemModel::rowsMoved, this, [this]() {
        updateButtonStates();
    });
}

bool ToolbarCustomizeDialog::isStructuralItem(const QString &id) {
    return id == QLatin1String(kDividerId) || id == QLatin1String(kSpacerId);
}

const ToolbarItemSpec *ToolbarCustomizeDialog::findSpec(const QString &id) const {
    for (const ToolbarItemSpec &spec : m_allItems) {
        if (spec.id == id) {
            return &spec;
        }
    }
    return nullptr;
}

void ToolbarCustomizeDialog::populateLists(const QStringList &order) {
    m_availableList->clear();
    m_activeList->clear();

    auto makeStructuralSpec = [](const QString &id) -> ToolbarItemSpec {
        if (id == QLatin1String(kDividerId)) {
            return { QString::fromLatin1(kDividerId), tr("Divider (|)"), QIcon() };
        }
        return { QString::fromLatin1(kSpacerId), tr("Flexible Space (\u2194)"), QIcon() };
    };

    QSet<QString> used;
    for (const QString &id : order) {
        if (isStructuralItem(id)) {
            const ToolbarItemSpec spec = makeStructuralSpec(id);
            auto *item = new QListWidgetItem(spec.icon, spec.label, m_activeList);
            item->setData(kItemIdRole, spec.id);
            item->setSizeHint(QSize(0, 28));
            continue;
        }
        if (used.contains(id)) {
            continue;
        }
        const ToolbarItemSpec *spec = findSpec(id);
        if (!spec) {
            continue;
        }
        used.insert(id);
        auto *item = new QListWidgetItem(spec->icon, spec->label, m_activeList);
        item->setData(kItemIdRole, spec->id);
        item->setSizeHint(QSize(0, 28));
    }

    for (const ToolbarItemSpec &spec : m_allItems) {
        if (isStructuralItem(spec.id) || used.contains(spec.id)) {
            continue;
        }
        auto *item = new QListWidgetItem(spec.icon, spec.label, m_availableList);
        item->setData(kItemIdRole, spec.id);
        item->setSizeHint(QSize(0, 28));
    }

    // Always offer reusable Divider and Flexible Space at the bottom
    for (const char *structId : { kDividerId, kSpacerId }) {
        const ToolbarItemSpec spec = makeStructuralSpec(QString::fromLatin1(structId));
        auto *item = new QListWidgetItem(spec.icon, spec.label, m_availableList);
        item->setData(kItemIdRole, spec.id);
        item->setSizeHint(QSize(0, 28));
    }

    if (m_availableList->count() > 0) {
        m_availableList->setCurrentRow(0);
    }
    if (m_activeList->count() > 0) {
        m_activeList->setCurrentRow(0);
    }
}

QStringList ToolbarCustomizeDialog::selectedOrder() const {
    QStringList out;
    out.reserve(m_activeList->count());
    for (int i = 0; i < m_activeList->count(); ++i) {
        const QString id = m_activeList->item(i)->data(kItemIdRole).toString();
        if (!id.isEmpty()) {
            out.append(id);
        }
    }
    return out;
}

void ToolbarCustomizeDialog::addSelected() {
    const int row = m_availableList->currentRow();
    if (row < 0) {
        return;
    }
    QListWidgetItem *source = m_availableList->item(row);
    if (!source) {
        return;
    }
    const QString id = source->data(kItemIdRole).toString();
    QListWidgetItem *item = nullptr;
    if (isStructuralItem(id)) {
        item = new QListWidgetItem(source->icon(), source->text());
        item->setData(kItemIdRole, id);
        item->setSizeHint(QSize(0, 28));
    } else {
        item = m_availableList->takeItem(row);
    }
    if (!item) {
        return;
    }
    const int insertAt = m_activeList->currentRow() >= 0
                             ? m_activeList->currentRow() + 1
                             : m_activeList->count();
    m_activeList->insertItem(insertAt, item);
    m_activeList->setCurrentRow(insertAt);
    updateButtonStates();
}

void ToolbarCustomizeDialog::removeSelected() {
    const int row = m_activeList->currentRow();
    if (row < 0) {
        return;
    }
    QListWidgetItem *item = m_activeList->takeItem(row);
    if (!item) {
        return;
    }
    const QString id = item->data(kItemIdRole).toString();
    if (isStructuralItem(id)) {
        delete item;
    } else {
        m_availableList->addItem(item);
        m_availableList->setCurrentItem(item);
    }
    if (m_activeList->count() > 0) {
        m_activeList->setCurrentRow(qMin(row, m_activeList->count() - 1));
    }
    updateButtonStates();
}

void ToolbarCustomizeDialog::moveUp() {
    const int row = m_activeList->currentRow();
    if (row <= 0) {
        return;
    }
    QListWidgetItem *item = m_activeList->takeItem(row);
    m_activeList->insertItem(row - 1, item);
    m_activeList->setCurrentRow(row - 1);
    updateButtonStates();
}

void ToolbarCustomizeDialog::moveDown() {
    const int row = m_activeList->currentRow();
    if (row < 0 || row >= m_activeList->count() - 1) {
        return;
    }
    QListWidgetItem *item = m_activeList->takeItem(row);
    m_activeList->insertItem(row + 1, item);
    m_activeList->setCurrentRow(row + 1);
    updateButtonStates();
}

void ToolbarCustomizeDialog::resetToDefault() {
    populateLists(m_defaultOrder);
    updateButtonStates();
}

void ToolbarCustomizeDialog::updateButtonStates() {
    m_addBtn->setEnabled(m_availableList->currentRow() >= 0);
    const int activeRow = m_activeList->currentRow();
    m_removeBtn->setEnabled(activeRow >= 0);
    m_upBtn->setEnabled(activeRow > 0);
    m_downBtn->setEnabled(activeRow >= 0 && activeRow < m_activeList->count() - 1);
}

void ToolbarCustomizeDialog::applyTheme() {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);
    const bool classic = s.theme == ThemeChoice::ClassicApp;

    setPalette(buildQPalette(s, dark));

    if (m_introLabel) {
        m_introLabel->setStyleSheet(
            QStringLiteral("font-size: 12px; color: %1; background: transparent;")
                .arg(qssColor(c.dim)));
    }
    const QString headerStyle = QStringLiteral(
        "font-size: 11px; font-weight: 600; color: %1; background: transparent;")
        .arg(qssColor(c.text));
    if (m_availableHeader) m_availableHeader->setStyleSheet(headerStyle);
    if (m_activeHeader) m_activeHeader->setStyleSheet(headerStyle);

#ifndef Q_OS_MACOS
    const QString listStyle = QStringLiteral(
        "QListWidget { background: %1; alternate-background-color: %2; color: %3;"
        "border: 1px solid %4; border-radius: %5px; padding: 3px; font-size: 12px; }"
        "QListWidget::item { padding: 4px 6px; border-radius: %6px; }"
        "QListWidget::item:selected { background: %7; color: %8; }")
        .arg(qssColor(c.contentBg))
        .arg(qssColor(c.contentAlt))
        .arg(qssColor(c.text))
        .arg(qssColor(c.border))
        .arg(classic ? 0 : 6)
        .arg(classic ? 0 : 4)
        .arg(qssColor(c.activeSel))
        .arg(qssColor(c.activeSelFg));

    if (m_availableList) m_availableList->setStyleSheet(listStyle);
    if (m_activeList) m_activeList->setStyleSheet(listStyle);
#else
    Q_UNUSED(classic);
    if (m_availableList) m_availableList->setStyleSheet(QString());
    if (m_activeList) m_activeList->setStyleSheet(QString());
#endif
}

} // namespace posthutch
