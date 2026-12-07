//! Windows Update status probe (read-only): services, reboot pending,
//! last successful install, pending updates and history via the COM
//! API `Microsoft.Update.Session` through PowerShell. Pure parsing is
//! separated for tests.

use anyhow::Result;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Service {
    pub name: String,
    /// 4 = running, 1 = stopped (Win32 Status enum).
    pub status: u32,
    /// 2 = automatic, 3 = manual, 4 = disabled.
    pub start_type: u32,
}

impl Service {
    pub fn running(&self) -> bool {
        self.status == 4
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Status {
    pub services: Vec<Service>,
    pub reboot_pending: bool,
    /// e.g. "2026-12-01 09:31:22" as Windows reports it, empty if unknown.
    pub last_install: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct UpdateEntry {
    pub title: String,
    pub kb: String,
    /// History only: HRESULT of the installation attempt.
    pub result_code: Option<String>,
    pub date: String,
}

/// Status probe: services + reboot pending + last install time.
const STATUS_PROBE: &str = r#"
Get-Service wuauserv,bits,cryptsvc,msiserver -ErrorAction SilentlyContinue | ForEach-Object {
  Write-Output ("SVC=" + $_.Name + "|" + [int]$_.Status + "|" + [int]$_.StartType)
}
$rp = (Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\Component Based Servicing\RebootPending') -or
      (Test-Path 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\RebootRequired')
Write-Output ("REBOOT=" + $rp)
$li = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\WindowsUpdate\Auto Update\Results\Install' -ErrorAction SilentlyContinue).LastSuccessTime
Write-Output ("LASTINSTALL=" + $li)
"#;

pub fn read_status() -> Result<Status> {
    let out = hema_ui::cmd::powershell(STATUS_PROBE)?;
    Ok(parse_status(&out.stdout))
}

pub fn parse_status(text: &str) -> Status {
    let mut st = Status::default();
    for line in text.lines() {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("SVC=") {
            let mut p = rest.splitn(3, '|');
            st.services.push(Service {
                name: p.next().unwrap_or("").to_string(),
                status: p.next().unwrap_or("0").trim().parse().unwrap_or(0),
                start_type: p.next().unwrap_or("0").trim().parse().unwrap_or(0),
            });
        } else if let Some(v) = line.strip_prefix("REBOOT=") {
            st.reboot_pending = v.trim().eq_ignore_ascii_case("true");
        } else if let Some(v) = line.strip_prefix("LASTINSTALL=") {
            st.last_install = v.trim().to_string();
        }
    }
    st
}

/// Pending updates via COM. Can take minutes when Windows Update is busy
/// — always run in a job. Emits `TITLE|KB` lines.
const PENDING_PROBE: &str = r#"
try {
  $s = New-Object -ComObject Microsoft.Update.Session
  $searcher = $s.CreateUpdateSearcher()
  $r = $searcher.Search("IsInstalled=0 and IsHidden=0")
  Write-Output ("COUNT=" + $r.Updates.Count)
  foreach ($u in $r.Updates) {
    $kb = ($u.KBArticleIDs -join ',')
    Write-Output ("UPD=" + ($u.Title -replace '\|',';') + "|" + $kb)
  }
} catch {
  Write-Output ("ERROR=" + $_.Exception.Message)
}
"#;

pub fn search_pending() -> Result<Vec<UpdateEntry>, String> {
    let out = hema_ui::cmd::powershell(PENDING_PROBE).map_err(|e| e.to_string())?;
    let text = out.combined();
    if let Some(err) = text.lines().find_map(|l| l.trim().strip_prefix("ERROR=")) {
        return Err(err.trim().to_string());
    }
    Ok(parse_updates(&text, false))
}

/// Update history via COM, newest last in the API — we flip it.
const HISTORY_PROBE: &str = r#"
try {
  $s = New-Object -ComObject Microsoft.Update.Session
  $searcher = $s.CreateUpdateSearcher()
  $n = $searcher.GetTotalHistoryCount()
  $h = $searcher.QueryHistory(0, [Math]::Min($n, 30))
  foreach ($e in $h) {
    Write-Output ("HIST=" + ($e.Title -replace '\|',';') + "|" + ('0x{0:X8}' -f $e.HResult) + "|" + $e.Date)
  }
} catch {
  Write-Output ("ERROR=" + $_.Exception.Message)
}
"#;

pub fn read_history() -> Result<Vec<UpdateEntry>, String> {
    let out = hema_ui::cmd::powershell(HISTORY_PROBE).map_err(|e| e.to_string())?;
    let text = out.combined();
    if let Some(err) = text.lines().find_map(|l| l.trim().strip_prefix("ERROR=")) {
        return Err(err.trim().to_string());
    }
    Ok(parse_updates(&text, true))
}

/// Parses UPD=/HIST= lines. `history` chooses the 3-field variant.
pub fn parse_updates(text: &str, history: bool) -> Vec<UpdateEntry> {
    let prefix = if history { "HIST=" } else { "UPD=" };
    text.lines()
        .filter_map(|l| {
            let rest = l.trim().strip_prefix(prefix)?;
            let mut p = rest.splitn(3, '|');
            let title = p.next().unwrap_or("").to_string();
            let a = p.next().unwrap_or("").to_string();
            let b = p.next().unwrap_or("").to_string();
            Some(if history {
                let kb = extract_kb(&title);
                UpdateEntry { title, kb, result_code: Some(a), date: b }
            } else {
                UpdateEntry { title, kb: a, result_code: None, date: String::new() }
            })
        })
        .collect()
}

/// Pulls "KB1234567" out of a title when present.
pub fn extract_kb(title: &str) -> String {
    let bytes = title.as_bytes();
    for i in 0..bytes.len().saturating_sub(2) {
        if bytes[i] == b'K' && bytes[i + 1] == b'B' {
            let digits: String = title[i + 2..].chars().take_while(|c| c.is_ascii_digit()).collect();
            if digits.len() >= 5 {
                return format!("KB{digits}");
            }
        }
    }
    String::new()
}

/// Explanation key for frequent 0x8024… codes — the UI maps keys to
/// translated plain language. `None` = success or nothing useful to say.
pub fn explain_hresult(code: &str) -> Option<&'static str> {
    Some(match code {
        "0x00000000" => return None,
        "0x8024402C" | "0x8024401C" => "xlate_server",
        "0x80240017" | "0x80070002" | "0x8007000D" | "0x8024A105" => "xlate_reset",
        "0x80070BC9" => "xlate_dism",
        "0x8024F001" | "0x8024F003" => "xlate_busy",
        _ if code.starts_with("0x8") => "xlate_generic",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_status() {
        let st = parse_status("SVC=bits|4|2\r\nSVC=wuauserv|1|3\r\nREBOOT=True\r\nLASTINSTALL=2026-12-01 09:31:22\r\n");
        assert_eq!(st.services.len(), 2);
        assert!(st.services[0].running() && !st.services[1].running());
        assert!(st.reboot_pending);
        assert_eq!(st.last_install, "2026-12-01 09:31:22");
    }

    #[test]
    fn parses_pending_and_history() {
        let pending = parse_updates("UPD=2026-01 Kumulatives Update für Windows 11 (KB5070311)|5070311\r\n", false);
        assert_eq!(pending[0].kb, "5070311");
        let hist = parse_updates("HIST=Security Update (KB5066137)|0x00000000|2026-11-01 08:00:00\r\n", true);
        assert_eq!(hist[0].kb, "KB5066137");
        assert_eq!(hist[0].result_code.as_deref(), Some("0x00000000"));
    }

    #[test]
    fn extracts_kb() {
        assert_eq!(extract_kb("Update für Windows (KB5070311) x64"), "KB5070311");
        assert_eq!(extract_kb("Definition Update"), "");
    }

    #[test]
    fn explains_codes() {
        assert!(explain_hresult("0x00000000").is_none());
        assert_eq!(explain_hresult("0x8024402C"), Some("xlate_server"));
        assert_eq!(explain_hresult("0x80070002"), Some("xlate_reset"));
    }

    #[test]
    #[cfg(windows)]
    fn live_status_probe() {
        let st = read_status().expect("probe");
        assert!(st.services.len() >= 3, "services missing: {:?}", st.services);
    }
}
