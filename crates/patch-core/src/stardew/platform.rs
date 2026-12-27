use super::{checked, version};
use anyhow::{ensure, Context, Result};
use std::{fs, io::ErrorKind, path::Path};

fn supported_game(deps: &serde_json::Value, rid: &str) -> bool {
    let Some(target) = deps["runtimeTarget"]["name"].as_str() else {
        return false;
    };
    let Some(runtime) = deps["targets"][target].as_object() else {
        return false;
    };
    let mut games = runtime
        .keys()
        .filter_map(|key| key.strip_prefix("Stardew Valley/"));
    let Some(game) = games.next() else {
        return false;
    };
    let mut parts = game.split('.');
    target
        .rsplit_once('/')
        .is_some_and(|(_, platform)| platform == rid)
        && games.next().is_none()
        && parts.by_ref().take(3).eq(["1", "6", "15"])
        && parts
            .next()
            .is_none_or(|build| build.parse::<u32>().is_ok())
        && parts.next().is_none()
}

pub(super) fn validate_game(root: &Path) -> Result<()> {
    let path = checked(root, Path::new("Stardew Valley.deps.json"))?;
    ensure!(
        path.metadata()?.len() <= 4 * 1024 * 1024,
        "Unexpected game dependency file size"
    );
    let deps = fs::read(path)?;
    let json = serde_json::from_slice(deps.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&deps))
        .context("Invalid Stardew Valley.deps.json. Verify the game files.")?;
    let rid = if cfg!(windows) {
        "win-x64"
    } else {
        "linux-x64"
    };
    ensure!(
        supported_game(&json, rid),
        "This pack needs the native {rid} edition of Stardew Valley 1.6.15."
    );
    Ok(())
}

// Both supported platforms ship the same managed PE resource format. Read the
// version string without executing any code from the selected installation.
fn product_version(bytes: &[u8]) -> Option<String> {
    fn word(b: &[u8], at: usize) -> Option<usize> {
        Some(u16::from_le_bytes(b.get(at..at + 2)?.try_into().ok()?) as usize)
    }
    fn dword(b: &[u8], at: usize) -> Option<usize> {
        Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?) as usize)
    }
    bytes.strip_prefix(b"MZ")?;
    let pe = bytes.get(dword(bytes, 0x3c)?..)?;
    pe.strip_prefix(b"PE\0\0")?;
    let table = pe.get(24 + word(pe, 20)?..)?;
    let section = table
        .get(..word(pe, 6)? * 40)?
        .as_chunks::<40>()
        .0
        .iter()
        .find(|entry| entry.starts_with(b".rsrc\0\0\0"))?;
    let resources = bytes
        .get(dword(section, 20)?..)?
        .get(..dword(section, 16)?)?;
    let key: Vec<u8> = "ProductVersion\0"
        .encode_utf16()
        .flat_map(u16::to_le_bytes)
        .collect();
    let mut matches = resources
        .windows(key.len())
        .enumerate()
        .filter(|(_, data)| *data == key);
    let (offset, _) = matches.next()?;
    if matches.next().is_some() || offset < 6 || word(resources, offset - 2)? != 1 {
        return None;
    }
    let len = word(resources, offset - 4)?;
    let start = (offset + key.len()).next_multiple_of(4);
    let end = start + 2 * len;
    if !(2..=256).contains(&len) || end > offset - 6 + word(resources, offset - 6)? {
        return None;
    }
    let text = resources.get(start..end)?.strip_suffix(&[0, 0])?;
    let value = String::from_utf16(
        &text
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_le_bytes(*pair))
            .collect::<Vec<_>>(),
    )
    .ok()?;
    let release = value.split('+').next()?;
    version(release).ok()?;
    Some(release.to_owned())
}

pub(super) fn loader_version(root: &Path) -> Result<Option<String>> {
    let path = checked(root, Path::new("StardewModdingAPI.dll"))?;
    let info = match path.metadata() {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        result => result?,
    };
    ensure!(
        info.is_file() && info.len() <= 32 * 1024 * 1024,
        "Unexpected SMAPI DLL"
    );
    if info.len() == 0 {
        return Ok(None);
    }
    product_version(&fs::read(path)?).map(Some)
        .context("Cannot identify the installed SMAPI version. Repair SMAPI using its official installer first.")
}

pub(super) fn linux_launcher(root: &Path, wrapper: &[u8], result: &mut super::Files) -> Result<()> {
    let path = checked(root, Path::new("StardewValley"))?;
    let backup = checked(root, Path::new("StardewValley-original"))?;
    let read_script = |p: &Path| -> Result<Vec<u8>> {
        ensure!(
            p.is_file() && p.metadata()?.len() <= 65536,
            "Invalid Linux launcher"
        );
        Ok(fs::read(p)?)
    };
    let vanilla_script = |data: &[u8]| {
        data.len() == 888
            && data.starts_with(b"#!")
            && std::str::from_utf8(data).is_ok_and(|s| {
                (s.contains("Stardew Valley") || s.contains(r"Stardew\ Valley"))
                    && !s.contains("StardewModdingAPI")
            })
    };
    if !path.try_exists()? {
        let original =
            read_script(&backup).context("Restore the Linux launcher or verify the game files")?;
        ensure!(
            vanilla_script(&original),
            "Cannot verify the original Stardew Valley launcher"
        );
        result.insert("StardewValley".into(), wrapper.to_vec());
        return Ok(());
    }
    let current = read_script(&path)?;
    // Official SMAPI 4.0.8 and 4.1.10 through 4.5.2 unix-launcher.sh.
    let known = matches!(
        super::hash(&current).as_str(),
        "36319c6d34b5b686b2c21769e0fc0872d987d5405b016956e62a0c5820fa1921"
            | "61cf2625aff91e73fdec739efc7bdc4a56e861f9c7681e190501e17c316573ae"
    );
    if current != wrapper && !known {
        let vanilla = vanilla_script(&current);
        ensure!(
            vanilla,
            "Unrecognized Linux launcher. Preserve custom launchers and install SMAPI manually."
        );
        if backup.exists() {
            ensure!(backup.is_file() && backup.metadata()?.len() == current.len() as u64 && fs::read(&backup)? == current,
                "StardewValley-original differs from the restored launcher. Verify the game or reinstall SMAPI.");
        } else {
            result.insert("StardewValley-original".into(), current);
        }
    }
    result.insert("StardewValley".into(), wrapper.to_vec());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_native_1_6_15_is_supported() {
        let mut deps = serde_json::json!({"runtimeTarget":{"name":"net/linux-x64"},"targets":{"net/linux-x64":{"Stardew Valley/1.6.15.24356":{}}}});
        assert!(supported_game(&deps, "linux-x64"));
        assert!(!supported_game(&deps, "win-x64"));
        deps["targets"]["net/linux-x64"] = serde_json::json!({"Stardew Valley/1.6.150.3":{}});
        assert!(!supported_game(&deps, "linux-x64"));
    }

    #[test]
    fn installed_loader_version_is_read_from_resources() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("StardewModdingAPI.dll");
        assert_eq!(loader_version(dir.path()).unwrap(), None);
        fs::write(&path, []).unwrap();
        assert_eq!(loader_version(dir.path()).unwrap(), None);
        let mut image = vec![0; 256];
        image[..2].copy_from_slice(b"MZ");
        image[60] = 64;
        image[64..68].copy_from_slice(b"PE\0\0");
        image[70] = 1;
        image[88..93].copy_from_slice(b".rsrc");
        image[104] = 128;
        image[108] = 128;
        image[128] = 56;
        image[130] = 10;
        image[132] = 1;
        for (slot, unit) in image[134..]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip("ProductVersion\u{0}4.5.2+abc\0".encode_utf16())
        {
            slot.copy_from_slice(&unit.to_le_bytes());
        }
        fs::write(&path, &image).unwrap();
        assert_eq!(
            loader_version(dir.path()).unwrap().as_deref(),
            Some("4.5.2")
        );
        fs::write(&path, &image[..175]).unwrap();
        assert!(loader_version(dir.path()).is_err());
    }

    #[test]
    fn preserve_original_and_repair_steam_restores() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let wrapper = b"#!/bin/bash\n./StardewModdingAPI";
        let mut original = b"#!/bin/bash\n./Stardew\\ Valley".to_vec();
        original.resize(888, b' ');
        let path = root.join("StardewValley");
        fs::write(&path, &original).unwrap();
        let mut files = super::super::Files::new();
        linux_launcher(root, wrapper, &mut files).unwrap();
        assert_eq!(files[Path::new("StardewValley-original")], original);
        fs::write(root.join("StardewValley-original"), &original).unwrap();
        files.clear();
        linux_launcher(root, wrapper, &mut files).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[Path::new("StardewValley")], wrapper);
        fs::remove_file(&path).unwrap();
        files.clear();
        linux_launcher(root, wrapper, &mut files).unwrap();
        assert_eq!(files[Path::new("StardewValley")], wrapper);
        fs::write(&path, b"#!/bin/bash\nmy-custom-launcher").unwrap();
        assert!(linux_launcher(root, wrapper, &mut files).is_err());
    }
}
