// Hide the console window in release builds on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod art;
mod audio;
mod commands;
mod device;
mod eq;
mod media;

use std::sync::Arc;
use tauri::Manager;

/// Everything the commands need, shared across threads.
pub struct AppState {
    pub device: device::DeviceHandle,
    pub eq: Arc<eq::EqStore>,
    pub media: media::MediaHandle,
    pub viz: Arc<audio::VizOptions>,
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let handle = app.handle().clone();
            let config_dir = app.path().app_config_dir().ok();

            let eq = Arc::new(eq::EqStore::load(config_dir));
            let device = device::spawn(handle.clone());
            let viz = Arc::new(audio::VizOptions::default());

            // Push the saved EQ so it is replayed to the device on connect.
            device.send_eq(&eq.get());

            let media = media::spawn(handle.clone(), device.clone());
            audio::spawn(handle.clone(), device.clone(), eq.clone(), viz.clone());

            app.manage(AppState { device, eq, media, viz });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::media_command,
            commands::get_now_playing,
            commands::get_eq,
            commands::set_eq,
            commands::set_eq_enabled,
            commands::eq_curve,
            commands::list_ports,
            commands::connect,
            commands::disconnect,
            commands::get_device_status,
            commands::get_device_log,
            commands::set_display_mode,
            commands::set_viz_options,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Geist companion");
}
