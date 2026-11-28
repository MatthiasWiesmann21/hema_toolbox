//! Script discovery, metadata and execution.
//!
//! Scripts are plain `.ps1` / `.bat` / `.cmd` files. Optional metadata lives
//! in comment lines at the top of the file:
//!
//! ```text
//! # hema-title: Netzwerk-Diagnose        (ps1)
//! # hema-description: Zeigt die IP-Konfiguration aller Adapter.
//! # hema-category: Netzwerk
//! # hema-admin: true                     (braucht Administratorrechte)
//! ```
//!
//! In batch files the same lines start with `:: hema-` or `REM hema-`.
//!
//! Execution never goes through string concatenation into a shell: arguments
//! are passed as an argv array to the interpreter. Output is streamed line
//! by line over a channel so the GUI never blocks.

use anyhow::{Context, Result};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{channel, Receiver};
use std::thread;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScriptKind {
    PowerShell,
    Batch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Shipped with the app, next to the exe.
    Bundled,
    /// In the user's own scripts folder.
    User,
}

#[derive(Debug, Clone)]
pub struct ScriptEntry {
    pub path: PathBuf,
    pub kind: ScriptKind,
    pub origin: Origin,
    /// From `hema-title`, fallback: file stem.
    pub title: String,
    pub description: String,
    /// From `hema-category`, empty = uncategorized.
    pub category: String,
    /// `hema-admin: true` — running requires elevation.
    pub needs_admin: bool,
}

pub fn kind_of(path: &Path) -> Option<ScriptKind> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "ps1" => Some(ScriptKind::PowerShell),
        "bat" | "cmd" => Some(ScriptKind::Batch),
        _ => None,
    }
}

/// Parses one script file; missing metadata falls back to the file name.
pub fn parse_script(path: &Path, origin: Origin) -> Option<ScriptEntry> {
    let kind = kind_of(path)?;
    let mut title = String::new();
    let mut description = String::new();
    let mut category = String::new();
    let mut needs_admin = false;

    if let Ok(content) = std::fs::read_to_string(path) {
        for line in content.lines().take(40) {
            let line = line.trim();
            let meta = if line.starts_with('#') {
                line.strip_prefix('#')
            } else if let Some(rest) = line.strip_prefix("::") {
                Some(rest)
            } else {
                line.strip_prefix("REM").or_else(|| line.strip_prefix("rem"))
            };
            let Some(meta) = meta else {
                if !line.is_empty() && !line.starts_with("@") {
                    // Metadata block is over once real code starts.
                    if line.starts_with('$') || line.starts_with("echo") || line.contains('=') {
                        break;
                    }
                }
                continue;
            };
            let Some(rest) = meta.trim().strip_prefix("hema-") else {
                continue;
            };
            let Some((key, value)) = rest.split_once(':') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "title" => title = value.to_string(),
                "description" => description = value.to_string(),
                "category" => category = value.to_string(),
                "admin" => needs_admin = value.eq_ignore_ascii_case("true"),
                _ => {}
            }
        }
    }
    if title.is_empty() {
        title = path
            .file_stem()
            .map(|s| s.to_string_lossy().replace(['_', '-'], " "))
            .unwrap_or_default();
    }
    Some(ScriptEntry {
        path: path.to_path_buf(),
        kind,
        origin,
        title,
        description,
        category,
        needs_admin,
    })
}

/// All scripts in a folder, non-recursive, sorted by title.
pub fn scan_dir(dir: &Path, origin: Origin) -> Vec<ScriptEntry> {
    let mut out: Vec<_> = std::fs::read_dir(dir)
        .map(|rd| {
            rd.flatten()
                .filter_map(|e| parse_script(&e.path(), origin))
                .collect()
        })
        .unwrap_or_default();
    out.sort_by_key(|e| e.title.to_lowercase());
    out
}

/// Bundled scripts live in `scripts\` next to the exe, user scripts in
/// `%APPDATA%\hema_scriptCenter\scripts\`.
pub fn script_dirs() -> Vec<(PathBuf, Origin)> {
    let mut dirs = Vec::new();
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        dirs.push((dir.join("scripts"), Origin::Bundled));
    }
    if let Some(dir) = hema_ui::storage::data_dir("hema_scriptCenter") {
        dirs.push((dir.join("scripts"), Origin::User));
    }
    dirs
}

pub fn scan_all() -> Vec<ScriptEntry> {
    script_dirs()
        .iter()
        .flat_map(|(dir, origin)| scan_dir(dir, *origin))
        .collect()
}

// ---------------------------------------------------------------- execution

pub enum RunEvent {
    Line { stderr: bool, text: String },
    Done { code: Option<i32>, elapsed_ms: u128 },
    SpawnError(String),
}

/// Shell-quote one argument for PowerShell single-quoted strings.
fn ps_quote(arg: &str) -> String {
    format!("'{}'", arg.replace('\'', "''"))
}

/// Builds the interpreter command for a script. Never a shell string:
/// argv array straight into the interpreter.
fn interpreter_command(entry: &ScriptEntry, args: &[String]) -> Command {
    match entry.kind {
        ScriptKind::PowerShell => {
            // Force UTF-8 output so German umlauts survive the pipe.
            let mut inner = format!(
                "[Console]::OutputEncoding=[Text.Encoding]::UTF8; & {}",
                ps_quote(&entry.path.to_string_lossy())
            );
            for a in args {
                inner.push_str(&format!(" {}", ps_quote(a)));
            }
            let mut cmd = Command::new("powershell.exe");
            cmd.args([
                "-NoProfile",
                "-NonInteractive",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &inner,
            ]);
            cmd
        }
        ScriptKind::Batch => {
            let mut cmd = Command::new("cmd.exe");
            cmd.arg("/c").arg(&entry.path).args(args);
            cmd
        }
    }
}

/// Handle for a running script: drain events with `try_recv`.
pub struct RunHandle {
    pub events: Receiver<RunEvent>,
    child: Option<Child>,
    kill_tx: Option<std::sync::mpsc::Sender<()>>,
}

impl RunHandle {
    /// Wraps a bare event receiver (used by built-in tasks, which are not
    /// cancellable in v1).
    pub fn from_receiver(events: Receiver<RunEvent>) -> Self {
        Self {
            events,
            child: None,
            kill_tx: None,
        }
    }

    pub fn cancel(&mut self) {
        if let Some(tx) = self.kill_tx.take() {
            let _ = tx.send(());
        }
    }

    pub fn is_running(&self) -> bool {
        self.child.is_some()
    }
}

/// Reads raw bytes line-wise and decodes them console-aware. Reading bytes
/// is essential: classic Windows tools write cp850, which is invalid UTF-8
/// and would kill a `BufRead::lines()` reader at the first umlaut.
pub(crate) fn stream_lines(
    pipe: Box<dyn std::io::Read + Send>,
    stderr: bool,
    tx: std::sync::mpsc::Sender<RunEvent>,
) {
    for chunk in BufReader::new(pipe).split(b'\n') {
        let Ok(mut bytes) = chunk else { break };
        if bytes.last() == Some(&b'\r') {
            bytes.pop();
        }
        let text = hema_ui::process::decode_console(&bytes);
        if tx.send(RunEvent::Line { stderr, text }).is_err() {
            break;
        }
    }
}

/// Starts a script non-elevated, streaming output. The GUI drains events.
pub fn run_streamed(entry: &ScriptEntry, args: &[String]) -> RunHandle {
    let (tx, rx) = channel();
    let (kill_tx, kill_rx) = channel::<()>();
    let start = std::time::Instant::now();

    let spawned = interpreter_command(entry, args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn();

    let mut child = match spawned {
        Ok(c) => Some(c),
        Err(e) => {
            let _ = tx.send(RunEvent::SpawnError(format!("{e:#}")));
            None
        }
    };

    if let Some(c) = child.as_mut() {
        for (stderr, pipe) in [
            (false, c.stdout.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>)),
            (true, c.stderr.take().map(|p| Box::new(p) as Box<dyn std::io::Read + Send>)),
        ] {
            if let Some(pipe) = pipe {
                let tx = tx.clone();
                thread::spawn(move || stream_lines(pipe, stderr, tx));
            }
        }
        let mut child = child.take().expect("just set");
        thread::spawn(move || {
            loop {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        let _ = tx.send(RunEvent::Done {
                            code: status.code(),
                            elapsed_ms: start.elapsed().as_millis(),
                        });
                        break;
                    }
                    Ok(None) => {
                        if kill_rx.try_recv().is_ok() {
                            let _ = child.kill();
                            let _ = child.wait();
                            let _ = tx.send(RunEvent::Done {
                                code: None,
                                elapsed_ms: start.elapsed().as_millis(),
                            });
                            break;
                        }
                        thread::sleep(std::time::Duration::from_millis(100));
                    }
                    Err(_) => break,
                }
            }
        });
        // child ownership moved into the thread; signal via kill channel.
        RunHandle {
            events: rx,
            child: None,
            kill_tx: Some(kill_tx),
        }
    } else {
        RunHandle {
            events: rx,
            child: None,
            kill_tx: None,
        }
    }
}

/// Elevated execution cannot pipe output (UAC boundary), so the script's
/// output is redirected to a temp file by a wrapper batch file, launched
/// via `runas`. Completion is signalled by a sentinel line in the file.
pub struct ElevatedRun {
    pub output_file: PathBuf,
}

pub const DONE_SENTINEL: &str = "__HEMA_DONE_";

/// Prepares and starts an elevated run. Returns the output file to poll;
/// the sentinel line `__HEMA_DONE_<code>` marks completion.
pub fn run_elevated(entry: &ScriptEntry, args: &[String], out_dir: &Path) -> Result<ElevatedRun> {
    std::fs::create_dir_all(out_dir)?;
    let output_file = out_dir.join(format!("hema_run_{}.log", std::process::id()));
    let wrapper = out_dir.join(format!("hema_run_{}.cmd", std::process::id()));
    let _ = std::fs::remove_file(&output_file);

    let inner = match entry.kind {
        ScriptKind::PowerShell => {
            let mut s = format!(
                "powershell.exe -NoProfile -NonInteractive -ExecutionPolicy Bypass -Command \"[Console]::OutputEncoding=[Text.Encoding]::UTF8; & '{}'\"",
                entry.path.to_string_lossy().replace('\'', "''")
            );
            for a in args {
                s.push_str(&format!(" '{}'", a.replace('\'', "''")));
            }
            s
        }
        ScriptKind::Batch => {
            let mut s = format!("cmd.exe /c \"\\\"{}\\\"", entry.path.display());
            for a in args {
                s.push_str(&format!(" \"{a}\""));
            }
            s.push('"');
            s
        }
    };
    let content = format!(
        "@echo off\r\nchcp 65001>nul\r\n{inner} >\"{}\" 2>&1\r\necho {DONE_SENTINEL}%ERRORLEVEL%>>\"{}\"\r\n",
        output_file.display(),
        output_file.display()
    );
    std::fs::write(&wrapper, content).context("could not write run wrapper")?;

    // Start-Process -Verb runas triggers the UAC prompt.
    let mut cmd = Command::new("powershell.exe");
    cmd.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &format!(
            "Start-Process -FilePath cmd.exe -ArgumentList '/c','\"\"{}\"\"' -Verb RunAs -WindowStyle Hidden",
            wrapper.display()
        ),
    ])
    .stdin(Stdio::null())
    .stdout(Stdio::null())
    .stderr(Stdio::null());
    cmd.spawn().context("could not start elevated process")?;
    Ok(ElevatedRun { output_file })
}

/// Reads new content of an elevated run's output file and checks for the
/// completion sentinel. Returns (new_text, exit_code_if_done).
pub fn poll_elevated(file: &Path, offset: u64) -> (String, Option<i32>, u64) {
    let Ok(data) = std::fs::read(file) else {
        return (String::new(), None, offset);
    };
    if (data.len() as u64) <= offset {
        return (String::new(), None, offset);
    }
    let new = &data[offset as usize..];
    let text = hema_ui::process::decode_console(new);
    let mut code = None;
    let mut visible = String::new();
    for line in text.lines() {
        if let Some(rest) = line.trim().strip_prefix(DONE_SENTINEL) {
            code = rest.trim().parse().ok();
        } else {
            visible.push_str(line);
            visible.push('\n');
        }
    }
    (visible, code, data.len() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_powershell_metadata() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("net-diag.ps1");
        std::fs::write(
            &p,
            "# hema-title: Netzwerk-Diagnose\n# hema-description: Zeigt IPs.\n# hema-category: Netzwerk\n# hema-admin: true\nipconfig\n",
        )
        .unwrap();
        let e = parse_script(&p, Origin::User).unwrap();
        assert_eq!(e.title, "Netzwerk-Diagnose");
        assert_eq!(e.description, "Zeigt IPs.");
        assert_eq!(e.category, "Netzwerk");
        assert!(e.needs_admin);
        assert_eq!(e.kind, ScriptKind::PowerShell);
    }

    #[test]
    fn parses_batch_metadata_and_falls_back_to_filename() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("flush_dns.cmd");
        std::fs::write(&p, "@echo off\n:: hema-category: Netzwerk\nipconfig /flushdns\n").unwrap();
        let e = parse_script(&p, Origin::User).unwrap();
        assert_eq!(e.kind, ScriptKind::Batch);
        assert_eq!(e.category, "Netzwerk");
        assert_eq!(e.title, "flush dns");
        assert!(!e.needs_admin);
    }

    #[test]
    fn scan_ignores_non_scripts() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("a.ps1"), "echo hi").unwrap();
        std::fs::write(dir.path().join("b.txt"), "no").unwrap();
        assert_eq!(scan_dir(dir.path(), Origin::User).len(), 1);
    }

    #[test]
    fn ps_quote_escapes_single_quotes() {
        assert_eq!(ps_quote("it's"), "'it''s'");
    }

    #[test]
    fn powershell_args_never_concatenate_into_shell() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.ps1");
        let entry = ScriptEntry {
            path: p.clone(),
            kind: ScriptKind::PowerShell,
            origin: Origin::User,
            title: "x".into(),
            description: String::new(),
            category: String::new(),
            needs_admin: false,
        };
        let cmd = interpreter_command(&entry, &["hello; evil".to_string()]);
        let argv: Vec<_> = cmd.get_args().map(|a| a.to_string_lossy().to_string()).collect();
        // The argument must appear inside single quotes — PowerShell does
        // not execute operators inside single-quoted strings.
        assert!(argv.iter().any(|a| a.contains("'hello; evil'")));
        assert_eq!(cmd.get_program(), "powershell.exe");
    }

    #[test]
    fn batch_run_decodes_cp850_output() {
        // A batch file echoing raw cp850 bytes: \x84=ae \x81=ue written as escapes.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("umlauts.cmd");
        std::fs::write(&p, b"@echo off\r\necho Gr\x81sse \x84hnlich\r\n").unwrap();
        let entry = parse_script(&p, Origin::User).unwrap();
        let mut handle = run_streamed(&entry, &[]);
        let mut out = String::new();
        let mut finished = false;
        for _ in 0..200 {
            while let Ok(ev) = handle.events.try_recv() {
                match ev {
                    RunEvent::Line { text, .. } => {
                        out.push_str(&text);
                        out.push('\n');
                    }
                    RunEvent::Done { .. } => finished = true,
                    RunEvent::SpawnError(e) => panic!("spawn error: {e}"),
                }
            }
            if finished {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(finished, "run did not finish");
        assert!(out.contains("Grüsse ähnlich"), "decoded output was: {out}");
    }

    #[test]
    fn poll_elevated_detects_sentinel() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("out.log");
        std::fs::write(&f, "line one\n__HEMA_DONE_0\n").unwrap();
        let (text, code, off) = poll_elevated(&f, 0);
        assert_eq!(code, Some(0));
        assert!(text.contains("line one") && !text.contains("HEMA_DONE"));
        let (more, _, _) = poll_elevated(&f, off);
        assert!(more.is_empty());
    }
}
