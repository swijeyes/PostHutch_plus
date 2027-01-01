#pragma once

#include "platform/MacWindowChrome.h"

#include <QElapsedTimer>
#include <QFrame>
#include <QString>
#include <QTimer>
#include <QVector>

class QComboBox;
class QLabel;
class QPushButton;
class QToolButton;

namespace posthutch {

class WaveformStripWidget;

class VoiceRecorderBar : public QFrame {
    Q_OBJECT

public:
    explicit VoiceRecorderBar(QWidget *parent = nullptr);
    ~VoiceRecorderBar() override;

    void applyTheme();
    void stopAll();

    bool isRecording() const { return m_isRecording; }
    bool isPlaying() const { return m_isPlaying; }
    bool hasRecording() const { return !m_currentFilePath.isEmpty(); }

signals:
    void voiceNoteReady(const QString &filePath,
                        const QString &displayName,
                        int durationSecs,
                        const QVector<float> &waveform);
    void closeRequested();

private:
    void onRecordClicked();
    void onStopClicked();
    void onPlayClicked();
    void onInsertClicked();
    void onCloseClicked();
    void onSampleTick();
    void updateControlsState();
    void resetForNextTake();
    QString buildOutputPath(const QString &ext) const;
    QString formatElapsed(int totalSecs) const;

    MacVoiceAudio m_audio;
    QTimer m_sampleTimer;
    QElapsedTimer m_elapsedTimer;

    QVector<float> m_waveformSamples;
    QString m_currentFilePath;
    QString m_currentFormat;
    int m_elapsedSecs = 0;
    int m_recordedDurationSecs = 0;
    bool m_isRecording = false;
    bool m_isPlaying = false;

    QPushButton *m_recBtn = nullptr;
    QPushButton *m_stopBtn = nullptr;
    QPushButton *m_playBtn = nullptr;
    WaveformStripWidget *m_waveformWidget = nullptr;
    QLabel *m_timeLabel = nullptr;
    QComboBox *m_formatCombo = nullptr;
    QPushButton *m_insertBtn = nullptr;
    QToolButton *m_closeBtn = nullptr;
};

} // namespace posthutch
