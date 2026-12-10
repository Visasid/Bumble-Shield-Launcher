#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use bumble_portal::{Catalog, CatalogError, PortalClient};
use std::sync::Mutex;
use tauri::{Manager, State};

mod prism;

#[tauri::command]
async fn read_catalog(portal: State<'_, PortalClient>) -> Result<Catalog, CatalogError> {
    portal.catalog().await
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tauri::Builder::default()
        .manage(PortalClient::new()?)
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let settings = app.path().app_config_dir()?.join("prism.json");
            app.manage(Mutex::new(bumble_prism::Manager::new(settings)));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            read_catalog,
            prism::prism_snapshot,
            prism::prism_action
        ])
        .run(tauri::generate_context!())?;
    Ok(())
}
