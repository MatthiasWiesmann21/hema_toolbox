@echo off
rem One command for a release build:
rem   tests + clippy, debug + release build, sign the exes, every tool
rem   installer, staging, toolbox installer, installer\update.json.
rem Stops at the first error. Signing happens only when a certificate is
rem configured (see sign.cmd); otherwise everything is built unsigned.
rem After it: upload installer\*.exe + installer\update.json to a GitHub
rem release tagged v<version>.
setlocal EnableDelayedExpansion
cd /d "%~dp0"
set "ROOT=%CD%"
set "ISCC=%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe"
if not exist "%ISCC%" (
  echo ERROR: Inno Setup not found: %ISCC%
  exit /b 1
)

rem Running hema exes lock target\ (os error 5) - refuse early.
tasklist /fo csv /nh | findstr /i "hema_" >nul
if not errorlevel 1 (
  echo ERROR: hema programs are running - close them first:
  tasklist /fo csv /nh | findstr /i "hema_"
  exit /b 1
)

set "SIGNING="
if defined HEMA_SIGN_THUMBPRINT set "SIGNING=1"
if defined HEMA_SIGN_PFX set "SIGNING=1"
if defined SIGNING (echo == signing enabled) else (echo == NOTE: no certificate configured - building unsigned)

echo == test
call build.cmd test --workspace || exit /b 1
echo == clippy
call build.cmd clippy --workspace --all-targets -- -D warnings || exit /b 1
echo == build debug
call build.cmd build --workspace || exit /b 1
echo == build release
call build.cmd build --workspace --release || exit /b 1

if defined SIGNING (
  echo == sign exes
  for %%F in (target\release\hema_*.exe) do (
    call sign.cmd "%%F" || exit /b 1
  )
)

rem Inno signs installer + uninstaller through sign.cmd ($f = file to sign).
set "ISCC_SIGN="
if defined SIGNING set ISCC_SIGN=/DSIGN "/Shema=cmd.exe /s /c $q$q%ROOT%\sign.cmd$q $f$q"

echo == tool installers
for /d %%C in (crates\*) do (
  if exist "%%C\installer.iss" (
    "%ISCC%" /Q %ISCC_SIGN% "%%C\installer.iss" || exit /b 1
    echo    built %%C
  )
)

echo == staging
call stage_bundle.cmd || exit /b 1
echo == toolbox installer
"%ISCC%" /Q %ISCC_SIGN% installer.iss || exit /b 1

echo == update manifest
powershell -NoProfile -ExecutionPolicy Bypass -File tools\make_manifest.ps1 || exit /b 1

echo.
echo Release ready in installer\:
dir /b installer\*.exe installer\update.json
exit /b 0
