//! Local hema admin authentication for the supporter area.
//!
//! Only an Argon2 hash is stored, never the password. The hash is embedded
//! at build time via the `HEMA_ADMIN_HASH` env var (generate it with
//! `build.cmd run --example hash_password`). Release builds without a hash
//! keep the supporter area locked. Debug builds fall back to the
//! development password `hema-dev`.
//!
//! Failed attempts are throttled with an increasing lockout. The throttle
//! state lives in `%APPDATA%\hema\auth_gate.json`, shared by all hema apps:
//! restarting an app or switching to another tool does not reset it.
//! Deleting the file does — the gate slows down guessing, it is no vault.

use argon2::Argon2;
use password_hash::rand_core::OsRng;
use password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

#[cfg(debug_assertions)]
pub const DEV_PASSWORD: &str = "hema-dev";

/// Failed attempts allowed before the first lockout.
const FREE_ATTEMPTS: u32 = 3;
const BASE_LOCK: Duration = Duration::from_secs(30);
const MAX_LOCK: Duration = Duration::from_secs(600);

pub fn hash_password(password: &str) -> anyhow::Result<String> {
    let salt = SaltString::generate(&mut OsRng);
    Argon2::default()
        .hash_password(password.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| anyhow::anyhow!("hashing failed: {e}"))
}

pub fn verify(hash: &str, password: &str) -> bool {
    PasswordHash::new(hash)
        .is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}

/// The configured admin hash, if any.
pub fn configured_hash() -> Option<String> {
    if let Some(h) = option_env!("HEMA_ADMIN_HASH").filter(|h| !h.trim().is_empty()) {
        return Some(h.trim().to_string());
    }
    #[cfg(debug_assertions)]
    {
        static DEV: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
        DEV.get_or_init(|| hash_password(DEV_PASSWORD).ok()).clone()
    }
    #[cfg(not(debug_assertions))]
    None
}

#[derive(Debug, PartialEq, Eq)]
pub enum Login {
    Ok,
    Wrong,
    /// Locked out; remaining seconds.
    Locked(u64),
    NotConfigured,
}

/// Persisted throttle state (unix seconds).
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct GateState {
    failures: u32,
    locked_at: u64,
    lock_secs: u64,
}

impl GateState {
    /// Remaining lock seconds. A clock set back before `locked_at` keeps
    /// the full lock instead of unlocking.
    fn remaining(&self, now: u64) -> u64 {
        if self.lock_secs == 0 {
            0
        } else if now < self.locked_at {
            self.lock_secs
        } else {
            (self.locked_at + self.lock_secs).saturating_sub(now)
        }
    }
}

#[derive(Debug)]
pub struct Gate {
    /// None: in-memory only (no %APPDATA%).
    path: Option<PathBuf>,
    mem: GateState,
}

impl Default for Gate {
    fn default() -> Self {
        Self::shared()
    }
}

fn unix(t: SystemTime) -> u64 {
    t.duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Gate {
    /// The gate shared by all hema apps.
    pub fn shared() -> Self {
        Self::at(crate::storage::data_dir("hema").map(|d| d.join("auth_gate.json")))
    }

    pub fn at(path: Option<PathBuf>) -> Self {
        Self { path, mem: GateState::default() }
    }

    fn load(&self) -> GateState {
        match &self.path {
            Some(p) => crate::storage::read_json(p),
            None => self.mem.clone(),
        }
    }

    fn store(&mut self, state: GateState) {
        match &self.path {
            Some(p) => {
                // Unwritable file: keep at least the in-process throttle.
                if crate::storage::write_json(p, &state).is_err() {
                    self.path = None;
                    self.mem = state;
                }
            }
            None => self.mem = state,
        }
    }

    pub fn try_login(&mut self, hash: Option<&str>, password: &str, now: SystemTime) -> Login {
        let Some(hash) = hash else {
            return Login::NotConfigured;
        };
        let now = unix(now);
        let mut state = self.load();
        let left = state.remaining(now);
        if left > 0 {
            return Login::Locked(left);
        }
        if verify(hash, password) {
            if state != GateState::default() {
                self.store(GateState::default());
            }
            return Login::Ok;
        }
        state.failures += 1;
        if state.failures >= FREE_ATTEMPTS {
            let factor = 1u32 << (state.failures - FREE_ATTEMPTS).min(5);
            let lock = (BASE_LOCK * factor).min(MAX_LOCK).as_secs();
            state.locked_at = now;
            state.lock_secs = lock;
            self.store(state);
            return Login::Locked(lock);
        }
        state.lock_secs = 0;
        self.store(state);
        Login::Wrong
    }
}

/// Inactivity timeout of a signed-in session. Event driven: it schedules
/// exactly one repaint at the deadline, never a polling loop.
#[derive(Debug)]
pub struct Idle {
    last_input: Instant,
}

impl Default for Idle {
    fn default() -> Self {
        Self { last_input: Instant::now() }
    }
}

/// Choices offered in the settings; 0 = never.
pub const IDLE_CHOICES: [u32; 4] = [5, 15, 30, 0];
pub const IDLE_DEFAULT_MINUTES: u32 = 15;

impl Idle {
    pub fn touch(&mut self) {
        self.last_input = Instant::now();
    }

    /// Pure check: has the session been idle for `minutes` (0 = never)?
    /// `busy` (a job is running) postpones the timeout.
    pub fn expired_at(&self, now: Instant, minutes: u32, busy: bool) -> bool {
        minutes > 0 && !busy && now.duration_since(self.last_input) >= Duration::from_secs(u64::from(minutes) * 60)
    }

    /// Call once per frame while signed in. Returns true when the session
    /// timed out and the caller should sign out.
    pub fn check(&mut self, ctx: &eframe::egui::Context, minutes: u32, busy: bool) -> bool {
        let input = ctx.input(|i| !i.events.is_empty() || i.pointer.is_moving() || i.pointer.any_down());
        if input || busy {
            self.touch();
        }
        if minutes == 0 {
            return false;
        }
        let now = Instant::now();
        if self.expired_at(now, minutes, busy) {
            return true;
        }
        let limit = Duration::from_secs(u64::from(minutes) * 60);
        ctx.request_repaint_after(limit.saturating_sub(now.duration_since(self.last_input)));
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate() -> (tempfile::TempDir, Gate) {
        let dir = tempfile::tempdir().unwrap();
        let g = Gate::at(Some(dir.path().join("hema").join("auth_gate.json")));
        (dir, g)
    }

    #[test]
    fn hash_and_verify() {
        let h = hash_password("geheim").unwrap();
        assert!(!h.contains("geheim"));
        assert!(verify(&h, "geheim"));
        assert!(!verify(&h, "Geheim"));
        assert!(!verify("not a hash", "geheim"));
    }

    #[test]
    fn lockout_after_failures() {
        let h = hash_password("pw").unwrap();
        let (_d, mut g) = gate();
        let t0 = SystemTime::now();
        assert_eq!(g.try_login(Some(&h), "x", t0), Login::Wrong);
        assert_eq!(g.try_login(Some(&h), "x", t0), Login::Wrong);
        assert_eq!(g.try_login(Some(&h), "x", t0), Login::Locked(30));
        // Even the right password is refused while locked.
        assert!(matches!(g.try_login(Some(&h), "pw", t0), Login::Locked(_)));
        let later = t0 + Duration::from_secs(31);
        assert_eq!(g.try_login(Some(&h), "x", later), Login::Locked(60));
        let much_later = later + Duration::from_secs(61);
        assert_eq!(g.try_login(Some(&h), "pw", much_later), Login::Ok);
        assert_eq!(g.try_login(Some(&h), "x", much_later), Login::Wrong);
    }

    #[test]
    fn lock_survives_restart_and_is_shared() {
        let h = hash_password("pw").unwrap();
        let (dir, mut g) = gate();
        let t0 = SystemTime::now();
        for _ in 0..3 {
            g.try_login(Some(&h), "x", t0);
        }
        drop(g);
        // A fresh gate (app restart / another tool) on the same file.
        let mut other = Gate::at(Some(dir.path().join("hema").join("auth_gate.json")));
        let t1 = t0 + Duration::from_secs(10);
        assert_eq!(other.try_login(Some(&h), "pw", t1), Login::Locked(20));
    }

    #[test]
    fn clock_set_back_keeps_lock() {
        let h = hash_password("pw").unwrap();
        let (_d, mut g) = gate();
        let t0 = SystemTime::now();
        for _ in 0..3 {
            g.try_login(Some(&h), "x", t0);
        }
        let back = t0 - Duration::from_secs(3600);
        assert_eq!(g.try_login(Some(&h), "pw", back), Login::Locked(30));
    }

    #[test]
    fn broken_file_falls_back_to_fresh_state() {
        let h = hash_password("pw").unwrap();
        let (dir, mut g) = gate();
        let p = dir.path().join("hema").join("auth_gate.json");
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, "garbage").unwrap();
        assert_eq!(g.try_login(Some(&h), "pw", SystemTime::now()), Login::Ok);
    }

    #[test]
    fn missing_hash_is_not_configured() {
        let mut g = Gate::at(None);
        assert_eq!(g.try_login(None, "x", SystemTime::now()), Login::NotConfigured);
    }

    #[test]
    fn idle_timeout() {
        let idle = Idle::default();
        let start = idle.last_input;
        assert!(!idle.expired_at(start + Duration::from_secs(14 * 60), 15, false));
        assert!(idle.expired_at(start + Duration::from_secs(15 * 60), 15, false));
        // A running job postpones the timeout; 0 disables it.
        assert!(!idle.expired_at(start + Duration::from_secs(3600), 15, true));
        assert!(!idle.expired_at(start + Duration::from_secs(36000), 0, false));
    }
}
