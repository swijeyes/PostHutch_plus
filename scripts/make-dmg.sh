#!/usr/bin/env bash
# make-dmg.sh — build the universal Release app and package it as
# release/Posthutch-<version>.dmg (ADR-0066).
#
# Refuses to package unless: the debug/UI-test launch hooks are compiled out,
# no test-server code is linked, the app is arm64 + x86_64, and
# `codesign --verify --deep --strict` passes. The build is ad-hoc signed
# (no Developer ID here), so Gatekeeper (`spctl`) will not accept it on
# another Mac until it is signed and notarised; the script reports that
# instead of hiding it.
set -euo pipefail
cd "$(dirname "$0")/.."

MACOS=apps/macos
DERIVED="$MACOS/build/DerivedDataRelease"
APP="$DERIVED/Build/Products/Release/Posthutch.app"
OUT=release

xcodebuild -project "$MACOS/Posthutch.xcodeproj" -scheme Posthutch -configuration Release \
    -derivedDataPath "$DERIVED" ARCHS="arm64 x86_64" ONLY_ACTIVE_ARCH=NO build \
    | grep -E "error:|BUILD (SUCCEEDED|FAILED)" || true
[[ -d "$APP" ]] || { echo "❌ no Release app at $APP" >&2; exit 1; }

BIN="$APP/Contents/MacOS/$(/usr/libexec/PlistBuddy -c 'Print :CFBundleExecutable' "$APP/Contents/Info.plist")"
VERSION=$(/usr/libexec/PlistBuddy -c 'Print :CFBundleShortVersionString' "$APP/Contents/Info.plist")

# 1. Debug-only hooks and test servers must not be in a shipped binary.
for marker in XMUITestDataDir XMUITestKeepDataDir XMUITestSeedPop3 POSTHUTCH_DEBUG_DATA_DIR POSTHUTCH_DEBUG_SECRETS "fake IMAP ready" "testserver"; do
    if strings -a "$BIN" | grep -q "$marker"; then
        echo "❌ release binary contains '$marker' (debug/test code shipped)" >&2
        exit 1
    fi
done
# 2. Universal.
archs=$(lipo -archs "$BIN")
[[ "$archs" == *arm64* && "$archs" == *x86_64* ]] || { echo "❌ not universal: $archs" >&2; exit 1; }
# 3. Signature (ad-hoc here) is intact and covers everything.
codesign --verify --deep --strict --verbose=1 "$APP"
echo "entitlements:"; codesign -d --entitlements - --xml "$APP" 2>/dev/null | plutil -p - || true
if codesign -d --entitlements - --xml "$APP" 2>/dev/null | grep -q "get-task-allow"; then
    echo "❌ release build carries com.apple.security.get-task-allow" >&2
    exit 1
fi
if spctl --assess --type execute "$APP" 2>/dev/null; then
    echo "✅ Gatekeeper accepts the app"
else
    echo "⚠️  Gatekeeper rejects the app (ad-hoc signed, not notarised) — expected for a local build; see ADR-0066"
fi

# 4. Disk image: the app plus an Applications link.
mkdir -p "$OUT"
STAGE=$(mktemp -d)
trap 'rm -rf "$STAGE"' EXIT
ditto "$APP" "$STAGE/Posthutch.app"
ln -s /Applications "$STAGE/Applications"
DMG="$OUT/Posthutch-$VERSION.dmg"
rm -f "$DMG"
hdiutil create -volname "Posthutch+ $VERSION" -srcfolder "$STAGE" -ov -format UDZO "$DMG" >/dev/null
hdiutil verify "$DMG" >/dev/null
shasum -a 256 "$DMG" | tee "$DMG.sha256"
echo "✅ $DMG ($archs, version $VERSION)"
