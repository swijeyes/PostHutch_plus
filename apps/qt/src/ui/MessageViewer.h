#pragma once

#include <QString>
#include <QVector>
#include <QWidget>

class QFrame;
class QLabel;
class QStackedWidget;
class QWebEngineProfile;
class QWebEngineView;

namespace posthutch {

class CoreBridge;
class PosthutchScrollBar;

struct AttachmentChipInfo {
    int index = 0;
    QString filename;
    QString contentType;
    quint64 size = 0;
    bool risky = false;
};

struct ViewerMessage {
    qint64 id = 0;
    QString subject;
    QString fromDisplay;
    QString toDisplay;
    QString dateDisplay;
    QString documentHtml;
    QVector<AttachmentChipInfo> attachments;
    int blockedRemoteImagesCount = 0;
    bool remoteAllowed = false;
    bool suspiciousFrom = false;
};

class MessageViewer : public QWidget {
    Q_OBJECT

public:
    explicit MessageViewer(CoreBridge *core, QWidget *parent = nullptr);
    ~MessageViewer() override;

    void setPaneActive(bool active);
    void showMessage(const ViewerMessage &msg);
    void showSampleMessage();
    void showEmpty(const QString &placeholder);
    void applyTheme();
    void setZoomPercent(int percent);
    int zoomPercent() const;

    bool hasMessage() const { return m_hasMessage; }
    qint64 currentMessageId() const { return m_hasMessage ? m_currentMessage.id : 0; }
    QString currentSubject() const { return m_hasMessage ? m_currentMessage.subject : QString(); }
    void printMessage();

signals:
    void saveAttachmentRequested(qint64 messageId, int attachmentIndex, const QString &filename);
    void loadRemoteImagesRequested(qint64 messageId);
    void alwaysAllowSenderImagesRequested(qint64 messageId);
    void paneFocused();

protected:
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    void rebuildHeader();
    void renderDocumentHtml();
    void syncScrollBarFromPage();
    QString wrapHtmlForTheme(const QString &innerHtml) const;
    static QString initialsFromDisplay(const QString &fromDisplay);
    static QString formatFileSize(quint64 bytes);
    static QString shortExtBadge(const QString &filename, const QString &contentType);

    CoreBridge *m_core = nullptr;
    bool m_paneActive = false;
    bool m_hasMessage = false;
    bool m_syncingScrollBar = false;
    int m_zoomPercent = 110;
    ViewerMessage m_currentMessage;
    QString m_emptyPlaceholder;

    QStackedWidget *m_stack = nullptr;
    QWidget *m_messagePane = nullptr;
    QFrame *m_headerWidget = nullptr;
    QWebEngineProfile *m_profile = nullptr;
    QWebEngineView *m_webView = nullptr;
    PosthutchScrollBar *m_scrollBar = nullptr;
    QWidget *m_emptyPane = nullptr;
    QLabel *m_emptyLabel = nullptr;
    qint64 m_currentCidMessageId = 0;
    bool m_remoteAllowedFlag = false;
    bool m_pdfPreviewOptIn = false;
};

} // namespace posthutch
