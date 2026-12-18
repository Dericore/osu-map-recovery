use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
};

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Mapset {
    pub id: u64,
    pub artist: String,
    pub title: String,
    #[serde(default)]
    pub creator: String,
    pub beatmap_ids: Vec<u64>,
    #[serde(default)]
    pub playcount: u64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Inventory {
    pub user_id: u64,
    pub username: String,
    pub map_count: usize,
    pub sets: Vec<Mapset>,
    #[serde(default)]
    pub difficulties: Vec<PlayedMap>,
    #[serde(default)]
    pub warnings: Vec<String>,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PlayedMap {
    pub id: u64,
    pub set: u64,
    pub artist: String,
    pub title: String,
    pub difficulty: String,
    pub plays: Option<u64>,
    pub mode: String,
    #[serde(skip)]
    pub hashes: BTreeSet<String>,
    #[serde(skip)]
    pub recovered: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Folder,
    Stable,
    Lazer,
}

#[derive(Clone, Debug)]
pub struct Destination {
    pub kind: Target,
    pub root: PathBuf,
    pub output: PathBuf,
    pub scan: Vec<PathBuf>,
    pub session: Option<String>,
}

impl Destination {
    pub fn new(kind: Target, root: PathBuf) -> Self {
        match kind {
            Target::Folder | Target::Stable => Self {
                kind,
                output: root.clone(),
                scan: vec![root.clone()],
                session: None,
                root,
            },
            // Lazer owns its files database. Download to an isolated staging folder.
            Target::Lazer => Self {
                kind,
                output: root.join("Map Downloader"),
                scan: vec![root.join("files"), root.join("Map Downloader")],
                session: None,
                root,
            },
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct LocalMaps {
    pub maps: BTreeMap<u64, BTreeSet<u64>>,
    pub files_checked: usize,
    pub warnings: Vec<String>,
    pub sizes: BTreeMap<u64, u64>,
}
impl LocalMaps {
    pub fn insert(&mut self, set: u64, map: u64) {
        self.maps.entry(set).or_default().insert(map);
    }
    pub fn contains(&self, set: &Mapset) -> bool {
        self.maps.get(&set.id).is_some_and(|ids| {
            !set.beatmap_ids.is_empty() && set.beatmap_ids.iter().all(|id| ids.contains(id))
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RowState {
    Unchecked,
    Ready,
    Present,
    Skipped,
    Downloading,
    AwaitingVerification,
    Verifying,
    Downloaded,
    Failed(String),
}
impl RowState {
    pub fn label(&self) -> &str {
        match self {
            Self::Unchecked => "Not compared",
            Self::Ready => "Ready",
            Self::Present => "Already present",
            Self::Skipped => "Skipped",
            Self::Downloading => "Downloading",
            Self::AwaitingVerification => "Awaiting verification",
            Self::Verifying => "Verifying",
            Self::Downloaded => "Downloaded",
            Self::Failed(_) => "Failed",
        }
    }
}

#[derive(Clone, Debug)]
pub enum Event {
    CollectionsReady {
        maps: Vec<PlayedMap>,
        username: String,
        output: PathBuf,
    },
    Status(String),
    Inventory(Inventory),
    Compared(LocalMaps),
    Row(u64, RowState),
    Size(u64, u64),
    SizesFinished,
    Progress {
        id: u64,
        bytes: u64,
        total: Option<u64>,
    },
    Finished {
        cancelled: bool,
        downloaded: usize,
        failed: usize,
    },
    Error(String),
}

pub type Emit = std::sync::Arc<dyn Fn(Event) + Send + Sync>;
