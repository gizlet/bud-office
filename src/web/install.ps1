# Bud Office setup for "{{NAME}}" on Windows, served by the handheld at {{HOST}}.
# It writes %USERPROFILE%\.bud-office (the address, this computer's token and
# the hook script) and adds Bud Office's hooks to {{AGENTS}}. Running it again
# repairs the setup. To remove it:
#   powershell -NoProfile -ExecutionPolicy Bypass -Command "irm http://{{HOST}}:{{PORT}}/uninstall.ps1 | iex"
$ErrorActionPreference = 'Stop'
$utf8 = New-Object System.Text.UTF8Encoding $false
$dir = Join-Path $env:USERPROFILE '.bud-office'
New-Item -ItemType Directory -Force -Path $dir | Out-Null
[IO.File]::WriteAllText((Join-Path $dir 'config.json'), @'
{"hosts": [{{HOSTS_JSON}}], "port": {{PORT}}, "token": "{{TOKEN}}"}
'@, $utf8)
[IO.File]::WriteAllText((Join-Path $dir 'hook.ps1'), @'
{{HOOK_PS1}}
'@, $utf8)

{{MERGE_PS1}}

$hookPath = (Join-Path $dir 'hook.ps1') -replace '\\', '/'
$command = 'powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -File "' + $hookPath + '"'
if ('{{CODEX}}' -eq '1') {
    $codexHome = if ($env:CODEX_HOME) { $env:CODEX_HOME } else { Join-Path $env:USERPROFILE '.codex' }
    Update-BudOfficeHooks (Join-Path $codexHome 'hooks.json') 'add' "$command codex" @({{CODEX_EVENTS_PS}}) @('SessionEnd')
}
if ('{{CLAUDE}}' -eq '1') {
    $claudeHome = if ($env:CLAUDE_CONFIG_DIR) { $env:CLAUDE_CONFIG_DIR } else { Join-Path $env:USERPROFILE '.claude' }
    Update-BudOfficeHooks (Join-Path $claudeHome 'settings.json') 'add' "$command claude" @({{CLAUDE_EVENTS_PS}}) @('SessionEnd')
}

$reached = $true
try {
    Invoke-WebRequest -UseBasicParsing -Method Post -TimeoutSec 5 -Uri 'http://{{HOST}}:{{PORT}}/v1/hello/{{TOKEN}}' | Out-Null
} catch { $reached = $false }
Write-Host ''
Write-Host 'Bud Office is set up on this PC.'
if ('{{CODEX}}' -eq '1') {
    Write-Host '- Codex: trust the new hooks once: /hooks in the CLI, or Settings > Hooks in the app.'
}
if ('{{CLAUDE}}' -eq '1') {
    Write-Host '- Claude Code: new sessions report to the office; restart the ones already open.'
}
if (-not $reached) {
    Write-Host '! The handheld did not answer. Keep Bud Office open on it and on the same network.'
}
