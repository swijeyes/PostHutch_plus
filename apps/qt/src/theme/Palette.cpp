#include "Palette.h"

namespace posthutch {

namespace {

ColorTokens sharedLightTokens() {
    ColorTokens c;
    c.chromeTop = QColor(QStringLiteral("#eceef2"));
    c.chromeMid = QColor(QStringLiteral("#dfe2e8"));
    c.chromeBot = QColor(QStringLiteral("#cfd3dc"));
    c.chromeSolid = QColor(QStringLiteral("#d8dce3"));
    c.bevelHi = QColor(QStringLiteral("#f5f7fa"));
    c.bevelLo = QColor(QStringLiteral("#6c727e"));
    c.bevelDeep = QColor(QStringLiteral("#414650"));
    c.face = QColor(QStringLiteral("#e2e5eb"));
    c.facePressed = QColor(QStringLiteral("#c4c9d3"));

    c.sidebarBg = QColor(QStringLiteral("#dde3ee"));
    c.sidebarHdr = QColor(QStringLiteral("#576071"));
    c.contentBg = QColor(QStringLiteral("#ffffff"));
    c.contentAlt = QColor(QStringLiteral("#f4f7fb"));
    c.headerWell = QColor(QStringLiteral("#f1f3f7"));
    c.colTop = QColor(QStringLiteral("#f7f8fa"));
    c.colBot = QColor(QStringLiteral("#e3e6ec"));
    c.colSortTop = QColor(QStringLiteral("#dce9fa"));
    c.colSortBot = QColor(QStringLiteral("#b9d3f5"));
    c.border = QColor(QStringLiteral("#bcc2ce"));
    c.hairline = QColor(QStringLiteral("#e2e5ec"));

    c.text = QColor(QStringLiteral("#181a1f"));
    c.dim = QColor(QStringLiteral("#5a606e"));
    c.muted = QColor(QStringLiteral("#7e8594"));

    c.activeSelTop = QColor(QStringLiteral("#4683db"));
    c.activeSel = QColor(QStringLiteral("#2866c4"));
    c.activeSelFg = QColor(QStringLiteral("#ffffff"));
    c.inactiveSel = QColor(QStringLiteral("#bfc5d0"));
    c.inactiveSelFg = QColor(QStringLiteral("#1d2129"));

    c.accent = QColor(QStringLiteral("#1d66d4"));
    c.accentSoft = QColor(29, 102, 212, 30);
    c.danger = QColor(QStringLiteral("#c92a2a"));
    c.dangerBg = QColor(QStringLiteral("#fef3f2"));
    c.dangerBorder = QColor(QStringLiteral("#fecdca"));
    c.pillBg = QColor(QStringLiteral("#6b7b95"));
    c.pillFg = QColor(QStringLiteral("#ffffff"));
    c.glass = QColor(255, 255, 255, 200);
    c.chipBg = QColor(QStringLiteral("#ffffff"));
    c.chipBorder = QColor(QStringLiteral("#bcc2ce"));
    c.avatarBg = QColor(QStringLiteral("#dbeafe"));
    c.avatarFg = QColor(QStringLiteral("#1d4ed8"));

    c.sbTrack = QColor(QStringLiteral("#e4e7ed"));
    c.sbTrackBorder = QColor(QStringLiteral("#c2c7d1"));
    c.sbActiveThumb = QColor(QStringLiteral("#5893e3"));
    c.sbActiveThumbBorder = QColor(QStringLiteral("#2c62b3"));
    c.sbActiveBtn = QColor(QStringLiteral("#cfe1fa"));
    c.sbActiveGlyph = QColor(QStringLiteral("#1f4f96"));
    c.sbInactiveThumb = QColor(QStringLiteral("#b4bac5"));
    c.sbInactiveThumbBorder = QColor(QStringLiteral("#8d94a1"));
    c.sbInactiveBtn = QColor(QStringLiteral("#d9dde5"));
    c.sbInactiveGlyph = QColor(QStringLiteral("#5c6270"));

    c.nxTrack = QColor(QStringLiteral("#aeb3bd"));
    c.nxTrackInner = QColor(QStringLiteral("#757b87"));
    return c;
}

ColorTokens sharedDarkTokens() {
    ColorTokens c;
    c.chromeTop = QColor(QStringLiteral("#373940"));
    c.chromeMid = QColor(QStringLiteral("#2e3037"));
    c.chromeBot = QColor(QStringLiteral("#25272d"));
    c.chromeSolid = QColor(QStringLiteral("#2d2f36"));
    c.bevelHi = QColor(QStringLiteral("#4d515c"));
    c.bevelLo = QColor(QStringLiteral("#121317"));
    c.bevelDeep = QColor(QStringLiteral("#090a0d"));
    c.face = QColor(QStringLiteral("#363941"));
    c.facePressed = QColor(QStringLiteral("#23252b"));

    c.sidebarBg = QColor(QStringLiteral("#22252d"));
    c.sidebarHdr = QColor(QStringLiteral("#8e96a8"));
    c.contentBg = QColor(QStringLiteral("#1b1d22"));
    c.contentAlt = QColor(QStringLiteral("#21242b"));
    c.headerWell = QColor(QStringLiteral("#24272f"));
    c.colTop = QColor(QStringLiteral("#31343c"));
    c.colBot = QColor(QStringLiteral("#262930"));
    c.colSortTop = QColor(QStringLiteral("#324a6e"));
    c.colSortBot = QColor(QStringLiteral("#263b5a"));
    c.border = QColor(QStringLiteral("#121318"));
    c.hairline = QColor(QStringLiteral("#2d3039"));

    c.text = QColor(QStringLiteral("#eceef4"));
    c.dim = QColor(QStringLiteral("#9aa1b2"));
    c.muted = QColor(QStringLiteral("#707788"));

    c.activeSelTop = QColor(QStringLiteral("#3274d6"));
    c.activeSel = QColor(QStringLiteral("#2362bf"));
    c.activeSelFg = QColor(QStringLiteral("#ffffff"));
    c.inactiveSel = QColor(QStringLiteral("#393d47"));
    c.inactiveSelFg = QColor(QStringLiteral("#dfe2ea"));

    c.accent = QColor(QStringLiteral("#3d8bff"));
    c.accentSoft = QColor(61, 139, 255, 46);
    c.danger = QColor(QStringLiteral("#ff6b61"));
    c.dangerBg = QColor(255, 107, 97, 36);
    c.dangerBorder = QColor(255, 107, 97, 92);
    c.pillBg = QColor(QStringLiteral("#51607a"));
    c.pillFg = QColor(QStringLiteral("#ffffff"));
    c.glass = QColor(255, 255, 255, 20);
    c.chipBg = QColor(QStringLiteral("#272932"));
    c.chipBorder = QColor(QStringLiteral("#3a3d49"));
    c.avatarBg = QColor(QStringLiteral("#1e3a5f"));
    c.avatarFg = QColor(QStringLiteral("#93c5fd"));

    c.sbTrack = QColor(QStringLiteral("#181a1f"));
    c.sbTrackBorder = QColor(QStringLiteral("#0f1014"));
    c.sbActiveThumb = QColor(QStringLiteral("#356fc4"));
    c.sbActiveThumbBorder = QColor(QStringLiteral("#1e4b8f"));
    c.sbActiveBtn = QColor(QStringLiteral("#284673"));
    c.sbActiveGlyph = QColor(QStringLiteral("#d8e8ff"));
    c.sbInactiveThumb = QColor(QStringLiteral("#464a54"));
    c.sbInactiveThumbBorder = QColor(QStringLiteral("#2c2f36"));
    c.sbInactiveBtn = QColor(QStringLiteral("#2d3038"));
    c.sbInactiveGlyph = QColor(QStringLiteral("#8d93a3"));

    c.nxTrack = QColor(QStringLiteral("#1c1e24"));
    c.nxTrackInner = QColor(QStringLiteral("#0e0f12"));
    return c;
}

ColorTokens classicModernAluminiumLightTokens() {
    ColorTokens c = sharedLightTokens();
    c.chromeTop = QColor(QStringLiteral("#F2F4F7"));
    c.chromeMid = QColor(QStringLiteral("#E8EBF0"));
    c.chromeBot = QColor(QStringLiteral("#DFE3EA"));
    c.chromeSolid = QColor(QStringLiteral("#E8EBF0"));
    c.face = QColor(QStringLiteral("#F6F7FA"));
    c.facePressed = QColor(QStringLiteral("#D2D8E2"));

    c.border = QColor(QStringLiteral("#C6CDD8"));
    c.hairline = QColor(QStringLiteral("#E1E5EC"));
    c.bevelDeep = QColor(QStringLiteral("#AEB7C6"));
    c.bevelHi = QColor(QStringLiteral("#FFFFFF"));
    c.bevelLo = QColor(QStringLiteral("#B4BDC9"));

    c.sidebarBg = QColor(QStringLiteral("#EBEFF5"));
    c.sidebarHdr = QColor(QStringLiteral("#5C6675"));
    c.contentBg = QColor(QStringLiteral("#FFFFFF"));
    c.contentAlt = QColor(QStringLiteral("#F8F9FC"));
    c.headerWell = QColor(QStringLiteral("#F2F4F7"));
    c.colTop = QColor(QStringLiteral("#F6F7FA"));
    c.colBot = QColor(QStringLiteral("#E5E9F0"));
    c.colSortTop = QColor(QStringLiteral("#E0ECFF"));
    c.colSortBot = QColor(QStringLiteral("#C2DCFF"));

    c.sbTrack = QColor(QStringLiteral("#EDF0F5"));
    c.sbTrackBorder = QColor(QStringLiteral("#C6CDD8"));
    c.sbInactiveThumb = QColor(QStringLiteral("#C2C9D4"));
    c.sbInactiveThumbBorder = QColor(QStringLiteral("#A1AAB8"));
    c.sbInactiveBtn = QColor(QStringLiteral("#E2E6EE"));
    c.sbInactiveGlyph = QColor(QStringLiteral("#5C6675"));
    c.sbActiveThumb = QColor(QStringLiteral("#007AFF"));
    c.sbActiveThumbBorder = QColor(QStringLiteral("#005ECB"));
    c.sbActiveBtn = QColor(QStringLiteral("#D6E9FF"));
    c.sbActiveGlyph = QColor(QStringLiteral("#0056B8"));

    c.activeSelTop = QColor(QStringLiteral("#268FFF"));
    c.activeSel = QColor(QStringLiteral("#007AFF"));
    c.activeSelFg = QColor(QStringLiteral("#FFFFFF"));
    c.inactiveSel = QColor(QStringLiteral("#D7DFEC"));
    c.inactiveSelFg = QColor(QStringLiteral("#1C222B"));
    c.pillBg = QColor(QStringLiteral("#7C8AA0"));
    c.pillFg = QColor(QStringLiteral("#FFFFFF"));
    c.accent = QColor(QStringLiteral("#007AFF"));
    c.accentSoft = QColor(0, 122, 255, 30);
    c.text = QColor(QStringLiteral("#1C222B"));
    c.dim = QColor(QStringLiteral("#5C6675"));
    c.muted = QColor(QStringLiteral("#7A8494"));
    c.nxTrack = c.sbTrack;
    c.nxTrackInner = c.sbTrackBorder;
    return c;
}

ColorTokens classicModernAluminiumDarkTokens() {
    ColorTokens c = sharedDarkTokens();
    c.chromeTop = QColor(QStringLiteral("#3C414A"));
    c.chromeMid = QColor(QStringLiteral("#333840"));
    c.chromeBot = QColor(QStringLiteral("#2A2E36"));
    c.chromeSolid = QColor(QStringLiteral("#333840"));
    c.face = QColor(QStringLiteral("#3E434D"));
    c.facePressed = QColor(QStringLiteral("#262A32"));

    c.border = QColor(QStringLiteral("#1A1D23"));
    c.hairline = QColor(QStringLiteral("#313640"));
    c.bevelDeep = QColor(QStringLiteral("#101216"));
    c.bevelHi = QColor(QStringLiteral("#545B67"));
    c.bevelLo = QColor(QStringLiteral("#1E2229"));

    c.sidebarBg = QColor(QStringLiteral("#262A32"));
    c.sidebarHdr = QColor(QStringLiteral("#949DAB"));
    c.contentBg = QColor(QStringLiteral("#1E2127"));
    c.contentAlt = QColor(QStringLiteral("#242830"));
    c.headerWell = QColor(QStringLiteral("#2A2E36"));
    c.colTop = QColor(QStringLiteral("#363B44"));
    c.colBot = QColor(QStringLiteral("#2B3038"));
    c.colSortTop = QColor(QStringLiteral("#2E4A70"));
    c.colSortBot = QColor(QStringLiteral("#233B5C"));

    c.sbTrack = QColor(QStringLiteral("#1C1F25"));
    c.sbTrackBorder = QColor(QStringLiteral("#121418"));
    c.sbInactiveThumb = QColor(QStringLiteral("#4E5562"));
    c.sbInactiveThumbBorder = QColor(QStringLiteral("#343944"));
    c.sbInactiveBtn = QColor(QStringLiteral("#323741"));
    c.sbInactiveGlyph = QColor(QStringLiteral("#949DAB"));
    c.sbActiveThumb = QColor(QStringLiteral("#0A84FF"));
    c.sbActiveThumbBorder = QColor(QStringLiteral("#0060CC"));
    c.sbActiveBtn = QColor(QStringLiteral("#24446E"));
    c.sbActiveGlyph = QColor(QStringLiteral("#D6EAFF"));

    c.activeSelTop = QColor(QStringLiteral("#2490FF"));
    c.activeSel = QColor(QStringLiteral("#0A84FF"));
    c.activeSelFg = QColor(QStringLiteral("#FFFFFF"));
    c.inactiveSel = QColor(QStringLiteral("#3E4450"));
    c.inactiveSelFg = QColor(QStringLiteral("#E6EAF0"));
    c.pillBg = QColor(QStringLiteral("#5B677B"));
    c.pillFg = QColor(QStringLiteral("#FFFFFF"));
    c.accent = QColor(QStringLiteral("#0A84FF"));
    c.accentSoft = QColor(10, 132, 255, 46);
    c.text = QColor(QStringLiteral("#EEF1F6"));
    c.dim = QColor(QStringLiteral("#9FA8B7"));
    c.muted = QColor(QStringLiteral("#768091"));
    c.nxTrack = c.sbTrack;
    c.nxTrackInner = c.sbTrackBorder;
    return c;
}

ColorTokens classicCoolMistSlateLightTokens() {
    ColorTokens c = sharedLightTokens();
    c.chromeTop = QColor(QStringLiteral("#E8ECF2"));
    c.chromeMid = QColor(QStringLiteral("#DCE2EC"));
    c.chromeBot = QColor(QStringLiteral("#CFD7E4"));
    c.chromeSolid = QColor(QStringLiteral("#DCE2EC"));
    c.face = QColor(QStringLiteral("#EEF2F7"));
    c.facePressed = QColor(QStringLiteral("#C2CCDC"));

    c.border = QColor(QStringLiteral("#ADB8CA"));
    c.hairline = QColor(QStringLiteral("#D7DFEB"));
    c.bevelDeep = QColor(QStringLiteral("#94A1B7"));
    c.bevelHi = QColor(QStringLiteral("#F7F9FC"));
    c.bevelLo = QColor(QStringLiteral("#98A5BA"));

    c.sidebarBg = QColor(QStringLiteral("#E2E8F1"));
    c.sidebarHdr = QColor(QStringLiteral("#526075"));
    c.contentBg = QColor(QStringLiteral("#FFFFFF"));
    c.contentAlt = QColor(QStringLiteral("#F5F8FC"));
    c.headerWell = QColor(QStringLiteral("#E8ECF2"));
    c.colTop = QColor(QStringLiteral("#EEF2F7"));
    c.colBot = QColor(QStringLiteral("#D6DEEB"));
    c.colSortTop = QColor(QStringLiteral("#D4E4FC"));
    c.colSortBot = QColor(QStringLiteral("#B4CFF7"));

    c.sbTrack = QColor(QStringLiteral("#E4E9F2"));
    c.sbTrackBorder = QColor(QStringLiteral("#ADB8CA"));
    c.sbInactiveThumb = QColor(QStringLiteral("#B0BCCF"));
    c.sbInactiveThumbBorder = QColor(QStringLiteral("#8C9AB1"));
    c.sbInactiveBtn = QColor(QStringLiteral("#D6DFEC"));
    c.sbInactiveGlyph = QColor(QStringLiteral("#526075"));
    c.sbActiveThumb = QColor(QStringLiteral("#1D63DC"));
    c.sbActiveThumbBorder = QColor(QStringLiteral("#1449A8"));
    c.sbActiveBtn = QColor(QStringLiteral("#CBE0FB"));
    c.sbActiveGlyph = QColor(QStringLiteral("#1449A8"));

    c.activeSelTop = QColor(QStringLiteral("#3B7BE6"));
    c.activeSel = QColor(QStringLiteral("#1D63DC"));
    c.activeSelFg = QColor(QStringLiteral("#FFFFFF"));
    c.inactiveSel = QColor(QStringLiteral("#CAD5E6"));
    c.inactiveSelFg = QColor(QStringLiteral("#18202C"));
    c.pillBg = QColor(QStringLiteral("#5E7291"));
    c.pillFg = QColor(QStringLiteral("#FFFFFF"));
    c.accent = QColor(QStringLiteral("#1D63DC"));
    c.accentSoft = QColor(29, 99, 220, 30);
    c.text = QColor(QStringLiteral("#18202C"));
    c.dim = QColor(QStringLiteral("#526075"));
    c.muted = QColor(QStringLiteral("#6E7C91"));
    c.nxTrack = c.sbTrack;
    c.nxTrackInner = c.sbTrackBorder;
    return c;
}

ColorTokens classicCoolMistSlateDarkTokens() {
    ColorTokens c = sharedDarkTokens();
    c.chromeTop = QColor(QStringLiteral("#333B47"));
    c.chromeMid = QColor(QStringLiteral("#2A313C"));
    c.chromeBot = QColor(QStringLiteral("#222832"));
    c.chromeSolid = QColor(QStringLiteral("#2A313C"));
    c.face = QColor(QStringLiteral("#353D4A"));
    c.facePressed = QColor(QStringLiteral("#1F252F"));

    c.border = QColor(QStringLiteral("#141920"));
    c.hairline = QColor(QStringLiteral("#2A323F"));
    c.bevelDeep = QColor(QStringLiteral("#0B0E14"));
    c.bevelHi = QColor(QStringLiteral("#4B5668"));
    c.bevelLo = QColor(QStringLiteral("#181E27"));

    c.sidebarBg = QColor(QStringLiteral("#202631"));
    c.sidebarHdr = QColor(QStringLiteral("#8896AC"));
    c.contentBg = QColor(QStringLiteral("#191E27"));
    c.contentAlt = QColor(QStringLiteral("#1F2530"));
    c.headerWell = QColor(QStringLiteral("#242B36"));
    c.colTop = QColor(QStringLiteral("#2E3643"));
    c.colBot = QColor(QStringLiteral("#242B36"));
    c.colSortTop = QColor(QStringLiteral("#28446B"));
    c.colSortBot = QColor(QStringLiteral("#1E3556"));

    c.sbTrack = QColor(QStringLiteral("#171C24"));
    c.sbTrackBorder = QColor(QStringLiteral("#0E1218"));
    c.sbInactiveThumb = QColor(QStringLiteral("#444F61"));
    c.sbInactiveThumbBorder = QColor(QStringLiteral("#2C3544"));
    c.sbInactiveBtn = QColor(QStringLiteral("#2A3240"));
    c.sbInactiveGlyph = QColor(QStringLiteral("#8896AC"));
    c.sbActiveThumb = QColor(QStringLiteral("#3A7BE8"));
    c.sbActiveThumbBorder = QColor(QStringLiteral("#1E56B8"));
    c.sbActiveBtn = QColor(QStringLiteral("#243F6B"));
    c.sbActiveGlyph = QColor(QStringLiteral("#D4E6FF"));

    c.activeSelTop = QColor(QStringLiteral("#4787F0"));
    c.activeSel = QColor(QStringLiteral("#2B6EE0"));
    c.activeSelFg = QColor(QStringLiteral("#FFFFFF"));
    c.inactiveSel = QColor(QStringLiteral("#354052"));
    c.inactiveSelFg = QColor(QStringLiteral("#DCE3EE"));
    c.pillBg = QColor(QStringLiteral("#4F6280"));
    c.pillFg = QColor(QStringLiteral("#FFFFFF"));
    c.accent = QColor(QStringLiteral("#3B82F6"));
    c.accentSoft = QColor(59, 130, 246, 46);
    c.text = QColor(QStringLiteral("#E8EEF6"));
    c.dim = QColor(QStringLiteral("#94A3BA"));
    c.muted = QColor(QStringLiteral("#6B7A92"));
    c.nxTrack = c.sbTrack;
    c.nxTrackInner = c.sbTrackBorder;
    return c;
}

ColorTokens classicStudioGraphiteLightTokens() {
    ColorTokens c = sharedLightTokens();
    c.chromeTop = QColor(QStringLiteral("#E2E5EA"));
    c.chromeMid = QColor(QStringLiteral("#D6DAE1"));
    c.chromeBot = QColor(QStringLiteral("#C9CED7"));
    c.chromeSolid = QColor(QStringLiteral("#D6DAE1"));
    c.face = QColor(QStringLiteral("#EAEDF2"));
    c.facePressed = QColor(QStringLiteral("#BABFC9"));

    c.border = QColor(QStringLiteral("#A3AAB6"));
    c.hairline = QColor(QStringLiteral("#D2D6DE"));
    c.bevelDeep = QColor(QStringLiteral("#8A92A0"));
    c.bevelHi = QColor(QStringLiteral("#F2F4F8"));
    c.bevelLo = QColor(QStringLiteral("#8E96A4"));

    c.sidebarBg = QColor(QStringLiteral("#DFE3EA"));
    c.sidebarHdr = QColor(QStringLiteral("#505866"));
    c.contentBg = QColor(QStringLiteral("#FFFFFF"));
    c.contentAlt = QColor(QStringLiteral("#F6F7F9"));
    c.headerWell = QColor(QStringLiteral("#E2E5EA"));
    c.colTop = QColor(QStringLiteral("#EAEDF2"));
    c.colBot = QColor(QStringLiteral("#CFD4DC"));
    c.colSortTop = QColor(QStringLiteral("#D6E7FF"));
    c.colSortBot = QColor(QStringLiteral("#B6D3FF"));

    c.sbTrack = QColor(QStringLiteral("#DCDFE6"));
    c.sbTrackBorder = QColor(QStringLiteral("#A3AAB6"));
    c.sbInactiveThumb = QColor(QStringLiteral("#A9B0BC"));
    c.sbInactiveThumbBorder = QColor(QStringLiteral("#858C99"));
    c.sbInactiveBtn = QColor(QStringLiteral("#CFD4DC"));
    c.sbInactiveGlyph = QColor(QStringLiteral("#505866"));
    c.sbActiveThumb = QColor(QStringLiteral("#0A84FF"));
    c.sbActiveThumbBorder = QColor(QStringLiteral("#0060CC"));
    c.sbActiveBtn = QColor(QStringLiteral("#CEE4FF"));
    c.sbActiveGlyph = QColor(QStringLiteral("#0055B3"));

    c.activeSelTop = QColor(QStringLiteral("#2A93FF"));
    c.activeSel = QColor(QStringLiteral("#0A84FF"));
    c.activeSelFg = QColor(QStringLiteral("#FFFFFF"));
    c.inactiveSel = QColor(QStringLiteral("#C7CDD8"));
    c.inactiveSelFg = QColor(QStringLiteral("#191D24"));
    c.pillBg = QColor(QStringLiteral("#616B7A"));
    c.pillFg = QColor(QStringLiteral("#FFFFFF"));
    c.accent = QColor(QStringLiteral("#0A84FF"));
    c.accentSoft = QColor(10, 132, 255, 30);
    c.text = QColor(QStringLiteral("#191D24"));
    c.dim = QColor(QStringLiteral("#505866"));
    c.muted = QColor(QStringLiteral("#6B7484"));
    c.nxTrack = c.sbTrack;
    c.nxTrackInner = c.sbTrackBorder;
    return c;
}

ColorTokens classicStudioGraphiteDarkTokens() {
    ColorTokens c = sharedDarkTokens();
    c.chromeTop = QColor(QStringLiteral("#34363B"));
    c.chromeMid = QColor(QStringLiteral("#2C2E33"));
    c.chromeBot = QColor(QStringLiteral("#24262B"));
    c.chromeSolid = QColor(QStringLiteral("#2C2E33"));
    c.face = QColor(QStringLiteral("#36383E"));
    c.facePressed = QColor(QStringLiteral("#212328"));

    c.border = QColor(QStringLiteral("#141518"));
    c.hairline = QColor(QStringLiteral("#2E3036"));
    c.bevelDeep = QColor(QStringLiteral("#0B0C0E"));
    c.bevelHi = QColor(QStringLiteral("#4C4F57"));
    c.bevelLo = QColor(QStringLiteral("#18191D"));

    c.sidebarBg = QColor(QStringLiteral("#222428"));
    c.sidebarHdr = QColor(QStringLiteral("#8E929B"));
    c.contentBg = QColor(QStringLiteral("#1A1B1F"));
    c.contentAlt = QColor(QStringLiteral("#202227"));
    c.headerWell = QColor(QStringLiteral("#25272C"));
    c.colTop = QColor(QStringLiteral("#303238"));
    c.colBot = QColor(QStringLiteral("#26282D"));
    c.colSortTop = QColor(QStringLiteral("#2D4669"));
    c.colSortBot = QColor(QStringLiteral("#223754"));

    c.sbTrack = QColor(QStringLiteral("#18191D"));
    c.sbTrackBorder = QColor(QStringLiteral("#0F1013"));
    c.sbInactiveThumb = QColor(QStringLiteral("#484B52"));
    c.sbInactiveThumbBorder = QColor(QStringLiteral("#303238"));
    c.sbInactiveBtn = QColor(QStringLiteral("#2D2F35"));
    c.sbInactiveGlyph = QColor(QStringLiteral("#8E929B"));
    c.sbActiveThumb = QColor(QStringLiteral("#0A84FF"));
    c.sbActiveThumbBorder = QColor(QStringLiteral("#0060CC"));
    c.sbActiveBtn = QColor(QStringLiteral("#224066"));
    c.sbActiveGlyph = QColor(QStringLiteral("#D4E8FF"));

    c.activeSelTop = QColor(QStringLiteral("#2490FF"));
    c.activeSel = QColor(QStringLiteral("#0A84FF"));
    c.activeSelFg = QColor(QStringLiteral("#FFFFFF"));
    c.inactiveSel = QColor(QStringLiteral("#3A3D45"));
    c.inactiveSelFg = QColor(QStringLiteral("#DFE1E6"));
    c.pillBg = QColor(QStringLiteral("#565B66"));
    c.pillFg = QColor(QStringLiteral("#FFFFFF"));
    c.accent = QColor(QStringLiteral("#0A84FF"));
    c.accentSoft = QColor(10, 132, 255, 46);
    c.text = QColor(QStringLiteral("#ECEEF2"));
    c.dim = QColor(QStringLiteral("#9CA0A9"));
    c.muted = QColor(QStringLiteral("#727680"));
    c.nxTrack = c.sbTrack;
    c.nxTrackInner = c.sbTrackBorder;
    return c;
}

ColorTokens ultraLightTokens() {
    ColorTokens c;
    c.chromeTop = QColor(252, 253, 255, 232);
    c.chromeMid = QColor(249, 250, 253, 232);
    c.chromeBot = QColor(247, 248, 251, 240);
    c.chromeSolid = QColor(QStringLiteral("#f7f8fb"));
    c.bevelHi = QColor(255, 255, 255, 180);
    c.bevelLo = QColor(0, 0, 0, 26);
    c.bevelDeep = QColor(0, 0, 0, 36);
    c.face = QColor(255, 255, 255, 210);
    c.facePressed = QColor(0, 0, 0, 18);

    c.sidebarBg = QColor(QStringLiteral("#f2f4f9"));
    c.sidebarHdr = QColor(QStringLiteral("#8b909e"));
    c.contentBg = QColor(QStringLiteral("#ffffff"));
    c.contentAlt = QColor(QStringLiteral("#f9fafd"));
    c.headerWell = QColor(QStringLiteral("#fcfdff"));
    c.colTop = QColor(QStringLiteral("#f6f7fb"));
    c.colBot = QColor(QStringLiteral("#f6f7fb"));
    c.colSortTop = QColor(QStringLiteral("#f0f3fa"));
    c.colSortBot = QColor(QStringLiteral("#f0f3fa"));
    c.border = QColor(0, 0, 0, 23);
    c.hairline = QColor(0, 0, 0, 18);

    c.text = QColor(QStringLiteral("#181a20"));
    c.dim = QColor(QStringLiteral("#616673"));
    c.muted = QColor(QStringLiteral("#8b909e"));

    c.activeSelTop = QColor(QStringLiteral("#0071e3"));
    c.activeSel = QColor(QStringLiteral("#0071e3"));
    c.activeSelFg = QColor(QStringLiteral("#ffffff"));
    c.inactiveSel = QColor(0, 0, 0, 23);
    c.inactiveSelFg = QColor(QStringLiteral("#1d2028"));

    c.accent = QColor(QStringLiteral("#0071e3"));
    c.accentSoft = QColor(0, 113, 227, 31);
    c.danger = QColor(QStringLiteral("#d92d20"));
    c.dangerBg = QColor(QStringLiteral("#fef3f2"));
    c.dangerBorder = QColor(QStringLiteral("#fecdca"));
    c.pillBg = QColor(0, 0, 0, 20);
    c.pillFg = QColor(QStringLiteral("#444854"));
    c.glass = QColor(255, 255, 255, 199);
    c.chipBg = QColor(QStringLiteral("#f4f5f9"));
    c.chipBorder = QColor(QStringLiteral("#e1e4ec"));
    c.avatarBg = QColor(QStringLiteral("#dbeafe"));
    c.avatarFg = QColor(QStringLiteral("#1d4ed8"));

    c.sbTrack = QColor(0, 0, 0, 8);
    c.sbTrackBorder = QColor(0, 0, 0, 18);
    c.sbActiveThumb = QColor(QStringLiteral("#3b82f6"));
    c.sbActiveThumbBorder = QColor(QStringLiteral("#2563eb"));
    c.sbActiveBtn = QColor(0, 113, 227, 36);
    c.sbActiveGlyph = QColor(QStringLiteral("#005bb8"));
    c.sbInactiveThumb = QColor(0, 0, 0, 56);
    c.sbInactiveThumbBorder = QColor(0, 0, 0, 40);
    c.sbInactiveBtn = QColor(0, 0, 0, 13);
    c.sbInactiveGlyph = QColor(0, 0, 0, 115);

    c.nxTrack = c.sbTrack;
    c.nxTrackInner = c.sbTrackBorder;
    return c;
}

ColorTokens ultraDarkTokens() {
    ColorTokens c;
    c.chromeTop = QColor(31, 33, 40, 232);
    c.chromeMid = QColor(30, 32, 38, 232);
    c.chromeBot = QColor(28, 29, 34, 240);
    c.chromeSolid = QColor(QStringLiteral("#1e2026"));
    c.bevelHi = QColor(255, 255, 255, 28);
    c.bevelLo = QColor(0, 0, 0, 110);
    c.bevelDeep = QColor(0, 0, 0, 140);
    c.face = QColor(255, 255, 255, 22);
    c.facePressed = QColor(255, 255, 255, 12);

    c.sidebarBg = QColor(QStringLiteral("#22242c"));
    c.sidebarHdr = QColor(QStringLiteral("#6e7382"));
    c.contentBg = QColor(QStringLiteral("#1c1d22"));
    c.contentAlt = QColor(QStringLiteral("#212329"));
    c.headerWell = QColor(QStringLiteral("#1e2026"));
    c.colTop = QColor(QStringLiteral("#21232a"));
    c.colBot = QColor(QStringLiteral("#21232a"));
    c.colSortTop = QColor(QStringLiteral("#272b35"));
    c.colSortBot = QColor(QStringLiteral("#272b35"));
    c.border = QColor(255, 255, 255, 26);
    c.hairline = QColor(255, 255, 255, 18);

    c.text = QColor(QStringLiteral("#f0f2f7"));
    c.dim = QColor(QStringLiteral("#989dab"));
    c.muted = QColor(QStringLiteral("#6e7382"));

    c.activeSelTop = QColor(QStringLiteral("#146ce0"));
    c.activeSel = QColor(QStringLiteral("#146ce0"));
    c.activeSelFg = QColor(QStringLiteral("#ffffff"));
    c.inactiveSel = QColor(255, 255, 255, 26);
    c.inactiveSelFg = QColor(QStringLiteral("#e5e8f0"));

    c.accent = QColor(QStringLiteral("#0a84ff"));
    c.accentSoft = QColor(10, 132, 255, 46);
    c.danger = QColor(QStringLiteral("#ff6b61"));
    c.dangerBg = QColor(255, 107, 97, 36);
    c.dangerBorder = QColor(255, 107, 97, 92);
    c.pillBg = QColor(255, 255, 255, 31);
    c.pillFg = QColor(QStringLiteral("#d2d6e0"));
    c.glass = QColor(255, 255, 255, 20);
    c.chipBg = QColor(QStringLiteral("#272932"));
    c.chipBorder = QColor(QStringLiteral("#3a3d49"));
    c.avatarBg = QColor(QStringLiteral("#1e3a5f"));
    c.avatarFg = QColor(QStringLiteral("#93c5fd"));

    c.sbTrack = QColor(255, 255, 255, 8);
    c.sbTrackBorder = QColor(255, 255, 255, 18);
    c.sbActiveThumb = QColor(QStringLiteral("#3b8bff"));
    c.sbActiveThumbBorder = QColor(QStringLiteral("#1d6fe0"));
    c.sbActiveBtn = QColor(10, 132, 255, 56);
    c.sbActiveGlyph = QColor(QStringLiteral("#99c8ff"));
    c.sbInactiveThumb = QColor(255, 255, 255, 61);
    c.sbInactiveThumbBorder = QColor(255, 255, 255, 40);
    c.sbInactiveBtn = QColor(255, 255, 255, 15);
    c.sbInactiveGlyph = QColor(255, 255, 255, 122);

    c.nxTrack = c.sbTrack;
    c.nxTrackInner = c.sbTrackBorder;
    return c;
}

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

} // namespace

ColorTokens colorTokens(ThemeChoice theme, bool dark) {
    if (theme == ThemeChoice::UltraModern) {
        return dark ? ultraDarkTokens() : ultraLightTokens();
    }
    if (theme == ThemeChoice::ClassicApp) {
        switch (ThemeManager::instance().settings().classicColorScheme) {
        case ClassicColorScheme::ModernAluminium:
            return dark ? classicModernAluminiumDarkTokens() : classicModernAluminiumLightTokens();
        case ClassicColorScheme::CoolMistSlate:
            return dark ? classicCoolMistSlateDarkTokens() : classicCoolMistSlateLightTokens();
        case ClassicColorScheme::StudioGraphite:
            return dark ? classicStudioGraphiteDarkTokens() : classicStudioGraphiteLightTokens();
        }
    }
    return dark ? sharedDarkTokens() : sharedLightTokens();
}

QPalette buildQPalette(const AppearanceSettings &settings, bool dark) {
    const ColorTokens c = colorTokens(settings.theme, dark);
    QPalette pal;

    pal.setColor(QPalette::Window, c.chromeSolid);
    pal.setColor(QPalette::WindowText, c.text);
    pal.setColor(QPalette::Base, c.contentBg);
    pal.setColor(QPalette::AlternateBase, c.contentAlt);
    pal.setColor(QPalette::ToolTipBase, c.headerWell);
    pal.setColor(QPalette::ToolTipText, c.text);
    pal.setColor(QPalette::Text, c.text);
    pal.setColor(QPalette::Button, c.face);
    pal.setColor(QPalette::ButtonText, c.text);
    pal.setColor(QPalette::BrightText, c.activeSelFg);
    pal.setColor(QPalette::Link, c.accent);
    pal.setColor(QPalette::Highlight, c.activeSel);
    pal.setColor(QPalette::HighlightedText, c.activeSelFg);
    pal.setColor(QPalette::PlaceholderText, c.muted);

    pal.setColor(QPalette::Inactive, QPalette::Highlight, c.inactiveSel);
    pal.setColor(QPalette::Inactive, QPalette::HighlightedText, c.inactiveSelFg);
    pal.setColor(QPalette::Disabled, QPalette::Text, c.muted);
    pal.setColor(QPalette::Disabled, QPalette::WindowText, c.muted);
    pal.setColor(QPalette::Disabled, QPalette::ButtonText, c.muted);

    return pal;
}

QString buildAppStyleSheet(const AppearanceSettings &settings, bool dark) {
    const ColorTokens c = colorTokens(settings.theme, dark);
    const bool isClassic = settings.theme == ThemeChoice::ClassicApp;
    const bool isUltra = settings.theme == ThemeChoice::UltraModern;
    const int radius = isClassic ? 0 : (isUltra ? 8 : 5);
    const int pillRadius = isClassic ? 0 : (isUltra ? 12 : 5);
    const int fontPt = settings.baseFontPointSize();

#ifdef Q_OS_MACOS
    // On macOS, let QMacStyle render native widgets (QComboBox, QRadioButton,
    // QCheckBox, QMenu, QListWidget, QListView, QSpinBox, QPushButton, etc.)
    // without global QStyleSheetStyle overrides. Custom scrollbars
    // (PosthutchScrollBar) and explicit chrome/toolbar widgets draw themselves.
    Q_UNUSED(pillRadius);
    Q_UNUSED(fontPt);
    return QStringLiteral(R"(
QToolTip {
    background-color: %1;
    color: %2;
    border: 1px solid %3;
    border-radius: %4px;
    padding: 4px 8px;
}

QDialog {
    background-color: %5;
    color: %2;
}
QGroupBox {
    border: 1px solid %3;
    border-radius: %6px;
    margin-top: 10px;
    padding-top: 8px;
    font-weight: 600;
}
QGroupBox::title {
    subcontrol-origin: margin;
    left: 10px;
    padding: 0 4px;
    color: %7;
}
QStatusBar {
    background-color: %5;
    border-top: 1px solid %3;
    color: %7;
}
)")
        .arg(qssColor(c.headerWell))           // %1
        .arg(qssColor(c.text))                 // %2
        .arg(qssColor(c.border))               // %3
        .arg(isClassic ? 0 : 4)                // %4
        .arg(qssColor(c.chromeSolid))          // %5
        .arg(radius)                           // %6
        .arg(qssColor(c.dim));                 // %7
#else
    return QStringLiteral(R"(
QWidget {
    color: %1;
    font-family: "Helvetica Neue", Helvetica, Arial, sans-serif;
    font-size: %2pt;
}

QMenu {
    background-color: %3;
    border: 1px solid %4;
    border-radius: %5px;
    padding: 4px;
    color: %1;
}
QMenu::item {
    padding: 5px 22px 5px 10px;
    border-radius: %6px;
}
QMenu::item:selected {
    background-color: %7;
    color: %8;
}
QMenu::item:disabled {
    color: %9;
}
QMenu::separator {
    height: 1px;
    background: %10;
    margin: 4px 8px;
}

QToolTip {
    background-color: %3;
    color: %1;
    border: 1px solid %4;
    border-radius: %6px;
    padding: 4px 8px;
}

QLineEdit, QPlainTextEdit, QTextEdit {
    background-color: %11;
    color: %1;
    border: 1px solid %4;
    border-radius: %12px;
    padding: 3px 8px;
    selection-background-color: %7;
    selection-color: %8;
}
QLineEdit:focus, QPlainTextEdit:focus, QTextEdit:focus {
    border-color: %13;
}

QPushButton {
    background-color: %14;
    color: %1;
    border-top: 1px solid %15;
    border-left: 1px solid %15;
    border-right: 1px solid %16;
    border-bottom: 1px solid %16;
    border-radius: %5px;
    padding: 4px 12px;
}
QPushButton:hover {
    background-color: %17;
}
QPushButton:pressed {
    background-color: %18;
    border-top: 1px solid %16;
    border-left: 1px solid %16;
    border-right: 1px solid %15;
    border-bottom: 1px solid %15;
}
QPushButton:disabled {
    color: %9;
}
QPushButton[default="true"], QPushButton:default {
    background-color: %7;
    color: %8;
    border-color: %13;
}

QCheckBox, QRadioButton {
    spacing: 6px;
    color: %1;
}

QDialog {
    background-color: %19;
    color: %1;
}
QGroupBox {
    border: 1px solid %4;
    border-radius: %5px;
    margin-top: 10px;
    padding-top: 8px;
    font-weight: 600;
}
QGroupBox::title {
    subcontrol-origin: margin;
    left: 10px;
    padding: 0 4px;
    color: %20;
}
QStatusBar {
    background-color: %19;
    border-top: 1px solid %4;
    color: %20;
}
)")
        .arg(qssColor(c.text))                 // %1
        .arg(fontPt)                           // %2
        .arg(qssColor(c.headerWell))           // %3
        .arg(qssColor(c.border))               // %4
        .arg(radius)                           // %5
        .arg(isClassic ? 0 : 4)                // %6
        .arg(qssColor(c.activeSel))            // %7
        .arg(qssColor(c.activeSelFg))          // %8
        .arg(qssColor(c.muted))                // %9
        .arg(qssColor(c.hairline))             // %10
        .arg(qssColor(c.contentBg))            // %11
        .arg(pillRadius)                       // %12
        .arg(qssColor(c.accent))               // %13
        .arg(qssColor(isUltra ? c.glass : c.face)) // %14
        .arg(qssColor(isClassic ? c.bevelHi : c.border)) // %15
        .arg(qssColor(isClassic ? c.bevelLo : c.border)) // %16
        .arg(qssColor(isUltra ? c.inactiveSel : c.colTop)) // %17
        .arg(qssColor(c.facePressed))          // %18
        .arg(qssColor(c.chromeSolid))          // %19
        .arg(qssColor(c.dim));                 // %20
#endif
}

} // namespace posthutch
