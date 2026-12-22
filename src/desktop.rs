//! The live Explorer view merges the redirected user Desktop with the public Desktop.
//! Work with its relative PIDLs, not list-view indices or display labels.
use std::{
    ffi::OsString,
    os::windows::{ffi::OsStringExt, fs::MetadataExt},
    path::{Path, PathBuf},
};

use windows::{
    core::{Interface, Result as WinResult, HSTRING, PWSTR},
    Win32::{
        Foundation::{E_FAIL, MAX_PATH, POINT, RPC_E_CHANGED_MODE},
        Graphics::Gdi::ClientToScreen,
        Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY,
        System::{
            Com::{
                CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, IServiceProvider,
                CLSCTX_LOCAL_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
            },
            SystemServices::SFGAO_CANRENAME,
            Variant::VARIANT,
        },
        UI::{
            HiDpi::{
                GetDpiForWindow, SetThreadDpiAwarenessContext, DPI_AWARENESS_CONTEXT,
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            },
            Shell::{
                Common::ITEMIDLIST, FOLDERID_Desktop, FOLDERID_PublicDesktop, IEnumIDList,
                IFolderView, IFolderView2, IShellBrowser, IShellFolder, IShellItem, IShellView,
                IShellWindows, SHChangeNotify, SHCreateItemWithParent, SHGetKnownFolderPath,
                SID_STopLevelBrowser, ShellWindows, _SVGIO, FWF_AUTOARRANGE, KF_FLAG_DEFAULT,
                SHCNE_CREATE, SHCNE_DELETE, SHCNE_ID, SHCNE_MKDIR, SHCNE_RMDIR, SHCNE_UPDATEDIR,
                SHCNF_FLUSHNOWAIT, SHCNF_PATHW, SHGDN_NORMAL, SIGDN_FILESYSPATH, SVGIO_ALLVIEW,
                SVGIO_SELECTION, SVSI_POSITIONITEM, SWC_DESKTOP, SWFO_NEEDDISPATCH,
            },
        },
    },
};

#[derive(Clone, Debug)]
pub struct DesktopItem {
    pub path: PathBuf,
    pub x: i32,
    pub y: i32,
}

#[derive(Clone, Copy, Debug)]
pub struct DesktopMetrics {
    pub spacing_x: i32,
    pub spacing_y: i32,
    pub icon_size: i32,
    pub dpi: u32,
    pub auto_arrange: bool,
}

struct Context {
    initialized: bool,
    previous_dpi: DPI_AWARENESS_CONTEXT,
}

impl Context {
    fn enter() -> Result<Self, String> {
        let result =
            unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
        if result != RPC_E_CHANGED_MODE {
            result.ok().map_err(shell_error)?;
        }
        Ok(Self {
            initialized: result.is_ok(),
            previous_dpi: unsafe {
                SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2)
            },
        })
    }
}

impl Drop for Context {
    fn drop(&mut self) {
        unsafe {
            if !self.previous_dpi.0.is_null() {
                SetThreadDpiAwarenessContext(self.previous_dpi);
            }
            if self.initialized {
                CoUninitialize();
            }
        }
    }
}

fn shell_error(e: windows::core::Error) -> String {
    format!("เชื่อมต่อเดสก์ท็อปของ Windows Explorer ไม่ได้ ({e})")
}

// Both SHGetKnownFolderPath and IShellItem::GetDisplayName return CoTaskMem strings.
unsafe fn take_path(value: PWSTR) -> WinResult<PathBuf> {
    if value.is_null() {
        return Err(E_FAIL.into());
    }
    let name = unsafe { OsString::from_wide(value.as_wide()) };
    unsafe { CoTaskMemFree(Some(value.0.cast())) };
    Ok(name.into())
}

pub fn public_desktop_dir() -> Result<PathBuf, String> {
    known_desktop(&FOLDERID_PublicDesktop)
}
pub fn desktop_dir() -> Result<PathBuf, String> {
    known_desktop(&FOLDERID_Desktop)
}
fn known_desktop(id: &windows::core::GUID) -> Result<PathBuf, String> {
    let _ctx = Context::enter()?;
    unsafe {
        let value = SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).map_err(shell_error)?;
        take_path(value).map_err(shell_error)
    }
}

// SHCNF_PATHW accepts a full, NUL-terminated path of at most MAX_PATH units.
// Never truncate longer names. The parent directory event can still reach Explorer.
fn shell_name(path: &Path) -> Option<HSTRING> {
    let name = HSTRING::from(path);
    (path.is_absolute() && name.len() < MAX_PATH as usize && !name.contains(&0)).then_some(name)
}

fn notify(event: SHCNE_ID, path: &Path) {
    let Some(name) = shell_name(path) else { return };
    unsafe {
        SHChangeNotify(
            event,
            SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
            Some(name.as_ptr().cast()),
            None,
        );
    }
}

fn notify_parent(path: &Path) {
    if let Some(parent) = path.parent() {
        notify(SHCNE_UPDATEDIR, parent);
    }
}

fn move_events(directory: bool) -> (SHCNE_ID, SHCNE_ID) {
    if directory {
        (SHCNE_RMDIR, SHCNE_MKDIR)
    } else {
        (SHCNE_DELETE, SHCNE_CREATE)
    }
}

/// All pairs in a committed transfer share their source and destination parents.
/// Each folder view needs the corresponding side of the move, even for shortcuts.
pub fn notify_moves<'a>(moves: impl Iterator<Item = (&'a Path, &'a Path)>) {
    let mut moves = moves.peekable();
    let Some(&(source, dest)) = moves.peek() else {
        return;
    };
    let _ctx = Context::enter().ok();
    for (old, new) in moves {
        if let Ok(meta) = std::fs::symlink_metadata(new) {
            let (removed, added) =
                move_events(meta.file_attributes() & FILE_ATTRIBUTE_DIRECTORY.0 != 0);
            notify(removed, old);
            notify(added, new);
        }
    }
    notify_parent(source);
    notify_parent(dest);
}

pub fn notify_folder(path: &Path, created: bool) {
    let _ctx = Context::enter().ok();
    notify(if created { SHCNE_MKDIR } else { SHCNE_RMDIR }, path);
    notify_parent(path);
}

pub fn notify_attributes(path: &Path) {
    let _ctx = Context::enter().ok();
    notify(windows::Win32::UI::Shell::SHCNE_ATTRIBUTES, path);
    notify_parent(path);
}

struct Pidl(*mut ITEMIDLIST);

impl Drop for Pidl {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.cast())) }
    }
}

struct Desktop {
    view: IFolderView,
    folder: IShellFolder,
    origin: POINT,
    metrics: DesktopMetrics,
}

impl Desktop {
    fn shell_view() -> WinResult<IShellView> {
        unsafe {
            let windows: IShellWindows =
                CoCreateInstance(&ShellWindows, None, CLSCTX_LOCAL_SERVER)?;
            let empty = VARIANT::default();
            let mut hwnd = 0;
            let desktop =
                windows.FindWindowSW(&empty, &empty, SWC_DESKTOP, &mut hwnd, SWFO_NEEDDISPATCH)?;
            let provider: IServiceProvider = desktop.cast()?;
            let browser: IShellBrowser = provider.QueryService(&SID_STopLevelBrowser)?;
            browser.QueryActiveShellView()
        }
    }

    fn connect() -> WinResult<Self> {
        unsafe {
            let shell = Self::shell_view()?;
            let view: IFolderView = shell.cast()?;
            let folder: IShellFolder = view.GetFolder()?;
            let window = shell.GetWindow()?;
            let mut origin = POINT::default();
            ClientToScreen(window, &mut origin).ok()?;
            let dpi = GetDpiForWindow(window);
            let mut spacing = POINT::default();
            view.GetSpacing(&mut spacing)?;
            let details: IFolderView2 = view.cast()?;
            let mut icon_size = 0;
            details.GetViewModeAndIconSize(&mut Default::default(), &mut icon_size)?;
            let flags = details.GetCurrentFolderFlags()?;
            Ok(Self {
                view,
                folder,
                origin,
                metrics: DesktopMetrics {
                    spacing_x: spacing.x,
                    spacing_y: spacing.y,
                    icon_size,
                    dpi,
                    auto_arrange: flags & FWF_AUTOARRANGE.0 as u32 != 0,
                },
            })
        }
    }

    fn find(&self, path: &Path) -> Result<Pidl, String> {
        let mut found = None;
        self.scan(SVGIO_ALLVIEW, |id, name| {
            if crate::groups::same(path, &name) {
                found = Some(id);
                return true;
            }
            false
        })
        .map_err(shell_error)?;
        found.ok_or_else(|| "ยังไม่พบไอคอนบนเดสก์ท็อป".into())
    }

    fn path(folder: &IShellFolder, id: &Pidl) -> WinResult<PathBuf> {
        // SIGDN_FILESYSPATH preserves hidden extensions, including .lnk. Virtual
        // items such as the Recycle Bin have no filesystem name and are skipped.
        unsafe {
            let item: IShellItem = SHCreateItemWithParent(None, folder, id.0)?;
            take_path(item.GetDisplayName(SIGDN_FILESYSPATH)?)
        }
    }

    fn scan(&self, scope: _SVGIO, visit: impl FnMut(Pidl, PathBuf) -> bool) -> WinResult<()> {
        Self::scan_view(&self.view, Some(&self.folder), scope, visit)
    }

    fn scan_view(
        view: &IFolderView,
        folder: Option<&IShellFolder>,
        scope: _SVGIO,
        mut visit: impl FnMut(Pidl, PathBuf) -> bool,
    ) -> WinResult<()> {
        if unsafe { view.ItemCount(scope)? } == 0 {
            return Ok(());
        }
        let owned;
        let folder = match folder {
            Some(folder) => folder,
            None => {
                owned = unsafe { view.GetFolder::<IShellFolder>()? };
                &owned
            }
        };
        Self::scan_ids(view, scope, |id| {
            Self::path(folder, &id).is_ok_and(|path| path.is_absolute() && visit(id, path))
        })
    }

    fn scan_ids(
        view: &IFolderView,
        scope: _SVGIO,
        mut visit: impl FnMut(Pidl) -> bool,
    ) -> WinResult<()> {
        let iter: IEnumIDList = unsafe { view.Items(scope)? };
        loop {
            let mut ids = [std::ptr::null_mut(); 32];
            let mut count = 0;
            let result = unsafe { iter.Next(&mut ids, Some(&mut count)) };
            let ids = ids.map(Pidl);
            result.ok()?;
            if count == 0 {
                return Ok(());
            }
            for id in ids.into_iter().take(count as usize) {
                if id.0.is_null() {
                    continue;
                }
                if visit(id) {
                    return Ok(());
                }
            }
        }
    }
}

impl DesktopMetrics {
    fn offset(self, origin: POINT) -> POINT {
        // GetItemPosition is the icon image anchor. The shell centers it in
        // the wider label cell and leaves a small focus margin at the top.
        let top_margin = ((self.dpi * 3 + 48) / 96) as i32;
        POINT {
            x: origin.x + self.icon_size / 2,
            y: origin.y + self.icon_size / 2 + top_margin,
        }
    }
}

fn to_screen(offset: POINT, anchor: POINT) -> Option<POINT> {
    // Desktop organizers can park hidden icons here. Don't discard negative
    // coordinates in general, which are valid on left or upper monitors.
    if (anchor.x, anchor.y) == (-20_000, -20_000) {
        return None;
    }
    Some(POINT {
        x: anchor.x.checked_add(offset.x)?,
        y: anchor.y.checked_add(offset.y)?,
    })
}

fn to_view(offset: POINT, x: i32, y: i32) -> POINT {
    POINT {
        x: x.saturating_sub(offset.x),
        y: y.saturating_sub(offset.y),
    }
}

pub fn items_with_metrics() -> Result<(Vec<DesktopItem>, DesktopMetrics), String> {
    positioned_items(SVGIO_ALLVIEW)
}

// Owned by the OleInitialize'd tile thread. Reuse the view during wheel bursts:
// no PIDL enumeration or per-item Shell calls are needed to track zoom.
pub struct ZoomView {
    view: IFolderView2,
    window: windows::Win32::Foundation::HWND,
}
impl ZoomView {
    pub fn connect() -> WinResult<Self> {
        let shell = Desktop::shell_view()?;
        Ok(Self {
            view: shell.cast()?,
            window: unsafe { shell.GetWindow()? },
        })
    }
    pub fn dimensions(&self) -> WinResult<(i32, i32, i32)> {
        unsafe {
            if !windows::Win32::UI::WindowsAndMessaging::IsWindow(Some(self.window)).as_bool() {
                return Err(E_FAIL.into());
            }
            let mut side = 0;
            self.view
                .GetViewModeAndIconSize(&mut Default::default(), &mut side)?;
            let mut spacing = POINT::default();
            self.view.GetSpacing(&mut spacing)?;
            if side <= 0 || spacing.x <= 0 || spacing.y <= 0 {
                return Err(E_FAIL.into());
            }
            Ok((side, spacing.x, spacing.y))
        }
    }
    pub fn forward_wheel(&self, msg: &windows::Win32::UI::WindowsAndMessaging::MSG) {
        use windows::{core::w, Win32::UI::WindowsAndMessaging::*};
        unsafe {
            let list = FindWindowExW(Some(self.window), None, w!("SysListView32"), None)
                .unwrap_or(self.window);
            let _ = PostMessageW(Some(list), WM_MOUSEWHEEL, msg.wParam, msg.lParam);
        }
    }
}

#[derive(Clone, Debug)]
pub struct SnapGrid {
    pub icon_size: i32,
    pub spacing: (i32, i32),
    pub occupied: Vec<(i32, i32)>,
}

/// Include virtual icons (e.g. Recycle Bin) without looking up file paths.
pub fn snap_layout() -> Result<SnapGrid, String> {
    let _ctx = Context::enter()?;
    let desktop = Desktop::connect().map_err(shell_error)?;
    let offset = desktop.metrics.offset(desktop.origin);
    let mut occupied = Vec::new();
    if unsafe { desktop.view.ItemCount(SVGIO_ALLVIEW) }.map_err(shell_error)? > 0 {
        Desktop::scan_ids(&desktop.view, SVGIO_ALLVIEW, |id| {
            let pos = unsafe { desktop.view.GetItemPosition(id.0) };
            if let Some(p) = pos.ok().and_then(|a| to_screen(offset, a)) {
                occupied.push((p.x, p.y));
            }
            false
        })
        .map_err(shell_error)?;
    }
    occupied.sort_unstable();
    occupied.dedup();
    Ok(SnapGrid {
        icon_size: desktop.metrics.icon_size,
        spacing: (desktop.metrics.spacing_x, desktop.metrics.spacing_y),
        occupied,
    })
}

/// Resolve a missed click using only Explorer's selection and its current coordinates.
pub fn selected_with_metrics() -> Result<(Vec<DesktopItem>, DesktopMetrics), String> {
    positioned_items(SVGIO_SELECTION)
}

fn positioned_items(scope: _SVGIO) -> Result<(Vec<DesktopItem>, DesktopMetrics), String> {
    let _ctx = Context::enter()?;
    let desktop = Desktop::connect().map_err(shell_error)?;
    let mut items = Vec::new();
    let mut unresolved = false;
    let offset = desktop.metrics.offset(desktop.origin);
    desktop
        .scan(scope, |id, path| {
            let anchor = unsafe { desktop.view.GetItemPosition(id.0) };
            if let Some(POINT { x, y }) = anchor.ok().and_then(|p| to_screen(offset, p)) {
                items.push(DesktopItem { path, x, y });
            } else {
                unresolved = true;
            }
            false
        })
        .map_err(shell_error)?;
    // A hidden or unresolved selected path must not make a multiple
    // selection look like a single click on the remaining visible item.
    if scope == SVGIO_SELECTION && unresolved {
        items.clear();
    }
    Ok((items, desktop.metrics))
}

fn needs_refresh(paths: &[PathBuf], items: &[DesktopItem], exists: impl Fn(&Path) -> bool) -> bool {
    paths.iter().any(|path| {
        !items
            .iter()
            .any(|item| crate::groups::same(path, &item.path))
            && exists(path)
    })
}

/// Run after Explorer has had time to process the individual item notifications.
/// A subsequent operation may already have moved the restored item back into a group.
pub fn refresh_if_missing(paths: &[PathBuf]) -> Result<bool, String> {
    if paths.is_empty() {
        return Ok(false);
    }
    let (items, _) = items_with_metrics()?;
    if !needs_refresh(paths, &items, |p| std::fs::symlink_metadata(p).is_ok()) {
        return Ok(false);
    }
    let _ctx = Context::enter()?;
    let shell = Desktop::shell_view().map_err(shell_error)?;
    unsafe { shell.Refresh() }.map_err(shell_error)?;
    Ok(true)
}

pub fn selected() -> Result<Vec<PathBuf>, String> {
    let _ctx = Context::enter()?;
    // Cached hits already have screen coordinates. Avoid the layout/DPI
    // queries and defer GetFolder until Explorer confirms a selection.
    let view: IFolderView = Desktop::shell_view()
        .and_then(|shell| shell.cast())
        .map_err(shell_error)?;
    let mut paths = Vec::new();
    Desktop::scan_view(&view, None, SVGIO_SELECTION, |_, path| {
        paths.push(path);
        false
    })
    .map_err(shell_error)?;
    Ok(paths)
}

/// Best effort after a desktop click has actually opened the group's popup.
/// Never clear the desktop's selection globally or transfer focus to Explorer.
pub fn deselect_opened_group(path: &Path, popup: usize) {
    use windows::Win32::UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_CONTROL, VK_LBUTTON, VK_LWIN, VK_MBUTTON, VK_MENU, VK_RBUTTON,
            VK_RWIN, VK_SHIFT, VK_XBUTTON1, VK_XBUTTON2,
        },
        Shell::{SVSI_DESELECT, SVSI_NOTAKEFOCUS},
        WindowsAndMessaging::GetForegroundWindow,
    };

    let popup_active = || unsafe {
        GetForegroundWindow().0 as usize == popup
            && [
                VK_LBUTTON,
                VK_RBUTTON,
                VK_MBUTTON,
                VK_XBUTTON1,
                VK_XBUTTON2,
                VK_SHIFT,
                VK_CONTROL,
                VK_MENU,
                VK_LWIN,
                VK_RWIN,
            ]
            .iter()
            .all(|key| GetAsyncKeyState(key.0 as i32) >= 0)
    };
    if popup == 0 || !path.is_absolute() || !popup_active() {
        return;
    }
    let Ok(_ctx) = Context::enter() else { return };
    let Ok(shell) = Desktop::shell_view() else {
        return;
    };
    let Ok(view) = shell.cast::<IFolderView>() else {
        return;
    };
    let Ok(iter) = (unsafe { view.Items::<IEnumIDList>(SVGIO_SELECTION) }) else {
        return;
    };

    // Ask for at most two raw PIDLs. Filtering paths first would miss a
    // second, virtual selection such as the Recycle Bin.
    let mut ids = [std::ptr::null_mut(); 2];
    let mut count = 0;
    let result = unsafe { iter.Next(&mut ids, Some(&mut count)) };
    let [id, _other] = ids.map(Pidl);
    if result.is_err() || count != 1 || id.0.is_null() {
        return;
    }
    let Ok(folder) = (unsafe { view.GetFolder::<IShellFolder>() }) else {
        return;
    };
    if !Desktop::path(&folder, &id).is_ok_and(|selected| crate::groups::same(&selected, path))
        || unsafe { view.ItemCount(SVGIO_SELECTION) }.ok() != Some(1)
        || !popup_active()
    {
        return;
    }
    // The PIDL belongs to this same Shell view. A subsequent selection
    // elsewhere cannot redirect this call to a different list-view index.
    unsafe {
        let _ = shell.SelectItem(
            id.0.cast_const(),
            (SVSI_DESELECT.0 | SVSI_NOTAKEFOCUS.0) as u32,
        );
    }
}

// Let the Desktop folder own the rename and its paired old/new PIDL
// notification. A second directory-wide notification can reset the layout.
pub fn rename_group(group: &crate::groups::Source, name: &str) -> Result<(), String> {
    let _ctx = Context::enter()?;
    let desktop = Desktop::connect().map_err(shell_error)?;
    let id = desktop.find(&group.path)?;
    let mut flags = SFGAO_CANRENAME.0;
    unsafe {
        desktop
            .folder
            .GetAttributesOf(&[id.0.cast_const()], &mut flags)
    }
    .map_err(shell_error)?;
    if flags & SFGAO_CANRENAME.0 == 0 {
        return Err("Windows ไม่อนุญาตให้เปลี่ยนชื่อกลุ่มนี้".into());
    }
    group.verify()?;
    unsafe {
        desktop
            .folder
            .SetNameOf(None, id.0, &HSTRING::from(name), SHGDN_NORMAL, None)
    }
    .map_err(|e| format!("เปลี่ยนชื่อกลุ่มไม่ได้ ({e})"))
}

pub fn position(path: &Path, x: i32, y: i32) -> Result<(), String> {
    let _ctx = Context::enter()?;
    let desktop = Desktop::connect().map_err(shell_error)?;
    if desktop.metrics.auto_arrange {
        return Err("Windows เปิดการจัดเรียงไอคอนอัตโนมัติอยู่".into());
    }
    let id = desktop.find(path)?;
    let offset = desktop.metrics.offset(desktop.origin);
    let point = to_view(offset, x, y);
    let pidl = id.0.cast_const();
    // SVSI_NOSTATECHANGE is defined separately from the SVSI enum in the SDK.
    const NO_STATE_CHANGE: u32 = 0x8000_0000;
    unsafe {
        desktop.view.SelectAndPositionItems(
            1,
            &pidl,
            Some(&point),
            SVSI_POSITIONITEM.0 as u32 | NO_STATE_CHANGE,
        )
    }
    .map_err(|e| format!("จัดตำแหน่งไอคอนไม่ได้ ({e})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_existing_items_missing_from_the_view_need_refresh() {
        let paths = [
            PathBuf::from(r"C:\Desktop\Film.lnk"),
            PathBuf::from(r"C:\Desktop\งาน"),
        ];
        let items = [DesktopItem {
            path: r"C:\Desktop\film.LNK".into(),
            x: 50,
            y: 75,
        }];
        assert!(!needs_refresh(&paths[..1], &items, |_| true));
        assert!(!needs_refresh(&paths, &items, |p| p == paths[0]));
        assert!(needs_refresh(&paths, &items, |p| p == paths[1]));
    }

    #[test]
    fn transfer_notifications_distinguish_files_from_folders() {
        assert_eq!(move_events(false), (SHCNE_DELETE, SHCNE_CREATE));
        assert_eq!(move_events(true), (SHCNE_RMDIR, SHCNE_MKDIR));
        assert!(shell_name(Path::new(r"C:\Desktop\ไฟล์.lnk")).is_some());
        assert!(shell_name(Path::new("C:\\Desktop\\a\0b")).is_none());
        assert!(shell_name(Path::new("relative")).is_none());
        let long_name = format!(r"C:\Desktop\{}", "x".repeat(MAX_PATH as usize));
        assert!(shell_name(Path::new(&long_name)).is_none());
    }

    fn sample() -> DesktopMetrics {
        DesktopMetrics {
            spacing_x: 76,
            spacing_y: 98,
            icon_size: 48,
            dpi: 96,
            auto_arrange: false,
        }
    }

    #[test]
    fn center_tracks_the_image_not_the_label_cell() {
        let offset = sample().offset(POINT::default());
        let anchor = POINT { x: 14, y: 311 };
        let center = to_screen(offset, anchor).unwrap();
        assert_eq!(center.x, 38);
        assert_eq!(center.y, 338);
        assert_eq!(to_view(offset, center.x, center.y), anchor);
    }

    #[test]
    fn negative_monitors_and_high_dpi_use_physical_pixels_once() {
        let metrics = DesktopMetrics {
            icon_size: 96,
            dpi: 192,
            ..sample()
        };
        let offset = metrics.offset(POINT { x: -3840, y: -2160 });
        let anchor = POINT { x: 72, y: 54 };
        let center = to_screen(offset, anchor).unwrap();
        assert_eq!(center.x, -3720);
        assert_eq!(center.y, -2052);
        assert_eq!(to_view(offset, center.x, center.y), anchor);
    }

    #[test]
    fn parked_icons_are_not_drop_targets() {
        let offset = sample().offset(POINT::default());
        assert!(to_screen(
            offset,
            POINT {
                x: -20000,
                y: -20000
            }
        )
        .is_none());
        assert!(to_screen(offset, POINT { x: -1, y: -1 }).is_some());
    }

    #[test]
    #[ignore = "requires an interactive Windows Explorer session; read-only"]
    fn inspect_desktop() {
        let grid = snap_layout().unwrap();
        eprintln!(
            "Desktop spacing {:?}, occupied {}",
            grid.spacing,
            grid.occupied.len()
        );
        assert!(desktop_dir().unwrap().is_absolute());
        let selected = selected().unwrap();
        assert!(selected.iter().all(|p| p.is_absolute()));
        eprintln!("selected {}", selected.len());
        let (items, metrics) = items_with_metrics().unwrap();
        assert!(metrics.spacing_x > 0 && metrics.spacing_y > 0);
        assert!(metrics.dpi > 0 && metrics.icon_size > 0);
        assert!(items.iter().all(|i| i.path.is_absolute()));
        let centers: std::collections::HashSet<_> = items.iter().map(|i| (i.x, i.y)).collect();
        let data = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
            .join("local.desknest.desktop/DesktopGroups");
        if data.is_dir() {
            let g = crate::groups::Groups::new(desktop_dir().unwrap(), data).unwrap();
            let groups = g.groups().unwrap();
            eprintln!("DeskNest groups on Desktop: {}", groups.len());
            for entry in groups {
                let center = items
                    .iter()
                    .find(|item| crate::groups::same(&entry.path, &item.path))
                    .map(|item| (item.x, item.y));
                let sharing = items.iter().filter(|i| Some((i.x, i.y)) == center).count();
                eprintln!("Group center {center:?}, icons sharing center {sharing}");
            }
        }
        eprintln!(
            "{metrics:?}, {} items, {} distinct centers",
            items.len(),
            centers.len()
        );
    }
}
