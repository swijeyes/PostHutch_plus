#!/usr/bin/env bash
# package-qt-dmg.sh — stage apps/qt/build/Posthutch.app, fix all @rpath and
# QtWebEngineProcess links, strip build-time Homebrew LC_RPATHs so two copies
# of Qt can never be loaded simultaneously, codesign and run dyld + CLI smoke checks.
set -euo pipefail
cd "$(dirname "$0")/.."

export PATH="/opt/homebrew/bin:/usr/local/bin:$PATH"

APP_SRC="apps/qt/build/Posthutch.app"
[[ -d "$APP_SRC" ]] || { echo "❌ $APP_SRC not found; build apps/qt first." >&2; exit 1; }

VERSION=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$APP_SRC/Contents/Info.plist")
STAGE="/tmp/posthutch-${VERSION}-stage"
APP="$STAGE/Posthutch.app"

rm -rf "$STAGE"
mkdir -p "$STAGE"
ditto "$APP_SRC" "$APP"

# Start from a clean bundle so macdeployqt never hits stale framework copies.
rm -rf "$APP/Contents/Frameworks" "$APP/Contents/PlugIns" "$APP/Contents/Resources/qt.conf"
macdeployqt "$APP" -no-strip

FRAMEWORKS="$APP/Contents/Frameworks"
WEBENGINE_CORE="$FRAMEWORKS/QtWebEngineCore.framework/Versions/A/QtWebEngineCore"
WEBENGINE_PROC="$FRAMEWORKS/QtWebEngineCore.framework/Versions/A/Helpers/QtWebEngineProcess.app/Contents/MacOS/QtWebEngineProcess"

rewrite_to_rpath() {
    local bin="$1"
    chmod u+w "$bin" 2>/dev/null || true
    local id_line
    id_line=$(otool -D "$bin" 2>/dev/null | sed -n '2p' | awk '{print $1}')
    if [[ "$id_line" == @executable_path/../Frameworks/* ]]; then
        local rel="${id_line#@executable_path/../Frameworks/}"
        install_name_tool -id "@rpath/$rel" "$bin" 2>/dev/null || true
    fi
    # Strip any build-time /opt/homebrew or /usr/local LC_RPATH entries so dyld
    # NEVER loads a second copy of Qt from Homebrew alongside bundled frameworks.
    while IFS= read -r rp; do
        [[ -z "$rp" ]] && continue
        if [[ "$rp" == /opt/homebrew* || "$rp" == /usr/local* ]]; then
            install_name_tool -delete_rpath "$rp" "$bin" 2>/dev/null || true
        fi
    done < <(otool -l "$bin" 2>/dev/null | awk '/cmd LC_RPATH/{f=1;next} f && /path /{print $2; f=0}')
    while IFS= read -r dep; do
        [[ -z "$dep" ]] && continue
        if [[ "$dep" == @executable_path/../Frameworks/* ]]; then
            local rel="${dep#@executable_path/../Frameworks/}"
            install_name_tool -change "$dep" "@rpath/$rel" "$bin" 2>/dev/null || true
        elif [[ "$dep" == /opt/homebrew/*/lib/Qt*.framework/* || "$dep" == /usr/local/*/lib/Qt*.framework/* ]]; then
            local rel="${dep#*/lib/}"
            install_name_tool -change "$dep" "@rpath/$rel" "$bin" 2>/dev/null || true
        fi
    done < <(otool -L "$bin" | tail -n +2 | awk '{print $1}')
}

echo "🔧 Fixing @rpath and stripping Homebrew rpaths across Posthutch.app…"
rewrite_to_rpath "$APP/Contents/MacOS/Posthutch"
while IFS= read -r fw_bin; do
    if file -b "$fw_bin" | grep -q "Mach-O"; then
        rewrite_to_rpath "$fw_bin"
    fi
done < <(find "$FRAMEWORKS" "$APP/Contents/PlugIns" -maxdepth 4 -type f ! -name '*.plist' ! -name '*.prl' ! -name '*.pak' ! -name '*.dat' ! -name '*.bin' ! -name '*.xcprivacy')

if [[ -f "$WEBENGINE_PROC" ]]; then
    rewrite_to_rpath "$WEBENGINE_PROC"
    if ! otool -l "$WEBENGINE_PROC" | grep -q "@executable_path/../../../../../../../Frameworks"; then
        install_name_tool -add_rpath "@executable_path/../../../../../../../Frameworks" "$WEBENGINE_PROC"
    fi
fi

if ! otool -l "$APP/Contents/MacOS/Posthutch" | grep -q "@executable_path/../Frameworks"; then
    install_name_tool -add_rpath "@executable_path/../Frameworks" "$APP/Contents/MacOS/Posthutch"
fi

# Ad-hoc sign and strictly verify
codesign --force --deep --sign - "$APP"
codesign --verify --deep --strict --verbose=1 "$APP"

# Automated release gates:
if otool -l "$APP/Contents/MacOS/Posthutch" | grep -E "path (/opt/homebrew|/usr/local)"; then
    echo "❌ Posthutch binary still has a Homebrew/usr/local LC_RPATH!" >&2
    exit 1
fi
if otool -L "$WEBENGINE_PROC" | grep -E "/opt/homebrew|/usr/local"; then
    echo "❌ QtWebEngineProcess still links against Homebrew/usr/local!" >&2
    exit 1
fi
if otool -L "$WEBENGINE_CORE" | grep -q "@executable_path/../Frameworks/"; then
    echo "❌ QtWebEngineCore still contains @executable_path/../Frameworks/!" >&2
    exit 1
fi

# Smoke-test Posthutch --help: exercises full QApplication + Qt platform plugin
# initialization and confirms ZERO dual-Qt crash!
help_out=$("$APP/Contents/MacOS/Posthutch" --help 2>&1)
if ! echo "$help_out" | grep -q "Posthutch+"; then
    echo "❌ Posthutch --help failed:" >&2
    echo "$help_out" >&2
    exit 1
fi
echo "✅ Posthutch --help smoke check passed (QApplication + Cocoa plugin loaded cleanly)"

# Smoke-test QtWebEngineProcess dynamic loading (no SIGABRT 134 / Library not loaded).
set +e
proc_out=$("$WEBENGINE_PROC" --type=utility --version 2>&1)
proc_rc=$?
set -e
if [[ "$proc_rc" -eq 134 ]] || echo "$proc_out" | grep -qi "Library not loaded\|dyld"; then
    echo "❌ QtWebEngineProcess failed dynamic linking (exit $proc_rc):" >&2
    echo "$proc_out" >&2
    exit 1
fi
echo "✅ QtWebEngineProcess dyld smoke check passed (exit $proc_rc)"

ln -s /Applications "$STAGE/Applications"
echo "✅ Staged verified bundle at $STAGE (version $VERSION)"
