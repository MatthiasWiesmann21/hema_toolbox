#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use hema_ui::shell::{self, AppInfo};

static INFO: AppInfo = AppInfo {
    title: "hema WLAN Analyzer",
    data_dir: "hema_wifiAnalyzer",
    renderer_env: "HEMA_WIFI_RENDERER",
    icon: egui_phosphor::regular::WIFI_HIGH,
    version: env!("CARGO_PKG_VERSION"),
    size: [1100.0, 760.0],
    min_size: [820.0, 560.0],
};

fn main() {
    shell::run(&INFO, |shell| Box::new(hema_wifi_analyzer::app::WifiApp::new(shell)));
}
