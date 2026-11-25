pub mod autostart;
pub mod commands;
pub mod core;
pub mod profile;
pub mod service;
pub mod targets;
pub mod tray;

use std::sync::Arc;

use tauri::{Manager, WindowEvent};

use crate::core::paths::Paths;
use crate::core::redact::RedactingLogger;
use crate::core::secrets::{KeyringStore, MemoryStore};
use crate::service::{Service, default_targets};

/// Install the redacting file logger; returns it so the service can update
/// the secrets it masks.
fn init_logging(paths: &Paths) -> Option<&'static RedactingLogger> {
    let _ = std::fs::create_dir_all(paths.app_dir());
    let file = std::fs::OpenOptions::new().create(true).append(true).open(paths.log_file()).ok()?;
    let logger: &'static RedactingLogger =
        Box::leak(Box::new(RedactingLogger::new(Box::new(file), log::LevelFilter::Info)));
    log::set_logger(logger).ok()?;
    log::set_max_level(log::LevelFilter::Info);
    Some(logger)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Sandbox for testing: CLAUDE_SWITCHER_ROOT redirects every path to a
    // fake profile, keeps secrets in memory and never touches real processes.
    let sandbox_root = std::env::var_os("CLAUDE_SWITCHER_ROOT").map(std::path::PathBuf::from);
    let paths = match &sandbox_root {
        Some(root) => Paths::with_root(root),
        None => Paths::from_env().expect("Windows profile folders are available"),
    };
    let logger = init_logging(&paths);
    log::info!("Claude Switcher {} starting", env!("CARGO_PKG_VERSION"));
    let service = match sandbox_root {
        Some(root) => {
            log::warn!("sandbox mode: {}", root.display());
            Service::new(paths, Box::new(MemoryStore::new()), default_targets(true), logger).sandboxed()
        }
        None => Service::new(paths, Box::new(KeyringStore), default_targets(false), logger),
    };
    let service: commands::SharedService = Arc::new(service);
    let start_minimized = std::env::args().any(|a| a == autostart::MINIMIZED_FLAG);

    tauri::Builder::default()
        .manage(service)
        .setup(move |app| {
            tray::build(app.handle())?;
            let svc = app.state::<commands::SharedService>().inner().clone();
            tray::refresh(app.handle(), &svc);
            if !start_minimized {
                tray::show_main(app.handle());
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            match event {
                // Closing the window keeps the app running in the tray.
                WindowEvent::CloseRequested { api, .. } => {
                    api.prevent_close();
                    let _ = window.hide();
                }
                // Minimizing sends the window to the tray instead of the taskbar;
                // the tray's Open (or a click on the icon) brings it back.
                WindowEvent::Resized(_) if window.is_minimized().unwrap_or(false) => {
                    let _ = window.hide();
                }
                _ => {}
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_status,
            commands::save_profile,
            commands::test_connection,
            commands::switch_to_custom,
            commands::restore_default,
            commands::set_target_enabled,
            commands::restart_desktop,
            commands::open_backups,
            commands::get_autostart,
            commands::set_autostart,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
