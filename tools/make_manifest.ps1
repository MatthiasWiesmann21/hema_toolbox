# Writes installer\update.json: newest installer per app with SHA256.
# The toolbox's online update downloads update.json from the latest GitHub
# release and verifies every downloaded installer against these hashes.
param([string]$dir = (Join-Path $PSScriptRoot '..\installer'))
$ErrorActionPreference = 'Stop'
$pattern = '^(hema_[a-z0-9_]+)-Setup-(\d+(?:\.\d+)*)\.exe$'
$newest = @{}
foreach ($f in Get-ChildItem -LiteralPath $dir -Filter 'hema_*-Setup-*.exe') {
    if ($f.Name -notmatch $pattern) { continue }
    # Copy the groups first: the next -match/-notmatch overwrites $Matches.
    $id = $Matches[1]; $text = $Matches[2]
    $v = $text; if ($v -notmatch '\.') { $v += '.0' }
    $ver = [version]$v
    if (-not $newest.ContainsKey($id) -or $ver -gt $newest[$id].ver) {
        $newest[$id] = @{ ver = $ver; text = $text; file = $f }
    }
}
$apps = foreach ($id in ($newest.Keys | Sort-Object)) {
    $e = $newest[$id]
    [ordered]@{
        id      = $id
        version = $e.text
        file    = $e.file.Name
        size    = $e.file.Length
        sha256  = (Get-FileHash -LiteralPath $e.file.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    }
}
$manifest = [ordered]@{ schema = 1; generated = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ'); apps = @($apps) }
$out = Join-Path $dir 'update.json'
[IO.File]::WriteAllText($out, ($manifest | ConvertTo-Json -Depth 4), (New-Object Text.UTF8Encoding $false))
Write-Output "wrote $out ($(@($apps).Count) apps)"
