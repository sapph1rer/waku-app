#!/usr/bin/env bash
# Installs or updates waku-server next to what already runs on the server. push.ps1 copies this folder and the program there and runs it.
#   bash setup.sh [domain]        bash setup.sh --remove   (takes it off again; the accounts in /var/lib/waku stay)
# Safe to run again. It never edits another program's files: Caddy gets a second file that includes both, because
# Ghosting's own setup writes /etc/caddy/Caddyfile anew every time.
set -euo pipefail
cd "$(dirname "$0")"
[ "$(id -u)" = 0 ] || { echo "Run it as root (sudo)." >&2; exit 1; }
dropin=/etc/systemd/system/caddy.service.d/waku.conf
if [ "${1:-}" = --remove ]; then
    rm -f "$dropin"
    systemctl daemon-reload
    systemctl reload caddy
    systemctl disable -q --now waku-server || true
    rm -f /etc/caddy/waku.caddyfile /etc/caddy/all.caddyfile /etc/systemd/system/waku-server.service /usr/local/bin/waku-server /usr/local/bin/waku-server.old
    systemctl daemon-reload
    echo "Removed. The accounts are still in /var/lib/private/waku."
    exit 0
fi
domain=${1:-waku.ghostrelay.link}
[[ $domain =~ ^[a-z0-9.-]+$ ]] || { echo "Not a domain: $domain" >&2; exit 2; }
[ -f waku-server ] || { echo "The program is missing next to this script." >&2; exit 1; }
command -v caddy >/dev/null && [ -f /etc/caddy/Caddyfile ] || { echo "Caddy is not set up on this server." >&2; exit 1; }

up() { for _ in $(seq 20); do [ "$(curl -s -m 2 http://127.0.0.1:8090/health)" = ok ] && return; sleep 0.5; done; return 1; }
if ! cmp -s waku-server /usr/local/bin/waku-server || ! cmp -s waku-server.service /etc/systemd/system/waku-server.service || ! systemctl is-active -q waku-server; then
    if ! systemctl is-active -q waku-server && ss -ltnH 'sport = :8090' | grep -q .; then echo "Port 8090 is already used by another program." >&2; exit 1; fi
    old=
    if [ -f /usr/local/bin/waku-server ]; then cp -p /usr/local/bin/waku-server /usr/local/bin/waku-server.old; old=1; fi
    install -m 755 waku-server /usr/local/bin/waku-server.new
    mv /usr/local/bin/waku-server.new /usr/local/bin/waku-server
    install -m 644 waku-server.service /etc/systemd/system/waku-server.service
    systemctl daemon-reload
    systemctl enable -q waku-server
    systemctl restart waku-server || true
    if ! up; then
        journalctl -u waku-server -n 15 --no-pager >&2
        if [ -n "$old" ]; then
            mv /usr/local/bin/waku-server.old /usr/local/bin/waku-server
            systemctl restart waku-server
            up && echo "The new version didn't start. The previous one is running again." >&2
        else
            systemctl disable -q --now waku-server || true
        fi
        exit 1
    fi
fi

# checked in a copy first: a mistake must not take the other sites down
new=$(mktemp -d)
trap 'rm -rf "$new"' EXIT
sed "s/waku\.ghostrelay\.link/$domain/" waku.caddyfile >"$new/waku.caddyfile"
printf 'import /etc/caddy/Caddyfile\nimport %s/waku.caddyfile\n' "$new" >"$new/all.caddyfile"
caddy validate --config "$new/all.caddyfile" --adapter caddyfile >"$new/log" 2>&1 || { cat "$new/log" >&2; echo "Caddy refused the settings; nothing about it was changed." >&2; exit 1; }
install -m 644 "$new/waku.caddyfile" /etc/caddy/waku.caddyfile
printf '# Written by Waku'"'"'s setup.sh; caddy.service.d/waku.conf makes Caddy read this file.\nimport /etc/caddy/Caddyfile\nimport /etc/caddy/waku.caddyfile\n' >/etc/caddy/all.caddyfile
mkdir -p "$(dirname "$dropin")"
cat >"$dropin" <<'CONF'
[Service]
ExecStart=
ExecStart=/usr/bin/caddy run --environ --config /etc/caddy/all.caddyfile --adapter caddyfile
ExecReload=
ExecReload=/usr/bin/caddy reload --config /etc/caddy/all.caddyfile --adapter caddyfile --force
CONF
systemctl daemon-reload
if ! systemctl reload caddy; then # a reload that fails leaves the running settings as they were
    rm -f "$dropin"
    systemctl daemon-reload
    echo "Caddy didn't take the settings; it goes on as before." >&2
    exit 1
fi

echo "waku-server is running ($(ps -o rss= -C waku-server | awk '{ printf "%.1f MB", $1 / 1024 }'))."
insecure=
[[ $domain == *.localhost ]] && insecure=-k
for _ in $(seq 30); do
    [ "$(curl -s $insecure -m 3 "https://$domain/health" 2>/dev/null || true)" = ok ] && { echo "Ready: https://$domain"; exit 0; }
    sleep 2
done
echo "But https://$domain doesn't answer yet. Add a DNS record: A, name '${domain%%.*}', this server's address, DNS only (grey cloud). Then run this again." >&2
exit 1
