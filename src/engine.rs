//! The session owns file operations on a single background thread. Only owned
//! Rust data crosses into the window thread. Shell icons use a separate pool.
use crate::{
    desktop, files,
    groups::{self, err, Groups, Reply},
    session::{Page, Session},
    settings::IconStyle,
    watch::{self, Control, Gesture},
};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc, Arc, Mutex,
    },
    thread,
    time::{Duration, Instant},
};

type Point = (i32, i32);

pub enum Show {
    Tile(Gesture),
    Library,
    Picker,
    CreateAt(i32, i32),
    NewGroup(i32, i32),
    OpenGroup(String),
    Event(Gesture),
}

pub enum Command {
    Show(Show),
    Appearance(IconStyle),
    Activated {
        version: u64,
        popup: usize,
    },
    Act {
        version: u64,
        op: &'static str,
        indices: Vec<usize>,
        name: String,
    },
    Open {
        version: u64,
        index: Option<usize>,
    },
    Icons {
        version: u64,
        indices: Vec<usize>,
    },
    Stop,
}

pub enum Event {
    Present {
        page: Page,
        point: Option<Point>,
    },
    Updated {
        page: Page,
        op: &'static str,
        point: Option<Point>,
    },
    Opened {
        version: u64,
    },
    Error {
        version: u64,
        message: String,
    },
    IconUnavailable {
        version: u64,
        index: usize,
    },
    Icon {
        version: u64,
        index: usize,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
}

#[derive(Clone)]
struct Output {
    events: mpsc::Sender<Event>,
    wake: Arc<dyn Fn() + Send + Sync>,
    control: Arc<Control>,
}
impl Output {
    fn send(&self, event: Event) {
        if !self.control.stop.load(Ordering::Acquire) && self.events.send(event).is_ok() {
            (self.wake)();
        }
    }
}

pub struct Engine {
    tiles: Option<std::thread::JoinHandle<()>>,
    pub control: Arc<Control>,
    pub commands: mpsc::Sender<Command>,
    pub events: mpsc::Receiver<Event>,
    finished: Option<mpsc::Receiver<()>>,
}

impl Engine {
    pub fn desktop_groups() -> Reply<Groups> {
        let data = std::env::var_os("LOCALAPPDATA")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .ok_or("ไม่พบโฟลเดอร์ LocalAppData")?
            .join("local.desknest.desktop")
            .join("DesktopGroups");
        let mut groups = Groups::new(desktop::desktop_dir()?, data)?;
        groups.public = desktop::public_desktop_dir()
            .ok()
            .filter(|p| !crate::groups::same(p, &groups.root));
        Ok(groups)
    }
    pub fn new(
        demo: bool,
        style: IconStyle,
        name_mode: crate::settings::GroupName,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Reply<Self> {
        let groups = if demo {
            examples()?
        } else {
            Self::desktop_groups()?
        };
        groups.set_icon_style(style);
        Self::start(groups, demo, name_mode, wake)
    }

    fn start(
        groups: Groups,
        demo: bool,
        name_mode: crate::settings::GroupName,
        wake: impl Fn() + Send + Sync + 'static,
    ) -> Reply<Self> {
        let (commands, inbox) = mpsc::channel();
        let (tx, events) = mpsc::channel();
        let (done, finished) = mpsc::channel();
        let control = Arc::new(Control::default());
        control.group_name.store(name_mode as u8, Ordering::Relaxed);
        let output = Output {
            events: tx,
            wake: Arc::new(wake),
            control: control.clone(),
        };
        let restored = watch::Restored::new(groups.root.clone());
        let groups = groups.background_previews()?;
        let groups = if demo {
            groups
        } else {
            groups.on_live_desktop(restored.clone())
        };
        let icons = Icons::new(&groups, &output)?;
        let mut tiles = None;
        if !demo {
            let sink = commands.clone();
            let probes = prepare_clicks(groups.clone(), icons.clone(), control.clone())?;
            tiles = Some(crate::tiles::start(
                groups.clone(),
                control.clone(),
                commands.clone(),
            )?);
            watch::start(
                control.clone(),
                move |gesture| {
                    let _ = sink.send(Command::Show(Show::Event(gesture)));
                },
                move |probe| {
                    let _ = probes.send(probe);
                },
                restored,
            );
        }
        let mut session = Session::default();
        session.demo = demo;
        let mut worker = Worker {
            groups,
            session,
            output,
            icons,
            clicked_version: None,
        };
        thread::Builder::new()
            .name("group-session".into())
            .spawn(move || {
                let _com = files::Apartment::enter();
                worker.groups.upgrade_previews();
                while let Ok(command) = inbox.recv() {
                    if worker.output.control.stop.load(Ordering::Acquire)
                        || matches!(command, Command::Stop)
                    {
                        break;
                    }
                    worker.handle(command);
                }
                worker.output.control.stop.store(true, Ordering::Release);
                worker.groups.flush_previews(Duration::from_millis(650));
                let _ = done.send(());
            })
            .map_err(err)?;

        let engine = Self {
            tiles,
            control,
            commands,
            events,
            finished: Some(finished),
        };
        Ok(engine)
    }

    pub fn shutdown(&mut self) {
        if let Some(done) = self.finished.take() {
            self.control.stop.store(true, Ordering::Release);
            let _ = self.commands.send(Command::Stop);
            // A third-party Shell extension may be blocked. Don't hang the tray on exit.
            let _ = done.recv_timeout(Duration::from_millis(950));
            if let Some(thread) = self.tiles.take() {
                let _ = thread.join();
            }
        }
    }
}

// A slow Shell extension must not stall the OLE pump or normal click handling.
// Only a matching mouse-up can use this proof. Pending work is disposable.
fn prepare_clicks(
    groups: Groups,
    icons: Icons,
    control: Arc<Control>,
) -> Reply<mpsc::Sender<watch::Probe>> {
    let (tx, rx) = mpsc::channel::<watch::Probe>();
    thread::Builder::new()
        .name("group-press".into())
        .spawn(move || {
            let _com = files::Apartment::enter();
            while let Ok(probe) = rx.recv() {
                if control.stop.load(Ordering::Acquire) {
                    break;
                }
                if Arc::strong_count(&probe.confirmed) == 1 {
                    continue;
                }
                let Some(group) = groups.group(&probe.path) else {
                    continue;
                };
                let started = Instant::now();
                let Ok(selection) = desktop::selected() else {
                    continue;
                };
                if !matches!(selection.as_slice(), [p] if groups::same(p, &probe.path))
                    || Arc::strong_count(&probe.confirmed) == 1
                {
                    continue;
                }
                let _ = probe.confirmed.set(started);
                if let Ok(items) = groups.ordered_members(&group) {
                    icons.warm(items);
                }
            }
        })
        .map_err(err)?;
    Ok(tx)
}
impl Drop for Engine {
    fn drop(&mut self) {
        self.shutdown();
    }
}

struct Worker {
    groups: Groups,
    session: Session,
    output: Output,
    icons: Icons,
    clicked_version: Option<u64>,
}

impl Worker {
    fn handle(&mut self, command: Command) {
        let event = match command {
            Command::Appearance(style) => {
                if self.groups.set_icon_style(style) {
                    self.groups.upgrade_previews();
                }
                return;
            }
            Command::Activated { version, popup } => {
                // Only a successful, plain desktop click opens this path.
                // Neither drops nor a command-line open should change selection.
                if self.clicked_version == Some(version) && self.check(version).is_ok() {
                    self.clicked_version = None;
                    if let Ok(path) = self.session.open_path(None) {
                        desktop::deselect_opened_group(&path, popup);
                    }
                }
                return;
            }
            Command::Show(show) => {
                let clicked = matches!(
                    show,
                    Show::Event(Gesture::Click(..) | Gesture::Selected(..))
                );
                self.clicked_version = None;
                let new_group = matches!(show, Show::NewGroup(..));
                match self.show(show) {
                    Ok(Some((page, point))) if new_group => Event::Updated {
                        page,
                        point,
                        op: "new_group",
                    },
                    Ok(Some((page, point))) => {
                        if clicked && page.kind == "group" {
                            self.clicked_version = Some(page.version);
                        }
                        Event::Present { page, point }
                    }
                    Ok(None) => return,
                    Err(e) => Event::Present {
                        page: self.session.problem(e),
                        point: None,
                    },
                }
            }
            Command::Act {
                version,
                op,
                indices,
                name,
            } => match self
                .check(version)
                .and_then(|_| self.act(op, &indices, &name))
            {
                Ok((page, point)) => Event::Updated { page, point, op },
                Err(message) => Event::Error { version, message },
            },
            Command::Open { version, index } => {
                let result = self
                    .check(version)
                    .and_then(|_| self.session.open_path(index))
                    .and_then(|path| files::open(&path));
                match result {
                    Ok(()) => Event::Opened { version },
                    Err(message) => Event::Error { version, message },
                }
            }
            Command::Icons { version, indices } => {
                if version == self.session.page.version {
                    self.icons.request(&self.session.page, indices);
                }
                return;
            }
            Command::Stop => return,
        };
        if matches!(
            event,
            Event::Present { .. } | Event::Updated { .. } | Event::Opened { .. }
        ) {
            self.icons.invalidate();
        }
        self.output.send(event);
    }

    fn check(&self, version: u64) -> Reply<()> {
        if self.session.page.version == version {
            Ok(())
        } else {
            Err("รายการเปลี่ยนไปแล้ว กรุณาเปิดกลุ่มอีกครั้ง".into())
        }
    }

    fn show(&mut self, show: Show) -> Reply<Option<(Page, Option<Point>)>> {
        let g = &self.groups;
        let s = &mut self.session;
        let control = &self.output.control;
        let mut point = None;
        let tile = matches!(&show, Show::Tile(_));
        let page = match show {
            Show::Library => s.library(g)?,
            Show::Picker => s.picker(g)?,
            Show::OpenGroup(name) => {
                let library = s.library(g)?;
                let Some(index) = library
                    .items
                    .iter()
                    .position(|i| groups::label(&i.path) == name)
                else {
                    return Ok(Some((library, None)));
                };
                if !s.demo {
                    point = anchor(control, &library.items[index].path);
                }
                s.act(g, "select", &[index], "")?
            }
            Show::CreateAt(x, y) | Show::NewGroup(x, y) => {
                let (x, y) = if !s.demo && matches!(show, Show::NewGroup(..)) {
                    crate::tiles::new_group_slot(control, (x, y))?
                } else {
                    (x, y)
                };
                s.library(g)?;
                let page = s.act(g, "empty", &[], "")?;
                if !s.demo {
                    point = Some((x, y));
                    place_later(g, control, &s.open_path(None)?, (x, y));
                    control.refresh.store(true, Ordering::Relaxed);
                }
                page
            }
            Show::Tile(event) | Show::Event(event) => {
                if s.demo {
                    return Ok(None);
                }
                let event = match event {
                    Gesture::Click(paths, x, y) if paths.is_empty() => {
                        let Some(click) = watch::fresh_click(x, y) else {
                            return Ok(None);
                        };
                        click
                    }
                    other => other,
                };
                point = match &event {
                    Gesture::Click(_, x, y) | Gesture::Selected(_, x, y) => Some((*x, *y)),
                    Gesture::Drop { anchor, .. } => Some(*anchor),
                    Gesture::Error(_) => None,
                };
                let direct = control.immediate_drops() && (tile || watch::unambiguous_drop(&event));
                let result = s.desktop_event(g, event, direct);
                if direct {
                    control.refresh.store(true, Ordering::Relaxed);
                }
                // Keep the popup beside the drop target even if the move fails.
                match result {
                    Ok(Some(page)) => page,
                    Ok(None) => return Ok(None),
                    Err(e) => s.problem(e),
                }
            }
        };
        Ok(Some((page, point)))
    }

    fn act(&mut self, op: &str, indices: &[usize], name: &str) -> Reply<(Page, Option<Point>)> {
        let s = &mut self.session;
        let control = &self.output.control;
        let target = s.origin();
        let from_library = s.page.kind == "library" && matches!(op, "select" | "empty");
        let page = s.act(&self.groups, op, indices, name)?;
        if op == "refresh" {
            files::invalidate_icons();
        }
        let mut point = None;
        if !s.demo {
            if op == "create" {
                if let Some(at) = target {
                    place_later(&self.groups, control, &s.open_path(None)?, at);
                }
            } else if from_library {
                point = anchor(control, &s.open_path(None)?);
            }
            if matches!(
                op,
                "create"
                    | "empty"
                    | "add"
                    | "extract"
                    | "ungroup"
                    | "delete_empty"
                    | "rename"
                    | "undo_add"
            ) {
                control.refresh.store(true, Ordering::Relaxed);
            }
        }
        Ok((page, point))
    }
}

fn anchor(control: &Control, path: &Path) -> Option<Point> {
    control.anchor(path).or_else(|| {
        let (items, _) = desktop::items_with_metrics().ok()?;
        items
            .into_iter()
            .find(|i| groups::same(path, &i.path))
            .map(|i| (i.x, i.y))
    })
}

struct IconJob {
    epoch: u64,
    version: Option<u64>,
    index: usize,
    path: PathBuf,
    folder: bool,
}
#[derive(Clone)]
struct Icons {
    send: mpsc::Sender<IconJob>,
    epoch: Arc<AtomicU64>,
}
impl Icons {
    fn new(groups: &Groups, output: &Output) -> Reply<Self> {
        let (send, inbox) = mpsc::channel::<IconJob>();
        let jobs = Arc::new(Mutex::new(inbox));
        let epoch = Arc::new(AtomicU64::new(0));
        for n in 0..2 {
            let (jobs, active, output, groups) =
                (jobs.clone(), epoch.clone(), output.clone(), groups.clone());
            thread::Builder::new()
                .name(format!("shell-icons-{n}"))
                .spawn(move || {
                    let _com = files::Apartment::enter();
                    loop {
                        // Release the queue lock before calling the Shell, so the second
                        // worker can progress even if a plug-in stalls in GetImage.
                        let Ok(job) = jobs.lock().expect("icon queue poisoned").recv() else {
                            break;
                        };
                        if output.control.stop.load(Ordering::Acquire) {
                            break;
                        }
                        if active.load(Ordering::Acquire) != job.epoch {
                            continue;
                        }
                        let image = if job.folder {
                            groups.preview_data(&job.path)
                        } else {
                            None
                        };
                        let image = image.or_else(|| {
                            if job.folder {
                                files::cached_icon(&job.path)
                            } else {
                                files::popup_image(&job.path)
                            }
                        });
                        let Some(version) = job.version else { continue };
                        if active.load(Ordering::Acquire) == job.epoch {
                            let Some(image) = image else {
                                output.send(Event::IconUnavailable {
                                    version,
                                    index: job.index,
                                });
                                continue;
                            };
                            output.send(Event::Icon {
                                version,
                                index: job.index,
                                width: image.width(),
                                height: image.height(),
                                rgba: image.into_raw(),
                            });
                        }
                    }
                })
                .map_err(err)?;
        }
        Ok(Self { send, epoch })
    }

    // Screen changes can happen without a new session version, including a
    // search, swipe or wheel scroll. Each request replaces the visible set.
    fn invalidate(&self) -> u64 {
        self.epoch.fetch_add(1, Ordering::AcqRel).wrapping_add(1)
    }

    fn warm(&self, items: Vec<files::Entry>) {
        let epoch = self.epoch.load(Ordering::Acquire);
        for (index, item) in items.into_iter().take(9).enumerate() {
            if !item.is_dir {
                let _ = self.send.send(IconJob {
                    epoch,
                    version: None,
                    index,
                    path: item.path,
                    folder: false,
                });
            }
        }
    }

    fn request(&self, page: &Page, indices: Vec<usize>) {
        let epoch = self.invalidate();
        let show_folder_icons = matches!(page.kind.as_str(), "library" | "target");
        for index in indices {
            let Some(item) = page.items.get(index) else {
                continue;
            };
            if item.is_dir && !show_folder_icons {
                continue;
            }
            let _ = self.send.send(IconJob {
                epoch,
                version: Some(page.version),
                index,
                path: item.path.clone(),
                folder: item.is_dir,
            });
        }
    }
}

// The tile worker consumes the requested screen position once it has a preview.
fn place_later(groups: &Groups, control: &Arc<Control>, path: &Path, at: Point) {
    if groups.group(path).is_some() {
        if let Ok(mut pending) = control.pending_positions.lock() {
            pending.insert(path.to_owned(), at);
        }
    }
}
// Demonstration mode creates its own sample tree. It never enumerates or moves Desktop items.
fn examples() -> Reply<Groups> {
    let root = tempfile::Builder::new()
        .prefix("DeskNest-Sample-")
        .tempdir()
        .map_err(err)?
        .keep();
    sample_tree(&root)
}

fn sample_tree(root: &Path) -> Reply<Groups> {
    let dir = root.join("Desktop");
    for n in ["เอกสาร", "ลูกค้า", "เว็บไซต์ใหม่", "เว็บไซต์ใหม่/รูปภาพ"]
    {
        std::fs::create_dir_all(dir.join(n)).map_err(err)?
    }
    std::fs::write(dir.join("เว็บไซต์ใหม่/รายละเอียด.txt"), "ตัวอย่างไฟล์ DeskNest").map_err(err)?;
    std::fs::write(dir.join("งบประมาณ.csv"), "รายการ,จำนวน\nออกแบบ,1200").map_err(err)?;
    let groups = Groups::new(dir.clone(), root.join("cache"))?;
    let mut samples = vec![];
    for name in [
        "ลูกค้า",
        "งานออกแบบ",
        "ภาพถ่าย",
        "เอกสาร",
        "ทีม",
        "วิดีโอ",
        "งบประมาณ.csv",
        "เว็บไซต์ใหม่",
        "สรุป.txt",
        "แบบร่าง",
        "ไอเดีย",
        "Notes.txt",
    ] {
        let p = dir.join(name);
        if !p.exists() {
            if name.contains('.') {
                std::fs::write(&p, "ตัวอย่าง").map_err(err)?;
            } else {
                std::fs::create_dir(&p).map_err(err)?;
            }
        }
        samples.push(p);
    }
    groups.create("งานของฉัน", &groups.capture(&samples)?)?;
    for name in ["ภาพยนตร์", "เพลง", "ส่วนตัว"] {
        std::fs::create_dir(dir.join(name)).map_err(err)?;
    }
    Ok(groups)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switching_pages_invalidates_inflight_jobs_even_when_session_is_unchanged() {
        let (send, jobs) = mpsc::channel();
        let icons = Icons {
            send,
            epoch: Arc::default(),
        };
        let tmp = tempfile::tempdir().unwrap();
        let file = |name| {
            let path = tmp.path().join(name);
            std::fs::write(&path, b"sample").unwrap();
            files::describe(&path)
        };
        let page = Page {
            kind: "group".into(),
            version: 20,
            items: vec![files::describe(tmp.path()), file("1.txt"), file("2.txt")],
            ..Default::default()
        };
        icons.request(&page, vec![0, 1]);
        let first = jobs.try_recv().unwrap();
        assert_eq!(first.index, 1);
        assert!(jobs.try_recv().is_err());
        icons.request(&page, vec![2]);
        let next = jobs.try_recv().unwrap();
        assert_eq!(next.index, 2);
        assert_eq!(first.version, next.version);
        assert_ne!(first.epoch, next.epoch);
        assert_eq!(next.epoch, icons.epoch.load(Ordering::Acquire));
        icons.request(&page, vec![]);
        assert_ne!(next.epoch, icons.epoch.load(Ordering::Acquire));
        assert!(jobs.try_recv().is_err());
    }

    #[test]
    fn native_session_sends_visible_icons_and_rejects_stale_actions() {
        let dir = tempfile::tempdir().unwrap();
        let groups = sample_tree(dir.path()).unwrap();
        let (wake, signal) = mpsc::channel();
        let mut engine = Engine::start(groups, true, Default::default(), move || {
            let _ = wake.send(());
        })
        .unwrap();
        let timeout = Duration::from_secs(10);
        let receive = || engine.events.recv_timeout(timeout).unwrap();
        let send = |command| engine.commands.send(command).unwrap();
        assert!(engine.events.try_recv().is_err());
        send(Command::Show(Show::Library));
        signal.recv_timeout(timeout).unwrap();
        let Event::Present { page, point } = receive() else {
            panic!("expected library");
        };
        assert_eq!(point, None);
        assert!(page.demo);
        assert_eq!(page.kind, "library");
        assert_eq!(page.items.len(), 1);
        let library = page.version;
        send(Command::Icons {
            version: library,
            indices: vec![usize::MAX, 0],
        });
        let Event::Icon {
            version,
            index,
            width,
            height,
            rgba,
        } = receive()
        else {
            panic!("expected group preview");
        };
        assert_eq!((version, index), (library, 0));
        assert_eq!((width, height, rgba.len()), (256, 256, 256 * 256 * 4));
        send(Command::Act {
            version: library,
            op: "select",
            indices: vec![0],
            name: String::new(),
        });
        let Event::Updated {
            page,
            op: "select",
            point: None,
        } = receive()
        else {
            panic!("expected open group");
        };
        assert_eq!(page.kind, "group");
        assert_eq!(page.items.len(), 12);
        let folder = page.items.iter().position(|item| item.is_dir).unwrap();
        let file = page
            .items
            .iter()
            .position(|item| item.ext == "txt")
            .unwrap();
        send(Command::Act {
            version: library,
            op: "extract",
            indices: vec![file],
            name: String::new(),
        });
        assert!(matches!(receive(), Event::Error { version, .. } if version == library));
        assert!(page.items[file].path.is_file());
        send(Command::Icons {
            version: page.version,
            indices: vec![folder, file],
        });
        let Event::Icon {
            version,
            index,
            width,
            height,
            rgba,
        } = receive()
        else {
            panic!("expected file icon");
        };
        assert_eq!((version, index), (page.version, file));
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        // The popup requests file pixels lazily after entering a nested folder.
        let sticker = image::RgbaImage::from_pixel(72, 48, image::Rgba([42, 135, 222, 168]));
        sticker
            .save(page.items[folder].path.join("01.png"))
            .unwrap();
        send(Command::Act {
            version: page.version,
            op: "select",
            indices: vec![folder],
            name: String::new(),
        });
        let Event::Updated { page, .. } = receive() else {
            panic!("expected folder")
        };
        assert_eq!(page.kind, "folder");
        let picture = page
            .items
            .iter()
            .position(|entry| entry.ext == "png")
            .unwrap();
        send(Command::Icons {
            version: page.version,
            indices: vec![picture],
        });
        let Event::Icon {
            version,
            index,
            width,
            height,
            rgba,
        } = receive()
        else {
            panic!("expected thumbnail")
        };
        assert_eq!((version, index), (page.version, picture));
        assert_eq!((width, height), sticker.dimensions());
        assert_eq!(rgba, sticker.into_raw());
        send(Command::Show(Show::NewGroup(100, 200)));
        let Event::Updated {
            page,
            op: "new_group",
            ..
        } = receive()
        else {
            panic!("expected new group")
        };
        assert_eq!(page.kind, "group");
        assert!(page.items.is_empty());
        engine.shutdown();
        assert!(engine.control.stop.load(Ordering::Acquire));
        engine.shutdown();
    }
}
