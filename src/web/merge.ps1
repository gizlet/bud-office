# Adds or removes Bud Office's hooks in an agent's JSON settings file.
# Handlers whose command mentions ".bud-office/hook" are ours; every other key
# and hook in the file is kept. A file that is not JSON is left alone. Before
# the first change the file is copied to FILE.bud-office-backup.
function Update-BudOfficeHooks([string]$File, [string]$Mode, [string]$Command, [string[]]$Events, [string[]]$SyncEvents) {
    $text = $null
    if (Test-Path -LiteralPath $File) { $text = [IO.File]::ReadAllText($File) }
    if ($text -and $text.Trim()) {
        try { $config = $text | ConvertFrom-Json } catch { throw "$File is not valid JSON, so it was left unchanged." }
        if ($config -isnot [Management.Automation.PSCustomObject]) { throw "$File does not hold a JSON object, so it was left unchanged." }
        $backup = "$File.bud-office-backup"
        if (-not (Test-Path -LiteralPath $backup)) { [IO.File]::WriteAllText($backup, $text, $utf8) }
    } elseif ($Mode -eq 'remove') {
        return
    } else {
        $config = New-Object PSObject
    }
    $hooks = $config.hooks
    if ($null -eq $hooks -or $hooks -isnot [Management.Automation.PSCustomObject]) {
        if ($Mode -eq 'remove') { return }
        $hooks = New-Object PSObject
    }
    $removed = 0
    foreach ($prop in @($hooks.PSObject.Properties)) {
        if ($prop.Value -isnot [Array]) { continue }
        $groups = @()
        foreach ($group in $prop.Value) {
            if ($null -ne $group -and $group.PSObject.Properties['hooks'] -and $group.hooks -is [Array]) {
                $kept = @($group.hooks | Where-Object { -not ($_.command -is [string] -and $_.command.Contains('.bud-office/hook')) })
                $removed += $group.hooks.Count - $kept.Count
                if ($kept.Count -eq 0) { continue }
                $group.hooks = $kept
            }
            $groups += , $group
        }
        if ($groups.Count -eq 0) { $hooks.PSObject.Properties.Remove($prop.Name) } else { $hooks.($prop.Name) = $groups }
    }
    if ($Mode -eq 'remove' -and $removed -eq 0) { return }
    if ($Mode -eq 'add') {
        $add = @()
        foreach ($name in $Events) { $add += , @($name, [pscustomobject]@{ type = 'command'; command = $Command; async = $true; timeout = 10 }) }
        foreach ($name in $SyncEvents) { $add += , @($name, [pscustomobject]@{ type = 'command'; command = $Command; timeout = 3 }) }
        foreach ($pair in $add) {
            $group = [pscustomobject]@{ hooks = @($pair[1]) }
            if ($hooks.PSObject.Properties[$pair[0]]) {
                $hooks.($pair[0]) = @($hooks.($pair[0])) + @($group)
            } else {
                $hooks | Add-Member -NotePropertyName $pair[0] -NotePropertyValue @($group)
            }
        }
    }
    if (@($hooks.PSObject.Properties).Count -gt 0) {
        if ($config.PSObject.Properties['hooks']) { $config.hooks = $hooks } else { $config | Add-Member -NotePropertyName 'hooks' -NotePropertyValue $hooks }
    } elseif ($config.PSObject.Properties['hooks']) {
        $config.PSObject.Properties.Remove('hooks')
    }
    New-Item -ItemType Directory -Force -Path (Split-Path -Parent $File) | Out-Null
    [IO.File]::WriteAllText($File, ($config | ConvertTo-Json -Depth 32) + "`n", $utf8)
    Write-Host "updated $File"
}
