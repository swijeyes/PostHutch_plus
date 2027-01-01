#include "MacSpellChecker.h"
#include "MacWindowChrome.h"

#include <QApplication>
#include <QColorDialog>
#include <QFile>
#include <QFontDialog>
#include <QMessageBox>
#include <QWidget>

namespace posthutch {

// ============================================================================
// Non-macOS (Linux / Windows) platform implementations
// ============================================================================

void configureMacWindowChrome(QWidget *, bool) {}
void setMacWindowSharpCorners(QWidget *, bool) {}
void performMacWindowDrag(QWidget *) {}
void attachMacChildWindow(QWidget *, QWidget *) {}
void detachMacChildWindow(QWidget *, QWidget *) {}

QString MacContactEntry::displayFormatted() const {
    if (name.trimmed().isEmpty()) {
        return email.trimmed();
    }
    return QStringLiteral("%1 <%2>").arg(name.trimmed(), email.trimmed());
}

QPair<QString, QString> MacContactEntry::matchField(const QString &queryLower) const {
    if (queryLower.isEmpty()) return {};
    if (name.toLower().contains(queryLower)) return {QStringLiteral("Name"), name};
    if (email.toLower().contains(queryLower)) return {QStringLiteral("Email"), email};
    return {};
}

QVector<MacContactEntry> fetchMacContacts(bool, QString *statusOut) {
    if (statusOut) {
        *statusOut = QStringLiteral("macOS Address Book integration is only available on macOS.");
    }
    return {};
}

QString macContactsAccessStatus() {
    return QStringLiteral("Unavailable");
}

void showMacAddressBookPanel(
    std::function<void(const QString &, const QString &, const QString &)>) {
    QMessageBox::information(
        QApplication::activeWindow(),
        QStringLiteral("Address Book"),
        QStringLiteral("Native macOS Address Book integration is only available on macOS."));
}

void showMacFontPanel(const QFont &initialFont, std::function<void(const QFont &)> onFontChanged) {
    bool ok = false;
    const QFont chosen = QFontDialog::getFont(
        &ok,
        initialFont,
        QApplication::activeWindow(),
        QStringLiteral("Choose Font"));
    if (ok && onFontChanged) {
        onFontChanged(chosen);
    }
}

bool closeMacFontPanelIfOpen() {
    return false;
}

void showMacColorPanel(const QColor &initialColor, std::function<void(const QColor &)> onColorChanged) {
    const QColor chosen = QColorDialog::getColor(
        initialColor,
        QApplication::activeWindow(),
        QStringLiteral("Choose Color"));
    if (chosen.isValid() && onColorChanged) {
        onColorChanged(chosen);
    }
}

void showMacSpellingPanel() {}

bool applyMacQuarantineToFile(const QString &filePath, QString *errOut) {
#ifdef Q_OS_WIN
    QFile motw(filePath + QStringLiteral(":Zone.Identifier"));
    if (motw.open(QIODevice::WriteOnly | QIODevice::Truncate)) {
        motw.write("[ZoneTransfer]\r\nZoneId=3\r\n");
        motw.close();
        return true;
    }
    if (errOut) {
        *errOut = motw.errorString();
    }
    return false;
#else
    Q_UNUSED(filePath);
    Q_UNUSED(errOut);
    return true;
#endif
}

bool isValidPdfMagic(const QByteArray &bytes) {
    const qsizetype limit = qMin<qsizetype>(bytes.size(), 1024);
    return bytes.left(limit).contains("%PDF-");
}

void showMacAboutPanel() {
    QMessageBox::about(
        QApplication::activeWindow(),
        QStringLiteral("About Posthutch+"),
        QStringLiteral(
            "<h3>Posthutch+ 1.0</h3>"
            "<p>Offline-first, memory-safe desktop email client.</p>"
            "<p>Copyright &copy; 2026 Sanjeeva Wijeyesakere<br>"
            "Licensed under AGPL-3.0-or-later.</p>"));
}

void setMacDockBadgeCount(quint64) {}

QVector<QByteArray> renderPdfPagesToPng(const QByteArray &, int, int, int *totalPagesOut) {
    if (totalPagesOut) {
        *totalPagesOut = 0;
    }
    return {};
}

struct MacVoiceAudio::Impl {};

MacVoiceAudio::MacVoiceAudio() = default;
MacVoiceAudio::~MacVoiceAudio() = default;

bool MacVoiceAudio::startRecording(const QString &, bool, QString *errOut) {
    if (errOut) {
        *errOut = QStringLiteral("Voice Note recording requires macOS AVFoundation.");
    }
    return false;
}

bool MacVoiceAudio::startRecording(const QString &, const QString &, QString *errOut) {
    if (errOut) {
        *errOut = QStringLiteral("Voice Note recording requires macOS AVFoundation.");
    }
    return false;
}

void MacVoiceAudio::stopRecording() {}
bool MacVoiceAudio::isRecording() const { return false; }
float MacVoiceAudio::currentRecordingLevel() const { return 0.0f; }

bool MacVoiceAudio::startPlayback(const QString &, QString *errOut) {
    if (errOut) {
        *errOut = QStringLiteral("Voice Note playback requires macOS AVFoundation.");
    }
    return false;
}

bool MacVoiceAudio::startPlayback(const QString &, std::function<void()>, QString *errOut) {
    if (errOut) {
        *errOut = QStringLiteral("Voice Note playback requires macOS AVFoundation.");
    }
    return false;
}

void MacVoiceAudio::stopPlayback() {}
bool MacVoiceAudio::isPlaying() const { return false; }
double MacVoiceAudio::playbackProgress() const { return 0.0; }
double MacVoiceAudio::audioDurationSecs(const QString &) { return 0.0; }

// Spell checker safe no-ops on non-macOS
int createMacSpellDocumentTag() { return 0; }
void closeMacSpellDocumentTag(int) {}
QVector<QPair<int, int>> findMacMisspelledRanges(const QString &, int) { return {}; }
QStringList macSpellingGuesses(const QString &, int) { return {}; }
void macLearnSpellingWord(const QString &) {}
void macIgnoreSpellingWord(const QString &, int) {}

} // namespace posthutch
