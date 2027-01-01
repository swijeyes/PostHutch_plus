#include "MacWindowChrome.h"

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

        NSArray<id<CNKeyDescriptor>> *keys = @[
            CNContactGivenNameKey,
            CNContactFamilyNameKey,
            CNContactOrganizationNameKey,
            CNContactEmailAddressesKey,
        ];
        CNContactFetchRequest *request = [[CNContactFetchRequest alloc] initWithKeysToFetch:keys];
        NSError *error = nil;
        QVector<MacContactEntry> *resultsPtr = &results;
        const BOOL ok = [store enumerateContactsWithFetchRequest:request
                                                           error:&error
                                                      usingBlock:^(CNContact *contact, BOOL * /*stop*/) {
            if (!contact || contact.emailAddresses.count == 0) {
                return;
            }

            QStringList nameParts;
            if (contact.givenName.length > 0) {
                nameParts.push_back(QString::fromNSString(contact.givenName).trimmed());
            }
            if (contact.familyName.length > 0) {
                nameParts.push_back(QString::fromNSString(contact.familyName).trimmed());
            }
            nameParts.removeAll(QString());
            QString displayName = nameParts.join(QLatin1Char(' '));
            if (displayName.isEmpty() && contact.organizationName.length > 0) {
                displayName = QString::fromNSString(contact.organizationName).trimmed();
            }

            for (CNLabeledValue<NSString *> *labeled in contact.emailAddresses) {
                NSString *nsEmail = labeled.value;
                if (!nsEmail || nsEmail.length == 0) {
                    continue;
                }
                const QString email = QString::fromNSString(nsEmail).trimmed();
                if (email.isEmpty()) {
                    continue;
                }
                resultsPtr->push_back(MacContactEntry{ displayName, email });
            }
        }];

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
                *statusOut = QStringLiteral("Contacts error: %1")
                                 .arg(QString::fromNSString([error localizedDescription]));
            } else {
                *statusOut = results.size() == 1
                                 ? QStringLiteral("Access granted (1 contact)")
                                 : QStringLiteral("Access granted (%1 contacts)").arg(results.size());
            }
        }

#if !__has_feature(objc_arc)
        [request release];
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
    if (pdfBytes.isEmpty() || maxPages <= 0 || maxWidthPx <= 0) {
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
