use std::collections::HashSet;

use base64::{engine::general_purpose::STANDARD, Engine};
use bumble_portal::{Channel as PortalChannel, Release, ORIGIN};
use bumble_prism::{Channel, Variant};
use ed25519_dalek::{pkcs8::DecodePublicKey, Signature, VerifyingKey};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

use crate::Error;

const KEY: &str = include_str!("bumble-ed25519.pem");
const KEY_ID: &str = "ed25519-cf02bfe3b15866a21dde5a694a478260eb000380ade8e1baf05860f63d1c2317";
pub const MAX_FILE: u64 = 8 * 1024 * 1024 * 1024;

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    pub schema_version: u32,
    pub pack_id: String,
    pub channel: Channel,
    pub season_id: Option<String>,
    pub variant_id: Variant,
    pub release_id: u64,
    pub version: Option<String>,
    pub sequence: u64,
    pub minecraft_version: String,
    pub loader: Loader,
    pub files: Vec<FileEntry>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Loader {
    pub uid: String,
    pub version: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct FileEntry {
    pub path: String,
    pub size: u64,
    pub sha256: String,
    pub urls: Vec<String>,
    pub policy: Policy,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq)]
#[serde(rename_all = "kebab-case")]
pub enum Policy {
    Replace,
    InstallIfMissing,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Envelope {
    key_id: String,
    algorithm: String,
    signature: String,
}

pub fn manifest_path(release: &Release, variant: Variant) -> Result<(&str, &str), Error> {
    let (variant_name, link) = match variant {
        Variant::Standard => ("standard", &release.manifest_url),
        Variant::Lite => ("lite", &release.lite_manifest_url),
    };
    let link = link.as_deref().ok_or(Error::Unavailable)?;
    let digest = link
        .strip_prefix(&format!("/api/v1/manifests/{}/{variant_name}/", release.id))
        .and_then(|path| path.strip_suffix(".json"))
        .filter(|value| is_hash(value))
        .ok_or(Error::Manifest)?;
    Ok((link, digest))
}

pub(crate) fn verify_bytes(raw: &[u8], envelope: &[u8], digest: &str) -> Result<Manifest, Error> {
    let envelope: Envelope = serde_json::from_slice(envelope).map_err(|_| Error::Signature)?;
    if envelope.algorithm != "Ed25519" || envelope.key_id != KEY_ID {
        return Err(Error::Signature);
    }
    let decoded = STANDARD
        .decode(&envelope.signature)
        .map_err(|_| Error::Signature)?;
    let signature = Signature::from_slice(&decoded).map_err(|_| Error::Signature)?;
    let key = VerifyingKey::from_public_key_pem(KEY).map_err(|_| Error::Signature)?;
    key.verify_strict(raw, &signature)
        .map_err(|_| Error::Signature)?;
    if hex::encode(Sha256::digest(raw)) != digest {
        return Err(Error::Signature);
    }
    serde_json::from_slice(raw).map_err(|_| Error::Manifest)
}

pub(crate) fn validate(
    manifest: &Manifest,
    release: &Release,
    variant: Variant,
) -> Result<(), Error> {
    let channel = match release.channel {
        PortalChannel::Regular => Channel::Regular,
        PortalChannel::Eternal => Channel::Eternal,
    };
    if manifest.schema_version != 1
        || manifest.pack_id.is_empty()
        || manifest.pack_id.len() > 200
        || manifest.channel != channel
        || manifest.season_id != release.season_id
        || manifest.variant_id != variant
        || manifest.release_id != release.id
        || manifest.release_id == 0
        || manifest.sequence == 0
        || manifest.files.is_empty()
        || manifest.files.len() > 25_000
        || !component_version(&manifest.minecraft_version)
        || !component_version(&manifest.loader.version)
        || !matches!(
            manifest.loader.uid.as_str(),
            "net.neoforged"
                | "net.minecraftforge"
                | "net.fabricmc.fabric-loader"
                | "org.quiltmc.quilt-loader"
        )
    {
        return Err(Error::Manifest);
    }
    let mut keys = HashSet::new();
    let mut folders = std::collections::HashMap::new();
    let mut sizes = std::collections::HashMap::new();
    for file in &manifest.files {
        let key = validate_path(file)?;
        if !is_hash(&file.sha256)
            || file.size > MAX_FILE
            || file.urls.as_slice() != [format!("{ORIGIN}/api/v1/files/sha256/{}", file.sha256)]
            || sizes
                .insert(&file.sha256, file.size)
                .is_some_and(|size| size != file.size)
            || !keys.insert(key)
        {
            return Err(Error::Manifest);
        }
        for (offset, _) in file.path.match_indices('/') {
            let actual = &file.path[..offset];
            if folders
                .insert(fold(actual), actual)
                .is_some_and(|other| other != actual)
            {
                return Err(Error::Manifest);
            }
        }
    }
    if folders.keys().any(|key| keys.contains(key)) {
        return Err(Error::Manifest);
    }
    Ok(())
}

fn component_version(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 100
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-+_".contains(&b))
}

fn fold(path: &str) -> String {
    path.nfkc().flat_map(char::to_uppercase).nfc().collect()
}

fn validate_path(file: &FileEntry) -> Result<String, Error> {
    let mut components = file.path.split('/');
    let root = components.next().ok_or(Error::Manifest)?;
    let permitted = match file.policy {
        Policy::Replace => matches!(root, "mods" | "kubejs" | "tacz"),
        Policy::InstallIfMissing => matches!(root, "config" | "resourcepacks" | "shaderpacks"),
    };
    if !permitted || file.path.len() > 1024 || components.clone().count() == 0 {
        return Err(Error::Manifest);
    }
    for component in components {
        let canonical = fold(component);
        let stem = canonical.split('.').next().unwrap_or("").trim_end();
        if component.is_empty()
            || component.len() > 255
            || component.starts_with('.')
            || component.ends_with([' ', '.'])
            || component
                .chars()
                .any(|c| c.is_control() || "\\:<>\"|?*".contains(c))
            || canonical.chars().any(|c| "\\/:<>\"|?*".contains(c))
            || matches!(stem, "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$")
            || ["COM", "LPT"].iter().any(|prefix| {
                stem.strip_prefix(prefix).is_some_and(|suffix| {
                    suffix.len() == 1 && suffix.bytes().all(|b| b.is_ascii_digit())
                })
            })
        {
            return Err(Error::Manifest);
        }
    }
    Ok(fold(&file.path))
}

pub(crate) fn is_hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
