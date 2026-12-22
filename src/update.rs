use crate::i18n::tr;
use std::{io, os::windows::process::CommandExt, path::PathBuf, process::Command, thread};
use windows::{
    core::{w, HSTRING},
    Win32::UI::WindowsAndMessaging::{MessageBoxW, MB_OK, MB_SETFOREGROUND},
};

pub const TIMER: usize = 740;
fn notify(message: &str) {
    unsafe {
        MessageBoxW(
            None,
            &HSTRING::from(tr(message)),
            w!("DeskNest"),
            MB_OK | MB_SETFOREGROUND,
        );
    }
}
pub fn check(manual: bool) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let system = PathBuf::from(std::env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?);
    thread::Builder::new()
        .name("updates".into())
        .spawn(move || {
            let result =
                Command::new(system.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
                    .creation_flags(0x08000000)
                    .args([
                        "-NoProfile",
                        "-NonInteractive",
                        "-Command",
                        include_str!("update.ps1"),
                    ])
                    .env("DN_BINARY", exe)
                    .env("DN_KEY", include_str!("update-public.xml").trim())
                    .output();
            let status = result.ok().and_then(|r| r.status.code());
            if manual || status == Some(10) {
                notify(match status {
                    Some(0) => "เป็นเวอร์ชันล่าสุดแล้ว",
                    Some(10) => "อัปเดตแล้ว เปิดแอปอีกครั้งเพื่อใช้งาน",
                    Some(11) => "กำลังตรวจอัปเดต",
                    _ => "อัปเดตไม่สำเร็จ",
                });
            }
        })?;
    Ok(())
}
