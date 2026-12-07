#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    hema_ui::shell::run(&hema_windows_update::INFO, |shell| Box::new(hema_windows_update::app::WuApp::new(shell)));
}
