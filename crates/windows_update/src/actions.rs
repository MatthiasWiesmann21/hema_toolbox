//! Windows Update repair actions: component reset, sfc, DISM.
//! All need admin and run long — they stream their output lines through
//! a channel by polling the elevated wrapper's log file.

use anyhow::{Context, Result};
use std::path::Path;
use std::sync::mpsc::{channel, Receiver};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    ResetComponents,
    Sfc,
    Dism,
}

impl Action {
    pub const ALL: [Action; 3] = [Action::ResetComponents, Action::Sfc, Action::Dism];

    pub fn script(self) -> &'static str {
        match self {
            // Rename instead of delete: if anything goes wrong the old
            // folders can be renamed back — nothing is lost.
            Action::ResetComponents => {
                "Stop-Service bits,wuauserv,cryptsvc,msiserver -Force -ErrorAction SilentlyContinue\r\n\
                 $stamp = Get-Date -Format 'yyyyMMdd-HHmmss'\r\n\
                 foreach ($f in @(\"$env:SystemRoot\\SoftwareDistribution\", \"$env:SystemRoot\\System32\\catroot2\")) {\r\n\
                   if (Test-Path $f) {\r\n\
                     Rename-Item $f ($f + '.bak-' + $stamp) -ErrorAction SilentlyContinue\r\n\
                     Write-Output (\"renamed: \" + $f)\r\n\
                   }\r\n\
                 }\r\n\
                 Start-Service bits,wuauserv,cryptsvc -ErrorAction SilentlyContinue\r\n\
                 Write-Output 'update components reset'"
            }
            Action::Sfc => "sfc /scannow",
            Action::Dism => "DISM /Online /Cleanup-Image /RestoreHealth",
        }
    }
}

/// Runs `script` elevated and streams output lines as they appear in the
/// elevated wrapper's log file. The receiver closes when the process is
/// done; the last line is `DONE=<exit code>`.
pub fn stream(action: Action, work_dir: &Path) -> Result<Receiver<String>> {
    std::fs::create_dir_all(work_dir)?;
    let stamp = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or_default();
    let script_path = work_dir.join(format!("wu_{stamp}.ps1"));
    let out_path = work_dir.join(format!("wu_{stamp}.log"));
    let pid_path = work_dir.join(format!("wu_{stamp}.pid"));
    let out = hema_ui::cmd::ps_quote(&out_path.to_string_lossy());
    let script = action.script();
    // Same wrapper pattern as hema_ui::cmd::powershell_elevated, but the
    // launcher does NOT wait — we poll the log file ourselves.
    let wrapper = format!(
        "\u{feff}[Console]::OutputEncoding=[Text.Encoding]::UTF8\r\n& {{\r\n{script}\r\n}} *>&1 | Out-File -FilePath {out} -Encoding utf8 -Width 400\r\n'__HEMA_DONE_' + $LASTEXITCODE | Out-File -FilePath {out} -Append -Encoding utf8\r\n"
    );
    std::fs::write(&script_path, &wrapper).context("could not write script")?;
    let launcher = format!(
        "$p = Start-Process -FilePath powershell.exe -Verb RunAs -PassThru -WindowStyle Hidden \
         -ArgumentList '-NoProfile','-NonInteractive','-ExecutionPolicy','Bypass','-File',{}; \
         $p.Id | Out-File {} -Encoding ascii",
        hema_ui::cmd::ps_quote(&format!("\"{}\"", script_path.display())),
        hema_ui::cmd::ps_quote(&pid_path.to_string_lossy())
    );
    let started = hema_ui::cmd::powershell(&launcher).context("could not start elevated process")?;
    if !started.stderr.trim().is_empty() {
        anyhow::bail!(started.stderr.trim().to_string());
    }
    let (tx, rx) = channel();
    std::thread::spawn(move || {
        let mut offset = 0u64;
        // Ticks without a log file: after ~30 s without one the UAC
        // prompt was almost certainly declined.
        let mut missing = 0u32;
        loop {
            if let Ok(bytes) = std::fs::read(&out_path) {
                missing = 0;
                if bytes.len() as u64 > offset {
                    let new = &bytes[offset as usize..];
                    offset = bytes.len() as u64;
                    let text = hema_ui::process::decode_console(new.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(new));
                    let mut done = false;
                    for line in text.lines() {
                        if let Some(code) = line.trim().strip_prefix("__HEMA_DONE_") {
                            let _ = tx.send(format!("DONE={}", code.trim()));
                            done = true;
                        } else if !line.trim().is_empty() {
                            let _ = tx.send(line.trim_end().to_string());
                        }
                    }
                    if done {
                        break;
                    }
                }
            } else {
                missing += 1;
                if missing > 34 {
                    let _ = tx.send("DONE=declined".to_string());
                    break;
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(900));
        }
        let _ = std::fs::remove_file(&script_path);
    });
    Ok(rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scripts_are_sane() {
        assert!(Action::ResetComponents.script().contains("Rename-Item"));
        assert!(!Action::ResetComponents.script().contains("Remove-Item"));
        assert!(Action::Sfc.script().contains("scannow"));
        assert!(Action::Dism.script().contains("RestoreHealth"));
    }
}
