#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use bumble_portal::{CatalogError, CatalogView, PlayerProfile, PortalClient, Standings};
use std::sync::Mutex;
use tauri::{Manager, State};

mod account;
mod diagnostics;
mod notifications;
mod packs;
mod prism;
mod settings;
mod updates;

#[tauri::command]
async fn read_hero_background(app: tauri::AppHandle) -> Result<tauri::ipc::Response, ()> {
    let dir = app
        .path()
        .app_cache_dir()
        .map_err(|_| ())?
        .join("backgrounds");
    let portal = app.state::<PortalClient>().inner().clone();
    let (send, receive) = tokio::sync::oneshot::channel();
    tauri::async_runtime::spawn(async move {
        let local = dir.clone();
        let cache =
            tauri::async_runtime::spawn_blocking(move || bumble_portal::background::cached(&local))
                .await
                .ok()
                .flatten();
        let mut sender = Some(send);
        if let Some(bytes) = cache {
            let _ = sender.take().unwrap().send(bytes);
        }
        portal
            .sync_backgrounds(&dir, move |bytes| {
                if let Some(send) = sender {
                    let _ = send.send(bytes);
                }
            })
            .await;
    });
    receive.await.map(tauri::ipc::Response::new).map_err(|_| ())
}

#[tauri::command]
async fn read_catalog(
    app: tauri::AppHandle,
    portal: State<'_, PortalClient>,
) -> Result<CatalogView, CatalogError> {
    let path = app
        .path()
        .app_cache_dir()
        .ok()
        .map(|dir| dir.join("catalog-v1.json"));
    let result = portal.catalog_with_cache(path.as_deref()).await;
    diagnostics::record(
        &app,
        "catalog",
        match &result {
            Ok(view) if view.offline => "offline",
            Ok(_) => "ok",
            Err(CatalogError::Status(_)) => "http",
            Err(CatalogError::Network) => "network",
            Err(_) => "invalid_response",
        },
    );
    let view = result?;
    if !view.offline {
        notifications::observe(&app, &view.catalog.releases);
    }
    Ok(view)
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
        .manage(updates::Pending::default())
        .plugin(
            tauri_plugin_updater::Builder::new()
                .pubkey(bumble_updater::KEY.trim())
                .build(),
        )
        .manage(diagnostics::Diagnostics::default())
        .manage(PortalClient::new()?)
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            let config = app.path().app_config_dir()?;
            app.manage(account::Account::new(config.join(".portal-account.lock"))?);
            let settings = config.join("prism.json");
            app.manage(Mutex::new(bumble_prism::Manager::new(settings)));
            let objects = app.path().app_cache_dir()?.join("pack-objects");
            let distribution = bumble_distribution::Distributor::new(objects)
                .map_err(|_| std::io::Error::other("Could not initialize the download client"))?;
            app.manage(packs::Service::new(distribution));
            settings::setup(app.handle(), config.join("desktop.json"));
            notifications::setup(app.handle(), config.join("notifications.json"));
            Ok(())
        })
        .on_window_event(settings::window_event)
        .invoke_handler(tauri::generate_handler![
            updates::check_launcher_update,
            updates::install_launcher_update,
            updates::launcher_ready,
            diagnostics::diagnose,
            diagnostics::clear_cache,
            diagnostics::preview_report,
            diagnostics::export_report,
            packs::audit_pack,
            notifications::notifications,
            settings::desktop_settings,
            settings::save_settings,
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
