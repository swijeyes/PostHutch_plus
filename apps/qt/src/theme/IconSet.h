#pragma once

#include "Appearance.h"

#include <QColor>
#include <QIcon>
#include <QPixmap>
#include <QString>

namespace posthutch {

enum class ToolbarIconId {
    GetMail,
    Compose,
    Reply,
    ReplyAll,
    Forward,
    Archive,
    Flag,
    Move,
    Delete,
    Mailboxes,
    Find,
    Send,
    Attach,
    VoiceLips,
    AddCc,
    AddBcc,
    Contacts,
    Fonts,
    SaveDraft
};

enum class FolderIconId {
    Inbox,
    Drafts,
    Sent,
    Archive,
    Junk,
    Trash,
    Custom
};

class IconSet {
public:
    static QIcon toolbarIcon(ToolbarIconId id,
                             ThemeChoice theme,
                             ToolbarIconStyle style,
                             bool dark,
                             int size = 24);

    static QPixmap toolbarPixmap(ToolbarIconId id,
                                 ThemeChoice theme,
                                 ToolbarIconStyle style,
                                 bool dark,
                                 int size = 24,
                                 qreal dpr = 0.0);

    static QIcon folderIcon(FolderIconId id,
                            ThemeChoice theme,
                            bool dark,
                            const QString &customName = QString(),
                            int size = 18,
                            FolderIconSet folderSet = FolderIconSet::Flat,
                            const QString &customColorHex = QString());

    static QPixmap folderPixmap(FolderIconId id,
                                ThemeChoice theme,
                                bool dark,
                                const QString &customName = QString(),
                                int size = 18,
                                qreal dpr = 0.0,
                                FolderIconSet folderSet = FolderIconSet::Flat,
                                const QString &customColorHex = QString());

    static QIcon flagSmallIcon(int size = 12);
    static QIcon repliedSmallIcon(const QColor &color, int size = 12);
    static QIcon envelopeSmallIcon(const QColor &strokeColor, const QColor &fillColor, int size = 18);
    static QIcon searchSmallIcon(const QColor &strokeColor, int size = 12);

    static void clearCache();
};

} // namespace posthutch
