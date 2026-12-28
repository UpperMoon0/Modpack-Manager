use crate::{format_error, CommitGuard};
use patch_core::snapshots::{self, Snapshot};
use serde::Serialize;
use std::{
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Serialize)]
pub(crate) struct Locations {
    parent: Option<PathBuf>,
    instances: Vec<PathBuf>,
}

fn prism_dirs() -> Vec<PathBuf> {
    #[cfg(windows)]
    return std::env::var_os("APPDATA")
        .map(|home| PathBuf::from(home).join("PrismLauncher/instances"))
        .into_iter()
        .collect();
    #[cfg(not(windows))]
    std::env::var_os("HOME")
        .map(|home| {
            [
                ".local/share/PrismLauncher/instances",
                ".var/app/org.prismlauncher.PrismLauncher/data/PrismLauncher/instances",
            ]
            .map(|dir| PathBuf::from(&home).join(dir))
            .to_vec()
        })
        .unwrap_or_default()
}

#[tauri::command]
pub(crate) async fn minecraft_locations() -> Locations {
    let mut dirs = prism_dirs();
    let parent = dirs.iter().find(|p| p.is_dir()).cloned();
    if let Some(home) = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        dirs.push(PathBuf::from(home).join("curseforge/minecraft/Instances"));
    }
    let mut instances = vec![];
    for dir in dirs {
        for e in std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .take(256)
        {
            let path = e.path();
            for root in [path.join(".minecraft"), path.join("minecraft"), path] {
                if root.join("mods").is_dir()
                    && root.join("config").is_dir()
                    && (root.join(".modpack-manager/state-client.json").is_file()
                        || root
                            .to_string_lossy()
                            .to_ascii_lowercase()
                            .contains("terrafirmagreg")
                        || root.to_string_lossy().to_ascii_lowercase().contains("tfg"))
                {
                    instances.push(root);
                    break;
                }
            }
        }
    }
    Locations { parent, instances }
}

// Prism launches an entire instance by ID. Never turn an arbitrary nested
// installation (e.g. a backup) into a request to play its parent instance.
fn prism_instance(root: &Path) -> Result<(&Path, &str), String> {
    let instance = root.parent().ok_or("Missing Prism instance")?;
    let id = instance
        .file_name()
        .and_then(|s| s.to_str())
        .filter(|s| !s.starts_with('-'))
        .ok_or("Invalid Prism instance name")?;
    let folder = root
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or_default();
    if ![".minecraft", "minecraft"].iter().any(|&expected| {
        folder == expected || (cfg!(windows) && folder.eq_ignore_ascii_case(expected))
    }) {
        return Err("Choose the .minecraft or minecraft folder inside your Prism instance.".into());
    }
    Ok((instance, id))
}

fn prism(root: &Path) -> Result<Command, String> {
    let (instance, id) = prism_instance(root)?;
    let dirs = prism_dirs();
    if !instance.join("instance.cfg").is_file()
        || !dirs
            .iter()
            .any(|dir| dir.is_dir() && instance.parent() == Some(dir.as_path()))
    {
        return Err("Open this installation in its original launcher. Direct launch requires an instance in Prism’s default instances folder.".into());
    }
    #[cfg(windows)]
    let program = ["ProgramFiles", "LOCALAPPDATA"]
        .iter()
        .filter_map(std::env::var_os)
        .flat_map(|p| {
            [
                "PrismLauncher/prismlauncher.exe",
                "Programs/PrismLauncher/prismlauncher.exe",
            ]
            .map(|rel| PathBuf::from(&p).join(rel))
        })
        .find(|p| p.is_file())
        .ok_or("Open Prism Launcher manually. Its executable wasn’t found.")?;
    #[cfg(not(windows))]
    let program = if instance.starts_with(dirs.get(1).ok_or("No Prism folder")?) {
        "/usr/bin/flatpak"
    } else {
        "/usr/bin/prismlauncher"
    };
    let mut cmd = Command::new(program);
    #[cfg(not(windows))]
    if program.ends_with("flatpak") {
        cmd.args(["run", "org.prismlauncher.PrismLauncher"]);
    }
    cmd.args(["--launch", id]);
    Ok(cmd)
}

#[tauri::command]
pub(crate) fn launch_game(game: String, root: PathBuf) -> Result<(), String> {
    let _guard = CommitGuard::acquire()?;
    if !root.is_absolute() || !root.is_dir() {
        return Err("Choose a valid game installation.".into());
    }
    let mut command = match game.as_str() {
        "minecraft" => prism(&root)?,
        "stardew" => {
            let launcher = patch_core::stardew::launcher_path(&root).map_err(format_error)?;
            let mut c = Command::new(launcher);
            c.current_dir(&root);
            c
        }
        _ => return Err("Unsupported game".into()),
    };
    let mut child = command
        .spawn()
        .map_err(|e| format!("Could not start the game. Check your launcher installation. {e}"))?;
    std::thread::spawn(move || {
        let _ = child.wait();
    });
    Ok(())
}

#[tauri::command]
pub(crate) async fn list_snapshots(game: String, root: PathBuf) -> Result<Vec<Snapshot>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        snapshots::list(&root, &game).map_err(format_error)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn change_snapshot(
    game: String,
    root: PathBuf,
    restore: Option<String>,
) -> Result<String, String> {
    let guard = CommitGuard::acquire()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;
        snapshots::change(&root, &game, restore.as_deref()).map_err(format_error)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prism_launch_targets_only_game_folders() {
        for suffix in [".minecraft", "minecraft"] {
            let game = Path::new("instances/TFG NsTut").join(suffix);
            assert_eq!(prism_instance(&game).unwrap().1, "TFG NsTut");
        }
        assert!(prism_instance(Path::new("instances/TFG/backup")).is_err());
        assert!(prism_instance(Path::new("instances/-bad/.minecraft")).is_err());
    }
}
