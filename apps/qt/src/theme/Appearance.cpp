#include "Appearance.h"

#include <QGuiApplication>
#include <QPalette>
#include <QSettings>
#include <QStyleHints>

namespace posthutch {

namespace {

constexpr const char *kGroup = "appearance";
constexpr const char *kKeyTheme = "theme";
constexpr const char *kKeyClassicColorScheme = "classicColorScheme";
constexpr const char *kKeyMode = "mode";
constexpr const char *kKeyIconStyle = "iconStyle";
constexpr const char *kKeyIconStyleClassic = "iconStyleClassic";
constexpr const char *kKeyIconStyleModernFlat = "iconStyleModernFlat";
constexpr const char *kKeyDrawerSide = "drawerSide";
constexpr const char *kKeyReadingPane = "readingPane";
constexpr const char *kKeyReadingPaneClassic = "readingPaneClassic";
constexpr const char *kKeyReadingPaneModernFlat = "readingPaneModernFlat";
constexpr const char *kKeyReadingPaneUltraModern = "readingPaneUltraModern";
constexpr const char *kKeyReadingPaneCustomized = "readingPaneCustomized";
constexpr const char *kKeyUnreadCountStyle = "unreadCountStyle";
constexpr const char *kKeyTextSize = "textSize";
constexpr const char *kKeyFolderIcons = "folderIcons";
constexpr const char *kKeyFolderIconsClassic = "folderIconsClassic";
constexpr const char *kKeyFolderIconsModernFlat = "folderIconsModernFlat";
constexpr const char *kKeyScrollStyle = "scrollStyle";
constexpr const char *kKeyScrollArrows = "scrollArrows";
constexpr const char *kKeyScrollWeight = "scrollWeight";
constexpr const char *kKeyColumnOverflow = "columnOverflow";
constexpr const char *kKeyCustomFolderColors = "customFolderColors";
constexpr const char *kKeyHeaderLabelSize = "headerLabelSize";
constexpr const char *kKeyHeaderLabelWeight = "headerLabelWeight";
constexpr const char *kKeyToolbarLayout = "toolbarLayout";
constexpr const char *kKeySidebarContent = "sidebarContent";
constexpr const char *kKeyComposeZoomPercent = "composeZoomPercent";
constexpr const char *kKeyNotificationsEnabled = "notificationsEnabled";
constexpr const char *kKeyNotificationsShowDetails = "notificationsShowDetails";
constexpr const char *kKeyShowDockUnreadBadge = "showDockUnreadBadge";
constexpr const char *kKeyShowFavorites = "showFavorites";
constexpr const char *kKeyFavoriteMailboxIds = "favoriteMailboxIds";
constexpr const char *kKeySidebarTextSize = "sidebarTextSize";
constexpr const char *kKeySidebarIconSize = "sidebarIconSize";
constexpr const char *kKeyDrawerWidth = "drawerWidth";

QString themeToString(ThemeChoice t) {
    switch (t) {
    case ThemeChoice::ClassicApp: return QStringLiteral("classic");
    case ThemeChoice::ModernFlat: return QStringLiteral("modern_flat");
    case ThemeChoice::UltraModern: return QStringLiteral("ultra_modern");
    }
    return QStringLiteral("modern_flat");
}

ThemeChoice themeFromString(const QString &s) {
    if (s == QLatin1String("classic") || s == QLatin1String("classic_app")) {
        return ThemeChoice::ClassicApp;
    }
    if (s == QLatin1String("ultra_modern") || s == QLatin1String("ultra")) {
        return ThemeChoice::UltraModern;
    }
    return ThemeChoice::ModernFlat;
}

QString classicColorSchemeToString(ClassicColorScheme scheme) {
    switch (scheme) {
    case ClassicColorScheme::ModernAluminium: return QStringLiteral("modern_aluminium");
    case ClassicColorScheme::CoolMistSlate: return QStringLiteral("cool_mist_slate");
    case ClassicColorScheme::StudioGraphite: return QStringLiteral("studio_graphite");
    }
    return QStringLiteral("modern_aluminium");
}

ClassicColorScheme classicColorSchemeFromString(const QString &s) {
    if (s == QLatin1String("cool_mist_slate")) {
        return ClassicColorScheme::CoolMistSlate;
    }
    if (s == QLatin1String("studio_graphite")) {
        return ClassicColorScheme::StudioGraphite;
    }
    return ClassicColorScheme::ModernAluminium;
}

QString modeToString(ModeChoice m) {
    switch (m) {
    case ModeChoice::Light: return QStringLiteral("light");
    case ModeChoice::Dark: return QStringLiteral("dark");
    case ModeChoice::System: return QStringLiteral("system");
    }
    return QStringLiteral("system");
}

ModeChoice modeFromString(const QString &s) {
    if (s == QLatin1String("light")) return ModeChoice::Light;
    if (s == QLatin1String("dark")) return ModeChoice::Dark;
    return ModeChoice::System;
}

QString iconStyleToString(ToolbarIconStyle style) {
    switch (style) {
    case ToolbarIconStyle::SnowLeopardClassic: return QStringLiteral("snow_leopard_classic");
    case ToolbarIconStyle::MutedEditorial: return QStringLiteral("muted_editorial");
    case ToolbarIconStyle::SoftDuotone: return QStringLiteral("soft_duotone");
    case ToolbarIconStyle::ArchitecturalLine: return QStringLiteral("architectural_line");
    case ToolbarIconStyle::PostalHeritage: return QStringLiteral("postal_heritage");
    case ToolbarIconStyle::MutedStationery: return QStringLiteral("muted_stationery");
    }
    return QStringLiteral("soft_duotone");
}

ToolbarIconStyle iconStyleFromString(const QString &s, ToolbarIconStyle fallback = ToolbarIconStyle::SoftDuotone) {
    if (s == QLatin1String("snow_leopard_classic") || s == QLatin1String("a")) {
        return ToolbarIconStyle::SnowLeopardClassic;
    }
    if (s == QLatin1String("muted_editorial") || s == QLatin1String("b")) {
        return ToolbarIconStyle::MutedEditorial;
    }
    if (s == QLatin1String("architectural_line") || s == QLatin1String("f")) {
        return ToolbarIconStyle::ArchitecturalLine;
    }
    if (s == QLatin1String("postal_heritage")) {
        return ToolbarIconStyle::PostalHeritage;
    }
    if (s == QLatin1String("muted_stationery")) {
        return ToolbarIconStyle::MutedStationery;
    }
    if (s == QLatin1String("soft_duotone") || s == QLatin1String("d")) {
        return ToolbarIconStyle::SoftDuotone;
    }
    return fallback;
}

QString drawerSideToString(DrawerSide side) {
    return side == DrawerSide::Left ? QStringLiteral("left") : QStringLiteral("right");
}

DrawerSide drawerSideFromString(const QString &s) {
    return s == QLatin1String("left") ? DrawerSide::Left : DrawerSide::Right;
}

QString readingPaneToString(ReadingPane pane) {
    return pane == ReadingPane::Below ? QStringLiteral("below") : QStringLiteral("right");
}

ReadingPane readingPaneFromString(const QString &s, ThemeChoice theme) {
    if (s == QLatin1String("below")) return ReadingPane::Below;
    if (s == QLatin1String("right")) return ReadingPane::Right;
    return AppearanceSettings::defaultReadingPaneForTheme(theme);
}

QString unreadStyleToString(UnreadCountStyle style) {
    return style == UnreadCountStyle::Plain ? QStringLiteral("plain") : QStringLiteral("pills");
}

UnreadCountStyle unreadStyleFromString(const QString &s) {
    return s == QLatin1String("plain") ? UnreadCountStyle::Plain : UnreadCountStyle::Pills;
}

QString textSizeToString(TextSizeChoice size) {
    switch (size) {
    case TextSizeChoice::Small: return QStringLiteral("small");
    case TextSizeChoice::Medium: return QStringLiteral("medium");
    case TextSizeChoice::Large: return QStringLiteral("large");
    case TextSizeChoice::ExtraLarge: return QStringLiteral("extra_large");
    }
    return QStringLiteral("medium");
}

TextSizeChoice textSizeFromString(const QString &s) {
    if (s == QLatin1String("small")) return TextSizeChoice::Small;
    if (s == QLatin1String("large")) return TextSizeChoice::Large;
    if (s == QLatin1String("extra_large") || s == QLatin1String("xl")) {
        return TextSizeChoice::ExtraLarge;
    }
    return TextSizeChoice::Medium;
}

QString folderIconsToString(FolderIconSet set) {
    switch (set) {
    case FolderIconSet::Classic: return QStringLiteral("classic");
    case FolderIconSet::Heritage: return QStringLiteral("heritage");
    case FolderIconSet::Flat:
    default: return QStringLiteral("flat");
    }
}

FolderIconSet folderIconsFromString(const QString &s, FolderIconSet fallback = FolderIconSet::Flat) {
    if (s == QLatin1String("classic")) return FolderIconSet::Classic;
    if (s == QLatin1String("heritage")) return FolderIconSet::Heritage;
    if (s == QLatin1String("flat")) return FolderIconSet::Flat;
    return fallback;
}

QString columnOverflowToString(ColumnOverflowMode mode) {
    return mode == ColumnOverflowMode::FitThenScroll
               ? QStringLiteral("fit_then_scroll")
               : QStringLiteral("scroll");
}

ColumnOverflowMode columnOverflowFromString(const QString &s) {
    return s == QLatin1String("fit_then_scroll")
               ? ColumnOverflowMode::FitThenScroll
               : ColumnOverflowMode::Scroll;
}

QString scrollStyleToString(ScrollBarStyle style) {
    switch (style) {
    case ScrollBarStyle::Aqua: return QStringLiteral("aqua");
    case ScrollBarStyle::Graphite: return QStringLiteral("graphite");
    case ScrollBarStyle::Flat: return QStringLiteral("flat");
    }
    return QStringLiteral("flat");
}

ScrollBarStyle scrollStyleFromString(const QString &s) {
    if (s == QLatin1String("aqua")) return ScrollBarStyle::Aqua;
    if (s == QLatin1String("graphite")) return ScrollBarStyle::Graphite;
    return ScrollBarStyle::Flat;
}

QString scrollArrowsToString(ScrollArrowPlacement p) {
    return p == ScrollArrowPlacement::Split ? QStringLiteral("split") : QStringLiteral("together");
}

ScrollArrowPlacement scrollArrowsFromString(const QString &s) {
    return s == QLatin1String("split") ? ScrollArrowPlacement::Split : ScrollArrowPlacement::Together;
}

ScrollWeight scrollWeightFromInt(int v) {
    switch (v) {
    case 1: return ScrollWeight::Lightest;
    case 2: return ScrollWeight::Light;
    case 3: return ScrollWeight::Medium;
    case 4: return ScrollWeight::Solid;
    default: return ScrollWeight::Light;
    }
}

QString headerLabelSizeToString(HeaderLabelSize s) {
    switch (s) {
    case HeaderLabelSize::Small: return QStringLiteral("small");
    case HeaderLabelSize::Medium: return QStringLiteral("medium");
    case HeaderLabelSize::Large: return QStringLiteral("large");
    }
    return QStringLiteral("medium");
}

HeaderLabelSize headerLabelSizeFromString(const QString &s) {
    if (s == QLatin1String("small")) return HeaderLabelSize::Small;
    if (s == QLatin1String("large")) return HeaderLabelSize::Large;
    return HeaderLabelSize::Medium;
}

QString headerLabelWeightToString(HeaderLabelWeight w) {
    switch (w) {
    case HeaderLabelWeight::Regular: return QStringLiteral("regular");
    case HeaderLabelWeight::Semibold: return QStringLiteral("semibold");
    case HeaderLabelWeight::Bold: return QStringLiteral("bold");
    }
    return QStringLiteral("bold");
}

HeaderLabelWeight headerLabelWeightFromString(const QString &s) {
    if (s == QLatin1String("regular")) return HeaderLabelWeight::Regular;
    if (s == QLatin1String("semibold")) return HeaderLabelWeight::Semibold;
    return HeaderLabelWeight::Bold;
}

QString toolbarLayoutToString(ToolbarLayout l) {
    return l == ToolbarLayout::OneRun ? QStringLiteral("one_run") : QStringLiteral("track_sidebar");
}

ToolbarLayout toolbarLayoutFromString(const QString &s) {
    return s == QLatin1String("one_run") ? ToolbarLayout::OneRun : ToolbarLayout::TrackSidebar;
}

QString sidebarContentToString(SidebarContent c) {
    return c == SidebarContent::WithSmartMailboxes
               ? QStringLiteral("with_smart_mailboxes")
               : QStringLiteral("by_account");
}

SidebarContent sidebarContentFromString(const QString &s) {
    return s == QLatin1String("with_smart_mailboxes")
               ? SidebarContent::WithSmartMailboxes
               : SidebarContent::ByAccount;
}

bool resolveSystemDark() {
#if QT_VERSION >= QT_VERSION_CHECK(6, 5, 0)
    if (auto *hints = QGuiApplication::styleHints()) {
        return hints->colorScheme() == Qt::ColorScheme::Dark;
    }
#else
    return QGuiApplication::palette().color(QPalette::Window).lightness() < 128;
#endif
    return false;
}

} // namespace

ReadingPane AppearanceSettings::defaultReadingPaneForTheme(ThemeChoice theme) {
    return theme == ThemeChoice::ClassicApp ? ReadingPane::Below : ReadingPane::Right;
}

int AppearanceSettings::baseFontPointSize() const {
    switch (textSize) {
    case TextSizeChoice::Small: return 11;
    case TextSizeChoice::Medium: return 12;
    case TextSizeChoice::Large: return 13;
    case TextSizeChoice::ExtraLarge: return 15;
    }
    return 12;
}

int AppearanceSettings::messageListFontPointSize() const {
    switch (textSize) {
    case TextSizeChoice::Small: return 11;
    case TextSizeChoice::Medium: return 12;
    case TextSizeChoice::Large: return 14;
    case TextSizeChoice::ExtraLarge: return 16;
    }
    return 12;
}

int AppearanceSettings::messageListRowHeight() const {
    const int base = (theme == ThemeChoice::ClassicApp) ? 21
                   : (theme == ThemeChoice::UltraModern) ? 28
                   : 23;
    switch (textSize) {
    case TextSizeChoice::Small: return base - 2;
    case TextSizeChoice::Medium: return base;
    case TextSizeChoice::Large: return base + 4;
    case TextSizeChoice::ExtraLarge: return base + 8;
    }
    return base;
}

int AppearanceSettings::viewerZoomPercent() const {
    switch (textSize) {
    case TextSizeChoice::Small: return 95;
    case TextSizeChoice::Medium: return 100;
    case TextSizeChoice::Large: return 115;
    case TextSizeChoice::ExtraLarge: return 130;
    }
    return 100;
}

void AppearanceSettings::load() {
    QSettings qs;
    qs.beginGroup(QLatin1String(kGroup));

    theme = themeFromString(qs.value(QLatin1String(kKeyTheme)).toString());
    classicColorScheme = classicColorSchemeFromString(qs.value(QLatin1String(kKeyClassicColorScheme)).toString());
    mode = modeFromString(qs.value(QLatin1String(kKeyMode)).toString());
    const QString isClassic = qs.value(QLatin1String(kKeyIconStyleClassic)).toString();
    const QString isModern = qs.value(QLatin1String(kKeyIconStyleModernFlat)).toString();
    const QString isLegacy = qs.value(QLatin1String(kKeyIconStyle)).toString();
    iconStyleClassic = isClassic.isEmpty()
                           ? defaultIconStyleForTheme(ThemeChoice::ClassicApp)
                           : iconStyleFromString(isClassic, defaultIconStyleForTheme(ThemeChoice::ClassicApp));
    iconStyleModernFlat = !isModern.isEmpty()
                              ? iconStyleFromString(isModern, defaultIconStyleForTheme(ThemeChoice::ModernFlat))
                              : iconStyleFromString(isLegacy, defaultIconStyleForTheme(ThemeChoice::ModernFlat));
    iconStyle = (theme == ThemeChoice::ClassicApp) ? iconStyleClassic : iconStyleModernFlat;
    drawerSide = drawerSideFromString(qs.value(QLatin1String(kKeyDrawerSide)).toString());
    readingPaneCustomized = qs.value(QLatin1String(kKeyReadingPaneCustomized), false).toBool();

    const QString rpClassic = qs.value(QLatin1String(kKeyReadingPaneClassic)).toString();
    const QString rpModern = qs.value(QLatin1String(kKeyReadingPaneModernFlat)).toString();
    const QString rpUltra = qs.value(QLatin1String(kKeyReadingPaneUltraModern)).toString();
    readingPaneClassic = rpClassic.isEmpty()
                             ? defaultReadingPaneForTheme(ThemeChoice::ClassicApp)
                             : readingPaneFromString(rpClassic, ThemeChoice::ClassicApp);
    readingPaneModernFlat = rpModern.isEmpty()
                                ? defaultReadingPaneForTheme(ThemeChoice::ModernFlat)
                                : readingPaneFromString(rpModern, ThemeChoice::ModernFlat);
    readingPaneUltraModern = rpUltra.isEmpty()
                                 ? defaultReadingPaneForTheme(ThemeChoice::UltraModern)
                                 : readingPaneFromString(rpUltra, ThemeChoice::UltraModern);
    switch (theme) {
    case ThemeChoice::ClassicApp: readingPane = readingPaneClassic; break;
    case ThemeChoice::ModernFlat: readingPane = readingPaneModernFlat; break;
    case ThemeChoice::UltraModern: readingPane = readingPaneUltraModern; break;
    }

    unreadCountStyle = unreadStyleFromString(qs.value(QLatin1String(kKeyUnreadCountStyle)).toString());
    textSize = textSizeFromString(qs.value(QLatin1String(kKeyTextSize)).toString());

    const QString fiClassic = qs.value(QLatin1String(kKeyFolderIconsClassic)).toString();
    const QString fiModern = qs.value(QLatin1String(kKeyFolderIconsModernFlat)).toString();
    const QString fiLegacy = qs.value(QLatin1String(kKeyFolderIcons)).toString();
    folderIconsClassic = fiClassic.isEmpty()
                             ? defaultFolderIconsForTheme(ThemeChoice::ClassicApp)
                             : folderIconsFromString(fiClassic, defaultFolderIconsForTheme(ThemeChoice::ClassicApp));
    folderIconsModernFlat = !fiModern.isEmpty()
                                ? folderIconsFromString(fiModern, defaultFolderIconsForTheme(ThemeChoice::ModernFlat))
                                : folderIconsFromString(fiLegacy, defaultFolderIconsForTheme(ThemeChoice::ModernFlat));
    folderIcons = (theme == ThemeChoice::ClassicApp) ? folderIconsClassic : folderIconsModernFlat;

    scrollStyle = scrollStyleFromString(qs.value(QLatin1String(kKeyScrollStyle)).toString());
    scrollArrows = scrollArrowsFromString(qs.value(QLatin1String(kKeyScrollArrows)).toString());
    scrollWeight = scrollWeightFromInt(qs.value(QLatin1String(kKeyScrollWeight), static_cast<int>(ScrollWeight::Light)).toInt());
    columnOverflow = columnOverflowFromString(qs.value(QLatin1String(kKeyColumnOverflow)).toString());
    headerLabelSize = headerLabelSizeFromString(qs.value(QLatin1String(kKeyHeaderLabelSize)).toString());
    headerLabelWeight = headerLabelWeightFromString(qs.value(QLatin1String(kKeyHeaderLabelWeight)).toString());
    toolbarLayout = toolbarLayoutFromString(qs.value(QLatin1String(kKeyToolbarLayout)).toString());
    sidebarContent = sidebarContentFromString(qs.value(QLatin1String(kKeySidebarContent)).toString());
    composeZoomPercent = qs.value(QLatin1String(kKeyComposeZoomPercent), 0).toInt();
    notificationsEnabled = qs.value(QLatin1String(kKeyNotificationsEnabled), true).toBool();
    notificationsShowDetails = qs.value(QLatin1String(kKeyNotificationsShowDetails), true).toBool();
    showDockUnreadBadge = qs.value(QLatin1String(kKeyShowDockUnreadBadge), true).toBool();
    showFavorites = qs.value(QLatin1String(kKeyShowFavorites), true).toBool();
    favoriteMailboxIds.clear();
    const QString favStr = qs.value(QLatin1String(kKeyFavoriteMailboxIds)).toString();
    if (!favStr.isEmpty()) {
        const QStringList parts = favStr.split(QLatin1Char(','), Qt::SkipEmptyParts);
        for (const QString &part : parts) {
            bool ok = false;
            const qint64 id = part.trimmed().toLongLong(&ok);
            if (ok && !favoriteMailboxIds.contains(id)) {
                favoriteMailboxIds.append(id);
            }
        }
    }
    customFolderColors.clear();
    const QString colorMapStr = qs.value(QLatin1String(kKeyCustomFolderColors)).toString();
    if (!colorMapStr.isEmpty()) {
        const QStringList entries = colorMapStr.split(QLatin1Char(','), Qt::SkipEmptyParts);
        for (const QString &entry : entries) {
            const int sep = entry.indexOf(QLatin1Char('='));
            if (sep <= 0) continue;
            bool ok = false;
            const qint64 id = entry.left(sep).trimmed().toLongLong(&ok);
            const QString hex = entry.mid(sep + 1).trimmed().toLower();
            if (ok && hex.size() == 7 && hex.startsWith(QLatin1Char('#'))) {
                customFolderColors.insert(id, hex);
            }
        }
    }
    sidebarTextSize = qBound(10, qs.value(QLatin1String(kKeySidebarTextSize), 12).toInt(), 18);
    sidebarIconSize = qBound(12, qs.value(QLatin1String(kKeySidebarIconSize), 18).toInt(), 24);
    drawerWidth = qBound(160, qs.value(QLatin1String(kKeyDrawerWidth), 248).toInt(), 440);

    qs.endGroup();
}

void AppearanceSettings::save() const {
    QSettings qs;
    qs.beginGroup(QLatin1String(kGroup));

    qs.setValue(QLatin1String(kKeyTheme), themeToString(theme));
    qs.setValue(QLatin1String(kKeyClassicColorScheme), classicColorSchemeToString(classicColorScheme));
    qs.setValue(QLatin1String(kKeyMode), modeToString(mode));
    qs.setValue(QLatin1String(kKeyIconStyle), iconStyleToString(iconStyle));
    qs.setValue(QLatin1String(kKeyIconStyleClassic), iconStyleToString(iconStyleClassic));
    qs.setValue(QLatin1String(kKeyIconStyleModernFlat), iconStyleToString(iconStyleModernFlat));
    qs.setValue(QLatin1String(kKeyDrawerSide), drawerSideToString(drawerSide));
    qs.setValue(QLatin1String(kKeyReadingPane), readingPaneToString(readingPane));
    qs.setValue(QLatin1String(kKeyReadingPaneClassic), readingPaneToString(readingPaneClassic));
    qs.setValue(QLatin1String(kKeyReadingPaneModernFlat), readingPaneToString(readingPaneModernFlat));
    qs.setValue(QLatin1String(kKeyReadingPaneUltraModern), readingPaneToString(readingPaneUltraModern));
    qs.setValue(QLatin1String(kKeyReadingPaneCustomized), readingPaneCustomized);
    qs.setValue(QLatin1String(kKeyUnreadCountStyle), unreadStyleToString(unreadCountStyle));
    qs.setValue(QLatin1String(kKeyTextSize), textSizeToString(textSize));
    qs.setValue(QLatin1String(kKeyFolderIcons), folderIconsToString(folderIcons));
    qs.setValue(QLatin1String(kKeyFolderIconsClassic), folderIconsToString(folderIconsClassic));
    qs.setValue(QLatin1String(kKeyFolderIconsModernFlat), folderIconsToString(folderIconsModernFlat));
    qs.setValue(QLatin1String(kKeyScrollStyle), scrollStyleToString(scrollStyle));
    qs.setValue(QLatin1String(kKeyScrollArrows), scrollArrowsToString(scrollArrows));
    qs.setValue(QLatin1String(kKeyScrollWeight), static_cast<int>(scrollWeight));
    qs.setValue(QLatin1String(kKeyColumnOverflow), columnOverflowToString(columnOverflow));
    qs.setValue(QLatin1String(kKeyHeaderLabelSize), headerLabelSizeToString(headerLabelSize));
    qs.setValue(QLatin1String(kKeyHeaderLabelWeight), headerLabelWeightToString(headerLabelWeight));
    qs.setValue(QLatin1String(kKeyToolbarLayout), toolbarLayoutToString(toolbarLayout));
    qs.setValue(QLatin1String(kKeySidebarContent), sidebarContentToString(sidebarContent));
    qs.setValue(QLatin1String(kKeyComposeZoomPercent), composeZoomPercent);
    qs.setValue(QLatin1String(kKeyNotificationsEnabled), notificationsEnabled);
    qs.setValue(QLatin1String(kKeyNotificationsShowDetails), notificationsShowDetails);
    qs.setValue(QLatin1String(kKeyShowDockUnreadBadge), showDockUnreadBadge);
    qs.setValue(QLatin1String(kKeyShowFavorites), showFavorites);
    QStringList favParts;
    favParts.reserve(favoriteMailboxIds.size());
    for (qint64 id : favoriteMailboxIds) {
        favParts.append(QString::number(id));
    }
    qs.setValue(QLatin1String(kKeyFavoriteMailboxIds), favParts.join(QLatin1Char(',')));
    QStringList colorParts;
    colorParts.reserve(customFolderColors.size());
    for (auto it = customFolderColors.cbegin(); it != customFolderColors.cend(); ++it) {
        colorParts.append(QStringLiteral("%1=%2").arg(it.key()).arg(it.value()));
    }
    qs.setValue(QLatin1String(kKeyCustomFolderColors), colorParts.join(QLatin1Char(',')));
    qs.setValue(QLatin1String(kKeySidebarTextSize), qBound(10, sidebarTextSize, 18));
    qs.setValue(QLatin1String(kKeySidebarIconSize), qBound(12, sidebarIconSize, 24));
    qs.setValue(QLatin1String(kKeyDrawerWidth), qBound(160, drawerWidth, 440));

    qs.endGroup();
}

FolderIconSet AppearanceSettings::defaultFolderIconsForTheme(ThemeChoice theme) {
    return theme == ThemeChoice::ClassicApp ? FolderIconSet::Heritage : FolderIconSet::Flat;
}

ToolbarIconStyle AppearanceSettings::defaultIconStyleForTheme(ThemeChoice theme) {
    return theme == ThemeChoice::ClassicApp ? ToolbarIconStyle::PostalHeritage : ToolbarIconStyle::SoftDuotone;
}

ThemeManager &ThemeManager::instance() {
    static ThemeManager s_instance;
    return s_instance;
}

ThemeManager::ThemeManager(QObject *parent)
    : QObject(parent) {
    m_settings.load();
    m_lastResolvedDark = isDark();
    connectSystemColorScheme();
}

void ThemeManager::connectSystemColorScheme() {
#if QT_VERSION >= QT_VERSION_CHECK(6, 5, 0)
    if (auto *hints = QGuiApplication::styleHints()) {
        connect(hints, &QStyleHints::colorSchemeChanged, this, [this](Qt::ColorScheme) {
            if (m_settings.mode == ModeChoice::System) {
                const bool nowDark = isDark();
                if (nowDark != m_lastResolvedDark) {
                    m_lastResolvedDark = nowDark;
                    emit appearanceChanged();
                }
            }
        });
    }
#endif
}

bool ThemeManager::isDark() const {
    switch (m_settings.mode) {
    case ModeChoice::Light: return false;
    case ModeChoice::Dark: return true;
    case ModeChoice::System: return resolveSystemDark();
    }
    return false;
}

void ThemeManager::setSettings(const AppearanceSettings &settings, bool persist) {
    const bool resolvedDark = (settings.mode == ModeChoice::Dark)
                            || (settings.mode == ModeChoice::System && resolveSystemDark());
    if (m_settings == settings && m_lastResolvedDark == resolvedDark) {
        return;
    }
    m_settings = settings;
    m_lastResolvedDark = resolvedDark;
    if (persist) {
        m_settings.save();
    }
    emit appearanceChanged();
}

void ThemeManager::setTheme(ThemeChoice theme) {
    AppearanceSettings next = m_settings;
    next.theme = theme;
    switch (theme) {
    case ThemeChoice::ClassicApp:
        next.readingPane = next.readingPaneClassic;
        next.folderIcons = next.folderIconsClassic;
        next.iconStyle = next.iconStyleClassic;
        break;
    case ThemeChoice::ModernFlat:
        next.readingPane = next.readingPaneModernFlat;
        next.folderIcons = next.folderIconsModernFlat;
        next.iconStyle = next.iconStyleModernFlat;
        break;
    case ThemeChoice::UltraModern:
        next.readingPane = next.readingPaneUltraModern;
        break;
    }
    setSettings(next);
}

void ThemeManager::setClassicColorScheme(ClassicColorScheme scheme) {
    AppearanceSettings next = m_settings;
    next.classicColorScheme = scheme;
    setSettings(next);
}

void ThemeManager::setMode(ModeChoice mode) {
    AppearanceSettings next = m_settings;
    next.mode = mode;
    setSettings(next);
}

void ThemeManager::setIconStyle(ToolbarIconStyle style) {
    AppearanceSettings next = m_settings;
    next.iconStyle = style;
    if (next.theme == ThemeChoice::ClassicApp) {
        next.iconStyleClassic = style;
    } else if (next.theme == ThemeChoice::ModernFlat) {
        next.iconStyleModernFlat = style;
    }
    setSettings(next);
}

void ThemeManager::setDrawerSide(DrawerSide side) {
    AppearanceSettings next = m_settings;
    next.drawerSide = side;
    setSettings(next);
}

void ThemeManager::setReadingPane(ReadingPane pane) {
    AppearanceSettings next = m_settings;
    next.readingPane = pane;
    next.readingPaneCustomized = true;
    switch (next.theme) {
    case ThemeChoice::ClassicApp: next.readingPaneClassic = pane; break;
    case ThemeChoice::ModernFlat: next.readingPaneModernFlat = pane; break;
    case ThemeChoice::UltraModern: next.readingPaneUltraModern = pane; break;
    }
    setSettings(next);
}

void ThemeManager::setUnreadCountStyle(UnreadCountStyle style) {
    AppearanceSettings next = m_settings;
    next.unreadCountStyle = style;
    setSettings(next);
}

void ThemeManager::setTextSize(TextSizeChoice size) {
    AppearanceSettings next = m_settings;
    next.textSize = size;
    setSettings(next);
}

void ThemeManager::setFolderIcons(FolderIconSet set) {
    AppearanceSettings next = m_settings;
    next.folderIcons = set;
    if (next.theme == ThemeChoice::ClassicApp) {
        next.folderIconsClassic = set;
    } else if (next.theme == ThemeChoice::ModernFlat) {
        next.folderIconsModernFlat = set;
    }
    setSettings(next);
}

void ThemeManager::setScrollStyle(ScrollBarStyle style) {
    AppearanceSettings next = m_settings;
    next.scrollStyle = style;
    setSettings(next);
}

void ThemeManager::setScrollArrows(ScrollArrowPlacement placement) {
    AppearanceSettings next = m_settings;
    next.scrollArrows = placement;
    setSettings(next);
}

void ThemeManager::setScrollWeight(ScrollWeight weight) {
    AppearanceSettings next = m_settings;
    next.scrollWeight = weight;
    setSettings(next);
}

void ThemeManager::setColumnOverflow(ColumnOverflowMode mode) {
    AppearanceSettings next = m_settings;
    next.columnOverflow = mode;
    setSettings(next);
}

void ThemeManager::setHeaderLabelSize(HeaderLabelSize size) {
    AppearanceSettings next = m_settings;
    next.headerLabelSize = size;
    setSettings(next);
}

void ThemeManager::setHeaderLabelWeight(HeaderLabelWeight weight) {
    AppearanceSettings next = m_settings;
    next.headerLabelWeight = weight;
    setSettings(next);
}

void ThemeManager::setToolbarLayout(ToolbarLayout layout) {
    AppearanceSettings next = m_settings;
    next.toolbarLayout = layout;
    setSettings(next);
}

void ThemeManager::setSidebarContent(SidebarContent content) {
    AppearanceSettings next = m_settings;
    next.sidebarContent = content;
    setSettings(next);
}

void ThemeManager::setComposeZoomPercent(int percent) {
    AppearanceSettings next = m_settings;
    next.composeZoomPercent = percent;
    setSettings(next);
}

void ThemeManager::setNotificationsEnabled(bool enabled) {
    AppearanceSettings next = m_settings;
    next.notificationsEnabled = enabled;
    setSettings(next);
}

void ThemeManager::setNotificationsShowDetails(bool showDetails) {
    AppearanceSettings next = m_settings;
    next.notificationsShowDetails = showDetails;
    setSettings(next);
}

void ThemeManager::setShowDockUnreadBadge(bool show) {
    AppearanceSettings next = m_settings;
    next.showDockUnreadBadge = show;
    setSettings(next);
}

void ThemeManager::setShowFavorites(bool show) {
    AppearanceSettings next = m_settings;
    next.showFavorites = show;
    setSettings(next);
}

bool ThemeManager::isFavoriteMailbox(qint64 mailboxId) const {
    return m_settings.favoriteMailboxIds.contains(mailboxId);
}

void ThemeManager::toggleFavoriteMailbox(qint64 mailboxId) {
    AppearanceSettings next = m_settings;
    if (next.favoriteMailboxIds.contains(mailboxId)) {
        next.favoriteMailboxIds.removeAll(mailboxId);
    } else {
        next.favoriteMailboxIds.append(mailboxId);
    }
    setSettings(next);
}

QString ThemeManager::customFolderColor(qint64 mailboxId) const {
    return m_settings.customFolderColors.value(mailboxId);
}

void ThemeManager::setCustomFolderColor(qint64 mailboxId, const QString &hex) {
    AppearanceSettings next = m_settings;
    const QString cleaned = hex.trimmed().toLower();
    if (cleaned.size() == 7 && cleaned.startsWith(QLatin1Char('#'))) {
        next.customFolderColors.insert(mailboxId, cleaned);
    } else {
        next.customFolderColors.remove(mailboxId);
    }
    setSettings(next);
}

void ThemeManager::setSidebarTextSize(int pt) {
    AppearanceSettings next = m_settings;
    next.sidebarTextSize = qBound(10, pt, 18);
    setSettings(next);
}

void ThemeManager::setSidebarIconSize(int px) {
    AppearanceSettings next = m_settings;
    next.sidebarIconSize = qBound(12, px, 24);
    setSettings(next);
}

void ThemeManager::setDrawerWidth(int width) {
    AppearanceSettings next = m_settings;
    next.drawerWidth = qBound(160, width, 440);
    setSettings(next);
}

void ThemeManager::reload() {
    AppearanceSettings next;
    next.load();
    setSettings(next, false);
}

} // namespace posthutch
