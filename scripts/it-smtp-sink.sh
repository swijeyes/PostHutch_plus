#!/usr/bin/env bash
# Throwaway local SMTP sink (Mailpit) for the opt-in SMTP integration test.
#
#   scripts/it-smtp-sink.sh up   <workdir>   # start two sinks, print env
#   scripts/it-smtp-sink.sh down <workdir>   # stop them
#
# Two Mailpit instances bind to 127.0.0.1 only and run as the current user
# (no launchd/brew service): one requires STARTTLS (587-style), one requires
# implicit TLS (465-style). Both require AUTH, accept only recipients at
# example.invalid, and have no relay configured, so nothing can leave the
# machine. Each also serves the captured mail over POP3 with TLS, which the
# test reads back with Posthutch+'s own POP3 client. Synthetic user/password and
# a throwaway self-signed certificate (7 days) live in <workdir>.
#
# Needs: mailpit (brew install mailpit), openssl.
set -euo pipefail

cmd=${1:-}
work=${2:-}
[[ -n "$cmd" && -n "$work" ]] || { echo "usage: $0 up|down <workdir>" >&2; exit 2; }

MAILPIT=${MAILPIT:-/opt/homebrew/bin/mailpit}
IT_USER=ituser IT_PASS=synthetic-test-pass-1
# name smtp-port pop3-port ui-port mode
SINKS=("starttls 11587 11997 18025 --smtp-require-starttls" "tls 11465 11998 18026 --smtp-require-tls")

down() {
    if [[ -f "$work/mailpit.pids" ]]; then
        while read -r pid; do kill "$pid" 2>/dev/null || true; done <"$work/mailpit.pids"
        rm -f "$work/mailpit.pids"
    fi
}

up() {
    mkdir -p "$work/tls" "$work/log"
    chmod 700 "$work"
    if [[ ! -f "$work/tls/cert.pem" ]]; then
        openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes \
            -keyout "$work/tls/key.pem" -out "$work/tls/cert.pem" -days 7 \
            -subj "/CN=localhost" -addext "subjectAltName=DNS:localhost,IP:127.0.0.1" \
            2>/dev/null
        chmod 600 "$work/tls/"*.pem
    fi
    printf '%s:%s\n' "$IT_USER" "$IT_PASS" >"$work/passwd"
    chmod 600 "$work/passwd"
    : >"$work/mailpit.pids"
    for sink in "${SINKS[@]}"; do
        # shellcheck disable=SC2086
        set -- $sink
        "$MAILPIT" \
            --database "$work/$1.db" \
            --listen "127.0.0.1:$4" \
            --smtp "127.0.0.1:$2" \
            --smtp-tls-cert "$work/tls/cert.pem" --smtp-tls-key "$work/tls/key.pem" "$5" \
            --smtp-auth-file "$work/passwd" \
            --smtp-allowed-recipients '@example\.invalid$' \
            --smtp-disable-rdns \
            --pop3 "127.0.0.1:$3" --pop3-auth-file "$work/passwd" \
            --pop3-tls-cert "$work/tls/cert.pem" --pop3-tls-key "$work/tls/key.pem" \
            >"$work/log/mailpit-$1.log" 2>&1 &
        echo $! >>"$work/mailpit.pids"
    done
    sleep 1
    local pin
    pin=$(openssl x509 -in "$work/tls/cert.pem" -outform der | shasum -a 256 | cut -d' ' -f1)
    cat <<EOF
export POSTHUTCH_IT_SMTP_HOST=127.0.0.1 POSTHUTCH_IT_SMTP_STARTTLS_PORT=11587 POSTHUTCH_IT_SMTP_TLS_PORT=11465
export POSTHUTCH_IT_SMTP_POP3_STARTTLS_PORT=11997 POSTHUTCH_IT_SMTP_POP3_TLS_PORT=11998
export POSTHUTCH_IT_SMTP_USER=$IT_USER POSTHUTCH_IT_SMTP_PASS=$IT_PASS POSTHUTCH_IT_SMTP_PIN=$pin
EOF
}

case "$cmd" in
    up) up ;;
    down) down ;;
    *) echo "usage: $0 up|down <workdir>" >&2; exit 2 ;;
esac
