use crate::notifications::Kind;
use serde::{Deserialize, Serialize};
use std::{fs, path::PathBuf, sync::Mutex};
use tauri::{
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    AppHandle, Manager, State, WindowEvent,
};

#[derive(Default, Clone, Copy, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum GameAction {
    #[default]
    Keep,
    Minimize,
    Tray,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Preferences {
    close_to_tray: bool,
    game: GameAction,
    #[serde(default)]
    muted: Vec<Kind>,
}

pub struct Desktop {
    path: PathBuf,
    prefs: Mutex<Preferences>,
    tray: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct View {
    #[serde(flatten)]
    prefs: Preferences,
    tray: bool,
    startup: Option<bool>,
}

#[cfg(windows)]
mod startup {
    use winreg::{enums::*, RegKey};
    const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "Bumble Shield Launcher";
    fn command() -> std::io::Result<String> {
        Ok(format!("\"{}\"", std::env::current_exe()?.display()))
    }
    pub fn status() -> Option<bool> {
        let key = RegKey::predef(HKEY_CURRENT_USER).open_subkey(RUN).ok()?;
        match key.get_value::<String, _>(NAME) {
            Ok(value) => Some(value == command().ok()?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(false),
            Err(_) => None,
        }
    }
    pub fn set(enabled: bool) -> Result<(), ()> {
        let (key, _) = RegKey::predef(HKEY_CURRENT_USER)
            .create_subkey(RUN)
            .map_err(|_| ())?;
        if enabled {
            key.set_value(NAME, &command().map_err(|_| ())?)
                .map_err(|_| ())
        } else {
            key.delete_value(NAME).map_err(|_| ())
        }
    }
}

#[cfg(not(windows))]
mod startup {
    pub fn status() -> Option<bool> {
        None
    }
    pub fn set(_: bool) -> Result<(), ()> {
        Err(())
    }
}

#[tauri::command]
pub fn desktop_settings(state: State<'_, Desktop>) -> Result<View, ()> {
    Ok(View {
        prefs: state.prefs.lock().map_err(|_| ())?.clone(),
        tray: state.tray,
        startup: startup::status(),
    })
}

#[tauri::command]
pub fn save_settings(
    state: State<'_, Desktop>,
    prefs: Option<Preferences>,
    startup: Option<bool>,
) -> Result<View, ()> {
    if let Some(enabled) = startup {
        startup::set(enabled)?;
    } else if let Some(next) = prefs {
        if !state.tray && (next.close_to_tray || next.game == GameAction::Tray) {
            return Err(());
        }
        let mut current = state.prefs.lock().map_err(|_| ())?;
        let dir = state.path.parent().ok_or(())?;
        fs::create_dir_all(dir).map_err(|_| ())?;
        let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|_| ())?;
        serde_json::to_writer(&mut file, &next).map_err(|_| ())?;
        file.persist(&state.path).map_err(|_| ())?;
        *current = next;
    }
    desktop_settings(state)
}

fn restore(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn tray(app: &AppHandle) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "restore", "Открыть лаунчер", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Выйти", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &quit])?;
    TrayIconBuilder::new()
        .icon(app.default_window_icon().unwrap().clone())
        .tooltip("Bumble Shield Launcher")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id.as_ref() {
            "restore" => restore(app),
            "quit" => {
                if app.state::<crate::packs::Service>().busy() {
                    restore(app);
                } else {
                    app.exit(0);
                }
            }
            _ => {}
        })
        .on_tray_icon_event(|icon, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                restore(icon.app_handle());
            }
        })
        .build(app)?;
    Ok(())
}

pub fn setup(app: &AppHandle, path: PathBuf) {
    let mut prefs: Preferences = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let tray = app.default_window_icon().is_some() && tray(app).is_ok();
    if !tray {
        prefs.close_to_tray = false;
        if prefs.game == GameAction::Tray {
            prefs.game = GameAction::Minimize;
        }
    }
    app.manage(Desktop {
        path,
        prefs: Mutex::new(prefs),
        tray,
    });
}

pub fn window_event(window: &tauri::Window, event: &WindowEvent) {
    if let WindowEvent::CloseRequested { api, .. } = event {
        if window
            .state::<Desktop>()
            .prefs
            .lock()
            .is_ok_and(|prefs| prefs.close_to_tray)
            && window.hide().is_ok()
        {
            api.prevent_close();
        } else if window.state::<crate::packs::Service>().busy() {
            api.prevent_close();
        }
    }
}

pub fn launched(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else {
        return;
    };
    let state = app.state::<Desktop>();
    let Ok(prefs) = state.prefs.lock() else {
        return;
    };
    let game = prefs.game;
    drop(prefs);
    match game {
        GameAction::Keep => (),
        GameAction::Minimize => {
            let _ = window.minimize();
        }
        GameAction::Tray => {
            if window.hide().is_err() {
                let _ = window.minimize();
            }
        }
    }
}

pub fn enabled(app: &AppHandle, kind: Kind) -> bool {
    app.state::<Desktop>()
        .prefs
        .lock()
        .is_ok_and(|prefs| !prefs.muted.contains(&kind))
}
