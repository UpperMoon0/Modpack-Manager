//! Plan and apply a verified Stardew release without modifying saves.
mod platform;
mod retirement;
mod transaction;
use retirement::Removal;
use transaction::{change, commit, Changes};
mod channel;
use anyhow::{ensure, Context, Result};
pub use channel::{latest, Pack};
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{Cursor, Read, Seek},
    path::{Path, PathBuf},
};
use zip::ZipArchive;

const ART: &str = "[CP] Portrait Anime Mods OhoDavi";
const LOADER: &str = if cfg!(windows) {
    "StardewModdingAPI.exe"
} else {
    "StardewModdingAPI"
};
const LAUNCHER: &str = if cfg!(windows) {
    LOADER
} else {
    "StardewValley"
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
    pub removals: Vec<Removal>,
    pub changes: usize,
    pub write_bytes: u64,
    pub free_bytes: Option<u64>,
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

pub(crate) fn checked(root: &Path, rel: &Path) -> Result<PathBuf> {
    let mut path = root.to_owned();
    for part in std::iter::once(None).chain(rel.components().map(Some)) {
        if let Some(part) = part {
            ensure!(
                matches!(part, std::path::Component::Normal(_)),
                "Unsafe pack path"
            );
            path.push(part);
        }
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
            "Stardew Valley"
        },
    ] {
        let path = checked(root, Path::new(name))?;
        ensure!(
            path.is_file() && path.metadata()?.len() > 0,
            "Select the Stardew Valley game folder, not Mods. Missing {name}"
        );
    }
    ensure!(
        checked(root, Path::new("Content"))?.is_dir(),
        "Game Content folder is missing"
    );
    platform::validate_game(root)
}

type Files = BTreeMap<PathBuf, Vec<u8>>;
// Verified mod assets include full-size texture and audio files. Bound both
// individual decompression and the aggregate retained in the install plan.
const PRIVATE_ENTRY_MAX: u64 = 16 * 1024 * 1024;
const PRIVATE_PAYLOAD_MAX: u64 = 128 * 1024 * 1024;
impl Pack {
    fn mods(&self) -> impl Iterator<Item = (&str, &str, &str)> {
        self.entries
            .iter()
            .map(|(f, i, n)| (f.as_str(), i.as_str(), n.as_str()))
    }
}

fn private_files(
    archive: &[u8],
    expected: &str,
    entries: &[(String, String, String)],
) -> Result<Files> {
    private_files_with_budget(archive, expected, entries, PRIVATE_PAYLOAD_MAX)
}

fn private_files_with_budget(
    archive: &[u8],
    expected: &str,
    entries: &[(String, String, String)],
    mut remaining: u64,
) -> Result<Files> {
    let file = Cursor::new(archive);
    ensure!(archive.len() <= 64 * 1024 * 1024, "Unexpected pack size");
    let mut zip = ZipArchive::new(file)?;
    let index = read_entry(&mut zip, "files.json", 65536)?;
    ensure!(
        hash(&index) == expected,
        "This is not the verified Stardew pack."
    );
    let files: BTreeMap<String, String> = serde_json::from_slice(&index)?;
    let mut result = Files::new();
    for (name, sha) in files {
        let rel = Path::new(&name);
        ensure!(
            entries
                .iter()
                .filter(|m| m.1 != "NsTut.Automation")
                .map(|m| m.0.as_str())
                .any(|folder| rel.starts_with(Path::new("Mods").join(folder)))
                && name
                    .split('/')
                    .all(|s| !s.is_empty() && s != "." && !s.ends_with(['.', ' ']))
                && rel
                    .components()
                    .all(|p| matches!(p, std::path::Component::Normal(_)))
                && !name.contains([':', '\\']),
            "Unexpected local file"
        );
        let bytes = read_entry(&mut zip, &name, PRIVATE_ENTRY_MAX.min(remaining))?;
        ensure!(hash(&bytes) == sha, "Checksum mismatch for {name}");
        remaining -= bytes.len() as u64;
        result.insert(rel.into(), bytes);
    }
    Ok(result)
}

fn payload(loader: bool, root: &Path, pack: &Pack) -> Result<Files> {
    let mut result = private_files(&pack.archive, &pack.local_index, &pack.entries)?;
    if let Some(zip) = &pack.logistics {
        let mut logistics = ZipArchive::new(Cursor::new(zip.as_slice()))?;
        for name in ["manifest.json", "NsTut.Automation.dll"] {
            let rel = format!("NsTut.Automation/{name}");
            result.insert(
                Path::new("Mods").join(&rel),
                read_entry(&mut logistics, &rel, 16000000)?,
            );
        }
    }
    for (i, (folder, id, ..)) in pack.mods().enumerate() {
        let bytes = result
            .get(&Path::new("Mods").join(folder).join("manifest.json"))
            .context("Missing mod manifest")?;
        let found: Manifest =
            json5::from_str(std::str::from_utf8(bytes)?.trim_start_matches('\u{feff}'))?;
        ensure!(
            found.id == id && found.version == pack.versions[i + 1],
            "Wrong mod or version in {folder}"
        );
        if !pack.managed_history.is_empty() {
            let prefix = Path::new("Mods").join(folder);
            let mut files = BTreeMap::new();
            for (path, data) in &result {
                if let Ok(rel) = path.strip_prefix(&prefix) {
                    files.insert(
                        rel.to_str().context("Non-UTF-8 path")?.replace('\\', "/"),
                        hash(data),
                    );
                }
            }
            let tree = retirement::digest(&files, false);
            ensure!(
                pack.managed_history
                    .iter()
                    .any(|b| b.id == id && b.version == found.version && b.tree_sha256 == tree),
                "Published files for {id} do not match the managed history"
            );
        }
    }
    if loader {
        let bytes = pack.installer.as_slice();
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
            let data = read_entry(&mut inner, &path, 32000000)?;
            if path == "unix-launcher.sh" {
                platform::linux_launcher(root, &data, &mut result)?;
            } else {
                result.insert(path.into(), data);
            }
        }
        result.insert(
            "StardewModdingAPI.deps.json".into(),
            fs::read(root.join("Stardew Valley.deps.json"))?,
        );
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
// SMAPI uses BOM-aware .NET text reading, including Windows PowerShell's
// UTF-16LE default. Only local manifests and settings use this compatibility path.
fn local_json_text(raw: &[u8]) -> Result<String> {
    match raw {
        [0xff, 0xfe, 0, 0, rest @ ..] | [0, 0, 0xfe, 0xff, rest @ ..] => {
            let (units, tail) = rest.as_chunks::<4>();
            ensure!(tail.is_empty(), "Truncated UTF-32 JSON");
            units
                .iter()
                .map(|&word| {
                    let n = if raw[0] == 0xff {
                        u32::from_le_bytes(word)
                    } else {
                        u32::from_be_bytes(word)
                    };
                    char::from_u32(n).context("Invalid UTF-32 JSON")
                })
                .collect()
        }
        [0xff, 0xfe, rest @ ..] | [0xfe, 0xff, rest @ ..] => {
            let (units, tail) = rest.as_chunks::<2>();
            ensure!(tail.is_empty(), "Truncated UTF-16 JSON");
            let words = units.iter().map(|&word| {
                if raw[0] == 0xff {
                    u16::from_le_bytes(word)
                } else {
                    u16::from_be_bytes(word)
                }
            });
            Ok(char::decode_utf16(words).collect::<Result<String, _>>()?)
        }
        _ => Ok(std::str::from_utf8(raw)?.to_owned()),
    }
}
// Newtonsoft permits literal separators in strings even with comments or
// trailing commas. JSON5 allows them only outside strings. Preserve comments
// (including their line terminators) and already escaped characters.
fn quote_separators(raw: &str) -> std::borrow::Cow<'_, str> {
    if !raw.contains(['\u{2028}', '\u{2029}', '\n', '\r']) {
        return raw.into();
    }
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars().peekable();
    let mut quote = None;
    while let Some(ch) = chars.next() {
        if let Some(end) = quote {
            match ch {
                '\r' => out.push_str("\\r"),
                '\n' => out.push_str("\\n"),
                '\u{2028}' => out.push_str("\\u2028"),
                '\u{2029}' => out.push_str("\\u2029"),
                '\\' => {
                    out.push(ch);
                    out.extend(chars.next());
                }
                _ => {
                    out.push(ch);
                    if ch == end {
                        quote = None;
                    }
                }
            }
            continue;
        }
        out.push(ch);
        match ch {
            '"' | '\'' => quote = Some(ch),
            '/' if chars.next_if_eq(&'/').is_some() => {
                out.push('/');
                for c in chars.by_ref() {
                    // Only CR and LF terminate a Newtonsoft line comment.
                    out.push(if matches!(c, '\u{2028}' | '\u{2029}') {
                        ' '
                    } else {
                        c
                    });
                    if matches!(c, '\r' | '\n') {
                        break;
                    }
                }
            }
            '/' if chars.next_if_eq(&'*').is_some() => {
                out.push('*');
                while let Some(c) = chars.next() {
                    out.push(c);
                    if c == '*' && chars.next_if_eq(&'/').is_some() {
                        out.push('/');
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    out.into()
}
fn manifest(path: &Path) -> Result<Manifest> {
    ensure!(
        fs::metadata(path)?.len() < 1024 * 1024,
        "Oversized mod manifest"
    );
    let text = local_json_text(&fs::read(path)?)?;
    // The SMAPI JSON reader binds fields case-insensitively and trims IDs.
    // Preserve field order for repeated spellings. Keep pack verification
    // strict: this compatibility parser is for local installs only.
    struct LocalManifest;
    impl<'de> serde::de::Visitor<'de> for LocalManifest {
        type Value = Manifest;
        fn expecting(&self, fmt: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            fmt.write_str("a SMAPI manifest object")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut fields: A,
        ) -> Result<Manifest, A::Error> {
            let mut id = String::new();
            let mut version = String::new();
            while let Some(key) = fields.next_key::<String>()? {
                if key.eq_ignore_ascii_case("UniqueID") {
                    id = fields.next_value::<String>()?.trim().to_owned();
                } else if key.eq_ignore_ascii_case("Version") {
                    // Unsupported versions (including legacy objects) still
                    // identify the mod. Never silently install a second copy.
                    version = fields
                        .next_value::<Value>()?
                        .as_str()
                        .unwrap_or_default()
                        .trim()
                        .to_owned();
                } else {
                    fields.next_value::<serde::de::IgnoredAny>()?;
                }
            }
            Ok(Manifest { id, version })
        }
    }
    let parse = |raw: &str| {
        let raw = raw.trim_start_matches('\u{feff}');
        // Standard JSON permits literal line and paragraph separators in
        // strings. Use JSON5 only for extensions like comments and trailing commas.
        let mut json = serde_json::Deserializer::from_str(raw);
        if let Ok(parsed) = serde::Deserializer::deserialize_map(&mut json, LocalManifest) {
            if json.end().is_ok() {
                return Ok(parsed);
            }
        }
        let normalized = quote_separators(raw);
        let mut reader = json5::Deserializer::from_str(&normalized)?;
        serde::Deserializer::deserialize_map(&mut reader, LocalManifest)
    };
    // SMAPI JsonHelper retries smart delimiters only after a parse error.
    // Never rewrite punctuation in an otherwise valid JSON string.
    parse(&text)
        .or_else(|error| {
            if text.contains(['“', '”']) {
                parse(&text.replace(['“', '”'], "\""))
            } else {
                Err(error)
            }
        })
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

const BUNDLED: [(&str, &str); 2] = [
    ("ConsoleCommands", "SMAPI.ConsoleCommands"),
    ("SaveBackup", "SMAPI.SaveBackup"),
];

fn inspect_bundled(root: &Path, target: &str) -> Result<()> {
    for (folder, id) in BUNDLED {
        let dir = checked(root, &Path::new("Mods").join(folder))?;
        if dir.exists() && fs::read_dir(&dir)?.next().is_some() {
            let path = checked(&dir, Path::new("manifest.json"))?;
            let current = manifest(&path).with_context(|| {
                format!("Cannot identify the existing mod at {}", dir.display())
            })?;
            ensure!(
                current.id.eq_ignore_ascii_case(id),
                "Another mod uses Mods/{folder}"
            );
            ensure!(
                version(&current.version)? <= version(target)?,
                "Refusing to downgrade {id}"
            );
        }
    }
    Ok(())
}

pub async fn resolve(root: &Path) -> Result<Pack> {
    validate(root)?;
    channel::resolve().await
}

fn same_folder(actual: &Path, expected: &Path) -> bool {
    if actual == expected {
        return true;
    }
    #[cfg(windows)]
    {
        matches!((actual.canonicalize(),expected.canonicalize()), (Ok(a),Ok(b)) if a==b)
    }
    #[cfg(unix)]
    {
        // Linux can host case-insensitive filesystems too (e.g. Windows-backed
        // WSL mounts). realpath may preserve the spelling supplied by the caller.
        // Only accept an existing alias, never links or two planned names.
        use std::os::unix::fs::MetadataExt;
        let (Ok(a), Ok(b)) = (actual.symlink_metadata(), expected.symlink_metadata()) else {
            return false;
        };
        a.ino() != 0
            && (a.dev(), a.ino()) == (b.dev(), b.ino())
            && ((a.is_dir() && b.is_dir())
                || (a.is_file() && b.is_file() && a.nlink() == 1 && b.nlink() == 1))
    }
    #[cfg(not(any(unix, windows)))]
    {
        false
    }
}

fn overlapping_folders(a: &Path, b: &Path) -> bool {
    a.ancestors().any(|parent| same_folder(parent, b))
        || b.ancestors().any(|parent| same_folder(parent, a))
}

// Mirror SMAPI.Toolkit 4.5.2 ModScanner.GetModFolders, IsModSearchFolder
// and IsRelevant. A wrapper with a non-ignored file stops recursive scanning.
// Mods itself is always a search root, regardless of loose files there.
fn ignored_entry(name: &std::ffi::OsStr) -> bool {
    name.to_string_lossy().starts_with('.')
        || [
            "__folder_managed_by_vortex",
            "__MACOSX",
            "mcs",
            "desktop.ini",
            "Thumbs.db",
        ]
        .iter()
        .any(|ignored| name.eq_ignore_ascii_case(ignored))
}

fn ignored_file(path: &Path) -> bool {
    // FileInfo.Extension considers only the last suffix (.gz for .tar.gz).
    path.extension().is_some_and(|ext| {
        [
            "doc", "docx", "md", "rtf", "txt", "bmp", "gif", "ico", "jpeg", "jpg", "png", "psd",
            "tif", "xcf", "rar", "zip", "7z", "tar", "backup", "bak", "old", "url", "lnk",
        ]
        .iter()
        .any(|x| ext.eq_ignore_ascii_case(x))
    })
}

// Keep looking for misplaced manifests behind blocked wrappers to explain
// those installs, but never descend into links. A link hiding a potential
// active mod is ambiguous; an unrelated link in a mod's assets is not.
fn local_manifests(mods: &Path) -> Result<Vec<(PathBuf, bool)>> {
    let mut paths = Vec::new();
    let mut pending = vec![(mods.to_owned(), true)];
    while let Some((dir, reachable)) = pending.pop() {
        let mut children = Vec::new();
        let mut blocked = false;
        let mut links = Vec::new();
        for item in fs::read_dir(&dir)? {
            let item = item?;
            if ignored_entry(&item.file_name()) {
                continue;
            }
            let path = item.path();
            let kind = item.file_type()?;
            #[cfg(windows)]
            let linked = {
                use std::os::windows::fs::MetadataExt;
                item.metadata()?.file_attributes() & 0x400 != 0
            };
            #[cfg(not(windows))]
            let linked = kind.is_symlink();
            if kind.is_dir() || linked && path.is_dir() {
                if linked {
                    links.push(path);
                } else {
                    children.push(path);
                }
                continue;
            }
            if !ignored_file(&path) {
                blocked = true;
            }
            if item.file_name().eq_ignore_ascii_case("manifest.json") && (!linked || reachable) {
                paths.push((path, reachable && dir != mods));
            }
        }
        let search = reachable && (dir == mods || !blocked);
        if search {
            if let Some(link) = links.first() {
                anyhow::bail!("Cannot identify mods behind linked folder {}. Use a regular mod folder instead.",link.display());
            }
        }
        pending.extend(children.into_iter().map(|p| (p, search)));
    }
    Ok(paths)
}

fn ensure_discoverable(mods: &Path, target: &Path) -> Result<()> {
    for parent in target.ancestors().skip(1).take_while(|p| *p != mods) {
        for item in fs::read_dir(parent)? {
            let file = item?;
            if file.file_type()?.is_dir() || ignored_entry(&file.file_name()) {
                continue;
            }
            let path = file.path();
            let ignored = ignored_file(&path);
            ensure!(
                ignored,
                "SMAPI won't load {} because {} blocks scanning. Move the mod to its own folder directly under Mods.",
                target.display(),
                path.display()
            );
        }
    }
    Ok(())
}

// A SMAPI UniqueID, not a manually chosen folder name, identifies a mod.
// Update a single existing installation in place so configs and extra files
// remain where the mod expects them. A true duplicate still needs intervention.
fn installed_folders(
    root: &Path,
    pack: &Pack,
    install_loader: bool,
    removals: &mut Vec<Removal>,
) -> Result<BTreeMap<PathBuf, PathBuf>> {
    let mods = checked(root, Path::new("Mods"))?;
    let mut folders = BTreeMap::new();
    let mut all = Vec::new();
    if mods.exists() {
        ensure!(mods.is_dir(), "Mods must be a directory");
        for (candidate, discoverable) in local_manifests(&mods)? {
            let path = checked(root, candidate.strip_prefix(root)?)?;
            let dir = path.parent().context("Missing mod folder")?;
            if dir != mods {
                all.push(dir.to_owned());
            }
            // A locked, unreadable or oversized active manifest has unknown
            // identity. Never assume absence and create a second install.
            let found = match manifest(&path) {
                Ok(value) => value,
                Err(_) if !discoverable => continue,
                Err(e) => {
                    return Err(e).with_context(|| {
                        format!("Cannot identify Stardew mod at {}", path.display())
                    })
                }
            };
            if discoverable
                && pack
                    .managed_history
                    .iter()
                    .any(|b| b.id.eq_ignore_ascii_case(&found.id))
                && !pack
                    .mods()
                    .any(|(_, id, _)| found.id.eq_ignore_ascii_case(id))
            {
                removals.push(Removal::review(
                    root,
                    dir.strip_prefix(root)?.to_owned(),
                    found,
                    &pack.managed_history,
                )?);
                continue;
            }
            for (folder, id, ..) in pack.mods() {
                if found.id.eq_ignore_ascii_case(id) {
                    let expected = Path::new("Mods").join(folder);
                    ensure!(dir != mods, "Move {id} into a dedicated mod folder");
                    // Do not create a second manifest with different casing.
                    let standard = checked(root, &dir.strip_prefix(root)?.join("manifest.json"))?;
                    ensure!(
                        standard.is_file(),
                        "Rename the manifest for {id} to manifest.json"
                    );
                    let actual = dir.strip_prefix(root)?.to_owned();
                    ensure!(
                        folders.insert(expected, actual).is_none(),
                        "Multiple installations of {id} exist. Keep just one mod folder."
                    );
                }
            }
            if install_loader {
                for (folder, id) in BUNDLED {
                    if found.id.eq_ignore_ascii_case(id) {
                        ensure!(same_folder(dir, &mods.join(folder)),
                                "{id} is already installed in {}. Move it to Mods/{folder} to avoid duplicates.",
                                path.display());
                    }
                }
            }
        }
    }
    for (folder, ..) in pack.mods() {
        let expected = Path::new("Mods").join(folder);
        let canonical = checked(root, &expected)?;
        let actual = folders.entry(expected.clone()).or_insert(expected);
        let target = checked(root, actual)?;
        ensure!(
            !ignored_entry(folder.as_ref()),
            "SMAPI ignores Mods/{folder}"
        );
        // Even a canonical install must not turn a collection into a single
        // mod that hides an existing child from SMAPI.
        for other in &all {
            if !same_folder(&target, other) {
                ensure!(
                    !overlapping_folders(&target, other),
                    "Overlapping mod folders at {}",
                    target.display()
                );
            }
        }
        if !same_folder(&target, &canonical) {
            ensure_discoverable(&mods, &target)?;
            // Never repurpose another managed mod's intended destination.
            for (other, ..) in pack.mods() {
                let reserved = mods.join(other);
                if !same_folder(&canonical, &reserved) {
                    ensure!(
                        !overlapping_folders(&target, &reserved),
                        "Conflicting managed mod folder at {}",
                        target.display()
                    );
                }
            }
            if install_loader {
                for (other, _) in BUNDLED {
                    let reserved = mods.join(other);
                    ensure!(
                        !overlapping_folders(&target, &reserved),
                        "Conflicting SMAPI mod folder at {}",
                        target.display()
                    );
                }
            }
        }
    }
    Ok(folders)
}

fn installed_path(rel: &Path, folders: &BTreeMap<PathBuf, PathBuf>) -> PathBuf {
    for (expected, actual) in folders {
        if let Ok(rest) = rel.strip_prefix(expected) {
            return actual.join(rest);
        }
    }
    rel.to_owned()
}

// On case-sensitive disks SMAPI can still resolve assets case-insensitively.
// Refuse aliases before staging; never create a second spelling and let
// enumeration order decide which config, content file or manifest loads.
#[derive(Default)]
struct SpellingIndex(BTreeMap<PathBuf, BTreeMap<String, Vec<std::ffi::OsString>>>);
impl SpellingIndex {
    fn check(&mut self, root: &Path, rel: &Path) -> Result<()> {
        if !rel.starts_with("Mods") {
            return Ok(());
        }
        let mut parent = root.to_path_buf();
        for part in rel.iter() {
            let entries = match self.0.entry(parent.clone()) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let mut names = BTreeMap::<String, Vec<_>>::new();
                    if parent.try_exists()? {
                        for member in fs::read_dir(&parent)? {
                            let name = member?.file_name();
                            names
                                .entry(name.to_string_lossy().to_lowercase())
                                .or_default()
                                .push(name);
                        }
                    }
                    e.insert(names)
                }
            };
            let key = part.to_string_lossy().to_lowercase();
            let path = parent.join(part);
            if let Some(names) = entries.get(&key) {
                ensure!(
                    names.len() == 1
                        && (names[0] == part || same_folder(&path, &parent.join(&names[0]))),
                    "Ambiguous letter casing for {}. Check names in {} before repairing.",
                    path.display(),
                    parent.display()
                );
            } else {
                // Also reserve planned names for the rest of this review.
                entries.insert(key, vec![part.to_owned()]);
            }
            parent = path;
        }
        Ok(())
    }
}

fn inspect(root: &Path, pack: &Pack) -> Result<(StardewPlan, Changes)> {
    validate(root)?;
    let installed = platform::loader_version(root)?;
    let install_loader = match installed.as_deref() {
        None => true,
        Some(v) => version(v)? <= version(&pack.versions[0])?,
    };
    if install_loader {
        inspect_bundled(root, &pack.versions[0])?;
    } else {
        // Don't mix files from the pinned installer into a newer runtime.
        checked_smapi_launcher(root, LAUNCHER)?;
        require_runtime_files(root)?;
    }
    let mut removals = Vec::new();
    let folders = installed_folders(root, pack, install_loader, &mut removals)?;
    removals.sort_by(|a, b| a.folder.cmp(&b.folder));
    for item in &removals {
        item.check_location(root, &folders)?;
    }
    let mut spellings = SpellingIndex::default();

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
    for (i, (folder, id, name)) in pack.mods().enumerate() {
        let target = pack.versions[i + 1].as_str();
        let canonical = Path::new("Mods").join(folder).join("manifest.json");
        let rel = installed_path(&canonical, &folders);
        let path = checked(root, &rel)?;
        spellings.check(root, &rel)?;
        let installed = if path.exists() {
            let current = manifest(&path)?;
            ensure!(
                current.id.eq_ignore_ascii_case(id),
                "Another mod uses Mods/{folder}"
            );
            ensure!(
                version(&current.version).with_context(|| format!(
                    "Cannot compare the installed version of {name} at {}",
                    path.display()
                ))? <= version(target)?,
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
    let mut changes = Changes::new();
    let mut fingerprint = Sha256::new();
    fingerprint.update(root.as_os_str().as_encoded_bytes());
    fingerprint.update(&pack.digest);
    fingerprint.update(&pack.version);
    for item in &removals {
        fingerprint.update(b"\0retire\0");
        fingerprint.update(item.folder.as_os_str().as_encoded_bytes());
        fingerprint.update([0]);
        fingerprint.update(&item.snapshot);
    }
    for (expected, actual) in &folders {
        fingerprint.update(expected.as_os_str().as_encoded_bytes());
        fingerprint.update([0]);
        fingerprint.update(actual.as_os_str().as_encoded_bytes());
        fingerprint.update([0]);
    }
    for (canonical, mut bytes) in payload(install_loader, root, pack)? {
        let rel = installed_path(&canonical, &folders);
        let path = checked(root, &rel)?;
        spellings.check(root, &rel)?;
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
        if canonical == Path::new("Mods").join(ART).join("config.json") {
            if !pack
                .mods()
                .any(|(_, id, _)| id == "NsTut.PennyPortraitOverride")
            {
                // No override to reconcile: leave the player's settings alone.
                continue;
            }
            if let Some(old) = &previous {
                let text = local_json_text(old).context("Cannot decode portrait settings")?;
                let mut cfg: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
                    .context("Cannot safely merge portrait settings")?;
                ensure!(cfg.is_object(), "Invalid portrait settings");
                if cfg["Penny"] == "disabled" && cfg["EnableMod"] == "true" {
                    continue;
                }
                cfg["Penny"] = "disabled".into();
                cfg["EnableMod"] = "true".into();
                bytes = serde_json::to_vec_pretty(&cfg)?;
            }
        }
        // Preserve local settings when adopting a manually installed mod.
        // The portraits patch above still merges its required keys.
        if rel != canonical
            && canonical.components().count()==3 // Mods/<mod>/config.json, never assets/config.json
            && canonical
                .file_name()
                .is_some_and(|name| name.eq_ignore_ascii_case("config.json"))
            && canonical != Path::new("Mods").join(ART).join("config.json")
            && previous.is_some()
        {
            continue;
        }
        let Some(edit) = change(&rel, &path, previous.as_deref(), bytes)? else {
            continue;
        };
        let index = pack
            .mods()
            .position(|(dir, ..)| canonical.starts_with(Path::new("Mods").join(dir)))
            .map_or(0, |i| i + 1);
        components[index].changes += 1;
        fingerprint.update(rel.to_string_lossy().as_bytes());
        fingerprint.update(previous.as_deref().map(hash).unwrap_or_default());
        fingerprint.update(hash(&edit.bytes));
        changes.insert(rel, edit);
    }
    Ok((
        StardewPlan {
            version: pack.version.clone(),
            components,
            changes: changes.len() + removals.iter().map(|r| r.files).sum::<usize>(),
            removals,
            write_bytes: changes.values().map(|v| v.bytes.len() as u64).sum(),
            free_bytes: fs2::available_space(root).ok(),
            fingerprint: hex::encode(fingerprint.finalize()),
            backup: None,
            launcher: root.join(LAUNCHER),
        },
        changes,
    ))
}

// Steam verification can restore the vanilla Linux wrapper while leaving the
// SMAPI DLL in place. Check both the wrapper and its executable before Play.
fn checked_smapi_launcher(root: &Path, launcher: &str) -> Result<PathBuf> {
    let executable = |name: &str| -> Result<PathBuf> {
        let path = checked(root, Path::new(name))?;
        ensure!(
            path.is_file() && path.metadata()?.len() > 0,
            "Repair SMAPI first. Missing or empty {name}"
        );
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            ensure!(
                path.metadata()?.permissions().mode() & 0o100 != 0,
                "Repair SMAPI first. {name} is not executable"
            );
        }
        Ok(path)
    };
    let loader = executable(LOADER)?;
    if launcher == LOADER {
        return Ok(loader);
    }
    let wrapper = executable(launcher)?;
    ensure!(
        wrapper.metadata()?.len() <= 65536
            && fs::read_to_string(&wrapper)?.lines().any(|line| {
                !line.trim_start().starts_with('#') && line.contains("StardewModdingAPI")
            }),
        "Restore the SMAPI launcher before playing"
    );
    Ok(wrapper)
}

fn require_runtime_files(root: &Path) -> Result<()> {
    for name in [
        "StardewModdingAPI.deps.json",
        "StardewModdingAPI.runtimeconfig.json",
        "smapi-internal/SMAPI.Toolkit.dll",
        "smapi-internal/Mono.Cecil.dll",
        "smapi-internal/0Harmony.dll",
        "smapi-internal/config.json",
    ] {
        let path = checked(root, Path::new(name))?;
        ensure!(
            path.is_file() && path.metadata()?.len() > 0,
            "Repair your SMAPI installation first. Missing or empty {name}"
        );
    }
    Ok(())
}

pub fn launcher_path(root: &Path) -> Result<PathBuf> {
    validate(root)?;
    ensure!(
        platform::loader_version(root)?.is_some(),
        "Install SMAPI before playing"
    );
    require_runtime_files(root)?;
    checked_smapi_launcher(root, LAUNCHER)
}

pub fn plan(root: &Path, pack: &Pack) -> Result<StardewPlan> {
    Ok(inspect(root, pack)?.0)
}

pub fn apply(root: &Path, expected: &str, pack: &Pack) -> Result<StardewPlan> {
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
    let (mut review, changes) = inspect(root, pack)?;
    ensure!(
        review.fingerprint == expected,
        "The release or game files changed. Review the pack again."
    );
    if review.changes > 0 {
        review.backup = Some(commit(root, changes, &manager, &review.removals)?);
    }
    Ok(review)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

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
        let mut changes = Changes::new();
        for (name, prev) in [("a", Some(b"previous".as_slice())), ("b/file", None)] {
            let rel = Path::new(name);
            changes.insert(
                rel.to_owned(),
                change(rel, &root.join(rel), prev, b"updated".to_vec())
                    .unwrap()
                    .unwrap(),
            );
        }
        assert!(commit(root, changes, root, &[]).is_err());
        assert_eq!(fs::read(root.join("a")).unwrap(), b"previous");
    }

    #[test]
    fn mod_folder_identity_follows_filesystem() {
        let d = tempfile::tempdir().unwrap();
        let actual = d.path().join("contentpatcher");
        let expected = d.path().join("ContentPatcher");
        fs::create_dir(&actual).unwrap();
        assert_eq!(same_folder(&actual, &expected), expected.exists());
        if !expected.exists() {
            fs::create_dir(&expected).unwrap();
            assert!(!same_folder(&actual, &expected));
        }
        assert!(!same_folder(&actual, &d.path().join("Moved")));
    }

    #[test]
    fn linux_play_rejects_vanilla_wrapper_and_missing_loader() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let root = temp.path();
        let wrapper = root.join("StardewValley");
        let loader = root.join(LOADER);
        fs::write(
            &wrapper,
            "#!/bin/sh\n# StardewModdingAPI\n./'Stardew Valley'",
        )?;
        fs::write(&loader, "loader")?;
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&wrapper, fs::Permissions::from_mode(0o755))?;
            fs::set_permissions(&loader, fs::Permissions::from_mode(0o755))?;
        }
        assert!(checked_smapi_launcher(root, "StardewValley").is_err());
        fs::write(&wrapper, "#!/bin/sh\n./StardewModdingAPI")?;
        assert_eq!(checked_smapi_launcher(root, "StardewValley")?, wrapper);
        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&loader, fs::Permissions::from_mode(0o644))?;
            assert!(checked_smapi_launcher(root, "StardewValley").is_err());
        }
        fs::remove_file(loader)?;
        assert!(checked_smapi_launcher(root, "StardewValley").is_err());
        Ok(())
    }

    #[test]
    fn bundled_mod_conflicts_block_replacement() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        let folder = root.join("Mods/SaveBackup");
        fs::create_dir_all(&folder).unwrap();
        let path = folder.join("manifest.json");
        for (id, version, ok) in [
            ("different.mod", "1.0.0", false),
            ("SMAPI.SaveBackup", "4.6.0", false),
            ("SMAPI.SaveBackup", "4.5.2", true),
        ] {
            fs::write(
                &path,
                serde_json::json!({"UniqueID":id,"Version":version}).to_string(),
            )
            .unwrap();
            assert_eq!(inspect_bundled(root, "4.5.2").is_ok(), ok);
        }
    }

    #[test]
    fn additional_files_require_declared_folder_and_digest() {
        let path = "Mods/Example/manifest.json";
        let index = serde_json::to_vec(&BTreeMap::from([(path, hash(b"test"))])).unwrap();
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in [("files.json", index.as_slice()), (path, b"test".as_slice())] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(data).unwrap();
        }
        let data = zip.finish().unwrap().into_inner();
        let extras = [("Example".into(), "Author.Mod".into(), "Example".into())];
        assert!(private_files(&data, &hash(&index), &[]).is_err());
        assert!(private_files(&data, "bad", &extras).is_err());
        assert_eq!(
            private_files(&data, &hash(&index), &extras).unwrap()[Path::new(path)],
            b"test"
        );
    }

    fn indexed_asset_archive(assets: &[(&str, &[u8])]) -> (Vec<u8>, String) {
        let index = serde_json::to_vec(
            &assets
                .iter()
                .map(|(name, bytes)| (*name, hash(bytes)))
                .collect::<BTreeMap<_, _>>(),
        )
        .unwrap();
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        zip.start_file("files.json", options).unwrap();
        zip.write_all(&index).unwrap();
        for (name, data) in assets {
            zip.start_file(*name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        (zip.finish().unwrap().into_inner(), hash(&index))
    }

    fn mod_fixture(root: &Path) -> Pack {
        let id = "MindMeltMax.ChangeFarmCaves";
        let assets: &[(&str, &[u8])] = &[
            (
                "Mods/ChangeFarmCaves/manifest.json",
                br#"{"UniqueID":"MindMeltMax.ChangeFarmCaves","Version":"1.1.1"}"#,
            ),
            ("Mods/ChangeFarmCaves/ChangeFarmCaves.dll", b"new dll"),
            (
                "Mods/ChangeFarmCaves/assets/config.json",
                b"new shipped asset",
            ),
            ("Mods/ChangeFarmCaves/config.json", br#"{"custom":false}"#),
        ];
        let (archive, local_index) = indexed_asset_archive(assets);
        let inner = zip::ZipWriter::new(Cursor::new(Vec::new()))
            .finish()
            .unwrap()
            .into_inner();
        let mut installer = zip::ZipWriter::new(Cursor::new(Vec::new()));
        let platform = if cfg!(windows) { "windows" } else { "linux" };
        installer
            .start_file(
                format!("SMAPI 4.5.2 installer/internal/{platform}/install.dat"),
                zip::write::SimpleFileOptions::default(),
            )
            .unwrap();
        installer.write_all(&inner).unwrap();
        let installer = installer.finish().unwrap().into_inner();
        fs::create_dir(root.join("Content")).unwrap();
        for file in [
            "Stardew Valley.dll",
            "Stardew Valley.runtimeconfig.json",
            if cfg!(windows) {
                "Stardew Valley.exe"
            } else {
                "Stardew Valley"
            },
        ] {
            fs::write(root.join(file), b"fixture").unwrap();
        }
        let rid = if cfg!(windows) {
            "win-x64"
        } else {
            "linux-x64"
        };
        let key = format!("net/{rid}");
        fs::write(root.join("Stardew Valley.deps.json"),
            serde_json::json!({"runtimeTarget":{"name":key},"targets":{(key):{"Stardew Valley/1.6.15.24356":{}}}}).to_string()).unwrap();
        Pack {
            managed_history: vec![],
            version: "1.6.15-nstut.14".into(),
            digest: "fixture".into(),
            local_index,
            entries: vec![(
                "ChangeFarmCaves".into(),
                id.into(),
                "Change Farm Caves".into(),
            )],
            versions: vec!["4.5.2".into(), "1.1.1".into()],
            archive: std::sync::Arc::new(archive),
            logistics: None,
            installer: std::sync::Arc::new(installer),
        }
    }

    fn retirement_fixture(root: &Path) -> Pack {
        let mut pack = mod_fixture(root);
        let review = plan(root, &pack).unwrap();
        apply(root, &review.fingerprint, &pack).unwrap();
        // Independent of the on-disk scan; use the publisher's wire format.
        let mut tree = Sha256::new();
        for (name, data) in [
            ("ChangeFarmCaves.dll", "new dll"),
            ("assets/config.json", "new shipped asset"),
            (
                "manifest.json",
                r#"{"UniqueID":"MindMeltMax.ChangeFarmCaves","Version":"1.1.1"}"#,
            ),
        ] {
            tree.update(format!("{name}\0{}", hash(data.as_bytes())));
        }
        pack.managed_history.push(retirement::Build {
            id: pack.entries[0].1.clone(),
            version: pack.versions[1].clone(),
            tree_sha256: hex::encode(tree.finalize()),
        });
        assert_eq!(plan(root, &pack).unwrap().changes, 0);
        let mut unmatched = pack.managed_history[0].clone();
        unmatched.tree_sha256 = "0".repeat(64);
        let original = std::mem::replace(&mut pack.managed_history[0], unmatched);
        assert!(plan(root, &pack)
            .unwrap_err()
            .to_string()
            .contains("managed history"));
        pack.managed_history.push(original);
        assert_eq!(plan(root, &pack).unwrap().changes, 0);
        pack.entries.clear();
        pack.versions.truncate(1);
        let (archive, index) = indexed_asset_archive(&[]);
        pack.archive = std::sync::Arc::new(archive);
        pack.local_index = index;
        pack
    }

    #[test]
    fn retirement_matches_identity_not_path_and_preserves_settings_and_siblings() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = retirement_fixture(root);
        let rel = Path::new("Mods/Collection/Some other name");
        let dir = root.join(rel);
        fs::create_dir_all(dir.parent().unwrap()).unwrap();
        fs::rename(root.join("Mods/ChangeFarmCaves"), &dir).unwrap();
        fs::write(dir.join("config.json"), b"custom").unwrap();
        let sibling = root.join("Mods/Collection/Personal");
        fs::create_dir(&sibling).unwrap();
        fs::write(
            sibling.join("manifest.json"),
            br#"{"UniqueID":"Mine.Mod","Version":"1.0.0"}"#,
        )
        .unwrap();
        let review = plan(root, &pack).unwrap();
        assert_eq!(review.removals.len(), 1);
        assert_eq!(review.changes, 4);
        assert!(dir.is_dir());
        let result = apply(root, &review.fingerprint, &pack).unwrap();
        assert!(!dir.exists());
        let backup = result.backup.unwrap().join(rel);
        assert_eq!(fs::read(backup.join("config.json")).unwrap(), b"custom");
        assert_eq!(
            fs::read(backup.join("ChangeFarmCaves.dll")).unwrap(),
            b"new dll"
        );
        assert!(sibling.join("manifest.json").exists());
        assert_eq!(plan(root, &pack).unwrap().changes, 0);
    }

    #[test]
    fn retirement_fails_closed_and_rechecks_review_even_for_settings() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut pack = retirement_fixture(root);
        let dir = root.join("Mods/ChangeFarmCaves");
        let review = plan(root, &pack).unwrap();
        fs::write(dir.join("config.json"), b"edit").unwrap();
        assert!(apply(root, &review.fingerprint, &pack).is_err());
        fs::write(dir.join("personal.txt"), b"mine").unwrap();
        assert!(plan(root, &pack).is_err());
        fs::remove_file(dir.join("personal.txt")).unwrap();
        fs::write(dir.join("assets/config.json"), b"edited").unwrap();
        assert!(plan(root, &pack).is_err());
        pack.managed_history.clear();
        assert_eq!(plan(root, &pack).unwrap().changes, 0);
        assert!(dir.join("manifest.json").exists());
    }

    #[test]
    fn rollback_restores_retired_folder_after_later_failure() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = retirement_fixture(root);
        let review = plan(root, &pack).unwrap();
        let dest = root.join("other");
        let edit = change(Path::new("other"), &dest, None, b"new".to_vec())
            .unwrap()
            .unwrap();
        fs::write(&dest, b"late edit").unwrap();
        assert!(commit(
            root,
            Changes::from([("other".into(), edit)]),
            &root.join(".modpack-manager"),
            &review.removals
        )
        .is_err());
        assert_eq!(fs::read(dest).unwrap(), b"late edit");
        assert_eq!(plan(root, &pack).unwrap().fingerprint, review.fingerprint);
    }

    #[test]
    fn retirement_skips_disabled_copies_and_rejects_nested_mods() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = retirement_fixture(root);
        let dir = root.join("Mods/ChangeFarmCaves");
        let disabled = root.join("Mods/.disabled");
        fs::rename(&dir, &disabled).unwrap();
        assert_eq!(plan(root, &pack).unwrap().changes, 0);
        fs::rename(&disabled, &dir).unwrap();
        fs::write(
            dir.join("assets/manifest.json"),
            br#"{"UniqueID":"Other.Mod","Version":"1.0.0"}"#,
        )
        .unwrap();
        assert!(plan(root, &pack).is_err());
        assert!(dir.is_dir());
    }

    fn install_nested_fixture(root: &Path, version: &str) -> PathBuf {
        let dir = root.join("Mods/Change Farm Caves 1.1.0/ChangeFarmCaves");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("manifest.json"),
            serde_json::json!({
                "UniqueID":"MindMeltMax.ChangeFarmCaves","Version":version
            })
            .to_string(),
        )
        .unwrap();
        fs::write(dir.join("ChangeFarmCaves.dll"), b"old dll").unwrap();
        fs::write(dir.join("config.json"), br#"{"custom":true}"#).unwrap();
        fs::write(dir.join("unmanaged.json"), b"player data").unwrap();
        dir
    }

    #[test]
    fn smapi_case_insensitive_manifest_keys_and_trimmed_id_are_adopted() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let dir = install_nested_fixture(root, "1.1.0");
        fs::write(dir.join("manifest.json"), br#"{ "uNIqueid": " MindMeltMax.ChangeFarmCaves ", "version": "1.1.0", "EntryDll":"ChangeFarmCaves.dll" }"#).unwrap();
        let review = plan(root, &pack).unwrap();
        assert_eq!(review.components[1].installed.as_deref(), Some("1.1.0"));
        apply(root, &review.fingerprint, &pack).unwrap();
        assert!(!root.join("Mods/ChangeFarmCaves").exists());
        assert_eq!(plan(root, &pack).unwrap().changes, 0);
    }

    #[test]
    fn normalized_duplicate_and_unknown_versions_never_cause_a_second_install() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let dir = install_nested_fixture(root, "1.1.0");
        let path = dir.join("manifest.json");
        for v in [
            r#"{"MajorVersion":2,"MinorVersion":1,"PatchVersion":0}"#,
            "null",
            r#""1.2.3-rc1""#,
        ] {
            fs::write(
                &path,
                format!(r#"{{"uniqueId":"MindMeltMax.ChangeFarmCaves","version":{v}}}"#),
            )
            .unwrap();
            assert!(plan(root, &pack).is_err(), "accepted version {v}");
        }
        let other = root.join("Mods/Alternate");
        fs::create_dir_all(&other).unwrap();
        fs::write(
            other.join("manifest.json"),
            br#"{"UniqueID":" MindMeltMax.ChangeFarmCaves ","Version":"1.1.0"}"#,
        )
        .unwrap();
        assert!(plan(root, &pack)
            .unwrap_err()
            .to_string()
            .contains("Multiple installations"));
    }

    #[test]
    fn linked_mod_directory_is_not_silently_duplicated() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let dir = install_nested_fixture(root, "1.1.0");
        let outside = root.join("elsewhere");
        fs::rename(&dir, &outside).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&outside, &dir).unwrap();
        #[cfg(windows)]
        {
            // Junctions don't require Developer Mode or admin rights.
            let created=std::process::Command::new("powershell.exe")
                .args(["-NoProfile", "-NonInteractive", "-Command", "$ErrorActionPreference='Stop'; New-Item -ItemType Junction -Path $env:MM_LINK -Target $env:MM_TARGET | Out-Null"])
                .env("MM_LINK",&dir).env("MM_TARGET",&outside)
                .status().unwrap();
            assert!(created.success());
        }
        assert!(plan(root, &pack).is_err());
        assert!(!root.join("Mods/ChangeFarmCaves").exists());
        // Once its parent is an unrelated mod, the same link is an
        // asset, not an installation that SMAPI will search.
        fs::write(
            dir.parent().unwrap().join("manifest.json"),
            br#"{"UniqueID":"Other.Mod","Version":"1.0.0"}"#,
        )
        .unwrap();
        let review = plan(root, &pack).unwrap();
        assert!(review.components[1].installed.is_none());
    }

    #[test]
    fn utf16_and_utf32_installations_are_not_duplicated() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let dir = install_nested_fixture(root, "1.1.0");
        let path = dir.join("manifest.json");
        let text = format!("\u{feff}{}", fs::read_to_string(&path).unwrap());
        for bytes in [
            text.encode_utf16()
                .flat_map(u16::to_le_bytes)
                .collect::<Vec<_>>(),
            text.encode_utf16().flat_map(u16::to_be_bytes).collect(),
            text.chars()
                .flat_map(|x| (x as u32).to_le_bytes())
                .collect(),
            text.chars()
                .flat_map(|x| (x as u32).to_be_bytes())
                .collect(),
        ] {
            fs::write(&path, bytes).unwrap();
            let review = plan(root, &pack).unwrap();
            assert_eq!(review.components[1].installed.as_deref(), Some("1.1.0"));
        }
    }

    #[test]
    fn smapi_typographic_quote_fallback_protects_newer_and_custom_installs() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let dir = install_nested_fixture(root, "1.1.0");
        let file = dir.join("manifest.json");
        let original = fs::read_to_string(&file)
            .unwrap()
            .replace("\"UniqueID\"", "“UniqueID”");
        fs::write(&file, &original).unwrap();
        let review = plan(root, &pack).unwrap();
        assert_eq!(review.components[1].installed.as_deref(), Some("1.1.0"));
        fs::write(&file, original.replace("1.1.0", "1.1.2")).unwrap();
        assert!(plan(root, &pack)
            .unwrap_err()
            .to_string()
            .contains("downgrade"));
        assert!(apply(root, &review.fingerprint, &pack).is_err());
        fs::write(
            &file,
            r#"{"Name":"Keep “me”","UniqueID":"Other.Mod","Version":"1.0.0"}"#,
        )
        .unwrap();
        assert_eq!(manifest(&file).unwrap().id, "Other.Mod");
    }

    #[test]
    fn uncertain_active_identity_blocks_review_and_apply() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let review = plan(root, &pack).unwrap();
        let dir = install_nested_fixture(root, "1.1.0");
        let file = dir.join("manifest.json");
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            let _lock = File::options()
                .read(true)
                .share_mode(0)
                .open(&file)
                .unwrap();
            assert!(plan(root, &pack).is_err());
            assert!(apply(root, &review.fingerprint, &pack).is_err());
        }
        let mut bytes = fs::read(&file).unwrap();
        bytes.resize(1024 * 1024, b' ');
        fs::write(&file, bytes).unwrap();
        assert!(plan(root, &pack).is_err());
        assert!(apply(root, &review.fingerprint, &pack).is_err());
        assert!(!root.join("Mods/ChangeFarmCaves").exists());
    }

    #[test]
    fn case_variant_manifest_never_hides_an_unrelated_mod() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let review = plan(root, &pack).unwrap();
        let dir = root.join("Mods/ChangeFarmCaves");
        fs::create_dir_all(&dir).unwrap();
        fs::write(
            dir.join("Manifest.json"),
            br#"{"UniqueID":"Other.Mod","Version":"1.0.0"}"#,
        )
        .unwrap();
        fs::write(dir.join("config.json"), b"keep me").unwrap();
        assert!(plan(root, &pack).is_err());
        assert!(apply(root, &review.fingerprint, &pack).is_err());
        assert_eq!(fs::read(dir.join("config.json")).unwrap(), b"keep me");
    }

    #[test]
    fn distinct_or_planned_payload_spellings_remain_ambiguous() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let upper = Path::new("Mods/Example/Assets");
        let lower = Path::new("Mods/Example/assets");
        let mut index = SpellingIndex::default();
        index.check(root, upper).unwrap();
        assert!(index.check(root, lower).is_err());

        fs::create_dir_all(root.join(upper)).unwrap();
        if !root.join(lower).exists() {
            fs::create_dir(root.join(lower)).unwrap();
            let mut index = SpellingIndex::default();
            assert!(index.check(root, upper).is_err());
            assert!(index.check(root, lower).is_err());
        }
    }

    #[test]
    fn nested_payload_aliases_follow_disk_semantics() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let dir = install_nested_fixture(root, "1.1.0");
        let review = plan(root, &pack).unwrap();
        fs::rename(dir.join("config.json"), dir.join("TempName")).unwrap();
        fs::rename(dir.join("TempName"), dir.join("Config.json")).unwrap();
        fs::create_dir(dir.join("Assets")).unwrap();
        let nested = dir.strip_prefix(root).unwrap().join("assets/skin.png");
        assert_eq!(
            SpellingIndex::default().check(root, &nested).is_ok(),
            dir.join("assets").exists()
        );
        if !dir.join("config.json").exists() {
            assert!(plan(root, &pack).is_err());
            assert!(apply(root, &review.fingerprint, &pack).is_err());
            assert!(!dir.join("config.json").exists());
        } else {
            apply(root, &review.fingerprint, &pack).unwrap();
        }
        assert_eq!(
            fs::read(dir.join("Config.json")).unwrap(),
            br#"{"custom":true}"#
        );
    }

    #[test]
    fn nested_asset_named_config_is_repaired_but_root_preferences_survive() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let dir = install_nested_fixture(root, "1.1.0");
        fs::create_dir_all(dir.join("assets")).unwrap();
        fs::write(dir.join("assets/config.json"), b"stale").unwrap();
        let review = plan(root, &pack).unwrap();
        apply(root, &review.fingerprint, &pack).unwrap();
        assert_eq!(
            fs::read(dir.join("assets/config.json")).unwrap(),
            b"new shipped asset"
        );
        assert_eq!(
            fs::read(dir.join("config.json")).unwrap(),
            br#"{"custom":true}"#
        );
        assert_eq!(plan(root, &pack).unwrap().changes, 0);
    }

    #[test]
    fn literal_json_unicode_separators_do_not_block_unrelated_installations() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let dir = root.join("Mods/Other");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("manifest.json"),"{\"UniqueID\":\"Other.Mod\",\"Version\":\"1.0.0\",\"Description\":\"a\u{2028}b\u{2029}c\"}").unwrap();
        assert!(plan(root, &pack).is_ok());
        let custom="{/* editor's \"quoted\" note */ \"UniqueID\":\"Other.Mod\", // \"label\"\n\"Version\":\"1.0.0\", \"Description\":\"a\u{2028}b\u{2029}c\",}";
        fs::write(dir.join("manifest.json"), custom).unwrap();
        assert!(plan(root, &pack).is_ok());
        let another="{\"UniqueID\":\"MindMeltMax.ChangeFarmCaves\",\"Version\":\"9.0.0\", // text\u{2028}\"UniqueID\":\"Other.Mod\",\n\"Description\":\"first\r\nsecond\"}";
        fs::write(dir.join("manifest.json"), another).unwrap();
        assert_eq!(
            manifest(&dir.join("manifest.json")).unwrap().id,
            "MindMeltMax.ChangeFarmCaves"
        );
        assert!(plan(root, &pack)
            .unwrap_err()
            .to_string()
            .contains("downgrade"));
    }

    #[test]
    fn adopted_portrait_config_with_bom_retains_player_choices() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let mut pack = mod_fixture(root);
        pack.entries = vec![(ART.into(), "OhoDavi.SDVAnimeP".into(), "Portraits".into())];
        let config = format!("Mods/{ART}/config.json");
        let manifest = format!("Mods/{ART}/manifest.json");
        let meta = br#"{"UniqueID":"OhoDavi.SDVAnimeP","Version":"1.1.1"}"#;
        let (archive, index) = indexed_asset_archive(&[
            (&manifest, meta),
            (&config, br#"{"Penny":"disabled","EnableMod":"true"}"#),
        ]);
        pack.archive = std::sync::Arc::new(archive);
        pack.local_index = index;
        let dir = root.join("Mods/MyMods/Portraits");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("manifest.json"), meta).unwrap();
        let file = dir.join("config.json");
        let text = "\u{feff}{\"Penny\":\"enabled\",\"Alex\":\"disabled\"}";
        fs::write(&file, text).unwrap();
        let review = plan(root, &pack).unwrap();
        apply(root, &review.fingerprint, &pack).unwrap();
        assert_eq!(fs::read(&file).unwrap(), text.as_bytes());
        pack.entries.push((
            "[CP] Penny Modified".into(),
            "NsTut.PennyPortraitOverride".into(),
            "Penny portraits & sprites".into(),
        ));
        pack.versions.push("1.1.1".into());
        let (archive, index) = indexed_asset_archive(&[
            (&manifest, meta),
            (&config, br#"{"Penny":"disabled","EnableMod":"true"}"#),
            (
                "Mods/[CP] Penny Modified/manifest.json",
                br#"{"UniqueID":"NsTut.PennyPortraitOverride","Version":"1.1.1"}"#,
            ),
        ]);
        pack.archive = std::sync::Arc::new(archive);
        pack.local_index = index;
        for bytes in [
            text.as_bytes().to_vec(),
            text.encode_utf16().flat_map(u16::to_le_bytes).collect(),
        ] {
            fs::write(&file, &bytes).unwrap();
            let review = plan(root, &pack).unwrap();
            let result = apply(root, &review.fingerprint, &pack).unwrap();
            assert_eq!(
                fs::read(
                    result
                        .backup
                        .unwrap()
                        .join(file.strip_prefix(root).unwrap())
                )
                .unwrap(),
                bytes
            );
            let value: Value = serde_json::from_slice(&fs::read(&file).unwrap()).unwrap();
            assert_eq!(
                value,
                serde_json::json!({"Penny":"disabled","Alex":"disabled","EnableMod":"true"})
            );
            assert_eq!(plan(root, &pack).unwrap().changes, 0);
        }
    }

    #[test]
    fn wrapper_with_load_blocking_file_never_receives_a_repair() {
        for name in ["config.json", "old.dll", "manifest.json", "package.tar.gz"] {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path();
            let pack = mod_fixture(root);
            let dir = install_nested_fixture(root, "1.1.0");
            let wrapper = dir.parent().unwrap();
            fs::write(wrapper.join("README.TXT"), b"help").unwrap();
            fs::write(wrapper.join("__folder_managed_by_vortex"), b"ok").unwrap();
            let review = plan(root, &pack).unwrap();
            fs::write(wrapper.join(name), b"leftover").unwrap();
            assert!(plan(root, &pack).is_err(), "accepted {name}");
            assert!(apply(root, &review.fingerprint, &pack).is_err());
            assert_eq!(
                fs::read(dir.join("ChangeFarmCaves.dll")).unwrap(),
                b"old dll"
            );
        }
    }

    #[test]
    fn ignored_folders_are_not_active_copies_or_repair_targets() {
        for name in [
            ".disabled",
            "__MACOSX",
            "mcs",
            "__folder_managed_by_vortex",
            "Thumbs.db",
            "DESKTOP.INI",
        ] {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path();
            let pack = mod_fixture(root);
            let original = install_nested_fixture(root, "1.1.0");
            let ignored = root.join("Mods").join(name);
            fs::rename(original.parent().unwrap(), &ignored).unwrap();
            let review = plan(root, &pack).unwrap();
            assert!(review.components[1].installed.is_none(), "{name}");
            apply(root, &review.fingerprint, &pack).unwrap();
            assert_eq!(
                fs::read(ignored.join("ChangeFarmCaves/ChangeFarmCaves.dll")).unwrap(),
                b"old dll"
            );
            assert_eq!(
                fs::read(root.join("Mods/ChangeFarmCaves/ChangeFarmCaves.dll")).unwrap(),
                b"new dll"
            );
            assert_eq!(plan(root, &pack).unwrap().changes, 0);
        }
    }

    #[test]
    fn canonical_install_must_not_hide_a_child_mod() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let child = root.join("Mods/ChangeFarmCaves/OtherMod");
        fs::create_dir_all(&child).unwrap();
        fs::write(
            child.join("manifest.json"),
            br#"{"UniqueID":"Other.Mod","Version":"1.0.0"}"#,
        )
        .unwrap();
        assert!(plan(root, &pack).is_err());
        assert!(!root.join("Mods/ChangeFarmCaves/manifest.json").exists());
    }

    #[test]
    fn discover_deep_install_instead_of_duplicating_it() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let original = install_nested_fixture(root, "1.1.0");
        let deep = root.join("Mods/a/b/c/d/e/f/g/h/i/j/k/l/mod");
        fs::create_dir_all(deep.parent().unwrap()).unwrap();
        fs::rename(original, &deep).unwrap();
        let review = plan(root, &pack).unwrap();
        assert_eq!(review.components[1].installed.as_deref(), Some("1.1.0"));
        apply(root, &review.fingerprint, &pack).unwrap();
        assert_eq!(
            fs::read(deep.join("ChangeFarmCaves.dll")).unwrap(),
            b"new dll"
        );
        assert!(!root.join("Mods/ChangeFarmCaves").exists());
    }

    #[test]
    fn nested_manual_mod_is_repaired_in_place_without_losing_config() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let dir = install_nested_fixture(root, "1.1.0");
        let review = plan(root, &pack).unwrap();
        assert_eq!(review.components[1].installed.as_deref(), Some("1.1.0"));
        assert_eq!(review.components[1].changes, 3);
        let applied = apply(root, &review.fingerprint, &pack).unwrap();
        assert_eq!(
            manifest(&dir.join("manifest.json")).unwrap().version,
            "1.1.1"
        );
        assert_eq!(
            fs::read(dir.join("ChangeFarmCaves.dll")).unwrap(),
            b"new dll"
        );
        assert_eq!(
            fs::read(dir.join("config.json")).unwrap(),
            br#"{"custom":true}"#
        );
        assert_eq!(
            fs::read(dir.join("unmanaged.json")).unwrap(),
            b"player data"
        );
        assert!(!root.join("Mods/ChangeFarmCaves").exists());
        assert_eq!(
            fs::read(
                applied
                    .backup
                    .unwrap()
                    .join(dir.strip_prefix(root).unwrap())
                    .join("ChangeFarmCaves.dll")
            )
            .unwrap(),
            b"old dll"
        );
        assert_eq!(plan(root, &pack).unwrap().changes, 0);
    }

    #[test]
    fn actual_duplicates_and_newer_nested_mods_still_block() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let dir = install_nested_fixture(root, "1.1.2");
        assert!(plan(root, &pack)
            .unwrap_err()
            .to_string()
            .contains("Refusing to downgrade"));
        install_nested_fixture(root, "1.1.0");
        let canonical = root.join("Mods/ChangeFarmCaves");
        fs::create_dir_all(&canonical).unwrap();
        fs::copy(dir.join("manifest.json"), canonical.join("manifest.json")).unwrap();
        assert!(plan(root, &pack)
            .unwrap_err()
            .to_string()
            .contains("Multiple installations"));
    }

    #[test]
    fn nested_mod_inside_another_mod_is_not_adopted() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let dir = install_nested_fixture(root, "1.1.0");
        fs::write(
            dir.parent().unwrap().join("manifest.json"),
            br#"{"UniqueID":"Other.Unrelated","Version":"1.0.0"}"#,
        )
        .unwrap();
        assert!(plan(root, &pack)
            .unwrap_err()
            .to_string()
            .contains("Overlapping mod folders"));
    }

    #[test]
    fn relocation_between_review_and_apply_requires_new_review() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path();
        let pack = mod_fixture(root);
        let dir = install_nested_fixture(root, "1.1.0");
        let review = plan(root, &pack).unwrap();
        let moved = root.join("Mods/Moved");
        fs::rename(dir, &moved).unwrap();
        assert!(apply(root, &review.fingerprint, &pack).is_err());
        assert_eq!(
            fs::read(moved.join("ChangeFarmCaves.dll")).unwrap(),
            b"old dll"
        );
    }

    #[test]
    fn verified_large_texture_and_audio_are_supported() {
        let texture = vec![42; 8_328_476];
        let audio = vec![91; 4_343_033];
        let assets = [
            ("Mods/Example/assets/surface.png", texture.as_slice()),
            ("Mods/Example/assets/music.ogg", audio.as_slice()),
        ];
        let (zip, digest) = indexed_asset_archive(&assets);
        let mods = [("Example".into(), "Author.Mod".into(), "Example".into())];
        let files = private_files(&zip, &digest, &mods).unwrap();
        for (name, bytes) in assets {
            assert_eq!(files[Path::new(name)], bytes);
        }
    }

    #[test]
    fn private_files_preserve_entry_and_aggregate_limits() {
        let oversized = vec![0; PRIVATE_ENTRY_MAX as usize + 1];
        let (zip, digest) = indexed_asset_archive(&[("Mods/Example/large", &oversized)]);
        let mods = [("Example".into(), "Author.Mod".into(), "Example".into())];
        assert!(private_files(&zip, &digest, &mods).is_err());

        let (zip, digest) =
            indexed_asset_archive(&[("Mods/Example/a", b"12345"), ("Mods/Example/b", b"67890")]);
        assert!(private_files_with_budget(&zip, &digest, &mods, 9).is_err());
        assert_eq!(
            private_files_with_budget(&zip, &digest, &mods, 10)
                .unwrap()
                .len(),
            2
        );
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
        assert!(private_files(&fs::read(file).unwrap(), "untrusted", &[]).is_err());
    }

    #[tokio::test]
    #[ignore = "requires a configured broker and a game installation, read only"]
    async fn private_profile_smoke() {
        let game = PathBuf::from(std::env::var_os("STARDEW_GAME").unwrap());
        let pack = channel::resolve().await.unwrap();
        let preview = plan(&game, &pack).unwrap();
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
        #[cfg(target_os = "linux")]
        {
            fs::copy(game.join("Stardew Valley"), root.join("Stardew Valley")).unwrap();
            let vanilla = game.join("StardewValley-original");
            if vanilla.is_file() {
                fs::copy(vanilla, root.join("StardewValley")).unwrap();
            }
        }
        let fresh = plan(root, &pack).unwrap();
        assert!(fresh.components.iter().all(|c| c.changes > 0));
        apply(root, &fresh.fingerprint, &pack).unwrap();
        assert!(root.join(LOADER).is_file());
        assert_eq!(plan(root, &pack).unwrap().changes, 0);
        let toolkit = root.join("smapi-internal/SMAPI.Toolkit.dll");
        fs::remove_file(&toolkit).unwrap();
        fs::write(root.join("StardewModdingAPI.dll"), []).unwrap();
        let damage = plan(root, &pack).unwrap();
        assert_eq!(damage.components[0].changes, 2);
        apply(root, &damage.fingerprint, &pack).unwrap();
        let mods = root.join("Mods");
        let moved = mods.join("RenamedCommands");
        fs::rename(mods.join("ConsoleCommands"), &moved).unwrap();
        assert!(plan(root, &pack).is_err());
        fs::rename(moved, mods.join("ConsoleCommands")).unwrap();
        let config = mods.join(ART).join("config.json");
        fs::write(&config, br#"{"Penny":"enabled","Alex":"disabled"}"#).unwrap();
        fs::write(mods.join("NsTut.Automation/config.json"), b"{}").unwrap();
        fs::write(mods.join("unrelated"), b"keep").unwrap();
        let dll = mods.join("NsTut.Automation/NsTut.Automation.dll");
        fs::write(&dll, b"old").unwrap();
        let repair = plan(root, &pack).unwrap();
        assert_eq!(repair.changes, 2);
        fs::write(&dll, b"changed").unwrap();
        assert!(apply(root, &repair.fingerprint, &pack).is_err());
        let review = plan(root, &pack).unwrap();
        let result = apply(root, &review.fingerprint, &pack).unwrap();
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
        assert_eq!(plan(root, &pack).unwrap().changes, 0);
    }
}
