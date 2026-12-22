//! Notification area, Win32 popup menus and activation of an existing instance.
use std::{mem::size_of, thread, time::Duration};
use windows::{
    core::{w, HSTRING, PCWSTR},
    Win32::{
        Foundation::{
            CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HWND, LPARAM, POINT, WPARAM,
        },
        System::{DataExchange::COPYDATASTRUCT, Threading::CreateMutexW},
        UI::{
            Shell::{
                Shell_NotifyIconGetRect, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP,
                NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETFOCUS, NIM_SETVERSION, NINF_KEY,
                NIN_SELECT, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, NOTIFYICON_VERSION_4,
            },
            WindowsAndMessaging::{
                AllowSetForegroundWindow, AppendMenuW, CreatePopupMenu, DestroyMenu, FindWindowW,
                GetCursorPos, GetSystemMetrics, GetWindowThreadProcessId, PostMessageW,
                RegisterWindowMessageW, SendMessageTimeoutW, SetForegroundWindow, TrackPopupMenu,
                HICON, HMENU, MF_CHECKED, MF_SEPARATOR, MF_STRING, SMTO_ABORTIFHUNG, SMTO_BLOCK,
                SMTO_ERRORONEXIT, SM_MENUDROPALIGNMENT, TPM_LEFTALIGN, TPM_NONOTIFY, TPM_RETURNCMD,
                TPM_RIGHTALIGN, TPM_RIGHTBUTTON, TPM_WORKAREA, WM_APP, WM_CONTEXTMENU, WM_COPYDATA,
                WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
            },
        },
    },
};

pub const TRAY_MSG: u32 = WM_APP + 42;
const ICON_ID: u32 = 1;
const NIN_KEYSELECT: u32 = NIN_SELECT | NINF_KEY;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    NewGroup,
    Library,
    Picker,
    ToggleConfirm,
    TogglePause,
    Settings,
    Exit,
}

struct Menu(HMENU);

impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

/// Coordinates are physical screen pixels. A zero command ID separates sections.
pub fn confirm_delete(hwnd: HWND, title: &str) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::*;
    unsafe {
        MessageBoxW(
            Some(hwnd),
            &HSTRING::from(
                crate::i18n::tr("ลบกลุ่มเปล่า “{title}” ออกจาก Desktop หรือไม่")
                    .replace("{title}", title),
            ),
            &windows::core::HSTRING::from(crate::i18n::tr("ลบกลุ่มเปล่า")),
            MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2,
        ) == IDYES
    }
}
pub fn menu(hwnd: HWND, x: i32, y: i32, items: &[(u32, &str)]) -> Option<u32> {
    popup(hwnd, x, y, items, |_| false)
}

pub(crate) fn popup(
    hwnd: HWND,
    x: i32,
    y: i32,
    items: &[(u32, &str)],
    checked: impl Fn(u32) -> bool,
) -> Option<u32> {
    if items.is_empty() {
        return None;
    }
    unsafe {
        let menu = Menu(CreatePopupMenu().ok()?);
        for &(id, label) in items {
            let style = if id == 0 {
                MF_SEPARATOR
            } else if checked(id) {
                MF_STRING | MF_CHECKED
            } else {
                MF_STRING
            };
            let (name, shortcut) = label.split_at(label.find('\t').unwrap_or(label.len()));
            let text =
                HSTRING::from(format!("{}{shortcut}", crate::i18n::tr(name)).replace('&', "&&"));
            AppendMenuW(menu.0, style, id as usize, &text).ok()?;
        }
        let align = if GetSystemMetrics(SM_MENUDROPALIGNMENT) != 0 {
            TPM_RIGHTALIGN
        } else {
            TPM_LEFTALIGN
        };
        // A foreground owner and the trailing WM_NULL let the Shell dismiss and
        // reopen a tray menu normally, even if the owner popup was hidden.
        let _ = SetForegroundWindow(hwnd);
        let command = TrackPopupMenu(
            menu.0,
            align | TPM_RIGHTBUTTON | TPM_NONOTIFY | TPM_RETURNCMD | TPM_WORKAREA,
            x,
            y,
            None,
            hwnd,
            None,
        )
        .0 as u32;
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        (command != 0).then_some(command)
    }
}

pub struct Tray {
    data: NOTIFYICONDATAW,
    taskbar: u32,
}

impl Tray {
    /// The window class owns the shared HICON for the lifetime of this tray icon.
    pub fn new(hwnd: HWND, icon: HICON) -> Result<Self, String> {
        let taskbar = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
        if taskbar == 0 {
            return Err("ลงทะเบียนข้อความของแถบงานไม่ได้".into());
        }
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: ICON_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP,
            uCallbackMessage: TRAY_MSG,
            hIcon: icon,
            ..Default::default()
        };
        let tip = "DeskNest";
        for (dest, code) in data.szTip.iter_mut().zip(tip.encode_utf16()) {
            *dest = code;
        }
        data.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        let tray = Self { data, taskbar };
        if !tray.add() {
            return Err("เพิ่มไอคอน DeskNest ในถาดระบบไม่ได้".into());
        }
        Ok(tray)
    }

    fn add(&self) -> bool {
        unsafe {
            if !Shell_NotifyIconW(NIM_ADD, &self.data).as_bool()
                && !Shell_NotifyIconW(NIM_MODIFY, &self.data).as_bool()
            {
                return false;
            }
            // Explorer forgets the callback version whenever it recreates the taskbar.
            let _ = Shell_NotifyIconW(NIM_SETVERSION, &self.data);
        }
        true
    }

    pub fn taskbar_message(&self) -> u32 {
        self.taskbar
    }

    pub fn restore(&self) {
        self.add();
    }

    fn anchor(&self) -> Option<POINT> {
        let id = NOTIFYICONIDENTIFIER {
            cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32,
            hWnd: self.data.hWnd,
            uID: ICON_ID,
            ..Default::default()
        };
        let mut pt = POINT::default();
        unsafe {
            if let Ok(rect) = Shell_NotifyIconGetRect(&id) {
                pt.x = rect.left + (rect.right - rect.left) / 2;
                pt.y = rect.top + (rect.bottom - rect.top) / 2;
            } else {
                GetCursorPos(&mut pt).ok()?;
            }
        }
        Some(pt)
    }

    pub fn event(
        &self,
        wparam: WPARAM,
        lparam: LPARAM,
        confirm: bool,
        paused: bool,
    ) -> Option<Action> {
        let event = lparam.0 as u32;
        let id = event >> 16;
        // v4 packs the ID in lParam; older callbacks send the ID in wParam.
        let context = match (id, event & 0xffff) {
            (ICON_ID, NIN_SELECT | NIN_KEYSELECT) => return Some(Action::Library),
            (ICON_ID, WM_CONTEXTMENU) => self.anchor()?,
            (0, WM_LBUTTONUP) if wparam.0 == ICON_ID as usize => return Some(Action::Library),
            (0, WM_RBUTTONUP) if wparam.0 == ICON_ID as usize => self.anchor()?,
            _ => return None,
        };
        let items = [
            (7, "สร้างกลุ่มใหม่"),
            (1, "กลุ่มบน Desktop"),
            (2, "เลือกไอคอนเพื่อสร้างกลุ่ม"),
            (0, ""),
            (3, "ถามก่อนย้ายเข้ากลุ่มเดิม"),
            (4, "พักการจัดกลุ่มบน Desktop"),
            (0, ""),
            (6, "ตั้งค่า DeskNest…"),
            (5, "ออกจาก DeskNest"),
        ];
        let choice = popup(self.data.hWnd, context.x, context.y, &items, |id| {
            (id == 3 && confirm) || (id == 4 && paused)
        });
        match choice {
            Some(7) => Some(Action::NewGroup),
            Some(1) => Some(Action::Library),
            Some(2) => Some(Action::Picker),
            Some(3) => Some(Action::ToggleConfirm),
            Some(4) => Some(Action::TogglePause),
            Some(6) => Some(Action::Settings),
            Some(5) => Some(Action::Exit),
            _ => {
                unsafe {
                    let _ = Shell_NotifyIconW(NIM_SETFOCUS, &self.data);
                }
                None
            }
        }
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
        }
    }
}

pub fn class_name(demo: bool) -> PCWSTR {
    if demo {
        w!("DeskNest.Native.Demo")
    } else {
        w!("DeskNest.Native")
    }
}

const OPEN_GROUP: usize = u32::from_le_bytes(*b"DN01") as usize;
const MAX_REQUEST: usize = 4 * 255 + 1;

pub struct Instance(HANDLE);

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}

impl Instance {
    pub fn acquire(demo: bool, open: Option<&str>) -> Result<Option<Self>, String> {
        let name = if demo {
            w!("Local\\DeskNest.SingleInstance.Demo")
        } else {
            w!("Local\\DeskNest.SingleInstance")
        };
        // Existence of the handle is the lock. It is not owned by a thread.
        let handle = unsafe { CreateMutexW(None, false, name) }.map_err(|e| e.to_string())?;
        let existing = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let instance = Self(handle);
        if !existing {
            return Ok(Some(instance));
        }
        // The first process may still be creating its window.
        for _ in 0..50 {
            if let Ok(hwnd) = unsafe { FindWindowW(class_name(demo), PCWSTR::null()) } {
                return forward(hwnd, open.unwrap_or_default()).map(|_| None);
            }
            thread::sleep(Duration::from_millis(40));
        }
        Err("DeskNest กำลังเริ่มทำงานอยู่ กรุณาลองอีกครั้ง".into())
    }
}

fn forward(hwnd: HWND, name: &str) -> Result<(), String> {
    // Forward only a group name or an exact reserved token, never command lines or paths.
    let mut bytes = name.as_bytes().to_vec();
    bytes.push(0);
    if decode(&bytes).is_none() {
        bytes = vec![0];
    }
    let request = COPYDATASTRUCT {
        dwData: OPEN_GROUP,
        cbData: bytes.len() as u32,
        lpData: bytes.as_mut_ptr().cast(),
    };
    let mut reply = 0;
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if pid != 0 {
            let _ = AllowSetForegroundWindow(pid);
        }
        let sent = SendMessageTimeoutW(
            hwnd,
            WM_COPYDATA,
            WPARAM(0),
            LPARAM(std::ptr::from_ref(&request) as isize),
            SMTO_BLOCK | SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
            1800,
            Some(&mut reply),
        );
        if sent.0 != 0 && reply == 1 {
            return Ok(());
        }
    }
    Err("DeskNest ที่เปิดอยู่ไม่ตอบสนอง".into())
}

fn decode(bytes: &[u8]) -> Option<&str> {
    if bytes.len() > MAX_REQUEST {
        return None;
    }
    let name = std::str::from_utf8(bytes.strip_suffix(&[0])?).ok()?;
    if matches!(name, ":settings:" | ":new-group:") {
        return Some(name);
    }
    if name.encode_utf16().count() > 255
        || matches!(name, "." | "..")
        || name.contains(['/', '\\', ':'])
        || name.chars().any(char::is_control)
    {
        return None;
    }
    Some(name)
}

/// # Safety
/// Call only inside the receiving window procedure with the original message
/// parameters. Windows owns the WM_COPYDATA buffer for the duration of the call.
pub unsafe fn receive(msg: u32, _wparam: WPARAM, lparam: LPARAM) -> Option<String> {
    if msg != WM_COPYDATA || lparam.0 == 0 {
        return None;
    }
    let payload = unsafe { (lparam.0 as *const COPYDATASTRUCT).read_unaligned() };
    let len = payload.cbData as usize;
    if payload.dwData != OPEN_GROUP || !(1..=MAX_REQUEST).contains(&len) || payload.lpData.is_null()
    {
        return None;
    }
    let bytes = unsafe { std::slice::from_raw_parts(payload.lpData.cast::<u8>(), len) };
    decode(bytes).map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_request_accepts_only_the_exact_reserved_token() {
        assert_eq!(decode(b":settings:\0"), Some(":settings:"));
        assert_eq!(decode(b":new-group:\0"), Some(":new-group:"));
        for invalid in [
            ":new-group:args\0",
            ":settings\0",
            ":Settings:\0",
            ":settings:args\0",
            "x:settings:\0",
            ":settings:\0x\0",
        ] {
            assert_eq!(decode(invalid.as_bytes()), None);
        }
    }

    #[test]
    fn activates_library_or_group_without_accepting_paths_or_commands() {
        assert_eq!(decode(b"\0"), Some(""));
        assert_eq!(decode("กลุ่ม 2\0".as_bytes()), Some("กลุ่ม 2"));
        for bad in [
            "..\0",
            "C:\\file\0",
            "a/b\0",
            "name\0--new-group-at\0",
            "unterminated",
        ] {
            assert_eq!(decode(bad.as_bytes()), None);
        }
        assert!(decode(&[255, 0]).is_none());
        assert!(decode(format!("{}\0", "a".repeat(256)).as_bytes()).is_none());
    }
}
