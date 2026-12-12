use bumble_updater::{self as updater, Offer};
use tauri::{ipc::Channel, AppHandle, Manager, State};
use tauri_plugin_updater::UpdaterExt;
use tokio::sync::Mutex;

pub type Pending = Mutex<Option<Offer>>;
type Result<T> = std::result::Result<T, &'static str>;

fn target(_app: &AppHandle) -> Result<&'static str> {
    if cfg!(debug_assertions) {
        return Err("unsupported");
    }
    #[cfg(target_os = "linux")]
    if _app.env().appimage.is_some() {
        return Ok("linux-x86_64-appimage");
    }
    #[cfg(windows)]
    {
        let exe = std::env::current_exe().map_err(|_| "disk")?;
        let parent = exe.parent().ok_or("disk")?;
        if parent.join("uninstall.exe").is_file()
            && parent.file_name() == Some(std::ffi::OsStr::new("Bumble Shield Launcher"))
        {
            return Ok("windows-x86_64-nsis");
        }
        if exe
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case(std::ffi::OsStr::new("exe")))
        {
            return Ok("windows-x86_64-portable");
        }
    }
    #[cfg(target_os = "macos")]
    if std::env::current_exe().is_ok_and(|p| {
        p.ancestors()
            .any(|a| a.extension().is_some_and(|e| e == "app"))
    }) {
        return Ok(if cfg!(target_arch = "aarch64") {
            "darwin-aarch64"
        } else {
            "darwin-x86_64"
        });
    }
    Err("unsupported")
}

#[tauri::command]
pub async fn check_launcher_update(
    app: AppHandle,
    pending: State<'_, Pending>,
) -> Result<Option<serde_json::Value>> {
    let mut lock = pending.try_lock().map_err(|_| "busy")?;
    *lock = None;
    let result = updater::check(target(&app)?, env!("CARGO_PKG_VERSION")).await;
    crate::diagnostics::record(
        &app,
        "updater",
        result.as_ref().err().copied().unwrap_or("ok"),
    );
    *lock = result?;
    lock.as_ref()
        .map(|o| serde_json::to_value(o).map_err(|_| "invalid"))
        .transpose()
}

#[tauri::command]
pub async fn install_launcher_update(
    app: AppHandle,
    pending: State<'_, Pending>,
    version: String,
    progress: Channel<u64>,
) -> Result<()> {
    let mut lock = pending.try_lock().map_err(|_| "busy")?;
    let _guard = app
        .state::<crate::packs::Service>()
        .maintenance()
        .map_err(|_| "busy")?;
    let offer = lock.take().ok_or("invalid")?;
    if offer.version != version || offer.target != target(&app)? {
        return Err("invalid");
    }
    let bytes = offer
        .download(|n| {
            let _ = progress.send(n);
        })
        .await?;
    if offer.target == "windows-x86_64-portable" {
        tauri::async_runtime::spawn_blocking(move || updater::portable::install(&bytes))
            .await
            .map_err(|_| "disk")??;
        app.exit(0);
        return Ok(());
    }
    let updater = app
        .updater_builder()
        .target(offer.target)
        .endpoints(vec![updater::LATEST.parse().map_err(|_| "invalid")?])
        .map_err(|_| "invalid")?
        .build()
        .map_err(|_| "unsupported")?;
    let update = updater
        .restore_update(offer.manifest)
        .map_err(|_| "invalid")?
        .ok_or("invalid")?;
    tauri::async_runtime::spawn_blocking(move || update.install(bytes))
        .await
        .map_err(|_| "disk")?
        .map_err(|_| "disk")?;
    app.restart()
}

#[tauri::command]
pub fn launcher_ready() {
    #[cfg(windows)]
    updater::portable::acknowledge();
}
