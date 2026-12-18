use crate::{
    control::Control,
    library,
    model::{Destination, Emit, Event, Inventory, PlayedMap, Target},
};
use anyhow::{Context, Result, bail};
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fs::{File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

const MAX_MAP: u64 = 16 * 1024 * 1024;
const MAX_DB: u64 = 64 * 1024 * 1024;

pub fn prepare(
    inventory: Inventory,
    destination: &Destination,
    recovered: &HashSet<u64>,
    control: &Control,
    emit: &Emit,
) -> Result<Vec<PlayedMap>> {
    if inventory.difficulties.is_empty() {
        bail!(
            "This list was created by an older version. Build the list again to load per-difficulty play counts for collections."
        );
    }
    let mut maps: BTreeMap<u64, PlayedMap> = inventory
        .difficulties
        .into_iter()
        .map(|mut m| {
            m.recovered = recovered.contains(&m.set);
            m.hashes.clear();
            (m.id, m)
        })
        .collect();
    let mut checked = 0usize;
    for root in &destination.scan {
        if !root.is_dir() {
            continue;
        }
        for entry in WalkDir::new(root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| e.file_name() != ".osu-map-downloader")
        {
            control.check(0)?;
            let Ok(entry) = entry else {
                continue;
            };
            if !entry.file_type().is_file() {
                continue;
            }
            checked += 1;
            if checked % 100 == 0 {
                emit(Event::Status(format!(
                    "Preparing collections: {checked} local files checked…"
                )));
            }
            let path = entry.path();
            let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("");
            if ext.eq_ignore_ascii_case("osz") {
                let result = (|| -> Result<()> {
                    let mut archive = zip::ZipArchive::new(File::open(path)?)?;
                    if archive.len() > 50_000 {
                        bail!("Too many archive entries");
                    }
                    for i in 0..archive.len() {
                        control.check(0)?;
                        let file = archive.by_index(i)?;
                        if file.name().to_ascii_lowercase().ends_with(".osu")
                            && file.size() <= MAX_MAP
                        {
                            let mut bytes = Vec::new();
                            file.take(MAX_MAP + 1).read_to_end(&mut bytes)?;
                            if bytes.len() as u64 <= MAX_MAP {
                                identify(&bytes, &mut maps);
                            }
                        }
                    }
                    Ok(())
                })();
                // Unreadable maps remain visibly unavailable; never invent a checksum.
                let _ = result;
            } else if ext.eq_ignore_ascii_case("osu")
                || (destination.kind == Target::Lazer && ext.is_empty())
            {
                let _ = (|| -> Result<()> {
                    let mut file = File::open(path)?;
                    let mut prefix = [0u8; 64];
                    let n = file.read(&mut prefix)?;
                    if !String::from_utf8_lossy(&prefix[..n])
                        .trim_start_matches('\u{feff}')
                        .trim_start()
                        .starts_with("osu file format")
                    {
                        return Ok(());
                    }
                    if file.metadata()?.len() > MAX_MAP {
                        return Ok(());
                    }
                    let mut bytes = prefix[..n].to_vec();
                    file.take(MAX_MAP + 1).read_to_end(&mut bytes)?;
                    if bytes.len() as u64 <= MAX_MAP {
                        identify(&bytes, &mut maps);
                    }
                    Ok(())
                })();
            }
        }
    }
    control.check(0)?;
    let mut maps: Vec<_> = maps.into_values().collect();
    maps.sort_by_key(|m| (std::cmp::Reverse(m.plays), m.id));
    Ok(maps)
}

fn identify(bytes: &[u8], maps: &mut BTreeMap<u64, PlayedMap>) {
    let Some((set, id)) = library::metadata(bytes) else {
        return;
    };
    let Some(map) = maps.get_mut(&id).filter(|m| m.set == set) else {
        return;
    };
    map.hashes.insert(format!("{:x}", md5::compute(bytes)));
    if map.difficulty.is_empty() || map.mode.is_empty() {
        for line in String::from_utf8_lossy(bytes).lines() {
            if let Some((key, value)) = line.split_once(':') {
                match key.trim() {
                    "Version" if map.difficulty.is_empty() => map.difficulty = value.trim().into(),
                    "Mode" if map.mode.is_empty() => {
                        map.mode = value
                            .trim()
                            .parse::<usize>()
                            .ok()
                            .and_then(|n| ["osu", "taiko", "fruits", "mania"].get(n))
                            .unwrap_or(&"")
                            .to_string()
                    }
                    _ => {}
                }
            }
        }
    }
}

pub fn matching(maps: &[PlayedMap], kind: usize, mode: &str, count: Option<u64>) -> Vec<usize> {
    let mut result: Vec<_> = maps
        .iter()
        .enumerate()
        .filter(|(_, m)| mode.is_empty() || m.mode == mode)
        .filter(|(_, m)| match kind {
            0 => count.is_some_and(|n| n > 0 && m.plays.is_some_and(|p| p >= n)),
            1 => m.plays.is_some(),
            2 => m.recovered,
            _ => true,
        })
        .map(|(i, _)| i)
        .collect();
    result.sort_by_key(|i| (std::cmp::Reverse(maps[*i].plays), maps[*i].id));
    if kind == 1 {
        result.truncate(count.unwrap_or(0).min(usize::MAX as u64) as usize);
    }
    result
}

#[derive(Debug, PartialEq, Eq)]
pub struct Collection {
    pub name: String,
    pub hashes: Vec<String>,
}

pub fn decode(bytes: &[u8]) -> Result<(u32, Vec<Collection>)> {
    if bytes.len() as u64 > MAX_DB {
        bail!("Collection file exceeds 64 MB");
    }
    let mut input = bytes;
    fn number(input: &mut &[u8]) -> Result<u32> {
        let mut b = [0u8; 4];
        input.read_exact(&mut b)?;
        Ok(u32::from_le_bytes(b))
    }
    fn string(input: &mut &[u8]) -> Result<String> {
        let mut marker = [0u8; 1];
        input.read_exact(&mut marker)?;
        if marker[0] == 0 {
            return Ok(String::new());
        }
        if marker[0] != 0x0b {
            bail!("Invalid collection string marker");
        }
        let mut len = 0u32;
        let mut finished = false;
        for shift in (0..35).step_by(7) {
            input.read_exact(&mut marker)?;
            if shift == 28 && marker[0] > 15 {
                bail!("Invalid string length");
            }
            len |= u32::from(marker[0] & 127) << shift;
            if marker[0] & 128 == 0 {
                finished = true;
                break;
            }
        }
        if !finished || len > 1024 * 1024 || len as usize > input.len() {
            bail!("Invalid string length");
        }
        let value = String::from_utf8(input[..len as usize].to_vec())?;
        *input = &input[len as usize..];
        Ok(value)
    }
    let version = number(&mut input)?;
    let count = number(&mut input)?;
    if count > 100_000 {
        bail!("Invalid collection count");
    }
    let mut collections = Vec::new();
    for _ in 0..count {
        let name = string(&mut input)?;
        let count = number(&mut input)?;
        if count > 1_000_000 || count as usize > input.len() {
            bail!("Invalid beatmap count");
        }
        let mut hashes = Vec::new();
        for _ in 0..count {
            hashes.push(string(&mut input)?);
        }
        collections.push(Collection { name, hashes });
    }
    if !input.is_empty() {
        bail!("Unexpected data in collection file; nothing was changed");
    }
    Ok((version, collections))
}

pub fn encode(version: u32, collections: &[Collection]) -> Result<Vec<u8>> {
    fn string(output: &mut Vec<u8>, value: &str) -> Result<()> {
        if value.len() > 1024 * 1024 {
            bail!("Collection string is too long");
        }
        output.push(0x0b);
        let mut n = value.len();
        loop {
            output.push((n as u8 & 127) | if n > 127 { 128 } else { 0 });
            n >>= 7;
            if n == 0 {
                break;
            }
        }
        output.extend_from_slice(value.as_bytes());
        Ok(())
    }
    let mut output = Vec::new();
    output.extend_from_slice(&version.to_le_bytes());
    output.extend_from_slice(&u32::try_from(collections.len())?.to_le_bytes());
    for collection in collections {
        string(&mut output, &collection.name)?;
        output.extend_from_slice(&u32::try_from(collection.hashes.len())?.to_le_bytes());
        for hash in &collection.hashes {
            string(&mut output, hash)?;
        }
    }
    if output.len() as u64 > MAX_DB {
        bail!("Collection file exceeds 64 MB");
    }
    Ok(output)
}

/// Merge by name, preserve every existing collection and keep a byte-for-byte backup.
pub fn save(path: &Path, name: &str, maps: &[PlayedMap]) -> Result<Option<PathBuf>> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 256 || name.contains('\0') {
        bail!("Enter a collection name of 1–256 characters");
    }
    if maps.is_empty() || maps.iter().any(|m| m.hashes.is_empty()) {
        bail!("Download every selected difficulty first, or deselect unavailable maps");
    }
    if path
        .extension()
        .is_none_or(|e| !e.eq_ignore_ascii_case("db"))
    {
        bail!("Choose a .db collection file");
    }
    let parent = path.parent().context("Choose an absolute file path")?;
    if !path.is_absolute() || !parent.is_dir() {
        bail!("Choose an existing destination folder");
    }
    let hashes: BTreeSet<_> = maps.iter().flat_map(|m| m.hashes.iter().cloned()).collect();
    if hashes
        .iter()
        .any(|s| s.len() != 32 || !s.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        bail!("Invalid beatmap checksum");
    }
    let lock_path = path.with_file_name(format!(
        ".{}.recovery.lock",
        path.file_name().unwrap().to_string_lossy()
    ));
    let lock = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    lock.try_lock()
        .context("Another collection save is using this file")?;
    let existing = match OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_DELETE)
        .open(path)
    {
        Ok(file) => Some(file),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e).context("Cannot open collection file; close osu! and retry"),
    };
    let mut original = Vec::new();
    if let Some(file) = &existing {
        if file.metadata()?.len() > MAX_DB {
            bail!("Collection file exceeds 64 MB");
        }
        file.take(MAX_DB + 1).read_to_end(&mut original)?;
    }
    let (version, mut collections) = if existing.is_some() {
        decode(&original)?
    } else {
        (20250107, Vec::new())
    };
    if let Some(collection) = collections.iter_mut().find(|c| c.name == name) {
        for hash in hashes {
            if !collection
                .hashes
                .iter()
                .any(|h| h.eq_ignore_ascii_case(&hash))
            {
                collection.hashes.push(hash);
            }
        }
    } else {
        collections.push(Collection {
            name: name.into(),
            hashes: hashes.into_iter().collect(),
        });
    }
    let bytes = encode(version, &collections)?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    temp.write_all(&bytes)?;
    temp.as_file().sync_all()?;
    let backup = if existing.is_some() {
        let prefix = format!("{}.backup-", path.file_name().unwrap().to_string_lossy());
        let mut backup = tempfile::Builder::new()
            .prefix(&prefix)
            .suffix(".db")
            .tempfile_in(parent)?;
        backup.write_all(&original)?;
        backup.as_file().sync_all()?;
        let (_, backup_path) = backup.keep()?;
        // Windows replacement opens the destination for attributes; release our read handle.
        // The separate lock serializes saves by this app. The UI requires osu! to be closed.
        drop(existing);
        temp.persist(path).map_err(|e| e.error)?;
        Some(backup_path)
    } else {
        temp.persist_noclobber(path).map_err(|e| e.error)?;
        None
    };
    Ok(backup)
}

pub fn save_lazer(path: &Path, name: &str, maps: &[PlayedMap]) -> Result<()> {
    if maps.is_empty() || maps.iter().any(|m| m.hashes.is_empty()) {
        bail!("Download the selected difficulties first");
    }
    if name.trim().is_empty() || name.chars().count() > 256 || name.contains('\0') {
        bail!("Enter a collection name of 1–256 characters");
    }
    if !path.is_absolute()
        || path
            .extension()
            .is_none_or(|e| !e.eq_ignore_ascii_case("zip"))
    {
        bail!("Choose a .zip file");
    }
    let parent = path.parent().context("Choose a destination folder")?;
    let hashes: BTreeSet<String> = maps.iter().flat_map(|m| m.hashes.iter().cloned()).collect();
    if hashes
        .iter()
        .any(|h| h.len() != 32 || !h.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        bail!("Invalid checksum");
    }
    let bytes = encode(
        20250107,
        &[Collection {
            name: name.trim().into(),
            hashes: hashes.into_iter().collect(),
        }],
    )?;
    let mut temp = tempfile::NamedTempFile::new_in(parent)?;
    {
        let mut zip = zip::ZipWriter::new(temp.as_file_mut());
        let options = zip::write::SimpleFileOptions::default();
        zip.start_file("collection.db", options)?;
        zip.write_all(&bytes)?;
        // LegacyImportManager.IsUsableForStableImport accepts osu!.*.cfg.
        zip.start_file("osu!.import.cfg", options)?;
        zip.start_file("IMPORT.txt", options)?;
        zip.write_all(b"Extract this ZIP into a folder. In desktop osu!lazer: Settings > Run setup wizard > Import. Choose the extracted folder as your previous osu! installation. Select Collections, untick Beatmaps/Scores/Skins, then Import. The beatmaps must also be installed to appear in song select. Existing same-name collections are combined by lazer.\r\n")?;
        zip.finish()?;
    }
    temp.as_file().sync_all()?;
    temp.persist_noclobber(path)
        .map_err(|e| e.error)
        .context("Choose a new ZIP filename; existing exports are not replaced")?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn lazer_export_contains_import_marker_and_refuses_to_overwrite() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collections.zip");
        save_lazer(&path, "Music", &[map(1, Some(5), "osu")]).unwrap();
        let original = fs::read(&path).unwrap();
        let mut zip = zip::ZipArchive::new(File::open(&path).unwrap()).unwrap();
        assert_eq!(zip.by_name("osu!.import.cfg").unwrap().size(), 0);
        let mut db = Vec::new();
        zip.by_name("collection.db")
            .unwrap()
            .read_to_end(&mut db)
            .unwrap();
        assert_eq!(decode(&db).unwrap().1[0].name, "Music");
        drop(zip);
        assert!(save_lazer(&path, "Other", &[map(2, None, "osu")]).is_err());
        assert_eq!(fs::read(&path).unwrap(), original);
    }

    #[test]
    fn missing_maps_and_cancelled_scans_do_not_write_collections() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collection.db");
        let mut missing = map(1, Some(10), "osu");
        missing.hashes.clear();
        assert!(save(&path, "Missing", &[missing.clone()]).is_err());
        assert!(!path.exists());
        let control = Control::default();
        control.cancel();
        let emit: Emit = std::sync::Arc::new(|_| {});
        let inventory = Inventory {
            user_id: 1,
            username: "Test".into(),
            map_count: 1,
            sets: vec![],
            difficulties: vec![missing],
            warnings: vec![],
        };
        assert!(
            prepare(
                inventory,
                &Destination::new(Target::Folder, dir.path().into()),
                &HashSet::new(),
                &control,
                &emit
            )
            .is_err()
        );
    }
    fn map(id: u64, plays: Option<u64>, mode: &str) -> PlayedMap {
        PlayedMap {
            id,
            set: 1,
            plays,
            mode: mode.into(),
            hashes: ["0123456789abcdef0123456789abcdef".into()].into(),
            ..Default::default()
        }
    }
    #[test]
    fn filters_use_difficulty_counts_and_real_session_flags() {
        let mut maps = vec![
            map(1, Some(10), "osu"),
            map(2, Some(20), "mania"),
            map(3, None, "osu"),
        ];
        maps[2].recovered = true;
        assert_eq!(matching(&maps, 0, "osu", Some(10)), vec![0]);
        assert_eq!(matching(&maps, 1, "", Some(1)), vec![1]);
        assert_eq!(matching(&maps, 2, "", None), vec![2]);
        assert_eq!(matching(&maps, 3, "osu", None), vec![0, 2]);
    }
    #[test]
    fn known_wire_format_and_unicode_lengths() {
        let collection = Collection {
            name: "A".into(),
            hashes: vec!["0123456789abcdef0123456789abcdef".into()],
        };
        let bytes = encode(20250107, &[collection]).unwrap();
        assert_eq!(&bytes[4..15], &[1, 0, 0, 0, 11, 1, b'A', 1, 0, 0, 0]);
        assert_eq!(&bytes[15..17], &[11, 32]);
        let collections = vec![Collection {
            name: "音楽".repeat(50),
            hashes: vec![],
        }];
        assert_eq!(
            decode(&encode(1, &collections).unwrap()).unwrap(),
            (1, collections)
        );
        assert!(decode(&[0; 7]).is_err());
        assert!(decode(&[0, 0, 0, 0, 255, 255, 255, 255]).is_err());
    }
    #[test]
    fn merges_without_losing_collections_and_preserves_original_backup() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("collection.db");
        let original = encode(
            123,
            &[Collection {
                name: "Keep me".into(),
                hashes: vec!["old".into()],
            }],
        )
        .unwrap();
        fs::write(&path, &original).unwrap();
        let backup = save(&path, "New", &[map(1, Some(10), "osu")])
            .unwrap()
            .unwrap();
        assert_eq!(fs::read(backup).unwrap(), original);
        let (version, collections) = decode(&fs::read(&path).unwrap()).unwrap();
        assert_eq!(version, 123);
        assert_eq!(collections.len(), 2);
        assert_eq!(collections[0].hashes, vec!["old"]);
        save(&path, "New", &[map(1, Some(10), "osu")]).unwrap();
        assert_eq!(
            decode(&fs::read(&path).unwrap()).unwrap().1[1].hashes.len(),
            1
        );
        fs::write(&path, b"bad file").unwrap();
        assert!(save(&path, "New", &[map(1, Some(10), "osu")]).is_err());
        assert_eq!(fs::read(&path).unwrap(), b"bad file");
    }
    #[test]
    fn hashes_full_map_bytes_and_handles_archives_and_lazer_files() {
        let dir = tempfile::tempdir().unwrap();
        let files = dir.path().join("files");
        fs::create_dir(&files).unwrap();
        let bytes = b"osu file format v14\n[Metadata]\nBeatmapID:1\nBeatmapSetID:1\nVersion:Hard\n[General]\nMode:3\n";
        fs::write(files.join("extensionless"), bytes).unwrap();
        let mut archive = zip::ZipWriter::new(File::create(dir.path().join("a.osz")).unwrap());
        archive
            .start_file("map.osu", zip::write::SimpleFileOptions::default())
            .unwrap();
        archive.write_all(bytes).unwrap();
        archive.finish().unwrap();
        let inventory = Inventory {
            user_id: 1,
            username: "Test".into(),
            map_count: 1,
            sets: vec![],
            difficulties: vec![map(1, Some(10), "")],
            warnings: vec![],
        };
        let emit: Emit = std::sync::Arc::new(|_| {});
        let destination = Destination {
            session: None,
            kind: Target::Lazer,
            root: dir.path().into(),
            output: dir.path().into(),
            scan: vec![dir.path().into()],
        };
        let found = prepare(
            inventory,
            &destination,
            &[1].into(),
            &Control::default(),
            &emit,
        )
        .unwrap();
        assert_eq!(
            found[0].hashes,
            [format!("{:x}", md5::compute(bytes))].into()
        );
        assert_eq!(found[0].mode, "mania");
        assert!(found[0].recovered);
    }
}
