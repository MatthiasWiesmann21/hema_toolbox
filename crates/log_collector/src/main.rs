#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    hema_ui::shell::run(&hema_log_collector::INFO, |shell| Box::new(hema_log_collector::app::LogApp::new(shell)));
}
