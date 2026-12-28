mod library;
use patch_core::{
    apply_manifest, load_manifest, load_patch_channel, plan_manifest, read_state, resolve_tfg_patch,
    ApplyResult, PatchPlan, PatchProgress, PatchState, ProgressCallback, ResolvedPatchChannel,
    Target, TfgResolvedMod, plan_client_install_in_parent, install_client, FreshInstallPlan, FreshInstallResult,
};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::{atomic::{AtomicU8, Ordering}, Arc};
use tauri::{AppHandle, Emitter};

const TFG_SOURCE: &str = "tfg://managed/forge-1.20.1";

#[tauri::command]
fn open_folder(root: String) -> Result<(), String> {
    let path = std::fs::canonicalize(PathBuf::from(root)).map_err(|error| error.to_string())?;
    if !path.is_dir() {
        return Err("This folder is no longer available.".into());
    }
    #[cfg(target_os = "windows")]
    let path = {
        let text = path.to_str().ok_or("This folder cannot be represented as text.")?;
        // Explorer does not reliably accept std::fs::canonicalize's extended prefix.
        if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
            PathBuf::from(format!(r"\\{}", unc))
        } else {
            PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text))
        }
    };
    #[cfg(target_os = "windows")]
    let launcher = "explorer.exe";
    #[cfg(target_os = "linux")]
    let launcher = "xdg-open";
    #[cfg(target_os = "macos")]
    let launcher = "open";
    std::process::Command::new(launcher).arg(path).spawn().map_err(|error| error.to_string())?;
    Ok(())
}

#[tauri::command]
async fn plan_tfg_install(parent_directory: String) -> Result<FreshInstallPlan, String> {
    let resolved = resolve_tfg_patch().await.map_err(format_error)?;
    plan_client_install_in_parent(&resolved.manifest, &PathBuf::from(parent_directory)).map_err(format_error)
}

#[tauri::command]
async fn install_tfg(
    app: AppHandle,
    destination: String,
    expected_patch_version: String,
) -> Result<FreshInstallResult, String> {
    let _guard = CommitGuard::acquire()?;
    let resolved = resolve_tfg_patch().await.map_err(format_error)?;
    if resolved.manifest.version != expected_patch_version {
        return Err("TFG changed while this install was open. Check the install again.".into());
    }
    install_client(&resolved.manifest, TFG_SOURCE, &PathBuf::from(destination),
        Some(progress_callback(app))).await.map_err(format_error)
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct TfgPlanResponse {
    patch_version: String,
    mods: Vec<TfgResolvedMod>,
    plan: PatchPlan,
}

#[tauri::command]
async fn resolve_patch_channel(source: String) -> Result<ResolvedPatchChannel, String> {
    load_patch_channel(&source).await.map_err(format_error)
}

#[tauri::command]
async fn plan_patch(manifest_source: String, root: String) -> Result<PatchPlan, String> {
    let manifest = load_manifest(&manifest_source)
        .await
        .map_err(format_error)?;
    plan_manifest(&manifest, &PathBuf::from(root), Target::Client).map_err(format_error)
}

#[tauri::command]
async fn apply_patch(
    app: AppHandle,
    manifest_source: String,
    root: String,
) -> Result<ApplyResult, String> {
    let _guard = CommitGuard::acquire()?;
    let manifest = load_manifest(&manifest_source)
        .await
        .map_err(format_error)?;

    let progress = progress_callback(app);

    apply_manifest(
        &manifest,
        &manifest_source,
        &PathBuf::from(root),
        Target::Client,
        Some(progress),
    )
    .await
    .map_err(format_error)
}

#[tauri::command]
async fn plan_tfg_patch(root: String) -> Result<TfgPlanResponse, String> {
    let resolved = resolve_tfg_patch().await.map_err(format_error)?;
    let plan =
        plan_manifest(&resolved.manifest, &PathBuf::from(root), Target::Client).map_err(format_error)?;

    Ok(TfgPlanResponse {
        patch_version: resolved.manifest.version,
        mods: resolved.mods,
        plan,
    })
}

#[tauri::command]
async fn apply_tfg_patch(
    app: AppHandle,
    root: String,
    expected_patch_version: String,
    reviewed: PatchPlan,
) -> Result<ApplyResult, String> {
    let _guard = CommitGuard::acquire()?;
    let resolved = resolve_tfg_patch().await.map_err(format_error)?;

    if resolved.manifest.version != expected_patch_version {
        return Err(format!(
            "TFG managed releases changed while this plan was open (expected {}, now {}). Check for updates again before applying.",
            expected_patch_version, resolved.manifest.version
        ));
    }

    patch_core::apply_reviewed_manifest(
        &resolved.manifest,
        TFG_SOURCE,
        &PathBuf::from(root),
        Target::Client,
        Some(progress_callback(app)),
        &reviewed,
    )
    .await
    .map_err(format_error)
}

#[tauri::command]
fn read_patch_state(root: String) -> Result<Option<PatchState>, String> {
    read_state(&PathBuf::from(root), Target::Client).map_err(format_error)
}

fn progress_callback(app: AppHandle) -> ProgressCallback {
    Arc::new(move |event: PatchProgress| {
        let _ = app.emit("patch-progress", event);
    })
}

fn format_error(error: anyhow::Error) -> String {
    format!("{error:#}")
}

// The native close button bypasses the web dialog. Serialize it with the
// commit, including when the window closes while downloads are still pending.
const IDLE: u8 = 0;
const WRITING: u8 = 1;
const CLOSING: u8 = 2;
static INSTALL_STATE: AtomicU8 = AtomicU8::new(IDLE);

struct CommitGuard;

impl CommitGuard {
    fn acquire() -> Result<Self, String> {
        INSTALL_STATE.compare_exchange(IDLE, WRITING, Ordering::SeqCst, Ordering::SeqCst)
            .map(|_| Self)
            .map_err(|_| "Another installation is running or Manager is closing.".to_owned())
    }
}

impl Drop for CommitGuard {
    fn drop(&mut self) {
        INSTALL_STATE.store(IDLE, Ordering::SeqCst);
    }
}

#[tauri::command]
async fn stardew_pack(root: PathBuf, expected: Option<String>) -> Result<patch_core::stardew::StardewPlan, String> {
    let pack = patch_core::stardew::resolve(&root).await.map_err(format_error)?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = expected.as_ref().map(|_| CommitGuard::acquire()).transpose()?;
        match expected {
            Some(fingerprint) => patch_core::stardew::apply(&root, &fingerprint, &pack),
            None => patch_core::stardew::plan(&root, &pack),
        }.map_err(format_error)
    }).await.map_err(|error| error.to_string())?
}

#[tauri::command]
async fn latest_stardew() -> Result<String, String> {
    patch_core::stardew::latest().await.map_err(format_error)
}

#[tauri::command]
async fn stardew_defaults() -> Option<PathBuf> {
    let mut libraries = Vec::new();
    if cfg!(windows) {
        for drive in 'C'..='Z' {
            for dir in ["SteamLibrary", "Program Files (x86)/Steam", "Steam"] {
                libraries.push(PathBuf::from(format!("{drive}:/{dir}")));
            }
        }
    } else if let Some(home) = std::env::var_os("HOME") {
        for dir in [".steam/steam", ".local/share/Steam", ".var/app/com.valvesoftware.Steam/.local/share/Steam"] {
            libraries.push(PathBuf::from(&home).join(dir));
        }
    }
    let game = libraries.into_iter().map(|p| p.join("steamapps/common/Stardew Valley"))
        .find(|p| p.join("Stardew Valley.dll").is_file());
    #[cfg(windows)]
    let game = game.map(|p| PathBuf::from(p.to_string_lossy().replace('/', "\\")));
    game
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .on_window_event(|window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                if window.label() == "main"
                    && INSTALL_STATE.compare_exchange(IDLE, CLOSING, Ordering::SeqCst, Ordering::SeqCst) == Err(WRITING)
                {
                    api.prevent_close();
                }
            }
        })
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            resolve_patch_channel,
            plan_patch,
            apply_patch,
            plan_tfg_patch,
            apply_tfg_patch,
            library::minecraft_locations,
            library::launch_game,
            library::list_snapshots,
            library::change_snapshot,
            stardew_defaults,
            stardew_pack,
            latest_stardew,
            plan_tfg_install,
            install_tfg,
            open_folder,
            read_patch_state
        ])
        .run(tauri::generate_context!())
        .expect("failed to run Modpack Manager");
}
