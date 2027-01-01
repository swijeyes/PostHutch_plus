#include "MacWindowChrome.h"

#include <QHash>
#include <QSet>
#include <QStringList>
#include <QWidget>
#include <algorithm>
#include <atomic>
#include <memory>

#ifdef Q_OS_MACOS
#import <AVFoundation/AVFoundation.h>
#import <AppKit/AppKit.h>
#import <Contacts/Contacts.h>
#import <dispatch/dispatch.h>

namespace {
QString cleanVCardString(const QString &raw) {
    QString out;
    out.reserve(raw.size());
    for (const QChar ch : raw) {
        const ushort u = ch.unicode();
        // Strip control characters (except space) and bidi/zero-width spoof chars.
        if (u < 0x20 || (u >= 0x7F && u <= 0x9F) || u == 0x061C ||
            (u >= 0x200B && u <= 0x200F) || (u >= 0x2028 && u <= 0x202E) ||
            u == 0x2060 || (u >= 0x2066 && u <= 0x2069) || u == 0xFEFF) {
            if (u == '\n' || u == '\r' || u == '\t') {
                out.append(QLatin1Char(' '));
            }
            continue;
        }
        out.append(ch);
    }
    return out.trimmed();
}
} // namespace

@interface PosthutchColorPanelTarget : NSObject
+ (instancetype)sharedTarget;
- (void)setCallback:(std::function<void(const QColor &)>)cb;
- (void)changeColor:(id)sender;
@end

@implementation PosthutchColorPanelTarget {
    std::function<void(const QColor &)> _callback;
}

+ (instancetype)sharedTarget {
    static PosthutchColorPanelTarget *instance = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        instance = [[PosthutchColorPanelTarget alloc] init];
    });
    return instance;
}

- (void)setCallback:(std::function<void(const QColor &)>)cb {
    _callback = std::move(cb);
}

- (void)changeColor:(id)sender {
    NSColorPanel *panel = [sender isKindOfClass:[NSColorPanel class]]
                              ? (NSColorPanel *)sender
                              : [NSColorPanel sharedColorPanel];
    NSColor *rgb = [[panel color] colorUsingColorSpace:[NSColorSpace sRGBColorSpace]];
    if (!rgb || !_callback) {
        return;
    }
    const QColor qc = QColor::fromRgbF(
        static_cast<float>([rgb redComponent]),
        static_cast<float>([rgb greenComponent]),
        static_cast<float>([rgb blueComponent]),
        static_cast<float>([rgb alphaComponent]));
    _callback(qc);
}
@end

@interface PosthutchFontPanelTarget : NSObject
+ (instancetype)sharedTarget;
- (void)setCallback:(std::function<void(const QFont &)>)cb;
- (void)setCurrentFont:(NSFont *)font;
- (void)changeFont:(id)sender;
@end

@implementation PosthutchFontPanelTarget {
    std::function<void(const QFont &)> _callback;
    NSFont *m_currentFont;
}

+ (instancetype)sharedTarget {
    static PosthutchFontPanelTarget *instance = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        instance = [[PosthutchFontPanelTarget alloc] init];
    });
    return instance;
}

#if !__has_feature(objc_arc)
- (void)dealloc {
    [m_currentFont release];
    m_currentFont = nil;
    [super dealloc];
}
#endif

- (void)setCallback:(std::function<void(const QFont &)>)cb {
    _callback = std::move(cb);
}

- (void)setCurrentFont:(NSFont *)font {
    if (m_currentFont == font) {
        return;
    }
#if !__has_feature(objc_arc)
    [m_currentFont release];
    m_currentFont = [font retain];
#else
    m_currentFont = font;
#endif
}

- (void)changeFont:(id)sender {
    if (!_callback || !sender) {
        return;
    }
    NSFontManager *fm = [NSFontManager sharedFontManager];
    NSFont *base = m_currentFont ? m_currentFont : [NSFont systemFontOfSize:13.0];
    NSFont *newFont = [sender respondsToSelector:@selector(convertFont:)]
                          ? [sender convertFont:base]
                          : [fm convertFont:base];
    if (!newFont) {
        return;
    }
    [self setCurrentFont:newFont];

    NSString *familyName = [newFont familyName];
    if (!familyName) {
        familyName = [newFont fontName];
    }
    QFont qf(QString::fromNSString(familyName));
    qf.setPointSizeF(static_cast<qreal>([newFont pointSize]));
    const NSFontTraitMask traits = [fm traitsOfFont:newFont];
    qf.setBold((traits & NSBoldFontMask) != 0);
    qf.setItalic((traits & NSItalicFontMask) != 0);
    _callback(qf);
}

@end
#endif

namespace posthutch {

void configureMacWindowChrome(QWidget *window, bool unifiedTitlebar) {
#ifdef Q_OS_MACOS
    if (!window) {
        return;
    }
    NSView *view = reinterpret_cast<NSView *>(window->winId());
    if (!view) {
        return;
    }
    NSWindow *nsWin = [view window];
    if (!nsWin) {
        return;
    }

    if ((nsWin.styleMask & NSWindowStyleMaskFullSizeContentView) == 0) {
        nsWin.styleMask |= NSWindowStyleMaskFullSizeContentView;
    }
    if (!nsWin.titlebarAppearsTransparent) {
        nsWin.titlebarAppearsTransparent = YES;
    }
    if (nsWin.titleVisibility != NSWindowTitleHidden) {
        nsWin.titleVisibility = NSWindowTitleHidden;
    }
    nsWin.movableByWindowBackground = NO;

    if (@available(macOS 11.0, *)) {
        const NSWindowToolbarStyle wanted = unifiedTitlebar ? NSWindowToolbarStyleUnified
                                                            : NSWindowToolbarStyleAutomatic;
        if (nsWin.toolbarStyle != wanted) {
            nsWin.toolbarStyle = wanted;
        }
    }
#else
    Q_UNUSED(window);
    Q_UNUSED(unifiedTitlebar);
#endif
}

void setMacWindowSharpCorners(QWidget *window, bool sharp) {
#ifdef Q_OS_MACOS
    if (!window) {
        return;
    }
    NSView *view = reinterpret_cast<NSView *>(window->winId());
    if (!view) {
        return;
    }
    NSWindow *nsWin = [view window];
    if (!nsWin) {
        return;
    }
    if (sharp) {
        const NSWindowStyleMask wanted = NSWindowStyleMaskBorderless | NSWindowStyleMaskResizable;
        if (nsWin.styleMask != wanted) {
            const NSRect frame = nsWin.frame;
            nsWin.styleMask = wanted;
            [nsWin setFrame:frame display:YES];
        }
        nsWin.hasShadow = YES;
        nsWin.opaque = YES;
    } else {
        const NSWindowStyleMask wanted =
            NSWindowStyleMaskTitled |
            NSWindowStyleMaskClosable |
            NSWindowStyleMaskMiniaturizable |
            NSWindowStyleMaskResizable |
            NSWindowStyleMaskFullSizeContentView;
        if ((nsWin.styleMask & NSWindowStyleMaskTitled) == 0) {
            const NSRect frame = nsWin.frame;
            nsWin.styleMask = wanted;
            [nsWin setFrame:frame display:YES];
        }
        nsWin.titlebarAppearsTransparent = YES;
        nsWin.titleVisibility = NSWindowTitleHidden;
        nsWin.hasShadow = YES;
    }
#else
    Q_UNUSED(window);
    Q_UNUSED(sharp);
#endif
}

void performMacWindowDrag(QWidget *window) {
#ifdef Q_OS_MACOS
    if (!window) {
        return;
    }
    NSView *view = reinterpret_cast<NSView *>(window->winId());
    NSWindow *nsWin = view ? [view window] : nil;
    NSEvent *ev = [NSApp currentEvent];
    if (nsWin && ev) {
        [nsWin performWindowDragWithEvent:ev];
    }
#else
    Q_UNUSED(window);
#endif
}

void attachMacChildWindow(QWidget *parent, QWidget *child) {
#ifdef Q_OS_MACOS
    if (!parent || !child) {
        return;
    }
    NSView *parentView = reinterpret_cast<NSView *>(parent->winId());
    NSView *childView = reinterpret_cast<NSView *>(child->winId());
    NSWindow *parentWin = parentView ? [parentView window] : nil;
    NSWindow *childWin = childView ? [childView window] : nil;
    if (parentWin && childWin && parentWin != childWin) {
        if ([childWin isKindOfClass:[NSPanel class]]) {
            NSPanel *panel = static_cast<NSPanel *>(childWin);
            panel.becomesKeyOnlyIfNeeded = NO;
            panel.floatingPanel = NO;
            panel.hidesOnDeactivate = YES;
        }
        if ([childWin parentWindow] != parentWin) {
            [parentWin addChildWindow:childWin ordered:NSWindowBelow];
        }
    }
#else
    Q_UNUSED(parent);
    Q_UNUSED(child);
#endif
}

void detachMacChildWindow(QWidget *parent, QWidget *child) {
#ifdef Q_OS_MACOS
    if (!parent || !child) {
        return;
    }
    NSView *parentView = reinterpret_cast<NSView *>(parent->winId());
    NSView *childView = reinterpret_cast<NSView *>(child->winId());
    NSWindow *parentWin = parentView ? [parentView window] : nil;
    NSWindow *childWin = childView ? [childView window] : nil;
    if (parentWin && childWin && [childWin parentWindow] == parentWin) {
        [parentWin removeChildWindow:childWin];
    }
#else
    Q_UNUSED(parent);
    Q_UNUSED(child);
#endif
}

QString MacContactEntry::displayFormatted() const {
    const QString trimmedName = name.trimmed();
    const QString trimmedEmail = email.trimmed();
    if (!trimmedName.isEmpty() && QString::compare(trimmedName, trimmedEmail, Qt::CaseInsensitive) != 0) {
        return QStringLiteral("%1 <%2>").arg(trimmedName, trimmedEmail);
    }
    return trimmedEmail;
}

QString macContactsAccessStatus() {
#ifdef Q_OS_MACOS
    const CNAuthorizationStatus status =
        [CNContactStore authorizationStatusForEntityType:CNEntityTypeContacts];
    switch (status) {
    case CNAuthorizationStatusAuthorized:
        return QStringLiteral("Access granted");
    case CNAuthorizationStatusDenied:
        return QStringLiteral("Access denied (enable in System Settings → Privacy & Security → Contacts)");
    case CNAuthorizationStatusRestricted:
        return QStringLiteral("Access restricted");
    case CNAuthorizationStatusNotDetermined:
        return QStringLiteral("Not requested yet");
    default:
        return QStringLiteral("Unknown status");
    }
#else
    return QStringLiteral("Unavailable on this platform");
#endif
}

QPair<QString, QString> MacContactEntry::matchField(const QString &queryLower) const {
    if (queryLower.isEmpty()) {
        return {};
    }
    if (name.toLower().contains(queryLower)) return {QStringLiteral("Name"), name};
    if (email.toLower().contains(queryLower)) return {QStringLiteral("Email"), email};
    if (!nickname.isEmpty() && nickname.toLower().contains(queryLower)) {
        return {QStringLiteral("Nickname"), nickname};
    }
    if (!organization.isEmpty() && organization.toLower().contains(queryLower)) {
        return {QStringLiteral("Company"), organization};
    }
    if (!department.isEmpty() && department.toLower().contains(queryLower)) {
        return {QStringLiteral("Department"), department};
    }
    if (!jobTitle.isEmpty() && jobTitle.toLower().contains(queryLower)) {
        return {QStringLiteral("Job Title"), jobTitle};
    }
    for (const QString &ph : phones) {
        if (ph.toLower().contains(queryLower)) {
            return {QStringLiteral("Phone"), ph};
        }
    }
    for (const QString &ad : addresses) {
        if (ad.toLower().contains(queryLower)) {
            return {QStringLiteral("Address"), ad};
        }
    }
    for (const QString &u : urls) {
        if (u.toLower().contains(queryLower)) {
            return {QStringLiteral("URL"), u};
        }
    }
    for (const QString &sp : socialProfiles) {
        if (sp.toLower().contains(queryLower)) {
            return {QStringLiteral("Social"), sp};
        }
    }
    if (!birthday.isEmpty() && birthday.toLower().contains(queryLower)) {
        return {QStringLiteral("Birthday"), birthday};
    }
    if (!notes.isEmpty() && notes.toLower().contains(queryLower)) {
        return {QStringLiteral("Notes"), notes};
    }
    for (const QString &g : groups) {
        if (g.toLower().contains(queryLower)) {
            return {QStringLiteral("Group"), g};
        }
    }
    if (searchableBlob.contains(queryLower)) {
        return {QStringLiteral("vCard"), name.isEmpty() ? email : name};
    }
    return {};
}

QVector<MacContactEntry> fetchMacContacts(bool promptIfNeeded, QString *statusOut) {
    QVector<MacContactEntry> results;
#ifdef Q_OS_MACOS
    @autoreleasepool {
        CNContactStore *store = [[CNContactStore alloc] init];
        CNAuthorizationStatus status =
            [CNContactStore authorizationStatusForEntityType:CNEntityTypeContacts];

        if (status == CNAuthorizationStatusNotDetermined && promptIfNeeded) {
            auto done = std::make_shared<std::atomic<bool>>(false);
            dispatch_semaphore_t sem = [NSThread isMainThread] ? nullptr : dispatch_semaphore_create(0);

            [store requestAccessForEntityType:CNEntityTypeContacts
                            completionHandler:^(BOOL /*granted*/, NSError * /*error*/) {
                done->store(true, std::memory_order_release);
                if (sem) {
                    dispatch_semaphore_signal(sem);
                }
            }];

            if ([NSThread isMainThread]) {
                NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:30.0];
                while (!done->load(std::memory_order_acquire) &&
                       [deadline timeIntervalSinceNow] > 0.0) {
                    [[NSRunLoop currentRunLoop] runMode:NSDefaultRunLoopMode
                                             beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
                }
            } else if (sem) {
                dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 30LL * NSEC_PER_SEC));
#if !__has_feature(objc_arc)
                dispatch_release(sem);
#endif
            }

            status = [CNContactStore authorizationStatusForEntityType:CNEntityTypeContacts];
        }

        if (status != CNAuthorizationStatusAuthorized) {
            if (statusOut) {
                *statusOut = macContactsAccessStatus();
            }
#if !__has_feature(objc_arc)
            [store release];
#endif
            return results;
        }

        // Map contact identifier -> group names so the Address Book sidebar
        // can filter by real iCloud / On My Mac groups.
        QHash<QString, QStringList> groupsByContactId;
        {
            NSError *grpErr = nil;
            NSArray<CNGroup *> *allGroups = [store groupsMatchingPredicate:nil error:&grpErr];
            for (CNGroup *grp in allGroups) {
                if (!grp || grp.name.length == 0) continue;
                const QString grpName = cleanVCardString(QString::fromNSString(grp.name));
                if (grpName.isEmpty()) continue;
                NSPredicate *pred = [CNContact predicateForContactsInGroupWithIdentifier:grp.identifier];
                NSError *memErr = nil;
                NSArray<CNContact *> *members = [store unifiedContactsMatchingPredicate:pred
                                                                            keysToFetch:@[ CNContactIdentifierKey ]
                                                                                  error:&memErr];
                for (CNContact *m in members) {
                    if (!m || m.identifier.length == 0) continue;
                    const QString cid = QString::fromNSString(m.identifier);
                    QStringList &list = groupsByContactId[cid];
                    if (!list.contains(grpName)) {
                        list.push_back(grpName);
                    }
                }
            }
        }

        NSMutableArray<id<CNKeyDescriptor>> *keys = [NSMutableArray arrayWithArray:@[
            CNContactIdentifierKey,
            CNContactNamePrefixKey,
            CNContactGivenNameKey,
            CNContactMiddleNameKey,
            CNContactFamilyNameKey,
            CNContactPreviousFamilyNameKey,
            CNContactNameSuffixKey,
            CNContactNicknameKey,
            CNContactPhoneticGivenNameKey,
            CNContactPhoneticMiddleNameKey,
            CNContactPhoneticFamilyNameKey,
            CNContactOrganizationNameKey,
            CNContactDepartmentNameKey,
            CNContactJobTitleKey,
            CNContactEmailAddressesKey,
            CNContactPhoneNumbersKey,
            CNContactPostalAddressesKey,
            CNContactUrlAddressesKey,
            CNContactSocialProfilesKey,
            CNContactInstantMessageAddressesKey,
            CNContactBirthdayKey,
            CNContactThumbnailImageDataKey,
        ]];

        // Attempt full fetch with CNContactNoteKey first; if macOS denies the
        // notes entitlement on an ad-hoc build, fall back cleanly without notes.
        auto enumerateWithKeys = [&](NSArray<id<CNKeyDescriptor>> *fetchKeys, bool includeNotes, NSError **outErr) -> BOOL {
            CNContactFetchRequest *request = [[CNContactFetchRequest alloc] initWithKeysToFetch:fetchKeys];
            QVector<MacContactEntry> *resultsPtr = &results;
            const BOOL ok = [store enumerateContactsWithFetchRequest:request
                                                               error:outErr
                                                          usingBlock:^(CNContact *contact, BOOL * /*stop*/) {
                if (!contact || contact.emailAddresses.count == 0) {
                    return;
                }

                const QString identifier = contact.identifier ? QString::fromNSString(contact.identifier) : QString();
                QStringList nameParts;
                if (contact.namePrefix.length > 0) nameParts.push_back(cleanVCardString(QString::fromNSString(contact.namePrefix)));
                if (contact.givenName.length > 0) nameParts.push_back(cleanVCardString(QString::fromNSString(contact.givenName)));
                if (contact.middleName.length > 0) nameParts.push_back(cleanVCardString(QString::fromNSString(contact.middleName)));
                if (contact.familyName.length > 0) nameParts.push_back(cleanVCardString(QString::fromNSString(contact.familyName)));
                if (contact.nameSuffix.length > 0) nameParts.push_back(cleanVCardString(QString::fromNSString(contact.nameSuffix)));
                nameParts.removeAll(QString());
                QString displayName = nameParts.join(QLatin1Char(' '));

                const QString org = contact.organizationName.length > 0
                                        ? cleanVCardString(QString::fromNSString(contact.organizationName))
                                        : QString();
                if (displayName.isEmpty() && !org.isEmpty()) {
                    displayName = org;
                }

                const QString nickname = contact.nickname.length > 0
                                             ? cleanVCardString(QString::fromNSString(contact.nickname))
                                             : QString();
                const QString dept = contact.departmentName.length > 0
                                         ? cleanVCardString(QString::fromNSString(contact.departmentName))
                                         : QString();
                const QString title = contact.jobTitle.length > 0
                                          ? cleanVCardString(QString::fromNSString(contact.jobTitle))
                                          : QString();

                QStringList phones;
                for (CNLabeledValue<CNPhoneNumber *> *lv in contact.phoneNumbers) {
                    if (lv.value.stringValue.length > 0) {
                        phones.push_back(cleanVCardString(QString::fromNSString(lv.value.stringValue)));
                    }
                }

                QStringList addresses;
                for (CNLabeledValue<CNPostalAddress *> *lv in contact.postalAddresses) {
                    CNPostalAddress *pa = lv.value;
                    if (!pa) continue;
                    QStringList parts;
                    if (pa.street.length > 0) parts.push_back(cleanVCardString(QString::fromNSString(pa.street)));
                    if (pa.city.length > 0) parts.push_back(cleanVCardString(QString::fromNSString(pa.city)));
                    if (pa.state.length > 0) parts.push_back(cleanVCardString(QString::fromNSString(pa.state)));
                    if (pa.postalCode.length > 0) parts.push_back(cleanVCardString(QString::fromNSString(pa.postalCode)));
                    if (pa.country.length > 0) parts.push_back(cleanVCardString(QString::fromNSString(pa.country)));
                    parts.removeAll(QString());
                    if (!parts.isEmpty()) {
                        addresses.push_back(parts.join(QStringLiteral(", ")));
                    }
                }

                QStringList urls;
                for (CNLabeledValue<NSString *> *lv in contact.urlAddresses) {
                    if (lv.value.length > 0) {
                        urls.push_back(cleanVCardString(QString::fromNSString(lv.value)));
                    }
                }

                QStringList social;
                for (CNLabeledValue<CNSocialProfile *> *lv in contact.socialProfiles) {
                    CNSocialProfile *sp = lv.value;
                    if (!sp) continue;
                    QStringList spParts;
                    if (sp.service.length > 0) spParts.push_back(cleanVCardString(QString::fromNSString(sp.service)));
                    if (sp.username.length > 0) spParts.push_back(cleanVCardString(QString::fromNSString(sp.username)));
                    if (!spParts.isEmpty()) social.push_back(spParts.join(QStringLiteral(": ")));
                }
                for (CNLabeledValue<CNInstantMessageAddress *> *lv in contact.instantMessageAddresses) {
                    CNInstantMessageAddress *im = lv.value;
                    if (!im) continue;
                    QStringList imParts;
                    if (im.service.length > 0) imParts.push_back(cleanVCardString(QString::fromNSString(im.service)));
                    if (im.username.length > 0) imParts.push_back(cleanVCardString(QString::fromNSString(im.username)));
                    if (!imParts.isEmpty()) social.push_back(imParts.join(QStringLiteral(": ")));
                }

                QString birthday;
                if (contact.birthday) {
                    const NSInteger y = contact.birthday.year;
                    const NSInteger m = contact.birthday.month;
                    const NSInteger d = contact.birthday.day;
                    if (m > 0 && d > 0) {
                        birthday = (y > 0 && y < 10000)
                                       ? QStringLiteral("%1-%2-%3").arg(y, 4, 10, QLatin1Char('0')).arg(m, 2, 10, QLatin1Char('0')).arg(d, 2, 10, QLatin1Char('0'))
                                       : QStringLiteral("%1-%2").arg(m, 2, 10, QLatin1Char('0')).arg(d, 2, 10, QLatin1Char('0'));
                    }
                }

                QString notes;
                if (includeNotes && [contact isKeyAvailable:CNContactNoteKey] && contact.note.length > 0) {
                    notes = cleanVCardString(QString::fromNSString(contact.note));
                }

                QByteArray thumb;
                if (contact.thumbnailImageData && contact.thumbnailImageData.length > 0) {
                    thumb = QByteArray(
                        static_cast<const char *>(contact.thumbnailImageData.bytes),
                        static_cast<qsizetype>(contact.thumbnailImageData.length));
                }

                QStringList extraBlob;
                if (contact.previousFamilyName.length > 0) extraBlob.push_back(cleanVCardString(QString::fromNSString(contact.previousFamilyName)));
                if (contact.phoneticGivenName.length > 0) extraBlob.push_back(cleanVCardString(QString::fromNSString(contact.phoneticGivenName)));
                if (contact.phoneticMiddleName.length > 0) extraBlob.push_back(cleanVCardString(QString::fromNSString(contact.phoneticMiddleName)));
                if (contact.phoneticFamilyName.length > 0) extraBlob.push_back(cleanVCardString(QString::fromNSString(contact.phoneticFamilyName)));

                const QStringList grpList = groupsByContactId.value(identifier);

                for (CNLabeledValue<NSString *> *labeled in contact.emailAddresses) {
                    NSString *nsEmail = labeled.value;
                    if (!nsEmail || nsEmail.length == 0) continue;
                    const QString email = cleanVCardString(QString::fromNSString(nsEmail));
                    if (email.isEmpty()) continue;

                    QString lbl;
                    if (labeled.label.length > 0) {
                        NSString *loc = [CNLabeledValue localizedStringForLabel:labeled.label];
                        if (loc.length > 0) {
                            lbl = cleanVCardString(QString::fromNSString(loc));
                        }
                    }

                    MacContactEntry entry;
                    entry.identifier = identifier;
                    entry.name = displayName;
                    entry.nickname = nickname;
                    entry.organization = org;
                    entry.department = dept;
                    entry.jobTitle = title;
                    entry.email = email;
                    entry.emailLabel = lbl;
                    entry.phones = phones;
                    entry.addresses = addresses;
                    entry.urls = urls;
                    entry.socialProfiles = social;
                    entry.birthday = birthday;
                    entry.notes = notes;
                    entry.groups = grpList;
                    entry.thumbnailPng = thumb;

                    QStringList blobParts;
                    blobParts << entry.name << entry.email << entry.nickname << entry.organization
                              << entry.department << entry.jobTitle << entry.birthday << entry.notes;
                    blobParts << entry.phones << entry.addresses << entry.urls << entry.socialProfiles
                              << entry.groups << extraBlob;
                    entry.searchableBlob = blobParts.join(QLatin1Char(' ')).toLower();
                    resultsPtr->push_back(std::move(entry));
                }
            }];
#if !__has_feature(objc_arc)
            [request release];
#endif
            return ok;
        };

        NSError *error = nil;
        NSMutableArray<id<CNKeyDescriptor>> *keysWithNotes = [keys mutableCopy];
        [keysWithNotes addObject:CNContactNoteKey];
        BOOL ok = NO;
        @try {
            ok = enumerateWithKeys(keysWithNotes, true, &error);
        } @catch (NSException *) {
            ok = NO;
        }
        if (!ok) {
            results.clear();
            error = nil;
            ok = enumerateWithKeys(keys, false, &error);
        }
#if !__has_feature(objc_arc)
        [keysWithNotes release];
#endif

        std::sort(results.begin(), results.end(), [](const MacContactEntry &a, const MacContactEntry &b) {
            const QString ka = a.name.isEmpty() ? a.email : a.name;
            const QString kb = b.name.isEmpty() ? b.email : b.name;
            const int cmp = QString::compare(ka, kb, Qt::CaseInsensitive);
            if (cmp != 0) {
                return cmp < 0;
            }
            return QString::compare(a.email, b.email, Qt::CaseInsensitive) < 0;
        });

        if (statusOut) {
            if (!ok && error) {
                *statusOut = QStringLiteral("Address Book error: %1")
                                 .arg(QString::fromNSString([error localizedDescription]));
            } else {
                *statusOut = results.size() == 1
                                 ? QStringLiteral("Access granted (1 contact)")
                                 : QStringLiteral("Access granted (%1 contacts)").arg(results.size());
            }
        }

#if !__has_feature(objc_arc)
        [store release];
#endif
    }
#else
    Q_UNUSED(promptIfNeeded);
    if (statusOut) {
        *statusOut = macContactsAccessStatus();
    }
#endif
    return results;
}

void showMacFontPanel(const QFont &initialFont, std::function<void(const QFont &)> onFontChanged) {
#ifdef Q_OS_MACOS
    PosthutchFontPanelTarget *target = [PosthutchFontPanelTarget sharedTarget];
    [target setCallback:std::move(onFontChanged)];

    NSFontManager *fm = [NSFontManager sharedFontManager];
    [fm setTarget:target];
    [fm setAction:@selector(changeFont:)];

    const CGFloat ptSize = initialFont.pointSizeF() > 0.0
                               ? static_cast<CGFloat>(initialFont.pointSizeF())
                               : 13.0;
    NSString *nsFamily = initialFont.family().toNSString();
    NSFont *nsFont = nsFamily.length > 0 ? [NSFont fontWithName:nsFamily size:ptSize] : nil;
    if (!nsFont && nsFamily.length > 0) {
        const NSFontTraitMask wantedTraits =
            (initialFont.bold() ? NSBoldFontMask : 0) |
            (initialFont.italic() ? NSItalicFontMask : 0);
        nsFont = [fm fontWithFamily:nsFamily
                             traits:wantedTraits
                             weight:initialFont.bold() ? 9 : 5
                               size:ptSize];
    }
    if (!nsFont) {
        nsFont = initialFont.bold() ? [NSFont boldSystemFontOfSize:ptSize]
                                    : [NSFont systemFontOfSize:ptSize];
    } else {
        if (initialFont.bold()) {
            nsFont = [fm convertFont:nsFont toHaveTrait:NSBoldFontMask];
        }
        if (initialFont.italic()) {
            nsFont = [fm convertFont:nsFont toHaveTrait:NSItalicFontMask];
        }
    }

    [target setCurrentFont:nsFont];
    fm.target = target;
    [fm setSelectedFont:nsFont isMultiple:NO];
    [fm orderFrontFontPanel:nil];
    [[NSFontPanel sharedFontPanel] orderFront:nil];
#else
    Q_UNUSED(initialFont);
    Q_UNUSED(onFontChanged);
#endif
}

bool closeMacFontPanelIfOpen() {
#ifdef Q_OS_MACOS
    if ([NSFontPanel sharedFontPanelExists]) {
        NSFontPanel *panel = [NSFontPanel sharedFontPanel];
        if (panel && [panel isVisible]) {
            [panel orderOut:nil];
            return true;
        }
    }
#endif
    return false;
}

void showMacColorPanel(const QColor &initialColor, std::function<void(const QColor &)> onColorChanged) {
#ifdef Q_OS_MACOS
    @autoreleasepool {
        PosthutchColorPanelTarget *target = [PosthutchColorPanelTarget sharedTarget];
        [target setCallback:std::move(onColorChanged)];

        NSColorPanel *panel = [NSColorPanel sharedColorPanel];
        [panel setShowsAlpha:NO];
        if (initialColor.isValid()) {
            NSColor *nsCol = [NSColor colorWithSRGBRed:initialColor.redF()
                                                 green:initialColor.greenF()
                                                  blue:initialColor.blueF()
                                                 alpha:1.0];
            [panel setColor:nsCol];
        }
        [panel setTarget:target];
        [panel setAction:@selector(changeColor:)];
        [panel orderFront:nil];
    }
#else
    Q_UNUSED(initialColor);
    Q_UNUSED(onColorChanged);
#endif
}

void showMacSpellingPanel() {
#ifdef Q_OS_MACOS
    @autoreleasepool {
        NSPanel *sp = [[NSSpellChecker sharedSpellChecker] spellingPanel];
        if (sp) {
            [sp orderFront:nil];
        }
    }
#endif
}

bool applyMacQuarantineToFile(const QString &filePath, QString *errOut) {
#ifdef Q_OS_MACOS
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithPath:filePath.toNSString()];
        if (!url) {
            if (errOut) *errOut = QStringLiteral("Invalid file URL.");
            return false;
        }
        NSDictionary *props = @{
            (NSString *)kLSQuarantineAgentNameKey : @"Posthutch+",
            (NSString *)kLSQuarantineTypeKey : (NSString *)kLSQuarantineTypeOtherAttachment,
        };
        NSError *error = nil;
        const BOOL ok = [url setResourceValue:props
                                       forKey:NSURLQuarantinePropertiesKey
                                        error:&error];
        if (!ok && errOut) {
            *errOut = error ? QString::fromNSString([error localizedDescription])
                            : QStringLiteral("Failed to set macOS quarantine attribute.");
        }
        return ok == YES;
    }
#else
    Q_UNUSED(filePath);
    Q_UNUSED(errOut);
    return true;
#endif
}

bool isValidPdfMagic(const QByteArray &bytes) {
    const qsizetype limit = qMin<qsizetype>(bytes.size(), 1024);
    return bytes.left(limit).contains("%PDF-");
}

} // namespace posthutch

#ifdef Q_OS_MACOS
@interface PosthutchAddressBookPanelController : NSObject <NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate>
+ (instancetype)sharedController;
- (void)showWithCallback:(std::function<void(const QString &, const QString &, const QString &)>)cb;
- (void)reloadContactsPrompting:(BOOL)prompt;
@end

@implementation PosthutchAddressBookPanelController {
    NSPanel *_panel;
    NSTableView *_groupsTable;
    NSTableView *_contactsTable;
    NSSearchField *_searchField;
    NSTextView *_inspectorText;
    NSTextField *_statusLabel;
    QVector<posthutch::MacContactEntry> _allContacts;
    QVector<int> _filteredIndices;
    QStringList _groupNames;
    QString _selectedGroup;
    QString _searchQueryLower;
    std::function<void(const QString &, const QString &, const QString &)> _callback;
    id _storeObserver;
}

+ (instancetype)sharedController {
    static PosthutchAddressBookPanelController *instance = nil;
    static dispatch_once_t onceToken;
    dispatch_once(&onceToken, ^{
        instance = [[PosthutchAddressBookPanelController alloc] init];
    });
    return instance;
}

- (instancetype)init {
    self = [super init];
    if (self) {
        _selectedGroup = QStringLiteral("All Contacts");
        [self buildPanel];
        PosthutchAddressBookPanelController *unsafeSelf = self;
        _storeObserver = [[NSNotificationCenter defaultCenter]
            addObserverForName:CNContactStoreDidChangeNotification
                        object:nil
                         queue:[NSOperationQueue mainQueue]
                    usingBlock:^(NSNotification *) {
                        [unsafeSelf reloadContactsPrompting:NO];
                    }];
    }
    return self;
}

- (void)buildPanel {
    NSRect frame = NSMakeRect(0, 0, 780, 500);
    _panel = [[NSPanel alloc]
        initWithContentRect:frame
                  styleMask:(NSWindowStyleMaskTitled |
                             NSWindowStyleMaskClosable |
                             NSWindowStyleMaskResizable |
                             NSWindowStyleMaskUtilityWindow)
                    backing:NSBackingStoreBuffered
                      defer:NO];
    [_panel setTitle:@"Address Book"];
    [_panel setFloatingPanel:YES];
    [_panel setBecomesKeyOnlyIfNeeded:NO];
    [_panel setReleasedWhenClosed:NO];
    [_panel setMinSize:NSMakeSize(620, 380)];
    [_panel center];

    NSVisualEffectView *root = [[NSVisualEffectView alloc] initWithFrame:frame];
    root.material = NSVisualEffectMaterialWindowBackground;
    root.blendingMode = NSVisualEffectBlendingModeBehindWindow;
    root.state = NSVisualEffectStateFollowsWindowActiveState;
    root.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    [_panel setContentView:root];

    // Top search bar
    _searchField = [[NSSearchField alloc] initWithFrame:NSMakeRect(16, frame.size.height - 40, frame.size.width - 32, 26)];
    _searchField.placeholderString = @"Search Address Book (name, email, company, department, phone, city, notes…)";
    _searchField.autoresizingMask = NSViewWidthSizable | NSViewMinYMargin;
    _searchField.delegate = self;
    _searchField.target = self;
    _searchField.action = @selector(searchChanged:);
    [root addSubview:_searchField];

    // Main 3-column split area
    CGFloat topY = frame.size.height - 50;
    CGFloat botY = 46;
    CGFloat midH = topY - botY;

    NSSplitView *split = [[NSSplitView alloc] initWithFrame:NSMakeRect(0, botY, frame.size.width, midH)];
    split.vertical = YES;
    split.dividerStyle = NSSplitViewDividerStyleThin;
    split.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;

    // 1) Groups sidebar
    NSScrollView *grpScroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0, 0, 165, midH)];
    grpScroll.hasVerticalScroller = YES;
    grpScroll.borderType = NSNoBorder;
    _groupsTable = [[NSTableView alloc] initWithFrame:grpScroll.bounds];
    _groupsTable.headerView = nil;
    _groupsTable.rowHeight = 24;
    _groupsTable.style = NSTableViewStyleSourceList;
    NSTableColumn *grpCol = [[NSTableColumn alloc] initWithIdentifier:@"group"];
    grpCol.width = 150;
    [_groupsTable addTableColumn:grpCol];
    _groupsTable.dataSource = self;
    _groupsTable.delegate = self;
    grpScroll.documentView = _groupsTable;

    // 2) Contacts list
    NSScrollView *listScroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0, 0, 355, midH)];
    listScroll.hasVerticalScroller = YES;
    listScroll.borderType = NSNoBorder;
    _contactsTable = [[NSTableView alloc] initWithFrame:listScroll.bounds];
    _contactsTable.headerView = nil;
    _contactsTable.rowHeight = 52;
    _contactsTable.usesAlternatingRowBackgroundColors = NO;
    NSTableColumn *ctCol = [[NSTableColumn alloc] initWithIdentifier:@"contact"];
    ctCol.width = 340;
    [_contactsTable addTableColumn:ctCol];
    _contactsTable.dataSource = self;
    _contactsTable.delegate = self;
    _contactsTable.target = self;
    _contactsTable.doubleAction = @selector(onDoubleClickContact:);
    listScroll.documentView = _contactsTable;

    // 3) vCard Inspector
    NSScrollView *inspScroll = [[NSScrollView alloc] initWithFrame:NSMakeRect(0, 0, 258, midH)];
    inspScroll.hasVerticalScroller = YES;
    inspScroll.borderType = NSNoBorder;
    _inspectorText = [[NSTextView alloc] initWithFrame:inspScroll.bounds];
    _inspectorText.editable = NO;
    _inspectorText.selectable = YES;
    _inspectorText.drawsBackground = NO;
    _inspectorText.textContainerInset = NSMakeSize(12, 12);
    _inspectorText.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable;
    inspScroll.documentView = _inspectorText;

    [split addArrangedSubview:grpScroll];
    [split addArrangedSubview:listScroll];
    [split addArrangedSubview:inspScroll];
    [split setPosition:165 ofDividerAtIndex:0];
    [split setPosition:520 ofDividerAtIndex:1];
    [root addSubview:split];

    // Bottom action bar
    _statusLabel = [NSTextField labelWithString:@""];
    _statusLabel.frame = NSMakeRect(14, 13, 280, 18);
    _statusLabel.font = [NSFont systemFontOfSize:11];
    _statusLabel.textColor = [NSColor secondaryLabelColor];
    _statusLabel.autoresizingMask = NSViewMaxXMargin | NSViewMaxYMargin;
    [root addSubview:_statusLabel];

    NSButton *openBtn = [NSButton buttonWithTitle:@"Open in Address Book" target:self action:@selector(onOpenInContacts:)];
    openBtn.bezelStyle = NSBezelStyleRounded;
    openBtn.frame = NSMakeRect(frame.size.width - 376, 9, 132, 28);
    openBtn.autoresizingMask = NSViewMinXMargin | NSViewMaxYMargin;
    [root addSubview:openBtn];

    NSButton *bccBtn = [NSButton buttonWithTitle:@"+ Bcc" target:self action:@selector(onAddBcc:)];
    bccBtn.bezelStyle = NSBezelStyleRounded;
    bccBtn.frame = NSMakeRect(frame.size.width - 234, 9, 70, 28);
    bccBtn.autoresizingMask = NSViewMinXMargin | NSViewMaxYMargin;
    [root addSubview:bccBtn];

    NSButton *ccBtn = [NSButton buttonWithTitle:@"+ Cc" target:self action:@selector(onAddCc:)];
    ccBtn.bezelStyle = NSBezelStyleRounded;
    ccBtn.frame = NSMakeRect(frame.size.width - 158, 9, 68, 28);
    ccBtn.autoresizingMask = NSViewMinXMargin | NSViewMaxYMargin;
    [root addSubview:ccBtn];

    NSButton *toBtn = [NSButton buttonWithTitle:@"+ To" target:self action:@selector(onAddTo:)];
    toBtn.bezelStyle = NSBezelStyleRounded;
    toBtn.keyEquivalent = @"\r";
    toBtn.frame = NSMakeRect(frame.size.width - 84, 9, 70, 28);
    toBtn.autoresizingMask = NSViewMinXMargin | NSViewMaxYMargin;
    [root addSubview:toBtn];
}

- (void)showWithCallback:(std::function<void(const QString &, const QString &, const QString &)>)cb {
    _callback = std::move(cb);
    [self reloadContactsPrompting:YES];
    [_panel makeKeyAndOrderFront:nil];
    [_panel makeFirstResponder:_searchField];
}

- (void)reloadContactsPrompting:(BOOL)prompt {
    QString status;
    _allContacts = posthutch::fetchMacContacts(prompt == YES, &status);

    QSet<QString> uniqueGroups;
    for (const auto &c : _allContacts) {
        for (const QString &g : c.groups) {
            uniqueGroups.insert(g);
        }
    }
    QStringList sortedGroups = uniqueGroups.values();
    std::sort(sortedGroups.begin(), sortedGroups.end(), [](const QString &a, const QString &b) {
        return QString::compare(a, b, Qt::CaseInsensitive) < 0;
    });
    _groupNames.clear();
    _groupNames.push_back(QStringLiteral("All Contacts"));
    _groupNames.append(sortedGroups);

    if (!_groupNames.contains(_selectedGroup)) {
        _selectedGroup = QStringLiteral("All Contacts");
    }

    [_statusLabel setStringValue:status.toNSString()];
    [_groupsTable reloadData];
    const qsizetype gIdx = _groupNames.indexOf(_selectedGroup);
    if (gIdx >= 0) {
        [_groupsTable selectRowIndexes:[NSIndexSet indexSetWithIndex:static_cast<NSUInteger>(gIdx)]
                  byExtendingSelection:NO];
    }
    [self applyFilter];
}

- (void)applyFilter {
    _filteredIndices.clear();
    const bool allGroups = (_selectedGroup == QLatin1String("All Contacts"));
    for (int i = 0; i < _allContacts.size(); ++i) {
        const auto &c = _allContacts.at(i);
        if (!allGroups && !c.groups.contains(_selectedGroup)) {
            continue;
        }
        if (!_searchQueryLower.isEmpty() && !c.searchableBlob.contains(_searchQueryLower)) {
            continue;
        }
        _filteredIndices.push_back(i);
    }
    [_contactsTable reloadData];
    if (!_filteredIndices.isEmpty()) {
        [_contactsTable selectRowIndexes:[NSIndexSet indexSetWithIndex:0] byExtendingSelection:NO];
    }
    [self updateInspector];
}

- (void)controlTextDidChange:(NSNotification *)notification {
    if (notification.object == _searchField) {
        _searchQueryLower = QString::fromNSString(_searchField.stringValue).trimmed().toLower();
        [self applyFilter];
    }
}

- (void)searchChanged:(id)sender {
    Q_UNUSED(sender);
    _searchQueryLower = QString::fromNSString(_searchField.stringValue).trimmed().toLower();
    [self applyFilter];
}

- (const posthutch::MacContactEntry *)selectedContact {
    const NSInteger row = [_contactsTable selectedRow];
    if (row < 0 || row >= _filteredIndices.size()) {
        return nullptr;
    }
    return &_allContacts.at(_filteredIndices.at(static_cast<int>(row)));
}

- (void)updateInspector {
    const auto *c = [self selectedContact];
    if (!c) {
        [_inspectorText setString:_allContacts.isEmpty()
                                      ? @"No Address Book entries available.\n\nGrant Contacts access in System Settings → Privacy & Security → Contacts."
                                      : @"Select a contact to view vCard details."];
        return;
    }

    NSMutableAttributedString *doc = [[NSMutableAttributedString alloc] init];
    NSDictionary *titleAttrs = @{
        NSFontAttributeName : [NSFont boldSystemFontOfSize:15],
        NSForegroundColorAttributeName : [NSColor labelColor],
    };
    NSDictionary *subAttrs = @{
        NSFontAttributeName : [NSFont systemFontOfSize:12],
        NSForegroundColorAttributeName : [NSColor secondaryLabelColor],
    };
    NSDictionary *hdrAttrs = @{
        NSFontAttributeName : [NSFont boldSystemFontOfSize:10.5],
        NSForegroundColorAttributeName : [NSColor tertiaryLabelColor],
    };
    NSDictionary *valAttrs = @{
        NSFontAttributeName : [NSFont systemFontOfSize:12],
        NSForegroundColorAttributeName : [NSColor labelColor],
    };

    auto appendLine = [&](const QString &text, NSDictionary *attrs) {
        NSAttributedString *s = [[NSAttributedString alloc] initWithString:(text + QLatin1Char('\n')).toNSString()
                                                                attributes:attrs];
        [doc appendAttributedString:s];
    };

    appendLine(c->name.isEmpty() ? c->email : c->name, titleAttrs);
    QStringList roleParts;
    if (!c->jobTitle.isEmpty()) roleParts << c->jobTitle;
    if (!c->department.isEmpty()) roleParts << c->department;
    if (!c->organization.isEmpty()) roleParts << c->organization;
    if (!roleParts.isEmpty()) {
        appendLine(roleParts.join(QStringLiteral(" · ")), subAttrs);
    }
    appendLine(QString(), subAttrs);

    appendLine(c->emailLabel.isEmpty() ? QStringLiteral("EMAIL") : QStringLiteral("EMAIL (%1)").arg(c->emailLabel.toUpper()), hdrAttrs);
    appendLine(c->email, valAttrs);

    if (!c->nickname.isEmpty()) {
        appendLine(QStringLiteral("\nNICKNAME"), hdrAttrs);
        appendLine(c->nickname, valAttrs);
    }
    if (!c->phones.isEmpty()) {
        appendLine(QStringLiteral("\nPHONE"), hdrAttrs);
        for (const QString &p : c->phones) appendLine(p, valAttrs);
    }
    if (!c->addresses.isEmpty()) {
        appendLine(QStringLiteral("\nADDRESS"), hdrAttrs);
        for (const QString &a : c->addresses) appendLine(a, valAttrs);
    }
    if (!c->urls.isEmpty()) {
        appendLine(QStringLiteral("\nURL"), hdrAttrs);
        for (const QString &u : c->urls) appendLine(u, valAttrs);
    }
    if (!c->socialProfiles.isEmpty()) {
        appendLine(QStringLiteral("\nSOCIAL / IM"), hdrAttrs);
        for (const QString &sp : c->socialProfiles) appendLine(sp, valAttrs);
    }
    if (!c->birthday.isEmpty()) {
        appendLine(QStringLiteral("\nBIRTHDAY"), hdrAttrs);
        appendLine(c->birthday, valAttrs);
    }
    if (!c->groups.isEmpty()) {
        appendLine(QStringLiteral("\nGROUPS"), hdrAttrs);
        appendLine(c->groups.join(QStringLiteral(", ")), valAttrs);
    }
    if (!c->notes.isEmpty()) {
        appendLine(QStringLiteral("\nNOTES"), hdrAttrs);
        appendLine(c->notes, valAttrs);
    }

    [[_inspectorText textStorage] setAttributedString:doc];
}

- (void)emitSelectedForField:(const QString &)field {
    const auto *c = [self selectedContact];
    if (c && _callback) {
        _callback(field, c->name, c->email);
    }
}

- (void)onAddTo:(id)sender { Q_UNUSED(sender); [self emitSelectedForField:QStringLiteral("to")]; }
- (void)onAddCc:(id)sender { Q_UNUSED(sender); [self emitSelectedForField:QStringLiteral("cc")]; }
- (void)onAddBcc:(id)sender { Q_UNUSED(sender); [self emitSelectedForField:QStringLiteral("bcc")]; }
- (void)onDoubleClickContact:(id)sender { Q_UNUSED(sender); [self emitSelectedForField:QStringLiteral("to")]; }

- (void)onOpenInContacts:(id)sender {
    Q_UNUSED(sender);
    const auto *c = [self selectedContact];
    if (c && !c->identifier.isEmpty()) {
        NSURL *u = [NSURL URLWithString:QStringLiteral("addressbook://%1").arg(c->identifier).toNSString()];
        if (u && [[NSWorkspace sharedWorkspace] openURL:u]) {
            return;
        }
    }
    NSURL *appUrl = [[NSWorkspace sharedWorkspace] URLForApplicationWithBundleIdentifier:@"com.apple.AddressBook"];
    if (appUrl) {
        [[NSWorkspace sharedWorkspace] openApplicationAtURL:appUrl
                                              configuration:[NSWorkspaceOpenConfiguration configuration]
                                          completionHandler:nil];
    }
}

- (NSInteger)numberOfRowsInTableView:(NSTableView *)tableView {
    if (tableView == _groupsTable) {
        return static_cast<NSInteger>(_groupNames.size());
    }
    return static_cast<NSInteger>(_filteredIndices.size());
}

- (NSView *)tableView:(NSTableView *)tableView viewForTableColumn:(NSTableColumn *)tableColumn row:(NSInteger)row {
    Q_UNUSED(tableColumn);
    if (tableView == _groupsTable) {
        NSTableCellView *cell = [tableView makeViewWithIdentifier:@"GroupCell" owner:self];
        if (!cell) {
            cell = [[NSTableCellView alloc] initWithFrame:NSMakeRect(0, 0, 150, 22)];
            cell.identifier = @"GroupCell";
            NSTextField *tf = [NSTextField labelWithString:@""];
            tf.frame = NSMakeRect(6, 2, 138, 18);
            tf.font = [NSFont systemFontOfSize:12.5];
            tf.lineBreakMode = NSLineBreakByTruncatingTail;
            tf.autoresizingMask = NSViewWidthSizable;
            [cell addSubview:tf];
            cell.textField = tf;
        }
        cell.textField.stringValue = _groupNames.at(static_cast<int>(row)).toNSString();
        return cell;
    }

    const auto &c = _allContacts.at(_filteredIndices.at(static_cast<int>(row)));
    NSTableCellView *cell = [tableView makeViewWithIdentifier:@"ContactCell" owner:self];
    if (!cell) {
        cell = [[NSTableCellView alloc] initWithFrame:NSMakeRect(0, 0, 340, 50)];
        cell.identifier = @"ContactCell";

        NSImageView *avatar = [[NSImageView alloc] initWithFrame:NSMakeRect(8, 9, 32, 32)];
        avatar.wantsLayer = YES;
        avatar.layer.cornerRadius = 16;
        avatar.layer.masksToBounds = YES;
        avatar.imageScaling = NSImageScaleProportionallyUpOrDown;
        avatar.tag = 101;
        [cell addSubview:avatar];

        NSTextField *nameLbl = [NSTextField labelWithString:@""];
        nameLbl.frame = NSMakeRect(48, 28, 284, 17);
        nameLbl.font = [NSFont systemFontOfSize:13 weight:NSFontWeightSemibold];
        nameLbl.lineBreakMode = NSLineBreakByTruncatingTail;
        nameLbl.autoresizingMask = NSViewWidthSizable;
        nameLbl.tag = 102;
        [cell addSubview:nameLbl];

        NSTextField *subLbl = [NSTextField labelWithString:@""];
        subLbl.frame = NSMakeRect(48, 13, 284, 14);
        subLbl.font = [NSFont systemFontOfSize:11];
        subLbl.textColor = [NSColor secondaryLabelColor];
        subLbl.lineBreakMode = NSLineBreakByTruncatingTail;
        subLbl.autoresizingMask = NSViewWidthSizable;
        subLbl.tag = 103;
        [cell addSubview:subLbl];

        NSTextField *matchLbl = [NSTextField labelWithString:@""];
        matchLbl.frame = NSMakeRect(48, 1, 284, 12);
        matchLbl.font = [NSFont systemFontOfSize:10 weight:NSFontWeightMedium];
        matchLbl.textColor = [NSColor controlAccentColor];
        matchLbl.lineBreakMode = NSLineBreakByTruncatingTail;
        matchLbl.autoresizingMask = NSViewWidthSizable;
        matchLbl.tag = 104;
        [cell addSubview:matchLbl];
    }

    NSImageView *avatar = [cell viewWithTag:101];
    NSTextField *nameLbl = [cell viewWithTag:102];
    NSTextField *subLbl = [cell viewWithTag:103];
    NSTextField *matchLbl = [cell viewWithTag:104];

    if (!c.thumbnailPng.isEmpty()) {
        NSData *imgData = [NSData dataWithBytes:c.thumbnailPng.constData() length:static_cast<NSUInteger>(c.thumbnailPng.size())];
        avatar.image = [[NSImage alloc] initWithData:imgData];
    } else {
        avatar.image = [NSImage imageWithSystemSymbolName:@"person.crop.circle.fill"
                                 accessibilityDescription:@"Contact"];
    }

    QString headline = c.name.isEmpty() ? c.email : c.name;
    if (!c.organization.isEmpty() && c.organization != headline) {
        headline += QStringLiteral(" · ") + c.organization;
    }
    nameLbl.stringValue = headline.toNSString();

    QString sub = c.email;
    if (!c.emailLabel.isEmpty()) {
        sub += QStringLiteral(" (%1)").arg(c.emailLabel);
    }
    subLbl.stringValue = sub.toNSString();

    QString matchNote;
    if (!_searchQueryLower.isEmpty()) {
        const auto m = c.matchField(_searchQueryLower);
        if (!m.first.isEmpty() && m.first != QLatin1String("Name") && m.first != QLatin1String("Email")) {
            matchNote = QStringLiteral("Matched in %1: %2").arg(m.first, m.second);
        }
    }
    matchLbl.stringValue = matchNote.toNSString();

    return cell;
}

- (void)tableViewSelectionDidChange:(NSNotification *)notification {
    if (notification.object == _groupsTable) {
        const NSInteger row = [_groupsTable selectedRow];
        if (row >= 0 && row < _groupNames.size()) {
            _selectedGroup = _groupNames.at(static_cast<int>(row));
            [self applyFilter];
        }
    } else if (notification.object == _contactsTable) {
        [self updateInspector];
    }
}
@end
#endif

namespace posthutch {

void showMacAddressBookPanel(
    std::function<void(const QString &field, const QString &name, const QString &email)> onInsertRecipient) {
#ifdef Q_OS_MACOS
    [[PosthutchAddressBookPanelController sharedController] showWithCallback:std::move(onInsertRecipient)];
#else
    Q_UNUSED(onInsertRecipient);
#endif
}

void showMacAboutPanel() {
#ifdef Q_OS_MACOS
    @autoreleasepool {
        NSMutableParagraphStyle *para = [[NSMutableParagraphStyle alloc] init];
        para.alignment = NSTextAlignmentCenter;
        NSDictionary *attrs = @{
            NSFontAttributeName : [NSFont systemFontOfSize:11.5],
            NSForegroundColorAttributeName : [NSColor secondaryLabelColor],
            NSParagraphStyleAttributeName : para,
        };
        NSAttributedString *credits = [[NSAttributedString alloc]
            initWithString:@"Local email client with a classic interface and modern features"
                attributes:attrs];
        NSDictionary<NSAboutPanelOptionKey, id> *options = @{
            NSAboutPanelOptionApplicationName : @"Posthutch+",
            NSAboutPanelOptionApplicationVersion : @"1.0",
            NSAboutPanelOptionVersion : @"1.0",
            NSAboutPanelOptionCredits : credits,
            @"Copyright" : @"Copyright \u00A9 2026 Sanjeeva Wijeyesakere. Licensed under AGPL-3.0-or-later.",
        };
        [NSApp activateIgnoringOtherApps:YES];
        [NSApp orderFrontStandardAboutPanelWithOptions:options];
    }
#endif
}

void setMacDockBadgeCount(quint64 count) {
#ifdef Q_OS_MACOS
    @autoreleasepool {
        NSDockTile *tile = [NSApp dockTile];
        if (!tile) {
            return;
        }
        if (count > 0) {
            tile.badgeLabel = [NSString stringWithFormat:@"%llu", static_cast<unsigned long long>(count)];
        } else {
            tile.badgeLabel = nil;
        }
    }
#else
    Q_UNUSED(count);
#endif
}

struct MacVoiceAudio::Impl {
#ifdef Q_OS_MACOS
    AVAudioRecorder *recorder = nil;
    AVAudioPlayer *player = nil;
    std::shared_ptr<std::atomic<bool>> playToken;
#endif
};

MacVoiceAudio::MacVoiceAudio()
    : m_impl(new Impl()) {}

MacVoiceAudio::~MacVoiceAudio() {
    stopRecording();
    stopPlayback();
    delete m_impl;
    m_impl = nullptr;
}

bool MacVoiceAudio::startRecording(const QString &filePath, bool wavFormat, QString *errOut) {
#ifdef Q_OS_MACOS
    stopRecording();
    stopPlayback();

    @autoreleasepool {
        AVAuthorizationStatus status =
            [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];

        if (status == AVAuthorizationStatusNotDetermined) {
            auto done = std::make_shared<std::atomic<bool>>(false);
            dispatch_semaphore_t sem = [NSThread isMainThread] ? nullptr : dispatch_semaphore_create(0);

            [AVCaptureDevice requestAccessForMediaType:AVMediaTypeAudio
                                     completionHandler:^(BOOL /*granted*/) {
                done->store(true, std::memory_order_release);
                if (sem) {
                    dispatch_semaphore_signal(sem);
                }
            }];

            if ([NSThread isMainThread]) {
                NSDate *deadline = [NSDate dateWithTimeIntervalSinceNow:30.0];
                while (!done->load(std::memory_order_acquire) &&
                       [deadline timeIntervalSinceNow] > 0.0) {
                    [[NSRunLoop currentRunLoop] runMode:NSDefaultRunLoopMode
                                             beforeDate:[NSDate dateWithTimeIntervalSinceNow:0.05]];
                }
            } else if (sem) {
                dispatch_semaphore_wait(sem, dispatch_time(DISPATCH_TIME_NOW, 30LL * NSEC_PER_SEC));
#if !__has_feature(objc_arc)
                dispatch_release(sem);
#endif
            }

            status = [AVCaptureDevice authorizationStatusForMediaType:AVMediaTypeAudio];
        }

        if (status != AVAuthorizationStatusAuthorized) {
            if (errOut) {
                if (status == AVAuthorizationStatusDenied) {
                    *errOut = QStringLiteral("Microphone access denied. Enable it in System Settings → Privacy & Security → Microphone.");
                } else if (status == AVAuthorizationStatusRestricted) {
                    *errOut = QStringLiteral("Microphone access is restricted on this system.");
                } else {
                    *errOut = QStringLiteral("Microphone permission was not granted.");
                }
            }
            return false;
        }

        NSURL *url = [NSURL fileURLWithPath:filePath.toNSString()];
        NSDictionary<NSString *, id> *settings = nil;
        if (wavFormat) {
            settings = @{
                AVFormatIDKey : @(kAudioFormatLinearPCM),
                AVSampleRateKey : @(44100.0),
                AVNumberOfChannelsKey : @(1),
                AVLinearPCMBitDepthKey : @(16),
                AVLinearPCMIsFloatKey : @NO,
                AVLinearPCMIsBigEndianKey : @NO,
            };
        } else {
            settings = @{
                AVFormatIDKey : @(kAudioFormatMPEG4AAC),
                AVSampleRateKey : @(44100.0),
                AVNumberOfChannelsKey : @(1),
                AVEncoderBitRateKey : @(96000),
            };
        }

        NSError *error = nil;
        AVAudioRecorder *recorder = [[AVAudioRecorder alloc] initWithURL:url
                                                              settings:settings
                                                                 error:&error];
        if (!recorder || error) {
            if (errOut) {
                *errOut = error ? QString::fromNSString([error localizedDescription])
                                : QStringLiteral("Failed to initialize audio recorder.");
            }
#if !__has_feature(objc_arc)
            [recorder release];
#endif
            return false;
        }

        recorder.meteringEnabled = YES;
        if (![recorder prepareToRecord] || ![recorder record]) {
            if (errOut) {
                *errOut = QStringLiteral("Failed to start microphone recording.");
            }
#if !__has_feature(objc_arc)
            [recorder release];
#endif
            return false;
        }

        m_impl->recorder = recorder;
        return true;
    }
#else
    Q_UNUSED(filePath);
    Q_UNUSED(wavFormat);
    if (errOut) {
        *errOut = QStringLiteral("Audio recording is unavailable on this platform.");
    }
    return false;
#endif
}

bool MacVoiceAudio::startRecording(const QString &filePath, const QString &format, QString *errOut) {
    const bool isWav = format.trimmed().compare(QStringLiteral("wav"), Qt::CaseInsensitive) == 0;
    return startRecording(filePath, isWav, errOut);
}

void MacVoiceAudio::stopRecording() {
#ifdef Q_OS_MACOS
    if (m_impl && m_impl->recorder) {
        if (m_impl->recorder.recording) {
            [m_impl->recorder stop];
        }
#if !__has_feature(objc_arc)
        [m_impl->recorder release];
#endif
        m_impl->recorder = nil;
    }
#endif
}

bool MacVoiceAudio::isRecording() const {
#ifdef Q_OS_MACOS
    return m_impl && m_impl->recorder && m_impl->recorder.recording;
#else
    return false;
#endif
}

float MacVoiceAudio::currentRecordingLevel() const {
#ifdef Q_OS_MACOS
    if (!m_impl || !m_impl->recorder || !m_impl->recorder.recording) {
        return 0.0f;
    }
    [m_impl->recorder updateMeters];
    const float db = [m_impl->recorder averagePowerForChannel:0];
    const float clamped = std::clamp(db, -60.0f, 0.0f);
    return (clamped + 60.0f) / 60.0f;
#else
    return 0.0f;
#endif
}

bool MacVoiceAudio::startPlayback(const QString &filePath, QString *errOut) {
    return startPlayback(filePath, std::function<void()>{}, errOut);
}

bool MacVoiceAudio::startPlayback(const QString &filePath, std::function<void()> onFinished, QString *errOut) {
#ifdef Q_OS_MACOS
    stopRecording();
    stopPlayback();

    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithPath:filePath.toNSString()];
        NSError *error = nil;
        AVAudioPlayer *player = [[AVAudioPlayer alloc] initWithContentsOfURL:url error:&error];
        if (!player || error) {
            if (errOut) {
                *errOut = error ? QString::fromNSString([error localizedDescription])
                                : QStringLiteral("Failed to load audio file for playback.");
            }
#if !__has_feature(objc_arc)
            [player release];
#endif
            return false;
        }

        if (![player prepareToPlay] || ![player play]) {
            if (errOut) {
                *errOut = QStringLiteral("Failed to start audio playback.");
            }
#if !__has_feature(objc_arc)
            [player release];
#endif
            return false;
        }

        m_impl->player = player;
        if (onFinished) {
            auto token = std::make_shared<std::atomic<bool>>(true);
            m_impl->playToken = token;
            const NSTimeInterval dur = player.duration > 0.0 ? player.duration : 0.1;
            const auto cb = std::make_shared<std::function<void()>>(std::move(onFinished));
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, static_cast<int64_t>((dur + 0.08) * NSEC_PER_SEC)),
                           dispatch_get_main_queue(), ^{
                               if (token->load() && cb && *cb) {
                                   (*cb)();
                               }
                           });
        }
        return true;
    }
#else
    Q_UNUSED(filePath);
    Q_UNUSED(onFinished);
    if (errOut) {
        *errOut = QStringLiteral("Audio playback is unavailable on this platform.");
    }
    return false;
#endif
}

void MacVoiceAudio::stopPlayback() {
#ifdef Q_OS_MACOS
    if (m_impl) {
        if (m_impl->playToken) {
            m_impl->playToken->store(false);
            m_impl->playToken.reset();
        }
        if (m_impl->player) {
            if (m_impl->player.playing) {
                [m_impl->player stop];
            }
#if !__has_feature(objc_arc)
            [m_impl->player release];
#endif
            m_impl->player = nil;
        }
    }
#endif
}

bool MacVoiceAudio::isPlaying() const {
#ifdef Q_OS_MACOS
    return m_impl && m_impl->player && m_impl->player.playing;
#else
    return false;
#endif
}

double MacVoiceAudio::playbackProgress() const {
#ifdef Q_OS_MACOS
    if (!m_impl || !m_impl->player || m_impl->player.duration <= 0.0) {
        return 0.0;
    }
    return std::clamp(m_impl->player.currentTime / m_impl->player.duration, 0.0, 1.0);
#else
    return 0.0;
#endif
}

double MacVoiceAudio::audioDurationSecs(const QString &filePath) {
#ifdef Q_OS_MACOS
    @autoreleasepool {
        NSURL *url = [NSURL fileURLWithPath:filePath.toNSString()];
        NSError *error = nil;
        AVAudioPlayer *player = [[AVAudioPlayer alloc] initWithContentsOfURL:url error:&error];
        if (!player || error) {
#if !__has_feature(objc_arc)
            [player release];
#endif
            return 0.0;
        }
        const double duration = player.duration;
#if !__has_feature(objc_arc)
        [player release];
#endif
        return duration > 0.0 ? duration : 0.0;
    }
#else
    Q_UNUSED(filePath);
    return 0.0;
#endif
}

QVector<QByteArray> renderPdfPagesToPng(const QByteArray &pdfBytes,
                                        int maxPages,
                                        int maxWidthPx,
                                        int *totalPagesOut) {
    QVector<QByteArray> pages;
    if (totalPagesOut) {
        *totalPagesOut = 0;
    }
#ifdef Q_OS_MACOS
    if (pdfBytes.isEmpty() || maxPages <= 0 || maxWidthPx <= 0 || !isValidPdfMagic(pdfBytes)) {
        return pages;
    }
    @autoreleasepool {
        CFDataRef cfData = CFDataCreate(
            kCFAllocatorDefault,
            reinterpret_cast<const UInt8 *>(pdfBytes.constData()),
            static_cast<CFIndex>(pdfBytes.size()));
        if (!cfData) {
            return pages;
        }
        CGDataProviderRef provider = CGDataProviderCreateWithCFData(cfData);
        CFRelease(cfData);
        if (!provider) {
            return pages;
        }
        CGPDFDocumentRef doc = CGPDFDocumentCreateWithProvider(provider);
        CGDataProviderRelease(provider);
        if (!doc) {
            return pages;
        }

        const size_t total = CGPDFDocumentGetNumberOfPages(doc);
        if (totalPagesOut) {
            *totalPagesOut = static_cast<int>(total);
        }
        const size_t count = std::min(total, static_cast<size_t>(maxPages));
        CGColorSpaceRef colorSpace = CGColorSpaceCreateDeviceRGB();

        for (size_t i = 1; i <= count; ++i) {
            CGPDFPageRef page = CGPDFDocumentGetPage(doc, i);
            if (!page) {
                continue;
            }
            const CGRect box = CGPDFPageGetBoxRect(page, kCGPDFMediaBox);
            if (box.size.width <= 0.0 || box.size.height <= 0.0) {
                continue;
            }
            const double scale = std::min(2.0, static_cast<double>(maxWidthPx) / box.size.width);
            const int pxW = std::clamp(static_cast<int>(std::lround(box.size.width * scale)), 1, 2000);
            const int pxH = std::clamp(static_cast<int>(std::lround(box.size.height * scale)), 1, 3000);

            CGContextRef ctx = CGBitmapContextCreate(
                nullptr,
                static_cast<size_t>(pxW),
                static_cast<size_t>(pxH),
                8,
                static_cast<size_t>(pxW) * 4,
                colorSpace,
                static_cast<uint32_t>(kCGImageAlphaPremultipliedLast) | static_cast<uint32_t>(kCGBitmapByteOrder32Big));
            if (!ctx) {
                continue;
            }
            CGContextSetRGBFillColor(ctx, 1.0, 1.0, 1.0, 1.0);
            CGContextFillRect(ctx, CGRectMake(0, 0, pxW, pxH));
            CGContextScaleCTM(ctx, scale, scale);
            CGContextTranslateCTM(ctx, -box.origin.x, -box.origin.y);
            CGContextDrawPDFPage(ctx, page);

            CGImageRef cgImg = CGBitmapContextCreateImage(ctx);
            CGContextRelease(ctx);
            if (!cgImg) {
                continue;
            }
            NSBitmapImageRep *rep = [[NSBitmapImageRep alloc] initWithCGImage:cgImg];
            CGImageRelease(cgImg);
            NSData *pngData = [rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}];
            if (pngData && [pngData length] > 0) {
                pages.append(QByteArray(static_cast<const char *>([pngData bytes]),
                                        static_cast<qsizetype>([pngData length])));
            }
#if !__has_feature(objc_arc)
            [rep release];
#endif
        }

        CGColorSpaceRelease(colorSpace);
        CGPDFDocumentRelease(doc);
    }
#else
    Q_UNUSED(pdfBytes);
    Q_UNUSED(maxPages);
    Q_UNUSED(maxWidthPx);
#endif
    return pages;
}

} // namespace posthutch
