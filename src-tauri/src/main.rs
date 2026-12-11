#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use bumble_portal::{Catalog, CatalogError, PlayerProfile, PortalClient, Standings};
use std::sync::Mutex;
use tauri::{Manager, State};

mod account;
mod packs;
mod prism;

#[tauri::command]
async fn read_hero_background(
    portal: State<'_, PortalClient>,
) -> Result<Option<String>, CatalogError> {
    portal.hero_background().await
}

#[tauri::command]
async fn read_catalog(portal: State<'_, PortalClient>) -> Result<Catalog, CatalogError> {
    portal.catalog().await
}

#[tauri::command]
async fn read_standings(
    portal: State<'_, PortalClient>,
    season_id: String,
) -> Result<Standings, CatalogError> {
    portal.standings(&season_id).await
}

#[tauri::command]
async fn read_player(
    portal: State<'_, PortalClient>,
    nick: String,
) -> Result<PlayerProfile, CatalogError> {
    portal.player_profile(&nick).await
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tauri::Builder::default()
        .manage(PortalClient::new()?)
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let config = app.path().app_config_dir()?;
            app.manage(account::Account::new(config.join(".portal-account.lock"))?);
            let settings = config.join("prism.json");
            app.manage(Mutex::new(bumble_prism::Manager::new(settings)));
            let objects = app.path().app_cache_dir()?.join("pack-objects");
            let distribution = bumble_distribution::Distributor::new(objects)
                .map_err(|_| std::io::Error::other("Could not initialize the download client"))?;
            app.manage(packs::Service::new(distribution));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            read_catalog,
            read_hero_background,
            read_standings,
            read_player,
            account::account_status,
            account::account_login,
            account::account_cancel,
            account::account_logout,
            prism::prism_snapshot,
            prism::prism_action,
            packs::plan_pack,
            packs::apply_pack,
            packs::cancel_pack,
            packs::rollback_pack
        ])
        .run(tauri::generate_context!())?;
    Ok(())
}
