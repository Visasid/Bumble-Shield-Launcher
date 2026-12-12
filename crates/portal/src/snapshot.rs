use crate::{Catalog, CatalogError, PortalClient, Releases, Seasons, ORIGIN};
use reqwest::header::{HeaderMap, CACHE_CONTROL};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

const MAX_AGE: u64 = 7 * 86400;
const MAX_SIZE: u64 = 5 * 1024 * 1024;

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CatalogView {
    pub catalog: Catalog,
    pub saved_at: u64,
    pub offline: bool,
}

#[derive(Deserialize, Serialize)]
struct Snapshot<T> {
    version: u8,
    origin: String,
    saved_at: u64,
    ttl: u64,
    catalog: T,
}

fn lifetime(headers: &HeaderMap) -> u64 {
    let mut ttl = None;
    for value in headers.get_all(CACHE_CONTROL) {
        let Ok(line) = value.to_str() else { return 0 };
        for part in line.split(',') {
            let (key, value) = part.trim().split_once('=').unwrap_or((part.trim(), ""));
            match key.trim().to_ascii_lowercase().as_str() {
                "no-store" | "no-cache" | "must-revalidate" => return 0,
                "stale-if-error" => {
                    if ttl.is_some() {
                        return 0;
                    }
                    ttl = Some(value.trim().parse::<u64>().unwrap_or(0).min(MAX_AGE));
                }
                _ => {}
            }
        }
    }
    ttl.unwrap_or(0)
}

fn save(path: &Path, catalog: &Catalog, saved_at: u64, ttl: u64) -> std::io::Result<()> {
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let guard = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(".catalog.lock"))?;
    fs2::FileExt::try_lock_exclusive(&guard)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer(
        &mut tmp,
        &Snapshot {
            version: 1,
            origin: ORIGIN.to_owned(),
            saved_at,
            ttl,
            catalog,
        },
    )?;
    tmp.persist(path)?;
    Ok(())
}

fn load(path: &Path, now: u64) -> Option<CatalogView> {
    let metadata = path.symlink_metadata().ok()?;
    if !metadata.is_file() || metadata.len() > MAX_SIZE {
        return None;
    }
    let snapshot: Snapshot<Catalog> = serde_json::from_slice(&fs::read(path).ok()?).ok()?;
    if snapshot.version != 1
        || snapshot.origin != ORIGIN
        || now.checked_sub(snapshot.saved_at)? >= snapshot.ttl.min(MAX_AGE)
    {
        return None;
    }
    Some(CatalogView {
        catalog: snapshot.catalog,
        saved_at: snapshot.saved_at,
        offline: true,
    })
}

impl PortalClient {
    pub async fn catalog_with_cache(
        &self,
        path: Option<&Path>,
    ) -> Result<CatalogView, CatalogError> {
        self.catalog_at(ORIGIN, path).await
    }

    async fn catalog_at(
        &self,
        origin: &str,
        path: Option<&Path>,
    ) -> Result<CatalogView, CatalogError> {
        let (releases, seasons) = tokio::join!(
            self.json_response(origin, "/api/v1/releases"),
            self.json_response(origin, "/api/v1/seasons"),
        );
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        let ttl = |result: &Result<reqwest::Response, CatalogError>| match result {
            Ok(response) => lifetime(response.headers()),
            Err(CatalogError::Network | CatalogError::Status(500..=599)) => MAX_AGE,
            Err(_) => 0,
        };
        let duration = ttl(&releases).min(ttl(&seasons));
        if duration == 0 {
            if let Some(path) = path {
                let _ = fs::remove_file(path);
            }
        }
        let result = async {
            let (releases, seasons) = tokio::try_join!(
                Self::decode::<Releases>(releases?),
                Self::decode::<Seasons>(seasons?)
            )?;
            Ok::<_, CatalogError>(Catalog { releases, seasons })
        }
        .await;
        match result {
            Ok(catalog) => {
                if let Some(path) = path.filter(|_| duration > 0) {
                    let _ = save(path, &catalog, now, duration);
                }
                Ok(CatalogView {
                    catalog,
                    saved_at: now,
                    offline: false,
                })
            }
            Err(error @ (CatalogError::Network | CatalogError::Status(500..=599)))
                if duration > 0 =>
            {
                path.and_then(|path| load(path, now)).ok_or(error)
            }
            Err(error) => Err(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    const ALLOW: &str = "private, max-age=0, stale-if-error=604800";
    const SEASONS: &str = r##"{"currentId":null,"latestId":null,"seasons":[],"eternal":{"id":"eternal","name":"SMP","color1":"#123456","color2":"#654321","description":"Example","emoji":"","iconUrl":null}}"##;

    async fn server(policy: &'static str, status: u16) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            for _ in 0..2 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut request = Vec::new();
                while !request.ends_with(b"\r\n\r\n") {
                    request.push(socket.read_u8().await.unwrap());
                }
                let seasons = request.starts_with(b"GET /api/v1/seasons ");
                let body = if seasons {
                    SEASONS
                } else {
                    r#"{"regular":null,"eternal":null}"#
                };
                let policy = if seasons { policy } else { ALLOW };
                let reply=format!("HTTP/1.1 {status} Test\r\nContent-Length: {}\r\nCache-Control: {policy}\r\nConnection: close\r\n\r\n{body}",body.len());
                socket.write_all(reply.as_bytes()).await.unwrap();
            }
        });
        origin
    }

    #[tokio::test]
    async fn snapshot_requires_permission_from_both_responses_and_never_masks_denial() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("catalog.json");
        let client = PortalClient::new().unwrap();
        let fresh = client
            .catalog_at(&server(ALLOW, 200).await, Some(&file))
            .await
            .unwrap();
        assert!(!fresh.offline);
        let cached = client
            .catalog_at(&server(ALLOW, 503).await, Some(&file))
            .await
            .unwrap();
        assert!(cached.offline);
        assert_eq!(cached.saved_at, fresh.saved_at);
        assert_eq!(cached.catalog.seasons.eternal.name, "SMP");
        assert!(load(&file, fresh.saved_at + MAX_AGE).is_none());
        assert!(load(&file, fresh.saved_at - 1).is_none());
        assert_eq!(
            client
                .catalog_at(&server(ALLOW, 403).await, Some(&file))
                .await
                .unwrap_err(),
            CatalogError::Status(403)
        );
        assert!(!file.exists());
        let live = client
            .catalog_at(
                &server("no-store, stale-if-error=600", 200).await,
                Some(&file),
            )
            .await
            .unwrap();
        assert!(!live.offline);
        assert!(!file.exists());
    }

    #[tokio::test]
    async fn corrupt_file_and_unwritable_cache_do_not_block_recovery() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("catalog.json");
        fs::write(&file, b"{").unwrap();
        let client = PortalClient::new().unwrap();
        assert!(client
            .catalog_at(&server(ALLOW, 503).await, Some(&file))
            .await
            .is_err());
        assert!(
            !client
                .catalog_at(&server(ALLOW, 200).await, Some(&file.join("bad")))
                .await
                .unwrap()
                .offline
        );
        let fresh = client
            .catalog_at(
                &server("private, stale-if-error=30", 200).await,
                Some(&file),
            )
            .await
            .unwrap();
        assert!(load(&file, fresh.saved_at + 29).is_some());
        assert!(load(&file, fresh.saved_at + 30).is_none());
    }
}
