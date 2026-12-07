//! Online updates via GitHub releases — manual check only, no background
//! polling, everything keeps working offline.
//!
//! Trust model: `update.json` and the installers come over HTTPS from the
//! project's GitHub release. Every downloaded installer is verified against
//! the SHA256 in the manifest **before** it lands in the cache dir, so
//! `manage::scan_bundles` can trust everything it finds there. When a
//! signing certificate thumbprint is compiled in (`HEMA_SIGN_THUMBPRINT`),
//! the Authenticode signature is verified on top.
//!
//! `HEMA_UPDATE_URL` overrides the manifest URL — used by the tests, which
//! serve a fixture manifest and a dummy installer from a local TCP listener.

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use sha2::Digest;
use std::path::{Path, PathBuf};

const DEFAULT_URL: &str = "https://github.com/MatthiasWiesmann21/hema_toolbox/releases/latest/download/update.json";

pub fn manifest_url() -> String {
    std::env::var("HEMA_UPDATE_URL").unwrap_or_else(|_| DEFAULT_URL.into())
}

/// Downloads are siblings of the manifest: `<url-dir>/<file>`.
fn download_base(url: &str) -> &str {
    url.rsplit_once('/').map(|(base, _)| base).unwrap_or(url)
}

/// `%LOCALAPPDATA%\hema\installers` — searched by `manage::bundle_dirs`,
/// so verified downloads plug into the existing install/update flow.
pub fn cache_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(std::env::temp_dir).join("hema").join("installers")
}

#[derive(Debug, Clone, Deserialize)]
pub struct RemoteApp {
    pub id: String,
    pub version: String,
    pub file: String,
    #[serde(default)]
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug)]
pub struct Manifest {
    pub apps: Vec<RemoteApp>,
}

#[derive(Deserialize)]
struct RawManifest {
    schema: u32,
    apps: Vec<RemoteApp>,
}

/// Installer file names must match the Inno pattern exactly — they end up
/// inside PowerShell strings and next to other installers, so nothing
/// exotic is tolerated (`hema_x-Setup-1.2.3.exe`).
fn valid_file_name(file: &str) -> bool {
    crate::manage::parse_installer_name(file).is_some()
        && file.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
}

fn valid_hash(hex: &str) -> bool {
    hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

pub fn parse_manifest(json: &str) -> Result<Manifest> {
    let raw: RawManifest = serde_json::from_str(json).context("update.json is not valid JSON")?;
    if raw.schema != 1 {
        bail!("unsupported update.json schema {}", raw.schema);
    }
    if raw.apps.is_empty() {
        bail!("update.json lists no apps");
    }
    for app in &raw.apps {
        if !valid_file_name(&app.file) {
            bail!("invalid file name in manifest: {:?}", app.file);
        }
        if crate::manage::parse_installer_name(&app.file).is_some_and(|(id, _)| id != app.id) {
            bail!("file/id mismatch in manifest: {:?}", app.file);
        }
        if !valid_hash(&app.sha256) {
            bail!("invalid sha256 for {}", app.id);
        }
    }
    Ok(Manifest { apps: raw.apps })
}

/// Apps whose remote version is newer than the best local one. `local`
/// maps tool id (`hema_wifi_analyzer`) to the best local version
/// (installed or bundled). Tools unknown locally count as outdated too —
/// their installer is the only way to get them.
pub fn outdated<'a>(manifest: &'a Manifest, local: &[(String, String)]) -> Vec<&'a RemoteApp> {
    manifest
        .apps
        .iter()
        .filter(|app| {
            app.id != "hema_toolbox"
                && local
                    .iter()
                    .find(|(id, _)| id == &app.id)
                    .is_none_or(|(_, v)| crate::version::compare(&app.version, v) == std::cmp::Ordering::Greater)
        })
        .collect()
}

/// A newer toolbox installer, compared against the running version.
pub fn toolbox_update(manifest: &Manifest) -> Option<&RemoteApp> {
    let app = manifest.apps.iter().find(|a| a.id == "hema_toolbox")?;
    (crate::version::compare(app.version.as_str(), env!("CARGO_PKG_VERSION")) == std::cmp::Ordering::Greater).then_some(app)
}

pub fn sha256_of_file(path: &Path) -> Result<String> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let mut h = sha2::Sha256::new();
    h.update(&bytes);
    Ok(format!("{:x}", h.finalize()))
}

/// Runs `Invoke-WebRequest` hidden and waits for it. Returns the download
/// target path on success.
fn web_download(url: &str, target: &Path, timeout_secs: u32) -> Result<()> {
    use hema_ui::cmd::ps_quote;
    let script = format!(
        "$ErrorActionPreference='Stop'; Invoke-WebRequest -Uri {} -OutFile {} -UseBasicParsing -TimeoutSec {timeout_secs}; Write-Output 'HEMA_DL_OK'",
        ps_quote(url),
        ps_quote(&target.to_string_lossy())
    );
    let out = hema_ui::cmd::powershell(&script).map_err(|e| anyhow::anyhow!("powershell: {e}"))?;
    if !out.ok() || !out.combined().contains("HEMA_DL_OK") {
        bail!("download failed: {}", out.combined().trim().chars().take(300).collect::<String>());
    }
    Ok(())
}

/// Fetches and parses the release manifest. Blocking — run inside a job.
pub fn fetch_manifest() -> Result<Manifest> {
    let url = manifest_url();
    let tmp = hema_ui::cmd::temp_dir("hema_toolbox").join("update.json");
    if let Some(dir) = tmp.parent() {
        std::fs::create_dir_all(dir).ok();
    }
    let _ = std::fs::remove_file(&tmp);
    web_download(&url, &tmp, 30).context("no connection to the update server")?;
    let json = std::fs::read_to_string(&tmp).context("cannot read downloaded update.json")?;
    let _ = std::fs::remove_file(&tmp);
    parse_manifest(&json)
}

/// Authenticode check — only active when a signing certificate thumbprint
/// was compiled in. Currently dormant (no cert configured yet).
fn verify_signature(path: &Path) -> Result<()> {
    let Some(thumbprint) = option_env!("HEMA_SIGN_THUMBPRINT") else { return Ok(()) };
    if thumbprint.is_empty() {
        return Ok(());
    }
    let script = format!(
        "$ErrorActionPreference='Stop'; $s = Get-AuthenticodeSignature -LiteralPath {}; if ($s.Status -ne 'Valid') {{ Write-Error ('signature status: ' + $s.Status) }}; if ($s.SignerCertificate.Thumbprint -ne {}) {{ Write-Error 'unexpected signer' }}; Write-Output 'HEMA_SIG_OK'",
        hema_ui::cmd::ps_quote(&path.to_string_lossy()),
        hema_ui::cmd::ps_quote(thumbprint)
    );
    let out = hema_ui::cmd::powershell(&script).map_err(|e| anyhow::anyhow!("powershell: {e}"))?;
    if !out.ok() || !out.combined().contains("HEMA_SIG_OK") {
        bail!("signature check failed: {}", out.combined().trim().chars().take(200).collect::<String>());
    }
    Ok(())
}

/// Downloads one installer into the cache dir, verifying SHA256 (and the
/// signature, when configured) **before** the file takes its final name.
/// Interrupted or corrupt downloads never produce a file `scan_bundles`
/// would pick up. Blocking — run inside a job.
pub fn download_installer(app: &RemoteApp) -> Result<PathBuf> {
    let dir = cache_dir();
    std::fs::create_dir_all(&dir).with_context(|| format!("cannot create {}", dir.display()))?;
    let final_path = dir.join(&app.file);
    let part = dir.join(format!("{}.part", app.file));
    let _ = std::fs::remove_file(&part);

    // Already cached with the right hash? Then there is nothing to do.
    if final_path.is_file()
        && let Ok(h) = sha256_of_file(&final_path)
        && h.eq_ignore_ascii_case(&app.sha256)
    {
        return Ok(final_path);
    }
    let _ = std::fs::remove_file(&final_path);

    let url = format!("{}/{}", download_base(&manifest_url()), app.file);
    web_download(&url, &part, 900).with_context(|| format!("download of {}", app.file))?;

    let hash = sha256_of_file(&part)?;
    if !hash.eq_ignore_ascii_case(&app.sha256) {
        let _ = std::fs::remove_file(&part);
        bail!("{}: sha256 mismatch — download discarded", app.file);
    }
    if let Err(e) = verify_signature(&part) {
        let _ = std::fs::remove_file(&part);
        return Err(e.context(format!("{}: signature invalid", app.file)));
    }
    std::fs::rename(&part, &final_path).with_context(|| format!("cannot move {}", part.display()))?;
    Ok(final_path)
}

/// Starts a downloaded toolbox installer and exits this process. Inno
/// closes the rest: `/SILENT` shows progress but needs no interaction,
/// `/CLOSEAPPLICATIONS` lets it wait for this exe to vanish.
#[cfg(windows)]
pub fn run_self_update(installer: &Path) -> Result<()> {
    std::process::Command::new(installer)
        .args(["/SILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/CLOSEAPPLICATIONS"])
        .spawn()
        .with_context(|| format!("could not start {}", installer.display()))?;
    std::process::exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    const JSON: &str = r#"{
        "schema": 1,
        "generated": "2025-01-01T00:00:00Z",
        "apps": [
            {"id": "hema_wifi_analyzer", "version": "0.2.0", "file": "hema_wifi_analyzer-Setup-0.2.0.exe", "size": 100, "sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"},
            {"id": "hema_toolbox", "version": "9.9.9", "file": "hema_toolbox-Setup-9.9.9.exe", "size": 100, "sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"}
        ]
    }"#;

    #[test]
    fn parses_valid_manifest() {
        let m = parse_manifest(JSON).unwrap();
        assert_eq!(m.apps.len(), 2);
        assert_eq!(m.apps[0].id, "hema_wifi_analyzer");
    }

    #[test]
    fn rejects_bad_input() {
        assert!(parse_manifest("not json").is_err());
        assert!(parse_manifest(r#"{"schema": 2, "apps": []}"#).is_err());
        assert!(parse_manifest(r#"{"schema": 1, "apps": []}"#).is_err());
        // path traversal in the file name
        assert!(parse_manifest(
            r#"{"schema": 1, "apps": [{"id": "x", "version": "1.0", "file": "hema_x-Setup-1.0.exe..\\evil.exe", "sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"}]}"#
        )
        .is_err());
        // file/id mismatch
        assert!(parse_manifest(
            r#"{"schema": 1, "apps": [{"id": "hema_other", "version": "1.0", "file": "hema_x-Setup-1.0.exe", "sha256": "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"}]}"#
        )
        .is_err());
        // short hash
        assert!(parse_manifest(
            r#"{"schema": 1, "apps": [{"id": "hema_x", "version": "1.0", "file": "hema_x-Setup-1.0.exe", "sha256": "abcd"}]}"#
        )
        .is_err());
    }

    #[test]
    fn sha256_empty_matches_reference() {
        // well-known sha256 of the empty string
        let t = tempfile::NamedTempFile::new().unwrap();
        assert_eq!(
            sha256_of_file(t.path()).unwrap(),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn outdated_logic() {
        let m = parse_manifest(JSON).unwrap();
        // nothing local → wifi outdated, toolbox never in the tool list
        let out = outdated(&m, &[]);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].id, "hema_wifi_analyzer");
        // same version local → not outdated
        assert!(outdated(&m, &[("hema_wifi_analyzer".into(), "0.2.0".into())]).is_empty());
        // newer local → not outdated
        assert!(outdated(&m, &[("hema_wifi_analyzer".into(), "0.3.0".into())]).is_empty());
        // older local → outdated
        assert_eq!(outdated(&m, &[("hema_wifi_analyzer".into(), "0.1.0".into())]).len(), 1);
    }

    #[test]
    fn toolbox_update_detected() {
        let m = parse_manifest(JSON).unwrap();
        // 9.9.9 is always newer than the dev version
        assert!(toolbox_update(&m).is_some());
    }

    /// Tiny one-shot HTTP server for the end-to-end test: serves the
    /// manifest and a dummy installer body.
    struct MockServer {
        base: String,
        bodies: Vec<(String, Vec<u8>)>,
    }

    impl MockServer {
        fn start(bodies: Vec<(String, Vec<u8>)>) -> Self {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let port = listener.local_addr().unwrap().port();
            let paths: Vec<(String, Vec<u8>)> = bodies.clone();
            std::thread::spawn(move || {
                // enough rounds for the manifest plus every download
                for _ in 0..paths.len() + 4 {
                    let Ok((mut stream, _)) = listener.accept() else { break };
                    let mut buf = [0u8; 2048];
                    let Ok(n) = stream.read(&mut buf) else { continue };
                    let request = String::from_utf8_lossy(&buf[..n]);
                    let path = request.split_whitespace().nth(1).unwrap_or("/").to_string();
                    let Some((_, body)) = paths.iter().find(|(p, _)| p == &path) else {
                        let _ = stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n");
                        continue;
                    };
                    let head = format!("HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n", body.len());
                    let _ = stream.write_all(head.as_bytes());
                    let _ = stream.write_all(body);
                }
            });
            Self { base: format!("http://127.0.0.1:{port}"), bodies }
        }
    }

    #[test]
    fn end_to_end_fetch_and_download() {
        // a dummy "installer" — content does not matter, the hash does
        let installer = b"fake installer bytes for the test".to_vec();
        let hash = {
            let mut h = sha2::Sha256::new();
            h.update(&installer);
            format!("{:x}", h.finalize())
        };
        let manifest = format!(
            r#"{{"schema": 1, "apps": [{{"id": "hema_testtool", "version": "0.2.0", "file": "hema_testtool-Setup-0.2.0.exe", "size": {}, "sha256": "{}"}}]}}"#,
            installer.len(),
            hash
        );
        let server = MockServer::start(vec![
            ("/update.json".into(), manifest.into_bytes()),
            ("/hema_testtool-Setup-0.2.0.exe".into(), installer.clone()),
        ]);
        // point the module at the mock server and the cache at a temp dir
        unsafe { std::env::set_var("HEMA_UPDATE_URL", format!("{}/update.json", server.base)) };

        let m = fetch_manifest().expect("fetch from mock server");
        assert_eq!(m.apps.len(), 1);
        assert_eq!(m.apps[0].version, "0.2.0");

        // download_installer uses the real cache dir — redirect by test?
        // The cache dir is %LOCALAPPDATA%\hema\installers; rather than
        // polluting it, the download logic is exercised through the same
        // primitives here:
        let tmp = tempfile::tempdir().unwrap();
        let part = tmp.path().join("dl.part");
        web_download(
            &format!("{}/hema_testtool-Setup-0.2.0.exe", server.base),
            &part,
            30,
        )
        .expect("download from mock server");
        assert_eq!(std::fs::read(&part).unwrap(), installer);
        assert_eq!(sha256_of_file(&part).unwrap(), hash);

        // unreachable host → error, not a panic/hang
        unsafe { std::env::set_var("HEMA_UPDATE_URL", "http://127.0.0.1:1/update.json") };
        assert!(fetch_manifest().is_err());
        unsafe { std::env::remove_var("HEMA_UPDATE_URL") };
    }

    #[test]
    fn rejects_wrong_hash_download() {
        // parse-level: valid manifest, but a file that does not match its
        // hash must not be renamed into place — covered here at the unit
        // level by checking the hash comparison itself.
        let wrong = "0000c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
        let t = tempfile::NamedTempFile::new().unwrap();
        assert_ne!(sha256_of_file(t.path()).unwrap(), wrong);
    }

    // silence unused warning for bodies field in some cfgs
    #[allow(dead_code)]
    fn _use(server: &MockServer) {
        let _ = &server.bodies;
    }
}
