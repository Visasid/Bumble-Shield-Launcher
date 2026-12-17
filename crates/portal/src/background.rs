use std::sync::LazyLock;

use regex::Regex;

use crate::{CatalogError, PortalClient, ORIGIN};

static IMAGE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)<img\s+[^>]*>").unwrap());
static CLASS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(?i)\sclass\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
static SOURCE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r#"(?i)\ssrc\s*=\s*["'](/backgrounds/[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12})["']"#,
    )
    .unwrap()
});

impl PortalClient {
    async fn hero_background(&self) -> Result<Option<String>, CatalogError> {
        let response = self
            .http
            .get(format!("{ORIGIN}/"))
            .header(reqwest::header::ACCEPT, "text/html")
            .send()
            .await
            .map_err(|_| CatalogError::Network)?;
        if !response.status().is_success() {
            return Err(CatalogError::Status(response.status().as_u16()));
        }
        let body = Self::read_body(response).await?;
        let html = std::str::from_utf8(&body).map_err(|_| CatalogError::InvalidResponse)?;
        Ok(background_path(html).map(str::to_owned))
    }
}

fn background_path(html: &str) -> Option<&str> {
    IMAGE.find_iter(html).find_map(|tag| {
        let image = tag.as_str();
        let class = CLASS.captures(image)?;
        let names = class.get(1).or_else(|| class.get(2))?.as_str();
        if !names
            .split_ascii_whitespace()
            .any(|name| name == "hero-background")
        {
            return None;
        }
        Some(SOURCE.captures(image)?.get(1)?.as_str())
    })
}

#[cfg(test)]
mod tests {
    use super::background_path;

    #[test]
    fn accepts_only_the_portals_background_route() {
        let path = "/backgrounds/5aeda630-0979-4f35-a4b0-dcf2ecd68cb5";
        assert_eq!(
            background_path(&format!(r#"<img src='{path}' class="hero-background">"#)),
            Some(path)
        );
        for html in [
            r#"<img class="hero-background" src="//outside.invalid/a.png">"#.to_owned(),
            format!(r#"<img class="hero-background" data-src="{path}">"#),
            format!(r#"<img class="preview" src="{path}">"#),
            format!(r#"<img class="hero-background" src="{path}?extra=1">"#),
        ] {
            assert_eq!(background_path(&html), None);
        }
    }
}

use serde::Deserialize;
use std::{
    fs,
    io::{Cursor, Write},
    path::Path,
};

const MAX_BYTES: usize = 8 * 1024 * 1024;
static ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^[a-f0-9]{8}(?:-[a-f0-9]{4}){3}-[a-f0-9]{12}$").unwrap());

#[derive(Deserialize)]
struct Listing {
    backgrounds: Vec<String>,
}

pub fn is_background_id(name: &str) -> bool {
    ID.is_match(name)
}

fn ids(list: Listing) -> Option<Vec<String>> {
    if list.backgrounds.len() > 128 {
        return None;
    }
    list.backgrounds
        .iter()
        .map(|path| {
            let id = path.strip_prefix("/backgrounds/")?;
            ID.is_match(id).then(|| id.to_owned())
        })
        .collect()
}

fn files(dir: &Path) -> Vec<String> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|id| ID.is_match(id))
        .collect()
}

fn valid(bytes: &[u8]) -> bool {
    let Ok(mut reader) = image::ImageReader::new(Cursor::new(bytes)).with_guessed_format() else {
        return false;
    };
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(8192);
    limits.max_image_height = Some(8192);
    limits.max_alloc = Some(128 * 1024 * 1024);
    reader.limits(limits);
    reader.decode().is_ok()
}

fn read(dir: &Path, id: &str) -> Option<Vec<u8>> {
    let path = dir.join(id);
    let meta = path.symlink_metadata().ok()?;
    if !meta.is_file() || meta.len() > MAX_BYTES as u64 {
        return None;
    }
    fs::read(path).ok()
}

// Only decode the image selected for display. Repair rejected files on sync.
#[derive(Default)]
pub struct Selection {
    pub image: Option<Vec<u8>>,
    pub damaged: Vec<String>,
}

pub fn cached(dir: &Path) -> Selection {
    let mut result = Selection::default();
    let mut names = files(dir);
    if !names.is_empty() {
        let start = getrandom::u32().unwrap_or_default() as usize % names.len();
        names.rotate_left(start);
    }
    for id in names {
        if let Some(bytes) = read(dir, &id).filter(|bytes| valid(bytes)) {
            result.image = Some(bytes);
            break;
        }
        result.damaged.push(id);
    }
    result
}

impl PortalClient {
    pub async fn sync_backgrounds(&self, dir: &Path, damaged: &[String]) -> Option<()> {
        fs::create_dir_all(dir).ok()?;
        let lock = fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join(".sync"))
            .ok()?;
        fs2::FileExt::try_lock_exclusive(&lock).ok()?;
        let (names, complete) = match self.get::<Listing>(ORIGIN, "/api/v1/backgrounds").await {
            Ok(list) => (ids(list)?, true),
            Err(CatalogError::Status(404)) => {
                let path = self.hero_background().await.ok()??;
                (
                    ids(Listing {
                        backgrounds: vec![path],
                    })?,
                    false,
                )
            }
            _ => return None,
        };
        self.reconcile(ORIGIN, dir, names, complete, damaged).await
    }

    async fn reconcile(
        &self,
        origin: &str,
        dir: &Path,
        names: Vec<String>,
        complete: bool,
        damaged: &[String],
    ) -> Option<()> {
        let obsolete: Vec<_> = files(dir)
            .into_iter()
            .filter(|id| complete && !names.contains(id))
            .collect();
        let mut success = true;
        for id in &names {
            // Before pruning the last working wallpaper, fully validate its replacements.
            if !damaged.contains(id)
                && dir.join(id).symlink_metadata().is_ok_and(|meta| {
                    meta.is_file() && (1..=MAX_BYTES as u64).contains(&meta.len())
                })
                && (obsolete.is_empty() || read(dir, id).is_some_and(|bytes| valid(&bytes)))
            {
                continue;
            }
            let Some(bytes) = self.download(origin, id).await else {
                success = false;
                continue;
            };
            let mut tmp = tempfile::NamedTempFile::new_in(dir).ok()?;
            tmp.write_all(&bytes).ok()?;
            tmp.persist(dir.join(id)).ok()?;
        }
        if !success {
            return None;
        }
        for id in obsolete {
            fs::remove_file(dir.join(id)).ok()?;
        }
        Some(())
    }

    async fn download(&self, origin: &str, id: &str) -> Option<Vec<u8>> {
        let response = self
            .http
            .get(format!("{origin}/backgrounds/{id}"))
            .send()
            .await
            .ok()?;
        if response.status() != 200 {
            return None;
        }
        let bytes = Self::read_limited(response, MAX_BYTES).await.ok()?;
        valid(&bytes).then_some(bytes)
    }
}

#[cfg(test)]
mod cache_tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpListener,
    };

    const OLD: &str = "5aeda630-0979-4f35-a4b0-dcf2ecd68cb5";
    const NEW: &str = "af599a56-1376-4321-a6a2-7f420d695b75";

    #[test]
    fn startup_skips_damaged_wallpaper_and_marks_it_for_repair() {
        let temp = tempfile::tempdir().unwrap();
        fs::write(temp.path().join(OLD), b"broken").unwrap();
        let selected = cached(temp.path());
        assert!(selected.image.is_none());
        assert_eq!(selected.damaged, [OLD]);
    }

    #[test]
    fn rejects_partial_or_unsafe_lists() {
        for path in [
            "../other",
            "/backgrounds/../x",
            "https://example.org/a",
            "/backgrounds/",
        ] {
            assert!(ids(Listing {
                backgrounds: vec![format!("/backgrounds/{OLD}"), path.into()]
            })
            .is_none());
        }
    }

    #[tokio::test]
    async fn sync_keeps_previous_until_new_download_is_valid() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let mut png = Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(1, 1)
            .write_to(&mut png, image::ImageFormat::Png)
            .unwrap();
        let bytes = png.into_inner();
        fs::write(dir.join(OLD), &bytes).unwrap();
        fs::write(dir.join("unrelated"), b"keep").unwrap();
        let client = PortalClient::new().unwrap();
        let server = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let origin = format!("http://{}", server.local_addr().unwrap());
        let body = bytes.clone();
        let handle = tokio::spawn(async move {
            for response in [b"invalid".to_vec(), body] {
                let (mut stream, _) = server.accept().await.unwrap();
                let mut buf = [0; 1024];
                let n = stream.read(&mut buf).await.unwrap();
                assert!(buf[..n].starts_with(format!("GET /backgrounds/{NEW} ").as_bytes()));
                stream
                    .write_all(
                        format!(
                            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            response.len()
                        )
                        .as_bytes(),
                    )
                    .await
                    .unwrap();
                stream.write_all(&response).await.unwrap();
            }
        });
        assert!(client
            .reconcile(&origin, dir, vec![NEW.into()], true, &[])
            .await
            .is_none());
        assert_eq!(files(dir), [OLD]);
        client
            .reconcile(&origin, dir, vec![NEW.into()], false, &[])
            .await
            .unwrap();
        handle.await.unwrap();
        assert_eq!(files(dir).len(), 2);
        // No server left: an unchanged file must not be fetched again.
        client
            .reconcile(&origin, dir, vec![NEW.into()], true, &[])
            .await
            .unwrap();
        assert_eq!(files(dir), [NEW]);
        assert_eq!(cached(dir).image, Some(bytes));
        client
            .reconcile(&origin, dir, vec![], true, &[])
            .await
            .unwrap();
        assert!(files(dir).is_empty());
        assert!(dir.join("unrelated").exists());
    }
}
