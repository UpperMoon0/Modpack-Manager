use super::{hash, version, MODS};
use crate::source::{load_bytes, load_text_fresh};
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::sync::{Arc, Mutex};

const REPO: &str = "https://raw.githubusercontent.com/UpperMoon0/Stardew-Valley-Modpack/refs";
#[derive(Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
struct Release {
    schema_version: u32,
    base_ref: String,
    branch: String,
    overlay_version: String,
    source_ref: String,
    managed_mods_sha256: String,
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Catalog {
    schema_version: u32,
    private_index_sha256: String,
    mods: Vec<Mod>,
}
#[derive(Deserialize)]
struct Mod {
    id: String,
    source: String,
    version: String,
    url: Option<String>,
    sha256: Option<String>,
    project: Option<u64>,
    file: Option<u64>,
}
pub struct Pack {
    pub version: String,
    pub digest: String,
    pub local_index: String,
    pub versions: Vec<String>,
    pub logistics: Vec<u8>,
    pub installer: Option<Arc<Vec<u8>>>,
}

fn check_pointer(text: &str) -> Result<Release> {
    let p: Release = serde_json::from_str(text)?;
    let (base, revision) = p
        .overlay_version
        .split_once("-nstut.")
        .context("Invalid Stardew release version")?;
    let number = revision.parse::<u32>()?;
    ensure!(
        p.schema_version == 1
            && base == "1.6.15"
            && number > 0
            && revision == number.to_string()
            && p.base_ref == base
            && p.branch == format!("nstut/{base}")
            && p.source_ref == format!("nstut-{base}.{number}"),
        "Incompatible Stardew release. Check for a Manager update."
    );
    Ok(p)
}

fn check_catalog(pointer: &Release, bytes: &[u8]) -> Result<Catalog> {
    ensure!(
        pointer.managed_mods_sha256 == hash(bytes),
        "The tagged Stardew mod list changed"
    );
    let c: Catalog = serde_json::from_slice(bytes)?;
    ensure!(
        c.schema_version == 1 && c.mods.len() == MODS.len() + 1,
        "Unknown Stardew mod list"
    );
    for (i, item) in c.mods.iter().enumerate() {
        version(&item.version)?;
        let id = if i == 0 { "SMAPI" } else { MODS[i - 1].1 };
        ensure!(item.id == id, "Expected {id} in the Stardew pack");
        if i > 0 && i < MODS.len() {
            ensure!(
                item.source == "local" && item.url.is_none(),
                "Expected local {id}"
            );
        }
    }
    let loader = &c.mods[0];
    let v = &loader.version;
    let official = format!(
        "https://github.com/Pathoschild/SMAPI/releases/download/{v}/SMAPI-{v}-installer.zip"
    );
    ensure!(
        loader.source == "github"
            && version(v)? >= [4, 4, 0]
            && loader.url.as_deref() == Some(official.as_str()),
        "Unexpected SMAPI source"
    );
    let sl = &c.mods[MODS.len()];
    let file = sl.file.context("Missing Simple Logistics release ID")?;
    ensure!(
        sl.source == "curseforge"
            && sl.project == Some(1884319)
            && sl.url.as_deref()
                == Some(&format!(
                    "https://edge.forgecdn.net/files/{}/{}/Simple-Logistics-{}.zip",
                    file / 1000,
                    file % 1000,
                    sl.version
                )),
        "Unexpected Simple Logistics source"
    );
    Ok(c)
}

async fn download(item: &Mod) -> Result<Vec<u8>> {
    let data = load_bytes(item.url.as_deref().context("Missing download URL")?).await?;
    ensure!(
        data.len() <= 64 * 1024 * 1024 && Some(hash(&data)) == item.sha256,
        "Checksum mismatch for {}",
        item.id
    );
    Ok(data)
}

// Keep the verified installer between preview and confirmation, never credentials.
type CachedInstaller = (String, Arc<Vec<u8>>);
static CACHE: Mutex<Option<CachedInstaller>> = Mutex::new(None);
async fn installer(item: &Mod) -> Result<Arc<Vec<u8>>> {
    let key = item.sha256.as_ref().context("Missing SMAPI digest")?;
    if let Some((digest, data)) = CACHE.lock().unwrap().as_ref() {
        if key == digest {
            return Ok(data.clone());
        }
    }
    let bytes = Arc::new(download(item).await?);
    *CACHE.lock().unwrap() = Some((key.clone(), bytes.clone()));
    Ok(bytes)
}

async fn stable() -> Result<(Release, Catalog)> {
    let text = load_text_fresh(&format!("{REPO}/heads/nstut/stable/nstut/release.json"))
        .await
        .context("Could not check Stardew stable release")?;
    let release = check_pointer(&text)?;
    let tag = format!("{REPO}/tags/{}/nstut", release.source_ref);
    let pinned: Release =
        serde_json::from_slice(&load_bytes(&format!("{tag}/release.json")).await?)?;
    ensure!(
        release == pinned,
        "Stardew stable pointer differs from its release tag"
    );
    let catalog = check_catalog(
        &release,
        &load_bytes(&format!("{tag}/managed-mods.json")).await?,
    )?;
    Ok((release, catalog))
}

pub async fn latest() -> Result<String> {
    Ok(stable().await?.0.overlay_version)
}

pub async fn resolve(need_loader: bool) -> Result<Pack> {
    let (release, catalog) = stable().await?;
    let logistics = download(&catalog.mods[MODS.len()]).await?;
    let installer = if need_loader {
        Some(installer(&catalog.mods[0]).await?)
    } else {
        None
    };
    Ok(Pack {
        version: release.overlay_version,
        digest: release.managed_mods_sha256,
        local_index: catalog.private_index_sha256,
        versions: catalog.mods.into_iter().map(|m| m.version).collect(),
        logistics,
        installer,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_moving_refs_and_replaced_catalog() {
        let pointer = r#"{"schemaVersion":1,"baseRef":"1.6.15","branch":"nstut/1.6.15","overlayVersion":"1.6.15-nstut.1","sourceRef":"nstut-1.6.15.1","managedModsSha256":"invalid"}"#;
        assert!(check_pointer(&pointer.replace("nstut-1.6.15.1", "main")).is_err());
        assert!(check_catalog(&check_pointer(pointer).unwrap(), b"{}").is_err());
    }
}
