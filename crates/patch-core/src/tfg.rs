use crate::schema::{validate_manifest, LauncherRequirements, Operation, PatchManifest, Target};
use crate::source::{load_text, load_text_fresh};
use anyhow::{bail, Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};

const TFG_FORK_RELEASE: &str = "https://raw.githubusercontent.com/UpperMoon0/TFG-Modern-Fork/refs/heads/nstut/stable/nstut/release.json";
const TFG_FORK_RAW_ROOT: &str = "https://raw.githubusercontent.com/UpperMoon0/TFG-Modern-Fork";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TfgResolvedMod {
    pub id: String,
    pub name: String,
    pub version: String,
    pub file_name: String,
    pub source: String,
    pub targets: Vec<Target>,
    pub url: String,
    pub sha256: String,
}

#[derive(Debug, Clone)]
pub struct TfgResolvedPatch {
    pub manifest: PatchManifest,
    pub mods: Vec<TfgResolvedMod>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ForkRelease {
    schema_version: u32,
    base_ref: String,
    branch: String,
    overlay_version: String,
    source_ref: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManagedModsFile {
    schema_version: u32,
    mods: Vec<ManagedMod>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManagedMod {
    id: String,
    name: String,
    version: String,
    repository: String,
    file_name: String,
    url: String,
    sha256: String,
    install_targets: Vec<Target>,
}

#[derive(Debug, Deserialize)]
struct ForkLockfile {
    mc_versions: Vec<String>,
    loaders: BTreeMap<String, String>,
}

fn bind_launcher_contract(manifest: &mut PatchManifest, release: &ForkRelease, lock: ForkLockfile) -> Result<()> {
    if lock.mc_versions.len() != 1 || lock.loaders.len() != 1 {
        bail!("TFG lockfile must declare exactly one Minecraft version and Forge loader");
    }
    let forge_version = lock.loaders.get("forge").context("TFG lockfile does not declare Forge")?;
    let launcher = LauncherRequirements {
        base_ref: release.base_ref.clone(),
        minecraft_version: lock.mc_versions[0].clone(),
        forge_version: forge_version.clone(),
    };
    if manifest.launcher.as_ref().is_some_and(|declared| declared != &launcher) {
        bail!("TFG manifest launcher metadata differs from its immutable lockfile");
    }
    manifest.launcher = Some(launcher);
    validate_manifest(manifest).context("TFG release launcher/base contract failed validation")?;
    crate::schema::require_server_base(manifest)?;
    let mut expected = None;
    for op in &manifest.operations {
        if let Operation::MigratePack { marker_content, .. } = op {
            let content: serde_json::Value = serde_json::from_str(marker_content)
                .context("invalid managed TFG base marker")?;
            if content["baseRef"].as_str() != Some(release.base_ref.as_str())
                || expected.is_some_and(|previous: &str| previous != marker_content.as_str())
            {
                bail!("TFG base marker contents disagree with the release or other target");
            }
            // Migration compares the shared marker byte for byte.
            expected = Some(marker_content.as_str());
        }
    }
    Ok(())
}

pub async fn resolve_tfg_patch() -> Result<TfgResolvedPatch> {
    let release_source = std::env::var("MODPACK_MANAGER_TFG_RELEASE")
        .unwrap_or_else(|_| TFG_FORK_RELEASE.to_owned());
    let release_body = load_text_fresh(&release_source)
        .await
        .context("failed to load the NsTut TFG stable release pointer")?;
    let release: ForkRelease = serde_json::from_str(&release_body)
        .context("NsTut TFG stable release pointer is invalid JSON")?;
    validate_release_metadata(&release, "stable release pointer")?;
    let (default_tag_release_source, default_manifest_source, default_managed_mods_source) =
        fork_tag_sources(&release.source_ref)?;
    let tag_release_source = std::env::var("MODPACK_MANAGER_TFG_TAG_RELEASE")
        .unwrap_or(default_tag_release_source);
    let tag_release_body = load_text(&tag_release_source)
        .await
        .context("failed to load the immutable NsTut TFG release metadata")?;
    let tag_release: ForkRelease = serde_json::from_str(&tag_release_body)
        .context("immutable NsTut TFG release metadata is invalid JSON")?;
    validate_release_pair(&release, &tag_release)?;

    let manifest_source = std::env::var("MODPACK_MANAGER_TFG_MANIFEST")
        .unwrap_or(default_manifest_source);
    let managed_mods_source = std::env::var("MODPACK_MANAGER_TFG_MANAGED_MODS")
        .unwrap_or(default_managed_mods_source);

    let manifest_body = load_text(&manifest_source)
        .await
        .context("failed to load the NsTut TFG fork manifest")?;
    let mut manifest: PatchManifest =
        serde_json::from_str(&manifest_body).context("NsTut TFG fork manifest is invalid JSON")?;
    validate_manifest(&manifest).context("NsTut TFG fork manifest failed validation")?;
    if manifest.version != release.overlay_version {
        bail!(
            "NsTut TFG stable pointer expects overlay {}, but manifest declares {}",
            release.overlay_version,
            manifest.version
        );
    }

    // Bind launcher requirements to the same immutable tag as the manifest.
    let lock_source = format!("{TFG_FORK_RAW_ROOT}/refs/tags/{}/pakku-lock.json", release.source_ref);
    let lock_body = load_text(&lock_source).await.context("failed to load immutable TFG launcher metadata")?;
    let lock: ForkLockfile = serde_json::from_str(&lock_body).context("invalid TFG Pakku lockfile")?;
    bind_launcher_contract(&mut manifest, &release, lock)?;

    let managed_body = load_text(&managed_mods_source)
        .await
        .context("failed to load the NsTut TFG managed-mod index")?;
    let managed: ManagedModsFile = serde_json::from_str(&managed_body)
        .context("NsTut TFG managed-mod index is invalid JSON")?;
    if managed.schema_version != 1 {
        bail!(
            "unsupported NsTut managed-mod schema {}; expected 1",
            managed.schema_version
        );
    }

    let mut ids = HashSet::new();
    let mut mods = Vec::with_capacity(managed.mods.len());
    for managed_mod in managed.mods {
        if !ids.insert(managed_mod.id.clone()) {
            bail!("duplicate managed TFG mod id {:?}", managed_mod.id);
        }
        mods.push(resolve_managed_mod(&manifest, managed_mod)?);
    }

    Ok(TfgResolvedPatch { manifest, mods })
}

fn validate_release_metadata(release: &ForkRelease, label: &str) -> Result<()> {
    if release.schema_version != 1 {
        bail!(
            "unsupported NsTut TFG {label} schema {}; expected 1",
            release.schema_version
        );
    }
    if release.base_ref.trim().is_empty()
        || release.branch.trim().is_empty()
        || release.overlay_version.trim().is_empty()
    {
        bail!("NsTut TFG {label} is missing required release metadata");
    }
    fork_tag_sources(&release.source_ref)?;
    Ok(())
}

fn validate_release_pair(pointer: &ForkRelease, immutable: &ForkRelease) -> Result<()> {
    validate_release_metadata(pointer, "stable release pointer")?;
    validate_release_metadata(immutable, "immutable tag release metadata")?;
    if pointer != immutable {
        bail!(
            "NsTut TFG stable pointer does not match immutable release metadata from {}",
            pointer.source_ref
        );
    }
    Ok(())
}

fn fork_tag_sources(source_ref: &str) -> Result<(String, String, String)> {
    if !source_ref.starts_with("nstut-")
        || !source_ref.chars().all(|character| {
            character.is_ascii_alphanumeric() || matches!(character, '.' | '_' | '-')
        })
    {
        bail!("NsTut TFG sourceRef contains unsafe characters");
    }

    let base = format!("{TFG_FORK_RAW_ROOT}/refs/tags/{source_ref}/nstut");
    Ok((
        format!("{base}/release.json"),
        format!("{base}/modpack-manager.patch.json"),
        format!("{base}/managed-mods.json"),
    ))
}

fn resolve_managed_mod(manifest: &PatchManifest, managed: ManagedMod) -> Result<TfgResolvedMod> {
    if managed.sha256.len() != 64
        || !managed
            .sha256
            .chars()
            .all(|character| character.is_ascii_hexdigit())
    {
        bail!("managed release {} has an invalid sha256", managed.id);
    }
    if !managed.url.starts_with("https://") {
        bail!("managed release {} has a non-HTTPS URL", managed.id);
    }

    let artifact = manifest
        .artifacts
        .iter()
        .find(|artifact| artifact.id == managed.id)
        .with_context(|| format!("fork manifest is missing artifact {}", managed.id))?;
    if artifact.url != managed.url
        || !artifact.sha256.eq_ignore_ascii_case(&managed.sha256)
        || artifact.file_name.as_deref() != Some(managed.file_name.as_str())
    {
        bail!(
            "fork manifest artifact {} does not match managed-mod metadata",
            managed.id
        );
    }

    let expected_destination = format!("mods/{}", managed.file_name);
    let installs = manifest
        .operations
        .iter()
        .filter_map(|operation| match operation {
            Operation::InstallFile {
                artifact,
                destination,
                targets,
            } if artifact == &managed.id => Some((destination, targets)),
            _ => None,
        })
        .collect::<Vec<_>>();
    if installs.len() != 1
        || installs[0].0 != &expected_destination
        || installs[0].1 != &managed.install_targets
    {
        bail!(
            "fork manifest install operation for {} does not match managed-mod metadata",
            managed.id
        );
    }

    let source = if let Some(project) = managed.repository.strip_prefix("modrinth:") {
        format!("Modrinth - {project}")
    } else {
        format!("GitHub - {}", managed.repository)
    };

    Ok(TfgResolvedMod {
        id: managed.id,
        name: managed.name,
        version: managed.version,
        file_name: managed.file_name,
        source,
        targets: managed.install_targets,
        url: managed.url,
        sha256: managed.sha256.to_ascii_lowercase(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::Artifact;

    fn fixture_manifest() -> PatchManifest {
        PatchManifest {
            schema_version: 1,
            id: "tfg-nstut-managed".into(),
            name: "TFG NsTut".into(),
            version: "1".into(),
            launcher: None,
            description: String::new(),
            required_paths: vec![],
            artifacts: vec![Artifact {
                id: "economy".into(),
                url: "https://example.invalid/economy.jar".into(),
                sha256: "a".repeat(64),
                file_name: Some("economy-forge.jar".into()),
            }],
            operations: vec![Operation::InstallFile {
                artifact: "economy".into(),
                destination: "mods/economy-forge.jar".into(),
                targets: vec![Target::Client, Target::Server],
            }],
        }
    }

    fn fixture_release() -> ForkRelease {
        ForkRelease {
            schema_version: 1,
            base_ref: "0.13.10".into(),
            branch: "nstut/0.13.10".into(),
            overlay_version: "0.13.10-nstut.2".into(),
            source_ref: "nstut-0.13.10.2".into(),
        }
    }

    fn fixture_mod() -> ManagedMod {
        ManagedMod {
            id: "economy".into(),
            name: "Economy".into(),
            version: "1.0.0".into(),
            repository: "UpperMoon0/Economy".into(),
            file_name: "economy-forge.jar".into(),
            url: "https://example.invalid/economy.jar".into(),
            sha256: "a".repeat(64),
            install_targets: vec![Target::Client, Target::Server],
        }
    }

    #[test]
    fn fork_tag_sources_reject_unsafe_refs_and_build_immutable_urls() {
        let (release, manifest, managed) = fork_tag_sources("nstut-0.13.10.2").unwrap();
        assert_eq!(
            release,
            "https://raw.githubusercontent.com/UpperMoon0/TFG-Modern-Fork/refs/tags/nstut-0.13.10.2/nstut/release.json"
        );
        assert_eq!(
            manifest,
            "https://raw.githubusercontent.com/UpperMoon0/TFG-Modern-Fork/refs/tags/nstut-0.13.10.2/nstut/modpack-manager.patch.json"
        );
        assert_eq!(
            managed,
            "https://raw.githubusercontent.com/UpperMoon0/TFG-Modern-Fork/refs/tags/nstut-0.13.10.2/nstut/managed-mods.json"
        );
        assert!(fork_tag_sources("../main").is_err());
        assert!(fork_tag_sources("refs/heads/main").is_err());
        assert!(fork_tag_sources("..").is_err());
        assert!(fork_tag_sources("0.13.10").is_err());
    }

    #[test]
    fn release_pair_requires_exact_immutable_metadata_match() {
        let pointer = fixture_release();
        validate_release_pair(&pointer, &pointer).unwrap();

        let mut drifted = pointer.clone();
        drifted.overlay_version = "0.13.10-nstut.3".into();
        let error = validate_release_pair(&pointer, &drifted).unwrap_err();
        assert!(error.to_string().contains("does not match immutable"));
    }

    #[test]
    fn release_metadata_rejects_missing_fields() {
        let mut release = fixture_release();
        release.branch.clear();
        assert!(validate_release_metadata(&release, "test release").is_err());
    }

    #[test]
    fn lockfile_drives_future_base_and_rejects_metadata_disagreement() {
        let mut release = fixture_release();
        release.base_ref = "0.13.20".into();
        release.overlay_version = "0.13.20-nstut.1".into();
        let mut manifest: PatchManifest = serde_json::from_value(serde_json::json!({
            "schemaVersion":1,"id":"tfg","name":"TFG","version":release.overlay_version,
            "requiredPaths":[".nstut-tfg-base-0.13.20"],
            "artifacts":[{"id":"base","url":"https://example.invalid/base.zip","sha256":"a".repeat(64)}],
            "operations":[{"type":"migratePack","artifact":"base","sourceFile":"mods/old.jar",
                "sourceSha256":"a".repeat(64),"targetFile":"mods/new.jar","targetSha256":"b".repeat(64),
                "marker":".nstut-tfg-base-0.13.20","markerContent":r#"{"baseRef":"0.13.20"}"#,"targets":["client"]}]
        })).unwrap();
        let lock = || serde_json::from_str::<ForkLockfile>(
            r#"{"mc_versions":["1.20.1"],"loaders":{"forge":"47.4.13"}}"#).unwrap();
        assert!(bind_launcher_contract(&mut manifest, &release, lock()).is_err());
        let mut server = manifest.operations[0].clone();
        if let Operation::MigratePack { targets, .. } = &mut server {
            *targets = vec![Target::Server];
        }
        manifest.operations.push(server.clone());
        bind_launcher_contract(&mut manifest, &release, lock()).unwrap();
        let mut duplicate = manifest.clone();
        duplicate.operations.push(server);
        assert!(bind_launcher_contract(&mut duplicate, &release, lock()).is_err());
        let mut inconsistent = manifest.clone();
        if let Operation::MigratePack { marker_content, .. } = &mut inconsistent.operations[1] {
            marker_content.push(' ');
        }
        assert!(bind_launcher_contract(&mut inconsistent, &release, lock()).is_err());
        let mut wrong_marker = manifest.clone();
        for op in &mut wrong_marker.operations {
            if let Operation::MigratePack { marker_content, .. } = op {
                *marker_content = r#"{"baseRef":"0.13.19"}"#.into();
            }
        }
        assert!(bind_launcher_contract(&mut wrong_marker, &release, lock()).is_err());
        assert_eq!(manifest.launcher.as_ref().unwrap().base_ref, "0.13.20");
        let wrong = serde_json::from_str::<ForkLockfile>(
            r#"{"mc_versions":["1.20.1"],"loaders":{"forge":"47.4.14"}}"#).unwrap();
        assert!(bind_launcher_contract(&mut manifest, &release, wrong).is_err());
        manifest.launcher = None;
        release.base_ref = "0.13.19".into();
        assert!(bind_launcher_contract(&mut manifest, &release, lock()).is_err());
    }

    #[test]
    fn managed_mod_must_match_fork_manifest_artifact_and_install() {
        let resolved = resolve_managed_mod(&fixture_manifest(), fixture_mod()).unwrap();
        assert_eq!(resolved.id, "economy");
        assert_eq!(resolved.source, "GitHub - UpperMoon0/Economy");
        assert_eq!(resolved.targets, vec![Target::Client, Target::Server]);
    }

    #[test]
    fn managed_mod_rejects_manifest_drift() {
        let mut managed = fixture_mod();
        managed.file_name = "economy-neoforge.jar".into();
        let error = resolve_managed_mod(&fixture_manifest(), managed).unwrap_err();
        assert!(error.to_string().contains("does not match"));
    }
}
