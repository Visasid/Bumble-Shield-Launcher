use super::*;

// A complete, independent snapshot keeps the previous version playable on rollback.
#[derive(PartialEq)]
struct Stamp {
    size: u64,
    modified: std::time::SystemTime,
    directory: bool,
}
type Tree = HashMap<PathBuf, Stamp>;

pub(super) struct Patch {
    original: PathBuf,
    tree: Tree,
    omit: HashSet<PathBuf>,
    pub(super) keep: HashSet<String>,
}

fn scan(root: &Path, cancel: &AtomicBool) -> Result<Tree, Error> {
    let mut tree = Tree::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(dir) = stack.pop() {
        real_directory(&root.join(&dir))?;
        for child in fs::read_dir(root.join(&dir))? {
            check_cancel(cancel)?;
            let child = child?;
            let path = dir.join(child.file_name());
            let meta = child.path().symlink_metadata()?;
            if unsafe_metadata(&meta)
                || !(meta.is_file() || meta.is_dir())
                || path.components().count() > 100
                || tree.len() >= 500_000
            {
                return Err(Error::UnsafePath);
            }
            if meta.is_dir() {
                stack.push(path.clone())
            }
            tree.insert(
                path,
                Stamp {
                    size: meta.len(),
                    modified: meta.modified()?,
                    directory: meta.is_dir(),
                },
            );
        }
    }
    Ok(tree)
}

impl Distributor {
    pub async fn prepare_patch(
        &self,
        plan: &mut Plan,
        release: &mut Release,
        cancel: &AtomicBool,
    ) -> Result<(), Error> {
        let Some(binding) = &plan.target.previous else {
            return Ok(());
        };
        let Some(known) = &binding.managed_release else {
            return Ok(());
        };
        let next = plan.release.manifest();
        if plan.summary.adopt
            || !plan.target.source_matches_components
            || binding.instance_path.parent() != Some(&plan.target.root)
            || plan.target.source_game_dir.as_ref()
                != Some(&binding.instance_path.join("minecraft"))
            || known.pack_id != next.pack_id
            || known.sequence >= next.sequence
            || !manifest::is_hash(&known.manifest_hash)
        {
            return Ok(());
        }
        let variant = if binding.variant == Variant::Lite {
            "lite"
        } else {
            "standard"
        };
        let url = format!(
            "/api/v1/manifests/{}/{variant}/{}.json",
            binding.release_id, known.manifest_hash
        );
        release.id = binding.release_id;
        if binding.variant == Variant::Lite {
            release.lite_manifest_url = Some(url)
        } else {
            release.manifest_url = Some(url)
        }
        let old = match self.manifest(release, binding.variant).await {
            Ok(old)
                if old.manifest.pack_id == known.pack_id
                    && old.manifest.sequence == known.sequence =>
            {
                old
            }
            Err(Error::Signature) => return Err(Error::Signature),
            _ => return Ok(()),
        };
        self.merge(plan, old.manifest(), cancel)
    }

    fn merge(
        &self,
        plan: &mut Plan,
        old: &manifest::Manifest,
        cancel: &AtomicBool,
    ) -> Result<(), Error> {
        let original = plan
            .target
            .previous
            .as_ref()
            .ok_or(Error::ContextChanged)?
            .instance_path
            .clone();
        let tree = scan(&original, cancel)?;
        let mut omit = HashSet::new();
        let mut keep = HashSet::new();
        let new = &plan.release.manifest.files;
        let paths: HashSet<_> = new.iter().map(|f| &f.path).collect();
        let mut removed = 0;
        for file in &old.files {
            check_cancel(cancel)?;
            let path = Path::new("minecraft").join(&file.path);
            if file.policy == Policy::Replace
                && tree.contains_key(&path)
                && matches_hash(&original.join(&path), file)?
            {
                if !paths.contains(&file.path) {
                    removed += 1
                }
                omit.insert(path);
            }
        }
        let mut download = 0;
        let mut seen = HashSet::new();
        let mut bytes = 0;
        for file in new {
            check_cancel(cancel)?;
            let path = Path::new("minecraft").join(&file.path);
            if let Some(stamp) = tree.get(&path) {
                if stamp.directory {
                    return Err(Error::Conflict);
                }
                if file.policy == Policy::InstallIfMissing {
                    keep.insert(file.path.clone());
                    omit.remove(&path);
                    continue;
                }
                if !omit.contains(&path) && !matches_hash(&original.join(&path), file)? {
                    return Err(Error::Conflict);
                }
                omit.insert(path);
            }
            bytes = sum_sizes([bytes, file.size].into_iter())?;
            if seen.insert(&file.sha256)
                && !plan.sources.contains_key(&file.sha256)
                && !matches_hash(&self.cache.join(&file.sha256), file).unwrap_or(false)
            {
                download = sum_sizes([download, file.size].into_iter())?;
            }
        }
        let extra = sum_sizes(
            tree.iter()
                .filter(|(p, s)| !s.directory && !omit.contains(*p))
                .map(|(_, s)| s.size),
        )?;
        plan.summary.install_bytes = sum_sizes([bytes, extra].into_iter())?;
        plan.summary.download_bytes = download;
        plan.summary.side_by_side = false;
        plan.summary.in_place = true;
        plan.summary.removed = removed;
        plan.patch = Some(Patch {
            original,
            tree,
            omit,
            keep,
        });
        Ok(())
    }
}

impl Patch {
    fn unchanged(&self, cancel: &AtomicBool) -> Result<(), Error> {
        if scan(&self.original, cancel)? != self.tree {
            return Err(Error::ContextChanged);
        }
        Ok(())
    }
    pub(super) fn preserve(&self, dest: &Path, cancel: &AtomicBool) -> Result<(), Error> {
        self.unchanged(cancel)?;
        for (relative, stamp) in &self.tree {
            check_cancel(cancel)?;
            if self.omit.contains(relative) {
                continue;
            }
            let to = dest.join(relative);
            if stamp.directory {
                fs::create_dir_all(to)?;
                continue;
            }
            fs::create_dir_all(to.parent().ok_or(Error::UnsafePath)?)?;
            let from = self.original.join(relative);
            let mut parent = from.parent().ok_or(Error::UnsafePath)?;
            while parent != self.original {
                real_directory(parent)?;
                parent = parent.parent().ok_or(Error::UnsafePath)?;
            }
            if regular_size(&from)? != Some(stamp.size) {
                return Err(Error::ContextChanged);
            }
            let mut out = File::create_new(&to).map_err(|_| Error::Conflict)?;
            let mut input = File::open(&from)?.take(stamp.size.saturating_add(1));
            if io::copy(&mut input, &mut out)? != stamp.size {
                return Err(Error::ContextChanged);
            }
            out.sync_all()?;
        }
        self.unchanged(cancel)
    }
}

impl Plan {
    pub fn check_source(&self, cancel: &AtomicBool) -> Result<(), Error> {
        if let Some(p) = &self.patch {
            p.unchanged(cancel)?
        }
        check_cancel(cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::{file, target, verified};
    #[tokio::test]
    async fn update_preserves_personal_data_and_only_retires_intact_owned_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("instances");
        let old = root.join("Bumble-old");
        let game = old.join("minecraft");
        for folder in ["mods", "config", "saves"] {
            fs::create_dir_all(game.join(folder)).unwrap();
        }
        for (name, data) in [
            ("mods/gone.jar", "old"),
            ("mods/custom.jar", "mine"),
            ("mods/personal.jar", "extra"),
            ("config/key", "local"),
            ("saves/world", "world"),
            ("options.txt", "settings"),
        ] {
            fs::write(game.join(name), data).unwrap();
        }
        fs::write(old.join("instance.cfg"), b"JavaPath=mine").unwrap();
        let prior = verified(
            vec![
                file("mods/gone.jar", b"old", Policy::Replace),
                file("mods/custom.jar", b"old", Policy::Replace),
            ],
            1,
        );
        let next = verified(
            vec![
                file("mods/new.jar", b"new", Policy::Replace),
                file("config/key", b"default", Policy::InstallIfMissing),
            ],
            2,
        );
        let cache = temp.path().join("cache");
        fs::create_dir(&cache).unwrap();
        let dist = Distributor::new(cache.clone()).unwrap();
        let mut dest = target(&root);
        dest.source_game_dir = Some(game.clone());
        dest.previous = Some(bumble_prism::Binding {
            channel: prior.manifest.channel,
            variant: Variant::Standard,
            release_id: 1,
            data_dir: temp.path().into(),
            instance_path: old.clone(),
            managed_release: None,
        });
        let cancel = AtomicBool::new(false);
        let mut plan = dist.plan(dest.clone(), next, &cancel).unwrap();
        dist.merge(&mut plan, prior.manifest(), &cancel).unwrap();
        assert_eq!(plan.summary.download_bytes, 3);
        assert_eq!(plan.summary.removed, 1);
        fs::write(cache.join(&plan.release.manifest.files[0].sha256), b"new").unwrap();
        let prepared = dist.install(&plan, "test", &cancel, |_| {}).await.unwrap();
        assert_eq!(
            fs::read(prepared.join("instance.cfg")).unwrap(),
            b"JavaPath=mine"
        );
        let new = prepared.join("minecraft");
        assert!(!new.join("mods/gone.jar").exists());
        assert_eq!(fs::read(new.join("mods/new.jar")).unwrap(), b"new");
        assert!(game.join("mods/gone.jar").exists());
        for name in [
            "mods/custom.jar",
            "mods/personal.jar",
            "config/key",
            "saves/world",
            "options.txt",
        ] {
            assert_eq!(
                fs::read(new.join(name)).unwrap(),
                fs::read(game.join(name)).unwrap()
            );
        }
        fs::write(game.join("saves/world"), "changed world").unwrap();
        assert_eq!(plan.check_source(&cancel), Err(Error::ContextChanged));
        let conflict = verified(
            vec![file("mods/personal.jar", b"remote", Policy::Replace)],
            3,
        );
        let mut plan = dist.plan(dest, conflict, &cancel).unwrap();
        assert_eq!(
            dist.merge(&mut plan, prior.manifest(), &cancel),
            Err(Error::Conflict)
        );
    }
}
