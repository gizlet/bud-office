#!/bin/sh
# Bud Office setup for "{{NAME}}" on macOS, served by the handheld at {{HOST}}.
# It writes ~/.bud-office (the address, this computer's token and the hook
# script) and adds Bud Office's hooks to {{AGENTS}}. Running it again repairs
# the setup. To remove it: curl -fsSL http://{{HOST}}:{{PORT}}/uninstall.sh | sh
set -eu
dir="$HOME/.bud-office"
mkdir -p "$dir"
chmod 700 "$dir"
cat >"$dir/config" <<'BUD_OFFICE_EOF'
BUD_HOSTS='{{HOSTS}}'
BUD_PORT={{PORT}}
BUD_TOKEN={{TOKEN}}
BUD_OFFICE_EOF
chmod 600 "$dir/config"
cat >"$dir/hook.sh" <<'BUD_OFFICE_EOF'
{{HOOK_SH}}
BUD_OFFICE_EOF
chmod 700 "$dir/hook.sh"
cat >"$dir/merge.js" <<'BUD_OFFICE_EOF'
{{MERGE_JS}}
BUD_OFFICE_EOF

merge() {
	/usr/bin/osascript -l JavaScript "$dir/merge.js" "$@"
}

if [ "{{CODEX}}" = 1 ]; then
	codex_home=${CODEX_HOME:-$HOME/.codex}
	merge "$codex_home/hooks.json" add codex "/bin/sh \"$dir/hook.sh\" codex" {{CODEX_EVENTS}} -- SessionEnd
fi
if [ "{{CLAUDE}}" = 1 ]; then
	claude_home=${CLAUDE_CONFIG_DIR:-$HOME/.claude}
	merge "$claude_home/settings.json" add claude "/bin/sh \"$dir/hook.sh\" claude" {{CLAUDE_EVENTS}} -- SessionEnd
fi

if curl -fsS -m 5 -o /dev/null -X POST "http://{{HOST}}:{{PORT}}/v1/hello/{{TOKEN}}"; then
	reached=1
else
	reached=0
fi
echo
echo "Bud Office is set up on this Mac. / 牛马办公室已在这台 Mac 上配置好。"
if [ "{{CODEX}}" = 1 ]; then
	echo "- Codex: trust the new hooks once: /hooks in the CLI, or Settings > Hooks in the app."
	echo "  Codex：在 CLI 输入 /hooks，或在应用的「设置 > Hooks」里信任新的 Hook。"
fi
if [ "{{CLAUDE}}" = 1 ]; then
	echo "- Claude Code: new sessions report to the office; restart the ones already open."
	echo "  Claude Code：新开的会话会上报，已打开的会话请重启。"
fi
if [ "$reached" = 0 ]; then
	echo "! The handheld did not answer. Keep Bud Office open on it and on the same network."
	echo "! 掌机没有响应。请在掌机上保持牛马办公室打开，并连在同一个网络。"
fi
