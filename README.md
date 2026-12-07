# Hema Toolbox

Lightweight, offline-first launcher for the Hema tools. Every tool runs as its
own process – a crashing tool never affects the launcher or other tools.
No background service, no polling, no network access.

## Start page

1. **Ich brauche Hilfe** – 3-step support guide: call a hema location
   (numbers from hema.ch, compiled in), describe the problem, start the
   pcvisit customer module (bundled, otherwise official download link).
2. **hema Tools verwenden** – customer tools, currently **hema pdfTool**.
3. **Ich bin hema Supporter** – admin password, then the protected pro tools
   (Script Center, WLAN Analyzer, M365 Toolkit, Netzwerk & System,
   Log-Sammler). Each card shows detection, version and origin, starts the
   tool and installs / updates / uninstalls it from the bundled offline
   installers.

## Admin password

Only an Argon2 hash is embedded, at build time:

```cmd
build.cmd run --example hash_password      (type the password)
set HEMA_ADMIN_HASH=<printed hash>
build.cmd build --release
```

Release builds without `HEMA_ADMIN_HASH` keep the supporter area locked.
Debug builds accept the development password `hema-dev`.
Failed logins are throttled (3 free attempts, then 30 s, doubling, max 10 min).

## Build

```cmd
build.cmd build            # debug
build.cmd test
build.cmd build --release
```

## Installer

```cmd
build.cmd build --release
stage_bundle.cmd          # optional: vendor\pcvisit\pcvisit_Kunden-Modul.exe
"%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe" installer.iss
```

Produces `installer\hema_toolbox-Setup-<version>.exe`: per-user install into
`%LOCALAPPDATA%\Programs\Hema Toolbox`, no admin rights needed. The pdfTool
is bundled under `tools\hema_pdfTool\`.

## Tool detection

In order: manually chosen path (authoritative, no fallback) →
bundled `tools\<tool>\` → `%LOCALAPPDATA%\Programs\<tool>` →
`%ProgramFiles%\<tool>` → sibling dev build (debug builds only).
The first complete candidate (exe + required DLLs) wins.

Settings and log: `%APPDATA%\hema_toolbox\settings.json`, `launcher.log`.

## Workspace

This is a Cargo workspace. `crates/hema_ui` is the shared library every hema
app uses (theme, languages, settings storage, admin auth, renderer fallback,
process launching). New tools are new crates that build on it:

- `crates/toolbox` — the launcher (the installer above)
- `crates/script_center` — the Script Center for hema supporters
- `crates/wifi_analyzer` — WLAN connection, signal history, scan, channel chart, quick tests, advice
- `crates/log_collector` — one-click support package (event logs, network, system, programs, drivers, disks) as ZIP
- `crates/m365_toolkit` — Office/Teams/Outlook inventory, connectivity, diagnostics, repairs
- `crates/network_system` — adapters, system state, DHCP/DNS/Winsock/IP actions

Every supporter tool is a standalone exe with its own admin login and its own
per-user installer (`crates/<tool>/installer.iss`, output in `installer\`).
`stage_bundle.cmd` bundles all tool installers into the toolbox installer, so
supporters can install or update tools offline from the toolbox.

The hash example moved with the workspace: `build.cmd run -p hema_ui --example hash_password`.

## Hema Script Center

Standalone supporter app (`crates/script_center`): runs PowerShell/batch
scripts and built-in hema tasks with live output. Scripts are plain `.ps1` /
`.bat` files; optional metadata in comment lines at the top:

```text
# hema-title: Netzwerk-Diagnose
# hema-description: Was das Script tut.
# hema-category: Netzwerk
# hema-admin: true
```

Bundled scripts ship in `scripts\` next to the exe; user scripts live in
`%APPDATA%\hema_scriptCenter\scripts\`. Execution never concatenates into a
shell — arguments are passed as argv arrays. Scripts needing admin run
elevated through a UAC prompt (output redirected to a temp file and tailed).
Classic Windows tools write cp850, so output is decoded console-aware
(never read child pipes with `BufRead::lines()` — it dies at the first
umlaut).

Keyboard: arrow up/down selects an entry, Enter runs it.

Its own installer: `build.cmd build --release`, then compile
`crates/script_center/installer.iss` with ISCC — output in `installer\`.
