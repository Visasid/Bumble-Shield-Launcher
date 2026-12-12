use bumble_portal::{PortalClient, Releases};

use std::{fs, path::PathBuf, sync::Mutex, time::Duration};
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_notification::NotificationExt;

mod model;
use model::Notice;
pub use model::{Inbox, Kind};

pub struct Center {
    path: PathBuf,
    inbox: Mutex<Inbox>,
}

impl Center {
    fn persist(&self, inbox: &Inbox) -> std::io::Result<()> {
        let dir = self.path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut file = tempfile::NamedTempFile::new_in(dir)?;
        serde_json::to_writer(&mut file, inbox)?;
        file.persist(&self.path)?;
        Ok(())
    }
}

#[tauri::command]
pub fn notifications(
    center: State<'_, Center>,
    read: Option<u64>,
    clear: Option<u64>,
) -> Result<Inbox, ()> {
    let mut inbox = center.inbox.lock().map_err(|_| ())?;
    if let Some(id) = clear.or(read) {
        let mut next = inbox.clone();
        next.acknowledge(id, clear.is_some());
        center.persist(&next).map_err(|_| ())?;
        *inbox = next;
    }
    Ok(inbox.clone())
}

fn deliver(app: &AppHandle, item: Notice) {
    let _ = app.emit("inbox-changed", ());
    if !app
        .get_webview_window("main")
        .is_some_and(|w| w.is_focused().unwrap_or(false))
    {
        let _ = app
            .notification()
            .builder()
            .title(item.title)
            .body(item.body)
            .show();
    }
}

pub fn publish(app: &AppHandle, kind: Kind, title: &str, body: &str) {
    if !crate::settings::enabled(app, kind) {
        return;
    }
    let center = app.state::<Center>();
    let Ok(mut inbox) = center.inbox.lock() else {
        return;
    };
    let item = inbox.push(kind, title, body);
    let _ = center.persist(&inbox);
    drop(inbox);
    deliver(app, item);
}

pub fn observe(app: &AppHandle, releases: &Releases) {
    let center = app.state::<Center>();
    let Ok(mut inbox) = center.inbox.lock() else {
        return;
    };
    let previous = inbox.cursor();
    let updates = inbox.observe([&releases.regular, &releases.eternal].map(|release| {
        release
            .as_ref()
            .map(|r| (r.id, r.title.as_str(), r.version.as_deref()))
    }));
    if previous == inbox.cursor() {
        return;
    }
    let mut notices = Vec::new();
    if crate::settings::enabled(app, Kind::Release) {
        for name in updates {
            notices.push(inbox.push(Kind::Release, "Новая версия сборки", &name));
        }
    }
    let _ = center.persist(&inbox);
    drop(inbox);
    for item in notices {
        deliver(app, item);
    }
}

pub fn setup(app: &AppHandle, path: PathBuf) {
    let inbox = fs::read(&path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    app.manage(Center {
        path,
        inbox: Mutex::new(inbox),
    });
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(15 * 60)).await;
            if !crate::settings::enabled(&app, Kind::Release) {
                continue;
            }
            if let Ok(releases) = app.state::<PortalClient>().releases().await {
                observe(&app, &releases);
            }
        }
    });
}
