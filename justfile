# Posthutch+ task runner. Run `just` with no arguments to list recipes.
#
# Rust tools are expected on PATH; we also prepend ~/.cargo/bin so a rustup
# install that is not on the login PATH still works in CI and locally.
export PATH := env_var('HOME') + '/.cargo/bin:' + env_var('PATH')

# macOS app locations (used by the xcode recipes).
macos_dir := justfile_directory() + '/apps/macos'

# Default: show the available recipes.
default:
    @just --list

# ---------------------------------------------------------------------------
# Continuous integration: everything that must be green before a phase advances.
# ---------------------------------------------------------------------------
ci: check-identifiers check-release-features check-l10n fmt-check clippy test deny audit check-webview check-bindings check-ui-logic
    @echo "✅ just ci passed"

# Formatting must be clean (no changes applied).
fmt-check:
    cargo fmt --all --check

# Apply formatting in place.
fmt:
    cargo fmt --all

# Clippy with all warnings denied, across all targets and features.
clippy:
    cargo clippy --workspace --all-targets --all-features -- -D warnings

# Run the whole test suite.
test:
    cargo test --workspace --all-features

# Supply-chain: licences, advisories, bans, sources. The UniFFI bindgen build
# tool is its own workspace with its own policy file (ADR-0028).
deny:
    cargo deny check
    cargo deny --manifest-path crates/posthutch-ffi/bindgen/Cargo.toml check

# Security advisories for the locked dependency tree.
audit:
    cargo audit

# Naming guard: fail if a `+` leaks into any machine identifier.
# Test-only features (fake servers, test trust roots) must never be in the
# shipped library's dependency graph (Phase 8, F-009).
check-release-features:
    @if cargo tree -p posthutch-ffi -e normal,features --target aarch64-apple-darwin | grep -E 'feature "(test-server|test-roots)"'; then echo "❌ test-only feature in the release graph" >&2; exit 1; else echo "✅ check-release-features: no test-only features in the release graph"; fi

check-identifiers:
    ./scripts/check-identifiers.sh

# Localisation guard: raw literals in user-visible AppKit sinks (docs/LOCALIZATION.md).
check-l10n:
    ./scripts/check-l10n.sh

# WebView hardening (plan 9.3): grep for forbidden settings, then compile and
# run the runtime check (JS off, ephemeral store, cid:, navigation policy).
check-webview:
    ./scripts/check-webview-hardening.sh

# ---------------------------------------------------------------------------
# UniFFI Swift bindings
# ---------------------------------------------------------------------------

# Generate the Swift bindings into apps/macos/Generated (gitignored) from the
# compiled posthutch-ffi library (UniFFI library mode).
bindings:
    cargo build -p posthutch-ffi
    cargo run -q --manifest-path crates/posthutch-ffi/bindgen/Cargo.toml -- generate --library target/debug/libposthutch_ffi.dylib --language swift --out-dir apps/macos/Generated

# Compile the generated bindings for macOS with swiftc, link the Rust static
# library, and run the Swift smoke test against the real FFI.
check-bindings: bindings
    mkdir -p build/swift
    swiftc -I apps/macos/Generated -Xcc -fmodule-map-file=apps/macos/Generated/posthutch_ffiFFI.modulemap apps/macos/Generated/posthutch_ffi.swift scripts/swift/bindings-smoke/main.swift target/debug/libposthutch_ffi.a -framework Security -framework CoreFoundation -framework SystemConfiguration -o build/swift/bindings-smoke
    ./build/swift/bindings-smoke

# Compile the AppKit shell's pure logic (apps/macos/Posthutch/UILogic) with the
# bindings and run its headless checks (form defaults, tree, 100k pager).
check-ui-logic: bindings
    mkdir -p build/swift
    swiftc -I apps/macos/Generated -Xcc -fmodule-map-file=apps/macos/Generated/posthutch_ffiFFI.modulemap apps/macos/Generated/posthutch_ffi.swift apps/macos/Posthutch/UILogic/*.swift scripts/swift/ui-logic-check/main.swift target/debug/libposthutch_ffi.a -framework Security -framework CoreFoundation -framework SystemConfiguration -o build/swift/ui-logic-check
    ./build/swift/ui-logic-check

# Release static library for the app (Apple Silicon + Intel).
ffi-release:
    MACOSX_DEPLOYMENT_TARGET=13.0 cargo build -p posthutch-ffi --release --target aarch64-apple-darwin
    MACOSX_DEPLOYMENT_TARGET=13.0 cargo build -p posthutch-ffi --release --target x86_64-apple-darwin

# 100k-message paged-list benchmark (release build; prints timings).
bench-list:
    cargo test -p posthutch-ffi --release --test perf_100k -- --ignored --nocapture

# Unpack the checked-in minimised fuzz corpora into fuzz/corpus/ (ADR-0069).
fuzz-corpora:
    tar xzf fuzz/corpora.tar.gz -C fuzz

# Phase 7 soak with fault injection (release). SOAK_SECS sets the length
# (default 60; the full gate is 86400), SOAK_SEED replays a run.
soak:
    cargo test -p posthutch-ffi --release --test soak -- --ignored --nocapture

# Opt-in end-to-end FFI suite against the local Dovecot (Phase 4 acceptance).
# Needs POSTHUTCH_IT_IMAP_* and POSTHUTCH_IT_POP3_* from `scripts/it-dovecot.sh up DIR`.
it-ffi:
    cargo test -p posthutch-ffi --test dovecot -- --ignored --nocapture --test-threads=1

# Opt-in Phase 5 send acceptance through the FFI against the local Mailpit
# sinks. Needs POSTHUTCH_IT_SMTP_* from `scripts/it-smtp-sink.sh up DIR`.
it-ffi-smtp:
    cargo test -p posthutch-ffi --test smtp_sink -- --ignored --nocapture --test-threads=1

# Opt-in Phase 5 IMAP drafts + Sent copy through the FFI: Dovecot for IMAP,
# Mailpit for SMTP. Needs both `scripts/it-dovecot.sh up` and
# `scripts/it-smtp-sink.sh up` environments.
it-ffi-send:
    cargo test -p posthutch-ffi --test dovecot_send -- --ignored --nocapture --test-threads=1

# ---------------------------------------------------------------------------
# Assets and the macOS app
# ---------------------------------------------------------------------------

# Regenerate all platform icon formats from icon/xmail_icon_notext.png (text-free, ADR-0084).
icons:
    ./scripts/make-icons.sh

# Generate the Xcode project from apps/macos/project.yml.
xcodegen: icons
    cd {{macos_dir}} && xcodegen generate

# Universal (arm64 + x86_64) static FFI library for the app target, placed
# where apps/macos/project.yml looks for it.
ffi-lib: ffi-release
    mkdir -p {{macos_dir}}/build/ffi
    lipo -create target/aarch64-apple-darwin/release/libposthutch_ffi.a target/x86_64-apple-darwin/release/libposthutch_ffi.a -output {{macos_dir}}/build/ffi/libposthutch_ffi.a

# Universal Release app packaged as release/Posthutch-<version>.dmg, with
# shipped-binary checks (no debug hooks or test servers, universal, codesign).
dmg: bindings ffi-lib xcodegen
    ./scripts/make-dmg.sh

# Build the macOS app (bindings, FFI library, then the generated project).
build-macos: bindings ffi-lib xcodegen
    cd {{macos_dir}} && xcodebuild -project Posthutch.xcodeproj -scheme Posthutch -configuration Debug -derivedDataPath build/DerivedData build

# Build the app and the XCUITest bundle without running it (works headless).
build-ui-tests: bindings ffi-lib xcodegen
    cd {{macos_dir}} && xcodebuild build-for-testing -project Posthutch.xcodeproj -scheme Posthutch -configuration Debug -derivedDataPath build/DerivedData

# Run the XCUITests (needs a logged-in GUI session; see docs/QA.md).
test-ui: build-ui-tests
    cd {{macos_dir}} && xcodebuild test-without-building -project Posthutch.xcodeproj -scheme Posthutch -configuration Debug -derivedDataPath build/DerivedData -only-testing:PosthutchUITests

# Build and run the macOS app.
run-macos: build-macos
    open {{macos_dir}}/build/DerivedData/Build/Products/Debug/Posthutch.app

# Offscreen UI snapshots (debug build): main window, Settings > Appearance,
# compose window and the toolbar icon sheet, for each theme variant, as PNGs in
# build/snapshots/. Uses the debug data-dir hook with a seeded POP3 account and
# sample rows; the sandboxed app writes into its container, copied out here.
snapshots: build-macos
    rm -rf build/snapshots "$HOME/Library/Containers/org.example.xmailplus/Data/tmp/posthutch-snapshots"
    mkdir -p build/snapshots
    open -n -W {{macos_dir}}/build/DerivedData/Build/Products/Debug/Posthutch.app --args -XMUITestDataDir snapshots -XMUITestSeedPop3 YES -XMSnapshotDir posthutch-snapshots
    cp "$HOME/Library/Containers/org.example.xmailplus/Data/tmp/posthutch-snapshots/"*.png build/snapshots/
    @ls build/snapshots

# Remove build artifacts.
clean:
    cargo clean
    rm -rf {{macos_dir}}/Posthutch.xcodeproj {{macos_dir}}/build build/icons

# Opt-in IMAP integration suite against a real Dovecot (Phase 2 acceptance).
# Needs POSTHUTCH_IT_IMAP_HOST/USER/PASS (throwaway test account) and
# optionally _PORT, _PIN, _STARTTLS. See crates/posthutch-imap/tests/dovecot.rs.
# A throwaway loopback Dovecot: `eval "$(scripts/it-dovecot.sh up DIR)"`, then
# `scripts/it-dovecot.sh down DIR` when done.
it-imap:
    cargo test -p posthutch-imap --test dovecot -- --ignored --nocapture --test-threads=1

# Opt-in POP3 integration test against a real Dovecot (Phase 3 acceptance).
# Needs POSTHUTCH_IT_POP3_* (printed by `scripts/it-dovecot.sh up DIR`).
it-pop3:
    cargo test -p posthutch-pop3 --test dovecot -- --ignored --nocapture --test-threads=1

# Opt-in SMTP integration test against a local Mailpit sink (Phase 3).
# Needs POSTHUTCH_IT_SMTP_* (printed by `scripts/it-smtp-sink.sh up DIR`).
it-smtp:
    cargo test -p posthutch-smtp --test sink -- --ignored --nocapture --test-threads=1
