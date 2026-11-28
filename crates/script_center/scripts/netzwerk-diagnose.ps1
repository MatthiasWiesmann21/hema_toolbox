# hema-title: Netzwerk-Diagnose
# hema-description: Prüft Verbindung, Gateway und DNS-Auflösung. Read-only, verändert nichts.
# hema-category: Netzwerk
# hema-admin: false

Write-Output "=== Netzwerk-Diagnose ==="
Write-Output ""

Write-Output "--- Aktive Adapter ---"
Get-NetAdapter | Where-Object Status -eq 'Up' | Format-Table Name, InterfaceDescription, LinkSpeed -AutoSize | Out-String -Width 200 | Write-Output

Write-Output "--- IP-Konfiguration ---"
Get-NetIPConfiguration | Where-Object { $_.NetAdapter.Status -eq 'Up' } | ForEach-Object {
    Write-Output ("Adapter: " + $_.InterfaceAlias)
    Write-Output ("  IPv4:    " + ($_.IPv4Address.IPAddress -join ', '))
    Write-Output ("  Gateway: " + ($_.IPv4DefaultGateway.NextHop -join ', '))
    Write-Output ("  DNS:     " + ($_.DNSServer.ServerAddresses -join ', '))
}
Write-Output ""

Write-Output "--- Gateway erreichbar? ---"
$gw = (Get-NetRoute -DestinationPrefix '0.0.0.0/0' -ErrorAction SilentlyContinue | Select-Object -First 1).NextHop
if ($gw) {
    $ok = Test-Connection -ComputerName $gw -Count 2 -Quiet -ErrorAction SilentlyContinue
    Write-Output ("Gateway $gw : " + $(if ($ok) { 'OK' } else { 'NICHT ERREICHBAR' }))
} else {
    Write-Output "Kein Standard-Gateway gefunden."
}
Write-Output ""

Write-Output "--- DNS-Auflösung ---"
try {
    $r = Resolve-DnsName -Name 'www.microsoft.com' -ErrorAction Stop | Select-Object -First 1
    Write-Output ("www.microsoft.com -> " + $r.IPAddress)
} catch {
    Write-Output "DNS-Auflösung fehlgeschlagen."
}
Write-Output ""

Write-Output "--- Internet erreichbar? ---"
$net = Test-Connection -ComputerName '8.8.8.8' -Count 2 -Quiet -ErrorAction SilentlyContinue
Write-Output ("8.8.8.8 (Google DNS): " + $(if ($net) { 'OK' } else { 'NICHT ERREICHBAR' }))
