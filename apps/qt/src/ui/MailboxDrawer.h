#pragma once

#include <QWidget>

class QFrame;
class QLabel;
class QToolButton;

namespace posthutch {

class MailboxSidebar;

class MailboxDrawer : public QWidget {
    Q_OBJECT

public:
    explicit MailboxDrawer(QWidget *parent = nullptr);

    MailboxSidebar *sidebar() const;
    void setAccountCount(int count);
    void setPaneActive(bool active);
    void setDrawerSide(bool leftSide);
    void setDrawerWidth(int width);
    void applyTheme();

signals:
    void addFolderRequested();
    void deleteFolderRequested();
    void drawerWidthChanged(int width);

protected:
    void paintEvent(QPaintEvent *event) override;
    void mousePressEvent(QMouseEvent *event) override;
    void mouseMoveEvent(QMouseEvent *event) override;
    void mouseReleaseEvent(QMouseEvent *event) override;
    void leaveEvent(QEvent *event) override;

private:
    bool isInResizeZone(const QPoint &pos) const;

    QLabel *m_titleLabel = nullptr;
    QLabel *m_countLabel = nullptr;
    QFrame *m_well = nullptr;
    MailboxSidebar *m_sidebar = nullptr;
    QToolButton *m_addBtn = nullptr;
    QToolButton *m_deleteBtn = nullptr;
    QToolButton *m_gearBtn = nullptr;
    bool m_paneActive = false;
    bool m_leftSide = false;
    bool m_resizing = false;
    int m_resizeStartGlobalX = 0;
    int m_resizeStartWidth = 248;
};

} // namespace posthutch
