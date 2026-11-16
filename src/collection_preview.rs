#![allow(unsafe_op_in_unsafe_fn)]
use serde::Deserialize;
use std::{
    cell::{Cell, RefCell},
    collections::HashSet,
    mem::zeroed,
    ptr::{null, null_mut},
};
use windows_sys::Win32::{
    Foundation::*,
    Graphics::Gdi::*,
    System::LibraryLoader::*,
    UI::{Controls::*, HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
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

#[derive(Deserialize)]
struct Difficulty {
    id: u64,
    set: u64,
    artist: String,
    title: String,
    difficulty: String,
    plays: u64,
    mode: String,
    recovered: bool,
}
struct Preview {
    hwnd: HWND,
    controls: Vec<(usize, HWND)>,
    maps: Vec<Difficulty>,
    visible: Vec<usize>,
    excluded: HashSet<u64>,
    font: HFONT,
    heading: HFONT,
    dpi: f64,
    rebuilding: bool,
    reviewing: bool,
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
impl Preview {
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
            "Design preview · Mezo-'s saved public history · 433 played difficulties",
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
            "My most-played maps",
            WS_TABSTOP | ES_AUTOHSCROLL as u32,
        );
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
        for (index, title) in ["Artist / title", "Difficulty", "Plays"].iter().enumerate() {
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
        self.add(CLOSE, "BUTTON", "Close preview", WS_TABSTOP);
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
        mv(CLOSE, 24., h - 62., 136., 32.);
        mv(BACK, w - 370., h - 62., 160., 32.);
        mv(ACTION, w - 198., h - 62., 174., 32.);
        for (index, width) in [(0, w - 48. - 280.), (1, 190.), (2, 70.)] {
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
    fn selected(&self) -> Vec<&Difficulty> {
        self.visible
            .iter()
            .map(|i| &self.maps[*i])
            .filter(|m| !self.excluded.contains(&m.id))
            .collect()
    }
    unsafe fn update(&self) {
        let rows = self.selected();
        let set_count = rows.iter().map(|m| m.set).collect::<HashSet<_>>().len();
        label(
            self.h(SUMMARY),
            &format!(
                "{} matching difficulties · {} included · {} mapsets",
                self.visible.len(),
                rows.len(),
                set_count
            ),
        );
        let count = text(self.h(COUNT)).parse::<u64>().ok();
        let valid = (self.kind() > 1 || count.is_some_and(|n| n > 0))
            && !text(self.h(NAME)).trim().is_empty()
            && !rows.is_empty();
        EnableWindow(self.h(ACTION), valid as i32);
        InvalidateRect(self.h(ACTION), null(), 1);
        if self.reviewing {
            label(
                self.h(STATUS),
                &format!(
                    "Ready to create ‘{}’ with {} difficulties across {} mapsets.\r\nDesign preview: Create shows a confirmation only. Export and game import are not connected.",
                    text(self.h(NAME)).trim(),
                    rows.len(),
                    set_count
                ),
            );
        } else {
            let description = match self.kind() {
                0 => format!("At least {} recorded plays per difficulty.", count.unwrap_or(0)),
                1 => format!("Top {} difficulties by play count, within the selected game mode.", count.unwrap_or(0)),
                2 => "Example session: difficulties from two mapsets in the bundled sample history.".into(),
                3 => "Every difficulty in the saved public history, within the selected game mode.".into(),
                _ => "Choose individual difficulties using the checkboxes. Start with an empty collection.".into(),
            };
            let hint = if self.kind() < 2 && !count.is_some_and(|n| n > 0) {
                "Enter a positive whole number to continue."
            } else if text(self.h(NAME)).trim().is_empty() {
                "Enter a collection name to continue."
            } else if rows.is_empty() {
                "No difficulties selected. Change the filter or select maps."
            } else {
                "Design preview only. No collection is exported and no game files are changed."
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
        self.visible = self
            .maps
            .iter()
            .enumerate()
            .filter(|(_, m)| key.is_empty() || m.mode == key)
            .filter(|(_, m)| match kind {
                0 => count.is_some_and(|n| n > 0 && m.plays >= n),
                2 => m.recovered,
                _ => true,
            })
            .map(|(i, _)| i)
            .collect();
        if kind == 1 {
            self.visible.truncate(count.unwrap_or(0) as usize);
        }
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
            for (column, value) in [(1, map.difficulty.clone()), (2, map.plays.to_string())] {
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
    unsafe fn review(&mut self, value: bool) {
        self.reviewing = value;
        for id in [NAME, COUNT, TABLE, KIND, MODE] {
            EnableWindow(self.h(id), (!value) as i32);
        }
        EnableWindow(self.h(COUNT), (!value && self.kind() < 2) as i32);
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
                "Create (preview)"
            } else {
                "Review collection"
            },
        );
        self.update();
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if msg == WM_CLOSE {
        DestroyWindow(hwnd);
        return 0;
    }
    let ptr = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut RefCell<Preview>;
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
            if (id == KIND || id == MODE) && event == CBN_SELCHANGE as usize && !p.reviewing {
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
                            "My top 50 maps",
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
                    MessageBoxW(hwnd,wide(&format!("Preview complete: ‘{}’ would contain {} difficulties.\r\n\r\nNo collection was created. This build demonstrates the proposed design only.",text(p.h(NAME)).trim(),p.selected().len())).as_ptr(),wide("Collection design preview").as_ptr(),MB_OK|MB_ICONINFORMATION);
                }
            }
            0
        }
        WM_NOTIFY => {
            let header = &*(l as *const NMHDR);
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
        WM_DRAWITEM => {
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
                let old = SelectObject(item.hDC, p.font);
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
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

pub unsafe fn show(owner: HWND) {
    let existing = WINDOW.with(Cell::get);
    if !existing.is_null() && IsWindow(existing) != 0 {
        ShowWindow(existing, SW_RESTORE);
        SetForegroundWindow(existing);
        return;
    }
    let instance = GetModuleHandleW(null());
    let class = wide("OsuCollectionDesignPreview");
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
        wide("Collections — design preview").as_ptr(),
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
    let mut maps: Vec<Difficulty> =
        serde_json::from_str(include_str!("../assets/collection-preview.json"))
            .expect("valid bundled design sample");
    maps.sort_by_key(|m| std::cmp::Reverse(m.plays));
    let state = Box::new(RefCell::new(Preview {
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
    }));
    let ptr = Box::into_raw(state);
    SetWindowLongPtrW(hwnd, GWLP_USERDATA, ptr as isize);
    WINDOW.with(|v| v.set(hwnd));
    (*ptr).borrow_mut().init();
    ShowWindow(hwnd, SW_SHOW);
    UpdateWindow(hwnd);
}
pub unsafe fn translate(msg: &MSG) -> bool {
    let hwnd = WINDOW.with(Cell::get);
    !hwnd.is_null()
        && (msg.hwnd == hwnd || IsChild(hwnd, msg.hwnd) != 0)
        && IsDialogMessageW(hwnd, msg) != 0
}
