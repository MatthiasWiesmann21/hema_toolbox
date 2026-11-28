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
launching). `crates/toolbox` is the launcher. New tools are new crates —
use hema_ui, copy the toolbox's structure. Build a single crate with
`build.cmd build -p <name>`. Generate the admin password hash with
`build.cmd run -p hema_ui --example hash_password`.

## Script Center notes

- Script/task output is decoded with `hema_ui::process::decode_console`:
  classic tools write cp850, which is invalid UTF-8 — never use
  `BufRead::lines()` on child pipes, it dies at the first umlaut.
- `ipconfig /flushdns` needs elevation on current Windows — check
  `needs_admin` assumptions before copying tasks.
- Elevated runs go through a wrapper .cmd + `Start-Process -Verb RunAs`;
  completion is detected via a sentinel line in the output file.
- Keyboard testing works headlessly (SendKeys); mouse-click automation was
  unreliable because screenshots/rect math drifted — prefer keyboard paths.

## Installer

```cmd
build.cmd build --release
stage_bundle.cmd          # copies launcher + pdfTool (+ pdfium.dll) into staging\
"%LOCALAPPDATA%\Programs\Inno Setup 6\ISCC.exe" installer.iss
```

pdfTool artifacts come from `PDFTOOL_DIR` (default
`..\hema_pdfTool\target\release`; build that project in release first).
Bump `AppVersion` in `installer.iss` when the crate version changes.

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
  (supporter login + `PRO_TOOLS` placeholders), `windows.rs` (about /
  diagnostics), `theme.rs` (`big_choice`, `card`, `step_badge`)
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
`WorkingSetPrivate`.

## UI screenshots for checking layout

Debug builds can be driven from PowerShell: start `target\debug\hema_toolbox.exe`,
capture the window with `System.Drawing` `CopyFromScreen` (call
`SetProcessDPIAware` first), click via `SetCursorPos`/`mouse_event`, type via
`System.Windows.Forms.SendKeys`. Default window: 980x660 logical px — all
three support steps must fit without scrolling.
