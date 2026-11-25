fn main() {
    // Embed a manifest that requests `asInvoker`, so the app always runs
    // with standard user rights and never triggers a UAC prompt.
    let windows = tauri_build::WindowsAttributes::new().app_manifest(include_str!("app.manifest"));
    tauri_build::try_build(tauri_build::Attributes::new().windows_attributes(windows))
        .expect("failed to run tauri-build");
}
