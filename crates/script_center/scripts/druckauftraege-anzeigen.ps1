# hema-title: Druckaufträge anzeigen
# hema-description: Listet alle wartenden Druckaufträge und den Status der Drucker. Read-only.
# hema-category: Drucker
# hema-admin: false

Write-Output "=== Drucker ==="
Get-Printer | Format-Table Name, PrinterStatus, PortName -AutoSize | Out-String -Width 200 | Write-Output

Write-Output "=== Wartende Druckaufträge ==="
$jobs = Get-PrintJob -PrinterName (Get-Printer).Name -ErrorAction SilentlyContinue
if ($jobs) {
    $jobs | Format-Table PrinterName, DocumentName, JobStatus, Size -AutoSize | Out-String -Width 200 | Write-Output
} else {
    Write-Output "Keine wartenden Druckaufträge."
}
