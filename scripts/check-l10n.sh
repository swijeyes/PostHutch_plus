#!/usr/bin/env bash
# check-l10n.sh — grep-based guard for localisable AppKit copy (docs/LOCALIZATION.md).
#
# Fails when a raw string literal is passed straight to one of the AppKit
# sinks that users read: NSAlert.messageText / informativeText,
# addButton(withTitle:), NSMenuItem(title:), NSButton(title:) and
# postStatusMessage(). Such copy must be wrapped in String(localized:) so it
# lands in apps/macos/Posthutch/Localizable.xcstrings.
#
# Limits (deliberate, keep it simple):
#   * line-based regex: a literal on the line after the sink is not seen;
#   * ternaries (`cond ? "A" : "B"`) and literals in variables are not seen;
#   * UILogic/ and test folders are out of scope (pure logic, headless checks);
#   * empty literals ("") are ignored;
#   * a line containing `l10n-ignore` is exempt (use sparingly, say why);
#   * files in PENDING_FILES are a known backlog owned by Opus (sensitive
#     paths, see CLAUDE.md) and are reported but do not fail the check.
set -euo pipefail
cd "$(dirname "$0")/.."

ROOT="apps/macos/Posthutch"
PENDING_FILES=()

SINK='(messageText|informativeText)[[:space:]]*=[[:space:]]*"[^"]|addButton\(withTitle:[[:space:]]*"[^"]|NSMenuItem\(title:[[:space:]]*"[^"]|NSButton\(title:[[:space:]]*"[^"]|postStatusMessage\([[:space:]]*"[^"]'

is_pending() {
    local rel="${1#"$ROOT/"}"
    for p in ${PENDING_FILES[@]+"${PENDING_FILES[@]}"}; do [[ "$rel" == "$p" ]] && return 0; done
    return 1
}

fail=0
pending=0
while IFS= read -r file; do
    case "$file" in
        */UILogic/*|*/Tests/*|*/PosthutchUITests/*) continue ;;
    esac
    while IFS= read -r hit; do
        [[ -z "$hit" ]] && continue
        if [[ "$hit" == *l10n-ignore* ]]; then continue; fi
        if is_pending "$file"; then
            printf '…  pending (Opus backlog) %s\n' "$hit" >&2
            pending=$((pending + 1))
        else
            printf '❌ raw literal in user-visible AppKit sink: %s\n' "$hit" >&2
            fail=1
        fi
    done < <(grep -nE "$SINK" "$file" | sed "s|^|$file:|" || true)
done < <(find "$ROOT" -name '*.swift' | sort)

if [[ "$fail" -ne 0 ]]; then
    echo "check-l10n: wrap the copy in String(localized: \"...\") (see docs/LOCALIZATION.md)" >&2
    exit 1
fi
echo "✅ check-l10n passed (pending Opus backlog lines: $pending)"
