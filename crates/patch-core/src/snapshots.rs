//! User-created restore points. No paths from metadata are used as destinations.
use crate::stardew::checked;
use anyhow::{ensure, Context, Result};
use chrono::Utc;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs, io,
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

#[derive(Debug, Serialize, Deserialize)]
pub struct Snapshot {
    id: String,
    created: String,
    bytes: u64,
    digest: String,
    base: String,
}
fn scope(game: &str) -> Result<&'static [&'static str]> {
    match game {
        "minecraft" => Ok(&["mods", "config"]),
        "stardew" => Ok(&["Mods"]),
        _ => anyhow::bail!("Unrecognized game"),
    }
}
fn directory(root: &Path, game: &str) -> Result<PathBuf> {
    scope(game)?;
    ensure!(
        root.is_absolute() && root.is_dir(),
        "Choose an installed game folder"
    );
    if game == "stardew" {
        ensure!(
            checked(root, Path::new("Stardew Valley.dll"))?.is_file(),
            "Stardew Valley is missing"
        );
    }
    checked(root, &Path::new(".modpack-manager/snapshots").join(game))
}
fn valid(id: &str) -> bool {
    id.len() == 23 && id.bytes().all(|c| c.is_ascii_digit())
}
pub fn list(root: &Path, game: &str) -> Result<Vec<Snapshot>> {
    let dir = directory(root, game)?;
    let mut items = Vec::new();
    if dir.try_exists()? {
        for entry in fs::read_dir(&dir)? {
            let id = entry?.file_name().to_string_lossy().into_owned();
            // A damaged entry must not hide the other recovery points.
            if let Ok(item) = metadata(&dir, &id) {
                items.push(item);
            }
        }
    }
    items.sort_by(|a, b| b.id.cmp(&a.id));
    Ok(items)
}
fn metadata(dir: &Path, id: &str) -> Result<Snapshot> {
    ensure!(valid(id), "Invalid snapshot");
    let path = checked(dir, &Path::new(id).join("snapshot.json"))?;
    ensure!(
        path.is_file() && path.metadata()?.len() < 4096,
        "Invalid snapshot metadata"
    );
    let item: Snapshot = serde_json::from_slice(&fs::read(path)?)?;
    let created = chrono::DateTime::parse_from_rfc3339(&item.created)?;
    ensure!(
        item.id == id
            && created
                .with_timezone(&Utc)
                .format("%Y%m%d%H%M%S%9f")
                .to_string()
                == id,
        "Snapshot identity mismatch"
    );
    ensure!(
        item.digest.len() == 64 && item.digest.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid snapshot digest"
    );
    Ok(item)
}
// A TFG base migration also changes files outside mods/config. Restoring only
// those two folders across migrations would leave the new base marker in place
// and suppress migration of the old files. Never rewrite the release state.
fn base_identity(root: &Path, game: &str) -> Result<String> {
    if game != "minecraft" {
        return Ok(game.into());
    }
    const PREFIX: &str = ".nstut-tfg-base-";
    for entry in fs::read_dir(checked(root, Path::new(".modpack-manager"))?)? {
        let name = entry?.file_name();
        let name = name.to_string_lossy();
        if let Some(marker) = name
            .strip_suffix(".pending")
            .filter(|m| m.starts_with(PREFIX))
        {
            // A crash after committing the marker can leave the old journal behind.
            let path = checked(root, Path::new(marker))?;
            let committed = path.is_file()
                && path.metadata()?.len() < 4096
                && serde_json::from_slice::<serde_json::Value>(&fs::read(path)?).is_ok_and(
                    |value| {
                        value["baseRef"].as_str() == marker.strip_prefix(PREFIX)
                            && value["upstreamCommit"].as_str().is_some_and(|sha| {
                                sha.len() == 40 && sha.bytes().all(|b| b.is_ascii_hexdigit())
                            })
                    },
                );
            ensure!(
                committed,
                "Finish the interrupted TFG migration before using snapshots"
            );
        }
    }
    let mut markers = Vec::new();
    for entry in fs::read_dir(root)? {
        let name = entry?.file_name();
        if name.to_string_lossy().starts_with(PREFIX) {
            markers.push(name);
        }
    }
    markers.sort();
    let mut hash = Sha256::new();
    for name in markers {
        let path = checked(root, Path::new(&name))?;
        ensure!(path.is_file(), "Invalid TFG base marker");
        let mut file = fs::File::open(path)?;
        let mut content = Sha256::new();
        io::copy(&mut file, &mut content)?;
        hash.update(Sha256::digest(name.as_encoded_bytes()));
        hash.update(content.finalize());
    }
    Ok(hex::encode(hash.finalize()))
}
// Hash file names, directory boundaries and file contents in deterministic order.
fn tree(src: &Path, game: &str, base: &str, dst: Option<&Path>) -> Result<(String, u64)> {
    let mut hash = Sha256::new();
    hash.update(base.as_bytes());
    let mut size = 0;
    for name in scope(game)? {
        let start = checked(src, Path::new(name))?;
        // A safety snapshot must be able to represent a deleted folder. Its
        // absence is distinct from an empty directory or a damaged backup.
        if !start.try_exists()? {
            hash.update((name.len() as u64).to_le_bytes());
            hash.update(name.as_bytes());
            hash.update([2]);
            continue;
        }
        ensure!(start.is_dir(), "Expected a folder at {name}");
        for e in WalkDir::new(start).sort_by_file_name().follow_links(false) {
            let e = e?;
            let rel = e.path().strip_prefix(src)?;
            let path = checked(src, rel)?;
            let key = rel.to_str().context("Unsupported file name")?;
            hash.update((key.len() as u64).to_le_bytes());
            hash.update(key.as_bytes());
            if e.file_type().is_dir() {
                hash.update([0]);
                if let Some(out) = dst {
                    fs::create_dir(out.join(rel))?;
                }
            } else {
                ensure!(e.file_type().is_file(), "Unexpected special file");
                hash.update([1]);
                let mut input = fs::File::open(&path)?;
                let len = input.metadata()?.len();
                hash.update(len.to_le_bytes());
                ensure!(
                    io::copy(&mut input, &mut hash)? == len,
                    "Files changed during backup"
                );
                size += len;
                if let Some(out) = dst {
                    fs::copy(&path, out.join(rel))?;
                }
            }
        }
    }
    Ok((hex::encode(hash.finalize()), size))
}
pub fn change(root: &Path, game: &str, restore: Option<&str>) -> Result<String> {
    let dir = directory(root, game)?;
    if restore.is_none() {
        for name in scope(game)? {
            ensure!(
                checked(root, Path::new(name))?.is_dir(),
                "Missing {name} folder"
            );
        }
    } else {
        ensure!(dir.is_dir(), "Missing snapshot folder");
    }
    fs::create_dir_all(&dir)?;
    let lock = if game == "minecraft" {
        "patch.lock"
    } else {
        "stardew.lock"
    };
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(checked(root, &Path::new(".modpack-manager").join(lock))?)?;
    FileExt::try_lock_exclusive(&lock).context("Another install is running")?;
    let stage = tempfile::tempdir_in(&dir)?;
    let base = base_identity(root, game)?;
    if let Some(id) = restore {
        let item = metadata(&dir, id)?;
        ensure!(item.base == base, "Snapshot belongs to a different game or TFG base. Restore it only on its original base.");
        let from = dir.join(id);
        let expected = (item.digest, item.bytes);
        ensure!(
            tree(&from, game, &base, Some(stage.path()))? == expected
                && tree(stage.path(), game, &base, None)? == expected,
            "Snapshot failed verification"
        );
    }
    let now = Utc::now();
    let id = now.format("%Y%m%d%H%M%S%9f").to_string();
    ensure!(
        valid(&id) && !dir.join(&id).try_exists()?,
        "Retry the snapshot"
    );
    let tmp = tempfile::tempdir_in(&dir)?;
    let (digest, bytes) = tree(root, game, &base, Some(tmp.path()))?;
    ensure!(
        tree(tmp.path(), game, &base, None)?.0 == digest && base_identity(root, game)? == base,
        "Backup verification failed"
    );
    let item = Snapshot {
        id: id.clone(),
        created: now.to_rfc3339(),
        digest,
        bytes,
        base,
    };
    fs::write(tmp.path().join("snapshot.json"), serde_json::to_vec(&item)?)?;
    let saved = dir.join(&id);
    fs::rename(tmp.path(), &saved)?;
    if restore.is_some() {
        ensure!(
            tree(root, game, &item.base, None)?.0 == item.digest
                && base_identity(root, game)? == item.base,
            "Mods changed. Close the game and try again."
        );
        let old = tempfile::tempdir_in(&dir)?.keep();
        replace_folders(root, game, stage.path(), &old)?;
        // Preserve the old copy if it changed after creating the safety snapshot.
        if tree(&old, game, &item.base, None).is_ok_and(|(sum, _)| sum == item.digest) {
            let _ = fs::remove_dir_all(old);
        }
    }
    Ok(saved.display().to_string())
}

fn replace_folders(root: &Path, game: &str, stage: &Path, old: &Path) -> Result<()> {
    let mut moved = Vec::new();
    let mut move_if_present = |from: PathBuf, to: PathBuf| -> Result<()> {
        if from.try_exists()? {
            ensure!(
                from.is_dir() && !to.try_exists()?,
                "Folders changed during restore"
            );
            fs::rename(&from, &to)?;
            moved.push((from, to));
        }
        Ok(())
    };
    let result = scope(game)?.iter().try_for_each(|name| {
        let live = checked(root, Path::new(name))?;
        move_if_present(live.clone(), old.join(name))?;
        move_if_present(stage.join(name), live)
    });
    if let Err(err) = result {
        for (from, to) in moved.into_iter().rev() {
            fs::rename(to, from).with_context(|| {
                format!(
                    "Restore failed ({err}); incomplete rollback. Original files in {}",
                    old.display()
                )
            })?;
        }
        return Err(err).context("Restore failed. Original files recovered");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pending_migration_requires_a_completed_matching_marker() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        for dir in [".modpack-manager", "mods", "config"] {
            fs::create_dir(root.join(dir))?;
        }
        fs::write(
            root.join(".modpack-manager/.nstut-tfg-base-12.pending"),
            "pending",
        )?;
        assert!(change(root, "minecraft", None).is_err());
        let marker = root.join(".nstut-tfg-base-12");
        for version in ["11", "12"] {
            let payload = serde_json::json!({"baseRef":version,"upstreamCommit":"a".repeat(40)});
            fs::write(&marker, serde_json::to_vec(&payload)?)?;
            assert_eq!(change(root, "minecraft", None).is_ok(), version == "12");
        }
        Ok(())
    }
    #[test]
    fn restore_preserves_saves_and_snapshots_current_files() -> Result<()> {
        let t = tempfile::tempdir()?;
        let r = t.path();
        for d in ["mods", "config", "saves"] {
            fs::create_dir(r.join(d))?;
        }
        fs::write(r.join("mods/a"), "original")?;
        change(r, "minecraft", None)?;
        let id = &list(r, "minecraft")?[0].id;
        let state = r.join(".modpack-manager/state-client.json");
        fs::write(&state, "current release metadata")?;
        fs::write(r.join("mods/a"), "new")?;
        fs::write(r.join("saves/world"), "safe")?;
        let safety = change(r, "minecraft", Some(id))?;
        assert_eq!(fs::read(r.join("mods/a"))?, b"original");
        assert_eq!(fs::read(Path::new(&safety).join("mods/a"))?, b"new");
        assert_eq!(fs::read(r.join("saves/world"))?, b"safe");
        assert_eq!(fs::read(state)?, b"current release metadata");
        assert!(change(r, "minecraft", Some("../escape")).is_err());
        Ok(())
    }
    #[test]
    fn deleted_folders_can_be_restored_and_reverted() -> Result<()> {
        for game in ["stardew", "minecraft"] {
            let t = tempfile::tempdir()?;
            let root = t.path();
            fs::write(root.join("Stardew Valley.dll"), "")?;
            for name in scope(game)? {
                fs::create_dir(root.join(name))?;
                fs::write(root.join(name).join("file"), "original")?;
            }
            change(root, game, None)?;
            let missing = root.join(scope(game)?[0]);
            fs::remove_dir_all(&missing)?;
            assert!(change(root, game, None).is_err());
            let id = &list(root, game)?[0].id;
            let safety = change(root, game, Some(id))?;
            assert_eq!(fs::read(missing.join("file"))?, b"original");
            let safety_id = Path::new(&safety).file_name().unwrap().to_str().unwrap();
            change(root, game, Some(safety_id))?;
            assert!(!missing.try_exists()?);
        }
        Ok(())
    }
    #[test]
    fn damaged_entries_are_isolated_but_never_restored() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        fs::create_dir(root.join("mods"))?;
        fs::create_dir(root.join("config"))?;
        let backup = PathBuf::from(change(root, "minecraft", None)?);
        let dir = backup.parent().unwrap();
        let broken = "20000101000000000000000";
        fs::create_dir(dir.join(broken))?;
        fs::write(dir.join(broken).join("snapshot.json"), "{")?;
        let items = list(root, "minecraft")?;
        assert_eq!(items.len(), 1);
        assert!(change(root, "minecraft", Some(broken)).is_err());
        fs::remove_dir(backup.join("config"))?;
        assert!(change(root, "minecraft", Some(&items[0].id)).is_err());
        assert!(root.join("config").is_dir());
        Ok(())
    }
    #[test]
    fn cross_base_restore_is_rejected_before_swapping() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        fs::create_dir(root.join("mods"))?;
        fs::create_dir(root.join("config"))?;
        let marker = root.join(".nstut-tfg-base-1");
        fs::write(&marker, "one")?;
        change(root, "minecraft", None)?;
        let id = &list(root, "minecraft")?[0].id;
        fs::write(root.join("mods/file"), "new")?;
        fs::write(&marker, "two")?;
        assert!(change(root, "minecraft", Some(id)).is_err());
        fs::write(&marker, "one")?;
        fs::write(root.join(".nstut-tfg-base-2"), "two")?;
        assert!(change(root, "minecraft", Some(id)).is_err());
        assert_eq!(fs::read(root.join("mods/file"))?, b"new");
        assert_eq!(list(root, "minecraft")?.len(), 1);
        Ok(())
    }
    #[test]
    fn failed_second_swap_rolls_back_even_if_first_folder_was_missing() -> Result<()> {
        let t = tempfile::tempdir()?;
        let root = t.path();
        let stage = root.join("stage");
        let old = root.join("old");
        fs::create_dir_all(stage.join("mods"))?;
        fs::create_dir(&old)?;
        fs::create_dir(root.join("config"))?;
        fs::write(root.join("config/file"), "original")?;
        fs::write(stage.join("config"), "not a directory")?;
        assert!(replace_folders(root, "minecraft", &stage, &old).is_err());
        assert!(!root.join("mods").try_exists()?);
        assert!(stage.join("mods").is_dir());
        assert_eq!(fs::read(root.join("config/file"))?, b"original");
        Ok(())
    }
    #[test]
    fn tampered_stardew_snapshot_never_replaces_live_files() -> Result<()> {
        let t = tempfile::tempdir()?;
        let r = t.path();
        fs::create_dir(r.join("Mods"))?;
        fs::write(r.join("Stardew Valley.dll"), "")?;
        let saved = change(r, "stardew", None)?;
        fs::write(Path::new(&saved).join("Mods/unexpected"), "x")?;
        assert!(change(r, "stardew", Some(&list(r, "stardew")?[0].id)).is_err());
        assert!(!r.join("Mods/unexpected").exists());
        Ok(())
    }
}
