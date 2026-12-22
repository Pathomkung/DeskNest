//! Standard Unicode edit control for native IME, text selection and clipboard support.
use crate::settings::{Palette, Settings};
use std::cell::Cell;
use windows::{
    core::{w, Owned, HSTRING},
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, WPARAM},
        Graphics::Gdi::{
            CreateFontW, GetStockObject, InvalidateRect, SetBkColor, SetDCBrushColor, SetTextColor,
            CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, DC_BRUSH, DEFAULT_CHARSET, DEFAULT_PITCH,
            FW_SEMIBOLD, HDC, HFONT, OUT_DEFAULT_PRECIS,
        },
        UI::{
            Controls::{EM_LIMITTEXT, EM_SETSEL},
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{GetFocus, SetFocus},
            WindowsAndMessaging::{
                CreateWindowExW, DestroyWindow, GetForegroundWindow, GetParent,
                GetWindowTextLengthW, GetWindowTextW, SendMessageW, SetWindowPos, SetWindowTextW,
                ShowWindow, ES_AUTOHSCROLL, ES_CENTER, HMENU, SWP_NOACTIVATE, SWP_NOZORDER,
                SW_HIDE, SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE, WM_SETFONT, WS_CHILD, WS_TABSTOP,
            },
        },
    },
};

// WM_CTLCOLOREDIT can reenter the owner while it is configuring the popup.
// Keep just the native colors on its UI thread, independent of the App borrow.
thread_local! {
    static COLORS: Cell<(COLORREF, COLORREF)> = Cell::new(edit_colors(Settings::default().palette()));
}

pub(crate) fn background(palette: Palette) -> u32 {
    if palette.light {
        0xffffff
    } else {
        palette.bottom
    }
}

fn edit_colors(palette: Palette) -> (COLORREF, COLORREF) {
    let bgr = |rgb: u32| COLORREF(rgb.swap_bytes() >> 8);
    (bgr(palette.ink), bgr(background(palette)))
}

pub struct Edit {
    pub hwnd: HWND,
    parent: HWND,
    font: Option<Owned<HFONT>>,
    font_height: i32,
}

impl Edit {
    pub fn new(parent: HWND) -> Result<Self, String> {
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                w!(""),
                WS_CHILD | WS_TABSTOP | WINDOW_STYLE((ES_CENTER | ES_AUTOHSCROLL) as u32),
                0,
                0,
                0,
                0,
                Some(parent),
                Some(HMENU(15usize as _)),
                None,
                None,
            )
        }
        .map_err(|e| format!("สร้างช่องพิมพ์ชื่อไม่ได้ ({e})"))?;
        let mut edit = Self {
            hwnd,
            parent,
            font: None,
            font_height: 0,
        };
        unsafe { SendMessageW(hwnd, EM_LIMITTEXT, Some(WPARAM(100)), None) };
        edit.configure(&Settings::default());
        edit.layout(unsafe { GetDpiForWindow(parent) } as f32 / 96.0, (0, 0));
        Ok(edit)
    }

    pub fn configure(&mut self, settings: &Settings) {
        let colors = edit_colors(settings.palette());
        if COLORS.replace(colors) != colors {
            unsafe {
                let _ = InvalidateRect(Some(self.hwnd), None, true);
            }
        }
    }

    pub fn layout(&mut self, scale: f32, offset: (i32, i32)) {
        let px = |value: f32| (value * scale).round() as i32;
        let height = px(17.0);
        unsafe {
            let _ = SetWindowPos(
                self.hwnd,
                None,
                px(64.0) + offset.0,
                px(18.0) + offset.1,
                px(186.0),
                px(28.0),
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
            if self.font_height == height {
                return;
            }
            let font = CreateFontW(
                -height,
                0,
                0,
                0,
                FW_SEMIBOLD.0 as i32,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                DEFAULT_PITCH.0 as u32,
                w!("Segoe UI"),
            );
            if !font.is_invalid() {
                // WM_SETFONT borrows the handle until the next font or control destruction.
                SendMessageW(
                    self.hwnd,
                    WM_SETFONT,
                    Some(WPARAM(font.0 as usize)),
                    Some(LPARAM(1)),
                );
                self.font = Some(Owned::new(font));
                self.font_height = height;
            }
        }
    }

    pub fn show(&self, text: &str) {
        unsafe {
            let _ = SetWindowTextW(self.hwnd, &HSTRING::from(text));
            let _ = ShowWindow(self.hwnd, SW_SHOW);
            let _ = SetFocus(Some(self.hwnd));
        }
        self.select_all();
    }

    pub fn select_all(&self) {
        unsafe { SendMessageW(self.hwnd, EM_SETSEL, Some(WPARAM(0)), Some(LPARAM(-1))) };
    }

    pub fn clear(&self) {
        unsafe {
            let _ = SetWindowTextW(self.hwnd, w!(""));
            let _ = SetFocus(Some(self.hwnd));
        }
    }

    pub fn text(&self) -> String {
        unsafe {
            let len = GetWindowTextLengthW(self.hwnd).max(0) as usize;
            let mut buf = vec![0; len + 1];
            let copied = GetWindowTextW(self.hwnd, &mut buf).max(0) as usize;
            String::from_utf16_lossy(&buf[..copied])
        }
    }

    pub fn hide(&self) {
        unsafe {
            if GetFocus() == self.hwnd && GetForegroundWindow() == self.parent {
                let _ = SetFocus(Some(self.parent));
            }
            let _ = ShowWindow(self.hwnd, SW_HIDE);
        }
    }
}

impl Drop for Edit {
    fn drop(&mut self) {
        // A destroyed parent has already released its child windows.
        unsafe {
            if GetParent(self.hwnd).ok() == Some(self.parent) {
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }
}

/// Return the stock DC brush for WM_CTLCOLOREDIT. COLORREF byte order is BGR.
pub fn color(wparam: WPARAM) -> LRESULT {
    let dc = HDC(wparam.0 as _);
    let (fg, bg) = COLORS.get();
    unsafe {
        SetTextColor(dc, fg);
        SetBkColor(dc, bg);
        SetDCBrushColor(dc, bg);
        LRESULT(GetStockObject(DC_BRUSH).0 as isize)
    }
}
