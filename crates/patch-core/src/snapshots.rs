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
    } else {
        ensure!(
            checked(root, Path::new("config"))?.is_dir()
                && checked(root, Path::new("mods"))?.is_dir(),
            "Expected Minecraft mods and config folders"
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
            if valid(&id) {
                items.push(metadata(&dir, &id)?);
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
    ensure!(item.id == id, "Snapshot identity mismatch");
    Ok(item)
}
// Hash file names, directory boundaries and file contents in deterministic order.
fn tree(src: &Path, game: &str, dst: Option<&Path>) -> Result<(String, u64)> {
    let mut hash = Sha256::new();
    let mut size = 0;
    for name in scope(game)? {
        let start = checked(src, Path::new(name))?;
        ensure!(start.is_dir(), "Missing {name} folder");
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
    let source = if let Some(id) = restore {
        let item = metadata(&dir, id)?;
        let from = dir.join(id);
        ensure!(
            tree(&from, game, Some(stage.path()))?.0 == item.digest
                && tree(stage.path(), game, None)?.0 == item.digest,
            "Snapshot failed verification"
        );
        Some(from)
    } else {
        None
    };
    let now = Utc::now();
    let id = now.format("%Y%m%d%H%M%S%9f").to_string();
    ensure!(
        valid(&id) && !dir.join(&id).try_exists()?,
        "Retry the snapshot"
    );
    let tmp = tempfile::tempdir_in(&dir)?;
    let (digest, bytes) = tree(root, game, Some(tmp.path()))?;
    ensure!(
        tree(tmp.path(), game, None)?.0 == digest,
        "Backup verification failed"
    );
    let item = Snapshot {
        id: id.clone(),
        created: now.to_rfc3339(),
        digest,
        bytes,
    };
    fs::write(tmp.path().join("snapshot.json"), serde_json::to_vec(&item)?)?;
    let saved = dir.join(&id);
    fs::rename(tmp.path(), &saved)?;
    if source.is_some() {
        ensure!(
            tree(root, game, None)?.0 == item.digest,
            "Mods changed. Close the game and try again."
        );
        let old = tempfile::tempdir_in(&dir)?.keep();
        let mut moved = Vec::new();
        for &name in scope(game)? {
            let live = root.join(name);
            if let Err(err) = fs::rename(&live, old.join(name)).and_then(|_| {
                moved.push(name);
                fs::rename(stage.path().join(name), &live)
            }) {
                for n in moved.into_iter().rev() {
                    if root.join(n).try_exists()? {
                        fs::rename(root.join(n), stage.path().join(n))?;
                    }
                    fs::rename(old.join(n), root.join(n))?;
                }
                return Err(err).context("Restore failed. Original files recovered");
            }
        }
        // Only remove the old copy after the safety snapshot is durable and verified.
        if tree(&old, game, None).is_ok_and(|(sum, _)| sum == item.digest) {
            let _ = fs::remove_dir_all(old);
        }
    }
    Ok(saved.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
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
        fs::write(r.join("mods/a"), "new")?;
        fs::write(r.join("saves/world"), "safe")?;
        let safety = change(r, "minecraft", Some(id))?;
        assert_eq!(fs::read(r.join("mods/a"))?, b"original");
        assert_eq!(fs::read(Path::new(&safety).join("mods/a"))?, b"new");
        assert_eq!(fs::read(r.join("saves/world"))?, b"safe");
        assert!(change(r, "minecraft", Some("../escape")).is_err());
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
