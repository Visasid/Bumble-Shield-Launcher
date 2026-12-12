use std::sync::{
    atomic::{AtomicBool, AtomicU64, Ordering},
    Arc, Mutex,
};

use crate::notifications::{publish, Kind};
use bumble_distribution::{Distributor, Error, Plan, Progress, Summary};
use bumble_portal::PortalClient;
use bumble_prism::{Binding, Channel, ManagedRelease, Manager, Variant};
use serde::Serialize;
use tauri::{ipc::Channel as Events, AppHandle, Manager as _};

type Failure = String;
type Result<T> = std::result::Result<T, Failure>;

#[derive(Default)]
struct Jobs {
    active: Option<Arc<AtomicBool>>,
    prepared: Option<Prepared>,
}

pub struct Service {
    distribution: Distributor,
    jobs: Arc<Mutex<Jobs>>,
    next_id: AtomicU64,
}

struct Prepared {
    id: u64,
    plan: Plan,
    title: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Preview {
    id: u64,
    #[serde(flatten)]
    summary: Summary,
}

pub(crate) struct Operation {
    jobs: Arc<Mutex<Jobs>>,
    cancelled: Arc<AtomicBool>,
}

impl Drop for Operation {
    fn drop(&mut self) {
        if let Ok(mut jobs) = self.jobs.lock() {
            jobs.active = None;
        }
    }
}

impl Service {
    pub fn busy(&self) -> bool {
        self.jobs.lock().map_or(true, |jobs| jobs.active.is_some())
    }
    pub fn new(distribution: Distributor) -> Self {
        Self {
            distribution,
            jobs: Arc::new(Mutex::new(Jobs::default())),
            next_id: AtomicU64::new(1),
        }
    }

    pub(crate) fn maintenance(&self) -> std::result::Result<Operation, Error> {
        self.begin().map_err(|_| Error::Busy)
    }

    fn begin(&self) -> Result<Operation> {
        let mut jobs = self.jobs.lock().map_err(|_| failure(Error::Storage))?;
        if jobs.active.is_some() {
            return Err(failure(Error::Busy));
        }
        let cancelled = Arc::new(AtomicBool::new(false));
        jobs.active = Some(cancelled.clone());
        Ok(Operation {
            jobs: self.jobs.clone(),
            cancelled,
        })
    }
}

fn failure<T: Serialize>(value: T) -> Failure {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(ToOwned::to_owned))
        .unwrap_or_else(|| "storage".into())
}

#[tauri::command]
pub async fn plan_pack(
    app: AppHandle,
    channel: Channel,
    variant: Variant,
    release_id: u64,
) -> Result<Preview> {
    let result = prepare(&app, channel, variant, release_id).await;
    crate::diagnostics::outcome(&app, "pack_plan", &result);
    report_error(&app, &result, "Не удалось проверить сборку");
    result
}

fn report_error<T>(app: &AppHandle, result: &Result<T>, title: &str) {
    if let Err(code) = result {
        let detail = match code.as_str() {
            "cancelled" | "busy" => return,
            "network" => "Проверьте подключение и повторите попытку.",
            "space" => "Недостаточно места на диске.",
            "signature" | "hash" => "Файлы не прошли проверку подлинности.",
            "registration_failed" => {
                "Привяжите готовый экземпляр вручную в разделе Prism Launcher."
            }
            _ => "Подробности доступны в окне лаунчера.",
        };
        publish(app, Kind::Error, title, detail);
    }
}

async fn prepare(
    app: &AppHandle,
    channel: Channel,
    variant: Variant,
    release_id: u64,
) -> Result<Preview> {
    let app = app.clone();
    let service = app.state::<Service>();
    let op = service.begin()?;
    service
        .jobs
        .lock()
        .map_err(|_| failure(Error::Storage))?
        .prepared = None;
    let releases = app
        .state::<PortalClient>()
        .releases()
        .await
        .map_err(|_| failure(Error::Network))?;
    let mut release = match channel {
        Channel::Regular => releases.regular,
        Channel::Eternal => releases.eternal,
    }
    .filter(|release| release.id == release_id)
    .ok_or_else(|| failure(Error::Unavailable))?;
    let verified = service
        .distribution
        .manifest(&release, variant)
        .await
        .map_err(failure)?;
    let id = service.next_id.fetch_add(1, Ordering::Relaxed);
    let distributor = service.distribution.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let manifest = verified.manifest();
        let target = app
            .state::<Mutex<Manager>>()
            .lock()
            .map_err(|_| failure(Error::Storage))?
            .install_target(
                channel,
                variant,
                &manifest.minecraft_version,
                (&manifest.loader.uid, &manifest.loader.version),
            )
            .map_err(failure)?;
        let mut plan = distributor
            .plan(target, verified, &op.cancelled)
            .map_err(failure)?;
        tauri::async_runtime::block_on(distributor.prepare_patch(
            &mut plan,
            &mut release,
            &op.cancelled,
        ))
        .map_err(failure)?;
        let summary = plan.summary().clone();
        op.jobs
            .lock()
            .map_err(|_| failure(Error::Storage))?
            .prepared = Some(Prepared {
            id,
            plan,
            title: release.title,
        });
        Ok(Preview { id, summary })
    })
    .await
    .map_err(|_| failure(Error::Storage))?
}

#[tauri::command]
pub async fn apply_pack(app: AppHandle, id: u64, progress: Events<Progress>) -> Result<()> {
    let result = install(app.clone(), id, progress).await;
    crate::diagnostics::outcome(&app, "pack_install", &result);
    report_error(&app, &result, "Не удалось установить сборку");
    result
}

async fn install(app: AppHandle, id: u64, progress: Events<Progress>) -> Result<()> {
    let service = app.state::<Service>();
    let operation = service.begin()?;
    let Prepared { plan, title, .. } = service
        .jobs
        .lock()
        .map_err(|_| failure(Error::Storage))?
        .prepared
        .take()
        .filter(|value| value.id == id)
        .ok_or_else(|| failure(Error::ContextChanged))?;
    let distributor = service.distribution.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let manifest = plan.release.manifest();
        let state = app.state::<Mutex<Manager>>();
        let current = state
            .lock()
            .map_err(|_| failure(Error::Storage))?
            .install_target(
                manifest.channel,
                manifest.variant_id,
                &manifest.minecraft_version,
                (&manifest.loader.uid, &manifest.loader.version),
            )
            .map_err(failure)?;
        if current != plan.target {
            return Err(failure(Error::ContextChanged));
        }
        if plan.summary().in_place {
            state
                .lock()
                .map_err(|_| failure(Error::Storage))?
                .require_idle(&plan.target)
                .map_err(failure)?;
        }
        let name: String = title
            .chars()
            .filter(|c| !c.is_control())
            .take(100)
            .collect();
        let name = if manifest.variant_id == Variant::Lite {
            format!("{name} · Lite")
        } else {
            name
        };
        let mut last_event = None;
        let path = tauri::async_runtime::block_on(distributor.install(
            &plan,
            &title,
            &operation.cancelled,
            |event| {
                if event.stage == "publishing" && event.network_bytes > 0 {
                    publish(&app, Kind::Download, "Файлы загружены и проверены", &name);
                }
                if event.stage != "downloading"
                    || last_event
                        .is_none_or(|last: std::time::Instant| last.elapsed().as_millis() >= 100)
                {
                    let _ = progress.send(event);
                    last_event = Some(std::time::Instant::now());
                }
            },
        ))
        .map_err(failure)?;
        let binding = Binding {
            channel: manifest.channel,
            variant: manifest.variant_id,
            release_id: manifest.release_id,
            data_dir: plan.target.data_dir.clone(),
            instance_path: path.clone(),
            managed_release: Some(ManagedRelease {
                pack_id: manifest.pack_id.clone(),
                sequence: manifest.sequence,
                manifest_hash: plan.release.digest().into(),
            }),
        };
        let manager = state.lock().map_err(|_| failure(Error::Storage))?;
        if plan.summary().in_place {
            plan.check_source(&operation.cancelled).map_err(failure)?;
            manager
                .publish_patch(&plan.target, binding)
                .map_err(failure)?;
        } else {
            manager
                .register_managed(&path, &plan.target, binding)
                .map_err(|_| "registration_failed".to_owned())?;
        }
        drop(manager);
        publish(&app, Kind::Install, "Сборка готова к запуску", &name);
        Ok(())
    })
    .await
    .map_err(|_| failure(Error::Storage))?
}

#[tauri::command]
pub fn cancel_pack(service: tauri::State<'_, Service>) -> Result<()> {
    if let Some(cancelled) = service
        .jobs
        .lock()
        .map_err(|_| failure(Error::Storage))?
        .active
        .as_ref()
    {
        cancelled.store(true, Ordering::Relaxed);
    }
    Ok(())
}

#[tauri::command]
pub async fn rollback_pack(app: AppHandle, channel: Channel, variant: Variant) -> Result<()> {
    let result = rollback(app.clone(), channel, variant).await;
    crate::diagnostics::outcome(&app, "pack_rollback", &result);
    report_error(&app, &result, "Не удалось вернуть предыдущую сборку");
    if result.is_ok() {
        publish(
            &app,
            Kind::Install,
            "Откат завершён",
            "Предыдущий экземпляр снова привязан к сборке.",
        );
    }
    result
}

async fn rollback(app: AppHandle, channel: Channel, variant: Variant) -> Result<()> {
    let operation = app.state::<Service>().begin()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _operation = operation;
        app.state::<Mutex<Manager>>()
            .lock()
            .map_err(|_| failure(Error::Storage))?
            .rollback_pack(channel, variant)
            .map_err(failure)
    })
    .await
    .map_err(|_| failure(Error::Storage))?
}

#[tauri::command]
pub async fn audit_pack(
    app: AppHandle,
    channel: Channel,
    variant: Variant,
    release_id: u64,
) -> Result<bumble_distribution::maintenance::Integrity> {
    let result = audit(app.clone(), channel, variant, release_id).await;
    match &result {
        Ok(report) => crate::diagnostics::audit_result(&app, report),
        _ => crate::diagnostics::outcome(&app, "pack_integrity", &result),
    }
    result
}

async fn audit(
    app: AppHandle,
    channel: Channel,
    variant: Variant,
    release_id: u64,
) -> Result<bumble_distribution::maintenance::Integrity> {
    let service = app.state::<Service>();
    let operation = service.begin()?;
    let releases = app
        .state::<PortalClient>()
        .releases()
        .await
        .map_err(|_| failure(Error::Network))?;
    let release = match channel {
        Channel::Regular => releases.regular,
        Channel::Eternal => releases.eternal,
    }
    .ok_or_else(|| failure(Error::Unavailable))?;
    if release.id != release_id {
        return Err("outdated".into());
    }
    let verified = service
        .distribution
        .manifest(&release, variant)
        .await
        .map_err(failure)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _operation = operation;
        let manifest = verified.manifest();
        let target = app
            .state::<Mutex<Manager>>()
            .lock()
            .map_err(|_| failure(Error::Storage))?
            .install_target(
                channel,
                variant,
                &manifest.minecraft_version,
                (&manifest.loader.uid, &manifest.loader.version),
            )
            .map_err(failure)?;
        verified.audit(&target).map_err(failure)
    })
    .await
    .map_err(|_| failure(Error::Storage))?
}
