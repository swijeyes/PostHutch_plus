#pragma once

#include "platform/MacWindowChrome.h"

#include <QDialog>
#include <QFont>
#include <QJsonArray>
#include <QJsonObject>
#include <QString>
#include <QStringList>
#include <QTextObjectInterface>
#include <QVector>
#include <functional>

class QComboBox;
class QCompleter;
class QEvent;
class QFrame;
class QHBoxLayout;
class QImage;
class QLabel;
class QLineEdit;
class QPushButton;
class QTextEdit;
class QToolButton;
class QVBoxLayout;
class QWidget;

namespace posthutch {

class CoreBridge;
class VoiceRecorderBar;
class VoiceTileTextObject;

class VoiceTileTextObject : public QObject, public QTextObjectInterface {
    Q_OBJECT
    Q_INTERFACES(QTextObjectInterface)

public:
    static constexpr int ObjectType = QTextFormat::UserObject + 1;
    static constexpr int PropFilePath = QTextFormat::UserProperty + 100;
    static constexpr int PropDisplayName = QTextFormat::UserProperty + 101;
    static constexpr int PropDurationSecs = QTextFormat::UserProperty + 102;
    static constexpr int PropFileSize = QTextFormat::UserProperty + 103;
    static constexpr int PropFormatLabel = QTextFormat::UserProperty + 104;
    static constexpr int PropWaveform = QTextFormat::UserProperty + 105;
    static constexpr int PropIsPlaying = QTextFormat::UserProperty + 106;

    static constexpr qreal CardWidth = 380.0;
    static constexpr qreal CardHeight = 56.0;

    explicit VoiceTileTextObject(QObject *parent = nullptr);

    QSizeF intrinsicSize(QTextDocument *doc,
                         int posInDocument,
                         const QTextFormat &format) override;

    void drawObject(QPainter *painter,
                    const QRectF &rect,
                    QTextDocument *doc,
                    int posInDocument,
                    const QTextFormat &format) override;

    static QRectF playButtonRect(const QRectF &tileRect, bool isClassic);
    static QRectF removeButtonRect(const QRectF &tileRect, bool isClassic);
};

class ComposeDialog : public QDialog {
    Q_OBJECT

public:
    explicit ComposeDialog(CoreBridge *core,
                           qint64 accountId,
                           const QJsonObject &draft = {},
                           const QJsonArray &accounts = {},
                           QWidget *parent = nullptr);
    ~ComposeDialog() override;

    void applyTheme();

    void zoomInBody();
    void zoomOutBody();
    void resetZoomBody();

signals:
    void messageSent(qint64 accountId);
    void draftSaved(qint64 accountId);

protected:
    void closeEvent(QCloseEvent *event) override;
    void hideEvent(QHideEvent *event) override;
    void keyPressEvent(QKeyEvent *event) override;
    bool eventFilter(QObject *watched, QEvent *event) override;

private:
    struct AttachmentEntry {
        QString path;
        QString filename;
        QString contentType;
        QString contentId;
        quint64 size = 0;
        qint64 existingId = 0;
        bool isExistingRef = false;
        bool isInlineVoice = false;
        bool isInlineMedia = false;
    };

    void buildToolbar();
    void rebuildToolbarControls();
    void repositionHeaderRowsForTheme();
    void showToolbarContextMenu(const QPoint &pos);
    void openCustomizeToolbar();
    void resetToolbarToDefault();
    QStringList defaultToolbarOrder() const;
    QStringList currentToolbarOrder() const;
    void updateSendButtonState();
    void updateWindowTitleFromSubject();
    void updateStatusCounter();
    void updateCcBccVisibility();
    void rebuildAttachmentChips();
    void populateFromAccounts();
    void updateSmtpLabel();
    void onAccountChanged(int index);

    QString accountSignatureFor(qint64 accountId) const;
    void applyTopSignature(bool enabled);
    void removeCurrentSignatureBlock();
    void onSignatureComboChanged(int index);

    void refreshContactsCompleter(bool promptForAccess);
    void showContactsPopup();
    void appendRecipient(QLineEdit *field, const QString &name, const QString &email);

    int automaticComposeZoomPercent() const;
    void applyBodyBaseFont();
    void openFontPanel();
    void applyFontToSelectionOrCursor(const QFont &chosen);

    void toggleVoiceRecorder(bool visible);
    void insertVoiceTile(const QString &filePath,
                         const QString &displayName,
                         int durationSecs,
                         const QVector<float> &waveform);
    bool findVoiceTileAtPos(const QPoint &viewportPos,
                            int *charPosOut,
                            QRectF *tileRectOut,
                            QTextCharFormat *formatOut) const;
    void setVoiceTilePlayingState(int targetCharPos, bool playing);
    void stopInlineVoicePlayback();
    void removeVoiceTileAt(int charPos, const QString &filePath);

    void addAttachment();
    void attachFile(const QString &path, bool embedMediaInline = true);
    void embedPastedImage(const QImage &image);
    void removeInlineObjectsFor(const QString &filePath, const QString &contentId);
    void removeAttachmentAt(int index);
    void stagePendingAttachments(std::function<void(bool ok, const QString &err)> done);
    QString buildPlainBody() const;
    QString buildHtmlBody(const QString &voiceLipsCid) const;
    bool hasInlineRichContent() const;
    bool hasInlineVoiceTiles() const;
    void sendMessage();
    void saveDraft(bool closeAfterSave = false);
    QJsonObject buildPayload() const;
    void markDirty();
    void syncCursorFormatForSegment();

    CoreBridge *m_core = nullptr;
    qint64 m_accountId = 0;
    qint64 m_draftId = 0;
    bool m_dirty = false;
    bool m_bypassClosePrompt = false;
    QJsonArray m_accounts;
    QString m_inReplyTo;
    QStringList m_references;
    QString m_insertedSignatureBlock;
    QVector<AttachmentEntry> m_attachments;
    bool m_ccVisible = false;
    bool m_bccVisible = false;

    // Default body font & compose-only zoom
    QString m_defaultFontFamily;
    int m_defaultFontSize = 13;
    int m_composeZoomPercent = 100;

    // Inline voice audio state
    MacVoiceAudio m_inlineVoiceAudio;
    int m_playingTileCharPos = -1;
    QString m_playingTilePath;
    VoiceTileTextObject *m_voiceTileObject = nullptr;
    qint64 m_lipsIconStagedId = 0;
    QString m_lipsIconTempPath;
    int m_inlineMediaSeq = 0;

    // Toolbar
    QFrame *m_toolbarBar = nullptr;
    QHBoxLayout *m_toolbarLayout = nullptr;
    QToolButton *m_sendBtn = nullptr;
    QToolButton *m_attachBtn = nullptr;
    QToolButton *m_voiceBtn = nullptr;
    QToolButton *m_ccToggleBtn = nullptr;
    QToolButton *m_bccToggleBtn = nullptr;
    QToolButton *m_contactsBtn = nullptr;
    QToolButton *m_fontsBtn = nullptr;
    QToolButton *m_saveBtn = nullptr;
    QLabel *m_sigCaption = nullptr;
    QComboBox *m_signatureCombo = nullptr;
    QLabel *m_priorityCaption = nullptr;
    QComboBox *m_priorityCombo = nullptr;

    // Header area
    QFrame *m_headerFrame = nullptr;
    QVBoxLayout *m_headerLayout = nullptr;
    QWidget *m_fromRowWidget = nullptr;
    QHBoxLayout *m_fromRowLayout = nullptr;
    QComboBox *m_fromCombo = nullptr;
    QLabel *m_usingCaptionLabel = nullptr;
    QLabel *m_usingLabel = nullptr;
    QWidget *m_inlineMetaHolder = nullptr;
    QHBoxLayout *m_inlineMetaLayout = nullptr;
    QWidget *m_toRowWidget = nullptr;
    QLineEdit *m_toEdit = nullptr;
    QWidget *m_ccRowWidget = nullptr;
    QLineEdit *m_ccEdit = nullptr;
    QWidget *m_bccRowWidget = nullptr;
    QLineEdit *m_bccEdit = nullptr;
    QWidget *m_subjectRowWidget = nullptr;
    QLineEdit *m_subjectEdit = nullptr;
    QCompleter *m_contactsCompleter = nullptr;

    // Attachments chips bar
    QWidget *m_attachBar = nullptr;
    QHBoxLayout *m_attachBarLayout = nullptr;

    // Inline voice recorder bar
    VoiceRecorderBar *m_voiceBar = nullptr;

    // Status strip (above editor in Classic) & bottom status bar (Modern / Ultra)
    QFrame *m_topStatusStrip = nullptr;
    QLabel *m_topStatusLabel = nullptr;
    QLabel *m_topZoomLabel = nullptr;
    QTextEdit *m_bodyEdit = nullptr;
    QFrame *m_bottomStatusBar = nullptr;
    QLabel *m_bottomStatusLabel = nullptr;
    QLabel *m_bottomSmtpLabel = nullptr;
    QLabel *m_actionStatusLabel = nullptr;
    QLabel *m_bottomZoomLabel = nullptr;
};

} // namespace posthutch
