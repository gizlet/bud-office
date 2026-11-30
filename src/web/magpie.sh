#!/bin/sh
set -eu
dir="$(dirname "$0")"
. "$dir/config"
snapshot=$(/usr/bin/curl --noproxy '*' -fsS -m 2 --max-filesize 524288 \
	http://127.0.0.1:3425/v1/magpie/concurrency 2>/dev/null) || exit 0
body=$(printf '%s' "$snapshot" | /usr/bin/osascript -l JavaScript "$dir/magpie.js" "${BUD_CODEX_HOME:-}" "$dir/magpie-state.json") || exit 1
for host in $BUD_HOSTS; do
	if printf '%s' "$body" | /usr/bin/curl -fsS -m 2 --connect-timeout 1 -o /dev/null \
		-H 'Content-Type: application/json' --data-binary @- \
		"http://$host:$BUD_PORT/v1/magpie/$BUD_TOKEN" 2>/dev/null; then
		exit 0
	fi
done
exit 1
