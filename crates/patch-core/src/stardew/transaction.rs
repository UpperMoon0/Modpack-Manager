//! Stage complete files, then replace only the versions that were reviewed.
use super::{checked, hash, Removal};
use anyhow::{bail, ensure, Context, Result};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub(super) struct Change {
    pub(super) bytes: Vec<u8>,
    previous: Option<String>,
    mode: Option<u32>,
}

pub(super) type Changes = BTreeMap<PathBuf, Change>;

fn mode(rel: &Path, path: &Path) -> Result<Option<u32>> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if [
            "StardewModdingAPI",
            "StardewValley",
            "StardewValley-original",
        ]
        .iter()
        .any(|file| rel == Path::new(file))
        {
            return match fs::symlink_metadata(path) {
                Ok(m) => Ok(Some(m.permissions().mode() & 0o777)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Some(0)),
                Err(e) => Err(e.into()),
            };
        }
    }
    #[cfg(not(unix))]
    let _ = (rel, path);
    Ok(None)
}

pub(super) fn change(
    rel: &Path,
    path: &Path,
    previous: Option<&[u8]>,
    bytes: Vec<u8>,
) -> Result<Option<Change>> {
    let mode = mode(rel, path)?;
    if previous == Some(bytes.as_slice()) && !matches!(mode, Some(m) if m & 0o100 == 0) {
        return Ok(None);
    }
    Ok(Some(Change {
        bytes,
        previous: previous.map(hash),
        mode,
    }))
}

fn verify(path: &Path, expected: Option<&str>) -> Result<()> {
    let matches = match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && meta.len() <= 64_000_000 && expected.is_some() => {
            Some(hash(&fs::read(path)?).as_str()) == expected
        }
        Ok(_) => false,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => expected.is_none(),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        matches,
        "{} changed. Review the pack again.",
        path.display()
    );
    Ok(())
}

// A concurrent writer may have created a new file at the destination. Never
// remove it to make room for our backup.
fn undo(root: &Path, backup: &Path, rel: &Path, change: &Change, installed: bool) -> Result<()> {
    let dest = checked(root, rel)?;
    if installed {
        verify(&dest, Some(&hash(&change.bytes)))?;
        fs::remove_file(&dest)?;
    }
    verify(&dest, None)?;
    if change.previous.is_some() {
        let mut original = tempfile::TempPath::try_from_path(backup.join(rel))?;
        original.disable_cleanup(true);
        original.persist_noclobber(dest)?;
    }
    Ok(())
}

pub(super) fn commit(
    root: &Path,
    changes: Changes,
    manager: &Path,
    removals: &[Removal],
) -> Result<PathBuf> {
    let staging = tempfile::Builder::new()
        .prefix("stage-")
        .tempdir_in(manager)?;
    let mut pending = Vec::new();
    for (rel, change) in &changes {
        let mut file = tempfile::NamedTempFile::new_in(staging.path())?;
        file.write_all(&change.bytes)?;
        #[cfg(unix)]
        if change.mode.is_some() {
            use std::os::unix::fs::PermissionsExt;
            file.as_file()
                .set_permissions(fs::Permissions::from_mode(0o755))?;
        }
        file.as_file().sync_all()?;
        pending.push((rel, change, file.into_temp_path()));
    }
    let backup = tempfile::Builder::new()
        .prefix("stardew-backup-")
        .tempdir_in(manager)?
        .keep();
    let mut applied = Vec::new();
    let mut moved = Vec::new();
    let result: Result<()> = (|| {
        // Move the exact reviewed directory as a unit. Never recursively
        // delete a player directory or trust a remote path. Roll these back
        // along with replacements if any later operation fails.
        for removal in removals {
            removal.verify(root)?;
            let src = checked(root, &removal.folder)?;
            let dst = checked(&backup, &removal.folder)?;
            fs::create_dir_all(dst.parent().context("Missing backup parent")?)?;
            verify(&dst, None)?;
            fs::rename(&src, &dst)
                .with_context(|| format!("Close Stardew Valley before removing {}", removal.id))?;
            moved.push(removal);
            removal.verify(&backup)?;
        }
        for (rel, change, staged) in pending {
            let dest = checked(root, rel)?;
            fs::create_dir_all(dest.parent().unwrap())?;
            let old = backup.join(rel);
            if change.previous.is_some() {
                fs::create_dir_all(old.parent().unwrap())?;
            }
            ensure!(
                mode(rel, &dest)? == change.mode,
                "Launcher permissions changed. Review the pack again."
            );
            verify(&dest, change.previous.as_deref())?;
            if change.previous.is_some() {
                fs::rename(&dest, &old).with_context(|| {
                    format!(
                        "Close the game and check permissions for {}",
                        dest.display()
                    )
                })?;
            }
            applied.push((rel, change, false));
            if change.previous.is_some() {
                // Catch a concurrent edit between checking and moving the original.
                verify(&old, change.previous.as_deref())?;
            }
            staged.persist_noclobber(&dest)?;
            applied.last_mut().unwrap().2 = true;
        }
        Ok(())
    })();
    if let Err(error) = result {
        let mut failed = false;
        for (rel, change, installed) in applied.into_iter().rev() {
            if undo(root, &backup, rel, change, installed).is_err() {
                failed = true;
            }
        }
        for removal in moved.into_iter().rev() {
            let restore = || -> Result<()> {
                let dest = checked(root, &removal.folder)?;
                verify(&dest, None)?;
                fs::rename(checked(&backup, &removal.folder)?, dest)?;
                Ok(())
            };
            failed |= restore().is_err();
        }
        if failed {
            bail!(
                "{error:#}. Recovery incomplete. Restore from {}",
                backup.display()
            )
        }
        return Err(error);
    }
    Ok(backup)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rollback_does_not_discard_edits_to_an_already_installed_file() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let backup = root.join("backup");
        fs::create_dir(&backup).unwrap();
        let rel = Path::new("config.json");
        let dest = root.join(rel);
        fs::write(backup.join(rel), b"original").unwrap();
        fs::write(&dest, b"changed externally").unwrap();
        let edit = change(rel, &dest, Some(b"original"), b"installed".to_vec())
            .unwrap()
            .unwrap();
        assert!(undo(root, &backup, rel, &edit, true).is_err());
        assert_eq!(fs::read(&dest).unwrap(), b"changed externally");
        assert_eq!(fs::read(backup.join(rel)).unwrap(), b"original");
    }

    #[test]
    fn late_write_or_creation_preserves_user_data_and_rolls_back_earlier_files() {
        for previous in [Some(b"old".as_slice()), None] {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path();
            fs::write(root.join("a"), b"old").unwrap();
            if let Some(data) = previous {
                fs::write(root.join("b"), data).unwrap();
            }
            let mut changes = Changes::new();
            for (name, old) in [("a", Some(b"old".as_slice())), ("b", previous)] {
                changes.insert(
                    name.into(),
                    change(Path::new(name), &root.join(name), old, b"new".to_vec())
                        .unwrap()
                        .unwrap(),
                );
            }
            fs::write(root.join("b"), b"user edit").unwrap();
            assert!(commit(root, changes, root, &[]).is_err());
            assert_eq!(fs::read(root.join("a")).unwrap(), b"old");
            assert_eq!(fs::read(root.join("b")).unwrap(), b"user edit");
        }
    }

    #[cfg(unix)]
    #[test]
    fn repair_nonexecutable_launchers_even_when_bytes_match() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        for name in [
            "StardewModdingAPI",
            "StardewValley",
            "StardewValley-original",
        ] {
            let path = root.join(name);
            fs::write(&path, b"same").unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).unwrap();
            let check = || change(Path::new(name), &path, Some(b"same"), b"same".to_vec()).unwrap();
            let changes = Changes::from([(name.into(), check().unwrap())]);
            commit(root, changes, root, &[]).unwrap();
            assert_ne!(path.metadata().unwrap().permissions().mode() & 0o100, 0);
            assert!(check().is_none());
        }
    }
}
