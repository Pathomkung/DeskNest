//! Single-threaded Direct2D renderer for the native group popup. Measurements
//! are in DIPs. No file I/O, Shell calls or PNG decoding in the paint path.
use crate::{
    edit, glass,
    scene::{Button, Hit, Rect, Scene, Tile},
    settings::{Palette, Settings},
};
use std::{cell::RefCell, collections::HashMap};
use windows::{
    core::{w, Interface, Result},
    Win32::{
        Foundation::{D2DERR_RECREATE_TARGET, HWND, RECT},
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::{
                Common::DXGI_FORMAT_B8G8R8A8_UNORM, IDXGISwapChain1, DXGI_ERROR_DEVICE_REMOVED,
                DXGI_ERROR_DEVICE_RESET, DXGI_PRESENT,
            },
        },
        UI::WindowsAndMessaging::GetClientRect,
    },
};
use windows_numerics::{Matrix3x2, Vector2};

const WHITE: u32 = 0xffffff;
const INK: u32 = 0x201f29;
const TINTS: [u32; 6] = [0x168aff, 0x00b79d, 0x7466f6, 0xff5950, 0xff9b19, 0xed4290];

#[derive(Clone, Copy)]
struct Theme {
    palette: Palette,
    on_accent: u32,
    labels: bool,
    corner: f32,
    glass: bool,
    transparency: u8,
    blur: u8,
    border: Option<(u32, u8)>,
}

impl Theme {
    fn new(settings: &Settings) -> Self {
        let palette = settings.palette();
        // Choose text against the accent itself, independent of the panel's
        // brightness. This is computed only when the settings change.
        let linear = |shift: u32| {
            let c = ((palette.accent >> shift) & 255) as f32 / 255.;
            if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        };
        let luminance = 0.2126 * linear(16) + 0.7152 * linear(8) + 0.0722 * linear(0);
        Self {
            palette,
            on_accent: if luminance > 0.179 { 0x000000 } else { WHITE },
            labels: settings.labels,
            corner: settings.corner(),
            glass: settings.translucent(),
            transparency: settings.transparency,
            blur: settings.blur,
            border: settings.border(palette),
        }
    }
}

fn point(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}
fn rect(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    D2D_RECT_F {
        left: x,
        top: y,
        right: x + w,
        bottom: y + h,
    }
}
fn centered(x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
    rect(x - w / 2., y - h / 2., w, h)
}
fn rounded(rect: D2D_RECT_F, r: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect,
        radiusX: r,
        radiusY: r,
    }
}
fn color(rgb: u32, alpha: f32) -> D2D1_COLOR_F {
    let channel = |n: u32| ((rgb >> n) & 255) as f32 / 255.;
    D2D1_COLOR_F {
        r: channel(16),
        g: channel(8),
        b: channel(0),
        a: alpha,
    }
}
fn zoom(k: f32, x: f32, y: f32) -> Matrix3x2 {
    Matrix3x2 {
        M11: k,
        M22: k,
        M31: x,
        M32: y,
        ..Default::default()
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Style {
    Heading,
    Caption,
    Action,
    Hint,
    Badge,
    Body,
}
type LayoutCache = HashMap<(Style, u32, u32), HashMap<String, IDWriteTextLayout>>;
struct Text {
    factory: IDWriteFactory,
    formats: HashMap<Style, IDWriteTextFormat>,
    layouts: RefCell<LayoutCache>,
}
impl Text {
    fn new() -> Result<Self> {
        unsafe {
            let factory: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut formats = HashMap::new();
            for (style, size, bold) in [
                (Style::Heading, 20., true),
                (Style::Caption, 13., false),
                (Style::Action, 14., true),
                (Style::Hint, 13., false),
                (Style::Badge, 11., false),
                (Style::Body, 15., false),
            ] {
                let font = factory.CreateTextFormat(
                    w!("Segoe UI"),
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
                font.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
                font.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
                if style != Style::Body {
                    font.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                }
                let sign = factory.CreateEllipsisTrimmingSign(&font)?;
                font.SetTrimming(
                    &DWRITE_TRIMMING {
                        granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                        ..Default::default()
                    },
                    &sign,
                )?;
                formats.insert(style, font);
            }
            Ok(Self {
                factory,
                formats,
                layouts: RefCell::default(),
            })
        }
    }

    fn layout(
        &self,
        label: &str,
        style: Style,
        width: f32,
        height: f32,
    ) -> Result<IDWriteTextLayout> {
        // Position and drag transforms never invalidate text shaping.
        let key = (style, width.round() as u32, height.round() as u32);
        let mut layouts = self.layouts.borrow_mut();
        let bucket = layouts.entry(key).or_default();
        if let Some(layout) = bucket.get(label) {
            return Ok(layout.clone());
        }
        let text = label.encode_utf16().collect::<Vec<_>>();
        let layout = unsafe {
            self.factory
                .CreateTextLayout(&text, &self.formats[&style], width, height)?
        };
        if bucket.len() >= 128 {
            bucket.clear()
        }
        bucket.insert(label.to_owned(), layout.clone());
        Ok(layout)
    }
}

struct Icon {
    size: D2D_SIZE_U,
    bgra: Vec<u8>,
    bitmap: Option<ID2D1Bitmap>,
    stale: bool,
}
impl Icon {
    fn upload(&mut self, target: &ID2D1RenderTarget) -> Result<()> {
        let properties = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: 96.,
            dpiY: 96.,
        };
        self.bitmap = Some(unsafe {
            target.CreateBitmap(
                self.size,
                Some(self.bgra.as_ptr().cast()),
                self.size.width * 4,
                &properties,
            )?
        });
        Ok(())
    }
}

pub struct Renderer {
    hwnd: HWND,
    theme: Theme,
    factory: ID2D1Factory,
    text: Text,
    surface: Option<Surface>,
    host: Option<glass::Host>,
    queue: glass::Queue,
    glass_failed: bool,
    pub span: Option<glass::Span>,
    had_input: bool,
    icons: HashMap<usize, Icon>,
}

impl Renderer {
    pub fn transition(&self, pivot: (f32, f32), opening: bool, fresh: bool) -> bool {
        let Some(host) = &self.host else { return false };
        if host.transition(pivot, opening, fresh).is_err() {
            host.reset_motion();
            return false;
        }
        true
    }

    pub fn visible(&self, show: bool) {
        if let Some(host) = &self.host {
            host.visible(show);
        }
    }
    #[cfg(test)]
    pub fn is_visible(&self) -> bool {
        self.host.as_ref().unwrap().is_visible()
    }
    pub fn composed(&self) -> bool {
        self.host.is_some()
    }
    pub fn clear_input(&mut self) {
        if self.had_input {
            if let Some(host) = &self.host {
                let mut rect = RECT::default();
                if unsafe { GetClientRect(self.hwnd, &mut rect) }.is_ok() {
                    host.clear_backing(D2D_SIZE_U {
                        width: rect.right as u32,
                        height: rect.bottom as u32,
                    });
                }
            }
            self.had_input = false;
        }
    }
    pub fn reset_motion(&self) {
        if let Some(host) = &self.host {
            host.reset_motion();
        }
    }

    pub fn new(hwnd: HWND) -> Result<Self> {
        Ok(Self {
            hwnd,
            theme: Theme::new(&Settings::default()),
            factory: unsafe { D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)? },
            text: Text::new()?,
            surface: None,
            host: None,
            queue: glass::Queue::default(),
            glass_failed: false,
            span: None,
            had_input: false,
            icons: HashMap::new(),
        })
    }

    pub fn configure(&mut self, settings: &Settings) {
        self.theme = Theme::new(settings);
        self.glass_failed = false;
    }

    fn reset_surface(&mut self) {
        self.surface = None;
        for icon in self.icons.values_mut() {
            icon.bitmap = None;
        }
    }

    #[cfg(test)]
    pub fn glass_active(&self) -> bool {
        self.theme.glass && self.surface.as_ref().is_some_and(|s| s.chain.is_some())
    }

    pub fn clear_icons(&mut self) {
        self.icons.clear();
        self.text.layouts.get_mut().clear();
    }

    pub fn has_fresh_icon(&self, index: usize) -> bool {
        self.icons.get(&index).is_some_and(|icon| !icon.stale)
    }

    pub fn remove_icon(&mut self, index: usize) {
        self.icons.remove(&index);
    }

    // Keep uploaded bitmaps attached to their files when slots change. This
    // avoids showing placeholders between releasing a tile and its landing.
    pub fn reindex(
        &mut self,
        before: &[crate::files::Entry],
        after: &[crate::files::Entry],
        reopen: bool,
    ) {
        let mut by_path: HashMap<_, _> = self
            .icons
            .drain()
            .filter_map(|(i, icon)| before.get(i).map(|entry| (&entry.path, icon)))
            .collect();
        for (i, entry) in after.iter().enumerate() {
            if by_path.is_empty() {
                break;
            }
            if entry.is_dir || entry.missing {
                continue;
            }
            if let Some(mut icon) = by_path.remove(&entry.path) {
                // A file or shortcut may have been replaced while hidden.
                // Show its cached pixels while requesting a fresh Shell icon,
                // including when revisiting a later screen of the group.
                icon.stale |= reopen;
                self.icons.insert(i, icon);
            }
        }
    }

    pub fn set_icon(&mut self, index: usize, width: u32, height: u32, mut rgba: Vec<u8>) {
        if !(1..=2048).contains(&width)
            || !(1..=2048).contains(&height)
            || rgba.len() != (width * height * 4) as usize
        {
            return;
        }
        for pixel in rgba.chunks_exact_mut(4) {
            pixel.swap(0, 2);
            let alpha = u16::from(pixel[3]);
            for c in &mut pixel[..3] {
                *c = ((u16::from(*c) * alpha + 127) / 255) as u8;
            }
        }
        if let Some(icon) = self.icons.get_mut(&index) {
            if icon.size.width == width && icon.size.height == height && icon.bgra == rgba {
                icon.stale = false;
                return;
            }
        }
        self.icons.insert(
            index,
            Icon {
                size: D2D_SIZE_U { width, height },
                bgra: rgba,
                bitmap: None,
                stale: false,
            },
        );
    }

    pub fn draw(&mut self, scene: &Scene, scale: f32) -> Result<()> {
        // Rebuild target-dependent resources on a display change or GPU reset.
        let mut recreated = false;
        loop {
            match self.frame(scene, scale) {
                Err(e) if !self.glass_failed => {
                    self.reset_surface();
                    let lost = matches!(
                        e.code(),
                        D2DERR_RECREATE_TARGET
                            | DXGI_ERROR_DEVICE_REMOVED
                            | DXGI_ERROR_DEVICE_RESET
                    ) || self.host.as_ref().is_some_and(glass::Host::device_lost);
                    self.host = None;
                    if lost && !recreated {
                        recreated = true;
                        continue;
                    }
                    // Unsupported Windows build, display driver or composition failure.
                    // Fall back to a solid panel without retrying WinRT on every paint.
                    #[cfg(test)]
                    eprintln!("Glass unavailable: {e:?}");
                    self.glass_failed = true;
                }
                Err(e) if e.code() == D2DERR_RECREATE_TARGET && !recreated => {
                    recreated = true;
                    self.reset_surface()
                }
                result => return result,
            }
        }
    }

    fn frame(&mut self, scene: &Scene, scale: f32) -> Result<()> {
        let mut client = RECT::default();
        unsafe { GetClientRect(self.hwnd, &mut client)? };
        if client.right <= 0 || client.bottom <= 0 {
            return Ok(());
        }
        if let Some(span) = self.span {
            (client.right, client.bottom) = span.panel;
        }
        let size = D2D_SIZE_U {
            width: client.right as u32,
            height: client.bottom as u32,
        };
        let colors = (self.theme.palette.top, self.theme.palette.bottom);
        let composed = !self.glass_failed;
        if self.surface.as_ref().is_some_and(|s| {
            s.chain.is_some() != composed
                || (composed && unsafe { s.target.GetPixelSize() } != size)
        }) {
            self.reset_surface();
        }
        if composed && self.host.is_none() {
            self.queue.ensure()?;
            self.host = Some(glass::Host::new(self.hwnd, &self.factory)?);
        } else if !composed {
            self.host = None;
        }
        if let Some(host) = &mut self.host {
            host.tint(colors, self.theme.transparency)?;
            host.border(self.theme.border)?;
            host.configure(
                size,
                self.theme.corner * scale,
                self.theme
                    .glass
                    .then_some(f32::from(self.theme.blur) * scale),
                self.span,
            )?;
        }
        if !scene.show_input {
            self.clear_input();
        }
        self.had_input = scene.show_input;
        if self.surface.is_none() {
            let composed = self
                .host
                .as_ref()
                .map(|host| host.surface(size))
                .transpose()?;
            self.surface = Some(Surface::new(
                &self.factory,
                self.hwnd,
                size,
                colors,
                composed,
            )?)
        }
        let surface = self.surface.as_mut().unwrap();
        if surface.colors != colors {
            // Preserve device resources, shaped text and uploaded icon bitmaps.
            surface.background = Surface::background(&surface.target, colors)?;
            surface.colors = colors;
        }
        let target = &surface.target;
        unsafe {
            if surface.chain.is_none() && target.GetPixelSize() != size {
                target.cast::<ID2D1HwndRenderTarget>()?.Resize(&size)?
            }
            target.SetDpi(scale * 96., scale * 96.);
        }
        for tile in &scene.tiles {
            if let Some(icon) = self.icons.get_mut(&tile.index) {
                if icon.bitmap.is_none() {
                    icon.upload(target)?
                }
            }
        }
        unsafe { target.BeginDraw() }
        let canvas = Canvas {
            surface,
            text: &self.text,
            theme: self.theme,
            scale,
        };
        canvas.paint(scene, &self.icons);
        unsafe {
            target.EndDraw(None, None)?;
            if let Some(chain) = &surface.chain {
                chain.Present(0, DXGI_PRESENT(0)).ok()?;
            }
        }
        Ok(())
    }
}

struct Surface {
    target: ID2D1RenderTarget,
    chain: Option<IDXGISwapChain1>,
    solid: ID2D1SolidColorBrush,
    colors: (u32, u32),
    background: ID2D1LinearGradientBrush,
    folders: Vec<ID2D1LinearGradientBrush>,
    glyph: ID2D1PathGeometry,
}
impl Surface {
    fn gradient(
        target: &ID2D1RenderTarget,
        start: D2D1_COLOR_F,
        end: D2D1_COLOR_F,
        from: Vector2,
        to: Vector2,
    ) -> Result<ID2D1LinearGradientBrush> {
        let stops = [
            D2D1_GRADIENT_STOP {
                position: 0.,
                color: start,
            },
            D2D1_GRADIENT_STOP {
                position: 1.,
                color: end,
            },
        ];
        unsafe {
            let collection = target.CreateGradientStopCollection(
                &stops,
                D2D1_GAMMA_2_2,
                D2D1_EXTEND_MODE_CLAMP,
            )?;
            target.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                    startPoint: from,
                    endPoint: to,
                },
                None,
                &collection,
            )
        }
    }

    fn background(
        target: &ID2D1RenderTarget,
        colors: (u32, u32),
    ) -> Result<ID2D1LinearGradientBrush> {
        Self::gradient(
            target,
            color(colors.0, 1.),
            color(colors.1, 1.),
            point(5., 0.),
            point(315., 418.),
        )
    }

    fn new(
        factory: &ID2D1Factory,
        hwnd: HWND,
        size: D2D_SIZE_U,
        colors: (u32, u32),
        composed: Option<(ID2D1RenderTarget, IDXGISwapChain1)>,
    ) -> Result<Self> {
        unsafe {
            let (target, chain) = if let Some((target, chain)) = composed {
                (target, Some(chain))
            } else {
                let hwnd_props = D2D1_HWND_RENDER_TARGET_PROPERTIES {
                    hwnd,
                    pixelSize: size,
                    // The popup's animation timer paces frames. Waiting again for
                    // vsync here would block the UI thread during drag and drop.
                    presentOptions: D2D1_PRESENT_OPTIONS_IMMEDIATELY,
                };
                let target = factory
                    .CreateHwndRenderTarget(&Default::default(), &hwnd_props)
                    .or_else(|_| {
                        factory.CreateHwndRenderTarget(
                            &D2D1_RENDER_TARGET_PROPERTIES {
                                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                                ..Default::default()
                            },
                            &hwnd_props,
                        )
                    })?;
                (target.cast::<ID2D1RenderTarget>()?, None)
            };
            Self::from_target(factory, target, chain, colors)
        }
    }

    fn from_target(
        factory: &ID2D1Factory,
        target: ID2D1RenderTarget,
        chain: Option<IDXGISwapChain1>,
        colors: (u32, u32),
    ) -> Result<Self> {
        unsafe {
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let solid = target.CreateSolidColorBrush(&color(WHITE, 1.), None)?;
            let background = Self::background(&target, colors)?;
            let mut folders = Vec::new();
            for tint in TINTS {
                let c = color(tint, 1.);
                let mix = |a: f32, b: f32| D2D1_COLOR_F {
                    r: c.r * a + b,
                    g: c.g * a + b,
                    b: c.b * a + b,
                    a: 1.,
                };
                folders.push(Self::gradient(
                    &target,
                    mix(0.76, 0.24),
                    mix(0.92, 0.),
                    point(0., -31.),
                    point(0., 31.),
                )?);
            }

            // The silhouette is shared by all six folder swatches.
            let glyph = factory.CreatePathGeometry()?;
            let path = glyph.Open()?;
            let curve = |x1, y1, x2, y2, x3, y3| {
                path.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: point(x1, y1),
                    point2: point(x2, y2),
                    point3: point(x3, y3),
                })
            };
            path.BeginFigure(point(-20., -10.), D2D1_FIGURE_BEGIN_FILLED);
            curve(-20., -12.5, -18., -14., -15.7, -14.);
            path.AddLine(point(-7., -14.));
            curve(-4., -14., -2., -9., 0., -9.);
            path.AddLine(point(16., -9.));
            curve(18.4, -9., 20., -7.2, 20., -5.);
            path.AddLine(point(20., 11.));
            curve(20., 13.4, 18., 15., 16., 15.);
            path.AddLine(point(-16., 15.));
            curve(-18.4, 15., -20., 13.4, -20., 11.);
            path.EndFigure(D2D1_FIGURE_END_CLOSED);
            path.Close()?;
            Ok(Self {
                target,
                chain,
                solid,
                colors,
                background,
                folders,
                glyph,
            })
        }
    }
}

/// All primitives use one brush per surface, with its color set just before use.
struct Canvas<'a> {
    surface: &'a Surface,
    text: &'a Text,
    theme: Theme,
    scale: f32,
}
impl std::ops::Deref for Canvas<'_> {
    type Target = Surface;
    fn deref(&self) -> &Surface {
        self.surface
    }
}
impl Canvas<'_> {
    fn brush(&self, rgb: u32, opacity: f32) -> &ID2D1SolidColorBrush {
        unsafe { self.solid.SetColor(&color(rgb, opacity)) }
        &self.solid
    }

    fn fill(&self, bounds: D2D_RECT_F, r: f32, rgb: u32, opacity: f32) {
        unsafe {
            self.target
                .FillRoundedRectangle(&rounded(bounds, r), self.brush(rgb, opacity))
        }
    }
    fn border(&self, bounds: D2D_RECT_F, r: f32, stroke: f32, rgb: u32, opacity: f32) {
        unsafe {
            self.target.DrawRoundedRectangle(
                &rounded(bounds, r),
                self.brush(rgb, opacity),
                stroke,
                None,
            )
        }
    }
    fn dot(&self, x: f32, y: f32, r: f32, rgb: u32, opacity: f32) {
        let circle = D2D1_ELLIPSE {
            point: point(x, y),
            radiusX: r,
            radiusY: r,
        };
        unsafe { self.target.FillEllipse(&circle, self.brush(rgb, opacity)) }
    }
    fn line(&self, from: (f32, f32), to: (f32, f32), width: f32, rgb: u32, opacity: f32) {
        unsafe {
            self.target.DrawLine(
                point(from.0, from.1),
                point(to.0, to.1),
                self.brush(rgb, opacity),
                width,
                None,
            )
        }
        // Rounded line ends keep the small close and tick glyphs legible at 96 DPI.
        self.dot(from.0, from.1, width / 2., rgb, opacity);
        self.dot(to.0, to.1, width / 2., rgb, opacity);
    }
    fn cross(&self, x: f32, y: f32, s: f32, rgb: u32) {
        self.line((x - s, y - s), (x + s, y + s), 1.6, rgb, 1.);
        self.line((x - s, y + s), (x + s, y - s), 1.6, rgb, 1.);
    }
    fn label(&self, label: &str, style: Style, bounds: D2D_RECT_F, rgb: u32, opacity: f32) {
        if label.is_empty() || opacity <= 0. {
            return;
        }
        let Ok(layout) = self.text.layout(
            label,
            style,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
        ) else {
            return;
        };
        let options = D2D1_DRAW_TEXT_OPTIONS_CLIP | D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT;
        unsafe {
            if !self.theme.palette.light && matches!(style, Style::Caption | Style::Heading) {
                self.target.DrawTextLayout(
                    point(bounds.left, bounds.top + 1.),
                    &layout,
                    self.brush(
                        0x111021,
                        opacity * if self.theme.glass { 0.85 } else { 0.4 },
                    ),
                    options,
                );
            }
            self.target.DrawTextLayout(
                point(bounds.left, bounds.top),
                &layout,
                self.brush(rgb, opacity),
                options,
            );
        }
    }

    fn button(&self, scene: &Scene, b: &Button) {
        let Rect { x, y, w, h } = b.rect;
        if w <= 0. || h <= 0. {
            return;
        }
        let hot = scene.hover == Some(b.hit) && !b.disabled;
        let alpha = if b.disabled { 0.47 } else { 1. };
        let (cx, cy) = (x + w / 2., y + h / 2.);
        let bounds = rect(x, y, w, h);
        let r = h * 0.5;
        let p = self.theme.palette;
        if scene.focus == Some(b.hit) && !b.disabled {
            self.border(
                rect(x - 2.5, y - 2.5, w + 5., h + 5.),
                r + 2.5,
                1.6,
                p.accent,
                1.,
            );
        }
        let fg = if b.primary {
            self.fill(bounds, r, p.accent, alpha);
            if hot {
                self.border(bounds, r, 1.5, self.theme.on_accent, 0.35);
            }
            self.theme.on_accent
        } else {
            self.fill(bounds, r, p.ink, alpha * if hot { 0.16 } else { 0.065 });
            self.border(bounds, r, 0.8, p.ink, if hot { 0.34 } else { 0.16 });
            p.ink
        };
        match b.hit {
            Hit::Close => self.cross(cx, cy, 5.0, fg),
            Hit::Back => {
                self.line((cx - 6., cy), (cx + 7., cy), 1.7, fg, alpha);
                for s in [-1., 1.] {
                    self.line((cx - 6., cy), (cx - 0.3, cy + s * 5.7), 1.7, fg, alpha);
                }
            }
            Hit::More => {
                for dx in [-6., 0., 6.] {
                    self.dot(cx + dx, cy, 1.7, fg, alpha);
                }
            }
            Hit::Undo => {
                let x = x + 13.;
                self.line((x, cy - 1.), (x + 7., cy - 1.), 1.5, fg, alpha);
                self.line((x + 7., cy - 1.), (x + 10., cy + 1.), 1.5, fg, alpha);
                self.line((x + 10., cy + 1.), (x + 11., cy + 4.), 1.5, fg, alpha);
                for s in [-1., 1.] {
                    self.line((x, cy - 1.), (x + 3.2, cy - 1. + s * 3.2), 1.5, fg, alpha);
                }
                self.label(
                    &b.label,
                    Style::Action,
                    centered(cx + 9., cy, w - 28., h),
                    fg,
                    alpha,
                );
            }
            _ => self.label(
                &b.label,
                Style::Action,
                centered(cx, cy, w - 10., h),
                fg,
                alpha,
            ),
        }
    }

    fn folder(&self, tile: &Tile, a: f32) {
        let i = tile.name.chars().map(|v| v as usize).sum::<usize>() % TINTS.len();
        let shape = rounded(centered(0., 0., 62., 62.), 14.5);
        let gradient = &self.folders[i];
        unsafe {
            gradient.SetOpacity(a);
            self.target.FillRoundedRectangle(&shape, gradient);
            self.target
                .DrawRoundedRectangle(&shape, self.brush(WHITE, 0.17 * a), 0.9, None);
            self.target
                .FillGeometry(&self.glyph, self.brush(WHITE, a), None);
        }
    }
    fn file(&self, icon: Option<&Icon>, a: f32) {
        if let Some(icon) = icon {
            if let Some(bitmap) = &icon.bitmap {
                let k = 64. / icon.size.width.max(icon.size.height) as f32;
                let dst = centered(
                    0.,
                    0.,
                    icon.size.width as f32 * k,
                    icon.size.height as f32 * k,
                );
                unsafe {
                    self.target.DrawBitmap(
                        bitmap,
                        Some(&dst),
                        a,
                        D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                        None,
                    )
                }
                return;
            }
        }
        // First paint can precede the async Shell icon result.
        self.fill(centered(0., 0., 40., 51.), 5., 0xe3eaf3, 0.96 * a);
        for (y, w) in [(-9., 24.), (-1., 24.), (7., 17.)] {
            self.fill(rect(-12., y, w, 2.7), 1.35, 0x7791ac, a);
        }
    }
    fn tile(&self, scene: &Scene, t: &Tile, base: Matrix3x2, icon: Option<&Icon>) {
        let p = self.theme.palette;
        let a = t.opacity.clamp(0., 1.);
        if a <= 0. || t.scale <= 0. {
            return;
        }
        let hot = scene.hover == Some(Hit::Item(t.index));
        let focused = scene.focus == Some(Hit::Item(t.index));
        let scale = t.scale * t.icon_scale * if hot && !t.dragging { 1.035 } else { 1. };
        let k = base.M11;
        unsafe {
            self.target
                .SetTransform(&zoom(k * scale, k * t.x + base.M31, k * t.y + base.M32))
        }
        if t.dragging {
            for (expand, opacity) in [(6., 0.038), (3., 0.08), (0., 0.12)] {
                let side = 62. + 2. * expand;
                self.fill(
                    centered(0., 5., side, side),
                    15. + expand,
                    0x000414,
                    opacity * a,
                );
            }
        } else if focused {
            self.border(centered(0., 0., 70., 70.), 17., 2., p.accent, a);
        }
        if t.folder && icon.is_none() {
            self.folder(t, a)
        } else {
            self.file(icon, a)
        }
        if t.selected {
            self.border(centered(0., 0., 65., 65.), 16., 2.5, p.accent, a);
            self.dot(25., 25., 12., p.bottom, a);
            self.dot(25., 25., 10., p.accent, a);
            self.line((20.6, 24.9), (23.7, 28.), 2., self.theme.on_accent, a);
            self.line((23.7, 28.), (29.3, 21.9), 2., self.theme.on_accent, a);
        }
        unsafe { self.target.SetTransform(&base) }
        if t.dragging {
            return;
        }
        if self.theme.labels {
            self.label(
                &t.name,
                Style::Caption,
                centered(
                    t.x,
                    t.y + (47. + 28. * (t.icon_scale - 1.)) * t.scale.clamp(0.84, 1.),
                    98.,
                    24.,
                ),
                p.ink,
                a,
            );
        }
        if scene.editing {
            let (x, y) = (t.x - 28. * t.icon_scale, t.y - 27. * t.icon_scale);
            let hit = Hit::Remove(t.index);
            let hover = scene.hover == Some(hit);
            if scene.focus == Some(hit) {
                self.dot(x, y, 14.5, p.accent, a)
            }
            self.dot(x, y + 1., 12.7, INK, 0.25 * a);
            self.dot(x, y, 11.8, if hover { WHITE } else { 0xf1f1f4 }, a);
            self.line(
                (x - 5.1, y),
                (x + 5.1, y),
                1.9,
                if hover { 0xdc2448 } else { INK },
                a,
            );
        }
    }

    fn header(&self, scene: &Scene) {
        let p = self.theme.palette;
        for button in scene.left.iter().chain(&scene.right) {
            self.button(scene, button);
        }
        if scene.show_input {
            let bounds = rect(57., 11.5, 221., 41.);
            self.fill(bounds, 12., edit::background(p), 1.);
            self.border(bounds, 12., 1., p.accent, 0.6);
            let clear = scene.hover == Some(Hit::Clear);
            self.dot(262., 32., 10.4, p.ink, if clear { 1. } else { 0.76 });
            self.cross(262., 32., 3.5, edit::background(p));
        } else {
            if scene.focus == Some(Hit::Title) {
                self.border(centered(174., 32., 224., 34.), 10., 1.3, p.accent, 1.);
            }
            self.label(
                &scene.title,
                Style::Heading,
                centered(174., 32., 220., 38.),
                p.ink,
                1.,
            );
        }
        if scene.busy {
            self.fill(rect(160., 56., 28., 2.), 1., p.accent, 0.9);
        }
    }

    fn footer(&self, scene: &Scene) {
        let p = self.theme.palette;
        let footer = scene.buttons.iter().any(|b| b.hit != Hit::Undo);
        let compact = footer || !scene.message.is_empty();
        if !scene.tiles.is_empty() && scene.pages > 0 {
            let y = if compact { 333. } else { 392. };
            let count = scene.pages.min(7);
            let start = scene
                .screen
                .saturating_sub(count / 2)
                .min(scene.pages - count);
            for local in 0..count {
                let i = start + local;
                let x = 174. + (local as f32 - (count - 1) as f32 / 2.) * 16.;
                let hit = Hit::Dot(i);
                let hot = scene.hover == Some(hit);
                let more = (local == 0 && start > 0)
                    || (local + 1 == count && start + count < scene.pages);
                if scene.focus == Some(hit) {
                    self.dot(x, y, 6.5, p.accent, 0.36);
                }
                self.dot(
                    x,
                    y,
                    if hot {
                        4.9
                    } else if more {
                        2.7
                    } else {
                        4.0
                    },
                    if i == scene.screen { p.accent } else { p.ink },
                    if i == scene.screen || hot { 1. } else { 0.4 },
                );
            }
        }
        if !scene.message.is_empty() {
            if scene.tiles.is_empty() {
                self.label(
                    &scene.message,
                    Style::Body,
                    centered(174., 202., 288., 182.),
                    p.ink,
                    0.94,
                );
            } else {
                let y = if footer { 351. } else { 358. };
                self.label(
                    &scene.message,
                    Style::Hint,
                    centered(174., y, 314., 24.),
                    p.ink,
                    0.92,
                );
            }
        }
        for button in &scene.buttons {
            self.button(scene, button);
        }
        if scene.demo {
            let y = if compact { 333. } else { 392. };
            self.fill(centered(44., y, 52., 21.), 10.5, p.ink, 0.08);
            self.label(
                "ทดลอง",
                Style::Badge,
                centered(44., y, 48., 21.),
                p.ink,
                0.88,
            );
        }
    }

    fn paint(&self, scene: &Scene, icons: &HashMap<usize, Icon>) {
        let p = self.theme.palette;
        let identity = zoom(1., 0., 0.);
        let size = unsafe { self.target.GetPixelSize() };
        let width = size.width as f32 / self.scale;
        let height = size.height as f32 / self.scale;
        let frame = rect(0., 0., width, height);
        unsafe {
            self.target.SetTransform(&identity);
            if self.chain.is_some() {
                self.target.Clear(Some(&color(0, 0.)));
            } else {
                self.target.Clear(Some(&color(p.bottom, 1.)));
                self.target.FillRectangle(&frame, &self.background);
            }
        }
        let base = identity;
        self.header(scene);
        if let Some((x, y)) = scene.gap {
            let r = centered(x, y, 62., 62.);
            self.fill(r, 14.5, p.accent, 0.10);
            self.border(r, 14.5, 1., p.accent, 0.46);
        }
        for tile in scene.tiles.iter().filter(|t| !t.dragging) {
            self.tile(scene, tile, base, icons.get(&tile.index));
        }
        self.footer(scene);
        for tile in scene.tiles.iter().filter(|t| t.dragging) {
            self.tile(scene, tile, base, icons.get(&tile.index));
        }
        if !scene.toast.is_empty() {
            // Short feedback belongs in the footer, below the last row of labels.
            let (h, bottom) = if scene.toast.chars().count() > 33 {
                (72., 397.)
            } else {
                (38., 409.)
            };
            let bounds = rect(16., bottom - h, 316., h);
            self.fill(bounds, 20., p.bottom, 0.98);
            self.border(bounds, 20., 1., p.ink, 0.22);
            self.label(
                &scene.toast,
                Style::Body,
                centered(174., bottom - h / 2., 288., h - 6.),
                p.ink,
                1.,
            );
        }
        unsafe { self.target.SetTransform(&identity) }
        // The compositor strokes the animated clip. Only the HWND fallback
        // needs a fixed outline in the foreground bitmap.
        if self.chain.is_some() {
            return;
        }
        // Align both edges of the stroke with whole physical pixels,
        // including fractional display scaling and 85% / 115% popup zoom.
        let Some((color, alpha)) = self.theme.border else {
            return;
        };
        let stroke = self.scale.round().max(1.) / self.scale;
        let inset = stroke * 0.5;
        self.border(
            rect(inset, inset, width - stroke, height - stroke),
            self.theme.corner - inset,
            stroke,
            color,
            f32::from(alpha) / 255.,
        );
    }
}

#[test]
#[ignore = "Requires Windows Direct2D and GDI"]
fn popup_bitmap_width_after_open() -> Result<()> {
    use std::time::Instant;
    use windows_sys::Win32::Graphics::Gdi::*;
    unsafe {
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let rt = factory.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_IGNORE,
            },
            dpiX: 96.,
            dpiY: 96.,
            ..Default::default()
        })?;
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        let bmp = CreateBitmap(348, 414, 1, 32, std::ptr::null());
        let old = SelectObject(dc, bmp);
        rt.BindDC(
            windows::Win32::Graphics::Gdi::HDC(dc),
            &RECT {
                left: 0,
                top: 0,
                right: 348,
                bottom: 414,
            },
        )?;
        let surface = Surface::from_target(&factory, rt.cast()?, None, (0, 0))?;
        let text = Text::new()?;
        let canvas = Canvas {
            surface: &surface,
            text: &text,
            theme: Theme::new(&Settings::default()),
            scale: 1.,
        };
        let mut icon = Icon {
            size: D2D_SIZE_U {
                width: 64,
                height: 64,
            },
            bgra: vec![255; 64 * 64 * 4],
            bitmap: None,
            stale: false,
        };
        icon.upload(&surface.target)?;
        let icons = HashMap::from([(0, icon)]);
        let mut view = crate::view::View::default();
        let mut widths = vec![];
        for pct in [65, 100, 115] {
            view.popup_icons = pct;
            let now = Instant::now();
            view.reset(
                crate::session::Page {
                    kind: "group".into(),
                    items: vec![crate::files::Entry {
                        name: "item".into(),
                        path: "item".into(),
                        is_dir: false,
                        missing: false,
                        ext: String::new(),
                    }],
                    ..Default::default()
                },
                None,
                now,
            );
            surface.target.BeginDraw();
            canvas.paint(&view.scene(now), &icons);
            surface.target.EndDraw(None, None)?;
            widths.push(
                (20..120)
                    .filter(|&x| GetPixel(dc, x, 107) & 255 > 127)
                    .count(),
            );
        }
        SelectObject(dc, old);
        DeleteObject(bmp);
        DeleteDC(dc);
        eprintln!("Popup bitmap widths at 96 DPI (65%, 100%, 115%): {widths:?}");
        assert_eq!(widths, [42, 64, 74]);
        Ok(())
    }
}
