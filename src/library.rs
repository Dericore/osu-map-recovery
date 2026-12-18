use crate::{
    control::Control,
    model::{Destination, Emit, Event, LocalMaps, Mapset, Target},
};
use anyhow::{Context, Result, bail};
use std::{
    collections::BTreeSet,
    fs::{self, File},
    io::{BufReader, Read},
    path::{Path, PathBuf},
};
use walkdir::WalkDir;

pub fn metadata(bytes: &[u8]) -> Option<(u64, u64)> {
    let text = String::from_utf8_lossy(bytes);
    if !text
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with("osu file format")
    {
        return None;
    }
    let (mut sid, mut bid) = (None, None);
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        match key.trim() {
            "BeatmapSetID" => sid = value.trim().parse::<u64>().ok().filter(|id| *id > 0),
            "BeatmapID" => bid = value.trim().parse::<u64>().ok().filter(|id| *id > 0),
            _ => {}
        }
        if sid.is_some() && bid.is_some() {
            break;
        }
    }
    sid.zip(bid)
}

fn loose_map(path: &Path) -> Result<Option<(u64, u64)>> {
    let mut file = File::open(path)?;
    let mut signature = [0; 64];
    let count = file.read(&mut signature)?;
    let start = String::from_utf8_lossy(&signature[..count]);
    if !start
        .trim_start_matches('\u{feff}')
        .trim_start()
        .starts_with("osu file format")
    {
        return Ok(None);
    }
    let mut bytes = signature[..count].to_vec();
    file.take(256 * 1024).read_to_end(&mut bytes)?;
    Ok(metadata(&bytes))
}

pub fn archive_maps(
    path: &Path,
    full_verify: bool,
    control: &Control,
    job: u64,
) -> Result<Vec<(u64, u64)>> {
    archive_maps_with_legacy(path, full_verify, control, job).map(|(maps, _)| maps)
}

fn archive_maps_with_legacy(
    path: &Path,
    full_verify: bool,
    control: &Control,
    job: u64,
) -> Result<(Vec<(u64, u64)>, usize)> {
    let mut archive = zip::ZipArchive::new(BufReader::new(File::open(path)?))?;
    if archive.len() > 50_000 {
        bail!("Archive has too many entries.")
    }
    let mut expanded = 0u64;
    let mut maps = vec![];
    let mut legacy_osu = 0usize;
    let mut buffer = [0u8; 65536];
    for i in 0..archive.len() {
        control.checkpoint(job)?;
        let mut entry = archive.by_index(i)?;
        expanded = expanded
            .checked_add(entry.size())
            .context("Archive size overflow")?;
        if expanded > 4 * 1024 * 1024 * 1024 {
            bail!("Archive expands beyond the 4 GB safety limit.")
        }
        let osu = entry.name().to_ascii_lowercase().ends_with(".osu");
        if !full_verify && !osu {
            continue;
        }
        let mut header = Vec::new();
        loop {
            control.checkpoint(job)?;
            let n = entry.read(&mut buffer)?;
            if n == 0 {
                break;
            }
            if osu && header.len() < 256 * 1024 {
                let remaining = 256 * 1024 - header.len();
                header.extend_from_slice(&buffer[..n.min(remaining)]);
            }
        }
        if osu {
            if let Some(ids) = metadata(&header) {
                maps.push(ids)
            } else if String::from_utf8_lossy(&header).trim_start_matches('\u{feff}').trim_start().starts_with("osu file format") {
                legacy_osu += 1;
            }
        }
    }
    if maps.is_empty() && legacy_osu == 0 {
        bail!("Archive has no identifiable osu! beatmaps.")
    }
    Ok((maps, legacy_osu))
}

pub fn verify_download(path: &Path, set: &Mapset, control: &Control) -> Result<()> {
    let (found, legacy_osu) = archive_maps_with_legacy(path, true, control, set.id)?;
    if found.is_empty() && legacy_osu > 0 {
        return Ok(());
    }
    let ids: BTreeSet<_> = found
        .iter()
        .filter(|(sid, _)| *sid == set.id)
        .map(|(_, bid)| *bid)
        .collect();
    if ids.is_empty() {
        bail!("Downloaded archive belongs to a different mapset.")
    }
    if !set.beatmap_ids.iter().all(|id| ids.contains(id)) {
        bail!("Archive is missing a played difficulty. The mirror may have an older version.")
    }
    Ok(())
}

pub fn scan(destination: &Destination, control: &Control, emit: &Emit) -> Result<LocalMaps> {
    let mut found = LocalMaps::default();
    for root in &destination.scan {
        if !root.exists() {
            continue;
        }
        for item in WalkDir::new(root)
            .follow_links(false)
            .into_iter()
            .filter_entry(|e| e.file_name() != ".osu-map-downloader")
        {
            control.check(0)?;
            let entry = match item {
                Ok(e) => e,
                Err(e) => {
                    if found.warnings.len() < 25 {
                        found.warnings.push(e.to_string())
                    }
                    continue;
                }
            };
            if !entry.file_type().is_file() {
                continue;
            }
            found.files_checked += 1;
            if found.files_checked % 200 == 0 {
                emit(Event::Status(format!(
                    "Comparing library: {} files checked, {} mapsets found…",
                    found.files_checked,
                    found.maps.len()
                )))
            }
            let ext = entry
                .path()
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or("");
            if ext.eq_ignore_ascii_case("osz") {
                match archive_maps(entry.path(), false, control, 0) {
                    Ok(maps) => {
                        if let Ok(meta) = fs::metadata(entry.path()) {
                            for &(sid, _) in &maps {
                                found.sizes.insert(sid, meta.len());
                            }
                        }
                        for (sid, bid) in maps {
                            found.insert(sid, bid)
                        }
                    }
                    Err(e) => {
                        control.check(0)?;
                        if found.warnings.len() < 25 {
                            found.warnings.push(format!(
                                "Unreadable archive {}: {e}",
                                entry.path().display()
                            ))
                        }
                    }
                }
            } else if ext.eq_ignore_ascii_case("osu")
                || (destination.kind == Target::Lazer && ext.is_empty())
            {
                match loose_map(entry.path()) {
                    Ok(Some((sid, bid))) => found.insert(sid, bid),
                    Ok(None) => {}
                    Err(e) => {
                        if found.warnings.len() < 25 {
                            found
                                .warnings
                                .push(format!("Cannot read {}: {e}", entry.path().display()))
                        }
                    }
                }
            }
        }
    }
    Ok(found)
}

fn config_value(path: &Path, key: &str) -> Option<String> {
    let text = fs::read_to_string(path).ok()?;
    text.lines()
        .filter_map(|s| s.split_once('='))
        .find(|(k, _)| k.trim() == key)
        .map(|(_, v)| v.trim().to_owned())
        .filter(|s| !s.is_empty())
}
fn env_path(key: &str) -> PathBuf {
    std::env::var_os(key).map(PathBuf::from).unwrap_or_default()
}

pub fn default_lazer() -> PathBuf {
    let root = env_path("APPDATA").join("osu");
    config_value(&root.join("storage.ini"), "FullPath")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or(root)
}
pub fn default_folder() -> PathBuf {
    env_path("USERPROFILE").join("Downloads").join("osu! maps")
}

fn command_exe(command: &str) -> Option<PathBuf> {
    let command = command.trim();
    let path = if let Some(rest) = command.strip_prefix('"') {
        rest.split('"').next()?
    } else {
        let end = command.to_ascii_lowercase().find(".exe")? + 4;
        &command[..end]
    };
    Some(PathBuf::from(path))
}
pub fn default_stable() -> PathBuf {
    use winreg::{RegKey, enums::*};
    let classes = RegKey::predef(HKEY_CLASSES_ROOT);
    let mut roots = vec![];
    for protocol in ["osu", "osu!", "osu!File"] {
        if let Ok(key) = classes.open_subkey(format!(r"{protocol}\shell\open\command")) {
            if let Ok(cmd) = key.get_value::<String, _>("") {
                if let Some(exe) = command_exe(&cmd) {
                    if let Some(root) = exe.parent() {
                        if !root.to_string_lossy().to_lowercase().contains("lazer") {
                            roots.push(root.to_path_buf());
                        }
                    }
                }
            }
        }
    }
    roots.push(env_path("LOCALAPPDATA").join("osu!"));
    roots.push(env_path("USERPROFILE").join("osu!"));
    for root in &roots {
        if !root.exists() {
            continue;
        }
        if let Ok(files) = fs::read_dir(root) {
            for entry in files.flatten() {
                let p = entry.path();
                if p.file_name()
                    .is_some_and(|s| s.to_string_lossy().starts_with("osu!."))
                    && p.extension().is_some_and(|s| s == "cfg")
                {
                    if let Some(value) = config_value(&p, "BeatmapDirectory") {
                        let path = PathBuf::from(value);
                        return if path.is_absolute() {
                            path
                        } else {
                            root.join(path)
                        };
                    }
                }
            }
        }
        if root.join("Songs").exists() {
            return root.join("Songs");
        }
    }
    env_path("LOCALAPPDATA").join("osu!").join("Songs")
}
pub fn lazer_exe() -> Option<PathBuf> {
    let root = env_path("LOCALAPPDATA").join("osulazer");
    let current = root.join("current").join("osu!.exe");
    if current.is_file() {
        return Some(current);
    }
    let mut candidates: Vec<_> = fs::read_dir(root)
        .ok()?
        .flatten()
        .map(|x| x.path().join("osu!.exe"))
        .filter(|p| p.is_file())
        .collect();
    candidates.sort_by_key(|p| fs::metadata(p).and_then(|m| m.modified()).ok());
    candidates.pop()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    #[test]
    fn parse_metadata_rejects_audio_and_negative_ids() {
        assert_eq!(
            metadata(b"osu file format v14\n[Metadata]\nBeatmapID:12\nBeatmapSetID:4\n"),
            Some((4, 12))
        );
        assert!(metadata(b"ID3 audio BeatmapID:12\nBeatmapSetID:4").is_none());
        assert!(metadata(b"osu file format v14\nBeatmapID:-1\nBeatmapSetID:-1").is_none());
    }
    #[test]
    fn partial_set_does_not_count_as_complete() {
        let mut local = LocalMaps::default();
        local.insert(4, 12);
        let mut set = Mapset {
            id: 4,
            beatmap_ids: vec![12, 13],
            ..Default::default()
        };
        assert!(!local.contains(&set));
        set.beatmap_ids.pop();
        assert!(local.contains(&set));
    }
    #[test]
    fn scans_extensionless_lazer_files_and_rejects_wrong_archive() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir(tmp.path().join("files")).unwrap();
        fs::write(
            tmp.path().join("files/hash"),
            b"osu file format v14\nBeatmapID:12\nBeatmapSetID:4\n",
        )
        .unwrap();
        let dest = Destination::new(Target::Lazer, tmp.path().into());
        let emit: Emit = std::sync::Arc::new(|_| {});
        let found = scan(&dest, &Control::default(), &emit).unwrap();
        assert!(found.maps[&4].contains(&12));
        let path = tmp.path().join("fake.osz");
        let mut zip = zip::ZipWriter::new(File::create(&path).unwrap());
        zip.start_file("map.osu", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(b"osu file format v14\nBeatmapID:12\nBeatmapSetID:4\n")
            .unwrap();
        zip.finish().unwrap();
        assert!(
            verify_download(
                &path,
                &Mapset {
                    id: 5,
                    beatmap_ids: vec![12],
                    ..Default::default()
                },
                &Control::default()
            )
            .is_err()
        );
    }
}
