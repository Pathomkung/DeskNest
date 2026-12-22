//! Temporary OLE targets only exist over visible Desktop icons during a left drag.
//! Explorer still owns the icon view, its context menus and normal repositioning.
use crate::{
    desktop::{self, DesktopItem, DesktopMetrics},
    dropzone::Dropzone,
    groups::same,
};
use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicI32, AtomicU8, Ordering},
        mpsc, Arc, Mutex, OnceLock, RwLock,
    },
    thread,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, POINT},
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LBUTTON, VK_MENU, VK_SHIFT,
        },
        WindowsAndMessaging::{GetAncestor, GetClassNameW, GetCursorPos, WindowFromPoint, GA_ROOT},
    },
};

pub enum Gesture {
    // Empty paths mean a cache miss. Resolve the release point with fresh_click
    // on the receiver thread, never on the OLE/message-pump thread.
    Click(Vec<PathBuf>, i32, i32),
    // A single selection already checked against this particular press.
    Selected(PathBuf, i32, i32),
    Drop {
        paths: Vec<PathBuf>,
        targets: Vec<PathBuf>,
        anchor: (i32, i32),
        release: (i32, i32),
    },
    Error(String),
}
#[derive(Default)]
pub struct Control {
    pub snap_request: Mutex<Option<mpsc::Sender<desktop::SnapGrid>>>,
    pub tiles: Mutex<std::collections::HashMap<PathBuf, TileBounds>>,
    pub pending_positions: Mutex<std::collections::HashMap<PathBuf, (i32, i32)>>,
    grid: Arc<RwLock<Arc<Vec<Cell>>>>,
    pub group_name: AtomicU8,
    pub desktop_icons: AtomicU8,
    pub icon_half_width: AtomicI32,
    pub paused: AtomicBool,
    pub animate_resize: AtomicBool,
    pub click_disabled: AtomicBool,
    pub confirm_drop: AtomicBool,
    pub stop: AtomicBool,
    pub refresh: AtomicBool,
}
impl Control {
    fn clicks_enabled(&self) -> bool {
        !self.click_disabled.load(Ordering::Relaxed)
    }
    pub fn immediate_drops(&self) -> bool {
        !self.confirm_drop.load(Ordering::Relaxed)
    }
    pub fn anchor(&self, path: &Path) -> Option<(i32, i32)> {
        if let Some(tile) = self.tiles.lock().ok()?.get(path) {
            return Some(tile.center);
        }
        let grid = self.grid.read().ok()?.clone();
        grid.iter()
            .find(|c| c.paths.iter().any(|p| same(p, path)))
            .map(|c| (c.x, c.y))
    }
}
#[derive(Clone, Copy)]
pub struct TileBounds {
    pub extra: (i32, i32),
    pub center: (i32, i32),
    pub side: i32,
    pub width: i32,
}
type Rect = (i32, i32, i32, i32);
struct Cell {
    rect: Rect,
    paths: Vec<PathBuf>,
    x: i32,
    y: i32,
}
impl Cell {
    fn hit(&self, x: i32, y: i32) -> bool {
        let (l, t, r, b) = self.rect;
        x >= l && x < r && y >= t && y < b
    }
}
fn geometry(items: Vec<DesktopItem>, m: DesktopMetrics) -> Vec<Cell> {
    let mut cells: Vec<Cell> = vec![];
    let pad = (m.dpi as i32 / 24).max(3);
    let rx = (m.spacing_x / 2 - 1).max(12);
    let up = (m.icon_size / 2 + pad).min(m.spacing_y / 2);
    let down = (m.icon_size / 2 + pad * 7).min(m.spacing_y - up - 1);
    for item in items {
        let (x, y) = (item.x, item.y);
        if let Some(cell) = cells.iter_mut().find(|a| a.x == x && a.y == y) {
            cell.paths.push(item.path);
        } else {
            cells.push(Cell {
                x,
                y,
                paths: vec![item.path],
                rect: (x - rx, y - up, x + rx, y + down),
            });
        }
    }
    cells
}
fn class(hwnd: HWND) -> String {
    let mut name = [0; 72];
    let len = unsafe { GetClassNameW(hwnd, &mut name) };
    String::from_utf16_lossy(&name[..len.max(0) as usize])
}
fn over_desktop(x: i32, y: i32) -> bool {
    is_desktop(unsafe { WindowFromPoint(POINT { x, y }) })
}
fn is_desktop(hwnd: HWND) -> bool {
    unsafe {
        if hwnd.is_invalid() {
            return false;
        }
        let root = GetAncestor(hwnd, GA_ROOT);
        matches!(class(root).as_str(), "WorkerW" | "Progman")
            && matches!(
                class(hwnd).as_str(),
                "SysListView32" | "SHELLDLL_DefView" | "WorkerW" | "Progman"
            )
    }
}
fn desktop_near_cursor() -> bool {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p).is_ok() && over_desktop(p.x, p.y) }
}
pub fn zoom_held() -> bool {
    if !down(VK_CONTROL) {
        return false;
    }
    let mut pt = POINT::default();
    unsafe {
        if GetCursorPos(&mut pt).is_err() {
            return false;
        }
        let window = WindowFromPoint(pt);
        is_desktop(window) || class(window) == "DeskNest.Tile"
    }
}
fn down(key: VIRTUAL_KEY) -> bool {
    unsafe { GetAsyncKeyState(key.0 as i32) < 0 }
}
fn modified() -> bool {
    down(VK_SHIFT) || down(VK_CONTROL) || down(VK_MENU)
}

/// Resolve a missed desktop click only if Explorer confirms both the selection
/// and its current location. Blank desktop, hidden icons and other apps fail closed.
pub fn fresh_click(x: i32, y: i32) -> Option<Gesture> {
    if down(VK_LBUTTON) || modified() || !over_desktop(x, y) {
        return None;
    }
    let (items, metrics) = desktop::selected_with_metrics().ok()?;
    let [item] = items.as_slice() else {
        return None;
    };
    let selected = item.path.clone();
    let click = selected_hit(&selected, items, metrics, x, y)?;
    if down(VK_LBUTTON) || modified() || !over_desktop(x, y) {
        return None;
    }
    Some(click)
}
// Recheck the actual release point against Explorer before moving anything.
// The icon center is only an anchor for the popup and may have shifted a little.
pub fn unambiguous_drop(event: &Gesture) -> bool {
    let Gesture::Drop {
        targets, release, ..
    } = event
    else {
        return false;
    };
    let [target] = targets.as_slice() else {
        return false;
    };
    let Ok((items, metrics)) = desktop::items_with_metrics() else {
        return false;
    };
    single_hit(&geometry(items, metrics), target, *release)
}
fn single_hit(cells: &[Cell], target: &Path, (x, y): (i32, i32)) -> bool {
    let mut hits = cells.iter().filter(|cell| cell.hit(x, y));
    let Some(cell) = hits.next() else {
        return false;
    };
    hits.next().is_none() && cell.paths.len() == 1 && same(&cell.paths[0], target)
}

fn selected_hit(
    selected: &Path,
    mut items: Vec<DesktopItem>,
    metrics: DesktopMetrics,
    x: i32,
    y: i32,
) -> Option<Gesture> {
    items.retain(|item| same(&item.path, selected));
    let cell = geometry(items, metrics).into_iter().find(|c| c.hit(x, y))?;
    Some(Gesture::Selected(selected.to_path_buf(), cell.x, cell.y))
}

// The worker can finish Explorer selection and warm icons during the mouse
// press. Each result belongs to one press only; it cannot open a window.
pub struct Probe {
    pub path: PathBuf,
    pub confirmed: Arc<OnceLock<Instant>>,
}
struct Press {
    start: POINT,
    grid: Arc<Vec<Cell>>,
    index: Option<usize>,
    dragged: bool,
    targets: Vec<usize>,
    last_hover: Option<(i32, i32)>,
    confirmed: Arc<OnceLock<Instant>>,
}
impl Press {
    fn begin(grid: Arc<Vec<Cell>>, p: POINT) -> Self {
        let index = grid.iter().position(|c| c.hit(p.x, p.y));
        Self {
            start: p,
            grid,
            index,
            dragged: false,
            targets: vec![],
            last_hover: None,
            confirmed: Arc::default(),
        }
    }
    fn probe(&self) -> Option<Probe> {
        let [path] = self.grid[self.index?].paths.as_slice() else {
            return None;
        };
        Some(Probe {
            path: path.clone(),
            confirmed: self.confirmed.clone(),
        })
    }
    fn moved(&self, p: POINT) -> bool {
        p.x.abs_diff(self.start.x) >= 4 || p.y.abs_diff(self.start.y) >= 4
    }
    fn click(&self, p: POINT, latest: &[Cell]) -> Option<Gesture> {
        if self.dragged || self.moved(p) {
            return None;
        }
        // A group can be repositioned while the mouse is held. Dragging still
        // uses the original snapshot, but a click uses the newest icon geometry.
        Some(match latest.iter().find(|c| c.hit(p.x, p.y)) {
            Some(c)
                if c.paths.len() == 1
                    && self
                        .confirmed
                        .get()
                        .is_some_and(|t| t.elapsed() < Duration::from_millis(400))
                    && self.index.is_some_and(|i| self.grid[i].paths == c.paths) =>
            {
                Gesture::Selected(c.paths[0].clone(), c.x, c.y)
            }
            Some(c) => Gesture::Click(c.paths.clone(), c.x, c.y),
            None => Gesture::Click(vec![], p.x, p.y),
        })
    }
    fn activate(&mut self, z: &Dropzone) {
        self.dragged = true;
        let Some(index) = self.index else { return };
        let mut windows = std::collections::HashMap::new();
        for (n, c) in self.grid.iter().enumerate() {
            if n == index {
                continue;
            }
            let hwnd = unsafe { WindowFromPoint(POINT { x: c.x, y: c.y }) };
            if *windows.entry(hwnd.0).or_insert_with(|| is_desktop(hwnd)) {
                self.targets.push(n)
            }
        }
        let rects: Vec<_> = self.targets.iter().map(|i| self.grid[*i].rect).collect();
        z.show(&rects);
    }
    fn dropped(&self, paths: Vec<PathBuf>, x: i32, y: i32) -> Option<Gesture> {
        let source = &self.grid[self.index?];
        if !paths
            .iter()
            .any(|p| source.paths.iter().any(|s| same(s, p)))
        {
            return None;
        }
        let hit = self
            .targets
            .iter()
            .map(|i| &self.grid[*i])
            .find(|c| c.hit(x, y))?;
        let target: Vec<_> = hit
            .paths
            .iter()
            .filter(|q| !paths.iter().any(|p| same(p, q)))
            .cloned()
            .collect();
        if target.is_empty() {
            return None;
        }
        Some(Gesture::Drop {
            paths,
            targets: target,
            anchor: (hit.x, hit.y),
            release: (x, y),
        })
    }
}
// Give the Shell time to process create notifications. Group rapid extractions
// together, and never refresh the Desktop while the user is dragging.
#[derive(Clone)]
pub struct Restored {
    pub root: PathBuf,
    pending: Arc<Mutex<Vec<(Instant, PathBuf)>>>,
}
impl Restored {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            pending: Arc::default(),
        }
    }
    pub fn schedule(&self, paths: impl Iterator<Item = PathBuf>) {
        if let Ok(mut pending) = self.pending.lock() {
            let now = Instant::now();
            pending.extend(paths.map(|path| (now, path)));
        }
    }
    pub fn due(&self, now: Instant) -> Vec<PathBuf> {
        let Ok(mut pending) = self.pending.lock() else {
            return vec![];
        };
        let n = pending.partition_point(|(when, _)| {
            now.saturating_duration_since(*when) >= Duration::from_millis(240)
        });
        pending.drain(..n).map(|(_, item)| item).collect()
    }
}
pub fn start(
    control: Arc<Control>,
    emit: impl Fn(Gesture) + Send + 'static,
    probe: impl Fn(Probe) + Send + 'static,
    restored: Restored,
) {
    let grid = control.grid.clone();
    let (view, flags) = (grid.clone(), control.clone());
    thread::spawn(move || {
        let mut last = None;
        while !flags.stop.load(Ordering::Relaxed) {
            let request = flags.snap_request.lock().ok().and_then(|mut q| q.take());
            if let Some(tx) = request {
                if let Ok(grid) = desktop::snap_layout() {
                    let _ = tx.send(grid);
                }
            }
            if !down(VK_LBUTTON) {
                let paths = restored.due(Instant::now());
                if !paths.is_empty() {
                    let _ = desktop::refresh_if_missing(&paths);
                    flags.refresh.store(true, Ordering::Relaxed);
                }
            }
            if !flags.paused.load(Ordering::Relaxed)
                && !down(VK_LBUTTON)
                && (flags.refresh.swap(false, Ordering::Relaxed)
                    || last.is_none_or(|t: Instant| {
                        t.elapsed() > Duration::from_millis(1400) && desktop_near_cursor()
                    }))
            {
                if let Ok((items, metrics)) = desktop::items_with_metrics() {
                    flags.icon_half_width.store(
                        (metrics.icon_size.max(metrics.spacing_x) + 1) / 2,
                        Ordering::Relaxed,
                    );
                    let updated = Arc::new(geometry(items, metrics));
                    if let Ok(mut target) = view.write() {
                        *target = updated;
                    }
                } else if let Ok(mut target) = view.write() {
                    *target = Arc::default()
                }
                last = Some(Instant::now());
            }
            thread::sleep(Duration::from_millis(100));
        }
    });
    thread::spawn(move || {
        let (post, drops) = mpsc::channel();
        let zone = match Dropzone::new(post) {
            Ok(z) => z,
            Err(e) => {
                emit(Gesture::Error(e));
                return;
            }
        };
        let mut press: Option<Press> = None;
        let mut was_down = down(VK_LBUTTON);
        let mut released = None;
        while !control.stop.load(Ordering::Relaxed) {
            zone.pump();
            let blocked = control.paused.load(Ordering::Relaxed);
            let held = down(VK_LBUTTON);
            let mut p = POINT::default();
            if blocked
                || ((held || was_down) && unsafe { GetCursorPos(&mut p) }.is_err())
                || (held && press.is_some() && modified())
            {
                if press.take().is_some() {
                    zone.hide()
                }
                released = None;
            } else if held && !was_down {
                zone.hide();
                released = None;
                press = None;
                if over_desktop(p.x, p.y) && !modified() {
                    if let Ok(cells) = grid.read() {
                        let active = Press::begin(cells.clone(), p);
                        if control.clicks_enabled() {
                            if let Some(request) = active.probe() {
                                probe(request);
                            }
                        }
                        press = Some(active);
                    }
                }
            } else if let Some(active) = &mut press {
                if held {
                    if !active.dragged && active.moved(p) {
                        active.activate(&zone)
                    }
                    if active.dragged
                        && active.index.is_some()
                        && active.last_hover != Some((p.x, p.y))
                    {
                        active.last_hover = Some((p.x, p.y));
                        zone.hover(p.x, p.y)
                    }
                } else if was_down && (!active.dragged || active.index.is_none()) {
                    if control.clicks_enabled() && !modified() && over_desktop(p.x, p.y) {
                        if let Ok(latest) = grid.read() {
                            if let Some(click) = active.click(p, &latest) {
                                emit(click);
                            }
                        }
                    }
                    press = None;
                } else if was_down {
                    // Explorer may still be dispatching the final OLE Drop.
                    released = Some(Instant::now());
                }
            }
            while let Ok((paths, x, y)) = drops.try_recv() {
                if let Some(g) = press.as_ref().and_then(|p| p.dropped(paths, x, y)) {
                    emit(g);
                }
                zone.hide();
                press = None;
                released = None;
                control.refresh.store(true, Ordering::Relaxed);
            }
            if released.is_some_and(|at| at.elapsed() > Duration::from_millis(100)) {
                zone.hide();
                press = None;
                released = None;
                control.refresh.store(true, Ordering::Relaxed);
            }
            was_down = held;
            // The press itself can be shorter than the former 10 ms idle poll.
            zone.wait(if blocked { 70 } else { 4 });
        }
    });
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_preference_is_independent_of_drag_and_drop() {
        let control = Control::default();
        assert!(control.clicks_enabled());
        control.click_disabled.store(true, Ordering::Relaxed);
        assert!(!control.clicks_enabled());
        assert!(!control.paused.load(Ordering::Relaxed));
        assert!(control.immediate_drops());
    }

    #[test]
    #[ignore = "requires the live Explorer icon view; no input is generated"]
    fn inspect_group_hit_areas() {
        let data = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
            .join("local.desknest.desktop/DesktopGroups");
        if !data.is_dir() {
            return;
        }
        let groups = crate::groups::Groups::new(desktop::desktop_dir().unwrap(), data).unwrap();
        let (items, m) = desktop::items_with_metrics().unwrap();
        let cells = Arc::new(geometry(items, m));
        for cell in cells
            .iter()
            .filter(|c| c.paths.len() == 1 && groups.group(&c.paths[0]).is_some())
        {
            let point = POINT {
                x: cell.x,
                y: cell.y,
            };
            let press = Press::begin(cells.clone(), point);
            let Some(Gesture::Click(paths, x, y)) = press.click(point, &cells) else {
                panic!("missing click")
            };
            assert_eq!(paths, cell.paths);
            assert!(groups.group(&paths[0]).is_some());
            eprintln!(
                "Unique group click at ({x}, {y}), desktop currently uncovered: {}",
                over_desktop(x, y)
            );
        }
    }

    fn metrics() -> DesktopMetrics {
        DesktopMetrics {
            icon_size: 48,
            spacing_x: 76,
            spacing_y: 98,
            dpi: 96,
            auto_arrange: false,
        }
    }

    fn icon(x: i32, name: &str) -> DesktopItem {
        DesktopItem {
            x,
            y: 48,
            path: PathBuf::from(name),
        }
    }

    #[test]
    fn click_rechecks_the_grid_at_release_without_enabling_a_drag() {
        let mut press = Press::begin(Arc::default(), POINT { x: 38, y: 55 });
        let point = POINT { x: 39, y: 54 };
        let Some(Gesture::Click(paths, 39, 54)) = press.click(point, &[]) else {
            panic!("an unresolved click must carry the release point")
        };
        assert!(paths.is_empty());
        let latest = geometry(vec![icon(37, "new")], metrics());
        let Some(Gesture::Click(paths, 37, 48)) = press.click(point, &latest) else {
            panic!("the updated grid must provide the new icon center")
        };
        assert_eq!(paths, [PathBuf::from("new")]);
        assert!(press.dropped(paths, 37, 48).is_none());
        assert!(press.click(POINT { x: 42, y: 55 }, &[]).is_none());
        press.dragged = true;
        assert!(press.click(point, &[]).is_none());
    }

    #[test]
    fn fallback_only_accepts_the_selected_path_at_its_current_position() {
        let items = vec![icon(-113, "moved"), icon(37, "other")];
        let at = |name: &str, x| selected_hit(Path::new(name), items.clone(), metrics(), x, 55);
        assert!(at("moved", 37).is_none());
        assert!(at("hidden", -110).is_none());
        let Some(Gesture::Selected(path, -113, 48)) = at("moved", -110) else {
            panic!("the new position on the left monitor should match")
        };
        assert_eq!(path, PathBuf::from("moved"));
    }
    #[test]
    fn press_selection_expires_and_never_transfers_to_another_icon_or_drag() {
        let point = POINT { x: 37, y: 48 };
        let one = Arc::new(geometry(vec![icon(37, "one")], metrics()));
        let other = geometry(vec![icon(37, "two")], metrics());
        let stacked = Arc::new(geometry(vec![icon(37, "one"), icon(37, "two")], metrics()));
        let mut p = Press::begin(one.clone(), point);
        assert!(Press::begin(stacked.clone(), point).probe().is_none());
        assert!(matches!(p.click(point, &one), Some(Gesture::Click(..))));
        p.probe().unwrap().confirmed.set(Instant::now()).unwrap();
        assert!(matches!(p.click(point, &one), Some(Gesture::Selected(..))));
        for grid in [&*stacked, &other] {
            assert!(matches!(p.click(point, grid), Some(Gesture::Click(..))));
        }
        p.dragged = true;
        assert!(p.click(point, &one).is_none());
        let next = Press::begin(one.clone(), point);
        next.probe()
            .unwrap()
            .confirmed
            .set(Instant::now() - Duration::from_secs(1))
            .unwrap();
        assert!(matches!(next.click(point, &one), Some(Gesture::Click(..))));
    }

    #[test]
    fn real_source_required_and_stacked_targets_are_not_guessed() {
        let items = vec![icon(37, "a"), icon(113, "b"), icon(113, "c")];
        let grid = Arc::new(geometry(items, metrics()));
        let mut p = Press::begin(grid, POINT { x: 38, y: 55 });
        p.targets.push(1);
        assert!(p.dropped(vec!["other".into()], 113, 48).is_none());
        assert!(p.dropped(vec!["a".into()], 240, 48).is_none());
        let Gesture::Drop {
            targets: choices, ..
        } = p.dropped(vec!["a".into()], 113, 48).unwrap()
        else {
            panic!()
        };
        assert_eq!(choices.len(), 2);
    }

    #[test]
    fn drop_checks_the_pointer_even_when_the_icon_center_shifts() {
        let grid = Arc::new(geometry(vec![icon(37, "a"), icon(113, "group")], metrics()));
        let mut p = Press::begin(grid, POINT { x: 37, y: 48 });
        p.targets.push(1);
        let Gesture::Drop {
            anchor, release, ..
        } = p.dropped(vec!["a".into()], 128, 40).unwrap()
        else {
            panic!()
        };
        assert_eq!(anchor, (113, 48));
        assert_eq!(release, (128, 40));
        let matches = |items| single_hit(&geometry(items, metrics()), Path::new("group"), release);
        assert!(matches(vec![icon(114, "group")]));
        assert!(!matches(vec![icon(90, "group")]));
        assert!(!matches(vec![icon(114, "other")]));
        assert!(!matches(vec![icon(114, "group"), icon(114, "other")]));
    }
}
