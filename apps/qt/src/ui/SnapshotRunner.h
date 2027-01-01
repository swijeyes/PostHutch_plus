#pragma once

#include <QString>

namespace posthutch {

class MainWindow;

int runSnapshots(MainWindow &win, const QString &outDir);

} // namespace posthutch
