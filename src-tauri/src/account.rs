use std::{
    fs::{File, OpenOptions},
    io,
    path::PathBuf,
    time::{Duration, Instant},
};

use bumble_portal::auth::{authorization_url, AccountProfile, AuthApi, AuthError, TokenPair};
use serde::Serialize;
use tauri::{AppHandle, State};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::{watch, Mutex};

mod callback;

const VAULT_SERVICE: &str = "com.bumbles.launcher";
const VAULT_ENTRY: &str = "Portal refresh token";

#[derive(Debug, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountError {
    Busy,
    Callback,
    OpenBrowser,
    Vault,
    Cancelled,
    Denied,
    TimedOut,
    AlreadySignedIn,
    #[serde(untagged)]
    Api(AuthError),
}

impl From<AuthError> for AccountError {
    fn from(error: AuthError) -> Self {
        Self::Api(error)
    }
}

pub struct Account {
    api: AuthApi,
    lock_path: PathBuf,
    active: Mutex<Option<Active>>,
    cancel: watch::Sender<()>,
}

struct Active {
    pair: TokenPair,
    renew_at: Instant,
}

impl Account {
    pub fn new(lock_path: PathBuf) -> Result<Self, Box<dyn std::error::Error>> {
        Ok(Self {
            api: AuthApi::new()?,
            lock_path,
            active: Mutex::default(),
            cancel: watch::channel(()).0,
        })
    }

    fn lock_vault(&self) -> Result<File, AccountError> {
        let parent = self.lock_path.parent().ok_or(AccountError::Vault)?;
        std::fs::create_dir_all(parent).map_err(|_| AccountError::Vault)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&self.lock_path)
            .map_err(|_| AccountError::Vault)?;
        fs2::FileExt::try_lock_exclusive(&lock).map_err(|error| {
            if error.kind() == io::ErrorKind::WouldBlock
                || error.raw_os_error() == fs2::lock_contended_error().raw_os_error()
            {
                AccountError::Busy
            } else {
                AccountError::Vault
            }
        })?;
        Ok(lock)
    }

    async fn remember(
        &self,
        pair: TokenPair,
        active: &mut Option<Active>,
    ) -> Result<(), AccountError> {
        let token = pair.refresh_token.clone();
        if let Err(error) = vault(move |entry| entry.set_password(&token)).await {
            *active = None;
            let _ = self.api.revoke(&pair.refresh_token).await;
            return Err(error);
        }
        let renew_at = Instant::now()
            + Duration::from_secs(pair.expires_in.saturating_sub(15.min(pair.expires_in / 2)));
        *active = Some(Active { pair, renew_at });
        Ok(())
    }
}

async fn vault<T, F>(operation: F) -> Result<T, AccountError>
where
    T: Send + 'static,
    F: FnOnce(keyring::Entry) -> keyring::Result<T> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || {
        operation(keyring::Entry::new(VAULT_SERVICE, VAULT_ENTRY)?)
    })
    .await
    .map_err(|_| AccountError::Vault)?
    .map_err(|_| AccountError::Vault)
}

async fn read_refresh() -> Result<Option<String>, AccountError> {
    vault(|entry| match entry.get_password() {
        Ok(token) => Ok(Some(token)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(error) => Err(error),
    })
    .await
}

async fn delete_refresh() -> Result<(), AccountError> {
    vault(|entry| match entry.delete_credential() {
        Err(keyring::Error::NoEntry) => Ok(()),
        result => result,
    })
    .await
}

#[tauri::command]
pub async fn account_status(
    app: AppHandle,
    service: State<'_, Account>,
) -> Result<Option<AccountProfile>, AccountError> {
    let result = run_status(service).await;
    crate::diagnostics::outcome(&app, "account_status", &result);
    result
}

async fn run_status(service: State<'_, Account>) -> Result<Option<AccountProfile>, AccountError> {
    let mut active = service.active.try_lock().map_err(|_| AccountError::Busy)?;
    let _vault_lock = service.lock_vault()?;
    let Some(refresh) = read_refresh().await? else {
        *active = None;
        return Ok(None);
    };
    if let Some(session) = active.as_ref().filter(|session| {
        session.pair.refresh_token == refresh && session.renew_at > Instant::now()
    }) {
        match service.api.me(&session.pair.access_token).await {
            Ok(profile) => return Ok(Some(profile)),
            Err(AuthError::Expired) => {}
            Err(error) => return Err(error.into()),
        }
    }

    let pair = match service.api.refresh(&refresh).await {
        Ok(pair) => pair,
        Err(AuthError::Expired) => {
            *active = None;
            delete_refresh().await?;
            return Ok(None);
        }
        Err(error) => return Err(error.into()),
    };
    let access = pair.access_token.clone();
    service.remember(pair, &mut active).await?;
    Ok(Some(service.api.me(&access).await?))
}

#[tauri::command]
pub async fn account_login(
    app: AppHandle,
    service: State<'_, Account>,
) -> Result<AccountProfile, AccountError> {
    let result = run_login(app.clone(), service).await;
    crate::diagnostics::outcome(&app, "account_login", &result);
    result
}

async fn run_login(
    app: AppHandle,
    service: State<'_, Account>,
) -> Result<AccountProfile, AccountError> {
    let mut active = service.active.try_lock().map_err(|_| AccountError::Busy)?;
    let mut cancel = service.cancel.subscribe();
    let _vault_lock = service.lock_vault()?;
    if read_refresh().await?.is_some() {
        return Err(AccountError::AlreadySignedIn);
    }
    let attempt = callback::Attempt::bind().await?;
    if cancel.has_changed().unwrap_or(false) {
        return Err(AccountError::Cancelled);
    }
    app.opener()
        .open_url(
            authorization_url(&attempt.callback, &attempt.state, &attempt.challenge).to_string(),
            None::<&str>,
        )
        .map_err(|_| AccountError::OpenBrowser)?;
    let code = tokio::select! {
        _ = cancel.changed() => return Err(AccountError::Cancelled),
        result = tokio::time::timeout(Duration::from_secs(600), attempt.receive()) =>
            result.map_err(|_| AccountError::TimedOut)??,
    };
    if cancel.has_changed().unwrap_or(false) {
        return Err(AccountError::Cancelled);
    }
    let (callback, verifier) = attempt.into_exchange();
    let pair = service.api.exchange(&callback, &code, &verifier).await?;
    if cancel.has_changed().unwrap_or(false) {
        let _ = service.api.revoke(&pair.refresh_token).await;
        return Err(AccountError::Cancelled);
    }
    let access = pair.access_token.clone();
    service.remember(pair, &mut active).await?;
    Ok(service.api.me(&access).await?)
}

#[tauri::command]
pub fn account_cancel(service: State<'_, Account>) {
    service.cancel.send_modify(|_| {});
}

#[tauri::command]
pub async fn account_logout(
    app: AppHandle,
    service: State<'_, Account>,
) -> Result<(), AccountError> {
    let result = run_logout(service).await;
    crate::diagnostics::outcome(&app, "account_logout", &result);
    result
}

async fn run_logout(service: State<'_, Account>) -> Result<(), AccountError> {
    let mut active = service.active.try_lock().map_err(|_| AccountError::Busy)?;
    let _vault_lock = service.lock_vault()?;
    if let Some(token) = read_refresh().await? {
        service.api.revoke(&token).await?;
        delete_refresh().await?;
    }
    *active = None;
    Ok(())
}
