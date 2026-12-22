//! Small, independent Desktop widgets. Explorer never paints their backing folders
//! during a refresh. Each position and attribute change belongs to one directory ID.
use crate::{
    desktop, dropzone,
    engine::{Command, Show},
    groups::{err, label, Groups, Reply, Source},
    watch::{Control, Gesture},
};
use std::{
    collections::HashMap,
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{atomic::Ordering::Relaxed, mpsc, Arc},
    thread,
    time::{Duration, Instant},
};
use windows::{
    core::{w, Owned, Result as WinResult, HSTRING},
    Win32::{
        Foundation::{COLORREF, E_FAIL, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        Storage::FileSystem::{
            SetFileAttributesW, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM,
            FILE_FLAGS_AND_ATTRIBUTES,
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            Ole::{OleInitialize, OleUninitialize, RevokeDragDrop},
            SystemServices::MK_CONTROL,
        },
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

type Point = (i32, i32);
const MASK: u32 = FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy)]
struct Placement {
    center: Point,
    original: u32,
    hidden: bool,
}
fn record(g: &Groups, s: &Source) -> PathBuf {
    g.data.join(format!("{}.tile.json", s.id))
}
fn load(g: &Groups, s: &Source) -> Option<Placement> {
    serde_json::from_slice(&fs::read(record(g, s)).ok()?).ok()
}
fn save(g: &Groups, s: &Source, p: Placement) -> Reply<()> {
    let mut f = tempfile::NamedTempFile::new_in(&g.data).map_err(err)?;
    serde_json::to_writer(&mut f, &p).map_err(err)?;
    f.persist(record(g, s)).map_err(err)?;
    Ok(())
}
pub fn managed(g: &Groups, s: &Source) -> bool {
    load(g, s).is_some_and(|p| p.hidden)
}
pub fn forget(g: &Groups, s: &Source) {
    let _ = fs::remove_file(record(g, s));
}
fn attributes(s: &Source) -> Reply<u32> {
    s.verify()?;
    let meta = fs::symlink_metadata(&s.path).map_err(err)?;
    if !meta.is_dir() {
        return Err("ไม่พบโฟลเดอร์กลุ่ม".into());
    }
    Ok(meta.file_attributes())
}
fn change(s: &Source, bits: u32) -> Reply<()> {
    let attrs = attributes(s)?;
    let next = (attrs & !MASK) | (bits & MASK);
    if next != attrs {
        unsafe {
            SetFileAttributesW(
                &HSTRING::from(s.path.as_os_str()),
                FILE_FLAGS_AND_ATTRIBUTES(next),
            )
            .map_err(err)?;
        }
        desktop::notify_attributes(&s.path);
    }
    Ok(())
}
fn hide(g: &Groups, s: &Source, center: Point) -> Reply<()> {
    let attrs = attributes(s)?;
    let original = load(g, s)
        .filter(|p| p.hidden)
        .map_or(attrs & MASK, |p| p.original);
    // Persist the recovery data before changing either attribute.
    save(
        g,
        s,
        Placement {
            center,
            original,
            hidden: true,
        },
    )?;
    change(s, MASK)
}
fn restore(g: &Groups, s: &Source) -> Reply<()> {
    if let Some(mut p) = load(g, s).filter(|p| p.hidden) {
        change(s, p.original)?;
        p.hidden = false;
        save(g, s, p)?;
    }
    Ok(())
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_CLOSE => LRESULT(0),
        _ => DefWindowProcW(hwnd, msg, wp, lp),
    }
}

// Rasterize only the label into a grayscale mask, preserving native Thai shaping.
fn caption(text: &str, width: i32, height: i32) -> WinResult<Vec<u8>> {
    unsafe {
        let mut bits = std::ptr::null_mut();
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as _,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let bmp = Owned::new(CreateDIBSection(
            None,
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        )?);
        let font = Owned::new(CreateFontW(
            -(height * 63 / 100),
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            DEFAULT_PITCH.0 as _,
            w!("Segoe UI"),
        ));
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return Err(E_FAIL.into());
        }
        let old = SelectObject(dc, (*bmp).into());
        let old_font = SelectObject(dc, (*font).into());
        let _ = PatBlt(dc, 0, 0, width, height, BLACKNESS);
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0xffffff));
        let mut rect = RECT {
            left: 2,
            right: width - 2,
            top: 0,
            bottom: height,
        };
        let mut wide = text.encode_utf16().collect::<Vec<_>>();
        DrawTextW(
            dc,
            &mut wide,
            &mut rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS,
        );
        let _ = GdiFlush();
        let mask = std::slice::from_raw_parts(bits.cast::<u32>(), (width * height) as usize)
            .iter()
            .map(|v| *v as u8)
            .collect();
        SelectObject(dc, old_font);
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
        Ok(mask)
    }
}

struct Tile {
    hwnd: HWND,
    source: Source,
    icon: PathBuf,
    preview: image::RgbaImage,
    modified: u64,
    at: Point,
    preferred: Point,
    side: i32,
    width: i32,
    height: i32,
    drops: mpsc::Receiver<dropzone::DropMessage>,
}
impl Drop for Tile {
    fn drop(&mut self) {
        unsafe {
            let _ = RevokeDragDrop(self.hwnd);
            let _ = DestroyWindow(self.hwnd);
        }
    }
}
impl Tile {
    fn origin(&self) -> Point {
        (self.at.0 - self.width / 2, self.at.1 - self.side / 2)
    }
    fn load_preview(path: &Path) -> Reply<image::RgbaImage> {
        Ok(image::load_from_memory_with_format(
            &fs::read(path).map_err(err)?,
            image::ImageFormat::Ico,
        )
        .map_err(err)?
        .into_rgba8())
    }
    fn draw(&self, preview: &image::RgbaImage, name: &str) -> Reply<()> {
        let (w, h, n) = (self.width, self.height, self.side);
        let img = crate::shortcut::scaled(preview.clone(), n as u32);
        let mask = caption(name, w, h - n).map_err(err)?;
        let (x, y) = self.origin();
        dropzone::upload(self.hwnd, (x, y, x + w, y + h), |u, v| {
            let i = u - (w - n) / 2;
            if v < n {
                if !(0..n).contains(&i) {
                    return 0;
                }
                let [r, g, b, a] = img.get_pixel(i as u32, v as u32).0;
                let a = u32::from(a);
                // Nonzero hit alpha keeps even a fully clear Glass tile draggable.
                let c = |v: u8| (u32::from(v) * a + 127) / 255;
                return (a.max(1) << 24) | (c(r) << 16) | (c(g) << 8) | c(b);
            }
            let k = ((v - n) * w + u) as usize;
            let white = u32::from(mask[k]);
            let mut shadow = 0;
            for offset in [-w - 1, -w, -w + 1, -1, 1, w] {
                if let Some(&a) = mask.get((k as i32 + offset) as usize) {
                    shadow = shadow.max(u32::from(a))
                }
            }
            let alpha = white + shadow * (255 - white) / 255;
            (alpha.max(1) << 24) | (white * 0x010101)
        })
        .map_err(err)
    }
    fn resize(&mut self, side: i32, width: i32, at: Point) -> Reply<()> {
        let old = (self.side, self.width, self.height, self.at);
        self.side = side;
        self.width = width;
        self.height = side + caption_height(side);
        self.at = at;
        // UpdateLayeredWindow replaces the pixels, size and hit area together.
        if let Err(e) = self.draw(&self.preview, &label(&self.source.path)) {
            (self.side, self.width, self.height, self.at) = old;
            return Err(e);
        }
        Ok(())
    }
    fn position(&self) -> WinResult<()> {
        let (x, y) = self.origin();
        unsafe {
            SetWindowPos(
                self.hwnd,
                Some(HWND_BOTTOM),
                x,
                y,
                0,
                0,
                SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
        }
    }
    fn new(
        source: Source,
        icon: PathBuf,
        at: Point,
        side: i32,
        width: i32,
        instance: HINSTANCE,
    ) -> Reply<Self> {
        let height = side + caption_height(side);
        let preview = Self::load_preview(&icon)?;
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("DeskNest.Tile"),
                &HSTRING::from(label(&source.path)),
                WS_POPUP,
                0,
                0,
                width,
                height,
                None,
                None,
                Some(instance),
                None,
            )
        }
        .map_err(err)?;
        let (tx, drops) = mpsc::channel();
        let tile = Self {
            hwnd,
            source,
            modified: fs::metadata(&icon)
                .map(|m| m.last_write_time())
                .unwrap_or_default(),
            icon,
            preview,
            preferred: at,
            at,
            side,
            width,
            height,
            drops,
        };
        dropzone::register(hwnd, tx).map_err(err)?;
        tile.draw(&tile.preview, &label(&tile.source.path))?;
        tile.position().map_err(err)?;
        Ok(tile)
    }
}

fn dimensions(size: i32, spacing: i32) -> (i32, i32) {
    let side = size.clamp(16, 512);
    (side, spacing.clamp(side + 2, side + 192))
}
fn caption_height(side: i32) -> i32 {
    (side * 45 / 100).clamp(20, 38)
}
fn work_area(at: Point) -> Option<RECT> {
    unsafe {
        let monitor = MonitorFromPoint(POINT { x: at.0, y: at.1 }, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as _,
            ..Default::default()
        };
        GetMonitorInfoW(monitor, &mut info)
            .as_bool()
            .then_some(info.rcWork)
    }
}

fn clamp(at: Point, w: i32, n: i32) -> Point {
    let Some(r) = work_area(at) else { return at };
    let x = r.left + w / 2;
    let y = r.top + n / 2;
    (
        at.0.clamp(x, (r.right - (w + 1) / 2).max(x)),
        at.1.clamp(y, (r.bottom - (n + 1) / 2 - caption_height(n)).max(y)),
    )
}

// Work in screen pixels throughout. The center of the image, not the
// pointer or the baseline of the caption, is the grid anchor.
fn nearest_slot(
    at: Point,
    work: RECT,
    width: i32,
    side: i32,
    grid: &desktop::SnapGrid,
) -> Option<Point> {
    let (sx, sy) = grid.spacing;
    if sx < 16 || sy < 16 {
        return None;
    }
    let mut closest = None;
    let mut best = i64::MAX;
    let start_x = work.left + sx / 2;
    let start_y = work.top + sy / 2;
    let bottom = work.bottom - (side + 1) / 2 - caption_height(side);
    for y in (start_y..=bottom).step_by(sy as usize) {
        if y < work.top + side / 2 {
            continue;
        }
        for x in (start_x..=work.right - (width + 1) / 2).step_by(sx as usize) {
            if x < work.left + width / 2 {
                continue;
            }
            let distance =
                (i64::from(x) - i64::from(at.0)).pow(2) + (i64::from(y) - i64::from(at.1)).pow(2);
            if distance >= best {
                continue;
            }
            if grid.occupied.iter().any(|&(ox, oy)| {
                x.abs_diff(ox) < (sx / 2).max(side).min(sx) as u32
                    && y.abs_diff(oy) < (sy / 2).max(side + 12).min(sy) as u32
            }) {
                continue;
            }
            best = distance;
            closest = Some((x, y));
        }
    }
    closest
}

pub fn new_group_slot(control: &Control, at: Point) -> Reply<Point> {
    let mut grid = desktop::snap_layout()?;
    let (side, width) = dimensions(grid.icon_size, grid.spacing.0);
    grid.occupied.extend(
        control
            .tiles
            .lock()
            .map_err(err)?
            .values()
            .map(|t| t.center),
    );
    grid.occupied.extend(
        control
            .pending_positions
            .lock()
            .map_err(err)?
            .values()
            .copied(),
    );
    work_area(at)
        .and_then(|work| nearest_slot(at, work, width, side, &grid))
        .ok_or_else(|| "ไม่พบช่องว่างบน Desktop สำหรับกลุ่มใหม่".to_owned())
}

struct Drag {
    hwnd: HWND,
    start: Point,
    at: Point,
    moved: bool,
    grid: Option<mpsc::Receiver<desktop::SnapGrid>>,
}
struct Board {
    instance: HINSTANCE,
    groups: Groups,
    tiles: HashMap<String, Tile>,
    control: Arc<Control>,
    sink: mpsc::Sender<Command>,
    drag: Option<Drag>,
}
impl Board {
    fn reflow(&mut self, mut grid: desktop::SnapGrid) -> Reply<()> {
        let size = grid.icon_size;
        let sx = grid.spacing.0;
        let (side, width) = dimensions(size, sx);
        let mut tiles: Vec<_> = self.tiles.iter_mut().collect();
        tiles.sort_by_key(|(id, t)| (t.preferred, *id));
        for (_, t) in tiles {
            let at = work_area(t.preferred)
                .and_then(|r| nearest_slot(t.preferred, r, width, side, &grid))
                .unwrap_or_else(|| clamp(t.preferred, width, side));
            grid.occupied.push(at);
            if (t.side, t.width, t.at) != (side, width, at) {
                t.resize(side, width, at)?;
            }
        }
        self.control
            .icon_half_width
            .store((size.max(sx) + 1) / 2, Relaxed);
        self.publish();
        Ok(())
    }
    fn emit(&self, g: Gesture) {
        let _ = self.sink.send(Command::Show(Show::Tile(g)));
    }
    fn sync(&mut self) -> Reply<()> {
        let paused = self.control.paused.load(Relaxed);
        let g = &self.groups;
        let mut active = std::collections::HashSet::new();
        let mut layout = None;
        for entry in g.groups()? {
            let Some(s) = g.group(&entry.path) else {
                continue;
            };
            let id = s.id.clone();
            if paused {
                restore(g, &s)?;
                continue;
            }
            let Some(icon) = g.bound_icon(&s) else {
                if self.tiles.contains_key(&id) {
                    active.insert(id);
                } else {
                    restore(g, &s)?;
                }
                continue;
            };
            active.insert(id.clone());
            if let Some(tile) = self.tiles.get_mut(&id) {
                let modified = fs::metadata(&icon).map_err(err)?.last_write_time();
                if tile.icon != icon || tile.modified != modified || tile.source.path != s.path {
                    let caption = label(&s.path);
                    let preview = Tile::load_preview(&icon)?;
                    tile.draw(&preview, &caption)?;
                    tile.preview = preview;
                    if tile.source.path != s.path {
                        unsafe { SetWindowTextW(tile.hwnd, &HSTRING::from(caption)) }
                            .map_err(err)?;
                    }
                    tile.modified = modified;
                    tile.icon = icon;
                    tile.source = s.clone();
                }
                if unsafe { !IsWindowVisible(tile.hwnd).as_bool() || IsIconic(tile.hwnd).as_bool() }
                {
                    unsafe {
                        let _ = ShowWindow(tile.hwnd, SW_SHOWNOACTIVATE);
                    }
                    tile.position().map_err(err)?;
                }
                if attributes(&s)? & MASK != MASK {
                    change(&s, MASK)?;
                }
                continue;
            }
            if layout.is_none() {
                layout = Some(desktop::items_with_metrics()?);
            }
            let (items, metrics) = layout.as_ref().unwrap();
            let (side, width) = dimensions(metrics.icon_size, metrics.spacing_x);
            let hint = self
                .control
                .pending_positions
                .lock()
                .unwrap()
                .remove(&s.path);
            let at = hint
                .or_else(|| load(g, &s).map(|p| p.center))
                .or_else(|| items.iter().find(|i| i.path == s.path).map(|i| (i.x, i.y)));
            let Some(at) = at else { continue };
            let mut tile = Tile::new(
                s.clone(),
                icon,
                clamp(at, width, side),
                side,
                width,
                self.instance,
            )?;
            tile.preferred = at;
            if let Err(e) = hide(g, &s, at) {
                let _ = restore(g, &s);
                return Err(e);
            }
            self.tiles.insert(id, tile);
            self.control.refresh.store(true, Relaxed);
        }
        self.tiles.retain(|id, _| active.contains(id));
        self.publish();
        Ok(())
    }
    fn publish(&self) {
        let mut map = self.control.tiles.lock().unwrap();
        map.clear();
        map.extend(self.tiles.values().map(|t| {
            (
                t.source.path.clone(),
                crate::watch::TileBounds {
                    center: t.at,
                    side: t.side,
                    width: t.width,
                },
            )
        }));
    }
    fn input(&mut self, msg: &MSG) {
        let Some(t) = self.tiles.values_mut().find(|t| t.hwnd == msg.hwnd) else {
            return;
        };
        let cursor = msg.pt;
        match msg.message {
            WM_LBUTTONDOWN => {
                unsafe {
                    SetCapture(t.hwnd);
                }
                self.drag = Some(Drag {
                    hwnd: t.hwnd,
                    start: (cursor.x, cursor.y),
                    at: t.at,
                    moved: false,
                    grid: None,
                });
            }
            WM_MOUSEMOVE | WM_LBUTTONUP => {
                let Some(d) = self.drag.as_mut().filter(|d| d.hwnd == t.hwnd) else {
                    return;
                };
                let dx = cursor.x - d.start.0;
                let dy = cursor.y - d.start.1;
                if !d.moved && dx.abs().max(dy.abs()) >= 4 {
                    d.moved = true;
                    // Start the Shell query on the existing watcher. Never
                    // query Explorer on each mouse movement.
                    if d.grid.is_none() {
                        let (tx, rx) = mpsc::channel();
                        self.control.snap_request.lock().unwrap().replace(tx);
                        d.grid = Some(rx);
                    }
                }
                if d.moved {
                    let next = clamp((d.at.0 + dx, d.at.1 + dy), t.width, t.side);
                    if t.at != next {
                        t.at = next;
                        let _ = t.position();
                    }
                }
                if msg.message == WM_LBUTTONUP {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    let drag = self.drag.take().unwrap();
                    if drag.moved {
                        let grid = drag
                            .grid
                            .and_then(|rx| rx.try_recv().ok())
                            .or_else(|| desktop::snap_layout().ok());
                        let snapped = grid.and_then(|mut grid| {
                            let map = self.control.tiles.lock().ok()?;
                            grid.occupied.extend(
                                map.iter()
                                    .filter(|(path, _)| **path != t.source.path)
                                    .map(|(_, p)| p.center),
                            );
                            nearest_slot(t.at, work_area(t.at)?, t.width, t.side, &grid)
                        });
                        t.at = snapped.unwrap_or(drag.at);
                        if snapped.is_some() {
                            t.preferred = t.at;
                        }
                        let _ = t.position();
                        if let Some(mut p) = load(&self.groups, &t.source) {
                            p.center = t.at;
                            let _ = save(&self.groups, &t.source, p);
                        }
                        self.publish();
                    } else if !self.control.click_disabled.load(Relaxed)
                        && t.source.verify().is_ok()
                    {
                        let click = Gesture::Selected(t.source.path.clone(), t.at.0, t.at.1);
                        self.emit(click);
                    }
                }
            }
            WM_RBUTTONUP if t.source.verify().is_ok() => {
                if !self.groups.is_empty_group(&t.source) {
                    let _ = crate::files::open(&t.source.path);
                    return;
                }
                match crate::tray::menu(
                    t.hwnd,
                    cursor.x,
                    cursor.y,
                    &[(1, "เปิดโฟลเดอร์ใน Explorer"), (0, ""), (2, "ลบกลุ่มเปล่า…")],
                ) {
                    Some(1) => {
                        let _ = crate::files::open(&t.source.path);
                    }
                    Some(2) if crate::tray::confirm_delete(t.hwnd, &label(&t.source.path)) => {
                        if let Err(e) = self.groups.delete_empty(&t.source) {
                            unsafe {
                                MessageBoxW(
                                    Some(t.hwnd),
                                    &HSTRING::from(e),
                                    w!("DeskNest"),
                                    MB_ICONERROR | MB_OK,
                                );
                            }
                        }
                    }
                    _ => {}
                }
            }
            _ => {}
        }
    }
    fn tick(&mut self) {
        if self.drag.as_ref().is_some_and(|d| unsafe {
            GetCapture() != d.hwnd || GetAsyncKeyState(VK_ESCAPE.0 as i32) < 0
        }) {
            let drag = self.drag.take().unwrap();
            if let Some(t) = self.tiles.values_mut().find(|t| t.hwnd == drag.hwnd) {
                t.at = drag.at;
                let _ = t.position();
                unsafe {
                    if GetCapture() == t.hwnd {
                        let _ = ReleaseCapture();
                    }
                }
            }
        }
        // Background windows do not receive captured moves outside their bounds
        // on every system. Follow the same press until release or cancellation.
        if let Some(d) = &self.drag {
            let mut pt = POINT::default();
            if unsafe { GetCursorPos(&mut pt) }.is_ok() {
                let message = if unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } < 0 {
                    WM_MOUSEMOVE
                } else {
                    WM_LBUTTONUP
                };
                self.input(&MSG {
                    hwnd: d.hwnd,
                    message,
                    pt,
                    ..Default::default()
                });
            }
        }
        for tile in self.tiles.values() {
            while let Ok((paths, x, y)) = tile.drops.try_recv() {
                if !self.control.paused.load(Relaxed) && tile.source.verify().is_ok() {
                    self.emit(Gesture::Drop {
                        paths,
                        targets: vec![tile.source.path.clone()],
                        anchor: tile.at,
                        release: (x, y),
                    });
                }
            }
        }
    }
}
impl Drop for Board {
    fn drop(&mut self) {
        restore_all(&self.groups);
        self.control.tiles.lock().unwrap().clear();
    }
}

pub fn restore_all(g: &Groups) {
    let Ok(entries) = g.groups() else { return };
    let mut positions = vec![];
    for e in entries {
        let Some(s) = g.group(&e.path) else { continue };
        if let Some(p) = load(g, &s).filter(|p| p.hidden) {
            if restore(g, &s).is_ok() {
                positions.push((s, p.center));
            }
        }
    }
    for delay in [40, 100, 180] {
        if positions.is_empty() {
            break;
        }
        thread::sleep(Duration::from_millis(delay));
        positions.retain(|(s, (x, y))| {
            s.verify().is_ok() && desktop::position(&s.path, *x, *y).is_err()
        });
    }
}

pub fn start(
    groups: Groups,
    control: Arc<Control>,
    sink: mpsc::Sender<Command>,
) -> Reply<thread::JoinHandle<()>> {
    thread::Builder::new()
        .name("desktop-tiles".into())
        .spawn(move || unsafe {
            if OleInitialize(None).is_err() {
                return;
            }
            let instance = HINSTANCE(GetModuleHandleW(None).unwrap_or_default().0);
            let class = WNDCLASSW {
                hInstance: instance,
                lpszClassName: w!("DeskNest.Tile"),
                lpfnWndProc: Some(procedure),
                hCursor: LoadCursorW(None, IDC_HAND).unwrap_or_default(),
                ..Default::default()
            };
            if RegisterClassW(&class) != 0 {
                let mut board = Board {
                    instance,
                    groups,
                    control,
                    sink,
                    drag: None,
                    tiles: HashMap::new(),
                };
                let mut next = Instant::now();
                let mut paused = false;
                let mut reported = false;
                let mut zoom = None;
                let mut next_zoom = Instant::now();
                let mut fast_until = next_zoom;
                let mut last_metrics = None;
                let mut settle = None;
                let mut pending: Option<mpsc::Receiver<desktop::SnapGrid>> = None;
                let mut occupied = Vec::new();
                while !board.control.stop.load(Relaxed) {
                    let mut msg = MSG::default();
                    for _ in 0..64 {
                        if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                            break;
                        }
                        if matches!(
                            msg.message,
                            WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP | WM_RBUTTONUP
                        ) {
                            board.input(&msg);
                        }
                        // A layered tile can receive the wheel instead of Explorer.
                        // Forward the original delta so Windows still owns the zoom steps.
                        if msg.message == WM_MOUSEWHEEL
                            && msg.wParam.0 & MK_CONTROL.0 as usize != 0
                            && board.tiles.values().any(|t| t.hwnd == msg.hwnd)
                        {
                            if zoom.is_none() {
                                zoom = desktop::ZoomView::connect().ok();
                            }
                            if let Some(view) = &zoom {
                                view.forward_wheel(&msg);
                            }
                            fast_until = Instant::now() + Duration::from_millis(250);
                            continue;
                        }
                        DispatchMessageW(&msg);
                    }
                    board.tick();
                    let now = Instant::now();
                    let ready = board.drag.is_none()
                        && !board.tiles.is_empty()
                        && !board.control.paused.load(Relaxed);
                    if ready && crate::watch::zoom_held() {
                        fast_until = now + Duration::from_millis(250);
                    }
                    let fast = ready && now < fast_until;
                    if ready && (fast || now >= next_zoom || settle.is_some_and(|d| now >= d)) {
                        if zoom.is_none() {
                            zoom = desktop::ZoomView::connect().ok();
                        }
                        if let Some(view) = &zoom {
                            match view.dimensions() {
                                Ok(metrics) => {
                                    // Keep rendering at wheel speed. Query Shell positions off-thread,
                                    // then repeat after Explorer has finished arranging the icons.
                                    let changed = last_metrics != Some(metrics);
                                    let due = settle.is_some_and(|deadline| now >= deadline);
                                    if changed || due {
                                        board.control.refresh.store(true, Relaxed);
                                        let (tx, rx) = mpsc::channel();
                                        board.control.snap_request.lock().unwrap().replace(tx);
                                        pending = Some(rx);
                                        settle = changed.then(|| now + Duration::from_millis(180));
                                        last_metrics = Some(metrics);
                                    }
                                    if changed {
                                        let grid = desktop::SnapGrid {
                                            icon_size: metrics.0,
                                            spacing: (metrics.1, metrics.2),
                                            occupied: occupied.clone(),
                                        };
                                        if let Err(e) = board.reflow(grid) {
                                            board.emit(Gesture::Error(e));
                                        }
                                    }
                                }
                                Err(_) => zoom = None,
                            }
                        }
                        next_zoom = now + Duration::from_millis(500);
                    }
                    if ready {
                        if let Some(rx) = pending.take() {
                            match rx.try_recv() {
                                Ok(grid)
                                    if Some((grid.icon_size, grid.spacing.0, grid.spacing.1))
                                        == last_metrics =>
                                {
                                    occupied.clone_from(&grid.occupied);
                                    if let Err(e) = board.reflow(grid) {
                                        if !reported {
                                            board.emit(Gesture::Error(e));
                                            reported = true;
                                        }
                                    }
                                }
                                Err(mpsc::TryRecvError::Empty) => pending = Some(rx),
                                _ => settle = Some(now + Duration::from_millis(500)),
                            }
                        }
                    }
                    if board.drag.is_none()
                        && (board
                            .groups
                            .tile_dirty
                            .swap(false, std::sync::atomic::Ordering::Acquire)
                            || Instant::now() >= next
                            || paused != board.control.paused.load(Relaxed))
                    {
                        paused = board.control.paused.load(Relaxed);
                        let old_count = board.tiles.len();
                        if let Err(e) = board.sync() {
                            if !reported {
                                board.emit(Gesture::Error(e));
                                reported = true
                            }
                        }
                        if old_count != board.tiles.len() {
                            last_metrics = None;
                            next_zoom = now;
                        }
                        next = Instant::now() + Duration::from_millis(1800);
                    }
                    MsgWaitForMultipleObjectsEx(
                        None,
                        if board.drag.is_some() {
                            7
                        } else if fast {
                            12
                        } else {
                            35
                        },
                        QS_ALLINPUT,
                        MWMO_INPUTAVAILABLE,
                    );
                }
                drop(board);
                let _ = UnregisterClassW(class.lpszClassName, Some(instance));
            }
            OleUninitialize();
        })
        .map_err(err)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snap_uses_windows_spacing_and_avoids_busy_cells() {
        let work = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1040,
        };
        let mut grid = desktop::SnapGrid {
            icon_size: 48,
            spacing: (76, 98),
            occupied: vec![],
        };
        assert_eq!(
            nearest_slot((492, 446), work, 76, 48, &grid),
            Some((494, 441))
        );
        grid.occupied.push((494, 441));
        assert_eq!(
            nearest_slot((492, 446), work, 76, 48, &grid),
            Some((418, 441))
        );
        grid.occupied.push((418, 441));
        assert_eq!(
            nearest_slot((492, 446), work, 76, 48, &grid),
            Some((570, 441))
        );
        assert_eq!(
            nearest_slot((1919, 1039), work, 76, 48, &grid),
            Some((1862, 931))
        );
    }
    #[test]
    fn snap_supports_negative_monitors_custom_spacing_and_full_grid() {
        let work = RECT {
            left: -1600,
            top: 48,
            right: -1360,
            bottom: 198,
        };
        let mut grid = desktop::SnapGrid {
            icon_size: 48,
            spacing: (120, 150),
            occupied: vec![],
        };
        assert_eq!(
            nearest_slot((-1430, 142), work, 120, 72, &grid),
            Some((-1420, 123))
        );
        grid.occupied.extend([(-1540, 123), (-1420, 123)]);
        assert_eq!(nearest_slot((-1430, 142), work, 120, 72, &grid), None);
        grid.spacing = (0, 0);
        assert_eq!(nearest_slot((-1430, 142), work, 120, 72, &grid), None);
    }
    #[test]
    fn hidden_group_accepts_drop_and_keeps_identity_and_position_on_rename() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Desktop");
        fs::create_dir(&root).unwrap();
        let g = Groups::new(root.clone(), tmp.path().join("cache")).unwrap();
        let s = g.create_empty("กลุ่ม").unwrap();
        let initial = attributes(&s).unwrap();
        hide(&g, &s, (180, 210)).unwrap();
        assert!(crate::files::list(&root).unwrap().is_empty());
        assert_eq!(g.groups().unwrap().len(), 1);
        let file = root.join("a.txt");
        fs::write(&file, "content").unwrap();
        let mut session = crate::session::Session::default();
        let event = Gesture::Drop {
            paths: vec![file.clone()],
            targets: vec![s.path.clone()],
            anchor: (180, 210),
            release: (180, 210),
        };
        let page = session.desktop_event(&g, event, true).unwrap().unwrap();
        assert_eq!(page.added, 1);
        assert_eq!(attributes(&s).unwrap() & MASK, MASK);
        let renamed = g.rename(&s, "งาน").unwrap();
        assert_eq!(load(&g, &renamed).unwrap().center, (180, 210));
        assert_eq!(
            fs::read_to_string(renamed.path.join("a.txt")).unwrap(),
            "content"
        );
        restore(&g, &renamed).unwrap();
        assert_eq!(attributes(&renamed).unwrap() & MASK, initial & MASK);
        assert_eq!(crate::files::list(&root).unwrap().len(), 1);
        hide(&g, &renamed, (310, 255)).unwrap();
        g.ungroup(&renamed).unwrap();
        assert!(!record(&g, &renamed).exists());
        assert_eq!(fs::read_to_string(file).unwrap(), "content");
    }

    #[test]
    #[ignore = "registers a temporary desktop widget on the interactive desktop"]
    fn native_tile_lifecycle() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Desktop");
        fs::create_dir(&root).unwrap();
        let groups = Groups::new(root, tmp.path().join("cache")).unwrap();
        let s = groups.create_empty("DeskNest sample").unwrap();
        let icon = groups.bound_icon(&s).unwrap();
        unsafe {
            OleInitialize(None).unwrap();
            let instance = HINSTANCE(GetModuleHandleW(None).unwrap().0);
            let class = WNDCLASSW {
                hInstance: instance,
                lpszClassName: w!("DeskNest.Tile"),
                lpfnWndProc: Some(procedure),
                ..Default::default()
            };
            assert_ne!(RegisterClassW(&class), 0);
            let tile = Tile::new(s.clone(), icon, (160, 240), 48, 76, instance).unwrap();
            let hwnd = tile.hwnd;
            assert!(IsWindowVisible(hwnd).as_bool());
            let (sink, rx) = mpsc::channel();
            let mut board = Board {
                instance,
                groups,
                control: Arc::default(),
                tiles: HashMap::from([(s.id.clone(), tile)]),
                sink,
                drag: None,
            };
            hide(&board.groups, &s, (160, 240)).unwrap();
            // Exercise the live Explorer query and replay wheel steps on the
            // sample HWND without changing the user's Desktop settings.
            let live = desktop::ZoomView::connect().unwrap().dimensions().unwrap();
            for metrics in [
                live,
                (16, 76, 75),
                (32, 76, 86),
                (49, 76, 103),
                (96, 124, 150),
                (256, 284, 310),
                (48, 76, 98),
            ] {
                let start = Instant::now();
                let mut grid = desktop::SnapGrid {
                    icon_size: metrics.0,
                    spacing: (metrics.1, metrics.2),
                    occupied: vec![],
                };
                let (side, width) = dimensions(metrics.0, metrics.1);
                let area = work_area((160, 240)).unwrap();
                let busy = nearest_slot((160, 240), area, width, side, &grid).unwrap();
                grid.occupied.push(busy);
                let expected = nearest_slot((160, 240), area, width, side, &grid).unwrap();
                board.reflow(grid).unwrap();
                assert_eq!(board.tiles[&s.id].at, expected);
                assert_ne!(expected, busy);
                let (n, w) = dimensions(metrics.0, metrics.1);
                let t = &board.tiles[&s.id];
                let mut rect = RECT::default();
                GetWindowRect(hwnd, &mut rect).unwrap();
                assert_eq!(t.hwnd, hwnd);
                assert_eq!(
                    (rect.right - rect.left, rect.bottom - rect.top),
                    (w, n + caption_height(n))
                );
                assert_eq!((rect.left + w / 2, rect.top + n / 2), t.at);
                assert_eq!(load(&board.groups, &s).unwrap().center, (160, 240));
                assert_eq!(board.control.tiles.lock().unwrap()[&s.path].side, n);
                eprintln!("tile zoom {n}px {:?}", start.elapsed());
            }
            board
                .tiles
                .get_mut(&s.id)
                .unwrap()
                .resize(48, 76, (160, 240))
                .unwrap();
            board.publish();
            let event = |message, x, y| MSG {
                hwnd,
                message,
                pt: POINT { x, y },
                ..Default::default()
            };
            board.input(&event(WM_LBUTTONDOWN, 160, 240));
            board.input(&event(WM_LBUTTONUP, 160, 240));
            assert!(matches!(
                rx.try_recv(),
                Ok(Command::Show(Show::Tile(Gesture::Selected(_, 160, 240))))
            ));
            board.input(&event(WM_LBUTTONDOWN, 160, 240));
            let (tx, rx_grid) = mpsc::channel();
            tx.send(desktop::SnapGrid {
                icon_size: 48,
                spacing: (76, 98),
                occupied: vec![],
            })
            .unwrap();
            board.drag.as_mut().unwrap().grid = Some(rx_grid);
            board.input(&event(WM_MOUSEMOVE, 252, 342));
            assert_eq!(board.tiles[&s.id].at, (252, 342));
            board.input(&event(WM_LBUTTONUP, 256, 348));
            assert!(rx.try_recv().is_err());
            let work = work_area((256, 348)).unwrap();
            let snapped = (
                work.left + 38 + ((256 - work.left) / 76) * 76,
                work.top + 49 + ((348 - work.top) / 98) * 98,
            );
            assert_eq!(load(&board.groups, &s).unwrap().center, snapped);
            assert_eq!(board.control.anchor(&s.path), Some(snapped));
            let renamed = board.groups.rename(&s, "DeskNest renamed sample").unwrap();
            board.sync().unwrap();
            let mut title = [0u16; 64];
            let length = GetWindowTextW(hwnd, &mut title);
            assert_eq!(
                String::from_utf16_lossy(&title[..length as usize]),
                label(&renamed.path)
            );
            assert_eq!(board.control.anchor(&renamed.path), Some(snapped));
            restore(&board.groups, &renamed).unwrap();
            drop(board);
            assert!(!IsWindow(Some(hwnd)).as_bool());
            UnregisterClassW(class.lpszClassName, Some(instance)).unwrap();
            OleUninitialize();
        }
    }

    #[test]
    #[ignore = "read only, checks the running Desktop widgets"]
    fn inspect_tiles() {
        let mut grid = desktop::snap_layout().unwrap();
        let g = crate::engine::Engine::desktop_groups().unwrap();
        let (icons, metrics) = desktop::items_with_metrics().unwrap();
        for e in g.groups().unwrap() {
            let s = g.group(&e.path).unwrap();
            if !managed(&g, &s) {
                continue;
            }
            let p = load(&g, &s).unwrap();
            let present = icons.iter().any(|i| i.path == e.path);
            eprintln!(
                "tile {:?}, hidden bits {}, shell visible {}",
                p.center,
                attributes(&s).unwrap() & MASK,
                present
            );
            assert!(!present);
            assert_eq!(attributes(&s).unwrap() & MASK, MASK);
            unsafe {
                let hwnd =
                    FindWindowW(w!("DeskNest.Tile"), &HSTRING::from(label(&s.path))).unwrap();
                let mut bounds = RECT::default();
                GetWindowRect(hwnd, &mut bounds).unwrap();
                let (side, width) = dimensions(metrics.icon_size, metrics.spacing_x);
                assert_eq!(
                    (bounds.right - bounds.left, bounds.bottom - bounds.top),
                    (width, side + caption_height(side))
                );
                assert!(IsWindowVisible(hwnd).as_bool());
                let center = (bounds.left + width / 2, bounds.top + side / 2);
                assert_eq!(
                    nearest_slot(center, work_area(center).unwrap(), width, side, &grid),
                    Some(center)
                );
                grid.occupied.push(center);
                let hit = WindowFromPoint(POINT {
                    x: center.0,
                    y: center.1,
                });
                let mut buf = [0u16; 96];
                let n = GetClassNameW(hit, &mut buf);
                eprintln!(
                    "tile bounds {bounds:?}, front class {}",
                    String::from_utf16_lossy(&buf[..n as usize])
                );
            }
        }
    }
}
