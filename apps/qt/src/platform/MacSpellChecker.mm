#include "MacSpellChecker.h"

#ifdef Q_OS_MACOS
#import <AppKit/AppKit.h>
#endif

namespace posthutch {

int createMacSpellDocumentTag() {
#ifdef Q_OS_MACOS
    @autoreleasepool {
        return static_cast<int>([NSSpellChecker uniqueSpellDocumentTag]);
    }
#else
    return 0;
#endif
}

void closeMacSpellDocumentTag(int tag) {
#ifdef Q_OS_MACOS
    if (tag <= 0) {
        return;
    }
    @autoreleasepool {
        [[NSSpellChecker sharedSpellChecker] closeSpellDocumentWithTag:static_cast<NSInteger>(tag)];
    }
#else
    Q_UNUSED(tag);
#endif
}

QVector<QPair<int, int>> findMacMisspelledRanges(const QString &text, int tag) {
    QVector<QPair<int, int>> ranges;
#ifdef Q_OS_MACOS
    if (text.isEmpty()) {
        return ranges;
    }
    @autoreleasepool {
        NSSpellChecker *checker = [NSSpellChecker sharedSpellChecker];
        NSString *nsText = text.toNSString();
        const NSUInteger totalLen = [nsText length];
        NSInteger offset = 0;
        // Guard against pathological inputs with a generous cap per block.
        int safetyCap = 256;
        while (offset < static_cast<NSInteger>(totalLen) && safetyCap-- > 0) {
            NSInteger wordCount = 0;
            const NSRange r = [checker checkSpellingOfString:nsText
                                                  startingAt:offset
                                                    language:nil
                                                        wrap:NO
                                      inSpellDocumentWithTag:static_cast<NSInteger>(tag)
                                                   wordCount:&wordCount];
            if (r.location == NSNotFound || r.length == 0) {
                break;
            }
            const NSUInteger end = r.location + r.length;
            if (end > totalLen) {
                break;
            }
            ranges.append(qMakePair(static_cast<int>(r.location), static_cast<int>(r.length)));
            offset = static_cast<NSInteger>(end);
        }
    }
#else
    Q_UNUSED(text);
    Q_UNUSED(tag);
#endif
    return ranges;
}

QStringList macSpellingGuesses(const QString &word, int tag) {
    QStringList out;
#ifdef Q_OS_MACOS
    if (word.isEmpty()) {
        return out;
    }
    @autoreleasepool {
        NSSpellChecker *checker = [NSSpellChecker sharedSpellChecker];
        NSString *nsWord = word.toNSString();
        const NSRange range = NSMakeRange(0, [nsWord length]);
        NSArray<NSString *> *guesses =
            [checker guessesForWordRange:range
                                inString:nsWord
                                language:nil
                  inSpellDocumentWithTag:static_cast<NSInteger>(tag)];
        for (NSString *g in guesses) {
            if (g) {
                out.append(QString::fromNSString(g));
            }
            if (out.size() >= 8) {
                break;
            }
        }
    }
#else
    Q_UNUSED(word);
    Q_UNUSED(tag);
#endif
    return out;
}

void macLearnSpellingWord(const QString &word) {
#ifdef Q_OS_MACOS
    if (word.isEmpty()) {
        return;
    }
    @autoreleasepool {
        [[NSSpellChecker sharedSpellChecker] learnWord:word.toNSString()];
    }
#else
    Q_UNUSED(word);
#endif
}

void macIgnoreSpellingWord(const QString &word, int tag) {
#ifdef Q_OS_MACOS
    if (word.isEmpty()) {
        return;
    }
    @autoreleasepool {
        [[NSSpellChecker sharedSpellChecker] ignoreWord:word.toNSString()
                                 inSpellDocumentWithTag:static_cast<NSInteger>(tag)];
    }
#else
    Q_UNUSED(word);
    Q_UNUSED(tag);
#endif
}

} // namespace posthutch
