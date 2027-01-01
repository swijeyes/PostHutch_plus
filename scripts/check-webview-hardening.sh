#!/usr/bin/env bash
# check-webview-hardening.sh — fail if the message WebView is not hardened
# (plan 9.3). Two layers:
#  1. grep: forbidden settings/APIs anywhere in the macOS app sources, and the
#     required ones present in apps/macos/Posthutch/WebView/;
#  2. runtime: compiles the WebView sources with scripts/swift/webview-check
#     and runs it (JS off, non-persistent store, cid: handler, navigation
#     policy, and a live load proving an inline <script> does not run).
# Needs macOS with swiftc (Xcode or the command-line tools).
set -euo pipefail
cd "$(dirname "$0")/.."

APP=apps/macos/Posthutch
WV=$APP/WebView
fail=0
bad() { echo "❌ webview: $*" >&2; fail=1; }

# Forbidden anywhere in the app (any WKWebView must go through WebView/).
forbidden=(
    'allowsContentJavaScript[[:space:]]*=[[:space:]]*true'
    'javaScriptEnabled[[:space:]]*=[[:space:]]*true'
    'WKWebsiteDataStore\.default\('
    'websiteDataStore[[:space:]]*=[[:space:]]*\.default\('
    'loadFileURL'
    'allowFileAccessFromFileURLs'
    'allowUniversalAccessFromFileURLs'
    'WKUserScript'
    'addScriptMessageHandler'
    'evaluateJavaScript'
    'callAsyncJavaScript'
)
for pat in "${forbidden[@]}"; do
    if grep -rEn --include='*.swift' "$pat" "$APP" >/dev/null 2>&1; then
        bad "forbidden pattern /$pat/:"
        grep -rEn --include='*.swift' "$pat" "$APP" | sed 's/^/      /' >&2
    fi
done

# WKWebView may only be constructed inside WebView/.
if grep -rEn --include='*.swift' 'WKWebView\(' "$APP" | grep -v "^$WV/" >/dev/null; then
    bad "WKWebView constructed outside $WV:"
    grep -rEn --include='*.swift' 'WKWebView\(' "$APP" | grep -v "^$WV/" | sed 's/^/      /' >&2
fi
# loadHTMLString only with a nil base URL.
if grep -rEn --include='*.swift' 'loadHTMLString\(' "$APP" | grep -v 'baseURL: nil' >/dev/null; then
    bad "loadHTMLString without baseURL: nil"
fi

required=(
    'WKWebsiteDataStore\.nonPersistent\(\)'
    'allowsContentJavaScript = false'
    'setURLSchemeHandler\(cidHandler, forURLScheme: cidScheme\)'
    'decisionHandler'
    '"X-Content-Type-Options": "nosniff"'
)
for pat in "${required[@]}"; do
    grep -rEq --include='*.swift' "$pat" "$WV" || bad "required pattern /$pat/ missing in $WV"
done

[[ "$fail" -eq 0 ]] || exit 1

# Runtime check.
if ! command -v swiftc >/dev/null 2>&1; then
    echo "❌ webview: swiftc not found (runtime check needs macOS + Xcode tools)" >&2
    exit 1
fi
mkdir -p build/swift
swiftc "$WV"/*.swift scripts/swift/webview-check/main.swift -o build/swift/webview-check
./build/swift/webview-check
echo "✅ check-webview-hardening: static and runtime checks passed"
