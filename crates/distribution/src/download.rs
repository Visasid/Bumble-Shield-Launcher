use reqwest::{header, StatusCode};
use std::{fs, path::Path, sync::atomic::AtomicBool, time::Duration};
use tokio::io::AsyncWriteExt;

use crate::{check_cancel, manifest::FileEntry, matches_hash, regular_size, Distributor, Error};

impl Distributor {
    pub(crate) async fn download(
        &self,
        entry: &FileEntry,
        target: &Path,
        cancel: &AtomicBool,
        mut report: impl FnMut(u64),
    ) -> Result<(), Error> {
        for attempt in 0..3 {
            check_cancel(cancel)?;
            match self.download_once(entry, target, cancel, &mut report).await {
                Err(Error::Network | Error::Hash) if attempt < 2 => {
                    tokio::time::sleep(Duration::from_millis(300 * (attempt + 1))).await;
                }
                result => return result,
            }
        }
        unreachable!("retry loop returns on its final iteration")
    }

    async fn download_once(
        &self,
        entry: &FileEntry,
        target: &Path,
        cancel: &AtomicBool,
        report: &mut impl FnMut(u64),
    ) -> Result<(), Error> {
        regular_size(target).map_err(|_| Error::UnsafePath)?;
        let part = target.with_extension("part");
        let mut offset = regular_size(&part)
            .map_err(|_| Error::UnsafePath)?
            .unwrap_or(0);
        if offset == entry.size && part.exists() && matches_hash(&part, entry)? {
            return promote(&part, target);
        }
        if offset >= entry.size {
            if part.exists() {
                fs::remove_file(&part)?;
            }
            offset = 0;
        }
        let etag = format!("\"{}\"", entry.sha256);
        let mut request = self
            .http
            .get(&entry.urls[0])
            .header(header::ACCEPT_ENCODING, "identity");
        if offset > 0 {
            request = request
                .header(header::RANGE, format!("bytes={offset}-"))
                .header(header::IF_RANGE, &etag);
        }
        let mut response = request.send().await.map_err(|_| Error::Network)?;
        check_cancel(cancel)?;
        match response.status() {
            StatusCode::OK => offset = 0,
            StatusCode::PARTIAL_CONTENT if offset > 0 => {
                let expected = format!("bytes {offset}-{}/{}", entry.size - 1, entry.size);
                if response
                    .headers()
                    .get(header::CONTENT_RANGE)
                    .and_then(|v| v.to_str().ok())
                    != Some(expected.as_str())
                    || response
                        .headers()
                        .get(header::ETAG)
                        .and_then(|v| v.to_str().ok())
                        != Some(etag.as_str())
                {
                    fs::remove_file(&part)?;
                    return Err(Error::Network);
                }
            }
            StatusCode::RANGE_NOT_SATISFIABLE if offset > 0 => {
                fs::remove_file(&part)?;
                return Err(Error::Network);
            }
            _ => return Err(Error::Network),
        }
        let remaining = entry.size - offset;
        if response
            .content_length()
            .is_some_and(|length| length != remaining)
        {
            return Err(Error::Network);
        }
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(offset == 0)
            .append(offset > 0)
            .open(&part)
            .await?;
        let mut written = 0;
        loop {
            check_cancel(cancel)?;
            let Some(chunk) = response.chunk().await.map_err(|_| Error::Network)? else {
                break;
            };
            written += chunk.len() as u64;
            if written > remaining {
                drop(file);
                fs::remove_file(&part)?;
                return Err(Error::Hash);
            }
            file.write_all(&chunk).await?;
            file.flush().await?;
            report(chunk.len() as u64);
        }
        file.sync_all().await?;
        drop(file);
        if written != remaining {
            return Err(Error::Network);
        }
        if !matches_hash(&part, entry)? {
            fs::remove_file(&part)?;
            return Err(Error::Hash);
        }
        promote(&part, target)
    }
}

fn promote(part: &Path, target: &Path) -> Result<(), Error> {
    // The cache lock ensures there is no concurrent replacement of this hash.
    if regular_size(target)
        .map_err(|_| Error::UnsafePath)?
        .is_some()
    {
        fs::remove_file(target)?;
    }
    fs::rename(part, target)?;
    Ok(())
}
