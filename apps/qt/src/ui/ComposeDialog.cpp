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
#include <QInputDialog>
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
#include <QSplitter>
#include <QTextDocumentFragment>
#include <QTextList>
#include <QWebEnginePage>
#include <QWebEngineProfile>
#include <QWebEngineSettings>
#include <QWebEngineUrlRequestInfo>
#include <QWebEngineUrlRequestInterceptor>
#include <QWebEngineView>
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
    std::function<QString(const QString &)> onSanitizePastedHtml;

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
            // Security: sanitize pasted rich HTML through posthutch-mime so
            // clipboard content cannot smuggle scripts, remote tracking pixels,
            // PHP tags or dangerous CSS into the compose editor.
            if (acceptRichText() && source->hasHtml() && onSanitizePastedHtml) {
                const QString cleaned = onSanitizePastedHtml(source->html());
                if (!cleaned.isEmpty()) {
                    textCursor().insertHtml(cleaned);
                    return;
                }
            }
            if (!acceptRichText() && source->hasText()) {
                textCursor().insertText(source->text());
                return;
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
        m_defaultFontSize = qBound(8, qs.value(QLatin1String("composing/defaultFontSize"), 13).toInt(), 72);
        m_defaultFontBold = qs.value(QLatin1String("composing/defaultFontBold"), false).toBool();
        m_defaultFontItalic = qs.value(QLatin1String("composing/defaultFontItalic"), false).toBool();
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
    m_toEdit->setPlaceholderText(tr("recipient@example.com (search Address Book by name, email, company, phone, notes…)"));
    auto *toAddBtn = new QToolButton(m_toRowWidget);
    toAddBtn->setText(QStringLiteral("+"));
    toAddBtn->setToolTip(tr("Open macOS Address Book (\u2325\u2318A)"));
    toAddBtn->setFixedSize(22, 22);
    toAddBtn->setCursor(Qt::PointingHandCursor);
    connect(toAddBtn, &QToolButton::clicked, this, &ComposeDialog::showContactsPopup);
    toRow->addWidget(toLbl);
    toRow->addWidget(m_toEdit, 1);
    toRow->addWidget(toAddBtn, 0);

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

    // Format selector (Rich Text default, Plain Text, HTML) + word-processor formatting bar
    buildFormattingBar();
    root->addWidget(m_richFormatBar);
    root->addWidget(m_htmlModeBar);

    // Rich-text body editor (supports per-selection fonts, inline images/media, and Voice Notes)
    auto *bodyEdit = new ComposeBodyEdit(this);
    bodyEdit->onPastedImage = [this](const QImage &img) { embedPastedImage(img); };
    bodyEdit->onDroppedFile = [this](const QString &path) { attachFile(path, true); };
    bodyEdit->onSanitizePastedHtml = [this](const QString &rawHtml) -> QString {
        if (!m_core || !m_core->isOpen()) {
            return QTextDocumentFragment::fromHtml(rawHtml).toPlainText().toHtmlEscaped();
        }
        QJsonObject params;
        params.insert(QStringLiteral("html"), rawHtml);
        QString err;
        const QJsonValue res = m_core->call(QStringLiteral("sanitize_compose_html"), params, &err);
        if (err.isEmpty() && res.isObject()) {
            return res.toObject().value(QStringLiteral("html")).toString();
        }
        return QTextDocumentFragment::fromHtml(rawHtml).toPlainText().toHtmlEscaped();
    };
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

    m_editorSplitter = new QSplitter(Qt::Horizontal, this);
    m_editorSplitter->setHandleWidth(4);
    m_editorSplitter->addWidget(m_bodyEdit);
    root->addWidget(m_editorSplitter, 1);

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
        if (m_composeFormat == ComposeFormat::Html && m_htmlPreviewView && m_htmlPreviewView->isVisible()) {
            refreshHtmlLivePreview();
        }
    });
    connect(m_bodyEdit, &QTextEdit::cursorPositionChanged, this, [this]() {
        syncCursorFormatForSegment();
        updateFormattingButtonsFromCursor();
        if (m_formatPainterArmed && m_composeFormat == ComposeFormat::RichText) {
            QTextCursor c = m_bodyEdit->textCursor();
            if (c.hasSelection()) {
                c.setCharFormat(m_paintedCharFormat);
                m_bodyEdit->setTextCursor(c);
                m_formatPainterArmed = false;
                if (m_painterBtn) m_painterBtn->setChecked(false);
            }
        }
    });
    connect(&ThemeManager::instance(), &ThemeManager::appearanceChanged, this, &ComposeDialog::applyTheme);

    // Keyboard shortcuts: Address Book (Opt+Cmd+A), Bold/Italic/Underline, Font Panel
    auto *abShortcut = new QShortcut(QKeySequence(Qt::ALT | Qt::CTRL | Qt::Key_A), this);
    connect(abShortcut, &QShortcut::activated, this, &ComposeDialog::showContactsPopup);
    auto *boldSc = new QShortcut(QKeySequence::Bold, this);
    connect(boldSc, &QShortcut::activated, this, [this]() {
        if (m_composeFormat == ComposeFormat::RichText && m_boldBtn) m_boldBtn->click();
    });
    auto *italicSc = new QShortcut(QKeySequence::Italic, this);
    connect(italicSc, &QShortcut::activated, this, [this]() {
        if (m_composeFormat == ComposeFormat::RichText && m_italicBtn) m_italicBtn->click();
    });
    auto *underlineSc = new QShortcut(QKeySequence::Underline, this);
    connect(underlineSc, &QShortcut::activated, this, [this]() {
        if (m_composeFormat == ComposeFormat::RichText && m_underlineBtn) m_underlineBtn->click();
    });

    // Apply default compose format (Rich Text by default)
    const QString savedFmt = QSettings().value(QStringLiteral("compose/defaultFormat"), QStringLiteral("rich")).toString();
    ComposeFormat initialFmt = ComposeFormat::RichText;
    if (savedFmt == QLatin1String("plain")) initialFmt = ComposeFormat::PlainText;
    else if (savedFmt == QLatin1String("html")) initialFmt = ComposeFormat::Html;
    setComposeFormat(initialFmt, false);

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
            m_contactsBtn = makeButton(tr("Address Book"), ToolbarIconId::Contacts);
            m_contactsBtn->setToolTip(tr("Open macOS Address Book (\u2325\u2318A)"));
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
        { QStringLiteral("contacts"), tr("Address Book"), IconSet::toolbarIcon(ToolbarIconId::Contacts, s.theme, s.iconStyle, dark, 18) },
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
    m_cachedContacts = fetchMacContacts(promptForAccess, &status);
    QStringList suggestions;
    suggestions.reserve(m_cachedContacts.size());
    for (const auto &ct : m_cachedContacts) {
        const QString name = ct.name.trimmed();
        const QString email = ct.email.trimmed();
        if (email.isEmpty()) continue;
        QString entry = !name.isEmpty() ? QStringLiteral("%1 <%2>").arg(name, email) : email;
        // Append non-empty vCard metadata so QCompleter matches on company,
        // department, nickname, phone, city or notes as you type; the activated
        // handler strips the trailing metadata suffix before inserting.
        QStringList meta;
        if (!ct.organization.isEmpty()) meta << ct.organization;
        if (!ct.department.isEmpty()) meta << ct.department;
        if (!ct.nickname.isEmpty()) meta << ct.nickname;
        if (!ct.phones.isEmpty()) meta << ct.phones.first();
        if (!ct.notes.isEmpty()) meta << ct.notes.left(48);
        if (!meta.isEmpty()) {
            entry += QStringLiteral("  \u2014 ") + meta.join(QStringLiteral(" \u00B7 "));
        }
        suggestions.append(entry);
    }
    if (suggestions.isEmpty()) return;

    auto stripMetaSuffix = [](QLineEdit *edit) {
        if (!edit) return;
        const QString text = edit->text();
        const qsizetype sep = text.indexOf(QStringLiteral("  \u2014 "));
        if (sep > 0) {
            edit->setText(text.left(sep).trimmed());
        }
    };

    if (!m_contactsCompleter) {
        m_contactsCompleter = new QCompleter(this);
        m_contactsCompleter->setCaseSensitivity(Qt::CaseInsensitive);
        m_contactsCompleter->setFilterMode(Qt::MatchContains);
        m_contactsCompleter->setMaxVisibleItems(10);
        m_toEdit->setCompleter(m_contactsCompleter);
        m_ccEdit->setCompleter(m_contactsCompleter);
        m_bccEdit->setCompleter(m_contactsCompleter);
        connect(m_contactsCompleter, QOverload<const QString &>::of(&QCompleter::activated),
                this, [this, stripMetaSuffix](const QString &) {
                    QTimer::singleShot(0, this, [this, stripMetaSuffix]() {
                        stripMetaSuffix(m_toEdit);
                        stripMetaSuffix(m_ccEdit);
                        stripMetaSuffix(m_bccEdit);
                    });
                });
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
    refreshContactsCompleter(false);
    showMacAddressBookPanel([this](const QString &field, const QString &name, const QString &email) {
        if (field == QLatin1String("cc")) {
            if (!m_ccVisible) {
                m_ccVisible = true;
                if (m_ccToggleBtn) m_ccToggleBtn->setChecked(true);
                updateCcBccVisibility();
            }
            appendRecipient(m_ccEdit, name, email);
        } else if (field == QLatin1String("bcc")) {
            if (!m_bccVisible) {
                m_bccVisible = true;
                if (m_bccToggleBtn) m_bccToggleBtn->setChecked(true);
                updateCcBccVisibility();
            }
            appendRecipient(m_bccEdit, name, email);
        } else {
            appendRecipient(m_toEdit, name, email);
        }
        markDirty();
        updateSendButtonState();
    });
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
    base.setBold(m_defaultFontBold);
    base.setItalic(m_defaultFontItalic);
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
    if (m_defaultFontBold) fontCss += QStringLiteral("font-weight: bold; ");
    if (m_defaultFontItalic) fontCss += QStringLiteral("font-style: italic; ");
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

namespace {
class ComposePreviewInterceptor : public QWebEngineUrlRequestInterceptor {
public:
    explicit ComposePreviewInterceptor(QObject *parent = nullptr)
        : QWebEngineUrlRequestInterceptor(parent) {}
    void interceptRequest(QWebEngineUrlRequestInfo &info) override {
        const QString scheme = info.requestUrl().scheme().toLower();
        if (scheme != QLatin1String("about") &&
            scheme != QLatin1String("data") &&
            scheme != QLatin1String("cid")) {
            info.block(true);
        }
    }
};
} // namespace

void ComposeDialog::buildFormattingBar() {
    m_richFormatBar = new QFrame(this);
    m_richFormatBar->setObjectName(QStringLiteral("composeRichFormatBar"));
    auto *lay = new QHBoxLayout(m_richFormatBar);
    lay->setContentsMargins(10, 4, 10, 4);
    lay->setSpacing(4);

    // Format mode selector (Rich Text [default], Plain Text, HTML)
    auto *fmtLbl = new QLabel(tr("Format:"), m_richFormatBar);
    fmtLbl->setStyleSheet(QStringLiteral("font-size: 11px; font-weight: 600;"));
    m_formatCombo = new QComboBox(m_richFormatBar);
    m_formatCombo->addItem(tr("Rich Text"), static_cast<int>(ComposeFormat::RichText));
    m_formatCombo->addItem(tr("Plain Text"), static_cast<int>(ComposeFormat::PlainText));
    m_formatCombo->addItem(tr("HTML"), static_cast<int>(ComposeFormat::Html));
    m_formatCombo->setFixedHeight(24);
    connect(m_formatCombo, qOverload<int>(&QComboBox::currentIndexChanged), this, [this](int idx) {
        const auto target = static_cast<ComposeFormat>(m_formatCombo->itemData(idx).toInt());
        if (target != m_composeFormat) {
            setComposeFormat(target, true);
        }
    });
    lay->addWidget(fmtLbl);
    lay->addWidget(m_formatCombo);

    auto makeFmtBtn = [this](const QString &text, const QString &tip, bool checkable = false) {
        auto *b = new QToolButton(m_richFormatBar);
        b->setText(text);
        b->setToolTip(tip);
        b->setCheckable(checkable);
        b->setFixedHeight(24);
        b->setMinimumWidth(26);
        b->setFocusPolicy(Qt::NoFocus);
        return b;
    };

    // Paragraph style presets
    m_paraStyleCombo = new QComboBox(m_richFormatBar);
    m_paraStyleCombo->addItems({
        tr("Body"),
        tr("Heading 1"),
        tr("Heading 2"),
        tr("Heading 3"),
        tr("Block Quote"),
        tr("Code"),
    });
    m_paraStyleCombo->setFixedHeight(24);
    m_paraStyleCombo->setToolTip(tr("Paragraph Style"));
    connect(m_paraStyleCombo, qOverload<int>(&QComboBox::activated),
            this, &ComposeDialog::applyParagraphStyle);
    lay->addWidget(m_paraStyleCombo);

    // Character formatting
    m_boldBtn = makeFmtBtn(QStringLiteral("B"), tr("Bold (\u2318B)"), true);
    QFont bf = m_boldBtn->font(); bf.setBold(true); m_boldBtn->setFont(bf);
    connect(m_boldBtn, &QToolButton::clicked, this, [this](bool on) {
        QTextCharFormat f; f.setFontWeight(on ? QFont::Bold : QFont::Normal);
        m_bodyEdit->mergeCurrentCharFormat(f);
        m_bodyEdit->setFocus();
    });
    lay->addWidget(m_boldBtn);

    m_italicBtn = makeFmtBtn(QStringLiteral("I"), tr("Italic (\u2318I)"), true);
    QFont itf = m_italicBtn->font(); itf.setItalic(true); m_italicBtn->setFont(itf);
    connect(m_italicBtn, &QToolButton::clicked, this, [this](bool on) {
        QTextCharFormat f; f.setFontItalic(on);
        m_bodyEdit->mergeCurrentCharFormat(f);
        m_bodyEdit->setFocus();
    });
    lay->addWidget(m_italicBtn);

    m_underlineBtn = makeFmtBtn(QStringLiteral("U"), tr("Underline (\u2318U)"), true);
    QFont uf = m_underlineBtn->font(); uf.setUnderline(true); m_underlineBtn->setFont(uf);
    connect(m_underlineBtn, &QToolButton::clicked, this, [this](bool on) {
        QTextCharFormat f; f.setFontUnderline(on);
        m_bodyEdit->mergeCurrentCharFormat(f);
        m_bodyEdit->setFocus();
    });
    lay->addWidget(m_underlineBtn);

    m_strikeBtn = makeFmtBtn(QStringLiteral("S"), tr("Strikethrough"), true);
    QFont sf = m_strikeBtn->font(); sf.setStrikeOut(true); m_strikeBtn->setFont(sf);
    connect(m_strikeBtn, &QToolButton::clicked, this, [this](bool on) {
        QTextCharFormat f; f.setFontStrikeOut(on);
        m_bodyEdit->mergeCurrentCharFormat(f);
        m_bodyEdit->setFocus();
    });
    lay->addWidget(m_strikeBtn);

    m_supBtn = makeFmtBtn(QStringLiteral("x\u00B2"), tr("Superscript"), true);
    connect(m_supBtn, &QToolButton::clicked, this, [this](bool on) {
        if (on && m_subBtn) m_subBtn->setChecked(false);
        QTextCharFormat f;
        f.setVerticalAlignment(on ? QTextCharFormat::AlignSuperScript : QTextCharFormat::AlignNormal);
        m_bodyEdit->mergeCurrentCharFormat(f);
        m_bodyEdit->setFocus();
    });
    lay->addWidget(m_supBtn);

    m_subBtn = makeFmtBtn(QStringLiteral("x\u2082"), tr("Subscript"), true);
    connect(m_subBtn, &QToolButton::clicked, this, [this](bool on) {
        if (on && m_supBtn) m_supBtn->setChecked(false);
        QTextCharFormat f;
        f.setVerticalAlignment(on ? QTextCharFormat::AlignSubScript : QTextCharFormat::AlignNormal);
        m_bodyEdit->mergeCurrentCharFormat(f);
        m_bodyEdit->setFocus();
    });
    lay->addWidget(m_subBtn);

    // Native macOS Color Panels
    m_textColorBtn = makeFmtBtn(QStringLiteral("A\u25A0"), tr("Text Color (macOS Colors Panel)"));
    connect(m_textColorBtn, &QToolButton::clicked, this, &ComposeDialog::openTextColorPanel);
    lay->addWidget(m_textColorBtn);

    m_bgColorBtn = makeFmtBtn(QStringLiteral("Hi"), tr("Highlight Color (macOS Colors Panel)"));
    connect(m_bgColorBtn, &QToolButton::clicked, this, &ComposeDialog::openHighlightColorPanel);
    lay->addWidget(m_bgColorBtn);

    // Paragraph alignment
    m_alignLeftBtn = makeFmtBtn(QStringLiteral("\u2261L"), tr("Align Left"), true);
    connect(m_alignLeftBtn, &QToolButton::clicked, this, [this]() {
        m_bodyEdit->setAlignment(Qt::AlignLeft); updateFormattingButtonsFromCursor(); m_bodyEdit->setFocus();
    });
    m_alignCenterBtn = makeFmtBtn(QStringLiteral("\u2261C"), tr("Align Center"), true);
    connect(m_alignCenterBtn, &QToolButton::clicked, this, [this]() {
        m_bodyEdit->setAlignment(Qt::AlignHCenter); updateFormattingButtonsFromCursor(); m_bodyEdit->setFocus();
    });
    m_alignRightBtn = makeFmtBtn(QStringLiteral("\u2261R"), tr("Align Right"), true);
    connect(m_alignRightBtn, &QToolButton::clicked, this, [this]() {
        m_bodyEdit->setAlignment(Qt::AlignRight); updateFormattingButtonsFromCursor(); m_bodyEdit->setFocus();
    });
    m_alignJustifyBtn = makeFmtBtn(QStringLiteral("\u2261J"), tr("Justify"), true);
    connect(m_alignJustifyBtn, &QToolButton::clicked, this, [this]() {
        m_bodyEdit->setAlignment(Qt::AlignJustify); updateFormattingButtonsFromCursor(); m_bodyEdit->setFocus();
    });
    lay->addWidget(m_alignLeftBtn);
    lay->addWidget(m_alignCenterBtn);
    lay->addWidget(m_alignRightBtn);
    lay->addWidget(m_alignJustifyBtn);

    // Lists & Indentation
    m_bulletListBtn = makeFmtBtn(QStringLiteral("\u2022\u2261"), tr("Bulleted List"), true);
    connect(m_bulletListBtn, &QToolButton::clicked, this, &ComposeDialog::toggleBulletList);
    lay->addWidget(m_bulletListBtn);

    m_numberListBtn = makeFmtBtn(QStringLiteral("1.\u2261"), tr("Numbered List"), true);
    connect(m_numberListBtn, &QToolButton::clicked, this, &ComposeDialog::toggleNumberedList);
    lay->addWidget(m_numberListBtn);

    m_outdentBtn = makeFmtBtn(QStringLiteral("\u21E4"), tr("Decrease Indent"));
    connect(m_outdentBtn, &QToolButton::clicked, this, [this]() { changeIndent(-1); });
    lay->addWidget(m_outdentBtn);

    m_indentBtn = makeFmtBtn(QStringLiteral("\u21E5"), tr("Increase Indent"));
    connect(m_indentBtn, &QToolButton::clicked, this, [this]() { changeIndent(1); });
    lay->addWidget(m_indentBtn);

    m_lineSpacingCombo = new QComboBox(m_richFormatBar);
    m_lineSpacingCombo->addItem(tr("1.0\u00D7"), 1.0);
    m_lineSpacingCombo->addItem(tr("1.15\u00D7"), 1.15);
    m_lineSpacingCombo->addItem(tr("1.5\u00D7"), 1.5);
    m_lineSpacingCombo->addItem(tr("2.0\u00D7"), 2.0);
    m_lineSpacingCombo->setCurrentIndex(1);
    m_lineSpacingCombo->setFixedHeight(24);
    m_lineSpacingCombo->setToolTip(tr("Line Spacing"));
    connect(m_lineSpacingCombo, qOverload<int>(&QComboBox::activated), this, [this](int idx) {
        applyLineSpacing(m_lineSpacingCombo->itemData(idx).toDouble());
    });
    lay->addWidget(m_lineSpacingCombo);

    // Link, HR, Format Painter, Clear Formatting, Spelling Panel
    m_linkBtn = makeFmtBtn(QStringLiteral("Link"), tr("Insert Link (http/https/mailto)"));
    connect(m_linkBtn, &QToolButton::clicked, this, &ComposeDialog::insertLinkDialog);
    lay->addWidget(m_linkBtn);

    m_hrBtn = makeFmtBtn(QStringLiteral("\u2014"), tr("Insert Horizontal Rule"));
    connect(m_hrBtn, &QToolButton::clicked, this, &ComposeDialog::insertHorizontalRule);
    lay->addWidget(m_hrBtn);

    m_painterBtn = makeFmtBtn(QStringLiteral("Paint"), tr("Format Painter (copy selection formatting)"), true);
    connect(m_painterBtn, &QToolButton::clicked, this, &ComposeDialog::toggleFormatPainter);
    lay->addWidget(m_painterBtn);

    m_clearFmtBtn = makeFmtBtn(QStringLiteral("Tx"), tr("Clear Formatting"));
    connect(m_clearFmtBtn, &QToolButton::clicked, this, &ComposeDialog::clearFormatting);
    lay->addWidget(m_clearFmtBtn);

    m_spellBtn = makeFmtBtn(QStringLiteral("ABC\u2713"), tr("Spelling & Grammar (macOS Panel)"));
    connect(m_spellBtn, &QToolButton::clicked, this, []() { showMacSpellingPanel(); });
    lay->addWidget(m_spellBtn);

    lay->addStretch(1);

    // HTML Source mode helper bar (hidden unless HTML mode is active)
    m_htmlModeBar = new QFrame(this);
    m_htmlModeBar->setObjectName(QStringLiteral("composeHtmlModeBar"));
    auto *hLay = new QHBoxLayout(m_htmlModeBar);
    hLay->setContentsMargins(10, 4, 10, 4);
    hLay->setSpacing(8);
    auto *htmlInfo = new QLabel(tr("HTML Source Mode — scripts, event handlers, PHP tags and CSS url() are automatically stripped."), m_htmlModeBar);
    htmlInfo->setStyleSheet(QStringLiteral("font-size: 11px;"));
    m_htmlPreviewToggleBtn = new QPushButton(tr("Show Hardened Live Preview"), m_htmlModeBar);
    m_htmlPreviewToggleBtn->setCheckable(true);
    m_htmlPreviewToggleBtn->setFixedHeight(22);
    connect(m_htmlPreviewToggleBtn, &QPushButton::toggled, this, &ComposeDialog::toggleHtmlLivePreview);
    hLay->addWidget(htmlInfo, 1);
    hLay->addWidget(m_htmlPreviewToggleBtn);
    m_htmlModeBar->setVisible(false);
}

void ComposeDialog::setComposeFormat(ComposeFormat format, bool confirmStrip) {
    const ComposeFormat previous = m_composeFormat;
    if (confirmStrip && previous == ComposeFormat::RichText && format == ComposeFormat::PlainText &&
        m_bodyEdit && !m_bodyEdit->toPlainText().trimmed().isEmpty()) {
        const auto ans = QMessageBox::question(
            this,
            tr("Switch to Plain Text?"),
            tr("Switching to Plain Text will remove rich formatting from this message body. Continue?"),
            QMessageBox::Yes | QMessageBox::Cancel,
            QMessageBox::Cancel);
        if (ans != QMessageBox::Yes) {
            if (m_formatCombo) {
                QSignalBlocker blk(m_formatCombo);
                const int prevIdx = m_formatCombo->findData(static_cast<int>(previous));
                if (prevIdx >= 0) m_formatCombo->setCurrentIndex(prevIdx);
            }
            return;
        }
    }

    m_composeFormat = format;
    if (m_formatCombo) {
        QSignalBlocker blk(m_formatCombo);
        const int idx = m_formatCombo->findData(static_cast<int>(format));
        if (idx >= 0) m_formatCombo->setCurrentIndex(idx);
    }

    const bool isRich = (format == ComposeFormat::RichText);
    const bool isHtml = (format == ComposeFormat::Html);

    // Keep the Format combo itself visible in all modes; hide the rich-text
    // formatting buttons when not in Rich Text mode.
    const QList<QWidget *> richWidgets = {
        m_paraStyleCombo, m_boldBtn, m_italicBtn, m_underlineBtn, m_strikeBtn,
        m_supBtn, m_subBtn, m_textColorBtn, m_bgColorBtn, m_alignLeftBtn,
        m_alignCenterBtn, m_alignRightBtn, m_alignJustifyBtn, m_bulletListBtn,
        m_numberListBtn, m_outdentBtn, m_indentBtn, m_lineSpacingCombo,
        m_linkBtn, m_hrBtn, m_painterBtn, m_clearFmtBtn, m_spellBtn
    };
    for (QWidget *w : richWidgets) {
        if (w) w->setVisible(isRich);
    }
    if (m_htmlModeBar) {
        m_htmlModeBar->setVisible(isHtml);
    }
    if (!isHtml && m_htmlPreviewToggleBtn && m_htmlPreviewToggleBtn->isChecked()) {
        m_htmlPreviewToggleBtn->setChecked(false);
    }

    if (!m_bodyEdit) return;

    if (previous == ComposeFormat::RichText && format == ComposeFormat::PlainText) {
        const QString plain = buildPlainBody();
        m_bodyEdit->setAcceptRichText(false);
        m_bodyEdit->setPlainText(plain);
    } else if (previous == ComposeFormat::RichText && format == ComposeFormat::Html) {
        const QString htmlSrc = buildHtmlBody(QString());
        m_bodyEdit->setAcceptRichText(false);
        QFont mono(QStringLiteral("Menlo"));
        mono.setStyleHint(QFont::Monospace);
        mono.setPointSize(12);
        m_bodyEdit->setFont(mono);
        m_bodyEdit->setPlainText(htmlSrc);
    } else if (previous == ComposeFormat::Html && format == ComposeFormat::RichText) {
        QString rawHtml = m_bodyEdit->toPlainText();
        if (m_core && m_core->isOpen()) {
            QJsonObject params;
            params.insert(QStringLiteral("html"), rawHtml);
            QString err;
            const QJsonValue res = m_core->call(QStringLiteral("sanitize_compose_html"), params, &err);
            if (err.isEmpty() && res.isObject()) {
                rawHtml = res.toObject().value(QStringLiteral("html")).toString();
            }
        }
        m_bodyEdit->setAcceptRichText(true);
        applyBodyBaseFont();
        m_bodyEdit->setHtml(rawHtml);
    } else if (previous == ComposeFormat::Html && format == ComposeFormat::PlainText) {
        const QString plain = QTextDocumentFragment::fromHtml(m_bodyEdit->toPlainText()).toPlainText();
        m_bodyEdit->setAcceptRichText(false);
        applyBodyBaseFont();
        m_bodyEdit->setPlainText(plain);
    } else if (format == ComposeFormat::Html) {
        m_bodyEdit->setAcceptRichText(false);
        QFont mono(QStringLiteral("Menlo"));
        mono.setStyleHint(QFont::Monospace);
        mono.setPointSize(12);
        m_bodyEdit->setFont(mono);
    } else if (format == ComposeFormat::PlainText) {
        m_bodyEdit->setAcceptRichText(false);
        applyBodyBaseFont();
    } else {
        m_bodyEdit->setAcceptRichText(true);
        applyBodyBaseFont();
    }

    updateFormattingButtonsFromCursor();
}

void ComposeDialog::updateFormattingButtonsFromCursor() {
    if (!m_bodyEdit || m_composeFormat != ComposeFormat::RichText) return;
    const QTextCursor c = m_bodyEdit->textCursor();
    const QTextCharFormat cf = c.charFormat();
    if (m_boldBtn) m_boldBtn->setChecked(cf.fontWeight() >= QFont::Bold);
    if (m_italicBtn) m_italicBtn->setChecked(cf.fontItalic());
    if (m_underlineBtn) m_underlineBtn->setChecked(cf.fontUnderline());
    if (m_strikeBtn) m_strikeBtn->setChecked(cf.fontStrikeOut());
    if (m_supBtn) m_supBtn->setChecked(cf.verticalAlignment() == QTextCharFormat::AlignSuperScript);
    if (m_subBtn) m_subBtn->setChecked(cf.verticalAlignment() == QTextCharFormat::AlignSubScript);

    const Qt::Alignment align = m_bodyEdit->alignment();
    if (m_alignLeftBtn) m_alignLeftBtn->setChecked(align.testFlag(Qt::AlignLeft) || align == Qt::Alignment());
    if (m_alignCenterBtn) m_alignCenterBtn->setChecked(align.testFlag(Qt::AlignHCenter));
    if (m_alignRightBtn) m_alignRightBtn->setChecked(align.testFlag(Qt::AlignRight));
    if (m_alignJustifyBtn) m_alignJustifyBtn->setChecked(align.testFlag(Qt::AlignJustify));

    QTextList *list = c.currentList();
    if (m_bulletListBtn) {
        m_bulletListBtn->setChecked(list && (list->format().style() == QTextListFormat::ListDisc ||
                                             list->format().style() == QTextListFormat::ListCircle ||
                                             list->format().style() == QTextListFormat::ListSquare));
    }
    if (m_numberListBtn) {
        m_numberListBtn->setChecked(list && (list->format().style() == QTextListFormat::ListDecimal ||
                                             list->format().style() == QTextListFormat::ListLowerAlpha ||
                                             list->format().style() == QTextListFormat::ListLowerRoman));
    }
}

void ComposeDialog::applyParagraphStyle(int presetIndex) {
    if (!m_bodyEdit || m_composeFormat != ComposeFormat::RichText) return;
    QTextCursor c = m_bodyEdit->textCursor();
    c.beginEditBlock();
    QTextBlockFormat bf = c.blockFormat();
    QTextCharFormat cf;
    bf.setHeadingLevel(0);
    bf.setLeftMargin(0);
    if (presetIndex == 0) { // Body
        cf.setFontPointSize(m_defaultFontSize);
        cf.setFontWeight(QFont::Normal);
        cf.setFontItalic(false);
        cf.setFontFamilies({m_defaultFontFamily.isEmpty() ? QStringLiteral("Helvetica") : m_defaultFontFamily});
    } else if (presetIndex == 1) { // Heading 1
        bf.setHeadingLevel(1);
        cf.setFontPointSize(m_defaultFontSize + 7);
        cf.setFontWeight(QFont::Bold);
    } else if (presetIndex == 2) { // Heading 2
        bf.setHeadingLevel(2);
        cf.setFontPointSize(m_defaultFontSize + 4);
        cf.setFontWeight(QFont::Bold);
    } else if (presetIndex == 3) { // Heading 3
        bf.setHeadingLevel(3);
        cf.setFontPointSize(m_defaultFontSize + 2);
        cf.setFontWeight(QFont::Bold);
    } else if (presetIndex == 4) { // Block Quote
        bf.setLeftMargin(20);
        cf.setFontItalic(true);
        cf.setForeground(QColor(0x64, 0x6B, 0x78));
    } else if (presetIndex == 5) { // Code
        cf.setFontFamilies({QStringLiteral("Menlo"), QStringLiteral("Courier New")});
        cf.setFontPointSize(std::max(10, m_defaultFontSize - 1));
    }
    c.setBlockFormat(bf);
    c.select(QTextCursor::BlockUnderCursor);
    c.mergeCharFormat(cf);
    c.endEditBlock();
    m_bodyEdit->setFocus();
}

void ComposeDialog::openTextColorPanel() {
    if (!m_bodyEdit || m_composeFormat != ComposeFormat::RichText) return;
    const QColor current = m_bodyEdit->textColor().isValid() ? m_bodyEdit->textColor() : QColor(Qt::black);
    showMacColorPanel(current, [this](const QColor &chosen) {
        if (!m_bodyEdit || m_composeFormat != ComposeFormat::RichText) return;
        QTextCharFormat f;
        f.setForeground(chosen);
        m_bodyEdit->mergeCurrentCharFormat(f);
    });
}

void ComposeDialog::openHighlightColorPanel() {
    if (!m_bodyEdit || m_composeFormat != ComposeFormat::RichText) return;
    const QColor current = m_bodyEdit->textBackgroundColor().isValid()
                               ? m_bodyEdit->textBackgroundColor()
                               : QColor(0xFF, 0xF5, 0x9D);
    showMacColorPanel(current, [this](const QColor &chosen) {
        if (!m_bodyEdit || m_composeFormat != ComposeFormat::RichText) return;
        QTextCharFormat f;
        f.setBackground(chosen);
        m_bodyEdit->mergeCurrentCharFormat(f);
    });
}

void ComposeDialog::toggleBulletList() {
    if (!m_bodyEdit || m_composeFormat != ComposeFormat::RichText) return;
    QTextCursor c = m_bodyEdit->textCursor();
    if (QTextList *list = c.currentList()) {
        if (list->format().style() == QTextListFormat::ListDisc) {
            list->remove(c.block());
            QTextBlockFormat bf = c.blockFormat();
            bf.setIndent(0);
            c.setBlockFormat(bf);
            updateFormattingButtonsFromCursor();
            m_bodyEdit->setFocus();
            return;
        }
    }
    QTextListFormat lf;
    lf.setStyle(QTextListFormat::ListDisc);
    c.createList(lf);
    updateFormattingButtonsFromCursor();
    m_bodyEdit->setFocus();
}

void ComposeDialog::toggleNumberedList() {
    if (!m_bodyEdit || m_composeFormat != ComposeFormat::RichText) return;
    QTextCursor c = m_bodyEdit->textCursor();
    if (QTextList *list = c.currentList()) {
        if (list->format().style() == QTextListFormat::ListDecimal) {
            list->remove(c.block());
            QTextBlockFormat bf = c.blockFormat();
            bf.setIndent(0);
            c.setBlockFormat(bf);
            updateFormattingButtonsFromCursor();
            m_bodyEdit->setFocus();
            return;
        }
    }
    QTextListFormat lf;
    lf.setStyle(QTextListFormat::ListDecimal);
    c.createList(lf);
    updateFormattingButtonsFromCursor();
    m_bodyEdit->setFocus();
}

void ComposeDialog::changeIndent(int delta) {
    if (!m_bodyEdit || m_composeFormat != ComposeFormat::RichText) return;
    QTextCursor c = m_bodyEdit->textCursor();
    QTextBlockFormat bf = c.blockFormat();
    const int next = std::clamp(bf.indent() + delta, 0, 8);
    bf.setIndent(next);
    bf.setLeftMargin(next * 24.0);
    c.setBlockFormat(bf);
    m_bodyEdit->setFocus();
}

void ComposeDialog::applyLineSpacing(qreal factor) {
    if (!m_bodyEdit || m_composeFormat != ComposeFormat::RichText) return;
    QTextCursor c = m_bodyEdit->textCursor();
    QTextBlockFormat bf = c.blockFormat();
    bf.setLineHeight(factor * 100.0, QTextBlockFormat::ProportionalHeight);
    c.setBlockFormat(bf);
    m_bodyEdit->setFocus();
}

void ComposeDialog::insertLinkDialog() {
    if (!m_bodyEdit || m_composeFormat != ComposeFormat::RichText) return;
    bool ok = false;
    const QString urlStr = QInputDialog::getText(
        this,
        tr("Insert Link"),
        tr("Destination URL (http://, https:// or mailto:):"),
        QLineEdit::Normal,
        QStringLiteral("https://"),
        &ok).trimmed();
    if (!ok || urlStr.isEmpty()) return;

    const QUrl url(urlStr);
    const QString scheme = url.scheme().toLower();
    if (scheme != QLatin1String("http") &&
        scheme != QLatin1String("https") &&
        scheme != QLatin1String("mailto")) {
        QMessageBox::warning(
            this,
            tr("Unsupported Link Scheme"),
            tr("For security, only http://, https:// and mailto: links may be inserted."));
        return;
    }

    QTextCursor c = m_bodyEdit->textCursor();
    const QString linkText = c.hasSelection() ? c.selectedText() : url.toString();
    QTextCharFormat cf = c.charFormat();
    cf.setAnchor(true);
    cf.setAnchorHref(url.toString());
    cf.setForeground(QColor(0x0A, 0x66, 0xE6));
    cf.setFontUnderline(true);
    c.insertText(linkText, cf);
    m_bodyEdit->setFocus();
}

void ComposeDialog::insertHorizontalRule() {
    if (!m_bodyEdit || m_composeFormat != ComposeFormat::RichText) return;
    m_bodyEdit->textCursor().insertHtml(QStringLiteral("<hr /><p><br/></p>"));
    m_bodyEdit->setFocus();
}

void ComposeDialog::clearFormatting() {
    if (!m_bodyEdit || m_composeFormat != ComposeFormat::RichText) return;
    QTextCursor c = m_bodyEdit->textCursor();
    QTextCharFormat plain;
    QFont base;
    if (!m_defaultFontFamily.isEmpty()) base.setFamily(m_defaultFontFamily);
    base.setPointSize(m_defaultFontSize);
    plain.setFont(base);
    c.setCharFormat(plain);
    QTextBlockFormat bf;
    c.setBlockFormat(bf);
    m_bodyEdit->setTextCursor(c);
    updateFormattingButtonsFromCursor();
    m_bodyEdit->setFocus();
}

void ComposeDialog::toggleFormatPainter() {
    if (!m_bodyEdit || m_composeFormat != ComposeFormat::RichText) return;
    if (!m_painterBtn || !m_painterBtn->isChecked()) {
        m_formatPainterArmed = false;
        return;
    }
    m_paintedCharFormat = m_bodyEdit->textCursor().charFormat();
    m_formatPainterArmed = true;
}

void ComposeDialog::toggleHtmlLivePreview(bool visible) {
    if (m_htmlPreviewToggleBtn) {
        m_htmlPreviewToggleBtn->setText(visible ? tr("Hide Live Preview") : tr("Show Hardened Live Preview"));
    }
    if (!visible) {
        if (m_htmlPreviewView) m_htmlPreviewView->setVisible(false);
        return;
    }
    if (!m_htmlPreviewView && m_editorSplitter) {
        m_previewProfile = new QWebEngineProfile(this);
        m_previewProfile->setPersistentCookiesPolicy(QWebEngineProfile::NoPersistentCookies);
        m_previewProfile->setHttpCacheType(QWebEngineProfile::NoCache);
        m_previewProfile->setUrlRequestInterceptor(new ComposePreviewInterceptor(m_previewProfile));

        m_htmlPreviewView = new QWebEngineView(m_editorSplitter);
        auto *page = new QWebEnginePage(m_previewProfile, m_htmlPreviewView);
        QWebEngineSettings *ws = page->settings();
        ws->setAttribute(QWebEngineSettings::JavascriptEnabled, false);
        ws->setAttribute(QWebEngineSettings::PluginsEnabled, false);
        ws->setAttribute(QWebEngineSettings::LocalContentCanAccessRemoteUrls, false);
        ws->setAttribute(QWebEngineSettings::LocalContentCanAccessFileUrls, false);
        ws->setAttribute(QWebEngineSettings::JavascriptCanOpenWindows, false);
        ws->setAttribute(QWebEngineSettings::WebGLEnabled, false);
        m_htmlPreviewView->setPage(page);
        m_editorSplitter->addWidget(m_htmlPreviewView);
        m_editorSplitter->setSizes({420, 380});
    }
    if (m_htmlPreviewView) {
        m_htmlPreviewView->setVisible(true);
        refreshHtmlLivePreview();
    }
}

void ComposeDialog::refreshHtmlLivePreview() {
    if (!m_htmlPreviewView || !m_bodyEdit) return;
    QString docHtml;
    if (m_core && m_core->isOpen()) {
        QJsonObject params;
        params.insert(QStringLiteral("html"), m_bodyEdit->toPlainText());
        QString err;
        const QJsonValue res = m_core->call(QStringLiteral("preview_compose_html"), params, &err);
        if (err.isEmpty() && res.isObject()) {
            docHtml = res.toObject().value(QStringLiteral("document_html")).toString();
        }
    }
    if (docHtml.isEmpty()) {
        docHtml = QStringLiteral("<!DOCTYPE html><html><head><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none';\"></head><body><pre>%1</pre></body></html>")
                      .arg(m_bodyEdit->toPlainText().toHtmlEscaped());
    }
    m_htmlPreviewView->setContent(docHtml.toUtf8(), QStringLiteral("text/html;charset=utf-8"), QUrl(QStringLiteral("about:blank")));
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
    if (m_composeFormat == ComposeFormat::Html) {
        return m_bodyEdit->toPlainText();
    }
    QString html;
    html += QStringLiteral("<!DOCTYPE html><html><body style=\"font-family:-apple-system,BlinkMacSystemFont,'Helvetica Neue',Helvetica,Arial,sans-serif;font-size:13px;line-height:1.45;\">");
    QTextDocument *doc = m_bodyEdit->document();
    QTextList *openList = nullptr;
    QString openListTag;

    auto closeListIfNeeded = [&]() {
        if (openList) {
            html += QStringLiteral("</%1>").arg(openListTag);
            openList = nullptr;
            openListTag.clear();
        }
    };

    for (QTextBlock blk = doc->begin(); blk.isValid(); blk = blk.next()) {
        QTextList *blkList = blk.textList();
        if (blkList != openList) {
            closeListIfNeeded();
            if (blkList) {
                const auto style = blkList->format().style();
                const bool ordered = (style == QTextListFormat::ListDecimal ||
                                      style == QTextListFormat::ListLowerAlpha ||
                                      style == QTextListFormat::ListUpperAlpha ||
                                      style == QTextListFormat::ListLowerRoman ||
                                      style == QTextListFormat::ListUpperRoman);
                openListTag = ordered ? QStringLiteral("ol") : QStringLiteral("ul");
                html += QStringLiteral("<%1 style=\"margin:0 0 8px 0;padding-left:24px;\">").arg(openListTag);
                openList = blkList;
            }
        }

        const QTextBlockFormat bf = blk.blockFormat();
        QStringList blkStyles;
        if (bf.alignment().testFlag(Qt::AlignHCenter)) blkStyles << QStringLiteral("text-align:center");
        else if (bf.alignment().testFlag(Qt::AlignRight)) blkStyles << QStringLiteral("text-align:right");
        else if (bf.alignment().testFlag(Qt::AlignJustify)) blkStyles << QStringLiteral("text-align:justify");
        if (bf.leftMargin() > 1.0 && !blkList) {
            blkStyles << QStringLiteral("margin-left:%1px").arg(qRound(bf.leftMargin()));
        }
        if (bf.lineHeightType() == QTextBlockFormat::ProportionalHeight && bf.lineHeight() > 0.0) {
            blkStyles << QStringLiteral("line-height:%1").arg(QString::number(bf.lineHeight() / 100.0, 'f', 2));
        }

        QString tag = QStringLiteral("p");
        if (blkList) {
            tag = QStringLiteral("li");
        } else if (bf.headingLevel() == 1) {
            tag = QStringLiteral("h1");
        } else if (bf.headingLevel() == 2) {
            tag = QStringLiteral("h2");
        } else if (bf.headingLevel() == 3) {
            tag = QStringLiteral("h3");
        } else if (bf.leftMargin() >= 18.0 && bf.indent() == 0) {
            tag = QStringLiteral("blockquote");
            blkStyles << QStringLiteral("padding-left:10px") << QStringLiteral("border-left:2px solid #999");
        }
        if (!blkList) {
            blkStyles.prepend(QStringLiteral("margin:0 0 8px 0"));
        }

        html += blkStyles.isEmpty()
                    ? QStringLiteral("<%1>").arg(tag)
                    : QStringLiteral("<%1 style=\"%2\">").arg(tag, blkStyles.join(QLatin1Char(';')));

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

                    QStringList spanStyles;
                    if (!fmt.fontFamilies().toStringList().isEmpty()) {
                        QString fam = fmt.fontFamilies().toStringList().first().trimmed();
                        fam.remove(QLatin1Char(';'));
                        fam.remove(QLatin1Char('"'));
                        if (!fam.isEmpty()) spanStyles << QStringLiteral("font-family:'%1'").arg(fam.toHtmlEscaped());
                    }
                    if (fmt.fontPointSize() > 0.0) {
                        spanStyles << QStringLiteral("font-size:%1pt").arg(QString::number(fmt.fontPointSize(), 'f', 1));
                    }
                    if (fmt.hasProperty(QTextFormat::ForegroundBrush) && fmt.foreground().style() != Qt::NoBrush) {
                        spanStyles << QStringLiteral("color:%1").arg(fmt.foreground().color().name(QColor::HexRgb));
                    }
                    if (fmt.hasProperty(QTextFormat::BackgroundBrush) && fmt.background().style() != Qt::NoBrush) {
                        spanStyles << QStringLiteral("background-color:%1").arg(fmt.background().color().name(QColor::HexRgb));
                    }

                    QString run = escaped;
                    if (fmt.fontWeight() >= QFont::Bold) run = QStringLiteral("<strong>%1</strong>").arg(run);
                    if (fmt.fontItalic()) run = QStringLiteral("<em>%1</em>").arg(run);
                    if (fmt.fontUnderline()) run = QStringLiteral("<u>%1</u>").arg(run);
                    if (fmt.fontStrikeOut()) run = QStringLiteral("<s>%1</s>").arg(run);
                    if (fmt.verticalAlignment() == QTextCharFormat::AlignSuperScript) run = QStringLiteral("<sup>%1</sup>").arg(run);
                    else if (fmt.verticalAlignment() == QTextCharFormat::AlignSubScript) run = QStringLiteral("<sub>%1</sub>").arg(run);

                    if (!spanStyles.isEmpty()) {
                        run = QStringLiteral("<span style=\"%1\">%2</span>").arg(spanStyles.join(QLatin1Char(';')), run);
                    }
                    if (fmt.isAnchor() && !fmt.anchorHref().isEmpty()) {
                        const QUrl href(fmt.anchorHref());
                        const QString sc = href.scheme().toLower();
                        if (sc == QLatin1String("http") || sc == QLatin1String("https") || sc == QLatin1String("mailto")) {
                            run = QStringLiteral("<a href=\"%1\">%2</a>").arg(href.toString().toHtmlEscaped(), run);
                        }
                    }

                    html += run;
                    blockHasContent = true;
                }
            }
        }
        if (!blockHasContent) {
            html += QStringLiteral("<br/>");
        }
        html += QStringLiteral("</%1>").arg(tag);
    }
    closeListIfNeeded();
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

    const bool hasVoice = hasInlineVoiceTiles();
    const QString lipsCid = (hasVoice && m_lipsIconStagedId > 0)
                                ? QString::fromLatin1(kVoiceLipsCid)
                                : QString();
    if (m_composeFormat == ComposeFormat::Html) {
        const QString rawHtml = m_bodyEdit ? m_bodyEdit->toPlainText() : QString();
        draftObj.insert(QStringLiteral("body"), QTextDocumentFragment::fromHtml(rawHtml).toPlainText());
        draftObj.insert(QStringLiteral("html_body"), rawHtml);
    } else if (m_composeFormat == ComposeFormat::RichText || hasInlineRichContent()) {
        draftObj.insert(QStringLiteral("body"), buildPlainBody());
        draftObj.insert(QStringLiteral("html_body"), buildHtmlBody(lipsCid));
    } else {
        draftObj.insert(QStringLiteral("body"), buildPlainBody());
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
