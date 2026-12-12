use std::{path::PathBuf, sync::Mutex};

use bumble_prism::{Action, Error, Location, Manager, Snapshot};
use tauri::{AppHandle, Manager as _};
use tauri_plugin_dialog::{DialogExt, FilePath};

#[tauri::command]
pub async fn prism_snapshot(app: AppHandle) -> Result<Snapshot, Error> {
    tauri::async_runtime::spawn_blocking(move || {
        app.state::<Mutex<Manager>>()
            .lock()
            .map_err(|_| Error::Storage)?
            .snapshot()
    })
    .await
    .map_err(|_| Error::Storage)?
}

#[tauri::command]
pub async fn prism_action(app: AppHandle, action: Action) -> Result<Snapshot, Error> {
    let logger = app.clone();
    let operation = match &action {
        Action::Launch { .. } => "game_launch",
        Action::ImportZip => "prism_import",
        Action::OpenPrism => "prism_open",
        Action::OpenFolder { .. } => "folder_open",
        _ => "prism_settings",
    };
    let result = tauri::async_runtime::spawn_blocking(move || {
        let selection = match &action {
            Action::Choose { location } => choose_location(&app, *location)?,
            Action::ImportZip => local_path(
                app.dialog()
                    .file()
                    .set_title("Импортировать сборку в Prism Launcher")
                    .add_filter("Архив сборки", &["zip"])
                    .blocking_pick_file(),
            )?,
            _ => None,
        };
        let state = app.state::<Mutex<Manager>>();
        let mut manager = state.lock().map_err(|_| Error::Storage)?;
        match action {
            Action::Choose { location } => {
                if let Some(path) = selection {
                    manager.choose(location, path)?;
                }
            }
            Action::ImportZip => {
                if let Some(path) = selection {
                    manager.import_zip(&path)?;
                }
            }
            Action::ResetLocations => manager.reset_locations()?,
            Action::OpenPrism => manager.open_prism()?,
            Action::Launch { instance_path } => {
                manager.launch(&instance_path)?;
                crate::settings::launched(&app);
            }
            Action::OpenFolder { instance_path } => manager.open_folder(&instance_path)?,
            Action::Bind {
                instance_path,
                channel,
                variant,
                release_id,
            } => {
                manager.bind(&instance_path, channel, variant, release_id)?;
            }
            Action::Unbind { channel, variant } => manager.unbind(channel, variant)?,
        }
        manager.snapshot()
    })
    .await
    .map_err(|_| Error::Storage)?;
    crate::diagnostics::outcome(&logger, operation, &result);
    result
}

fn local_path(selection: Option<FilePath>) -> Result<Option<PathBuf>, Error> {
    selection
        .map(|path| path.into_path().map_err(|_| Error::InvalidPath))
        .transpose()
}

fn choose_location(app: &AppHandle, location: Location) -> Result<Option<PathBuf>, Error> {
    let dialog = app.dialog().file();
    let selected = match location {
        Location::Executable => {
            let dialog = dialog.set_title("Выберите исполняемый файл Prism Launcher");
            #[cfg(windows)]
            let dialog = dialog.add_filter("Приложение Windows", &["exe"]);
            dialog.blocking_pick_file()
        }
        Location::DataDir => dialog
            .set_title("Выберите папку данных Prism Launcher")
            .blocking_pick_folder(),
        Location::InstancesDir => dialog
            .set_title("Выберите папку экземпляров Minecraft")
            .blocking_pick_folder(),
    };
    local_path(selected)
}
