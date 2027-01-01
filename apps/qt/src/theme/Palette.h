#pragma once

#include "Appearance.h"

#include <QColor>
#include <QPalette>
#include <QString>

namespace posthutch {

struct ColorTokens {
    // Chrome & bevels
    QColor chromeTop;
    QColor chromeMid;
    QColor chromeBot;
    QColor chromeSolid;
    QColor bevelHi;
    QColor bevelLo;
    QColor bevelDeep;
    QColor face;
    QColor facePressed;

    // Surfaces
    QColor sidebarBg;
    QColor sidebarHdr;
    QColor contentBg;
    QColor contentAlt;
    QColor headerWell;
    QColor colTop;
    QColor colBot;
    QColor colSortTop;
    QColor colSortBot;
    QColor border;
    QColor hairline;

    // Text
    QColor text;
    QColor dim;
    QColor muted;

    // Active vs inactive selection
    QColor activeSelTop;
    QColor activeSel;
    QColor activeSelFg;
    QColor inactiveSel;
    QColor inactiveSelFg;

    // Accents & badges
    QColor accent;
    QColor accentSoft;
    QColor danger;
    QColor dangerBg;
    QColor dangerBorder;
    QColor pillBg;
    QColor pillFg;
    QColor glass;
    QColor chipBg;
    QColor chipBorder;
    QColor avatarBg;
    QColor avatarFg;

    // Scrollbars
    QColor sbTrack;
    QColor sbTrackBorder;
    QColor sbActiveThumb;
    QColor sbActiveThumbBorder;
    QColor sbActiveBtn;
    QColor sbActiveGlyph;
    QColor sbInactiveThumb;
    QColor sbInactiveThumbBorder;
    QColor sbInactiveBtn;
    QColor sbInactiveGlyph;

    // Classic App track overrides
    QColor nxTrack;
    QColor nxTrackInner;
};

ColorTokens colorTokens(ThemeChoice theme, bool dark);
QPalette buildQPalette(const AppearanceSettings &settings, bool dark);
QString buildAppStyleSheet(const AppearanceSettings &settings, bool dark);

} // namespace posthutch
