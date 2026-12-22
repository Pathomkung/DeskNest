//! Settings surface. The same rectangles drive pointer and keyboard hit testing.
use crate::settings::{Palette, Settings, GLASS, THEMES};
use windows::{
    core::{w, Result},
    Win32::{
        Foundation::{D2DERR_RECREATE_TARGET, HWND, RECT},
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
        },
        UI::{
            HiDpi::GetDpiForWindow, Input::KeyboardAndMouse::*, WindowsAndMessaging::GetClientRect,
        },
    },
};
use windows_numerics::Vector2;

const BG: u32 = 0x202020;
const CARD: u32 = 0x2b2b2b;
const WHITE: u32 = 0xf7f7f8;
const MUTED: u32 = 0xbebec3;
const CYAN: u32 = 0x42e0e4;
const BLACK: u32 = 0x101516;
const COLUMNS: usize = 6;
mod guide;
pub(crate) mod updates;
const GUIDE: usize = 5;
const PAGES: [(&str, &str, &str, u32); 7] = [
    (
        "ทั่วไป",
        "เลือกสิ่งที่ให้ DeskNest ทำเมื่อเปิดโปรแกรมและใช้งาน Desktop",
        "\u{e713}",
        0xa6b3c3,
    ),
    (
        "รูปลักษณ์",
        "ปรับธีมไอคอนกลุ่มบน Desktop และหน้าต่างกลุ่ม",
        "\u{e790}",
        0xe884ff,
    ),
    (
        "การทำงาน",
        "ตั้งค่าการลาก การกดค้าง และการเปลี่ยนหน้า",
        "\u{e7c9}",
        0xffb65a,
    ),
    (
        "หน้าต่างกลุ่ม",
        "ปรับขนาด มุม สีขอบ และภาพเคลื่อนไหว",
        "\u{e8a7}",
        0xb38cff,
    ),
    (
        "แป้นพิมพ์ลัด",
        "ใช้คำสั่งเหล่านี้เมื่อหน้าต่างกลุ่มเปิดอยู่",
        "\u{e765}",
        0x56c1ff,
    ),
    (
        "วิธีใช้งาน",
        "จัดกลุ่มบน Desktop ใน 3 ขั้นตอน",
        "\u{e897}",
        0x62d9ed,
    ),
    (
        "ข้อมูลและเกี่ยวกับ",
        "ข้อมูลโปรแกรมและการคืนค่าเริ่มต้น",
        "\u{e946}",
        0x71ddad,
    ),
];
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    Github,
    Check,
    None,
    Save,
    PickBorder,
    Reset,
    Library,
    Close,
}
#[derive(Debug, Clone, Copy, PartialEq)]
enum Slider {
    DesktopCorner,
    DesktopIcons,
    PopupIcons,
    Transparency,
    Blur,
}
impl Slider {
    fn minimum(self) -> u8 {
        match self {
            Self::DesktopIcons => 60,
            Self::PopupIcons => 65,
            _ => 0,
        }
    }
    fn fraction(self, value: u8) -> f32 {
        f32::from(value.saturating_sub(self.minimum())) / f32::from(self.max() - self.minimum())
    }
    fn max(self) -> u8 {
        match self {
            Self::DesktopCorner => 32,
            Self::DesktopIcons => 150,
            Self::PopupIcons => 115,
            Self::Transparency => 100,
            Self::Blur => 60,
        }
    }
    fn value(self, s: &Settings) -> u8 {
        match self {
            Self::DesktopCorner => s.desktop_corner,
            Self::DesktopIcons => s.desktop_icons,
            Self::PopupIcons => s.popup_icons,
            Self::Transparency => s.transparency,
            Self::Blur => s.blur,
        }
    }
    fn set(self, s: &mut Settings, value: u8) -> Action {
        let value = value.clamp(self.minimum(), self.max());
        if value == self.value(s) {
            return Action::None;
        }
        match self {
            Self::DesktopCorner => s.desktop_corner = value,
            Self::DesktopIcons => s.desktop_icons = value,
            Self::PopupIcons => s.popup_icons = value,
            Self::Transparency => s.transparency = value,
            Self::Blur => s.blur = value,
        }
        Action::Save
    }
    fn key(self, key: VIRTUAL_KEY, shift: bool, s: &mut Settings) -> Option<Action> {
        let step = if shift { 5 } else { 1 };
        let value = match key {
            VK_HOME => 0,
            VK_END => self.max(),
            VK_RIGHT | VK_UP => self.value(s).saturating_add(step),
            VK_LEFT | VK_DOWN => self.value(s).saturating_sub(step),
            _ => return None,
        };
        Some(self.set(s, value))
    }
}

// Drag values live only in the preview until mouse-up. Cancelling capture
// or losing focus discards this state without modifying saved settings.
#[derive(Clone, Copy)]
struct Drag {
    slider: Slider,
    track: Area,
    offset: f32,
    value: u8,
}
impl Drag {
    fn begin(slider: Slider, track: Area, x: f32, prefs: &Settings) -> Self {
        let value = slider.value(prefs);
        let knob = track.0 + track.2 * slider.fraction(value);
        let offset = if (x - knob).abs() <= 8. { x - knob } else { 0. };
        let mut drag = Self {
            slider,
            track,
            offset,
            value,
        };
        drag.update(x);
        drag
    }
    fn update(&mut self, x: f32) -> bool {
        let fraction = if x <= self.track.0 {
            0.
        } else if x >= self.track.0 + self.track.2 {
            1.
        } else {
            ((x - self.offset - self.track.0) / self.track.2).clamp(0., 1.)
        };
        let next = self.slider.minimum()
            + (fraction * f32::from(self.slider.max() - self.slider.minimum())).round() as u8;
        let changed = next != self.value;
        self.value = next;
        changed
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Hit {
    Playback,
    Language(usize),
    Github,
    Check,
    AutoUpdate,
    Tab(usize),
    Theme(usize),
    Slider(Slider),
    Size(usize),
    Corner(usize),
    GroupName(usize),
    Accent,
    Border,
    AutoBorder,
    PickBorder,
    Labels,
    Animation,
    Wheel,
    Hold,
    Extract,
    Confirm,
    Pause,
    Outside,
    Click,
    Start,
    Library,
    Reset,
}
impl Hit {
    fn toggle(self, s: &mut Settings) -> Option<&mut bool> {
        Some(match self {
            Self::Border => &mut s.border_enabled,
            Self::Accent => &mut s.system_accent,
            Self::Labels => &mut s.labels,
            Self::Animation => &mut s.animation,
            Self::Wheel => &mut s.wheel,
            Self::Hold => &mut s.long_press,
            Self::Extract => &mut s.drag_out,
            Self::Confirm => &mut s.confirm_drop,
            Self::Pause => &mut s.paused,
            Self::AutoUpdate => &mut s.auto_update,
            Self::Outside => &mut s.close_outside,
            Self::Click => &mut s.single_click,
            Self::Start => &mut s.show_library,
            _ => return None,
        })
    }
    fn run(self, s: &mut Settings, tab: &mut usize) -> Action {
        match self {
            Self::Tab(i) => {
                *tab = i;
                return Action::None;
            }
            Self::AutoBorder => {
                s.border_enabled = true;
                s.border_color = None;
            }
            Self::PickBorder => return Action::PickBorder,
            Self::Theme(i) => s.theme = i,
            Self::Language(i) => s.language = i,
            Self::Github => return Action::Github,
            Self::Check => return Action::Check,
            Self::Slider(_) => return Action::None,
            Self::Size(i) => s.size = i,
            Self::Corner(i) => s.radius = i,
            Self::GroupName(i) => s.group_name = crate::settings::GroupName::from_index(i as u8),
            Self::Library => return Action::Library,
            Self::Reset => return Action::Reset,
            _ => {
                if let Some(v) = self.toggle(s) {
                    *v = !*v
                }
            }
        }
        Action::Save
    }
}
fn rgb(v: u32, a: f32) -> D2D1_COLOR_F {
    D2D1_COLOR_F {
        r: ((v >> 16) & 255) as f32 / 255.,
        g: ((v >> 8) & 255) as f32 / 255.,
        b: (v & 255) as f32 / 255.,
        a,
    }
}
fn p(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
#[derive(Clone, Copy)]
struct Area(f32, f32, f32, f32);
impl Area {
    fn rect(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.0,
            top: self.1,
            right: self.0 + self.2,
            bottom: self.1 + self.3,
        }
    }
    fn round(self, r: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT {
            rect: self.rect(),
            radiusX: r,
            radiusY: r,
        }
    }
    fn inset(self, d: f32) -> Self {
        Self(self.0 + d, self.1 + d, self.2 - 2. * d, self.3 - 2. * d)
    }
    fn contains(self, x: f32, y: f32) -> bool {
        x >= self.0 && x < self.0 + self.2 && y >= self.1 && y < self.1 + self.3
    }
}
#[derive(Clone, Copy)]
#[repr(usize)]
enum Font {
    Title,
    Body,
    Strong,
    Hint,
    Tile,
    Mini,
    Icon,
    Mark,
    Instruction,
    Status,
}
struct Surface {
    guide: Option<guide::Guide>,
    target: ID2D1HwndRenderTarget,
    solid: ID2D1SolidColorBrush,
}
impl Surface {
    fn new(factory: &ID2D1Factory, hwnd: HWND, size: D2D_SIZE_U) -> Result<Self> {
        unsafe {
            let desc = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                hwnd,
                pixelSize: size,
                presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
            };
            let target = factory
                .CreateHwndRenderTarget(&Default::default(), &desc)
                .or_else(|_| {
                    factory.CreateHwndRenderTarget(
                        &D2D1_RENDER_TARGET_PROPERTIES {
                            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                            ..Default::default()
                        },
                        &desc,
                    )
                })?;
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let solid = target.CreateSolidColorBrush(&rgb(WHITE, 1.), None)?;
            Ok(Self {
                target,
                solid,
                guide: None,
            })
        }
    }
    fn brush(&self, c: u32, a: f32) -> &ID2D1SolidColorBrush {
        unsafe { self.solid.SetColor(&rgb(c, a)) }
        &self.solid
    }
}
struct Layout {
    scale: f32,
    height: f32,
    left: f32,
    width: f32,
    limit: f32,
}
impl Layout {
    fn new(w: f32, h: f32, dpi: u32, tab: usize) -> Self {
        let native = dpi.max(48) as f32 / 96.;
        // Size text in DIPs, grow with large windows, and keep enough width
        // for the border controls when the sidebar collapses.
        let scale = native
            .max((w / 1130.).min(h / 666.).min(native * 1.5))
            .min(w / 704.)
            .min(h / 384.)
            .max(0.05);
        let (width, height) = (w / scale, h / scale);
        let (left, right) = if width < 900. {
            (76., 16.)
        } else {
            (246., 34.)
        };
        let bottom = [608., 712., 530., 728., 631., 618., 623.][tab];
        Self {
            scale,
            height,
            left,
            width: width - left - right,
            limit: (bottom + 16. - height).max(0.),
        }
    }
}

pub struct Ui {
    preview_tile: Option<Area>,
    playing: bool,
    advance: bool,
    scroll: f32,
    limit: f32,
    viewport: f32,
    last_tab: usize,
    hwnd: HWND,
    demo: bool,
    factory: ID2D1Factory,
    surface: Option<Surface>,
    fonts: Vec<IDWriteTextFormat>,
    scale: f32,
    tab: usize,
    targets: Vec<(Hit, Area)>,
    preview_hover: bool,
    hover: Option<Hit>,
    focus: Option<Hit>,
    drag: Option<Drag>,
}
impl Ui {
    pub fn new(hwnd: HWND, demo: bool) -> Result<Self> {
        unsafe {
            let factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let text: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut fonts = Vec::new();
            for (size, bold, icons) in [
                (29., true, false),
                (15., false, false),
                (15.5, true, false),
                (13.5, false, false),
                (12., true, false),
                (10.5, false, false),
                (17., false, true),
                (13., false, true),
                (13.5, false, false),
                (21., true, false),
            ] {
                let f = text.CreateTextFormat(
                    if icons {
                        w!("Segoe MDL2 Assets")
                    } else {
                        w!("Segoe UI")
                    },
                    None,
                    if bold {
                        DWRITE_FONT_WEIGHT_SEMI_BOLD
                    } else {
                        DWRITE_FONT_WEIGHT_NORMAL
                    },
                    DWRITE_FONT_STYLE_NORMAL,
                    DWRITE_FONT_STRETCH_NORMAL,
                    size,
                    w!("th-TH"),
                )?;
                f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                f.SetWordWrapping(if fonts.len() == Font::Instruction as usize {
                    DWRITE_WORD_WRAPPING_WRAP
                } else {
                    DWRITE_WORD_WRAPPING_NO_WRAP
                })?;
                fonts.push(f);
            }
            Ok(Self {
                hwnd,
                demo,
                factory,
                surface: None,
                fonts,
                scale: 1.,
                playing: false,
                advance: false,
                scroll: 0.,
                limit: 0.,
                viewport: 0.,
                preview_tile: None,
                last_tab: 1,
                tab: 1,
                targets: Vec::new(),
                preview_hover: false,
                hover: None,
                focus: None,
                drag: None,
            })
        }
    }
    pub fn draw(&mut self, prefs: &Settings) -> Result<()> {
        let mut preview;
        let prefs = if let Some(drag) = self.drag {
            preview = prefs.clone();
            drag.slider.set(&mut preview, drag.value);
            &preview
        } else {
            prefs
        };
        let mut r = RECT::default();
        unsafe {
            GetClientRect(self.hwnd, &mut r)?;
        }
        if r.right <= 0 || r.bottom <= 0 {
            return Ok(());
        }
        let size = D2D_SIZE_U {
            width: r.right as u32,
            height: r.bottom as u32,
        };
        let layout = Layout::new(
            r.right as f32,
            r.bottom as f32,
            unsafe { GetDpiForWindow(self.hwnd) },
            self.tab,
        );
        self.scale = layout.scale;
        if self.tab != self.last_tab {
            self.scroll = 0.;
            self.last_tab = self.tab;
            self.playing = self.tab == GUIDE && prefs.animation && guide::motion_enabled();
            self.advance = false;
        }
        self.limit = layout.limit;
        self.viewport = layout.height;
        self.scroll = self.scroll.min(self.limit);
        self.preview_tile = Some(preview_tile(
            layout.left + layout.width * 0.5 - 136.,
            self.scroll,
        ));
        for _ in 0..2 {
            if self.surface.is_none() {
                self.surface = Some(Surface::new(&self.factory, self.hwnd, size)?);
            }
            let surface = self.surface.as_mut().unwrap();
            if self.tab == GUIDE {
                if surface.guide.is_none() {
                    surface.guide = Some(guide::Guide::new(&surface.target)?);
                } else if self.advance && self.playing {
                    if let Some(g) = &mut surface.guide {
                        g.tick(&surface.target)?;
                    }
                }
                self.advance = false;
            } else {
                surface.guide = None;
            }
            let target = &surface.target;
            self.targets.clear();
            let result = unsafe {
                if target.GetPixelSize() != size {
                    target.Resize(&size)?;
                }
                target.SetDpi(self.scale * 96., self.scale * 96.);
                target.BeginDraw();
                target.Clear(Some(&rgb(BG, 1.)));
                let mut frame = Frame {
                    playing: self.playing,
                    surface,
                    fonts: &self.fonts,
                    targets: &mut self.targets,
                    preview_hover: self.preview_hover,
                    hover: self.hover,
                    focus: self.focus,
                    x: layout.left,
                    width: layout.width,
                };
                frame.draw(prefs, self.tab, &layout, self.scroll, self.demo);
                target.EndDraw(None, None)
            };
            match result {
                Err(e) if e.code() == D2DERR_RECREATE_TARGET => self.surface = None,
                other => return other,
            }
        }
        Err(D2DERR_RECREATE_TARGET.into())
    }
    pub fn scroll(&mut self, delta: f32) -> bool {
        if self.drag.is_some() {
            return false;
        }
        let next = (self.scroll + delta).clamp(0., self.limit);
        if next == self.scroll {
            return false;
        }
        self.scroll = next;
        self.hover = None;
        true
    }
    fn focus_index(&mut self, index: usize) {
        let (hit, area) = self.targets[index];
        self.focus = Some(hit);
        if !matches!(hit, Hit::Tab(_)) {
            if area.1 < 8. {
                self.scroll(area.1 - 8.);
            } else if area.1 + area.3 > self.viewport - 8. {
                self.scroll(area.1 + area.3 - self.viewport + 8.);
            }
        }
    }
    fn at(&self, x: i32, y: i32) -> Option<Hit> {
        self.targets
            .iter()
            .find(|(_, a)| a.contains(x as f32 / self.scale, y as f32 / self.scale))
            .map(|&(h, _)| h)
    }
    pub fn pointer(&mut self, x: i32, y: i32) -> bool {
        if let Some(drag) = &mut self.drag {
            return drag.update(x as f32 / self.scale);
        }
        let at = self.at(x, y);
        let preview_hover = matches!(self.tab, 1 | 3)
            && self
                .preview_tile
                .is_some_and(|area| area.contains(x as f32 / self.scale, y as f32 / self.scale));
        let changed = self.hover != at || self.preview_hover != preview_hover;
        self.preview_hover = preview_hover;
        self.hover = at;
        changed
    }
    pub fn begin_drag(&mut self, x: i32, y: i32, prefs: &Settings) -> bool {
        let (x, y) = (x as f32 / self.scale, y as f32 / self.scale);
        let Some(&(Hit::Slider(slider), area)) =
            self.targets.iter().find(|(_, a)| a.contains(x, y))
        else {
            return false;
        };
        self.focus = Some(Hit::Slider(slider));
        self.hover = self.focus;
        self.drag = Some(Drag::begin(slider, area.inset(10.), x, prefs));
        true
    }
    pub fn icon_preview(&self) -> (Option<u8>, Option<u8>) {
        match self.drag {
            Some(d) if d.slider == Slider::DesktopIcons => (Some(d.value), None),
            Some(d) if d.slider == Slider::PopupIcons => (None, Some(d.value)),
            _ => (None, None),
        }
    }
    pub fn dragging(&self) -> bool {
        self.drag.is_some()
    }
    pub fn cancel_drag(&mut self) -> bool {
        if self.drag.take().is_some() {
            self.hover = None;
            return true;
        }
        false
    }
    pub fn release_drag(&mut self, x: i32, y: i32, prefs: &mut Settings) -> Action {
        let Some(mut drag) = self.drag.take() else {
            return Action::None;
        };
        drag.update(x as f32 / self.scale);
        self.hover = self.at(x, y);
        drag.slider.set(prefs, drag.value)
    }
    pub fn playing(&self) -> bool {
        self.tab == GUIDE && self.playing
    }
    pub fn tick(&mut self) {
        self.advance = true;
    }
    fn activate(&mut self, hit: Hit, prefs: &mut Settings) -> Action {
        if hit == Hit::Playback {
            self.playing = !self.playing;
            return Action::None;
        }
        hit.run(prefs, &mut self.tab)
    }
    pub fn click(&mut self, x: i32, y: i32, prefs: &mut Settings) -> Action {
        self.focus = None;
        if let Some(h) = self.at(x, y) {
            self.activate(h, prefs)
        } else {
            Action::None
        }
    }
    pub fn key(&mut self, key: u16, shift: bool, prefs: &mut Settings) -> Action {
        let k = VIRTUAL_KEY(key);
        if k == VK_ESCAPE {
            return Action::Close;
        }
        if self.targets.is_empty() || self.drag.is_some() {
            return Action::None;
        }
        let focus = self.focus.unwrap_or(Hit::Tab(self.tab));
        if let Hit::Slider(slider) = focus {
            if let Some(action) = slider.key(k, shift, prefs) {
                return action;
            }
        }
        let idx = self
            .targets
            .iter()
            .position(|&(hit, _)| hit == focus)
            .unwrap_or(0);
        let total = self.targets.len();
        let step = match k {
            VK_RETURN | VK_SPACE => return self.activate(focus, prefs),
            VK_HOME => {
                self.focus_index(0);
                self.scroll = 0.;
                return Action::None;
            }
            VK_END => {
                self.focus_index(total - 1);
                self.scroll = self.limit;
                return Action::None;
            }
            VK_UP | VK_DOWN if matches!(focus, Hit::Tab(_)) => {
                self.tab = (self.tab + if k == VK_UP { PAGES.len() - 1 } else { 1 }) % PAGES.len();
                self.focus = Some(Hit::Tab(self.tab));
                return Action::None;
            }
            VK_UP if matches!(focus, Hit::Theme(_)) => -(COLUMNS as i32),
            VK_DOWN if matches!(focus, Hit::Theme(_)) => COLUMNS as i32,
            VK_LEFT | VK_UP => -1,
            VK_RIGHT | VK_DOWN => 1,
            VK_TAB => {
                if shift {
                    -1
                } else {
                    1
                }
            }
            _ => return Action::None,
        };
        self.focus_index((idx as i32 + step).rem_euclid(total as i32) as usize);
        Action::None
    }
}

struct Frame<'a> {
    playing: bool,
    surface: &'a Surface,
    fonts: &'a [IDWriteTextFormat],
    targets: &'a mut Vec<(Hit, Area)>,
    preview_hover: bool,
    hover: Option<Hit>,
    focus: Option<Hit>,
    x: f32,
    width: f32,
}
fn preview_tile(gx: f32, scroll: f32) -> Area {
    Area(gx - 22., 131. - scroll, 44., 44.)
}
impl Frame<'_> {
    fn fill(&self, a: Area, r: f32, c: u32) {
        unsafe {
            self.surface
                .target
                .FillRoundedRectangle(&a.round(r), self.surface.brush(c, 1.));
        }
    }
    fn stroke(&self, a: Area, r: f32, c: u32, alpha: f32, thickness: f32) {
        unsafe {
            self.surface.target.DrawRoundedRectangle(
                &a.round(r),
                self.surface.brush(c, alpha),
                thickness,
                None,
            );
        }
    }
    fn dot(&self, x: f32, y: f32, r: f32, c: u32) {
        unsafe {
            self.surface.target.FillEllipse(
                &D2D1_ELLIPSE {
                    point: p(x, y),
                    radiusX: r,
                    radiusY: r,
                },
                self.surface.brush(c, 1.),
            );
        }
    }
    fn shade(&self, a: Area, r: f32, top: u32, bottom: u32) {
        self.tint(a, r, top, bottom, 1.);
    }
    fn tint(&self, a: Area, r: f32, top: u32, bottom: u32, opacity: f32) {
        unsafe {
            let stops = [
                D2D1_GRADIENT_STOP {
                    position: 0.,
                    color: rgb(top, opacity),
                },
                D2D1_GRADIENT_STOP {
                    position: 1.,
                    color: rgb(bottom, opacity),
                },
            ];
            let brush = self
                .surface
                .target
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                .and_then(|stops| {
                    self.surface.target.CreateLinearGradientBrush(
                        &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                            startPoint: p(a.0, a.1),
                            endPoint: p(a.0 + a.2 * 0.35, a.1 + a.3),
                        },
                        None,
                        &stops,
                    )
                });
            if let Ok(brush) = brush {
                self.surface
                    .target
                    .FillRoundedRectangle(&a.round(r), &brush);
            } else {
                self.surface
                    .target
                    .FillRoundedRectangle(&a.round(r), self.surface.brush(top, opacity));
            }
        }
    }
    // Render the same wallpaper twice, once sharp and once through the
    // rounded lens. Widening each edge models the blur without sampling
    // the user's actual screen during a settings adjustment.
    fn wallpaper(&self, bounds: Area, radius: f32, mid: f32, blur: f32) {
        self.fill(bounds, radius, 0x14243a);
        for (x, y, size, color, alpha) in [
            (-280., 224., 117., 0x116c84, 0.86),
            (-215., 260., 94., 0x083455, 0.92),
            (-88., 86., 90., 0x165181, 0.74),
            (-29., 104., 63., 0x6b56d3, 0.95),
            (60., 217., 79., 0x027c95, 0.95),
            (115., 104., 52., 0x1587c2, 0.94),
            (171., 234., 83., 0x8447a6, 0.85),
            (120., 205., 32., 0xeb719a, 0.83),
            (219., 97., 64., 0x484caa, 0.78),
            (294., 194., 98., 0x0b666d, 0.95),
        ] {
            let feather = (0.65 + blur * 1.45).min(size * 1.9);
            let outer = size + feather;
            let inner = ((size - feather) / outer).max(0.);
            let peak = alpha * (size / feather).min(1.);
            let stops = [(inner, peak), ((1. + inner) * 0.5, peak * 0.5), (1., 0.)].map(
                |(position, opacity)| D2D1_GRADIENT_STOP {
                    position,
                    color: rgb(color, opacity),
                },
            );
            let target = &self.surface.target;
            unsafe {
                let brush = target
                    .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)
                    .and_then(|stops| {
                        target.CreateRadialGradientBrush(
                            &D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                                center: p(mid + x, y),
                                gradientOriginOffset: p(0., 0.),
                                radiusX: outer,
                                radiusY: outer,
                            },
                            None,
                            &stops,
                        )
                    });
                if let Ok(brush) = brush {
                    target.FillRoundedRectangle(&bounds.round(radius), &brush);
                }
            }
        }
    }
    fn label(&self, text: &str, style: Font, a: Area, c: u32, center: bool) {
        let s = crate::i18n::tr(text).encode_utf16().collect::<Vec<_>>();
        let font = &self.fonts[style as usize];
        unsafe {
            let _ = font.SetTextAlignment(if center {
                DWRITE_TEXT_ALIGNMENT_CENTER
            } else {
                DWRITE_TEXT_ALIGNMENT_LEADING
            });
            self.surface.target.DrawText(
                &s,
                font,
                &a.rect(),
                self.surface.brush(c, 1.),
                D2D1_DRAW_TEXT_OPTIONS_CLIP,
                DWRITE_MEASURING_MODE_NATURAL,
            );
        }
    }
    fn text(&self, s: &str, style: Font, a: Area, col: u32) {
        self.label(s, style, a, col, false);
    }
    fn center(&self, s: &str, style: Font, a: Area, col: u32) {
        self.label(s, style, a, col, true);
    }
    fn target(&mut self, hit: Hit, a: Area) {
        self.targets.push((hit, a));
        if self.focus == Some(hit) {
            self.stroke(a.inset(-2.), 7., WHITE, 1., 1.5);
        }
    }
    fn card(&self, y: f32, h: f32) -> Area {
        Area(self.x, y, self.width, h)
    }
    fn logo(&self, x: f32, y: f32, size: f32) {
        self.shade(Area(x, y, size, size), size * 0.24, 0x686675, 0x434451);
        self.stroke(Area(x, y, size, size), size * 0.24, WHITE, 0.2, 1.);
        for (i, col) in [0x63acff, 0xef875b, 0x65d3b3, 0xb295ff]
            .into_iter()
            .enumerate()
        {
            let d = size * 0.32;
            self.fill(
                Area(
                    x + size * 0.137 + (i % 2) as f32 * size * 0.405,
                    y + size * 0.137 + (i / 2) as f32 * size * 0.405,
                    d,
                    d,
                ),
                d * 0.28,
                col,
            );
        }
    }
    fn draw(&mut self, s: &Settings, tab: usize, layout: &Layout, scroll: f32, demo: bool) {
        let h = layout.height;
        let rail = layout.left < 100.;
        self.logo(if rail { 18. } else { 24. }, 26., 34.);
        if !rail {
            self.text("DeskNest", Font::Strong, Area(70., 19., 150., 28.), WHITE);
            self.text(
                if demo {
                    "ตั้งค่าโหมดทดลอง"
                } else {
                    "การตั้งค่า"
                },
                Font::Hint,
                Area(70., 41., 145., 22.),
                MUTED,
            );
        }
        for (i, &(name, _, glyph, c)) in PAGES.iter().enumerate() {
            let y = 94. + i as f32 * ((h - 138.) / (PAGES.len() - 1) as f32).min(46.);
            let a = Area(10., y, if rail { 50. } else { 205. }, 40.);
            let hit = Hit::Tab(i);
            if tab == i || self.hover == Some(hit) {
                self.fill(a, 6., if tab == i { 0x303032 } else { 0x29292b });
            }
            if tab == i {
                self.fill(Area(10., y + 10., 3.5, 20.), 2., CYAN);
            }
            self.center(glyph, Font::Icon, Area(20., y, 30., 40.), c);
            if !rail {
                self.text(name, Font::Body, Area(58., y, 150., 40.), WHITE);
            }
            self.target(hit, a);
        }
        if !rail && h > 486. {
            self.fill(Area(24., h - 62., 176., 1.), 0., 0x353536);
            self.text(
                concat!("DeskNest  ", env!("CARGO_PKG_VERSION")),
                Font::Tile,
                Area(25., h - 50., 183., 27.),
                0x99999e,
            );
        }
        if layout.limit > 0. {
            let track = h - 16.;
            let thumb = track * h / (h + layout.limit);
            let y = 8. + (track - thumb) * scroll / layout.limit;
            self.fill(Area(self.x + self.width + 7., y, 4., thumb), 2., 0x76767b);
        }
        let target = &self.surface.target;
        let transform = |dy| unsafe {
            target.SetTransform(&windows_numerics::Matrix3x2 {
                M11: 1.,
                M22: 1.,
                M32: dy,
                ..Default::default()
            })
        };
        transform(-scroll);
        self.text(PAGES[tab].0, Font::Title, self.card(14., 47.), WHITE);
        self.text(PAGES[tab].1, Font::Hint, self.card(56., 26.), MUTED);
        match tab {
            1 => self.appearance(s),
            3 => self.popup(s),
            GUIDE => self.guide(),
            _ => self.details(s, tab),
        }
        transform(0.);
        for (_, area) in &mut self.targets[PAGES.len()..] {
            area.1 -= scroll;
        }
    }
    fn preview_folder(&self, x: f32, y: f32, z: f32, color: u32) {
        self.fill(
            Area(x - 15. * z, y - 15. * z, 30. * z, 30. * z),
            7. * z,
            color,
        );
        self.fill(
            Area(x - 9. * z, y - 6. * z, 8. * z, 6. * z),
            1.8 * z,
            0xffffff,
        );
        self.fill(
            Area(x - 9. * z, y - 4. * z, 18. * z, 11. * z),
            2. * z,
            0xffffff,
        );
    }
    fn preview(&self, s: &Settings) {
        const FOLDERS: [(&str, u32); 3] =
            [("งาน", 0x268cf6), ("รูปภาพ", 0x11b599), ("วิดีโอ", 0xff775c)];
        let palette = s.palette();
        let (x, w) = (self.x, self.width);
        let card = self.card(96., 133.);
        // A small desktop group and its expanded contents, using the live palette.
        let mid = x + w * 0.5;
        self.wallpaper(card, 9., mid, 0.);
        let gx = mid - 136.;
        let icon = s.icon_style();
        let tile = preview_tile(gx, 0.);
        let radius = f32::from(icon.radius) * tile.2 / 256.;
        self.tint(
            tile,
            radius,
            icon.top,
            icon.bottom,
            1. - f32::from(icon.transparency) / 100.,
        );
        self.stroke(
            tile,
            radius,
            icon.ink,
            if s.translucent() { 0.48 } else { 0.28 },
            1.,
        );
        for (i, (_, color)) in FOLDERS.into_iter().enumerate() {
            if let Some((a, b, n)) = crate::shortcut::compact_slot(i, icon.icons) {
                let k = tile.2 / 256.;
                self.preview_folder(
                    tile.0 + (a as f32 + n as f32 / 2.) * k,
                    tile.1 + (b as f32 + n as f32 / 2.) * k,
                    n as f32 * k / 30.,
                    color,
                );
            }
        }
        if s.group_name.visible(self.preview_hover) {
            self.center(
                "โปรเจกต์",
                Font::Tile,
                Area(gx - 55., 175., 110., 25.),
                WHITE,
            );
        }
        for i in 0..4 {
            self.dot(gx + (40. + i as f32 * 9.), 154., 1.5, 0x797980);
        }
        let z = s.zoom();
        let cx = mid + 54.;
        let cy = 162.;
        let panel = Area(cx - 98. * z, cy - 52. * z, 196. * z, 104. * z);
        let curve = s.corner() * 0.45 * z;
        if s.translucent() {
            self.wallpaper(panel, curve, mid, f32::from(s.blur) * z * 0.56);
            self.tint(
                panel,
                curve,
                palette.top,
                palette.bottom,
                1. - f32::from(s.transparency) / 100.,
            );
        } else {
            self.shade(panel, curve, palette.top, palette.bottom);
        }
        if let Some((color, alpha)) = s.border(palette) {
            self.stroke(panel, curve, color, f32::from(alpha) / 255., 1.);
        }
        self.center(
            "โปรเจกต์",
            Font::Tile,
            Area(cx - 66., cy - 49. * z, 132., 23. * z),
            palette.ink,
        );
        for (i, (name, c)) in FOLDERS.into_iter().enumerate() {
            let x = cx + (i as f32 - 1.) * 58. * z;
            let y = cy - if s.labels { 5. * z } else { 0. };
            self.preview_folder(x, y, z * f32::from(s.popup_icons) / 100., c);
            if s.labels {
                self.center(
                    name,
                    Font::Mini,
                    Area(x - 28., y + 16. * z, 56., 19. * z),
                    palette.ink,
                );
            }
        }
        self.dot(cx - 4., cy + 42. * z, 2.5, palette.accent);
        self.dot(
            cx + 5.,
            cy + 42. * z,
            1.9,
            if palette.light { 0x909099 } else { 0x9999a4 },
        );
    }
    fn appearance(&mut self, s: &Settings) {
        self.preview(s);
        let (x, w) = (self.x, self.width);
        self.fill(self.card(243., 190.), 8., CARD);
        self.text("ธีม", Font::Strong, Area(x + 18., 252., 150., 28.), WHITE);
        self.text(
            THEMES[s.theme].name,
            Font::Hint,
            Area(x + 84., 253., 150., 26.),
            MUTED,
        );
        let width = (w - 36. - (COLUMNS - 1) as f32 * 11.) / COLUMNS as f32;
        for (i, &palette) in THEMES.iter().enumerate() {
            let a = Area(
                x + 18. + (i % COLUMNS) as f32 * (width + 11.),
                288. + (i / COLUMNS) as f32 * 69.,
                width,
                58.,
            );
            self.swatch(palette, a, i, s.theme == i);
        }

        self.fill(self.card(445., 72.), 8., CARD);
        self.fill(Area(x + w * 0.5, 458., 1., 46.), 0., 0x454549);
        self.slider(
            Area(x + 18., 452., w * 0.5 - 36., 58.),
            Slider::Transparency,
            s,
        );
        self.slider(
            Area(x + w * 0.5 + 18., 452., w * 0.5 - 36., 58.),
            Slider::Blur,
            s,
        );
        self.segments(
            528.,
            "ชื่อกลุ่มบน Desktop",
            ["แสดงเสมอ", "ซ่อน", "เมื่อชี้เมาส์"],
            s.group_name as usize,
            Hit::GroupName,
        );
        let controls = 596.;
        self.toggle(
            controls,
            54.,
            "ใช้สีเน้นของ Windows",
            "เปลี่ยนสีจุดบอกหน้าและกรอบที่เลือกตามระบบ",
            Hit::Accent,
            s.system_accent,
        );
        self.toggle(
            controls + 62.,
            54.,
            "แสดงชื่อใต้ไอคอน",
            "แสดงชื่อไฟล์และโฟลเดอร์ในกลุ่ม",
            Hit::Labels,
            s.labels,
        );
    }
    fn slider(&mut self, area: Area, slider: Slider, prefs: &Settings) {
        let hit = Hit::Slider(slider);
        let (label, suffix) = match slider {
            Slider::DesktopCorner => ("มุมกลุ่มบน Desktop", "%"),
            Slider::DesktopIcons => ("ไอคอนในกลุ่มบน Desktop", "%"),
            Slider::PopupIcons => ("ไอคอนในหน้าต่างกลุ่ม", "%"),
            Slider::Transparency => ("ความโปร่งใส", "%"),
            Slider::Blur => ("ความเบลอ", " px"),
        };
        let value = slider.value(prefs);
        self.text(
            label,
            Font::Body,
            Area(area.0, area.1, area.2 - 65., 26.),
            WHITE,
        );
        let badge = Area(area.0 + area.2 - 55., area.1 + 2., 55., 23.);
        self.fill(badge, 5., 0x1c353a);
        self.center(&format!("{value}{suffix}"), Font::Tile, badge, CYAN);
        let hitbox = Area(area.0 - 5., area.1 + 27., area.2 + 10., 30.);
        let track = hitbox.inset(10.);
        let y = track.1 + track.3 / 2.;
        let progress = track.2 * slider.fraction(value);
        self.fill(Area(track.0, y - 2., track.2, 4.), 2., 0x656569);
        if progress > 0. {
            self.fill(Area(track.0, y - 2., progress, 4.), 2., CYAN);
        }
        self.dot(track.0 + progress, y + 1., 10., 0x17171b);
        self.dot(track.0 + progress, y, 9., 0x47474d);
        self.dot(
            track.0 + progress,
            y,
            if self.hover == Some(hit) { 7. } else { 5.7 },
            CYAN,
        );
        self.target(hit, hitbox);
    }
    fn swatch(&mut self, p: Palette, a: Area, i: usize, selected: bool) {
        let hit = Hit::Theme(i);
        self.shade(a, 5., p.top, p.bottom);
        if i == GLASS {
            self.dot(a.0 + a.2 * 0.56, a.1 + 23., 21., 0x506397);
            self.dot(a.0 + a.2 * 0.71, a.1 + 37., 17., 0x1692ac);
            self.tint(a, 5., p.top, p.bottom, 0.5);
        }
        self.stroke(
            a,
            5.,
            WHITE,
            if self.hover == Some(hit) { 0.72 } else { 0.12 },
            1.,
        );
        if selected {
            self.stroke(a.inset(-3.), 7., CYAN, 1., 2.);
        }
        self.fill(Area(a.0 + 13., a.1 + 13., a.2 * 0.41, 9.), 5., p.ink);
        self.dot(a.0 + a.2 - 16., a.1 + 17.5, 5., p.accent);
        self.text(
            p.name,
            Font::Tile,
            Area(a.0 + 12., a.1 + 28., a.2 - 20., 25.),
            p.ink,
        );
        if selected {
            self.center(
                "\u{e73e}",
                Font::Mark,
                Area(a.0 + a.2 - 26., a.1 + 29., 20., 23.),
                p.ink,
            );
        }
        self.target(hit, a);
    }
    fn toggle(&mut self, y: f32, h: f32, label: &str, detail: &str, hit: Hit, on: bool) {
        let a = self.card(y, h);
        let (x, w) = (self.x, self.width);
        self.fill(
            a,
            7.,
            if self.hover == Some(hit) {
                0x343434
            } else {
                CARD
            },
        );
        let cy = y + h * 0.5;
        self.text(
            label,
            Font::Body,
            Area(x + 18., cy - 23., w - 140., 26.),
            WHITE,
        );
        self.text(
            detail,
            Font::Hint,
            Area(x + 18., cy - 2., w - 142., 23.),
            MUTED,
        );
        self.switch(cy, on);
        self.target(hit, a);
    }
    fn switch(&self, cy: f32, on: bool) {
        let left = self.x + self.width - 62.;
        self.center(
            if on { "เปิด" } else { "ปิด" },
            Font::Hint,
            Area(left - 47., cy - 14., 40., 28.),
            WHITE,
        );
        let track = Area(left, cy - 10.5, 42., 21.);
        if on {
            self.fill(track, 11., CYAN);
        } else {
            self.fill(track, 11., 0x39393a);
            self.stroke(track, 11., MUTED, 1., 1.);
        }
        self.dot(
            left + if on { 31.5 } else { 10.5 },
            cy,
            6.4,
            if on { BLACK } else { MUTED },
        );
    }
    fn border_controls(&mut self, s: &Settings) {
        let (x, w) = (self.x, self.width);
        let y = 536.;
        let cy = y + 29.;
        self.fill(self.card(y, 58.), 7., CARD);
        self.text("ขอบหน้าต่าง", Font::Body, Area(x + 18., y, 150., 58.), WHITE);
        let right = x + w;
        let buttons = Area(right - 401., y + 9., 265., 40.);
        self.fill(buttons, 7., 0x1e1e20);
        let auto = Area(buttons.0 + 4., y + 13., 100., 32.);
        let pick = Area(buttons.0 + 108., y + 13., 153., 32.);
        for (hit, area, chosen) in [
            (Hit::AutoBorder, auto, s.border_color.is_none()),
            (Hit::PickBorder, pick, s.border_color.is_some()),
        ] {
            if chosen || self.hover == Some(hit) {
                self.fill(area, 5., if chosen { 0x414143 } else { 0x343436 });
            }
            if chosen && s.border_enabled {
                self.fill(
                    Area(area.0 + area.2 * 0.33, area.1 + 30., area.2 * 0.34, 2.),
                    1.,
                    CYAN,
                );
            }
            self.target(hit, area);
        }
        self.center("ตามธีม", Font::Hint, auto, WHITE);
        let label = s.border_color.map_or_else(
            || "เลือกสี…".to_string(),
            |c| format!("#{c:06X}  {}", crate::i18n::tr("แก้ไข…")),
        );
        self.dot(pick.0 + 18., cy, 8., MUTED);
        self.dot(
            pick.0 + 18.,
            cy,
            7.,
            s.border_color.unwrap_or(s.palette().accent),
        );
        self.center(
            &label,
            Font::Hint,
            Area(pick.0 + 28., pick.1, 121., 32.),
            WHITE,
        );
        self.switch(cy, s.border_enabled);
        self.target(Hit::Border, Area(right - 119., y + 6., 105., 46.));
    }
    fn popup(&mut self, s: &Settings) {
        self.preview(s);
        let (x, w) = (self.x, self.width);
        self.fill(self.card(244., 72.), 8., CARD);
        self.fill(Area(x + w * 0.5, 257., 1., 46.), 0., 0x454549);
        self.slider(
            Area(x + 18., 251., w * 0.5 - 36., 58.),
            Slider::DesktopCorner,
            s,
        );
        self.slider(
            Area(x + w * 0.5 + 18., 251., w * 0.5 - 36., 58.),
            Slider::DesktopIcons,
            s,
        );
        self.fill(self.card(323., 72.), 8., CARD);
        self.slider(Area(x + 18., 330., w - 36., 58.), Slider::PopupIcons, s);
        self.segments(402., "ขนาดหน้าต่าง", ["เล็ก", "ปกติ", "ใหญ่"], s.size, Hit::Size);
        self.segments(
            469.,
            "ความโค้งของมุม",
            ["โค้งน้อย", "มาตรฐาน", "โค้งมาก"],
            s.radius,
            Hit::Corner,
        );
        self.border_controls(s);
        self.toggle(
            603.,
            58.,
            "ปิดเมื่อคลิกด้านนอก",
            "ปิดหน้าต่างกลุ่มเมื่อสลับไปทำงานในแอปอื่น",
            Hit::Outside,
            s.close_outside,
        );
        self.toggle(
            670.,
            58.,
            "ภาพเคลื่อนไหว",
            "ขยายและยุบหน้าต่างกลุ่ม เลื่อนหน้า ตามการตั้งค่าของ Windows",
            Hit::Animation,
            s.animation,
        );
    }
    fn segments(
        &mut self,
        y: f32,
        label: &str,
        options: [&str; 3],
        selected: usize,
        hit: fn(usize) -> Hit,
    ) {
        self.fill(self.card(y, 58.), 7., CARD);
        let width = (self.width * 0.57).min(402.);
        self.text(
            label,
            Font::Body,
            Area(self.x + 18., y, self.width - width - 44., 58.),
            WHITE,
        );
        let x = self.x + self.width - 16. - width;
        let step = (width - 8.) / 3.;
        self.fill(Area(x, y + 8., width, 42.), 7., 0x1e1e20);
        for (i, name) in options.into_iter().enumerate() {
            let b = Area(x + 4. + i as f32 * step, y + 12., step, 34.);
            if i == selected || self.hover == Some(hit(i)) {
                self.fill(b, 5., if i == selected { 0x414143 } else { 0x343436 });
            }
            self.center(
                name,
                Font::Hint,
                b,
                if i == selected { WHITE } else { MUTED },
            );
            if i == selected {
                self.fill(
                    Area(b.0 + b.2 * 0.33, b.1 + b.3 - 2., b.2 * 0.34, 2.),
                    1.,
                    CYAN,
                );
            }
            self.target(hit(i), b);
        }
    }
    fn button(&mut self, y: f32, label: &str, desc: &str, caption: &str, hit: Hit) {
        self.fill(self.card(y, 84.), 8., CARD);
        self.text(
            label,
            Font::Strong,
            Area(self.x + 18., y + 14., self.width - 196., 30.),
            WHITE,
        );
        self.text(
            desc,
            Font::Hint,
            Area(self.x + 18., y + 40., self.width - 196., 30.),
            MUTED,
        );
        let a = Area(self.x + self.width - 162., y + 23., 145., 38.);
        self.fill(
            a,
            6.,
            if self.hover == Some(hit) {
                0x49494b
            } else {
                0x3b3b3e
            },
        );
        self.stroke(a, 6., WHITE, 0.13, 1.);
        self.center(caption, Font::Body, a, WHITE);
        self.target(hit, a);
    }
    fn details(&mut self, s: &Settings, tab: usize) {
        let x = self.x;
        let w = self.width;
        match tab {
            0 => {
                self.toggle(
                    96.,
                    80.,
                    "แสดงกลุ่มทั้งหมดเมื่อเปิดโปรแกรม",
                    "หากปิดไว้ โปรแกรมจะเริ่มทำงานในถาดระบบข้างนาฬิกา",
                    Hit::Start,
                    s.show_library,
                );
                self.toggle(
                    188.,
                    80.,
                    "คลิกกลุ่มครั้งเดียวเพื่อเปิด",
                    "ปิดตัวเลือกนี้เพื่อใช้การเปิดโฟลเดอร์แบบปกติของ Windows",
                    Hit::Click,
                    s.single_click,
                );
                self.toggle(
                    280.,
                    80.,
                    "พักการจัดกลุ่มบน Desktop",
                    "หยุดรับคลิกและการลากทับกันจนกว่าจะเปิดใช้ใหม่ ยังเข้ากลุ่มทางถาดระบบได้",
                    Hit::Pause,
                    s.paused,
                );
                self.button(
                    390.,
                    "กลุ่มบน Desktop",
                    "ดูรายการกลุ่มและเลือกไอคอนเพื่อสร้างกลุ่มใหม่",
                    "ดูกลุ่มทั้งหมด",
                    Hit::Library,
                );
                self.fill(self.card(488., 120.), 7., CARD);
                self.text(
                    "ภาษา / Language",
                    Font::Body,
                    Area(self.x + 18., 488., 160., 120.),
                    WHITE,
                );
                let step = (self.width - 196.) / 3.;
                for (i, name) in crate::i18n::LANGUAGES.iter().enumerate() {
                    let hit = Hit::Language(i);
                    let area = Area(
                        self.x + 180. + (i % 3) as f32 * step,
                        500. + (i / 3) as f32 * 50.,
                        step - 5.,
                        45.,
                    );
                    let active = s.language == i;
                    self.fill(
                        area,
                        6.,
                        if active || self.hover == Some(hit) {
                            0x414143
                        } else {
                            0x202022
                        },
                    );
                    self.center(name, Font::Body, area, if active { CYAN } else { WHITE });
                    self.target(hit, area);
                }
            }
            2 => {
                self.toggle(
                    96.,
                    88.,
                    "ถามก่อนย้ายเข้ากลุ่มเดิม",
                    "เมื่อปิดไว้ ให้วางบนกลุ่มที่ระบุได้ชัดเจนเพื่อย้ายทันที",
                    Hit::Confirm,
                    s.confirm_drop,
                );
                self.toggle(
                    196.,
                    88.,
                    "ลากออกเพื่อคืนรายการ",
                    "ปล่อยไฟล์นอกหน้าต่างกลุ่มเพื่อย้ายกลับไปที่ Desktop",
                    Hit::Extract,
                    s.drag_out,
                );
                self.toggle(
                    296.,
                    88.,
                    "กดค้างเพื่อแก้ไขกลุ่ม",
                    "กดที่ไอคอนค้างไว้ครึ่งวินาทีเพื่อเปลี่ยนชื่อหรือนำรายการออก",
                    Hit::Hold,
                    s.long_press,
                );
                self.toggle(
                    396.,
                    88.,
                    "เปลี่ยนหน้าด้วยล้อเมาส์",
                    "เลื่อนขึ้นหรือลงเพื่อดูไอคอนอีกหน้าหนึ่ง",
                    Hit::Wheel,
                    s.wheel,
                );
                self.text(
                    "กด Shift ค้างก่อนเริ่มลากเพื่อใช้การลากของ Windows เฉพาะครั้งนั้น",
                    Font::Hint,
                    Area(x + 6., 503., w - 12., 27.),
                    MUTED,
                );
            }
            4 => {
                for (i, (name, key)) in [
                    ("เปิดการตั้งค่า", "Ctrl + ,"),
                    ("แก้ไขชื่อกลุ่ม", "F2"),
                    ("ค้นหารายการในโฟลเดอร์ปัจจุบัน", "Ctrl + F"),
                    ("เลิกทำการเพิ่มล่าสุด", "Ctrl + Z"),
                    ("เปลี่ยนหน้า", "←   /   →"),
                    ("ย้ายไอคอนที่เลือก", "Alt + ลูกศร"),
                    ("เลื่อนโฟกัสไปยังปุ่มหรือไอคอน", "Tab   /   Shift + Tab"),
                    ("รีเฟรชรายการและรูปไอคอน", "F5"),
                    ("ย้อนกลับจากโฟลเดอร์ย่อย", "Backspace"),
                    ("ยกเลิกการลากหรือปิดหน้าต่าง", "Esc"),
                ]
                .iter()
                .enumerate()
                {
                    let y = 96. + i as f32 * 54.;
                    self.fill(self.card(y, 49.), 6., CARD);
                    self.text(name, Font::Body, Area(x + 18., y, w - 210., 49.), WHITE);
                    let width = (key.chars().count() as f32 * 7.8 + 24.).max(62.);
                    let a = Area(x + w - width - 16., y + 9., width, 31.);
                    self.fill(a, 5., 0x39393b);
                    self.stroke(a, 5., WHITE, 0.11, 1.);
                    self.center(key, Font::Hint, a, WHITE);
                }
            }
            _ => {
                self.fill(self.card(96., 108.), 8., CARD);
                self.logo(x + 22., 120., 60.);
                self.text(
                    concat!("DeskNest  ", env!("CARGO_PKG_VERSION")),
                    Font::Strong,
                    Area(x + 100., 117., w - 125., 29.),
                    WHITE,
                );
                self.text(
                    "GitHub  •  @Pathomkung  ↗",
                    Font::Hint,
                    Area(x + 100., 145., w - 125., 31.),
                    CYAN,
                );
                self.target(Hit::Github, Area(x + 100., 145., 210., 31.));
                self.fill(self.card(218., 115.), 8., CARD);
                self.text(
                    "ข้อมูลของคุณ",
                    Font::Strong,
                    Area(x + 18., 232., w - 40., 28.),
                    WHITE,
                );
                self.text(
                    "แต่ละกลุ่มเป็นโฟลเดอร์จริงบน Desktop ไฟล์จะย้ายตามรายการที่คุณจัดกลุ่ม",
                    Font::Hint,
                    Area(x + 18., 264., w - 36., 24.),
                    MUTED,
                );
                self.text(
                    "การตั้งค่าและลำดับไอคอนเก็บไว้ในบัญชี Windows นี้",
                    Font::Hint,
                    Area(x + 18., 288., w - 36., 24.),
                    MUTED,
                );
                self.button(
                    347.,
                    "คืนค่าเริ่มต้น",
                    "รีเซ็ตเฉพาะการตั้งค่า กลุ่มและไฟล์ของคุณจะยังอยู่ครบ",
                    "คืนค่าเริ่มต้น…",
                    Hit::Reset,
                );
                self.toggle(
                    445.,
                    80.,
                    "อัปเดตอัตโนมัติ",
                    "ตรวจเมื่อเปิดแอปและทุกวัน รีสตาร์ต DeskNest เมื่ออัปเดตสำเร็จ",
                    Hit::AutoUpdate,
                    s.auto_update,
                );
                self.button(
                    539.,
                    "GitHub Releases",
                    "Pathomkung / DeskNest",
                    "ตรวจอัปเดต",
                    Hit::Check,
                );
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn settings_layout_responds_to_window_and_dpi() {
        let normal = Layout::new(956., 662., 96, 0);
        let wide = Layout::new(1340., 662., 96, 0);
        assert_eq!(wide.left, normal.left);
        assert!(wide.width > normal.width + 350.);
        let laptop = Layout::new(1673., 1159., 168, 0);
        assert_eq!(laptop.scale, 1.75);
        assert_eq!(laptop.width, normal.width);
        let compact = Layout::new(720., 425., 96, 1);
        assert!(compact.left < 100. && compact.width >= 610. && compact.limit > 200.);
    }
    #[test]
    #[ignore = "renders isolated hidden settings on attached displays"]
    fn native_settings_monitors() {
        use windows::Win32::UI::WindowsAndMessaging::*;
        unsafe {
            let hwnd = crate::preferences::create(true).unwrap();
            let mut ui = Ui::new(hwnd, true).unwrap();
            let prefs = Settings::default();
            for (work, dpi) in crate::tiles::test_monitors() {
                for (w, h) in [(720, 460), (956, 700), (1340, 700)] {
                    let px = |v: i32| v * dpi as i32 / 96;
                    for _ in 0..2 {
                        SetWindowPos(
                            hwnd,
                            None,
                            work.left + 12,
                            work.top + 12,
                            px(w),
                            px(h),
                            SWP_NOACTIVATE | SWP_NOZORDER,
                        )
                        .unwrap();
                    }
                    assert_eq!(GetDpiForWindow(hwnd), dpi);
                    for tab in 0..PAGES.len() {
                        ui.tab = tab;
                        ui.draw(&prefs).unwrap();
                        assert_eq!(ui.at(px(34), px(110)), Some(Hit::Tab(0)));
                        if tab == GUIDE {
                            let mut local = prefs.clone();
                            let initial = ui.playing();
                            assert_eq!(ui.activate(Hit::Playback, &mut local), Action::None);
                            assert_ne!(ui.playing(), initial);
                            if !ui.playing() {
                                ui.activate(Hit::Playback, &mut local);
                            }
                            for _ in 0..38 {
                                ui.tick();
                                ui.draw(&prefs).unwrap();
                            }
                            assert!(ui.surface.as_ref().unwrap().guide.is_some());
                        } else {
                            assert!(!ui.playing());
                            assert!(ui.surface.as_ref().unwrap().guide.is_none());
                        }
                        if ui.limit > 0. {
                            ui.scroll(1000.);
                            ui.draw(&prefs).unwrap();
                        }
                        if let Some(&(hit, a)) =
                            ui.targets.get(PAGES.len()..).and_then(|v| v.last())
                        {
                            assert!(a.1 + a.3 <= ui.viewport + 1.);
                            assert_eq!(
                                ui.at(
                                    ((a.0 + a.2 / 2.) * ui.scale) as i32,
                                    ((a.1 + a.3 / 2.) * ui.scale) as i32
                                ),
                                Some(hit)
                            );
                        }
                    }
                    eprintln!("Settings {dpi} dpi {w}x{h}, scale {}", ui.scale);
                }
            }
            drop(ui);
            DestroyWindow(hwnd).unwrap();
        }
    }

    #[test]
    fn language_and_update_controls_save_without_changing_the_theme() {
        let mut s = Settings::default();
        let mut tab = 0;
        for i in 0..crate::i18n::LANGUAGES.len() {
            assert_eq!(Hit::Language(i).run(&mut s, &mut tab), Action::Save);
            assert_eq!(s.language, i);
        }
        assert_eq!(Hit::AutoUpdate.run(&mut s, &mut tab), Action::Save);
        assert!(!s.auto_update);
        assert_eq!(Hit::Github.run(&mut s, &mut tab), Action::Github);
        assert_eq!(Hit::Check.run(&mut s, &mut tab), Action::Check);
        assert_eq!(s.theme, Settings::default().theme);
    }
    #[test]
    fn desktop_names_are_independent_of_popup_labels() {
        let mut s: Settings = serde_json::from_str(r#"{"labels":false}"#).unwrap();
        assert!(s.group_name.visible(false));
        for (i, expected) in [[true, true], [false, false], [false, true]]
            .into_iter()
            .enumerate()
        {
            let mut tab = 1;
            assert_eq!(Hit::GroupName(i).run(&mut s, &mut tab), Action::Save);
            let saved: Settings = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
            assert_eq!(
                [false, true].map(|hover| saved.group_name.visible(hover)),
                expected
            );
            assert!(!saved.labels);
        }
    }
    #[test]
    fn icon_controls_cover_their_full_ranges() {
        let mut prefs = Settings::default();
        for slider in [
            Slider::DesktopCorner,
            Slider::DesktopIcons,
            Slider::PopupIcons,
        ] {
            let mut drag = Drag::begin(slider, Area(10., 0., 200., 10.), 10., &prefs);
            assert_eq!(drag.value, slider.minimum());
            assert!(drag.update(210.));
            assert_eq!(drag.value, slider.max());
            assert_eq!(slider.set(&mut prefs, drag.value), Action::Save);
            assert_eq!(slider.value(&prefs), slider.max());
        }
    }
    #[test]
    fn slider_preview_tracks_the_pointer_and_only_commits_on_release() {
        let mut prefs = Settings {
            theme: GLASS,
            ..Settings::default()
        };
        let track = Area(20., 0., 200., 10.);
        let mut drag = Drag::begin(Slider::Transparency, track, 70., &prefs);
        assert_eq!(drag.value, 25);
        assert!(drag.update(-45.));
        assert_eq!(drag.value, 0);
        assert!(drag.update(255.));
        assert_eq!(drag.value, 100);
        assert_eq!(prefs.transparency, 58);
        assert_eq!(drag.slider.set(&mut prefs, drag.value), Action::Save);
        assert_eq!(prefs.transparency, 100);
        let mut blur = Drag::begin(Slider::Blur, track, 120., &prefs);
        assert_eq!(blur.value, 30);
        blur.update(220.);
        assert_eq!(blur.value, 60);
        assert_eq!(prefs.blur, 22);
    }

    #[test]
    fn thumb_pickup_preserves_offset_and_keyboard_clamps_to_both_ranges() {
        let mut prefs = Settings {
            theme: GLASS,
            ..Settings::default()
        };
        let mut drag = Drag::begin(Slider::Transparency, Area(0., 0., 200., 10.), 122., &prefs);
        assert_eq!(drag.value, 58);
        drag.update(124.);
        assert_eq!(drag.value, 59);
        for slider in [Slider::Transparency, Slider::Blur] {
            assert_eq!(slider.key(VK_HOME, false, &mut prefs), Some(Action::Save));
            assert_eq!(slider.key(VK_LEFT, false, &mut prefs), Some(Action::None));
            assert_eq!(slider.key(VK_RIGHT, true, &mut prefs), Some(Action::Save));
            assert_eq!(slider.value(&prefs), 5);
            assert_eq!(slider.key(VK_UP, false, &mut prefs), Some(Action::Save));
            assert_eq!(slider.value(&prefs), 6);
            assert_eq!(slider.key(VK_END, false, &mut prefs), Some(Action::Save));
            assert_eq!(slider.key(VK_UP, false, &mut prefs), Some(Action::None));
            assert_eq!(slider.value(&prefs), slider.max());
            assert_eq!(slider.key(VK_TAB, false, &mut prefs), None);
        }
    }
    #[test]
    fn border_toggle_preserves_color_and_theme_resets_it() {
        let mut s = Settings {
            border_color: Some(0x112233),
            ..Default::default()
        };
        let mut tab = 3;
        assert_eq!(Hit::Border.run(&mut s, &mut tab), Action::Save);
        assert!(!s.border_enabled);
        assert_eq!(Hit::PickBorder.run(&mut s, &mut tab), Action::PickBorder);
        assert_eq!(s.border_color, Some(0x112233));
        assert_eq!(Hit::AutoBorder.run(&mut s, &mut tab), Action::Save);
        assert!(s.border_enabled && s.border_color.is_none());
    }

    #[test]
    fn selecting_theme_is_independent_of_group_actions() {
        let mut s = Settings::default();
        let mut tab = 1;
        assert_eq!(Hit::Theme(6).run(&mut s, &mut tab), Action::Save);
        assert_eq!(s.palette().name, "Forest");
        assert_eq!(Hit::Confirm.run(&mut s, &mut tab), Action::Save);
        assert!(s.confirm_drop);
        assert_eq!(Hit::Tab(3).run(&mut s, &mut tab), Action::None);
        assert_eq!(tab, 3);
        Hit::Size(2).run(&mut s, &mut tab);
        assert_eq!(s.zoom(), 1.15);
        assert_eq!(Hit::Reset.run(&mut s, &mut tab), Action::Reset);
        assert_eq!(s.theme, 6);
    }
}
