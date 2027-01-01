#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:-1.0}"
OUT_APPIMAGE="/workspace/release/Posthutch-${VERSION}-x86_64.AppImage"

echo "==> [1/4] Building Rust posthutch-capi (release, x86_64-unknown-linux-gnu)"
export CARGO_TARGET_DIR=/tmp/cargo-target
# Bypass rust-toolchain.toml macOS targets inside Linux container
export RUSTUP_TOOLCHAIN=stable
cargo build --manifest-path /workspace/Cargo.toml -p posthutch-capi --release

CAPI_LIB="${CARGO_TARGET_DIR}/release/libposthutch_capi.a"
if [ ! -f "${CAPI_LIB}" ]; then
    echo "ERROR: ${CAPI_LIB} not found" >&2
    exit 1
fi

echo "==> [2/4] Building Qt6 Posthutch+ desktop app (Release)"
rm -rf /tmp/qt-build /tmp/AppDir
cmake -S /workspace/apps/qt -B /tmp/qt-build -G Ninja \
    -DCMAKE_BUILD_TYPE=Release \
    -DPOSTHUTCH_CAPI_LIB="${CAPI_LIB}"
cmake --build /tmp/qt-build --parallel "$(nproc)"

echo "==> [3/4] Assembling AppDir"
mkdir -p /tmp/AppDir/usr/bin \
         /tmp/AppDir/usr/share/applications \
         /tmp/AppDir/usr/share/icons/hicolor/256x256/apps

cp /tmp/qt-build/Posthutch /tmp/AppDir/usr/bin/posthutch
chmod 0755 /tmp/AppDir/usr/bin/posthutch
cp /workspace/build/icons/hicolor/256x256/apps/posthutch.png \
   /tmp/AppDir/usr/share/icons/hicolor/256x256/apps/posthutch.png

cat > /tmp/AppDir/usr/share/applications/posthutch.desktop <<'EOF'
[Desktop Entry]
Type=Application
Name=Posthutch+
Comment=Offline-first, memory-safe desktop email client
Exec=posthutch
Icon=posthutch
Terminal=false
Categories=Network;Email;
StartupWMClass=posthutch
EOF

echo "==> [4/4] Packaging AppImage with linuxdeploy + Qt plugin"
export QMAKE=/usr/bin/qmake6
export APPIMAGE_EXTRACT_AND_RUN=1
export NO_STRIP=1
export OUTPUT="${OUT_APPIMAGE}"

mkdir -p /workspace/release
linuxdeploy \
    --appdir /tmp/AppDir \
    --desktop-file /tmp/AppDir/usr/share/applications/posthutch.desktop \
    --icon-file /tmp/AppDir/usr/share/icons/hicolor/256x256/apps/posthutch.png \
    --plugin qt \
    --output appimage

chmod 0755 "${OUT_APPIMAGE}"
ls -lh "${OUT_APPIMAGE}"
