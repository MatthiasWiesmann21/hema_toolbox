//! Running system commands for diagnostics and repairs.
//!
//! * Never through a shell string: program + argv array.
//! * No console window flashes up (CREATE_NO_WINDOW).
//! * Output is decoded console-aware (UTF-8 or cp850, see `process`).
//! * Elevated PowerShell goes through UAC (`Start-Process -Verb RunAs`);
//!   output comes back through a temp file because pipes cannot cross the
//!   UAC boundary.
//!
//! All functions block — call them from a `jobs::Job`, not the UI thread.

use anyhow::{Context, Result};
use std::path::Path;
use std::process::{Command, Stdio};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Output {
    /// `None` when the process was killed / had no exit code.
    pub code: Option<i32>,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    pub fn ok(&self) -> bool {
        self.code == Some(0)
    }

    /// stdout, plus stderr when there is any — for display.
    pub fn combined(&self) -> String {
        match (self.stdout.trim().is_empty(), self.stderr.trim().is_empty()) {
            (_, true) => self.stdout.clone(),
            (true, false) => self.stderr.clone(),
            (false, false) => format!("{}\n{}", self.stdout.trim_end(), self.stderr),
        }
    }
}

/// Hides the console window of a helper process.
pub fn hide_window(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

/// Runs `program args…` and captures its output (console codepage).
pub fn run(program: &str, args: &[&str]) -> Result<Output> {
    run_decoded(program, args, crate::process::decode_console)
}

/// For tools that write Windows ANSI instead of the console codepage
/// (`wevtutil`).
pub fn run_ansi(program: &str, args: &[&str]) -> Result<Output> {
    run_decoded(program, args, crate::process::decode_ansi)
}

fn run_decoded(program: &str, args: &[&str], decode: fn(&[u8]) -> String) -> Result<Output> {
    let mut cmd = Command::new(program);
    cmd.args(args).stdin(Stdio::null());
    hide_window(&mut cmd);
    let out = cmd.output().with_context(|| format!("could not start {program}"))?;
    Ok(Output {
        code: out.status.code(),
        stdout: decode(&out.stdout),
        stderr: decode(&out.stderr),
    })
}

/// Quotes a value for a PowerShell single-quoted string literal. Inside
/// single quotes PowerShell expands nothing, only `'` must be doubled.
pub fn ps_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

const PS_PRELUDE: &str = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; $ProgressPreference='SilentlyContinue'; ";

/// Runs a PowerShell snippet (not elevated). Values interpolated into
/// `script` must be passed through `ps_quote`.
pub fn powershell(script: &str) -> Result<Output> {
    let full = format!("{PS_PRELUDE}{script}");
    run(
        "powershell.exe",
        &["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", &full],
    )
}

/// Marker the elevated wrapper appends with the script's exit code.
const EXIT_MARKER: &str = "__HEMA_EXIT_";

/// Runs a PowerShell snippet elevated (UAC prompt). Blocks until the
/// elevated process ends. A declined UAC prompt returns an error.
pub fn powershell_elevated(script: &str, work_dir: &Path) -> Result<Output> {
    std::fs::create_dir_all(work_dir)?;
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis())
        .unwrap_or_default();
    let script_path = work_dir.join(format!("elevated_{stamp}.ps1"));
    let out_path = work_dir.join(format!("elevated_{stamp}.log"));
    let out = ps_quote(&out_path.to_string_lossy());
    // The script block's output (all streams) goes to the log file; the
    // last line carries the exit code. BOM: PowerShell 5.1 needs it.
    let wrapper = format!(
        "\u{feff}{PS_PRELUDE}\r\n$code = 0\r\ntry {{\r\n  & {{\r\n{script}\r\n  }} *>&1 | Out-File -FilePath {out} -Encoding utf8 -Width 400\r\n  if (-not $?) {{ $code = 1 }}\r\n  if ($LASTEXITCODE) {{ $code = $LASTEXITCODE }}\r\n}} catch {{\r\n  $_ | Out-String | Out-File -FilePath {out} -Append -Encoding utf8\r\n  $code = 1\r\n}}\r\n'{EXIT_MARKER}' + $code | Out-File -FilePath {out} -Append -Encoding utf8\r\nexit $code\r\n"
    );
    std::fs::write(&script_path, wrapper).context("could not write elevated script")?;
    let launcher = format!(
        "$p = Start-Process -FilePath powershell.exe -Verb RunAs -Wait -PassThru -WindowStyle Hidden \
         -ArgumentList '-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-File',{}; exit $p.ExitCode",
        ps_quote(&format!("\"{}\"", script_path.display()))
    );
    let started = run("powershell.exe", &["-NoProfile", "-NonInteractive", "-Command", &launcher]);
    let _ = std::fs::remove_file(&script_path);
    let started = started?;
    let log = std::fs::read(&out_path).ok();
    let _ = std::fs::remove_file(&out_path);
    let Some(log) = log else {
        // No log at all: the elevated process never ran (UAC declined).
        anyhow::bail!("{}", started.combined().trim());
    };
    let text = crate::process::decode_console(log.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&log));
    let mut code = started.code;
    let mut stdout = String::new();
    for line in text.lines() {
        match line.trim().strip_prefix(EXIT_MARKER) {
            Some(c) => code = c.trim().parse().ok().or(code),
            None => {
                stdout.push_str(line.trim_end());
                stdout.push('\n');
            }
        }
    }
    Ok(Output { code, stdout, stderr: String::new() })
}

/// The temp work dir of an app, e.g. `%TEMP%\hema_wifiAnalyzer`.
pub fn temp_dir(app: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(app)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ps_quote_doubles_quotes() {
        assert_eq!(ps_quote("it's"), "'it''s'");
        assert_eq!(ps_quote("$x; calc"), "'$x; calc'");
    }

    #[test]
    fn run_captures_output_and_code() {
        let out = run("cmd.exe", &["/c", "echo hallo&& exit 3"]).unwrap();
        assert_eq!(out.code, Some(3));
        assert_eq!(out.stdout.trim(), "hallo");
    }

    #[test]
    fn powershell_returns_utf8() {
        let out = powershell("Write-Output 'Grüsse'").unwrap();
        assert!(out.ok());
        assert_eq!(out.stdout.trim(), "Grüsse");
    }

    #[test]
    fn combined_merges_streams() {
        let o = Output { code: Some(1), stdout: "a\n".into(), stderr: "b".into() };
        assert_eq!(o.combined(), "a\nb");
    }
}
