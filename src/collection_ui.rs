#![allow(unsafe_op_in_unsafe_fn)]
use crate::{collections, model::PlayedMap};
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    mem::zeroed,
    ptr::{null, null_mut},
};
use std::{path::PathBuf, sync::mpsc};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::*,
    UI::{
        Controls::Dialogs::*, Controls::*, HiDpi::*, Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
};

thread_local! { static WINDOW: Cell<HWND> = const { Cell::new(null_mut()) }; }
const NAME: usize = 501;
const COUNT: usize = 502;
const TABLE: usize = 503;
const SUMMARY: usize = 504;
const STATUS: usize = 505;
const ACTION: usize = 506;
const BACK: usize = 507;
const CLOSE: usize = 508;
const HEADING: usize = 509;
const SOURCE: usize = 510;
const NAME_LABEL: usize = 511;
const COUNT_LABEL: usize = 512;
const KIND: usize = 513;
const KIND_LABEL: usize = 514;
const MODE: usize = 515;
const MODE_LABEL: usize = 516;
const AVAILABLE: usize = 517;
const SAVED: u32 = WM_APP + 5;

struct Builder {
    hwnd: HWND,
    controls: Vec<(usize, HWND)>,
    maps: Vec<PlayedMap>,
    visible: Vec<usize>,
    excluded: HashSet<u64>,
    font: HFONT,
    heading: HFONT,
    dpi: f64,
    rebuilding: bool,
    reviewing: bool,
    username: String,
    output: PathBuf,
    saving: bool,
    save_rx: Option<mpsc::Receiver<Result<(PathBuf, Option<PathBuf>), String>>>,
}
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}
unsafe fn text(hwnd: HWND) -> String {
    let mut b = vec![0u16; GetWindowTextLengthW(hwnd) as usize + 1];
    let n = GetWindowTextW(hwnd, b.as_mut_ptr(), b.len() as i32);
    String::from_utf16_lossy(&b[..n as usize])
}
unsafe fn label(hwnd: HWND, value: &str) {
    SetWindowTextW(hwnd, wide(value).as_ptr());
}
impl Builder {
    fn h(&self, id: usize) -> HWND {
        self.controls
            .iter()
            .find(|(key, _)| *key == id)
            .map(|(_, h)| *h)
            .unwrap_or(null_mut())
    }
    unsafe fn add(&mut self, id: usize, class: &str, value: &str, style: u32) {
        let h = CreateWindowExW(
            if class == "EDIT" { WS_EX_CLIENTEDGE } else { 0 },
            wide(class).as_ptr(),
            wide(value).as_ptr(),
            WS_CHILD | WS_VISIBLE | style,
            0,
            0,
            1,
            1,
            self.hwnd,
            id as HMENU,
            GetModuleHandleW(null()),
            null(),
        );
        self.controls.push((id, h));
    }
    unsafe fn init(&mut self) {
        self.add(HEADING, "STATIC", "Create a collection", 0);
        self.add(
            SOURCE,
            "STATIC",
            &format!(
                "{} · {} played difficulties · current recovery list",
                self.username,
                self.maps.len()
            ),
            0,
        );
        self.add(KIND_LABEL, "STATIC", "Collection type", 0);
        self.add(
            KIND,
            "COMBOBOX",
            "",
            WS_TABSTOP | CBS_DROPDOWNLIST as u32 | WS_VSCROLL,
        );
        for name in [
            "Frequently played",
            "Most played (top N)",
            "Recovered this session",
            "All played maps",
            "Hand-picked",
        ] {
            SendMessageW(self.h(KIND), CB_ADDSTRING, 0, wide(name).as_ptr() as isize);
        }
        SendMessageW(self.h(KIND), CB_SETCURSEL, 0, 0);
        self.add(MODE_LABEL, "STATIC", "Game mode", 0);
        self.add(
            MODE,
            "COMBOBOX",
            "",
            WS_TABSTOP | CBS_DROPDOWNLIST as u32 | WS_VSCROLL,
        );
        for name in ["All modes", "osu!", "taiko", "catch", "mania"] {
            SendMessageW(self.h(MODE), CB_ADDSTRING, 0, wide(name).as_ptr() as isize);
        }
        SendMessageW(self.h(MODE), CB_SETCURSEL, 0, 0);
        self.add(NAME_LABEL, "STATIC", "Collection name", 0);
        self.add(
            NAME,
            "EDIT",
            "Frequently played",
            WS_TABSTOP | ES_AUTOHSCROLL as u32,
        );
        SendMessageW(self.h(NAME), EM_SETLIMITTEXT, 256, 0);
        self.add(COUNT_LABEL, "STATIC", "Minimum plays", 0);
        self.add(
            COUNT,
            "EDIT",
            "10",
            WS_TABSTOP | ES_NUMBER as u32 | ES_AUTOHSCROLL as u32,
        );
        SendMessageW(self.h(COUNT), EM_SETLIMITTEXT, 9, 0);
        self.add(SUMMARY, "STATIC", "", 0);
        self.add(
            TABLE,
            "SysListView32",
            "",
            WS_TABSTOP | LVS_REPORT | LVS_SHOWSELALWAYS,
        );
        SendMessageW(
            self.h(TABLE),
            LVM_SETEXTENDEDLISTVIEWSTYLE,
            0,
            (LVS_EX_CHECKBOXES | LVS_EX_FULLROWSELECT | LVS_EX_DOUBLEBUFFER | LVS_EX_LABELTIP)
                as isize,
        );
        for (index, title) in ["Artist / title", "Difficulty", "Plays", "Local files"]
            .iter()
            .enumerate()
        {
            let mut title = wide(title);
            let column = LVCOLUMNW {
                mask: LVCF_TEXT | LVCF_WIDTH,
                pszText: title.as_mut_ptr(),
                cx: 100,
                ..zeroed()
            };
            SendMessageW(
                self.h(TABLE),
                LVM_INSERTCOLUMNW,
                index,
                &column as *const _ as isize,
            );
        }
        self.add(STATUS, "STATIC", "", 0);
        self.add(
            ACTION,
            "BUTTON",
            "Review collection",
            WS_TABSTOP | BS_OWNERDRAW as u32,
        );
        self.add(BACK, "BUTTON", "Back to editing", WS_TABSTOP);
        self.add(CLOSE, "BUTTON", "Close", WS_TABSTOP);
        self.add(AVAILABLE, "BUTTON", "Select available", WS_TABSTOP);
        ShowWindow(self.h(BACK), SW_HIDE);
        self.fonts();
        self.layout();
        self.rebuild();
    }
    unsafe fn fonts(&mut self) {
        self.dpi = GetDpiForWindow(self.hwnd).max(96) as f64 / 96.;
        let create = |size: f64, weight: i32| {
            CreateFontW(
                -(size * self.dpi) as i32,
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET as u32,
                0,
                0,
                CLEARTYPE_QUALITY as u32,
                0,
                wide("Segoe UI").as_ptr(),
            )
        };
        let old = self.font;
        let old_heading = self.heading;
        self.font = create(15., 400);
        self.heading = create(25., 600);
        for (id, h) in &self.controls {
            SendMessageW(
                *h,
                WM_SETFONT,
                if *id == HEADING {
                    self.heading
                } else {
                    self.font
                } as usize,
                1,
            );
        }
        if !old.is_null() {
            DeleteObject(old);
        }
        if !old_heading.is_null() {
            DeleteObject(old_heading);
        }
    }
    unsafe fn layout(&self) {
        let mut rect: RECT = zeroed();
        GetClientRect(self.hwnd, &mut rect);
        let w = rect.right as f64 / self.dpi;
        let h = rect.bottom as f64 / self.dpi;
        let mv = |id, x: f64, y: f64, width: f64, height: f64| {
            MoveWindow(
                self.h(id),
                (x * self.dpi) as i32,
                (y * self.dpi) as i32,
                (width * self.dpi) as i32,
                (height * self.dpi) as i32,
                1,
            );
        };
        mv(HEADING, 24., 18., w - 48., 36.);
        mv(SOURCE, 24., 62., w - 48., 28.);
        mv(KIND_LABEL, 24., 100., w - 252., 24.);
        mv(KIND, 24., 128., w - 252., 220.);
        mv(MODE_LABEL, w - 204., 100., 180., 24.);
        mv(MODE, w - 204., 128., 180., 220.);
        mv(NAME_LABEL, 24., 180., w - 252., 24.);
        mv(NAME, 24., 208., w - 252., 32.);
        mv(COUNT_LABEL, w - 204., 180., 180., 24.);
        mv(COUNT, w - 204., 208., 180., 32.);
        mv(SUMMARY, 24., 264., w - 48., 28.);
        mv(TABLE, 24., 300., w - 48., (h - 462.).max(100.));
        mv(STATUS, 24., h - 145., w - 48., 65.);
        mv(CLOSE, 24., h - 62., 90., 32.);
        mv(AVAILABLE, 124., h - 62., 140., 32.);
        mv(BACK, w - 370., h - 62., 160., 32.);
        mv(ACTION, w - 198., h - 62., 174., 32.);
        for (index, width) in [(0, w - 48. - 350.), (1, 160.), (2, 70.), (3, 100.)] {
            SendMessageW(
                self.h(TABLE),
                LVM_SETCOLUMNWIDTH,
                index,
                (width * self.dpi) as isize,
            );
        }
    }
    unsafe fn kind(&self) -> usize {
        SendMessageW(self.h(KIND), CB_GETCURSEL, 0, 0) as usize
    }
    fn selected(&self) -> Vec<&PlayedMap> {
        self.visible
            .iter()
            .map(|i| &self.maps[*i])
            .filter(|m| !self.excluded.contains(&m.id))
            .collect()
    }
    unsafe fn update(&self) {
        let rows = self.selected();
        let missing = rows.iter().filter(|m| m.hashes.is_empty()).count();
        let set_count = rows.iter().map(|m| m.set).collect::<HashSet<_>>().len();
        label(
            self.h(SUMMARY),
            &format!(
                "{} matching · {} selected · {} mapsets · {} unavailable",
                self.visible.len(),
                rows.len(),
                set_count,
                missing
            ),
        );
        let count = text(self.h(COUNT)).parse::<u64>().ok();
        let valid = (self.kind() > 1 || count.is_some_and(|n| n > 0))
            && !text(self.h(NAME)).trim().is_empty()
            && !rows.is_empty()
            && missing == 0
            && !self.saving;
        EnableWindow(self.h(ACTION), valid as i32);
        InvalidateRect(self.h(ACTION), null(), 1);
        if self.saving {
            return;
        }
        if self.reviewing {
            label(
                self.h(STATUS),
                &format!(
                    "Save ‘{}’: {} difficulties across {} mapsets.\r\nChoose a collection.db file. Existing collections are merged and backed up; close osu! before updating its file.",
                    text(self.h(NAME)).trim(),
                    rows.len(),
                    set_count
                ),
            );
        } else {
            let description = match self.kind() {
                0 => format!("At least {} recorded plays per difficulty.", count.unwrap_or(0)),
                1 => format!("Top {} difficulties by play count, within the selected game mode.", count.unwrap_or(0)),
                2 => "Played difficulties from mapsets downloaded and verified in this app session.".into(),
                3 => "Every difficulty in this profile's public history, within the selected game mode.".into(),
                _ => "Choose individual difficulties using the checkboxes. Start with an empty collection.".into(),
            };
            let hint = if self.kind() < 2 && !count.is_some_and(|n| n > 0) {
                "Enter a positive whole number to continue."
            } else if text(self.h(NAME)).trim().is_empty() {
                "Enter a collection name to continue."
            } else if missing > 0 {
                "Selected maps are unavailable. Download them first, untick them, or choose Select available."
            } else if rows.is_empty() {
                "No difficulties selected. Change the filter or select maps."
            } else {
                "Review your selection, then save a collection.db file for stable or lazer import."
            };
            label(self.h(STATUS), &format!("{description}\r\n{hint}"));
        }
    }
    unsafe fn rebuild(&mut self) {
        self.rebuilding = true;
        SendMessageW(self.h(TABLE), WM_SETREDRAW, 0, 0);
        SendMessageW(self.h(TABLE), LVM_DELETEALLITEMS, 0, 0);
        let count = text(self.h(COUNT)).parse::<u64>().ok();
        let kind = self.kind();
        let mode = SendMessageW(self.h(MODE), CB_GETCURSEL, 0, 0) as usize;
        let key = ["", "osu", "taiko", "fruits", "mania"]
            .get(mode)
            .copied()
            .unwrap_or("");
        self.visible = collections::matching(&self.maps, kind, key, count);
        for (row, index) in self.visible.iter().enumerate() {
            let map = &self.maps[*index];
            let mut title = wide(&format!("{} — {}", map.artist, map.title));
            let item = LVITEMW {
                mask: LVIF_TEXT,
                iItem: row as i32,
                pszText: title.as_mut_ptr(),
                ..zeroed()
            };
            SendMessageW(
                self.h(TABLE),
                LVM_INSERTITEMW,
                0,
                &item as *const _ as isize,
            );
            for (column, value) in [
                (1, map.difficulty.clone()),
                (
                    2,
                    map.plays
                        .map(|n| n.to_string())
                        .unwrap_or_else(|| "Unknown".into()),
                ),
                (
                    3,
                    if map.hashes.is_empty() {
                        "Unavailable".into()
                    } else {
                        "Ready".into()
                    },
                ),
            ] {
                let mut value = wide(&value);
                let item = LVITEMW {
                    iSubItem: column,
                    pszText: value.as_mut_ptr(),
                    ..zeroed()
                };
                SendMessageW(
                    self.h(TABLE),
                    LVM_SETITEMTEXTW,
                    row,
                    &item as *const _ as isize,
                );
            }
            let item = LVITEMW {
                stateMask: LVIS_STATEIMAGEMASK,
                state: if self.excluded.contains(&map.id) {
                    1 << 12
                } else {
                    2 << 12
                },
                ..zeroed()
            };
            SendMessageW(
                self.h(TABLE),
                LVM_SETITEMSTATE,
                row,
                &item as *const _ as isize,
            );
        }
        SendMessageW(self.h(TABLE), WM_SETREDRAW, 1, 0);
        InvalidateRect(self.h(TABLE), null(), 1);
        self.rebuilding = false;
        self.update();
    }
    unsafe fn save(&mut self, lazer: bool) {
        let selected: Vec<_> = self.selected().into_iter().cloned().collect();
        if selected.is_empty() || selected.iter().any(|m| m.hashes.is_empty()) {
            return;
        }
        let mut file = vec![0u16; 32768];
        for (out, value) in file.iter_mut().zip(wide(if lazer {
            "osu-collections.zip"
        } else {
            "collection.db"
        })) {
            *out = value;
        }
        let folder = wide(&self.output.to_string_lossy().replace('/', "\\"));
        let filter = wide(if lazer {
            "Lazer import package (*.zip)\0*.zip\0"
        } else {
            "osu! collections (*.db)\0*.db\0"
        });
        let title = wide(if lazer {
            "Export collections for lazer"
        } else {
            "Save collection — existing collections will be merged and backed up"
        });
        let ext = wide(if lazer { "zip" } else { "db" });
        let mut dialog = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: self.hwnd,
            lpstrFilter: filter.as_ptr(),
            lpstrFile: file.as_mut_ptr(),
            nMaxFile: file.len() as u32,
            lpstrInitialDir: folder.as_ptr(),
            lpstrTitle: title.as_ptr(),
            lpstrDefExt: ext.as_ptr(),
            Flags: OFN_EXPLORER | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR,
            ..zeroed()
        };
        if GetSaveFileNameW(&mut dialog) == 0 {
            return;
        }
        let end = file.iter().position(|c| *c == 0).unwrap_or(file.len());
        let path = PathBuf::from(String::from_utf16_lossy(&file[..end]));
        if !lazer && path.exists() && MessageBoxW(self.hwnd, wide("Close osu! before continuing. This adds to the selected collection file, preserves existing collections, and creates a backup. A collection with the same name will be combined.\r\n\r\nMerge and save?").as_ptr(), wide("Update existing collections").as_ptr(), MB_YESNO | MB_ICONQUESTION) != IDYES { return; }
        let name = text(self.h(NAME));
        let (tx, rx) = mpsc::channel();
        self.save_rx = Some(rx);
        self.saving = true;
        for id in [ACTION, BACK, CLOSE, AVAILABLE] {
            EnableWindow(self.h(id), 0);
        }
        label(self.h(STATUS), "Saving collection…");
        let handle = self.hwnd as usize;
        std::thread::spawn(move || {
            let result = (if lazer {
                collections::save_lazer(&path, &name, &selected).map(|_| None)
            } else {
                collections::save(&path, &name, &selected)
            })
            .map(|backup| (path, backup))
            .map_err(|e| format!("{e:#}"));
            let _ = tx.send(result);
            unsafe {
                PostMessageW(handle as HWND, SAVED, 0, 0);
            }
        });
    }
    unsafe fn review(&mut self, value: bool) {
        self.reviewing = value;
        for id in [NAME, COUNT, KIND, MODE] {
            EnableWindow(self.h(id), (!value) as i32);
        }
        EnableWindow(self.h(COUNT), (!value && self.kind() < 2) as i32);
        EnableWindow(self.h(AVAILABLE), 1);
        EnableWindow(self.h(BACK), 1);
        label(
            self.h(AVAILABLE),
            if value {
                "Export for lazer…"
            } else {
                "Select available"
            },
        );
        ShowWindow(self.h(BACK), if value { SW_SHOW } else { SW_HIDE });
        label(
            self.h(HEADING),
            if value {
                "Review your collection"
            } else {
                "Create a collection"
            },
        );
        label(
            self.h(ACTION),
            if value {
                "Save collection…"
            } else {
                "Review collection"
            },
        );
        self.update();
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_DRAWITEM {
        return {
            let item = &*(l as *const DRAWITEMSTRUCT);
            if item.CtlID == ACTION as u32 {
                let disabled = item.itemState & ODS_DISABLED != 0;
                let brush = CreateSolidBrush(if disabled {
                    0x00e1e1e1
                } else if item.itemState & ODS_SELECTED != 0 {
                    0x00904700
                } else {
                    0x00c45f00
                });
                FillRect(item.hDC, &item.rcItem, brush);
                DeleteObject(brush);
                SetBkMode(item.hDC, TRANSPARENT as i32);
                SetTextColor(item.hDC, if disabled { 0x00707070 } else { 0x00ffffff });
                let old = SelectObject(
                    item.hDC,
                    SendMessageW(item.hwndItem, WM_GETFONT, 0, 0) as HFONT,
                );
                let mut r = item.rcItem;
                DrawTextW(
                    item.hDC,
                    wide(&text(item.hwndItem)).as_ptr(),
                    -1,
                    &mut r,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                SelectObject(item.hDC, old);
                if item.itemState & ODS_FOCUS != 0 {
                    InflateRect(&mut r, -4, -4);
                    DrawFocusRect(item.hDC, &r);
                }
                1
            } else {
                DefWindowProcW(hwnd, msg, w, l)
            }
        };
    }

    if msg == WM_CLOSE {
        let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RefCell<Builder>;
        if !ptr.is_null() && (*ptr).try_borrow().map(|p| p.saving).unwrap_or(true) {
            return 0;
        }
        let owner = GetWindow(hwnd, GW_OWNER);
        EnableWindow(owner, 1);
        DestroyWindow(hwnd);
        SetForegroundWindow(owner);
        return 0;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RefCell<Builder>;
    if msg == WM_NCDESTROY {
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
        WINDOW.with(|v| v.set(null_mut()));
        if !ptr.is_null() {
            let preview = Box::from_raw(ptr).into_inner();
            DeleteObject(preview.font);
            DeleteObject(preview.heading);
        }
        return DefWindowProcW(hwnd, msg, w, l);
    }
    if msg == WM_GETMINMAXINFO {
        let info = &mut *(l as *mut MINMAXINFO);
        let d = GetDpiForWindow(hwnd).max(96) as f64 / 96.;
        info.ptMinTrackSize = POINT {
            x: (760. * d) as i32,
            y: (730. * d) as i32,
        };
        return 0;
    }
    if ptr.is_null() {
        return DefWindowProcW(hwnd, msg, w, l);
    }
    let Ok(mut p) = (*ptr).try_borrow_mut() else {
        return DefWindowProcW(hwnd, msg, w, l);
    };
    match msg {
        SAVED => {
            let result = p.save_rx.as_ref().and_then(|rx| rx.try_recv().ok());
            if let Some(result) = result {
                p.save_rx = None;
                p.saving = false;
                EnableWindow(p.h(CLOSE), 1);
                p.review(false);
                match result {
                    Ok((path, backup)) => {
                        let backup = backup
                            .map(|b| format!("\r\nBackup: {}", b.display()))
                            .unwrap_or_default();
                        label(
                            p.h(STATUS),
                            &format!("Collection saved to {}", path.display()),
                        );
                        let instructions = if path
                            .extension()
                            .is_some_and(|e| e.eq_ignore_ascii_case("zip"))
                        {
                            "Extract this ZIP. In desktop lazer, open Settings > Run setup wizard > Import. Choose the extracted folder, select Collections and import. The matching maps must also be installed."
                        } else {
                            "Stable: use its collection.db beside osu!.exe while osu! is closed. If you exported elsewhere, save/merge into the game's file to use the collection. For lazer, use Export for lazer in the review step."
                        };
                        MessageBoxW(
                            hwnd,
                            wide(&format!(
                                "Collection saved to {}{backup}\r\n\r\n{instructions}",
                                path.display()
                            ))
                            .as_ptr(),
                            wide("Collection saved").as_ptr(),
                            MB_OK | MB_ICONINFORMATION,
                        );
                    }
                    Err(error) => {
                        label(p.h(STATUS), &format!("Could not save: {error}"));
                        MessageBoxW(
                            hwnd,
                            wide(&error).as_ptr(),
                            wide("Cannot save collection").as_ptr(),
                            MB_OK | MB_ICONERROR,
                        );
                    }
                }
            }
            0
        }
        WM_SIZE => {
            p.layout();
            0
        }
        WM_DPICHANGED => {
            let r = &*(l as *const RECT);
            SetWindowPos(
                hwnd,
                null_mut(),
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            p.fonts();
            p.layout();
            0
        }
        WM_COMMAND => {
            let id = w & 0xffff;
            let event = (w >> 16) & 0xffff;
            if p.saving {
                return 0;
            }
            if id == AVAILABLE && p.reviewing {
                p.save(true);
            } else if id == AVAILABLE {
                p.excluded = p
                    .maps
                    .iter()
                    .filter(|m| m.hashes.is_empty())
                    .map(|m| m.id)
                    .collect();
                p.rebuild();
            } else if (id == KIND || id == MODE) && event == CBN_SELCHANGE as usize && !p.reviewing
            {
                if id == KIND {
                    let kind = p.kind();
                    p.excluded = if kind == 4 {
                        p.maps.iter().map(|m| m.id).collect()
                    } else {
                        HashSet::new()
                    };
                    label(
                        p.h(COUNT_LABEL),
                        if kind == 1 {
                            "Number of difficulties"
                        } else {
                            "Minimum plays"
                        },
                    );
                    label(p.h(COUNT), if kind == 1 { "50" } else { "10" });
                    EnableWindow(p.h(COUNT), (kind < 2) as i32);
                    label(
                        p.h(NAME),
                        [
                            "Frequently played",
                            "My most played maps",
                            "Recovered maps",
                            "My played maps",
                            "My collection",
                        ][kind],
                    );
                }
                p.rebuild();
            } else if id == CLOSE || id == 2 {
                PostMessageW(hwnd, WM_CLOSE, 0, 0);
            } else if (id == NAME || id == COUNT) && event == EN_CHANGE as usize && !p.reviewing {
                if id == COUNT {
                    p.rebuild();
                } else {
                    p.update();
                }
            } else if id == BACK {
                p.review(false);
            } else if id == ACTION {
                if !p.reviewing {
                    p.review(true);
                } else {
                    p.save(false);
                }
            }
            0
        }
        WM_NOTIFY => {
            let header = &*(l as *const NMHDR);
            // Keep the list scrollable in review while freezing its checkboxes.
            if header.idFrom == TABLE && header.code == LVN_ITEMCHANGING && p.reviewing {
                let item = &*(l as *const NMLISTVIEW);
                if item.uChanged & LVIF_STATE != 0
                    && (item.uOldState ^ item.uNewState) & LVIS_STATEIMAGEMASK != 0
                {
                    return 1;
                }
            }
            if header.idFrom == TABLE
                && header.code == LVN_ITEMCHANGED
                && !p.rebuilding
                && !p.reviewing
            {
                let item = &*(l as *const NMLISTVIEW);
                if item.iItem >= 0
                    && item.uChanged & LVIF_STATE != 0
                    && (item.uOldState ^ item.uNewState) & LVIS_STATEIMAGEMASK != 0
                {
                    if let Some(index) = p.visible.get(item.iItem as usize) {
                        let id = p.maps[*index].id;
                        if (item.uNewState >> 12) & 3 == 1 {
                            p.excluded.insert(id);
                        } else {
                            p.excluded.remove(&id);
                        }
                        p.update();
                    }
                }
            }
            0
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

pub unsafe fn show(owner: HWND, mut maps: Vec<PlayedMap>, username: String, output: PathBuf) {
    let existing = WINDOW.with(Cell::get);
    if !existing.is_null() && IsWindow(existing) != 0 {
        ShowWindow(existing, SW_RESTORE);
        SetForegroundWindow(existing);
        return;
    }
    let instance = GetModuleHandleW(null());
    let class = wide("OsuCollectionBuilder");
    let wc = WNDCLASSW {
        lpfnWndProc: Some(procedure),
        hInstance: instance,
        lpszClassName: class.as_ptr(),
        hIcon: LoadIconW(instance, 101usize as *const u16),
        hCursor: LoadCursorW(null_mut(), IDC_ARROW),
        hbrBackground: (COLOR_BTNFACE + 1) as HBRUSH,
        ..zeroed()
    };
    RegisterClassW(&wc);
    let dpi = GetDpiForWindow(owner).max(96) as f64 / 96.;
    let mut parent: RECT = zeroed();
    GetWindowRect(owner, &mut parent);
    let width = (880. * dpi) as i32;
    let height = (840. * dpi) as i32;
    let hwnd = CreateWindowExW(
        WS_EX_CONTROLPARENT,
        class.as_ptr(),
        wide("Collections — osu! Map Recovery").as_ptr(),
        WS_OVERLAPPEDWINDOW,
        parent.left + (parent.right - parent.left - width) / 2,
        parent.top + (parent.bottom - parent.top - height) / 2,
        width,
        height,
        owner,
        null_mut(),
        instance,
        null(),
    );
    if hwnd.is_null() {
        return;
    }
    maps.sort_by_key(|m| std::cmp::Reverse(m.plays));
    let state = Box::new(RefCell::new(Builder {
        hwnd,
        controls: vec![],
        maps,
        visible: vec![],
        excluded: HashSet::new(),
        font: null_mut(),
        heading: null_mut(),
        dpi,
        rebuilding: false,
        reviewing: false,
        username,
        output,
        saving: false,
        save_rx: None,
    }));
    let ptr = Box::into_raw(state);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
    WINDOW.with(|v| v.set(hwnd));
    (*ptr).borrow_mut().init();
    EnableWindow(owner, 0);
    ShowWindow(hwnd, SW_SHOW);
    UpdateWindow(hwnd);
}
pub unsafe fn translate(msg: &MSG) -> bool {
    let hwnd = WINDOW.with(Cell::get);
    !hwnd.is_null()
        && (msg.hwnd == hwnd || IsChild(hwnd, msg.hwnd) != 0)
        && IsDialogMessageW(hwnd, msg) != 0
}
