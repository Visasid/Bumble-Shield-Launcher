#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use bumble_portal::{Catalog, CatalogError, PortalClient};
use tauri::State;

#[tauri::command]
async fn read_catalog(portal: State<'_, PortalClient>) -> Result<Catalog, CatalogError> {
    portal.catalog().await
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tauri::Builder::default()
        .manage(PortalClient::new()?)
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![read_catalog])
        .run(tauri::generate_context!())?;
    Ok(())
}
