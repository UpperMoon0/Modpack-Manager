use super::{hash, version, MODS};
use crate::source::load_bytes;
use anyhow::{ensure, Context, Result};
use serde::Deserialize;
use std::sync::{Arc, Mutex};

#[derive(Deserialize, PartialEq, Debug)]
#[serde(rename_all = "camelCase")]
struct Release {
    schema_version: u32,
    base_ref: String,
    branch: String,
    overlay_version: String,
    source_ref: String,
    managed_mods_sha256: String,
    archive_sha256: String,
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
    folder: Option<String>,
    name: Option<String>,
    project: Option<u64>,
    file: Option<u64>,
}
pub struct Pack {
    pub version: String,
    pub digest: String,
    pub local_index: String,
    pub(super) extras: Vec<(String, String, String)>,
    pub versions: Vec<String>,
    pub archive: Arc<Vec<u8>>,
    pub logistics: Arc<Vec<u8>>,
    pub installer: Arc<Vec<u8>>,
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

fn check_extras(items: &[Mod]) -> Result<()> {
    let mut reserved = std::collections::HashSet::from(["smapi".to_owned()]);
    for (folder, id) in MODS.iter().map(|&(f, i, _)| (f, i)).chain(super::BUNDLED) {
        reserved.extend([folder.to_lowercase(), id.to_lowercase()]);
    }
    let mut names = std::collections::HashSet::from(["smapi".to_owned()]);
    names.extend(MODS.iter().map(|m| m.2.to_lowercase()));
    for item in items {
        version(&item.version)?;
        let folder = item.folder.as_deref().context("Missing mod folder")?;
        let name = item.name.as_deref().context("Missing display name")?;
        ensure!(
            item.source == "local"
                && item.url.is_none()
                && item.file.is_none()
                && item.project.is_none()
                && !name.is_empty()
                && name.trim() == name
                && names.insert(name.to_lowercase())
                && name.len() <= 128
                && !name.chars().any(char::is_control),
            "Invalid additional Stardew mod"
        );
        for key in [folder, item.id.as_str()] {
            ensure!(
                (1..=100).contains(&key.len())
                    && key.as_bytes()[0].is_ascii_alphanumeric()
                    && !key.ends_with('.')
                    && key
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
                    && !reserved.contains(&key.to_lowercase()),
                "Invalid or duplicate mod identifier"
            );
        }
        let stem = folder
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        ensure!(
            !matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
                && !(stem.len() == 4
                    && (stem.starts_with("COM") || stem.starts_with("LPT"))
                    && stem.as_bytes()[3].is_ascii_digit()),
            "Reserved folder"
        );
        reserved.extend([folder.to_lowercase(), item.id.to_lowercase()]);
    }
    Ok(())
}

fn check_catalog(pointer: &Release, bytes: &[u8]) -> Result<Catalog> {
    ensure!(
        pointer.managed_mods_sha256 == hash(bytes),
        "The tagged Stardew mod list changed"
    );
    let c: Catalog = serde_json::from_slice(bytes)?;
    ensure!(
        c.schema_version == 1 && (MODS.len() + 1..=256).contains(&c.mods.len()),
        "Unknown Stardew mod list"
    );
    for (i, item) in c.mods.iter().take(MODS.len() + 1).enumerate() {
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
    check_extras(&c.mods[MODS.len() + 1..])?;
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

// Cache one verified payload per component between preview and confirmation.
type Cache = Mutex<Option<(String, Arc<Vec<u8>>)>>;
static SMAPI: Cache = Mutex::new(None);
static LOGISTICS: Cache = Mutex::new(None);
static ARCHIVE: Cache = Mutex::new(None);

async fn verified(
    cache: &Cache,
    key: &str,
    name: &str,
    source: impl std::future::Future<Output = Result<Vec<u8>>>,
) -> Result<Arc<Vec<u8>>> {
    if let Some((digest, data)) = cache.lock().unwrap().as_ref() {
        if key == digest {
            return Ok(data.clone());
        }
    }
    let data = source.await?;
    ensure!(
        data.len() <= 64 * 1024 * 1024 && hash(&data) == key,
        "Checksum mismatch for {name}"
    );
    let bytes = Arc::new(data);
    *cache.lock().unwrap() = Some((key.to_owned(), bytes.clone()));
    Ok(bytes)
}

async fn download(item: &Mod, cache: &Cache) -> Result<Arc<Vec<u8>>> {
    let url = item.url.as_deref().context("Missing download URL")?;
    let digest = item
        .sha256
        .as_deref()
        .context("Missing download checksum")?;
    verified(cache, digest, &item.id, load_bytes(url)).await
}

#[derive(Deserialize)]
struct Channel {
    release: String,
    catalog: String,
    ticket: String,
}

async fn fetch(path: &str, limit: usize) -> Result<Vec<u8>> {
    let base = option_env!("MODPACK_MANAGER_STARDEW_BROKER")
        .context("Stardew is unavailable in this build. Install the configured Manager.")?;
    ensure!(
        base.starts_with("https://") && base.ends_with('/'),
        "Invalid Stardew service configuration"
    );
    let client = reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(60))
        .build()?;
    let safe = |e: reqwest::Error| e.without_url();
    let mut response = client
        .get(format!("{base}{path}"))
        .send()
        .await
        .map_err(safe)?;
    ensure!(
        response.status().is_success(),
        "Stardew service returned {}",
        response.status().as_u16()
    );
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(safe)? {
        ensure!(
            bytes.len() + chunk.len() <= limit,
            "Oversized Stardew response"
        );
        bytes.extend_from_slice(&chunk);
    }
    Ok(bytes)
}

async fn stable() -> Result<(Release, Catalog, String)> {
    let data: Channel = serde_json::from_slice(&fetch("stable", 131072).await?)?;
    let release = check_pointer(&data.release)?;
    let catalog = check_catalog(&release, data.catalog.as_bytes())?;
    ensure!(
        data.ticket.len() == 64 && data.ticket.bytes().all(|b| b.is_ascii_hexdigit()),
        "Invalid download ticket"
    );
    Ok((release, catalog, data.ticket))
}

pub async fn latest() -> Result<String> {
    Ok(stable().await?.0.overlay_version)
}

pub async fn resolve() -> Result<Pack> {
    let (release, catalog, ticket) = stable().await?;
    let archive = verified(
        &ARCHIVE,
        &release.archive_sha256,
        "Stardew pack",
        fetch(&format!("artifact/{ticket}"), 32 * 1024 * 1024),
    )
    .await?;
    let logistics = download(&catalog.mods[MODS.len()], &LOGISTICS).await?;
    let installer = download(&catalog.mods[0], &SMAPI).await?;
    Ok(Pack {
        version: release.overlay_version,
        digest: release.managed_mods_sha256,
        local_index: catalog.private_index_sha256,
        extras: catalog
            .mods
            .iter()
            .skip(MODS.len() + 1)
            .map(|m| {
                (
                    m.folder.clone().unwrap_or_default(),
                    m.id.clone(),
                    m.name.clone().unwrap_or_default(),
                )
            })
            .collect(),
        versions: catalog.mods.into_iter().map(|m| m.version).collect(),
        archive,
        logistics,
        installer,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn cache_only_reuses_verified_bytes_for_the_same_hash() {
        let cache = Mutex::new(None);
        let key = hash(b"ok");
        assert!(verified(&cache, &key, "test", async { Ok(vec![]) })
            .await
            .is_err());
        let data = verified(&cache, &key, "test", async { Ok(b"ok".to_vec()) })
            .await
            .unwrap();
        let cached = verified(&cache, &key, "test", async { panic!() })
            .await
            .unwrap();
        assert!(Arc::ptr_eq(&data, &cached));
        assert!(
            verified(&cache, &hash(b"new"), "test", async { Ok(b"ok".to_vec()) })
                .await
                .is_err()
        );
    }

    #[test]
    fn archive_extensions_are_scoped_and_unique() {
        let make = |folder: &str, source: &str| {
            serde_json::from_value(serde_json::json!({
                "id":"NsTut.A","folder":folder,"name":"A","source":source,"version":"1.0.0"
            }))
            .unwrap()
        };
        assert!(check_extras(&[]).is_ok());
        assert!(check_extras(&[make("A", "local")]).is_ok());
        for bad in [
            "../escape",
            "NUL.txt",
            "consolecommands",
            "ContentPatcher",
            "A.",
            "A:B",
            "",
        ] {
            assert!(check_extras(&[make(bad, "local")]).is_err());
        }
        assert!(check_extras(&[make("A", "github")]).is_err());
        assert!(check_extras(&[make("A", "local"), make("a", "local")]).is_err());
    }

    #[test]
    fn reject_moving_refs_and_replaced_catalog() {
        let pointer = r#"{"schemaVersion":1,"baseRef":"1.6.15","branch":"nstut/1.6.15","overlayVersion":"1.6.15-nstut.1","sourceRef":"nstut-1.6.15.1","managedModsSha256":"invalid","archiveSha256":"bad"}"#;
        assert!(check_pointer(&pointer.replace("nstut-1.6.15.1", "main")).is_err());
        assert!(check_catalog(&check_pointer(pointer).unwrap(), b"{}").is_err());
    }
}
