use bumble_distribution::maintenance::{Group, Integrity, Usage};
use bumble_prism::{Health, Manager as Prism};
use serde::Serialize;
use std::{
    collections::VecDeque,
    io::Write,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::DialogExt;

#[derive(Default)]
pub struct Diagnostics {
    events: Mutex<VecDeque<Event>>,
    preview: Mutex<Option<String>>,
}

#[derive(Clone, Serialize)]
struct Event {
    time: u64,
    operation: &'static str,
    result: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    integrity: Option<Integrity>,
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

// Never retain external error text, IPC arguments, file names or account data.
fn safe_code(code: &str) -> &'static str {
    const CODES: &[&str] = &[
        "ok",
        "offline",
        "network",
        "http",
        "invalid_response",
        "unavailable",
        "storage",
        "unsafe_path",
        "busy",
        "space",
        "cancelled",
        "signature",
        "manifest",
        "hash",
        "downgrade",
        "context_changed",
        "registration_failed",
        "missing_installation",
        "missing_instance",
        "instance_unavailable",
        "already_running",
        "spawn",
        "invalid_path",
        "damaged",
        "outdated",
        "vault",
        "callback",
        "expired",
        "timed_out",
        "denied",
        "protocol",
        "open_browser",
        "already_signed_in",
    ];
    CODES
        .iter()
        .copied()
        .find(|value| *value == code)
        .unwrap_or("error")
}

pub fn record(app: &AppHandle, operation: &'static str, code: &str) {
    append(app, operation, code, None);
}

pub fn audit_result(app: &AppHandle, report: &Integrity) {
    let code = if report.components && report.changed + report.missing == 0 {
        "ok"
    } else {
        "damaged"
    };
    append(app, "pack_integrity", code, Some(report.clone()));
}

fn append(app: &AppHandle, operation: &'static str, code: &str, integrity: Option<Integrity>) {
    if let Ok(mut events) = app.state::<Diagnostics>().events.lock() {
        if events.len() >= 100 {
            events.pop_front();
        }
        events.push_back(Event {
            time: now(),
            operation,
            result: safe_code(code),
            integrity,
        });
    }
}

pub fn outcome<T, E: Serialize>(app: &AppHandle, operation: &'static str, result: &Result<T, E>) {
    match result {
        Ok(_) => record(app, operation, "ok"),
        Err(error) => {
            let value = serde_json::to_value(error).unwrap_or_default();
            record(app, operation, value.as_str().unwrap_or("error"));
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Report {
    version: &'static str,
    os: &'static str,
    arch: &'static str,
    time: u64,
    prism: Option<Health>,
    available: Option<u64>,
    cache: Vec<(Group, Option<Usage>)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    events: Option<Vec<Event>>,
}

fn collect(app: &AppHandle, include_events: bool) -> Result<Report, &'static str> {
    let root = app.path().app_cache_dir().map_err(|_| "storage")?;
    let prism = app
        .state::<Mutex<Prism>>()
        .lock()
        .ok()
        .and_then(|mut manager| manager.snapshot().ok())
        .map(|snapshot| snapshot.health());
    let cache = Group::ALL
        .into_iter()
        .map(|group| (group, group.inspect(&root).ok()))
        .collect();
    let events = if include_events {
        Some(
            app.state::<Diagnostics>()
                .events
                .lock()
                .map_err(|_| "storage")?
                .iter()
                .cloned()
                .collect(),
        )
    } else {
        None
    };
    Ok(Report {
        version: env!("CARGO_PKG_VERSION"),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        time: now(),
        prism,
        available: fs2::available_space(root).ok(),
        cache,
        events,
    })
}

#[tauri::command]
pub async fn diagnose(app: AppHandle) -> Result<Report, &'static str> {
    tauri::async_runtime::spawn_blocking(move || collect(&app, true))
        .await
        .map_err(|_| "storage")?
}

#[tauri::command]
pub async fn preview_report(app: AppHandle, include_events: bool) -> Result<String, &'static str> {
    tauri::async_runtime::spawn_blocking(move || {
        let report = collect(&app, include_events)?;
        let text = serde_json::to_string_pretty(&report).map_err(|_| "storage")?;
        *app.state::<Diagnostics>()
            .preview
            .lock()
            .map_err(|_| "storage")? = Some(text.clone());
        Ok(text)
    })
    .await
    .map_err(|_| "storage")?
}

#[tauri::command]
pub async fn export_report(app: AppHandle, preview: String) -> Result<bool, &'static str> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<Diagnostics>();
        let text = state
            .preview
            .lock()
            .map_err(|_| "storage")?
            .clone()
            .filter(|text| *text == preview)
            .ok_or("changed")?;
        let selection = app
            .dialog()
            .file()
            .set_title("Сохранить диагностический отчёт")
            .add_filter("JSON", &["json"])
            .set_file_name(format!("BumbleShield-{}.json", now()))
            .blocking_save_file();
        let Some(file) = selection else {
            return Ok(false);
        };
        let mut path = file.into_path().map_err(|_| "storage")?;
        if path.extension().is_none() {
            path.set_extension("json");
        }
        if !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
        {
            return Err("extension");
        }
        let mut tmp = tempfile::NamedTempFile::new_in(path.parent().ok_or("storage")?)
            .map_err(|_| "storage")?;
        tmp.write_all(text.as_bytes()).map_err(|_| "storage")?;
        tmp.persist_noclobber(path).map_err(|e| {
            if e.error.kind() == std::io::ErrorKind::AlreadyExists {
                "exists"
            } else {
                "storage"
            }
        })?;
        Ok(true)
    })
    .await
    .map_err(|_| "storage")?
}

#[tauri::command]
pub async fn clear_cache(
    app: AppHandle,
    group: Group,
) -> Result<Usage, bumble_distribution::Error> {
    tauri::async_runtime::spawn_blocking(move || {
        let service = app.state::<crate::packs::Service>();
        let _operation = service.maintenance()?;
        let root = app
            .path()
            .app_cache_dir()
            .map_err(|_| bumble_distribution::Error::Storage)?;
        let result = group.clear(&root);
        outcome(&app, "cache_clear", &result);
        result
    })
    .await
    .map_err(|_| bumble_distribution::Error::Storage)?
}

#[cfg(test)]
mod tests {
    #[test]
    fn rejects_unstructured_error_text() {
        for value in [
            "secret",
            "/home/name",
            "https://example.com?token=abc",
            "network\nsecret",
        ] {
            assert_eq!(super::safe_code(value), "error");
        }
        assert_eq!(super::safe_code("network"), "network");
    }
}
