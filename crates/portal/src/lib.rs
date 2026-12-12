use std::time::Duration;

use reqwest::{redirect::Policy, Client};
use serde::{de::DeserializeOwned, Deserialize, Serialize};

pub mod auth;
pub mod background;
mod snapshot;
pub use snapshot::CatalogView;
mod players;
pub use players::{PlayerProfile, Standings};

pub const ORIGIN: &str = "https://bumbles.mooo.com";

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub id: u64,
    pub channel: Channel,
    pub title: String,
    pub version: Option<String>,
    pub season_id: Option<String>,
    pub filename: String,
    pub size_bytes: u64,
    pub published_at: String,
    pub download_url: String,
    pub lite_download_url: Option<String>,
    pub manifest_url: Option<String>,
    pub lite_manifest_url: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Regular,
    Eternal,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Releases {
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub regular: Option<Release>,
    #[serde(deserialize_with = "Deserialize::deserialize")]
    pub eternal: Option<Release>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct SeasonTheme {
    pub id: String,
    pub name: String,
    pub emoji: String,
    pub color1: String,
    pub color2: String,
    pub description: String,
    #[serde(rename = "iconUrl")]
    pub icon_url: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Season {
    #[serde(flatten)]
    pub theme: SeasonTheme,
    pub starts: String,
    pub ends: Option<String>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Seasons {
    pub current_id: Option<String>,
    pub latest_id: Option<String>,
    pub seasons: Vec<Season>,
    pub eternal: SeasonTheme,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Catalog {
    pub releases: Releases,
    pub seasons: Seasons,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogError {
    InvalidInput,
    Network,
    Status(u16),
    InvalidResponse,
}

#[derive(Clone)]
pub struct PortalClient {
    http: Client,
}

impl PortalClient {
    pub fn new() -> Result<Self, reqwest::Error> {
        Ok(Self {
            http: http_builder().build()?,
        })
    }

    pub async fn catalog(&self) -> Result<Catalog, CatalogError> {
        Ok(self.catalog_with_cache(None).await?.catalog)
    }

    pub async fn releases(&self) -> Result<Releases, CatalogError> {
        self.get(ORIGIN, "/api/v1/releases").await
    }

    async fn get<T: DeserializeOwned>(&self, origin: &str, path: &str) -> Result<T, CatalogError> {
        Self::decode(self.json_response(origin, path).await?).await
    }

    async fn json_response(
        &self,
        origin: &str,
        path: &str,
    ) -> Result<reqwest::Response, CatalogError> {
        let response = self
            .http
            .get(format!("{origin}{path}"))
            .header(reqwest::header::ACCEPT, "application/json")
            .send()
            .await
            .map_err(|_| CatalogError::Network)?;
        if !response.status().is_success() {
            return Err(CatalogError::Status(response.status().as_u16()));
        }
        Ok(response)
    }

    async fn decode<T: DeserializeOwned>(response: reqwest::Response) -> Result<T, CatalogError> {
        serde_json::from_slice(&Self::read_body(response).await?)
            .map_err(|_| CatalogError::InvalidResponse)
    }

    async fn read_body(response: reqwest::Response) -> Result<Vec<u8>, CatalogError> {
        Self::read_limited(response, 2 * 1024 * 1024).await
    }

    async fn read_limited(
        mut response: reqwest::Response,
        limit: usize,
    ) -> Result<Vec<u8>, CatalogError> {
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| CatalogError::Network)? {
            if body.len() + chunk.len() > limit {
                return Err(CatalogError::InvalidResponse);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(body)
    }
}

fn http_builder() -> reqwest::ClientBuilder {
    Client::builder()
        .timeout(Duration::from_secs(12))
        .connect_timeout(Duration::from_secs(5))
        .redirect(Policy::none())
        .user_agent(concat!("BumbleShieldLauncher/", env!("CARGO_PKG_VERSION")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    #[test]
    fn release_identity_and_lite_availability_are_independent() {
        let wire = serde_json::json!({
            "id": 8, "channel": "regular", "title": "Season", "version": "v3",
            "seasonId": null, "filename": "test.zip", "sizeBytes": 123,
            "publishedAt": "2026-11-24T14:26:53.000Z",
            "downloadUrl": "/download/8", "liteDownloadUrl": null,
        });
        let original: Release = serde_json::from_value(wire.clone()).unwrap();
        let mut updated = wire;
        updated["liteDownloadUrl"] = "/download/8/lite".into();
        let updated: Release = serde_json::from_value(updated).unwrap();
        assert_eq!(original.id, updated.id);
        assert!(original.lite_download_url.is_none());
        assert_eq!(
            updated.lite_download_url.as_deref(),
            Some("/download/8/lite")
        );

        let channels: Releases =
            serde_json::from_str(r#"{"regular":null,"eternal":null}"#).unwrap();
        assert!(serde_json::from_str::<Releases>("{}").is_err());
        assert!(channels.regular.is_none() && channels.eternal.is_none());
    }

    #[tokio::test]
    async fn distinguishes_unreachable_server_http_error_and_invalid_json() {
        let client = PortalClient::new().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", listener.local_addr().unwrap());
        let reply = tokio::spawn(async move {
            for response in [
                "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                "HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\n{}",
            ] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut received = Vec::new();
                let mut buffer = [0; 1024];
                while !received.ends_with(b"\r\n\r\n") {
                    let count = socket.read(&mut buffer).await.unwrap();
                    assert!(count > 0);
                    received.extend_from_slice(&buffer[..count]);
                }
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let get = || client.get::<Seasons>(&origin, "/api/v1/seasons");
        assert_eq!(get().await.unwrap_err(), CatalogError::Status(503));
        assert_eq!(get().await.unwrap_err(), CatalogError::InvalidResponse);
        reply.await.unwrap();
        assert_eq!(get().await.unwrap_err(), CatalogError::Network);
    }

    #[tokio::test]
    #[ignore = "requires access to the live public API"]
    async fn reads_live_catalog() {
        let catalog = PortalClient::new().unwrap().catalog().await.unwrap();
        assert_eq!(catalog.seasons.eternal.id, "eternal");
    }
}
