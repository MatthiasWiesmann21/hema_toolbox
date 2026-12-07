# hema-title: Temp-Dateien-Grösse
# hema-description: Zeigt, wie viel Platz temporäre Dateien belegen. Löscht nichts.
# hema-category: System
# hema-admin: false

Write-Output "=== Temporäre Dateien ==="
$paths = @($env:TEMP, 'C:\Windows\Temp')
foreach ($p in $paths) {
    if (Test-Path $p) {
        try {
            $size = (Get-ChildItem $p -Recurse -Force -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum
            Write-Output ($p + " : " + [math]::Round($size / 1MB) + " MB")
        } catch {
            Write-Output ($p + " : nicht lesbar")
        }
    }
}
Write-Output ""
Write-Output "Hinweis: Die Datenträgerbereinigung (cleanmgr) kann diese Dateien sicher entfernen."
