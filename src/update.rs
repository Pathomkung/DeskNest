use std::{
    io::{self, BufRead, BufReader},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, Ordering},
        Mutex, OnceLock,
    },
    thread,
    time::Duration,
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, WPARAM},
    UI::WindowsAndMessaging::{PostMessageW, WM_APP, WM_NULL},
};

pub const CHANGED: u32 = WM_APP + 56;
#[derive(Clone, Debug, PartialEq)]
pub enum Stage {
    Check,
    Download(String, Option<u32>),
    Verify,
    Install,
    Restart,
    Current,
    Failed,
    Busy,
}
#[derive(Clone)]
pub struct Status {
    pub stage: Stage,
    pub version: String,
    pub manual: bool,
    pub visible: bool,
}
static STATUS: Mutex<Option<Status>> = Mutex::new(None);
pub fn snapshot() -> Option<Status> {
    STATUS.lock().ok()?.clone()
}
pub fn hide() {
    if let Ok(mut guard) = STATUS.lock() {
        if let Some(s) = guard.as_mut() {
            s.visible = false;
        }
    }
}
fn publish(hwnd: usize, change: impl FnOnce(&mut Status)) {
    if let Ok(mut guard) = STATUS.lock() {
        if let Some(s) = guard.as_mut() {
            change(s);
            if s.visible {
                unsafe {
                    let _ = PostMessageW(Some(HWND(hwnd as _)), CHANGED, WPARAM(0), LPARAM(0));
                }
            }
        }
    }
}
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

fn download_line(done: u64, total: Option<u64>) -> (String, Option<u32>) {
    let mb = done as f64 / 1_048_576.;
    match total.filter(|n| *n > 0) {
        Some(n) => {
            let pct = (done.saturating_mul(100) / n).min(100) as u32;
            (
                format!("{mb:.2} / {:.2} MiB", n as f64 / 1_048_576.),
                Some(pct),
            )
        }
        None => (format!("{mb:.2} MiB"), None),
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

fn worker(system: &Path, exe: PathBuf, hwnd: usize) {
    let result = run(system, &exe, |line| {
        publish(hwnd, |s| {
            if let Some(tag) = line.strip_prefix("download ") {
                if !s.manual {
                    s.visible = true;
                }
                s.version = tag.into();
                s.stage = Stage::Download(String::new(), None);
            } else if let Some((done, total)) =
                line.strip_prefix("bytes ").and_then(|v| v.split_once(' '))
            {
                if let Ok(done) = done.parse() {
                    let (size, pct) = download_line(done, total.parse().ok());
                    s.stage = Stage::Download(size, pct);
                }
            } else if line == "verify" {
                s.stage = Stage::Verify;
            } else if line == "install" {
                s.stage = Stage::Install;
            }
        })
    });
    if matches!(result, Ok(Some(10))) {
        publish(hwnd, |s| s.stage = Stage::Restart);
        thread::sleep(Duration::from_millis(1100));
        let _ = INSTALLED.set(exe);
        unsafe {
            let _ = PostMessageW(Some(HWND(hwnd as _)), WM_NULL, WPARAM(0), LPARAM(0));
        }
    } else {
        publish(hwnd, |s| {
            s.stage = match result {
                Ok(Some(0)) => Stage::Current,
                Ok(Some(11)) => Stage::Busy,
                _ => Stage::Failed,
            }
        });
    }
}

pub fn check(hwnd: HWND, manual: bool) {
    let raw = hwnd.0 as usize;
    if installed() {
        return;
    }
    if RUNNING.swap(true, Ordering::AcqRel) {
        if manual {
            publish(raw, |s| {
                s.manual = true;
                s.visible = true;
            });
        }
        return;
    }
    let initial = Status {
        stage: Stage::Check,
        version: concat!("v", env!("CARGO_PKG_VERSION")).into(),
        manual,
        visible: manual,
    };
    *STATUS.lock().unwrap_or_else(|e| e.into_inner()) = Some(initial);
    if manual {
        publish(raw, |_| {});
    }
    let task = thread::Builder::new()
        .name("updates".into())
        .spawn(move || {
            if let (Ok(exe), Some(system)) =
                (std::env::current_exe(), std::env::var_os("SystemRoot"))
            {
                worker(Path::new(&system), exe, raw);
            } else {
                publish(raw, |s| s.stage = Stage::Failed);
            }
            RUNNING.store(false, Ordering::Release);
        });
    if task.is_err() {
        RUNNING.store(false, Ordering::Release);
        publish(raw, |s| s.stage = Stage::Failed);
    }
}
#[test]
fn progress_uses_actual_bytes() {
    assert_eq!(
        download_line(524288, Some(1048576)),
        ("0.50 / 1.00 MiB".into(), Some(50))
    );
    assert_eq!(download_line(524288, None), ("0.50 MiB".into(), None));
    assert_eq!(download_line(123, Some(123)).1, Some(100));
}
