#!/usr/bin/env bash
# make-icons.sh — derive every platform icon format from the source artwork.
#
# Source: icon/Posthutch.png (1024x1024 master artwork).
# Outputs:
#   - apps/macos/Posthutch/Assets.xcassets/AppIcon.appiconset/  (macOS, with
#     Contents.json; 16/32/128/256/512 @1x and @2x)
#   - build/icons/Posthutch.icns                                (standalone icns)
#   - build/icons/hicolor/<size>/apps/posthutch.png            (Linux hicolor)
#   - build/icons/posthutch.ico                                (Windows, if a
#     converter is available; skipped with a warning otherwise)
#
# We only resize; the artwork itself is never altered (plan, Section 0 rule 6).
set -euo pipefail
cd "$(dirname "$0")/.."

SRC="icon/Posthutch.png"
if [[ ! -f "$SRC" ]]; then
    echo "❌ source icon not found at $SRC" >&2
    exit 1
fi

# Refuse to upscale: the master must be at least 1024px (plan, Section 7.5).
width=$(sips -g pixelWidth "$SRC" | awk '/pixelWidth/{print $2}')
if [[ "${width:-0}" -lt 1024 ]]; then
    echo "❌ source icon is ${width}px wide; need >= 1024px. Ask for a larger master" >&2
    echo "   rather than upscaling (record in docs/DECISIONS.md)." >&2
    exit 1
fi

ICONSET="build/icons/Posthutch.iconset"
APPICON="apps/macos/Posthutch/Assets.xcassets/AppIcon.appiconset"
rm -rf "$ICONSET"
mkdir -p "$ICONSET" "$APPICON" build/icons

png() { # png <size> <outfile>
    sips -s format png -z "$1" "$1" "$SRC" --out "$2" >/dev/null
}

echo "→ macOS .iconset / .icns"
for sz in 16 32 128 256 512; do
    png "$sz"            "$ICONSET/icon_${sz}x${sz}.png"
    png "$((sz * 2))"    "$ICONSET/icon_${sz}x${sz}@2x.png"
done
iconutil -c icns "$ICONSET" -o build/icons/Posthutch.icns

echo "→ macOS asset catalog (AppIcon.appiconset)"
# Flat PNGs the Contents.json below references.
declare -a entries=(
    "16 1 icon_16.png"   "16 2 icon_16@2x.png"
    "32 1 icon_32.png"   "32 2 icon_32@2x.png"
    "128 1 icon_128.png" "128 2 icon_128@2x.png"
    "256 1 icon_256.png" "256 2 icon_256@2x.png"
    "512 1 icon_512.png" "512 2 icon_512@2x.png"
)
for e in "${entries[@]}"; do
    read -r base scale file <<<"$e"
    px=$((base * scale))
    png "$px" "$APPICON/$file"
done

cat >"$APPICON/Contents.json" <<'JSON'
{
  "images" : [
    { "idiom" : "mac", "size" : "16x16",   "scale" : "1x", "filename" : "icon_16.png" },
    { "idiom" : "mac", "size" : "16x16",   "scale" : "2x", "filename" : "icon_16@2x.png" },
    { "idiom" : "mac", "size" : "32x32",   "scale" : "1x", "filename" : "icon_32.png" },
    { "idiom" : "mac", "size" : "32x32",   "scale" : "2x", "filename" : "icon_32@2x.png" },
    { "idiom" : "mac", "size" : "128x128", "scale" : "1x", "filename" : "icon_128.png" },
    { "idiom" : "mac", "size" : "128x128", "scale" : "2x", "filename" : "icon_128@2x.png" },
    { "idiom" : "mac", "size" : "256x256", "scale" : "1x", "filename" : "icon_256.png" },
    { "idiom" : "mac", "size" : "256x256", "scale" : "2x", "filename" : "icon_256@2x.png" },
    { "idiom" : "mac", "size" : "512x512", "scale" : "1x", "filename" : "icon_512.png" },
    { "idiom" : "mac", "size" : "512x512", "scale" : "2x", "filename" : "icon_512@2x.png" }
  ],
  "info" : { "version" : 1, "author" : "xcode" }
}
JSON

echo "→ Linux hicolor PNGs"
for sz in 16 32 48 64 128 256 512; do
    dir="build/icons/hicolor/${sz}x${sz}/apps"
    mkdir -p "$dir"
    png "$sz" "$dir/posthutch.png"
done

echo "→ Windows .ico"
if command -v magick >/dev/null 2>&1; then
    magick "$SRC" -define icon:auto-resize=256,128,64,48,32,16 build/icons/posthutch.ico
    echo "  wrote build/icons/posthutch.ico"
elif command -v convert >/dev/null 2>&1; then
    convert "$SRC" -define icon:auto-resize=256,128,64,48,32,16 build/icons/posthutch.ico
    echo "  wrote build/icons/posthutch.ico"
else
    echo "  ⚠️  ImageMagick not found; skipping .ico (Windows ships later)." >&2
fi

echo "✅ icons generated"
