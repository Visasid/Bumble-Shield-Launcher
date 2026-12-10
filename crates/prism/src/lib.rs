mod installation;
mod processes;

use std::{
    collections::HashMap,
    fs::{self, OpenOptions},
    io::Write,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use installation::{read_limited, scan};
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

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Binding {
    pub channel: Channel,
    pub variant: Variant,
    pub release_id: u64,
    pub data_dir: PathBuf,
    pub instance_path: PathBuf,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
struct Settings {
    overrides: Overrides,
    bindings: Vec<Binding>,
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
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Error {
    Storage,
    InvalidPath,
    MissingInstallation,
    MissingInstance,
    InstanceUnavailable,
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
                serde_json::from_str(&data).map_err(|_| Error::Storage)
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

fn canonical_dir(path: &Path) -> Result<PathBuf, Error> {
    let path = dunce::canonicalize(path).map_err(|_| Error::InvalidPath)?;
    if !path.is_dir() || path.to_str().is_none() {
        return Err(Error::InvalidPath);
    }
    Ok(path)
}

#[cfg(test)]
mod tests;
