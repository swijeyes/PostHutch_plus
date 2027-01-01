#!/usr/bin/env bash
# Throwaway local Dovecot for the opt-in IMAP/POP3 integration suites.
#
#   scripts/it-dovecot.sh up   <workdir>   # start Dovecot + TLS fronts, print env
#   scripts/it-dovecot.sh down <workdir>   # stop everything started by `up`
#
# Everything binds to 127.0.0.1 only, runs as the current user (no daemon,
# no launchd/brew service), uses a synthetic user with a synthetic password
# and a throwaway self-signed certificate (7 days) generated into <workdir>.
#
# TLS is terminated by socat in front of Dovecot's loopback-only plaintext
# listeners: on macOS, Dovecot 2.4.5's own TLS (implicit and STARTTLS) drops
# every session right after login (the login process's post-auth TLS proxy
# closes the socketpair; reproducible with `openssl s_client`), see
# docs/DECISIONS.md ADR-0023. Our clients only ever see TLS.
#
# Needs: dovecot (brew install dovecot), socat (brew install socat), openssl.
set -euo pipefail

cmd=${1:-}
work=${2:-}
[[ -n "$cmd" && -n "$work" ]] || { echo "usage: $0 up|down <workdir>" >&2; exit 2; }

BREW_PREFIX=${BREW_PREFIX:-/opt/homebrew}
DOVECOT=${DOVECOT:-$BREW_PREFIX/opt/dovecot/sbin/dovecot}
SOCAT=${SOCAT:-$BREW_PREFIX/bin/socat}
# Unix socket paths are limited to 104 bytes on macOS, so Dovecot's runtime
# sockets live in a short private directory.
RUN_DIR=${POSTHUTCH_IT_RUN_DIR:-/tmp/xmpdv-$(id -u)}

IMAP_PLAIN=11143 IMAPS=11993 POP3_PLAIN=11110 POP3S=11995
IT_USER=ituser IT_PASS=synthetic-test-pass-1

down() {
    if [[ -f "$work/dovecot.conf" ]]; then
        "$DOVECOT" -c "$work/dovecot.conf" stop 2>/dev/null || true
    fi
    if [[ -f "$work/socat.pids" ]]; then
        while read -r pid; do kill "$pid" 2>/dev/null || true; done <"$work/socat.pids"
        rm -f "$work/socat.pids"
    fi
    rm -rf "$RUN_DIR"
}

up() {
    mkdir -p "$work"/{state,log,home,tls}
    chmod 700 "$work"
    mkdir -p "$RUN_DIR" && chmod 700 "$RUN_DIR"
    if [[ ! -f "$work/tls/both.pem" ]]; then
        openssl req -x509 -newkey ec -pkeyopt ec_paramgen_curve:prime256v1 -nodes \
            -keyout "$work/tls/key.pem" -out "$work/tls/cert.pem" -days 7 \
            -subj "/CN=localhost" -addext "subjectAltName=DNS:localhost,IP:127.0.0.1" \
            2>/dev/null
        cat "$work/tls/cert.pem" "$work/tls/key.pem" >"$work/tls/both.pem"
        chmod 600 "$work/tls/"*.pem
    fi
    printf '%s:{PLAIN}%s::::::\n' "$IT_USER" "$IT_PASS" >"$work/passwd"
    chmod 600 "$work/passwd"
    local me grp
    me=$(id -un)
    grp=$(id -gn)
    cat >"$work/dovecot.conf" <<EOF
dovecot_config_version = 2.4.5
dovecot_storage_version = 2.4.5
base_dir = $RUN_DIR
state_dir = $work/state
log_path = $work/log/dovecot.log
info_log_path = $work/log/dovecot.log
protocols {
  imap = yes
  pop3 = yes
}
listen = 127.0.0.1
default_internal_user = $me
default_internal_group = $grp
default_login_user = $me
mail_uid = $me
mail_gid = $grp
first_valid_uid = 500
# macOS rejects any RLIMIT_DATA other than RLIM_INFINITY (2^63-1).
default_vsz_limit = 9223372036854775807
default_process_limit = 20
mail_home = $work/home/%{user}
mail_driver = maildir
mail_path = ~/Maildir
namespace inbox {
  inbox = yes
  separator = /
  # SPECIAL-USE folders so the FFI suites (just it-ffi, it-ffi-send)
  # exercise delete-to-Trash, archive, drafts, and Sent copies.
  mailbox Trash {
    special_use = \\Trash
    auto = create
  }
  mailbox Archive {
    special_use = \\Archive
    auto = create
  }
  # Drafts and Sent for the Phase 5 send suite (just it-ffi-send).
  mailbox Drafts {
    special_use = \\Drafts
    auto = create
  }
  mailbox Sent {
    special_use = \\Sent
    auto = create
  }
}
# Plaintext only on loopback, behind the socat TLS fronts (see header).
ssl = no
auth_allow_cleartext = yes
auth_mechanisms = plain login
passdb passwd-file {
  passwd_file_path = $work/passwd
}
userdb static {
  fields {
    uid = $me
    gid = $grp
    home = $work/home/%{user}
  }
}
pop3_uidl_format = %{uidvalidity | hex(8)}%{uid | hex(8)}
service imap-login {
  chroot =
  inet_listener imap {
    port = $IMAP_PLAIN
  }
}
service pop3-login {
  chroot =
  inet_listener pop3 {
    port = $POP3_PLAIN
  }
}
service anvil {
  chroot =
}
service imap-urlauth-login {
  chroot =
}
EOF
    "$DOVECOT" -c "$work/dovecot.conf"
    : >"$work/socat.pids"
    for pair in "$IMAPS:$IMAP_PLAIN" "$POP3S:$POP3_PLAIN"; do
        "$SOCAT" "openssl-listen:${pair%%:*},bind=127.0.0.1,reuseaddr,fork,cert=$work/tls/both.pem,verify=0,min-proto-version=TLS1.2" \
            "tcp:127.0.0.1:${pair##*:}" >"$work/log/socat-${pair%%:*}.log" 2>&1 &
        echo $! >>"$work/socat.pids"
    done
    sleep 1
    local pin
    pin=$(openssl x509 -in "$work/tls/cert.pem" -outform der | shasum -a 256 | cut -d' ' -f1)
    cat <<EOF
export POSTHUTCH_IT_IMAP_HOST=127.0.0.1 POSTHUTCH_IT_IMAP_PORT=$IMAPS
export POSTHUTCH_IT_IMAP_USER=$IT_USER POSTHUTCH_IT_IMAP_PASS=$IT_PASS POSTHUTCH_IT_IMAP_PIN=$pin
export POSTHUTCH_IT_POP3_HOST=127.0.0.1 POSTHUTCH_IT_POP3_PORT=$POP3S POSTHUTCH_IT_POP3_IMAP_PORT=$IMAPS
export POSTHUTCH_IT_POP3_USER=$IT_USER POSTHUTCH_IT_POP3_PASS=$IT_PASS POSTHUTCH_IT_POP3_PIN=$pin
EOF
}

case "$cmd" in
    up) up ;;
    down) down ;;
    *) echo "usage: $0 up|down <workdir>" >&2; exit 2 ;;
esac
