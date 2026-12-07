//! Run history: every run is recorded locally — when, what (incl. content
//! hash of the exact script version), parameters, result and full output.
//! Serves as proof of work for tickets ("what was done on this device?").
//!
//! `history\runs.jsonl` holds one record per line (append-only, cheap);
//! `history\<id>.log` holds the output. The newest `KEEP` runs are kept.

use crate::scripts::ScriptArg;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::io::Write;
use std::path::Path;

pub const KEEP: usize = 200;
const INDEX: &str = "runs.jsonl";

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RunRecord {
    /// Unix milliseconds of the start; also the log file name.
    pub id: String,
    /// "task:<id>" or the library key ("own/<file>", "override/<file>").
    pub item: String,
    pub title: String,
    pub elevated: bool,
    /// The run used unsaved editor content.
    pub edited: bool,
    pub content_hash: Option<String>,
    pub args: Vec<ScriptArg>,
    /// `None` = cancelled or failed to start.
    pub exit_code: Option<i32>,
    pub elapsed_ms: u64,
}

impl RunRecord {
    pub fn started_unix(&self) -> u64 {
        self.id.parse::<u64>().unwrap_or_default() / 1000
    }
}

pub fn record(dir: &Path, rec: &RunRecord, output: &str) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    std::fs::write(dir.join(format!("{}.log", rec.id)), output)?;
    let mut f = std::fs::OpenOptions::new().create(true).append(true).open(dir.join(INDEX))?;
    writeln!(f, "{}", serde_json::to_string(rec)?)?;
    drop(f);
    prune(dir)
}

/// All records, newest first. Broken lines (crash mid-write) are skipped.
pub fn list(dir: &Path) -> Vec<RunRecord> {
    let mut out: Vec<RunRecord> = std::fs::read_to_string(dir.join(INDEX))
        .unwrap_or_default()
        .lines()
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect();
    out.reverse();
    out
}

pub fn output(dir: &Path, id: &str) -> String {
    if !id.chars().all(|c| c.is_ascii_digit()) {
        return String::new();
    }
    std::fs::read_to_string(dir.join(format!("{id}.log"))).unwrap_or_default()
}

fn prune(dir: &Path) -> Result<()> {
    let all = list(dir);
    if all.len() <= KEEP {
        return Ok(());
    }
    let (keep, drop) = all.split_at(KEEP);
    for r in drop {
        let _ = std::fs::remove_file(dir.join(format!("{}.log", r.id)));
    }
    let lines: String = keep
        .iter()
        .rev()
        .filter_map(|r| serde_json::to_string(r).ok())
        .map(|l| l + "\n")
        .collect();
    std::fs::write(dir.join(INDEX), lines)?;
    Ok(())
}

/// "30.11.2026 14:05" in local time.
pub fn format_local(unix_secs: u64) -> String {
    hema_ui::time::format_local(unix_secs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: u64) -> RunRecord {
        RunRecord { id: id.to_string(), item: "own/a.ps1".into(), title: "A".into(), exit_code: Some(0), ..Default::default() }
    }

    #[test]
    fn records_newest_first_with_output() {
        let t = tempfile::tempdir().unwrap();
        record(t.path(), &rec(1000), "eins").unwrap();
        record(t.path(), &rec(2000), "zwei").unwrap();
        let all = list(t.path());
        assert_eq!(all.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), ["2000", "1000"]);
        assert_eq!(output(t.path(), "1000"), "eins");
        assert_eq!(output(t.path(), "..\\x"), "");
    }

    #[test]
    fn prunes_to_keep_limit() {
        let t = tempfile::tempdir().unwrap();
        for i in 0..(KEEP as u64 + 3) {
            record(t.path(), &rec(i + 1), "x").unwrap();
        }
        let all = list(t.path());
        assert_eq!(all.len(), KEEP);
        assert_eq!(all.last().unwrap().id, "4");
        assert!(!t.path().join("1.log").exists());
    }

    #[test]
    fn formats_local_time() {
        let s = format_local(1_796_000_000);
        assert!(s.contains(".2026 "), "{s}");
    }
}
