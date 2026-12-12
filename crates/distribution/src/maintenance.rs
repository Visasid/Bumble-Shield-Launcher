use crate::{
    checked_source, lock,
    manifest::{is_hash, Policy},
    matches_hash, real_directory, unsafe_metadata, Error, Verified,
};
use bumble_prism::InstallTarget;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::Path};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    Objects,
    Parts,
    Backgrounds,
    Catalog,
}

#[derive(Default, Debug, Serialize)]
pub struct Usage {
    pub files: usize,
    pub bytes: u64,
}

impl Group {
    pub const ALL: [Group; 4] = [Self::Objects, Self::Parts, Self::Backgrounds, Self::Catalog];

    fn accepts(self, name: &str) -> bool {
        match self {
            Self::Objects => is_hash(name),
            Self::Parts => name.strip_suffix(".part").is_some_and(is_hash),
            Self::Backgrounds => bumble_portal::background::is_background_id(name),
            Self::Catalog => name == "catalog-v1.json",
        }
    }

    pub fn inspect(self, root: &Path) -> Result<Usage, Error> {
        self.scan(root, false)
    }
    pub fn clear(self, root: &Path) -> Result<Usage, Error> {
        self.scan(root, true)
    }

    fn scan(self, root: &Path, remove: bool) -> Result<Usage, Error> {
        let (dir, guard) = match self {
            Self::Objects | Self::Parts => (root.join("pack-objects"), "objects.lock"),
            Self::Backgrounds => (root.join("backgrounds"), ".sync"),
            Self::Catalog => (root.to_owned(), ".catalog.lock"),
        };
        let mut usage = Usage::default();
        for path in [root, dir.as_path()] {
            if matches!(path.symlink_metadata(), Err(e) if e.kind() == io::ErrorKind::NotFound) {
                return Ok(usage);
            }
            real_directory(path)?;
        }
        let _lock = if remove {
            Some(lock(&dir.join(guard))?)
        } else {
            None
        };
        for entry in fs::read_dir(&dir)? {
            let entry = entry?;
            if !entry.file_name().to_str().is_some_and(|s| self.accepts(s)) {
                continue;
            }
            let metadata = entry.path().symlink_metadata()?;
            if !metadata.is_file() || unsafe_metadata(&metadata) {
                continue;
            }
            if remove {
                fs::remove_file(entry.path())?;
            }
            usage.files += 1;
            usage.bytes = usage.bytes.saturating_add(metadata.len());
        }
        Ok(usage)
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Integrity {
    pub files: usize,
    pub changed: usize,
    pub customized: usize,
    pub missing: usize,
    pub components: bool,
}

impl Verified {
    pub fn audit(&self, target: &InstallTarget) -> Result<Integrity, Error> {
        let binding = target.previous.as_ref().ok_or(Error::Unavailable)?;
        if binding.release_id != self.manifest.release_id
            || binding.channel != self.manifest.channel
            || binding.variant != self.manifest.variant_id
            || binding
                .managed_release
                .as_ref()
                .is_some_and(|known| known.manifest_hash != self.digest)
        {
            return Err(Error::ContextChanged);
        }
        let root = target.source_game_dir.as_ref().ok_or(Error::Unavailable)?;
        real_directory(root)?;
        let mut result = Integrity {
            files: self.manifest.files.len(),
            changed: 0,
            customized: 0,
            missing: 0,
            components: target.source_matches_components,
        };
        for entry in &self.manifest.files {
            match checked_source(root, &entry.path) {
                None => result.missing += 1,
                Some(path) if matches_hash(&path, entry)? => (),
                Some(_) if entry.policy == Policy::InstallIfMissing => result.customized += 1,
                Some(_) => result.changed += 1,
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_removes_recognized_files_in_selected_group() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let objects = root.join("pack-objects");
        fs::create_dir(&objects).unwrap();
        let hash = "a".repeat(64);
        let part = objects.join(format!("{hash}.part"));
        fs::write(objects.join(&hash), b"abc").unwrap();
        fs::write(&part, b"partial").unwrap();
        fs::write(objects.join("options.txt"), b"keep").unwrap();
        fs::create_dir(objects.join("f".repeat(64))).unwrap();
        fs::write(root.join("catalog-v1.json"), b"{}").unwrap();
        fs::write(root.join("prism.json"), b"keep").unwrap();
        let backgrounds = root.join("backgrounds");
        fs::create_dir(&backgrounds).unwrap();
        fs::write(
            backgrounds.join("12345678-1234-1234-1234-123456789abc"),
            b"image",
        )
        .unwrap();
        let guard = lock(&objects.join("objects.lock")).unwrap();
        assert_eq!(Group::Objects.clear(root).unwrap_err(), Error::Busy);
        drop(guard);
        assert_eq!(Group::Objects.inspect(root).unwrap().bytes, 3);
        assert_eq!(Group::Objects.clear(root).unwrap().files, 1);
        assert!(part.exists());
        assert_eq!(Group::Parts.clear(root).unwrap().files, 1);
        assert_eq!(Group::Backgrounds.clear(root).unwrap().bytes, 5);
        assert_eq!(Group::Catalog.clear(root).unwrap().files, 1);
        assert!(root.join("prism.json").is_file() && objects.join("options.txt").is_file());
        assert!(objects.join("f".repeat(64)).is_dir());
        assert_eq!(Group::Catalog.clear(root).unwrap().files, 0);
    }

    #[cfg(unix)]
    #[test]
    fn skips_links_and_rejects_redirected_cache() {
        use std::os::unix::fs::symlink;
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let outside = root.join("world");
        fs::create_dir(&outside).unwrap();
        let target = outside.join("a".repeat(64));
        fs::write(&target, b"keep").unwrap();
        symlink(&outside, root.join("pack-objects")).unwrap();
        symlink(&target, root.join("catalog-v1.json")).unwrap();
        assert_eq!(Group::Objects.clear(root).unwrap_err(), Error::UnsafePath);
        assert_eq!(Group::Catalog.clear(root).unwrap().files, 0);
        assert_eq!(fs::read(&target).unwrap(), b"keep");
    }
}
