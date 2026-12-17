//! The old portable process stays alive until the new WebView acknowledges startup.
use super::Result;
use std::{
    env, fs,
    io::{Read, Write},
    path::Path,
    process::Command,
    thread::sleep,
    time::Duration,
};

const PROBE: &str = "BUMBLE_STARTUP_PROBE";
const PREFIX: &str = ".bumble-update-";
fn valid(name: &str) -> bool {
    name.strip_prefix(PREFIX)
        .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
}

pub fn acknowledge() {
    let Ok(name) = env::var(PROBE) else { return };
    if !valid(&name) {
        return;
    }
    let Ok(exe) = env::current_exe() else { return };
    let Some(parent) = exe.parent() else { return };
    let dir = parent.join(name);
    if !dir.symlink_metadata().is_ok_and(|m| m.is_dir())
        || fs::File::create_new(dir.join("ready")).is_err()
    {
        return;
    }
    std::thread::spawn(move || {
        for _ in 0..300 {
            sleep(Duration::from_millis(100));
            if dir.join("accepted").is_file() && fs::remove_file(dir.join("previous.exe")).is_ok() {
                for file in ["accepted", "ready"] {
                    let _ = fs::remove_file(dir.join(file));
                }
                let _ = fs::remove_dir(dir);
                return;
            }
        }
    });
}

pub fn install(bytes: &[u8]) -> Result<()> {
    let exe = env::current_exe().map_err(|_| "disk")?;
    replace(&exe, bytes, |dir| {
        let Ok(mut child) = Command::new(&exe)
            .env(PROBE, dir.file_name().unwrap())
            .spawn()
        else {
            return false;
        };
        for _ in 0..450 {
            sleep(Duration::from_millis(100));
            if !matches!(child.try_wait(), Ok(None)) {
                return false;
            }
            if dir.join("ready").is_file() {
                return true;
            }
        }
        if child.kill().is_ok() {
            let _ = child.wait();
        }
        false
    })
}

// Verify the on-disk copy without allocating a second full executable.
fn same_file(path: &Path, bytes: &[u8]) -> std::io::Result<bool> {
    let meta = path.symlink_metadata()?;
    if !meta.is_file() || meta.len() != bytes.len() as u64 {
        return Ok(false);
    }
    let mut file = fs::File::open(path)?;
    let mut buffer = [0_u8; 64 * 1024];
    for chunk in bytes.chunks(buffer.len()) {
        let block = &mut buffer[..chunk.len()];
        file.read_exact(block)?;
        if block != chunk {
            return Ok(false);
        }
    }
    Ok(file.read(&mut buffer[..1])? == 0)
}

fn replace(exe: &Path, bytes: &[u8], start: impl FnOnce(&Path) -> bool) -> Result<()> {
    let parent = exe.parent().ok_or("disk")?;
    if !exe.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err("disk");
    }
    let tmp = tempfile::Builder::new()
        .prefix(PREFIX)
        .rand_bytes(16)
        .tempdir_in(parent)
        .map_err(|_| "disk")?;
    let staged = tmp.path().join("next.exe");
    let mut file = fs::File::create_new(&staged).map_err(|_| "disk")?;
    file.write_all(bytes)
        .and_then(|_| file.sync_all())
        .map_err(|_| "disk")?;
    drop(file);
    if !same_file(&staged, bytes).map_err(|_| "disk")? {
        return Err("disk");
    }
    // Never let a temporary directory destructor remove the only working copy.
    let backup = tmp.path().join("previous.exe");
    fs::rename(exe, &backup).map_err(|_| "disk")?;
    let dir = tmp.keep();
    let installed = fs::rename(&staged, exe).is_ok();
    if installed && start(&dir) {
        let _ = fs::File::create_new(dir.join("accepted"));
        return Ok(());
    }
    if installed && !same_file(exe, bytes).map_err(|_| "recovery")? {
        return Err("recovery");
    }
    fs::rename(&backup, exe).map_err(|_| "recovery")?;
    let _ = fs::remove_file(staged);
    let _ = fs::remove_file(dir.join("ready"));
    let _ = fs::remove_dir(dir);
    Err("rollback")
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn check_every_block_and_exact_length() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("copy");
        let mut bytes = vec![7; 131073];
        fs::write(&path, &bytes).unwrap();
        assert!(same_file(&path, &bytes).unwrap());
        assert!(!same_file(&path, &bytes[..131072]).unwrap());
        bytes[131072] = 0;
        assert!(!same_file(&path, &bytes).unwrap());
    }
    #[test]
    fn failed_start_restores_previous_file() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("launcher.exe");
        fs::write(&exe, b"old").unwrap();
        assert_eq!(replace(&exe, b"new", |_| false), Err("rollback"));
        assert_eq!(fs::read(&exe).unwrap(), b"old");
        assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
        replace(&exe, b"new", |p| {
            valid(p.file_name().unwrap().to_str().unwrap())
        })
        .unwrap();
        assert_eq!(fs::read(&exe).unwrap(), b"new");
    }
    #[test]
    fn preserve_backup_on_conflict() {
        let dir = tempfile::tempdir().unwrap();
        let exe = dir.path().join("launcher.exe");
        fs::write(&exe, b"old").unwrap();
        let mut backup = None;
        assert_eq!(
            replace(&exe, b"new", |p| {
                backup = Some(p.join("previous.exe"));
                fs::write(&exe, b"other").unwrap();
                false
            }),
            Err("recovery")
        );
        assert_eq!(fs::read(backup.unwrap()).unwrap(), b"old");
        assert_eq!(fs::read(&exe).unwrap(), b"other");
        assert!(!valid(".bumble-update-../outside"));
        assert_eq!(replace(dir.path(), b"new", |_| true), Err("disk"));
    }
}

#[cfg(test)]
#[test]
fn running_copy_survives_failed_upgrade() {
    const CHILD: &str = "BUMBLE_TEMP_UPDATER_TEST";
    if let Some(dir) = env::var_os(CHILD) {
        let path = env::current_exe().unwrap();
        assert_eq!(
            path.canonicalize().unwrap(),
            Path::new(&dir)
                .join("test-launcher.exe")
                .canonicalize()
                .unwrap()
        );
        let original = fs::read(&path).unwrap();
        assert_eq!(
            replace(&path, b"invalid executable", |_| Command::new(&path)
                .spawn()
                .is_ok()),
            Err("rollback")
        );
        assert_eq!(fs::read(&path).unwrap(), original);
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test-launcher.exe");
    fs::copy(env::current_exe().unwrap(), &path).unwrap();
    assert!(Command::new(path)
        .args(["--exact", "portable::running_copy_survives_failed_upgrade"])
        .env(CHILD, dir.path())
        .status()
        .unwrap()
        .success());
}
