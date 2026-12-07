//! Printer actions: port tests, job/queue management, spooler control.
//! Mutations go through UAC elevation except per-user ones
//! (default printer, test page, job deletion for own jobs).

use anyhow::{Context, Result};
use hema_ui::cmd;
use std::path::Path;

/// Validates a printer or host value before it enters a PowerShell
/// single-quoted string (defense in depth on top of `ps_quote`).
fn safe(s: &str) -> bool {
    !s.is_empty() && s.len() <= 260 && !s.contains(['\r', '\n'])
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Action {
    RestartSpooler,
    ClearQueue,
}

impl Action {
    pub const ALL: [Action; 2] = [Action::RestartSpooler, Action::ClearQueue];
}

/// Tests a network printer's reachability: ping, then TCP 9100/515/631.
/// Returns one line per check, human readable.
pub fn test_port(host: &str) -> Result<String> {
    anyhow::ensure!(host.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':')), "invalid host");
    let script = format!(
        "$h = {}
$out = @()
$ping = Test-Connection -ComputerName $h -Count 1 -Quiet -ErrorAction SilentlyContinue
$out += ('PING=' + $ping)
foreach ($p in @(9100, 515, 631)) {{
  $c = New-Object Net.Sockets.TcpClient
  $ok = $false
  try {{
    $a = $c.BeginConnect($h, $p, $null, $null)
    $ok = $a.AsyncWaitHandle.WaitOne(2000) -and $c.Connected
  }} catch {{}}
  $c.Close()
  $out += ('TCP' + $p + '=' + $ok)
}}
$out -join \"`n\"",
        cmd::ps_quote(host)
    );
    let out = cmd::powershell(&script).context("port test failed")?;
    Ok(parse_port_result(&out.stdout))
}

/// Turns the PING=/TCP…= lines into display lines. Separated for tests.
pub fn parse_port_result(text: &str) -> String {
    let mut lines = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        for (key, label) in [("PING", "Ping"), ("TCP9100", "TCP 9100 (RAW/JetDirect)"), ("TCP515", "TCP 515 (LPD)"), ("TCP631", "TCP 631 (IPP)")] {
            if let Some(val) = line.strip_prefix(key).and_then(|r| r.strip_prefix('=')) {
                lines.push(format!("{label}: {}", val.trim()));
            }
        }
    }
    lines.join("\n")
}

/// Deletes a single print job (needs elevation when not the owner).
pub fn delete_job(printer: &str, job_id: u32, work_dir: &Path) -> Result<String> {
    anyhow::ensure!(safe(printer), "invalid printer name");
    run_elevated(
        &format!("Remove-PrintJob -PrinterName {} -ID {job_id} -ErrorAction Stop; Write-Output 'job removed'", cmd::ps_quote(printer)),
        work_dir,
    )
}

/// Clears the whole queue the thorough way: stop spooler, wipe
/// spool\PRINTERS, start spooler. Needs admin.
pub fn clear_queue(work_dir: &Path) -> Result<String> {
    run_elevated(
        "Stop-Service spooler -Force -ErrorAction Stop; \
         Remove-Item \"$env:SystemRoot\\System32\\spool\\PRINTERS\\*\" -Force -ErrorAction SilentlyContinue; \
         Start-Service spooler -ErrorAction Stop; Write-Output 'queue cleared, spooler running'",
        work_dir,
    )
}

/// Restarts the print spooler. Needs admin.
pub fn restart_spooler(work_dir: &Path) -> Result<String> {
    run_elevated("Restart-Service spooler -Force -ErrorAction Stop; Write-Output 'spooler restarted'", work_dir)
}

/// Sets the default printer — per-user, no admin needed.
pub fn set_default(printer: &str) -> Result<String> {
    anyhow::ensure!(safe(printer), "invalid printer name");
    let script = format!(
        "(Get-CimInstance Win32_Printer -Filter \"Name='{}'\").SetDefaultPrinter() | Out-Null; Write-Output 'default set'",
        printer.replace('\'', "''")
    );
    let out = cmd::powershell(&script)?;
    if out.stderr.contains("not found") || out.stdout.trim().is_empty() {
        anyhow::bail!("printer not found or refused: {}", out.stderr.trim());
    }
    Ok(out.combined().trim().to_string())
}

/// Prints a test page — per-user, no admin needed.
pub fn test_page(printer: &str) -> Result<String> {
    anyhow::ensure!(safe(printer), "invalid printer name");
    let script = format!(
        "$p = Get-CimInstance Win32_Printer -Filter \"Name='{}'\"; if (-not $p) {{ throw 'printer not found' }}; Invoke-CimMethod -InputObject $p -MethodName PrintTestPage | Out-Null; Write-Output 'test page sent'",
        printer.replace('\'', "''")
    );
    let out = cmd::powershell(&script)?;
    if !out.ok() || !out.stderr.trim().is_empty() {
        anyhow::bail!(out.combined().trim().to_string());
    }
    Ok(out.combined().trim().to_string())
}

fn run_elevated(script: &str, work_dir: &Path) -> Result<String> {
    let out = cmd::powershell_elevated(script, work_dir).context("elevated run failed")?;
    let text = out.combined().trim().to_string();
    if !out.ok() {
        anyhow::bail!(if text.is_empty() { "action failed".to_string() } else { text });
    }
    Ok(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_port_result() {
        let r = parse_port_result("PING=True\nTCP9100=True\nTCP515=False\nTCP631=False\n");
        assert!(r.contains("Ping: True"));
        assert!(r.contains("TCP 9100 (RAW/JetDirect): True"));
        assert!(r.contains("TCP 515 (LPD): False"));
    }

    #[test]
    fn rejects_unsafe_names() {
        assert!(safe("HP LaserJet Büro"));
        assert!(!safe(""));
        assert!(!safe("a\nb"));
    }
}
