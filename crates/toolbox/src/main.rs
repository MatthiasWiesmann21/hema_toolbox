#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use hema_toolbox::{app, i18n, settings};
use hema_ui::renderer;

/// Env var that pins a child process to one renderer.
const RENDERER_ENV: &str = "HEMA_TOOLBOX_RENDERER";

fn main() {
    std::panic::set_hook(Box::new(|info| settings::log(&format!("panic: {info}"))));
    settings::log(&format!("start (v{})", env!("CARGO_PKG_VERSION")));

    let renderer = match renderer::role(RENDERER_ENV) {
        // Pinned child: runs exactly one renderer. A hard crash in GPU/driver
        // code kills only this child; the parent then tries the next one.
        renderer::Role::Child(r) => r,
        renderer::Role::Parent => {
            let order = renderer::fallback_order(settings::load().renderer.as_deref());
            let ran = renderer::run_parent(
                RENDERER_ENV,
                order,
                settings::log,
                |name| {
                    let mut s = settings::load();
                    if s.renderer.as_deref() != Some(name) {
                        s.renderer = Some(name.to_string());
                        settings::save(&s);
                    }
                },
                |details| {
                    let t = i18n::tr(settings::load().language);
                    let log = settings::log_path().map(|p| p.display().to_string()).unwrap_or_default();
                    rfd::MessageDialog::new()
                        .set_title("hema Toolbox")
                        .set_description(format!("{}\n\n{details}\n\n{log}", t.start_failed))
                        .set_level(rfd::MessageLevel::Error)
                        .show();
                },
            );
            match ran {
                // Could not re-spawn: run in-process as a last resort.
                None => eframe::Renderer::Glow,
                Some(()) => unreachable!("run_parent exits the process"),
            }
        }
    };
    std::process::exit(run_child(renderer));
}

fn run_child(renderer: eframe::Renderer) -> i32 {
    settings::log(&format!("child renderer {renderer}"));
    let options = eframe::NativeOptions {
        renderer,
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("hema Toolbox")
            .with_inner_size([980.0, 660.0])
            .with_min_inner_size([600.0, 480.0]),
        ..Default::default()
    };
    let result = eframe::run_native(
        "hema Toolbox",
        options,
        Box::new(|cc| Ok(Box::new(app::ToolboxApp::new(settings::load(), &cc.egui_ctx)))),
    );
    match result {
        Ok(()) => 0,
        Err(e) => {
            settings::log(&format!("renderer {renderer} failed: {e}"));
            1
        }
    }
}
