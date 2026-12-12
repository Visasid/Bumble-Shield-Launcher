mod download;
pub mod maintenance;
mod manifest;
mod patch;

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io::{self, BufReader, Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};

use bumble_portal::{Release, ORIGIN};
use bumble_prism::{InstallTarget, Variant};
use manifest::{manifest_path, validate, verify_bytes, FileEntry, Policy};
use reqwest::Client;
use serde::Serialize;
use sha2::{Digest, Sha256};

const MANIFEST_LIMIT: usize = 8 * 1024 * 1024;
const CACHE_MARGIN: u64 = 64 * 1024 * 1024;

#[derive(Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    Unavailable,
    Manifest,
    Signature,
    Network,
    Hash,
    Storage,
    UnsafePath,
    Space,
    Busy,
    Cancelled,
    Downgrade,
    Conflict,
    ContextChanged,
}

impl From<io::Error> for Error {
    fn from(error: io::Error) -> Self {
        if error.kind() == io::ErrorKind::StorageFull {
            Self::Space
        } else {
            Self::Storage
        }
    }
}

pub struct Verified {
    manifest: manifest::Manifest,
    digest: String,
}

impl Verified {
    pub fn manifest(&self) -> &manifest::Manifest {
        &self.manifest
    }
    pub fn digest(&self) -> &str {
        &self.digest
    }
}

#[derive(Clone)]
pub struct Distributor {
    http: Client,
    cache: PathBuf,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Summary {
    pub download_bytes: u64,
    pub install_bytes: u64,
    pub reuse_files: usize,
    pub files: usize,
    pub adopt: bool,
    pub in_place: bool,
    pub removed: usize,
    pub side_by_side: bool,
    pub minecraft: String,
    pub loader: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub stage: &'static str,
    pub files_done: usize,
    pub files: usize,
    pub network_bytes: u64,
    pub download_bytes: u64,
}

pub struct Plan {
    pub target: InstallTarget,
    pub release: Verified,
    sources: HashMap<String, PathBuf>,
    summary: Summary,
    patch: Option<patch::Patch>,
}

impl Plan {
    pub fn summary(&self) -> &Summary {
        &self.summary
    }
}

impl Distributor {
    pub fn new(cache: PathBuf) -> Result<Self, Error> {
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(Duration::from_secs(8))
            .read_timeout(Duration::from_secs(20))
            .user_agent("BumbleShieldLauncher")
            .build()
            .map_err(|_| Error::Network)?;
        Ok(Self { http, cache })
    }

    pub async fn manifest(&self, release: &Release, variant: Variant) -> Result<Verified, Error> {
        let (path, digest) = manifest_path(release, variant)?;
        let signature = format!("{}.sig", path.trim_end_matches(".json"));
        let (body, envelope) = tokio::try_join!(
            self.get_small(path, MANIFEST_LIMIT),
            self.get_small(&signature, 4096),
        )?;
        let manifest = verify_bytes(&body, &envelope, digest)?;
        validate(&manifest, release, variant)?;
        Ok(Verified {
            manifest,
            digest: digest.into(),
        })
    }

    async fn get_small(&self, path: &str, maximum: usize) -> Result<Vec<u8>, Error> {
        let mut response = self
            .http
            .get(format!("{ORIGIN}{path}"))
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|_| Error::Network)?;
        if !response.status().is_success() {
            return Err(Error::Network);
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Error::Network)? {
            if bytes.len() + chunk.len() > maximum {
                return Err(Error::Manifest);
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    pub fn plan(
        &self,
        target: InstallTarget,
        release: Verified,
        cancel: &AtomicBool,
    ) -> Result<Plan, Error> {
        let manifest = release.manifest();
        if target
            .previous
            .as_ref()
            .and_then(|b| b.managed_release.as_ref())
            .is_some_and(|previous| {
                previous.pack_id == manifest.pack_id && previous.sequence > manifest.sequence
            })
        {
            return Err(Error::Downgrade);
        }
        let mut sources = HashMap::new();
        let mut reused = 0;
        let mut may_adopt = target.source_matches_components
            && target.previous.as_ref().is_some_and(|binding| {
                binding.release_id == manifest.release_id
                    && binding
                        .managed_release
                        .as_ref()
                        .is_none_or(|known| known.manifest_hash == release.digest)
            });
        for entry in &manifest.files {
            check_cancel(cancel)?;
            let local = target
                .source_game_dir
                .as_ref()
                .and_then(|root| checked_source(root, &entry.path));
            let same = local
                .as_ref()
                .is_some_and(|path| matches_hash(path, entry).unwrap_or(false));
            if same {
                reused += 1;
                if let Some(path) = local.as_ref() {
                    sources.insert(entry.sha256.clone(), path.clone());
                }
            }
            may_adopt &= same || (entry.policy == Policy::InstallIfMissing && local.is_some());
        }
        let install_bytes = sum_sizes(manifest.files.iter().map(|entry| entry.size))?;
        let mut checked = HashSet::new();
        let mut download_bytes = 0;
        for entry in &manifest.files {
            check_cancel(cancel)?;
            if checked.insert(&entry.sha256)
                && !sources.contains_key(&entry.sha256)
                && !matches_hash(&self.cache.join(&entry.sha256), entry).unwrap_or(false)
            {
                download_bytes = sum_sizes([download_bytes, entry.size].into_iter())?;
            }
        }
        let summary = Summary {
            download_bytes: if may_adopt { 0 } else { download_bytes },
            install_bytes: if may_adopt { 0 } else { install_bytes },
            reuse_files: reused,
            files: manifest.files.len(),
            adopt: may_adopt,
            in_place: false,
            removed: 0,
            side_by_side: target.source_game_dir.is_some() && !may_adopt,
            minecraft: manifest.minecraft_version.clone(),
            loader: manifest.loader.version.clone(),
        };
        Ok(Plan {
            target,
            release,
            patch: None,
            sources,
            summary,
        })
    }

    pub async fn install(
        &self,
        plan: &Plan,
        title: &str,
        cancel: &AtomicBool,
        mut notify: impl FnMut(Progress),
    ) -> Result<PathBuf, Error> {
        check_cancel(cancel)?;
        if plan.summary.adopt {
            let current = self.plan(
                plan.target.clone(),
                Verified {
                    manifest: plan.release.manifest.clone(),
                    digest: plan.release.digest.clone(),
                },
                cancel,
            )?;
            return if current.summary.adopt {
                Ok(plan
                    .target
                    .previous
                    .as_ref()
                    .ok_or(Error::ContextChanged)?
                    .instance_path
                    .clone())
            } else {
                Err(Error::ContextChanged)
            };
        }

        // The current instance stays playable while a complete new one is staged.
        fs::create_dir_all(&self.cache)?;
        real_directory(&self.cache)?;
        let _cache_lock = lock(&self.cache.join("objects.lock"))?;
        real_directory(&plan.target.root)?;
        let staging = plan.target.root.join(".bumble-staging");
        match fs::create_dir(&staging) {
            Ok(()) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error.into()),
        }
        real_directory(&staging)?;
        let _prism_lock = lock(&staging.join("publish.lock"))?;
        cleanup_staging(&staging)?;
        // Including staged bytes on the cache volume is conservative on separate volumes.
        let needed = sum_sizes(
            [
                plan.summary.install_bytes,
                plan.summary.download_bytes,
                CACHE_MARGIN,
            ]
            .into_iter(),
        )?;
        if fs2::available_space(&staging)? < needed || fs2::available_space(&self.cache)? < needed {
            return Err(Error::Space);
        }
        let staged = tempfile::Builder::new()
            .prefix("instance-")
            .tempdir_in(&staging)?;
        sync_file(
            &staged.path().join(".bumble-transaction"),
            b"bumble-stage-v1",
        )?;
        let game = staged.path().join("minecraft");
        fs::create_dir(&game)?;
        let mut delivered = 0;
        let manifest = plan.release.manifest();
        let progress = |stage, files_done, network_bytes| Progress {
            stage,
            files_done,
            files: manifest.files.len(),
            network_bytes,
            download_bytes: plan.summary.download_bytes,
        };
        for (index, entry) in manifest.files.iter().enumerate() {
            check_cancel(cancel)?;
            if plan
                .patch
                .as_ref()
                .is_some_and(|p| p.keep.contains(&entry.path))
            {
                notify(progress("preparing", index + 1, delivered));
                continue;
            }
            let destination = game.join(&entry.path);
            let folder = destination.parent().ok_or(Error::Manifest)?;
            fs::create_dir_all(folder)?;
            let local = plan.sources.get(&entry.sha256).filter(|path| {
                plan.target.source_game_dir.as_ref().is_some_and(|root| {
                    path.strip_prefix(root)
                        .ok()
                        .and_then(|relative| relative.to_str())
                        .and_then(|relative| checked_source(root, relative))
                        .as_ref()
                        == Some(path)
                })
            });
            let cached = self.cache.join(&entry.sha256);
            let source = if let Some(local) = local {
                if copy_verified(local, &destination, entry).is_ok() {
                    notify(progress("preparing", index + 1, delivered));
                    continue;
                }
                &cached
            } else {
                &cached
            };
            if !matches_hash(source, entry).unwrap_or(false) {
                self.download(entry, source, cancel, |bytes| {
                    delivered += bytes;
                    notify(progress("downloading", index, delivered));
                })
                .await?;
            }
            copy_verified(source, &destination, entry)?;
            notify(progress("preparing", index + 1, delivered));
        }
        check_cancel(cancel)?;
        if let Some(patch) = &plan.patch {
            patch.preserve(staged.path(), cancel)?
        } else {
            write_prism(staged.path(), plan, title)?;
        }
        sync_tree(staged.path())?;
        check_cancel(cancel)?;
        notify(progress("publishing", manifest.files.len(), delivered));
        let variant = if manifest.variant_id == Variant::Lite {
            "lite"
        } else {
            "standard"
        };
        let suffix = staged
            .path()
            .file_name()
            .and_then(|name| name.to_str())
            .and_then(|name| name.strip_prefix("instance-"))
            .ok_or(Error::Storage)?;
        let name = format!("Bumble-{}-{variant}-{suffix}", manifest.release_id);
        let final_path = plan.target.root.join(name);
        if final_path.symlink_metadata().is_ok() {
            return Err(Error::ContextChanged);
        }
        fs::rename(staged.path(), &final_path)?;
        let _ = fs::remove_file(final_path.join(".bumble-transaction"));
        sync_directory(&plan.target.root)?;
        Ok(dunce::canonicalize(final_path)?)
    }
}

fn sum_sizes(mut sizes: impl Iterator<Item = u64>) -> Result<u64, Error> {
    sizes.try_fold(0u64, |sum, size| {
        sum.checked_add(size).ok_or(Error::Manifest)
    })
}

pub(crate) fn check_cancel(cancel: &AtomicBool) -> Result<(), Error> {
    if cancel.load(Ordering::Relaxed) {
        Err(Error::Cancelled)
    } else {
        Ok(())
    }
}

fn unsafe_metadata(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return true;
        }
    }
    metadata.file_type().is_symlink()
}

fn real_directory(path: &Path) -> Result<(), Error> {
    let metadata = path.symlink_metadata()?;
    if !metadata.is_dir() || unsafe_metadata(&metadata) {
        return Err(Error::UnsafePath);
    }
    Ok(())
}

pub(crate) fn regular_size(path: &Path) -> io::Result<Option<u64>> {
    match path.symlink_metadata() {
        Ok(metadata) if metadata.is_file() && !unsafe_metadata(&metadata) => {
            Ok(Some(metadata.len()))
        }
        Ok(_) => Err(io::Error::new(io::ErrorKind::InvalidData, "unsafe file")),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error),
    }
}

fn checked_source(root: &Path, relative: &str) -> Option<PathBuf> {
    real_directory(root).ok()?;
    let path = root.join(relative);
    let mut parent = path.parent()?;
    while parent != root {
        real_directory(parent).ok()?;
        parent = parent.parent()?;
    }
    regular_size(&path).ok()??;
    Some(path)
}

pub(crate) fn matches_hash(path: &Path, entry: &FileEntry) -> io::Result<bool> {
    if regular_size(path)? != Some(entry.size) {
        return Ok(false);
    }
    let mut hash = Sha256::new();
    let input = BufReader::new(File::open(path)?);
    let size = io::copy(&mut input.take(entry.size + 1), &mut hash)?;
    Ok(size == entry.size && hex::encode(hash.finalize()) == entry.sha256)
}

fn copy_verified(source: &Path, target: &Path, entry: &FileEntry) -> Result<(), Error> {
    let mut output = tempfile::NamedTempFile::new_in(target.parent().ok_or(Error::Manifest)?)?;
    if regular_size(source)? != Some(entry.size) {
        return Err(Error::Hash);
    }
    // Bound even a concurrently replaced or growing source.
    let mut input = io::Read::take(File::open(source)?, entry.size + 1);
    let count = io::copy(&mut input, &mut output)?;
    if count != entry.size || !matches_hash(output.path(), entry)? {
        return Err(Error::Hash);
    }
    output.as_file().sync_all()?;
    output
        .persist_noclobber(target)
        .map_err(|error| Error::from(error.error))?;
    Ok(())
}

fn lock(path: &Path) -> Result<File, Error> {
    regular_size(path).map_err(|_| Error::UnsafePath)?;
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)?;
    file.try_lock().map_err(|_| Error::Busy)?;
    Ok(file)
}

fn cleanup_staging(staging: &Path) -> Result<(), Error> {
    for entry in fs::read_dir(staging)? {
        let entry = entry?;
        if entry
            .file_name()
            .to_str()
            .is_some_and(|name| name.starts_with("instance-"))
            && entry.file_type()?.is_dir()
            && !unsafe_metadata(&entry.metadata()?)
            && regular_size(&entry.path().join(".bumble-transaction"))
                .ok()
                .flatten()
                == Some(15)
            && fs::read(entry.path().join(".bumble-transaction"))
                .is_ok_and(|marker| marker == b"bumble-stage-v1")
        {
            fs::remove_dir_all(entry.path())?;
        }
    }
    Ok(())
}

fn sync_file(path: &Path, bytes: &[u8]) -> Result<(), Error> {
    let mut file = OpenOptions::new().write(true).create_new(true).open(path)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    Ok(())
}

fn sync_tree(path: &Path) -> Result<(), Error> {
    for entry in fs::read_dir(path)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() {
            sync_tree(&entry.path())?;
        }
    }
    sync_directory(path)
}

fn sync_directory(_path: &Path) -> Result<(), Error> {
    #[cfg(unix)]
    File::open(_path)?.sync_all()?;
    Ok(())
}

fn write_prism(root: &Path, plan: &Plan, title: &str) -> Result<(), Error> {
    let manifest = plan.release.manifest();
    let config = serde_json::json!({
        "formatVersion": 1,
        "components": [
            {"uid": "net.minecraft", "version": manifest.minecraft_version, "important": true},
            {"uid": manifest.loader.uid, "version": manifest.loader.version}
        ]
    });
    let mut display: String = title
        .chars()
        .filter(|c| c.is_alphanumeric() || " .-_".contains(*c))
        .take(90)
        .collect();
    if display.trim().is_empty() {
        display = "Bumble Shield".into();
    }
    if let Some(version) = &manifest.version {
        let version: String = version
            .chars()
            .filter(|c| c.is_alphanumeric() || ".-_".contains(*c))
            .take(25)
            .collect();
        if !version.is_empty() {
            display.push_str(&format!(" {version}"));
        }
    }
    if manifest.variant_id == Variant::Lite {
        display.push_str(" Lite");
    }
    let body = format!("[General]\nname={display}\nInstanceType=OneSix\n");
    sync_file(
        &root.join("mmc-pack.json"),
        &serde_json::to_vec_pretty(&config).map_err(|_| Error::Manifest)?,
    )?;
    sync_file(&root.join("instance.cfg"), body.as_bytes())
}

#[cfg(test)]
mod tests;
