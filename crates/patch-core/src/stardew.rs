//! Resolve public versions separately from local portrait files.
mod channel;
use anyhow::{bail, ensure, Context, Result};
pub use channel::{latest, Pack};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Cursor, Read, Seek, Write},
    path::{Path, PathBuf},
};
use zip::ZipArchive;

const ART: &str = "[CP] Portrait Anime Mods OhoDavi";
const LOADER: &str = if cfg!(windows) {
    "StardewModdingAPI.exe"
} else {
    "StardewModdingAPI"
};
const MODS: [(&str, &str, &str); 4] = [
    (
        "ContentPatcher",
        "Pathoschild.ContentPatcher",
        "Content Patcher",
    ),
    (ART, "OhoDavi.SDVAnimeP", "OhoDavi portraits"),
    (
        "[CP] Penny Modified",
        "NsTut.PennyPortraitOverride",
        "Penny portraits & sprites",
    ),
    ("NsTut.Automation", "NsTut.Automation", "Simple Logistics"),
];

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct StardewPlan {
    pub version: String,
    pub components: Vec<Component>,
    pub changes: usize,
    pub fingerprint: String,
    pub backup: Option<PathBuf>,
    pub launcher: PathBuf,
}
#[derive(Serialize, Debug)]
pub struct Component {
    name: String,
    installed: Option<String>,
    target: String,
    changes: usize,
}

fn hash(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn read_entry<R: Read + Seek>(
    archive: &mut ZipArchive<R>,
    name: &str,
    limit: u64,
) -> Result<Vec<u8>> {
    let entry = archive
        .by_name(name)
        .with_context(|| format!("Missing {name}"))?;
    ensure!(entry.size() <= limit, "Oversized {name}");
    let mut data = Vec::new();
    entry.take(limit + 1).read_to_end(&mut data)?;
    ensure!(data.len() as u64 <= limit, "Oversized {name}");
    Ok(data)
}

fn checked(root: &Path, rel: &Path) -> Result<PathBuf> {
    let mut path = root.to_owned();
    for part in rel.components() {
        ensure!(
            matches!(part, std::path::Component::Normal(_)),
            "Unsafe pack path"
        );
        path.push(part);
        match fs::symlink_metadata(&path) {
            Ok(m) => {
                ensure!(!m.is_symlink(), "Refusing link {}", path.display());
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    ensure!(
                        m.file_attributes() & 0x400 == 0,
                        "Refusing reparse point {}",
                        path.display()
                    );
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        }
    }
    Ok(root.join(rel))
}

fn validate(root: &Path) -> Result<()> {
    ensure!(
        cfg!(windows) || cfg!(target_os = "linux"),
        "Stardew packs currently support Windows and Linux"
    );
    ensure!(
        root.is_absolute() && root.is_dir() && !root.symlink_metadata()?.is_symlink(),
        "Select the actual Stardew Valley installation folder"
    );
    for name in [
        "Stardew Valley.dll",
        "Stardew Valley.deps.json",
        "Stardew Valley.runtimeconfig.json",
        if cfg!(windows) {
            "Stardew Valley.exe"
        } else {
            "StardewValley"
        },
    ] {
        ensure!(
            checked(root, Path::new(name))?.is_file(),
            "Select the Stardew Valley game folder, not Mods. Missing {name}"
        );
    }
    ensure!(
        checked(root, Path::new("Content"))?.is_dir(),
        "Game Content folder is missing"
    );
    Ok(())
}

type Files = BTreeMap<PathBuf, Vec<u8>>;
fn private_files(archive: &Path, expected: &str) -> Result<Files> {
    let file = File::open(archive).context("Choose the Stardew-NsTut.zip pack file")?;
    ensure!(
        file.metadata()?.len() <= 64 * 1024 * 1024,
        "Unexpected pack size"
    );
    let mut zip = ZipArchive::new(file)?;
    let index = read_entry(&mut zip, "files.json", 65536)?;
    ensure!(
        hash(&index) == expected,
        "This is not the verified Stardew pack. Choose Stardew-NsTut.zip."
    );
    let files: BTreeMap<String, String> = serde_json::from_slice(&index)?;
    let mut result = Files::new();
    for (name, sha) in files {
        let rel = Path::new(&name);
        ensure!(
            MODS[..3]
                .iter()
                .any(|(folder, ..)| rel.starts_with(Path::new("Mods").join(folder)))
                && rel
                    .components()
                    .all(|p| matches!(p, std::path::Component::Normal(_)))
                && !name.contains([':', '\\']),
            "Unexpected local file"
        );
        let bytes = read_entry(&mut zip, &name, 4000000)?;
        ensure!(hash(&bytes) == sha, "Checksum mismatch for {name}");
        result.insert(rel.into(), bytes);
    }
    Ok(result)
}

fn payload(archive: &Path, loader: bool, root: &Path, pack: &Pack) -> Result<Files> {
    let mut result = private_files(archive, &pack.local_index)?;
    let mut logistics = ZipArchive::new(Cursor::new(&pack.logistics))?;
    for name in ["manifest.json", "NsTut.Automation.dll"] {
        let rel = format!("NsTut.Automation/{name}");
        result.insert(
            Path::new("Mods").join(&rel),
            read_entry(&mut logistics, &rel, 16000000)?,
        );
    }
    for (i, (folder, id, ..)) in MODS.iter().enumerate() {
        let bytes = result
            .get(&Path::new("Mods").join(folder).join("manifest.json"))
            .context("Missing mod manifest")?;
        let found: Manifest =
            json5::from_str(std::str::from_utf8(bytes)?.trim_start_matches('\u{feff}'))?;
        ensure!(
            found.id == *id && found.version == pack.versions[i + 1],
            "Wrong mod or version in {folder}"
        );
    }
    if loader {
        let bytes = pack
            .installer
            .as_deref()
            .context("SMAPI changed. Review the installation again.")?;
        let smapi = &pack.versions[0];
        let platform = if cfg!(windows) { "windows" } else { "linux" };
        let mut installer = ZipArchive::new(Cursor::new(bytes))?;
        let bundle = read_entry(
            &mut installer,
            &format!("SMAPI {smapi} installer/internal/{platform}/install.dat"),
            32000000,
        )?;
        let mut inner = ZipArchive::new(Cursor::new(bundle))?;
        let paths: Vec<_> = inner
            .file_names()
            .filter(|n| !n.ends_with('/'))
            .map(String::from)
            .collect();
        for path in paths {
            let destination = if path == "unix-launcher.sh" {
                "StardewValley"
            } else {
                &path
            };
            result.insert(destination.into(), read_entry(&mut inner, &path, 32000000)?);
        }
        result.insert(
            "StardewModdingAPI.deps.json".into(),
            fs::read(root.join("Stardew Valley.deps.json"))?,
        );
        if cfg!(target_os = "linux")
            && !checked(root, Path::new("StardewValley-original"))?.exists()
        {
            result.insert(
                "StardewValley-original".into(),
                fs::read(root.join("StardewValley"))?,
            );
        }
    }
    Ok(result)
}

#[derive(Deserialize)]
struct Manifest {
    #[serde(rename = "UniqueID", alias = "UniqueId")]
    id: String,
    #[serde(rename = "Version")]
    version: String,
}
fn manifest(path: &Path) -> Result<Manifest> {
    ensure!(
        fs::metadata(path)?.len() < 1024 * 1024,
        "Oversized mod manifest"
    );
    let text = fs::read_to_string(path)?;
    json5::from_str(text.trim_start_matches('\u{feff}'))
        .with_context(|| format!("Invalid mod manifest at {}", path.display()))
}
fn version(v: &str) -> Result<[u32; 3]> {
    let mut parts = v.split('.');
    let mut result = [0; 3];
    for n in &mut result {
        *n = parts.next().context("Incomplete version")?.parse()?;
    }
    ensure!(parts.next().is_none(), "Unrecognized version {v}");
    Ok(result)
}

fn loader_state(root: &Path) -> Result<(Option<String>, bool)> {
    let mut loader = true;
    for name in [
        LOADER,
        "StardewModdingAPI.dll",
        "StardewModdingAPI.deps.json",
        "StardewModdingAPI.runtimeconfig.json",
        "smapi-internal/0Harmony.dll",
        "smapi-internal/config.json",
    ] {
        if !checked(root, Path::new(name))?.is_file() {
            loader = false
        }
    }
    let installed = if loader {
        let console = checked(root, Path::new("Mods/ConsoleCommands/manifest.json"))?;
        if console.exists() {
            Some(manifest(&console)?.version)
        } else {
            Some("Detected".to_string())
        }
    } else {
        None
    };
    let install_loader = !loader
        || matches!(installed.as_deref(), Some(v) if v != "Detected" && version(v)? < [4, 4, 0]);
    Ok((installed, install_loader))
}

pub async fn resolve(root: &Path) -> Result<Pack> {
    validate(root)?;
    channel::resolve(loader_state(root)?.1).await
}

fn inspect(root: &Path, archive: &Path, pack: &Pack) -> Result<(StardewPlan, Files)> {
    validate(root)?;
    let mods = checked(root, Path::new("Mods"))?;
    if mods.exists() {
        ensure!(mods.is_dir(), "Mods must be a directory");
        for item in walkdir::WalkDir::new(&mods)
            .max_depth(12)
            .into_iter()
            .filter_entry(|e| !e.file_name().to_string_lossy().starts_with('.'))
        {
            let entry = item?;
            if !entry.file_name().eq_ignore_ascii_case("manifest.json") {
                continue;
            }
            let path = checked(root, entry.path().strip_prefix(root)?)?;
            if let Ok(found) = manifest(&path) {
                for (folder, id, _) in MODS {
                    if found.id.eq_ignore_ascii_case(id) {
                        ensure!(
                            path.parent() == Some(mods.join(folder).as_path()),
                            "{id} is already installed in {}. Move it to Mods/{folder} to avoid duplicates.",
                            path.display()
                        );
                    }
                }
            }
        }
    }
    let (installed, install_loader) = loader_state(root)?;
    let mut components = vec![Component {
        name: "SMAPI".into(),
        installed,
        target: if install_loader {
            pack.versions[0].clone()
        } else {
            "Keep".into()
        },
        changes: 0,
    }];
    for (i, (folder, id, name)) in MODS.into_iter().enumerate() {
        let target = pack.versions[i + 1].as_str();
        let path = checked(root, &Path::new("Mods").join(folder).join("manifest.json"))?;
        let installed = if path.exists() {
            let current = manifest(&path)?;
            ensure!(
                current.id.eq_ignore_ascii_case(id),
                "Another mod uses Mods/{folder}"
            );
            ensure!(
                version(&current.version)? <= version(target)?,
                "{name} {} is newer than {target}. Refusing to downgrade.",
                current.version
            );
            Some(current.version)
        } else {
            None
        };
        components.push(Component {
            name: name.into(),
            installed,
            target: target.into(),
            changes: 0,
        });
    }
    let mut changes = Files::new();
    let mut fingerprint = Sha256::new();
    fingerprint.update(root.as_os_str().as_encoded_bytes());
    fingerprint.update(&pack.digest);
    fingerprint.update(&pack.version);
    for (rel, mut bytes) in payload(archive, install_loader, root, pack)? {
        let path = checked(root, &rel)?;
        let previous = if path.exists() {
            ensure!(
                path.is_file() && path.metadata()?.len() <= 64000000,
                "Unexpected file at {}",
                path.display()
            );
            Some(fs::read(&path)?)
        } else {
            None
        };
        if rel == Path::new("Mods").join(ART).join("config.json") {
            if let Some(old) = &previous {
                let mut cfg: Value =
                    serde_json::from_slice(old).context("Cannot safely merge portrait settings")?;
                ensure!(cfg.is_object(), "Invalid portrait settings");
                if cfg["Penny"] == "disabled" && cfg["EnableMod"] == "true" {
                    continue;
                }
                cfg["Penny"] = "disabled".into();
                cfg["EnableMod"] = "true".into();
                bytes = serde_json::to_vec_pretty(&cfg)?;
            }
        }
        if previous.as_ref() == Some(&bytes) {
            continue;
        }
        let index = MODS
            .iter()
            .position(|(dir, ..)| rel.starts_with(Path::new("Mods").join(dir)))
            .map_or(0, |i| i + 1);
        components[index].changes += 1;
        fingerprint.update(rel.to_string_lossy().as_bytes());
        fingerprint.update(previous.as_deref().map(hash).unwrap_or_default());
        fingerprint.update(hash(&bytes));
        changes.insert(rel, bytes);
    }
    Ok((
        StardewPlan {
            version: pack.version.clone(),
            components,
            changes: changes.len(),
            fingerprint: hex::encode(fingerprint.finalize()),
            backup: None,
            launcher: root.join(LOADER),
        },
        changes,
    ))
}

fn commit(root: &Path, changes: Files, manager: &Path) -> Result<PathBuf> {
    let staging = tempfile::Builder::new()
        .prefix("stage-")
        .tempdir_in(manager)?;
    for (rel, data) in &changes {
        let staged = staging.path().join(rel);
        fs::create_dir_all(staged.parent().unwrap())?;
        let mut file = File::create(&staged)?;
        file.write_all(data)?;
        file.sync_all()?;
        #[cfg(unix)]
        if [
            "StardewModdingAPI",
            "StardewValley",
            "StardewValley-original",
        ]
        .iter()
        .any(|n| rel == Path::new(n))
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))?;
        }
    }
    let backup = tempfile::Builder::new()
        .prefix("stardew-backup-")
        .tempdir_in(manager)?
        .keep();
    let mut applied = Vec::new();
    let result: Result<()> = (|| {
        for rel in changes.keys() {
            let dest = checked(root, rel)?;
            fs::create_dir_all(dest.parent().unwrap())?;
            let old = backup.join(rel);
            if dest.exists() {
                fs::create_dir_all(old.parent().unwrap())?;
                fs::rename(&dest, &old).with_context(|| {
                    format!(
                        "Close the game and check permissions for {}",
                        dest.display()
                    )
                })?;
            }
            applied.push((dest.clone(), old));
            fs::rename(staging.path().join(rel), dest)?;
        }
        Ok(())
    })();
    if let Err(error) = result {
        let mut failed = false;
        for (dest, old) in applied.into_iter().rev() {
            if dest.exists() && fs::remove_file(&dest).is_err() {
                failed = true;
                continue;
            }
            if old.exists() && fs::rename(old, dest).is_err() {
                failed = true
            }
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

pub fn plan(root: &Path, archive: &Path, pack: &Pack) -> Result<StardewPlan> {
    Ok(inspect(root, archive, pack)?.0)
}

pub fn apply(root: &Path, archive: &Path, expected: &str, pack: &Pack) -> Result<StardewPlan> {
    validate(root)?;
    let manager = checked(root, Path::new(".modpack-manager"))?;
    fs::create_dir_all(&manager)?;
    let lock = File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(checked(root, Path::new(".modpack-manager/stardew.lock"))?)?;
    lock.try_lock_exclusive()
        .context("Another Stardew installation is running")?;
    let (mut review, changes) = inspect(root, archive, pack)?;
    ensure!(
        review.fingerprint == expected,
        "The release or game files changed. Review the pack again."
    );
    if !changes.is_empty() {
        review.backup = Some(commit(root, changes, &manager)?);
    }
    Ok(review)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsafe_or_unrelated_roots_fail() {
        let dir = tempfile::tempdir().unwrap();
        assert!(validate(dir.path()).is_err());
        assert!(checked(dir.path(), Path::new("../file")).is_err());
        assert!(checked(dir.path(), Path::new("missing/../file")).is_err());
        assert!(version("0.10.0").unwrap() > version("0.9.2").unwrap());
    }

    #[test]
    fn interrupted_commit_restores_previous_mod() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::write(root.join("a"), b"previous").unwrap();
        fs::write(root.join("b"), b"blocked").unwrap();
        let changes = Files::from([
            ("a".into(), b"updated".to_vec()),
            ("b/file".into(), vec![1]),
        ]);
        assert!(commit(root, changes, root).is_err());
        assert_eq!(fs::read(root.join("a")).unwrap(), b"previous");
    }

    #[test]
    fn untrusted_pack_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("pack.zip");
        let mut zip = zip::ZipWriter::new(File::create(&file).unwrap());
        zip.start_file("files.json", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(br#"{"../../example":"bad"}"#).unwrap();
        zip.finish().unwrap();
        assert!(private_files(&file, "untrusted").is_err());
    }

    #[tokio::test]
    #[ignore = "requires a local private pack and a game installation, read only"]
    async fn private_profile_smoke() {
        let archive = PathBuf::from(std::env::var_os("STARDEW_PACK").unwrap());
        let game = PathBuf::from(std::env::var_os("STARDEW_GAME").unwrap());
        let pack = channel::resolve(true).await.unwrap();
        let preview = plan(&game, &archive, &pack).unwrap();
        println!("{preview:?}");
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir(root.join("Content")).unwrap();
        for name in [
            "Stardew Valley.dll",
            "Stardew Valley.deps.json",
            "Stardew Valley.runtimeconfig.json",
            if cfg!(windows) {
                "Stardew Valley.exe"
            } else {
                "StardewValley"
            },
        ] {
            fs::copy(game.join(name), root.join(name)).unwrap();
        }
        let fresh = plan(root, &archive, &pack).unwrap();
        assert!(fresh.components.iter().all(|c| c.changes > 0));
        apply(root, &archive, &fresh.fingerprint, &pack).unwrap();
        assert!(root.join(LOADER).is_file());
        assert_eq!(plan(root, &archive, &pack).unwrap().changes, 0);
        let mods = root.join("Mods");
        let config = mods.join(ART).join("config.json");
        fs::write(&config, br#"{"Penny":"enabled","Alex":"disabled"}"#).unwrap();
        fs::write(mods.join("NsTut.Automation/config.json"), b"{}").unwrap();
        fs::write(mods.join("unrelated"), b"keep").unwrap();
        let dll = mods.join("NsTut.Automation/NsTut.Automation.dll");
        fs::write(&dll, b"old").unwrap();
        let repair = plan(root, &archive, &pack).unwrap();
        assert_eq!(repair.changes, 2);
        fs::write(&dll, b"changed").unwrap();
        assert!(apply(root, &archive, &repair.fingerprint, &pack).is_err());
        let review = plan(root, &archive, &pack).unwrap();
        let result = apply(root, &archive, &review.fingerprint, &pack).unwrap();
        assert_eq!(
            fs::read(
                result
                    .backup
                    .unwrap()
                    .join("Mods/NsTut.Automation/NsTut.Automation.dll")
            )
            .unwrap(),
            b"changed"
        );
        let cfg: Value = serde_json::from_slice(&fs::read(config).unwrap()).unwrap();
        assert_eq!(cfg["Penny"], "disabled");
        assert_eq!(cfg["Alex"], "disabled");
        assert_eq!(fs::read(mods.join("unrelated")).unwrap(), b"keep");
        assert_eq!(
            fs::read(mods.join("NsTut.Automation/config.json")).unwrap(),
            b"{}"
        );
        assert_eq!(plan(root, &archive, &pack).unwrap().changes, 0);
    }
}
