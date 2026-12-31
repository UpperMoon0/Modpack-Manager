//! A pack owns only the builds in its checksum-bound publication history.
//! An active ID always wins, including when a retired mod is reintroduced.
use super::{checked, hash, overlapping_folders, version, Manifest, BUNDLED};
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    fs,
    path::{Path, PathBuf},
};

#[derive(Deserialize, Clone)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Build {
    pub(super) id: String,
    pub(super) version: String,
    pub(super) tree_sha256: String,
}

pub(super) fn validate(builds: &[Build]) -> Result<()> {
    ensure!(builds.len() <= 512, "Oversized Stardew mod history");
    let mut seen = HashSet::new();
    for b in builds {
        version(&b.version)?;
        ensure!(
            (1..=100).contains(&b.id.len())
                && b.id.as_bytes()[0].is_ascii_alphanumeric()
                && b.id
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                && !b.id.ends_with('.')
                && !b.id.eq_ignore_ascii_case("SMAPI")
                && !BUNDLED.iter().any(|(_, id)| b.id.eq_ignore_ascii_case(id))
                && b.tree_sha256.len() == 64
                && b.tree_sha256
                    .bytes()
                    .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
                && seen.insert((b.id.to_ascii_lowercase(), &b.version, &b.tree_sha256)),
            "Invalid Stardew mod history"
        );
    }
    Ok(())
}

#[derive(Debug, Serialize)]
pub struct Removal {
    pub(super) folder: PathBuf,
    pub(super) id: String,
    pub(super) version: String,
    pub(super) files: usize,
    #[serde(skip)]
    pub(super) snapshot: String,
}

// Paths come only from the local scanner, never from the catalog. Hash
// sorted UTF-8 relative names, NUL and 64 ASCII digest bytes per file.
pub(super) fn digest(files: &BTreeMap<String, String>, include_config: bool) -> String {
    let mut result = Sha256::new();
    for (name, sha) in files {
        if !include_config && name.eq_ignore_ascii_case("config.json") {
            continue;
        }
        result.update(name.as_bytes());
        result.update([0]);
        result.update(sha.as_bytes());
    }
    hex::encode(result.finalize())
}

fn inventory(root: &Path, folder: &Path) -> Result<BTreeMap<String, String>> {
    let dir = checked(root, folder)?;
    ensure!(dir.is_dir(), "Missing retired mod {}", dir.display());
    let mut files = BTreeMap::new();
    let mut limit = super::PRIVATE_PAYLOAD_MAX;
    for (i, entry) in walkdir::WalkDir::new(&dir)
        .follow_root_links(false)
        .into_iter()
        .enumerate()
    {
        let entry = entry?;
        let path = entry.path();
        checked(root, path.strip_prefix(root)?)?;
        ensure!(i < 8192, "Too many entries in {}", dir.display());
        if entry.file_type().is_dir() {
            continue;
        }
        ensure!(
            entry.file_type().is_file(),
            "Unexpected entry at {}",
            path.display()
        );
        let name = path
            .strip_prefix(&dir)?
            .to_str()
            .context("Non-UTF-8 mod path")?;
        ensure!(
            !name.contains(':') && (cfg!(windows) || !name.contains('\\')),
            "Unexpected filename"
        );
        let name = name.replace('\\', "/");
        ensure!(
            !entry.file_name().eq_ignore_ascii_case("manifest.json") || name == "manifest.json",
            "Overlapping or nonstandard manifest at {}",
            path.display()
        );
        limit = limit
            .checked_sub(entry.metadata()?.len())
            .context("Oversized retired mod")?;
        files.insert(name, hash(&fs::read(path)?));
    }
    ensure!(
        files.contains_key("manifest.json"),
        "Missing manifest in {}",
        dir.display()
    );
    Ok(files)
}

impl Removal {
    pub(super) fn review(
        root: &Path,
        folder: PathBuf,
        found: Manifest,
        history: &[Build],
    ) -> Result<Self> {
        let files = inventory(root, &folder)?;
        let tree = digest(&files, false);
        ensure!(history.iter().any(|b| b.id.eq_ignore_ascii_case(&found.id) && b.version==found.version && b.tree_sha256==tree),
            "{} {} at {} differs from the retired pack versions. Move it outside Mods and review your local files before retrying.",
            found.id,found.version,folder.display());
        Ok(Self {
            folder,
            id: found.id,
            version: found.version,
            files: files.len(),
            snapshot: digest(&files, true),
        })
    }

    pub(super) fn verify(&self, root: &Path) -> Result<()> {
        ensure!(
            digest(&inventory(root, &self.folder)?, true) == self.snapshot,
            "Retired mod changed at {}. Review again.",
            self.folder.display()
        );
        Ok(())
    }

    pub(super) fn check_location(
        &self,
        root: &Path,
        active: &BTreeMap<PathBuf, PathBuf>,
    ) -> Result<()> {
        let path = root.join(&self.folder);
        for dir in active
            .keys()
            .chain(active.values())
            .map(|d| root.join(d))
            .chain(BUNDLED.iter().map(|(d, _)| root.join("Mods").join(d)))
        {
            ensure!(
                !overlapping_folders(&path, &dir),
                "Retired mod overlaps {}.",
                dir.display()
            );
        }
        Ok(())
    }
}
