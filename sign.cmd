@echo off
rem Authenticode-signs files (SHA256 + RFC 3161 timestamp).
rem Usage: sign.cmd file [file ...]
rem
rem Certificate, from the environment only (never commit it):
rem   HEMA_SIGN_THUMBPRINT     SHA1 thumbprint of a cert in CurrentUser\My, or
rem   HEMA_SIGN_PFX            path to a .pfx  (+ HEMA_SIGN_PFX_PASSWORD)
rem Optional:
rem   HEMA_SIGN_TIMESTAMP      timestamp server (default DigiCert)
rem   HEMA_SIGNTOOL            path to signtool.exe
rem Without a certificate the files stay unsigned (exit 0, with a note).
rem Note: no ( ) blocks around paths here - "Program Files (x86)" would
rem close them.
setlocal EnableDelayedExpansion
if "%~1"=="" goto usage
if not defined HEMA_SIGNTOOL set "HEMA_SIGNTOOL=%ProgramFiles(x86)%\Windows Kits\10\bin\10.0.26100.0\x64\signtool.exe"
if not defined HEMA_SIGN_TIMESTAMP set "HEMA_SIGN_TIMESTAMP=http://timestamp.digicert.com"
if not exist "!HEMA_SIGNTOOL!" goto no_signtool
if defined HEMA_SIGN_THUMBPRINT goto by_thumbprint
if defined HEMA_SIGN_PFX goto by_pfx
echo NOTE: no signing certificate configured - left unsigned: %*
exit /b 0

:by_thumbprint
"!HEMA_SIGNTOOL!" sign /q /fd sha256 /tr "!HEMA_SIGN_TIMESTAMP!" /td sha256 /s My /sha1 !HEMA_SIGN_THUMBPRINT! %*
goto done

:by_pfx
"!HEMA_SIGNTOOL!" sign /q /fd sha256 /tr "!HEMA_SIGN_TIMESTAMP!" /td sha256 /f "!HEMA_SIGN_PFX!" /p "!HEMA_SIGN_PFX_PASSWORD!" %*
goto done

:done
if errorlevel 1 goto failed
exit /b 0

:failed
echo ERROR: signing failed: %*
exit /b 1

:no_signtool
echo ERROR: signtool not found: !HEMA_SIGNTOOL!
exit /b 1

:usage
echo usage: sign.cmd file [file ...]
exit /b 2
