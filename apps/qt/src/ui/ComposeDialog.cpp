#include "ComposeDialog.h"

#include "ToolbarCustomizeDialog.h"
#include "VoiceRecorderBar.h"
#include "core/CoreBridge.h"
#include "platform/MacSpellChecker.h"
#include "platform/MacWindowChrome.h"
#include "theme/Appearance.h"
#include "theme/IconSet.h"
#include "theme/Palette.h"
#include "theme/PosthutchScrollBar.h"

#include <QAbstractTextDocumentLayout>
#include <QApplication>
#include <QCloseEvent>
#include <QComboBox>
#include <QCompleter>
#include <QContextMenuEvent>
#include <QDateTime>
#include <QDir>
#include <QFileDialog>
#include <QFileInfo>
#include <QFrame>
#include <QGuiApplication>
#include <QHBoxLayout>
#include <QHideEvent>
#include <QImage>
#include <QImageReader>
#include <QJsonArray>
#include <QJsonValue>
#include <QKeySequence>
#include <QLabel>
#include <QLineEdit>
#include <QMenu>
#include <QMessageBox>
#include <QMimeData>
#include <QMimeDatabase>
#include <QMouseEvent>
#include <QPainter>
#include <QPainterPath>
#include <QPushButton>
#include <QScreen>
#include <QScrollArea>
#include <QScrollBar>
#include <QSettings>
#include <QShortcut>
#include <QStringListModel>
#include <QSyntaxHighlighter>
#include <QTextBlock>
#include <QTextCharFormat>
#include <QTextCursor>
#include <QTextDocument>
#include <QTextEdit>
#include <QTextFragment>
#include <QTextImageFormat>
#include <QToolButton>
#include <QUrl>
#include <QVBoxLayout>

#include <algorithm>
#include <cmath>

namespace posthutch {

namespace {

constexpr const char *kComposeToolbarSettingsKey = "toolbar/composeOrder";
constexpr const char *kVoiceLipsCid = "voice-note-lips@posthutch.inline";

class MacSpellHighlighter : public QSyntaxHighlighter {
public:
    MacSpellHighlighter(QTextDocument *doc, int spellTag, bool enabled)
        : QSyntaxHighlighter(doc), m_spellTag(spellTag), m_enabled(enabled) {
        m_misspelledFormat.setUnderlineStyle(QTextCharFormat::SpellCheckUnderline);
        m_misspelledFormat.setUnderlineColor(QColor(0xE1, 0x1D, 0x48));
    }

    void setEnabled(bool enabled) {
        if (m_enabled == enabled) return;
        m_enabled = enabled;
        rehighlight();
    }

    bool isEnabled() const { return m_enabled; }

protected:
    void highlightBlock(const QString &text) override {
        if (!m_enabled || text.isEmpty()) {
            return;
        }
        // Skip quoted reply lines starting with '>' to avoid noise in quoted mail.
        if (text.trimmed().startsWith(QLatin1Char('>'))) {
            return;
        }
        const auto ranges = findMacMisspelledRanges(text, m_spellTag);
        for (const auto &r : ranges) {
            if (r.first >= 0 && r.second > 0 && r.first + r.second <= text.size()) {
                setFormat(r.first, r.second, m_misspelledFormat);
            }
        }
    }

private:
    int m_spellTag = 0;
    bool m_enabled = true;
    QTextCharFormat m_misspelledFormat;
};

class ComposeBodyEdit : public QTextEdit {
public:
    explicit ComposeBodyEdit(QWidget *parent = nullptr) : QTextEdit(parent) {
        m_spellTag = createMacSpellDocumentTag();
        QSettings qs;
        const bool spellOn = qs.value(QStringLiteral("composing/spellCheckEnabled"), true).toBool();
        m_spellHighlighter = new MacSpellHighlighter(document(), m_spellTag, spellOn);
    }

    ~ComposeBodyEdit() override {
        closeMacSpellDocumentTag(m_spellTag);
    }

    std::function<void(const QImage &)> onPastedImage;
    std::function<void(const QString &)> onDroppedFile;

protected:
    void contextMenuEvent(QContextMenuEvent *event) override {
        QMenu *menu = createStandardContextMenu(event->pos());
        if (!menu) {
            return;
        }
        if (m_spellHighlighter && m_spellHighlighter->isEnabled()) {
            QTextCursor cursor = cursorForPosition(event->pos());
            const QString blockText = cursor.block().text();
            const int posInBlock = cursor.positionInBlock();
            const auto ranges = findMacMisspelledRanges(blockText, m_spellTag);
            for (const auto &r : ranges) {
                if (posInBlock >= r.first && posInBlock <= r.first + r.second) {
                    const QString word = blockText.mid(r.first, r.second);
                    const int blockPos = cursor.block().position();
                    const int wordStart = blockPos + r.first;
                    const int wordEnd = wordStart + r.second;

                    QAction *firstAct = menu->actions().isEmpty() ? nullptr : menu->actions().first();
                    const QStringList guesses = macSpellingGuesses(word, m_spellTag);
                    if (guesses.isEmpty()) {
                        auto *noGuess = new QAction(tr("No Guesses Found"), menu);
                        noGuess->setEnabled(false);
                        menu->insertAction(firstAct, noGuess);
                    } else {
                        for (const QString &guess : guesses) {
                            auto *act = new QAction(guess, menu);
                            QFont f = act->font();
                            f.setBold(true);
                            act->setFont(f);
                            connect(act, &QAction::triggered, this, [this, wordStart, wordEnd, guess]() {
                                QTextCursor c(document());
                                c.setPosition(wordStart);
                                c.setPosition(wordEnd, QTextCursor::KeepAnchor);
                                c.insertText(guess);
                            });
                            menu->insertAction(firstAct, act);
                        }
                    }

                    menu->insertSeparator(firstAct);

                    auto *ignoreAct = new QAction(tr("Ignore Spelling"), menu);
                    connect(ignoreAct, &QAction::triggered, this, [this, word]() {
                        macIgnoreSpellingWord(word, m_spellTag);
                        if (m_spellHighlighter) m_spellHighlighter->rehighlight();
                    });
                    menu->insertAction(firstAct, ignoreAct);

                    auto *learnAct = new QAction(tr("Learn Spelling"), menu);
                    connect(learnAct, &QAction::triggered, this, [this, word]() {
                        macLearnSpellingWord(word);
                        if (m_spellHighlighter) m_spellHighlighter->rehighlight();
                    });
                    menu->insertAction(firstAct, learnAct);

                    menu->insertSeparator(firstAct);
                    break;
                }
            }
        }
        menu->exec(event->globalPos());
        delete menu;
    }

    bool canInsertFromMimeData(const QMimeData *source) const override {
        if (source && (source->hasImage() || source->hasUrls())) {
            return true;
        }
        return QTextEdit::canInsertFromMimeData(source);
    }

    void insertFromMimeData(const QMimeData *source) override {
        if (source) {
            if (source->hasUrls()) {
                bool handledLocal = false;
                for (const QUrl &url : source->urls()) {
                    if (url.isLocalFile()) {
                        const QString localPath = url.toLocalFile();
                        if (!localPath.isEmpty() && QFileInfo::exists(localPath)) {
                            if (onDroppedFile) {
                                onDroppedFile(localPath);
                            }
                            handledLocal = true;
                        }
                    }
                }
                if (handledLocal) {
                    return;
                }
            }
            if (source->hasImage()) {
                const QImage img = qvariant_cast<QImage>(source->imageData());
                if (!img.isNull() && onPastedImage) {
                    onPastedImage(img);
                    return;
                }
            }
        }
        QTextEdit::insertFromMimeData(source);
    }

private:
    int m_spellTag = 0;
    MacSpellHighlighter *m_spellHighlighter = nullptr;
};

class ToolbarDividerWidget : public QWidget {
public:
    ToolbarDividerWidget(bool classic, bool ultra, QWidget *parent = nullptr)
        : QWidget(parent), m_classic(classic), m_ultra(ultra) {
        setAttribute(Qt::WA_TranslucentBackground, true);
        if (m_classic) {
            setFixedSize(2, 42);
        } else {
            setFixedSize(1, m_ultra ? 20 : 26);
        }
    }

protected:
    void paintEvent(QPaintEvent *) override {
        QPainter p(this);
        const auto &s = ThemeManager::instance().settings();
        const bool dark = ThemeManager::instance().isDark();
        if (m_classic) {
            const ColorTokens c = colorTokens(s.theme, dark);
            p.fillRect(0, 0, 1, height(), c.bevelLo.darker(115));
            p.fillRect(1, 0, 1, height(), c.bevelHi.lighter(110));
        } else {
            const QColor lineColor = dark ? QColor(255, 255, 255, 55) : QColor(0, 0, 0, 52);
            p.fillRect(0, 0, 1, height(), lineColor);
        }
    }

private:
    bool m_classic = false;
    bool m_ultra = false;
};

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

QString formatDraftAddresses(const QJsonValue &val) {
    if (val.isString()) {
        return val.toString().trimmed();
    }
    if (!val.isArray()) {
        return QString();
    }
    QStringList parts;
    const QJsonArray arr = val.toArray();
    parts.reserve(arr.size());
    for (const QJsonValue &item : arr) {
        if (item.isString()) {
            const QString s = item.toString().trimmed();
            if (!s.isEmpty()) {
                parts.append(s);
            }
        } else if (item.isObject()) {
            const QJsonObject obj = item.toObject();
            const QString name = obj.value(QStringLiteral("name")).toString().trimmed();
            const QString addr = obj.value(QStringLiteral("address")).toString().trimmed();
            if (!name.isEmpty() && !addr.isEmpty()) {
                parts.append(QStringLiteral("%1 <%2>").arg(name, addr));
            } else if (!addr.isEmpty()) {
                parts.append(addr);
            } else if (!name.isEmpty()) {
                parts.append(name);
            }
        }
    }
    return parts.join(QStringLiteral(", "));
}

QJsonArray parseAddressList(const QString &raw) {
    QJsonArray out;
    const QString trimmed = raw.trimmed();
    if (trimmed.isEmpty()) {
        return out;
    }

    QStringList tokens;
    QString current;
    bool inQuotes = false;
    for (int i = 0; i < trimmed.size(); ++i) {
        const QChar ch = trimmed.at(i);
        if (ch == QLatin1Char('"')) {
            inQuotes = !inQuotes;
            current.append(ch);
        } else if (ch == QLatin1Char(',') && !inQuotes) {
            const QString tok = current.trimmed();
            if (!tok.isEmpty()) {
                tokens.append(tok);
            }
            current.clear();
        } else {
            current.append(ch);
        }
    }
    if (!current.trimmed().isEmpty()) {
        tokens.append(current.trimmed());
    }

    for (const QString &tok : tokens) {
        QString name;
        QString addr;
        const int lt = tok.indexOf(QLatin1Char('<'));
        const int gt = tok.indexOf(QLatin1Char('>'), lt + 1);
        if (lt >= 0 && gt > lt) {
            name = tok.left(lt).trimmed();
            if (name.startsWith(QLatin1Char('"')) && name.endsWith(QLatin1Char('"')) && name.size() >= 2) {
                name = name.mid(1, name.size() - 2).trimmed();
            }
            addr = tok.mid(lt + 1, gt - lt - 1).trimmed();
        } else {
            addr = tok.trimmed();
        }

        if (addr.isEmpty()) {
            continue;
        }
        QJsonObject obj;
        if (!name.isEmpty()) {
            obj.insert(QStringLiteral("name"), name);
        }
        obj.insert(QStringLiteral("address"), addr);
        out.append(obj);
    }
    return out;
}

QString formatByteCount(qsizetype bytes) {
    if (bytes < 1024) {
        return QStringLiteral("%1 KB").arg(static_cast<double>(bytes) / 1024.0, 0, 'f', 1);
    }
    if (bytes < 1024 * 1024) {
        return QStringLiteral("%1 KB").arg(static_cast<double>(bytes) / 1024.0, 0, 'f', 0);
    }
    return QStringLiteral("%1 MB").arg(static_cast<double>(bytes) / (1024.0 * 1024.0), 0, 'f', 1);
}

QString formatDurationMMSS(int secs) {
    const int s = std::max(0, secs);
    return QStringLiteral("%1:%2").arg(s / 60).arg(s % 60, 2, 10, QLatin1Char('0'));
}

void clearLayoutItems(QLayout *layout) {
    if (!layout) return;
    while (QLayoutItem *item = layout->takeAt(0)) {
        if (QWidget *w = item->widget()) {
            w->hide();
            w->deleteLater();
        } else if (QLayout *child = item->layout()) {
            clearLayoutItems(child);
        }
        delete item;
    }
}

QString formatAccountDisplay(const QJsonObject &acctObj) {
    const QJsonObject cfg = acctObj.value(QStringLiteral("config")).toObject();
    const QString displayName = cfg.value(QStringLiteral("display_name")).toString().trimmed();
    const QString email = cfg.value(QStringLiteral("email")).toString().trimmed();
    const QString acctName = cfg.value(QStringLiteral("account_name")).toString().trimmed();
    const QString labelName = !displayName.isEmpty() ? displayName : acctName;
    if (!labelName.isEmpty() && !email.isEmpty()) {
        return QStringLiteral("%1 <%2>").arg(labelName, email);
    }
    if (!email.isEmpty()) {
        return email;
    }
    return labelName.isEmpty() ? QObject::tr("Account") : labelName;
}

void drawLipsVector(QPainter *p, const QRectF &box) {
    p->save();
    p->setRenderHint(QPainter::Antialiasing, true);

    const qreal w = box.width();
    const qreal h = w * 0.56;
    const qreal cx = box.center().x();
    const qreal cy = box.center().y();
    const qreal left = cx - w * 0.46;
    const qreal right = cx + w * 0.46;

    // Upper lip
    QPainterPath upper;
    upper.moveTo(left, cy);
    upper.cubicTo(cx - w * 0.24, cy - h * 0.65,
                  cx - w * 0.08, cy - h * 0.55,
                  cx, cy - h * 0.30);
    upper.cubicTo(cx + w * 0.08, cy - h * 0.55,
                  cx + w * 0.24, cy - h * 0.65,
                  right, cy);
    upper.cubicTo(cx + w * 0.16, cy - h * 0.05,
                  cx - w * 0.16, cy - h * 0.05,
                  left, cy);

    // Lower lip
    QPainterPath lower;
    lower.moveTo(left, cy);
    lower.cubicTo(cx - w * 0.18, cy + h * 0.08,
                  cx + w * 0.18, cy + h * 0.08,
                  right, cy);
    lower.cubicTo(cx + w * 0.24, cy + h * 0.62,
                  cx - w * 0.24, cy + h * 0.62,
                  left, cy);

    p->setPen(QPen(QColor(0x9F, 0x12, 0x39), 0.9));
    p->setBrush(QColor(0xE1, 0x1D, 0x48));
    p->drawPath(upper);
    p->setBrush(QColor(0xF4, 0x3F, 0x5E));
    p->drawPath(lower);

    // Subtle specular highlight
    p->setPen(Qt::NoPen);
    p->setBrush(QColor(255, 255, 255, 110));
    p->drawEllipse(QRectF(cx - w * 0.12, cy + h * 0.16, w * 0.24, h * 0.14));

    p->restore();
}

QVector<float> parseWaveformString(const QString &encoded, int targetBars) {
    QVector<float> raw;
    if (!encoded.isEmpty()) {
        const QStringList parts = encoded.split(QLatin1Char(','), Qt::SkipEmptyParts);
        raw.reserve(parts.size());
        for (const QString &pt : parts) {
            bool ok = false;
            const float v = pt.toFloat(&ok);
            if (ok) {
                raw.append(std::clamp(v, 0.08f, 1.0f));
            }
        }
    }
    if (raw.isEmpty()) {
        static constexpr float kFallback[] = {
            0.22f, 0.45f, 0.72f, 0.35f, 0.60f, 0.92f, 0.50f, 0.30f,
            0.68f, 0.85f, 0.42f, 0.28f, 0.55f, 0.78f, 0.40f, 0.25f,
            0.62f, 0.90f, 0.48f, 0.34f, 0.74f, 0.52f, 0.30f, 0.20f
        };
        QVector<float> out;
        out.reserve(targetBars);
        for (int i = 0; i < targetBars; ++i) {
            out.append(kFallback[i % 24]);
        }
        return out;
    }
    if (raw.size() == targetBars) {
        return raw;
    }
    QVector<float> out;
    out.reserve(targetBars);
    const double step = static_cast<double>(raw.size()) / static_cast<double>(targetBars);
    for (int i = 0; i < targetBars; ++i) {
        const int start = static_cast<int>(i * step);
        const int end = std::min(static_cast<int>(raw.size()), static_cast<int>((i + 1) * step) + 1);
        float peak = 0.08f;
        for (int j = start; j < end; ++j) {
            peak = std::max(peak, raw.at(j));
        }
        out.append(peak);
    }
    return out;
}

QString encodeWaveformString(const QVector<float> &samples) {
    QStringList parts;
    parts.reserve(samples.size());
    for (float v : samples) {
        parts.append(QString::number(std::clamp(v, 0.05f, 1.0f), 'f', 2));
    }
    return parts.join(QLatin1Char(','));
}

} // namespace

// ---------------------------------------------------------------------------
// VoiceTileTextObject
// ---------------------------------------------------------------------------

VoiceTileTextObject::VoiceTileTextObject(QObject *parent)
    : QObject(parent) {}

QSizeF VoiceTileTextObject::intrinsicSize(QTextDocument *, int, const QTextFormat &) {
    return QSizeF(CardWidth, CardHeight);
}

QRectF VoiceTileTextObject::playButtonRect(const QRectF &tileRect, bool isClassic) {
    if (isClassic) {
        return QRectF(tileRect.right() - 104.0, tileRect.center().y() - 12.0, 64.0, 24.0);
    }
    return QRectF(tileRect.left() + 44.0, tileRect.center().y() - 13.0, 26.0, 26.0);
}

QRectF VoiceTileTextObject::removeButtonRect(const QRectF &tileRect, bool isClassic) {
    if (isClassic) {
        return QRectF(tileRect.right() - 34.0, tileRect.center().y() - 12.0, 24.0, 24.0);
    }
    return QRectF(tileRect.right() - 32.0, tileRect.center().y() - 12.0, 24.0, 24.0);
}

void VoiceTileTextObject::drawObject(QPainter *p,
                                     const QRectF &rect,
                                     QTextDocument *,
                                     int,
                                     const QTextFormat &format) {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const bool isClassic = (s.theme == ThemeChoice::ClassicApp);
    const bool isUltra = (s.theme == ThemeChoice::UltraModern);

    const QString displayName = format.property(PropDisplayName).toString();
    const int durationSecs = format.property(PropDurationSecs).toInt();
    const qint64 fileSize = format.property(PropFileSize).toLongLong();
    const QString fmtLabel = format.property(PropFormatLabel).toString();
    const QString waveEncoded = format.property(PropWaveform).toString();
    const bool isPlaying = format.property(PropIsPlaying).toBool();
    const QString durText = formatDurationMMSS(durationSecs);
    const QString sizeText = formatByteCount(static_cast<qsizetype>(fileSize));

    p->save();
    p->setRenderHint(QPainter::Antialiasing, true);

    const QRectF card = rect.adjusted(1.0, 2.0, -1.0, -2.0);
    const QRectF playRect = playButtonRect(card, isClassic);
    const QRectF rmRect = removeButtonRect(card, isClassic);

    if (isClassic) {
        // Recessed light-grey bevel card
        p->setBrush(dark ? QColor(0x36, 0x3C, 0x46) : QColor(0xE8, 0xEC, 0xF1));
        p->setPen(QPen(dark ? QColor(0x1E, 0x22, 0x28) : QColor(0x98, 0xA0, 0xAA), 1.0));
        p->drawRect(card);

        // Bevel highlights
        p->setPen(QPen(dark ? QColor(255, 255, 255, 28) : QColor(255, 255, 255, 220), 1.0));
        p->drawLine(card.topLeft() + QPointF(1, 1), card.topRight() + QPointF(-1, 1));
        p->drawLine(card.topLeft() + QPointF(1, 1), card.bottomLeft() + QPointF(1, -1));

        // Left crimson lips tile
        const QRectF badge(card.left() + 8.0, card.center().y() - 20.0, 40.0, 40.0);
        p->setBrush(dark ? QColor(0x42, 0x49, 0x55) : QColor(0xF3, 0xF5, 0xF8));
        p->setPen(QPen(dark ? QColor(0x22, 0x26, 0x2E) : QColor(0xA6, 0xAE, 0xB8), 1.0));
        p->drawRoundedRect(badge, 3.0, 3.0);
        drawLipsVector(p, badge.adjusted(6.0, 6.0, -6.0, -6.0));

        // Title
        QFont titleFont = p->font();
        titleFont.setPointSizeF(11.5);
        titleFont.setBold(true);
        p->setFont(titleFont);
        p->setPen(dark ? QColor(0xEE, 0xF1, 0xF6) : QColor(0x1A, 0x1D, 0x21));
        p->drawText(QRectF(card.left() + 58.0, card.top() + 5.0, 200.0, 16.0),
                    Qt::AlignLeft | Qt::AlignVCenter,
                    QObject::tr("Voice Note (%1)").arg(durText));

        // Mini waveform bars
        const QRectF waveArea(card.left() + 58.0, card.center().y() - 5.0, 195.0, 16.0);
        const QVector<float> bars = parseWaveformString(waveEncoded, 36);
        p->setPen(Qt::NoPen);
        const qreal stride = waveArea.width() / bars.size();
        for (int i = 0; i < bars.size(); ++i) {
            const qreal bh = std::max<qreal>(2.0, bars.at(i) * (waveArea.height() - 2.0));
            p->setBrush(i % 4 == 0 ? QColor(0x0F, 0x76, 0x6E) : QColor(0x3B, 0x82, 0xF6));
            p->drawRect(QRectF(waveArea.left() + i * stride, waveArea.center().y() - bh * 0.5, 2.0, bh));
        }

        // Subtitle: filename · size
        QFont subFont = p->font();
        subFont.setPointSizeF(10.0);
        subFont.setBold(false);
        p->setFont(subFont);
        p->setPen(dark ? QColor(0xA6, 0xAF, 0xBC) : QColor(0x52, 0x5B, 0x66));
        p->drawText(QRectF(card.left() + 58.0, card.bottom() - 16.0, 200.0, 13.0),
                    Qt::AlignLeft | Qt::AlignVCenter,
                    QStringLiteral("%1 \u00b7 %2").arg(displayName, sizeText));

        // Beveled [▶ Play] / [■ Stop] button
        QLinearGradient btnGrad(playRect.topLeft(), playRect.bottomLeft());
        btnGrad.setColorAt(0.0, dark ? QColor(0x4E, 0x56, 0x64) : QColor(0xF8, 0xFA, 0xFC));
        btnGrad.setColorAt(1.0, dark ? QColor(0x39, 0x40, 0x4B) : QColor(0xDC, 0xE1, 0xE8));
        p->setBrush(btnGrad);
        p->setPen(QPen(dark ? QColor(0x1E, 0x22, 0x28) : QColor(0x8E, 0x97, 0xA3), 1.0));
        p->drawRoundedRect(playRect, 2.0, 2.0);
        p->setPen(dark ? QColor(0xF3, 0xF5, 0xF8) : QColor(0x1F, 0x29, 0x37));
        QFont btnFont = p->font();
        btnFont.setPointSizeF(10.5);
        btnFont.setBold(true);
        p->setFont(btnFont);
        p->drawText(playRect, Qt::AlignCenter, isPlaying ? QObject::tr("\u25a0 Stop") : QObject::tr("\u25b6 Play"));

        // Beveled [×] button
        p->setBrush(btnGrad);
        p->setPen(QPen(dark ? QColor(0x1E, 0x22, 0x28) : QColor(0x8E, 0x97, 0xA3), 1.0));
        p->drawRoundedRect(rmRect, 2.0, 2.0);
        p->setPen(dark ? QColor(0xD1, 0xD5, 0xDB) : QColor(0x37, 0x41, 0x51));
        QFont xFont = p->font();
        xFont.setPointSizeF(13.0);
        p->setFont(xFont);
        p->drawText(rmRect, Qt::AlignCenter, QStringLiteral("\u00d7"));
    } else if (isUltra) {
        // Frosted-glass 12px rounded card
        p->setBrush(dark ? QColor(52, 58, 70, 215) : QColor(246, 248, 252, 235));
        p->setPen(QPen(dark ? QColor(255, 255, 255, 38) : QColor(0, 0, 0, 24), 1.0));
        p->drawRoundedRect(card, 12.0, 12.0);

        // Coral-tinted lips badge
        const QRectF badge(card.left() + 8.0, card.center().y() - 16.0, 32.0, 32.0);
        p->setBrush(dark ? QColor(225, 29, 72, 48) : QColor(255, 233, 238, 255));
        p->setPen(Qt::NoPen);
        p->drawRoundedRect(badge, 9.0, 9.0);
        drawLipsVector(p, badge.adjusted(5.0, 5.0, -5.0, -5.0));

        // Circular blue play/stop button
        p->setBrush(QColor(0x0A, 0x84, 0xFF));
        p->setPen(Qt::NoPen);
        p->drawEllipse(playRect);
        p->setBrush(Qt::white);
        if (isPlaying) {
            p->drawRoundedRect(playRect.adjusted(8.5, 8.5, -8.5, -8.5), 1.5, 1.5);
        } else {
            QPainterPath tri;
            tri.moveTo(playRect.left() + 10.0, playRect.top() + 7.0);
            tri.lineTo(playRect.right() - 7.5, playRect.center().y());
            tri.lineTo(playRect.left() + 10.0, playRect.bottom() - 7.0);
            tri.closeSubpath();
            p->drawPath(tri);
        }

        // Mini waveform
        const QRectF waveArea(card.left() + 78.0, card.center().y() - 10.0, 74.0, 20.0);
        const QVector<float> bars = parseWaveformString(waveEncoded, 14);
        const qreal stride = waveArea.width() / bars.size();
        for (int i = 0; i < bars.size(); ++i) {
            const qreal bh = std::max<qreal>(3.0, bars.at(i) * (waveArea.height() - 2.0));
            p->setBrush(isPlaying ? QColor(0x0A, 0x84, 0xFF)
                                  : (dark ? QColor(0x94, 0xA3, 0xB8) : QColor(0x94, 0xA3, 0xB8)));
            p->drawRoundedRect(QRectF(waveArea.left() + i * stride, waveArea.center().y() - bh * 0.5, 2.5, bh), 1.2, 1.2);
        }

        // Label
        QFont titleFont = p->font();
        titleFont.setPointSizeF(11.5);
        titleFont.setBold(true);
        p->setFont(titleFont);
        p->setPen(dark ? QColor(0xF3, 0xF5, 0xF8) : QColor(0x11, 0x18, 0x27));
        p->drawText(QRectF(card.left() + 162.0, card.top() + 10.0, 175.0, 16.0),
                    Qt::AlignLeft | Qt::AlignVCenter,
                    QObject::tr("Voice Note \u00b7 %1").arg(durText));

        QFont subFont = p->font();
        subFont.setPointSizeF(10.0);
        subFont.setBold(false);
        p->setFont(subFont);
        p->setPen(dark ? QColor(0x9C, 0xA3, 0xAF) : QColor(0x6B, 0x72, 0x80));
        p->drawText(QRectF(card.left() + 162.0, card.bottom() - 24.0, 175.0, 14.0),
                    Qt::AlignLeft | Qt::AlignVCenter,
                    QStringLiteral("%1 \u00b7 %2").arg(fmtLabel, sizeText));

        // × button
        p->setPen(dark ? QColor(0x9C, 0xA3, 0xAF) : QColor(0x6B, 0x72, 0x80));
        QFont xFont = p->font();
        xFont.setPointSizeF(14.0);
        p->setFont(xFont);
        p->drawText(rmRect, Qt::AlignCenter, QStringLiteral("\u00d7"));
    } else {
        // Modern Flat: rounded 8px light cool-grey card
        p->setBrush(dark ? QColor(0x2B, 0x30, 0x39) : QColor(0xF3, 0xF5, 0xF9));
        p->setPen(QPen(dark ? QColor(255, 255, 255, 28) : QColor(0xD0, 0xD7, 0xE2), 1.0));
        p->drawRoundedRect(card, 8.0, 8.0);

        // Lips icon
        drawLipsVector(p, QRectF(card.left() + 11.0, card.center().y() - 12.0, 26.0, 24.0));

        // Circular blue play/stop button
        p->setBrush(QColor(0x0A, 0x84, 0xFF));
        p->setPen(Qt::NoPen);
        p->drawEllipse(playRect);
        p->setBrush(Qt::white);
        if (isPlaying) {
            p->drawRoundedRect(playRect.adjusted(8.5, 8.5, -8.5, -8.5), 1.5, 1.5);
        } else {
            QPainterPath tri;
            tri.moveTo(playRect.left() + 10.0, playRect.top() + 7.0);
            tri.lineTo(playRect.right() - 7.5, playRect.center().y());
            tri.lineTo(playRect.left() + 10.0, playRect.bottom() - 7.0);
            tri.closeSubpath();
            p->drawPath(tri);
        }

        // Blue mini waveform
        const QRectF waveArea(card.left() + 78.0, card.center().y() - 10.0, 56.0, 20.0);
        const QVector<float> bars = parseWaveformString(waveEncoded, 10);
        const qreal stride = waveArea.width() / bars.size();
        for (int i = 0; i < bars.size(); ++i) {
            const qreal bh = std::max<qreal>(3.0, bars.at(i) * (waveArea.height() - 2.0));
            p->setBrush(QColor(0x3B, 0x82, 0xF6));
            p->drawRoundedRect(QRectF(waveArea.left() + i * stride, waveArea.center().y() - bh * 0.5, 2.5, bh), 1.2, 1.2);
        }

        // Label
        QFont titleFont = p->font();
        titleFont.setPointSizeF(11.5);
        titleFont.setBold(true);
        p->setFont(titleFont);
        p->setPen(dark ? QColor(0xF3, 0xF5, 0xF8) : QColor(0x11, 0x18, 0x27));
        p->drawText(QRectF(card.left() + 144.0, card.top() + 10.0, 190.0, 16.0),
                    Qt::AlignLeft | Qt::AlignVCenter,
                    QObject::tr("Voice Note \u00b7 %1").arg(durText));

        QFont subFont = p->font();
        subFont.setPointSizeF(10.0);
        subFont.setBold(false);
        p->setFont(subFont);
        p->setPen(dark ? QColor(0x9C, 0xA3, 0xAF) : QColor(0x6B, 0x72, 0x80));
        p->drawText(QRectF(card.left() + 144.0, card.bottom() - 24.0, 190.0, 14.0),
                    Qt::AlignLeft | Qt::AlignVCenter,
                    QStringLiteral("%1 \u00b7 %2").arg(fmtLabel, sizeText));

        // × remove button
        p->setPen(dark ? QColor(0x9C, 0xA3, 0xAF) : QColor(0x6B, 0x72, 0x80));
        QFont xFont = p->font();
        xFont.setPointSizeF(14.0);
        p->setFont(xFont);
        p->drawText(rmRect, Qt::AlignCenter, QStringLiteral("\u00d7"));
    }

    p->restore();
}

// ---------------------------------------------------------------------------
// ComposeDialog
// ---------------------------------------------------------------------------

ComposeDialog::ComposeDialog(CoreBridge *core,
                             qint64 accountId,
                             const QJsonObject &draft,
                             const QJsonArray &accounts,
                             QWidget *parent)
    : QDialog(parent)
    , m_core(core)
    , m_accountId(accountId)
    , m_draftId(draft.value(QStringLiteral("draft_id")).toInteger(
          draft.value(QStringLiteral("id")).toInteger()))
    , m_accounts(accounts) {
    resize(800, 640);
    setMinimumSize(620, 440);
    {
        QSettings qs;
        const QByteArray geom = qs.value(QLatin1String("window/composeGeometry")).toByteArray();
        if (!geom.isEmpty()) {
            restoreGeometry(geom);
        }

        m_defaultFontFamily = qs.value(QLatin1String("composing/defaultFontFamily")).toString().trimmed();
        m_defaultFontSize = qBound(9, qs.value(QLatin1String("composing/defaultFontSize"), 13).toInt(), 36);
        const int savedZoom = qs.value(QLatin1String("appearance/composeZoomPercent"), 0).toInt();
        m_composeZoomPercent = (savedZoom <= 0) ? automaticComposeZoomPercent() : qBound(50, savedZoom, 250);
    }

    // Override account id if the draft specifies one
    const qint64 draftAccountId = draft.value(QStringLiteral("account_id")).toInteger();
    if (draftAccountId > 0) {
        m_accountId = draftAccountId;
    }

    // Preserve reply threading headers
    m_inReplyTo = draft.value(QStringLiteral("in_reply_to")).toString();
    const QJsonValue refsVal = draft.value(QStringLiteral("references"));
    if (refsVal.isArray()) {
        for (const QJsonValue &rv : refsVal.toArray()) {
            const QString s = rv.toString().trimmed();
            if (!s.isEmpty()) {
                m_references.append(s);
            }
        }
    } else if (refsVal.isString() && !refsVal.toString().trimmed().isEmpty()) {
        m_references = refsVal.toString().trimmed().split(QLatin1Char(' '), Qt::SkipEmptyParts);
    }

    auto *root = new QVBoxLayout(this);
    root->setContentsMargins(0, 0, 0, 0);
    root->setSpacing(0);

    buildToolbar();
    root->addWidget(m_toolbarBar);

    // Header section
    m_headerFrame = new QFrame(this);
    m_headerFrame->setObjectName(QStringLiteral("composeHeaderFrame"));
    m_headerLayout = new QVBoxLayout(m_headerFrame);
    m_headerLayout->setContentsMargins(14, 10, 14, 10);
    m_headerLayout->setSpacing(6);

    // From row (repositioned below Subject in Modern Flat!)
    m_fromRowWidget = new QWidget(m_headerFrame);
    m_fromRowLayout = new QHBoxLayout(m_fromRowWidget);
    m_fromRowLayout->setContentsMargins(0, 0, 0, 0);
    m_fromRowLayout->setSpacing(8);
    auto *fromLbl = new QLabel(tr("From:"), m_fromRowWidget);
    fromLbl->setFixedWidth(58);
    fromLbl->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
    m_fromCombo = new QComboBox(m_fromRowWidget);
    m_fromCombo->setMinimumWidth(240);
    m_fromCombo->setMaximumWidth(340);
    m_fromCombo->setSizePolicy(QSizePolicy::Preferred, QSizePolicy::Fixed);

    m_inlineMetaHolder = new QWidget(m_fromRowWidget);
    m_inlineMetaLayout = new QHBoxLayout(m_inlineMetaHolder);
    m_inlineMetaLayout->setContentsMargins(8, 0, 0, 0);
    m_inlineMetaLayout->setSpacing(6);

    m_usingCaptionLabel = new QLabel(tr("Using:"), m_fromRowWidget);
    m_usingLabel = new QLabel(m_fromRowWidget);
    m_usingLabel->setObjectName(QStringLiteral("composeUsingLabel"));

    m_fromRowLayout->addWidget(fromLbl, 0);
    m_fromRowLayout->addWidget(m_fromCombo, 0);
    m_fromRowLayout->addWidget(m_inlineMetaHolder, 0);
    m_fromRowLayout->addStretch(1);
    m_fromRowLayout->addWidget(m_usingCaptionLabel, 0);
    m_fromRowLayout->addWidget(m_usingLabel, 0);

    // To row
    m_toRowWidget = new QWidget(m_headerFrame);
    auto *toRow = new QHBoxLayout(m_toRowWidget);
    toRow->setContentsMargins(0, 0, 0, 0);
    toRow->setSpacing(8);
    auto *toLbl = new QLabel(tr("To:"), m_toRowWidget);
    toLbl->setFixedWidth(58);
    toLbl->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
    m_toEdit = new QLineEdit(m_toRowWidget);
    m_toEdit->setPlaceholderText(tr("recipient@example.com"));
    toRow->addWidget(toLbl);
    toRow->addWidget(m_toEdit, 1);

    // Cc row
    m_ccRowWidget = new QWidget(m_headerFrame);
    auto *ccRow = new QHBoxLayout(m_ccRowWidget);
    ccRow->setContentsMargins(0, 0, 0, 0);
    ccRow->setSpacing(8);
    auto *ccLbl = new QLabel(tr("Cc:"), m_ccRowWidget);
    ccLbl->setFixedWidth(58);
    ccLbl->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
    m_ccEdit = new QLineEdit(m_ccRowWidget);
    m_ccEdit->setPlaceholderText(tr("cc@example.com"));
    ccRow->addWidget(ccLbl);
    ccRow->addWidget(m_ccEdit, 1);

    // Bcc row
    m_bccRowWidget = new QWidget(m_headerFrame);
    auto *bccRow = new QHBoxLayout(m_bccRowWidget);
    bccRow->setContentsMargins(0, 0, 0, 0);
    bccRow->setSpacing(8);
    auto *bccLbl = new QLabel(tr("Bcc:"), m_bccRowWidget);
    bccLbl->setFixedWidth(58);
    bccLbl->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
    m_bccEdit = new QLineEdit(m_bccRowWidget);
    m_bccEdit->setPlaceholderText(tr("bcc@example.com"));
    bccRow->addWidget(bccLbl);
    bccRow->addWidget(m_bccEdit, 1);

    // Subject row
    m_subjectRowWidget = new QWidget(m_headerFrame);
    auto *subjRow = new QHBoxLayout(m_subjectRowWidget);
    subjRow->setContentsMargins(0, 0, 0, 0);
    subjRow->setSpacing(8);
    auto *subjLbl = new QLabel(tr("Subject:"), m_subjectRowWidget);
    subjLbl->setFixedWidth(58);
    subjLbl->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
    m_subjectEdit = new QLineEdit(m_subjectRowWidget);
    m_subjectEdit->setPlaceholderText(tr("Subject"));
    subjRow->addWidget(subjLbl);
    subjRow->addWidget(m_subjectEdit, 1);

    // Attachment chips bar
    m_attachBar = new QWidget(m_headerFrame);
    m_attachBarLayout = new QHBoxLayout(m_attachBar);
    m_attachBarLayout->setContentsMargins(66, 2, 0, 0);
    m_attachBarLayout->setSpacing(6);
    m_attachBar->setVisible(false);

    root->addWidget(m_headerFrame);

    // Inline voice recorder bar (hidden until toggled via Voice button)
    m_voiceBar = new VoiceRecorderBar(this);
    m_voiceBar->setVisible(false);
    connect(m_voiceBar, &VoiceRecorderBar::voiceNoteReady,
            this, &ComposeDialog::insertVoiceTile);
    connect(m_voiceBar, &VoiceRecorderBar::closeRequested,
            this, [this]() { toggleVoiceRecorder(false); });
    root->addWidget(m_voiceBar);

    // Classic status strip above the editor
    m_topStatusStrip = new QFrame(this);
    m_topStatusStrip->setObjectName(QStringLiteral("composeTopStatusStrip"));
    m_topStatusStrip->setFixedHeight(22);
    auto *topStatusLay = new QHBoxLayout(m_topStatusStrip);
    topStatusLay->setContentsMargins(14, 0, 14, 0);
    topStatusLay->setSpacing(8);
    m_topStatusLabel = new QLabel(m_topStatusStrip);
    m_topZoomLabel = new QLabel(m_topStatusStrip);
    topStatusLay->addWidget(m_topStatusLabel, 0);
    topStatusLay->addStretch(1);
    topStatusLay->addWidget(m_topZoomLabel, 0);
    root->addWidget(m_topStatusStrip);

    // Rich-text body editor (supports per-selection fonts, inline images/media, and Voice Notes)
    auto *bodyEdit = new ComposeBodyEdit(this);
    bodyEdit->onPastedImage = [this](const QImage &img) { embedPastedImage(img); };
    bodyEdit->onDroppedFile = [this](const QString &path) { attachFile(path, true); };
    m_bodyEdit = bodyEdit;
    m_bodyEdit->setFrameShape(QFrame::NoFrame);
    m_bodyEdit->setAcceptRichText(true);
    auto *sb = new PosthutchScrollBar(Qt::Vertical, m_bodyEdit);
    sb->setPaneActive(true);
    m_bodyEdit->setVerticalScrollBar(sb);

    m_voiceTileObject = new VoiceTileTextObject(this);
    m_bodyEdit->document()->documentLayout()->registerHandler(
        VoiceTileTextObject::ObjectType, m_voiceTileObject);
    m_bodyEdit->viewport()->setMouseTracking(true);
    m_bodyEdit->viewport()->installEventFilter(this);

    root->addWidget(m_bodyEdit, 1);

    // Bottom status bar (Modern Flat & Ultra Modern)
    m_bottomStatusBar = new QFrame(this);
    m_bottomStatusBar->setObjectName(QStringLiteral("composeBottomStatusBar"));
    m_bottomStatusBar->setFixedHeight(24);
    auto *botLay = new QHBoxLayout(m_bottomStatusBar);
    botLay->setContentsMargins(14, 0, 14, 0);
    botLay->setSpacing(12);
    m_bottomStatusLabel = new QLabel(m_bottomStatusBar);
    m_bottomZoomLabel = new QLabel(m_bottomStatusBar);
    m_actionStatusLabel = new QLabel(m_bottomStatusBar);
    m_bottomSmtpLabel = new QLabel(m_bottomStatusBar);
    m_bottomSmtpLabel->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
    botLay->addWidget(m_bottomStatusLabel, 0);
    botLay->addWidget(m_bottomZoomLabel, 0);
    botLay->addStretch(1);
    botLay->addWidget(m_actionStatusLabel, 0);
    botLay->addWidget(m_bottomSmtpLabel, 0);
    root->addWidget(m_bottomStatusBar);

    // Compose-only zoom shortcuts (Cmd+ / Cmd- / Cmd0)
    auto *scZoomIn = new QShortcut(QKeySequence::ZoomIn, this);
    scZoomIn->setContext(Qt::WidgetWithChildrenShortcut);
    connect(scZoomIn, &QShortcut::activated, this, &ComposeDialog::zoomInBody);

    auto *scZoomEq = new QShortcut(QKeySequence(Qt::CTRL | Qt::Key_Equal), this);
    scZoomEq->setContext(Qt::WidgetWithChildrenShortcut);
    connect(scZoomEq, &QShortcut::activated, this, &ComposeDialog::zoomInBody);

    auto *scZoomOut = new QShortcut(QKeySequence::ZoomOut, this);
    scZoomOut->setContext(Qt::WidgetWithChildrenShortcut);
    connect(scZoomOut, &QShortcut::activated, this, &ComposeDialog::zoomOutBody);

    auto *scZoomReset = new QShortcut(QKeySequence(Qt::CTRL | Qt::Key_0), this);
    scZoomReset->setContext(Qt::WidgetWithChildrenShortcut);
    connect(scZoomReset, &QShortcut::activated, this, &ComposeDialog::resetZoomBody);

    // Close only this compose window on Cmd+W (triggers Save Draft prompt if modified)
    auto *scClose = new QShortcut(QKeySequence::Close, this);
    scClose->setContext(Qt::WidgetWithChildrenShortcut);
    connect(scClose, &QShortcut::activated, this, &QWidget::close);

    // Prevent Escape from closing ComposeDialog; only close macOS Font Panel if open
    auto *scEsc = new QShortcut(QKeySequence(Qt::Key_Escape), this);
    scEsc->setContext(Qt::WidgetWithChildrenShortcut);
    connect(scEsc, &QShortcut::activated, this, []() { closeMacFontPanelIfOpen(); });

    // Populate From accounts & SMTP label
    populateFromAccounts();
    updateSmtpLabel();

    // Populate draft fields
    m_toEdit->setText(formatDraftAddresses(draft.value(QStringLiteral("to"))));
    m_ccEdit->setText(formatDraftAddresses(draft.value(QStringLiteral("cc"))));
    m_bccEdit->setText(formatDraftAddresses(draft.value(QStringLiteral("bcc"))));
    m_subjectEdit->setText(draft.value(QStringLiteral("subject")).toString());

    m_ccVisible = !m_ccEdit->text().trimmed().isEmpty();
    m_bccVisible = !m_bccEdit->text().trimmed().isEmpty();
    updateCcBccVisibility();

    // Attachments
    const QJsonArray attachArr = draft.value(QStringLiteral("attachments")).toArray();
    for (const QJsonValue &v : attachArr) {
        if (v.isString()) {
            const QString path = v.toString();
            if (!path.isEmpty()) {
                QFileInfo fi(path);
                AttachmentEntry entry;
                entry.path = path;
                entry.filename = fi.fileName();
                entry.size = fi.exists() ? static_cast<quint64>(fi.size()) : 0;
                entry.contentType = QMimeDatabase().mimeTypeForFile(path).name();
                m_attachments.push_back(entry);
            }
        } else if (v.isObject()) {
            const QJsonObject ao = v.toObject();
            AttachmentEntry entry;
            entry.path = ao.value(QStringLiteral("path")).toString();
            entry.existingId = ao.value(QStringLiteral("id")).toInteger();
            entry.filename = ao.value(QStringLiteral("filename")).toString();
            if (entry.filename.isEmpty() && !entry.path.isEmpty()) {
                entry.filename = QFileInfo(entry.path).fileName();
            }
            entry.contentType = ao.value(QStringLiteral("content_type")).toString(QStringLiteral("application/octet-stream"));
            entry.size = static_cast<quint64>(ao.value(QStringLiteral("size")).toInteger());
            entry.isExistingRef = (entry.existingId > 0 || entry.path.isEmpty());
            if (!entry.filename.isEmpty()) {
                m_attachments.push_back(entry);
            }
        }
    }
    rebuildAttachmentChips();

    // Body + top-placed signature (above any quoted reply/forward text!)
    const QString initialBody = draft.value(QStringLiteral("body_text")).toString(
        draft.value(QStringLiteral("body")).toString());
    m_bodyEdit->setPlainText(initialBody);
    applyBodyBaseFont();
    applyTopSignature(true);

    // Move cursor to top ready to type
    QTextCursor topCursor = m_bodyEdit->textCursor();
    topCursor.movePosition(QTextCursor::Start);
    m_bodyEdit->setTextCursor(topCursor);

    // Non-prompting macOS Contacts autocomplete on open
    if (QSettings().value(QLatin1String("composing/useMacContacts"), true).toBool()) {
        refreshContactsCompleter(false);
    }

    // Wire signals
    connect(m_fromCombo, qOverload<int>(&QComboBox::currentIndexChanged),
            this, &ComposeDialog::onAccountChanged);
    connect(m_toEdit, &QLineEdit::textChanged, this, [this]() {
        updateSendButtonState();
        markDirty();
    });
    connect(m_ccEdit, &QLineEdit::textChanged, this, [this]() { markDirty(); });
    connect(m_bccEdit, &QLineEdit::textChanged, this, [this]() { markDirty(); });
    connect(m_subjectEdit, &QLineEdit::textChanged, this, [this]() {
        updateWindowTitleFromSubject();
        markDirty();
    });
    connect(m_bodyEdit, &QTextEdit::textChanged, this, [this]() {
        updateStatusCounter();
        markDirty();
    });
    connect(m_bodyEdit, &QTextEdit::cursorPositionChanged,
            this, &ComposeDialog::syncCursorFormatForSegment);
    connect(&ThemeManager::instance(), &ThemeManager::appearanceChanged, this, &ComposeDialog::applyTheme);

    applyTheme();
    applyBodyBaseFont();
    updateWindowTitleFromSubject();
    updateSendButtonState();
    updateStatusCounter();
    m_dirty = false;
}

ComposeDialog::~ComposeDialog() {
    stopInlineVoicePlayback();
    if (m_voiceBar) {
        m_voiceBar->stopAll();
    }
}

void ComposeDialog::buildToolbar() {
    m_toolbarBar = new QFrame(this);
    m_toolbarBar->setObjectName(QStringLiteral("composeToolbarBar"));
    m_toolbarBar->setContextMenuPolicy(Qt::CustomContextMenu);
    m_toolbarLayout = new QHBoxLayout(m_toolbarBar);
    m_toolbarLayout->setContentsMargins(10, 4, 10, 4);
    m_toolbarLayout->setSpacing(6);

    connect(m_toolbarBar, &QWidget::customContextMenuRequested,
            this, &ComposeDialog::showToolbarContextMenu);
}

QStringList ComposeDialog::defaultToolbarOrder() const {
    return {
        QStringLiteral("send"),
        QStringLiteral("attach"),
        QStringLiteral("voice"),
        QStringLiteral("cc"),
        QStringLiteral("bcc"),
        QStringLiteral("contacts"),
        QStringLiteral("fonts"),
        QStringLiteral("save"),
    };
}

QStringList ComposeDialog::currentToolbarOrder() const {
    QSettings qs;
    const QStringList saved = qs.value(QLatin1String(kComposeToolbarSettingsKey)).toStringList();
    if (!saved.isEmpty()) {
        return saved;
    }
    return defaultToolbarOrder();
}

void ComposeDialog::repositionHeaderRowsForTheme() {
    if (!m_headerLayout) return;
    while (m_headerLayout->count() > 0) {
        m_headerLayout->takeAt(0);
    }

    const auto &s = ThemeManager::instance().settings();
    const bool isModernFlat = (s.theme == ThemeChoice::ModernFlat);

    if (isModernFlat) {
        m_headerLayout->addWidget(m_toRowWidget);
        m_headerLayout->addWidget(m_ccRowWidget);
        m_headerLayout->addWidget(m_bccRowWidget);
        m_headerLayout->addWidget(m_subjectRowWidget);
        m_headerLayout->addWidget(m_fromRowWidget);
    } else {
        m_headerLayout->addWidget(m_fromRowWidget);
        m_headerLayout->addWidget(m_toRowWidget);
        m_headerLayout->addWidget(m_ccRowWidget);
        m_headerLayout->addWidget(m_bccRowWidget);
        m_headerLayout->addWidget(m_subjectRowWidget);
    }
    m_headerLayout->addWidget(m_attachBar);
}

void ComposeDialog::rebuildToolbarControls() {
    const int savedSigIdx = m_signatureCombo ? m_signatureCombo->currentIndex() : 0;
    const int savedPrioIdx = m_priorityCombo ? m_priorityCombo->currentIndex() : 0;
    const bool voiceActive = (m_voiceBar && m_voiceBar->isVisible());

    clearLayoutItems(m_toolbarLayout);
    if (m_inlineMetaLayout) {
        clearLayoutItems(m_inlineMetaLayout);
    }
    m_sendBtn = nullptr;
    m_attachBtn = nullptr;
    m_voiceBtn = nullptr;
    m_ccToggleBtn = nullptr;
    m_bccToggleBtn = nullptr;
    m_contactsBtn = nullptr;
    m_fontsBtn = nullptr;
    m_saveBtn = nullptr;
    m_sigCaption = nullptr;
    m_signatureCombo = nullptr;
    m_priorityCaption = nullptr;
    m_priorityCombo = nullptr;

    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);
    const bool isClassic = (s.theme == ThemeChoice::ClassicApp);
    const bool isUltra = (s.theme == ThemeChoice::UltraModern);
    const bool isModernFlat = (s.theme == ThemeChoice::ModernFlat);
    const int iconSize = isClassic ? 22 : (isUltra ? 16 : 18);

    m_toolbarBar->setFixedHeight(isClassic ? 62 : (isUltra ? 48 : 50));
    m_toolbarLayout->setContentsMargins(10, 4, 10, 4);
    m_toolbarLayout->setSpacing(isUltra ? 8 : (isClassic ? 5 : 4));

    auto makeButton = [this, &s, &c, dark, isClassic, isUltra, iconSize](
                          const QString &text, ToolbarIconId iconId, bool checkable = false, bool checked = false, bool isPrimary = false, bool isCoralActive = false) {
        auto *btn = new QToolButton(m_toolbarBar);
        btn->setText(text);
        btn->setToolTip(text);
        btn->setIcon(IconSet::toolbarIcon(iconId, s.theme, s.iconStyle, dark, iconSize));
        btn->setIconSize(QSize(iconSize, iconSize));
        btn->setFocusPolicy(Qt::NoFocus);
        btn->setCheckable(checkable);
        btn->setChecked(checked);
        btn->setCursor(Qt::PointingHandCursor);

        if (isClassic) {
            btn->setToolButtonStyle(Qt::ToolButtonTextUnderIcon);
            btn->setMinimumSize(52, 46);
            btn->setStyleSheet(
                QStringLiteral(
                    "QToolButton { background: qlineargradient(x1:0,y1:0,x2:0,y2:1, stop:0 %1, stop:1 %2);"
                    "border-top: 1px solid %3; border-left: 1px solid %3;"
                    "border-right: 1px solid %4; border-bottom: 1px solid %4; border-radius: 3px;"
                    "font-size: 10px; font-weight: 500; color: %5; padding: 3px 5px; }"
                    "QToolButton:hover { background: %6; }"
                    "QToolButton:pressed, QToolButton:checked { background: %7;"
                    "border-top: 1px solid %4; border-left: 1px solid %4;"
                    "border-right: 1px solid %3; border-bottom: 1px solid %3; }"
                    "QToolButton:disabled { color: %8; }")
                    .arg(dark ? QStringLiteral("#464D58") : QStringLiteral("#F4F6F9"))
                    .arg(dark ? QStringLiteral("#373D47") : QStringLiteral("#DDE2E9"))
                    .arg(qssColor(c.bevelHi))
                    .arg(qssColor(c.bevelLo))
                    .arg(qssColor(c.text))
                    .arg(dark ? QStringLiteral("#505865") : QStringLiteral("#EEF1F5"))
                    .arg(qssColor(c.facePressed))
                    .arg(qssColor(c.muted)));
        } else if (isUltra) {
            btn->setToolButtonStyle(Qt::ToolButtonTextBesideIcon);
            btn->setFixedHeight(30);
            if (isPrimary) {
                btn->setStyleSheet(
                    QStringLiteral(
                        "QToolButton { background: #0A84FF; border: none; border-radius: 15px;"
                        "font-size: 11.5px; font-weight: 600; color: #FFFFFF; padding: 0 14px; }"
                        "QToolButton:hover { background: #0070E0; }"
                        "QToolButton:disabled { background: %1; color: %2; }")
                        .arg(qssColor(c.inactiveSel))
                        .arg(qssColor(c.muted)));
            } else if (isCoralActive) {
                btn->setStyleSheet(
                    QStringLiteral(
                        "QToolButton { background: transparent; border: none; border-radius: 15px;"
                        "font-size: 11.5px; font-weight: 500; color: %1; padding: 0 10px; }"
                        "QToolButton:hover { background: %2; }"
                        "QToolButton:checked { background: %3; color: %4; font-weight: 600; }")
                        .arg(qssColor(c.text))
                        .arg(qssColor(c.inactiveSel))
                        .arg(dark ? QStringLiteral("rgba(225,29,72,0.28)") : QStringLiteral("rgba(244,63,94,0.16)"))
                        .arg(dark ? QStringLiteral("#FDA4AF") : QStringLiteral("#BE123C")));
            } else {
                btn->setStyleSheet(
                    QStringLiteral(
                        "QToolButton { background: transparent; border: none; border-radius: 15px;"
                        "font-size: 11.5px; font-weight: 500; color: %1; padding: 0 10px; }"
                        "QToolButton:hover { background: %2; }"
                        "QToolButton:pressed, QToolButton:checked { background: %3; }"
                        "QToolButton:disabled { color: %4; }")
                        .arg(qssColor(c.text))
                        .arg(qssColor(c.inactiveSel))
                        .arg(qssColor(c.accentSoft))
                        .arg(qssColor(c.muted)));
            }
        } else {
            // Modern Flat: compact 18px macOS HIG square icons
            btn->setToolButtonStyle(Qt::ToolButtonTextUnderIcon);
            btn->setMinimumSize(52, 40);
            btn->setStyleSheet(
                QStringLiteral(
                    "QToolButton { background: transparent; border: 1px solid transparent; border-radius: 5px;"
                    "font-size: 10px; font-weight: 500; color: %1; padding: 2px 6px; }"
                    "QToolButton:hover { background: %2; border-color: %3; }"
                    "QToolButton:pressed, QToolButton:checked { background: %4; border-color: %5; color: %6; }"
                    "QToolButton:disabled { color: %7; }")
                    .arg(qssColor(c.text))
                    .arg(dark ? QStringLiteral("rgba(255,255,255,0.08)") : QStringLiteral("rgba(255,255,255,0.55)"))
                    .arg(qssColor(c.hairline))
                    .arg(dark ? QStringLiteral("rgba(10,132,255,0.22)") : QStringLiteral("rgba(10,132,255,0.14)"))
                    .arg(dark ? QStringLiteral("rgba(10,132,255,0.35)") : QStringLiteral("rgba(10,132,255,0.28)"))
                    .arg(isCoralActive ? (dark ? QStringLiteral("#93C5FD") : QStringLiteral("#0A66D6")) : qssColor(c.text))
                    .arg(qssColor(c.muted)));
        }
        return btn;
    };

    auto makePill = [this, &c]() {
        auto *g = new QFrame(m_toolbarBar);
        g->setFixedHeight(34);
        g->setStyleSheet(
            QStringLiteral("QFrame { background: %1; border: 1px solid %2; border-radius: 17px; }")
                .arg(qssColor(c.glass))
                .arg(qssColor(c.border)));
        auto *gl = new QHBoxLayout(g);
        gl->setContentsMargins(4, 2, 4, 2);
        gl->setSpacing(2);
        return g;
    };

    QHBoxLayout *ultraPillLayout = nullptr;
    QFrame *ultraPill = nullptr;
    auto flushUltraPill = [&]() {
        if (ultraPill) {
            m_toolbarLayout->addWidget(ultraPill, 0, Qt::AlignVCenter);
            ultraPill = nullptr;
            ultraPillLayout = nullptr;
        }
    };
    auto addItemWidget = [&](QWidget *w) {
        if (isUltra) {
            if (!ultraPill) {
                ultraPill = makePill();
                ultraPillLayout = qobject_cast<QHBoxLayout *>(ultraPill->layout());
            }
            ultraPillLayout->addWidget(w);
        } else {
            m_toolbarLayout->addWidget(w);
        }
    };

    const QStringList order = currentToolbarOrder();
    if (isModernFlat) {
        m_toolbarLayout->addStretch(1);
    }

    int itemIdx = 0;
    for (const QString &id : order) {
        if (id == QLatin1String(ToolbarCustomizeDialog::kDividerId)) {
            if (isUltra) {
                flushUltraPill();
            }
            const bool isClassic = (s.theme == ThemeChoice::ClassicApp);
            auto *sep = new ToolbarDividerWidget(isClassic, isUltra, m_toolbarBar);
            m_toolbarLayout->addSpacing(isUltra ? 2 : 4);
            m_toolbarLayout->addWidget(sep, 0, Qt::AlignVCenter);
            m_toolbarLayout->addSpacing(isUltra ? 2 : 4);
            continue;
        }
        if (id == QLatin1String(ToolbarCustomizeDialog::kSpacerId)) {
            if (isUltra) {
                flushUltraPill();
            }
            m_toolbarLayout->addStretch(1);
            continue;
        }
        if (isModernFlat && itemIdx == 3) {
            auto *sep = new ToolbarDividerWidget(false, false, m_toolbarBar);
            m_toolbarLayout->addWidget(sep, 0, Qt::AlignVCenter);
        }

        if (id == QLatin1String("send")) {
            m_sendBtn = makeButton(tr("Send"), ToolbarIconId::Send, false, false, isUltra);
            connect(m_sendBtn, &QToolButton::clicked, this, &ComposeDialog::sendMessage);
            if (isUltra) {
                flushUltraPill();
                m_toolbarLayout->addWidget(m_sendBtn, 0, Qt::AlignVCenter);
            } else {
                addItemWidget(m_sendBtn);
            }
        } else if (id == QLatin1String("attach")) {
            m_attachBtn = makeButton(tr("Attach"), ToolbarIconId::Attach);
            connect(m_attachBtn, &QToolButton::clicked, this, &ComposeDialog::addAttachment);
            addItemWidget(m_attachBtn);
        } else if (id == QLatin1String("voice")) {
            m_voiceBtn = makeButton(tr("Voice Notes"), ToolbarIconId::VoiceLips, true, voiceActive, false, true);
            connect(m_voiceBtn, &QToolButton::toggled, this, &ComposeDialog::toggleVoiceRecorder);
            addItemWidget(m_voiceBtn);
        } else if (id == QLatin1String("cc")) {
            if (isUltra) {
                flushUltraPill();
            }
            m_ccToggleBtn = makeButton(m_ccVisible ? tr("Remove Cc") : tr("Add Cc"),
                                       ToolbarIconId::AddCc, true, m_ccVisible);
            connect(m_ccToggleBtn, &QToolButton::toggled, this, [this](bool on) {
                m_ccVisible = on;
                if (m_ccToggleBtn) {
                    m_ccToggleBtn->setText(on ? tr("Remove Cc") : tr("Add Cc"));
                }
                updateCcBccVisibility();
                if (on && m_ccEdit) {
                    m_ccEdit->setFocus();
                }
            });
            addItemWidget(m_ccToggleBtn);
        } else if (id == QLatin1String("bcc")) {
            m_bccToggleBtn = makeButton(m_bccVisible ? tr("Remove Bcc") : tr("Add Bcc"),
                                        ToolbarIconId::AddBcc, true, m_bccVisible);
            connect(m_bccToggleBtn, &QToolButton::toggled, this, [this](bool on) {
                m_bccVisible = on;
                if (m_bccToggleBtn) {
                    m_bccToggleBtn->setText(on ? tr("Remove Bcc") : tr("Add Bcc"));
                }
                updateCcBccVisibility();
                if (on && m_bccEdit) {
                    m_bccEdit->setFocus();
                }
            });
            addItemWidget(m_bccToggleBtn);
        } else if (id == QLatin1String("contacts")) {
            m_contactsBtn = makeButton(tr("Contacts"), ToolbarIconId::Contacts);
            connect(m_contactsBtn, &QToolButton::clicked, this, &ComposeDialog::showContactsPopup);
            addItemWidget(m_contactsBtn);
        } else if (id == QLatin1String("fonts")) {
            m_fontsBtn = makeButton(tr("Fonts"), ToolbarIconId::Fonts);
            connect(m_fontsBtn, &QToolButton::clicked, this, &ComposeDialog::openFontPanel);
            addItemWidget(m_fontsBtn);
        } else if (id == QLatin1String("save")) {
            m_saveBtn = makeButton(tr("Save Draft"), ToolbarIconId::SaveDraft);
            connect(m_saveBtn, &QToolButton::clicked, this, [this]() { saveDraft(false); });
            addItemWidget(m_saveBtn);
        }
        ++itemIdx;
    }
    flushUltraPill();

    m_toolbarLayout->addStretch(1);

    // Signature & Priority native macOS dropdowns
    QWidget *metaParent = isModernFlat ? m_inlineMetaHolder : m_toolbarBar;
    m_sigCaption = new QLabel(tr("Signature:"), metaParent);
    m_sigCaption->setStyleSheet(QStringLiteral("font-size: 11px; color: %1; background: transparent;").arg(qssColor(c.dim)));
    m_signatureCombo = new QComboBox(metaParent);
    m_signatureCombo->addItems({ tr("Default"), tr("None") });
    m_signatureCombo->setCurrentIndex(qBound(0, savedSigIdx, 1));
    m_signatureCombo->setFocusPolicy(Qt::NoFocus);

    m_priorityCaption = new QLabel(tr("Priority:"), metaParent);
    m_priorityCaption->setStyleSheet(QStringLiteral("font-size: 11px; color: %1; background: transparent;").arg(qssColor(c.dim)));
    m_priorityCombo = new QComboBox(metaParent);
    m_priorityCombo->addItems({ tr("Normal"), tr("High"), tr("Low") });
    m_priorityCombo->setCurrentIndex(qBound(0, savedPrioIdx, 2));
    m_priorityCombo->setFocusPolicy(Qt::NoFocus);

    if (isClassic) {
        // Stacked Signature / Priority on the right matching compose-lipservice-classic.png!
        auto *stack = new QVBoxLayout();
        stack->setContentsMargins(0, 0, 0, 0);
        stack->setSpacing(2);

        auto *sigRow = new QHBoxLayout();
        sigRow->setContentsMargins(0, 0, 0, 0);
        sigRow->setSpacing(6);
        m_sigCaption->setFixedWidth(56);
        m_sigCaption->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
        sigRow->addWidget(m_sigCaption);
        sigRow->addWidget(m_signatureCombo);

        auto *prioRow = new QHBoxLayout();
        prioRow->setContentsMargins(0, 0, 0, 0);
        prioRow->setSpacing(6);
        m_priorityCaption->setFixedWidth(56);
        m_priorityCaption->setAlignment(Qt::AlignRight | Qt::AlignVCenter);
        prioRow->addWidget(m_priorityCaption);
        prioRow->addWidget(m_priorityCombo);

        stack->addLayout(sigRow);
        stack->addLayout(prioRow);
        m_toolbarLayout->addLayout(stack);
        if (m_inlineMetaHolder) m_inlineMetaHolder->setVisible(false);
    } else if (isModernFlat) {
        // Inline below Subject matching compose-lipservice-modern-flat.png!
        if (m_inlineMetaLayout) {
            m_inlineMetaLayout->addWidget(m_sigCaption);
            m_inlineMetaLayout->addWidget(m_signatureCombo);
            m_inlineMetaLayout->addSpacing(10);
            m_inlineMetaLayout->addWidget(m_priorityCaption);
            m_inlineMetaLayout->addWidget(m_priorityCombo);
        }
        if (m_inlineMetaHolder) m_inlineMetaHolder->setVisible(true);
    } else {
        // Ultra Modern glass dropdown pills on the right
        m_toolbarLayout->addWidget(m_sigCaption, 0, Qt::AlignVCenter);
        m_toolbarLayout->addWidget(m_signatureCombo, 0, Qt::AlignVCenter);
        m_toolbarLayout->addSpacing(4);
        m_toolbarLayout->addWidget(m_priorityCombo, 0, Qt::AlignVCenter);
        m_priorityCaption->setVisible(false);
        if (m_inlineMetaHolder) m_inlineMetaHolder->setVisible(false);
    }

    connect(m_signatureCombo, qOverload<int>(&QComboBox::currentIndexChanged),
            this, &ComposeDialog::onSignatureComboChanged);

    updateSendButtonState();
}

void ComposeDialog::showToolbarContextMenu(const QPoint &pos) {
    QMenu menu(this);
    QAction *editAct = menu.addAction(tr("Edit Toolbar\u2026"));
    QAction *resetAct = menu.addAction(tr("Reset Toolbar to Default"));
    QAction *chosen = menu.exec(m_toolbarBar->mapToGlobal(pos));
    if (chosen == editAct) {
        openCustomizeToolbar();
    } else if (chosen == resetAct) {
        resetToolbarToDefault();
    }
}

void ComposeDialog::openCustomizeToolbar() {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const QVector<ToolbarItemSpec> allItems = {
        { QStringLiteral("send"), tr("Send"), IconSet::toolbarIcon(ToolbarIconId::Send, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("attach"), tr("Attach"), IconSet::toolbarIcon(ToolbarIconId::Attach, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("voice"), tr("Voice Notes"), IconSet::toolbarIcon(ToolbarIconId::VoiceLips, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("cc"), tr("Add Cc"), IconSet::toolbarIcon(ToolbarIconId::AddCc, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("bcc"), tr("Add Bcc"), IconSet::toolbarIcon(ToolbarIconId::AddBcc, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("contacts"), tr("Contacts"), IconSet::toolbarIcon(ToolbarIconId::Contacts, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("fonts"), tr("Fonts"), IconSet::toolbarIcon(ToolbarIconId::Fonts, s.theme, s.iconStyle, dark, 18) },
        { QStringLiteral("save"), tr("Save Draft"), IconSet::toolbarIcon(ToolbarIconId::SaveDraft, s.theme, s.iconStyle, dark, 18) },
    };

    ToolbarCustomizeDialog dlg(
        tr("Edit Compose Toolbar"),
        allItems,
        currentToolbarOrder(),
        defaultToolbarOrder(),
        this);
    if (dlg.exec() == QDialog::Accepted) {
        QSettings().setValue(QLatin1String(kComposeToolbarSettingsKey), dlg.selectedOrder());
        rebuildToolbarControls();
    }
}

void ComposeDialog::resetToolbarToDefault() {
    QSettings().remove(QLatin1String(kComposeToolbarSettingsKey));
    rebuildToolbarControls();
}

void ComposeDialog::applyTheme() {
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);
    const bool isClassic = (s.theme == ThemeChoice::ClassicApp);
    const bool isModernFlat = (s.theme == ThemeChoice::ModernFlat);

    setPalette(buildQPalette(s, dark));

    if (m_toolbarBar) {
        if (isClassic) {
            m_toolbarBar->setStyleSheet(
                QStringLiteral("QFrame#composeToolbarBar { background: %1; border-bottom: 1px solid %2; }")
                    .arg(qssColor(c.chromeSolid))
                    .arg(qssColor(c.bevelDeep)));
        } else {
            m_toolbarBar->setStyleSheet(
                QStringLiteral("QFrame#composeToolbarBar { background: qlineargradient(x1:0,y1:0,x2:0,y2:1, stop:0 %1, stop:1 %2);"
                               "border-bottom: 1px solid %3; }")
                    .arg(qssColor(c.chromeTop))
                    .arg(qssColor(c.chromeBot))
                    .arg(qssColor(c.border)));
        }
    }

    repositionHeaderRowsForTheme();
    rebuildToolbarControls();

    if (m_headerFrame) {
        m_headerFrame->setStyleSheet(
            QStringLiteral("QFrame#composeHeaderFrame { background: %1; border-bottom: 1px solid %2; }")
                .arg(qssColor(c.headerWell))
                .arg(qssColor(c.border)));
    }

    updateSmtpLabel();

    if (m_usingCaptionLabel) {
        m_usingCaptionLabel->setVisible(isClassic && m_usingLabel && !m_usingLabel->text().isEmpty());
        m_usingCaptionLabel->setStyleSheet(
            QStringLiteral("color: %1; font-size: 11px; background: transparent;").arg(qssColor(c.dim)));
    }
    if (m_usingLabel) {
        if (isClassic) {
            m_usingLabel->setStyleSheet(
                QStringLiteral("QLabel#composeUsingLabel { color: %1; font-size: 11px; background: %2;"
                               "border: 1px solid %3; border-radius: 3px; padding: 3px 8px; }")
                    .arg(qssColor(c.text))
                    .arg(dark ? QStringLiteral("#2D323A") : QStringLiteral("#F4F6F9"))
                    .arg(qssColor(c.border)));
        } else {
            m_usingLabel->setStyleSheet(
                QStringLiteral("QLabel#composeUsingLabel { color: %1; font-size: 11px; background: transparent; border: none; padding: 0; }")
                    .arg(qssColor(c.dim)));
        }
    }

    if (m_voiceBar) {
        m_voiceBar->applyTheme();
    }

    if (m_topStatusStrip) {
        m_topStatusStrip->setVisible(isClassic);
        m_topStatusStrip->setStyleSheet(
            QStringLiteral("QFrame#composeTopStatusStrip { background: %1; border-bottom: 1px solid %2; }")
                .arg(qssColor(c.chromeSolid))
                .arg(qssColor(c.bevelLo)));
    }
    if (m_topStatusLabel) {
        m_topStatusLabel->setStyleSheet(
            QStringLiteral("color: %1; font-size: 11px; background: transparent;").arg(qssColor(c.dim)));
    }
    if (m_topZoomLabel) {
        m_topZoomLabel->setStyleSheet(
            QStringLiteral("color: %1; font-size: 11px; background: transparent;").arg(qssColor(c.dim)));
    }

    if (m_bottomStatusBar) {
        m_bottomStatusBar->setVisible(!isClassic);
        m_bottomStatusBar->setStyleSheet(
            QStringLiteral("QFrame#composeBottomStatusBar { background: %1; border-top: 1px solid %2; }")
                .arg(qssColor(c.chromeTop))
                .arg(qssColor(c.border)));
    }
    if (m_bottomStatusLabel) {
        m_bottomStatusLabel->setStyleSheet(
            QStringLiteral("color: %1; font-size: 11px; background: transparent;").arg(qssColor(c.dim)));
    }
    if (m_bottomZoomLabel) {
        m_bottomZoomLabel->setStyleSheet(
            QStringLiteral("color: %1; font-size: 11px; background: transparent;").arg(qssColor(c.muted)));
    }
    if (m_actionStatusLabel) {
        m_actionStatusLabel->setStyleSheet(
            QStringLiteral("color: %1; font-size: 11px; background: transparent;").arg(qssColor(c.muted)));
    }
    if (m_bottomSmtpLabel) {
        m_bottomSmtpLabel->setVisible(isModernFlat && !m_bottomSmtpLabel->text().isEmpty());
        m_bottomSmtpLabel->setStyleSheet(
            QStringLiteral("color: %1; font-size: 11px; background: transparent;").arg(qssColor(c.dim)));
    }

    if (m_bodyEdit) {
        const qreal scaledPt = std::max<qreal>(6.0, m_defaultFontSize * (static_cast<qreal>(m_composeZoomPercent) / 100.0));
        QString fontCss;
        if (!m_defaultFontFamily.isEmpty()) {
            QString safeFamily = m_defaultFontFamily;
            safeFamily.replace(QLatin1Char('"'), QStringLiteral("\\\""));
            fontCss += QStringLiteral("font-family: \"%1\"; ").arg(safeFamily);
        }
        fontCss += QStringLiteral("font-size: %1pt; ").arg(QString::number(scaledPt, 'f', 1));
        m_bodyEdit->setStyleSheet(
            QStringLiteral("QTextEdit { background: %1; color: %2; %3 padding: 10px 14px; border: none; %4 }")
                .arg(qssColor(c.contentBg))
                .arg(qssColor(c.text))
                .arg(fontCss)
                .arg(m_voiceBar && m_voiceBar->isVisible()
                         ? QStringLiteral("border-top: 2px solid #0A84FF;")
                         : QString()));
        m_bodyEdit->viewport()->update();
    }

    rebuildAttachmentChips();
    updateStatusCounter();
}

void ComposeDialog::populateFromAccounts() {
    if (!m_fromCombo) return;
    const bool blocked = m_fromCombo->blockSignals(true);
    m_fromCombo->clear();

    int selectedIndex = 0;
    for (int i = 0; i < m_accounts.size(); ++i) {
        const QJsonObject acct = m_accounts.at(i).toObject();
        const qint64 id = acct.value(QStringLiteral("id")).toInteger();
        m_fromCombo->addItem(formatAccountDisplay(acct), id);
        if (id == m_accountId) {
            selectedIndex = i;
        }
    }
    if (m_fromCombo->count() > 0) {
        m_fromCombo->setCurrentIndex(selectedIndex);
        m_accountId = m_fromCombo->currentData().toLongLong();
    } else {
        m_fromCombo->addItem(tr("Default Account"), m_accountId);
    }
    m_fromCombo->blockSignals(blocked);
}

void ComposeDialog::updateSmtpLabel() {
    if (!m_usingLabel) return;
    const auto &s = ThemeManager::instance().settings();
    const bool isClassic = (s.theme == ThemeChoice::ClassicApp);
    const bool isUltra = (s.theme == ThemeChoice::UltraModern);
    const bool isModernFlat = (s.theme == ThemeChoice::ModernFlat);

    QString host;
    int port = 0;
    for (const QJsonValue &v : m_accounts) {
        const QJsonObject acct = v.toObject();
        if (acct.value(QStringLiteral("id")).toInteger() == m_accountId) {
            const QJsonObject smtp = acct.value(QStringLiteral("config")).toObject()
                                         .value(QStringLiteral("smtp")).toObject();
            host = smtp.value(QStringLiteral("host")).toString().trimmed();
            port = smtp.value(QStringLiteral("port")).toInt();
            break;
        }
    }

    if (host.isEmpty()) {
        m_usingLabel->clear();
        m_usingLabel->setVisible(false);
        if (m_usingCaptionLabel) m_usingCaptionLabel->setVisible(false);
        if (m_bottomSmtpLabel) {
            m_bottomSmtpLabel->clear();
            m_bottomSmtpLabel->setVisible(false);
        }
        return;
    }

    if (isClassic) {
        const QString text = port > 0
                                 ? tr("SMTP (%1:%2)").arg(host).arg(port)
                                 : tr("SMTP (%1)").arg(host);
        m_usingLabel->setText(text);
        m_usingLabel->setVisible(true);
        if (m_usingCaptionLabel) m_usingCaptionLabel->setVisible(true);
        if (m_bottomSmtpLabel) m_bottomSmtpLabel->setVisible(false);
    } else if (isUltra) {
        m_usingLabel->setText(tr("via %1").arg(host));
        m_usingLabel->setVisible(true);
        if (m_usingCaptionLabel) m_usingCaptionLabel->setVisible(false);
        if (m_bottomSmtpLabel) m_bottomSmtpLabel->setVisible(false);
    } else {
        // Modern Flat shows SMTP host in bottom status bar right
        m_usingLabel->clear();
        m_usingLabel->setVisible(false);
        if (m_usingCaptionLabel) m_usingCaptionLabel->setVisible(false);
        if (m_bottomSmtpLabel) {
            m_bottomSmtpLabel->setText(tr("SMTP: %1").arg(host));
            m_bottomSmtpLabel->setVisible(isModernFlat);
        }
    }
}

void ComposeDialog::onAccountChanged(int index) {
    if (!m_fromCombo || index < 0) return;
    const qint64 newAccountId = m_fromCombo->itemData(index).toLongLong();
    if (newAccountId == m_accountId) return;

    m_accountId = newAccountId;
    updateSmtpLabel();

    const bool useDefaultSig = (!m_signatureCombo || m_signatureCombo->currentIndex() == 0);
    removeCurrentSignatureBlock();
    if (useDefaultSig) {
        applyTopSignature(true);
    }
}

QString ComposeDialog::accountSignatureFor(qint64 accountId) const {
    QSettings qs;
    const QString acctSig = qs.value(QStringLiteral("composing/signature_account_%1").arg(accountId)).toString();
    if (!acctSig.trimmed().isEmpty()) {
        return acctSig;
    }
    return qs.value(QLatin1String("composing/defaultSignature")).toString();
}

void ComposeDialog::removeCurrentSignatureBlock() {
    if (m_insertedSignatureBlock.isEmpty() || !m_bodyEdit) return;
    QTextCursor found = m_bodyEdit->document()->find(m_insertedSignatureBlock);
    if (!found.isNull()) {
        found.removeSelectedText();
    }
    m_insertedSignatureBlock.clear();
}

void ComposeDialog::applyTopSignature(bool enabled) {
    if (!m_bodyEdit) return;
    removeCurrentSignatureBlock();
    if (!enabled) return;

    const QString sig = accountSignatureFor(m_accountId);
    const QString trimmedSig = sig.trimmed();
    if (trimmedSig.isEmpty()) return;

    QSettings qs;
    const bool prependSeparator = qs.value(QStringLiteral("composing/prependSignatureSeparator"), false).toBool();

    // Only prepend "--\n" when explicitly enabled in Settings (default OFF)
    // and the signature does not already begin with "--".
    if (prependSeparator && !trimmedSig.startsWith(QLatin1String("--"))) {
        m_insertedSignatureBlock = QStringLiteral("\n\n--\n") + sig;
    } else {
        m_insertedSignatureBlock = QStringLiteral("\n\n") + sig;
    }

    QTextCursor cur(m_bodyEdit->document());
    cur.movePosition(QTextCursor::Start);
    cur.insertText(m_insertedSignatureBlock);

    QTextCursor top = m_bodyEdit->textCursor();
    top.movePosition(QTextCursor::Start);
    m_bodyEdit->setTextCursor(top);
}

void ComposeDialog::onSignatureComboChanged(int index) {
    applyTopSignature(index == 0);
}

void ComposeDialog::updateSendButtonState() {
    if (m_sendBtn && m_toEdit) {
        m_sendBtn->setEnabled(!m_toEdit->text().trimmed().isEmpty());
    }
}

void ComposeDialog::updateWindowTitleFromSubject() {
    const QString subj = m_subjectEdit ? m_subjectEdit->text().trimmed() : QString();
    setWindowTitle(subj.isEmpty() ? tr("New Message") : subj);
}

void ComposeDialog::updateStatusCounter() {
    if (!m_bodyEdit) return;
    const QString text = m_bodyEdit->toPlainText();
    const qsizetype chars = text.size();
    const qsizetype bytes = text.toUtf8().size();
    const QString label = tr("%1 (%2 characters)").arg(formatByteCount(bytes)).arg(chars);
    const QString zoomText = tr("%1%").arg(m_composeZoomPercent);
    if (m_topStatusLabel) {
        m_topStatusLabel->setText(label);
    }
    if (m_bottomStatusLabel) {
        m_bottomStatusLabel->setText(label);
    }
    if (m_topZoomLabel) {
        m_topZoomLabel->setText(zoomText);
    }
    if (m_bottomZoomLabel) {
        m_bottomZoomLabel->setText(zoomText);
    }
}

void ComposeDialog::updateCcBccVisibility() {
    if (m_ccRowWidget) m_ccRowWidget->setVisible(m_ccVisible);
    if (m_bccRowWidget) m_bccRowWidget->setVisible(m_bccVisible);
}

void ComposeDialog::rebuildAttachmentChips() {
    if (!m_attachBar || !m_attachBarLayout) return;
    clearLayoutItems(m_attachBarLayout);

    int chipCount = 0;
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);

    for (int i = 0; i < m_attachments.size(); ++i) {
        const AttachmentEntry &entry = m_attachments.at(i);
        ++chipCount;
        auto *chip = new QFrame(m_attachBar);
        chip->setStyleSheet(
            QStringLiteral("QFrame { background: %1; border: 1px solid %2; border-radius: 10px; }")
                .arg(qssColor(c.chipBg))
                .arg(qssColor(c.chipBorder)));
        auto *chipLay = new QHBoxLayout(chip);
        chipLay->setContentsMargins(8, 2, 4, 2);
        chipLay->setSpacing(4);

        auto *lbl = new QLabel(entry.filename, chip);
        lbl->setStyleSheet(QStringLiteral("font-size: 11px; color: %1; background: transparent; border: none;").arg(qssColor(c.text)));
        auto *rmBtn = new QToolButton(chip);
        rmBtn->setText(QStringLiteral("\u00d7"));
        rmBtn->setToolTip(tr("Remove %1").arg(entry.filename));
        rmBtn->setCursor(Qt::PointingHandCursor);
        rmBtn->setStyleSheet(
            QStringLiteral("QToolButton { background: transparent; border: none; font-size: 12px; color: %1; padding: 0 2px; }"
                           "QToolButton:hover { color: %2; }")
                .arg(qssColor(c.dim))
                .arg(qssColor(c.danger)));
        connect(rmBtn, &QToolButton::clicked, this, [this, i]() { removeAttachmentAt(i); });

        chipLay->addWidget(lbl);
        chipLay->addWidget(rmBtn);
        m_attachBarLayout->addWidget(chip);
    }

    if (chipCount == 0) {
        m_attachBar->setVisible(false);
        return;
    }
    m_attachBarLayout->addStretch(1);
    m_attachBar->setVisible(true);
}

void ComposeDialog::refreshContactsCompleter(bool promptForAccess) {
    QString status;
    const auto contacts = fetchMacContacts(promptForAccess, &status);
    QStringList suggestions;
    suggestions.reserve(contacts.size());
    for (const auto &ct : contacts) {
        const QString name = ct.name.trimmed();
        const QString email = ct.email.trimmed();
        if (email.isEmpty()) continue;
        suggestions.append(!name.isEmpty() ? QStringLiteral("%1 <%2>").arg(name, email) : email);
    }
    if (suggestions.isEmpty()) return;

    if (!m_contactsCompleter) {
        m_contactsCompleter = new QCompleter(this);
        m_contactsCompleter->setCaseSensitivity(Qt::CaseInsensitive);
        m_contactsCompleter->setFilterMode(Qt::MatchContains);
        m_toEdit->setCompleter(m_contactsCompleter);
        m_ccEdit->setCompleter(m_contactsCompleter);
        m_bccEdit->setCompleter(m_contactsCompleter);
    }
    m_contactsCompleter->setModel(new QStringListModel(suggestions, m_contactsCompleter));
}

void ComposeDialog::appendRecipient(QLineEdit *field, const QString &name, const QString &email) {
    if (!field || email.trimmed().isEmpty()) return;
    const QString formatted = !name.trimmed().isEmpty()
                                  ? QStringLiteral("%1 <%2>").arg(name.trimmed(), email.trimmed())
                                  : email.trimmed();
    const QString cur = field->text().trimmed();
    field->setText(cur.isEmpty() ? formatted : QStringLiteral("%1, %2").arg(cur, formatted));
}

void ComposeDialog::showContactsPopup() {
    QString status;
    const auto contacts = fetchMacContacts(true, &status);
    if (!contacts.isEmpty()) {
        refreshContactsCompleter(false);
    }

    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);

    auto *popup = new QFrame(this, Qt::Popup | Qt::FramelessWindowHint);
    popup->setAttribute(Qt::WA_DeleteOnClose);
    popup->setFixedSize(360, 380);
    popup->setStyleSheet(
        QStringLiteral("QFrame { background: %1; border: 1px solid %2; border-radius: 10px; }")
            .arg(qssColor(c.contentBg))
            .arg(qssColor(c.border)));

    auto *lay = new QVBoxLayout(popup);
    lay->setContentsMargins(10, 10, 10, 10);
    lay->setSpacing(8);

    auto *titleLbl = new QLabel(tr("System Contacts"), popup);
    titleLbl->setStyleSheet(QStringLiteral("font-size: 12px; font-weight: 600; color: %1; border: none;").arg(qssColor(c.text)));
    lay->addWidget(titleLbl);

    auto *searchEdit = new QLineEdit(popup);
    searchEdit->setPlaceholderText(tr("Search contacts\u2026"));
    lay->addWidget(searchEdit);

    auto *scroll = new QScrollArea(popup);
    scroll->setWidgetResizable(true);
    scroll->setFrameShape(QFrame::NoFrame);
    auto *listContainer = new QWidget(scroll);
    auto *listLay = new QVBoxLayout(listContainer);
    listLay->setContentsMargins(0, 0, 0, 0);
    listLay->setSpacing(4);
    scroll->setWidget(listContainer);
    lay->addWidget(scroll, 1);

    auto rebuildList = [this, contacts, status, listContainer, listLay, &c](const QString &filter) {
        clearLayoutItems(listLay);
        const QString q = filter.trimmed().toLower();
        int shown = 0;

        for (const auto &ct : contacts) {
            const QString name = ct.name.trimmed();
            const QString email = ct.email.trimmed();
            if (email.isEmpty()) continue;
            if (!q.isEmpty() && !name.toLower().contains(q) && !email.toLower().contains(q)) {
                continue;
            }
            ++shown;

            auto *row = new QFrame(listContainer);
            row->setStyleSheet(
                QStringLiteral("QFrame { background: transparent; border: none; border-bottom: 1px solid %1; }")
                    .arg(qssColor(c.hairline)));
            auto *rowLay = new QHBoxLayout(row);
            rowLay->setContentsMargins(4, 4, 4, 4);
            rowLay->setSpacing(6);

            auto *infoCol = new QVBoxLayout();
            infoCol->setSpacing(1);
            auto *nLbl = new QLabel(name.isEmpty() ? email : name, row);
            nLbl->setStyleSheet(QStringLiteral("font-size: 12px; font-weight: 500; color: %1; border: none;").arg(qssColor(c.text)));
            auto *eLbl = new QLabel(email, row);
            eLbl->setStyleSheet(QStringLiteral("font-size: 10.5px; color: %1; border: none;").arg(qssColor(c.dim)));
            infoCol->addWidget(nLbl);
            infoCol->addWidget(eLbl);
            rowLay->addLayout(infoCol, 1);

            auto *toBtn = new QPushButton(tr("+ To"), row);
            toBtn->setFixedHeight(22);
            auto *ccBtn = new QPushButton(tr("+ Cc"), row);
            ccBtn->setFixedHeight(22);
            connect(toBtn, &QPushButton::clicked, this, [this, name, email]() {
                appendRecipient(m_toEdit, name, email);
            });
            connect(ccBtn, &QPushButton::clicked, this, [this, name, email]() {
                if (!m_ccVisible) {
                    m_ccVisible = true;
                    if (m_ccToggleBtn) {
                        m_ccToggleBtn->setChecked(true);
                    }
                    updateCcBccVisibility();
                }
                appendRecipient(m_ccEdit, name, email);
            });
            rowLay->addWidget(toBtn);
            rowLay->addWidget(ccBtn);
            listLay->addWidget(row);
        }

        if (shown == 0) {
            const QString msg = contacts.isEmpty()
                                    ? (status.isEmpty() ? tr("No contacts found.") : status)
                                    : tr("No matching contacts.");
            auto *emptyLbl = new QLabel(msg, listContainer);
            emptyLbl->setWordWrap(true);
            emptyLbl->setAlignment(Qt::AlignCenter);
            emptyLbl->setStyleSheet(QStringLiteral("font-size: 12px; color: %1; padding: 18px; border: none;").arg(qssColor(c.dim)));
            listLay->addWidget(emptyLbl);
        }
        listLay->addStretch(1);
    };

    rebuildList(QString());
    connect(searchEdit, &QLineEdit::textChanged, popup, rebuildList);

    const QPoint anchor = m_contactsBtn
                              ? m_contactsBtn->mapToGlobal(QPoint(0, m_contactsBtn->height() + 4))
                              : mapToGlobal(QPoint(width() / 2 - 180, 64));
    popup->move(anchor);
    popup->show();
    searchEdit->setFocus();
}

int ComposeDialog::automaticComposeZoomPercent() const {
    const QScreen *scr = screen() ? screen() : QGuiApplication::primaryScreen();
    if (scr && scr->geometry().width() >= 2048) {
        return 120;
    }
    return 100;
}

void ComposeDialog::applyBodyBaseFont() {
    if (!m_bodyEdit) return;
    QFont base = m_bodyEdit->font();
    if (!m_defaultFontFamily.isEmpty()) {
        base.setFamily(m_defaultFontFamily);
    }
    const qreal scaledPt = std::max<qreal>(6.0, m_defaultFontSize * (static_cast<qreal>(m_composeZoomPercent) / 100.0));
    base.setPointSizeF(scaledPt);
    m_bodyEdit->setFont(base);
    m_bodyEdit->document()->setDefaultFont(base);

    // Re-apply stylesheet font-family / font-size so the global QWidget { font-size } rule cannot override it.
    const auto &s = ThemeManager::instance().settings();
    const bool dark = ThemeManager::instance().isDark();
    const ColorTokens c = colorTokens(s.theme, dark);
    QString fontCss;
    if (!m_defaultFontFamily.isEmpty()) {
        QString safeFamily = m_defaultFontFamily;
        safeFamily.replace(QLatin1Char('"'), QStringLiteral("\\\""));
        fontCss += QStringLiteral("font-family: \"%1\"; ").arg(safeFamily);
    }
    fontCss += QStringLiteral("font-size: %1pt; ").arg(QString::number(scaledPt, 'f', 1));
    m_bodyEdit->setStyleSheet(
        QStringLiteral("QTextEdit { background: %1; color: %2; %3 padding: 10px 14px; border: none; %4 }")
            .arg(qssColor(c.contentBg))
            .arg(qssColor(c.text))
            .arg(fontCss)
            .arg(m_voiceBar && m_voiceBar->isVisible()
                     ? QStringLiteral("border-top: 2px solid #0A84FF;")
                     : QString()));
    updateStatusCounter();
}

void ComposeDialog::zoomInBody() {
    m_composeZoomPercent = qBound(50, m_composeZoomPercent + 10, 250);
    applyBodyBaseFont();
}

void ComposeDialog::zoomOutBody() {
    m_composeZoomPercent = qBound(50, m_composeZoomPercent - 10, 250);
    applyBodyBaseFont();
}

void ComposeDialog::resetZoomBody() {
    m_composeZoomPercent = automaticComposeZoomPercent();
    applyBodyBaseFont();
}

void ComposeDialog::openFontPanel() {
    if (!m_bodyEdit) return;
    QFont currentFont = m_bodyEdit->textCursor().charFormat().font();
    if (currentFont.pointSizeF() <= 0) {
        currentFont.setPointSizeF(m_bodyEdit->font().pointSizeF());
    }
    showMacFontPanel(currentFont, [this](const QFont &chosen) {
        applyFontToSelectionOrCursor(chosen);
    });
}

void ComposeDialog::applyFontToSelectionOrCursor(const QFont &chosen) {
    if (!m_bodyEdit) return;
    QTextCharFormat fmt;
    if (!chosen.family().isEmpty()) {
        fmt.setFontFamilies({ chosen.family() });
    }
    if (chosen.pointSizeF() > 0.0) {
        fmt.setFontPointSize(chosen.pointSizeF());
    }
    fmt.setFontWeight(chosen.weight());
    fmt.setFontItalic(chosen.italic());
    fmt.setFontUnderline(chosen.underline());

    QTextCursor cursor = m_bodyEdit->textCursor();
    if (cursor.hasSelection()) {
        const int selStart = cursor.selectionStart();
        const int selEnd = cursor.selectionEnd();
        cursor.mergeCharFormat(fmt);
        cursor.setPosition(selStart);
        cursor.setPosition(selEnd, QTextCursor::KeepAnchor);
        m_bodyEdit->setTextCursor(cursor);
    }
    m_bodyEdit->mergeCurrentCharFormat(fmt);
    markDirty();
}

void ComposeDialog::syncCursorFormatForSegment() {
    if (!m_bodyEdit) return;
    QTextCursor cursor = m_bodyEdit->textCursor();
    if (cursor.hasSelection()) return;

    // When clicking inside (or at the start of) a formatted segment, inherit that segment's
    // explicit character format so newly typed text matches the surrounding formatted text.
    const int pos = cursor.position();
    QTextCharFormat chosenFmt = cursor.charFormat();
    const bool hasExplicit = chosenFmt.hasProperty(QTextFormat::FontFamilies) ||
                             chosenFmt.hasProperty(QTextFormat::FontPointSize) ||
                             chosenFmt.hasProperty(QTextFormat::FontWeight) ||
                             chosenFmt.hasProperty(QTextFormat::FontItalic);
    if (!hasExplicit && pos < m_bodyEdit->document()->characterCount() - 1) {
        QTextCursor probe(m_bodyEdit->document());
        probe.setPosition(pos + 1);
        const QTextCharFormat nextFmt = probe.charFormat();
        if (nextFmt.hasProperty(QTextFormat::FontFamilies) ||
            nextFmt.hasProperty(QTextFormat::FontPointSize) ||
            nextFmt.hasProperty(QTextFormat::FontWeight) ||
            nextFmt.hasProperty(QTextFormat::FontItalic)) {
            m_bodyEdit->setCurrentCharFormat(nextFmt);
        }
    }
}

void ComposeDialog::markDirty() {
    m_dirty = true;
}

void ComposeDialog::toggleVoiceRecorder(bool visible) {
    if (!m_voiceBar) return;
    if (!visible) {
        m_voiceBar->stopAll();
    }
    m_voiceBar->setVisible(visible);
    if (m_voiceBtn && m_voiceBtn->isChecked() != visible) {
        const bool blocked = m_voiceBtn->blockSignals(true);
        m_voiceBtn->setChecked(visible);
        m_voiceBtn->blockSignals(blocked);
    }
    applyBodyBaseFont();
}

void ComposeDialog::insertVoiceTile(const QString &filePath,
                                    const QString &displayName,
                                    int durationSecs,
                                    const QVector<float> &waveform) {
    if (!m_bodyEdit || filePath.isEmpty()) return;

    QFileInfo fi(filePath);
    const quint64 fileSize = fi.exists() ? static_cast<quint64>(fi.size()) : 0;
    const QString ext = fi.suffix().toLower();
    const QString fmtLabel = (ext == QLatin1String("m4a")) ? QStringLiteral("MP4") : QStringLiteral("WAV");
    const QString contentType = (ext == QLatin1String("m4a"))
                                    ? QStringLiteral("audio/mp4")
                                    : QStringLiteral("audio/wav");

    QTextCharFormat tileFmt;
    tileFmt.setObjectType(VoiceTileTextObject::ObjectType);
    tileFmt.setProperty(VoiceTileTextObject::PropFilePath, filePath);
    tileFmt.setProperty(VoiceTileTextObject::PropDisplayName, displayName);
    tileFmt.setProperty(VoiceTileTextObject::PropDurationSecs, durationSecs);
    tileFmt.setProperty(VoiceTileTextObject::PropFileSize, static_cast<qint64>(fileSize));
    tileFmt.setProperty(VoiceTileTextObject::PropFormatLabel, fmtLabel);
    tileFmt.setProperty(VoiceTileTextObject::PropWaveform, encodeWaveformString(waveform));
    tileFmt.setProperty(VoiceTileTextObject::PropIsPlaying, false);

    QTextCursor cur = m_bodyEdit->textCursor();
    cur.beginEditBlock();
    cur.insertText(QStringLiteral("\n"));
    cur.insertText(QString(QChar::ObjectReplacementCharacter), tileFmt);
    cur.insertText(QStringLiteral("\n"));
    cur.endEditBlock();
    m_bodyEdit->setTextCursor(cur);

    // Track in attachments list so it is included on send/save without duplicating header chips
    bool exists = false;
    for (const AttachmentEntry &e : m_attachments) {
        if (!e.path.isEmpty() && e.path == filePath) {
            exists = true;
            break;
        }
    }
    if (!exists) {
        AttachmentEntry entry;
        entry.path = filePath;
        entry.filename = displayName;
        entry.contentType = contentType;
        entry.size = fileSize;
        entry.isInlineVoice = true;
        m_attachments.push_back(entry);
        rebuildAttachmentChips();
    }
    updateStatusCounter();
}

bool ComposeDialog::findVoiceTileAtPos(const QPoint &viewportPos,
                                       int *charPosOut,
                                       QRectF *tileRectOut,
                                       QTextCharFormat *formatOut) const {
    if (!m_bodyEdit) return false;
    QTextDocument *doc = m_bodyEdit->document();
    const qreal scrollX = m_bodyEdit->horizontalScrollBar() ? m_bodyEdit->horizontalScrollBar()->value() : 0.0;
    const qreal scrollY = m_bodyEdit->verticalScrollBar() ? m_bodyEdit->verticalScrollBar()->value() : 0.0;

    for (QTextBlock blk = doc->begin(); blk.isValid(); blk = blk.next()) {
        for (auto it = blk.begin(); !it.atEnd(); ++it) {
            const QTextFragment frag = it.fragment();
            if (!frag.isValid()) continue;
            const QTextCharFormat fmt = frag.charFormat();
            if (fmt.objectType() != VoiceTileTextObject::ObjectType) continue;

            const QString txt = frag.text();
            for (int i = 0; i < txt.size(); ++i) {
                if (txt.at(i) != QChar::ObjectReplacementCharacter) continue;
                const int charPos = frag.position() + i;
                QTextCursor c(doc);
                c.setPosition(charPos);
                const QRect cr = m_bodyEdit->cursorRect(c);
                const QRectF tileRect(cr.left(),
                                      cr.top() + (cr.height() - VoiceTileTextObject::CardHeight) * 0.5,
                                      VoiceTileTextObject::CardWidth,
                                      VoiceTileTextObject::CardHeight);
                Q_UNUSED(scrollX);
                Q_UNUSED(scrollY);
                if (tileRect.contains(QPointF(viewportPos))) {
                    if (charPosOut) *charPosOut = charPos;
                    if (tileRectOut) *tileRectOut = tileRect;
                    if (formatOut) *formatOut = fmt;
                    return true;
                }
            }
        }
    }
    return false;
}

void ComposeDialog::setVoiceTilePlayingState(int targetCharPos, bool playing) {
    if (!m_bodyEdit) return;
    QTextDocument *doc = m_bodyEdit->document();
    QTextCursor c(doc);
    if (targetCharPos < 0 || targetCharPos >= doc->characterCount()) {
        return;
    }
    c.setPosition(targetCharPos);
    c.setPosition(targetCharPos + 1, QTextCursor::KeepAnchor);
    QTextCharFormat fmt = c.charFormat();
    if (fmt.objectType() == VoiceTileTextObject::ObjectType) {
        fmt.setProperty(VoiceTileTextObject::PropIsPlaying, playing);
        c.setCharFormat(fmt);
        m_bodyEdit->viewport()->update();
    }
}

void ComposeDialog::stopInlineVoicePlayback() {
    m_inlineVoiceAudio.stopPlayback();
    if (m_playingTileCharPos >= 0) {
        setVoiceTilePlayingState(m_playingTileCharPos, false);
        m_playingTileCharPos = -1;
        m_playingTilePath.clear();
    }
}

void ComposeDialog::removeVoiceTileAt(int charPos, const QString &filePath) {
    if (!m_bodyEdit) return;
    if (m_playingTileCharPos == charPos || (!filePath.isEmpty() && m_playingTilePath == filePath)) {
        stopInlineVoicePlayback();
    }

    QTextDocument *doc = m_bodyEdit->document();
    if (charPos >= 0 && charPos < doc->characterCount()) {
        QTextCursor c(doc);
        c.setPosition(charPos);
        c.setPosition(charPos + 1, QTextCursor::KeepAnchor);
        c.removeSelectedText();
    }

    if (!filePath.isEmpty()) {
        for (int i = m_attachments.size() - 1; i >= 0; --i) {
            if (m_attachments.at(i).path == filePath) {
                m_attachments.removeAt(i);
            }
        }
        rebuildAttachmentChips();
    }
    updateStatusCounter();
}

bool ComposeDialog::eventFilter(QObject *watched, QEvent *event) {
    if (m_bodyEdit && watched == m_bodyEdit->viewport()) {
        const bool isClassic = (ThemeManager::instance().settings().theme == ThemeChoice::ClassicApp);
        if (event->type() == QEvent::MouseMove) {
            auto *me = static_cast<QMouseEvent *>(event);
            int charPos = -1;
            QRectF tileRect;
            QTextCharFormat fmt;
            if (findVoiceTileAtPos(me->pos(), &charPos, &tileRect, &fmt)) {
                const QRectF card = tileRect.adjusted(1.0, 2.0, -1.0, -2.0);
                const bool overBtn = VoiceTileTextObject::playButtonRect(card, isClassic).contains(me->position())
                                     || VoiceTileTextObject::removeButtonRect(card, isClassic).contains(me->position());
                m_bodyEdit->viewport()->setCursor(overBtn ? Qt::PointingHandCursor : Qt::ArrowCursor);
            } else {
                m_bodyEdit->viewport()->setCursor(Qt::IBeamCursor);
            }
        } else if (event->type() == QEvent::MouseButtonPress) {
            auto *me = static_cast<QMouseEvent *>(event);
            if (me->button() == Qt::LeftButton) {
                int charPos = -1;
                QRectF tileRect;
                QTextCharFormat fmt;
                if (findVoiceTileAtPos(me->pos(), &charPos, &tileRect, &fmt)) {
                    const QRectF card = tileRect.adjusted(1.0, 2.0, -1.0, -2.0);
                    const QString filePath = fmt.property(VoiceTileTextObject::PropFilePath).toString();
                    if (VoiceTileTextObject::playButtonRect(card, isClassic).contains(me->position())) {
                        if (m_playingTileCharPos == charPos) {
                            stopInlineVoicePlayback();
                        } else {
                            stopInlineVoicePlayback();
                            QString err;
                            if (m_inlineVoiceAudio.startPlayback(filePath, [this, charPos]() {
                                    if (m_playingTileCharPos == charPos) {
                                        setVoiceTilePlayingState(charPos, false);
                                        m_playingTileCharPos = -1;
                                        m_playingTilePath.clear();
                                    }
                                }, &err)) {
                                m_playingTileCharPos = charPos;
                                m_playingTilePath = filePath;
                                setVoiceTilePlayingState(charPos, true);
                            }
                        }
                        return true;
                    }
                    if (VoiceTileTextObject::removeButtonRect(card, isClassic).contains(me->position())) {
                        removeVoiceTileAt(charPos, filePath);
                        return true;
                    }
                }
            }
        }
    }
    return QDialog::eventFilter(watched, event);
}

void ComposeDialog::addAttachment() {
    const QStringList files = QFileDialog::getOpenFileNames(this, tr("Attach Files or Media"));
    if (files.isEmpty()) return;

    for (const QString &path : files) {
        attachFile(path, true);
    }
}

void ComposeDialog::attachFile(const QString &path, bool embedMediaInline) {
    if (path.isEmpty()) return;
    QFileInfo fi(path);
    if (!fi.exists() || !fi.isFile()) return;

    for (const AttachmentEntry &e : m_attachments) {
        if (!e.path.isEmpty() && e.path == path) {
            return;
        }
    }

    QMimeDatabase mimeDb;
    const QString contentType = mimeDb.mimeTypeForFile(path).name();
    const quint64 fileSize = static_cast<quint64>(fi.size());

    if (embedMediaInline && m_bodyEdit && contentType.startsWith(QLatin1String("audio/"))) {
        const int durSecs = qMax(1, static_cast<int>(std::round(MacVoiceAudio::audioDurationSecs(path))));
        insertVoiceTile(path, fi.fileName(), durSecs, {});
        return;
    }

    AttachmentEntry entry;
    entry.path = path;
    entry.filename = fi.fileName();
    entry.contentType = contentType;
    entry.size = fileSize;

    if (embedMediaInline && m_bodyEdit && contentType.startsWith(QLatin1String("image/"))) {
        QImageReader reader(path);
        reader.setAutoTransform(true);
        QImage img = reader.read();
        if (!img.isNull()) {
            const QString cid = QStringLiteral("inline-img-%1-%2@posthutch.inline")
                                    .arg(QDateTime::currentMSecsSinceEpoch())
                                    .arg(++m_inlineMediaSeq);
            const QUrl resUrl(QStringLiteral("cid:") + cid);
            constexpr int kMaxInlineWidth = 480;
            QImage preview = (img.width() > kMaxInlineWidth)
                                 ? img.scaledToWidth(kMaxInlineWidth, Qt::SmoothTransformation)
                                 : img;
            m_bodyEdit->document()->addResource(QTextDocument::ImageResource, resUrl, preview);

            QTextImageFormat imgFmt;
            imgFmt.setName(resUrl.toString());
            imgFmt.setWidth(preview.width());
            imgFmt.setHeight(preview.height());

            QTextCursor cur = m_bodyEdit->textCursor();
            cur.beginEditBlock();
            if (!cur.atBlockStart()) {
                cur.insertText(QStringLiteral("\n"));
            }
            cur.insertImage(imgFmt);
            cur.insertText(QStringLiteral("\n"));
            cur.endEditBlock();
            m_bodyEdit->setTextCursor(cur);

            entry.contentId = cid;
            entry.isInlineMedia = true;
        }
    } else if (embedMediaInline && m_bodyEdit && contentType.startsWith(QLatin1String("video/"))) {
        const QString resKey = QStringLiteral("posthutch-video-%1-%2")
                                   .arg(QDateTime::currentMSecsSinceEpoch())
                                   .arg(++m_inlineMediaSeq);
        const QUrl resUrl(QStringLiteral("posthutch-media://") + resKey);
        QImage card(320, 52, QImage::Format_ARGB32_Premultiplied);
        card.fill(Qt::transparent);
        {
            QPainter p(&card);
            p.setRenderHint(QPainter::Antialiasing, true);
            const QRectF r(1, 1, 318, 50);
            p.setBrush(QColor(0x1F, 0x29, 0x37));
            p.setPen(QPen(QColor(0x4B, 0x55, 0x63), 1.0));
            p.drawRoundedRect(r, 8.0, 8.0);
            // Play badge
            const QRectF badge(12, 12, 28, 28);
            p.setBrush(QColor(0x3B, 0x82, 0xF6));
            p.setPen(Qt::NoPen);
            p.drawEllipse(badge);
            QPainterPath tri;
            tri.moveTo(badge.left() + 11.0, badge.top() + 8.0);
            tri.lineTo(badge.right() - 8.0, badge.center().y());
            tri.lineTo(badge.left() + 11.0, badge.bottom() - 8.0);
            tri.closeSubpath();
            p.setBrush(Qt::white);
            p.drawPath(tri);
            // Filename & size
            QFont f = p.font();
            f.setPointSizeF(11.0);
            f.setBold(true);
            p.setFont(f);
            p.setPen(QColor(0xF9, 0xFA, 0xFB));
            p.drawText(QRectF(48, 7, 258, 18), Qt::AlignLeft | Qt::AlignVCenter,
                       QFontMetrics(f).elidedText(fi.fileName(), Qt::ElideMiddle, 256));
            f.setPointSizeF(9.5);
            f.setBold(false);
            p.setFont(f);
            p.setPen(QColor(0x9C, 0xA3, 0xAF));
            p.drawText(QRectF(48, 26, 258, 16), Qt::AlignLeft | Qt::AlignVCenter,
                       QStringLiteral("Video \u00b7 %1").arg(formatByteCount(static_cast<qsizetype>(fileSize))));
        }
        m_bodyEdit->document()->addResource(QTextDocument::ImageResource, resUrl, card);
        QTextImageFormat imgFmt;
        imgFmt.setName(resUrl.toString());
        imgFmt.setWidth(card.width());
        imgFmt.setHeight(card.height());
        QTextCursor cur = m_bodyEdit->textCursor();
        cur.beginEditBlock();
        if (!cur.atBlockStart()) {
            cur.insertText(QStringLiteral("\n"));
        }
        cur.insertImage(imgFmt);
        cur.insertText(QStringLiteral("\n"));
        cur.endEditBlock();
        m_bodyEdit->setTextCursor(cur);
        entry.contentId = resKey;
        entry.isInlineMedia = true;
    }

    m_attachments.push_back(entry);
    rebuildAttachmentChips();
    updateStatusCounter();
    markDirty();
}

void ComposeDialog::embedPastedImage(const QImage &image) {
    if (image.isNull()) return;
    const QString fileName = QStringLiteral("pasted-image-%1-%2.png")
                                 .arg(QDateTime::currentMSecsSinceEpoch())
                                 .arg(++m_inlineMediaSeq);
    const QString tempPath = QDir::temp().filePath(fileName);
    if (!image.save(tempPath, "PNG")) {
        return;
    }
    attachFile(tempPath, true);
}

void ComposeDialog::removeInlineObjectsFor(const QString &filePath, const QString &contentId) {
    if (!m_bodyEdit) return;
    if (!filePath.isEmpty() && m_playingTilePath == filePath) {
        stopInlineVoicePlayback();
    }
    QTextDocument *doc = m_bodyEdit->document();
    QVector<int> positionsToRemove;
    for (QTextBlock blk = doc->begin(); blk.isValid(); blk = blk.next()) {
        for (auto it = blk.begin(); !it.atEnd(); ++it) {
            const QTextFragment frag = it.fragment();
            if (!frag.isValid()) continue;
            const QTextCharFormat fmt = frag.charFormat();
            bool match = false;
            if (fmt.objectType() == VoiceTileTextObject::ObjectType && !filePath.isEmpty()) {
                match = (fmt.property(VoiceTileTextObject::PropFilePath).toString() == filePath);
            } else if (fmt.isImageFormat() && !contentId.isEmpty()) {
                const QString name = fmt.toImageFormat().name();
                match = (name == QStringLiteral("cid:") + contentId ||
                         name == QStringLiteral("posthutch-media://") + contentId);
            }
            if (!match) continue;
            const QString txt = frag.text();
            for (int i = 0; i < txt.size(); ++i) {
                if (txt.at(i) == QChar::ObjectReplacementCharacter) {
                    positionsToRemove.push_back(frag.position() + i);
                }
            }
        }
    }
    for (int i = positionsToRemove.size() - 1; i >= 0; --i) {
        QTextCursor c(doc);
        c.setPosition(positionsToRemove.at(i));
        c.setPosition(positionsToRemove.at(i) + 1, QTextCursor::KeepAnchor);
        c.removeSelectedText();
    }
}

void ComposeDialog::removeAttachmentAt(int index) {
    if (index < 0 || index >= m_attachments.size()) return;
    const AttachmentEntry removed = m_attachments.at(index);
    m_attachments.removeAt(index);
    if (removed.isInlineVoice || removed.isInlineMedia) {
        removeInlineObjectsFor(removed.path, removed.contentId);
    }
    rebuildAttachmentChips();
    updateStatusCounter();
}

bool ComposeDialog::hasInlineVoiceTiles() const {
    if (!m_bodyEdit) return false;
    QTextDocument *doc = m_bodyEdit->document();
    for (QTextBlock blk = doc->begin(); blk.isValid(); blk = blk.next()) {
        for (auto it = blk.begin(); !it.atEnd(); ++it) {
            const QTextFragment frag = it.fragment();
            if (frag.isValid() && frag.charFormat().objectType() == VoiceTileTextObject::ObjectType) {
                return true;
            }
        }
    }
    return false;
}

bool ComposeDialog::hasInlineRichContent() const {
    if (!m_bodyEdit) return false;
    QTextDocument *doc = m_bodyEdit->document();
    for (QTextBlock blk = doc->begin(); blk.isValid(); blk = blk.next()) {
        for (auto it = blk.begin(); !it.atEnd(); ++it) {
            const QTextFragment frag = it.fragment();
            if (!frag.isValid()) continue;
            const QTextCharFormat fmt = frag.charFormat();
            if (fmt.objectType() == VoiceTileTextObject::ObjectType || fmt.isImageFormat()) {
                return true;
            }
        }
    }
    return false;
}

QString ComposeDialog::buildPlainBody() const {
    if (!m_bodyEdit) return QString();
    QStringList lines;
    QTextDocument *doc = m_bodyEdit->document();
    for (QTextBlock blk = doc->begin(); blk.isValid(); blk = blk.next()) {
        QString line;
        for (auto it = blk.begin(); !it.atEnd(); ++it) {
            const QTextFragment frag = it.fragment();
            if (!frag.isValid()) continue;
            const QTextCharFormat fmt = frag.charFormat();
            if (fmt.objectType() == VoiceTileTextObject::ObjectType) {
                const QString name = fmt.property(VoiceTileTextObject::PropDisplayName).toString();
                const int dur = fmt.property(VoiceTileTextObject::PropDurationSecs).toInt();
                line += QStringLiteral("[Voice Note (%1): %2]").arg(formatDurationMMSS(dur), name);
            } else if (fmt.isImageFormat()) {
                const QString name = fmt.toImageFormat().name();
                if (name.startsWith(QLatin1String("cid:"))) {
                    const QString cid = name.mid(4);
                    QString fname = QStringLiteral("image");
                    for (const AttachmentEntry &e : m_attachments) {
                        if (e.contentId == cid) {
                            fname = e.filename;
                            break;
                        }
                    }
                    line += QStringLiteral("[Inline Image: %1]").arg(fname);
                } else if (name.startsWith(QLatin1String("posthutch-media://"))) {
                    const QString key = name.mid(14);
                    QString fname = QStringLiteral("media");
                    for (const AttachmentEntry &e : m_attachments) {
                        if (e.contentId == key) {
                            fname = e.filename;
                            break;
                        }
                    }
                    line += QStringLiteral("[Media: %1]").arg(fname);
                }
            } else {
                QString txt = frag.text();
                txt.remove(QChar::ObjectReplacementCharacter);
                txt.replace(QChar(0x2028), QLatin1Char('\n'));
                line += txt;
            }
        }
        lines.append(line);
    }
    return lines.join(QLatin1Char('\n'));
}

QString ComposeDialog::buildHtmlBody(const QString &voiceLipsCid) const {
    if (!m_bodyEdit) return QString();
    QString html;
    html += QStringLiteral("<!DOCTYPE html><html><body style=\"font-family:-apple-system,BlinkMacSystemFont,'Helvetica Neue',Helvetica,Arial,sans-serif;font-size:13px;line-height:1.45;\">");
    QTextDocument *doc = m_bodyEdit->document();
    for (QTextBlock blk = doc->begin(); blk.isValid(); blk = blk.next()) {
        html += QStringLiteral("<p style=\"margin:0 0 8px 0;\">");
        bool blockHasContent = false;
        for (auto it = blk.begin(); !it.atEnd(); ++it) {
            const QTextFragment frag = it.fragment();
            if (!frag.isValid()) continue;
            const QTextCharFormat fmt = frag.charFormat();
            if (fmt.objectType() == VoiceTileTextObject::ObjectType) {
                const QString name = fmt.property(VoiceTileTextObject::PropDisplayName).toString().toHtmlEscaped();
                const int dur = fmt.property(VoiceTileTextObject::PropDurationSecs).toInt();
                const qint64 sz = fmt.property(VoiceTileTextObject::PropFileSize).toLongLong();
                const QString durText = formatDurationMMSS(dur).toHtmlEscaped();
                const QString sizeText = formatByteCount(static_cast<qsizetype>(sz)).toHtmlEscaped();
                html += QStringLiteral(
                    "<span style=\"display:inline-flex;align-items:center;gap:8px;padding:6px 12px;"
                    "border:1px solid #cbd5e1;border-radius:8px;background:#f8fafc;\">");
                if (!voiceLipsCid.isEmpty()) {
                    html += QStringLiteral("<img src=\"cid:%1\" width=\"28\" height=\"22\" alt=\"Voice Note\" "
                                           "style=\"vertical-align:middle;border:0;\" />")
                                .arg(voiceLipsCid.toHtmlEscaped());
                }
                html += QStringLiteral(
                    "<span style=\"vertical-align:middle;\">"
                    "<strong>Voice Note (%1)</strong> &middot; %2 (%3)</span></span>")
                            .arg(durText, name, sizeText);
                blockHasContent = true;
            } else if (fmt.isImageFormat()) {
                const QString name = fmt.toImageFormat().name();
                if (name.startsWith(QLatin1String("cid:"))) {
                    const QString cid = name.mid(4).toHtmlEscaped();
                    html += QStringLiteral("<img src=\"cid:%1\" style=\"max-width:100%;height:auto;border-radius:4px;\" />").arg(cid);
                    blockHasContent = true;
                } else if (name.startsWith(QLatin1String("posthutch-media://"))) {
                    const QString key = name.mid(14);
                    QString fname = QStringLiteral("media");
                    quint64 fsize = 0;
                    for (const AttachmentEntry &e : m_attachments) {
                        if (e.contentId == key) {
                            fname = e.filename;
                            fsize = e.size;
                            break;
                        }
                    }
                    html += QStringLiteral(
                        "<span style=\"display:inline-block;padding:6px 12px;border:1px solid #cbd5e1;"
                        "border-radius:8px;background:#f8fafc;\"><strong>Media Attachment:</strong> %1 (%2)</span>")
                                .arg(fname.toHtmlEscaped(), formatByteCount(static_cast<qsizetype>(fsize)).toHtmlEscaped());
                    blockHasContent = true;
                }
            } else {
                QString txt = frag.text();
                txt.remove(QChar::ObjectReplacementCharacter);
                if (!txt.isEmpty()) {
                    QString escaped = txt.toHtmlEscaped();
                    escaped.replace(QChar(0x2028), QStringLiteral("<br/>"));
                    escaped.replace(QLatin1Char('\n'), QStringLiteral("<br/>"));
                    html += escaped;
                    blockHasContent = true;
                }
            }
        }
        if (!blockHasContent) {
            html += QStringLiteral("<br/>");
        }
        html += QStringLiteral("</p>");
    }
    html += QStringLiteral("</body></html>");
    return html;
}

void ComposeDialog::stagePendingAttachments(std::function<void(bool ok, const QString &err)> done) {
    if (!m_core || !m_core->isOpen()) {
        done(false, tr("The mail core is not open."));
        return;
    }

    struct PendingJob {
        int attachmentIndex; // -1 for voice lips inline PNG
        QString path;
        QString filename;
        QString contentType;
    };
    auto jobs = std::make_shared<QVector<PendingJob>>();

    for (int i = 0; i < m_attachments.size(); ++i) {
        const AttachmentEntry &e = m_attachments.at(i);
        if (e.existingId <= 0 && !e.path.isEmpty()) {
            jobs->push_back(PendingJob{
                i,
                e.path,
                e.filename,
                e.contentType.isEmpty() ? QStringLiteral("application/octet-stream") : e.contentType
            });
        }
    }

    if (hasInlineVoiceTiles() && m_lipsIconStagedId <= 0) {
        if (m_lipsIconTempPath.isEmpty() || !QFileInfo::exists(m_lipsIconTempPath)) {
            QImage lipsImg(56, 44, QImage::Format_ARGB32_Premultiplied);
            lipsImg.fill(Qt::transparent);
            {
                QPainter p(&lipsImg);
                p.setRenderHint(QPainter::Antialiasing, true);
                drawLipsVector(&p, QRectF(4.0, 4.0, 48.0, 36.0));
            }
            const QString tmpPath = QDir::temp().filePath(QStringLiteral("posthutch-voice-lips.png"));
            if (lipsImg.save(tmpPath, "PNG")) {
                m_lipsIconTempPath = tmpPath;
            }
        }
        if (!m_lipsIconTempPath.isEmpty() && QFileInfo::exists(m_lipsIconTempPath)) {
            jobs->push_back(PendingJob{
                -1,
                m_lipsIconTempPath,
                QStringLiteral("voice-note-lips.png"),
                QStringLiteral("image/png")
            });
        }
    }

    if (jobs->isEmpty()) {
        done(true, QString());
        return;
    }

    auto runNext = std::make_shared<std::function<void(int)>>();
    *runNext = [this, jobs, done, runNext](int idx) {
        if (idx >= jobs->size()) {
            done(true, QString());
            return;
        }
        const PendingJob job = jobs->at(idx);
        QJsonObject params;
        params.insert(QStringLiteral("path"), job.path);
        params.insert(QStringLiteral("filename"), job.filename);
        params.insert(QStringLiteral("content_type"), job.contentType);
        m_core->callAsync(
            QStringLiteral("stage_attachment"),
            params,
            this,
            [this, job, idx, done, runNext](const QJsonValue &res, const QString &err) {
                if (!err.isEmpty() || !res.isObject()) {
                    done(false, err.isEmpty() ? tr("Failed to stage attachment %1.").arg(job.filename) : err);
                    return;
                }
                const qint64 stagedId = res.toObject().value(QStringLiteral("id")).toInteger();
                if (stagedId <= 0) {
                    done(false, tr("Failed to stage attachment %1.").arg(job.filename));
                    return;
                }
                if (job.attachmentIndex < 0) {
                    m_lipsIconStagedId = stagedId;
                } else if (job.attachmentIndex >= 0 && job.attachmentIndex < m_attachments.size()) {
                    m_attachments[job.attachmentIndex].existingId = stagedId;
                    m_attachments[job.attachmentIndex].isExistingRef = true;
                }
                (*runNext)(idx + 1);
            });
    };
    (*runNext)(0);
}

QJsonObject ComposeDialog::buildPayload() const {
    QJsonObject draftObj;
    draftObj.insert(QStringLiteral("account_id"), m_accountId);
    if (m_draftId > 0) {
        draftObj.insert(QStringLiteral("draft_id"), m_draftId);
    }
    draftObj.insert(QStringLiteral("to"), parseAddressList(m_toEdit->text()));
    draftObj.insert(QStringLiteral("cc"), parseAddressList(m_ccEdit->text()));
    draftObj.insert(QStringLiteral("bcc"), parseAddressList(m_bccEdit->text()));
    draftObj.insert(QStringLiteral("subject"), m_subjectEdit->text().trimmed());
    draftObj.insert(QStringLiteral("body"), buildPlainBody());

    const bool hasVoice = hasInlineVoiceTiles();
    const QString lipsCid = (hasVoice && m_lipsIconStagedId > 0)
                                ? QString::fromLatin1(kVoiceLipsCid)
                                : QString();
    if (hasInlineRichContent()) {
        draftObj.insert(QStringLiteral("html_body"), buildHtmlBody(lipsCid));
    }

    QJsonArray attachArr;
    for (const AttachmentEntry &e : m_attachments) {
        if (e.existingId <= 0) continue;
        QJsonObject ao;
        ao.insert(QStringLiteral("id"), e.existingId);
        ao.insert(QStringLiteral("filename"), e.filename);
        ao.insert(QStringLiteral("content_type"), e.contentType.isEmpty()
                                                      ? QStringLiteral("application/octet-stream")
                                                      : e.contentType);
        ao.insert(QStringLiteral("size"), static_cast<qint64>(e.size));
        if (e.isInlineMedia && !e.contentId.isEmpty() && e.contentType.startsWith(QLatin1String("image/"))) {
            ao.insert(QStringLiteral("content_id"), e.contentId);
        }
        attachArr.append(ao);
    }
    if (!lipsCid.isEmpty() && m_lipsIconStagedId > 0) {
        QJsonObject lipsObj;
        lipsObj.insert(QStringLiteral("id"), m_lipsIconStagedId);
        lipsObj.insert(QStringLiteral("filename"), QStringLiteral("voice-note-lips.png"));
        lipsObj.insert(QStringLiteral("content_type"), QStringLiteral("image/png"));
        lipsObj.insert(QStringLiteral("size"), QFileInfo(m_lipsIconTempPath).size());
        lipsObj.insert(QStringLiteral("content_id"), lipsCid);
        attachArr.append(lipsObj);
    }
    draftObj.insert(QStringLiteral("attachments"), attachArr);

    if (!m_inReplyTo.isEmpty()) {
        draftObj.insert(QStringLiteral("in_reply_to"), m_inReplyTo);
    }
    QJsonArray refsArr;
    for (const QString &r : m_references) {
        refsArr.append(r);
    }
    draftObj.insert(QStringLiteral("references"), refsArr);

    QJsonObject wrapper;
    wrapper.insert(QStringLiteral("draft"), draftObj);
    return wrapper;
}

void ComposeDialog::saveDraft(bool closeAfterSave) {
    auto setStatus = [this](const QString &msg) {
        if (m_actionStatusLabel) m_actionStatusLabel->setText(msg);
        if (m_topStatusLabel && m_topStatusStrip && m_topStatusStrip->isVisible()) {
            m_topStatusLabel->setText(msg);
        }
    };

    if (!m_core || !m_core->isOpen()) {
        setStatus(tr("Draft cannot be saved while the core is not open."));
        return;
    }

    if (m_saveBtn) m_saveBtn->setEnabled(false);
    setStatus(tr("Saving draft\u2026"));

    stagePendingAttachments([this, setStatus, closeAfterSave](bool ok, const QString &stageErr) {
        if (!ok) {
            if (m_saveBtn) m_saveBtn->setEnabled(true);
            setStatus(tr("Save failed."));
            QMessageBox::warning(this, tr("Save Draft Failed"), stageErr);
            return;
        }
        m_core->callAsync(
            QStringLiteral("save_draft"),
            buildPayload(),
            this,
            [this, setStatus, closeAfterSave](const QJsonValue &res, const QString &err) {
                if (m_saveBtn) m_saveBtn->setEnabled(true);
                if (!err.isEmpty()) {
                    setStatus(tr("Save failed."));
                    QMessageBox::warning(this, tr("Save Draft Failed"), err);
                    return;
                }
                if (res.isObject()) {
                    const qint64 newId = res.toObject().value(QStringLiteral("id")).toInteger();
                    if (newId > 0) m_draftId = newId;
                }
                m_dirty = false;
                setStatus(tr("Draft saved."));
                emit draftSaved(m_accountId);
                if (closeAfterSave) {
                    m_bypassClosePrompt = true;
                    close();
                }
            });
    });
}

void ComposeDialog::sendMessage() {
    auto setStatus = [this](const QString &msg) {
        if (m_actionStatusLabel) m_actionStatusLabel->setText(msg);
        if (m_topStatusLabel && m_topStatusStrip && m_topStatusStrip->isVisible()) {
            m_topStatusLabel->setText(msg);
        }
    };

    if (m_toEdit->text().trimmed().isEmpty()) {
        QMessageBox::warning(this, tr("Send Message"), tr("Please enter at least one recipient in the To field."));
        return;
    }
    if (!m_core || !m_core->isOpen()) {
        QMessageBox::warning(this, tr("Send Message"), tr("The mail core is not open."));
        return;
    }

    if (m_sendBtn) m_sendBtn->setEnabled(false);
    if (m_saveBtn) m_saveBtn->setEnabled(false);
    setStatus(tr("Sending\u2026"));

    stagePendingAttachments([this, setStatus](bool ok, const QString &stageErr) {
        if (!ok) {
            updateSendButtonState();
            if (m_saveBtn) m_saveBtn->setEnabled(true);
            setStatus(tr("Send failed."));
            QMessageBox::warning(this, tr("Send Failed"), stageErr);
            return;
        }
        m_core->callAsync(
            QStringLiteral("send_message"),
            buildPayload(),
            this,
            [this, setStatus](const QJsonValue &, const QString &err) {
                if (!err.isEmpty()) {
                    updateSendButtonState();
                    if (m_saveBtn) m_saveBtn->setEnabled(true);
                    setStatus(tr("Send failed."));
                    QMessageBox::warning(this, tr("Send Failed"), err);
                    return;
                }

                m_dirty = false;
                m_bypassClosePrompt = true;
                emit messageSent(m_accountId);
                accept();
            });
    });
}

void ComposeDialog::keyPressEvent(QKeyEvent *event) {
    if (event && event->key() == Qt::Key_Escape) {
        closeMacFontPanelIfOpen();
        event->accept();
        return;
    }
    QDialog::keyPressEvent(event);
}

void ComposeDialog::closeEvent(QCloseEvent *event) {
    if (m_dirty && !m_bypassClosePrompt) {
        QMessageBox box(this);
        box.setWindowTitle(tr("Save Draft?"));
        box.setText(tr("Do you want to save this message as a draft before closing?"));
        box.setIcon(QMessageBox::Question);
        QPushButton *saveBtn = box.addButton(tr("Save Draft"), QMessageBox::AcceptRole);
        QPushButton *discardBtn = box.addButton(tr("Discard"), QMessageBox::DestructiveRole);
        QPushButton *cancelBtn = box.addButton(tr("Cancel"), QMessageBox::RejectRole);
        box.setDefaultButton(saveBtn);
        box.exec();

        if (box.clickedButton() == cancelBtn || !box.clickedButton()) {
            event->ignore();
            return;
        }
        if (box.clickedButton() == saveBtn) {
            event->ignore();
            saveDraft(true);
            return;
        }
        Q_UNUSED(discardBtn);
    }

    stopInlineVoicePlayback();
    if (m_voiceBar) m_voiceBar->stopAll();
    QSettings().setValue(QLatin1String("window/composeGeometry"), saveGeometry());
    QDialog::closeEvent(event);
}

void ComposeDialog::hideEvent(QHideEvent *event) {
    if (isVisible() || !geometry().isNull()) {
        QSettings().setValue(QLatin1String("window/composeGeometry"), saveGeometry());
    }
    QDialog::hideEvent(event);
}

} // namespace posthutch
