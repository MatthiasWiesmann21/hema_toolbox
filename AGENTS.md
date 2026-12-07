# hema_toolbox — build notes

## Build / run / verify

Use `build.cmd` instead of plain `cargo` (sets up the VS 2026 MSVC env,
otherwise Git's GNU `link.exe` is picked up):

```cmd
build.cmd build | test | clippy --all-targets | build --release
```

Before finishing a change: `build.cmd test` and `build.cmd clippy --all-targets`
must be clean. After every code or data change, rebuild BOTH
`build.cmd build` and `build.cmd build --release` — the user tests the
debug exe and ships the release one, and both must reflect the same code.

## Workspace layout

Cargo workspace. `crates/hema_ui` is the shared library every hema app uses
(theme, language, settings storage, admin auth, renderer fallback, process
launching, `cmd` for hidden cp850-safe command/powershell runs, `jobs` for
background threads, `shell` for the login/header/settings frame, `confirm`
modal). `crates/toolbox` is the launcher. The five supporter tools are crates
too: `script_center`, `wifi_analyzer`, `log_collector`, `m365_toolkit`,
`network_system` — each a standalone exe with its own admin login, own
installer, 5 languages, structured per `crates/<tool>/{src,i18n_table.py,
installer.iss}`. New tools are new crates — use hema_ui, copy an existing
tool's structure. Build a single crate with `build.cmd build -p <name>`.
Generate the admin password hash with
`build.cmd run -p hema_ui --example hash_password`.

**Every tool crate needs a `build.rs` with `winresource`** (copies the crate
version into the exe's version resource) — Rust exes have no version info by
default, and the toolbox's update detection reads it. Copy `build.rs` +
the `[build-dependencies] winresource` line from any existing tool crate.

Login (all apps, `hema_ui::auth` + `hema_ui::handoff`):
- Throttle state is persisted in `%APPDATA%\hema\auth_gate.json`, shared by
  every app — restarts or switching tools don't reset it (deleting it does).
- Toolbox -> tool single sign-on: the signed-in toolbox writes a one-time
  ticket to `%LOCALAPPDATA%\hema\handoff\<32 hex>.json` (30 s, bound to the
  exe stem) and starts the tool with `--hema-handoff <id>`. The renderer
  parent forwards its args to the GUI child, which redeems (deletes first).
  `Shell::new` does this automatically; the Script Center calls it itself.
- Idle sign-out (`auth::Idle`, settings `idle_minutes`, default 15, 0 = off)
  schedules a single `request_repaint_after` — idle CPU stays 0. It is
  postponed while `hema_ui::jobs::busy()` (any Job running).
- UI automation: SendKeys only reaches a text field after a click into it.

Tool gotchas:
- wifi_analyzer: netsh output is language-dependent AND cp850 — the parser in
  `netinfo.rs`/`wlan.rs` is label-agnostic, fixtures (de+en) frozen in `tests/`.
- log_collector: `wevtutil` writes UTF-16-ish ANSI mix — use `run_ansi` in
  hema_ui::cmd, never the cp850 path. Logs capped per source before zipping.
- m365_toolkit: inventory is a powershell script (`inventory.ps1`) emitting
  KEY=VALUE; OneDrive/Teams exist as user- AND machine-wide installs — check
  both `%LOCALAPPDATA%` and `%ProgramFiles%`.
- network_system: adapter names go into powershell single-quoted strings —
  validate against `'"\r\n` before interpolating. DNS/Winsock/IP actions run
  elevated via `hema_ui::cmd::powershell_elevated` (UAC wrapper, `__HEMA_EXIT_`
  sentinel).

## Script Center notes

- Script/task output is decoded with `hema_ui::process::decode_console`:
  classic tools write cp850, which is invalid UTF-8 — never use
  `BufRead::lines()` on child pipes, it dies at the first umlaut.
- `ipconfig /flushdns` needs elevation on current Windows — check
  `needs_admin` assumptions before copying tasks.
- Elevated runs go through a wrapper .cmd + `Start-Process -Verb RunAs`;
  completion is detected via a sentinel line in the output file.
- `.ps1` files must be UTF-8 **with BOM**: Windows PowerShell 5.1 reads
  BOM-less files as ANSI ("ü" -> "Ã¼"). `library::encode` always writes the
  BOM for ps1; batch files never get one (cp850/UTF-8 kept as loaded).
  Metadata parsing strips the BOM first.
- Library layout (`src/library.rs`): own scripts in `scripts\`, replaced hema
  scripts in `overrides\` (shadow the bundled file, original untouched),
  `backups\` (last 5 per script), `library.json` = sync index for the future
  cloud (hash + timestamp per local change). Run history: `src/history.rs`.
  Debug builds read bundled scripts straight from `crates/script_center/scripts`.
- `hema-param: Name | Label | Default` -> input fields; values containing
  `" % ! ^ & | < >` or newlines are refused (cmd.exe contexts).
- Widgets whose surroundings change while typing need a fixed `.id(...)`,
  otherwise egui's auto ids shift and the field loses focus mid-typing.
- UI automation: call `SetProcessDPIAware` before `GetWindowRect` /
  `SetCursorPos` — then clicks land exactly (the earlier drift was DPI
  scaling). Focus the window with `[Microsoft.VisualBasic.Interaction]::AppActivate(pid)`.

## Release (one command)

`release.cmd` = tests, clippy `-D warnings`, debug + release build, sign the
exes, every `crates\*\installer.iss`, `stage_bundle.cmd`, toolbox installer,
`installer\update.json` (`tools\make_manifest.ps1`: newest installer per app
+ SHA256). It refuses to start while hema exes run. Signing via `sign.cmd`
only when `HEMA_SIGN_THUMBPRINT` (CurrentUser\My) or `HEMA_SIGN_PFX`
(+ `HEMA_SIGN_PFX_PASSWORD`) is set; Inno gets `/DSIGN /Shema=...` and signs
installer + uninstaller (`#ifdef SIGN` block in every installer.iss).
Batch gotcha: never expand `%ProgramFiles(x86)%` inside `( )` blocks — the
`)` closes the block; sign.cmd uses gotos + delayed expansion for that.
Test cert: `New-SelfSignedCertificate -Type CodeSigningCert` puts a copy
into CurrentUser\CA as well — remove both. Self-signed does not help
SmartScreen. CI (`.github/workflows/ci.yml`): test + clippy on push.

## Installer

```cmd
build.cmd build --release
stage_bundle.cmd          # launcher + pdfTool + pcvisit + all 5 tool installers into staging\
"%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe" installer.iss
```

pdfTool artifacts come from `PDFTOOL_DIR` (default
`..\hema_pdfTool\target\release`; build that project in release first).
Bump `AppVersion` in `installer.iss` when the crate version changes.

Supporter-tool installers: each tool crate has its own `installer.iss` —
compile with `ISCC.exe crates\<tool>\installer.iss` from the repo root
(paths inside are relative to root). Output lands in the repo-root
`installer\` folder. `stage_bundle.cmd` copies them version-independently
(`hema_<tool>-Setup-*.exe` wildcard) into `staging\installers\` (flat) and the
toolbox installer ships them as `{app}\installers\` — that is the offline
reinstall source. The toolbox (`crates/toolbox/src/manage.rs`) finds bundled
installers in `installers\` next to its own exe (dev fallback: repo-root
`installer\`), matches them to tools strictly by filename pattern
`hema_<stem>-Setup-<version>.exe` (newest version wins), compares exe file
versions (`version.rs`), and silent-installs/uninstalls Inno installers
(`/VERYSILENT` / `unins000.exe`). Detection (`launcher.rs` `SUPPORTER_TOOLS`):
installed under `%LOCALAPPDATA%\Programs\<InstallDirName>` (must match each
installer.iss), dev builds next to the toolbox exe in `target\`. DevBuild
origin intentionally counts as NOT installed so the install flow stays
testable on the dev machine.

## Online updates (crates/toolbox/src/update.rs)

Manual check only (button in the supporter area), no background polling.
`update.json` comes from the latest GitHub release
(`releases/latest/download/update.json`, written by `release.cmd` via
`tools/make_manifest.ps1`). Every downloaded installer is SHA256-verified
against the manifest **before** it is renamed into the cache dir
`%LOCALAPPDATA%\hema\installers` — `.part` files never match the scanner
pattern, so `manage::scan_bundles` can trust everything in that dir, and
the existing install/update flow picks verified downloads up unchanged
(the cache dir is the first entry of `manage::bundle_dirs`). When
`HEMA_SIGN_THUMBPRINT` is set at build time, Authenticode is verified on
top. Toolbox self-update: downloads its own newer installer, then starts
it `/SILENT /CLOSEAPPLICATIONS` and exits — Inno handles the rest.
Testing: `HEMA_UPDATE_URL` overrides the manifest URL; the unit tests
serve a fixture manifest + dummy installer from a local TCP listener
(end-to-end through PowerShell's Invoke-WebRequest). Publishing a release:
tag `vX.Y.Z` on GitHub, attach all `installer\hema_*-Setup-*.exe` plus
`installer\update.json`.

Inno gotchas: `%LOCALAPPDATA%` does not expand in bash — use the full path
`C:/Users/<you>/AppData/Local/Programs/Inno Setup 6/ISCC.exe`. Compile takes
~2 s per tool, ~12 s for the toolbox. NEVER write installer.iss or .ps1 files
through bash heredocs: bash mangles backslash sequences (`\n` in paths becomes
a newline etc). Use the write/edit tools or python patch scripts written as
files instead. `build.cmd build` for the whole workspace fails with
`Zugriff verweigert (os error 5)` when any tool exe is running — kill running
tool instances first or build single crates with `-p`.

## Code layout

- `src/main.rs` — renderer fallback: parent spawns itself with
  `HEMA_TOOLBOX_RENDERER=glow|wgpu`, last working renderer persisted
- `src/launcher.rs` — tool registry (`TOOLS`, stable ids), detection, launch
  (direct `Command`, never a shell)
- `src/settings.rs` — versioned settings (`schema_version`, serde defaults), log
- `src/i18n.rs` — one `const Tr` per language (De default)
- `src/auth.rs` — Argon2 admin hash (`HEMA_ADMIN_HASH` at build time, debug
  fallback password `hema-dev`), login throttling (`Gate`)
- `src/contact.rs` — hema phone numbers / email / pcvisit download (from
  `..\hema-website\src\data\site.ts`, keep in sync)
- `src/app/` — egui UI, one file per screen: `home.rs` (start page),
  `support.rs` (help guide), `tools.rs` (customer tool cards), `admin.rs`
  (supporter login + real cards for all 5 supporter tools: version, origin
  pill, start, install/update/uninstall with spinner + confirm modal),
  `windows.rs` (about / diagnostics), `theme.rs` (`big_choice`, `card`,
  `step_badge`)
- Navigation: `Screen` enum in `app/mod.rs`; `go()` ends the supporter
  session whenever the supporter area is left (Esc / Start / Abmelden).

pcvisit is optional in the bundle: put it at `vendor\pcvisit\pcvisit_Kunden-Modul.exe`
(gitignored) or set `PCVISIT_EXE`. Debug builds also look there.

Adding a customer tool: add a `ToolSpec` to `TOOLS`, an icon/description mapping in
`app/mod.rs` (`tool_icon`, `tool_desc` + `Tr` field), and bundle it in
`stage_bundle.cmd`.

## Resource budget (measured, AMD 780M)

- glow renderer: idle CPU 0%, ~59 MB private working set (+1.5 MB parent)
- wgpu renderer: keeps one core busy while idle, ~2x memory — that's why
  glow is the default. hema_pdfTool (wgpu default) shows the same idle load.
- The UI must stay event driven: no `request_repaint` loops, timers or
  background threads.

Measure: start `staging\hema_toolbox.exe`, then compare `Get-Process
hema_toolbox` CPU over 10 s and `Win32_PerfFormattedData_PerfProc_Process`
`WorkingSetPrivate` — but note the perf counters lag/miss instances; for RAM
prefer `(Get-Process <name> | Measure-Object WorkingSet64 -Sum)`. Measured for
all 5 supporter tools (release): 0 CPU/10s idle, ~106 MB total each
(2 processes: parent watchdog + glow child) — same profile as the toolbox.

## UI screenshots for checking layout

Debug builds can be driven from PowerShell: start `target\debug\hema_toolbox.exe`,
capture the window with `System.Drawing` `CopyFromScreen` (call
`SetProcessDPIAware` first), click via `SetCursorPos`/`mouse_event`, type via
`System.Windows.Forms.SendKeys`. Default window: 980x660 logical px — all
three support steps must fit without scrolling.
