//! Settings storage and log rotation shared by all hema apps.
//!
//! Every app stores its files in `%APPDATA%\<app_name>\`. JSON is written
//! atomically (temp file + rename), logs rotate at 512 KB.

use anyhow::Context;
use serde::{de::DeserializeOwned, Serialize};
use std::io::Write;
use std::path::{Path, PathBuf};

/// `%APPDATA%\<app_name>` (platform config dir elsewhere).
pub fn data_dir(app_name: &str) -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join(app_name))
}

/// Reads JSON settings; missing or broken files yield `T::default()`.
pub fn read_json<T: DeserializeOwned + Default>(path: &Path) -> T {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

/// Writes JSON via a temp file so a crash never leaves a truncated file.
pub fn write_json<T: Serialize>(path: &Path, value: &T) -> anyhow::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_string_pretty(value)?)?;
    std::fs::rename(&tmp, path).with_context(|| format!("could not write {}", path.display()))
}

const LOG_LIMIT: u64 = 512 * 1024;

/// Appends one timestamped line; rotates to `<name>.old` beyond 512 KB.
pub fn log_line(path: &Path, msg: &str) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if std::fs::metadata(path).is_ok_and(|m| m.len() > LOG_LIMIT) {
        let _ = std::fs::rename(path, path.with_extension("log.old"));
    }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(path) {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let _ = writeln!(f, "[{secs}] {msg}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;

    #[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
    struct Cfg {
        #[serde(default)]
        n: u32,
    }

    #[test]
    fn roundtrip_and_broken_file() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("sub").join("cfg.json");
        write_json(&p, &Cfg { n: 7 }).unwrap();
        assert_eq!(read_json::<Cfg>(&p).n, 7);
        std::fs::write(&p, "broken").unwrap();
        assert_eq!(read_json::<Cfg>(&p), Cfg::default());
    }

    #[test]
    fn log_rotates() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("app.log");
        std::fs::write(&p, vec![b'x'; (LOG_LIMIT + 1) as usize]).unwrap();
        log_line(&p, "new");
        assert!(dir.path().join("app.log.old").exists());
        assert!(std::fs::read_to_string(&p).unwrap().contains("new"));
    }
}
