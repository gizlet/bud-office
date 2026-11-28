# Bud Office: forwards one Codex or Claude Code hook event to the handheld.
# Usage: hook.ps1 codex|claude, with the event's JSON on stdin.
# Written by the Bud Office pairing page; the handheld's address and this
# computer's token are in config.json. It prints nothing and always succeeds.
param([string]$Agent)
$ErrorActionPreference = 'SilentlyContinue'
try {
    $dir = Split-Path -Parent $MyInvocation.MyCommand.Path
    $cfg = [IO.File]::ReadAllText((Join-Path $dir 'config.json')) | ConvertFrom-Json
    $stdin = [Console]::OpenStandardInput()
    $kept = New-Object IO.MemoryStream
    $buf = New-Object byte[] 65536
    while (($n = $stdin.Read($buf, 0, $buf.Length)) -gt 0) {
        $room = 16384 - $kept.Length
        if ($room -gt 0) { $kept.Write($buf, 0, [int][Math]::Min($n, $room)) }
    }
    $body = $kept.ToArray()
    foreach ($h in $cfg.hosts) {
        try {
            $req = [Net.HttpWebRequest]::Create("http://${h}:$($cfg.port)/v1/hook/$Agent/$($cfg.token)")
            $req.Method = 'POST'
            $req.ContentType = 'application/json'
            $req.Timeout = 2000
            $req.ReadWriteTimeout = 2000
            $req.Proxy = $null
            $req.ContentLength = $body.Length
            $out = $req.GetRequestStream()
            $out.Write($body, 0, $body.Length)
            $out.Close()
            $req.GetResponse().Close()
            break
        } catch {}
    }
} catch {}
exit 0
