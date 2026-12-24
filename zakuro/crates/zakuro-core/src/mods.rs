//! mods, kept in the data directory's mods folder under the title's id, laid
//! out the way Luma3DS and Citra take them.

use std::path::{Path, PathBuf};

use zakuro_common::memory_map::PAGE_SIZE;
use zakuro_fs::ncch::ExHeader;
use zakuro_fs::{lz77, patch, FsError, Title};

/// the folder a title's mods go in.
pub fn dir(data_dir: &Path, program_id: u64) -> PathBuf {
    let mods = data_dir.join("mods");
    let upper = mods.join(format!("{program_id:016X}"));
    let lower = mods.join(format!("{program_id:016x}"));
    if !upper.exists() && lower.exists() { lower } else { upper }
}

/// the folder of a title's texture pack, in its mods folder, laid out as in
/// Citra's load/textures/<title id>.
pub fn textures(data_dir: &Path, program_id: u64) -> PathBuf {
    dir(data_dir, program_id).join("textures")
}

fn default_true() -> bool { true }
fn default_manifest_version() -> u32 { 1 }

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModEntry {
    pub id: String,
    pub name: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub has_textures: bool,
    #[serde(default)]
    pub has_romfs: bool,
    #[serde(default)]
    pub has_exefs: bool,
    #[serde(default)]
    pub file_count: usize,
    #[serde(default)]
    pub size_bytes: u64,
    #[serde(default)]
    pub installed_at_unix: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModManifest {
    #[serde(default = "default_manifest_version")]
    pub version: u32,
    #[serde(default)]
    pub mods: Vec<ModEntry>,
}

impl Default for ModManifest {
    fn default() -> Self {
        Self { version: 1, mods: Vec::new() }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LaySummary {
    pub replaced: usize,
    pub added: usize,
    pub patched: usize,
    pub removed: usize,
}

/// Path to the managed mod manifest (`mods.json`) for a title.
pub fn manifest_path(data_dir: &Path, program_id: u64) -> PathBuf {
    dir(data_dir, program_id).join("mods.json")
}

/// Directory containing individual managed mod folders (`mods/<id>/library`).
pub fn library_dir(data_dir: &Path, program_id: u64) -> PathBuf {
    dir(data_dir, program_id).join("library")
}

/// Directory for a single managed mod entry (`mods/<id>/library/<mod_id>`).
pub fn entry_dir(data_dir: &Path, program_id: u64, id: &str) -> PathBuf {
    library_dir(data_dir, program_id).join(id)
}

/// Loads `mods.json` for `program_id`, filtering out any entries whose
/// directory no longer exists on disk. Returns a default empty manifest if
/// missing or corrupt.
pub fn load_manifest(data_dir: &Path, program_id: u64) -> ModManifest {
    let path = manifest_path(data_dir, program_id);
    let text = match std::fs::read_to_string(&path) {
        Ok(text) => text,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return ModManifest::default(),
        Err(error) => {
            log::warn!("mods: could not read {}: {error}", path.display());
            return ModManifest::default();
        }
    };
    let mut manifest: ModManifest = match serde_json::from_str(&text) {
        Ok(manifest) => manifest,
        Err(error) => {
            log::warn!("mods: could not parse {}: {error}", path.display());
            return ModManifest::default();
        }
    };
    manifest.mods.retain(|entry| entry_dir(data_dir, program_id, &entry.id).is_dir());
    manifest
}

/// Atomically writes `mods.json` (via `mods.json.tmp` + rename).
pub fn save_manifest(data_dir: &Path, program_id: u64, manifest: &ModManifest) -> Result<(), String> {
    let path = manifest_path(data_dir, program_id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|error| format!("create dir {}: {error}", parent.display()))?;
    }
    let json = serde_json::to_string_pretty(manifest)
        .map_err(|error| format!("serialize manifest: {error}"))?;
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, json)
        .map_err(|error| format!("write {}: {error}", tmp.display()))?;
    if let Err(error) = std::fs::rename(&tmp, &path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(format!("rename {} -> {}: {error}", tmp.display(), path.display()));
    }
    Ok(())
}

/// Active mod root directories in priority order (index 0 = highest priority),
/// followed by the legacy root `mods/<id>` directory at lowest priority if it
/// exists on disk.
pub fn active_mod_dirs(data_dir: &Path, program_id: u64) -> Vec<PathBuf> {
    let manifest = load_manifest(data_dir, program_id);
    let mut dirs: Vec<PathBuf> = manifest
        .mods
        .into_iter()
        .filter(|entry| entry.enabled)
        .map(|entry| entry_dir(data_dir, program_id, &entry.id))
        .collect();
    let root = dir(data_dir, program_id);
    if root.is_dir() {
        dirs.push(root);
    }
    dirs
}

/// Active texture pack directories in priority order (index 0 = highest
/// priority), followed by legacy loose `mods/<id>/textures` (and any sibling
/// Dolphin-style `dynamic_input_textures/` folders) if present.
pub fn active_texture_dirs(data_dir: &Path, program_id: u64) -> Vec<PathBuf> {
    let manifest = load_manifest(data_dir, program_id);
    let mut dirs: Vec<PathBuf> = Vec::new();
    for entry in manifest.mods.into_iter().filter(|entry| entry.enabled) {
        let base = entry_dir(data_dir, program_id, &entry.id);
        let tex = base.join("textures");
        if tex.is_dir() {
            dirs.push(tex);
        }
        let dyn_in = base.join("dynamic_input_textures");
        if dyn_in.is_dir() {
            dirs.push(dyn_in);
        }
    }
    let loose = textures(data_dir, program_id);
    if loose.is_dir() {
        dirs.push(loose);
    }
    let loose_dyn = dir(data_dir, program_id).join("dynamic_input_textures");
    if loose_dyn.is_dir() {
        dirs.push(loose_dyn);
    }
    dirs
}

/// Active 3D mesh replacement directories (`meshes/`) in priority order (enabled
/// managed mods first, followed by loose `mods/<id>/meshes`).
pub fn active_mesh_dirs(data_dir: &Path, program_id: u64) -> Vec<PathBuf> {
    let manifest = load_manifest(data_dir, program_id);
    let mut dirs: Vec<PathBuf> = Vec::new();
    for entry in manifest.mods.into_iter().filter(|entry| entry.enabled) {
        let meshes = entry_dir(data_dir, program_id, &entry.id).join("meshes");
        if meshes.is_dir() {
            dirs.push(meshes);
        }
    }
    let loose = dir(data_dir, program_id).join("meshes");
    if loose.is_dir() {
        dirs.push(loose);
    }
    dirs
}

fn dir_non_empty(path: &Path) -> bool {
    std::fs::read_dir(path).is_ok_and(|mut entries| entries.next().is_some())
}

/// Reports whether legacy loose mods exist directly under `mods/<id>/`:
/// returns `(has_loose_textures, has_loose_romfs_or_exefs)`.
pub fn loose_mods_status(data_dir: &Path, program_id: u64) -> (bool, bool) {
    let root = dir(data_dir, program_id);
    let has_loose_textures = dir_non_empty(&textures(data_dir, program_id));
    let has_loose_romfs_or_exefs = ["romfs", "romfs_ext", "exefs"]
        .iter()
        .any(|part| dir_non_empty(&root.join(part)))
        || CODE.iter().any(|name| find(&root, name).is_some())
        || root.join(EXHEADER).is_file();
    (has_loose_textures, has_loose_romfs_or_exefs)
}

/// the files that change a title's code, each in the mod's folder or in its
/// exefs folder.
const CODE: [&str; 3] = ["code.bin", "code.ips", "code.bps"];

/// the extended header a mod gives in place of the title's, in its folder,
/// which a mod that makes the code longer needs.
const EXHEADER: &str = "exheader.bin";

/// whether any active mod directory holds a RomFS/ExeFS/code/exheader mod.
pub fn present(data_dir: &Path, program_id: u64) -> bool {
    active_mod_dirs(data_dir, program_id).iter().any(|dir| {
        let files = ["romfs", "romfs_ext"].iter().any(|part| dir_non_empty(&dir.join(part)));
        files
            || CODE.iter().any(|name| find(dir, name).is_some())
            || find_exheader(dir).is_some()
    })
}

fn find_exheader(dir: &Path) -> Option<PathBuf> {
    [dir.join(EXHEADER), dir.join("exefs").join(EXHEADER)]
        .into_iter()
        .find(|path| path.is_file())
}

fn exheader_with_path(title: &Title, data_dir: &Path) -> Option<(PathBuf, Vec<u8>, ExHeader)> {
    for dir in active_mod_dirs(data_dir, title.program_id()) {
        let Some(path) = find_exheader(&dir) else { continue };
        let Ok(mut bytes) = std::fs::read(&path) else { continue };
        let Some(described) = bytes.get(..ExHeader::HASHED_SIZE) else {
            log::warn!("mods: {} is {} bytes, an exheader has {}", path.display(), bytes.len(), ExHeader::HASHED_SIZE);
            continue;
        };
        match ExHeader::parse(described) {
            Ok(mut exheader) if exheader.text.address == title.exheader.text.address => {
                exheader.compress_code = title.exheader.compress_code;
                bytes.truncate(ExHeader::HASHED_SIZE);
                bytes[0x0D] = bytes[0x0D] & !1 | title.exheader.compress_code as u8;
                return Some((path, bytes, exheader));
            }
            Ok(_) => {
                log::warn!("mods: {} is not this game's exheader, or is still encrypted, it is left out", path.display());
            }
            Err(error) => {
                log::warn!("mods: {}: {error}", path.display());
            }
        }
    }
    None
}

/// the exheader.bin of the title's mods, the 0x400 bytes that describe the
/// program and what they say, when it looks like the title's, its code
/// starting where the title's does, as an exheader still encrypted would
/// not. the code in the ExeFS is the game's own, so whether it is
/// compressed stays as the game's exheader says.
/// Checks active mod directories in priority order; first valid wins.
pub fn exheader(title: &Title, data_dir: &Path) -> Option<(Vec<u8>, ExHeader)> {
    exheader_with_path(title, data_dir).map(|(_, bytes, exheader)| (bytes, exheader))
}

fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    [dir.join("exefs").join(name), dir.join(name)].into_iter().find(|path| path.is_file())
}

/// a patch format, applying a patch to data.
type Patch = fn(&[u8], &[u8]) -> Result<Vec<u8>, FsError>;

/// the title's code with its mods' changes to it, applied from lowest to
/// highest priority: a code.bin in its place, then a code.ips or code.bps
/// patch over it, and whether there were any.
pub fn code(title: &Title, data_dir: Option<&Path>) -> Result<(Vec<u8>, bool), FsError> {
    let original = title.code()?;
    let Some(data_dir) = data_dir else {
        return Ok((original, false));
    };
    let mut code = original.clone();
    let patches: [(&str, Patch); 2] = [("code.ips", patch::ips), ("code.bps", patch::bps)];
    for dir in active_mod_dirs(data_dir, title.program_id()).into_iter().rev() {
        if let Some(path) = find(&dir, "code.bin") {
            match std::fs::read(&path) {
                Ok(bytes) => {
                    code = decompressed(bytes, title);
                    log::info!("mods: the game's code is {}", path.display());
                }
                Err(error) => log::warn!("mods: {}: {error}", path.display()),
            }
        }
        for (name, apply) in patches {
            let Some(path) = find(&dir, name) else { continue };
            match std::fs::read(&path).map_err(FsError::from).and_then(|patch| apply(&patch, &code)) {
                Ok(patched) => {
                    code = patched;
                    log::info!("mods: {} patched the game's code", path.display());
                }
                Err(error) => log::warn!("mods: {}: {error}", path.display()),
            }
        }
    }
    let modded = code != original;
    Ok((code, modded))
}

/// a code.bin as the game runs it. most are kept decompressed, one that is
/// too short for the segments the exheader describes is still compressed.
fn decompressed(bytes: Vec<u8>, title: &Title) -> Vec<u8> {
    let exheader = &title.exheader;
    let needed = (exheader.text.num_pages + exheader.rodata.num_pages) * PAGE_SIZE + exheader.data.size;
    if bytes.len() >= needed as usize {
        return bytes;
    }
    lz77::decompress(&bytes).unwrap_or(bytes)
}

/// Applies a modded `exheader.bin` (if any active mod provides one) without
/// scanning or layering RomFS files yet.
pub fn apply_exheader(title: &mut Title, data_dir: Option<&Path>) {
    if let Some(data_dir) = data_dir {
        if let Some((path, _, exheader)) = exheader_with_path(title, data_dir) {
            log::info!("mods: the game's exheader is {}", path.display());
            title.exheader = exheader;
        }
    }
}

/// lays the title's active mods over it, saying in the log what they changed,
/// and returns a summary of all RomFS changes.
pub fn lay(title: &mut Title, data_dir: Option<&Path>) -> LaySummary {
    lay_with_extra(title, data_dir, &[])
}

/// lays the title's active mods over it, plus optional low-priority extra RomFS
/// overlay directories (such as a toggleable Japanese Voice Pack) applied beneath
/// normal user mods so user mods still take priority.
pub fn lay_with_extra(
    title: &mut Title,
    data_dir: Option<&Path>,
    extra_low_priority: &[PathBuf],
) -> LaySummary {
    let mut dirs = data_dir
        .map(|d| active_mod_dirs(d, title.program_id()))
        .unwrap_or_default();
    for dir in extra_low_priority {
        if dir.is_dir() && !dirs.iter().any(|existing| existing == dir) {
            dirs.push(dir.clone());
        }
    }
    if dirs.is_empty() {
        return LaySummary::default();
    }
    if let Some(data_dir) = data_dir {
        if let Some((path, _, exheader)) = exheader_with_path(title, data_dir) {
            log::info!("mods: the game's exheader is {}", path.display());
            title.exheader = exheader;
        }
    }
    let mut summary = LaySummary::default();
    match title.lay_mods_many(&dirs) {
        Ok(Some(changes)) => {
            summary.replaced += changes.replaced;
            summary.added += changes.added;
            summary.patched += changes.patched;
            summary.removed += changes.removed;
            log::info!(
                "mods ({} dir{}): {} files replaced, {} added, {} patched, {} removed",
                dirs.len(),
                if dirs.len() == 1 { "" } else { "s" },
                changes.replaced,
                changes.added,
                changes.patched,
                changes.removed
            );
        }
        Ok(None) => log::info!("mods: active mod folders change nothing in the game's files"),
        Err(error) => log::warn!("mods: active mods can't be laid over the game: {error}"),
    }
    // and over the update's files, which a game reads besides its own
    if let Some(update) = title.update_mut() {
        match update.title.lay_mods_many(&dirs) {
            Ok(Some(changes)) => {
                summary.replaced += changes.replaced;
                summary.added += changes.added;
                summary.patched += changes.patched;
                summary.removed += changes.removed;
                log::info!(
                    "mods over the update's files: {} replaced, {} added, {} patched, {} removed",
                    changes.replaced,
                    changes.added,
                    changes.patched,
                    changes.removed
                );
            }
            Ok(None) => {}
            Err(error) => log::warn!("mods: active mods can't be laid over the update: {error}"),
        }
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROGRAM_ID: u64 = 0x0004_0000_0003_3500;

    fn temp_data(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("zakuro-core-mods-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn make_entry(id: &str, name: &str, enabled: bool) -> ModEntry {
        ModEntry {
            id: id.to_owned(),
            name: name.to_owned(),
            enabled,
            author: "Tester".to_owned(),
            version: "1.0".to_owned(),
            description: "desc".to_owned(),
            source_url: String::new(),
            has_textures: true,
            has_romfs: false,
            has_exefs: false,
            file_count: 3,
            size_bytes: 1024,
            installed_at_unix: 1_700_000_000,
        }
    }

    #[test]
    fn manifest_round_trip_and_missing_entry_filtering() {
        let data = temp_data("roundtrip");
        assert_eq!(load_manifest(&data, PROGRAM_ID), ModManifest::default());

        let existing = entry_dir(&data, PROGRAM_ID, "mod-a");
        std::fs::create_dir_all(&existing).unwrap();
        let manifest = ModManifest {
            version: 1,
            mods: vec![
                make_entry("mod-a", "Mod A", true),
                make_entry("mod-missing", "Ghost Mod", true),
            ],
        };
        save_manifest(&data, PROGRAM_ID, &manifest).unwrap();
        assert!(manifest_path(&data, PROGRAM_ID).is_file());

        let loaded = load_manifest(&data, PROGRAM_ID);
        assert_eq!(loaded.version, 1);
        assert_eq!(loaded.mods.len(), 1);
        assert_eq!(loaded.mods[0].id, "mod-a");
        assert_eq!(loaded.mods[0].name, "Mod A");
        assert!(loaded.mods[0].enabled);

        // Corrupt JSON falls back cleanly to default
        std::fs::write(manifest_path(&data, PROGRAM_ID), "{ not valid json").unwrap();
        assert_eq!(load_manifest(&data, PROGRAM_ID), ModManifest::default());

        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn active_dirs_respect_priority_disabled_and_legacy_fallback() {
        let data = temp_data("active-dirs");
        let a = entry_dir(&data, PROGRAM_ID, "mod-high");
        let b = entry_dir(&data, PROGRAM_ID, "mod-disabled");
        let c = entry_dir(&data, PROGRAM_ID, "mod-low");
        std::fs::create_dir_all(a.join("textures")).unwrap();
        std::fs::create_dir_all(b.join("textures")).unwrap();
        std::fs::create_dir_all(&c).unwrap(); // no textures/ subfolder

        let manifest = ModManifest {
            version: 1,
            mods: vec![
                make_entry("mod-high", "High", true),
                make_entry("mod-disabled", "Disabled", false),
                make_entry("mod-low", "Low", true),
            ],
        };
        save_manifest(&data, PROGRAM_ID, &manifest).unwrap();

        let root = dir(&data, PROGRAM_ID);
        assert_eq!(active_mod_dirs(&data, PROGRAM_ID), vec![a.clone(), c.clone(), root.clone()]);
        // Without loose textures/, only mod-high/textures is returned
        assert_eq!(active_texture_dirs(&data, PROGRAM_ID), vec![a.join("textures")]);

        // Once legacy loose textures/ exists, it appends at lowest priority
        let loose_tex = textures(&data, PROGRAM_ID);
        std::fs::create_dir_all(&loose_tex).unwrap();
        assert_eq!(
            active_texture_dirs(&data, PROGRAM_ID),
            vec![a.join("textures"), loose_tex.clone()]
        );

        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn loose_mods_status_detects_loose_textures_and_romfs_or_exefs() {
        let data = temp_data("loose-status");
        assert_eq!(loose_mods_status(&data, PROGRAM_ID), (false, false));

        // Empty directories don't count as loose mods with content
        let root = dir(&data, PROGRAM_ID);
        std::fs::create_dir_all(root.join("textures")).unwrap();
        std::fs::create_dir_all(root.join("romfs")).unwrap();
        std::fs::create_dir_all(root.join("exefs")).unwrap();
        assert_eq!(loose_mods_status(&data, PROGRAM_ID), (false, false));

        // Adding a file to textures marks loose textures true
        std::fs::write(root.join("textures/tex1_8x8_1_0.png"), b"png").unwrap();
        assert_eq!(loose_mods_status(&data, PROGRAM_ID), (true, false));

        // Adding a file to romfs marks loose romfs/exefs true
        std::fs::write(root.join("romfs/test.bin"), b"data").unwrap();
        assert_eq!(loose_mods_status(&data, PROGRAM_ID), (true, true));

        // Removing romfs file and adding code.ips still marks loose romfs/exefs true
        std::fs::remove_file(root.join("romfs/test.bin")).unwrap();
        assert_eq!(loose_mods_status(&data, PROGRAM_ID), (true, false));
        std::fs::write(root.join("code.ips"), b"PATCHEOF").unwrap();
        assert_eq!(loose_mods_status(&data, PROGRAM_ID), (true, true));
        assert!(present(&data, PROGRAM_ID));

        std::fs::remove_dir_all(&data).unwrap();
    }

    #[test]
    fn stacked_mods_apply_code_and_romfs_in_priority_order() {
        use zakuro_fs::testing::{ncch, write};
        let data = temp_data("stacked-apply");
        let rom_path = write(
            "mods-stacked",
            "game.cxi",
            &ncch(PROGRAM_ID, Some(&[0x10, 0x20, 0x30, 0x40]), &[("a.bin", b"orig_a"), ("b.bin", b"orig_b")]),
        );

        let high = entry_dir(&data, PROGRAM_ID, "high");
        let low = entry_dir(&data, PROGRAM_ID, "low");
        std::fs::create_dir_all(high.join("romfs")).unwrap();
        std::fs::create_dir_all(low.join("romfs")).unwrap();

        // Both replace a.bin; low replaces b.bin; high adds c.bin.
        std::fs::write(low.join("romfs/a.bin"), b"low_a").unwrap();
        std::fs::write(low.join("romfs/b.bin"), b"low_b").unwrap();
        std::fs::write(high.join("romfs/a.bin"), b"high_a").unwrap();
        std::fs::write(high.join("romfs/c.bin"), b"high_c").unwrap();

        // Low patches byte 0 to 0xAA and byte 1 to 0xBB; high overrides byte 0 to 0xFF.
        let mut ips_low = b"PATCH".to_vec();
        ips_low.extend_from_slice(&[0, 0, 0, 0, 2, 0xAA, 0xBB]);
        ips_low.extend_from_slice(b"EOF");
        std::fs::write(low.join("code.ips"), ips_low).unwrap();

        let mut ips_high = b"PATCH".to_vec();
        ips_high.extend_from_slice(&[0, 0, 0, 0, 1, 0xFF]);
        ips_high.extend_from_slice(b"EOF");
        std::fs::write(high.join("code.ips"), ips_high).unwrap();

        let manifest = ModManifest {
            version: 1,
            mods: vec![
                make_entry("high", "High", true),
                make_entry("low", "Low", true),
            ],
        };
        save_manifest(&data, PROGRAM_ID, &manifest).unwrap();

        let mut title = Title::load(&rom_path).unwrap();
        let summary = lay(&mut title, Some(&data));
        assert_eq!(summary, LaySummary { replaced: 2, added: 1, patched: 0, removed: 0 });
        let layered = title.layered.as_ref().expect("layered romfs active");
        let mut modded = layered.modded_files(|_| true);
        modded.sort();
        assert_eq!(
            modded,
            vec![
                ("a.bin".to_owned(), b"high_a".to_vec()),
                ("b.bin".to_owned(), b"low_b".to_vec()),
                ("c.bin".to_owned(), b"high_c".to_vec()),
            ]
        );

        let (patched_code, was_modded) = code(&title, Some(&data)).unwrap();
        assert!(was_modded);
        assert_eq!(patched_code, vec![0xFF, 0xBB, 0x30, 0x40]);

        std::fs::remove_dir_all(&data).unwrap();
        std::fs::remove_file(&rom_path).unwrap();
    }
}
