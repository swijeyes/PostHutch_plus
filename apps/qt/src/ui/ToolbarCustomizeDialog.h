#pragma once

#include <QDialog>
#include <QIcon>
#include <QString>
#include <QStringList>
#include <QVector>

class QLabel;
class QListWidget;
class QPushButton;

namespace posthutch {

struct ToolbarItemSpec {
    QString id;
    QString label;
    QIcon icon;
};

class ToolbarCustomizeDialog : public QDialog {
    Q_OBJECT

public:
    static constexpr const char *kDividerId = "__divider__";
    static constexpr const char *kSpacerId = "__spacer__";
    static bool isStructuralItem(const QString &id);

    ToolbarCustomizeDialog(const QString &title,
                           const QVector<ToolbarItemSpec> &allItems,
                           const QStringList &currentOrder,
                           const QStringList &defaultOrder,
                           QWidget *parent = nullptr);

    QStringList selectedOrder() const;

private:
    void populateLists(const QStringList &order);
    void updateButtonStates();
    void addSelected();
    void removeSelected();
    void moveUp();
    void moveDown();
    void resetToDefault();
    void applyTheme();

    const ToolbarItemSpec *findSpec(const QString &id) const;

    QVector<ToolbarItemSpec> m_allItems;
    QStringList m_defaultOrder;

    QLabel *m_introLabel = nullptr;
    QLabel *m_availableHeader = nullptr;
    QLabel *m_activeHeader = nullptr;
    QListWidget *m_availableList = nullptr;
    QListWidget *m_activeList = nullptr;
    QPushButton *m_addBtn = nullptr;
    QPushButton *m_removeBtn = nullptr;
    QPushButton *m_upBtn = nullptr;
    QPushButton *m_downBtn = nullptr;
    QPushButton *m_resetBtn = nullptr;
    QPushButton *m_cancelBtn = nullptr;
    QPushButton *m_doneBtn = nullptr;
};

} // namespace posthutch
