use super::*;
use image::{codecs::gif::GifDecoder, AnimationDecoder, Frames, RgbaImage};
use std::io::Cursor;
use windows::Win32::{
    Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
    UI::WindowsAndMessaging::{
        SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    },
};

const GROUP: &[u8] = include_bytes!("../../icons/guide/group.gif");
const OPEN: &[u8] = include_bytes!("../../icons/guide/open.png");
const RESIZE: &[u8] = include_bytes!("../../icons/guide/resize.gif");

pub(super) fn motion_enabled() -> bool {
    let mut enabled = 1i32;
    unsafe {
        let _ = SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&raw mut enabled).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        );
    }
    enabled != 0
}

fn invalid() -> windows::core::Error {
    windows::core::Error::from(windows::Win32::Foundation::E_FAIL)
}

fn bitmap(target: &ID2D1HwndRenderTarget, mut image: RgbaImage) -> Result<ID2D1Bitmap> {
    // All bundled frames are opaque.
    for pixel in image.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    let size = D2D_SIZE_U {
        width: image.width(),
        height: image.height(),
    };
    unsafe {
        target.CreateBitmap(
            size,
            Some(image.as_ptr().cast()),
            size.width * 4,
            &D2D1_BITMAP_PROPERTIES {
                pixelFormat: D2D1_PIXEL_FORMAT {
                    format: DXGI_FORMAT_B8G8R8A8_UNORM,
                    alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
                },
                dpiX: 96.,
                dpiY: 96.,
            },
        )
    }
}

// Decode one frame at a time. Repeated GIF frames may be merged by the encoder.
struct Clip {
    data: &'static [u8],
    frames: Frames<'static>,
    remaining: u32,
    current: ID2D1Bitmap,
}
fn decode(data: &'static [u8]) -> Result<Frames<'static>> {
    Ok(GifDecoder::new(Cursor::new(data))
        .map_err(|_| invalid())?
        .into_frames())
}
fn upload(target: &ID2D1HwndRenderTarget, frame: image::Frame) -> Result<(ID2D1Bitmap, u32)> {
    let (n, d) = frame.delay().numer_denom_ms();
    Ok((bitmap(target, frame.into_buffer())?, n / d))
}
impl Clip {
    fn new(target: &ID2D1HwndRenderTarget, data: &'static [u8]) -> Result<Self> {
        let mut frames = decode(data)?;
        let first = frames.next().ok_or_else(invalid)?.map_err(|_| invalid())?;
        let (current, remaining) = upload(target, first)?;
        Ok(Self {
            data,
            frames,
            remaining,
            current,
        })
    }
    fn tick(&mut self, target: &ID2D1HwndRenderTarget) -> Result<()> {
        self.remaining = self.remaining.saturating_sub(80);
        if self.remaining == 0 {
            if let Some(frame) = self.frames.next() {
                (self.current, self.remaining) = upload(target, frame.map_err(|_| invalid())?)?;
            } else {
                *self = Self::new(target, self.data)?;
            }
        }
        Ok(())
    }
}
pub(super) struct Guide {
    group: Clip,
    open: ID2D1Bitmap,
    resize: Clip,
}
impl Guide {
    pub(super) fn new(target: &ID2D1HwndRenderTarget) -> Result<Self> {
        Ok(Self {
            group: Clip::new(target, GROUP)?,
            open: bitmap(
                target,
                image::load_from_memory(OPEN)
                    .map_err(|_| invalid())?
                    .into_rgba8(),
            )?,
            resize: Clip::new(target, RESIZE)?,
        })
    }
    pub(super) fn tick(&mut self, target: &ID2D1HwndRenderTarget) -> Result<()> {
        self.group.tick(target)?;
        self.resize.tick(target)
    }
}

impl Frame<'_> {
    pub(super) fn guide(&mut self) {
        let hit = Hit::Playback;
        let button = Area(self.x + self.width - 128., 25., 128., 36.);
        self.fill(
            button,
            7.,
            if self.hover == Some(hit) {
                0x414449
            } else {
                0x313337
            },
        );
        self.center(
            if self.playing {
                "พัก GIF"
            } else {
                "เล่น GIF"
            },
            Font::Hint,
            button,
            CYAN,
        );
        self.target(hit, button);
        let Some(g) = &self.surface.guide else { return };
        for (i, (image, title, a, b)) in [
            (
                &g.group.current,
                "สร้างกลุ่ม",
                "ลากไอคอนบน Desktop ไปวางทับอีกไอคอน",
                "ทั้งสองรายการจะย้ายเข้าโฟลเดอร์กลุ่มจริง",
            ),
            (
                &g.open,
                "เปิดกลุ่ม",
                "คลิกชื่อกลุ่มเพื่อดูรายการ แล้วคลิกไอคอนเพื่อเปิด",
                "ลากรายการออกนอกหน้าต่างเพื่อคืนไปยัง Desktop",
            ),
            (
                &g.resize.current,
                "ปรับขนาดกลุ่ม",
                "ชี้ที่กลุ่มแล้วลากมุมขวาล่างเพื่อปรับขนาด",
                "ปล่อยเพื่อจัดเข้ากริด หรือกด Esc เพื่อยกเลิก",
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let y = 94. + i as f32 * 178.;
            self.fill(self.card(y, 164.), 9., CARD);
            let x = self.x + 290.;
            let w = self.width - 305.;
            unsafe {
                self.surface.target.DrawBitmap(
                    image,
                    Some(&Area(self.x + 14., y + 14., 256., 136.).rect()),
                    1.,
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
            self.fill(Area(x, y + 27., 26., 26.), 13., 0x19363b);
            self.center(
                ["1", "2", "3"][i],
                Font::Tile,
                Area(x, y + 27., 26., 26.),
                CYAN,
            );
            self.text(
                title,
                Font::Strong,
                Area(x + 36., y + 24., w - 36., 32.),
                WHITE,
            );
            self.text(a, Font::Instruction, Area(x, y + 61., w, 40.), WHITE);
            self.text(b, Font::Instruction, Area(x, y + 101., w, 40.), MUTED);
        }
    }
}

#[test]
fn bundled_guide_media() {
    assert_eq!(
        image::load_from_memory(OPEN)
            .unwrap()
            .into_rgba8()
            .dimensions(),
        (384, 204)
    );
    for bytes in [GROUP, RESIZE] {
        let frames = decode(bytes).unwrap().collect_frames().unwrap();
        assert!(frames.len() > 15);
        assert_ne!(frames[0].buffer(), frames.last().unwrap().buffer());
        for f in frames {
            assert_eq!(f.buffer().dimensions(), (384, 204));
            assert!(f.buffer().pixels().all(|p| p[3] == 255));
        }
    }
}
