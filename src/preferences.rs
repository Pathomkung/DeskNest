//! Lazy, modeless preferences window on the existing DeskNest UI thread.
use crate::{
    prefs_ui::{Action, Ui},
    settings::{self, Settings},
};
use std::{cell::RefCell, mem::size_of};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DwmSetWindowAttribute, DWMWA_USE_IMMERSIVE_DARK_MODE},
            Gdi::*,
        },
        System::LibraryLoader::GetModuleHandleW,
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

pub const PREVIEW_ICONS: u32 = WM_APP + 52;
pub const CHANGED: u32 = WM_APP + 50;
pub const LIBRARY: u32 = WM_APP + 51;
const CLASS: PCWSTR = w!("DeskNest.Native.Preferences");
const LEAVE: u32 = 0x02a3; // WM_MOUSELEAVE

const GUIDE_TIMER: usize = 67;
struct Panel {
    timer: bool,
    hwnd: HWND,
    parent: HWND,
    demo: bool,
    prefs: Settings,
    ui: Ui,
    pressed: Option<POINT>,
}
thread_local! {
    static PANEL: RefCell<Option<Panel>> = const { RefCell::new(None) };
}

// Calls that can pump messages (show, hide, modal dialogs and destroy) always
// happen after releasing this borrow.
fn with_panel<T>(f: impl FnOnce(&mut Panel) -> T) -> Option<T> {
    PANEL.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f))
}

fn redraw(hwnd: HWND) {
    unsafe {
        let _ = InvalidateRect(Some(hwnd), None, false);
    }
}

pub fn icon_sizes() -> Option<(u8, u8)> {
    with_panel(|p| {
        let (desktop, popup) = p.ui.icon_preview();
        (
            desktop.unwrap_or(p.prefs.desktop_icons),
            popup.unwrap_or(p.prefs.popup_icons),
        )
    })
}

// Queue a repaint only when the live value changes, including cancellation.
fn update_drag<T>(f: impl FnOnce(&mut Panel) -> T) -> Option<T> {
    with_panel(|p| {
        let old = p.ui.icon_preview();
        let result = f(p);
        if old != p.ui.icon_preview() {
            unsafe {
                let _ = PostMessageW(Some(p.parent), PREVIEW_ICONS, WPARAM(0), LPARAM(0));
            }
        }
        result
    })
}

pub fn current() -> Option<Settings> {
    with_panel(|p| p.prefs.clone())
}

pub fn sync(prefs: &Settings) {
    crate::i18n::select(prefs.language);
    if let Some(hwnd) = update_drag(|p| {
        p.ui.cancel_drag();
        p.prefs.clone_from(prefs);
        p.hwnd
    }) {
        redraw(hwnd);
    }
}

pub fn visible_window() -> Option<HWND> {
    with_panel(|p| p.hwnd)
        .filter(|h| unsafe { IsWindowVisible(*h).as_bool() && !IsIconic(*h).as_bool() })
}
pub fn shutdown() {
    let hwnd = PANEL.with(|cell| cell.take()).map(|panel| panel.hwnd);
    if let Some(hwnd) = hwnd {
        unsafe {
            let _ = DestroyWindow(hwnd);
        }
    }
}

fn px(logical: i32, dpi: u32) -> i32 {
    (logical * dpi as i32 + 48) / 96
}

pub(super) unsafe fn create(demo: bool) -> windows::core::Result<HWND> {
    let instance = HINSTANCE(GetModuleHandleW(None)?.0);
    if GetClassInfoW(Some(instance), CLASS, &mut WNDCLASSW::default()).is_err() {
        let class = WNDCLASSW {
            lpszClassName: CLASS,
            hInstance: instance,
            hIcon: LoadIconW(Some(instance), PCWSTR(1usize as _))?,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            lpfnWndProc: Some(procedure),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
    }
    let mut cursor = POINT::default();
    let _ = GetCursorPos(&mut cursor);
    let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    GetMonitorInfoW(monitor, &mut info).ok()?;
    let work = info.rcWork;
    let (mut dpi, mut dy) = (96, 96);
    let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dpi, &mut dy);
    let mut rect = RECT {
        right: px(956, dpi),
        bottom: px(662, dpi),
        ..Default::default()
    };
    AdjustWindowRectExForDpi(&mut rect, WS_OVERLAPPEDWINDOW, false, WS_EX_APPWINDOW, dpi)?;
    let width = (rect.right - rect.left).min(work.right - work.left);
    let height = (rect.bottom - rect.top).min(work.bottom - work.top);
    let hwnd = CreateWindowExW(
        WS_EX_APPWINDOW,
        CLASS,
        if demo {
            w!("DeskNest Settings • Demo")
        } else {
            w!("DeskNest Settings")
        },
        WS_OVERLAPPEDWINDOW,
        work.left + (work.right - work.left - width) / 2,
        work.top + (work.bottom - work.top - height) / 2,
        width,
        height,
        None,
        None,
        Some(instance),
        None,
    )?;
    let dark = 1i32;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_USE_IMMERSIVE_DARK_MODE,
        std::ptr::from_ref(&dark).cast(),
        size_of::<i32>() as u32,
    );
    Ok(hwnd)
}

pub fn open(parent: HWND, demo: bool, settings: &Settings) -> Result<(), String> {
    let existing = with_panel(|p| p.hwnd);
    let hwnd = if let Some(hwnd) = existing.filter(|h| unsafe { IsWindow(Some(*h)).as_bool() }) {
        sync(settings);
        hwnd
    } else {
        let hwnd = unsafe { create(demo) }.map_err(|e| e.to_string())?;
        let ui = Ui::new(hwnd, demo).map_err(|e| {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            e.to_string()
        })?;
        let panel = Panel {
            timer: false,
            hwnd,
            parent,
            demo,
            prefs: settings.clone(),
            ui,
            pressed: None,
        };
        PANEL.with(|cell| cell.replace(Some(panel)));
        hwnd
    };
    unsafe {
        let mode = if IsIconic(hwnd).as_bool() {
            SW_RESTORE
        } else {
            SW_SHOW
        };
        let _ = ShowWindow(hwnd, mode);
        // A launcher can start DeskNest hidden in the tray. Windows may apply
        // that startup flag to the first explicit request to open Settings.
        if !IsWindowVisible(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_SHOW);
        }
        let _ = SetForegroundWindow(hwnd);
        let _ = SetFocus(Some(hwnd));
        redraw(hwnd);
        let _ = UpdateWindow(hwnd);
    }
    Ok(())
}

fn hide(hwnd: HWND) {
    update_drag(|p| {
        p.pressed = None;
        p.ui.cancel_drag();
        p.ui.pointer(-1, -1);
    });
    unsafe {
        if GetCapture() == hwnd {
            let _ = ReleaseCapture();
        }
        let _ = ShowWindow(hwnd, SW_HIDE);
    }
}

fn report(hwnd: HWND, message: &str) {
    unsafe {
        MessageBoxW(
            Some(hwnd),
            &HSTRING::from(message),
            w!("DeskNest"),
            MB_ICONERROR | MB_OK,
        );
    }
}

// COLORREF stores red in the low byte, unlike the theme's 0xRRGGBB.
fn swap_rb(rgb: u32) -> u32 {
    rgb.swap_bytes() >> 8
}

fn pick_border(hwnd: HWND, prefs: &Settings) -> Option<u32> {
    use windows::Win32::{Foundation::COLORREF, UI::Controls::Dialogs::*};
    let mut colors = [COLORREF(0xffffff); 16];
    for (slot, theme) in colors.iter_mut().zip(settings::THEMES) {
        *slot = COLORREF(swap_rb(theme.accent));
    }
    let mut picker = CHOOSECOLORW {
        lStructSize: size_of::<CHOOSECOLORW>() as u32,
        hwndOwner: hwnd,
        rgbResult: COLORREF(swap_rb(
            prefs.border_color.unwrap_or_else(|| prefs.palette().accent),
        )),
        lpCustColors: colors.as_mut_ptr(),
        Flags: CC_RGBINIT | CC_FULLOPEN,
        ..Default::default()
    };
    if unsafe { ChooseColorW(&mut picker) }.as_bool() {
        Some(swap_rb(picker.rgbResult.0))
    } else {
        None
    }
}

fn input(hwnd: HWND, invoke: impl FnOnce(&mut Ui, &mut Settings) -> Action) {
    // A rejected reset or failed write never replaces the last saved preferences.
    let Some((parent, demo, mut prefs, action)) = update_drag(|p| {
        let mut next = p.prefs.clone();
        let action = invoke(&mut p.ui, &mut next);
        (p.parent, p.demo, next, action)
    }) else {
        return;
    };
    redraw(hwnd);
    match action {
        Action::None => return,
        Action::Github => {
            unsafe {
                if windows::Win32::UI::Shell::ShellExecuteW(
                    Some(hwnd),
                    w!("open"),
                    w!("https://github.com/Pathomkung"),
                    PCWSTR::null(),
                    PCWSTR::null(),
                    SW_SHOWNORMAL,
                )
                .0 as usize
                    <= 32
                {
                    report(hwnd, "https://github.com/Pathomkung");
                }
            }
            return;
        }
        Action::Check => {
            if demo {
                report(hwnd, "Demo");
            } else {
                crate::update::check(parent, true);
            }
            return;
        }
        Action::PickBorder => {
            let Some(color) = pick_border(hwnd, &prefs) else {
                return;
            };
            prefs.border_color = Some(color);
            prefs.border_enabled = true;
        }
        Action::Close => return hide(hwnd),
        Action::Library => {
            hide(hwnd);
            unsafe {
                let _ = PostMessageW(Some(parent), LIBRARY, WPARAM(0), LPARAM(0));
            }
            return;
        }
        Action::Reset => {
            let confirm = unsafe {
                MessageBoxW(
                    Some(hwnd),
                    &windows::core::HSTRING::from(crate::i18n::tr(
                        "คืนการตั้งค่า DeskNest ทั้งหมดเป็นค่าเริ่มต้นหรือไม่\nกลุ่มและไฟล์ของคุณจะยังอยู่เหมือนเดิม",
                    )),
                    &windows::core::HSTRING::from(crate::i18n::tr("คืนค่าเริ่มต้น")),
                    MB_YESNO | MB_DEFBUTTON2 | MB_ICONQUESTION,
                )
            };
            if confirm != IDYES {
                return;
            }
            prefs = Settings::default();
        }
        Action::Save => {}
    }
    if let Err(error) = settings::save(demo, &prefs) {
        unsafe {
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
        }
        report(hwnd, &error);
        return;
    }
    sync(&prefs);
    unsafe {
        let _ = PostMessageW(Some(parent), CHANGED, WPARAM(0), LPARAM(0));
    }
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let x = lp.0 as i16 as i32;
    let y = (lp.0 >> 16) as i16 as i32;
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_CLOSE => hide(hwnd),
        WM_NCDESTROY => {
            PANEL.with(|cell| {
                if let Ok(mut slot) = cell.try_borrow_mut() {
                    if slot.as_ref().is_some_and(|p| p.hwnd == hwnd) {
                        slot.take();
                    }
                }
            });
            return DefWindowProcW(hwnd, msg, wp, lp);
        }
        WM_GETMINMAXINFO if lp.0 != 0 => {
            let dpi = GetDpiForWindow(hwnd).max(96);
            let limits = &mut *(lp.0 as *mut MINMAXINFO);
            limits.ptMinTrackSize = POINT {
                x: px(686, dpi),
                y: px(438, dpi),
            };
        }
        WM_DPICHANGED if lp.0 != 0 => {
            let mut r = *(lp.0 as *const RECT);
            let monitor = MonitorFromRect(&r, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if !IsZoomed(hwnd).as_bool() && GetMonitorInfoW(monitor, &mut info).as_bool() {
                let a = info.rcWork;
                let w = (r.right - r.left).min(a.right - a.left);
                let h = (r.bottom - r.top).min(a.bottom - a.top);
                r.left = r.left.clamp(a.left, a.right - w);
                r.top = r.top.clamp(a.top, a.bottom - h);
                r.right = r.left + w;
                r.bottom = r.top + h;
            }
            let _ = SetWindowPos(
                hwnd,
                None,
                r.left,
                r.top,
                r.right - r.left,
                r.bottom - r.top,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
            redraw(hwnd);
        }
        WM_SIZE | WM_DWMCOLORIZATIONCOLORCHANGED => redraw(hwnd),
        WM_TIMER if wp.0 == GUIDE_TIMER => {
            if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                let _ = KillTimer(Some(hwnd), GUIDE_TIMER);
                with_panel(|p| p.timer = false);
            } else {
                with_panel(|p| p.ui.tick());
                redraw(hwnd);
            }
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            let result = with_panel(|p| {
                p.ui.draw(&p.prefs)?;
                let playing = p.ui.playing() && !IsIconic(hwnd).as_bool();
                if playing && !p.timer {
                    p.timer = SetTimer(Some(hwnd), GUIDE_TIMER, 80, None) != 0;
                } else if !playing && p.timer {
                    let _ = KillTimer(Some(hwnd), GUIDE_TIMER);
                    p.timer = false;
                }
                windows::core::Result::Ok(())
            });
            let _ = EndPaint(hwnd, &ps);
            if let Some(Err(error)) = result {
                hide(hwnd);
                report(hwnd, &error.to_string());
            }
        }
        WM_MOUSEWHEEL if GetCapture() != hwnd => {
            let delta = (wp.0 >> 16) as i16;
            if with_panel(|p| p.ui.scroll(-f32::from(delta) * 0.5)) == Some(true) {
                redraw(hwnd);
            }
        }
        WM_KEYDOWN if matches!(VIRTUAL_KEY(wp.0 as u16), VK_PRIOR | VK_NEXT) => {
            let delta = if wp.0 == VK_PRIOR.0 as usize {
                -300.
            } else {
                300.
            };
            if with_panel(|p| p.ui.scroll(delta)) == Some(true) {
                redraw(hwnd);
            }
        }
        WM_MOUSEMOVE | LEAVE => {
            if msg == LEAVE && GetCapture() == hwnd {
                return LRESULT(0);
            }
            let (x, y) = if msg == LEAVE {
                (-1, -1)
            } else {
                let mut tracking = TRACKMOUSEEVENT {
                    cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    ..Default::default()
                };
                let _ = TrackMouseEvent(&mut tracking);
                (x, y)
            };
            if update_drag(|p| p.ui.pointer(x, y)) == Some(true) {
                redraw(hwnd);
            }
        }
        WM_LBUTTONDOWN => {
            let sliding = update_drag(|p| {
                p.pressed = Some(POINT { x, y });
                p.ui.begin_drag(x, y, &p.prefs)
            }) == Some(true);
            SetCapture(hwnd);
            if sliding {
                redraw(hwnd);
            }
        }
        WM_CAPTURECHANGED | WM_CANCELMODE | WM_KILLFOCUS => {
            if update_drag(|p| {
                p.pressed = None;
                p.ui.cancel_drag()
            }) == Some(true)
            {
                redraw(hwnd);
            }
            if msg != WM_CAPTURECHANGED && GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
        }
        WM_LBUTTONUP => {
            let (press, sliding) =
                with_panel(|p| (p.pressed.take(), p.ui.dragging())).unwrap_or_default();
            if sliding {
                // ReleaseCapture synchronously sends WM_CAPTURECHANGED.
                // Consume the drag before that cancellation path can run.
                input(hwnd, |ui, prefs| ui.release_drag(x, y, prefs));
            }
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
            if let Some(start) = press.filter(|_| !sliding) {
                let slop = px(6, GetDpiForWindow(hwnd).max(96)) as u32;
                if start.x.abs_diff(x) <= slop && start.y.abs_diff(y) <= slop {
                    input(hwnd, |ui, prefs| ui.click(x, y, prefs));
                }
            }
        }
        WM_KEYDOWN => {
            let key = VIRTUAL_KEY(wp.0 as u16);
            match key {
                VK_ESCAPE if GetCapture() == hwnd => {
                    let _ = ReleaseCapture();
                }
                VK_ESCAPE => hide(hwnd),
                VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN | VK_HOME | VK_END | VK_TAB | VK_SPACE
                | VK_RETURN => {
                    let shift = GetKeyState(VK_SHIFT.0 as i32) < 0;
                    input(hwnd, |ui, prefs| ui.key(key.0, shift, prefs));
                }
                _ => return DefWindowProcW(hwnd, msg, wp, lp),
            }
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    LRESULT(0)
}
