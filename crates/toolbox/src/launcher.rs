//! Tool registry, detection and process launch.
//!
//! Tools are separate executables. The launcher only checks files on disk
//! and starts processes directly (never through a shell), so a crashing or
//! missing tool can never take the launcher down.

use std::path::{Path, PathBuf};

/// Static description of a launchable tool. `id` is stable and is used as
/// key in settings (and later for updates / cloud / permissions).
#[derive(Debug)]
pub struct ToolSpec {
    pub id: &'static str,
    pub name: &'static str,
    pub exe_name: &'static str,
    /// Files that must sit next to the exe for the tool to start.
    pub companions: &'static [&'static str],
    /// Folder below `<launcher>\tools\` in the bundled install.
    pub bundle_dir: &'static str,
    /// Folder name of the tool's standalone installer
    /// (`%LOCALAPPDATA%\Programs\<name>` / `%ProgramFiles%\<name>`),
    /// `None` for tools that only ship inside the toolbox.
    pub install_dir: Option<&'static str>,
    /// Protected tools will require Hema admin authentication (future).
    pub requires_admin: bool,
}

pub const PDF_TOOL: ToolSpec = ToolSpec {
    id: "hema_pdf_tool",
    name: "hema pdfTool",
    exe_name: "hema_pdf_tool.exe",
    companions: &["pdfium.dll"],
    bundle_dir: "hema_pdfTool",
    install_dir: Some("hema pdfTool"),
    requires_admin: false,
};

/// Customer tools shown on the "hema Tools" screen.
pub const TOOLS: &[&ToolSpec] = &[&PDF_TOOL];

/// pcvisit customer module for remote support. Portable exe (no install),
/// bundled under `tools\pcvisit\` when available.
pub const PCVISIT: ToolSpec = ToolSpec {
    id: "pcvisit",
    name: "pcvisit",
    exe_name: "pcvisit_Kunden-Modul.exe",
    companions: &[],
    bundle_dir: "pcvisit",
    install_dir: None,
    requires_admin: false,
};

/// Script Center — supporter tool, shown in the admin area. Standalone
/// installer exists; during development it sits next to the toolbox exe in
/// the workspace target dir.
pub const SCRIPT_CENTER: ToolSpec = ToolSpec {
    id: "hema_script_center",
    name: "hema Script Center",
    exe_name: "hema_script_center.exe",
    companions: &[],
    bundle_dir: "script_center",
    install_dir: Some("Hema Script Center"),
    requires_admin: true,
};

pub const WIFI_ANALYZER: ToolSpec = ToolSpec {
    id: "hema_wifi_analyzer",
    name: "hema WLAN Analyzer",
    exe_name: "hema_wifi_analyzer.exe",
    companions: &[],
    bundle_dir: "wifi_analyzer",
    install_dir: Some("Hema WLAN Analyzer"),
    requires_admin: true,
};

pub const M365_TOOLKIT: ToolSpec = ToolSpec {
    id: "hema_m365_toolkit",
    name: "hema M365 Toolkit",
    exe_name: "hema_m365_toolkit.exe",
    companions: &[],
    bundle_dir: "m365_toolkit",
    install_dir: Some("Hema M365 Toolkit"),
    requires_admin: true,
};

pub const NETWORK_SYSTEM: ToolSpec = ToolSpec {
    id: "hema_network_system",
    name: "hema Netzwerk & System",
    exe_name: "hema_network_system.exe",
    companions: &[],
    bundle_dir: "network_system",
    install_dir: Some("Hema Netzwerk und System"),
    requires_admin: true,
};

pub const PRINTER_TOOLKIT: ToolSpec = ToolSpec {
    id: "hema_printer_toolkit",
    name: "hema Drucker-Toolkit",
    exe_name: "hema_printer_toolkit.exe",
    companions: &[],
    bundle_dir: "printer_toolkit",
    install_dir: Some("Hema Drucker-Toolkit"),
    requires_admin: true,
};

pub const WINDOWS_UPDATE: ToolSpec = ToolSpec {
    id: "hema_windows_update",
    name: "hema Windows-Update",
    exe_name: "hema_windows_update.exe",
    companions: &[],
    bundle_dir: "windows_update",
    install_dir: Some("Hema Windows-Update"),
    requires_admin: true,
};

pub const LOG_COLLECTOR: ToolSpec = ToolSpec {
    id: "hema_log_collector",
    name: "hema Log-Sammler",
    exe_name: "hema_log_collector.exe",
    companions: &[],
    bundle_dir: "log_collector",
    install_dir: Some("Hema Log-Sammler"),
    requires_admin: true,
};

/// Supporter tools shown in the admin area. All are crates of this
/// workspace, so dev builds sit next to the toolbox exe.
pub const SUPPORTER_TOOLS: &[&ToolSpec] = &[&SCRIPT_CENTER, &WIFI_ANALYZER, &M365_TOOLKIT, &NETWORK_SYSTEM, &LOG_COLLECTOR, &PRINTER_TOOLKIT, &WINDOWS_UPDATE];

/// Where a candidate exe was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    /// Chosen manually by the user.
    Custom,
    /// Shipped with the toolbox installer.
    Bundled,
    /// Standalone per-user install.
    UserInstall,
    /// Standalone machine-wide install.
    SystemInstall,
    /// Sibling project build (debug builds only).
    DevBuild,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Check {
    Ok,
    ExeMissing,
    CompanionMissing(String),
}

/// Folders searched during auto-detection. Kept explicit so tests can
/// point them at temp directories.
#[derive(Debug, Default, Clone)]
pub struct SearchRoots {
    pub launcher_dir: Option<PathBuf>,
    pub local_programs: Option<PathBuf>,
    pub program_files: Option<PathBuf>,
    pub dev_dir: Option<PathBuf>,
}

impl SearchRoots {
    pub fn system() -> Self {
        let launcher_dir = std::env::current_exe()
            .ok()
            .and_then(|e| e.parent().map(Path::to_path_buf));
        let local_programs = dirs::data_local_dir().map(|d| d.join("Programs"));
        let program_files = std::env::var_os("ProgramFiles").map(PathBuf::from);
        #[cfg(debug_assertions)]
        let dev_dir = Some(PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/../../..")));
        #[cfg(not(debug_assertions))]
        let dev_dir = None;
        Self {
            launcher_dir,
            local_programs,
            program_files,
            dev_dir,
        }
    }
}

/// Auto-detect candidates in priority order.
pub fn candidates(spec: &ToolSpec, roots: &SearchRoots) -> Vec<(Origin, PathBuf)> {
    let mut out = Vec::new();
    if let Some(d) = &roots.launcher_dir {
        out.push((Origin::Bundled, d.join("tools").join(spec.bundle_dir).join(spec.exe_name)));
    }
    if let Some(name) = spec.install_dir {
        if let Some(d) = &roots.local_programs {
            out.push((Origin::UserInstall, d.join(name).join(spec.exe_name)));
        }
        if let Some(d) = &roots.program_files {
            out.push((Origin::SystemInstall, d.join(name).join(spec.exe_name)));
        }
    }
    if roots.dev_dir.is_some() {
        if SUPPORTER_TOOLS.iter().any(|s| s.id == spec.id) {
            // Monorepo dev builds land in the same workspace target dir as
            // the toolbox exe itself.
            if let Some(d) = &roots.launcher_dir {
                out.push((Origin::DevBuild, d.join(spec.exe_name)));
            }
        } else if let Some(d) = &roots.dev_dir {
            let p = match spec.install_dir {
                Some(_) => d.join(spec.bundle_dir).join("target").join("release"),
                None => d.join("hema_toolbox").join("vendor").join(spec.bundle_dir),
            };
            out.push((Origin::DevBuild, p.join(spec.exe_name)));
        }
    }
    out
}

pub fn check(spec: &ToolSpec, exe: &Path) -> Check {
    if !exe.is_file() {
        return Check::ExeMissing;
    }
    let dir = exe.parent().unwrap_or(Path::new("."));
    match spec.companions.iter().find(|c| !dir.join(c).is_file()) {
        Some(c) => Check::CompanionMissing((*c).to_string()),
        None => Check::Ok,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    Ready,
    NotFound,
    /// Exe found, but a required file next to it is missing.
    CompanionMissing(String),
    /// The manually configured path does not exist.
    InvalidPath,
}

#[derive(Debug, Clone)]
pub struct Detection {
    pub status: Status,
    /// Exe to launch (if ready) or the most relevant broken candidate.
    pub exe: Option<PathBuf>,
    pub origin: Option<Origin>,
    /// Version resource of the found exe, e.g. `0.1.0.0`.
    pub version: Option<String>,
    /// Every path that was checked, for the diagnostics window.
    pub checked: Vec<(Origin, PathBuf, Check)>,
}

impl Detection {
    pub fn ready_exe(&self) -> Option<&Path> {
        (self.status == Status::Ready).then_some(self.exe.as_deref()).flatten()
    }
}

/// A manual override is authoritative: if it is broken we report that
/// instead of silently falling back to another install.
pub fn detect(spec: &ToolSpec, custom: Option<&Path>, roots: &SearchRoots) -> Detection {
    let list = match custom {
        Some(p) => vec![(Origin::Custom, p.to_path_buf())],
        None => candidates(spec, roots),
    };
    let checked: Vec<_> = list
        .into_iter()
        .map(|(o, p)| {
            let c = check(spec, &p);
            (o, p, c)
        })
        .collect();

    let pick = |pred: &dyn Fn(&Check) -> bool| checked.iter().find(|(_, _, c)| pred(c));
    let (status, found) = if let Some(hit) = pick(&|c| *c == Check::Ok) {
        (Status::Ready, Some(hit))
    } else if let Some(hit @ (_, _, Check::CompanionMissing(f))) =
        pick(&|c| matches!(c, Check::CompanionMissing(_)))
    {
        (Status::CompanionMissing(f.clone()), Some(hit))
    } else if custom.is_some() {
        (Status::InvalidPath, checked.first())
    } else {
        (Status::NotFound, None)
    };

    let exe = found.map(|(_, p, _)| p.clone());
    let version = exe.as_deref().filter(|p| p.is_file()).and_then(crate::version::file_version);
    Detection {
        status,
        exe,
        origin: found.map(|(o, _, _)| *o),
        version,
        checked,
    }
}

pub use hema_ui::process::{launch_detached as launch, open_url};

#[cfg(test)]
mod tests {
    use super::*;

    fn install(dir: &Path, with_dll: bool) -> PathBuf {
        std::fs::create_dir_all(dir).unwrap();
        let exe = dir.join(PDF_TOOL.exe_name);
        std::fs::write(&exe, b"").unwrap();
        if with_dll {
            std::fs::write(dir.join("pdfium.dll"), b"").unwrap();
        }
        exe
    }

    fn roots(base: &Path) -> SearchRoots {
        SearchRoots {
            launcher_dir: Some(base.join("launcher")),
            local_programs: Some(base.join("local")),
            program_files: Some(base.join("pf")),
            dev_dir: None,
        }
    }

    #[test]
    fn script_center_devbuild_next_to_launcher() {
        let t = tempfile::tempdir().unwrap();
        let mut r = roots(t.path());
        r.dev_dir = Some(t.path().join("repo"));
        let launcher = t.path().join("launcher");
        std::fs::create_dir_all(&launcher).unwrap();
        std::fs::write(launcher.join(SCRIPT_CENTER.exe_name), b"").unwrap();
        let d = detect(&SCRIPT_CENTER, None, &r);
        assert_eq!(d.status, Status::Ready);
        assert_eq!(d.origin, Some(Origin::DevBuild));
    }

    #[test]
    fn script_center_user_install() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("local").join("Hema Script Center");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(SCRIPT_CENTER.exe_name), b"").unwrap();
        let d = detect(&SCRIPT_CENTER, None, &roots(t.path()));
        assert_eq!(d.status, Status::Ready);
        assert_eq!(d.origin, Some(Origin::UserInstall));
    }

    #[test]
    fn nothing_installed() {
        let t = tempfile::tempdir().unwrap();
        let d = detect(&PDF_TOOL, None, &roots(t.path()));
        assert_eq!(d.status, Status::NotFound);
        assert_eq!(d.checked.len(), 3);
        assert!(d.ready_exe().is_none());
    }

    #[test]
    fn bundled_wins_over_installed() {
        let t = tempfile::tempdir().unwrap();
        install(&t.path().join("local").join("hema pdfTool"), true);
        let bundled = install(&t.path().join("launcher").join("tools").join("hema_pdfTool"), true);
        let d = detect(&PDF_TOOL, None, &roots(t.path()));
        assert_eq!(d.status, Status::Ready);
        assert_eq!(d.origin, Some(Origin::Bundled));
        assert_eq!(d.ready_exe(), Some(bundled.as_path()));
    }

    #[test]
    fn complete_install_preferred_over_broken_one() {
        let t = tempfile::tempdir().unwrap();
        install(&t.path().join("launcher").join("tools").join("hema_pdfTool"), false);
        let pf = install(&t.path().join("pf").join("hema pdfTool"), true);
        let d = detect(&PDF_TOOL, None, &roots(t.path()));
        assert_eq!(d.origin, Some(Origin::SystemInstall));
        assert_eq!(d.ready_exe(), Some(pf.as_path()));
    }

    #[test]
    fn missing_dll_is_reported() {
        let t = tempfile::tempdir().unwrap();
        install(&t.path().join("local").join("hema pdfTool"), false);
        let d = detect(&PDF_TOOL, None, &roots(t.path()));
        assert_eq!(d.status, Status::CompanionMissing("pdfium.dll".into()));
        assert_eq!(d.origin, Some(Origin::UserInstall));
        assert!(d.ready_exe().is_none());
    }

    #[test]
    fn broken_override_does_not_fall_back() {
        let t = tempfile::tempdir().unwrap();
        install(&t.path().join("local").join("hema pdfTool"), true);
        let bogus = t.path().join("nope").join("hema_pdf_tool.exe");
        let d = detect(&PDF_TOOL, Some(&bogus), &roots(t.path()));
        assert_eq!(d.status, Status::InvalidPath);
        assert_eq!(d.origin, Some(Origin::Custom));
        assert_eq!(d.checked.len(), 1);
    }

    #[test]
    fn valid_override_is_used() {
        let t = tempfile::tempdir().unwrap();
        install(&t.path().join("local").join("hema pdfTool"), true);
        let custom = install(&t.path().join("custom"), true);
        let d = detect(&PDF_TOOL, Some(&custom), &roots(t.path()));
        assert_eq!(d.origin, Some(Origin::Custom));
        assert_eq!(d.ready_exe(), Some(custom.as_path()));
    }

    #[test]
    fn bundle_only_tool_skips_install_dirs() {
        let t = tempfile::tempdir().unwrap();
        let c = candidates(&PCVISIT, &roots(t.path()));
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].0, Origin::Bundled);
        assert!(c[0].1.ends_with(r"tools\pcvisit\pcvisit_Kunden-Modul.exe"));
    }

    #[test]
    fn launch_reports_missing_exe() {
        let t = tempfile::tempdir().unwrap();
        assert!(launch(&t.path().join("missing.exe")).is_err());
    }
}
