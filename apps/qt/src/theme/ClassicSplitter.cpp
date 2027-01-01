#include "ClassicSplitter.h"

#include "Appearance.h"
#include "Palette.h"

#include <QPainter>

namespace posthutch {

ClassicSplitterHandle::ClassicSplitterHandle(Qt::Orientation orientation, QSplitter *parent)
    : QSplitterHandle(orientation, parent) {}

void ClassicSplitterHandle::paintEvent(QPaintEvent *) {
    QPainter p(this);
    const ThemeManager &tm = ThemeManager::instance();
    const ThemeChoice theme = tm.settings().theme;
    const bool dark = tm.isDark();
    const ColorTokens c = colorTokens(theme, dark);
    const QRect r = rect();

    if (theme == ThemeChoice::ClassicApp) {
        p.fillRect(r, c.chromeSolid);
        if (orientation() == Qt::Vertical) {
            // Horizontal split bar separating top/bottom panes
            p.setPen(c.bevelDeep);
            p.drawLine(r.left(), r.top(), r.right(), r.top());
            p.drawLine(r.left(), r.bottom(), r.right(), r.bottom());
            p.setPen(c.bevelHi);
            p.drawLine(r.left(), r.top() + 1, r.right(), r.top() + 1);
        } else {
            // Vertical split bar separating left/right panes
            p.setPen(c.bevelDeep);
            p.drawLine(r.left(), r.top(), r.left(), r.bottom());
            p.drawLine(r.right(), r.top(), r.right(), r.bottom());
            p.setPen(c.bevelHi);
            p.drawLine(r.left() + 1, r.top(), r.left() + 1, r.bottom());
        }

        // Centered circular dimple
        const QPointF center = QRectF(r).center();
        constexpr qreal radius = 2.5;
        p.setRenderHint(QPainter::Antialiasing, true);
        p.setPen(Qt::NoPen);
        p.setBrush(QColor(255, 255, 255, 102));
        p.drawEllipse(QPointF(center.x() + 0.6, center.y() + 0.6), radius, radius);
        p.setBrush(QColor(0, 0, 0, 76));
        p.drawEllipse(center, radius, radius);
        p.setBrush(QColor(0, 0, 0, 52));
        p.drawEllipse(QPointF(center.x() - 0.35, center.y() - 0.35), radius * 0.72, radius * 0.72);
    } else {
        // Modern Flat & Ultra Modern: crisp 1px hairline border
        p.fillRect(r, c.border);
    }
}

ClassicSplitter::ClassicSplitter(QWidget *parent)
    : QSplitter(parent) {
    setChildrenCollapsible(false);
    connect(&ThemeManager::instance(), &ThemeManager::appearanceChanged,
            this, &ClassicSplitter::applyThemeHandleWidth);
    applyThemeHandleWidth();
}

ClassicSplitter::ClassicSplitter(Qt::Orientation orientation, QWidget *parent)
    : QSplitter(orientation, parent) {
    setChildrenCollapsible(false);
    connect(&ThemeManager::instance(), &ThemeManager::appearanceChanged,
            this, &ClassicSplitter::applyThemeHandleWidth);
    applyThemeHandleWidth();
}

QSplitterHandle *ClassicSplitter::createHandle() {
    return new ClassicSplitterHandle(orientation(), this);
}

void ClassicSplitter::applyThemeHandleWidth() {
    const ThemeChoice theme = ThemeManager::instance().settings().theme;
    setHandleWidth(theme == ThemeChoice::ClassicApp ? 8 : 1);
    update();
}

} // namespace posthutch
