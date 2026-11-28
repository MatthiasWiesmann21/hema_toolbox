//! Local hema admin authentication for the supporter area.
//!
//! Only an Argon2 hash is stored, never the password. The hash is embedded
//! at build time via the `HEMA_ADMIN_HASH` env var (generate it with
//! `build.cmd run --example hash_password`). Release builds without a hash
//! keep the supporter area locked. Debug builds fall back to the
//! development password `hema-dev`.
//!
//! Failed attempts are throttled with an increasing lockout.

use argon2::Argon2;
use password_hash::rand_core::OsRng;
use password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use std::time::{Duration, Instant};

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

#[derive(Debug, Default)]
pub struct Gate {
    failures: u32,
    locked_until: Option<Instant>,
}

impl Gate {
    pub fn try_login(&mut self, hash: Option<&str>, password: &str, now: Instant) -> Login {
        let Some(hash) = hash else {
            return Login::NotConfigured;
        };
        if let Some(until) = self.locked_until.filter(|u| *u > now) {
            return Login::Locked((until - now).as_secs().max(1));
        }
        if verify(hash, password) {
            *self = Self::default();
            return Login::Ok;
        }
        self.failures += 1;
        if self.failures >= FREE_ATTEMPTS {
            let factor = 1u32 << (self.failures - FREE_ATTEMPTS).min(5);
            let lock = (BASE_LOCK * factor).min(MAX_LOCK);
            self.locked_until = Some(now + lock);
            return Login::Locked(lock.as_secs());
        }
        Login::Wrong
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let mut g = Gate::default();
        let t0 = Instant::now();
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
    fn missing_hash_is_not_configured() {
        let mut g = Gate::default();
        assert_eq!(g.try_login(None, "x", Instant::now()), Login::NotConfigured);
    }
}
