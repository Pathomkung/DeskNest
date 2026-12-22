//! One UI thread owns the Win32 window, native input, tray and Direct2D device.
//! The Shell and filesystem workers only post a wake-up after sending owned data.
use crate::{
    edit,
    engine::{Command, Engine, Event, Show},
    groups::{err, Reply},
    paint, popup, preferences,
    scene::Hit,
    session::Page,
    settings::{self, Settings},
    tray,
    view::{Mode, Release, View},
};
use std::{
    cell::RefCell,
    mem::size_of,
    sync::atomic::Ordering::Relaxed,
    time::{Duration, Instant},
};
use windows::{
    core::{w, PCWSTR},
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::{
            Dwm::{DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED},
            Gdi::*,
        },
        System::{
            LibraryLoader::GetModuleHandleW,
            Ole::{OleInitialize, OleUninitialize},
        },
        UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
};

const WAKE: u32 = WM_APP + 1;
const ACTIVATE: u32 = WM_APP + 2;
const FRAME: usize = 1;
const OUTSIDE: usize = 2;
const HIDE_POPUP: usize = 3;
const SETTLE: usize = 4;

thread_local! {static APP:RefCell<Option<App>>=const {RefCell::new(None)};}

// Win32 can synchronously re-enter the window procedure (SetFocus, menus,
// DPI changes). Never construct a second mutable reference during a callback.
fn with_app<T>(f: impl FnOnce(&mut App) -> T) -> Option<T> {
    APP.with(|app| app.try_borrow_mut().ok()?.as_mut().map(f))
}
unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_ERASEBKGND => return LRESULT(1),
        WM_CTLCOLOREDIT => return edit::color(wp),
        crate::update::CHANGED => {
            crate::prefs_ui::updates::sync(hwnd);
            return LRESULT(0);
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        _ => {}
    }
    let (handled, paint_now) = with_app(|app| {
        let handled = app.message(msg, wp, lp);
        (handled, std::mem::take(&mut app.first_frame) && app.shown)
    })
    .unwrap_or_default();
    // UpdateWindow dispatches WM_PAINT synchronously. Release the UI borrow
    // first, and let Windows coalesce the later icon and animation updates.
    if paint_now {
        let _ = UpdateWindow(hwnd);
    }
    handled.unwrap_or_else(|| DefWindowProcW(hwnd, msg, wp, lp))
}

fn new_group() -> Show {
    let mut pt = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut pt);
    }
    Show::NewGroup(pt.x, pt.y)
}

pub fn run() -> Reply<()> {
    let args: Vec<_> = std::env::args().skip(1).collect();
    let has = |arg: &str| args.iter().any(|a| a == arg);
    let demo = has("--demo");
    let open = args
        .iter()
        .position(|a| a == "--open-group")
        .and_then(|i| args.get(i + 1));
    let configure = has("--settings");
    let activation = if configure {
        Some(":settings:")
    } else if has("--new-group") {
        Some(":new-group:")
    } else {
        open.map(String::as_str)
    };
    let Some(instance) = tray::Instance::acquire(demo, activation)? else {
        return Ok(());
    };
    if !demo && has("--restore-folders") {
        crate::tiles::restore_all(&Engine::desktop_groups()?);
        return Ok(());
    }
    let place = args
        .windows(3)
        .find(|v| v[0] == "--new-group-at")
        .and_then(|v| Some(Show::CreateAt(v[1].parse().ok()?, v[2].parse().ok()?)));
    let initial = open.cloned().map(Show::OpenGroup).or(place).or_else(|| {
        if has("--new-group") {
            Some(new_group())
        } else if has("--picker") {
            Some(Show::Picker)
        } else if demo || has("--groups") {
            Some(Show::Library)
        } else {
            None
        }
    });
    unsafe {
        OleInitialize(None).map_err(err)?;
        let result = run_window(demo, initial, configure);
        OleUninitialize();
        result?;
    }
    drop(instance);
    crate::update::relaunch().map_err(err)
}
unsafe fn create_app(demo: bool) -> Reply<App> {
    let instance = HINSTANCE(GetModuleHandleW(None).map_err(err)?.0);
    let icon = LoadIconW(Some(instance), PCWSTR(1usize as _)).map_err(err)?;
    let class = WNDCLASSW {
        hInstance: instance,
        hIcon: icon,
        hCursor: LoadCursorW(None, IDC_ARROW).map_err(err)?,
        lpfnWndProc: Some(procedure),
        lpszClassName: tray::class_name(demo),
        style: CS_HREDRAW | CS_VREDRAW,
        ..Default::default()
    };
    if RegisterClassW(&class) == 0 {
        return Err(err(windows::core::Error::from_thread()));
    }
    let hwnd = CreateWindowExW(
        // The isolated demo is also accessible from the taskbar for testing.
        WS_EX_TOPMOST
            | if demo {
                WS_EX_APPWINDOW
            } else {
                WS_EX_TOOLWINDOW
            },
        class.lpszClassName,
        if demo {
            w!("DeskNest • Demo")
        } else {
            w!("DeskNest")
        },
        WS_POPUP | WS_CLIPCHILDREN,
        0,
        0,
        348,
        414,
        None,
        None,
        Some(instance),
        None,
    )
    .map_err(err)?;
    // The popup supplies its own short Direct2D motion. Avoid a second
    // transition from the compositor on this window only.
    let disabled = 1i32;
    let _ = DwmSetWindowAttribute(
        hwnd,
        DWMWA_TRANSITIONS_FORCEDISABLED,
        std::ptr::from_ref(&disabled).cast(),
        size_of::<i32>() as u32,
    );
    let raw = hwnd.0 as usize;
    let stored = settings::load(demo);
    let icon_style = stored
        .as_ref()
        .map(Settings::icon_style)
        .unwrap_or_default();
    let mut app = App {
        demo,
        settings: Settings::default(),
        hwnd,
        scale: 1.,
        shown: false,
        closing: None,
        pivot: (0., 0.),
        first_frame: false,
        clip: None,
        timer: 0,
        wheel: 0,
        anchor: None,
        tray: tray::Tray::new(hwnd, icon)?,
        edit: edit::Edit::new(hwnd)?,
        renderer: paint::Renderer::new(hwnd).map_err(err)?,
        engine: Engine::new(
            demo,
            icon_style,
            stored.as_ref().map(|s| s.group_name).unwrap_or_default(),
            move || {
                let _ = PostMessageW(Some(HWND(raw as _)), WAKE, WPARAM(0), LPARAM(0));
            },
        )?,
        view: View::default(),
    };
    let prefs = stored.unwrap_or_else(|error| {
        app.settings_error(&error);
        Settings::default()
    });
    app.configure(prefs);
    Ok(app)
}

unsafe fn run_window(demo: bool, initial: Option<Show>, configure: bool) -> Reply<()> {
    let mut app = create_app(demo)?;
    if !demo {
        SetTimer(Some(app.hwnd), crate::update::TIMER, 86_400_000, None);
        if app.settings.auto_update {
            crate::update::check(app.hwnd, false);
        }
    }
    let hwnd = app.hwnd;
    if configure {
        app.open_settings();
    } else if let Some(show) = initial {
        app.show(show);
    } else if app.settings.show_library {
        app.show(Show::Library);
    }
    // configure already warms the surface when the effect settings change.
    if !app.shown && !app.settings.effects_changed(&Settings::default()) {
        app.renderer
            .draw(&app.view.scene(Instant::now()), 1.)
            .map_err(err)?;
    }
    app.renderer.visible(false);
    APP.with(|cell| cell.replace(Some(app)));
    let mut msg = MSG::default();
    loop {
        let status = GetMessageW(&mut msg, None, 0, 0);
        if status.0 <= 0 || crate::update::installed() {
            break;
        }
        if matches!(msg.message, WM_KEYDOWN | WM_SYSKEYDOWN)
            && with_app(|app| app.key(msg.hwnd, VIRTUAL_KEY(msg.wParam.0 as u16))).unwrap_or(false)
        {
            continue;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    crate::prefs_ui::updates::shutdown();
    preferences::shutdown();
    APP.with(|cell| cell.take());
    let _ = DestroyWindow(hwnd);
    Ok(())
}

struct App {
    demo: bool,
    settings: Settings,
    hwnd: HWND,
    scale: f32,
    shown: bool,
    closing: Option<Instant>,
    pivot: (f32, f32),
    first_frame: bool,
    clip: Option<(i32, i32, u32, Option<crate::glass::Span>)>,
    timer: u32,
    wheel: i32,
    anchor: Option<(i32, i32)>,
    tray: tray::Tray,
    edit: edit::Edit,
    renderer: paint::Renderer,
    engine: Engine,
    view: View,
}
impl App {
    fn settings_error(&self, error: &str) {
        unsafe {
            MessageBoxW(
                None,
                &windows::core::HSTRING::from(error),
                &windows::core::HSTRING::from(crate::i18n::tr("การตั้งค่า DeskNest")),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    fn configure(&mut self, prefs: Settings) {
        crate::i18n::select(prefs.language);
        let mut animations = 1i32;
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut animations).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }
        self.view.popup_icons = prefs.popup_icons;
        self.view.reduced = !prefs.animation || animations == 0;
        if self.view.reduced {
            if self.closing.is_some() {
                self.hide_now();
            }
            self.renderer.reset_motion();
        }
        self.view.drag_out_disabled = !prefs.drag_out;
        let control = &self.engine.control;
        control.desktop_icons.store(prefs.desktop_icons, Relaxed);
        control.group_name.store(prefs.group_name as u8, Relaxed);
        control.confirm_drop.store(prefs.confirm_drop, Relaxed);
        control.paused.store(prefs.paused, Relaxed);
        control.animate_resize.store(!self.view.reduced, Relaxed);
        control.click_disabled.store(!prefs.single_click, Relaxed);
        if self.settings.paused && !prefs.paused {
            control.refresh.store(true, Relaxed);
        }
        if prefs.icon_style() != self.settings.icon_style() {
            self.request(Command::Appearance(prefs.icon_style()));
            if self.shown && matches!(self.view.kind(), "library" | "target") {
                self.renderer.clear_icons();
                self.icons();
            }
        }
        let warm = prefs.effects_changed(&self.settings);
        self.renderer.configure(&prefs);
        self.edit.configure(&prefs);
        self.clip = None;
        self.settings = prefs;
        if self.shown {
            self.position(self.anchor);
            self.redraw();
        } else if warm && self.closing.is_none() {
            // Finish switching the rendering backend and preparing the blur
            // brush now, so opening a group doesn't have to do this work.
            let _ = self
                .renderer
                .draw(&self.view.scene(Instant::now()), self.scale);
            self.renderer.visible(false);
        }
    }
    fn open_settings(&mut self) {
        if self.shown {
            self.dismiss();
        }
        if let Err(e) = preferences::open(self.hwnd, self.demo, &self.settings) {
            self.settings_error(&e);
        }
    }
    fn save_tray(&mut self, prefs: Settings) {
        match settings::save(self.demo, &prefs) {
            Ok(()) => {
                preferences::sync(&prefs);
                self.configure(prefs);
            }
            Err(e) => self.settings_error(&e),
        }
    }
    fn position(&mut self, point: Option<(i32, i32)>) {
        self.anchor = point;
        unsafe {
            let (x, y) = point.unwrap_or_default();
            let monitor = MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST);
            let mut info = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as _,
                ..Default::default()
            };
            if !GetMonitorInfoW(monitor, &mut info).as_bool() {
                return;
            }
            let (mut dx, mut dy) = (96, 96);
            let _ = GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut dx, &mut dy);
            let r = info.rcWork;
            let dpi = dx.max(48) as f32 / 96.;
            self.scale = (dpi * self.settings.zoom())
                .min((r.right - r.left) as f32 / 348.)
                .min((r.bottom - r.top) as f32 / 414.)
                .max(0.25);
            let half = self
                .engine
                .control
                .icon_half_width
                .load(Relaxed)
                .max((24. * dpi) as i32);
            let bounds = point.and_then(|p| {
                self.engine
                    .control
                    .tiles
                    .lock()
                    .ok()?
                    .values()
                    .find(|t| t.center == p)
                    .copied()
            });
            let half = bounds.map_or(half, |b| b.width / 2);
            let (left, top, width, height) = popup::place(
                (
                    r.left,
                    r.top,
                    (r.right - r.left) as u32,
                    (r.bottom - r.top) as u32,
                ),
                self.scale as f64,
                point,
                half,
            );
            let (width, height) = (width as i32, height as i32);
            let tile = bounds.filter(|_| !self.view.reduced && self.renderer.composed());
            let span = tile.map(|t| {
                crate::glass::Span::new(
                    (left, top, width, height),
                    t,
                    self.settings.icon_style().radius,
                )
            });
            self.renderer.span = span;
            let (ox, oy) = self.offset();
            let (cw, ch) = span.map_or((width, height), |s| s.canvas);
            let (cx, cy) = (left - ox, top - oy);
            // Check the actual bounds in case Windows moved a hidden popup.
            let mut current = RECT::default();
            if GetWindowRect(self.hwnd, &mut current).is_err()
                || (
                    current.left,
                    current.top,
                    current.right - current.left,
                    current.bottom - current.top,
                ) != (cx, cy, cw, ch)
            {
                let _ = SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    cx,
                    cy,
                    cw,
                    ch,
                    SWP_NOACTIVATE,
                );
            }
            let clip = (width, height, dx, span);
            if self.clip != Some(clip) {
                self.clip = Some(clip);
                self.region(false);
                self.edit.layout(self.scale, (ox, oy));
            }
            self.pivot = if point.is_some() {
                (
                    (x - left).clamp(0, width) as f32,
                    (y - top).clamp(0, height) as f32,
                )
            } else {
                (width as f32 * 0.5, height as f32 * 0.5)
            };
        }
    }
    fn offset(&self) -> (i32, i32) {
        self.renderer.span.map_or((0, 0), |s| s.offset)
    }
    fn region(&self, moving: bool) {
        let Some((w, h, _, span)) = self.clip else {
            return;
        };
        unsafe {
            if moving && span.is_some() {
                let _ = SetWindowRgn(self.hwnd, None, false);
                return;
            }
            let (x, y) = self.offset();
            let d = ((2. * self.settings.corner() * self.scale).round() as i32 - 6).max(2);
            let region = CreateRoundRectRgn(x, y, x + w + 1, y + h + 1, d, d);
            if !region.is_invalid() && SetWindowRgn(self.hwnd, Some(region), true) == 0 {
                let _ = DeleteObject(region.into());
            }
        }
    }
    fn schedule(&mut self) {
        let interval = if !self.shown {
            0
        } else if self.view.active(Instant::now()) || self.view.press.is_some() {
            10
        } else if self.view.notify_pending() {
            100
        } else {
            0
        };
        if interval == self.timer {
            return;
        }
        unsafe {
            if interval == 0 {
                let _ = KillTimer(Some(self.hwnd), FRAME);
            } else {
                SetTimer(Some(self.hwnd), FRAME, interval, None);
            }
        }
        self.timer = interval;
    }
    fn redraw(&mut self) {
        if self.shown {
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, false);
            }
        }
        self.schedule();
    }
    fn dismiss(&mut self) {
        if !self.shown {
            return;
        }
        self.shown = false;
        self.cancel_press();
        self.edit.hide();
        self.renderer.clear_input();
        unsafe {
            let _ = KillTimer(Some(self.hwnd), OUTSIDE);
        }
        self.schedule();
        unsafe {
            let _ = KillTimer(Some(self.hwnd), SETTLE);
        }
        if self.renderer.span.is_some() {
            self.region(true);
        }
        let ms = crate::glass::CLOSE_MS;
        if !self.view.reduced
            && self.renderer.transition(self.pivot, false, false)
            && unsafe { SetTimer(Some(self.hwnd), HIDE_POPUP, ms, None) } != 0
        {
            self.closing = Some(Instant::now() + Duration::from_millis(ms.into()));
        } else {
            self.hide_now();
        }
    }
    fn hide_now(&mut self) {
        self.closing = None;
        self.renderer.visible(false);
        unsafe {
            let _ = KillTimer(Some(self.hwnd), HIDE_POPUP);
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
        self.renderer.reset_motion();
        if self.renderer.span.is_some() {
            self.region(false);
        }
    }
    fn reveal(&mut self) {
        let reversing = self.closing.take().is_some();
        if reversing {
            unsafe {
                let _ = KillTimer(Some(self.hwnd), HIDE_POPUP);
            }
        }
        // Submit the new page and its initial clip before exposing the HWND.
        // A reversal is already on screen and should keep its current progress.
        if !self.shown {
            if !reversing {
                self.renderer.visible(false);
            }
            let prepared = self
                .renderer
                .draw(&self.view.scene(Instant::now()), self.scale)
                .is_ok();
            if self.renderer.span.is_some() && !self.renderer.composed() {
                self.position(self.anchor);
            }
            if prepared
                && !self.view.reduced
                && !self.view.edit()
                && self.renderer.transition(self.pivot, true, !reversing)
            {
                if self.renderer.span.is_some() {
                    self.region(true);
                    if unsafe { SetTimer(Some(self.hwnd), SETTLE, crate::glass::OPEN_MS, None) }
                        == 0
                    {
                        self.region(false);
                    }
                }
            } else {
                self.renderer.reset_motion();
                if self.renderer.span.is_some() {
                    self.region(false);
                }
            }
            self.renderer.visible(true);
        }
        self.shown = true;
    }
    fn cancel_press(&mut self) {
        self.view.cancel();
        unsafe {
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
        }
    }
    fn request(&mut self, command: Command) {
        if self.engine.commands.send(command).is_err() {
            self.view.busy = false;
            self.view.toast("โปรดเปิด DeskNest ใหม่อีกครั้ง");
        }
    }
    fn show(&mut self, show: Show) {
        self.request(Command::Show(show));
    }
    fn icons(&mut self) {
        let mut indices = self.view.icon_indices();
        indices.retain(|i| !self.renderer.has_fresh_icon(*i));
        // An empty set also cancels pending Shell work for the previous screen.
        self.request(Command::Icons {
            version: self.view.page.version,
            indices,
        });
    }
    fn act(&mut self, op: &'static str, indices: Vec<usize>) {
        if self.view.busy {
            return;
        }
        self.view.busy = true;
        let name = if matches!(op, "rename" | "create") {
            self.edit.text()
        } else {
            String::new()
        };
        self.request(Command::Act {
            version: self.view.page.version,
            op,
            indices,
            name,
        });
    }
    fn action(&mut self, op: &'static str) {
        self.act(op, vec![]);
    }
    fn open(&mut self, index: Option<usize>) {
        self.view.busy = true;
        self.request(Command::Open {
            version: self.view.page.version,
            index,
        });
    }
    fn present(&mut self, page: Page, op: Option<&str>, point: Option<(i32, i32)>) {
        if page.version <= self.view.page.version {
            return;
        }
        #[cfg(test)]
        let measure = Instant::now();
        let initial = op.is_none() || op == Some("new_group");
        if initial {
            self.cancel_press();
        }
        let reopen = initial && self.view.kind() == "group" && page.kind == "group";
        if reopen || matches!(op, Some("reorder" | "extract" | "undo_add")) {
            self.renderer
                .reindex(&self.view.page.items, &page.items, reopen);
        } else {
            self.renderer.clear_icons();
        }
        let focus = if op == Some("reorder") && self.view.focus.is_some() {
            self.view
                .reorder_to
                .filter(|&i| i < page.items.len())
                .map(Hit::Item)
        } else {
            None
        };
        self.view.reset(page, op, Instant::now());
        self.view.focus = focus;
        if op == Some("new_group") {
            self.view.mode = Mode::Rename;
        }
        self.wheel = 0;
        if !initial && !self.shown {
            return;
        }
        self.icons();
        if initial || point.is_some() {
            self.position(point);
        }
        #[cfg(test)]
        eprintln!("layout {:?}", measure.elapsed());
        if !self.view.edit() {
            self.edit.hide();
        }
        if initial {
            self.reveal();
            self.first_frame = !self.renderer.composed();
            unsafe {
                if !IsWindowVisible(self.hwnd).as_bool() {
                    let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
                }
                #[cfg(test)]
                eprintln!("show {:?}", measure.elapsed());
                // Activate only after the synchronous first paint. Changing
                // foreground can otherwise block on Explorer and the IME.
                let _ = PostMessageW(
                    Some(self.hwnd),
                    ACTIVATE,
                    WPARAM(self.view.page.version as usize),
                    LPARAM(0),
                );
            }
        }
        if self.view.kind() == "create" {
            self.edit.show(&self.view.page.title);
        }
        match op {
            Some("delete_empty") => self.dismiss(),
            Some("extract") if self.view.page.removed_copy => {
                self.view.toast("นำสำเนาออกแล้ว ต้นฉบับยังอยู่บน Desktop")
            }
            Some("extract") => self.view.toast("ย้ายกลับไปที่ Desktop แล้ว"),
            Some("undo_add") => self.view.toast("เลิกทำแล้ว"),
            Some("empty" | "new_group") => self.begin_edit(Mode::Rename),
            _ => {}
        }
    }
    fn receive(&mut self) {
        let mut dirty = false;
        while let Ok(event) = self.engine.events.try_recv() {
            let current = self.view.page.version;
            match event {
                Event::Present { page, point } => self.present(page, None, point),
                Event::Updated { page, op, point } => self.present(page, Some(op), point),
                Event::Opened { version } if current == version => self.dismiss(),
                Event::Error { version, message } if current == version => {
                    self.view.busy = false;
                    self.cancel_press();
                    self.view.toast(message);
                }
                Event::IconUnavailable { version, index } if current == version => {
                    self.renderer.remove_icon(index);
                }
                Event::Icon {
                    version,
                    index,
                    width,
                    height,
                    rgba,
                } if current == version && self.shown => {
                    self.renderer.set_icon(index, width, height, rgba)
                }
                _ => continue,
            }
            dirty = true;
        }
        if dirty {
            self.redraw();
        }
    }
    fn begin_edit(&mut self, mode: Mode) {
        self.cancel_press();
        self.view.focus = None;
        self.view.mode = mode;
        if mode == Mode::Find {
            self.edit.show(&self.view.query);
        } else {
            if !self.view.query.is_empty() {
                self.search(String::new());
            }
            self.edit.show(&self.view.page.title);
        }
    }
    fn search(&mut self, query: String) {
        self.view.search(query);
        self.icons();
    }
    fn end_edit(&mut self) {
        if self.view.mode == Mode::Find {
            self.search(String::new());
        }
        self.view.mode = Mode::Browse;
        self.view.focus = None;
        self.edit.hide();
    }
    fn done(&mut self) {
        if self.view.kind() == "create" {
            self.action("create");
        } else if self.view.mode == Mode::Rename && self.edit.text() != self.view.page.title {
            self.action("rename");
        } else {
            self.end_edit();
        }
    }
    fn back(&mut self) {
        if self.view.mode != Mode::Browse {
            self.end_edit();
            return;
        }
        match self.view.kind() {
            "folder" | "pick_add" => self.action("back"),
            "pick" | "group" | "error" => self.action("library"),
            _ => self.dismiss(),
        }
    }
    fn turn(&mut self, dir: i32) {
        if self.view.flip(dir, Instant::now()) {
            self.icons();
        }
    }
    fn activate(&mut self, hit: Hit) {
        if self.view.busy {
            return;
        }
        match hit {
            Hit::Close => self.dismiss(),
            Hit::Back => self.back(),
            Hit::Done => self.done(),
            Hit::Clear => {
                self.edit.clear();
                if self.view.mode == Mode::Find {
                    self.search(String::new());
                }
            }
            Hit::Title => self.begin_edit(Mode::Rename),
            Hit::More => {
                let mut pt = POINT {
                    x: (295. * self.scale) as i32 + self.offset().0,
                    y: (48. * self.scale) as i32 + self.offset().1,
                };
                unsafe {
                    let _ = ClientToScreen(self.hwnd, &mut pt);
                }
                self.menu(pt, None);
            }
            Hit::Dot(n) => {
                if self.view.go(n, Instant::now()) {
                    self.icons();
                }
            }
            Hit::Undo => self.action("undo_add"),
            Hit::First => match self.view.kind() {
                "library" => self.action("empty"),
                "group" => self.action("add_picker"),
                "error" => self.action("library"),
                _ => self.dismiss(),
            },
            Hit::Second => match self.view.kind() {
                "library" => self.action("picker"),
                "create" => self.action("create"),
                "add" => self.action("add"),
                _ if self.view.picking()
                    && self.view.selected.len() >= self.view.min_selection() =>
                {
                    self.act("select", self.view.selected.iter().copied().collect());
                }
                _ => {}
            },
            Hit::Remove(i) => self.act("extract", vec![i]),
            Hit::Item(i) => {
                if self.view.picking() {
                    if !self.view.selected.insert(i) {
                        self.view.selected.remove(&i);
                    }
                } else if self.view.mode != Mode::Rename {
                    if self.view.browsing() && !self.view.page.items[i].is_dir {
                        self.open(Some(i));
                    } else {
                        self.act("select", vec![i]);
                    }
                }
            }
        }
    }
    fn menu(&mut self, pt: POINT, item: Option<usize>) {
        if self.view.forming() || self.view.busy {
            return;
        }
        let mut items = vec![];
        let group = self.view.kind() == "group";
        if item.is_some() && self.view.browsing() {
            items.push((8, "เปิดด้วย Windows"));
            if group {
                items.push((9, "ย้ายกลับไปที่ Desktop"));
            }
        } else {
            if self.view.browsing() || self.view.kind() == "library" {
                items.push((13, "สร้างกลุ่มใหม่"));
            }
            if group {
                items.extend([(1, "เพิ่มรายการจาก Desktop"), (2, "แก้ไขกลุ่ม\tF2"), (0, "")]);
            }
            if self.view.kind() == "library" {
                items.push((10, "เลือกไอคอนเพื่อสร้างกลุ่ม"));
            }
            if !self.view.page.items.is_empty() {
                items.push((3, "ค้นหา\tCtrl+F"));
            }
            if self.view.browsing() {
                items.push((4, "เปิดโฟลเดอร์ใน Explorer"));
            }
            if self.view.browsing() || self.view.picking() || self.view.kind() == "library" {
                items.push((5, "รีเฟรช\tF5"));
            }
            if self.view.kind() != "library" {
                items.push((6, "กลุ่มทั้งหมด"));
            }
            items.push((11, "ตั้งค่า DeskNest…\tCtrl+,"));
            if group {
                items.extend([
                    (0, ""),
                    if self.view.page.items.is_empty() {
                        (14, "ลบกลุ่มเปล่า…")
                    } else {
                        (7, "แยกกลุ่ม…")
                    },
                ]);
            }
            if self.view.browsing() {
                items.extend([(0, ""), (12, "ปิดหน้าต่าง\tEsc")]);
            }
        }
        match tray::menu(self.hwnd, pt.x, pt.y, &items) {
            Some(1) => self.action("add_picker"),
            Some(2) => self.begin_edit(Mode::Rename),
            Some(3) => self.begin_edit(Mode::Find),
            Some(4) => self.open(None),
            Some(5) => self.action("refresh"),
            Some(6) => self.action("library"),
            Some(7) => unsafe {
                if MessageBoxW(
                    Some(self.hwnd),
                    &windows::core::HSTRING::from(crate::i18n::tr(
                        "ย้ายทุกรายการกลับไปที่ Desktop แล้วลบโฟลเดอร์กลุ่มที่ว่างหรือไม่",
                    )),
                    &windows::core::HSTRING::from(crate::i18n::tr("แยกกลุ่ม")),
                    MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
                ) == IDYES
                {
                    self.action("ungroup");
                }
            },
            Some(8) => self.open(item),
            Some(9) => {
                if let Some(i) = item {
                    self.act("extract", vec![i]);
                }
            }
            Some(10) => self.action("picker"),
            Some(11) => self.open_settings(),
            Some(12) => self.dismiss(),
            Some(13) => self.show(new_group()),
            Some(14) if tray::confirm_delete(self.hwnd, &self.view.page.title) => {
                self.action("delete_empty")
            }
            _ => {}
        }
        self.receive();
    }
    fn key(&mut self, source: HWND, key: VIRTUAL_KEY) -> bool {
        if !self.shown || (source != self.hwnd && source != self.edit.hwnd) {
            return false;
        }
        if self.view.busy {
            return key != VK_F4;
        }
        let held = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) < 0 };
        let ctrl = held(VK_CONTROL);
        let input = source == self.edit.hwnd;
        match key {
            VK_ESCAPE => {
                if self.view.press.is_some() {
                    self.cancel_press();
                } else if self.view.mode != Mode::Browse {
                    self.end_edit();
                } else {
                    self.dismiss();
                }
            }
            _ if self.view.press.is_some() => return false,
            VK_OEM_COMMA if ctrl => self.open_settings(),
            VK_A if input && ctrl => self.edit.select_all(),
            VK_RETURN if input => self.done(),
            VK_TAB => {
                if input {
                    unsafe {
                        let _ = SetFocus(Some(self.hwnd));
                    }
                }
                self.view.cycle_focus(held(VK_SHIFT));
            }
            _ if input => return false,
            VK_F if ctrl && !self.view.edit() && !self.view.forming() => {
                self.begin_edit(Mode::Find)
            }
            VK_Z if ctrl && self.view.page.added > 0 && !self.view.edit() => {
                self.action("undo_add")
            }
            VK_F2 if self.view.kind() == "group" => self.begin_edit(Mode::Rename),
            VK_F5
                if self.view.browsing() || self.view.picking() || self.view.kind() == "library" =>
            {
                self.action("refresh")
            }
            VK_BACK => self.back(),
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN if held(VK_MENU) && self.view.can_reorder() => {
                if let Some(Hit::Item(from)) = self.view.focus {
                    let by = match key {
                        VK_LEFT => -1,
                        VK_RIGHT => 1,
                        VK_UP => -3,
                        _ => 3,
                    };
                    let to = from
                        .saturating_add_signed(by)
                        .min(self.view.page.items.len().saturating_sub(1));
                    if to != from {
                        self.view.reorder_to = Some(to);
                        self.act("reorder", vec![from, to]);
                    }
                }
            }
            VK_LEFT | VK_PRIOR => self.turn(-1),
            VK_RIGHT | VK_NEXT => self.turn(1),
            VK_SPACE | VK_RETURN => {
                if let Some(h) = self.view.focus {
                    self.activate(h);
                } else if self.view.edit() {
                    self.done();
                }
            }
            _ => return false,
        }
        self.redraw();
        true
    }
    fn tray_event(&mut self, wp: WPARAM, lp: LPARAM) {
        let control = &self.engine.control;
        let action = self.tray.event(
            wp,
            lp,
            control.confirm_drop.load(Relaxed),
            control.paused.load(Relaxed),
        );
        match action {
            Some(tray::Action::NewGroup) => self.show(new_group()),
            Some(tray::Action::Library) => self.show(Show::Library),
            Some(tray::Action::Picker) => self.show(Show::Picker),
            Some(tray::Action::ToggleConfirm) => {
                self.save_tray(Settings {
                    confirm_drop: !self.settings.confirm_drop,
                    ..self.settings.clone()
                });
            }
            Some(tray::Action::TogglePause) => {
                self.save_tray(Settings {
                    paused: !self.settings.paused,
                    ..self.settings.clone()
                });
            }
            Some(tray::Action::Settings) => self.open_settings(),
            Some(tray::Action::Exit) => unsafe {
                PostQuitMessage(0);
            },
            None => {}
        }
        self.receive();
    }
    fn message(&mut self, msg: u32, wp: WPARAM, lp: LPARAM) -> Option<LRESULT> {
        let now = Instant::now();
        let pt = (
            (lp.0 as i16 as i32 - self.offset().0) as f32 / self.scale,
            ((lp.0 >> 16) as i16 as i32 - self.offset().1) as f32 / self.scale,
        );
        match msg {
            WM_TIMER if wp.0 == crate::update::TIMER => {
                if !self.demo && self.settings.auto_update {
                    crate::update::check(self.hwnd, false);
                }
                return Some(LRESULT(0));
            }
            WM_TIMER if wp.0 == SETTLE => {
                unsafe {
                    let _ = KillTimer(Some(self.hwnd), SETTLE);
                }
                if self.shown {
                    self.region(false);
                }
                return Some(LRESULT(0));
            }
            WM_TIMER if wp.0 == HIDE_POPUP => {
                if self.closing.is_some_and(|end| now >= end) {
                    self.hide_now();
                }
                return Some(LRESULT(0));
            }
            WM_NCHITTEST if self.closing.is_some() => return Some(LRESULT(HTTRANSPARENT as isize)),
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_MOUSEMOVE | WM_MOUSEWHEEL | WM_CONTEXTMENU
                if !self.shown =>
            {
                return Some(LRESULT(0))
            }
            WM_PAINT => unsafe {
                let mut paint = PAINTSTRUCT::default();
                let _ = BeginPaint(self.hwnd, &mut paint);
                let result = self.renderer.draw(&self.view.scene(now), self.scale);
                let _ = EndPaint(self.hwnd, &paint);
                if self.renderer.span.is_some() && !self.renderer.composed() {
                    self.position(self.anchor);
                    self.redraw();
                }
                #[cfg(test)]
                eprintln!("render {:?}", now.elapsed());
                if result.is_err() {
                    self.view.toast("วาดหน้าต่างไม่สำเร็จ");
                    self.schedule();
                }
                return Some(LRESULT(0));
            },
            WAKE => {
                self.receive();
                return Some(LRESULT(0));
            }
            tray::TRAY_MSG => self.tray_event(wp, lp),
            preferences::PREVIEW_ICONS => {
                if let Some((desktop, popup)) = preferences::icon_sizes() {
                    self.engine.control.desktop_icons.store(desktop, Relaxed);
                    if self.view.popup_icons != popup {
                        self.view.popup_icons = popup;
                        if self.shown {
                            self.redraw();
                        }
                    }
                }
            }
            preferences::CHANGED => {
                if let Some(prefs) = preferences::current() {
                    self.configure(prefs);
                }
            }
            preferences::LIBRARY => self.show(Show::Library),
            WM_DWMCOLORIZATIONCOLORCHANGED | WM_SETTINGCHANGE => {
                self.configure(self.settings.clone())
            }
            m if m == self.tray.taskbar_message() => self.tray.restore(),
            WM_COPYDATA => unsafe {
                let name = tray::receive(msg, wp, lp)?;
                if name == ":settings:" {
                    self.open_settings();
                    return Some(LRESULT(1));
                }
                self.show(if name == ":new-group:" {
                    new_group()
                } else if name.is_empty() {
                    Show::Library
                } else {
                    Show::OpenGroup(name)
                });
                return Some(LRESULT(1));
            },
            ACTIVATE => unsafe {
                if self.shown && wp.0 == self.view.page.version as usize {
                    let _ = SetForegroundWindow(self.hwnd);
                    let _ = SetFocus(Some(if self.view.edit() {
                        self.edit.hwnd
                    } else {
                        self.hwnd
                    }));
                    // Explorer may keep the foreground after a desktop click. In
                    // that case there will be no WA_INACTIVE on the next click.
                    if GetForegroundWindow() == self.hwnd {
                        if !self.demo && self.view.kind() == "group" {
                            self.request(Command::Activated {
                                version: self.view.page.version,
                                popup: self.hwnd.0 as usize,
                            });
                        }
                    } else if self.settings.close_outside {
                        SetTimer(Some(self.hwnd), OUTSIDE, 25, None);
                    }
                }
                return Some(LRESULT(0));
            },
            WM_ACTIVATE if wp.0 as u16 == 0 && self.shown && self.settings.close_outside => {
                self.dismiss()
            }
            WM_TIMER if wp.0 == OUTSIDE => unsafe {
                if !self.shown || !self.settings.close_outside || GetForegroundWindow() == self.hwnd
                {
                    let _ = KillTimer(Some(self.hwnd), OUTSIDE);
                } else if [VK_LBUTTON, VK_RBUTTON]
                    .iter()
                    .any(|key| GetAsyncKeyState(key.0 as i32) < 0)
                {
                    let mut cursor = POINT::default();
                    if GetCursorPos(&mut cursor).is_ok()
                        && GetAncestor(WindowFromPoint(cursor), GA_ROOT) != self.hwnd
                    {
                        self.dismiss();
                    }
                }
                return Some(LRESULT(0));
            },
            WM_CLOSE => self.dismiss(),
            WM_DPICHANGED | WM_DISPLAYCHANGE if self.shown => self.position(self.anchor),
            WM_TIMER if wp.0 == FRAME => {
                if self.view.tick(now) {
                    self.icons();
                }
                if self.settings.long_press
                    && self.view.mode == Mode::Browse
                    && self.view.can_reorder()
                    && self.view.drag.is_none()
                    && !self.view.busy
                    && self.view.press.is_some_and(|p| {
                        matches!(p.hit, Some(Hit::Item(_)))
                            && now.duration_since(p.began) > Duration::from_millis(510)
                            && (p.now.0 - p.start.0).hypot(p.now.1 - p.start.1) <= 5.
                    })
                {
                    self.begin_edit(Mode::Rename);
                }
            }
            WM_COMMAND
                if lp.0 == self.edit.hwnd.0 as isize
                    && wp.0 >> 16 == EN_CHANGE as usize
                    && self.view.mode == Mode::Find =>
            {
                self.search(self.edit.text());
            }
            WM_CONTEXTMENU if self.shown && !self.view.busy => {
                let mut point = POINT {
                    x: lp.0 as i16 as i32,
                    y: (lp.0 >> 16) as i16 as i32,
                };
                if lp.0 == -1 {
                    unsafe {
                        let _ = GetCursorPos(&mut point);
                    }
                }
                let mut client = point;
                unsafe {
                    let _ = ScreenToClient(self.hwnd, &mut client);
                }
                let at = (
                    (client.x - self.offset().0) as f32 / self.scale,
                    (client.y - self.offset().1) as f32 / self.scale,
                );
                let item = match self.view.hit(at, now) {
                    Some(Hit::Item(i)) => Some(i),
                    _ => None,
                };
                self.menu(point, item);
            }
            WM_MOUSEWHEEL
                if self.settings.wheel && !self.view.busy && self.view.press.is_none() =>
            {
                // A precision touchpad sends many sub-notch deltas per gesture.
                self.wheel += (wp.0 >> 16) as i16 as i32;
                if self.wheel.abs() >= WHEEL_DELTA as i32 {
                    self.turn(-self.wheel.signum());
                    self.wheel %= WHEEL_DELTA as i32;
                }
            }
            WM_MOUSEMOVE if !self.view.busy => {
                let previous = self.view.hover;
                self.view.motion(pt, now);
                if previous == self.view.hover && self.view.drag.is_none() {
                    return Some(LRESULT(0));
                }
                if previous.is_none() {
                    let mut track = TRACKMOUSEEVENT {
                        cbSize: size_of::<TRACKMOUSEEVENT>() as _,
                        dwFlags: TME_LEAVE,
                        hwndTrack: self.hwnd,
                        ..Default::default()
                    };
                    unsafe {
                        let _ = TrackMouseEvent(&mut track);
                    }
                }
            }
            0x02a3 => self.view.hover = None, // WM_MOUSELEAVE
            WM_LBUTTONDOWN if !self.view.busy => {
                self.view.start(pt, now);
                unsafe {
                    SetCapture(self.hwnd);
                }
            }
            WM_LBUTTONUP if self.view.press.is_some() => {
                self.view.motion(pt, now);
                let action = self.view.release(pt, now);
                unsafe {
                    let _ = ReleaseCapture();
                }
                match action {
                    Some(Release::Click(hit)) => self.activate(hit),
                    Some(Release::Turn(dir)) => self.turn(dir),
                    Some(Release::Reorder(from, to)) => self.act("reorder", vec![from, to]),
                    Some(Release::Extract(i)) => self.act("extract", vec![i]),
                    Some(Release::Pair(to, from)) => self.act("select", vec![to, from]),
                    None => self.icons(),
                }
            }
            WM_CAPTURECHANGED | WM_CANCELMODE if self.view.press.is_some() => self.cancel_press(),
            _ => return None,
        }
        self.redraw();
        Some(LRESULT(0))
    }
}

#[test]
#[ignore = "requires a Windows 11 hardware compositor and an interactive desktop"]
fn glass_renderer_switch_and_resize() {
    unsafe {
        OleInitialize(None).unwrap();
        let mut app = create_app(true).unwrap();
        let hwnd = app.hwnd;
        for (theme, transparency, blur, size) in [
            (0, 58, 22, 1),
            (settings::GLASS, 58, 22, 1),
            (settings::GLASS, 100, 0, 1),
            (settings::GLASS, 80, 60, 2),
            (settings::GLASS, 0, 60, 2),
            (settings::GLASS, 58, 22, 0),
            (4, 58, 22, 1),
            (settings::GLASS, 58, 22, 1),
        ]
        .into_iter()
        .chain(
            (0..settings::THEMES.len())
                .flat_map(|theme| [(theme, 0, 60, 1), (theme, 70, 6, 1), (theme, 100, 0, 1)]),
        ) {
            let prefs = Settings {
                theme,
                transparency,
                blur,
                size,
                border_enabled: transparency != 0,
                border_color: (transparency == 70).then_some(0x2299ff),
                ..Settings::default()
            };
            let expected = transparency != 0;
            app.configure(prefs);
            app.position(None);
            app.renderer
                .draw(&app.view.scene(Instant::now()), app.scale)
                .unwrap();
            assert_eq!(app.renderer.glass_active(), expected);
        }
        app.view.reduced = false;
        for x in [60, 800] {
            let tile = crate::watch::TileBounds {
                center: (x, 300),
                extra: (0, 0),
                side: 48,
                width: 76,
            };
            app.engine
                .control
                .tiles
                .lock()
                .unwrap()
                .insert("test".into(), tile);
            app.position(Some(tile.center));
            app.renderer
                .draw(&app.view.scene(Instant::now()), app.scale)
                .unwrap();
            let span = app.renderer.span.unwrap();
            let mut bounds = RECT::default();
            GetWindowRect(hwnd, &mut bounds).unwrap();
            let (ix, iy, n, _) = span.icon;
            let (ox, oy) = span.offset;
            assert_eq!(
                (bounds.left + ox + ix + n / 2, bounds.top + oy + iy + n / 2),
                tile.center
            );
            app.region(true);
            assert!(app.renderer.transition(app.pivot, true, true));
            app.region(false);
            let region = CreateRectRgn(0, 0, 0, 0);
            GetWindowRgn(hwnd, region);
            assert!(!PtInRegion(region, ox + ix + n / 2, oy + iy + n / 2).as_bool());
            assert!(PtInRegion(region, ox + span.panel.0 / 2, oy + span.panel.1 / 2).as_bool());
            let _ = DeleteObject(region.into());
        }
        assert!(app.renderer.transition(app.pivot, true, true));
        app.shown = true;
        app.dismiss();
        assert!(app.closing.is_some());
        app.reveal();
        app.message(WM_TIMER, WPARAM(HIDE_POPUP), LPARAM(0));
        assert!(app.shown && app.closing.is_none());
        app.dismiss();
        app.closing = Some(Instant::now());
        app.message(WM_TIMER, WPARAM(HIDE_POPUP), LPARAM(0));
        assert!(!app.shown && app.closing.is_none());
        assert!(!app.renderer.is_visible());
        app.reveal();
        assert!(app.renderer.is_visible());
        app.dismiss();
        app.hide_now();
        assert!(!app.renderer.is_visible());
        app.view.reduced = true;
        app.reveal();
        app.dismiss();
        assert!(app.closing.is_none());
        drop(app);
        let _ = DestroyWindow(hwnd);
        OleUninitialize();
    }
}

// Start at dispatch to the session worker, following normal Direct2D startup.
// No mouse input or live desktop files. This opt-in test shows the sample popup.
#[test]
#[ignore = "shows a native demo group twice and measures first paint and composition"]
fn benchmark_popup_frame() {
    use windows::Win32::Graphics::Dwm::DwmFlush;
    unsafe {
        OleInitialize(None).unwrap();
        let mut app = create_app(true).unwrap();
        let hwnd = app.hwnd;
        app.renderer
            .draw(&app.view.scene(Instant::now()), 1.)
            .unwrap();
        APP.with(|cell| cell.replace(Some(app)));
        let _ = SetTimer(Some(hwnd), 99, 200, None);
        for round in 1..=2 {
            let start = Instant::now();
            with_app(|app| app.show(Show::OpenGroup("งานของฉัน".into()))).unwrap();
            let mut first = None;
            let mut msg = MSG::default();
            loop {
                assert!(
                    start.elapsed() < Duration::from_secs(5),
                    "timeout on demo popup"
                );
                assert!(GetMessageW(&mut msg, None, 0, 0).0 > 0);
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
                let (shown, ready) = with_app(|app| {
                    (
                        app.shown && app.view.kind() == "group",
                        app.view.current().iter().all(|&i| {
                            app.view.page.items[i].is_dir || app.renderer.has_fresh_icon(i)
                        }),
                    )
                })
                .unwrap();
                if !shown {
                    continue;
                }
                if first.is_none() {
                    let elapsed = start.elapsed();
                    DwmFlush().unwrap();
                    eprintln!(
                        "open {round}: first paint {elapsed:?}, DWM flush {:?}",
                        start.elapsed()
                    );
                    first = Some(elapsed);
                }
                if ready {
                    let _ = UpdateWindow(hwnd);
                    eprintln!(
                        "open {round}: icons revalidated and painted {:?}",
                        start.elapsed()
                    );
                    break;
                }
            }
            with_app(|app| app.dismiss()).unwrap();
            DwmFlush().unwrap();
        }
        let _ = KillTimer(Some(hwnd), 99);
        APP.with(|cell| cell.take());
        let _ = DestroyWindow(hwnd);
        OleUninitialize();
    }
}
