#include "VoiceRecorderBar.h"

#include "theme/Appearance.h"
#include "theme/Palette.h"

#include <QComboBox>
#include <QDateTime>
#include <QDir>
#include <QFileInfo>
#include <QHBoxLayout>
#include <QLabel>
#include <QLinearGradient>
#include <QPainter>
#include <QPainterPath>
#include <QPushButton>
#include <QStandardPaths>
#include <QToolButton>
#include <QtGlobal>

#include <algorithm>
#include <cmath>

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

QIcon makeDotIcon(const QColor &color, int size = 12) {
    QPixmap pm(size * 2, size * 2);
    pm.setDevicePixelRatio(2.0);
    pm.fill(Qt::transparent);
    QPainter p(&pm);
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setPen(Qt::NoPen);
    p.setBrush(color);
    p.drawEllipse(QRectF(1.5, 1.5, size - 3.0, size - 3.0));
    return QIcon(pm);
}

QIcon makeStopSquareIcon(const QColor &color, int size = 12) {
    QPixmap pm(size * 2, size * 2);
    pm.setDevicePixelRatio(2.0);
    pm.fill(Qt::transparent);
    QPainter p(&pm);
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setPen(Qt::NoPen);
    p.setBrush(color);
    p.drawRoundedRect(QRectF(2.0, 2.0, size - 4.0, size - 4.0), 1.5, 1.5);
    return QIcon(pm);
}

QIcon makePlayTriangleIcon(const QColor &color, int size = 12) {
    QPixmap pm(size * 2, size * 2);
    pm.setDevicePixelRatio(2.0);
    pm.fill(Qt::transparent);
    QPainter p(&pm);
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setPen(Qt::NoPen);
    p.setBrush(color);
    QPainterPath path;
    path.moveTo(2.5, 1.5);
    path.lineTo(size - 2.0, size / 2.0);
    path.lineTo(2.5, size - 1.5);
    path.closeSubpath();
    p.drawPath(path);
    return QIcon(pm);
}

QVector<float> downsampleWaveform(const QVector<float> &samples, int targetCount) {
    if (targetCount <= 0) {
        return {};
    }
    if (samples.isEmpty()) {
        return QVector<float>(targetCount, 0.08f);
    }
    if (samples.size() <= targetCount) {
        QVector<float> out = samples;
        while (out.size() < targetCount) {
            out.append(0.06f);
        }
        return out;
    }
    QVector<float> out;
    out.reserve(targetCount);
    const double step = static_cast<double>(samples.size()) / static_cast<double>(targetCount);
    for (int i = 0; i < targetCount; ++i) {
        const int start = static_cast<int>(i * step);
        const int end = std::min(static_cast<int>(samples.size()), static_cast<int>((i + 1) * step) + 1);
        float peak = 0.0f;
        for (int j = start; j < end; ++j) {
            peak = std::max(peak, samples.at(j));
        }
        out.append(std::clamp(peak, 0.05f, 1.0f));
    }
    return out;
}

} // namespace

class WaveformStripWidget : public QWidget {
public:
    explicit WaveformStripWidget(QWidget *parent = nullptr)
        : QWidget(parent) {
        setMinimumWidth(120);
        setSizePolicy(QSizePolicy::Expanding, QSizePolicy::Fixed);
        setFixedHeight(30);
    }

    void setSamples(const QVector<float> &samples) {
        m_samples = samples;
        update();
    }

    void setTheme(ThemeChoice theme, bool dark) {
        m_theme = theme;
        m_dark = dark;
        update();
    }

    void setState(bool recording, bool playing, qreal progress) {
        m_recording = recording;
        m_playing = playing;
        m_progress = std::clamp(progress, 0.0, 1.0);
        update();
    }

    void setInlineTimeText(const QString &text) {
        m_inlineTimeText = text;
        update();
    }

protected:
    void paintEvent(QPaintEvent *) override {
        QPainter p(this);
        p.setRenderHint(QPainter::Antialiasing, true);

        const QRectF r = QRectF(rect()).adjusted(0.5, 0.5, -0.5, -0.5);
        const bool isClassic = (m_theme == ThemeChoice::ClassicApp);
        const bool isUltra = (m_theme == ThemeChoice::UltraModern);

        qreal rightReserve = 6.0;
        if (isClassic) {
            // Classic dark recessed waveform well
            p.setPen(QPen(QColor(0x28, 0x30, 0x3A), 1.0));
            p.setBrush(QColor(0x36, 0x40, 0x4E));
            p.drawRect(r);
            rightReserve = 42.0;
        }

        const qreal midY = r.center().y();
        const qreal leftX = r.left() + 8.0;
        const qreal rightX = r.right() - rightReserve;
        const qreal usableW = std::max<qreal>(20.0, rightX - leftX);
        const qreal maxHalfH = (r.height() - 8.0) * 0.5;

        // Baseline
        QColor baselineColor = isClassic ? QColor(255, 255, 255, 55)
                                         : (m_dark ? QColor(255, 255, 255, 45) : QColor(0, 0, 0, 32));
        p.setPen(QPen(baselineColor, 1.0));
        p.drawLine(QPointF(leftX, midY), QPointF(rightX, midY));

        const qreal barW = 2.0;
        const qreal gap = 2.0;
        const qreal stride = barW + gap;
        const int maxBars = std::max(8, static_cast<int>(usableW / stride));

        QVector<float> bars;
        if (m_samples.isEmpty()) {
            // Subtle idle bars so the strip reads clearly as an audio waveform
            bars.reserve(maxBars);
            for (int i = 0; i < maxBars; ++i) {
                bars.append(0.06f);
            }
        } else if (m_isRecordingPreview()) {
            const int take = std::min(static_cast<int>(m_samples.size()), maxBars);
            bars = m_samples.mid(m_samples.size() - take, take);
        } else {
            bars = downsampleWaveform(m_samples, maxBars);
        }

        // Ultra Modern crimson-to-blue gradient
        QLinearGradient ultraGrad(leftX, midY, rightX, midY);
        ultraGrad.setColorAt(0.0, QColor(0xE1, 0x1D, 0x48));
        ultraGrad.setColorAt(0.45, QColor(0x8B, 0x5C, 0xF6));
        ultraGrad.setColorAt(1.0, QColor(0x0A, 0x84, 0xFF));

        const qreal totalBarsW = bars.size() * stride;
        const qreal startX = leftX + (isClassic ? 0.0 : std::max<qreal>(0.0, (usableW - totalBarsW) * 0.5));

        p.setPen(Qt::NoPen);
        for (int i = 0; i < bars.size(); ++i) {
            const float lvl = std::clamp(bars.at(i), 0.05f, 1.0f);
            const qreal halfH = std::max<qreal>(1.5, lvl * maxHalfH);
            const qreal x = startX + i * stride;
            const qreal frac = bars.size() > 1 ? static_cast<qreal>(i) / (bars.size() - 1) : 0.0;

            if (isClassic) {
                if (m_playing && frac <= m_progress) {
                    p.setBrush(QColor(0x67, 0xE8, 0xF9));
                } else {
                    p.setBrush(QColor(0x4A, 0xDE, 0x80).darker(m_recording ? 95 : 108));
                    if (frac > 0.6 && lvl > 0.25f) {
                        p.setBrush(QColor(0x22, 0xD3, 0xEE));
                    }
                }
            } else if (isUltra) {
                if (m_samples.isEmpty()) {
                    p.setBrush(m_dark ? QColor(255, 255, 255, 50) : QColor(0, 0, 0, 35));
                } else {
                    p.setBrush(ultraGrad);
                }
            } else {
                // Modern Flat blue waveform
                if (m_samples.isEmpty()) {
                    p.setBrush(m_dark ? QColor(0x60, 0xA5, 0xFA, 90) : QColor(0x0A, 0x84, 0xFF, 70));
                } else if (m_playing && frac > m_progress) {
                    p.setBrush(m_dark ? QColor(0x60, 0xA5, 0xFA, 110) : QColor(0x0A, 0x84, 0xFF, 115));
                } else {
                    p.setBrush(m_dark ? QColor(0x60, 0xA5, 0xFA) : QColor(0x0A, 0x84, 0xFF));
                }
            }
            p.drawRoundedRect(QRectF(x, midY - halfH, barW, halfH * 2.0), 1.0, 1.0);
        }

        if (isClassic && !m_inlineTimeText.isEmpty()) {
            p.setPen(QColor(0xD8, 0xE0, 0xEA));
            QFont f = font();
            f.setPointSizeF(11.0);
            p.setFont(f);
            p.drawText(QRectF(rightX + 2.0, r.top(), 38.0, r.height()),
                       Qt::AlignCenter,
                       m_inlineTimeText);
        }
    }

private:
    bool m_isRecordingPreview() const { return m_recording; }

    QVector<float> m_samples;
    ThemeChoice m_theme = ThemeChoice::ModernFlat;
    bool m_dark = false;
    bool m_recording = false;
    bool m_playing = false;
    qreal m_progress = 0.0;
    QString m_inlineTimeText = QStringLiteral("0:00");
};

VoiceRecorderBar::VoiceRecorderBar(QWidget *parent)
    : QFrame(parent) {
    setObjectName(QStringLiteral("voiceRecorderBar"));
    setFixedHeight(50);

    auto *lay = new QHBoxLayout(this);
    lay->setContentsMargins(12, 6, 12, 6);
    lay->setSpacing(6);

    m_recBtn = new QPushButton(tr("Rec"), this);
    m_recBtn->setFocusPolicy(Qt::NoFocus);
    m_recBtn->setCursor(Qt::PointingHandCursor);
    m_recBtn->setToolTip(tr("Record voice note"));

    m_stopBtn = new QPushButton(tr("Stop"), this);
    m_stopBtn->setFocusPolicy(Qt::NoFocus);
    m_stopBtn->setCursor(Qt::PointingHandCursor);
    m_stopBtn->setToolTip(tr("Stop recording or playback"));

    m_playBtn = new QPushButton(tr("Play"), this);
    m_playBtn->setFocusPolicy(Qt::NoFocus);
    m_playBtn->setCursor(Qt::PointingHandCursor);
    m_playBtn->setToolTip(tr("Preview recorded voice note"));

    m_waveformWidget = new WaveformStripWidget(this);

    m_timeLabel = new QLabel(QStringLiteral("0:00"), this);
    m_timeLabel->setFixedWidth(36);
    m_timeLabel->setAlignment(Qt::AlignCenter);

    m_formatCombo = new QComboBox(this);
    m_formatCombo->addItem(tr("WAV (PCM)"), QStringLiteral("wav"));
    m_formatCombo->addItem(tr("MP4 Audio (.m4a)"), QStringLiteral("m4a"));
    m_formatCombo->setCurrentIndex(0);
    m_formatCombo->setFocusPolicy(Qt::NoFocus);

    m_insertBtn = new QPushButton(tr("Insert Inline"), this);
    m_insertBtn->setFocusPolicy(Qt::NoFocus);
    m_insertBtn->setCursor(Qt::PointingHandCursor);
    m_insertBtn->setToolTip(tr("Insert voice note inline into the message"));

    m_closeBtn = new QToolButton(this);
    m_closeBtn->setText(QStringLiteral("\u00d7"));
    m_closeBtn->setFocusPolicy(Qt::NoFocus);
    m_closeBtn->setCursor(Qt::PointingHandCursor);
    m_closeBtn->setToolTip(tr("Close voice recorder"));

    lay->addWidget(m_recBtn, 0);
    lay->addWidget(m_stopBtn, 0);
    lay->addWidget(m_playBtn, 0);
    lay->addWidget(m_waveformWidget, 1);
    lay->addWidget(m_timeLabel, 0);
    lay->addWidget(m_formatCombo, 0);
    lay->addWidget(m_insertBtn, 0);
    lay->addWidget(m_closeBtn, 0);

    m_sampleTimer.setInterval(50);
    connect(&m_sampleTimer, &QTimer::timeout, this, &VoiceRecorderBar::onSampleTick);

    connect(m_recBtn, &QPushButton::clicked, this, &VoiceRecorderBar::onRecordClicked);
    connect(m_stopBtn, &QPushButton::clicked, this, &VoiceRecorderBar::onStopClicked);
    connect(m_playBtn, &QPushButton::clicked, this, &VoiceRecorderBar::onPlayClicked);
    connect(m_insertBtn, &QPushButton::clicked, this, &VoiceRecorderBar::onInsertClicked);
    connect(m_closeBtn, &QToolButton::clicked, this, &VoiceRecorderBar::onCloseClicked);

    applyTheme();
    updateControlsState();
}

VoiceRecorderBar::~VoiceRecorderBar() {
    stopAll();
}

void VoiceRecorderBar::applyTheme() {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);
    const bool isClassic = (s.theme == ThemeChoice::ClassicApp);
    const bool isUltra = (s.theme == ThemeChoice::UltraModern);

    if (m_waveformWidget) {
        m_waveformWidget->setTheme(s.theme, dark);
    }

    if (isClassic) {
        setStyleSheet(
            QStringLiteral("QFrame#voiceRecorderBar { background: #495464; "
                           "border-top: 1px solid #2D3540; border-bottom: 1px solid #2D3540; }"));
        const QString classicBtnQss = QStringLiteral(
            "QPushButton { background: qlineargradient(x1:0,y1:0,x2:0,y2:1, stop:0 #F3F5F8, stop:1 #D7DCE3);"
            "color: #1A1D21; font-size: 11px; font-weight: 600; padding: 3px 10px; border-radius: 2px;"
            "border-top: 1px solid #FFFFFF; border-left: 1px solid #FFFFFF;"
            "border-right: 1px solid #303741; border-bottom: 1px solid #303741; }"
            "QPushButton:pressed { background: #C7CDD6;"
            "border-top: 1px solid #303741; border-left: 1px solid #303741;"
            "border-right: 1px solid #FFFFFF; border-bottom: 1px solid #FFFFFF; }"
            "QPushButton:disabled { color: #7B838E; background: #CFD4DC; }");
        m_recBtn->setStyleSheet(classicBtnQss);
        m_stopBtn->setStyleSheet(classicBtnQss);
        m_playBtn->setStyleSheet(classicBtnQss);
        m_insertBtn->setStyleSheet(classicBtnQss);
        m_closeBtn->setStyleSheet(
            QStringLiteral(
                "QToolButton { background: qlineargradient(x1:0,y1:0,x2:0,y2:1, stop:0 #F3F5F8, stop:1 #D7DCE3);"
                "color: #1A1D21; font-size: 14px; font-weight: 600; padding: 0 6px; border-radius: 2px;"
                "border-top: 1px solid #FFFFFF; border-left: 1px solid #FFFFFF;"
                "border-right: 1px solid #303741; border-bottom: 1px solid #303741; }"
                "QToolButton:pressed { background: #C7CDD6; }"));
        m_recBtn->setIcon(makeDotIcon(QColor(0xE1, 0x1D, 0x48), 10));
        m_stopBtn->setIcon(makeStopSquareIcon(QColor(0x37, 0x41, 0x51), 10));
        m_playBtn->setIcon(makePlayTriangleIcon(QColor(0x1F, 0x29, 0x37), 10));
        m_recBtn->setText(m_isRecording ? tr("Stop") : tr("Rec"));
        m_stopBtn->setText(tr("Stop"));
        m_playBtn->setText(m_isPlaying ? tr("Stop") : tr("Play"));
        m_insertBtn->setText(tr("Insert Inline"));
        m_stopBtn->setVisible(true);
        m_timeLabel->setVisible(false);
    } else if (isUltra) {
        setStyleSheet(
            QStringLiteral("QFrame#voiceRecorderBar { background: %1; "
                           "border: 1px solid %2; border-radius: 14px; margin: 4px 12px; }")
                .arg(dark ? QStringLiteral("rgba(42,46,56,0.88)") : QStringLiteral("rgba(248,250,253,0.92)"))
                .arg(qssColor(c.border)));
        m_recBtn->setIcon(makeDotIcon(QColor(0xE1, 0x1D, 0x48), 14));
        m_recBtn->setText(QString());
        m_recBtn->setFixedSize(30, 30);
        m_recBtn->setStyleSheet(
            QStringLiteral("QPushButton { background: %1; border: 1.5px solid #E11D48; border-radius: 15px; }"
                           "QPushButton:hover { background: rgba(225,29,72,0.12); }")
                .arg(dark ? QStringLiteral("rgba(225,29,72,0.18)") : QStringLiteral("rgba(255,255,255,0.9)")));
        m_stopBtn->setVisible(false);
        m_playBtn->setIcon(makePlayTriangleIcon(dark ? QColor(0xD1, 0xD5, 0xDB) : QColor(0x4B, 0x55, 0x63), 12));
        m_playBtn->setText(QString());
        m_playBtn->setFixedSize(26, 26);
        m_playBtn->setStyleSheet(
            QStringLiteral("QPushButton { background: transparent; border: none; border-radius: 13px; }"
                           "QPushButton:hover { background: %1; }")
                .arg(qssColor(c.inactiveSel)));
        m_insertBtn->setText(tr("Insert"));
        m_insertBtn->setStyleSheet(
            QStringLiteral(
                "QPushButton { background: %1; color: %2; border: 1px solid %3; border-radius: 12px;"
                "font-size: 11.5px; font-weight: 600; padding: 4px 12px; }"
                "QPushButton:hover { background: %4; }"
                "QPushButton:disabled { color: %5; background: transparent; border-color: %6; }")
                .arg(dark ? QStringLiteral("rgba(10,132,255,0.25)") : QStringLiteral("rgba(10,132,255,0.12)"))
                .arg(dark ? QStringLiteral("#7CC0FF") : QStringLiteral("#0A66D6"))
                .arg(dark ? QStringLiteral("rgba(10,132,255,0.35)") : QStringLiteral("rgba(10,132,255,0.22)"))
                .arg(dark ? QStringLiteral("rgba(10,132,255,0.38)") : QStringLiteral("rgba(10,132,255,0.20)"))
                .arg(qssColor(c.muted))
                .arg(qssColor(c.hairline)));
        m_closeBtn->setStyleSheet(
            QStringLiteral("QToolButton { background: transparent; border: none; font-size: 15px; color: %1; padding: 0 4px; }"
                           "QToolButton:hover { color: %2; }")
                .arg(qssColor(c.dim))
                .arg(qssColor(c.text)));
        m_timeLabel->setVisible(true);
        m_timeLabel->setStyleSheet(
            QStringLiteral("font-size: 11.5px; font-weight: 500; color: %1; background: transparent;").arg(qssColor(c.text)));
    } else {
        // Modern Flat (recessed light-slate strip)
        setStyleSheet(
            QStringLiteral("QFrame#voiceRecorderBar { background: %1; "
                           "border-top: 1px solid %2; border-bottom: 1px solid %2; }")
                .arg(dark ? QStringLiteral("#2A2F38") : QStringLiteral("#E9EDF3"))
                .arg(qssColor(c.border)));
        m_recBtn->setIcon(makeDotIcon(QColor(0xE1, 0x1D, 0x48), 14));
        m_recBtn->setText(QString());
        m_recBtn->setFixedSize(28, 28);
        m_recBtn->setStyleSheet(
            QStringLiteral("QPushButton { background: transparent; border: 1.5px solid #E11D48; border-radius: 14px; }"
                           "QPushButton:hover { background: rgba(225,29,72,0.10); }"));
        m_stopBtn->setVisible(true);
        m_stopBtn->setIcon(makeStopSquareIcon(dark ? QColor(0xD1, 0xD5, 0xDB) : QColor(0x37, 0x41, 0x51), 11));
        m_stopBtn->setText(QString());
        m_stopBtn->setFixedSize(26, 26);
        m_stopBtn->setStyleSheet(
            QStringLiteral("QPushButton { background: transparent; border: none; border-radius: 5px; }"
                           "QPushButton:hover { background: %1; }")
                .arg(dark ? QStringLiteral("rgba(255,255,255,0.10)") : QStringLiteral("rgba(0,0,0,0.06)")));
        m_playBtn->setIcon(makePlayTriangleIcon(dark ? QColor(0x60, 0xA5, 0xFA) : QColor(0x0A, 0x84, 0xFF), 12));
        m_playBtn->setText(QString());
        m_playBtn->setFixedSize(26, 26);
        m_playBtn->setStyleSheet(
            QStringLiteral("QPushButton { background: transparent; border: none; border-radius: 5px; }"
                           "QPushButton:hover { background: %1; }")
                .arg(dark ? QStringLiteral("rgba(255,255,255,0.10)") : QStringLiteral("rgba(0,0,0,0.06)")));
        m_insertBtn->setText(tr("Insert Inline"));
        m_insertBtn->setStyleSheet(
            QStringLiteral(
                "QPushButton { background: #0A84FF; color: #FFFFFF; border: none; border-radius: 6px;"
                "font-size: 11.5px; font-weight: 600; padding: 5px 12px; }"
                "QPushButton:hover { background: #0070E0; }"
                "QPushButton:disabled { background: %1; color: %2; }")
                .arg(dark ? QStringLiteral("rgba(255,255,255,0.10)") : QStringLiteral("rgba(0,0,0,0.08)"))
                .arg(qssColor(c.muted)));
        m_closeBtn->setStyleSheet(
            QStringLiteral("QToolButton { background: transparent; border: none; font-size: 15px; color: %1; padding: 0 4px; }"
                           "QToolButton:hover { color: %2; }")
                .arg(qssColor(c.dim))
                .arg(qssColor(c.text)));
        m_timeLabel->setVisible(true);
        m_timeLabel->setStyleSheet(
            QStringLiteral("font-size: 11.5px; font-weight: 500; color: %1; background: transparent;").arg(qssColor(c.text)));
    }

    if (!isClassic) {
        m_stopBtn->setMinimumSize(26, 26);
        m_playBtn->setMinimumSize(26, 26);
        m_recBtn->setMinimumSize(28, 28);
    } else {
        m_recBtn->setMinimumSize(0, 0);
        m_recBtn->setMaximumSize(QWIDGETSIZE_MAX, QWIDGETSIZE_MAX);
        m_stopBtn->setMinimumSize(0, 0);
        m_stopBtn->setMaximumSize(QWIDGETSIZE_MAX, QWIDGETSIZE_MAX);
        m_playBtn->setMinimumSize(0, 0);
        m_playBtn->setMaximumSize(QWIDGETSIZE_MAX, QWIDGETSIZE_MAX);
    }
}

void VoiceRecorderBar::stopAll() {
    m_sampleTimer.stop();
    if (m_isRecording) {
        m_audio.stopRecording();
        m_isRecording = false;
        m_recordedDurationSecs = std::max(1, m_elapsedSecs);
    }
    if (m_isPlaying) {
        m_audio.stopPlayback();
        m_isPlaying = false;
    }
    if (m_waveformWidget) {
        m_waveformWidget->setState(false, false, 0.0);
    }
    updateControlsState();
}

void VoiceRecorderBar::onRecordClicked() {
    if (m_isRecording) {
        onStopClicked();
        return;
    }
    if (m_isPlaying) {
        m_audio.stopPlayback();
        m_isPlaying = false;
    }

    const QString ext = m_formatCombo ? m_formatCombo->currentData().toString() : QStringLiteral("wav");
    const QString path = buildOutputPath(ext);
    QString err;
    if (!m_audio.startRecording(path, ext, &err)) {
        return;
    }

    m_currentFilePath = path;
    m_currentFormat = ext;
    m_waveformSamples.clear();
    m_elapsedSecs = 0;
    m_recordedDurationSecs = 0;
    m_isRecording = true;
    m_elapsedTimer.restart();
    m_sampleTimer.start();

    if (m_waveformWidget) {
        m_waveformWidget->setSamples({});
        m_waveformWidget->setState(true, false, 0.0);
        m_waveformWidget->setInlineTimeText(QStringLiteral("0:00"));
    }
    if (m_timeLabel) {
        m_timeLabel->setText(QStringLiteral("0:00"));
    }
    updateControlsState();
}

void VoiceRecorderBar::onStopClicked() {
    if (!m_isRecording && !m_isPlaying) {
        return;
    }
    stopAll();
    const QString timeStr = formatElapsed(m_recordedDurationSecs);
    if (m_timeLabel) m_timeLabel->setText(timeStr);
    if (m_waveformWidget) m_waveformWidget->setInlineTimeText(timeStr);
}

void VoiceRecorderBar::onPlayClicked() {
    if (m_isRecording) {
        onStopClicked();
    }
    if (m_isPlaying) {
        m_audio.stopPlayback();
        m_isPlaying = false;
        m_sampleTimer.stop();
        if (m_waveformWidget) m_waveformWidget->setState(false, false, 0.0);
        updateControlsState();
        return;
    }
    if (m_currentFilePath.isEmpty() || !QFileInfo::exists(m_currentFilePath)) {
        return;
    }

    QString err;
    if (!m_audio.startPlayback(m_currentFilePath, [this]() {
            m_isPlaying = false;
            m_sampleTimer.stop();
            if (m_waveformWidget) {
                m_waveformWidget->setState(false, false, 0.0);
            }
            updateControlsState();
        }, &err)) {
        return;
    }

    m_isPlaying = true;
    m_elapsedTimer.restart();
    m_sampleTimer.start();
    if (m_waveformWidget) {
        m_waveformWidget->setState(false, true, 0.0);
    }
    updateControlsState();
}

void VoiceRecorderBar::onInsertClicked() {
    if (m_isRecording || m_currentFilePath.isEmpty() || !QFileInfo::exists(m_currentFilePath)) {
        return;
    }
    if (m_isPlaying) {
        m_audio.stopPlayback();
        m_isPlaying = false;
        m_sampleTimer.stop();
    }

    const QString filePath = m_currentFilePath;
    const QString displayName = QFileInfo(filePath).fileName();
    const int durationSecs = std::max(1, m_recordedDurationSecs);
    const QVector<float> wave = m_waveformSamples;

    resetForNextTake();
    emit voiceNoteReady(filePath, displayName, durationSecs, wave);
}

void VoiceRecorderBar::onCloseClicked() {
    stopAll();
    emit closeRequested();
}

void VoiceRecorderBar::onSampleTick() {
    if (m_isRecording) {
        const float lvl = std::clamp(m_audio.currentRecordingLevel(), 0.0f, 1.0f);
        // Light visual compression so quiet speech still reads crisply
        const float shaped = std::clamp(static_cast<float>(std::pow(lvl, 0.65)), 0.06f, 1.0f);
        m_waveformSamples.append(shaped);
        m_elapsedSecs = static_cast<int>(m_elapsedTimer.elapsed() / 1000);
        const QString timeStr = formatElapsed(m_elapsedSecs);
        if (m_timeLabel) m_timeLabel->setText(timeStr);
        if (m_waveformWidget) {
            m_waveformWidget->setSamples(m_waveformSamples);
            m_waveformWidget->setInlineTimeText(timeStr);
            m_waveformWidget->setState(true, false, 0.0);
        }
        return;
    }

    if (m_isPlaying) {
        if (!m_audio.isPlaying()) {
            m_isPlaying = false;
            m_sampleTimer.stop();
            if (m_waveformWidget) m_waveformWidget->setState(false, false, 0.0);
            updateControlsState();
            return;
        }
        const qreal totalMs = std::max<qreal>(500.0, m_recordedDurationSecs * 1000.0);
        const qreal prog = static_cast<qreal>(m_elapsedTimer.elapsed()) / totalMs;
        if (m_waveformWidget) {
            m_waveformWidget->setState(false, true, prog);
        }
    }
}

void VoiceRecorderBar::updateControlsState() {
    const bool ready = !m_isRecording && !m_currentFilePath.isEmpty() && QFileInfo::exists(m_currentFilePath);
    const bool isClassic = (ThemeManager::instance().settings().theme == ThemeChoice::ClassicApp);

    if (m_recBtn && isClassic) {
        m_recBtn->setText(m_isRecording ? tr("Stop") : tr("Rec"));
    }
    if (m_stopBtn) {
        m_stopBtn->setEnabled(m_isRecording || m_isPlaying);
    }
    if (m_playBtn) {
        m_playBtn->setEnabled(ready);
        if (isClassic) {
            m_playBtn->setText(m_isPlaying ? tr("Stop") : tr("Play"));
        }
    }
    if (m_formatCombo) {
        m_formatCombo->setEnabled(!m_isRecording);
    }
    if (m_insertBtn) {
        m_insertBtn->setEnabled(ready);
    }
}

void VoiceRecorderBar::resetForNextTake() {
    m_currentFilePath.clear();
    m_currentFormat.clear();
    m_waveformSamples.clear();
    m_elapsedSecs = 0;
    m_recordedDurationSecs = 0;
    m_isRecording = false;
    m_isPlaying = false;
    if (m_timeLabel) {
        m_timeLabel->setText(QStringLiteral("0:00"));
    }
    if (m_waveformWidget) {
        m_waveformWidget->setSamples({});
        m_waveformWidget->setInlineTimeText(QStringLiteral("0:00"));
        m_waveformWidget->setState(false, false, 0.0);
    }
    updateControlsState();
}

QString VoiceRecorderBar::buildOutputPath(const QString &ext) const {
    const QString tempDir = QStandardPaths::writableLocation(QStandardPaths::TempLocation);
    QDir dir(tempDir);
    if (!dir.exists()) {
        dir.mkpath(QStringLiteral("."));
    }
    const QString stamp = QDateTime::currentDateTime().toString(QStringLiteral("yyyyMMdd-HHmmss"));
    const QString safeExt = (ext == QLatin1String("m4a")) ? QStringLiteral("m4a") : QStringLiteral("wav");
    return dir.filePath(QStringLiteral("voice-message-%1.%2").arg(stamp, safeExt));
}

QString VoiceRecorderBar::formatElapsed(int totalSecs) const {
    const int mins = std::max(0, totalSecs) / 60;
    const int secs = std::max(0, totalSecs) % 60;
    return QStringLiteral("%1:%2").arg(mins).arg(secs, 2, 10, QLatin1Char('0'));
}

} // namespace posthutch
