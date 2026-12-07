# hema M365 Toolkit inventory. Read-only. Output: one KEY=VALUE per line.
$ErrorActionPreference = 'SilentlyContinue'
$c2r = Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Office\ClickToRun\Configuration'
if ($c2r) {
  'OFFICE_VERSION=' + $c2r.VersionToReport
  'OFFICE_PLATFORM=' + $c2r.Platform
  'OFFICE_PRODUCTS=' + $c2r.ProductReleaseIds
  'OFFICE_CDN=' + $c2r.CDNBaseUrl
  'OFFICE_CHANNEL=' + $c2r.UpdateChannel
  'OFFICE_CULTURE=' + $c2r.ClientCulture
}
$c2rExe = Join-Path $env:CommonProgramFiles 'Microsoft Shared\ClickToRun\OfficeClickToRun.exe'
if (Test-Path $c2rExe) { 'C2R_EXE=' + $c2rExe }
$ol = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\OUTLOOK.EXE').'(default)'
if (-not ($ol -and (Test-Path $ol))) {
  $ol = @("$env:ProgramFiles\Microsoft Office\root\Office16\OUTLOOK.EXE", "${env:ProgramFiles(x86)}\Microsoft Office\root\Office16\OUTLOOK.EXE") | Where-Object { Test-Path $_ } | Select-Object -First 1
}
if ($ol) { 'OUTLOOK_CLASSIC=' + $ol }
$newOl = Get-AppxPackage -Name 'Microsoft.OutlookForWindows' | Select-Object -First 1
if ($newOl) { 'OUTLOOK_NEW=' + $newOl.Version }
$teams = Get-AppxPackage -Name 'MSTeams' | Select-Object -First 1
if ($teams) { 'TEAMS_NEW=' + $teams.Version }
$classic = Join-Path $env:LOCALAPPDATA 'Microsoft\Teams\current\Teams.exe'
if (Test-Path $classic) { 'TEAMS_CLASSIC=' + (Get-Item $classic).VersionInfo.FileVersion }
$od = @((Join-Path $env:LOCALAPPDATA 'Microsoft\OneDrive\OneDrive.exe'), "$env:ProgramFiles\Microsoft OneDrive\OneDrive.exe", "${env:ProgramFiles(x86)}\Microsoft OneDrive\OneDrive.exe") | Where-Object { Test-Path $_ } | Select-Object -First 1
if ($od) { 'ONEDRIVE=' + (Get-Item $od).VersionInfo.FileVersion }
Get-Process -Name OUTLOOK, olk, ms-teams, Teams, WINWORD, EXCEL, POWERPNT, OneDrive | ForEach-Object { 'PROC=' + $_.ProcessName + '|' + $_.Id }
Get-ChildItem 'HKCU:\Software\Microsoft\Office\16.0\Common\Identity\Identities' | ForEach-Object {
  $p = Get-ItemProperty $_.PSPath
  if ($p.EmailAddress) { 'ACCOUNT=' + $p.EmailAddress + '|' + $p.ProviderId }
}
$profiles = 'HKCU:\Software\Microsoft\Office\16.0\Outlook\Profiles'
Get-ChildItem $profiles | ForEach-Object { 'PROFILE=' + $_.PSChildName }
$def = (Get-ItemProperty 'HKCU:\Software\Microsoft\Office\16.0\Outlook').DefaultProfile
if ($def) { 'PROFILE_DEFAULT=' + $def }
