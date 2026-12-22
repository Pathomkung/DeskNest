//! Non-modal updater drawn with the same Direct2D resources as Settings.
use super::*;
use crate::update::{self, Stage, Status};
use std::{cell::RefCell, mem::size_of, time::Instant};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{HINSTANCE, LPARAM, LRESULT, POINT, WPARAM},
        Graphics::{
            Dwm::{
                DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE,
                DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND,
            },
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            WindowsAndMessaging::*,
        },
    },
};
#[path = "confirm.rs"]
pub(crate) mod confirm;
const CLASS: PCWSTR = w!("DeskNest.Update");
const W: f32 = 414.;
const H: f32 = 266.;
const CLOSE: Area = Area(W - 43., 9., 32., 32.);
const ACTION: Area = Area(30., 199., W - 60., 42.);
struct Dialog {
    ui: Ui,
    parent: HWND,
    status: Status,
    hover: Option<bool>,
    pressed: Option<bool>,
    start: Instant,
}
thread_local! {static PANEL:RefCell<Option<Dialog>>=const{RefCell::new(None)};}
fn with<T>(f: impl FnOnce(&mut Dialog) -> T) -> Option<T> {
    PANEL.with(|c| c.try_borrow_mut().ok()?.as_mut().map(f))
}
fn button(stage: &Stage) -> Option<&'static str> {
    match stage {
        Stage::Current | Stage::Busy => Some("ปิดหน้าต่าง"),
        Stage::Failed => Some("ลองอีกครั้ง"),
        _ => None,
    }
}
impl Dialog {
    fn hit(&self, x: i32, y: i32) -> Option<bool> {
        let (x, y) = (x as f32 / self.ui.scale, y as f32 / self.ui.scale);
        if CLOSE.contains(x, y) {
            Some(false)
        } else if button(&self.status.stage).is_some() && ACTION.contains(x, y) {
            Some(true)
        } else {
            None
        }
    }
    fn paint(&mut self) -> Result<()> {
        paint_panel(&mut self.ui, |frame| {
            frame.update_card(&self.status, self.hover, self.start.elapsed().as_secs_f32())
        })
    }
}
fn paint_panel(ui: &mut Ui, draw: impl Fn(&Frame<'_>)) -> Result<()> {
    let mut rect = RECT::default();
    unsafe {
        GetClientRect(ui.hwnd, &mut rect)?;
    }
    if rect.right <= 0 || rect.bottom <= 0 {
        return Ok(());
    }
    let size = D2D_SIZE_U {
        width: rect.right as _,
        height: rect.bottom as _,
    };
    ui.scale = (rect.right as f32 / W).min(rect.bottom as f32 / H);
    for _ in 0..2 {
        if ui.surface.is_none() {
            ui.surface = Some(Surface::new(&ui.factory, ui.hwnd, size)?);
        }
        let surface = ui.surface.as_ref().unwrap();
        unsafe {
            let t = &surface.target;
            if t.GetPixelSize() != size {
                t.Resize(&size)?;
            }
            t.SetDpi(ui.scale * 96., ui.scale * 96.);
            t.BeginDraw();
            t.Clear(Some(&rgb(0x202124, 1.)));
            let frame = Frame {
                surface,
                fonts: &ui.fonts,
                targets: &mut ui.targets,
                playing: false,
                preview_hover: false,
                hover: None,
                focus: None,
                x: 0.,
                width: W,
            };
            draw(&frame);
            match t.EndDraw(None, None) {
                Err(e) if e.code() == D2DERR_RECREATE_TARGET => ui.surface = None,
                result => return result,
            }
        }
    }
    Err(D2DERR_RECREATE_TARGET.into())
}
impl Frame<'_> {
    fn update_card(&self, status: &Status, hover: Option<bool>, time: f32) {
        let stage = &status.stage;
        let (title, accent) = match stage {
            Stage::Check | Stage::Busy => ("กำลังตรวจอัปเดต", CYAN),
            Stage::Download(..) => ("กำลังดาวน์โหลด", CYAN),
            Stage::Verify => ("กำลังตรวจสอบลายเซ็น", CYAN),
            Stage::Install => ("กำลังติดตั้ง", CYAN),
            Stage::Restart => ("อัปเดตสำเร็จ", 0x66e5be),
            Stage::Current => ("เป็นเวอร์ชันล่าสุดแล้ว", 0x66e5be),
            Stage::Failed => ("อัปเดตไม่สำเร็จ", 0xff987f),
        };
        let cx = W / 2.;
        let cy = 82.;
        self.shade(Area(0., 0., W, H), 0., 0x292b30, 0x1e1f22);
        self.logo(18., 16., 21.);
        self.text("DeskNest", Font::Tile, Area(46., 12., 88., 28.), WHITE);
        if hover == Some(false) {
            self.fill(CLOSE, 8., 0x44454a);
        }
        self.center("\u{e8bb}", Font::Mark, CLOSE, MUTED);
        for (r, a) in [(50., 0.035), (39., 0.065), (30., 0.12)] {
            self.tint(Area(cx - r, cy - r, r * 2., r * 2.), r, accent, accent, a);
        }
        self.stroke(Area(cx - 30., cy - 30., 60., 60.), 30., accent, 0.45, 1.);
        let segment = |a: f32, b: f32, x: f32, y: f32| {
            unsafe {
                self.surface.target.DrawLine(
                    p(cx + a, cy + b),
                    p(cx + x, cy + y),
                    self.surface.brush(accent, 1.),
                    3.,
                    None,
                );
            }
            self.dot(cx + a, cy + b, 1.5, accent);
            self.dot(cx + x, cy + y, 1.5, accent);
        };
        match stage {
            Stage::Restart | Stage::Current => {
                segment(-12., 0., -4., 8.);
                segment(-4., 8., 13., -9.);
            }
            Stage::Failed => {
                segment(0., -11., 0., 3.);
                self.dot(cx, cy + 10., 2., accent);
            }
            Stage::Download(..) => {
                segment(0., -13., 0., 5.);
                segment(-8., -3., 0., 5.);
                segment(8., -3., 0., 5.);
                segment(-11., 12., 11., 12.);
            }
            Stage::Install | Stage::Verify => {
                segment(-11., -9., 0., -13.);
                segment(0., -13., 11., -9.);
                segment(11., -9., 10., 4.);
                segment(10., 4., 0., 13.);
                segment(0., 13., -10., 4.);
                segment(-10., 4., -11., -9.);
                segment(-5., -1., -1., 3.);
                segment(-1., 3., 5., -4.);
            }
            _ => {
                self.stroke(Area(cx - 11., cy - 11., 19., 19.), 9.5, accent, 1., 2.8);
                segment(5., 5., 13., 13.);
            }
        }
        self.center(title, Font::Status, Area(10., 120., W - 20., 38.), WHITE);
        let version = format!("DeskNest  {}", status.version);
        let subtitle = match stage {
            Stage::Restart => "กำลังเปิด DeskNest ใหม่",
            Stage::Failed => "ตรวจสอบการเชื่อมต่อแล้วลองใหม่",
            _ => &version,
        };
        self.center(subtitle, Font::Hint, Area(12., 155., W - 24., 26.), MUTED);
        if let Some(label) = button(stage) {
            self.fill(
                ACTION,
                9.,
                if hover == Some(true) { 0x8feff0 } else { CYAN },
            );
            self.center(label, Font::Body, ACTION, BLACK);
        } else {
            let bar = Area(30., 208., W - 60., 7.);
            self.fill(bar, 3.5, 0x404249);
            let pct = match stage {
                Stage::Download(_, v) => *v,
                Stage::Check => None,
                _ => Some(100),
            };
            if let Some(v) = pct {
                let w = bar.2 * v as f32 / 100.;
                if w > 0. {
                    self.shade(Area(bar.0, bar.1, w, bar.3), 3.5, 0x77ede9, accent);
                }
                let text = format!("{v}%");
                self.center(&text, Font::Tile, Area(W - 76., 220., 54., 26.), accent);
            } else {
                let offset = (1. - (time * 3.5).cos()) * 0.5 * (bar.2 - 85.);
                self.fill(Area(bar.0 + offset, bar.1, 85., bar.3), 3.5, accent);
            }
            if let Stage::Download(bytes, _) = stage {
                self.text(bytes, Font::Hint, Area(30., 220., 250., 26.), MUTED);
            }
        }
    }
}

unsafe fn create(parent: HWND, status: Status) -> Result<Dialog> {
    let owner = status
        .manual
        .then(crate::preferences::visible_window)
        .flatten();
    let ui = create_panel(CLASS, w!("DeskNest Update"), owner, Some(procedure))?;
    Ok(Dialog {
        ui,
        status,
        parent,
        hover: None,
        pressed: None,
        start: Instant::now(),
    })
}
unsafe fn create_panel(
    class_name: PCWSTR,
    title: PCWSTR,
    owner: Option<HWND>,
    proc: WNDPROC,
) -> Result<Ui> {
    let instance = HINSTANCE(GetModuleHandleW(None)?.0);
    if GetClassInfoW(Some(instance), class_name, &mut WNDCLASSW::default()).is_err() {
        let class = WNDCLASSW {
            hInstance: instance,
            lpszClassName: class_name,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpfnWndProc: proc,
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
    }
    let mut anchor = RECT::default();
    if let Some(window) = owner {
        GetWindowRect(window, &mut anchor)?;
    } else {
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        anchor.left = pt.x;
        anchor.right = pt.x + 1;
        anchor.top = pt.y;
        anchor.bottom = pt.y + 1;
    }
    let monitor = MonitorFromRect(&anchor, MONITOR_DEFAULTTONEAREST);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as _,
        ..Default::default()
    };
    GetMonitorInfoW(monitor, &mut info).ok()?;
    let work = info.rcWork;
    if owner.is_none() {
        anchor = work;
    }
    let (mut dpi, mut dy) = (96, 96);
    let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dy);
    let scale = (dpi as f32 / 96.)
        .min((work.right - work.left) as f32 / W)
        .min((work.bottom - work.top) as f32 / H);
    let (width, height) = ((W * scale).round() as i32, (H * scale).round() as i32);
    let x = ((anchor.left + anchor.right - width) / 2).clamp(work.left, work.right - width);
    let y = ((anchor.top + anchor.bottom - height) / 2).clamp(work.top, work.bottom - height);
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        class_name,
        title,
        WS_POPUP | WS_THICKFRAME,
        x,
        y,
        width,
        height,
        owner,
        None,
        Some(instance),
        None,
    )?;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        std::ptr::from_ref(&TRUE_DARK).cast(),
        4,
    );
    let corner = DWMWCP_ROUND;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE,
        (&raw const corner).cast(),
        4,
    );
    let ui = Ui::new(hwnd, false).inspect_err(|_| {
        let _ = DestroyWindow(hwnd);
    })?;
    Ok(ui)
}
const TRUE_DARK: i32 = 1;
pub(crate) fn shutdown() {
    if let Some(d) = PANEL.with(|p| p.take()) {
        unsafe {
            let _ = DestroyWindow(d.ui.hwnd);
        }
    }
}
pub(crate) fn sync(parent: HWND) {
    let Some(status) = update::snapshot().filter(|s| s.visible) else {
        return;
    };
    let manual = status.manual;
    let animate =
        matches!(status.stage, Stage::Check | Stage::Download(_, None)) && guide::motion_enabled();
    unsafe {
        let hwnd = if let Some(hwnd) = with(|d| {
            d.status = status.clone();
            d.ui.hwnd
        }) {
            hwnd
        } else {
            let Ok(dialog) = create(parent, status) else {
                return;
            };
            let hwnd = dialog.ui.hwnd;
            PANEL.with(|p| p.replace(Some(dialog)));
            let _ = ShowWindow(hwnd, if manual { SW_SHOW } else { SW_SHOWNOACTIVATE });
            if manual {
                let _ = SetForegroundWindow(hwnd);
            }
            hwnd
        };
        if animate {
            SetTimer(Some(hwnd), 1, 25, None);
        } else {
            let _ = KillTimer(Some(hwnd), 1);
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}
fn close() {
    update::hide();
    shutdown();
}
fn activate(primary: bool) {
    if let Some(parent) =
        with(|d| (primary && matches!(d.status.stage, Stage::Failed)).then_some(d.parent)).flatten()
    {
        update::check(parent, true);
    } else {
        close();
    }
}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let x = lp.0 as i16 as i32;
    let y = (lp.0 >> 16) as i16 as i32;
    match msg {
        WM_NCCALCSIZE => return LRESULT(0),
        WM_NCHITTEST => {
            let mut r = RECT::default();
            let _ = GetWindowRect(hwnd, &mut r);
            if with(|d| {
                y - r.top < (46. * d.ui.scale) as i32 && d.hit(x - r.left, y - r.top).is_none()
            }) == Some(true)
            {
                return LRESULT(HTCAPTION as _);
            }
            return LRESULT(HTCLIENT as _);
        }
        WM_ERASEBKGND => return LRESULT(1),
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            with(|d| {
                let _ = d.paint();
            });
            let _ = EndPaint(hwnd, &ps);
        }
        WM_TIMER => {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        WM_DPICHANGED if lp.0 != 0 => {
            let r = *(lp.0 as *const RECT);
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        WM_MOUSEMOVE => {
            let mut t = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as _,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                ..Default::default()
            };
            let _ = TrackMouseEvent(&mut t);
            if with(|d| {
                let old = d.hover;
                d.hover = d.hit(x, y);
                d.hover != old
            }) == Some(true)
            {
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
        0x02a3 => {
            with(|d| d.hover = None);
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
        WM_LBUTTONDOWN => {
            with(|d| d.pressed = d.hit(x, y));
            SetCapture(hwnd);
        }
        WM_CAPTURECHANGED => {
            with(|d| d.pressed = None);
        }
        WM_LBUTTONUP => {
            let action = with(|d| d.pressed.take().filter(|v| d.hit(x, y) == Some(*v))).flatten();
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            if let Some(primary) = action {
                activate(primary);
            }
        }
        WM_KEYDOWN if wp.0 == VK_ESCAPE.0 as usize => close(),
        WM_KEYDOWN if wp.0 == VK_RETURN.0 as usize || wp.0 == VK_SPACE.0 as usize => {
            if with(|d| button(&d.status.stage).is_some()) == Some(true) {
                activate(true);
            }
        }
        WM_CLOSE => close(),
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}

#[test]
#[ignore = "Draws the native updater dialog on Windows"]
fn native_update_stages() {
    unsafe {
        let status = Status {
            stage: Stage::Check,
            version: "v0.9.9".into(),
            manual: true,
            visible: true,
        };
        let mut d = create(HWND::default(), status).unwrap();
        let hwnd = d.ui.hwnd;
        for stage in [
            Stage::Check,
            Stage::Download("1.42 / 2.22 MiB".into(), Some(64)),
            Stage::Current,
            Stage::Failed,
            Stage::Verify,
            Stage::Install,
            Stage::Restart,
            Stage::Busy,
        ] {
            d.status.stage = stage;
            d.paint().unwrap();
            let scale = d.ui.scale;
            assert_eq!(
                d.hit((387. * scale) as i32, (23. * scale) as i32),
                Some(false)
            );
            assert_eq!(
                d.hit((200. * scale) as i32, (223. * scale) as i32),
                button(&d.status.stage).map(|_| true)
            );
        }
        DestroyWindow(hwnd).unwrap();
    }
}
