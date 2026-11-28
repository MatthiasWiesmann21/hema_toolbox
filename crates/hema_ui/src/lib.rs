//! Shared building blocks for hema apps: language, theme, settings storage,
//! admin authentication, renderer fallback and process launching.
//!
//! Every hema app uses these so all apps look and behave the same.

pub mod auth;
pub mod lang;
pub mod process;
pub mod renderer;
pub mod storage;
pub mod theme;

pub use lang::{fmt, Lang};
pub use theme::ThemeMode;
