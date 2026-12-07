//! Repair actions. Every one is started only after an explicit confirmation
//! in the UI; each returns a readable log of what was done.
//!
//! Values that end up in PowerShell come from the inventory and are
//! validated (`platform`, `culture`) or quoted (`ps_quote`).

use crate::diag;
use crate::inventory::Inventory;
use hema_ui::cmd::{self, ps_quote};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    ClearTeamsCache,
    RestartOutlook,
    RestartTeams,
    QuickRepair,
    RemoveCredentials,
}

impl Action {
    pub const ALL: [Action; 5] =
        [Action::ClearTeamsCache, Action::RestartOutlook, Action::RestartTeams, Action::QuickRepair, Action::RemoveCredentials];

    pub fn needs_admin(self) -> bool {
        self == Action::QuickRepair
    }

    /// Destructive: the user has to sign in again afterwards.
    pub fn destructive(self) -> bool {
        self == Action::RemoveCredentials
    }

    /// Whether the action makes sense on this device.
    pub fn available(self, inv: &Inventory) -> bool {
        match self {
            Action::ClearTeamsCache | Action::RestartTeams => inv.teams_new.is_some() || inv.teams_classic.is_some(),
            Action::RestartOutlook => inv.outlook_classic.is_some() || inv.outlook_new.is_some(),
            Action::QuickRepair => inv.c2r_exe.is_some() && inv.has_office(),
            Action::RemoveCredentials => true,
        }
    }
}

const NEW_TEAMS_APP: &str = "MSTeams_8wekyb3d8bbwe!MSTeams";
const NEW_OUTLOOK_APP: &str = "Microsoft.OutlookForWindows_8wekyb3d8bbwe!Microsoft.OutlookforWindows";

/// Stops Teams (new + classic), empties the caches, starts Teams again.
fn clear_teams_cache(inv: &Inventory) -> Result<String, String> {
    let restart = if inv.teams_new.is_some() {
        format!("Start-Process explorer.exe -ArgumentList {}", ps_quote(&format!("shell:AppsFolder\\{NEW_TEAMS_APP}")))
    } else {
        "$t = Join-Path $env:LOCALAPPDATA 'Microsoft\\Teams\\Update.exe'; if (Test-Path $t) { Start-Process $t -ArgumentList '--processStart','Teams.exe' }".into()
    };
    let script = format!(
        "Get-Process -Name ms-teams, Teams -ErrorAction SilentlyContinue | Stop-Process -Force; Start-Sleep -Seconds 2; \
         $dirs = @((Join-Path $env:LOCALAPPDATA 'Packages\\MSTeams_8wekyb3d8bbwe\\LocalCache\\Microsoft\\MSTeams')); \
         foreach ($d in 'Cache','blob_storage','databases','GPUCache','IndexedDB','Local Storage','tmp','Code Cache','Service Worker') {{ $dirs += (Join-Path $env:APPDATA \"Microsoft\\Teams\\$d\") }}; \
         $freed = 0; foreach ($d in $dirs) {{ if (Test-Path $d) {{ \
           $size = (Get-ChildItem $d -Recurse -Force -ErrorAction SilentlyContinue | Measure-Object Length -Sum).Sum; \
           Get-ChildItem $d -Force -ErrorAction SilentlyContinue | Remove-Item -Recurse -Force -ErrorAction SilentlyContinue; \
           $freed += $size; 'CLEARED=' + $d }} }}; \
         'FREED_MB=' + [math]::Round($freed / 1MB, 1); {restart}; 'STARTED'"
    );
    run_ps(&script)
}

fn restart_outlook(inv: &Inventory) -> Result<String, String> {
    let start = match (&inv.outlook_classic, &inv.outlook_new) {
        (Some(path), _) => format!("Start-Process {}", ps_quote(path)),
        (None, Some(_)) => format!("Start-Process explorer.exe -ArgumentList {}", ps_quote(&format!("shell:AppsFolder\\{NEW_OUTLOOK_APP}"))),
        (None, None) => return Err("Outlook not installed".into()),
    };
    // Graceful first (Outlook saves drafts and closes the PST/OST cleanly),
    // forced only after 20 s.
    let script = format!(
        "$p = Get-Process -Name OUTLOOK, olk -ErrorAction SilentlyContinue; \
         foreach ($x in $p) {{ [void]$x.CloseMainWindow(); 'CLOSING=' + $x.ProcessName }}; \
         $n = 0; while ((Get-Process -Name OUTLOOK, olk -ErrorAction SilentlyContinue) -and $n -lt 20) {{ Start-Sleep -Seconds 1; $n++ }}; \
         $left = Get-Process -Name OUTLOOK, olk -ErrorAction SilentlyContinue; if ($left) {{ $left | Stop-Process -Force; 'FORCED' }}; \
         Start-Sleep -Seconds 1; {start}; 'STARTED'"
    );
    run_ps(&script)
}

fn restart_teams(inv: &Inventory) -> Result<String, String> {
    let start = if inv.teams_new.is_some() {
        format!("Start-Process explorer.exe -ArgumentList {}", ps_quote(&format!("shell:AppsFolder\\{NEW_TEAMS_APP}")))
    } else {
        "$t = Join-Path $env:LOCALAPPDATA 'Microsoft\\Teams\\Update.exe'; Start-Process $t -ArgumentList '--processStart','Teams.exe'".into()
    };
    run_ps(&format!(
        "Get-Process -Name ms-teams, Teams -ErrorAction SilentlyContinue | Stop-Process -Force; 'STOPPED'; Start-Sleep -Seconds 2; {start}; 'STARTED'"
    ))
}

pub fn valid_platform(p: &str) -> bool {
    matches!(p, "x64" | "x86")
}

/// "de-de", "en-us", "fr-ch" …
pub fn valid_culture(c: &str) -> bool {
    let b = c.as_bytes();
    b.len() == 5 && b[2] == b'-' && b.iter().enumerate().all(|(i, ch)| i == 2 || ch.is_ascii_alphabetic())
}

/// The Office Quick Repair command (runs offline, ~5–10 minutes; Office
/// apps are closed by Office itself — forceappshutdown).
pub fn quick_repair_script(inv: &Inventory) -> Result<String, String> {
    let exe = inv.c2r_exe.as_deref().ok_or("OfficeClickToRun.exe not found")?;
    let platform = inv.platform.as_deref().filter(|p| valid_platform(p)).ok_or("unknown Office platform")?;
    let culture = inv.culture.as_deref().filter(|c| valid_culture(c)).ok_or("unknown Office language")?;
    Ok(format!(
        "& {} scenario=Repair platform={platform} culture={culture} forceappshutdown=True RepairType=QuickRepair DisplayLevel=True; 'STARTED'",
        ps_quote(exe)
    ))
}

fn remove_credentials() -> Result<String, String> {
    let creds = diag::credentials()?;
    if creds.is_empty() {
        return Ok("NONE".into());
    }
    let mut log = String::new();
    for c in creds {
        let arg = format!("/delete:{}", c.target);
        match cmd::run("cmdkey.exe", &[&arg]) {
            Ok(o) if o.ok() => log.push_str(&format!("REMOVED={}\n", c.target)),
            Ok(o) => log.push_str(&format!("FAILED={} {}\n", c.target, o.combined().trim())),
            Err(e) => log.push_str(&format!("FAILED={} {e}\n", c.target)),
        }
    }
    Ok(log)
}

fn run_ps(script: &str) -> Result<String, String> {
    let out = cmd::powershell(script).map_err(|e| format!("{e:#}"))?;
    if out.ok() { Ok(out.combined()) } else { Err(out.combined()) }
}

/// Runs an action (blocking — call from a job).
pub fn run(action: Action, inv: &Inventory, work_dir: &Path) -> Result<String, String> {
    match action {
        Action::ClearTeamsCache => clear_teams_cache(inv),
        Action::RestartOutlook => restart_outlook(inv),
        Action::RestartTeams => restart_teams(inv),
        Action::QuickRepair => {
            let script = quick_repair_script(inv)?;
            let out = cmd::powershell_elevated(&script, work_dir).map_err(|e| format!("{e:#}"))?;
            if out.ok() { Ok(out.combined()) } else { Err(out.combined()) }
        }
        Action::RemoveCredentials => remove_credentials(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inv() -> Inventory {
        Inventory {
            office_version: Some("16.0.1".into()),
            platform: Some("x64".into()),
            culture: Some("de-de".into()),
            c2r_exe: Some(r"C:\Program Files\Common Files\Microsoft Shared\ClickToRun\OfficeClickToRun.exe".into()),
            teams_new: Some("1".into()),
            ..Default::default()
        }
    }

    #[test]
    fn quick_repair_command_is_validated() {
        let s = quick_repair_script(&inv()).unwrap();
        assert!(s.starts_with("& 'C:\\Program Files\\Common Files"));
        assert!(s.contains("platform=x64 culture=de-de") && s.contains("RepairType=QuickRepair"));
        let mut bad = inv();
        bad.culture = Some("de-de; calc".into());
        assert!(quick_repair_script(&bad).is_err());
        bad = inv();
        bad.platform = Some("arm; x".into());
        assert!(quick_repair_script(&bad).is_err());
    }

    #[test]
    fn availability_follows_inventory() {
        let i = inv();
        assert!(Action::ClearTeamsCache.available(&i));
        assert!(!Action::RestartOutlook.available(&i));
        assert!(Action::QuickRepair.available(&i));
        assert!(Action::QuickRepair.needs_admin() && Action::RemoveCredentials.destructive());
    }

    #[test]
    fn culture_validation() {
        assert!(valid_culture("de-de") && valid_culture("fr-CH"));
        assert!(!valid_culture("de") && !valid_culture("de_de") && !valid_culture("d1-de"));
    }
}
