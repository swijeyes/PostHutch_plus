#!/usr/bin/env bash
# check-identifiers.sh — fail if the display-only `+` from "Posthutch+" leaks into
# any machine identifier.
#
# Posthutch+ is a display string only. Everything the system registers must use the
# stem `posthutch` (plan, "Naming" section). `+` is invalid in bundle ids and
# Cargo crate names and is misread in URLs, shells, and installers, so it must
# never appear in a crate name, a bundle identifier, an executable name, or any
# tracked file path.
set -euo pipefail
cd "$(dirname "$0")/.."

fail=0
err() { printf '❌ %s\n' "$1" >&2; fail=1; }

# 1. Crate names (Cargo.toml `name = "..."`) must not contain '+'.
while IFS= read -r manifest; do
    name=$(sed -n 's/^name[[:space:]]*=[[:space:]]*"\(.*\)".*/\1/p' "$manifest" | head -1)
    if [[ "$name" == *+* ]]; then
        err "crate name '$name' in $manifest contains '+'"
    fi
done < <(find crates -name Cargo.toml -maxdepth 2)

# 2. No tracked file or directory path may contain '+'. (The containing folder
#    "Posthutch+" is outside the repo and is not tracked, so it is not scanned.)
if git rev-parse --is-inside-work-tree >/dev/null 2>&1; then
    while IFS= read -r path; do
        [[ "$path" == *+* ]] && err "tracked path contains '+': $path"
    done < <(git ls-files)
fi

# 3. Bundle identifier / executable / AppUserModelID strings must not contain
#    '+'. We grep the macOS project and plist sources for the registered keys.
check_key_no_plus() {
    local key="$1"
    while IFS= read -r line; do
        # Pull the value after the key and flag a '+' in it.
        value=$(printf '%s' "$line" | sed -E "s/.*$key[\"<>/:= ]*//")
        if [[ "$value" == *+* ]]; then
            err "$key value contains '+': $line"
        fi
    done < <(grep -RIn --include='*.yml' --include='*.plist' --include='*.strings' \
                  --include='*.xcconfig' -e "$key" apps/ 2>/dev/null || true)
}
check_key_no_plus "CFBundleIdentifier"
check_key_no_plus "CFBundleExecutable"
check_key_no_plus "PRODUCT_BUNDLE_IDENTIFIER"
check_key_no_plus "bundleIdPrefix"

if [[ "$fail" -eq 0 ]]; then
    echo "✅ check-identifiers: no '+' in any machine identifier"
fi
exit "$fail"
