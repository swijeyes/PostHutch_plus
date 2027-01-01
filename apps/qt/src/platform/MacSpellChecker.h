#pragma once

#include <QPair>
#include <QString>
#include <QStringList>
#include <QVector>

namespace posthutch {

// Native macOS spell checking via NSSpellChecker.
// On non-macOS platforms these functions are safe no-ops.
int createMacSpellDocumentTag();
void closeMacSpellDocumentTag(int tag);

// Returns (start, length) UTF-16 ranges of misspelled words in `text`.
QVector<QPair<int, int>> findMacMisspelledRanges(const QString &text, int tag);

// Returns suggested corrections for a misspelled word.
QStringList macSpellingGuesses(const QString &word, int tag);

// Permanently adds `word` to the user's macOS dictionary.
void macLearnSpellingWord(const QString &word);

// Ignores `word` for the lifetime of the spell document `tag`.
void macIgnoreSpellingWord(const QString &word, int tag);

} // namespace posthutch
