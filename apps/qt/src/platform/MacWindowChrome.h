#pragma once

#include <QByteArray>
#include <QFont>
#include <QString>
#include <QVector>
#include <functional>

class QWidget;

namespace posthutch {

// Configures native macOS window chrome for a seamless full-size content view
// with transparent titlebar and hidden native title text.
void configureMacWindowChrome(QWidget *window, bool unifiedTitlebar);

// Toggles sharp (0 px) corners on the native NSWindow frame (used in Classic mode)
// vs macOS default rounded window corners (Modern Flat / Ultra Modern).
void setMacWindowSharpCorners(QWidget *window, bool sharp);

// Starts an interactive native window drag using the current Cocoa mouse event.
void performMacWindowDrag(QWidget *window);

// Attaches/detaches a tool window (such as the Classic App flyout drawer) as a
// native Cocoa child window so it moves seamlessly with the parent window.
void attachMacChildWindow(QWidget *parent, QWidget *child);
void detachMacChildWindow(QWidget *parent, QWidget *child);

struct MacContactEntry {
    QString name;
    QString email;
    QString displayFormatted() const;
};

// Fetches contacts with email addresses from macOS Contacts (CNContactStore).
// If promptIfNeeded is true and status is NotDetermined, requests permission.
// Sets statusOut (if non-null) to a human-readable status string.
QVector<MacContactEntry> fetchMacContacts(bool promptIfNeeded, QString *statusOut = nullptr);

// Returns a short status string for macOS Contacts authorization without prompting.
QString macContactsAccessStatus();

// Opens the native macOS Fonts panel (NSFontPanel) initialized with initialFont.
// Calls onFontChanged whenever the user picks a font/size/trait in NSFontPanel.
void showMacFontPanel(const QFont &initialFont, std::function<void(const QFont &)> onFontChanged);

// Closes the native macOS Fonts panel if it is currently open; returns true if it was closed.
bool closeMacFontPanelIfOpen();

// Opens the native macOS About panel (NSApplication orderFrontStandardAboutPanelWithOptions:).
void showMacAboutPanel();

// Updates the macOS Dock icon badge with the unread count (0 clears the badge).
void setMacDockBadgeCount(quint64 count);

// Renders up to `maxPages` pages of a PDF document to PNG byte arrays using
// macOS CoreGraphics. Sets `totalPagesOut` (if non-null) to the total page count.
QVector<QByteArray> renderPdfPagesToPng(const QByteArray &pdfBytes,
                                        int maxPages = 5,
                                        int maxWidthPx = 900,
                                        int *totalPagesOut = nullptr);

class MacVoiceAudio {
public:
    MacVoiceAudio();
    ~MacVoiceAudio();

    // Records to filePath: wavFormat=true -> 16-bit PCM .wav; wavFormat=false -> AAC .m4a (MP4 audio).
    bool startRecording(const QString &filePath, bool wavFormat, QString *errOut = nullptr);
    bool startRecording(const QString &filePath, const QString &format, QString *errOut = nullptr);
    void stopRecording();
    bool isRecording() const;
    float currentRecordingLevel() const; // normalized 0.0..1.0

    bool startPlayback(const QString &filePath, QString *errOut = nullptr);
    bool startPlayback(const QString &filePath, std::function<void()> onFinished, QString *errOut = nullptr);
    void stopPlayback();
    bool isPlaying() const;
    double playbackProgress() const; // 0.0..1.0
    static double audioDurationSecs(const QString &filePath);

private:
    struct Impl;
    Impl *m_impl = nullptr;
};

} // namespace posthutch
