//! Transient OLE drop target for desktop icons. All operations, including
//! message dispatch and destruction, run on the owning STA thread.

use std::{
    cell::{Cell, RefCell},
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::PathBuf,
    sync::mpsc::Sender,
};
use windows::{
    core::{implement, w, Error, Owned, Ref, Result as WinResult, PCWSTR},
    Win32::{
        Foundation::{
            COLORREF, E_FAIL, E_POINTER, HINSTANCE, HWND, LPARAM, LRESULT, POINT, POINTL, SIZE,
            WPARAM,
        },
        Graphics::Gdi::{
            CombineRgn, CreateCompatibleDC, CreateDIBSection, CreateRectRgn, CreateRoundRectRgn,
            DeleteDC, GetStockObject, PtInRegion, SelectObject, SetWindowRgn, AC_SRC_ALPHA,
            AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLACK_BRUSH, BLENDFUNCTION,
            DIB_RGB_COLORS, HBRUSH, HRGN, RGN_ERROR, RGN_OR,
        },
        System::{
            Com::{
                CoCreateInstance, IDataObject, CLSCTX_INPROC_SERVER, DVASPECT_CONTENT, FORMATETC,
                STGMEDIUM, TYMED_HGLOBAL,
            },
            LibraryLoader::GetModuleHandleW,
            Ole::{
                IDropTarget, IDropTarget_Impl, OleInitialize, OleUninitialize, RegisterDragDrop,
                ReleaseStgMedium, RevokeDragDrop, CF_HDROP, DROPEFFECT, DROPEFFECT_COPY,
                DROPEFFECT_LINK, DROPEFFECT_NONE,
            },
            SystemServices::MODIFIERKEYS_FLAGS,
        },
        UI::{
            HiDpi::{
                SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            },
            Shell::{CLSID_DragDropHelper, DragQueryFileW, IDropTargetHelper, HDROP},
            WindowsAndMessaging::*,
        },
    },
};

pub(crate) type DropMessage = (Vec<PathBuf>, i32, i32);
type ScreenRect = (i32, i32, i32, i32);
const CLASS: PCWSTR = w!("DeskNest.DesktopDropzone");

fn file_format() -> FORMATETC {
    FORMATETC {
        cfFormat: CF_HDROP.0,
        dwAspect: DVASPECT_CONTENT.0,
        tymed: TYMED_HGLOBAL.0 as u32,
        lindex: -1,
        ..Default::default()
    }
}

struct Medium(STGMEDIUM);
impl Drop for Medium {
    fn drop(&mut self) {
        // GetData can supply its own release interface, so never call DragFinish here.
        unsafe { ReleaseStgMedium(&mut self.0) }
    }
}

fn files(data: &IDataObject) -> Option<Vec<PathBuf>> {
    unsafe {
        let medium = Medium(data.GetData(&file_format()).ok()?);
        if medium.0.tymed != TYMED_HGLOBAL.0 as u32 {
            return None;
        }
        let drop = HDROP(medium.0.u.hGlobal.0);
        if drop.is_invalid() {
            return None;
        }
        let count = DragQueryFileW(drop, u32::MAX, None);
        let mut paths = Vec::new();
        for index in 0..count {
            let len = DragQueryFileW(drop, index, None) as usize;
            if len == 0 || len > 32_767 {
                return None;
            }
            let mut buffer = vec![0; len + 1];
            if DragQueryFileW(drop, index, Some(&mut buffer)) as usize != len {
                return None;
            }
            paths.push(PathBuf::from(OsString::from_wide(&buffer[..len])));
        }
        (!paths.is_empty()).then_some(paths)
    }
}

fn preferred(allowed: DROPEFFECT) -> DROPEFFECT {
    if allowed.contains(DROPEFFECT_LINK) {
        DROPEFFECT_LINK
    } else {
        allowed & DROPEFFECT_COPY
    }
}

// The Shell may not provide drag images. Keep their lifecycle independent of
// accepting a file, so helper failures can never change the negotiated effect.
struct DragImage {
    helper: IDropTargetHelper,
    hwnd: HWND,
    entered: Cell<bool>,
}

impl DragImage {
    fn new(hwnd: HWND) -> Option<Self> {
        let helper =
            unsafe { CoCreateInstance(&CLSID_DragDropHelper, None, CLSCTX_INPROC_SERVER).ok()? };
        Some(Self {
            helper,
            hwnd,
            entered: Cell::new(false),
        })
    }

    fn leave(&self) {
        if self.entered.replace(false) {
            unsafe {
                let _ = self.helper.DragLeave();
            }
        }
    }
}

impl Drop for DragImage {
    fn drop(&mut self) {
        self.leave();
    }
}

fn screen_point(point: &POINTL) -> POINT {
    POINT {
        x: point.x,
        y: point.y,
    }
}

#[implement(IDropTarget)]
struct Target {
    tx: Sender<DropMessage>,
    effect: Cell<DROPEFFECT>,
    image: Option<DragImage>,
}

impl IDropTarget_Impl for Target_Impl {
    fn DragEnter(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        let out = unsafe { effect.as_mut() }.ok_or(E_POINTER)?;
        *out = match data.as_ref() {
            Some(obj) if unsafe { obj.QueryGetData(&file_format()) }.is_ok() => preferred(*out),
            _ => DROPEFFECT_NONE,
        };
        self.effect.set(*out);
        if let Some(image) = &self.image {
            image.leave();
            if let Some(obj) = data.as_ref().filter(|_| *out != DROPEFFECT_NONE) {
                let result = unsafe {
                    image
                        .helper
                        .DragEnter(image.hwnd, obj, &screen_point(point), *out)
                };
                image.entered.set(result.is_ok());
            }
        }
        Ok(())
    }

    fn DragOver(
        &self,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        let out = unsafe { effect.as_mut() }.ok_or(E_POINTER)?;
        *out = self.effect.get();
        if let Some(image) = self.image.as_ref().filter(|i| i.entered.get()) {
            unsafe {
                let _ = image.helper.DragOver(&screen_point(point), *out);
            }
        }
        Ok(())
    }

    fn DragLeave(&self) -> WinResult<()> {
        self.effect.set(DROPEFFECT_NONE);
        if let Some(image) = &self.image {
            image.leave();
        }
        Ok(())
    }

    fn Drop(
        &self,
        data: Ref<'_, IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        point: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> WinResult<()> {
        let out = unsafe { effect.as_mut() }.ok_or(E_POINTER)?;
        let accepted = self.effect.replace(DROPEFFECT_NONE) & *out;
        *out = DROPEFFECT_NONE;
        if accepted != DROPEFFECT_NONE {
            if let Some(paths) = data.as_ref().and_then(files) {
                if self.tx.send((paths, point.x, point.y)).is_ok() {
                    *out = accepted;
                }
            }
        }
        if let Some(image) = self.image.as_ref().filter(|i| i.entered.get()) {
            if let Some(obj) = data.as_ref() {
                image.entered.set(false);
                unsafe {
                    let _ = image.helper.Drop(obj, &screen_point(point), *out);
                }
            } else {
                image.leave();
            }
        }
        Ok(())
    }
}

struct Tile {
    screen: ScreenRect,
    shape: Owned<HRGN>,
}

// Signed distance to a rounded rectangle, sampled at pixel centers. The Shell
// uses premultiplied BGRA for layered windows. Give the icon a light blue wash,
// a cyan rim and a fine white edge without covering the icon itself.
fn highlight_pixel(x: i32, y: i32, w: i32, h: i32) -> u32 {
    let side = w.min(h) as f32;
    let radius = side * 0.25;
    let stroke = (side / 32.0).clamp(2.0, 6.0);
    let dx = radius - (x.min(w - 1 - x) as f32 + 0.5);
    let dy = radius - (y.min(h - 1 - y) as f32 + 0.5);
    let inside = radius - dx.max(dy).min(0.0) - (dx.max(0.0).powi(2) + dy.max(0.0).powi(2)).sqrt();
    let coverage = (inside + 0.5).clamp(0.0, 1.0);
    let rim = (stroke + 0.5 - inside).clamp(0.0, 1.0);
    let white = (1.25 - inside).clamp(0.0, 1.0);
    let a = (coverage * (42.0 + 168.0 * rim)).round() as u32;
    let r = ((32.0 + 36.0 * rim + 174.0 * white) * a as f32 / 255.0).round() as u32;
    let g = ((148.0 + 72.0 * rim + 34.0 * white) * a as f32 / 255.0).round() as u32;
    (a << 24) | (r << 16) | (g << 8) | a
}

// Upload one icon-sized bitmap only when its dimensions change. Windows retains
// it across moves and hides. The OLE target itself never uses per-pixel alpha.
fn upload_highlight(hwnd: HWND, (x, y, right, bottom): ScreenRect) -> WinResult<()> {
    let (w, h) = (right - x, bottom - y);
    upload(hwnd, (x, y, right, bottom), |col, row| {
        highlight_pixel(col, row, w, h)
    })
}

pub(crate) fn register(hwnd: HWND, tx: Sender<DropMessage>) -> WinResult<()> {
    let target: IDropTarget = Target {
        tx,
        effect: Cell::new(DROPEFFECT_NONE),
        image: DragImage::new(hwnd),
    }
    .into();
    unsafe { RegisterDragDrop(hwnd, &target) }
}

pub(crate) fn upload(
    hwnd: HWND,
    (x, y, right, bottom): ScreenRect,
    pixel: impl Fn(i32, i32) -> u32,
) -> WinResult<()> {
    let (w, h) = (right - x, bottom - y);
    let bytes = (w as u32)
        .checked_mul(h as u32)
        .and_then(|n| n.checked_mul(4))
        .ok_or(E_FAIL)?;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            biSizeImage: bytes,
            ..Default::default()
        },
        ..Default::default()
    };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        BlendFlags: 0,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
    };
    unsafe {
        let mut bits = std::ptr::null_mut();
        let bitmap = Owned::new(CreateDIBSection(
            None,
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            None,
            0,
        )?);
        if bits.is_null() {
            return Err(E_FAIL.into());
        }
        // 32-bpp rows are already DWORD aligned and a negative height is top-down.
        for row in 0..h {
            for col in 0..w {
                let i = row as usize * w as usize + col as usize;
                bits.cast::<u32>().add(i).write(pixel(col, row));
            }
        }
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return Err(Error::from_thread());
        }
        let old = SelectObject(dc, (*bitmap).into());
        if old.is_invalid() {
            let _ = DeleteDC(dc);
            return Err(E_FAIL.into());
        }
        let result = UpdateLayeredWindow(
            hwnd,
            None,
            Some(&POINT { x, y }),
            Some(&SIZE { cx: w, cy: h }),
            Some(dc),
            Some(&POINT::default()),
            COLORREF(0),
            Some(&blend),
            ULW_ALPHA,
        );
        let _ = SelectObject(dc, old);
        let _ = DeleteDC(dc);
        result
    }
}

unsafe extern "system" fn window_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
        WM_CLOSE => LRESULT(0), // The owner revokes the COM target before destruction.
        _ => unsafe { DefWindowProcW(hwnd, msg, wp, lp) },
    }
}

pub struct Dropzone {
    hwnd: HWND,
    highlight: HWND,
    highlight_size: Cell<(i32, i32)>,
    instance: HINSTANCE,
    previous_dpi: DPI_AWARENESS_CONTEXT,
    origin: Cell<(i32, i32)>,
    tiles: RefCell<Vec<Tile>>,
    active: Cell<Option<usize>>,
}

impl Dropzone {
    pub fn new(tx: Sender<DropMessage>) -> Result<Self, String> {
        Self::create(tx).map_err(|e| format!("เปิดพื้นที่รับไอคอนบนเดสก์ท็อปไม่ได้ ({e})"))
    }

    fn create(tx: Sender<DropMessage>) -> WinResult<Self> {
        unsafe {
            let instance = HINSTANCE(GetModuleHandleW(None)?.0);
            let class = WNDCLASSW {
                hInstance: instance,
                lpszClassName: CLASS,
                lpfnWndProc: Some(window_proc),
                hbrBackground: HBRUSH(GetStockObject(BLACK_BRUSH).0),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(Error::from_thread());
            }
            if let Err(e) = OleInitialize(None) {
                let _ = UnregisterClassW(CLASS, Some(instance));
                return Err(e);
            }
            let mut zone = Self {
                instance,
                hwnd: HWND::default(),
                highlight: HWND::default(),
                highlight_size: Cell::default(),
                previous_dpi: SetThreadDpiAwarenessContext(
                    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                ),
                origin: Cell::default(),
                tiles: RefCell::default(),
                active: Cell::default(),
            };
            let style = WS_EX_LAYERED | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
            let window = |style| {
                CreateWindowExW(
                    style,
                    CLASS,
                    w!("DeskNest"),
                    WS_POPUP,
                    0,
                    0,
                    1,
                    1,
                    None,
                    None,
                    Some(instance),
                    None,
                )
            };
            // The registered window always has NONZERO alpha throughout its
            // region. Only the decorative window beneath it is click-through.
            zone.hwnd = window(style)?;
            SetLayeredWindowAttributes(zone.hwnd, COLORREF(0), 2, LWA_ALPHA)?;
            zone.highlight = window(style | WS_EX_TRANSPARENT)?;
            register(zone.hwnd, tx)?;
            Ok(zone)
        }
    }

    pub fn show(&self, rects: &[ScreenRect]) {
        if self
            .tiles
            .borrow()
            .iter()
            .map(|t| t.screen)
            .eq(rects.iter().copied())
        {
            return;
        }
        self.hide();
        let Some(&first) = rects.first() else { return };
        let (x, y, right, bottom) = rects.iter().fold(first, |bounds, &(l, t, r, b)| {
            (
                bounds.0.min(l),
                bounds.1.min(t),
                bounds.2.max(r),
                bounds.3.max(b),
            )
        });
        let (Some(w), Some(h)) = (right.checked_sub(x), bottom.checked_sub(y)) else {
            return;
        };
        unsafe {
            let region = Owned::new(CreateRectRgn(0, 0, 0, 0));
            if region.is_invalid() {
                return;
            }
            let mut tiles = Vec::with_capacity(rects.len());
            for &screen in rects {
                let (l, t, r, b) = screen;
                if l >= r || t >= b {
                    return;
                }
                let side = (r - l).min(b - t);
                let diameter = (side / 2).max(1);
                let shape = Owned::new(CreateRoundRectRgn(
                    l - x,
                    t - y,
                    r - x,
                    b - y,
                    diameter,
                    diameter,
                ));
                if shape.is_invalid()
                    || CombineRgn(Some(*region), Some(*region), Some(*shape), RGN_OR) == RGN_ERROR
                {
                    return;
                }
                tiles.push(Tile { screen, shape });
            }
            if SetWindowRgn(self.hwnd, Some(*region), false) == 0 {
                return;
            }
            std::mem::forget(region); // Successful SetWindowRgn transfers ownership to USER32.
            if SetWindowPos(
                self.hwnd,
                Some(HWND_TOPMOST),
                x,
                y,
                w,
                h,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            )
            .is_err()
            {
                return;
            }
            self.origin.set((x, y));
            *self.tiles.borrow_mut() = tiles;
        }
    }

    pub fn hover(&self, x: i32, y: i32) {
        let (ox, oy) = self.origin.get();
        let tiles = self.tiles.borrow();
        let hit = |tile: &Tile| {
            let (l, t, r, b) = tile.screen;
            l <= x
                && x < r
                && t <= y
                && y < b
                && unsafe { PtInRegion(*tile.shape, x - ox, y - oy).as_bool() }
        };
        let old = self.active.get();
        if old.and_then(|i| tiles.get(i)).is_some_and(hit) {
            return;
        }
        let next = tiles.iter().position(hit);
        if old == next {
            return;
        }
        self.active.set(next);
        let Some(index) = next else {
            unsafe {
                let _ = ShowWindow(self.highlight, SW_HIDE);
            }
            return;
        };
        let screen @ (x, y, right, bottom) = tiles[index].screen;
        drop(tiles);
        let size = (right - x, bottom - y);
        if self.highlight_size.get() != size {
            if upload_highlight(self.highlight, screen).is_err() {
                unsafe {
                    let _ = ShowWindow(self.highlight, SW_HIDE);
                }
                return;
            }
            self.highlight_size.set(size);
        }
        unsafe {
            // Keep the receiving window above the decoration, leaving the
            // native Shell drag image and the OLE hit-test path untouched.
            if SetWindowPos(
                self.highlight,
                Some(self.hwnd),
                x,
                y,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOSIZE | SWP_SHOWWINDOW,
            )
            .is_err()
            {
                let _ = ShowWindow(self.highlight, SW_HIDE);
            }
        }
    }

    pub fn hide(&self) {
        if !self.tiles.borrow().is_empty() {
            unsafe {
                let _ = ShowWindow(self.highlight, SW_HIDE);
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            self.active.set(None);
            self.tiles.borrow_mut().clear();
        }
    }

    /// Wake for pending window/OLE messages or when the next button poll is due.
    pub fn wait(&self, ms: u32) {
        unsafe {
            let _ = MsgWaitForMultipleObjectsEx(None, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
        }
    }

    pub fn pump(&self) {
        unsafe {
            // OLE also dispatches through its own hidden windows on this STA.
            let mut msg = MSG::default();
            // Never wait for input or let continuous traffic starve the drag poll.
            for _ in 0..64 {
                if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    break;
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }
}

impl Drop for Dropzone {
    fn drop(&mut self) {
        unsafe {
            if !self.highlight.is_invalid() {
                let _ = DestroyWindow(self.highlight);
            }
            if !self.hwnd.is_invalid() {
                let _ = RevokeDragDrop(self.hwnd);
                let _ = DestroyWindow(self.hwnd);
            }
            let _ = UnregisterClassW(CLASS, Some(self.instance));
            if !self.previous_dpi.0.is_null() {
                SetThreadDpiAwarenessContext(self.previous_dpi);
            }
            OleUninitialize();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::windows::ffi::OsStrExt, sync::mpsc};
    use windows::Win32::{
        System::Ole::DROPEFFECT_MOVE,
        UI::Shell::{BHID_DataObject, IShellItem, SHCreateItemFromParsingName},
    };

    #[test]
    fn registers_for_native_ole_drops_without_activating_a_window() {
        let (tx, _rx) = mpsc::channel();
        let zone = Dropzone::new(tx).unwrap();
        zone.wait(0);
        zone.pump();
        zone.hide();
    }
    #[test]
    fn highlight_has_a_soft_interior_and_premultiplied_rounded_edges() {
        let px = |x, y| highlight_pixel(x, y, 76, 92);
        assert_eq!(px(0, 0), 0);
        assert_eq!(px(0, 46), px(75, 46));
        assert!(px(1, 46) >> 24 > px(38, 46) >> 24);
        for y in 0..92 {
            for x in 0..76 {
                let [b, g, r, a] = px(x, y).to_le_bytes();
                assert!(b <= a && g <= a && r <= a);
            }
        }
    }
    #[test]
    fn never_offers_a_move() {
        assert_eq!(preferred(DROPEFFECT_MOVE), DROPEFFECT_NONE);
        assert_eq!(
            preferred(DROPEFFECT_MOVE | DROPEFFECT_COPY),
            DROPEFFECT_COPY
        );
        assert_eq!(
            preferred(DROPEFFECT_COPY | DROPEFFECT_LINK),
            DROPEFFECT_LINK
        );
    }

    #[test]
    fn shell_folder_drop_sends_original_path_and_screen_position() {
        struct Apartment;
        impl Drop for Apartment {
            fn drop(&mut self) {
                unsafe { OleUninitialize() }
            }
        }
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("ลูกค้า กลุ่มงาน");
        std::fs::create_dir(&path).unwrap();
        let name: Vec<_> = path.as_os_str().encode_wide().chain(Some(0)).collect();
        let (tx, rx) = mpsc::channel();
        let point = POINTL { x: -420, y: 61 };
        let keys = MODIFIERKEYS_FLAGS::default();
        let mut effect = DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK;
        unsafe {
            OleInitialize(None).unwrap();
            let _apartment = Apartment;
            let item: IShellItem =
                SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None).unwrap();
            let data: IDataObject = item.BindToHandler(None, &BHID_DataObject).unwrap();
            let target: IDropTarget = Target {
                tx,
                effect: Cell::new(DROPEFFECT_NONE),
                image: None,
            }
            .into();
            target.DragEnter(&data, keys, point, &mut effect).unwrap();
            assert_eq!(effect, DROPEFFECT_LINK);
            target.DragOver(keys, point, &mut effect).unwrap();
            assert!(rx.try_recv().is_err());
            target.Drop(&data, keys, point, &mut effect).unwrap();
        }
        assert_eq!(effect, DROPEFFECT_LINK);
        assert!(path.is_dir());
        let (paths, x, y) = rx.try_recv().unwrap();
        assert_eq!(paths, vec![path.clone()]);
        assert_eq!((x, y), (point.x, point.y));

        // Pass the actual CF_HDROP payload through the same confirmation and
        // file-moving code as the tray process, on an isolated Desktop tree.
        let metadata = tempfile::tempdir().unwrap();
        let g =
            crate::groups::Groups::new(root.path().to_owned(), metadata.path().to_owned()).unwrap();
        let second = root.path().join("แผนงาน.txt");
        std::fs::write(&second, "ทดสอบ").unwrap();
        let mut session = crate::session::Session::default();
        session.demo = true;
        let drop = crate::watch::Gesture::Drop {
            paths: paths.clone(),
            targets: vec![second.clone()],
            anchor: (x, y),
            release: (x, y),
        };
        assert_eq!(session.gesture(&g, drop).unwrap().unwrap().kind, "create");
        assert!(path.exists() && second.exists());
        assert_eq!(
            session.act(&g, "create", &[], "งาน").unwrap().items.len(),
            2
        );
        assert!(!path.exists() && !second.exists());
        let mut reopened = crate::session::Session::default();
        assert_eq!(reopened.library(&g).unwrap().items.len(), 1);
        assert_eq!(reopened.act(&g, "select", &[0], "").unwrap().title, "งาน");
        reopened.act(&g, "ungroup", &[], "").unwrap();
        assert!(path.is_dir());
        assert_eq!(std::fs::read_to_string(second).unwrap(), "ทดสอบ");

        // A verified Desktop drop into an existing group commits with no second action.
        let existing = g.create_empty("ปลายทาง").unwrap();
        let drop = crate::watch::Gesture::Drop {
            paths,
            targets: vec![existing.path.clone()],
            anchor: (x, y),
            release: (x, y),
        };
        let control = crate::watch::Control::default();
        let page = reopened
            .desktop_event(&g, drop, control.immediate_drops())
            .unwrap()
            .unwrap();
        assert_eq!(page.kind, "group");
        assert_eq!(page.added, 1);
        assert!(!path.exists());
        assert!(existing.path.join("ลูกค้า กลุ่มงาน").is_dir());
        reopened.act(&g, "undo_add", &[], "").unwrap();
        assert!(path.is_dir());
    }
}
