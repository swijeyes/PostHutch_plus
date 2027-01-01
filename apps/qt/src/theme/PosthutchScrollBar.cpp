#include "PosthutchScrollBar.h"

#include "Appearance.h"
#include "Palette.h"

#include <QEnterEvent>
#include <QMouseEvent>
#include <QPainter>
#include <QPainterPath>
#include <QPolygonF>

#include <algorithm>

namespace posthutch {

namespace {

constexpr int kRepeatInitialMs = 360;
constexpr int kRepeatIntervalMs = 55;
constexpr int kMinThumbLen = 22;

void drawArrowTriangle(QPainter &p, const QRectF &rect, int direction, const QColor &color) {
    // direction: 0 = up, 1 = down, 2 = left, 3 = right
    const QPointF c = rect.center();
    const qreal w = 3.2;
    const qreal h = 2.5;
    QPolygonF poly;
    switch (direction) {
    case 0: // up
        poly << QPointF(c.x(), c.y() - h)
             << QPointF(c.x() + w, c.y() + h)
             << QPointF(c.x() - w, c.y() + h);
        break;
    case 1: // down
        poly << QPointF(c.x(), c.y() + h)
             << QPointF(c.x() + w, c.y() - h)
             << QPointF(c.x() - w, c.y() - h);
        break;
    case 2: // left
        poly << QPointF(c.x() - h, c.y())
             << QPointF(c.x() + h, c.y() - w)
             << QPointF(c.x() + h, c.y() + w);
        break;
    case 3: // right
    default:
        poly << QPointF(c.x() + h, c.y())
             << QPointF(c.x() - h, c.y() - w)
             << QPointF(c.x() - h, c.y() + w);
        break;
    }

    p.save();
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setPen(Qt::NoPen);
    p.setBrush(color);
    p.drawPolygon(poly);
    p.restore();
}

void drawDimple(QPainter &p, const QRectF &rect) {
    const qreal r = 2.5;
    const QPointF c = rect.center();
    p.save();
    p.setRenderHint(QPainter::Antialiasing, true);
    p.setPen(Qt::NoPen);
    // Subtle bottom-right highlight
    p.setBrush(QColor(255, 255, 255, 102));
    p.drawEllipse(QPointF(c.x() + 0.6, c.y() + 0.6), r, r);
    // Dark recessed center
    p.setBrush(QColor(0, 0, 0, 82));
    p.drawEllipse(c, r, r);
    // Top-left inner shadow crescent
    p.setBrush(QColor(0, 0, 0, 56));
    p.drawEllipse(QPointF(c.x() - 0.35, c.y() - 0.35), r * 0.72, r * 0.72);
    p.restore();
}

void drawBevelRect(QPainter &p, const QRect &r, const QColor &hi, const QColor &lo) {
    p.setPen(hi);
    p.drawLine(r.left(), r.top(), r.right(), r.top());
    p.drawLine(r.left(), r.top(), r.left(), r.bottom());
    p.setPen(lo);
    p.drawLine(r.right(), r.top(), r.right(), r.bottom());
    p.drawLine(r.left(), r.bottom(), r.right(), r.bottom());
}

QColor adjustForState(const QColor &c, bool dark, bool hovered, bool pressed) {
    if (pressed) {
        return dark ? c.lighter(122) : c.darker(114);
    }
    if (hovered) {
        return dark ? c.lighter(112) : c.darker(106);
    }
    return c;
}

qreal scrollWeightOpacity(ScrollWeight weight) {
    switch (weight) {
    case ScrollWeight::Lightest: return 0.68;
    case ScrollWeight::Light:    return 0.80;
    case ScrollWeight::Medium:   return 0.91;
    case ScrollWeight::Solid:    return 1.00;
    }
    return 0.80;
}

QColor flatWeightButtonFill(ScrollWeight weight, bool dark, bool paneActive, const ColorTokens &c) {
    if (!paneActive) {
        return c.sbInactiveBtn;
    }
    const int lvl = static_cast<int>(weight);
    if (dark) {
        switch (lvl) {
        case 1: return QColor(58, 62, 70);
        case 2: return QColor(78, 84, 96);
        case 3: return QColor(108, 118, 134);
        case 4: default: return QColor(148, 160, 178);
        }
    }
    switch (lvl) {
    case 1: return QColor(238, 241, 245);
    case 2: return QColor(218, 224, 232);
    case 3: return QColor(186, 196, 210);
    case 4: default: return QColor(124, 136, 154);
    }
}

QColor flatWeightGlyphColor(ScrollWeight weight, bool dark, bool paneActive, const ColorTokens &c) {
    if (!paneActive) {
        return c.sbInactiveGlyph;
    }
    const int lvl = static_cast<int>(weight);
    if (dark) {
        switch (lvl) {
        case 1: return QColor(175, 182, 194);
        case 2: return QColor(208, 214, 224);
        case 3: return QColor(235, 240, 248);
        case 4: default: return QColor(22, 26, 32);
        }
    }
    switch (lvl) {
    case 1: return QColor(110, 118, 130);
    case 2: return QColor(74, 82, 96);
    case 3: return QColor(42, 48, 58);
    case 4: default: return QColor(255, 255, 255);
    }
}

QLinearGradient makeCrossAxisGradient(const QRectF &rect, bool vert) {
    if (vert) {
        return QLinearGradient(rect.left(), rect.center().y(), rect.right(), rect.center().y());
    }
    return QLinearGradient(rect.center().x(), rect.top(), rect.center().x(), rect.bottom());
}

QLinearGradient makeAquaThumbGradient(const QRectF &rect, bool vert, bool active, bool dark,
                                      bool hovered, bool pressed, qreal weightAlpha) {
    QLinearGradient g = makeCrossAxisGradient(rect, vert);
    auto stopColor = [&](const QColor &base) {
        QColor c = adjustForState(base, dark, hovered, pressed);
        c.setAlphaF(c.alphaF() * weightAlpha);
        return c;
    };
    if (active) {
        if (dark) {
            g.setColorAt(0.00, stopColor(QColor(0x7c, 0xbc, 0xff)));
            g.setColorAt(0.30, stopColor(QColor(0x3a, 0x8e, 0xe6)));
            g.setColorAt(0.62, stopColor(QColor(0x1e, 0x62, 0xb8)));
            g.setColorAt(1.00, stopColor(QColor(0x48, 0x96, 0xe8)));
        } else {
            g.setColorAt(0.00, stopColor(QColor(0xb8, 0xdc, 0xff)));
            g.setColorAt(0.28, stopColor(QColor(0x66, 0xb2, 0xff)));
            g.setColorAt(0.55, stopColor(QColor(0x2d, 0x84, 0xe8)));
            g.setColorAt(0.85, stopColor(QColor(0x1a, 0x64, 0xc4)));
            g.setColorAt(1.00, stopColor(QColor(0x58, 0xa6, 0xf8)));
        }
    } else {
        if (dark) {
            g.setColorAt(0.00, stopColor(QColor(0x6e, 0x74, 0x80)));
            g.setColorAt(0.50, stopColor(QColor(0x4e, 0x54, 0x5e)));
            g.setColorAt(1.00, stopColor(QColor(0x5c, 0x62, 0x6d)));
        } else {
            g.setColorAt(0.00, stopColor(QColor(0xf2, 0xf4, 0xf7)));
            g.setColorAt(0.45, stopColor(QColor(0xd8, 0xdd, 0xe5)));
            g.setColorAt(0.82, stopColor(QColor(0xbe, 0xc5, 0xd0)));
            g.setColorAt(1.00, stopColor(QColor(0xdd, 0xe2, 0xea)));
        }
    }
    return g;
}

QLinearGradient makeGraphiteThumbGradient(const QRectF &rect, bool vert, bool active, bool dark,
                                          bool hovered, bool pressed, qreal weightAlpha) {
    QLinearGradient g = makeCrossAxisGradient(rect, vert);
    auto stopColor = [&](const QColor &base) {
        QColor c = adjustForState(base, dark, hovered, pressed);
        c.setAlphaF(c.alphaF() * weightAlpha);
        return c;
    };
    if (active) {
        if (dark) {
            g.setColorAt(0.00, stopColor(QColor(0x70, 0x7a, 0x8a)));
            g.setColorAt(0.55, stopColor(QColor(0x4e, 0x57, 0x66)));
            g.setColorAt(1.00, stopColor(QColor(0x3c, 0x44, 0x52)));
        } else {
            g.setColorAt(0.00, stopColor(QColor(0x96, 0xa2, 0xb4)));
            g.setColorAt(0.42, stopColor(QColor(0x68, 0x74, 0x86)));
            g.setColorAt(0.78, stopColor(QColor(0x52, 0x5e, 0x70)));
            g.setColorAt(1.00, stopColor(QColor(0x7b, 0x87, 0x99)));
        }
    } else {
        if (dark) {
            g.setColorAt(0.00, stopColor(QColor(0x5c, 0x60, 0x68)));
            g.setColorAt(0.55, stopColor(QColor(0x45, 0x49, 0x50)));
            g.setColorAt(1.00, stopColor(QColor(0x3b, 0x3e, 0x45)));
        } else {
            g.setColorAt(0.00, stopColor(QColor(0xd2, 0xd6, 0xdc)));
            g.setColorAt(0.55, stopColor(QColor(0xbc, 0xc2, 0xca)));
            g.setColorAt(1.00, stopColor(QColor(0xc8, 0xcd, 0xd4)));
        }
    }
    return g;
}

QLinearGradient makeArrowGradient(const QRectF &rect, bool vert, ScrollBarStyle style,
                                  bool dark, bool hovered, bool pressed) {
    QLinearGradient g = makeCrossAxisGradient(rect, vert);
    auto stopColor = [&](const QColor &base) {
        return adjustForState(base, dark, hovered, pressed);
    };
    if (style == ScrollBarStyle::Aqua) {
        if (dark) {
            g.setColorAt(0.0, stopColor(QColor(0x4f, 0x88, 0xc8)));
            g.setColorAt(0.55, stopColor(QColor(0x2c, 0x5d, 0x99)));
            g.setColorAt(1.0, stopColor(QColor(0x3b, 0x71, 0xb0)));
        } else {
            g.setColorAt(0.0, stopColor(QColor(0xe6, 0xf2, 0xff)));
            g.setColorAt(0.45, stopColor(QColor(0xb6, 0xd6, 0xfa)));
            g.setColorAt(1.0, stopColor(QColor(0xd4, 0xe7, 0xfd)));
        }
    } else {
        // Graphite
        if (dark) {
            g.setColorAt(0.0, stopColor(QColor(0x66, 0x70, 0x80)));
            g.setColorAt(0.55, stopColor(QColor(0x49, 0x52, 0x60)));
            g.setColorAt(1.0, stopColor(QColor(0x56, 0x60, 0x70)));
        } else {
            g.setColorAt(0.0, stopColor(QColor(0xe6, 0xe9, 0xee)));
            g.setColorAt(0.50, stopColor(QColor(0xc5, 0xcc, 0xd6)));
            g.setColorAt(1.0, stopColor(QColor(0xd7, 0xdd, 0xe5)));
        }
    }
    return g;
}

} // namespace

PosthutchScrollBar::PosthutchScrollBar(QWidget *parent)
    : QScrollBar(Qt::Vertical, parent) {
    init();
}

PosthutchScrollBar::PosthutchScrollBar(Qt::Orientation orientation, QWidget *parent)
    : QScrollBar(orientation, parent) {
    init();
}

void PosthutchScrollBar::init() {
    setMouseTracking(true);
    setAttribute(Qt::WA_OpaquePaintEvent, false);

    m_repeatTimer.setSingleShot(false);
    connect(&m_repeatTimer, &QTimer::timeout, this, [this]() {
        if (m_pressedPart == HitPart::None || m_pressedPart == HitPart::Thumb) {
            m_repeatTimer.stop();
            return;
        }
        if (m_repeatInitialDelay) {
            m_repeatInitialDelay = false;
            m_repeatTimer.setInterval(kRepeatIntervalMs);
        }
        triggerPartAction(m_pressedPart);
    });

    connect(&ThemeManager::instance(), &ThemeManager::appearanceChanged,
            this, &PosthutchScrollBar::updateGeometryForTheme);

    updateGeometryForTheme();
}

void PosthutchScrollBar::setPaneActive(bool active) {
    if (m_paneActive == active) {
        return;
    }
    m_paneActive = active;
    update();
}

int PosthutchScrollBar::thickness() const {
    const ThemeChoice theme = ThemeManager::instance().settings().theme;
    switch (theme) {
    case ThemeChoice::ClassicApp: return 16;
    case ThemeChoice::ModernFlat: return 15;
    case ThemeChoice::UltraModern: return 14;
    }
    return 15;
}

void PosthutchScrollBar::updateGeometryForTheme() {
    const int t = thickness();
    if (orientation() == Qt::Vertical) {
        setMinimumWidth(t);
        setMaximumWidth(t);
        setMinimumHeight(48);
        setMaximumHeight(QWIDGETSIZE_MAX);
    } else {
        setMinimumHeight(t);
        setMaximumHeight(t);
        setMinimumWidth(48);
        setMaximumWidth(QWIDGETSIZE_MAX);
    }
    updateGeometry();
    update();
}

QSize PosthutchScrollBar::sizeHint() const {
    const int t = thickness();
    return orientation() == Qt::Vertical ? QSize(t, 120) : QSize(120, t);
}

QSize PosthutchScrollBar::minimumSizeHint() const {
    const int t = thickness();
    return orientation() == Qt::Vertical ? QSize(t, 48) : QSize(48, t);
}

PosthutchScrollBar::Layout PosthutchScrollBar::computeLayout() const {
    Layout l;
    const QRect r = rect();
    const bool vert = orientation() == Qt::Vertical;
    const ThemeChoice theme = ThemeManager::instance().settings().theme;
    const bool splitArrows = ThemeManager::instance().settings().scrollArrows == ScrollArrowPlacement::Split;
    const bool isClassic = theme == ThemeChoice::ClassicApp;
    const bool isUltra = theme == ThemeChoice::UltraModern;

    const int btnLen = isUltra ? 14 : 15;
    if (vert) {
        const int x = isClassic ? r.left() + 1 : (isUltra ? r.left() + 1 : r.left() + 1);
        const int w = isClassic ? r.width() - 1 : (isUltra ? r.width() - 2 : r.width() - 1);
        const int gap = isUltra ? 1 : 0;
        const int padBottom = isUltra ? 2 : 0;
        const int padTop = isUltra ? 2 : 0;
        const int padX = isClassic ? 1 : (isUltra ? 3 : 2);
        const int padY = isClassic ? 1 : (isUltra ? 3 : 2);

        const int downTop = r.bottom() - padBottom - btnLen + 1;
        l.downBtnRect = QRect(x, downTop, w, btnLen);

        int trackTop = r.top() + padY;
        int trackBottom = r.bottom() - padY;
        if (splitArrows) {
            l.upBtnRect = QRect(x, r.top() + padTop, w, btnLen);
            trackTop = l.upBtnRect.bottom() + (isUltra ? 2 : 1) + padY;
            trackBottom = l.downBtnRect.top() - (isUltra ? 2 : 1) - padY;
        } else {
            const int upTop = downTop - gap - btnLen;
            l.upBtnRect = QRect(x, upTop, w, btnLen);
            trackBottom = upTop - (isUltra ? 2 : 1) - padY;
        }
        l.trackRect = QRect(x + padX, trackTop,
                            std::max(0, w - 2 * padX),
                            std::max(0, trackBottom - trackTop + 1));
    } else {
        const int y = r.top() + 1;
        const int h = isUltra ? r.height() - 2 : r.height() - 1;
        const int gap = isUltra ? 1 : 0;
        const int padRight = isUltra ? 2 : 0;
        const int padLeft = isUltra ? 2 : 0;
        const int padX = isClassic ? 1 : (isUltra ? 3 : 2);
        const int padY = isClassic ? 1 : (isUltra ? 3 : 2);

        const int rightLeft = r.right() - padRight - btnLen + 1;
        l.downBtnRect = QRect(rightLeft, y, btnLen, h);

        int trackLeft = r.left() + padX;
        int trackRight = r.right() - padX;
        if (splitArrows) {
            l.upBtnRect = QRect(r.left() + padLeft, y, btnLen, h);
            trackLeft = l.upBtnRect.right() + (isUltra ? 2 : 1) + padX;
            trackRight = l.downBtnRect.left() - (isUltra ? 2 : 1) - padX;
        } else {
            const int leftLeft = rightLeft - gap - btnLen;
            l.upBtnRect = QRect(leftLeft, y, btnLen, h);
            trackRight = leftLeft - (isUltra ? 2 : 1) - padX;
        }
        l.trackRect = QRect(trackLeft, y + padY,
                            std::max(0, trackRight - trackLeft + 1),
                            std::max(0, h - 2 * padY));
    }

    const int range = maximum() - minimum();
    const int trackLen = vert ? l.trackRect.height() : l.trackRect.width();
    if (range > 0 && trackLen > 0) {
        l.hasThumb = true;
        const double total = static_cast<double>(range) + std::max(1, pageStep());
        const double ratio = std::clamp(static_cast<double>(std::max(1, pageStep())) / total, 0.0, 1.0);
        int thumbLen = std::max(kMinThumbLen, qRound(trackLen * ratio));
        thumbLen = std::min(thumbLen, trackLen);

        const int movable = trackLen - thumbLen;
        const double posRatio = static_cast<double>(value() - minimum()) / static_cast<double>(range);
        const int offset = std::clamp(qRound(movable * posRatio), 0, movable);

        if (vert) {
            l.thumbRect = QRect(l.trackRect.left(), l.trackRect.top() + offset,
                                l.trackRect.width(), thumbLen);
        } else {
            l.thumbRect = QRect(l.trackRect.left() + offset, l.trackRect.top(),
                                thumbLen, l.trackRect.height());
        }
    }

    return l;
}

PosthutchScrollBar::HitPart PosthutchScrollBar::hitTest(const QPoint &pos, const Layout &layout) const {
    if (layout.upBtnRect.contains(pos)) return HitPart::UpButton;
    if (layout.downBtnRect.contains(pos)) return HitPart::DownButton;
    if (layout.hasThumb) {
        if (layout.thumbRect.contains(pos)) return HitPart::Thumb;
        if (orientation() == Qt::Vertical) {
            if (pos.y() < layout.thumbRect.top()) return HitPart::TrackBefore;
            if (pos.y() > layout.thumbRect.bottom()) return HitPart::TrackAfter;
        } else {
            if (pos.x() < layout.thumbRect.left()) return HitPart::TrackBefore;
            if (pos.x() > layout.thumbRect.right()) return HitPart::TrackAfter;
        }
    }
    return HitPart::None;
}

void PosthutchScrollBar::triggerPartAction(HitPart part) {
    switch (part) {
    case HitPart::UpButton:
        triggerAction(SliderSingleStepSub);
        break;
    case HitPart::DownButton:
        triggerAction(SliderSingleStepAdd);
        break;
    case HitPart::TrackBefore:
        triggerAction(SliderPageStepSub);
        break;
    case HitPart::TrackAfter:
        triggerAction(SliderPageStepAdd);
        break;
    case HitPart::Thumb:
    case HitPart::None:
        break;
    }
}

void PosthutchScrollBar::paintEvent(QPaintEvent *) {
    QPainter p(this);
    const ThemeManager &tm = ThemeManager::instance();
    const AppearanceSettings &s = tm.settings();
    const ThemeChoice theme = s.theme;
    const ScrollBarStyle sbStyle = s.scrollStyle;
    const ScrollArrowPlacement arrowPlacement = s.scrollArrows;
    const ScrollWeight weight = s.scrollWeight;
    const qreal weightAlpha = scrollWeightOpacity(weight);
    const bool dark = tm.isDark();
    const ColorTokens c = colorTokens(theme, dark);
    const bool isClassic = theme == ThemeChoice::ClassicApp;
    const bool isUltra = theme == ThemeChoice::UltraModern;
    const bool vert = orientation() == Qt::Vertical;

    const Layout layout = computeLayout();
    const QRect r = rect();

    // 1. Track background & crisp 1px border
    p.fillRect(r, isClassic ? c.nxTrack : c.sbTrack);
    if (vert) {
        p.setPen(isClassic ? c.bevelDeep : c.sbTrackBorder);
        p.drawLine(r.left(), r.top(), r.left(), r.bottom());
        if (isClassic) {
            p.setPen(c.nxTrackInner);
            p.drawLine(r.left() + 1, r.top(), r.left() + 1, r.bottom());
        }
    } else {
        p.setPen(isClassic ? c.bevelDeep : c.sbTrackBorder);
        p.drawLine(r.left(), r.top(), r.right(), r.top());
        if (isClassic) {
            p.setPen(c.nxTrackInner);
            p.drawLine(r.left(), r.top() + 1, r.right(), r.top() + 1);
        }
    }

    QColor thumbFill = m_paneActive ? c.sbActiveThumb : c.sbInactiveThumb;
    QColor thumbBorder = m_paneActive ? c.sbActiveThumbBorder : c.sbInactiveThumbBorder;
    if (sbStyle == ScrollBarStyle::Aqua && m_paneActive) {
        thumbBorder = dark ? QColor(0x16, 0x4b, 0x8e) : QColor(0x18, 0x5c, 0xb8);
    } else if (sbStyle == ScrollBarStyle::Graphite && m_paneActive) {
        thumbBorder = dark ? QColor(0x2c, 0x33, 0x3e) : QColor(0x41, 0x4b, 0x5a);
    }
    const QColor flatBtnFill = flatWeightButtonFill(weight, dark, m_paneActive, c);
    const QColor flatGlyphColor = flatWeightGlyphColor(weight, dark, m_paneActive, c);
    const bool canScroll = maximum() > minimum();

    // 2. Thumb
    if (layout.hasThumb) {
        const bool thumbHovered = (m_hoverPart == HitPart::Thumb && m_hovered);
        const bool thumbPressed = (m_pressedPart == HitPart::Thumb);
        const QRectF thumbF(layout.thumbRect);

        auto buildThumbBrush = [&]() -> QBrush {
            if (sbStyle == ScrollBarStyle::Aqua) {
                return QBrush(makeAquaThumbGradient(thumbF, vert, m_paneActive, dark,
                                                    thumbHovered, thumbPressed, weightAlpha));
            }
            if (sbStyle == ScrollBarStyle::Graphite) {
                return QBrush(makeGraphiteThumbGradient(thumbF, vert, m_paneActive, dark,
                                                        thumbHovered, thumbPressed, weightAlpha));
            }
            QColor fill = adjustForState(thumbFill, dark, thumbHovered, thumbPressed);
            fill.setAlphaF(fill.alphaF() * weightAlpha);
            return QBrush(fill);
        };

        const QBrush thumbBrush = buildThumbBrush();

        if (isClassic) {
            p.fillRect(layout.thumbRect, thumbBrush);
            const QColor hi = m_paneActive ? QColor(255, 255, 255, 115) : c.bevelHi;
            const QColor lo = m_paneActive ? thumbBorder : c.bevelLo;
            drawBevelRect(p, layout.thumbRect.adjusted(0, 0, -1, -1), hi, lo);
            drawDimple(p, layout.thumbRect);
        } else if (isUltra) {
            p.save();
            p.setRenderHint(QPainter::Antialiasing, true);
            p.setPen(Qt::NoPen);
            p.setBrush(thumbBrush);
            const qreal rad = std::min(thumbF.width(), thumbF.height()) * 0.5;
            p.drawRoundedRect(thumbF, rad, rad);
            p.restore();
        } else {
            // Modern Flat
            p.save();
            p.setRenderHint(QPainter::Antialiasing, true);
            QColor bCol = thumbBorder;
            bCol.setAlphaF(bCol.alphaF() * std::min(1.0, weightAlpha + 0.12));
            p.setPen(QPen(bCol, 1.0));
            p.setBrush(thumbBrush);
            const qreal rad = std::min(thumbF.width(), thumbF.height()) * 0.5;
            p.drawRoundedRect(thumbF.adjusted(0.5, 0.5, -0.5, -0.5), rad, rad);
            p.restore();
        }
    }

    // 3. Arrow button separators (Modern Flat)
    if (!isClassic && !isUltra) {
        p.setPen(c.sbTrackBorder);
        if (arrowPlacement == ScrollArrowPlacement::Split) {
            if (vert) {
                p.drawLine(r.left() + 1, layout.upBtnRect.bottom() + 1, r.right(), layout.upBtnRect.bottom() + 1);
                p.drawLine(r.left() + 1, layout.downBtnRect.top() - 1, r.right(), layout.downBtnRect.top() - 1);
            } else {
                p.drawLine(layout.upBtnRect.right() + 1, r.top() + 1, layout.upBtnRect.right() + 1, r.bottom());
                p.drawLine(layout.downBtnRect.left() - 1, r.top() + 1, layout.downBtnRect.left() - 1, r.bottom());
            }
        } else {
            if (vert) {
                p.drawLine(r.left() + 1, layout.upBtnRect.top() - 1, r.right(), layout.upBtnRect.top() - 1);
            } else {
                p.drawLine(layout.upBtnRect.left() - 1, r.top() + 1, layout.upBtnRect.left() - 1, r.bottom());
            }
        }
    }

    // 4. Up/Left and Down/Right Arrow Buttons
    auto paintArrowBtn = [&](const QRect &br, HitPart part, int direction) {
        const bool btnHovered = canScroll && (m_hoverPart == part && m_hovered);
        const bool btnPressed = canScroll && (m_pressedPart == part);
        const bool useGradient = m_paneActive && canScroll && sbStyle != ScrollBarStyle::Flat;

        QBrush btnBrush;
        if (useGradient) {
            btnBrush = QBrush(makeArrowGradient(QRectF(br), vert, sbStyle, dark, btnHovered, btnPressed));
        } else {
            QColor fill = (sbStyle == ScrollBarStyle::Flat) ? flatBtnFill : (m_paneActive ? c.sbActiveBtn : c.sbInactiveBtn);
            if (!canScroll) {
                fill = isClassic ? c.sbInactiveBtn : fill;
            } else {
                fill = adjustForState(fill, dark, btnHovered, btnPressed);
            }
            btnBrush = QBrush(fill);
        }

        QColor gCol;
        if (!canScroll) {
            gCol = c.sbInactiveGlyph;
            gCol.setAlphaF(0.45);
        } else if (sbStyle == ScrollBarStyle::Flat) {
            gCol = flatGlyphColor;
        } else if (m_paneActive) {
            gCol = (sbStyle == ScrollBarStyle::Aqua)
                 ? (dark ? QColor(235, 244, 255) : QColor(26, 54, 92))
                 : (dark ? QColor(225, 232, 242) : QColor(42, 48, 58));
        } else {
            gCol = c.sbInactiveGlyph;
        }

        if (isClassic) {
            p.fillRect(br, btnBrush);
            const QColor hi = btnPressed
                            ? (m_paneActive ? thumbBorder : c.bevelLo)
                            : (m_paneActive ? QColor(255, 255, 255, 128) : c.bevelHi);
            const QColor lo = btnPressed
                            ? (m_paneActive ? QColor(255, 255, 255, 128) : c.bevelHi)
                            : (m_paneActive ? thumbBorder : c.bevelLo);
            drawBevelRect(p, br.adjusted(0, 0, -1, -1), hi, lo);
        } else if (isUltra) {
            p.save();
            p.setRenderHint(QPainter::Antialiasing, true);
            p.setPen(Qt::NoPen);
            p.setBrush(btnBrush);
            p.drawRoundedRect(QRectF(br), 3.0, 3.0);
            p.restore();
        } else {
            p.fillRect(br, btnBrush);
            if (arrowPlacement == ScrollArrowPlacement::Together && part == HitPart::DownButton) {
                p.setPen(QColor(0, 0, 0, dark ? 90 : 32));
                if (vert) {
                    p.drawLine(br.left(), br.top(), br.right(), br.top());
                } else {
                    p.drawLine(br.left(), br.top(), br.left(), br.bottom());
                }
            }
        }

        drawArrowTriangle(p, QRectF(br), direction, gCol);
    };

    paintArrowBtn(layout.upBtnRect, HitPart::UpButton, vert ? 0 : 2);
    paintArrowBtn(layout.downBtnRect, HitPart::DownButton, vert ? 1 : 3);
}

void PosthutchScrollBar::mousePressEvent(QMouseEvent *event) {
    if (event->button() != Qt::LeftButton) {
        QScrollBar::mousePressEvent(event);
        return;
    }

    const Layout layout = computeLayout();
    const HitPart part = hitTest(event->pos(), layout);
    m_pressedPart = part;

    if (part == HitPart::Thumb) {
        setSliderDown(true);
        m_dragStartPos = orientation() == Qt::Vertical ? event->pos().y() : event->pos().x();
        m_dragStartValue = value();
        update();
        return;
    }

    if (part != HitPart::None) {
        triggerPartAction(part);
        m_repeatInitialDelay = true;
        m_repeatTimer.start(kRepeatInitialMs);
        update();
        return;
    }

    event->accept();
}

void PosthutchScrollBar::mouseMoveEvent(QMouseEvent *event) {
    const Layout layout = computeLayout();

    if (m_pressedPart == HitPart::Thumb && layout.hasThumb) {
        const bool vert = orientation() == Qt::Vertical;
        const int curPos = vert ? event->pos().y() : event->pos().x();
        const int delta = curPos - m_dragStartPos;
        const int trackLen = vert ? layout.trackRect.height() : layout.trackRect.width();
        const int thumbLen = vert ? layout.thumbRect.height() : layout.thumbRect.width();
        const int movable = trackLen - thumbLen;
        const int range = maximum() - minimum();

        if (movable > 0 && range > 0) {
            const int newVal = m_dragStartValue + qRound(static_cast<double>(delta) * range / movable);
            setValue(std::clamp(newVal, minimum(), maximum()));
        }
        update();
        return;
    }

    const HitPart nextHover = hitTest(event->pos(), layout);
    if (nextHover != m_hoverPart) {
        m_hoverPart = nextHover;
        update();
    }
}

void PosthutchScrollBar::mouseReleaseEvent(QMouseEvent *event) {
    if (event->button() == Qt::LeftButton) {
        m_repeatTimer.stop();
        if (m_pressedPart == HitPart::Thumb) {
            setSliderDown(false);
        }
        m_pressedPart = HitPart::None;
        update();
    }
    event->accept();
}

void PosthutchScrollBar::enterEvent(QEnterEvent *event) {
    m_hovered = true;
    update();
    QScrollBar::enterEvent(event);
}

void PosthutchScrollBar::leaveEvent(QEvent *event) {
    m_hovered = false;
    m_hoverPart = HitPart::None;
    update();
    QScrollBar::leaveEvent(event);
}

} // namespace posthutch
