//! One-time login handoff from the toolbox to a supporter tool.
//!
//! A signed-in toolbox writes a ticket `%LOCALAPPDATA%\hema\handoff\<id>.json`
//! (`{tool, expires}`, valid 30 s) and starts the tool with
//! `--hema-handoff <id>`. The tool accepts the id only as 32 lowercase hex
//! chars, deletes the ticket before trusting it (so it works exactly once)
//! and checks tool name and expiry.
//!
//! Limit: someone acting as the same Windows user could forge a ticket file.
//! That is the same trust level as the local password gate itself — it keeps
//! customers out of the supporter tools, it does not defend against a
//! skilled attacker on the account.

use anyhow::{Context, Result};
use password_hash::rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

pub const ARG: &str = "--hema-handoff";
const TTL_SECS: u64 = 30;

#[derive(Debug, Serialize, Deserialize)]
struct Ticket {
    tool: String,
    expires: u64,
}

pub fn dir() -> Option<PathBuf> {
    dirs::data_local_dir().map(|d| d.join("hema").join("handoff"))
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Tool name as used in tickets: the exe file stem, lowercase.
pub fn tool_name(exe: &Path) -> Option<String> {
    exe.file_stem().map(|s| s.to_string_lossy().to_ascii_lowercase())
}

/// Issues a ticket for the tool exe; returns the id to pass as argument.
pub fn issue(exe: &Path) -> Result<String> {
    let tool = tool_name(exe).context("tool exe has no name")?;
    issue_in(&dir().context("no %LOCALAPPDATA%")?, &tool, now())
}

pub fn issue_in(dir: &Path, tool: &str, now: u64) -> Result<String> {
    std::fs::create_dir_all(dir)?;
    cleanup(dir, now);
    let mut bytes = [0u8; 16];
    OsRng.fill_bytes(&mut bytes);
    let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let ticket = Ticket { tool: tool.to_ascii_lowercase(), expires: now + TTL_SECS };
    crate::storage::write_json(&dir.join(format!("{id}.json")), &ticket)?;
    Ok(id)
}

fn valid_id(id: &str) -> bool {
    id.len() == 32 && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Redeems a ticket exactly once. Any failure means "show the login".
pub fn redeem_in(dir: &Path, id: &str, tool: &str, now: u64) -> bool {
    if !valid_id(id) {
        return false;
    }
    let path = dir.join(format!("{id}.json"));
    let Ok(text) = std::fs::read_to_string(&path) else { return false };
    // Delete first: a ticket that cannot be removed must not be usable.
    if std::fs::remove_file(&path).is_err() {
        return false;
    }
    let Ok(ticket) = serde_json::from_str::<Ticket>(&text) else { return false };
    ticket.tool.eq_ignore_ascii_case(tool) && now <= ticket.expires && ticket.expires <= now + TTL_SECS
}

/// Checks this process' command line for a handoff ticket.
pub fn redeem_from_args() -> bool {
    let args: Vec<String> = std::env::args().collect();
    let Some(id) = args.windows(2).find(|w| w[0] == ARG).map(|w| w[1].clone()) else { return false };
    let (Some(dir), Some(tool)) = (dir(), std::env::current_exe().ok().as_deref().and_then(tool_name)) else {
        return false;
    };
    redeem_in(&dir, &id, &tool, now())
}

/// Removes expired or unreadable tickets.
fn cleanup(dir: &Path, now: u64) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        let stale = std::fs::read_to_string(&p)
            .ok()
            .and_then(|t| serde_json::from_str::<Ticket>(&t).ok())
            .is_none_or(|t| t.expires < now);
        if stale {
            let _ = std::fs::remove_file(&p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ticket_works_exactly_once() {
        let d = tempfile::tempdir().unwrap();
        let id = issue_in(d.path(), "hema_wifi_analyzer", 1000).unwrap();
        assert!(valid_id(&id));
        assert!(redeem_in(d.path(), &id, "HEMA_WIFI_ANALYZER", 1010));
        assert!(!redeem_in(d.path(), &id, "hema_wifi_analyzer", 1010));
    }

    #[test]
    fn expired_or_wrong_tool_is_refused_and_consumed() {
        let d = tempfile::tempdir().unwrap();
        let id = issue_in(d.path(), "hema_wifi_analyzer", 1000).unwrap();
        assert!(!redeem_in(d.path(), &id, "hema_wifi_analyzer", 1031));
        let id = issue_in(d.path(), "hema_wifi_analyzer", 1000).unwrap();
        assert!(!redeem_in(d.path(), &id, "hema_m365_toolkit", 1001));
        // The failed attempt consumed it too.
        assert!(!redeem_in(d.path(), &id, "hema_wifi_analyzer", 1001));
    }

    #[test]
    fn far_future_ticket_is_refused() {
        let d = tempfile::tempdir().unwrap();
        let id = issue_in(d.path(), "t", 10_000).unwrap();
        assert!(!redeem_in(d.path(), &id, "t", 100));
    }

    #[test]
    fn ids_cannot_escape_the_folder() {
        let d = tempfile::tempdir().unwrap();
        for bad in ["..\\..\\x", "../settings", "ABCDEF0123456789ABCDEF0123456789", "short", ""] {
            assert!(!redeem_in(d.path(), bad, "t", 0), "{bad}");
        }
    }

    #[test]
    fn cleanup_removes_stale_tickets() {
        let d = tempfile::tempdir().unwrap();
        let old = issue_in(d.path(), "t", 100).unwrap();
        std::fs::write(d.path().join("junk.json"), "x").unwrap();
        let _new = issue_in(d.path(), "t", 1000).unwrap();
        assert!(!d.path().join(format!("{old}.json")).exists());
        assert!(!d.path().join("junk.json").exists());
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 1);
    }
}
