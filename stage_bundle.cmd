@echo off
rem Collects everything the installer ships into staging\:
rem   staging\hema_toolbox.exe
rem   staging\tools\hema_pdfTool\hema_pdf_tool.exe + pdfium.dll
rem   staging\tools\pcvisit\pcvisit_Kunden-Modul.exe   (optional)
rem Build the launcher first: build.cmd build --release
rem pdfTool artifacts come from PDFTOOL_DIR (default ..\hema_pdfTool\target\release).
rem pcvisit comes from PCVISIT_EXE (default vendor\pcvisit\pcvisit_Kunden-Modul.exe);
rem without it the support guide offers the official download link instead.
setlocal
cd /d "%~dp0"
if not defined PDFTOOL_DIR set "PDFTOOL_DIR=..\hema_pdfTool\target\release"
if not defined PCVISIT_EXE set "PCVISIT_EXE=vendor\pcvisit\pcvisit_Kunden-Modul.exe"

for %%F in ("target\release\hema_toolbox.exe" "%PDFTOOL_DIR%\hema_pdf_tool.exe" "%PDFTOOL_DIR%\pdfium.dll") do (
  if not exist "%%~F" (
    echo ERROR: missing %%~F
    exit /b 1
  )
)

if exist staging rmdir /s /q staging
mkdir staging\tools\hema_pdfTool || exit /b 1
copy /y "target\release\hema_toolbox.exe" staging\ >nul || exit /b 1
copy /y "%PDFTOOL_DIR%\hema_pdf_tool.exe" staging\tools\hema_pdfTool\ >nul || exit /b 1
copy /y "%PDFTOOL_DIR%\pdfium.dll" staging\tools\hema_pdfTool\ >nul || exit /b 1

if exist "%PCVISIT_EXE%" (
  mkdir staging\tools\pcvisit || exit /b 1
  copy /y "%PCVISIT_EXE%" staging\tools\pcvisit\pcvisit_Kunden-Modul.exe >nul || exit /b 1
  echo pcvisit bundled
) else (
  echo NOTE: pcvisit not bundled - the download link will be used
)

rem Supporter tool installers for offline install/update from the toolbox.
rem Missing tools are skipped with a note (their card then offers no
rem install button) so partial developer builds still work.
mkdir staging\installers || exit /b 1
set "BUNDLED=0"
for %%T in (hema_script_center hema_wifi_analyzer hema_m365_toolkit hema_network_system hema_log_collector hema_printer_toolkit hema_windows_update) do (
  if exist "installer\%%T-Setup-*.exe" (
    copy /y "installer\%%T-Setup-*.exe" staging\installers\ >nul || exit /b 1
    set "BUNDLED=1"
    echo bundled %%T installer
  ) else (
    echo NOTE: installer\%%T-Setup-*.exe missing - build it with ISCC first
  )
)
echo staging\ ready
