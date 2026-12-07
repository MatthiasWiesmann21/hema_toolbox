pub mod actions;
pub mod app;
pub mod i18n;
pub mod netinfo;
pub mod trace;

use hema_ui::shell::AppInfo;

pub static INFO: AppInfo = AppInfo {
    title: "hema Netzwerk & System",
    data_dir: "hema_networkSystem",
    renderer_env: "HEMA_NETSYS_RENDERER",
    icon: egui_phosphor::regular::NETWORK,
    version: env!("CARGO_PKG_VERSION"),
    size: [1100.0, 780.0],
    min_size: [820.0, 560.0],
};
