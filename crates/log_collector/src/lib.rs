pub mod app;
pub mod collect;
pub mod i18n;
pub mod redact;

use hema_ui::shell::AppInfo;

pub static INFO: AppInfo = AppInfo {
    title: "hema Log-Sammler",
    data_dir: "hema_logCollector",
    renderer_env: "HEMA_LOGS_RENDERER",
    icon: egui_phosphor::regular::FILE_TEXT,
    version: env!("CARGO_PKG_VERSION"),
    size: [1000.0, 780.0],
    min_size: [760.0, 560.0],
};

pub fn log(msg: &str) {
    hema_ui::shell::log(&INFO, msg);
}
