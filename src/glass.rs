//! Windows composites the live scene behind the HWND. Only the D2D foreground
//! (labels, outline and icons) passes through our premultiplied swap chain.
use crate::blur_effect;
use windows::{
    core::{Interface, Result, HSTRING},
    Foundation::TimeSpan,
    System::{DispatcherQueue, DispatcherQueueController},
    Win32::{
        Foundation::{E_FAIL, HMODULE, HWND},
        Graphics::{
            Direct2D::{Common::*, *},
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dwm::{
                DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_USE_HOSTBACKDROPBRUSH,
            },
            Dxgi::{Common::*, *},
            Gdi::{GetDC, PatBlt, ReleaseDC, BLACKNESS},
        },
        System::WinRT::{
            Composition::{ICompositorDesktopInterop, ICompositorInterop},
            CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_STA,
            DQTYPE_THREAD_CURRENT,
        },
        UI::{Controls::MARGINS, WindowsAndMessaging::*},
    },
    UI::Composition::{
        CompositionBrush, Compositor, ContainerVisual, Desktop::DesktopWindowTarget, SpriteVisual,
        Visual,
    },
};
use windows_numerics::{Vector2, Vector3};

pub const OPEN_MS: u32 = 265;
const ARRIVE: f32 = 0.58;
const RECOIL: f32 = 0.75;
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Span {
    pub offset: (i32, i32),
    pub panel: (i32, i32),
    pub canvas: (i32, i32),
    pub icon: (i32, i32, i32, i32),
    pub tile_radius: u8,
}
impl Span {
    pub fn new(
        (left, top, w, h): (i32, i32, i32, i32),
        tile: crate::watch::TileBounds,
        tile_radius: u8,
    ) -> Self {
        let (x, y) = tile.center;
        let (n, m) = (tile.side + tile.extra.0, tile.side + tile.extra.1);
        // Match Tile::draw including integer rounding on odd caption widths.
        let ix = x - tile.width / 2 + (tile.width - n) / 2 - left;
        let iy = y - m / 2 - top;
        let offset = ((-ix).max(0), (-iy).max(0));
        Self {
            offset,
            panel: (w, h),
            canvas: (offset.0 + w.max(ix + n), offset.1 + h.max(iy + m)),
            icon: (ix, iy, n, m),
            tile_radius,
        }
    }
}

pub const CLOSE_MS: u32 = 245;

/// The queue belongs to the UI thread, not to any particular D3D device.
#[derive(Default)]
pub struct Queue(Option<DispatcherQueueController>);

impl Queue {
    pub fn ensure(&mut self) -> Result<()> {
        if self.0.is_none() && DispatcherQueue::GetForCurrentThread().is_err() {
            self.0 = Some(unsafe {
                CreateDispatcherQueueController(DispatcherQueueOptions {
                    dwSize: size_of::<DispatcherQueueOptions>() as u32,
                    threadType: DQTYPE_THREAD_CURRENT,
                    apartmentType: DQTAT_COM_STA,
                })?
            });
        }
        Ok(())
    }
}

impl Drop for Queue {
    fn drop(&mut self) {
        let Some(controller) = self.0.take() else {
            return;
        };
        let Ok(shutdown) = controller.ShutdownQueueAsync() else {
            return;
        };
        // A current-thread queue needs us to keep pumping its final callbacks
        // before uninitializing COM. Never shut down a borrowed dispatcher.
        unsafe {
            let mut msg = MSG::default();
            while matches!(shutdown.Status(), Ok(windows_future::AsyncStatus::Started)) {
                if PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    DispatchMessageW(&msg);
                } else {
                    MsgWaitForMultipleObjectsEx(None, 10, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
                }
            }
        }
    }
}

pub struct Host {
    hwnd: HWND,
    window: DesktopWindowTarget,
    root: ContainerVisual,
    reveal: windows::UI::Composition::CompositionRoundedRectangleGeometry,
    tint: SpriteVisual,
    colors: Option<((u32, u32), u8)>,
    back: SpriteVisual,
    front: SpriteVisual,
    rim: windows::UI::Composition::ShapeVisual,
    rim_brush: windows::UI::Composition::CompositionColorBrush,
    border: Option<(u32, u8)>,
    source: CompositionBrush,
    blur: Option<f32>,
    mask: Option<(D2D_SIZE_U, f32)>,
    span: Option<Span>,
    d3d: ID3D11Device,
    d2d: ID2D1Device,
    compositor: Compositor,
}

impl Host {
    fn origin(&self) -> Vector2 {
        let (x, y) = self.span.map_or((0, 0), |s| s.offset);
        Vector2 {
            X: x as f32,
            Y: y as f32,
        }
    }
    // Visibility is separate from animated opacity. A hidden swap chain may
    // retain the last full-size frame while the next group is being prepared.
    pub fn visible(&self, show: bool) {
        let _ = self.root.SetIsVisible(show);
    }
    #[cfg(test)]
    pub fn is_visible(&self) -> bool {
        self.root.IsVisible().unwrap()
    }
    pub fn reset_motion(&self) {
        for name in ["Size", "Offset"] {
            let _ = self.reveal.StopAnimation(&HSTRING::from(name));
        }
        let _ = self.front.StopAnimation(&HSTRING::from("Opacity"));
        let _ = self.front.SetOpacity(1.);
        let _ = self.root.StopAnimation(&HSTRING::from("Opacity"));
        let _ = self.root.SetOpacity(1.);
        if let Some((size, r)) = self.mask {
            let _ = self.reveal.SetSize(Vector2 {
                X: size.width as f32,
                Y: size.height as f32,
            });
            let _ = self.reveal.SetOffset(self.origin());
            let _ = self.reveal.StopAnimation(&HSTRING::from("CornerRadius"));
            let _ = self.reveal.SetCornerRadius(Vector2 { X: r, Y: r });
        }
    }

    // Reveal a stationary full-resolution panel. Both axes follow the same
    // measured progress, so the edge nearest the tile stays anchored.
    pub fn transition(&self, pivot: (f32, f32), opening: bool, fresh: bool) -> Result<()> {
        let Some((size, radius)) = self.mask else {
            return Err(E_FAIL.into());
        };
        let time = |ms: u32| TimeSpan {
            Duration: i64::from(ms) * 10_000,
        };
        let (w, h) = (size.width as f32, size.height as f32);
        let side = pivot.0 <= 0. || pivot.0 >= w;
        let (cw, ch) = if side {
            (w * 0.14, h * 0.34)
        } else {
            (w * 0.34, h * 0.14)
        };
        let x = (pivot.0 - cw * 0.5).clamp(0., w - cw);
        let y = (pivot.1 - ch * 0.5).clamp(0., h - ch);
        let (x, y, cw, ch) = self.span.map_or((x, y, cw, ch), |span| {
            let (ix, iy, n, m) = span.icon;
            (ix as f32, iy as f32, n as f32, m as f32)
        });
        let start = self.origin();
        let duration = time(if opening { OPEN_MS } else { CLOSE_MS });
        let corners = self.compositor.CreateVector2KeyFrameAnimation()?;
        corners.SetDuration(duration)?;
        let icon_radius = self.span.map_or(radius, |span| {
            cw.min(ch) * f32::from(span.tile_radius) / 256. * (95. / cw.min(ch)).clamp(0.76, 1.)
        });
        let round = |r| Vector2 { X: r, Y: r };
        let size_anim = self.compositor.CreateVector2KeyFrameAnimation()?;
        let offset_anim = self.compositor.CreateVector2KeyFrameAnimation()?;
        size_anim.SetDuration(duration)?;
        offset_anim.SetDuration(duration)?;
        let linear = self.compositor.CreateLinearEasingFunction()?;
        // Preserve the fast initial slope while leaving time for one small rebound.
        let travel = self.compositor.CreateCubicBezierEasingFunction(
            Vector2 { X: 0.24, Y: 0.64 },
            Vector2 { X: 0.42, Y: 1. },
        )?;
        let ease_out = self.compositor.CreateCubicBezierEasingFunction(
            Vector2 { X: 0.17, Y: 0.78 },
            Vector2 { X: 0.31, Y: 1. },
        )?;
        let icon_size = Vector2 { X: cw, Y: ch };
        let icon_origin = Vector2 {
            X: start.X + x,
            Y: start.Y + y,
        };
        if fresh {
            size_anim.InsertKeyFrame(0., icon_size)?;
            offset_anim.InsertKeyFrame(0., icon_origin)?;
            corners.InsertKeyFrame(0., round(icon_radius))?;
        }
        let (extent, origin, target_radius) = if opening {
            (Vector2 { X: w, Y: h }, start, radius)
        } else {
            (icon_size, icon_origin, icon_radius)
        };
        // Only the clip and its outline recoil. Keep the foreground unscaled.
        let smooth = self.compositor.CreateCubicBezierEasingFunction(
            Vector2 { X: 0.35, Y: 0. },
            Vector2 { X: 0.65, Y: 1. },
        )?;
        let amount = if opening { 0.018 } else { -0.013 };
        let recoil_size = Vector2 {
            X: extent.X - (w - cw) * amount,
            Y: extent.Y - (h - ch) * amount,
        };
        let recoil_origin = Vector2 {
            X: origin.X + x * amount,
            Y: origin.Y + y * amount,
        };
        for (anim, target, recoil) in [
            (&size_anim, extent, recoil_size),
            (&offset_anim, origin, recoil_origin),
            (
                &corners,
                round(target_radius),
                round(target_radius - (radius - icon_radius) * amount),
            ),
        ] {
            anim.InsertKeyFrameWithEasingFunction(ARRIVE, target, &travel)?;
            anim.InsertKeyFrameWithEasingFunction(RECOIL, recoil, &smooth)?;
            anim.InsertKeyFrameWithEasingFunction(1., target, &smooth)?;
        }
        let content = self.compositor.CreateScalarKeyFrameAnimation()?;
        content.SetDuration(duration)?;
        if fresh {
            content.InsertKeyFrame(0., 0.)?;
            content.InsertKeyFrame(0.16, 0.)?;
        }
        content.InsertKeyFrameWithEasingFunction(
            if opening { 0.88 } else { 0.22 },
            if opening { 1. } else { 0. },
            &ease_out,
        )?;
        content.InsertKeyFrame(1., if opening { 1. } else { 0. })?;
        let shell = self.compositor.CreateScalarKeyFrameAnimation()?;
        shell.SetDuration(duration)?;
        if fresh {
            shell.InsertKeyFrame(0., if self.span.is_some() { 0. } else { 0.85 })?;
            shell.InsertKeyFrameWithEasingFunction(0.08, 0.98, &linear)?;
        }
        if opening {
            shell.InsertKeyFrame(0.26, 1.)?;
        } else {
            shell.InsertKeyFrame(0.78, 1.)?;
        }
        shell.InsertKeyFrame(1., if opening { 1. } else { 0. })?;
        self.reveal
            .StartAnimation(&HSTRING::from("CornerRadius"), &corners)?;
        self.reveal
            .StartAnimation(&HSTRING::from("Size"), &size_anim)?;
        self.reveal
            .StartAnimation(&HSTRING::from("Offset"), &offset_anim)?;
        self.front
            .StartAnimation(&HSTRING::from("Opacity"), &content)?;
        self.root.StartAnimation(&HSTRING::from("Opacity"), &shell)
    }

    pub fn border(&mut self, border: Option<(u32, u8)>) -> Result<()> {
        if self.border != border {
            let (rgb, alpha) = border.unwrap_or_default();
            self.rim_brush.SetColor(windows::UI::Color {
                A: alpha,
                R: (rgb >> 16) as u8,
                G: (rgb >> 8) as u8,
                B: rgb as u8,
            })?;
            self.border = border;
        }
        Ok(())
    }
    pub fn tint(&mut self, colors: (u32, u32), transparency: u8) -> Result<()> {
        if self.colors == Some((colors, transparency)) {
            return Ok(());
        }
        let brush = self.compositor.CreateLinearGradientBrush()?;
        brush.SetStartPoint(Vector2 { X: 0.014, Y: 0. })?;
        brush.SetEndPoint(Vector2 { X: 0.905, Y: 1.01 })?;
        for (offset, rgb) in [(0., colors.0), (1., colors.1)] {
            let color = windows::UI::Color {
                A: 255,
                R: (rgb >> 16) as u8,
                G: (rgb >> 8) as u8,
                B: rgb as u8,
            };
            brush.ColorStops()?.Append(
                &self
                    .compositor
                    .CreateColorGradientStopWithOffsetAndColor(offset, color)?,
            )?;
        }
        self.tint.SetBrush(&brush)?;
        self.tint.SetOpacity(1. - f32::from(transparency) / 100.)?;
        self.colors = Some((colors, transparency));
        Ok(())
    }
    pub fn new(hwnd: HWND, factory: &ID2D1Factory) -> Result<Self> {
        unsafe {
            let enabled = 1i32;
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                std::ptr::from_ref(&enabled).cast(),
                size_of::<i32>() as u32,
            )?;
            let compositor = Compositor::new()?;
            let mut device = None;
            D3D11CreateDevice(
                None,
                D3D_DRIVER_TYPE_HARDWARE,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                None,
            )?;
            let d3d = device.ok_or(E_FAIL)?;
            let dxgi: IDXGIDevice = d3d.cast()?;
            let d2d = factory.cast::<ID2D1Factory1>()?.CreateDevice(&dxgi)?;
            let root = compositor.CreateContainerVisual()?;
            let reveal = compositor.CreateRoundedRectangleGeometry()?;
            root.SetClip(&compositor.CreateGeometricClipWithGeometry(&reveal)?)?;
            let tint = compositor.CreateSpriteVisual()?;
            root.Children()?.InsertAtTop(&tint)?;
            let back = compositor.CreateSpriteVisual()?;
            let front = compositor.CreateSpriteVisual()?;
            let source = compositor.CreateHostBackdropBrush()?.cast()?;
            root.Children()?.InsertAtBottom(&back)?;
            root.Children()?.InsertAtTop(&front)?;
            let rim = compositor.CreateShapeVisual()?;
            let stroke = compositor.CreateSpriteShapeWithGeometry(&reveal)?;
            stroke.SetStrokeThickness(2.)?;
            let rim_brush = compositor.CreateColorBrushWithColor(windows::UI::Color::default())?;
            stroke.SetStrokeBrush(&rim_brush)?;
            rim.Shapes()?.Append(&stroke)?;

            root.Children()?.InsertAtTop(&rim)?;
            let interop: ICompositorDesktopInterop = compositor.cast()?;
            // Below the native rename EDIT, above the parent's redirected content.
            let window = interop.CreateDesktopWindowTarget(hwnd, false)?;
            Ok(Self {
                hwnd,
                window,
                root,
                reveal,
                rim,
                rim_brush,
                border: None,
                tint,
                colors: None,
                back,
                front,
                source,
                blur: None,
                mask: None,
                span: None,
                d3d,
                d2d,
                compositor,
            })
        }
    }

    pub fn configure(
        &mut self,
        size: D2D_SIZE_U,
        radius: f32,
        blur: Option<f32>,
        span: Option<Span>,
    ) -> Result<()> {
        if self.mask != Some((size, radius)) || self.span != span {
            let (ox, oy) = span.map_or((0, 0), |s| s.offset);
            let (w, h) = span.map_or((size.width as i32, size.height as i32), |s| s.canvas);
            self.front.SetOffset(Vector3 {
                X: ox as f32,
                Y: oy as f32,
                Z: 0.,
            })?;
            let canvas = Vector2 {
                X: w as f32,
                Y: h as f32,
            };
            self.back.SetSize(canvas)?;
            self.tint.SetSize(canvas)?;
            self.rim.SetSize(canvas)?;
            self.root.SetSize(canvas)?;
            self.span = span;
            self.mask = Some((size, radius));
            self.reset_motion();
        }
        let Some(amount) = blur else {
            if self.blur.take().is_some() {
                self.back.SetBrush(None::<&CompositionBrush>)?;
            }
            return Ok(());
        };
        if self.blur != Some(amount) {
            let brush = blur_effect::blur(&self.compositor, &self.source, amount)?;
            self.back.SetBrush(&brush)?;
            // DWM already softens its host backdrop. Fade in that base layer
            // at the low end so zero actually shows a clear window.
            self.back.SetOpacity((amount / 10.).min(1.))?;
            self.blur = Some(amount);
        }
        Ok(())
    }

    pub fn device_lost(&self) -> bool {
        unsafe { self.d3d.GetDeviceRemovedReason().is_err() }
    }

    // A hidden child EDIT leaves its last GDI pixels in the redirected HWND.
    // Clear only that backing store. The swap chain is independent of it.
    pub fn clear_backing(&self, size: D2D_SIZE_U) {
        unsafe {
            let dc = GetDC(Some(self.hwnd));
            if !dc.is_invalid() {
                let _ = PatBlt(dc, 0, 0, size.width as i32, size.height as i32, BLACKNESS);
                ReleaseDC(Some(self.hwnd), dc);
            }
        }
    }

    pub fn detach(&self) {
        let _ = self.window.SetRoot(None::<&Visual>);
        let _ = self.front.SetBrush(None::<&CompositionBrush>);
        unsafe {
            let _ = DwmExtendFrameIntoClientArea(self.hwnd, &MARGINS::default());
        }
    }

    pub fn surface(&self, size: D2D_SIZE_U) -> Result<(ID2D1RenderTarget, IDXGISwapChain1)> {
        unsafe {
            let dxgi: IDXGIDevice = self.d3d.cast()?;
            let factory: IDXGIFactory2 = dxgi.GetAdapter()?.GetParent()?;
            let desc = DXGI_SWAP_CHAIN_DESC1 {
                Width: size.width,
                Height: size.height,
                Format: DXGI_FORMAT_B8G8R8A8_UNORM,
                SampleDesc: DXGI_SAMPLE_DESC {
                    Count: 1,
                    Quality: 0,
                },
                BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
                BufferCount: 2,
                Scaling: DXGI_SCALING_STRETCH,
                SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL,
                AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED,
                ..Default::default()
            };
            let chain = factory.CreateSwapChainForComposition(&self.d3d, &desc, None)?;
            let ctx = self
                .d2d
                .CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let buffer: IDXGISurface = chain.GetBuffer(0)?;
            let props = D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: desc.Format,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
                bitmapOptions: D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW,
                ..Default::default()
            };
            let bitmap = ctx.CreateBitmapFromDxgiSurface(&buffer, Some(&props))?;
            ctx.SetTarget(&bitmap);
            let interop: ICompositorInterop = self.compositor.cast()?;
            let surface = interop.CreateCompositionSurfaceForSwapChain(&chain)?;
            let brush = self.compositor.CreateSurfaceBrushWithSurface(&surface)?;
            let dimensions = Vector2 {
                X: size.width as f32,
                Y: size.height as f32,
            };

            self.front.SetSize(dimensions)?;
            self.front.SetBrush(&brush)?;
            let full = MARGINS {
                cxLeftWidth: -1,
                cxRightWidth: -1,
                cyTopHeight: -1,
                cyBottomHeight: -1,
            };
            DwmExtendFrameIntoClientArea(self.hwnd, &full)?;
            self.clear_backing(size);
            self.window.SetRoot(&self.root)?;
            Ok((ctx.cast()?, chain))
        }
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        self.detach();
        let _ = self.window.Close();
        let _ = self.compositor.Close();
    }
}
