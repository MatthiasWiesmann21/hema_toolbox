# hema-title: System-Übersicht
# hema-description: Schnelle Übersicht: Gerät, Windows, RAM, Festplatten, Uptime. Read-only.
# hema-category: System
# hema-admin: false

$cs = Get-CimInstance Win32_ComputerSystem
$os = Get-CimInstance Win32_OperatingSystem
$cpu = Get-CimInstance Win32_Processor | Select-Object -First 1

Write-Output "=== System-Übersicht ==="
Write-Output ""
Write-Output ("Gerät:      " + $cs.Manufacturer + " " + $cs.Model)
Write-Output ("Computer:   " + $env:COMPUTERNAME)
Write-Output ("Benutzer:   " + $env:USERNAME)
Write-Output ("CPU:        " + $cpu.Name.Trim())
Write-Output ("RAM:        " + [math]::Round($cs.TotalPhysicalMemory / 1GB, 1) + " GB")
Write-Output ("Windows:    " + $os.Caption + " (Build " + $os.BuildNumber + ")")
Write-Output ("Uptime:     " + ((Get-Date) - $os.LastBootUpTime).Days.ToString() + " Tage, " + ((Get-Date) - $os.LastBootUpTime).Hours.ToString() + " Stunden")
Write-Output ""
Write-Output "--- Festplatten ---"
Get-CimInstance Win32_LogicalDisk -Filter "DriveType=3" | ForEach-Object {
    $free = [math]::Round($_.FreeSpace / 1GB, 1)
    $total = [math]::Round($_.Size / 1GB, 1)
    $pct = if ($total -gt 0) { [math]::Round(100 * $free / $total) } else { 0 }
    Write-Output ($_.DeviceID + "  " + $free + " GB frei von " + $total + " GB (" + $pct + "%)")
}
