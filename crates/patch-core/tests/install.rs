use patch_core::{
    apply_manifest, install_client, plan_client_install, plan_client_install_in_parent,
    plan_manifest, read_state, LauncherRequirements, Operation, PatchManifest, PatchProgressPhase,
    Target,
};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, sync::Arc};
use zip::{write::SimpleFileOptions, ZipArchive, ZipWriter};

fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn fixture(bad_payload: bool) -> (tempfile::TempDir, PatchManifest) {
    let source = tempfile::tempdir().unwrap();
    let bytes = b"new pack defaults";
    let mut zip = ZipWriter::new(fs::File::create(source.path().join("base.zip")).unwrap());
    let index = json!({"schemaVersion":1,"files":{"config/default.txt":if bad_payload {"0".repeat(64)}else{hash(bytes)},"kubejs/script.js":hash(b"script")},"previousFiles":{"mods/old-core.jar":hash(b"old")}});
    for (name, data) in [
        ("migration-index.json", serde_json::to_vec(&index).unwrap()),
        ("files/config/default.txt", bytes.to_vec()),
        ("files/kubejs/script.js", b"script".to_vec()),
    ] {
        zip.start_file(name, SimpleFileOptions::default()).unwrap();
        zip.write_all(&data).unwrap();
    }
    zip.finish().unwrap();
    fs::write(source.path().join("core.jar"), b"core").unwrap();
    let m=serde_json::from_value(json!({"schemaVersion":1,"id":"tfg","name":"TFG","version":"0.13.12-nstut.1","requiredPaths":["mods","config","kubejs","defaultconfigs",".nstut-tfg-base-0.13.12"],"artifacts":[{"id":"base","url":source.path().join("base.zip"),"sha256":hash(&fs::read(source.path().join("base.zip")).unwrap())},{"id":"core","url":source.path().join("core.jar"),"sha256":hash(b"core")}],"operations":[{"type":"migratePack","artifact":"base","sourceFile":"mods/old-core.jar","sourceSha256":hash(b"old"),"targetFile":"mods/core.jar","targetSha256":hash(b"core"),"marker":".nstut-tfg-base-0.13.12","markerContent":"complete\n","targets":["client"]},{"type":"installFile","artifact":"core","destination":"mods/core.jar","targets":["client"]}]})).unwrap();
    (source, m)
}

fn current_base_fixture() -> (tempfile::TempDir, PatchManifest) {
    let (_source, mut manifest) = fixture(false);
    manifest.version = "0.13.15-nstut.5".into();
    manifest
        .required_paths
        .retain(|path| !path.starts_with(".nstut-tfg-base-"));
    manifest
        .required_paths
        .push(".nstut-tfg-base-0.13.15".into());
    for operation in &mut manifest.operations {
        if let Operation::MigratePack { marker, .. } = operation {
            *marker = ".nstut-tfg-base-0.13.15".into();
        }
    }
    (_source, manifest)
}

fn base_01318_fixture() -> (tempfile::TempDir, PatchManifest) {
    let (source, mut manifest) = base_01317_fixture();
    manifest.version = "0.13.18-nstut.1".into();
    for path in &mut manifest.required_paths {
        *path = path.replace("0.13.17", "0.13.18");
    }
    for operation in &mut manifest.operations {
        if let Operation::MigratePack { marker, .. } = operation {
            *marker = ".nstut-tfg-base-0.13.18".into();
        }
    }
    (source, manifest)
}

fn base_01319_fixture() -> (tempfile::TempDir, PatchManifest) {
    let (source, mut manifest) = base_01318_fixture();
    manifest.version = "0.13.19-nstut.1".into();
    for path in &mut manifest.required_paths {
        *path = path.replace("0.13.18", "0.13.19");
    }
    for operation in &mut manifest.operations {
        if let Operation::MigratePack { marker, .. } = operation {
            *marker = ".nstut-tfg-base-0.13.19".into();
        }
    }
    (source, manifest)
}

fn base_01317_fixture() -> (tempfile::TempDir, PatchManifest) {
    let (source, mut manifest) = current_base_fixture();
    manifest.version = "0.13.17-nstut.1".into();
    for path in &mut manifest.required_paths {
        *path = path.replace("0.13.15", "0.13.17");
    }
    for operation in &mut manifest.operations {
        if let Operation::MigratePack { marker, .. } = operation {
            *marker = ".nstut-tfg-base-0.13.17".into();
        }
    }
    (source, manifest)
}

#[tokio::test]
async fn installs_empty_client_and_exports_a_complete_updateable_prism_instance() {
    for (_source, m) in [
        fixture(false),
        current_base_fixture(),
        base_01317_fixture(),
        base_01318_fixture(),
        base_01319_fixture(),
    ] {
        let parent = tempfile::tempdir().unwrap();
        let dest = parent.path().join("fresh");
        let result = install_client(&m, "test.json", &dest, None).await.unwrap();
        let root = std::path::Path::new(&result.minecraft_root);
        assert_eq!(fs::read(root.join("mods/core.jar")).unwrap(), b"core");
        assert!(!root.join("mods/old-core.jar").exists());
        assert_eq!(
            fs::read(root.join("config/default.txt")).unwrap(),
            b"new pack defaults"
        );
        assert!(plan_manifest(&m, root, Target::Client)
            .unwrap()
            .items
            .is_empty());
        assert!(!root.join(".modpack-manager/cache").exists());
        assert!(!root.join(".modpack-manager/backups").exists());
        let meta: serde_json::Value =
            serde_json::from_slice(&fs::read(dest.join("mmc-pack.json")).unwrap()).unwrap();
        assert_eq!(meta["components"][0]["version"], "1.20.1");
        assert_eq!(meta["components"][1]["version"], "47.4.13");
        assert_eq!(
            std::path::Path::new(&result.archive_path)
                .file_name()
                .unwrap()
                .to_str()
                .unwrap(),
            format!("TFG-NsTut-{}-Prism.zip", m.version)
        );
        let mut zip = ZipArchive::new(fs::File::open(result.archive_path).unwrap()).unwrap();
        assert!(zip.by_name("instance.cfg").is_ok());
        assert!(zip.by_name("mmc-pack.json").is_ok());
        let imported = parent.path().join("imported");
        fs::create_dir(&imported).unwrap();
        zip.extract(&imported).unwrap();
        assert!(
            plan_manifest(&m, &imported.join(".minecraft"), Target::Client)
                .unwrap()
                .items
                .is_empty()
        );
        let names: Vec<_> = zip.file_names().collect();
        assert!(!names
            .iter()
            .any(|n| n.contains("cache/") || n.contains("backups/") || n.ends_with(".zip")));
        assert_eq!(
            apply_manifest(
                &m,
                "test.json",
                &imported.join(".minecraft"),
                Target::Client,
                None
            )
            .await
            .unwrap()
            .changed_paths,
            0
        );
    }
}

#[tokio::test]
async fn rejects_existing_install_without_touching_its_world() {
    let (_source, m) = fixture(false);
    let dest = tempfile::tempdir().unwrap();
    fs::write(dest.path().join("world.dat"), b"private world").unwrap();
    assert!(install_client(&m, "test.json", dest.path(), None)
        .await
        .is_err());
    assert_eq!(
        fs::read(dest.path().join("world.dat")).unwrap(),
        b"private world"
    );
    assert_eq!(fs::read_dir(dest.path()).unwrap().count(), 1);
}

#[tokio::test]
async fn failed_payload_or_overlay_leaves_destination_empty_and_cleans_staging() {
    for overlay in [false, true] {
        let (_source, mut m) = fixture(!overlay);
        let parent = tempfile::tempdir().unwrap();
        let dest = parent.path().join("empty");
        fs::create_dir(&dest).unwrap();
        if overlay {
            m.operations.push(
                serde_json::from_value(
                    json!({"type":"patchToml","destination":"config/default.txt","values":{"x":1}}),
                )
                .unwrap(),
            );
        }
        assert!(install_client(&m, "test.json", &dest, None).await.is_err());
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
        assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 1);
    }
}

#[tokio::test]
async fn rechecks_destination_after_downloads_without_overwriting_new_files() {
    let (_source, m) = fixture(false);
    let parent = tempfile::tempdir().unwrap();
    let dest = parent.path().join("fresh");
    let moved = dest.clone();
    let callback = Arc::new(move |event: patch_core::PatchProgress| {
        if matches!(event.phase, PatchProgressPhase::Done) && !moved.exists() {
            fs::create_dir(&moved).unwrap();
            fs::write(moved.join("new-user-file"), b"keep").unwrap();
        }
    });
    assert!(install_client(&m, "test.json", &dest, Some(callback))
        .await
        .is_err());
    assert_eq!(fs::read(dest.join("new-user-file")).unwrap(), b"keep");
    assert_eq!(fs::read_dir(parent.path()).unwrap().count(), 1);
}

#[test]
fn rejects_overlay_only_unknown_bases_and_missing_parent() {
    let (_source, mut m) = fixture(false);
    let parent = tempfile::tempdir().unwrap();
    assert!(plan_client_install(&m, &parent.path().join("missing/child")).is_err());
    m.version = "0.13.10-nstut.34".into();
    assert!(plan_client_install(&m, &parent.path().join("new")).is_err());
    for version in [
        "0.13.16-nstut.1",
        "0.13.20-nstut.1",
        "0.14.0-nstut.1",
        "0.13.15-nstut.1\nInjected=true",
    ] {
        m.version = version.into();
        assert!(plan_client_install(&m, &parent.path().join("new")).is_err());
    }
    m.version = "0.13.12-nstut.1\nInjected=true".into();
    assert!(plan_client_install(&m, &parent.path().join("new")).is_err());
    m.version = "0.13.12-nstut.1".into();
    m.operations
        .retain(|o| !matches!(o, Operation::MigratePack { .. }));
    assert!(plan_client_install(&m, &parent.path().join("new")).is_err());
}

#[test]
fn current_01319_plan_keeps_reviewed_forge_and_exact_base_marker() {
    let (_source, manifest) = base_01319_fixture();
    let parent = tempfile::tempdir().unwrap();
    let destination = parent.path().join("new-client");
    let plan = plan_client_install(&manifest, &destination).unwrap();
    assert_eq!(plan.version, "0.13.19-nstut.1");
    assert_eq!(plan.minecraft_version, "1.20.1");
    assert_eq!(plan.forge_version, "47.4.13");
    assert!(manifest
        .required_paths
        .contains(&".nstut-tfg-base-0.13.19".to_owned()));
    assert!(manifest
        .operations
        .iter()
        .any(|op| matches!(op, Operation::MigratePack {marker, ..}
                                                        if marker == ".nstut-tfg-base-0.13.19")));
}

#[cfg(unix)]
#[test]
fn rejects_symlink_destination_or_ancestor() {
    let (_source, m) = fixture(false);
    let parent = tempfile::tempdir().unwrap();
    let other = tempfile::tempdir().unwrap();
    let link = parent.path().join("link");
    std::os::unix::fs::symlink(other.path(), &link).unwrap();
    assert!(plan_client_install(&m, &link).is_err());
    assert!(plan_client_install(&m, &link.join("child")).is_err());
}

#[cfg(unix)]
#[tokio::test]
async fn rejects_non_utf8_destination_without_publishing_to_a_different_path() {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt;

    let (_source, m) = fixture(false);
    let parent = tempfile::tempdir().unwrap();
    let dest = parent
        .path()
        .join(OsString::from_vec(b"fresh-\xff".to_vec()));
    let replacement = parent.path().join("fresh-\u{fffd}");
    // Some shared filesystems expose the invalid byte as U+FFFD when the
    // fixture is created. Check a new destination before that can happen,
    // then compare the existing fixture to its actual pre-install state.
    for existing in [false, true] {
        if existing {
            fs::create_dir(&dest).unwrap();
        }
        let had_replacement = replacement.try_exists().unwrap();
        let error = install_client(&m, "test.json", &dest, None)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("UTF-8"));
        assert_eq!(dest.try_exists().unwrap(), existing);
        assert_eq!(replacement.try_exists().unwrap(), had_replacement);
        assert_eq!(
            fs::read_dir(parent.path()).unwrap().count(),
            usize::from(existing)
        );
        if existing {
            assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
        }
    }
    assert!(plan_client_install(&m, &dest.join("child")).is_err());
}

#[test]
fn current_pack_base_supports_fresh_install() {
    let (_source, manifest) = current_base_fixture();
    let parent = tempfile::tempdir().unwrap();
    let destination = parent.path().join("fresh");
    let plan = plan_client_install(&manifest, &destination)
        .expect("the released 0.13.15 pack must support Install new");
    assert_eq!(plan.version, manifest.version);
    assert_eq!(plan.minecraft_version, "1.20.1");
    assert_eq!(plan.forge_version, "47.4.13");
    assert!(!destination.exists());
}

#[tokio::test]
async fn desktop_installs_a_child_of_a_populated_parent_preserving_siblings() {
    let (_source, manifest) = current_base_fixture();
    let parent = tempfile::tempdir().unwrap();
    let sibling = parent.path().join("existing-instance");
    fs::create_dir_all(sibling.join("world")).unwrap();
    fs::write(sibling.join("world/level.dat"), b"existing world").unwrap();
    fs::write(parent.path().join("notes.txt"), b"keep notes").unwrap();
    let plan = plan_client_install_in_parent(&manifest, parent.path()).unwrap();
    let destination = parent.path().join("TerraFirmaGreg-NsTut");
    assert_eq!(std::path::Path::new(&plan.destination), destination);
    assert!(!destination.exists());
    let result = install_client(&manifest, "fixture.json", &destination, None)
        .await
        .unwrap();
    assert_eq!(std::path::Path::new(&result.instance_path), destination);
    assert_eq!(
        fs::read(destination.join(".minecraft/mods/core.jar")).unwrap(),
        b"core"
    );
    assert!(std::path::Path::new(&result.archive_path).is_file());
    assert_eq!(
        fs::read(sibling.join("world/level.dat")).unwrap(),
        b"existing world"
    );
    assert_eq!(
        fs::read(parent.path().join("notes.txt")).unwrap(),
        b"keep notes"
    );
}

#[tokio::test]
async fn desktop_chooses_an_unused_child_and_keeps_the_reviewed_destination() {
    let (_source, manifest) = current_base_fixture();
    let parent = tempfile::tempdir().unwrap();
    fs::create_dir(parent.path().join("TerraFirmaGreg-NsTut")).unwrap();
    fs::write(
        parent.path().join("TerraFirmaGreg-NsTut-2"),
        b"existing file",
    )
    .unwrap();
    let plan = plan_client_install_in_parent(&manifest, parent.path()).unwrap();
    let destination = parent.path().join("TerraFirmaGreg-NsTut-3");
    assert_eq!(std::path::Path::new(&plan.destination), destination);
    // Someone creates files after review: reject instead of overwriting them
    // or silently redirecting installation to a different child.
    fs::create_dir(&destination).unwrap();
    fs::write(destination.join("user-file"), b"keep").unwrap();
    assert!(
        install_client(&manifest, "fixture.json", &destination, None)
            .await
            .is_err()
    );
    assert_eq!(fs::read(destination.join("user-file")).unwrap(), b"keep");
    assert_eq!(
        fs::read(parent.path().join("TerraFirmaGreg-NsTut-2")).unwrap(),
        b"existing file"
    );
    assert_eq!(
        fs::read_dir(parent.path().join("TerraFirmaGreg-NsTut"))
            .unwrap()
            .count(),
        0
    );
    assert!(!parent.path().join("TerraFirmaGreg-NsTut-4").exists());
}

#[test]
fn desktop_requires_an_existing_parent_directory() {
    let (_source, manifest) = current_base_fixture();
    let parent = tempfile::tempdir().unwrap();
    assert!(plan_client_install_in_parent(&manifest, &parent.path().join("missing")).is_err());
    fs::write(parent.path().join("file"), b"file").unwrap();
    assert!(plan_client_install_in_parent(&manifest, &parent.path().join("file")).is_err());
}

#[cfg(unix)]
#[test]
fn desktop_skips_broken_child_links_and_rejects_linked_parents() {
    let (_source, manifest) = current_base_fixture();
    let parent = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink("missing", parent.path().join("TerraFirmaGreg-NsTut")).unwrap();
    let plan = plan_client_install_in_parent(&manifest, parent.path()).unwrap();
    assert_eq!(
        std::path::Path::new(&plan.destination),
        parent.path().join("TerraFirmaGreg-NsTut-2")
    );
    let linked = parent.path().join("linked");
    std::os::unix::fs::symlink(parent.path(), &linked).unwrap();
    assert!(plan_client_install_in_parent(&manifest, &linked).is_err());
}

fn future_base_fixture() -> (tempfile::TempDir, PatchManifest) {
    let (source, mut manifest) = base_01319_fixture();
    manifest.version = "0.13.20-nstut.1".into();
    for path in &mut manifest.required_paths {
        *path = path.replace("0.13.19", "0.13.20");
    }
    for operation in &mut manifest.operations {
        if let Operation::MigratePack { marker, .. } = operation {
            *marker = ".nstut-tfg-base-0.13.20".into();
        }
    }
    manifest.launcher = Some(LauncherRequirements {
        base_ref: "0.13.20".into(),
        minecraft_version: "1.20.1".into(),
        forge_version: "47.4.13".into(),
    });
    (source, manifest)
}

#[tokio::test]
async fn future_base_fresh_install_and_update_share_contract_and_record_exact_version() {
    let (_source, mut manifest) = future_base_fixture();
    let parent = tempfile::tempdir().unwrap();
    let result = install_client(
        &manifest,
        "fixture.json",
        &parent.path().join("fresh"),
        None,
    )
    .await
    .unwrap();
    let root = std::path::Path::new(&result.minecraft_root);
    assert_eq!(result.version, "0.13.20-nstut.1");
    assert!(plan_manifest(&manifest, root, Target::Server).is_err());
    assert!(
        apply_manifest(&manifest, "fixture.json", root, Target::Server, None)
            .await
            .is_err()
    );
    assert!(read_state(root, Target::Server).unwrap().is_none());
    assert_eq!(
        read_state(root, Target::Client)
            .unwrap()
            .unwrap()
            .manifest_version,
        result.version
    );
    assert!(plan_manifest(&manifest, root, Target::Client)
        .unwrap()
        .items
        .is_empty());
    let mut zip = ZipArchive::new(fs::File::open(&result.archive_path).unwrap()).unwrap();
    let imported = parent.path().join("imported");
    fs::create_dir(&imported).unwrap();
    zip.extract(&imported).unwrap();
    let root = imported.join(".minecraft");
    assert!(plan_manifest(&manifest, &root, Target::Client)
        .unwrap()
        .items
        .is_empty());

    manifest.version = "0.13.20-nstut.2".into();
    let plan = plan_manifest(&manifest, &root, Target::Client).unwrap();
    assert!(!plan.already_applied);
    assert_eq!(plan.items.len(), 1);
    assert_eq!(plan.items[0].kind, "recordVersion");
    let applied = apply_manifest(&manifest, "fixture.json", &root, Target::Client, None)
        .await
        .unwrap();
    assert_eq!(applied.state.manifest_version, manifest.version);
    assert_eq!(applied.changed_paths, 0);
    assert!(plan_manifest(&manifest, &root, Target::Client)
        .unwrap()
        .items
        .is_empty());

    for invalid in ["runtime", "marker"] {
        let mut bad = manifest.clone();
        if invalid == "runtime" {
            bad.launcher.as_mut().unwrap().forge_version = "47.4.14".into();
        } else {
            bad.launcher.as_mut().unwrap().base_ref = "0.13.19".into();
        }
        assert!(plan_client_install(&bad, &parent.path().join("bad")).is_err());
        assert!(plan_manifest(&bad, &root, Target::Client).is_err());
        assert!(
            apply_manifest(&bad, "fixture.json", &root, Target::Client, None)
                .await
                .is_err()
        );
    }
    assert_eq!(
        read_state(&root, Target::Client)
            .unwrap()
            .unwrap()
            .manifest_version,
        manifest.version
    );
}
