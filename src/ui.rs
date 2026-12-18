#![allow(unsafe_op_in_unsafe_fn)]
use crate::{control::Control, download, history, library, model::*};
use std::{
    cell::RefCell,
    collections::{HashMap, HashSet},
    fs,
    mem::{size_of, zeroed},
    path::PathBuf,
    ptr::{null, null_mut},
    sync::{Arc, mpsc},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::{Com::*, LibraryLoader::*},
    UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
};

const BUILD: i32 = 101;
const PROFILE: i32 = 102;
const FOLDER: i32 = 103;
const STABLE: i32 = 104;
const LAZER: i32 = 105;
const PATH: i32 = 106;
const BROWSE: i32 = 107;
const COMPARE: i32 = 108;
const FILTER: i32 = 109;
const TABLE: i32 = 110;
const SKIP: i32 = 111;
const INCLUDE: i32 = 112;
const SELECT: i32 = 113;
const CANCEL: i32 = 114;
const DOWNLOAD: i32 = 115;
const PAUSE: i32 = 116;
const SKIP_CURRENT: i32 = 117;
const OPEN: i32 = 118;
const IMPORT: i32 = 119;
const DETAILS: i32 = 120;
const PARALLEL: i32 = 121;
const GET_SIZES: i32 = 122;
const COLLECTIONS: i32 = 123;
const SESSION: i32 = 124;
const SKIP_ALL: i32 = 125;
const PARALLEL_LABEL: i32 = 211;
const SESSION_LABEL: i32 = 213;
const HEADING: i32 = 201;
const SUBTITLE: i32 = 202;
const PROFILE_LABEL: i32 = 203;
const TARGET_LABEL: i32 = 204;
const NOTE: i32 = 205;
const REVIEW: i32 = 206;
const COUNTS: i32 = 207;
const STATUS: i32 = 208;
const FOOTER: i32 = 209;
const BAR: i32 = 210;
const OVERALL: i32 = 212;
const EVENT_MESSAGE: u32 = WM_APP + 1;
thread_local! {static APP:RefCell<Option<App>>=const{RefCell::new(None)};}

#[derive(PartialEq, Eq, Clone, Copy)]
enum Work {
    Idle,
    Building,
    Scanning,
    Downloading,
    Sizing,
    PreparingCollections,
}
struct App {
    hwnd: HWND,
    controls: HashMap<i32, HWND>,
    font: HFONT,
    title_font: HFONT,
    dpi: f64,
    inventory: Option<Inventory>,
    states: Vec<RowState>,
    visible: Vec<usize>,
    local: LocalMaps,
    compared: bool,
    kind: Target,
    work: Work,
    paused: bool,
    skipped: HashSet<u64>,
    active: Option<u64>,
    active_ids: HashSet<u64>,
    sizes: HashMap<u64, u64>,
    sort: Option<(usize, bool)>,
    control: Arc<Control>,
    rx: mpsc::Receiver<Event>,
    tx: mpsc::Sender<Event>,
    bytes: HashMap<u64, String>,
    progress: crate::progress::QueueProgress,
    close_when_done: bool,
    loaded_profile: String,
    recovered: HashSet<u64>,
}
fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}
fn cache_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join("OsuMapDownloader")
}
unsafe fn text(hwnd: HWND) -> String {
    let n = GetWindowTextLengthW(hwnd);
    let mut b = vec![0u16; n as usize + 1];
    let len = GetWindowTextW(hwnd, b.as_mut_ptr(), b.len() as i32);
    String::from_utf16_lossy(&b[..len as usize])
}
unsafe fn set_text(hwnd: HWND, s: &str) {
    SetWindowTextW(hwnd, wide(s).as_ptr());
}

impl App {
    fn new(hwnd: HWND) -> Self {
        let (tx, rx) = mpsc::channel();
        Self {
            hwnd,
            controls: HashMap::new(),
            font: null_mut(),
            title_font: null_mut(),
            dpi: 1.0,
            inventory: None,
            states: vec![],
            visible: vec![],
            local: LocalMaps::default(),
            compared: false,
            kind: Target::Folder,
            work: Work::Idle,
            paused: false,
            skipped: HashSet::new(),
            active: None,
            active_ids: HashSet::new(),
            sizes: HashMap::new(),
            sort: None,
            control: Arc::default(),
            rx,
            tx,
            bytes: HashMap::new(),
            progress: Default::default(),
            close_when_done: false,
            loaded_profile: String::new(),
            recovered: HashSet::new(),
        }
    }
    fn h(&self, id: i32) -> HWND {
        self.controls.get(&id).copied().unwrap_or(null_mut())
    }
    unsafe fn parallel(&self) -> Option<usize> {
        text(self.h(PARALLEL))
            .trim()
            .parse::<usize>()
            .ok()
            .filter(|n| *n > 0)
    }
    unsafe fn sort_column(&mut self, column: usize) {
        if ![0, 1, 3].contains(&column) {
            return;
        }
        let ascending = self
            .sort
            .map(|(c, a)| if c == column { !a } else { true })
            .unwrap_or(true);
        self.sort = Some((column, ascending));
        self.rebuild();
        let header = SendMessageW(self.h(TABLE), LVM_GETHEADER, 0, 0) as HWND;
        for index in 0..4 {
            let mut item = HDITEMW {
                mask: HDI_FORMAT,
                ..zeroed()
            };
            SendMessageW(header, HDM_GETITEMW, index, &mut item as *mut _ as isize);
            item.fmt &= !(HDF_SORTUP | HDF_SORTDOWN) as i32;
            if index == column {
                item.fmt |= if ascending { HDF_SORTUP } else { HDF_SORTDOWN } as i32;
            }
            SendMessageW(header, HDM_SETITEMW, index, &item as *const _ as isize);
        }
    }
    unsafe fn add(&mut self, id: i32, class: &str, label: &str, style: u32) {
        let hwnd = CreateWindowExW(
            if class == "EDIT" { WS_EX_CLIENTEDGE } else { 0 },
            wide(class).as_ptr(),
            wide(label).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            0,
            0,
            1,
            1,
            self.hwnd,
            id as usize as HMENU,
            GetModuleHandleW(null()),
            null(),
        );
        self.controls.insert(id, hwnd);
    }
    unsafe fn init(&mut self) {
        self.add(HEADING, "STATIC", "Recover your played maps", 0);
        self.add(
            SUBTITLE,
            "STATIC",
            "Recover your library from public play history. Download only what is missing.",
            0,
        );
        self.add(PROFILE_LABEL, "STATIC", "osu! profile", 0);
        self.add(PROFILE, "EDIT", "", WS_TABSTOP | ES_AUTOHSCROLL as u32);
        self.add(
            BUILD,
            "BUTTON",
            "&Build list",
            WS_TABSTOP | BS_PUSHBUTTON as u32,
        );
        self.add(TARGET_LABEL, "STATIC", "Save maps to", 0);
        self.add(
            FOLDER,
            "BUTTON",
            "Choose &folder",
            WS_TABSTOP | WS_GROUP | BS_AUTORADIOBUTTON as u32,
        );
        self.add(STABLE, "BUTTON", "osu!&stable", BS_AUTORADIOBUTTON as u32);
        self.add(LAZER, "BUTTON", "osu!&lazer", BS_AUTORADIOBUTTON as u32);
        self.add(PARALLEL_LABEL, "STATIC", "Parallel downloads", 2);
        self.add(
            PARALLEL,
            "EDIT",
            "5",
            WS_TABSTOP | ES_NUMBER as u32 | ES_AUTOHSCROLL as u32,
        );
        self.add(SESSION_LABEL, "STATIC", "osu! session", 2);
        let saved_session = fs::read_to_string(cache_dir().join("session.txt")).unwrap_or_default();
        self.add(
            SESSION,
            "EDIT",
            saved_session.trim(),
            WS_TABSTOP | ES_AUTOHSCROLL as u32 | ES_PASSWORD as u32,
        );
        SendMessageW(
            self.h(SESSION),
            EM_SETCUEBANNER,
            0,
            wide("Optional: osu_session cookie for 404 maps").as_ptr() as isize,
        );
        SendMessageW(self.h(FOLDER), BM_SETCHECK, BST_CHECKED as usize, 0);
        self.add(
            PATH,
            "EDIT",
            &library::default_folder().to_string_lossy(),
            WS_TABSTOP | ES_AUTOHSCROLL as u32,
        );
        self.add(BROWSE, "BUTTON", "Bro&wse…", WS_TABSTOP);
        self.add(COMPARE, "BUTTON", "&Compare library", WS_TABSTOP);
        self.add(
            NOTE,
            "STATIC",
            "Choose a folder for .osz archives. You can import the same files into either client.",
            0,
        );
        self.add(REVIEW, "STATIC", "Review downloads", 0);
        self.add(FILTER, "EDIT", "", WS_TABSTOP | ES_AUTOHSCROLL as u32);
        SendMessageW(
            self.h(FILTER),
            EM_SETCUEBANNER,
            0,
            wide("Filter maps").as_ptr() as isize,
        );
        self.add(
            COUNTS,
            "STATIC",
            "No list yet. Build a list from your public profile to begin.",
            0,
        );
        self.add(
            TABLE,
            "SysListView32",
            "",
            WS_TABSTOP | WS_BORDER | LVS_REPORT | LVS_SHOWSELALWAYS,
        );
        SendMessageW(
            self.h(TABLE),
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_CHECKBOXES) as isize,
        );
        SetWindowTheme(self.h(TABLE), wide("Explorer").as_ptr(), null());
        for (i, (label, width)) in [
            ("Mapset ID", 125),
            ("Artist / title", 500),
            ("Status", 160),
            ("Size", 140),
        ]
        .iter()
        .enumerate()
        {
            let mut s = wide(label);
            let col = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH | LVCF_SUBITEM,
                cx: *width,
                pszText: s.as_mut_ptr(),
                iSubItem: i as i32,
                ..zeroed()
            };
            SendMessageW(
                self.h(TABLE),
                LVM_INSERTCOLUMNW,
                i,
                &col as *const _ as isize,
            );
        }
        self.add(SKIP, "BUTTON", "S&kip selected", WS_TABSTOP);
        self.add(INCLUDE, "BUTTON", "&Include selected", WS_TABSTOP);
        self.add(SELECT, "BUTTON", "Select &missing", WS_TABSTOP);
        self.add(SKIP_ALL, "BUTTON", "Skip a&ll", WS_TABSTOP);
        self.add(DETAILS, "BUTTON", "Map &details", WS_TABSTOP);
        self.add(GET_SIZES, "BUTTON", "Get si&zes", WS_TABSTOP);
        self.add(COLLECTIONS, "BUTTON", "Collections", WS_TABSTOP);
        self.add(OPEN, "BUTTON", "&Open folder", WS_TABSTOP);
        self.add(IMPORT, "BUTTON", "Import in lazer", WS_TABSTOP);
        self.add(
            STATUS,
            "STATIC",
            "Enter your profile, then build a list. No downloads start automatically.",
            0,
        );
        self.add(OVERALL, "STATIC", "Overall progress: ready to download", 0);
        self.add(BAR, "msctls_progress32", "", PBS_SMOOTH);
        SendMessageW(self.h(BAR), PBM_SETRANGE32, 0, 1000);
        self.add(PAUSE, "BUTTON", "&Pause queue", WS_TABSTOP);
        self.add(SKIP_CURRENT, "BUTTON", "Skip &active", WS_TABSTOP);
        self.add(CANCEL, "BUTTON", "Cancel", WS_TABSTOP);
        self.add(
            DOWNLOAD,
            "BUTTON",
            "Download",
            WS_TABSTOP | BS_OWNERDRAW as u32,
        );
        self.add(
            FOOTER,
            "STATIC",
            "Click a column header to sort. Downloads finish before verification; failures are retried at the end.",
            0,
        );
        self.fonts();
        self.layout();
        let args: Vec<_> = std::env::args().collect();
        let initial = args
            .iter()
            .position(|s| s == "--inventory")
            .and_then(|i| args.get(i + 1))
            .map(PathBuf::from)
            .unwrap_or_else(|| cache_dir().join("inventory.json"));
        if let Ok(data) = fs::read(&initial) {
            if let Ok(inv) = serde_json::from_slice::<Inventory>(&data) {
                if inv.sets.iter().all(|s| s.id > 0) {
                    set_text(
                        self.h(PROFILE),
                        &format!("https://osu.ppy.sh/users/{}", inv.user_id),
                    );
                    self.accept_inventory(inv);
                    self.status(
                        "Saved list loaded. Choose a destination and compare before downloading.",
                    );
                }
            }
        }
        if let Some(path) = args
            .iter()
            .position(|s| s == "--destination")
            .and_then(|i| args.get(i + 1))
        {
            set_text(self.h(PATH), path);
        }
        self.update_controls();
    }
    unsafe fn fonts(&mut self) {
        self.dpi = GetDpiForWindow(self.hwnd).max(96) as f64 / 96.;
        let old = self.font;
        let old_title = self.title_font;
        self.font = CreateFontW(
            -(15. * self.dpi) as i32,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            CLEARTYPE_QUALITY as u32,
            0,
            wide("Segoe UI").as_ptr(),
        );
        self.title_font = CreateFontW(
            -(25. * self.dpi) as i32,
            0,
            0,
            0,
            600,
            0,
            0,
            0,
            DEFAULT_CHARSET as u32,
            0,
            0,
            CLEARTYPE_QUALITY as u32,
            0,
            wide("Segoe UI").as_ptr(),
        );
        for (&id, &handle) in &self.controls {
            SendMessageW(
                handle,
                WM_SETFONT,
                if id == HEADING || id == REVIEW {
                    self.title_font
                } else {
                    self.font
                } as usize,
                1,
            );
        }
        if !old.is_null() {
            DeleteObject(old);
        }
        if !old_title.is_null() {
            DeleteObject(old_title);
        }
    }
    unsafe fn layout(&self) {
        let mut rect: RECT = zeroed();
        GetClientRect(self.hwnd, &mut rect);
        let w = rect.right as f64 / self.dpi;
        let h = rect.bottom as f64 / self.dpi;
        let mv = |id, x: f64, y: f64, cw: f64, ch: f64| {
            MoveWindow(
                self.h(id),
                (x * self.dpi) as i32,
                (y * self.dpi) as i32,
                (cw * self.dpi) as i32,
                (ch * self.dpi) as i32,
                1,
            );
        };
        mv(HEADING, 24., 18., w - 48., 36.);
        mv(SUBTITLE, 24., 59., w - 48., 24.);
        mv(PROFILE_LABEL, 24., 104., 125., 25.);
        mv(PROFILE, 152., 98., w - 326., 32.);
        mv(BUILD, w - 158., 98., 134., 32.);
        mv(TARGET_LABEL, 24., 151., 125., 24.);
        mv(FOLDER, 152., 145., 155., 30.);
        mv(STABLE, 319., 145., 130., 30.);
        mv(LAZER, 459., 145., 130., 30.);
        mv(PARALLEL_LABEL, w - 334., 150., 136., 24.);
        mv(PARALLEL, w - 190., 145., 166., 30.);
        mv(PATH, 152., 184., w - 472., 32.);
        mv(BROWSE, w - 308., 184., 110., 32.);
        mv(COMPARE, w - 186., 184., 162., 32.);
        mv(NOTE, 152., 223., w - 456., 40.);
        mv(SESSION_LABEL, w - 294., 228., 96., 24.);
        mv(SESSION, w - 190., 223., 166., 30.);
        mv(REVIEW, 24., 274., 260., 35.);
        mv(FILTER, w - 294., 275., 270., 30.);
        mv(COLLECTIONS, w - 494., 275., 188., 30.);
        mv(COUNTS, 24., 315., w - 48., 24.);
        let table_bottom = h - 246.;
        mv(TABLE, 24., 349., w - 48., (table_bottom - 349.).max(100.));
        mv(SKIP, 24., table_bottom + 12., 108., 32.);
        mv(INCLUDE, 140., table_bottom + 12., 118., 32.);
        mv(SELECT, 266., table_bottom + 12., 118., 32.);
        mv(SKIP_ALL, 392., table_bottom + 12., 88., 32.);
        mv(DETAILS, 488., table_bottom + 12., 98., 32.);
        mv(GET_SIZES, 594., table_bottom + 12., 94., 32.);
        mv(IMPORT, w - 290., table_bottom + 12., 142., 32.);
        mv(OPEN, w - 138., table_bottom + 12., 114., 32.);
        mv(STATUS, 24., h - 190., w - 48., 26.);
        mv(OVERALL, 24., h - 160., w - 48., 26.);
        mv(BAR, 24., h - 130., w - 48., 22.);
        mv(PAUSE, w - 554., h - 94., 126., 32.);
        mv(SKIP_CURRENT, w - 418., h - 94., 116., 32.);
        mv(CANCEL, w - 292., h - 94., 90., 32.);
        mv(DOWNLOAD, w - 192., h - 94., 168., 32.);
        mv(FOOTER, 24., h - 43., w - 48., 30.);
        let widths = [125., (w - 48. - 125. - 160. - 145.).max(220.), 160., 145.];
        for (i, width) in widths.iter().enumerate() {
            SendMessageW(
                self.h(TABLE),
                LVM_SETCOLUMNWIDTH,
                i,
                (width * self.dpi) as isize,
            );
        }
    }
    unsafe fn status(&self, s: &str) {
        set_text(self.h(STATUS), s)
    }
    unsafe fn refresh_progress(&self) {
        let summary = self.progress.summary(
            self.paused && self.work == Work::Downloading,
            self.control.cancelled() && self.work == Work::Downloading,
        );
        set_text(self.h(OVERALL), &summary.label);
        SendMessageW(
            self.h(BAR),
            PBM_SETSTATE,
            if summary.error {
                PBST_ERROR
            } else if summary.stopped {
                PBST_PAUSED
            } else {
                PBST_NORMAL
            } as usize,
            0,
        );
        SendMessageW(self.h(BAR), PBM_SETPOS, summary.position, 0);
    }
    fn destination(&self) -> anyhow::Result<Destination> {
        let s = unsafe { text(self.h(PATH)) };
        let root = PathBuf::from(s.trim());
        if !root.is_absolute() {
            anyhow::bail!("Choose an absolute folder path, such as D:\\Games\\osu downloads.")
        }
        let mut dest = Destination::new(self.kind, root);
        let sess = unsafe { text(self.h(SESSION)) }.trim().to_owned();
        if !sess.is_empty() {
            let _ = fs::create_dir_all(cache_dir());
            let _ = fs::write(cache_dir().join("session.txt"), &sess);
            dest.session = Some(sess);
        }
        Ok(dest)
    }
    fn sink(&self) -> Emit {
        let tx = self.tx.clone();
        let handle = self.hwnd as usize;
        Arc::new(move |event| {
            if tx.send(event).is_ok() {
                unsafe {
                    PostMessageW(handle as HWND, EVENT_MESSAGE, 0, 0);
                }
            }
        })
    }
    unsafe fn accept_inventory(&mut self, inv: Inventory) {
        self.recovered.clear();
        self.progress = Default::default();
        self.refresh_progress();
        self.loaded_profile = text(self.h(PROFILE));
        self.states = vec![RowState::Unchecked; inv.sets.len()];
        self.inventory = Some(inv);
        self.compared = false;
        self.skipped.clear();
        self.bytes.clear();
        self.sizes.clear();
        self.paused = false;
        self.rebuild();
    }
    unsafe fn cell(&self, row: usize, col: i32, value: &str) {
        let mut s = wide(value);
        let item = LVITEMW {
            iSubItem: col,
            pszText: s.as_mut_ptr(),
            ..zeroed()
        };
        SendMessageW(
            self.h(TABLE),
            LVM_SETITEMTEXTW,
            row,
            &item as *const _ as isize,
        );
    }
    unsafe fn checkbox(&self, row: usize, checked: bool) {
        let item = LVITEMW {
            stateMask: LVIS_STATEIMAGEMASK,
            state: if checked { 2 << 12 } else { 1 << 12 },
            ..zeroed()
        };
        SendMessageW(
            self.h(TABLE),
            LVM_SETITEMSTATE,
            row,
            &item as *const _ as isize,
        );
    }
    unsafe fn rebuild(&mut self) {
        SendMessageW(self.h(TABLE), WM_SETREDRAW, 0, 0);
        SendMessageW(self.h(TABLE), LVM_DELETEALLITEMS, 0, 0);
        self.visible.clear();
        if let Some(inv) = &self.inventory {
            let filter = text(self.h(FILTER)).to_lowercase();
            let mut ordered: Vec<_> = (0..inv.sets.len()).collect();
            if let Some((column, ascending)) = self.sort {
                ordered.sort_by(|&a, &b| {
                    crate::sorting::compare(
                        &inv.sets[a],
                        &inv.sets[b],
                        column,
                        ascending,
                        &self.sizes,
                    )
                });
            }
            for index in ordered {
                let set = &inv.sets[index];
                let name = format!("{} — {}", set.artist, set.title);
                if !filter.is_empty()
                    && !format!("{} {name}", set.id)
                        .to_lowercase()
                        .contains(&filter)
                {
                    continue;
                }
                let row = self.visible.len();
                self.visible.push(index);
                let mut id = wide(&set.id.to_string());
                let item = LVITEMW {
                    mask: LVIF_TEXT,
                    iItem: row as i32,
                    pszText: id.as_mut_ptr(),
                    ..zeroed()
                };
                SendMessageW(
                    self.h(TABLE),
                    LVM_INSERTITEMW,
                    0,
                    &item as *const _ as isize,
                );
                self.cell(row, 1, &name);
                self.cell(row, 2, self.states[index].label());
                self.cell(
                    row,
                    3,
                    self.bytes.get(&set.id).map(String::as_str).unwrap_or("—"),
                );
                self.checkbox(
                    row,
                    matches!(
                        self.states[index],
                        RowState::Ready
                            | RowState::Unchecked
                            | RowState::Downloading
                            | RowState::AwaitingVerification
                            | RowState::Verifying
                    ),
                );
            }
        }
        SendMessageW(self.h(TABLE), WM_SETREDRAW, 1, 0);
        InvalidateRect(self.h(TABLE), null(), 1);
        self.update_controls();
    }
    unsafe fn refresh_row(&self, index: usize) {
        if let Some(row) = self.visible.iter().position(|i| *i == index) {
            self.cell(row, 2, self.states[index].label());
            self.checkbox(
                row,
                matches!(
                    self.states[index],
                    RowState::Ready
                        | RowState::Unchecked
                        | RowState::Downloading
                        | RowState::AwaitingVerification
                        | RowState::Verifying
                ),
            );
        }
    }
    unsafe fn update_controls(&self) {
        let idle = self.work == Work::Idle;
        let have = self.inventory.is_some();
        let running = self.work == Work::Downloading;
        EnableWindow(
            self.h(COLLECTIONS),
            (idle && have && text(self.h(PROFILE)) == self.loaded_profile) as i32,
        );
        for id in [PROFILE, BUILD, FOLDER, STABLE, LAZER, PATH, BROWSE] {
            EnableWindow(self.h(id), idle as i32);
        }
        EnableWindow(
            self.h(COMPARE),
            (idle && have && text(self.h(PROFILE)) == self.loaded_profile) as i32,
        );
        EnableWindow(self.h(SKIP), (have && (idle || running)) as i32);
        EnableWindow(self.h(INCLUDE), (have && idle) as i32);
        EnableWindow(self.h(GET_SIZES), (have && idle) as i32);
        EnableWindow(self.h(SELECT), (have && idle && self.compared) as i32);
        EnableWindow(self.h(PAUSE), (have && (idle || running)) as i32);
        EnableWindow(
            self.h(SKIP_CURRENT),
            (running && !self.active_ids.is_empty()) as i32,
        );
        EnableWindow(self.h(CANCEL), (have || !idle) as i32);
        EnableWindow(
            self.h(IMPORT),
            (idle && self.kind == Target::Lazer && self.compared) as i32,
        );
        let ready = self
            .states
            .iter()
            .filter(|s| matches!(s, RowState::Ready | RowState::Failed(_)))
            .count();
        EnableWindow(
            self.h(DOWNLOAD),
            (idle && self.compared && ready > 0 && !self.paused && self.parallel().is_some())
                as i32,
        );
        let noun = if ready == 1 { "mapset" } else { "mapsets" };
        set_text(self.h(DOWNLOAD), &format!("Download {ready} {noun}"));
        InvalidateRect(self.h(DOWNLOAD), null(), 1);
        set_text(
            self.h(PAUSE),
            if self.paused {
                "Resume queue"
            } else {
                "Pause queue"
            },
        );
        if let Some(inv) = &self.inventory {
            let count = |predicate: fn(&RowState) -> bool| {
                self.states.iter().filter(|s| predicate(s)).count()
            };
            let summary = format!(
                "{} mapsets · {} played difficulties     {} ready · {} present · {} skipped · {} downloaded · {} failed",
                inv.sets.len(),
                inv.map_count,
                count(|s| *s == RowState::Ready),
                count(|s| *s == RowState::Present),
                count(|s| *s == RowState::Skipped),
                count(|s| *s == RowState::Downloaded),
                count(|s| matches!(s, RowState::Failed(_)))
            );
            set_text(self.h(COUNTS), &summary);
        }
    }
    unsafe fn compare(&mut self) {
        if text(self.h(PROFILE)) != self.loaded_profile {
            self.error("Build the list for the changed profile first.");
            return;
        }
        let destination = match self.destination() {
            Ok(d) => d,
            Err(e) => {
                self.error(&e.to_string());
                return;
            }
        };
        if destination.kind != Target::Folder && !destination.root.is_dir() {
            self.error("The detected game folder was not found. Use Browse to select your installed game library, or choose a download folder.");
            return;
        }
        if destination.kind == Target::Lazer && !destination.root.join("files").is_dir() {
            self.error("Select lazer's data folder, which contains the files folder and client.realm. You can find it through lazer's settings.");
            return;
        }
        self.work = Work::Scanning;
        self.compared = false;
        self.control = Arc::default();
        self.status("Comparing files in the selected library…");
        self.update_controls();
        let control = self.control.clone();
        let emit = self.sink();
        std::thread::spawn(move || match library::scan(&destination, &control, &emit) {
            Ok(m) => emit(Event::Compared(m)),
            Err(e) => emit(Event::Error(e.to_string())),
        });
    }
    unsafe fn error(&self, s: &str) {
        MessageBoxW(
            self.hwnd,
            wide(s).as_ptr(),
            wide("osu! Map Recovery").as_ptr(),
            MB_OK | MB_ICONWARNING,
        );
    }
    unsafe fn selected(&self) -> Vec<usize> {
        let mut result = vec![];
        let mut index = -1isize;
        loop {
            index = SendMessageW(
                self.h(TABLE),
                LVM_GETNEXTITEM,
                index as usize,
                LVNI_SELECTED as isize,
            );
            if index < 0 {
                break;
            }
            if let Some(i) = self.visible.get(index as usize) {
                result.push(*i)
            }
        }
        result
    }
    unsafe fn skip_index(&mut self, index: usize) {
        if matches!(self.states[index], RowState::Present | RowState::Downloaded) {
            self.refresh_row(index);
            return;
        }
        if let Some(inv) = &self.inventory {
            let id = inv.sets[index].id;
            self.skipped.insert(id);
            if self.work == Work::Downloading {
                self.control.skip(id);
                self.progress.observe(&Event::Row(id, RowState::Skipped));
                self.refresh_progress();
            }
        }
        self.states[index] = RowState::Skipped;
        self.refresh_row(index);
        self.update_controls();
    }
    unsafe fn include_index(&mut self, index: usize) {
        if self.work != Work::Idle || self.states[index] == RowState::Downloaded {
            self.refresh_row(index);
            return;
        }
        if let Some(inv) = &self.inventory {
            let set = &inv.sets[index];
            self.skipped.remove(&set.id);
            self.states[index] = if self.compared {
                if self.local.contains(set) {
                    RowState::Present
                } else {
                    RowState::Ready
                }
            } else {
                RowState::Unchecked
            };
        }
        self.refresh_row(index);
        self.update_controls();
    }
    unsafe fn command(&mut self, id: i32, notification: u32) {
        if notification == EN_CHANGE {
            if id == PARALLEL {
                if let Some(value) = self.parallel() {
                    self.control.set_parallel(value);
                } else {
                    self.status("Parallel downloads must be a positive whole number.");
                }
                self.update_controls();
                return;
            }
            if id == FILTER {
                self.rebuild()
            }
            if id == PATH && self.work == Work::Idle {
                self.recovered.clear();
                self.compared = false;
                for state in &mut self.states {
                    if *state != RowState::Skipped {
                        *state = RowState::Unchecked
                    }
                }
                self.rebuild();
                self.status("Destination changed. Compare this library before downloading.");
            }
            if id == PROFILE && self.work == Work::Idle {
                self.compared = false;
                self.update_controls();
                self.status("Profile changed. Build its map list before downloading.");
            }
            return;
        }
        match id {
            COLLECTIONS if self.work == Work::Idle => {
                if text(self.h(PROFILE)) != self.loaded_profile {
                    self.error("Build the list for the changed profile first.");
                    return;
                }
                let Some(inventory) = self.inventory.clone() else {
                    return;
                };
                let destination = match self.destination() {
                    Ok(d) => d,
                    Err(e) => {
                        self.error(&e.to_string());
                        return;
                    }
                };
                self.work = Work::PreparingCollections;
                self.control = Arc::default();
                self.status(
                    "Preparing collections: identifying downloaded and installed difficulties…",
                );
                self.update_controls();
                let control = self.control.clone();
                let emit = self.sink();
                let recovered = self.recovered.clone();
                std::thread::spawn(move || {
                    let username = inventory.username.clone();
                    match crate::collections::prepare(
                        inventory,
                        &destination,
                        &recovered,
                        &control,
                        &emit,
                    ) {
                        Ok(maps) => emit(Event::CollectionsReady {
                            maps,
                            username,
                            output: destination.output,
                        }),
                        Err(e) => emit(Event::Error(e.to_string())),
                    }
                });
            }
            BUILD if self.work == Work::Idle => {
                let input = text(self.h(PROFILE));
                if let Err(e) = history::profile_key(&input) {
                    self.error(&e.to_string());
                    return;
                }
                self.work = Work::Building;
                self.control = Arc::default();
                self.paused = false;
                self.update_controls();
                let control = self.control.clone();
                let emit = self.sink();
                std::thread::spawn(move || {
                    let result = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(anyhow::Error::from)
                        .and_then(|rt| rt.block_on(history::collect(&input, &control, &emit)));
                    match result {
                        Ok(inv) => {
                            if fs::create_dir_all(cache_dir()).is_ok() {
                                if let Ok(data) = serde_json::to_vec_pretty(&inv) {
                                    let _ = fs::write(cache_dir().join("inventory.json"), data);
                                }
                            }
                            emit(Event::Inventory(inv))
                        }
                        Err(e) => emit(Event::Error(e.to_string())),
                    }
                });
            }
            FOLDER | STABLE | LAZER if self.work == Work::Idle => {
                self.kind = match id {
                    STABLE => Target::Stable,
                    LAZER => Target::Lazer,
                    _ => Target::Folder,
                };
                for button in [FOLDER, STABLE, LAZER] {
                    SendMessageW(
                        self.h(button),
                        BM_SETCHECK,
                        if button == id {
                            BST_CHECKED
                        } else {
                            BST_UNCHECKED
                        } as usize,
                        0,
                    );
                }
                let path = match self.kind {
                    Target::Folder => library::default_folder(),
                    Target::Stable => library::default_stable(),
                    Target::Lazer => library::default_lazer(),
                };
                set_text(self.h(PATH), &path.to_string_lossy());
                set_text(
                    self.h(NOTE),
                    match self.kind {
                        Target::Folder => {
                            "Choose a folder for .osz archives. You can import the same files into either client."
                        }
                        Target::Stable => {
                            "Select stable's Songs folder. The app checks .osu files and archives, then saves missing .osz files here."
                        }
                        Target::Lazer => {
                            "Select lazer's data folder. Downloads stage in ‘Map Downloader’; use Import in lazer when ready."
                        }
                    },
                );
                self.compared = false;
                for state in &mut self.states {
                    if *state != RowState::Skipped {
                        *state = RowState::Unchecked
                    }
                }
                self.rebuild();
                self.status("Check the detected location, then compare the library.");
            }
            BROWSE if self.work == Work::Idle => {
                let title = wide(if self.kind == Target::Lazer {
                    "Choose lazer's data folder (contains files and client.realm)"
                } else {
                    "Choose the folder for maps"
                });
                let info = BROWSEINFOW {
                    hwndOwner: self.hwnd,
                    lpszTitle: title.as_ptr(),
                    ulFlags: BIF_RETURNONLYFSDIRS | BIF_NEWDIALOGSTYLE | BIF_EDITBOX,
                    ..zeroed()
                };
                let pidl = SHBrowseForFolderW(&info);
                if !pidl.is_null() {
                    let mut path = [0u16; 32768];
                    if SHGetPathFromIDListW(pidl, path.as_mut_ptr()) != 0 {
                        let n = path.iter().position(|c| *c == 0).unwrap_or(path.len());
                        set_text(self.h(PATH), &String::from_utf16_lossy(&path[..n]));
                        self.compared = false;
                        for s in &mut self.states {
                            if *s != RowState::Skipped {
                                *s = RowState::Unchecked
                            }
                        }
                        self.rebuild();
                    }
                    CoTaskMemFree(pidl.cast());
                }
            }
            COMPARE if self.work == Work::Idle && self.inventory.is_some() => self.compare(),
            GET_SIZES if self.work == Work::Idle && self.inventory.is_some() => {
                let Some(parallel) = self.parallel() else {
                    self.error("Enter a positive parallel download count.");
                    return;
                };
                let sets = self
                    .inventory
                    .as_ref()
                    .unwrap()
                    .sets
                    .iter()
                    .filter(|s| !self.sizes.contains_key(&s.id))
                    .cloned()
                    .collect::<Vec<_>>();
                self.work = Work::Sizing;
                self.control = Arc::default();
                self.control.set_parallel(parallel);
                self.update_controls();
                self.status("Getting sizes from the mirror. Unsupported sizes stay unknown.");
                let control = self.control.clone();
                let emit = self.sink();
                std::thread::spawn(move || {
                    let result = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(anyhow::Error::from)
                        .and_then(|rt| rt.block_on(download::fetch_sizes(sets, &control, &emit)));
                    match result {
                        Ok(()) => emit(Event::SizesFinished),
                        Err(e) => emit(Event::Error(e.to_string())),
                    }
                });
            }
            SKIP => {
                for index in self.selected() {
                    self.skip_index(index)
                }
            }
            INCLUDE if self.work == Work::Idle => {
                for index in self.selected() {
                    self.include_index(index)
                }
            }
            SKIP_ALL if self.work == Work::Idle && self.compared => {
                for index in 0..self.states.len() {
                    if !matches!(self.states[index], RowState::Present | RowState::Downloaded) {
                        self.skip_index(index)
                    }
                }
                self.status("All missing mapsets skipped. Filter and click Include selected to pick specific maps.");
            }
            SELECT if self.work == Work::Idle && self.compared => {
                for index in 0..self.states.len() {
                    if self.states[index] != RowState::Downloaded {
                        self.include_index(index)
                    }
                }
                self.status("All missing mapsets selected. Press Download when ready.");
            }
            PAUSE => {
                self.paused = !self.paused;
                if self.work == Work::Downloading {
                    self.control.pause(self.paused)
                }
                self.status(if self.paused {
                    "Queue paused. Resume to continue; you can still skip maps or cancel."
                } else if self.work == Work::Downloading {
                    "Resuming download…"
                } else {
                    "Ready for your confirmation. No files are downloading."
                });
                self.update_controls();
                self.refresh_progress();
            }
            SKIP_CURRENT => {
                for id in self.active_ids.clone() {
                    if let Some(index) = self
                        .inventory
                        .as_ref()
                        .and_then(|inv| inv.sets.iter().position(|s| s.id == id))
                    {
                        self.skip_index(index)
                    }
                }
            }
            CANCEL => {
                if self.work != Work::Idle {
                    self.control.cancel();
                    self.status("Cancelling… Completed files will be kept.");
                    self.refresh_progress();
                } else {
                    for index in 0..self.states.len() {
                        self.skip_index(index)
                    }
                    self.paused = false;
                    self.status(
                        "Queue cancelled. Choose Select missing to prepare another download.",
                    );
                    self.update_controls();
                }
            }
            DOWNLOAD if self.work == Work::Idle && self.compared && !self.paused => {
                let destination = match self.destination() {
                    Ok(d) => d,
                    Err(e) => {
                        self.error(&e.to_string());
                        return;
                    }
                };
                let Some(parallel) = self.parallel() else {
                    self.error("Enter a positive parallel download count.");
                    return;
                };
                let mut sets: Vec<_> = self
                    .inventory
                    .as_ref()
                    .unwrap()
                    .sets
                    .iter()
                    .zip(&self.states)
                    .filter(|(_, s)| matches!(s, RowState::Ready | RowState::Failed(_)))
                    .map(|(s, _)| s.clone())
                    .collect();
                if sets.is_empty() {
                    return;
                }
                if let Some((column, ascending)) = self.sort {
                    sets.sort_by(|a, b| {
                        crate::sorting::compare(a, b, column, ascending, &self.sizes)
                    });
                }
                self.work = Work::Downloading;
                self.progress = crate::progress::QueueProgress::start(sets.iter().map(|s| s.id));
                self.control = Arc::default();
                self.control.set_parallel(parallel);
                self.active = None;
                self.active_ids.clear();
                self.update_controls();
                self.refresh_progress();
                let control = self.control.clone();
                let emit = self.sink();
                std::thread::spawn(move || {
                    let result = tokio::runtime::Builder::new_current_thread()
                        .enable_all()
                        .build()
                        .map_err(anyhow::Error::from)
                        .and_then(|rt| {
                            rt.block_on(download::run(sets, destination, &control, &emit))
                        });
                    if let Err(e) = result {
                        emit(Event::Error(e.to_string()))
                    }
                });
            }
            OPEN => {
                if let Ok(d) = self.destination() {
                    if d.output.exists() {
                        ShellExecuteW(
                            self.hwnd,
                            wide("open").as_ptr(),
                            wide(&d.output.to_string_lossy()).as_ptr(),
                            null(),
                            null(),
                            SW_SHOWNORMAL,
                        );
                    } else {
                        self.error("The download folder will be created after you press Download.");
                    }
                }
            }
            IMPORT if self.work == Work::Idle && self.kind == Target::Lazer => {
                if let Err(e) = self.import_lazer() {
                    self.error(&e.to_string())
                }
            }
            DETAILS => {
                if let Some(&i) = self.selected().first() {
                    if let Some(inv) = &self.inventory {
                        let set = &inv.sets[i];
                        let detail = format!(
                            "{} — {}\nMapset {}\n{}\n\nPlayed difficulties: {:?}\n\nOfficial page:\nhttps://osu.ppy.sh/beatmapsets/{}",
                            set.artist,
                            set.title,
                            set.id,
                            match &self.states[i] {
                                RowState::Failed(s) => s.as_str(),
                                s => s.label(),
                            },
                            set.beatmap_ids,
                            set.id
                        );
                        MessageBoxW(
                            self.hwnd,
                            wide(&detail).as_ptr(),
                            wide("Map details").as_ptr(),
                            MB_OK,
                        );
                    }
                }
            }
            _ => {}
        }
    }
    fn import_lazer(&self) -> anyhow::Result<()> {
        let exe=library::lazer_exe().context("lazer was not found in its default install location. Open the download folder and drag the .osz files into lazer.")?;
        let d = self.destination()?;
        let files: Vec<_> = fs::read_dir(&d.output)?
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|s| s.eq_ignore_ascii_case("osz")))
            .collect();
        if files.is_empty() {
            anyhow::bail!("No downloaded .osz files are ready to import.")
        }
        // Each invocation has a bounded command line; lazer forwards files to its running instance.
        for chunk in files.chunks(40) {
            std::process::Command::new(&exe).args(chunk).spawn()?;
        }
        unsafe {
            self.status("Sent downloaded archives to lazer. Wait for its import to finish, then compare again.");
        }
        Ok(())
    }
    unsafe fn process_events(&mut self) {
        while let Ok(event) = self.rx.try_recv() {
            self.progress.observe(&event);
            match event {
                Event::CollectionsReady {
                    maps,
                    username,
                    output,
                } => {
                    self.work = Work::Idle;
                    self.update_controls();
                    if self.close_when_done {
                        DestroyWindow(self.hwnd);
                        return;
                    }
                    if !self.control.cancelled() {
                        self.status("Collections use the loaded profile and local map files.");
                        crate::collection_ui::show(self.hwnd, maps, username, output);
                    }
                }
                Event::Status(s) => {
                    if !self.paused {
                        self.status(&s)
                    }
                }
                Event::Inventory(inv) => {
                    let warnings = inv.warnings.len();
                    self.work = Work::Idle;
                    self.accept_inventory(inv);
                    self.status(&format!("List created. Choose a destination, then compare. {warnings} source warnings (saved in the list)."));
                }
                Event::Compared(local) => {
                    self.progress = Default::default();
                    for (&id, &size) in &local.sizes {
                        self.sizes.insert(id, size);
                        self.bytes
                            .insert(id, format!("{:.1} MB", size as f64 / 1048576.));
                    }
                    self.local = local;
                    self.work = Work::Idle;
                    self.compared = true;
                    if let Some(inv) = &self.inventory {
                        for (i, set) in inv.sets.iter().enumerate() {
                            self.states[i] = if self.local.contains(set) {
                                RowState::Present
                            } else if self.skipped.contains(&set.id) {
                                RowState::Skipped
                            } else {
                                RowState::Ready
                            }
                        }
                    }
                    self.rebuild();
                    self.status(if self.local.warnings.is_empty(){"Ready for your confirmation. No files are downloading."}else{"Comparison finished with unreadable files. These maps remain eligible to download."});
                }
                Event::Row(id, state) => {
                    if state == RowState::Downloaded {
                        self.recovered.insert(id);
                    }
                    if matches!(state, RowState::Downloading | RowState::Verifying) {
                        self.active_ids.insert(id);
                    } else {
                        self.active_ids.remove(&id);
                    }
                    if state == RowState::Downloading {
                        self.active = Some(id)
                    } else if self.active == Some(id) {
                        self.active = None
                    }
                    if let Some(index) = self
                        .inventory
                        .as_ref()
                        .and_then(|inv| inv.sets.iter().position(|s| s.id == id))
                    {
                        self.states[index] = state;
                        self.refresh_row(index)
                    }
                    self.update_controls();
                }
                Event::Progress { id, bytes, total } => {
                    if let Some(size) = total {
                        self.sizes.insert(id, size);
                    }
                    let label = if let Some(total) = total {
                        format!(
                            "{:.1} / {:.1} MB",
                            bytes as f64 / 1048576.,
                            total as f64 / 1048576.
                        )
                    } else {
                        format!("{:.1} MB", bytes as f64 / 1048576.)
                    };
                    self.bytes.insert(id, label.clone());
                    if let Some(row) = self
                        .visible
                        .iter()
                        .position(|i| self.inventory.as_ref().unwrap().sets[*i].id == id)
                    {
                        self.cell(row, 3, &label)
                    }
                }
                Event::Finished {
                    cancelled,
                    downloaded,
                    failed,
                } => {
                    self.work = Work::Idle;
                    self.paused = false;
                    self.active = None;
                    self.active_ids.clear();
                    for i in 0..self.states.len() {
                        if matches!(
                            self.states[i],
                            RowState::Downloading
                                | RowState::AwaitingVerification
                                | RowState::Verifying
                        ) {
                            self.states[i] = RowState::Ready;
                            self.refresh_row(i);
                        }
                    }
                    self.status(&format!(
                        "{}: {downloaded} downloaded, {failed} failed. Completed files are kept.",
                        if cancelled { "Cancelled" } else { "Finished" }
                    ));
                    self.update_controls();
                    if self.close_when_done {
                        DestroyWindow(self.hwnd);
                        return;
                    }
                }
                Event::Error(s) => {
                    let cancelled = self.control.cancelled();
                    if self.work == Work::Downloading {
                        self.progress.error(cancelled);
                    }
                    self.work = Work::Idle;
                    self.active = None;
                    self.active_ids.clear();
                    self.paused = false;
                    for i in 0..self.states.len() {
                        if matches!(
                            self.states[i],
                            RowState::Downloading
                                | RowState::AwaitingVerification
                                | RowState::Verifying
                        ) {
                            self.states[i] = RowState::Ready;
                            self.refresh_row(i)
                        }
                    }
                    self.status(if cancelled {
                        "Cancelled. Completed downloads are kept."
                    } else {
                        &s
                    });
                    self.update_controls();
                    if self.close_when_done {
                        DestroyWindow(self.hwnd);
                        return;
                    }
                    if !cancelled {
                        self.error(&s)
                    }
                }
                Event::Size(id, size) => {
                    self.sizes.insert(id, size);
                    let label = format!("{:.1} MB", size as f64 / 1048576.);
                    self.bytes.insert(id, label.clone());
                    if let Some(row) = self
                        .visible
                        .iter()
                        .position(|i| self.inventory.as_ref().unwrap().sets[*i].id == id)
                    {
                        self.cell(row, 3, &label);
                    }
                }
                Event::SizesFinished => {
                    self.work = Work::Idle;
                    self.rebuild();
                    self.status("Sizes updated where available. Click Size to sort; unknown sizes stay last.");
                    self.update_controls();
                }
            }
        }
        self.refresh_progress();
    }
}
use anyhow::Context;

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_DESTROY {
        PostQuitMessage(0);
        return 0;
    }
    if msg == WM_GETMINMAXINFO {
        let info = &mut *(lparam as *mut MINMAXINFO);
        let dpi = GetDpiForWindow(hwnd).max(96) as f64 / 96.;
        info.ptMinTrackSize = POINT {
            x: (1050. * dpi) as i32,
            y: (730. * dpi) as i32,
        };
        return 0;
    }
    let handled = APP.with(|cell| {
        let Ok(mut borrow) = cell.try_borrow_mut() else {
            return false;
        };
        let Some(app) = borrow.as_mut() else {
            return false;
        };
        match msg {
            WM_DRAWITEM => {
                let item = &*(lparam as *const DRAWITEMSTRUCT);
                if item.CtlID == DOWNLOAD as u32 {
                    let disabled = item.itemState & ODS_DISABLED != 0;
                    let pressed = item.itemState & ODS_SELECTED != 0;
                    let fill = CreateSolidBrush(if disabled {
                        0x00e1e1e1
                    } else if pressed {
                        0x00904700
                    } else {
                        0x00c45f00
                    });
                    FillRect(item.hDC, &item.rcItem, fill);
                    DeleteObject(fill);
                    SetBkMode(item.hDC, TRANSPARENT as i32);
                    SetTextColor(item.hDC, if disabled { 0x00707070 } else { 0x00ffffff });
                    let old = SelectObject(item.hDC, app.font);
                    let mut rect = item.rcItem;
                    let label = wide(&text(item.hwndItem));
                    DrawTextW(
                        item.hDC,
                        label.as_ptr(),
                        -1,
                        &mut rect,
                        DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                    );
                    SelectObject(item.hDC, old);
                    if item.itemState & ODS_FOCUS != 0 {
                        InflateRect(&mut rect, -4, -4);
                        DrawFocusRect(item.hDC, &rect);
                    }
                    true
                } else {
                    false
                }
            }
            WM_SIZE => {
                app.layout();
                true
            }
            WM_DPICHANGED => {
                let rect = &*(lparam as *const RECT);
                SetWindowPos(
                    hwnd,
                    null_mut(),
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                app.fonts();
                app.layout();
                true
            }
            WM_COMMAND => {
                app.command((wparam & 0xffff) as i32, ((wparam >> 16) & 0xffff) as u32);
                true
            }
            WM_NOTIFY => {
                let header = &*(lparam as *const NMHDR);
                if header.idFrom == TABLE as usize && header.code == LVN_COLUMNCLICK {
                    let item = &*(lparam as *const NMLISTVIEW);
                    app.sort_column(item.iSubItem as usize);
                }
                if header.idFrom == TABLE as usize && header.code == LVN_ITEMCHANGED {
                    let item = &*(lparam as *const NMLISTVIEW);
                    if item.iItem >= 0
                        && item.uChanged & LVIF_STATE != 0
                        && (item.uOldState ^ item.uNewState) & LVIS_STATEIMAGEMASK != 0
                    {
                        if let Some(&index) = app.visible.get(item.iItem as usize) {
                            if (item.uNewState >> 12) & 3 == 1 {
                                app.skip_index(index)
                            } else {
                                app.include_index(index)
                            }
                        }
                    }
                }
                true
            }
            EVENT_MESSAGE => {
                app.process_events();
                true
            }
            WM_CLOSE => {
                if app.work != Work::Idle {
                    app.close_when_done = true;
                    app.control.cancel();
                    app.status("Cancelling and closing…");
                } else {
                    DestroyWindow(hwnd);
                }
                true
            }
            _ => false,
        }
    });
    if handled {
        0
    } else {
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

pub fn run() -> anyhow::Result<()> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        CoInitializeEx(null(), COINIT_APARTMENTTHREADED as u32);
        InitCommonControlsEx(&INITCOMMONCONTROLSEX {
            dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
            dwICC: ICC_LISTVIEW_CLASSES | ICC_PROGRESS_CLASS | ICC_STANDARD_CLASSES,
        });
        let instance = GetModuleHandleW(null());
        let class = wide("OsuMapDownloaderWindow");
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: instance,
            hIcon: LoadIconW(instance, 101usize as *const u16),
            lpszClassName: class.as_ptr(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
            ..zeroed()
        };
        if RegisterClassW(&wc) == 0 {
            anyhow::bail!("Could not register the application window.")
        }
        let title = if std::env::args().any(|a| a == "--test-window") {
            "osu! Map Recovery — test"
        } else {
            "osu! Map Recovery"
        };
        let hwnd = CreateWindowExW(
            WS_EX_CONTROLPARENT,
            class.as_ptr(),
            wide(title).as_ptr(),
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            1180,
            860,
            null_mut(),
            null_mut(),
            instance,
            null(),
        );
        if hwnd.is_null() {
            anyhow::bail!("Could not open the application window.")
        }
        let small_icon = LoadImageW(
            instance,
            101usize as *const u16,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_SHARED,
        );
        SendMessageW(hwnd, WM_SETICON, ICON_SMALL as usize, small_icon as isize);
        APP.with(|cell| {
            let mut value = cell.borrow_mut();
            *value = Some(App::new(hwnd));
            value.as_mut().unwrap().init();
        });
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);
        let mut msg: MSG = zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            if !crate::collection_ui::translate(&msg) && IsDialogMessageW(hwnd, &msg) == 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        APP.with(|cell| {
            if let Some(app) = cell.borrow_mut().take() {
                DeleteObject(app.font);
                DeleteObject(app.title_font);
            }
        });
        CoUninitialize();
        Ok(())
    }
}
