mod installation;
mod processes;

use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use installation::{install_root, read_limited, scan};
pub use installation::{resolve_executable, Component, Installation, Instance, Overrides};
use processes::JavaProcesses;
use serde::{Deserialize, Serialize};

const LAUNCH_WAIT: Duration = Duration::from_secs(30);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    Regular,
    Eternal,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Variant {
    Standard,
    Lite,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub channel: Channel,
    pub variant: Variant,
    pub release_id: u64,
    pub data_dir: PathBuf,
    pub instance_path: PathBuf,
    #[serde(default)]
    pub managed_release: Option<ManagedRelease>,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ManagedRelease {
    pub pack_id: String,
    pub sequence: u64,
    pub manifest_hash: String,
}

#[derive(Clone, Eq, PartialEq)]
pub struct InstallTarget {
    pub data_dir: PathBuf,
    pub root: PathBuf,
    pub previous: Option<Binding>,
    pub source_game_dir: Option<PathBuf>,
    pub source_matches_components: bool,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    overrides: Overrides,
    bindings: Vec<Binding>,
    rollback: Vec<Binding>,
    pending_backup: Option<Binding>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum GameState {
    LaunchRequested,
    Running,
    NotObserved,
    Unknown,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceStatus {
    #[serde(flatten)]
    instance: Instance,
    game_state: GameState,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    installation: Option<Installation>,
    instances: Vec<InstanceStatus>,
    bindings: Vec<Binding>,
    overrides: Overrides,
    scan_failed: bool,
    rollback: Vec<Binding>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    Storage,
    InvalidPath,
    MissingInstallation,
    MissingInstance,
    InstanceUnavailable,
    ContextChanged,
    AlreadyRunning,
    Spawn,
}

#[derive(Clone, Copy, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Location {
    Executable,
    DataDir,
    InstancesDir,
}

#[derive(Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum Action {
    Choose {
        location: Location,
    },
    ResetLocations,
    OpenPrism,
    ImportZip,
    Launch {
        instance_path: PathBuf,
    },
    OpenFolder {
        instance_path: PathBuf,
    },
    Bind {
        instance_path: PathBuf,
        channel: Channel,
        variant: Variant,
        release_id: u64,
    },
    Unbind {
        channel: Channel,
        variant: Variant,
    },
}

pub struct Manager {
    settings_path: PathBuf,
    launch_requests: HashMap<PathBuf, Instant>,
}

impl Manager {
    pub fn new(settings_path: PathBuf) -> Self {
        Self {
            settings_path,
            launch_requests: HashMap::new(),
        }
    }

    fn load(&self) -> Result<Settings, Error> {
        read_limited(&self.settings_path)
            .map_err(|_| Error::Storage)?
            .map_or(Ok(Settings::default()), |data| {
                let mut settings: Settings =
                    serde_json::from_str(&data).map_err(|_| Error::Storage)?;
                // Until the final atomic settings write the previous tree is authoritative.
                if let Some(old) = settings.pending_backup.take() {
                    if old.instance_path.try_exists().map_err(|_| Error::Storage)? {
                        let row = settings
                            .bindings
                            .iter_mut()
                            .find(|b| same_slot(b, &old))
                            .ok_or(Error::ContextChanged)?;
                        *row = old;
                    }
                }
                Ok(settings)
            })
    }

    fn save(&self, settings: &Settings) -> Result<(), Error> {
        let directory = self.settings_path.parent().ok_or(Error::Storage)?;
        let mut file = tempfile::NamedTempFile::new_in(directory).map_err(|_| Error::Storage)?;
        serde_json::to_writer_pretty(&mut file, settings).map_err(|_| Error::Storage)?;
        file.write_all(b"\n").map_err(|_| Error::Storage)?;
        file.as_file().sync_all().map_err(|_| Error::Storage)?;
        file.persist(&self.settings_path)
            .map_err(|_| Error::Storage)?;
        Ok(())
    }

    pub fn snapshot(&mut self) -> Result<Snapshot, Error> {
        let settings = self.load()?;
        let installation = Installation::discover(&settings.overrides);
        self.launch_requests
            .retain(|_, since| since.elapsed() < LAUNCH_WAIT);
        let mut scan_failed = false;
        let instances = installation.as_ref().map_or_else(Vec::new, |profile| {
            match scan(
                &profile.data_dir,
                settings.overrides.instances_dir.as_deref(),
            ) {
                Ok(instances) => instances,
                Err(_) => {
                    scan_failed = true;
                    Vec::new()
                }
            }
        });
        let observed = if instances.is_empty() {
            JavaProcesses::default()
        } else {
            processes::inspect()
        };
        let instances = instances
            .into_iter()
            .map(|instance| {
                let game_state = self.game_state(&instance, &observed);
                if game_state == GameState::Running {
                    self.launch_requests.remove(&instance.path);
                }
                InstanceStatus {
                    instance,
                    game_state,
                }
            })
            .collect();
        Ok(Snapshot {
            installation,
            instances,
            bindings: settings.bindings,
            overrides: settings.overrides,
            scan_failed,
            rollback: settings.rollback,
        })
    }

    fn update(&self, edit: impl FnOnce(&mut Settings) -> Result<(), Error>) -> Result<(), Error> {
        let directory = self.settings_path.parent().ok_or(Error::Storage)?;
        fs::create_dir_all(directory).map_err(|_| Error::Storage)?;
        let lock = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(self.settings_path.with_extension("lock"))
            .map_err(|_| Error::Storage)?;
        lock.lock().map_err(|_| Error::Storage)?;
        let mut settings = self.load()?;
        edit(&mut settings)?;
        self.save(&settings)
    }

    pub fn choose(&self, location: Location, path: PathBuf) -> Result<(), Error> {
        self.update(|settings| {
            match location {
                Location::Executable => {
                    settings.overrides.executable =
                        Some(resolve_executable(&path).ok_or(Error::InvalidPath)?);
                }
                Location::DataDir => {
                    settings.overrides.data_dir = Some(canonical_dir(&path)?);
                    settings.overrides.instances_dir = None;
                }
                Location::InstancesDir => {
                    settings.overrides.instances_dir = Some(canonical_dir(&path)?)
                }
            }
            Ok(())
        })
    }

    pub fn reset_locations(&self) -> Result<(), Error> {
        self.update(|settings| {
            settings.overrides = Overrides::default();
            Ok(())
        })
    }

    fn installation(settings: &Settings) -> Result<Installation, Error> {
        Installation::discover(&settings.overrides).ok_or(Error::MissingInstallation)
    }

    fn instance(
        settings: &Settings,
        profile: &Installation,
        key: &Path,
    ) -> Result<Instance, Error> {
        scan(
            &profile.data_dir,
            settings.overrides.instances_dir.as_deref(),
        )
        .map_err(|_| Error::InstanceUnavailable)?
        .into_iter()
        .find(|instance| instance.path == key)
        .ok_or(Error::MissingInstance)
    }

    pub fn open_prism(&self) -> Result<(), Error> {
        Self::installation(&self.load()?)?
            .open()
            .map_err(|_| Error::Spawn)
    }

    pub fn import_zip(&self, path: &Path) -> Result<(), Error> {
        let path = dunce::canonicalize(path).map_err(|_| Error::InvalidPath)?;
        if !path.is_file()
            || !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("zip"))
        {
            return Err(Error::InvalidPath);
        }
        Self::installation(&self.load()?)?
            .import(&path)
            .map_err(|_| Error::Spawn)
    }

    pub fn open_folder(&self, key: &Path) -> Result<(), Error> {
        let settings = self.load()?;
        let profile = Self::installation(&settings)?;
        let instance = Self::instance(&settings, &profile, key)?;
        open::that_detached(instance.path).map_err(|_| Error::Spawn)
    }

    pub fn launch(&mut self, key: &Path) -> Result<(), Error> {
        let settings = self.load()?;
        let profile = Self::installation(&settings)?;
        let instance = Self::instance(&settings, &profile, key)?;
        if !instance.launchable {
            return Err(Error::InstanceUnavailable);
        }
        if matches!(
            self.game_state(&instance, &processes::inspect()),
            GameState::Running | GameState::LaunchRequested
        ) {
            return Err(Error::AlreadyRunning);
        }
        profile.launch(&instance.id).map_err(|_| Error::Spawn)?;
        self.launch_requests.insert(instance.path, Instant::now());
        Ok(())
    }

    pub fn bind(
        &self,
        key: &Path,
        channel: Channel,
        variant: Variant,
        release_id: u64,
    ) -> Result<(), Error> {
        self.update(|settings| {
            let profile = Self::installation(settings)?;
            let instance = Self::instance(settings, &profile, key)?;
            if !instance.launchable || release_id == 0 {
                return Err(Error::InstanceUnavailable);
            }
            let data_dir = canonical_dir(&profile.data_dir)?;
            settings.bindings.retain(|binding| {
                (binding.channel != channel || binding.variant != variant)
                    && binding.instance_path != instance.path
            });
            settings.bindings.push(Binding {
                channel,
                variant,
                release_id,
                data_dir,
                instance_path: instance.path,
                managed_release: None,
            });
            Ok(())
        })
    }

    pub fn unbind(&self, channel: Channel, variant: Variant) -> Result<(), Error> {
        self.update(|settings| {
            settings
                .bindings
                .retain(|binding| binding.channel != channel || binding.variant != variant);
            Ok(())
        })
    }

    pub fn install_target(
        &self,
        channel: Channel,
        variant: Variant,
        minecraft: &str,
        loader: (&str, &str),
    ) -> Result<InstallTarget, Error> {
        Self::target(&self.load()?, channel, variant, minecraft, loader)
    }

    fn target(
        settings: &Settings,
        channel: Channel,
        variant: Variant,
        minecraft: &str,
        loader: (&str, &str),
    ) -> Result<InstallTarget, Error> {
        let profile = Self::installation(settings)?;
        let data_dir = canonical_dir(&profile.data_dir)?;
        let root = install_root(&data_dir, settings.overrides.instances_dir.as_deref())
            .map_err(|_| Error::InstanceUnavailable)?;
        let previous = settings
            .bindings
            .iter()
            .find(|binding| {
                binding.channel == channel
                    && binding.variant == variant
                    && binding.data_dir == data_dir
            })
            .cloned();
        let alternate = settings
            .bindings
            .iter()
            .find(|binding| binding.channel == channel && binding.data_dir == data_dir);
        let source = previous
            .as_ref()
            .or(alternate)
            .and_then(|binding| Self::instance(settings, &profile, &binding.instance_path).ok())
            .filter(|instance| instance.launchable);
        let source_matches_components = source.as_ref().is_some_and(|instance| {
            instance.minecraft.as_deref() == Some(minecraft)
                && instance.loaders.len() == 1
                && instance.loaders[0].matches(loader)
        });
        let source_game_dir = source.and_then(|instance| instance.game_dirs.into_iter().next());
        Ok(InstallTarget {
            data_dir,
            root,
            previous,
            source_game_dir,
            source_matches_components,
        })
    }

    pub fn require_idle(&self, expected: &InstallTarget) -> Result<(), Error> {
        let settings = self.load()?;
        let profile = Self::installation(&settings)?;
        let binding = expected.previous.as_ref().ok_or(Error::ContextChanged)?;
        let instance = Self::instance(&settings, &profile, &binding.instance_path)?;
        let observed = processes::inspect();
        if observed.prism || self.game_state(&instance, &observed) != GameState::NotObserved {
            return Err(Error::AlreadyRunning);
        }
        Ok(())
    }

    pub fn publish_patch(
        &self,
        expected: &InstallTarget,
        mut binding: Binding,
    ) -> Result<(), Error> {
        self.update(|settings| {
            let current = Self::target(settings, binding.channel, binding.variant, "", ("", ""))?;
            if current.previous != expected.previous
                || current.root != expected.root
                || current.data_dir != expected.data_dir
            {
                return Err(Error::ContextChanged);
            }
            let mut previous = current.previous.ok_or(Error::ContextChanged)?;
            let original = previous.instance_path.clone();
            let prepared = binding.instance_path.clone();
            if prepared.parent() != Some(&current.root)
                || original.parent() != Some(&current.root)
                || prepared == original
                || previous.managed_release.is_none()
                || binding.managed_release.is_none()
                || !Self::instance(settings, &Self::installation(settings)?, &prepared)?.launchable
            {
                return Err(Error::ContextChanged);
            }
            let backup = prepared.with_extension("backup");
            if backup.symlink_metadata().is_ok() {
                return Err(Error::ContextChanged);
            }
            self.require_idle(expected)?;
            previous.instance_path = backup.clone();
            settings.pending_backup = Some(previous.clone());
            self.save(settings)?;
            fs::rename(&original, &backup).map_err(|_| Error::Storage)?;
            if fs::rename(&prepared, &original).is_err() {
                if !original.exists() {
                    let _ = fs::rename(&backup, &original);
                }
                return Err(Error::Storage);
            }
            binding.instance_path = original;
            settings.pending_backup = None;
            settings.rollback.retain(|b| !same_slot(b, &binding));
            settings.rollback.push(previous);
            settings.bindings.retain(|b| !same_slot(b, &binding));
            settings.bindings.push(binding);
            Ok(())
        })
    }

    pub fn register_managed(
        &self,
        instance_path: &Path,
        expected: &InstallTarget,
        binding: Binding,
    ) -> Result<(), Error> {
        self.update(|settings| {
            let live = Self::target(settings, binding.channel, binding.variant, "", ("", ""))?;
            if live.data_dir != expected.data_dir
                || live.root != expected.root
                || live.previous != expected.previous
            {
                return Err(Error::ContextChanged);
            }
            let profile = Self::installation(settings)?;
            let instance = Self::instance(settings, &profile, instance_path)?;
            if !instance.launchable
                || binding.data_dir != live.data_dir
                || binding.instance_path != instance.path
            {
                return Err(Error::InstanceUnavailable);
            }
            if let Some(previous) = live
                .previous
                .filter(|previous| previous.instance_path != instance_path)
            {
                settings.rollback.retain(|row| !same_slot(row, &binding));
                settings.rollback.push(previous);
            }
            settings
                .bindings
                .retain(|row| !same_slot(row, &binding) && row.instance_path != instance_path);
            settings.bindings.push(binding);
            Ok(())
        })
    }

    pub fn rollback_pack(&self, channel: Channel, variant: Variant) -> Result<(), Error> {
        self.update(|settings| {
            let profile = Self::installation(settings)?;
            let previous = settings
                .rollback
                .iter()
                .find(|row| {
                    row.channel == channel
                        && row.variant == variant
                        && row.data_dir == profile.data_dir
                })
                .cloned()
                .ok_or(Error::MissingInstance)?;
            if !Self::instance(settings, &profile, &previous.instance_path)?.launchable {
                return Err(Error::InstanceUnavailable);
            }
            if settings.bindings.iter().any(|row| {
                !same_slot(row, &previous) && row.instance_path == previous.instance_path
            }) {
                return Err(Error::ContextChanged);
            }
            settings.rollback.retain(|row| !same_slot(row, &previous));
            if let Some(current) = settings
                .bindings
                .iter()
                .find(|row| same_slot(row, &previous))
            {
                settings.rollback.push(current.clone());
            }
            settings.bindings.retain(|row| !same_slot(row, &previous));
            settings.bindings.push(previous);
            Ok(())
        })
    }

    fn game_state(&self, instance: &Instance, observed: &JavaProcesses) -> GameState {
        if instance
            .game_dirs
            .iter()
            .any(|dir| observed.game_dirs.contains(dir))
        {
            GameState::Running
        } else if self
            .launch_requests
            .get(&instance.path)
            .is_some_and(|time| time.elapsed() < LAUNCH_WAIT)
        {
            GameState::LaunchRequested
        } else if observed.inaccessible || instance.game_dirs.is_empty() {
            GameState::Unknown
        } else {
            GameState::NotObserved
        }
    }
}

fn same_slot(left: &Binding, right: &Binding) -> bool {
    left.channel == right.channel && left.variant == right.variant
}

fn canonical_dir(path: &Path) -> Result<PathBuf, Error> {
    let path = dunce::canonicalize(path).map_err(|_| Error::InvalidPath)?;
    if !path.is_dir() || path.to_str().is_none() {
        return Err(Error::InvalidPath);
    }
    Ok(path)
}

#[cfg(test)]
mod tests;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Health {
    connected: bool,
    scan_failed: bool,
    instances: usize,
    launchable: usize,
    broken_bindings: usize,
}

impl Snapshot {
    pub fn health(&self) -> Health {
        let broken_bindings = self
            .bindings
            .iter()
            .filter(|binding| {
                self.installation
                    .as_ref()
                    .is_some_and(|p| p.data_dir == binding.data_dir)
                    && !self.instances.iter().any(|entry| {
                        entry.instance.path == binding.instance_path && entry.instance.launchable
                    })
            })
            .count();
        Health {
            connected: self.installation.is_some(),
            scan_failed: self.scan_failed,
            instances: self.instances.len(),
            launchable: self
                .instances
                .iter()
                .filter(|entry| entry.instance.launchable)
                .count(),
            broken_bindings,
        }
    }
}
