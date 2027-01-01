#pragma once

#include <QString>
#include <QVector>
#include <QWidget>

class QTableView;

namespace posthutch {

class MessageListModel;
class MessageListHeaderView;
class MessageListDelegate;
class PosthutchScrollBar;

struct MessageRow {
    qint64 id = 0;
    int number = 0;
    QString fromName;
    QString fromAddress;
    QString toDisplay;
    QString subject;
    QString dateDisplay;
    qint64 dateEpoch = 0;
    quint64 size = 0;
    bool seen = false;
    bool flagged = false;
    bool answered = false;
    bool hasAttachments = false;
};

class MessageListView : public QWidget {
    Q_OBJECT

public:
    explicit MessageListView(QWidget *parent = nullptr);

    void setPaneActive(bool active);
    void setMessages(const QVector<MessageRow> &rows, bool preserveSelection = false);
    void setShowRecipientColumn(bool showTo);
    void setSpamMailbox(bool isSpam);
    void setSampleData();
    void applyTheme();

    QVector<qint64> selectedMessageIds() const;
    qint64 currentMessageId() const;
    int rowCount() const;
    int currentRow() const;
    int selectedCount() const;
    quint64 selectedBytes() const;
    void selectRowAt(int row);
    void focusList();
    void selectNext();
    void selectPrevious();

signals:
    void messageSelected(qint64 messageId);
    void messageDoubleClicked(qint64 messageId);
    void flagToggleRequested(qint64 messageId);
    void selectionChanged(int count, quint64 totalBytes);
    void keyCommandTriggered(const QString &cmd);
    void paneFocused();

protected:
    void paintEvent(QPaintEvent *event) override;
    void resizeEvent(QResizeEvent *event) override;
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    void emitSelectionState();
    void applyColumnVisibilityAndWidths();
    void updateColumnResizeModes();
    void autoFitColumnsIfNeeded();
    void showHeaderContextMenu(const QPoint &pos);
    void showRowContextMenu(const QPoint &pos);
    void saveColumnState();
    void restoreColumnState();
    void resetColumnsToDefault();
    int firstVisibleColumn() const;
    int visibleColumnCount() const;

    bool m_paneActive = false;
    bool m_isSpamMailbox = false;
    bool m_columnsCustomized = false;
    bool m_restoringColumns = false;
    QTableView *m_table = nullptr;
    MessageListModel *m_model = nullptr;
    MessageListHeaderView *m_header = nullptr;
    MessageListDelegate *m_delegate = nullptr;
    PosthutchScrollBar *m_scrollBar = nullptr;
    PosthutchScrollBar *m_hScrollBar = nullptr;
};

} // namespace posthutch
