#!/bin/sh
# Removes Bud Office from this Mac: its hooks in Codex and Claude Code, and
# ~/.bud-office. Other hooks and settings are kept.
set -eu
tmp=$(mktemp "${TMPDIR:-/tmp}/bud-office-merge.XXXXXX")
cat >"$tmp" <<'BUD_OFFICE_EOF'
{{MERGE_JS}}
BUD_OFFICE_EOF
for file in "${CODEX_HOME:-$HOME/.codex}/hooks.json" "${CLAUDE_CONFIG_DIR:-$HOME/.claude}/settings.json"; do
	if [ -f "$file" ]; then
		/usr/bin/osascript -l JavaScript "$tmp" "$file" remove any none
	fi
done
rm -f "$tmp"
plist="$HOME/Library/LaunchAgents/io.gizlet.bud-office.magpie.plist"
if [ -f "$plist" ]; then
	launchctl bootout "gui/$(id -u)/io.gizlet.bud-office.magpie" 2>/dev/null || :
	rm -f "$plist"
fi
rm -rf "$HOME/.bud-office"
echo "Bud Office was removed from this Mac. / 已从这台 Mac 移除牛马办公室。"
