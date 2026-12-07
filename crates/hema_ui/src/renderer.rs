//! GPU renderer fallback shared by all hema apps.
//!
//! A hard crash in GPU/driver code is no panic — the process just dies. So
//! the parent process never touches GPU code: it re-spawns itself pinned to
//! one renderer per child, and on failure tries the next one. The working
//! renderer is persisted and tried first next launch.
//!
//! glow (OpenGL) is preferred: measured on an AMD 780M, wgpu kept one core
//! busy while idle and used about twice the memory; glow idles at 0%.

/// What this process is.
pub enum Role {
    /// Pinned child: run the GUI in-process with this renderer.
    Child(eframe::Renderer),
    /// Parent: must spawn pinned children.
    Parent,
}

pub fn role(env_var: &str) -> Role {
    match std::env::var_os(env_var) {
        Some(name) if name == "wgpu" => Role::Child(eframe::Renderer::Wgpu),
        Some(_) => Role::Child(eframe::Renderer::Glow),
        None => Role::Parent,
    }
}

/// glow first (see module docs), last working renderer before that.
pub fn fallback_order(saved: Option<&str>) -> [&'static str; 2] {
    match saved {
        Some("wgpu") => ["wgpu", "glow"],
        _ => ["glow", "wgpu"],
    }
}

/// Runs the parent side: spawns one child per renderer and exits the
/// process with the child's status. Only returns when the exe cannot be
/// re-spawned — then the caller should run the GUI in-process.
///
/// * `log` — diagnostic log lines
/// * `remember` — persist the working renderer
/// * `error_dialog` — show a user-facing message (gets the failure details)
pub fn run_parent(
    env_var: &str,
    order: [&str; 2],
    log: impl Fn(&str),
    remember: impl Fn(&str),
    error_dialog: impl FnOnce(&str),
) -> Option<()> {
    let exe = std::env::current_exe().ok()?;
    let mut failures = Vec::new();
    for name in order {
        log(&format!("launching renderer {name}"));
        // Arguments (e.g. a login handoff) go to the child, which runs the GUI.
        match std::process::Command::new(&exe).args(std::env::args_os().skip(1)).env(env_var, name).status() {
            Ok(s) if s.success() => {
                remember(name);
                std::process::exit(0);
            }
            Ok(s) => failures.push(format!("{name}: {s}")),
            Err(e) => failures.push(format!("{name}: failed to launch ({e})")),
        }
        log(&format!("renderer {name} failed: {}", failures.last().unwrap()));
    }
    log(&format!("all renderers failed: {}", failures.join(" | ")));
    error_dialog(&failures.join("\n"));
    std::process::exit(1);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn glow_first_unless_wgpu_worked() {
        assert_eq!(fallback_order(None), ["glow", "wgpu"]);
        assert_eq!(fallback_order(Some("glow")), ["glow", "wgpu"]);
        assert_eq!(fallback_order(Some("wgpu")), ["wgpu", "glow"]);
    }
}
