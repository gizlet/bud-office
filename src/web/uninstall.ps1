# Removes Bud Office from this PC: its hooks in Codex and Claude Code, and
# %USERPROFILE%\.bud-office. Other hooks and settings are kept.
$ErrorActionPreference = 'Stop'
$utf8 = New-Object System.Text.UTF8Encoding $false

{{MERGE_PS1}}

$codexHome = if ($env:CODEX_HOME) { $env:CODEX_HOME } else { Join-Path $env:USERPROFILE '.codex' }
$claudeHome = if ($env:CLAUDE_CONFIG_DIR) { $env:CLAUDE_CONFIG_DIR } else { Join-Path $env:USERPROFILE '.claude' }
Update-BudOfficeHooks (Join-Path $codexHome 'hooks.json') 'remove' '' @() @()
Update-BudOfficeHooks (Join-Path $claudeHome 'settings.json') 'remove' '' @() @()
$dir = Join-Path $env:USERPROFILE '.bud-office'
if (Test-Path -LiteralPath $dir) { Remove-Item -LiteralPath $dir -Recurse -Force }
Write-Host 'Bud Office was removed from this PC.'
