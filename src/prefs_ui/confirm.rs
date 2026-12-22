//! Modal prompts share the Settings renderer and updater window chrome.
use super::*;
use crate::i18n::tr;

const CANCEL: Area = Area(24., 199., 140., 42.);
const ACCEPT: Area = Area(174., 199., 216., 42.);
pub(crate) enum Prompt {
    Reset,
    Ungroup,
    Delete(String),
}
impl Prompt {
    fn title(&self) -> &'static str {
        match self {
            Self::Reset => "คืนค่าเริ่มต้น",
            Self::Ungroup => "แยกกลุ่ม",
            Self::Delete(_) => "ลบกลุ่มเปล่า",
        }
    }
    fn message(&self) -> String {
        match self {
            Self::Reset => {
                tr("คืนการตั้งค่า DeskNest ทั้งหมดเป็นค่าเริ่มต้นหรือไม่\nกลุ่มและไฟล์ของคุณจะยังอยู่เหมือนเดิม").into()
            }
            Self::Ungroup => tr("ย้ายทุกรายการกลับไปที่ Desktop แล้วลบโฟลเดอร์กลุ่มที่ว่างหรือไม่").into(),
            Self::Delete(name) => {
                let short = if name.chars().count() > 36 {
                    format!(
                        "{}…{}",
                        name.chars().take(22).collect::<String>(),
                        name.chars()
                            .skip(name.chars().count() - 12)
                            .collect::<String>()
                    )
                } else {
                    name.clone()
                };
                tr("ลบกลุ่มเปล่า “{title}” ออกจาก Desktop หรือไม่").replace("{title}", &short)
            }
        }
    }
}
#[derive(PartialEq, Clone, Copy)]
enum Button {
    Close,
    Cancel,
    Accept,
}
struct Question {
    ui: Ui,
    prompt: Prompt,
    focus: Button,
    hover: Option<Button>,
    pressed: Option<Button>,
    answer: Option<bool>,
}
thread_local! {static ACTIVE:RefCell<Option<Question>>=const{RefCell::new(None)};}
fn question<T>(f: impl FnOnce(&mut Question) -> T) -> Option<T> {
    ACTIVE.with(|cell| cell.try_borrow_mut().ok()?.as_mut().map(f))
}
impl Question {
    unsafe fn new(owner: Option<HWND>, prompt: Prompt) -> Result<Self> {
        let title = windows::core::HSTRING::from(tr(prompt.title()));
        let ui = create_panel(
            w!("DeskNest.Confirm"),
            PCWSTR(title.as_ptr()),
            owner,
            Some(process),
        )?;
        Ok(Self {
            ui,
            prompt,
            focus: Button::Cancel,
            hover: None,
            pressed: None,
            answer: None,
        })
    }
    fn hit(&self, x: i32, y: i32) -> Option<Button> {
        [
            (CLOSE, Button::Close),
            (CANCEL, Button::Cancel),
            (ACCEPT, Button::Accept),
        ]
        .into_iter()
        .find(|(a, _)| a.contains(x as f32 / self.ui.scale, y as f32 / self.ui.scale))
        .map(|(_, b)| b)
    }
    fn paint(&mut self) -> Result<()> {
        let (glyph, accent) = match self.prompt {
            Prompt::Delete(_) => ("\u{e74d}", 0xff998a),
            Prompt::Ungroup => ("\u{e8a7}", 0xffc27f),
            Prompt::Reset => ("\u{e777}", CYAN),
        };
        let title = self.prompt.title();
        let message = self.prompt.message();
        paint_panel(&mut self.ui, |f| {
            f.shade(Area(0., 0., W, H), 0., 0x292b30, 0x1e1f22);
            f.logo(18., 16., 21.);
            f.text("DeskNest", Font::Tile, Area(46., 12., 100., 28.), WHITE);
            if self.hover == Some(Button::Close) {
                f.fill(CLOSE, 8., 0x48494e);
            }
            f.center("\u{e8bb}", Font::Mark, CLOSE, MUTED);
            let badge = Area(W / 2. - 21., 44., 42., 42.);
            f.tint(badge, 21., accent, accent, 0.13);
            f.stroke(badge, 21., accent, 0.38, 1.);
            f.center(glyph, Font::Icon, badge, accent);
            f.center(title, Font::Status, Area(12., 89., W - 24., 34.), WHITE);
            f.center(
                &message,
                Font::Instruction,
                Area(22., 123., W - 44., 66.),
                MUTED,
            );
            for (button, rect, text) in [
                (Button::Cancel, CANCEL, "ยกเลิก"),
                (Button::Accept, ACCEPT, title),
            ] {
                let primary = button == Button::Accept;
                f.fill(rect, 9., if primary { accent } else { 0x383a40 });
                if self.hover == Some(button) {
                    let c = if self.pressed == Some(button) {
                        0
                    } else {
                        WHITE
                    };
                    f.tint(rect, 9., c, c, 0.14);
                }
                f.center(
                    text,
                    Font::Strong,
                    rect,
                    if primary { 0x15161a } else { WHITE },
                );
                if self.focus == button {
                    let Area(x, y, w, h) = rect;
                    f.stroke(Area(x - 3., y - 3., w + 6., h + 6.), 12., WHITE, 0.78, 1.5);
                }
            }
        })
    }
    fn key(&mut self, key: usize) {
        match VIRTUAL_KEY(key as u16) {
            VK_ESCAPE => self.answer = Some(false),
            VK_RETURN | VK_SPACE => self.answer = Some(self.focus == Button::Accept),
            VK_LEFT => self.focus = Button::Cancel,
            VK_RIGHT => self.focus = Button::Accept,
            VK_TAB => {
                self.focus = if self.focus == Button::Cancel {
                    Button::Accept
                } else {
                    Button::Cancel
                }
            }
            _ => {}
        }
    }
}
pub(crate) fn ask(owner: HWND, prompt: Prompt) -> bool {
    unsafe {
        if question(|_| ()).is_some() {
            return false;
        }
        let Ok(dialog) = Question::new(Some(owner), prompt) else {
            return false;
        };
        run_modal(owner, dialog)
    }
}

unsafe fn run_modal(owner: HWND, dialog: Question) -> bool {
    let hwnd = dialog.ui.hwnd;
    ACTIVE.with(|p| p.replace(Some(dialog)));
    let enabled = IsWindowEnabled(owner).as_bool();
    let _ = EnableWindow(owner, false);
    let _ = ShowWindow(hwnd, SW_SHOW);
    let _ = SetForegroundWindow(hwnd);
    let _ = SetFocus(Some(hwnd));
    let mut msg = MSG::default();
    // Leave queued tile gestures and app commands for the outer event loop.
    while question(|q| q.answer.is_none()) == Some(true) && IsWindow(Some(hwnd)).as_bool() {
        let result = GetMessageW(&mut msg, Some(hwnd), 0, 0).0;
        if result <= 0 {
            if result == 0 {
                PostQuitMessage(msg.wParam.0 as i32);
            }
            break;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
    let accepted = ACTIVE
        .with(|p| p.take())
        .and_then(|q| q.answer)
        .unwrap_or(false);
    if enabled {
        let _ = EnableWindow(owner, true);
    }
    let _ = DestroyWindow(hwnd);
    accepted
}
unsafe extern "system" fn process(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let x = lp.0 as i16 as i32;
    let y = (lp.0 >> 16) as i16 as i32;
    match msg {
        WM_NCCALCSIZE => return LRESULT(0),
        WM_ERASEBKGND => return LRESULT(1),
        WM_NCHITTEST => {
            let mut r = RECT::default();
            let _ = GetWindowRect(hwnd, &mut r);
            if question(|q| {
                y - r.top < (44. * q.ui.scale) as i32 && q.hit(x - r.left, y - r.top).is_none()
            }) == Some(true)
            {
                return LRESULT(HTCAPTION as _);
            }
            return LRESULT(HTCLIENT as _);
        }
        WM_PAINT => {
            let mut ps = PAINTSTRUCT::default();
            let _ = BeginPaint(hwnd, &mut ps);
            question(|q| {
                if q.paint().is_err() {
                    q.answer = Some(false)
                }
            });
            let _ = EndPaint(hwnd, &ps);
            return LRESULT(0);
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
        }
        WM_MOUSEMOVE => {
            if question(|q| {
                let old = q.hover;
                q.hover = q.hit(x, y);
                old == q.hover
            }) == Some(true)
            {
                return LRESULT(0);
            }
            let mut t = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as _,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                ..Default::default()
            };
            let _ = TrackMouseEvent(&mut t);
        }
        0x02a3 => {
            question(|q| q.hover = None);
        }
        WM_LBUTTONDOWN => {
            question(|q| q.pressed = q.hit(x, y));
            SetCapture(hwnd);
        }
        WM_CAPTURECHANGED => {
            question(|q| q.pressed = None);
        }
        WM_LBUTTONUP => {
            question(|q| {
                if let Some(b) = q.pressed.take().filter(|b| Some(*b) == q.hit(x, y)) {
                    q.answer = Some(b == Button::Accept)
                }
            });
            if GetCapture() == hwnd {
                let _ = ReleaseCapture();
            }
        }
        WM_KEYDOWN => {
            question(|q| q.key(wp.0));
        }
        WM_CLOSE => {
            question(|q| q.answer = Some(false));
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        }
        _ => return DefWindowProcW(hwnd, msg, wp, lp),
    }
    let _ = InvalidateRect(Some(hwnd), None, false);
    LRESULT(0)
}

#[test]
#[ignore = "Renders native confirmation windows without executing any action"]
fn native_prompts() {
    unsafe {
        for prompt in [
            Prompt::Reset,
            Prompt::Ungroup,
            Prompt::Delete("Tools".into()),
        ] {
            let mut q = Question::new(None, prompt).unwrap();
            q.paint().unwrap();
            let hit = |x: f32| q.hit((x * q.ui.scale) as i32, (219. * q.ui.scale) as i32);
            assert!(hit(95.) == Some(Button::Cancel));
            assert!(hit(250.) == Some(Button::Accept));
            assert!(hit(169.).is_none());
            q.key(VK_RETURN.0 as _);
            assert_eq!(q.answer, Some(false));
            q.key(VK_TAB.0 as _);
            q.key(VK_SPACE.0 as _);
            assert_eq!(q.answer, Some(true));
            q.key(VK_ESCAPE.0 as _);
            assert_eq!(q.answer, Some(false));
            DestroyWindow(q.ui.hwnd).unwrap();
        }
    }
}
