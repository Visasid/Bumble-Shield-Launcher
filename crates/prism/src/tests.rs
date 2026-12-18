use super::*;
use tempfile::{tempdir, TempDir};

const PACK: &str = r#"{"formatVersion":1,"components":[{"uid":"net.minecraft","version":"1.21.1"},{"uid":"net.neoforged","version":"21.1.216"}]}"#;

fn instance(root: &Path, id: &str) -> PathBuf {
    let path = root.join(id);
    fs::create_dir_all(path.join("minecraft")).unwrap();
    fs::write(path.join("instance.cfg"), "[General]\nname=Сборка Bumble\n").unwrap();
    fs::write(path.join("mmc-pack.json"), PACK).unwrap();
    dunce::canonicalize(path).unwrap()
}

fn fixture() -> (TempDir, PathBuf, PathBuf, Manager) {
    let temporary = tempdir().unwrap();
    let base = temporary.path();
    let executable = base.join("Prism Test.exe");
    fs::write(&executable, "").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    }
    let data = base.join("Данные Prism");
    fs::create_dir_all(&data).unwrap();
    let first = instance(&data.join("instances"), "Bumble Тест");
    let manager = Manager::new(base.join("Bumble/prism.json"));
    manager
        .choose(Location::Executable, executable.clone())
        .unwrap();
    manager.choose(Location::DataDir, data).unwrap();
    (temporary, executable, first, manager)
}

#[test]
fn reads_custom_locations_and_refuses_duplicate_ids() {
    let (temporary, _, first, mut manager) = fixture();
    let data = temporary.path().join("Данные Prism");
    let additional = data.join("Другой каталог");
    let second = instance(&additional, "Bumble Тест");
    fs::write(
        data.join("prismlauncher.cfg"),
        "[General]\nInstanceDir=instances\nAdditionalInstanceDirs=[\"Другой каталог\"]\n",
    )
    .unwrap();
    let snapshot = manager.snapshot().unwrap();
    assert_eq!(snapshot.instances.len(), 2);
    assert!(snapshot
        .instances
        .iter()
        .all(|value| !value.instance.launchable));
    let found = snapshot
        .instances
        .iter()
        .find(|value| value.instance.path == first)
        .unwrap();
    assert_eq!(found.instance.name, "Сборка Bumble");
    assert_eq!(found.instance.minecraft.as_deref(), Some("1.21.1"));
    assert_eq!(found.instance.loaders.len(), 1);
    assert_eq!(manager.launch(&second), Err(Error::InstanceUnavailable));

    let outside = temporary.path().join("Просмотр");
    let other = instance(&outside, "Пример");
    manager.choose(Location::InstancesDir, outside).unwrap();
    let snapshot = manager.snapshot().unwrap();
    assert_eq!(snapshot.instances.len(), 1);
    assert_eq!(snapshot.instances[0].instance.path, other);
    assert!(!snapshot.instances[0].instance.launchable);
}

#[test]
fn preserves_bindings_across_restart_without_editing_instances() {
    let (temporary, _, first, manager) = fixture();
    let other = instance(first.parent().unwrap(), "Lite сборка");
    manager
        .bind(&first, Channel::Regular, Variant::Standard, 8)
        .unwrap();
    manager
        .bind(&other, Channel::Regular, Variant::Lite, 8)
        .unwrap();
    let mut resumed = Manager::new(temporary.path().join("Bumble/prism.json"));
    let snapshot = resumed.snapshot().unwrap();
    assert_eq!(snapshot.bindings.len(), 2);
    assert!(snapshot
        .bindings
        .iter()
        .any(|b| b.instance_path == first && b.release_id == 8));
    resumed.unbind(Channel::Regular, Variant::Lite).unwrap();
    assert_eq!(resumed.snapshot().unwrap().bindings.len(), 1);
    assert_eq!(
        fs::read_to_string(first.join("mmc-pack.json")).unwrap(),
        PACK
    );
    assert_eq!(
        fs::read_to_string(other.join("instance.cfg")).unwrap(),
        "[General]\nname=Сборка Bumble\n"
    );
    assert_eq!(
        resumed.launch(temporary.path()),
        Err(Error::MissingInstance)
    );
}

// A concurrent fork can briefly inherit the writable descriptor for the fake
// Prism script. Linux then refuses to exec it with ETXTBSY.
#[cfg(unix)]
static PROCESS_TEST: std::sync::Mutex<()> = std::sync::Mutex::new(());

#[test]
#[cfg(unix)]
fn dispatches_import_and_launch_as_separate_os_arguments() {
    let _guard = PROCESS_TEST.lock().unwrap();
    let (temporary, executable, first, mut manager) = fixture();
    let argv = temporary.path().join("argv");
    fs::write(&executable, "#!/bin/sh\nprintf '%s\\n' \"$@\" > \"$(dirname \"$0\")/argv-tmp\"\nmv \"$(dirname \"$0\")/argv-tmp\" \"$(dirname \"$0\")/argv\"\n").unwrap();
    let archive = temporary.path().join("ZIP с пробелами.zip");
    fs::write(&archive, "").unwrap();
    manager.import_zip(&archive).unwrap();
    let import = wait_for_args(&argv);
    assert_eq!(import.lines().nth(2), Some("--import"));
    assert_eq!(
        import.lines().nth(3),
        dunce::canonicalize(&archive).unwrap().to_str()
    );
    fs::remove_file(&argv).unwrap();
    manager.launch(&first).unwrap();
    let launch = wait_for_args(&argv);
    assert_eq!(launch.lines().next(), Some("--dir"));
    assert_eq!(
        launch.lines().nth(1),
        dunce::canonicalize(temporary.path().join("Данные Prism"))
            .unwrap()
            .to_str()
    );
    assert_eq!(launch.lines().nth(2), Some("--launch=Bumble Тест"));
    assert_eq!(manager.launch(&first), Err(Error::AlreadyRunning));
}

#[cfg(unix)]
fn wait_for_args(path: &Path) -> String {
    for _ in 0..150 {
        if let Ok(args) = fs::read_to_string(path) {
            return args;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    panic!("Prism fixture did not record CLI arguments");
}

#[test]
#[cfg(target_os = "linux")]
fn observes_a_process_in_the_actual_game_directory() {
    let _guard = PROCESS_TEST.lock().unwrap();
    let (temporary, _, first, mut manager) = fixture();
    let java = temporary.path().join("java");
    std::os::unix::fs::symlink("/bin/sleep", &java).unwrap();
    let mut child = std::process::Command::new(java)
        .arg("10")
        .current_dir(first.join("minecraft"))
        .spawn()
        .unwrap();
    let observed = manager.snapshot().unwrap().instances[0].game_state;
    let duplicate = manager.launch(&first);
    child.kill().unwrap();
    child.wait().unwrap();
    assert_eq!(observed, GameState::Running);
    assert_eq!(duplicate, Err(Error::AlreadyRunning));
    assert_ne!(
        manager.snapshot().unwrap().instances[0].game_state,
        GameState::Running
    );
}

#[test]
fn registers_new_instance_and_rolls_back_binding_without_touching_either_version() {
    let (_temporary, _, first, manager) = fixture();
    manager
        .bind(&first, Channel::Regular, Variant::Standard, 7)
        .unwrap();
    let expected = manager
        .install_target(
            Channel::Regular,
            Variant::Standard,
            "1.21.1",
            ("net.neoforged", "21.1.216"),
        )
        .unwrap();
    let second = instance(first.parent().unwrap(), "Обновление");
    let new = Binding {
        channel: Channel::Regular,
        variant: Variant::Standard,
        release_id: 8,
        data_dir: expected.data_dir.clone(),
        instance_path: second.clone(),
        managed_release: Some(ManagedRelease {
            pack_id: "fixture".into(),
            sequence: 8,
            manifest_hash: "hash".into(),
        }),
    };
    manager
        .register_managed(&second, &expected, new.clone())
        .unwrap();
    assert_eq!(
        manager.register_managed(&second, &expected, new),
        Err(Error::ContextChanged)
    );
    assert_eq!(manager.load().unwrap().bindings[0].instance_path, second);
    manager
        .rollback_pack(Channel::Regular, Variant::Standard)
        .unwrap();
    assert_eq!(manager.load().unwrap().bindings[0].instance_path, first);
    assert_eq!(
        fs::read_to_string(first.join("mmc-pack.json")).unwrap(),
        PACK
    );
    assert_eq!(
        fs::read_to_string(second.join("mmc-pack.json")).unwrap(),
        PACK
    );
}

#[test]
fn interrupted_patch_uses_previous_tree_only_after_move() {
    let (_temporary, _, first, manager) = fixture();
    manager
        .bind(&first, Channel::Regular, Variant::Standard, 7)
        .unwrap();
    let mut settings = manager.load().unwrap();
    let backup = first.with_extension("backup");
    let mut previous = settings.bindings[0].clone();
    previous.instance_path = backup.clone();
    settings.pending_backup = Some(previous);
    manager.save(&settings).unwrap();
    assert_eq!(manager.load().unwrap().bindings[0].instance_path, first);
    fs::rename(&first, &backup).unwrap();
    assert_eq!(manager.load().unwrap().bindings[0].instance_path, backup);
    fs::create_dir(&first).unwrap();
    assert_eq!(manager.load().unwrap().bindings[0].instance_path, backup);
}

#[test]
fn patch_keeps_original_path_and_rolls_back_to_backup() {
    let (_temporary, _, first, manager) = fixture();
    manager
        .bind(&first, Channel::Regular, Variant::Standard, 7)
        .unwrap();
    manager
        .update(|s| {
            s.bindings[0].managed_release = Some(ManagedRelease {
                pack_id: "test".into(),
                sequence: 1,
                manifest_hash: "old".into(),
            });
            Ok(())
        })
        .unwrap();
    let target = manager
        .install_target(
            Channel::Regular,
            Variant::Standard,
            "1.21.1",
            ("net.neoforged", "21.1.216"),
        )
        .unwrap();
    let prepared = instance(&target.root, "Bumble-8-standard-test");
    fs::write(prepared.join("marker"), b"next").unwrap();
    let mut binding = target.previous.clone().unwrap();
    binding.instance_path = prepared;
    binding.release_id = 8;
    binding.managed_release.as_mut().unwrap().sequence = 2;
    manager.publish_patch(&target, binding).unwrap();
    assert!(first.join("marker").is_file());
    let current = manager.load().unwrap();
    assert_eq!(current.bindings[0].instance_path, first);
    assert_eq!(current.bindings[0].release_id, 8);
    manager
        .rollback_pack(Channel::Regular, Variant::Standard)
        .unwrap();
    let prior = manager.load().unwrap();
    assert_eq!(prior.bindings[0].release_id, 7);
    assert!(!prior.bindings[0].instance_path.join("marker").exists());
}
