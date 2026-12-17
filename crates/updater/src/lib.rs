use base64::{engine::general_purpose::STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};
use reqwest::{redirect, Client, StatusCode, Url};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::time::Duration;

pub mod portable;
pub const KEY: &str = include_str!("../launcher.pub");
const BASE: &str = "https://github.com/Visasid/Bumble-Shield-Launcher/releases";
pub const LATEST: &str =
    "https://github.com/Visasid/Bumble-Shield-Launcher/releases/latest/download/latest.json";
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Deserialize)]
struct Asset {
    url: String,
    signature: String,
    sha256: String,
    size: u64,
}

#[derive(Serialize)]
pub struct Offer {
    pub version: String,
    pub target: &'static str,
    notes: String,
    size: u64,
    #[serde(skip)]
    pub manifest: Value,
    #[serde(skip)]
    asset: Asset,
}

fn decode(input: &str) -> Result<String> {
    String::from_utf8(STANDARD.decode(input.trim()).map_err(|_| "signature")?)
        .map_err(|_| "signature")
}

fn verify(key: &str, bytes: &[u8], signature: &str, version: &str) -> Result<()> {
    let key = PublicKey::decode(&decode(key)?).map_err(|_| "signature")?;
    let sig = Signature::decode(&decode(signature)?).map_err(|_| "signature")?;
    key.verify(bytes, &sig, false).map_err(|_| "signature")?;
    if sig
        .trusted_comment()
        .split('\t')
        .filter_map(|s| s.strip_prefix("version:"))
        .collect::<Vec<_>>()
        != [version]
    {
        return Err("signature");
    }
    Ok(())
}

fn allowed(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some(
                "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}

async fn fetch(url: &str, limit: u64, mut progress: impl FnMut(u64)) -> Result<Vec<u8>> {
    let client = Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(if limit > 131072 { 240 } else { 20 }))
        .redirect(redirect::Policy::custom(|a| {
            if a.previous().len() < 5 && allowed(a.url()) {
                a.follow()
            } else {
                a.stop()
            }
        }))
        .build()
        .map_err(|_| "network")?;
    let mut response = client.get(url).send().await.map_err(|_| "network")?;
    if url == LATEST && response.status() == StatusCode::NOT_FOUND {
        return Err("empty");
    }
    if response.status() != StatusCode::OK {
        return Err("network");
    }
    if response.content_length().is_some_and(|n| n > limit) {
        return Err("invalid");
    }
    let mut bytes = Vec::new();
    // The artifact limit is its exact signed length. Metadata has small fixed caps.
    bytes
        .try_reserve_exact(limit as usize)
        .map_err(|_| "memory")?;
    let mut reported = 0;
    while let Some(chunk) = response.chunk().await.map_err(|_| "network")? {
        let len = bytes.len() as u64 + chunk.len() as u64;
        if len > limit {
            return Err("invalid");
        }
        bytes.extend_from_slice(&chunk);
        if len - reported >= 262144 || len == limit {
            progress(len);
            reported = len;
        }
    }
    Ok(bytes)
}

fn version(raw: &Value) -> Result<Version> {
    let v = Version::parse(raw["version"].as_str().ok_or("invalid")?).map_err(|_| "invalid")?;
    if !v.pre.is_empty() || !v.build.is_empty() {
        return Err("invalid");
    }
    Ok(v)
}

fn select(raw: Value, target: &'static str, current: &str) -> Result<Option<Offer>> {
    let v = version(&raw)?;
    if v <= Version::parse(current).map_err(|_| "invalid")? {
        return Ok(None);
    }
    let targets: Value =
        serde_json::from_str(include_str!("../targets.json")).map_err(|_| "invalid")?;
    let file = targets[target].as_str().ok_or("unsupported")?;
    let asset: Asset =
        serde_json::from_value(raw["platforms"][target].clone()).map_err(|_| "invalid")?;
    if asset.url != format!("{BASE}/download/v{v}/{file}")
        || !(1..=512 * 1024 * 1024).contains(&asset.size)
        || asset.sha256.len() != 64
        || !asset.sha256.bytes().all(|c| c.is_ascii_hexdigit())
        || asset.signature.is_empty()
    {
        return Err("invalid");
    }
    Ok(Some(Offer {
        version: v.to_string(),
        target,
        notes: raw["notes"]
            .as_str()
            .unwrap_or_default()
            .chars()
            .take(4000)
            .collect(),
        size: asset.size,
        asset,
        manifest: raw,
    }))
}

pub async fn check(target: &'static str, current: &str) -> Result<Option<Offer>> {
    let bytes = match fetch(LATEST, 131072, |_| {}).await {
        Err("empty") => return Ok(None),
        r => r?,
    };
    let raw: Value = serde_json::from_slice(&bytes).map_err(|_| "invalid")?;
    let v = version(&raw)?.to_string();
    let sig = fetch(
        &format!("{BASE}/download/v{v}/latest.json.sig"),
        8192,
        |_| {},
    )
    .await?;
    verify(
        KEY,
        &bytes,
        std::str::from_utf8(&sig).map_err(|_| "signature")?,
        &v,
    )?;
    select(raw, target, current)
}

impl Offer {
    fn validate(&self, bytes: &[u8], key: &str) -> Result<()> {
        if bytes.len() as u64 != self.size
            || format!("{:x}", Sha256::digest(bytes)) != self.asset.sha256
        {
            return Err("invalid");
        }
        verify(key, bytes, &self.asset.signature, &self.version)
    }
    pub async fn download(&self, progress: impl FnMut(u64)) -> Result<Vec<u8>> {
        let bytes = fetch(&self.asset.url, self.size, progress).await?;
        self.validate(&bytes, KEY)?;
        Ok(bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const TEST_KEY: &str = include_str!("../tests/test.key.pub");
    const SIG: &str = include_str!("../tests/data.sig");
    const DATA: &[u8] = b"test artifact\n";
    const TARGET: &str = "windows-x86_64-portable";
    fn manifest() -> Value {
        serde_json::json!({"version":"1.2.3","platforms":{(TARGET):{
            "url":format!("{BASE}/download/v1.2.3/bumble-shield-launcher.exe"),
            "size":DATA.len(),"sha256":format!("{:x}",Sha256::digest(DATA)),"signature":SIG}}})
    }
    #[test]
    fn signed_payload_is_bound_to_version_and_key() {
        let o = select(manifest(), TARGET, "1.0.0").unwrap().unwrap();
        o.validate(DATA, TEST_KEY).unwrap();
        assert!(o.validate(DATA, KEY).is_err());
        assert!(o.validate(b"test artifact!", TEST_KEY).is_err());
        assert!(verify(TEST_KEY, DATA, SIG, "1.2.4").is_err());
        assert!(verify(TEST_KEY, b"changed", SIG, "1.2.3").is_err());
    }
    #[test]
    fn policy() {
        for current in ["1.2.3", "2.0.0"] {
            assert!(select(manifest(), TARGET, current).unwrap().is_none())
        }
        assert!(select(manifest(), "darwin-aarch64", "1.0.0").is_err());
        for (field, value) in [
            ("url", Value::from("https://example.org/file")),
            ("size", Value::from(999999999)),
        ] {
            let mut m = manifest();
            m["platforms"][TARGET][field] = value;
            assert!(select(m, TARGET, "1.0.0").is_err());
        }
        assert!(!allowed(
            &Url::parse("https://github.com.example.org/file").unwrap()
        ));
        assert!(!allowed(&Url::parse("http://github.com/file").unwrap()));
    }
}
