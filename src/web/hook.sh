#!/bin/sh
# Bud Office: forwards one Codex or Claude Code hook event to the handheld.
# Usage: hook.sh codex|claude, with the event's JSON on stdin.
# Written by the Bud Office pairing page; the handheld's address and this
# computer's token are in ./config. It prints nothing and always succeeds,
# so the agent never waits on the handheld.
agent=$1
dir=$(cd "$(dirname "$0")" && pwd) || exit 0
. "$dir/config" 2>/dev/null || exit 0
# A private folder (mode 700) for the event and its shortened copy.
work=$(mktemp -d "${TMPDIR:-/tmp}/bud-office.XXXXXX") || exit 0
tmp=$work/event
cat >"$tmp"
(
	# A large event (a long reply or tool output) is shortened field by field,
	# so the session and event names survive; plain cutting is the fallback.
	limit=49152
	if [ "$(wc -c <"$tmp")" -gt "$limit" ]; then
		osascript -l JavaScript -e '
function run(argv) {
  const text = $.NSString.stringWithContentsOfFileEncodingError(argv[0], $.NSUTF8StringEncoding, null).js;
  const clip = (v) => typeof v === "string" ? (v.length > 2000 ? v.slice(0, 2000) + "..." : v)
    : Array.isArray(v) ? v.slice(0, 40).map(clip)
    : v && typeof v === "object" ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, clip(x)]))
    : v;
  return JSON.stringify(clip(JSON.parse(text)));
}' "$tmp" >"$work/small" && [ -s "$work/small" ] && mv -f "$work/small" "$tmp"
	fi
	for host in $BUD_HOSTS; do
		if head -c "$limit" "$tmp" | curl -fsS -m 3 --connect-timeout 1 -o /dev/null -X POST \
			-H 'Content-Type: application/json' --data-binary @- \
			"http://$host:$BUD_PORT/v1/hook/$agent/$BUD_TOKEN"; then
			break
		fi
	done
	rm -rf "$work"
) </dev/null >/dev/null 2>&1 &
exit 0
