#!/bin/sh
# Bud Office: forwards one Codex or Claude Code hook event to the handheld.
# Usage: hook.sh codex|claude, with the event's JSON on stdin.
# Written by the Bud Office pairing page; the handheld's address and this
# computer's token are in ./config. It prints nothing and always succeeds,
# so the agent never waits on the handheld.
agent=$1
dir=$(cd "$(dirname "$0")" && pwd) || exit 0
. "$dir/config" 2>/dev/null || exit 0
tmp=$(mktemp "${TMPDIR:-/tmp}/bud-office.XXXXXX") || exit 0
cat >"$tmp"
(
	for host in $BUD_HOSTS; do
		if head -c 16384 "$tmp" | curl -fsS -m 3 --connect-timeout 1 -o /dev/null -X POST \
			-H 'Content-Type: application/json' --data-binary @- \
			"http://$host:$BUD_PORT/v1/hook/$agent/$BUD_TOKEN"; then
			break
		fi
	done
	rm -f "$tmp"
) </dev/null >/dev/null 2>&1 &
exit 0
