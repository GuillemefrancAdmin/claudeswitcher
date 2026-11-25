//! Tauri command handlers: thin wrappers over [`Service`].

use std::sync::Arc;

use tauri::{AppHandle, State};

use crate::autostart;
use crate::profile::{ProfileInput, SaveResult, TestResult};
use crate::service::{OperationReport, Service, StatusReport};
use crate::core::target::Outcome;
use crate::tray;

pub type SharedService = Arc<Service>;

/// Run blocking file work off the main thread.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn get_status(app: AppHandle, svc: State<'_, SharedService>) -> Result<StatusReport, String> {
    let svc = svc.inner().clone();
    let status = blocking(move || svc.get_status()).await?;
    tray::update(&app, &status);
    Ok(status)
}

#[tauri::command]
pub async fn save_profile(svc: State<'_, SharedService>, input: ProfileInput) -> Result<SaveResult, String> {
    let svc = svc.inner().clone();
    blocking(move || svc.save_profile(input)).await
}

#[tauri::command]
pub async fn test_connection(svc: State<'_, SharedService>, input: ProfileInput) -> Result<TestResult, String> {
    svc.inner().clone().test_connection(input).await
}

#[tauri::command]
pub async fn switch_to_custom(app: AppHandle, svc: State<'_, SharedService>) -> Result<OperationReport, String> {
    let svc = svc.inner().clone();
    let report = blocking({
        let svc = svc.clone();
        move || svc.switch_to_custom()
    })
    .await?;
    tray::refresh(&app, &svc);
    Ok(report)
}

#[tauri::command]
pub async fn restore_default(app: AppHandle, svc: State<'_, SharedService>) -> Result<OperationReport, String> {
    let svc = svc.inner().clone();
    let report = blocking({
        let svc = svc.clone();
        move || svc.restore_default()
    })
    .await?;
    tray::refresh(&app, &svc);
    Ok(report)
}

#[tauri::command]
pub async fn set_target_enabled(svc: State<'_, SharedService>, id: String, enabled: bool) -> Result<(), String> {
    let svc = svc.inner().clone();
    blocking(move || svc.set_target_enabled(&id, enabled)).await
}

#[tauri::command]
pub async fn restart_desktop(app: AppHandle, svc: State<'_, SharedService>) -> Result<Vec<Outcome>, String> {
    let svc = svc.inner().clone();
    let out = blocking({
        let svc = svc.clone();
        move || svc.restart_desktop()
    })
    .await?;
    tray::refresh(&app, &svc);
    Ok(out)
}

#[tauri::command]
pub async fn open_backups(svc: State<'_, SharedService>) -> Result<(), String> {
    let dir = svc.paths().backups_dir();
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    std::process::Command::new("explorer.exe")
        .arg(&dir)
        .spawn()
        .map(|_| ())
        .map_err(|e| format!("could not open {}: {e}", dir.display()))
}

#[tauri::command]
pub fn get_autostart() -> bool {
    autostart::is_enabled()
}

#[tauri::command]
pub fn set_autostart(enabled: bool) -> Result<(), String> {
    autostart::set(enabled)
}
