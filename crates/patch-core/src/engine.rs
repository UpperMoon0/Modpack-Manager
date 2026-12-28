use crate::schema::{validate_manifest, Artifact, Operation, PatchManifest, Target};
use crate::source::{load_bytes, load_text, resolve_artifact_source};
use anyhow::{bail, Context, Result};
use chrono::{SecondsFormat, Utc};
use fs2::FileExt;
use globset::Glob;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use toml_edit::{value as toml_value, DocumentMut, Item, Table};
use walkdir::WalkDir;
use zip::ZipArchive;

pub type ProgressCallback = Arc<dyn Fn(PatchProgress) + Send + Sync>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlanItem {
    pub kind: String,
    pub path: String,
    pub detail: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchPlan {
    pub manifest_id: String,
    pub manifest_name: String,
    pub manifest_version: String,
    pub target: Target,
    pub root: String,
    pub already_applied: bool,
    pub items: Vec<PlanItem>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchState {
    pub manifest_id: String,
    pub manifest_version: String,
    pub target: Target,
    pub manifest_source: String,
    pub applied_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApplyResult {
    pub state: PatchState,
    pub backup_path: Option<String>,
    pub changed_paths: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PatchProgress {
    pub phase: PatchProgressPhase,
    pub message: String,
    pub current: usize,
    pub total: usize,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PatchProgressPhase {
    Loading,
    Downloading,
    BackingUp,
    Applying,
    Rollback,
    Done,
}

pub async fn load_manifest(source: &str) -> Result<PatchManifest> {
    let text = load_text(source).await?;
    let manifest: PatchManifest =
        serde_json::from_str(&text).context("patch manifest is not valid JSON")?;
    validate_manifest(&manifest)?;
    Ok(manifest)
}

pub fn read_state(root: &Path, target: Target) -> Result<Option<PatchState>> {
    let path = state_path(root, target);
    if !path.exists() {
        return Ok(None);
    }
    let bytes = fs::read(&path).with_context(|| format!("failed to read {}", path.display()))?;
    let state = serde_json::from_slice(&bytes)
        .with_context(|| format!("invalid patch state {}", path.display()))?;
    Ok(Some(state))
}

pub fn plan_manifest(manifest: &PatchManifest, root: &Path, target: Target) -> Result<PatchPlan> {
    validate_manifest(manifest)?;
    validate_root(root, manifest, target)?;

    let state = read_state(root, target)?;
    let already_applied = state.as_ref().is_some_and(|state| {
        state.manifest_id == manifest.id && state.manifest_version == manifest.version
    });

    let selected: Vec<&Operation> = manifest
        .operations
        .iter()
        .filter(|operation| operation.applies_to(target))
        .collect();
    let desired_files = desired_install_files(manifest, target)?;

    let mut items = Vec::new();
    let mut warnings = Vec::new();

    for operation in &selected {
        match operation {
            Operation::MigratePack { marker, .. } => {
                if crate::migration::needed(operation, root, manifest, target)? {
                    items.push(PlanItem { kind: "migratePack".into(), path: marker.clone(), detail: "Upgrade the complete upstream base while preserving world and custom settings".into() });
                }
            }
            Operation::RemoveMatching { pattern, .. } => {
                for path in resolve_matches(root, pattern)? {
                    // A managed destination is represented by its install/replace diff below.
                    // Do not report the cleanup glob as a second change for the same file.
                    if desired_files.contains_key(&path) {
                        continue;
                    }
                    items.push(PlanItem {
                        kind: "remove".into(),
                        path: slash_path(&path),
                        detail: format!("Remove stale path matched by {pattern}"),
                    });
                }
            }
            Operation::InstallFile {
                artifact,
                destination,
                ..
            } => {
                let expected = desired_files
                    .get(Path::new(destination))
                    .with_context(|| format!("missing desired checksum for {destination:?}"))?;
                let path = root.join(destination);
                ensure_no_symlink_components(root, Path::new(destination))?;

                if path.is_file() && verify_sha256(&path, expected)? {
                    continue;
                }

                let exists = path.exists();
                items.push(PlanItem {
                    kind: if exists { "replace" } else { "install" }.into(),
                    path: destination.clone(),
                    detail: if exists {
                        format!("Installed file differs from verified artifact {artifact}")
                    } else {
                        format!("Install verified artifact {artifact}")
                    },
                });
            }
            Operation::ExtractZip {
                artifact,
                destination,
                clean_destination,
                ..
            } => items.push(PlanItem {
                kind: "extractZip".into(),
                path: destination.clone(),
                detail: if *clean_destination {
                    format!("Replace directory from verified archive {artifact}")
                } else {
                    format!("Merge verified archive {artifact} into directory")
                },
            }),
            Operation::WriteText {
                destination,
                content,
                ..
            } => {
                let path = root.join(destination);
                ensure_no_symlink_components(root, Path::new(destination))?;
                if path.is_file() && fs::read(&path)? == content.as_bytes() {
                    continue;
                }

                items.push(PlanItem {
                    kind: if path.exists() {
                        "replaceText"
                    } else {
                        "writeText"
                    }
                    .into(),
                    path: destination.clone(),
                    detail: if path.exists() {
                        "Managed text differs from desired content".into()
                    } else {
                        "Create managed text file".into()
                    },
                });
            }
            Operation::PatchToml {
                destination,
                values,
                skip_if_missing,
                ..
            } => {
                let path = root.join(destination);
                ensure_no_symlink_components(root, Path::new(destination))?;
                if *skip_if_missing && !path.exists() {
                    continue;
                }
                if !toml_patch_needed(&path, values)? {
                    continue;
                }

                items.push(PlanItem {
                    kind: "patchToml".into(),
                    path: destination.clone(),
                    detail: format!("Update {} managed TOML values", values.len()),
                });
            }
            Operation::PatchProperties {
                destination,
                values,
                skip_if_missing,
                ..
            } => {
                let path = root.join(destination);
                ensure_no_symlink_components(root, Path::new(destination))?;
                if *skip_if_missing && !path.exists() {
                    continue;
                }
                if !properties_patch_needed(&path, values)? {
                    continue;
                }
                items.push(PlanItem {
                    kind: "patchProperties".into(),
                    path: destination.clone(),
                    detail: format!("Update {} managed server properties", values.len()),
                });
            }
            Operation::PatchYaml {
                destination,
                values,
                skip_if_missing,
                ..
            } => {
                let path = root.join(destination);
                ensure_no_symlink_components(root, Path::new(destination))?;
                if *skip_if_missing && !path.exists() {
                    continue;
                }
                if !yaml_patch_needed(&path, values)? {
                    continue;
                }

                items.push(PlanItem {
                    kind: "patchYaml".into(),
                    path: destination.clone(),
                    detail: format!("Update {} managed YAML values", values.len()),
                });
            }
            Operation::PatchSnbt {
                destination,
                values,
                replace_all,
                skip_if_missing,
                ..
            } => {
                let relative = resolve_runtime_destination(root, destination)?;
                let path = root.join(&relative);
                ensure_no_symlink_components(root, &relative)?;
                if *skip_if_missing && !path.exists() {
                    continue;
                }
                if !snbt_patch_needed(&path, values, *replace_all)? {
                    continue;
                }

                items.push(PlanItem {
                    kind: "patchSnbt".into(),
                    path: relative.to_string_lossy().replace('\\', "/"),
                    detail: format!("Update {} managed SNBT values", values.len()),
                });
            }
        }
    }

    // A new managed release can leave the same verified file bytes. Offer a
    // metadata-only update instead of indefinitely displaying an older version.
    if manifest.launcher.is_some() && !already_applied && items.is_empty() {
        items.push(PlanItem {
            kind: "recordVersion".into(),
            path: format!(".modpack-manager/state-{}.json", target.as_str()),
            detail: format!("Record verified release {}", manifest.version),
        });
    }
    if already_applied && !items.is_empty() {
        warnings.push(format!(
            "Patch {} is recorded as applied, but the live installation has {} managed change(s).",
            manifest.version,
            items.len()
        ));
    }
    if selected.is_empty() {
        warnings.push(format!(
            "Manifest has no operations for the {} target.",
            target.as_str()
        ));
    }

    Ok(PatchPlan {
        manifest_id: manifest.id.clone(),
        manifest_name: manifest.name.clone(),
        manifest_version: manifest.version.clone(),
        target,
        root: root.display().to_string(),
        already_applied,
        items,
        warnings,
    })
}

pub async fn apply_manifest(
    manifest: &PatchManifest,
    manifest_source: &str,
    root: &Path,
    target: Target,
    progress: Option<ProgressCallback>,
) -> Result<ApplyResult> {
    apply_manifest_inner(manifest, manifest_source, root, target, progress, false, None).await
}

/// Validate the reviewed plan under the installation lock before changing files.
pub async fn apply_reviewed_manifest(
    manifest: &PatchManifest,
    manifest_source: &str,
    root: &Path,
    target: Target,
    progress: Option<ProgressCallback>,
    reviewed: &PatchPlan,
) -> Result<ApplyResult> {
    apply_manifest_inner(manifest, manifest_source, root, target, progress, false, Some(reviewed)).await
}

// Only the fresh installer calls this on its private, empty staging directory.
pub(crate) async fn apply_fresh_manifest(
    manifest: &PatchManifest,
    manifest_source: &str,
    root: &Path,
    progress: Option<ProgressCallback>,
) -> Result<ApplyResult> {
    if fs::read_dir(root)?.next().is_some() {
        bail!("fresh staging directory must be empty");
    }
    apply_manifest_inner(manifest, manifest_source, root, Target::Client, progress, true, None).await
}

async fn apply_manifest_inner(
    manifest: &PatchManifest,
    manifest_source: &str,
    root: &Path,
    target: Target,
    progress: Option<ProgressCallback>,
    fresh: bool,
    reviewed: Option<&PatchPlan>,
) -> Result<ApplyResult> {
    validate_manifest(manifest)?;
    if !fresh {
        validate_root(root, manifest, target)?;
    } else {
        for directory in ["mods", "config", "kubejs", "defaultconfigs"] {
            fs::create_dir(root.join(directory))?;
        }
    }

    let manager_dir = root.join(".modpack-manager");
    fs::create_dir_all(&manager_dir)
        .with_context(|| format!("failed to create {}", manager_dir.display()))?;
    ensure_no_symlink_components(root, Path::new(".modpack-manager"))?;

    let lock_path = manager_dir.join("patch.lock");
    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(&lock_path)
        .with_context(|| format!("failed to open {}", lock_path.display()))?;
    lock.try_lock_exclusive()
        .context("another patch operation is already running for this installation")?;

    let verify_review = || -> Result<()> {
        if let Some(expected) = reviewed {
            let current = plan_manifest(manifest, root, target)?;
            if &current != expected {
                bail!("Minecraft files changed since review. Review the update again.");
            }
        }
        Ok(())
    };
    verify_review()?;

    let selected: Vec<&Operation> = manifest
        .operations
        .iter()
        .filter(|operation| operation.applies_to(target))
        .collect();
    let desired_files = desired_install_files(manifest, target)?;

    let mut migrating = false;
    for operation in &selected {
        if matches!(operation, Operation::MigratePack { .. }) {
            migrating |= fresh || crate::migration::needed(operation, root, manifest, target)?;
        }
    }
    let mut artifact_ids = HashSet::new();
    for operation in &selected {
        if matches!(operation, Operation::MigratePack { .. })
            && !(fresh || crate::migration::needed(operation, root, manifest, target)?)
        {
            continue;
        }
        if let Operation::InstallFile { destination, .. } = operation {
            if let Some(expected) = desired_files.get(Path::new(destination)) {
                ensure_no_symlink_components(root, Path::new(destination))?;
                if !migrating && root.join(destination).is_file()
                    && verify_sha256(&root.join(destination), expected)?
                {
                    continue;
                }
            }
        }
        if let Some(id) = operation.artifact_id() {
            artifact_ids.insert(id);
        }
    }

    let cache_dir = manager_dir
        .join("cache")
        .join(safe_segment(&manifest.id))
        .join(safe_segment(&manifest.version));
    fs::create_dir_all(&cache_dir)
        .with_context(|| format!("failed to create {}", cache_dir.display()))?;

    let mut cached_artifacts = HashMap::new();
    let artifact_total = artifact_ids.len();

    for (index, artifact_id) in artifact_ids.iter().enumerate() {
        let artifact = manifest
            .artifacts
            .iter()
            .find(|candidate| candidate.id == *artifact_id)
            .with_context(|| format!("missing artifact {artifact_id:?}"))?;
        emit(
            &progress,
            PatchProgressPhase::Downloading,
            format!("Preparing {}", artifact.id),
            index,
            artifact_total,
        );
        let path = prepare_artifact(artifact, manifest_source, &cache_dir).await?;
        cached_artifacts.insert(artifact.id.clone(), path);
        emit(
            &progress,
            PatchProgressPhase::Downloading,
            format!("Verified {}", artifact.id),
            index + 1,
            artifact_total,
        );
    }

    // Downloads can outlive the reviewed local files. Recheck before the first write.
    if artifact_total > 0 {
        verify_review()?;
    }
    let backup_dir = manager_dir.join("backups").join(format!(
        "{}-{}",
        Utc::now().format("%Y%m%dT%H%M%S%.3fZ"),
        safe_segment(&manifest.version)
    ));
    let mut transaction = Transaction::new(root.to_path_buf(), backup_dir.clone());

    let apply_result: Result<()> = (|| {
        let total = selected.len();

        for (index, operation) in selected.iter().enumerate() {
            emit(
                &progress,
                PatchProgressPhase::Applying,
                operation_message(operation),
                index,
                total,
            );

            match operation {
                Operation::MigratePack { artifact, .. } => {
                    if fresh || crate::migration::needed(operation, root, manifest, target)? {
                        let source = cached_artifacts
                            .get(artifact)
                            .context("migration archive was not prepared")?;
                        crate::migration::apply(
                            source,
                            root,
                            operation,
                            &mut transaction,
                            &progress,
                            &desired_files,
                        )?;
                    }
                }
                Operation::RemoveMatching { pattern, .. } => {
                    for relative in resolve_matches(root, pattern)? {
                        if desired_files.contains_key(&relative) {
                            continue;
                        }
                        transaction.backup_once(&relative, &progress)?;
                        remove_path(&root.join(&relative))?;
                    }
                }
                Operation::InstallFile {
                    artifact,
                    destination,
                    ..
                } => {
                    let relative = PathBuf::from(destination);
                    ensure_no_symlink_components(root, &relative)?;
                    let destination_path = root.join(&relative);
                    let expected = desired_files
                        .get(&relative)
                        .with_context(|| format!("missing desired checksum for {destination:?}"))?;

                    if destination_path.is_file() && verify_sha256(&destination_path, expected)? {
                        continue;
                    }

                    transaction.backup_once(&relative, &progress)?;
                    let source = cached_artifacts
                        .get(artifact)
                        .with_context(|| format!("artifact {artifact:?} was not prepared"))?;
                    if let Some(parent) = destination_path.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::copy(source, &destination_path).with_context(|| {
                        format!(
                            "failed to install {} to {}",
                            source.display(),
                            destination_path.display()
                        )
                    })?;
                }
                Operation::ExtractZip {
                    artifact,
                    destination,
                    clean_destination,
                    ..
                } => {
                    let relative = PathBuf::from(destination);
                    ensure_no_symlink_components(root, &relative)?;
                    transaction.backup_once(&relative, &progress)?;
                    let source = cached_artifacts
                        .get(artifact)
                        .with_context(|| format!("artifact {artifact:?} was not prepared"))?;
                    let destination = root.join(&relative);
                    extract_zip(source, root, &relative, &destination, *clean_destination)?;
                }
                Operation::WriteText {
                    destination,
                    content,
                    ..
                } => {
                    let relative = PathBuf::from(destination);
                    ensure_no_symlink_components(root, &relative)?;
                    let destination = root.join(&relative);
                    if destination.is_file() && fs::read(&destination)? == content.as_bytes() {
                        continue;
                    }

                    transaction.backup_once(&relative, &progress)?;
                    if let Some(parent) = destination.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::write(&destination, content.as_bytes())
                        .with_context(|| format!("failed to write {}", destination.display()))?;
                }
                Operation::PatchToml {
                    destination,
                    values,
                    skip_if_missing,
                    ..
                } => {
                    let relative = PathBuf::from(destination);
                    ensure_no_symlink_components(root, &relative)?;
                    let destination = root.join(&relative);
                    if *skip_if_missing && !destination.exists() {
                        continue;
                    }
                    if !toml_patch_needed(&destination, values)? {
                        continue;
                    }

                    transaction.backup_once(&relative, &progress)?;
                    if let Some(parent) = destination.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    patch_toml_file(&destination, values)?;
                }
                Operation::PatchProperties {
                    destination,
                    values,
                    skip_if_missing,
                    ..
                } => {
                    let relative = PathBuf::from(destination);
                    ensure_no_symlink_components(root, &relative)?;
                    let destination = root.join(&relative);
                    if *skip_if_missing && !destination.exists() {
                        continue;
                    }
                    if !properties_patch_needed(&destination, values)? {
                        continue;
                    }
                    transaction.backup_once(&relative, &progress)?;
                    if let Some(parent) = destination.parent() {
                        fs::create_dir_all(parent)?;
                    }
                    fs::write(&destination, render_properties_file(&destination, values)?)?;
                }
                Operation::PatchYaml {
                    destination,
                    values,
                    skip_if_missing,
                    ..
                } => {
                    let relative = PathBuf::from(destination);
                    ensure_no_symlink_components(root, &relative)?;
                    let destination = root.join(&relative);
                    if *skip_if_missing && !destination.exists() {
                        continue;
                    }
                    if !yaml_patch_needed(&destination, values)? {
                        continue;
                    }

                    transaction.backup_once(&relative, &progress)?;
                    patch_yaml_file(&destination, values)?;
                }
                Operation::PatchSnbt {
                    destination,
                    values,
                    replace_all,
                    skip_if_missing,
                    ..
                } => {
                    let relative = resolve_runtime_destination(root, destination)?;
                    ensure_no_symlink_components(root, &relative)?;
                    let destination = root.join(&relative);
                    if *skip_if_missing && !destination.exists() {
                        continue;
                    }
                    if !snbt_patch_needed(&destination, values, *replace_all)? {
                        continue;
                    }

                    transaction.backup_once(&relative, &progress)?;
                    patch_snbt_file(&destination, values, *replace_all)?;
                }
            }

            emit(
                &progress,
                PatchProgressPhase::Applying,
                operation_message(operation),
                index + 1,
                total,
            );
        }

        for operation in &selected {
            if matches!(operation, Operation::MigratePack { .. }) {
                crate::migration::finish(root, operation, &mut transaction, &progress)?;
            }
        }
        let state = PatchState {
            manifest_id: manifest.id.clone(),
            manifest_version: manifest.version.clone(),
            target,
            manifest_source: manifest_source.to_owned(),
            applied_at: Utc::now().to_rfc3339_opts(SecondsFormat::Secs, true),
        };
        write_state_atomic(root, &state)?;
        Ok(())
    })();

    if let Err(error) = apply_result {
        emit(
            &progress,
            PatchProgressPhase::Rollback,
            "Patch failed; restoring pre-patch files".into(),
            0,
            transaction.touched.len(),
        );
        if let Err(rollback_error) = transaction.rollback(&progress) {
            return Err(error.context(format!(
                "rollback also failed: {rollback_error:#}. Backup remains at {}",
                backup_dir.display()
            )));
        }
        return Err(error.context("patch failed; original files were restored"));
    }

    let state =
        read_state(root, target)?.context("patch state disappeared after a successful apply")?;

    emit(
        &progress,
        PatchProgressPhase::Done,
        "Patch applied successfully".into(),
        1,
        1,
    );

    Ok(ApplyResult {
        state,
        backup_path: if transaction.touched.is_empty() {
            None
        } else {
            Some(backup_dir.display().to_string())
        },
        changed_paths: transaction.touched.len(),
    })
}

async fn prepare_artifact(
    artifact: &Artifact,
    manifest_source: &str,
    cache_dir: &Path,
) -> Result<PathBuf> {
    // Fork overlays contain different scripts with the same basename. Cache by
    // verified content, so all artifact handles retain their own payload.
    let destination = cache_dir.join(artifact.sha256.to_ascii_lowercase());

    if destination.exists() && verify_sha256(&destination, &artifact.sha256)? {
        return Ok(destination);
    }

    let source = resolve_artifact_source(manifest_source, &artifact.url)?;
    let bytes = load_bytes(&source).await?;
    verify_bytes_sha256(&bytes, &artifact.sha256).with_context(|| {
        format!(
            "checksum verification failed for artifact {:?}",
            artifact.id
        )
    })?;

    let temporary = destination.with_extension("part");
    fs::write(&temporary, bytes)
        .with_context(|| format!("failed to write temporary artifact {}", temporary.display()))?;
    if destination.exists() {
        remove_path(&destination)?;
    }
    fs::rename(&temporary, &destination).with_context(|| {
        format!(
            "failed to move verified artifact into {}",
            destination.display()
        )
    })?;
    Ok(destination)
}

fn verify_sha256(path: &Path, expected: &str) -> Result<bool> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = [0u8; 128 * 1024];

    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }

    Ok(hex::encode(hasher.finalize()).eq_ignore_ascii_case(expected))
}

fn verify_bytes_sha256(bytes: &[u8], expected: &str) -> Result<()> {
    let actual = hex::encode(Sha256::digest(bytes));
    if !actual.eq_ignore_ascii_case(expected) {
        bail!("expected SHA-256 {expected}, got {actual}");
    }
    Ok(())
}

fn validate_root(root: &Path, manifest: &PatchManifest, target: Target) -> Result<()> {
    if target == Target::Server {
        crate::schema::require_server_base(manifest)?;
    }
    if !root.exists() {
        bail!("modpack root {} does not exist", root.display());
    }

    let metadata = fs::symlink_metadata(root)?;
    if metadata.file_type().is_symlink() {
        bail!("modpack root {} cannot be a symlink", root.display());
    }
    if !metadata.is_dir() {
        bail!("modpack root {} is not a directory", root.display());
    }

    for required in &manifest.required_paths {
        let relative = Path::new(required);
        ensure_no_symlink_components(root, relative)?;
        if !root.join(relative).exists() {
            if let Some(operation) = manifest.operations.iter().find(|op| matches!(op, Operation::MigratePack { marker, .. } if marker == required && op.applies_to(target))) {
                crate::migration::needed(operation, root, manifest, target)?;
                continue;
            }
            bail!(
                "selected directory is not compatible with this patch: required path {:?} is missing",
                required
            );
        }
    }
    Ok(())
}

pub(crate) fn ensure_no_symlink_components(root: &Path, relative: &Path) -> Result<()> {
    let mut current = root.to_path_buf();
    for component in relative.components() {
        current.push(component);
        if current.exists() {
            let metadata = fs::symlink_metadata(&current)?;
            if metadata.file_type().is_symlink() {
                bail!("refusing to patch through symlink {}", current.display());
            }
        }
    }
    Ok(())
}

fn resolve_matches(root: &Path, pattern: &str) -> Result<Vec<PathBuf>> {
    let matcher = Glob::new(pattern)
        .with_context(|| format!("invalid glob {pattern:?}"))?
        .compile_matcher();

    let mut matches = Vec::new();

    for entry in WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(|e| e.depth() != 1 || e.file_name() != ".modpack-manager")
    {
        let entry = entry?;
        let path = entry.path();
        if path == root {
            continue;
        }

        let relative = path
            .strip_prefix(root)
            .context("walked path escaped modpack root")?;

        if relative.starts_with(".modpack-manager") {
            continue;
        }

        if entry.file_type().is_symlink() {
            if matcher.is_match(slash_path(relative)) {
                bail!("refusing to patch symlink {}", path.display());
            }
            continue;
        }

        if matcher.is_match(slash_path(relative)) {
            matches.push(relative.to_path_buf());
        }
    }

    matches.sort_by(|a, b| a.components().count().cmp(&b.components().count()).then_with(|| a.cmp(b)));
    let mut minimal = Vec::<PathBuf>::new();

    for path in matches {
        if !minimal.iter().any(|parent| path.starts_with(parent)) {
            minimal.push(path);
        }
    }

    Ok(minimal)
}

fn desired_install_files(
    manifest: &PatchManifest,
    target: Target,
) -> Result<HashMap<PathBuf, String>> {
    let mut desired = HashMap::new();

    for operation in manifest
        .operations
        .iter()
        .filter(|operation| operation.applies_to(target))
    {
        let Operation::InstallFile {
            artifact,
            destination,
            ..
        } = operation
        else {
            continue;
        };

        let artifact = manifest
            .artifacts
            .iter()
            .find(|candidate| candidate.id == *artifact)
            .with_context(|| format!("missing artifact {artifact:?}"))?;
        let relative = PathBuf::from(destination);

        if let Some(existing) = desired.insert(relative.clone(), artifact.sha256.clone()) {
            if !existing.eq_ignore_ascii_case(&artifact.sha256) {
                bail!(
                    "conflicting managed artifacts target the same destination {}",
                    slash_path(&relative)
                );
            }
        }
    }

    Ok(desired)
}

fn toml_patch_needed(path: &Path, values: &BTreeMap<String, serde_json::Value>) -> Result<bool> {
    if !path.exists() {
        return Ok(true);
    }

    let source = fs::read_to_string(path)
        .with_context(|| format!("failed to read TOML {}", path.display()))?;
    let document = if source.trim().is_empty() {
        DocumentMut::new()
    } else {
        source
            .parse::<DocumentMut>()
            .with_context(|| format!("invalid TOML {}", path.display()))?
    };

    for (key, expected) in values {
        if !toml_value_matches(&document, key, expected)? {
            return Ok(true);
        }
    }

    Ok(false)
}

fn toml_value_matches(
    document: &DocumentMut,
    dotted_key: &str,
    expected: &serde_json::Value,
) -> Result<bool> {
    let parts: Vec<&str> = dotted_key.split('.').collect();
    let (leaf, parents) = parts.split_last().context("TOML key cannot be empty")?;

    let mut table = document.as_table();
    for part in parents {
        let Some(item) = table.get(part) else {
            return Ok(false);
        };
        table = item
            .as_table()
            .with_context(|| format!("TOML path component {part:?} is not a table"))?;
    }

    let Some(item) = table.get(leaf) else {
        return Ok(false);
    };

    let matches = match expected {
        serde_json::Value::Bool(value) => item.as_bool() == Some(*value),
        serde_json::Value::String(value) => item.as_str() == Some(value.as_str()),
        serde_json::Value::Number(value) => {
            if let Some(value) = value.as_i64() {
                item.as_integer() == Some(value)
            } else if let Some(value) = value.as_u64() {
                i64::try_from(value)
                    .ok()
                    .is_some_and(|value| item.as_integer() == Some(value))
            } else if let Some(value) = value.as_f64() {
                item.as_float() == Some(value)
            } else {
                false
            }
        }
        _ => bail!("patchToml supports only scalar boolean, numeric, and string values"),
    };

    Ok(matches)
}

fn render_patched_toml(
    path: &Path,
    values: &BTreeMap<String, serde_json::Value>,
) -> Result<Vec<u8>> {
    let source = if path.exists() {
        fs::read_to_string(path)
            .with_context(|| format!("failed to read TOML {}", path.display()))?
    } else {
        String::new()
    };

    let mut document = if source.trim().is_empty() {
        DocumentMut::new()
    } else {
        source
            .parse::<DocumentMut>()
            .with_context(|| format!("invalid TOML {}", path.display()))?
    };

    for (key, value) in values {
        set_toml_value(&mut document, key, value)
            .with_context(|| format!("failed to patch TOML key {key:?}"))?;
    }

    Ok(document.to_string().into_bytes())
}

fn extract_zip(
    archive_path: &Path,
    root: &Path,
    destination_relative: &Path,
    destination: &Path,
    clean_destination: bool,
) -> Result<()> {
    let file = File::open(archive_path)
        .with_context(|| format!("failed to open archive {}", archive_path.display()))?;
    let mut archive = ZipArchive::new(file)
        .with_context(|| format!("invalid zip archive {}", archive_path.display()))?;

    let mut entries = Vec::with_capacity(archive.len());
    for index in 0..archive.len() {
        let entry = archive.by_index(index)?;
        if is_zip_symlink(entry.unix_mode()) {
            bail!(
                "archive contains forbidden symlink entry {:?}",
                entry.name()
            );
        }
        let enclosed = entry
            .enclosed_name()
            .with_context(|| format!("archive contains unsafe path {:?}", entry.name()))?
            .to_path_buf();
        entries.push(enclosed);
    }

    if clean_destination && destination.exists() {
        remove_path(destination)?;
    }
    fs::create_dir_all(destination)?;

    for (index, enclosed) in entries.iter().enumerate() {
        let output_relative = destination_relative.join(enclosed);
        ensure_no_symlink_components(root, &output_relative)?;
        let output = root.join(&output_relative);

        let mut entry = archive.by_index(index)?;
        if entry.is_dir() {
            fs::create_dir_all(&output)?;
            continue;
        }

        if let Some(parent) = output.parent() {
            fs::create_dir_all(parent)?;
        }

        let mut target = File::create(&output)
            .with_context(|| format!("failed to create {}", output.display()))?;
        std::io::copy(&mut entry, &mut target)
            .with_context(|| format!("failed to extract {}", output.display()))?;
        target.flush()?;
    }

    Ok(())
}

fn is_zip_symlink(mode: Option<u32>) -> bool {
    mode.is_some_and(|mode| mode & 0o170000 == 0o120000)
}

fn write_state_atomic(root: &Path, state: &PatchState) -> Result<()> {
    let path = state_path(root, state.target);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }

    let temporary = path.with_extension("json.tmp");
    fs::write(&temporary, serde_json::to_vec_pretty(state)?)?;

    if path.exists() {
        fs::remove_file(&path)?;
    }
    fs::rename(&temporary, &path)?;
    Ok(())
}

fn state_path(root: &Path, target: Target) -> PathBuf {
    root.join(".modpack-manager")
        .join(format!("state-{}.json", target.as_str()))
}

fn operation_message(operation: &Operation) -> String {
    match operation {
        Operation::MigratePack { .. } => "Migrating the complete upstream pack".into(),
        Operation::RemoveMatching { pattern, .. } => format!("Removing paths matching {pattern}"),
        Operation::InstallFile { destination, .. } => format!("Installing {destination}"),
        Operation::ExtractZip { destination, .. } => format!("Updating {destination}"),
        Operation::WriteText { destination, .. } => format!("Writing {destination}"),
        Operation::PatchToml { destination, .. } => format!("Patching TOML {destination}"),
        Operation::PatchProperties { destination, .. } => {
            format!("Patching properties {destination}")
        }
        Operation::PatchYaml { destination, .. } => format!("Patching YAML {destination}"),
        Operation::PatchSnbt { destination, .. } => format!("Patching SNBT {destination}"),
    }
}

fn patch_toml_file(path: &Path, values: &BTreeMap<String, serde_json::Value>) -> Result<()> {
    fs::write(path, render_patched_toml(path, values)?)
        .with_context(|| format!("failed to write TOML {}", path.display()))
}

fn yaml_patch_needed(path: &Path, values: &BTreeMap<String, serde_json::Value>) -> Result<bool> {
    if !path.exists() {
        bail!("YAML file {} does not exist", path.display());
    }

    let source = fs::read_to_string(path)
        .with_context(|| format!("failed to read YAML {}", path.display()))?;
    Ok(render_patched_yaml(&source, values)? != source)
}

fn patch_yaml_file(path: &Path, values: &BTreeMap<String, serde_json::Value>) -> Result<()> {
    if !path.exists() {
        bail!("YAML file {} does not exist", path.display());
    }

    let source = fs::read_to_string(path)
        .with_context(|| format!("failed to read YAML {}", path.display()))?;
    let rendered = render_patched_yaml(&source, values)?;
    fs::write(path, rendered).with_context(|| format!("failed to write YAML {}", path.display()))
}

fn render_patched_yaml(
    source: &str,
    values: &BTreeMap<String, serde_json::Value>,
) -> Result<String> {
    let line_ending = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let had_trailing_newline = source.ends_with('\n');
    let mut lines: Vec<String> = source.lines().map(str::to_owned).collect();

    for (dotted_key, value) in values {
        let target: Vec<&str> = dotted_key.split('.').collect();
        let rendered_value = render_yaml_scalar(value)?;
        let mut stack: Vec<(usize, String)> = Vec::new();
        let mut matched_line = None;

        for (index, line) in lines.iter().enumerate() {
            let Some((indent, key, remainder)) = yaml_mapping_line(line) else {
                continue;
            };

            while stack
                .last()
                .is_some_and(|(parent_indent, _)| *parent_indent >= indent)
            {
                stack.pop();
            }

            let mut current: Vec<&str> = stack.iter().map(|(_, key)| key.as_str()).collect();
            current.push(key);

            if current == target {
                if matched_line.replace(index).is_some() {
                    bail!("YAML key {dotted_key:?} is ambiguous");
                }
                if matches!(remainder.trim_start().chars().next(), Some('|' | '>')) {
                    bail!("YAML key {dotted_key:?} is not a scalar value");
                }
            }

            let trimmed_remainder = remainder.trim();
            if trimmed_remainder.is_empty() || trimmed_remainder.starts_with('#') {
                stack.push((indent, key.to_owned()));
            }
        }

        let index =
            matched_line.with_context(|| format!("YAML key {dotted_key:?} was not found"))?;
        let line = &lines[index];
        let colon = line
            .find(':')
            .context("matched YAML mapping unexpectedly has no colon")?;
        let remainder = &line[colon + 1..];
        let inline_comment = yaml_inline_comment(remainder);
        let mut replacement = format!("{}: {}", &line[..colon], rendered_value);
        if let Some(comment) = inline_comment {
            replacement.push(' ');
            replacement.push_str(comment);
        }
        lines[index] = replacement;
    }

    let mut rendered = lines.join(line_ending);
    if had_trailing_newline {
        rendered.push_str(line_ending);
    }
    Ok(rendered)
}

fn yaml_mapping_line(line: &str) -> Option<(usize, &str, &str)> {
    let content = line.trim_start_matches(' ');
    let indent = line.len() - content.len();
    if content.is_empty() || content.starts_with('#') || content.starts_with('-') {
        return None;
    }

    let (raw_key, remainder) = content.split_once(':')?;
    let key = raw_key.trim();
    if key.is_empty()
        || !key
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || matches!(character, '_' | '-'))
    {
        return None;
    }

    Some((indent, key, remainder))
}

fn yaml_inline_comment(remainder: &str) -> Option<&str> {
    let mut single_quoted = false;
    let mut double_quoted = false;
    let mut escaped = false;

    for (index, character) in remainder.char_indices() {
        if double_quoted && escaped {
            escaped = false;
            continue;
        }
        if double_quoted && character == '\\' {
            escaped = true;
            continue;
        }
        if !double_quoted && character == '\'' {
            single_quoted = !single_quoted;
            continue;
        }
        if !single_quoted && character == '"' {
            double_quoted = !double_quoted;
            continue;
        }
        if character == '#' && !single_quoted && !double_quoted {
            let preceded_by_space = index == 0
                || remainder[..index]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_whitespace);
            if preceded_by_space {
                return Some(remainder[index..].trim_end());
            }
        }
    }

    None
}

fn render_yaml_scalar(value: &serde_json::Value) -> Result<String> {
    match value {
        serde_json::Value::Bool(value) => Ok(value.to_string()),
        serde_json::Value::Number(value) => Ok(value.to_string()),
        serde_json::Value::String(value) => {
            serde_json::to_string(value).context("failed to serialize YAML string scalar")
        }
        _ => bail!("patchYaml supports only scalar boolean, numeric, and string values"),
    }
}

fn resolve_runtime_destination(root: &Path, destination: &str) -> Result<PathBuf> {
    let rendered = if destination.contains("{levelName}") {
        let level_name = read_level_name(root)?;
        destination.replace("{levelName}", &level_name)
    } else {
        destination.to_owned()
    };

    let relative = PathBuf::from(&rendered);
    for component in relative.components() {
        match component {
            std::path::Component::Normal(_) | std::path::Component::CurDir => {}
            _ => bail!("runtime destination {rendered:?} escapes the modpack root"),
        }
    }
    if relative
        .components()
        .next()
        .and_then(|component| match component {
            std::path::Component::Normal(part) => part.to_str(),
            _ => None,
        })
        .is_some_and(|part| part.eq_ignore_ascii_case(".modpack-manager"))
    {
        bail!("runtime destination cannot target .modpack-manager");
    }
    Ok(relative)
}

fn read_level_name(root: &Path) -> Result<String> {
    let properties = root.join("server.properties");
    if !properties.exists() {
        return Ok("world".into());
    }

    let source = fs::read_to_string(&properties)
        .with_context(|| format!("failed to read {}", properties.display()))?;
    for raw_line in source.lines() {
        let line = raw_line.trim();
        if let Some(value) = line.strip_prefix("level-name=") {
            let value = value.trim();
            return Ok(if value.is_empty() { "world" } else { value }.to_owned());
        }
    }
    Ok("world".into())
}

fn snbt_patch_needed(
    path: &Path,
    values: &BTreeMap<String, serde_json::Value>,
    replace_all: bool,
) -> Result<bool> {
    if !path.exists() {
        bail!("SNBT file {} does not exist", path.display());
    }
    let source = fs::read_to_string(path)
        .with_context(|| format!("failed to read SNBT {}", path.display()))?;
    Ok(render_patched_snbt(&source, values, replace_all)? != source)
}

fn patch_snbt_file(
    path: &Path,
    values: &BTreeMap<String, serde_json::Value>,
    replace_all: bool,
) -> Result<()> {
    if !path.exists() {
        bail!("SNBT file {} does not exist", path.display());
    }
    let source = fs::read_to_string(path)
        .with_context(|| format!("failed to read SNBT {}", path.display()))?;
    let rendered = render_patched_snbt(&source, values, replace_all)?;
    fs::write(path, rendered).with_context(|| format!("failed to write SNBT {}", path.display()))
}

fn render_patched_snbt(
    source: &str,
    values: &BTreeMap<String, serde_json::Value>,
    replace_all: bool,
) -> Result<String> {
    let line_ending = if source.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let had_trailing_newline = source.ends_with('\n');
    let mut lines: Vec<String> = source.lines().map(str::to_owned).collect();

    for (key, value) in values {
        let rendered_value = render_snbt_scalar(value)?;
        let mut matches = Vec::new();

        for (index, line) in lines.iter().enumerate() {
            let content = line.trim_start_matches([' ', '\t']);
            if content.is_empty() || content.starts_with('#') {
                continue;
            }
            let Some((raw_key, _)) = content.split_once(':') else {
                continue;
            };
            if raw_key.trim() == key {
                matches.push(index);
            }
        }

        if matches.is_empty() {
            bail!("SNBT key {key:?} was not found");
        }
        if !replace_all && matches.len() != 1 {
            bail!("SNBT key {key:?} is ambiguous");
        }

        if !replace_all {
            matches.truncate(1);
        }
        for index in matches {
            let line = &lines[index];
            let colon = line
                .find(':')
                .context("matched SNBT mapping unexpectedly has no colon")?;
            let remainder = &line[colon + 1..];
            let inline_comment = yaml_inline_comment(remainder);
            let mut replacement = format!("{}: {}", &line[..colon], rendered_value);
            if let Some(comment) = inline_comment {
                replacement.push(' ');
                replacement.push_str(comment);
            }
            lines[index] = replacement;
        }
    }

    let mut rendered = lines.join(line_ending);
    if had_trailing_newline {
        rendered.push_str(line_ending);
    }
    Ok(rendered)
}

fn render_snbt_scalar(value: &serde_json::Value) -> Result<String> {
    match value {
        serde_json::Value::Bool(value) => Ok(value.to_string()),
        serde_json::Value::Number(value) => Ok(value.to_string()),
        serde_json::Value::String(value) => {
            serde_json::to_string(value).context("failed to serialize SNBT string scalar")
        }
        _ => bail!("patchSnbt supports only scalar boolean, numeric, and string values"),
    }
}

fn set_toml_value(
    document: &mut DocumentMut,
    dotted_key: &str,
    value: &serde_json::Value,
) -> Result<()> {
    let parts: Vec<&str> = dotted_key.split('.').collect();
    let (leaf, parents) = parts.split_last().context("TOML key cannot be empty")?;

    let mut table = document.as_table_mut();
    for part in parents {
        if !table.contains_key(part) {
            table.insert(part, Item::Table(Table::new()));
        }
        table = table
            .get_mut(part)
            .and_then(Item::as_table_mut)
            .with_context(|| format!("TOML path component {part:?} is not a table"))?;
    }

    let item = match value {
        serde_json::Value::Bool(value) => toml_value(*value),
        serde_json::Value::String(value) => toml_value(value.clone()),
        serde_json::Value::Number(value) => {
            if let Some(value) = value.as_i64() {
                toml_value(value)
            } else if let Some(value) = value.as_u64() {
                let value = i64::try_from(value).context("TOML integer exceeds i64 range")?;
                toml_value(value)
            } else if let Some(value) = value.as_f64() {
                toml_value(value)
            } else {
                bail!("unsupported numeric TOML value");
            }
        }
        _ => bail!("patchToml supports only scalar boolean, numeric, and string values"),
    };

    table.insert(leaf, item);
    Ok(())
}

fn emit(
    callback: &Option<ProgressCallback>,
    phase: PatchProgressPhase,
    message: String,
    current: usize,
    total: usize,
) {
    if let Some(callback) = callback {
        callback(PatchProgress {
            phase,
            message,
            current,
            total,
        });
    }
}

fn slash_path(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

fn safe_segment(value: &str) -> String {
    value
        .chars()
        .map(|character| {
            if character.is_ascii_alphanumeric() || matches!(character, '.' | '-' | '_') {
                character
            } else {
                '_'
            }
        })
        .collect()
}

fn remove_path(path: &Path) -> Result<()> {
    if !path.exists() {
        return Ok(());
    }

    let metadata = fs::symlink_metadata(path)?;
    if metadata.file_type().is_symlink() {
        bail!("refusing to remove symlink {}", path.display());
    }

    if metadata.is_dir() {
        fs::remove_dir_all(path)
            .with_context(|| format!("failed to remove directory {}", path.display()))?;
    } else {
        fs::remove_file(path)
            .with_context(|| format!("failed to remove file {}", path.display()))?;
    }

    Ok(())
}

fn copy_path(source: &Path, destination: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(source)?;
    if metadata.file_type().is_symlink() {
        bail!("refusing to back up symlink {}", source.display());
    }

    if metadata.is_dir() {
        fs::create_dir_all(destination)?;
        for entry in WalkDir::new(source).follow_links(false) {
            let entry = entry?;
            if entry.file_type().is_symlink() {
                bail!("refusing to back up symlink {}", entry.path().display());
            }

            let relative = entry.path().strip_prefix(source)?;
            if relative.as_os_str().is_empty() {
                continue;
            }

            let target = destination.join(relative);
            if entry.file_type().is_dir() {
                fs::create_dir_all(&target)?;
            } else {
                if let Some(parent) = target.parent() {
                    fs::create_dir_all(parent)?;
                }
                fs::copy(entry.path(), &target)?;
            }
        }
    } else {
        if let Some(parent) = destination.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::copy(source, destination)?;
    }

    Ok(())
}

#[derive(Debug)]
struct TouchedPath {
    relative: PathBuf,
    existed: bool,
}

pub(crate) struct Transaction {
    root: PathBuf,
    backup_root: PathBuf,
    touched: Vec<TouchedPath>,
}

impl Transaction {
    fn new(root: PathBuf, backup_root: PathBuf) -> Self {
        Self {
            root,
            backup_root,
            touched: Vec::new(),
        }
    }

    pub(crate) fn backup_once(
        &mut self,
        relative: &Path,
        progress: &Option<ProgressCallback>,
    ) -> Result<()> {
        if self
            .touched
            .iter()
            .any(|existing| relative.starts_with(&existing.relative))
        {
            return Ok(());
        }

        ensure_no_symlink_components(&self.root, relative)?;
        let source = self.root.join(relative);
        let existed = source.exists();

        emit(
            progress,
            PatchProgressPhase::BackingUp,
            format!("Backing up {}", slash_path(relative)),
            self.touched.len(),
            self.touched.len() + 1,
        );

        if existed {
            let destination = self.backup_root.join("files").join(relative);
            copy_path(&source, &destination)?;
        }

        self.touched.push(TouchedPath {
            relative: relative.to_path_buf(),
            existed,
        });

        Ok(())
    }

    fn rollback(&self, progress: &Option<ProgressCallback>) -> Result<()> {
        for (index, touched) in self.touched.iter().rev().enumerate() {
            emit(
                progress,
                PatchProgressPhase::Rollback,
                format!("Restoring {}", slash_path(&touched.relative)),
                index,
                self.touched.len(),
            );

            let destination = self.root.join(&touched.relative);
            remove_path(&destination)?;

            if touched.existed {
                let source = self.backup_root.join("files").join(&touched.relative);
                copy_path(&source, &destination)?;
            }
        }

        Ok(())
    }
}

fn render_properties_file(
    path: &Path,
    values: &BTreeMap<String, serde_json::Value>,
) -> Result<Vec<u8>> {
    let source = if path.exists() {
        fs::read(path)?
    } else {
        Vec::new()
    };
    crate::properties::render_patched_properties(&source, values)
        .with_context(|| format!("failed to patch properties {}", path.display()))
}

fn properties_patch_needed(
    path: &Path,
    values: &BTreeMap<String, serde_json::Value>,
) -> Result<bool> {
    let source = if path.exists() {
        fs::read(path)?
    } else {
        Vec::new()
    };
    Ok(crate::properties::render_patched_properties(&source, values)? != source)
}
