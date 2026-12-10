use std::{
    env,
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use directories::BaseDirs;
use serde::{Deserialize, Serialize};

const FLATPAK_APP: &str = "org.prismlauncher.PrismLauncher";
const MAX_METADATA: u64 = 2 * 1024 * 1024;

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Overrides {
    pub executable: Option<PathBuf>,
    pub data_dir: Option<PathBuf>,
    pub instances_dir: Option<PathBuf>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Installation {
    pub executable: PathBuf,
    pub data_dir: PathBuf,
    pub flatpak: bool,
}

impl Installation {
    pub fn discover(overrides: &Overrides) -> Option<Self> {
        let dirs = BaseDirs::new();
        let standard = dirs
            .as_ref()
            .map(|dirs| dirs.data_dir().join("PrismLauncher"));
        if let Some(path) = overrides.executable.as_ref() {
            let executable = resolve_executable(path)?;
            return native(executable, overrides.data_dir.as_ref(), standard);
        }

        let flatpak = dirs.as_ref().and_then(|dirs| {
            if !cfg!(target_os = "linux") {
                return None;
            }
            let root = dirs.home_dir().join(".var/app").join(FLATPAK_APP);
            let data = root.join("data/PrismLauncher");
            let user_install = dirs.data_dir().join("flatpak/app").join(FLATPAK_APP);
            let system_install = Path::new("/var/lib/flatpak/app").join(FLATPAK_APP);
            if !data.is_dir() && !user_install.is_dir() && !system_install.is_dir() {
                return None;
            }
            Some(Self {
                executable: from_path("flatpak")?,
                data_dir: resolved_data_dir(overrides.data_dir.clone().unwrap_or(data)),
                flatpak: true,
            })
        });

        let installed = native_executable(dirs.as_ref())
            .and_then(|exe| native(exe, overrides.data_dir.as_ref(), standard));
        match (installed, flatpak) {
            (Some(native), Some(flatpak)) if !native.data_dir.is_dir() => Some(flatpak),
            (native, flatpak) => native.or(flatpak),
        }
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.executable);
        if self.flatpak {
            command.args(["run", "--file-forwarding", FLATPAK_APP]);
        }
        command.arg("--dir").arg(&self.data_dir);
        command
    }

    pub fn open(&self) -> io::Result<()> {
        spawn(self.command())
    }

    pub fn launch(&self, id: &str) -> io::Result<()> {
        let mut command = self.command();
        command.arg(format!("--launch={id}"));
        spawn(command)
    }

    pub fn import(&self, archive: &Path) -> io::Result<()> {
        let mut command = self.command();
        command.arg("--import");
        if self.flatpak {
            command.arg("@@").arg(archive).arg("@@");
        } else {
            command.arg(archive);
        }
        spawn(command)
    }
}

fn spawn(mut command: Command) -> io::Result<()> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

fn native(
    executable: PathBuf,
    manual: Option<&PathBuf>,
    standard: Option<PathBuf>,
) -> Option<Installation> {
    let parent = executable.parent()?;
    let win_scoop = cfg!(windows)
        .then(|| BaseDirs::new().map(|dirs| dirs.home_dir().join("scoop/persist/prismlauncher")))
        .flatten()
        .filter(|root| {
            root.join("prismlauncher.cfg").is_file()
                && executable.starts_with(root.ancestors().nth(2).unwrap_or(root))
        });
    let data_dir = manual
        .cloned()
        .or_else(|| {
            let portable = parent.join("UserData");
            portable.is_dir().then_some(portable)
        })
        .or_else(|| {
            (parent.join("portable.txt").is_file() || parent.join("prismlauncher.cfg").is_file())
                .then(|| parent.to_path_buf())
        })
        .or(win_scoop)
        .or(standard)?;
    Some(Installation {
        executable,
        data_dir: resolved_data_dir(data_dir),
        flatpak: false,
    })
}

fn resolved_data_dir(path: PathBuf) -> PathBuf {
    dunce::canonicalize(&path).unwrap_or(path)
}

pub fn resolve_executable(path: &Path) -> Option<PathBuf> {
    let path = if cfg!(target_os = "macos") && path.is_dir() {
        path.join("Contents/MacOS/prismlauncher")
    } else {
        path.to_path_buf()
    };
    let path = dunce::canonicalize(path).ok()?;
    let metadata = path.metadata().ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if metadata.permissions().mode() & 0o111 == 0 {
            return None;
        }
    }
    (path.to_str().is_some() && metadata.is_file()).then_some(path)
}

fn from_path(name: &str) -> Option<PathBuf> {
    env::var_os("PATH")
        .into_iter()
        .flat_map(|path| env::split_paths(&path).collect::<Vec<_>>())
        .filter(|path| path.is_absolute())
        .find_map(|dir| resolve_executable(&dir.join(name)))
}

fn native_executable(dirs: Option<&BaseDirs>) -> Option<PathBuf> {
    let home = dirs.map(BaseDirs::home_dir);
    let mut candidates = Vec::new();
    if cfg!(windows) {
        for var in ["ProgramFiles", "ProgramW6432", "LOCALAPPDATA"] {
            if let Some(root) = env::var_os(var) {
                let root = PathBuf::from(root);
                candidates.push(root.join("PrismLauncher/prismlauncher.exe"));
                candidates.push(root.join("Programs/PrismLauncher/prismlauncher.exe"));
            }
        }
        if let Some(home) = home {
            candidates.push(home.join("scoop/apps/prismlauncher/current/prismlauncher.exe"));
        }
    } else if cfg!(target_os = "macos") {
        candidates.push(PathBuf::from("/Applications/Prism Launcher.app"));
        candidates.push(PathBuf::from("/Applications/PrismLauncher.app"));
        if let Some(home) = home {
            candidates.push(home.join("Applications/Prism Launcher.app"));
            candidates.push(home.join("Applications/PrismLauncher.app"));
        }
    } else {
        candidates.push(PathBuf::from("/usr/bin/prismlauncher"));
        if let Some(home) = home {
            candidates.push(home.join(".local/bin/prismlauncher"));
        }
    }
    candidates
        .into_iter()
        .find_map(|path| resolve_executable(&path))
        .or_else(|| {
            let name = if cfg!(windows) {
                "prismlauncher.exe"
            } else {
                "prismlauncher"
            };
            from_path(name)
        })
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Instance {
    pub id: String,
    pub path: PathBuf,
    pub name: String,
    pub minecraft: Option<String>,
    pub loaders: Vec<Component>,
    pub launchable: bool,
    #[serde(skip)]
    pub game_dirs: Vec<PathBuf>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Component {
    uid: String,
    version: String,
}

impl Component {
    pub(crate) fn matches(&self, loader: (&str, &str)) -> bool {
        (self.uid.as_str(), self.version.as_str()) == loader
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pack {
    format_version: u32,
    components: Vec<Component>,
}

fn configured_roots(data_dir: &Path) -> io::Result<Vec<PathBuf>> {
    let config = read_limited(&data_dir.join("prismlauncher.cfg"))?;
    let settings = config.as_deref().unwrap_or_default();
    let primary = ini_value(settings, "InstanceDir")
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "instances".into());
    let mut locations = vec![data_dir.join(primary)];
    if let Some(paths) = ini_value(settings, "AdditionalInstanceDirs").filter(|s| !s.is_empty()) {
        let paths = serde_json::from_str::<Vec<String>>(&paths).map_err(io::Error::other)?;
        locations.extend(paths.into_iter().map(|path| data_dir.join(path)));
    }
    Ok(locations)
}

pub(crate) fn install_root(data_dir: &Path, requested: Option<&Path>) -> io::Result<PathBuf> {
    let roots = configured_roots(data_dir)?;
    if let Some(requested) = requested {
        let resolved = dunce::canonicalize(requested)?;
        if !roots
            .iter()
            .any(|root| dunce::canonicalize(root).is_ok_and(|path| path == resolved))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "unregistered instance directory",
            ));
        }
        return Ok(resolved);
    }
    dunce::canonicalize(&roots[0])
}

pub(crate) fn scan(data_dir: &Path, override_dir: Option<&Path>) -> io::Result<Vec<Instance>> {
    let mut roots = Vec::new();
    for path in configured_roots(data_dir)? {
        match dunce::canonicalize(&path) {
            Ok(path) if !roots.contains(&path) => roots.push(path),
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    let override_dir = override_dir.map(dunce::canonicalize).transpose()?;
    let mut instances = Vec::new();
    for root in &roots {
        for entry in fs::read_dir(root)? {
            if let Some(instance) = read_instance(entry?, true) {
                instances.push(instance);
            }
        }
    }
    let mut ids = std::collections::HashMap::new();
    for instance in &instances {
        *ids.entry(instance.id.to_lowercase()).or_insert(0usize) += 1;
    }
    for instance in &mut instances {
        if ids[&instance.id.to_lowercase()] > 1 {
            instance.launchable = false;
        }
    }
    if let Some(root) = override_dir {
        if roots.contains(&root) {
            instances.retain(|instance| instance.path.parent() == Some(&root));
        } else {
            instances.clear();
            for entry in fs::read_dir(root)? {
                if let Some(instance) = read_instance(entry?, false) {
                    instances.push(instance);
                }
            }
        }
    }
    instances.sort_by_key(|instance| (instance.name.to_lowercase(), instance.path.clone()));
    Ok(instances)
}

fn read_instance(entry: fs::DirEntry, configured: bool) -> Option<Instance> {
    if entry.file_name().to_str()?.starts_with('.') || !entry.file_type().ok()?.is_dir() {
        return None;
    }
    let id = entry.file_name().into_string().ok()?;
    let path = dunce::canonicalize(entry.path()).ok()?;
    path.to_str()?;
    let config = read_limited(&path.join("instance.cfg")).ok()??;
    let pack = read_limited(&path.join("mmc-pack.json"))
        .ok()
        .flatten()
        .and_then(|body| serde_json::from_str::<Pack>(&body).ok())
        .filter(|pack| pack.format_version == 1);
    let components = pack.map(|pack| pack.components).unwrap_or_default();
    let minecraft = components
        .iter()
        .find(|component| component.uid == "net.minecraft")
        .map(|component| component.version.clone());
    let loaders = components
        .into_iter()
        .filter(|component| {
            matches!(
                component.uid.as_str(),
                "net.minecraftforge"
                    | "net.neoforged"
                    | "net.fabricmc.fabric-loader"
                    | "org.quiltmc.quilt-loader"
                    | "com.mumfrey.liteloader"
            )
        })
        .collect();
    let name = ini_value(&config, "name")
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| id.clone());
    Some(Instance {
        id,
        name,
        game_dirs: ["minecraft", ".minecraft"]
            .into_iter()
            .filter_map(|folder| dunce::canonicalize(path.join(folder)).ok())
            .filter(|folder| folder.is_dir() && folder.parent() == Some(&path))
            .collect(),
        path,
        launchable: configured && minecraft.is_some(),
        minecraft,
        loaders,
    })
}

pub(crate) fn read_limited(path: &Path) -> io::Result<Option<String>> {
    let metadata = match fs::metadata(path) {
        Ok(metadata) => metadata,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    };
    if !metadata.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "not a regular file",
        ));
    }
    let mut body = String::new();
    File::open(path)?
        .take(MAX_METADATA + 1)
        .read_to_string(&mut body)?;
    if body.len() as u64 > MAX_METADATA {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "metadata too large",
        ));
    }
    Ok(Some(body))
}

fn ini_value(body: &str, key: &str) -> Option<String> {
    let mut in_general = true;
    for line in body.trim_start_matches('\u{feff}').lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_general = line == "[General]";
        }
        if !in_general {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        if name.trim() != key {
            continue;
        }

        let value = value.trim();
        let value = value
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or(value);
        let mut decoded = String::new();
        let mut chars = value.chars().peekable();
        while let Some(character) = chars.next() {
            if character == '\\' && matches!(chars.peek(), Some('\\' | '"' | '#')) {
                decoded.push(chars.next().unwrap());
            } else {
                decoded.push(character);
            }
        }
        return Some(decoded);
    }
    None
}
