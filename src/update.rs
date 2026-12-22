use crate::i18n::tr;
use std::{
    io::{self, BufRead, BufReader},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
    thread,
    time::Duration,
};
use windows::{
    core::{w, HSTRING},
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::Com::{
            CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
            COINIT_APARTMENTTHREADED,
        },
        UI::{
            Shell::{CLSID_ProgressDialog, IProgressDialog, PROGDLG_NOCANCEL, PROGDLG_NOTIME},
            WindowsAndMessaging::{MessageBoxW, PostMessageW, MB_OK, MB_SETFOREGROUND, WM_NULL},
        },
    },
};

pub const TIMER: usize = 740;
static RUNNING: AtomicBool = AtomicBool::new(false);
// Only a verified installation can request a restart. Never use the renamed
// process image (.previous) or a path supplied in a window message.
static INSTALLED: OnceLock<PathBuf> = OnceLock::new();
pub fn installed() -> bool {
    INSTALLED.get().is_some()
}
pub fn relaunch() -> io::Result<()> {
    if let Some(path) = INSTALLED.get() {
        Command::new(path).spawn()?;
    }
    Ok(())
}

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

struct Progress(IProgressDialog);
impl Drop for Progress {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.StopProgressDialog();
        }
    }
}
impl Progress {
    fn start() -> Option<Self> {
        unsafe {
            let dialog: IProgressDialog =
                CoCreateInstance(&CLSID_ProgressDialog, None, CLSCTX_INPROC_SERVER).ok()?;
            dialog.SetTitle(w!("DeskNest")).ok()?;
            dialog
                .StartProgressDialog(None, None, PROGDLG_NOCANCEL | PROGDLG_NOTIME, None)
                .ok()?;
            Some(Self(dialog))
        }
    }
    fn show(&self, text: &str, detail: &str, percent: u32) {
        unsafe {
            let _ = self.0.SetLine(1, &HSTRING::from(tr(text)), false, None);
            let _ = self.0.SetLine(2, &HSTRING::from(detail), false, None);
            let _ = self.0.SetProgress(percent, 100);
        }
    }
}

fn download_line(done: u64, total: Option<u64>) -> (String, u32) {
    let mb = done as f64 / 1_048_576.;
    match total.filter(|n| *n > 0) {
        Some(n) => {
            let pct = (done.saturating_mul(100) / n).min(100) as u32;
            (
                format!("{pct}%   ·   {mb:.2} / {:.2} MiB", n as f64 / 1_048_576.),
                pct,
            )
        }
        None => (format!("{mb:.2} MiB"), 0),
    }
}
fn run(system: &Path, exe: &Path, mut report: impl FnMut(&str)) -> io::Result<Option<i32>> {
    let mut child = Command::new(system.join(r"System32\WindowsPowerShell\v1.0\powershell.exe"))
        .creation_flags(0x08000000)
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            include_str!("update.ps1"),
        ])
        .env("DN_BINARY", exe)
        .env("DN_KEY", include_str!("update-public.xml").trim())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .stdin(Stdio::null())
        .spawn()?;
    if let Some(out) = child.stdout.take() {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            report(&line);
        }
    }
    Ok(child.wait()?.code())
}

fn worker(system: &Path, exe: PathBuf, manual: bool, hwnd: usize) {
    let mut progress = if manual { Progress::start() } else { None };
    if let Some(p) = &progress {
        p.show("กำลังตรวจอัปเดต", "DeskNest", 0);
    }
    let mut found = false;
    let mut version = String::new();
    let result = run(system, &exe, |line| {
        if let Some(tag) = line.strip_prefix("download ") {
            found = true;
            version = format!("DeskNest {tag}");
            if progress.is_none() {
                progress = Progress::start();
            }
        }
        let Some(p) = &progress else { return };
        match line {
            "verify" => p.show("กำลังตรวจสอบลายเซ็น", &version, 100),
            "install" => p.show("กำลังติดตั้ง", &version, 100),
            _ if line.starts_with("download ") => p.show("กำลังดาวน์โหลด", &version, 0),
            _ => {
                if let Some((done, total)) =
                    line.strip_prefix("bytes ").and_then(|s| s.split_once(' '))
                {
                    if let Ok(done) = done.parse() {
                        let (detail, pct) = download_line(done, total.parse().ok());
                        p.show("กำลังดาวน์โหลด", &format!("{version}   ·   {detail}"), pct);
                    }
                }
            }
        }
    });
    if matches!(result, Ok(Some(10))) {
        if let Some(p) = &progress {
            p.show("อัปเดตสำเร็จ กำลังเปิด DeskNest ใหม่", &version, 100);
            thread::sleep(Duration::from_millis(1100));
        }
        drop(progress);
        let _ = INSTALLED.set(exe);
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as _)), WM_NULL, WPARAM(0), LPARAM(0));
        }
    } else if manual || found {
        drop(progress);
        notify(match result {
            Ok(Some(0)) => "เป็นเวอร์ชันล่าสุดแล้ว",
            Ok(Some(11)) => "กำลังตรวจอัปเดต",
            _ => "อัปเดตไม่สำเร็จ",
        });
    }
}
pub fn check(hwnd: HWND, manual: bool) -> io::Result<()> {
    let exe = std::env::current_exe()?;
    let system = PathBuf::from(std::env::var_os("SystemRoot").ok_or(io::ErrorKind::NotFound)?);
    if installed() || RUNNING.swap(true, Ordering::AcqRel) {
        return Ok(());
    }
    let raw = hwnd.0 as usize;
    let task = thread::Builder::new()
        .name("updates".into())
        .spawn(move || {
            let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok() };
            worker(&system, exe, manual, raw);
            if com {
                unsafe {
                    CoUninitialize();
                }
            }
            RUNNING.store(false, Ordering::Release);
        });
    if task.is_err() {
        RUNNING.store(false, Ordering::Release);
    }
    task.map(|_| ())
}
#[test]
fn progress_uses_actual_bytes() {
    assert_eq!(
        download_line(524288, Some(1048576)),
        ("50%   ·   0.50 / 1.00 MiB".into(), 50)
    );
    assert_eq!(download_line(524288, None), ("0.50 MiB".into(), 0));
    assert_eq!(download_line(123, Some(123)).1, 100);
}
