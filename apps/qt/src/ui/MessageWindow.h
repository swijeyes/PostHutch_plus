#pragma once

#include <QMainWindow>
#include <QString>

class QCloseEvent;
class QToolBar;
class QAction;

namespace posthutch {

class CoreBridge;
class MessageViewer;
struct ViewerMessage;

class MessageWindow : public QMainWindow {
    Q_OBJECT

public:
    explicit MessageWindow(CoreBridge *core,
                           qint64 messageId,
                           int customZoomPercent = 0,
                           QWidget *parent = nullptr,
                           qint64 accountId = -1);
    ~MessageWindow() override = default;

    qint64 messageId() const { return m_messageId; }
    void showViewerMessage(const ViewerMessage &msg);
    void applyTheme();

signals:
    void attachmentSaveRequested(qint64 messageId, int attachmentIndex, QString filename);
    void saveMessageRequested(qint64 messageId, QString subject);
    void messageActionRequested(qint64 messageId, QString action);

protected:
    void closeEvent(QCloseEvent *event) override;

private:
    void loadMessage(bool forceAllowRemote = false);
    void emitAction(const QString &action);

    CoreBridge *m_core = nullptr;
    qint64 m_messageId = 0;
    qint64 m_accountId = -1;
    int m_customZoomPercent = 0;
    QToolBar *m_toolbar = nullptr;
    QAction *m_replyAction = nullptr;
    QAction *m_replyAllAction = nullptr;
    QAction *m_forwardAction = nullptr;
    QAction *m_archiveAction = nullptr;
    QAction *m_flagAction = nullptr;
    QAction *m_saveAsAction = nullptr;
    QAction *m_printAction = nullptr;
    QAction *m_deleteAction = nullptr;
    bool m_isFlagged = false;
    MessageViewer *m_viewer = nullptr;
};

} // namespace posthutch
