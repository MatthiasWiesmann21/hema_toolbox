//! Installing, updating and uninstalling the supporter tools from the
//! toolbox. Everything works offline: the toolbox installer bundles the
//! per-tool Inno installers, and Inno handles silent per-user installs
//! without UAC.
//!
//! Safety rails:
//! * only origins installed by an installer (UserInstall/SystemInstall)
//!   can be uninstalled — never dev builds or bundled copies;
//! * installers are matched to tools by filename, never by user input;
//! * processes are started directly with argv arrays, no shell.

use crate::launcher::{Origin, ToolSpec};
use std::path::{Path, PathBuf};

/// A bundled tool installer found next to the toolbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bundle {
    pub tool_id: String,
    pub version: String,
    pub installer: PathBuf,
}

/// Parses `hema_wifi_analyzer-Setup-0.1.0.exe` → (`hema_wifi_analyzer`, `0.1.0`).
/// Strictly the Inno `OutputBaseFilename` pattern of the tool installers.
pub fn parse_installer_name(file_name: &str) -> Option<(String, String)> {
    let stem = file_name.strip_suffix(".exe")?;
    let (tool, version) = stem.split_once("-Setup-")?;
    if tool.is_empty() || version.is_empty() || !version.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
        return None;
    }
    Some((tool.to_string(), version.to_string()))
}

/// The installer file stem a tool's installer would carry, derived from
/// its exe name (`hema_wifi_analyzer.exe` → `hema_wifi_analyzer`).
pub fn installer_stem(spec: &ToolSpec) -> &str {
    spec.exe_name.strip_suffix(".exe").unwrap_or(spec.exe_name)
}

/// Directories searched for bundled installers, in priority order.
pub fn bundle_dirs(launcher_dir: &Path) -> Vec<PathBuf> {
    // The download cache comes first: verified online installers are newer
    // than the ones bundled at toolbox build time.
    let dirs = vec![crate::update::cache_dir(), launcher_dir.join("installers")];
    // Dev builds: workspace root `installer\` next to `crates\`.
    #[cfg(debug_assertions)]
    let dirs = [dirs, vec![PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../installer"))]].concat();
    dirs
}

/// All parseable bundled installers, newest version per tool wins.
pub fn scan_bundles(dirs: &[PathBuf]) -> Vec<Bundle> {
    let mut best: Vec<Bundle> = Vec::new();
    for dir in dirs {
        let Ok(entries) = std::fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().to_string();
            let Some((tool_id, version)) = parse_installer_name(&name) else { continue };
            let bundle = Bundle { tool_id: tool_id.clone(), version: version.clone(), installer: entry.path() };
            match best.iter_mut().find(|b| b.tool_id == tool_id) {
                Some(existing) => {
                    if crate::version::compare(&version, &existing.version) == std::cmp::Ordering::Greater {
                        *existing = bundle;
                    }
                }
                None => best.push(bundle),
            }
        }
    }
    best
}

/// Newest bundled installer for one tool.
pub fn bundle_for(spec: &ToolSpec, dirs: &[PathBuf]) -> Option<Bundle> {
    scan_bundles(dirs)
        .into_iter()
        .filter(|b| b.tool_id == installer_stem(spec))
        .max_by(|a, b| crate::version::compare(&a.version, &b.version))
}

/// What the card of one tool can offer right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    /// Installed, bundled installer is newer → update possible.
    Update { from: String, to: String },
    /// Not installed, but a bundled installer exists.
    Installable { version: String },
    /// Bundled installer exists but is not newer than the install.
    UpToDate,
    /// No bundled installer at all.
    NoBundle,
}

pub fn availability(installed_version: Option<&str>, bundle: Option<&Bundle>) -> Availability {
    match (installed_version, bundle) {
        (Some(inst), Some(b)) if crate::version::compare(&b.version, inst) == std::cmp::Ordering::Greater => {
            Availability::Update { from: inst.to_string(), to: b.version.clone() }
        }
        (Some(_), Some(_)) => Availability::UpToDate,
        (Some(_), None) => Availability::NoBundle,
        (None, Some(b)) => Availability::Installable { version: b.version.clone() },
        (None, None) => Availability::NoBundle,
    }
}

/// May this detection be uninstalled? Only real installer-managed
/// origins — a dev build or a copy bundled inside the toolbox must
/// never be "uninstalled" out from under the developer/launcher.
pub fn uninstallable(origin: Option<Origin>) -> bool {
    matches!(origin, Some(Origin::UserInstall) | Some(Origin::SystemInstall))
}

const SILENT: &[&str] = &["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"];

/// Runs a bundled tool installer silently and waits for it. Blocks —
/// call from a job thread.
pub fn install(installer: &Path) -> anyhow::Result<()> {
    run_silent(installer, SILENT)
}

/// Runs the uninstaller of an installed tool silently. `exe` is the
/// detected tool exe — the uninstaller (`unins000.exe`) sits next to it.
pub fn uninstall(exe: &Path) -> anyhow::Result<()> {
    let dir = exe.parent().ok_or_else(|| anyhow::anyhow!("no parent dir"))?;
    let unins = dir.join("unins000.exe");
    if !unins.is_file() {
        anyhow::bail!("unins000.exe not found in {}", dir.display());
    }
    run_silent(&unins, SILENT)
}

fn run_silent(program: &Path, args: &[&str]) -> anyhow::Result<()> {
    use anyhow::Context;
    use std::process::Stdio;
    let mut cmd = std::process::Command::new(program);
    cmd.args(args).stdin(Stdio::null());
    hema_ui::cmd::hide_window(&mut cmd);
    let status = cmd.status().with_context(|| format!("could not start {}", program.display()))?;
    if !status.success() {
        anyhow::bail!("{} exited with {:?}", program.display(), status.code());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_installer_names() {
        assert_eq!(
            parse_installer_name("hema_wifi_analyzer-Setup-0.1.0.exe"),
            Some(("hema_wifi_analyzer".into(), "0.1.0".into()))
        );
        assert_eq!(
            parse_installer_name("hema_script_center-Setup-1.2.3.exe"),
            Some(("hema_script_center".into(), "1.2.3".into()))
        );
        assert_eq!(parse_installer_name("hema_toolbox-Setup-0.1.0.exe"), Some(("hema_toolbox".into(), "0.1.0".into())));
        assert_eq!(parse_installer_name("random.exe"), None);
        assert_eq!(parse_installer_name("hema_x-Setup-.exe"), None);
        assert_eq!(parse_installer_name("hema_x-Setup-abc.exe"), None);
        assert_eq!(parse_installer_name("hema_x-Setup-0.1.0.exe.txt"), None);
    }

    #[test]
    fn scan_picks_newest_per_tool() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("hema_wifi_analyzer-Setup-0.1.0.exe"), b"").unwrap();
        std::fs::write(t.path().join("hema_wifi_analyzer-Setup-0.2.0.exe"), b"").unwrap();
        std::fs::write(t.path().join("hema_m365_toolkit-Setup-0.1.0.exe"), b"").unwrap();
        std::fs::write(t.path().join("unrelated.txt"), b"").unwrap();
        let bundles = scan_bundles(&[t.path().to_path_buf()]);
        assert_eq!(bundles.len(), 2);
        let wifi = bundles.iter().find(|b| b.tool_id == "hema_wifi_analyzer").unwrap();
        assert_eq!(wifi.version, "0.2.0");
    }

    #[test]
    fn availability_matrix() {
        let bundle = Bundle { tool_id: "x".into(), version: "0.2.0".into(), installer: PathBuf::new() };
        assert_eq!(availability(Some("0.1.0"), Some(&bundle)), Availability::Update { from: "0.1.0".into(), to: "0.2.0".into() });
        assert_eq!(availability(Some("0.2.0"), Some(&bundle)), Availability::UpToDate);
        assert_eq!(availability(Some("0.3.0"), Some(&bundle)), Availability::UpToDate);
        assert_eq!(availability(None, Some(&bundle)), Availability::Installable { version: "0.2.0".into() });
        assert_eq!(availability(Some("0.1.0"), None), Availability::NoBundle);
        assert_eq!(availability(None, None), Availability::NoBundle);
    }

    #[test]
    fn uninstall_safety() {
        assert!(uninstallable(Some(Origin::UserInstall)));
        assert!(uninstallable(Some(Origin::SystemInstall)));
        assert!(!uninstallable(Some(Origin::DevBuild)));
        assert!(!uninstallable(Some(Origin::Bundled)));
        assert!(!uninstallable(Some(Origin::Custom)));
        assert!(!uninstallable(None));
    }

    #[test]
    fn installer_stem_matches_scanner() {
        // The wiring that makes bundle_for find anything at all.
        assert_eq!(installer_stem(&crate::launcher::WIFI_ANALYZER), "hema_wifi_analyzer");
    }
}
