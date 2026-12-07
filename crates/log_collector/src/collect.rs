//! Support package sources: each one writes one or more files into the
//! staging folder. Everything runs locally; nothing is sent anywhere.

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

/// Per-file size limit; longer files are cut (event logs: newest first,
/// so the cut drops the oldest entries).
pub const MAX_FILE: u64 = 2 * 1024 * 1024;
/// Event log period: 7 days in milliseconds (wevtutil timediff).
const EVENT_PERIOD_MS: u64 = 7 * 24 * 3600 * 1000;
const EVENT_MAX: u32 = 3000;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Source {
    SystemEvents,
    ApplicationEvents,
    Network,
    SystemInfo,
    Programs,
    Drivers,
    Disks,
    HemaLogs,
}

impl Source {
    pub const ALL: [Source; 8] = [
        Source::SystemEvents,
        Source::ApplicationEvents,
        Source::Network,
        Source::SystemInfo,
        Source::Programs,
        Source::Drivers,
        Source::Disks,
        Source::HemaLogs,
    ];

    /// Stable id, also the file name stem in the package.
    pub fn id(self) -> &'static str {
        match self {
            Source::SystemEvents => "events-system",
            Source::ApplicationEvents => "events-application",
            Source::Network => "network",
            Source::SystemInfo => "systeminfo",
            Source::Programs => "programs",
            Source::Drivers => "drivers",
            Source::Disks => "disks",
            Source::HemaLogs => "hema",
        }
    }
}

/// One collected file.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub source: Source,
    /// Path inside the package, e.g. "network.txt", "hema/hema_toolbox/launcher.log".
    pub rel: String,
    pub path: PathBuf,
    pub size: u64,
    pub truncated: bool,
    /// Included in the export (user can deselect).
    pub selected: bool,
}

/// Collects one source into `stage`. Errors are per source — one failing
/// source never stops the others.
pub fn collect(source: Source, stage: &Path) -> Result<Vec<Item>> {
    std::fs::create_dir_all(stage)?;
    let text = |name: &str, content: String| -> Result<Vec<Item>> {
        Ok(vec![write_capped(source, stage, &format!("{name}.txt"), content.as_bytes())?])
    };
    match source {
        Source::SystemEvents => text(source.id(), events("System")?),
        Source::ApplicationEvents => text(source.id(), events("Application")?),
        Source::Network => {
            let mut out = run_text("ipconfig.exe", &["/all"])?;
            out.push_str("\n\n===== route print =====\n");
            out.push_str(&run_text("route.exe", &["print"]).unwrap_or_default());
            text(source.id(), out)
        }
        Source::SystemInfo => text(source.id(), run_text("systeminfo.exe", &[])?),
        Source::Programs => text(source.id(), ps_text(PROGRAMS_PS)?),
        Source::Drivers => text(source.id(), run_text("driverquery.exe", &["/v", "/fo", "list"])?),
        Source::Disks => text(source.id(), ps_text(DISKS_PS)?),
        Source::HemaLogs => {
            let appdata = dirs::config_dir().context("no %APPDATA%")?;
            hema_logs(&appdata, stage)
        }
    }
}

fn run_text(program: &str, args: &[&str]) -> Result<String> {
    let out = hema_ui::cmd::run(program, args)?;
    Ok(out.combined())
}

fn ps_text(script: &str) -> Result<String> {
    Ok(hema_ui::cmd::powershell(script)?.combined())
}

/// Critical, error and warning events of the last 7 days, newest first.
fn events(log: &str) -> Result<String> {
    let query = format!("/q:*[System[(Level=1 or Level=2 or Level=3) and TimeCreated[timediff(@SystemTime) <= {EVENT_PERIOD_MS}]]]");
    let count = format!("/c:{EVENT_MAX}");
    // wevtutil writes Windows ANSI, not the console codepage.
    Ok(hema_ui::cmd::run_ansi("wevtutil.exe", &["qe", log, &query, "/f:text", "/rd:true", &count])?.combined())
}

const PROGRAMS_PS: &str = "$keys = 'HKLM:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*', \
    'HKLM:\\Software\\WOW6432Node\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*', \
    'HKCU:\\Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\*'; \
    Get-ItemProperty $keys -ErrorAction SilentlyContinue | Where-Object DisplayName | \
    Sort-Object DisplayName -Unique | Format-Table DisplayName, DisplayVersion, Publisher, InstallDate -AutoSize | Out-String -Width 300";

const DISKS_PS: &str = "Get-Volume | Where-Object DriveLetter | Sort-Object DriveLetter | \
    Format-Table DriveLetter, FileSystemLabel, FileSystem, HealthStatus, @{n='SizeGB';e={[math]::Round($_.Size/1GB,1)}}, @{n='FreeGB';e={[math]::Round($_.SizeRemaining/1GB,1)}} -AutoSize | Out-String -Width 200; \
    Get-PhysicalDisk -ErrorAction SilentlyContinue | Format-Table FriendlyName, MediaType, HealthStatus, OperationalStatus, @{n='SizeGB';e={[math]::Round($_.Size/1GB,0)}} -AutoSize | Out-String -Width 200";

/// Writes `bytes` to `stage/rel`, cut to `MAX_FILE`.
fn write_capped(source: Source, stage: &Path, rel: &str, bytes: &[u8]) -> Result<Item> {
    let path = stage.join(rel);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let truncated = bytes.len() as u64 > MAX_FILE;
    let content: Vec<u8> = if truncated {
        let mut cut = bytes[..MAX_FILE as usize].to_vec();
        cut.extend_from_slice(b"\r\n\r\n[... hema: cut at 2 MB ...]\r\n");
        cut
    } else {
        bytes.to_vec()
    };
    std::fs::write(&path, &content).with_context(|| format!("{}", path.display()))?;
    Ok(Item { source, rel: rel.replace('\\', "/"), path, size: content.len() as u64, truncated, selected: true })
}

/// Logs of all hema apps: `%APPDATA%\hema_*\` files with log-like
/// extensions, at most one folder deep. Scripts, overrides and backups
/// are user content, not logs — skipped.
pub fn hema_logs(appdata: &Path, stage: &Path) -> Result<Vec<Item>> {
    const EXTS: [&str; 4] = ["log", "old", "jsonl", "json"];
    const SKIP_DIRS: [&str; 3] = ["scripts", "overrides", "backups"];
    let mut out = Vec::new();
    let mut apps: Vec<PathBuf> = std::fs::read_dir(appdata)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.is_dir() && p.file_name().is_some_and(|n| n.to_string_lossy().to_lowercase().starts_with("hema_")))
        .collect();
    apps.sort();
    for app in apps {
        let app_name = app.file_name().unwrap_or_default().to_string_lossy().to_string();
        let mut files: Vec<(PathBuf, String)> = Vec::new();
        for entry in std::fs::read_dir(&app)?.flatten() {
            let p = entry.path();
            let name = entry.file_name().to_string_lossy().to_string();
            if p.is_dir() {
                if SKIP_DIRS.contains(&name.to_lowercase().as_str()) {
                    continue;
                }
                for sub in std::fs::read_dir(&p).into_iter().flatten().flatten() {
                    let sp = sub.path();
                    if sp.is_file() {
                        files.push((sp, format!("{name}/{}", sub.file_name().to_string_lossy())));
                    }
                }
            } else {
                files.push((p, name));
            }
        }
        files.sort();
        for (path, rel) in files {
            let ext = path.extension().map(|e| e.to_string_lossy().to_lowercase()).unwrap_or_default();
            if !EXTS.contains(&ext.as_str()) {
                continue;
            }
            let bytes = std::fs::read(&path).unwrap_or_default();
            // Logs grow at the end: keep the newest part when cutting.
            let bytes = if bytes.len() as u64 > MAX_FILE { &bytes[bytes.len() - MAX_FILE as usize..] } else { &bytes[..] };
            out.push(write_capped(Source::HemaLogs, stage, &format!("hema/{app_name}/{rel}"), bytes)?);
        }
    }
    Ok(out)
}

/// Copies the selected items into a fresh package folder and zips it with
/// PowerShell's Compress-Archive (no zip dependency in the app). With
/// `redact`, personal data in the file contents is masked best-effort.
pub fn export_zip(items: &[Item], stage: &Path, manifest: &str, dest: &Path, redact: bool) -> Result<()> {
    let pkg = stage.join("_package");
    let _ = std::fs::remove_dir_all(&pkg);
    std::fs::create_dir_all(&pkg)?;
    let (user, computer) = (std::env::var("USERNAME").unwrap_or_default(), computer_name());
    for item in items.iter().filter(|i| i.selected) {
        let target = pkg.join(&item.rel);
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir)?;
        }
        if redact {
            let bytes = std::fs::read(&item.path).with_context(|| item.rel.clone())?;
            std::fs::write(&target, crate::redact::redact_bytes(&bytes, &user, &computer)).with_context(|| item.rel.clone())?;
        } else {
            std::fs::copy(&item.path, &target).with_context(|| item.rel.clone())?;
        }
    }
    // The manifest itself carries the user and computer name.
    let manifest = if redact { crate::redact::redact(manifest, &user, &computer) } else { manifest.to_string() };
    std::fs::write(pkg.join("manifest.txt"), manifest)?;
    let script = format!(
        "Compress-Archive -Path {} -DestinationPath {} -CompressionLevel Optimal -Force",
        hema_ui::cmd::ps_quote(&format!("{}\\*", pkg.display())),
        hema_ui::cmd::ps_quote(&dest.to_string_lossy())
    );
    let out = hema_ui::cmd::powershell(&script)?;
    let _ = std::fs::remove_dir_all(&pkg);
    anyhow::ensure!(out.ok() && dest.is_file(), "Compress-Archive: {}", out.combined().trim());
    Ok(())
}

pub fn computer_name() -> String {
    std::env::var("COMPUTERNAME").unwrap_or_else(|_| "PC".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_large_files() {
        let t = tempfile::tempdir().unwrap();
        let big = vec![b'x'; MAX_FILE as usize + 10];
        let item = write_capped(Source::Network, t.path(), "n.txt", &big).unwrap();
        assert!(item.truncated);
        assert!(item.size < MAX_FILE + 100);
        let small = write_capped(Source::Network, t.path(), "s.txt", b"ok").unwrap();
        assert!(!small.truncated && small.size == 2);
    }

    #[test]
    fn hema_logs_take_logs_and_skip_user_content() {
        let t = tempfile::tempdir().unwrap();
        let appdata = t.path().join("appdata");
        let sc = appdata.join("hema_scriptCenter");
        std::fs::create_dir_all(sc.join("history")).unwrap();
        std::fs::create_dir_all(sc.join("scripts")).unwrap();
        std::fs::create_dir_all(appdata.join("Other")).unwrap();
        std::fs::write(sc.join("scriptcenter.log"), "log").unwrap();
        std::fs::write(sc.join("history").join("runs.jsonl"), "{}").unwrap();
        std::fs::write(sc.join("scripts").join("secret.ps1"), "x").unwrap();
        std::fs::write(sc.join("image.png"), "x").unwrap();
        std::fs::write(appdata.join("Other").join("x.log"), "x").unwrap();
        let items = hema_logs(&appdata, &t.path().join("stage")).unwrap();
        let rels: Vec<_> = items.iter().map(|i| i.rel.as_str()).collect();
        assert_eq!(rels, ["hema/hema_scriptCenter/history/runs.jsonl", "hema/hema_scriptCenter/scriptcenter.log"]);
    }

    #[test]
    fn exports_selected_items_as_zip() {
        let t = tempfile::tempdir().unwrap();
        let stage = t.path().join("stage");
        let a = write_capped(Source::Network, &stage, "network.txt", b"ipconfig").unwrap();
        let mut b = write_capped(Source::Disks, &stage, "disks.txt", b"disks").unwrap();
        b.selected = false;
        let dest = t.path().join("pkg.zip");
        export_zip(&[a, b], &stage, "manifest", &dest, false).unwrap();
        let listing = hema_ui::cmd::powershell(&format!(
            "Add-Type -AssemblyName System.IO.Compression.FileSystem; [IO.Compression.ZipFile]::OpenRead({}).Entries | ForEach-Object FullName",
            hema_ui::cmd::ps_quote(&dest.to_string_lossy())
        ))
        .unwrap()
        .stdout;
        assert!(listing.contains("network.txt") && listing.contains("manifest.txt"), "{listing}");
        assert!(!listing.contains("disks.txt"), "deselected item must not be exported");
    }

    #[test]
    fn export_redacts_personal_data() {
        let t = tempfile::tempdir().unwrap();
        let stage = t.path().join("stage");
        let secret = std::env::var("USERNAME").unwrap_or_else(|_| "nobody".into());
        let a = write_capped(Source::Network, &stage, "network.txt", format!("user {secret} dns 8.8.8.8 mac 3C-EF-A5-B5-55-17 lan 192.168.1.5").as_bytes()).unwrap();
        let dest = t.path().join("pkg.zip");
        export_zip(&[a], &stage, "manifest", &dest, true).unwrap();
        let read = format!(
            "Add-Type -AssemblyName System.IO.Compression.FileSystem; $z=[IO.Compression.ZipFile]::OpenRead({}); $e=$z.GetEntry('network.txt'); $r=New-Object IO.StreamReader($e.Open()); $r.ReadToEnd(); $r.Close(); $z.Dispose()",
            hema_ui::cmd::ps_quote(&dest.to_string_lossy())
        );
        let content = hema_ui::cmd::powershell(&read).unwrap().stdout;
        assert!(!content.contains(&secret), "username leaked: {content}");
        assert!(!content.contains("8.8.8.8") && !content.contains("3C-EF-A5"), "{content}");
        assert!(content.contains("192.168.1.5"), "private ip must stay: {content}");
    }

    #[test]
    fn real_event_query_works() {
        let t = tempfile::tempdir().unwrap();
        let items = collect(Source::SystemEvents, t.path()).unwrap();
        let text = std::fs::read_to_string(&items[0].path).unwrap();
        assert!(!text.contains("Falscher Parameter") && !text.to_lowercase().contains("invalid"), "{}", &text[..text.len().min(300)]);
    }
}
