#pragma once

#include <QList>
#include <QMap>
#include <QObject>
#include <QString>

namespace posthutch {

enum class ThemeChoice {
    ClassicApp,
    ModernFlat,
    UltraModern
};

enum class ClassicColorScheme {
    ModernAluminium,
    CoolMistSlate,
    StudioGraphite
};

enum class ModeChoice {
    Light,
    Dark,
    System
};

enum class ToolbarIconStyle {
    SnowLeopardClassic, // Option A
    MutedEditorial,     // Option B
    SoftDuotone,        // Option D (default for Modern Flat)
    ArchitecturalLine,  // Option F
    PostalHeritage,     // Classic postal objects (default for Classic App)
    MutedStationery     // Desaturated vintage stationery
};

enum class DrawerSide {
    Left,
    Right
};

enum class ReadingPane {
    Right,
    Below
};

enum class UnreadCountStyle {
    Pills,
    Plain
};

enum class TextSizeChoice {
    Small,
    Medium,
    Large,
    ExtraLarge
};

enum class FolderIconSet {
    Flat,
    Classic,
    Heritage
};

enum class ColumnOverflowMode {
    Scroll,
    FitThenScroll
};

enum class ScrollBarStyle {
    Aqua,
    Graphite,
    Flat
};

enum class ScrollArrowPlacement {
    Together,
    Split
};

enum class ScrollWeight {
    Lightest = 1,
    Light = 2,
    Medium = 3,
    Solid = 4
};

enum class HeaderLabelSize {
    Small,
    Medium,
    Large
};

enum class HeaderLabelWeight {
    Regular,
    Semibold,
    Bold
};

enum class ToolbarLayout {
    TrackSidebar,
    OneRun
};

enum class SidebarContent {
    ByAccount,
    WithSmartMailboxes
};

struct AppearanceSettings {
    ThemeChoice theme = ThemeChoice::ModernFlat;
    ClassicColorScheme classicColorScheme = ClassicColorScheme::ModernAluminium;
    ModeChoice mode = ModeChoice::System;
    ToolbarIconStyle iconStyle = ToolbarIconStyle::SoftDuotone;
    ToolbarIconStyle iconStyleClassic = ToolbarIconStyle::PostalHeritage;
    ToolbarIconStyle iconStyleModernFlat = ToolbarIconStyle::SoftDuotone;
    DrawerSide drawerSide = DrawerSide::Right;
    ReadingPane readingPane = ReadingPane::Right;
    ReadingPane readingPaneClassic = ReadingPane::Below;
    ReadingPane readingPaneModernFlat = ReadingPane::Right;
    ReadingPane readingPaneUltraModern = ReadingPane::Right;
    bool readingPaneCustomized = false;
    UnreadCountStyle unreadCountStyle = UnreadCountStyle::Pills;
    TextSizeChoice textSize = TextSizeChoice::Medium;
    FolderIconSet folderIcons = FolderIconSet::Flat;
    FolderIconSet folderIconsClassic = FolderIconSet::Heritage;
    FolderIconSet folderIconsModernFlat = FolderIconSet::Flat;
    ScrollBarStyle scrollStyle = ScrollBarStyle::Flat;
    ScrollArrowPlacement scrollArrows = ScrollArrowPlacement::Together;
    ScrollWeight scrollWeight = ScrollWeight::Light;
    ColumnOverflowMode columnOverflow = ColumnOverflowMode::Scroll;
    HeaderLabelSize headerLabelSize = HeaderLabelSize::Medium;
    HeaderLabelWeight headerLabelWeight = HeaderLabelWeight::Bold;
    ToolbarLayout toolbarLayout = ToolbarLayout::TrackSidebar;
    SidebarContent sidebarContent = SidebarContent::ByAccount;
    int composeZoomPercent = 0; // 0 = Automatic, else 75..200
    bool notificationsEnabled = true;
    bool notificationsShowDetails = true;
    bool showDockUnreadBadge = true;
    bool showFavorites = true;
    QList<qint64> favoriteMailboxIds;
    QMap<qint64, QString> customFolderColors; // mailboxId -> "#rrggbb"
    int sidebarTextSize = 12; // 10..18 pt
    int sidebarIconSize = 18; // 12..24 px
    int drawerWidth = 248;    // 160..440 px

    void load();
    void save() const;

    static ReadingPane defaultReadingPaneForTheme(ThemeChoice theme);
    static FolderIconSet defaultFolderIconsForTheme(ThemeChoice theme);
    static ToolbarIconStyle defaultIconStyleForTheme(ThemeChoice theme);
    int baseFontPointSize() const;
    int messageListFontPointSize() const;
    int messageListRowHeight() const;
    int viewerZoomPercent() const;

    bool operator==(const AppearanceSettings &other) const = default;
    bool operator!=(const AppearanceSettings &other) const = default;
};

class ThemeManager : public QObject {
    Q_OBJECT

public:
    static ThemeManager &instance();

    const AppearanceSettings &settings() const { return m_settings; }
    bool isDark() const;

    void setSettings(const AppearanceSettings &settings, bool persist = true);
    void setTheme(ThemeChoice theme);
    void setClassicColorScheme(ClassicColorScheme scheme);
    void setMode(ModeChoice mode);
    void setIconStyle(ToolbarIconStyle style);
    void setDrawerSide(DrawerSide side);
    void setReadingPane(ReadingPane pane);
    void setUnreadCountStyle(UnreadCountStyle style);
    void setTextSize(TextSizeChoice size);
    void setFolderIcons(FolderIconSet set);
    void setScrollStyle(ScrollBarStyle style);
    void setScrollArrows(ScrollArrowPlacement placement);
    void setScrollWeight(ScrollWeight weight);
    void setColumnOverflow(ColumnOverflowMode mode);
    void setHeaderLabelSize(HeaderLabelSize size);
    void setHeaderLabelWeight(HeaderLabelWeight weight);
    void setToolbarLayout(ToolbarLayout layout);
    void setSidebarContent(SidebarContent content);
    void setComposeZoomPercent(int percent);
    void setNotificationsEnabled(bool enabled);
    void setNotificationsShowDetails(bool showDetails);
    void setShowDockUnreadBadge(bool show);
    void setShowFavorites(bool show);
    bool isFavoriteMailbox(qint64 mailboxId) const;
    void toggleFavoriteMailbox(qint64 mailboxId);
    QString customFolderColor(qint64 mailboxId) const;
    void setCustomFolderColor(qint64 mailboxId, const QString &hex);
    void setSidebarTextSize(int pt);
    void setSidebarIconSize(int px);
    void setDrawerWidth(int width);

    void reload();

signals:
    void appearanceChanged();

private:
    explicit ThemeManager(QObject *parent = nullptr);
    ~ThemeManager() override = default;

    ThemeManager(const ThemeManager &) = delete;
    ThemeManager &operator=(const ThemeManager &) = delete;

    void connectSystemColorScheme();

    AppearanceSettings m_settings;
    bool m_lastResolvedDark = false;
};

} // namespace posthutch
