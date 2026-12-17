use super::*;
use bumble_prism::{Binding, Channel};
use manifest::{Loader, Manifest};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

pub(super) fn file(path: &str, bytes: &[u8], policy: Policy) -> FileEntry {
    let sha256 = hex::encode(Sha256::digest(bytes));
    FileEntry {
        path: path.into(),
        size: bytes.len() as u64,
        urls: vec![format!("{ORIGIN}/api/v1/files/sha256/{sha256}")],
        sha256,
        policy,
    }
}

pub(super) fn verified(files: Vec<FileEntry>, id: u64) -> Verified {
    Verified {
        digest: format!("{id:064x}"),
        manifest: Manifest {
            schema_version: 1,
            pack_id: "bumble-test".into(),
            channel: Channel::Regular,
            season_id: None,
            variant_id: Variant::Standard,
            release_id: id,
            sequence: id,
            version: Some(format!("v{id}")),
            minecraft_version: "1.21.1".into(),
            loader: Loader {
                uid: "net.neoforged".into(),
                version: "21.1.266".into(),
            },
            files,
        },
    }
}

fn release() -> Release {
    serde_json::from_value(serde_json::json!({
        "id": 8, "channel": "regular", "title": "Fixture", "filename": "Fixture.zip",
        "sizeBytes": 10, "publishedAt": "2026-11-24T14:26:53Z", "downloadUrl": "/download/8"
    }))
    .unwrap()
}

#[test]
fn rejects_unsafe_paths_duplicate_files_and_conflicting_directories() {
    for path in [
        "../bad",
        "mods/../bad",
        "mods/a\\b.jar",
        "mods/D:file.jar",
        "mods/aux.txt",
        "mods/LPT².dat",
        "mods/example. ",
        "options.txt",
        "saves/player/world",
        "//mods/mod.jar",
    ] {
        let candidate = verified(vec![file(path, b"bytes", Policy::Replace)], 8);
        assert_eq!(
            validate(candidate.manifest(), &release(), Variant::Standard),
            Err(Error::Manifest),
            "{path}"
        );
    }
    for (left, right) in [
        ("mods/Name.jar", "mods/name.jar"),
        ("kubejs/Some/config.js", "kubejs/some/main.js"),
        ("mods/folder", "mods/folder/other.jar"),
        ("mods/déjà.jar", "mods/de\u{301}jà.jar"),
    ] {
        let candidate = verified(
            vec![
                file(left, b"a", Policy::Replace),
                file(right, b"b", Policy::Replace),
            ],
            8,
        );
        assert_eq!(
            validate(candidate.manifest(), &release(), Variant::Standard),
            Err(Error::Manifest)
        );
    }
    let actual_name = verified(
        vec![file(
            "resourcepacks/§f[Example] · v1.zip",
            b"ok",
            Policy::InstallIfMissing,
        )],
        8,
    );
    assert_eq!(
        validate(actual_name.manifest(), &release(), Variant::Standard),
        Ok(())
    );
}

pub(super) fn target(root: &Path) -> InstallTarget {
    InstallTarget {
        data_dir: root.parent().unwrap().into(),
        root: root.into(),
        previous: None,
        source_game_dir: None,
        source_matches_components: false,
    }
}

#[tokio::test]
async fn publishes_new_instance_and_leaves_existing_user_data_and_stale_mods_alone() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("instances");
    let old = root.join("old");
    let game = old.join("minecraft");
    let cache = temp.path().join("cache");
    for path in [
        game.join("mods"),
        game.join("config"),
        game.join("saves"),
        cache.clone(),
    ] {
        fs::create_dir_all(path).unwrap();
    }
    fs::write(game.join("mods/reused.jar"), b"same").unwrap();
    fs::write(game.join("mods/changed.jar"), b"old-mod").unwrap();
    fs::write(game.join("mods/personal.jar"), b"local-extra").unwrap();
    fs::write(game.join("options.txt"), b"personal options").unwrap();
    fs::write(game.join("saves/world"), b"personal world").unwrap();
    fs::write(game.join("config/player.toml"), b"personal config").unwrap();
    fs::write(old.join("instance.cfg"), b"JavaPath=custom-value").unwrap();
    let old_tree = old.join("instance.cfg");
    let mut destination = target(&root);
    destination.previous = Some(Binding {
        channel: Channel::Regular,
        variant: Variant::Standard,
        release_id: 7,
        data_dir: temp.path().into(),
        instance_path: old.clone(),
        managed_release: None,
    });
    destination.source_game_dir = Some(game.clone());
    destination.source_matches_components = true;
    let updated = file("mods/changed.jar", b"new-mod", Policy::Replace);
    let default = file(
        "config/player.toml",
        b"default config",
        Policy::InstallIfMissing,
    );
    let reused = file("mods/reused.jar", b"same", Policy::Replace);
    let distributor = Distributor::new(cache.clone()).unwrap();
    let cancel = AtomicBool::new(false);
    let entries = vec![reused, updated.clone(), default.clone()];
    let missing = distributor
        .plan(destination.clone(), verified(entries.clone(), 8), &cancel)
        .unwrap();
    assert_eq!(
        missing.summary().download_bytes,
        updated.size + default.size
    );
    fs::write(cache.join(&updated.sha256), b"new-mod").unwrap();
    fs::write(cache.join(&default.sha256), b"default config").unwrap();
    let plan = distributor
        .plan(destination, verified(entries, 8), &cancel)
        .unwrap();
    assert!(plan.summary().side_by_side);
    assert_eq!(plan.summary().reuse_files, 1);
    assert_eq!(plan.summary().download_bytes, 0);
    let published = distributor
        .install(&plan, "Fixture", &cancel, |_| {})
        .await
        .unwrap();
    assert_ne!(published, old);
    assert_eq!(
        fs::read(published.join("minecraft/mods/reused.jar")).unwrap(),
        b"same"
    );
    assert_eq!(
        fs::read(published.join("minecraft/mods/changed.jar")).unwrap(),
        b"new-mod"
    );
    assert_eq!(
        fs::read(published.join("minecraft/config/player.toml")).unwrap(),
        b"default config"
    );
    assert_eq!(fs::read(game.join("mods/changed.jar")).unwrap(), b"old-mod");
    assert_eq!(
        fs::read(game.join("mods/personal.jar")).unwrap(),
        b"local-extra"
    );
    assert_eq!(
        fs::read(game.join("saves/world")).unwrap(),
        b"personal world"
    );
    assert_eq!(
        fs::read(game.join("options.txt")).unwrap(),
        b"personal options"
    );
    assert_eq!(
        fs::read(game.join("config/player.toml")).unwrap(),
        b"personal config"
    );
    assert_eq!(fs::read(old_tree).unwrap(), b"JavaPath=custom-value");
    assert!(!published.join("minecraft/saves").exists());
}

#[tokio::test]
async fn cancellation_hides_incomplete_install_and_recovers_abandoned_staging() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("instances");
    let abandoned = root.join(".bumble-staging/instance-crash");
    let unrelated = root.join(".bumble-staging/instance-private");
    let cache = temp.path().join("cache");
    for path in [&abandoned, &unrelated, &cache] {
        fs::create_dir_all(path).unwrap();
    }
    fs::write(abandoned.join(".bumble-transaction"), b"bumble-stage-v1").unwrap();
    let entry = file("mods/test.jar", b"ok", Policy::Replace);
    fs::write(cache.join(&entry.sha256), b"ok").unwrap();
    let distributor = Distributor::new(cache).unwrap();
    let cancel = AtomicBool::new(false);
    let plan = distributor
        .plan(target(&root), verified(vec![entry], 8), &cancel)
        .unwrap();
    let result = distributor
        .install(&plan, "Fixture", &cancel, |_| {
            cancel.store(true, Ordering::Relaxed)
        })
        .await;
    assert_eq!(result, Err(Error::Cancelled));
    assert!(!abandoned.exists());
    assert!(unrelated.is_dir());
    assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
    cancel.store(false, Ordering::Relaxed);
    let path = distributor
        .install(&plan, "Fixture", &cancel, |_| {})
        .await
        .unwrap();
    assert!(path.join("mmc-pack.json").is_file());
}

#[cfg(unix)]
#[test]
fn refuses_symlinks_in_reuse_and_staging() {
    let temp = tempfile::tempdir().unwrap();
    let outside = temp.path().join("outside");
    let game = temp.path().join("minecraft");
    fs::create_dir_all(&outside).unwrap();
    fs::create_dir_all(&game).unwrap();
    fs::write(outside.join("foo.jar"), b"data").unwrap();
    std::os::unix::fs::symlink(&outside, game.join("mods")).unwrap();
    assert!(checked_source(&game, "mods/foo.jar").is_none());
    assert_eq!(real_directory(&game.join("mods")), Err(Error::UnsafePath));
}

#[tokio::test]
async fn resumes_partial_download_and_verifies_full_object() {
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("object");
    fs::write(target.with_extension("part"), b"bumb").unwrap();
    let mut entry = file("mods/example.jar", b"bumble-shield", Policy::Replace);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    entry.urls = vec![format!("http://{}/object", listener.local_addr().unwrap())];
    let etag = entry.sha256.clone();
    let server = tokio::spawn(async move {
        let (mut connection, _) = listener.accept().await.unwrap();
        let request = request(&mut connection).await.to_ascii_lowercase();
        assert!(request.contains("range: bytes=4-"));
        assert!(request.contains(&format!("if-range: \"{etag}\"")));
        let response = format!("HTTP/1.1 206 Partial Content\r\nContent-Length: 9\r\nContent-Range: bytes 4-12/13\r\nETag: \"{etag}\"\r\nConnection: close\r\n\r\nle-shield");
        connection.write_all(response.as_bytes()).await.unwrap();
    });
    let distributor = Distributor::new(temp.path().into()).unwrap();
    distributor
        .download(&entry, &target, &AtomicBool::new(false), |_| {})
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"bumble-shield");
}

async fn request(connection: &mut tokio::net::TcpStream) -> String {
    let mut body = Vec::new();
    let mut buffer = [0; 1024];
    while !body.ends_with(b"\r\n\r\n") {
        let count = connection.read(&mut buffer).await.unwrap();
        assert!(count > 0);
        body.extend_from_slice(&buffer[..count]);
    }
    String::from_utf8(body).unwrap()
}

#[tokio::test]
#[ignore = "requires the public Bumble Shield API"]
async fn validates_live_signed_manifests_and_detects_tampering() {
    let temp = tempfile::tempdir().unwrap();
    let client = bumble_portal::PortalClient::new().unwrap();
    let live = client.releases().await.unwrap();
    let distributor = Distributor::new(temp.path().into()).unwrap();
    assert!(live.regular.is_some() && live.eternal.is_some());
    let mut checked = 0;
    for release in [live.regular, live.eternal].into_iter().flatten() {
        for variant in [Variant::Standard, Variant::Lite] {
            if let Ok((path, hash)) = manifest_path(&release, variant) {
                let manifest = distributor.manifest(&release, variant).await.unwrap();
                assert!(!manifest.manifest().files.is_empty());
                let mut body = distributor.get_small(path, MANIFEST_LIMIT).await.unwrap();
                let signature = distributor
                    .get_small(&format!("{}.sig", path.trim_end_matches(".json")), 4096)
                    .await
                    .unwrap();
                body.push(b'\n');
                assert!(matches!(
                    verify_bytes(&body, &signature, hash),
                    Err(Error::Signature)
                ));
                checked += 1;
            }
        }
    }
    assert!(checked >= 3);
}

#[tokio::test]
async fn a_full_response_replaces_partial_bytes_and_never_publishes_a_broken_hash() {
    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("object");
    fs::write(target.with_extension("part"), b"bad!").unwrap();
    let mut entry = file("mods/example.jar", b"bumble-shield", Policy::Replace);
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    entry.urls = vec![format!("http://{}/object", listener.local_addr().unwrap())];
    let server = tokio::spawn(async move {
        for (index, body) in [b"bumble-broken", b"bumble-shield"].into_iter().enumerate() {
            let (mut connection, _) = listener.accept().await.unwrap();
            let request = request(&mut connection).await.to_ascii_lowercase();
            assert_eq!(request.contains("range: bytes=4-"), index == 0);
            connection
                .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 13\r\nConnection: close\r\n\r\n")
                .await
                .unwrap();
            connection.write_all(body).await.unwrap();
        }
    });
    let distributor = Distributor::new(temp.path().into()).unwrap();
    distributor
        .download(&entry, &target, &AtomicBool::new(false), |_| {})
        .await
        .unwrap();
    server.await.unwrap();
    assert_eq!(fs::read(&target).unwrap(), b"bumble-shield");
}

#[tokio::test]
async fn adoption_preserves_existing_settings_and_rejects_automatic_downgrade() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("instances");
    let old = root.join("original");
    let game = old.join("minecraft");
    fs::create_dir_all(game.join("mods")).unwrap();
    fs::create_dir_all(game.join("config")).unwrap();
    fs::write(game.join("mods/one.jar"), b"same").unwrap();
    fs::write(game.join("config/player.toml"), b"player changes").unwrap();
    let mut destination = target(&root);
    destination.previous = Some(Binding {
        channel: Channel::Regular,
        variant: Variant::Standard,
        release_id: 8,
        data_dir: temp.path().into(),
        instance_path: old.clone(),
        managed_release: None,
    });
    destination.source_game_dir = Some(game.clone());
    destination.source_matches_components = true;
    let files = vec![
        file("mods/one.jar", b"same", Policy::Replace),
        file("config/player.toml", b"default", Policy::InstallIfMissing),
    ];
    let distribution = Distributor::new(temp.path().join("cache")).unwrap();
    let cancel = AtomicBool::new(false);
    let plan = distribution
        .plan(destination.clone(), verified(files.clone(), 8), &cancel)
        .unwrap();
    assert!(plan.summary().adopt);
    assert_eq!(
        distribution
            .install(&plan, "Fixture", &cancel, |_| {})
            .await
            .unwrap(),
        old
    );
    assert_eq!(
        fs::read(game.join("config/player.toml")).unwrap(),
        b"player changes"
    );

    destination.previous.as_mut().unwrap().managed_release = Some(bumble_prism::ManagedRelease {
        pack_id: "bumble-test".into(),
        sequence: 8,
        manifest_hash: "fixture".into(),
    });
    assert!(matches!(
        distribution.plan(destination, verified(files, 7), &cancel),
        Err(Error::Downgrade)
    ));
}

#[test]
fn audit_distinguishes_custom_settings_from_damage_and_preserves_every_file() {
    let dir = tempfile::tempdir().unwrap();
    let game = dir.path().join("game");
    fs::create_dir_all(game.join("mods")).unwrap();
    fs::create_dir_all(game.join("config")).unwrap();
    fs::write(game.join("mods/a.jar"), b"bad").unwrap();
    fs::write(game.join("config/local.toml"), b"user").unwrap();
    let mut local = target(dir.path());
    local.source_game_dir = Some(game.clone());
    local.source_matches_components = true;
    local.previous = Some(Binding {
        channel: Channel::Regular,
        variant: Variant::Standard,
        release_id: 8,
        data_dir: dir.path().into(),
        instance_path: dir.path().into(),
        managed_release: None,
    });
    let release = verified(
        vec![
            file("mods/a.jar", b"new", Policy::Replace),
            file("mods/b.jar", b"other", Policy::Replace),
            file("config/local.toml", b"seed", Policy::InstallIfMissing),
        ],
        8,
    );
    let status = release.audit(&local).unwrap();
    assert_eq!(
        (
            status.files,
            status.changed,
            status.customized,
            status.missing
        ),
        (3, 1, 1, 1)
    );
    assert_eq!(fs::read(game.join("config/local.toml")).unwrap(), b"user");
    assert_eq!(fs::read(game.join("mods/a.jar")).unwrap(), b"bad");
    assert!(!game.join("mods/b.jar").exists());
    local.previous.as_mut().unwrap().release_id = 7;
    assert_eq!(release.audit(&local).unwrap_err(), Error::ContextChanged);
}

#[tokio::test]
#[ignore = "downloads SMP v2 (~301 MB) and needs the two published manifests"]
async fn smp_v2_to_v3_and_rollback() {
    use bumble_prism::{Location, ManagedRelease, Manager};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let data = root.join("Prism");
    fs::create_dir_all(data.join("instances")).unwrap();
    let settings = root.join("prism.json");
    let manager = Manager::new(settings.clone());
    // Discovery only. Neither Minecraft nor any downloaded jar is executed.
    manager
        .choose(Location::Executable, std::env::current_exe().unwrap())
        .unwrap();
    manager.choose(Location::DataDir, data).unwrap();
    let cancel = AtomicBool::new(false);
    let mut previous = None;
    for (id, hash) in [
        (
            4,
            "b675436bba3b47a543fdcb3e6b24d31d7873385e2d22f019d28682e1cd3d26a9",
        ),
        (
            9,
            "b40334f580d9023e14e1239664373f699542ac85ed10ae9fad9e94f81a7a2c05",
        ),
    ] {
        let cache = root.join(format!("cache-{id}"));
        let dist = Distributor::new(cache.clone()).unwrap();
        let mut r = release();
        r.channel = bumble_portal::Channel::Eternal;
        r.season_id = Some("eternal".into());
        r.id = id;
        r.manifest_url = Some(format!("/api/v1/manifests/{id}/standard/{hash}.json"));
        let verified = dist.manifest(&r, Variant::Standard).await.unwrap();
        let m = verified.manifest();
        if id == 4 {
            if let Some(seed) = std::env::var_os("BS_TEST_SEED") {
                fs::create_dir(&cache).unwrap();
                for f in &m.files {
                    let path = Path::new(&seed).join(&f.sha256);
                    if matches_hash(&path, f).unwrap_or(false) {
                        fs::copy(path, cache.join(&f.sha256)).unwrap();
                    }
                }
            }
        }
        let target = manager
            .install_target(
                m.channel,
                m.variant_id,
                &m.minecraft_version,
                (&m.loader.uid, &m.loader.version),
            )
            .unwrap();
        let mut plan = dist.plan(target, verified, &cancel).unwrap();
        dist.prepare_patch(&mut plan, &mut r, &cancel)
            .await
            .unwrap();
        eprintln!("SMP #{id} {:?}", plan.summary());
        if id == 9 {
            assert!(plan.summary.in_place);
            assert_eq!(
                (
                    plan.summary.download_bytes,
                    plan.summary.removed,
                    plan.summary.reuse_files
                ),
                (0, 1, 67)
            );
            manager.require_idle(&plan.target).unwrap();
        }
        let mut network = 0;
        let path = dist
            .install(&plan, "SMP", &cancel, |p| network = p.network_bytes)
            .await
            .unwrap();
        let m = plan.release.manifest();
        for f in &m.files {
            assert!(matches_hash(&path.join("minecraft").join(&f.path), f).unwrap());
        }
        let binding = Binding {
            channel: m.channel,
            variant: m.variant_id,
            release_id: id,
            data_dir: plan.target.data_dir.clone(),
            instance_path: path.clone(),
            managed_release: Some(ManagedRelease {
                pack_id: m.pack_id.clone(),
                sequence: m.sequence,
                manifest_hash: hash.into(),
            }),
        };
        let personal = [
            "saves/world/level.dat",
            "config/player.toml",
            "mods/extra.jar",
            "options.txt",
        ];
        let obsolete = "minecraft/mods/litematica-fabric-26.3-0.29.1.jar";
        if id == 4 {
            manager
                .register_managed(&path, &plan.target, binding)
                .unwrap();
            for f in personal {
                let file = path.join("minecraft").join(f);
                fs::create_dir_all(file.parent().unwrap()).unwrap();
                fs::File::create_new(file)
                    .unwrap()
                    .write_all(b"test")
                    .unwrap();
            }
            assert!(path.join(obsolete).exists());
            previous = Some(path);
        } else {
            assert_eq!(network, 0);
            plan.check_source(&cancel).unwrap();
            manager.publish_patch(&plan.target, binding).unwrap();
            let path = previous.as_ref().unwrap();
            assert!(!path.join(obsolete).exists());
            for f in personal {
                assert_eq!(fs::read(path.join("minecraft").join(f)).unwrap(), b"test");
            }
            let after_restart = Manager::new(settings.clone());
            after_restart
                .rollback_pack(m.channel, m.variant_id)
                .unwrap();
            let restored = after_restart
                .install_target(
                    m.channel,
                    m.variant_id,
                    &m.minecraft_version,
                    (&m.loader.uid, &m.loader.version),
                )
                .unwrap()
                .previous
                .unwrap();
            assert_eq!(restored.release_id, 4);
            assert!(restored.instance_path.join(obsolete).is_file());
        }
    }
}
