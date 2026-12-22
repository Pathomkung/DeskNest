//! Groups are ordinary directories. The per-user marker identifies the same directory
//! after Explorer renames it; it never contains a list of files to move on startup.
use crate::{desktop, files, settings::IconStyle, shortcut, watch::Restored};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, OpenOptions},
    hash::{DefaultHasher, Hash, Hasher},
    io::Write,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
    sync::{mpsc, Arc, Mutex},
};
use windows::core::HSTRING;
use windows::Win32::{
    Foundation::HANDLE,
    Storage::FileSystem::{
        GetFileInformationByHandle, MoveFileExW, BY_HANDLE_FILE_INFORMATION, FILE_ATTRIBUTE_SYSTEM,
        FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, MOVEFILE_WRITE_THROUGH,
    },
};
pub type Reply<T> = Result<T, String>;
pub fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[derive(Clone)]
pub struct Groups {
    pub root: PathBuf,
    pub(crate) public: Option<PathBuf>,
    pub data: PathBuf,
    preview_lock: Arc<Mutex<()>>,
    pub(crate) tile_dirty: Arc<std::sync::atomic::AtomicBool>,
    icon_style: Arc<Mutex<IconStyle>>,
    previews: Option<mpsc::Sender<Preview>>,
    desktop: Option<Restored>,
}
enum Preview {
    All,
    Refresh(Source),
    Barrier(mpsc::Sender<()>),
}
#[derive(Clone, Debug)]
pub struct Source {
    pub path: PathBuf,
    pub(crate) id: String,
}
pub fn same(a: &Path, b: &Path) -> bool {
    a == b || a.as_os_str().eq_ignore_ascii_case(b.as_os_str())
}
fn parent_is(path: &Path, root: &Path) -> bool {
    path.parent().is_some_and(|p| same(p, root)) && path.file_name().is_some()
}
fn identity(p: &Path) -> Reply<String> {
    let file = OpenOptions::new()
        .access_mode(0)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS.0 | FILE_FLAG_OPEN_REPARSE_POINT.0)
        .open(p)
        .map_err(err)?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    unsafe { GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info) }.map_err(err)?;
    Ok(format!(
        "{:08x}{:08x}{:08x}{:08x}{:08x}",
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
        info.ftCreationTime.dwHighDateTime,
        info.ftCreationTime.dwLowDateTime
    ))
}
impl Source {
    fn capture(path: &Path) -> Reply<Self> {
        if path.to_str().is_none() {
            return Err("ไม่รองรับชื่อไฟล์นี้".into());
        }
        Ok(Self {
            path: path.to_owned(),
            id: identity(path)?,
        })
    }
    pub fn verify(&self) -> Reply<()> {
        if identity(&self.path).as_ref().ok() != Some(&self.id) {
            return Err(format!(
                "รายการเปลี่ยนไปแล้ว กรุณาลองใหม่ ({})",
                label(&self.path)
            ));
        }
        Ok(())
    }
}
pub fn label(p: &Path) -> String {
    p.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}
fn valid_name(name: &str) -> Reply<&str> {
    let n = name.trim();
    let base = n
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    if n.is_empty()
        || n.ends_with('.')
        || n.encode_utf16().count() > 100
        || n.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*'])
        || n.chars().any(char::is_control)
        || matches!(
            base.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        )
        || ((base.starts_with("COM") || base.starts_with("LPT"))
            && base.len() == 4
            && base.as_bytes()[3].is_ascii_digit())
        || n.eq_ignore_ascii_case("desktop.ini")
    {
        return Err("กรุณาเลือกชื่อโฟลเดอร์ที่ใช้ได้ใน Windows".into());
    }
    Ok(n)
}
fn free(p: &Path) -> Reply<()> {
    match fs::symlink_metadata(p) {
        Ok(_) => Err(format!("มี “{}” อยู่แล้ว กรุณาเปลี่ยนชื่อก่อน", label(p))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(err(e)),
    }
}
// No COPY_ALLOWED and no REPLACE_EXISTING. Even if another app races the preflight,
// Windows will not overwrite an existing name or perform a cross-volume copy.
fn move_one(a: &Path, b: &Path) -> Reply<()> {
    unsafe { MoveFileExW(&HSTRING::from(a), &HSTRING::from(b), MOVEFILE_WRITE_THROUGH) }
        .map_err(|e| format!("ย้าย “{}” ไม่ได้ ({e})", label(a)))
}
fn transfer(
    sources: &[Source],
    dest: &Path,
    desktop: Option<&Restored>,
    duplicates: &HashSet<&Path>,
) -> Reply<()> {
    // Stage only tracked, unchanged duplicates until the entire batch succeeds.
    let scratch = if duplicates.is_empty() {
        None
    } else {
        let parent = sources
            .first()
            .and_then(|s| s.path.parent())
            .ok_or("ไม่พบกลุ่ม")?;
        Some(tempfile::tempdir_in(parent).map_err(err)?)
    };
    let mut plan = Vec::new();
    let mut names = HashSet::new();
    for s in sources {
        s.verify()?;
        if !names.insert(label(&s.path).to_lowercase()) {
            return Err("รายการซ้ำกัน".into());
        }
        let target = scratch
            .as_ref()
            .filter(|_| duplicates.contains(s.path.as_path()))
            .map_or(dest, |d| d.path());
        let to = target.join(s.path.file_name().ok_or("ไม่พบชื่อรายการ")?);
        free(&to)?;
        plan.push((s, to));
    }
    for (i, (s, to)) in plan.iter().enumerate() {
        if let Err(e) = s.verify().and_then(|_| move_one(&s.path, to)) {
            let mut stuck = Vec::new();
            for (old, new) in plan[..i].iter().rev() {
                if identity(new).ok().as_ref() != Some(&old.id) || move_one(new, &old.path).is_err()
                {
                    stuck.push(new.display().to_string());
                }
            }
            if !stuck.is_empty() {
                return Err(format!("{e} กรุณาตรวจรายการที่ยังอยู่ใน {}", stuck.join(", ")));
            }
            return Err(e);
        }
    }
    // Notify only after the whole batch has committed, never during rollback.
    if let Some(restored) = desktop.filter(|_| !plan.is_empty()) {
        plan.retain(|(_, to)| parent_is(to, dest));
        desktop::notify_moves(plan.iter().map(|(s, to)| (s.path.as_path(), to.as_path())));
        if same(dest, &restored.root) {
            restored.schedule(plan.into_iter().map(|(_, to)| to));
        }
    }
    Ok(())
}
impl Groups {
    pub fn new(root: PathBuf, data: PathBuf) -> Reply<Self> {
        fs::create_dir_all(&data).map_err(err)?;
        Ok(Self {
            root,
            data,
            public: None,
            preview_lock: Arc::default(),
            tile_dirty: Arc::default(),
            icon_style: Arc::default(),
            previews: None,
            desktop: None,
        })
    }
    pub fn on_live_desktop(mut self, restored: Restored) -> Self {
        if same(&self.root, &restored.root) {
            self.desktop = Some(restored);
        }
        self
    }
    // Only the worker touches the Shell image cache after a move. It reads the
    // latest filesystem state, never a snapshot supplied by a UI event.
    pub fn background_previews(mut self) -> Reply<Self> {
        let (tx, rx) = mpsc::channel::<Preview>();
        let worker = self.clone();
        std::thread::Builder::new()
            .name("group-icons".into())
            .spawn(move || {
                let mut pending = HashMap::new();
                while let Ok(first) = rx.recv() {
                    let mut barrier = None;
                    let mut all = false;
                    for job in std::iter::once(first).chain(rx.try_iter().take(128)) {
                        match job {
                            Preview::All => all = true,
                            Preview::Refresh(group) => {
                                pending.insert(group.id.clone(), group);
                            }
                            Preview::Barrier(done) => {
                                barrier = Some(done);
                                break;
                            }
                        }
                    }
                    if all {
                        // Coalesce preference changes. Scan on this worker, not on
                        // the UI thread or in the path that opens a clicked group.
                        if let Ok(entries) = worker.groups() {
                            for entry in entries {
                                if let Some(group) = worker.group(&entry.path) {
                                    pending.insert(group.id.clone(), group);
                                }
                            }
                        }
                    }
                    for group in pending.drain().map(|(_, item)| item) {
                        let _ = worker.sync_preview(&group);
                    }
                    if let Some(done) = barrier {
                        let _ = done.send(());
                    }
                }
            })
            .map_err(err)?;
        self.previews = Some(tx);
        Ok(self)
    }
    pub fn flush_previews(&self, timeout: std::time::Duration) -> bool {
        let Some(queue) = &self.previews else {
            return true;
        };
        let (done, rx) = mpsc::channel();
        queue.send(Preview::Barrier(done)).is_ok() && rx.recv_timeout(timeout).is_ok()
    }
    fn refresh_preview(&self, group: &Source) {
        if let Some(queue) = &self.previews {
            if queue.send(Preview::Refresh(group.clone())).is_ok() {
                return;
            }
        }
        let _ = self.sync_preview(group);
    }
    fn on_desktop(&self, p: &Path) -> bool {
        parent_is(p, &self.root)
    }
    fn marker(&self, s: &Source) -> PathBuf {
        self.data.join(format!("{}.group", s.id))
    }
    fn order_file(&self, group: &Source) -> PathBuf {
        self.data.join(format!("{}.order.json", group.id))
    }
    // Ordering only influences the grid. Always use fresh directory entries as
    // the source of real paths, including after an external rename or deletion.
    pub fn members(&self, group: &Source) -> Reply<Vec<files::Entry>> {
        if self.previews.is_none() {
            return self.sync_preview(group);
        }
        let items = self.ordered_members(group)?;
        self.refresh_preview(group);
        Ok(items)
    }
    pub(crate) fn ordered_members(&self, group: &Source) -> Reply<Vec<files::Entry>> {
        self.ensure(group)?;
        let mut entries = files::list(&group.path)?;
        entries.retain(|e| !label(&e.path).eq_ignore_ascii_case("desktop.ini"));
        let order = fs::read(self.order_file(group))
            .ok()
            .and_then(|b| serde_json::from_slice::<Vec<String>>(&b).ok());
        if let Some(saved) = order {
            let ranks: HashMap<_, _> = saved.into_iter().enumerate().map(|(i, n)| (n, i)).collect();
            entries
                .sort_by_cached_key(|e| ranks.get(&label(&e.path)).copied().unwrap_or(usize::MAX));
        }
        Ok(entries)
    }
    fn store_order(&self, group: &Source, names: &[String]) -> Reply<()> {
        let mut f = tempfile::NamedTempFile::new_in(&self.data).map_err(err)?;
        serde_json::to_writer(&mut f, names).map_err(err)?;
        f.persist(self.order_file(group))
            .map_err(|e| err(e.error))?;
        Ok(())
    }
    pub fn reorder(
        &self,
        group: &Source,
        visible: &[files::Entry],
        from: usize,
        to: usize,
    ) -> Reply<()> {
        let current = self.ordered_members(group)?;
        if from >= current.len()
            || to >= current.len()
            || current
                .iter()
                .map(|e| &e.path)
                .ne(visible.iter().map(|e| &e.path))
        {
            return Err("รายการเปลี่ยนไปแล้ว กด F5 แล้วลองอีกครั้ง".into());
        }
        let mut names: Vec<_> = current.iter().map(|e| label(&e.path)).collect();
        let name = names.remove(from);
        names.insert(to, name);
        self.store_order(group, &names)?;
        if from.min(to) < 9 {
            self.refresh_preview(group);
        }
        Ok(())
    }
    // Explorer caches icons by their resource path. Give different visible grids
    // different paths, including on the first upgrade from the fixed -grid.ico.
    fn grid_icon(&self, group: &Source, signature: &[u8], style: IconStyle) -> PathBuf {
        let mut hash = DefaultHasher::new();
        hash.write(b"DeskNest themed grid v1");
        style.hash(&mut hash);
        hash.write(signature);
        self.data
            .join(format!("{}-grid-{:016x}.ico", group.id, hash.finish()))
    }
    pub(crate) fn bound_icon(&self, group: &Source) -> Option<PathBuf> {
        let path = shortcut::owned_icon(&group.path, &self.data)?;
        let filename = path.file_name()?.to_str()?;
        let suffix = filename.strip_prefix(&group.id)?;
        let versioned = suffix
            .strip_prefix("-grid-")
            .and_then(|s| s.strip_suffix(".ico"))
            .is_some_and(|s| s.len() == 16 && s.bytes().all(|b| b.is_ascii_hexdigit()));
        (versioned || matches!(suffix, "-grid.ico" | ".ico")).then_some(path)
    }
    fn preview_stamp(&self, group: &Source) -> PathBuf {
        self.data.join(format!("{}-grid.json", group.id))
    }
    pub(crate) fn tile_style(&self) -> IconStyle {
        *self.icon_style.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn set_icon_style(&self, style: IconStyle) -> bool {
        let mut current = self.icon_style.lock().unwrap_or_else(|e| e.into_inner());
        std::mem::replace(&mut *current, style) != style
    }
    // Reconcile Explorer changes and interrupted upgrades on startup as well as open/F5.
    pub fn upgrade_previews(&self) {
        if let Some(queue) = &self.previews {
            if queue.send(Preview::All).is_ok() {
                return;
            }
        }
        if let Ok(groups) = self.groups() {
            for entry in groups {
                let Some(group) = self.group(&entry.path) else {
                    continue;
                };
                self.refresh_preview(&group);
            }
        }
    }
    pub fn preview_data(&self, path: &Path) -> Option<image::RgbaImage> {
        let group = self.group(path)?;
        let bytes = {
            // Read the active resource before a later update retires it.
            let _guard = self.preview_lock.lock().ok()?;
            let list = self.ordered_members(&group).ok()?;
            let path = self.update_icon(&group, &list).ok()?;
            if fs::metadata(&path).ok()?.len() > 2_000_000 {
                return None;
            }
            fs::read(path).ok()?
        };
        Some(
            image::load_from_memory_with_format(&bytes, image::ImageFormat::Ico)
                .ok()?
                .into_rgba8(),
        )
    }
    pub fn group(&self, p: &Path) -> Option<Source> {
        if !self.on_desktop(p) || !fs::symlink_metadata(p).ok()?.is_dir() {
            return None;
        }
        let s = Source::capture(p).ok()?;
        self.marker(&s).is_file().then_some(s)
    }
    pub fn groups(&self) -> Reply<Vec<files::Entry>> {
        // A tile-backed folder is intentionally absent from Explorer's icon list.
        let mut entries = Vec::new();
        for item in fs::read_dir(&self.root).map_err(err)? {
            let item = item.map_err(err)?;
            if item.file_type().is_ok_and(|t| t.is_dir()) && self.group(&item.path()).is_some() {
                entries.push(files::describe(&item.path()));
            }
        }
        entries.sort_by_cached_key(|e| e.name.to_lowercase());
        Ok(entries)
    }
    pub(crate) fn public_shortcut(&self, p: &Path) -> bool {
        use windows::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT,
        };
        self.public.as_ref().is_some_and(|dir| parent_is(p, dir))
            && p.extension().is_some_and(|ext| {
                ext.eq_ignore_ascii_case("lnk") || ext.eq_ignore_ascii_case("url")
            })
            && fs::symlink_metadata(p).is_ok_and(|m| {
                m.is_file()
                    && m.file_attributes()
                        & (FILE_ATTRIBUTE_REPARSE_POINT.0
                            | FILE_ATTRIBUTE_HIDDEN.0
                            | FILE_ATTRIBUTE_SYSTEM.0)
                        == 0
            })
    }
    pub fn eligible(&self, p: &Path) -> bool {
        self.public_shortcut(p)
            || self.on_desktop(p)
                && !label(p).eq_ignore_ascii_case("desktop.ini")
                && fs::symlink_metadata(p)
                    .is_ok_and(|m| m.file_attributes() & FILE_ATTRIBUTE_SYSTEM.0 == 0)
    }
    pub fn capture(&self, paths: &[PathBuf]) -> Reply<Vec<Source>> {
        let mut result = Vec::new();
        for p in paths {
            if !self.eligible(p) {
                return Err(
                    "เลือกไฟล์บน Desktop ของคุณ หรือทางลัด .lnk และ .url บน Public Desktop".into(),
                );
            }
            if self.group(p).is_some() {
                return Err("ลากรายการเดี่ยวมาวางบนกลุ่มเพื่อเพิ่มสมาชิก".into());
            }
            if !result.iter().any(|s: &Source| same(&s.path, p)) {
                result.push(Source::capture(p)?)
            }
        }
        Ok(result)
    }
    pub fn next_name(&self) -> String {
        (1..10000)
            .map(|i| {
                if i == 1 {
                    crate::i18n::tr("กลุ่มใหม่").to_string()
                } else {
                    format!("{} {i}", crate::i18n::tr("กลุ่มใหม่"))
                }
            })
            .find(|n| free(&self.root.join(n)).is_ok())
            .unwrap_or_default()
    }
    pub fn create(&self, name: &str, sources: &[Source]) -> Reply<Source> {
        if sources.len() < 2 {
            return Err("เลือกอย่างน้อยสองรายการเพื่อสร้างกลุ่ม".into());
        }
        self.create_folder(name, sources)
    }
    pub fn create_empty(&self, name: &str) -> Reply<Source> {
        self.create_folder(name, &[])
    }
    fn create_folder(&self, name: &str, sources: &[Source]) -> Reply<Source> {
        let folder = self.root.join(valid_name(name)?);
        free(&folder)?;
        self.validate(sources)?;
        fs::create_dir(&folder).map_err(err)?;
        let result = (|| {
            let group = Source::capture(&folder)?;
            let marker = self.marker(&group);
            OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&marker)
                .map_err(err)?;
            if let Err(e) = self.import(sources, &folder) {
                if fs::remove_dir(&folder).is_ok() {
                    let _ = fs::remove_file(marker);
                }
                return Err(e);
            }
            let names: Vec<_> = sources.iter().map(|s| label(&s.path)).collect();
            let _ = self.store_order(&group, &names);
            if self.desktop.is_some() {
                desktop::notify_folder(&folder, true);
            }
            self.refresh_preview(&group);
            Ok(group)
        })();
        if result.is_err() {
            let _ = fs::remove_dir(&folder);
        }
        result
    }
    fn validate(&self, sources: &[Source]) -> Reply<()> {
        for s in sources {
            s.verify()?;
            if !self.eligible(&s.path) || self.group(&s.path).is_some() {
                return Err("ไม่สามารถย้ายรายการนี้เข้ากลุ่ม".into());
            }
        }
        Ok(())
    }
    fn ensure(&self, group: &Source) -> Reply<()> {
        group.verify()?;
        if self.group(&group.path).is_none() {
            return Err("ไม่พบกลุ่มบน Desktop".into());
        }
        Ok(())
    }
    // Stage public shortcuts on the destination volume. The normal no-overwrite
    // transaction then moves only these copies and the user's own originals.
    fn import(&self, sources: &[Source], folder: &Path) -> Reply<Vec<Source>> {
        use windows::Win32::Storage::FileSystem::CopyFileW;
        if sources.iter().all(|s| self.on_desktop(&s.path)) {
            transfer(sources, folder, self.desktop.as_ref(), &HashSet::new())?;
            return Ok(sources.to_vec());
        }
        let mut staged = sources.to_vec();
        let scratch = tempfile::tempdir_in(folder).map_err(err)?;
        let mut records = Vec::new();
        let result = (|| {
            for item in &mut staged {
                if self.on_desktop(&item.path) {
                    continue;
                }
                item.verify()?;
                if !self.public_shortcut(&item.path) {
                    return Err("ไม่รองรับรายการนี้".into());
                }
                let copy = scratch
                    .path()
                    .join(item.path.file_name().ok_or("ไม่พบชื่อรายการ")?);
                unsafe {
                    CopyFileW(
                        &HSTRING::from(item.path.as_path()),
                        &HSTRING::from(copy.as_path()),
                        true,
                    )
                }
                .map_err(err)?;
                item.verify()?;
                *item = Source::capture(&copy)?;
                let record = self.copy_record(item);
                let mut file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .open(&record)
                    .map_err(err)?;
                records.push(record);
                file.write_all(label(&copy).as_bytes()).map_err(err)?;
            }
            transfer(&staged, folder, self.desktop.as_ref(), &HashSet::new())
        })();
        if let Err(e) = result {
            for record in records {
                let _ = fs::remove_file(record);
            }
            return Err(e);
        }
        for (item, original) in staged.iter_mut().zip(sources) {
            item.path.clone_from(&original.path);
        }
        Ok(staged)
    }
    fn copy_record(&self, s: &Source) -> PathBuf {
        self.data.join(format!("{}.public", s.id))
    }
    fn unchanged_copy(&self, s: &Source) -> bool {
        let Some(dir) = &self.public else {
            return false;
        };
        let name = label(&s.path);
        if fs::read_to_string(self.copy_record(s)).ok().as_ref() != Some(&name) {
            return false;
        }
        let shared = dir.join(name);
        if !self.public_shortcut(&shared)
            || !fs::symlink_metadata(&s.path).is_ok_and(|m| {
                m.is_file()
                    && m.len() <= 4 * 1024 * 1024
                    && fs::metadata(&shared).is_ok_and(|other| other.len() == m.len())
            })
        {
            return false;
        }
        matches!((fs::read(&shared),fs::read(&s.path)),(Ok(a),Ok(b)) if a==b)
    }
    fn restore_members(&self, items: &[Source]) -> Reply<bool> {
        let duplicates = items
            .iter()
            .filter(|s| self.unchanged_copy(s))
            .map(|s| s.path.as_path())
            .collect();
        transfer(items, &self.root, self.desktop.as_ref(), &duplicates)?;
        for item in items {
            let _ = fs::remove_file(self.copy_record(item));
        }
        Ok(!duplicates.is_empty())
    }
    pub fn add(&self, group: &Source, sources: &[Source]) -> Reply<Vec<Source>> {
        self.ensure(group)?;
        self.validate(sources)?;
        let mut names: Vec<_> = self
            .ordered_members(group)?
            .iter()
            .map(|e| label(&e.path))
            .collect();
        names.extend(sources.iter().map(|s| label(&s.path)));
        let receipt = self.import(sources, &group.path)?;
        let _ = self.store_order(group, &names);
        self.refresh_preview(group);
        Ok(receipt)
    }
    // Only reverse the last recorded transfer. Reusing the original IDs avoids
    // taking an unrelated file that was substituted under the same name.
    pub fn undo_add(&self, group: &Source, originals: &[Source]) -> Reply<()> {
        self.ensure(group)?;
        if originals.is_empty() {
            return Err("ไม่มีรายการให้เลิกทำ".into());
        }
        let mut moved = Vec::with_capacity(originals.len());
        for original in originals {
            if !self.on_desktop(&original.path)
                && !self
                    .public
                    .as_ref()
                    .is_some_and(|p| parent_is(&original.path, p))
            {
                return Err("รายการเดิมอยู่นอก Desktop".into());
            }
            let mut member = original.clone();
            member.path = group
                .path
                .join(original.path.file_name().ok_or("ไม่พบชื่อรายการ")?);
            moved.push(member);
        }
        self.restore_members(&moved)?;
        if let Ok(items) = self.ordered_members(group) {
            let _ = self.store_order(
                group,
                &items.iter().map(|e| label(&e.path)).collect::<Vec<_>>(),
            );
        }
        self.refresh_preview(group);
        Ok(())
    }
    pub fn rename(&self, group: &Source, name: &str) -> Reply<Source> {
        let guard = self.preview_lock.lock().map_err(err)?;
        self.ensure(group)?;
        let name = valid_name(name)?;
        let to = self.root.join(name);
        if same(&to, &group.path) {
            return Ok(group.clone());
        }
        free(&to)?;
        if self.desktop.is_some() && !crate::tiles::managed(self, group) {
            desktop::rename_group(group, name)?;
        } else {
            move_one(&group.path, &to)?;
        }
        let renamed = Source {
            path: to,
            id: group.id.clone(),
        };
        renamed.verify()?;
        drop(guard);
        self.refresh_preview(&renamed);
        Ok(renamed)
    }
    pub fn extract(&self, group: &Source, path: &Path) -> Reply<bool> {
        self.ensure(group)?;
        if !parent_is(path, &group.path) || label(path).eq_ignore_ascii_case("desktop.ini") {
            return Err("รายการไม่อยู่ในกลุ่ม".into());
        }
        let names: Vec<_> = self
            .ordered_members(group)?
            .iter()
            .filter(|e| e.path != path)
            .map(|e| label(&e.path))
            .collect();
        let removed_copy = self.restore_members(&[Source::capture(path)?])?;
        let _ = self.store_order(group, &names);
        self.refresh_preview(group);
        Ok(removed_copy)
    }
    fn pending_marker(&self, group: &Source) -> PathBuf {
        self.data.join(format!("{}.group-pending", group.id))
    }
    fn owns_ini(&self, group: &Source) -> bool {
        let ini = group.path.join("desktop.ini");
        let Some(meta) = fs::symlink_metadata(&ini).ok() else {
            return false;
        };
        if !meta.is_file() || meta.len() == 0 || meta.len() > 65536 {
            return false;
        }
        let Ok(bytes) = fs::read(&ini) else {
            return false;
        };
        let marker = self.marker(group);
        if fs::read(&marker).is_ok_and(|saved| saved == bytes) {
            return true;
        }
        // The Shell may have finished just before a crash. The pending marker
        // is an independently generated template, never a copy of user settings.
        let pending = self.pending_marker(group);
        if fs::read(&pending).is_ok_and(|expected| expected == bytes) {
            let _ = fs::rename(pending, marker);
            return true;
        }
        false
    }
    fn can_customize(&self, group: &Source) -> bool {
        self.owns_ini(group)
            || (free(&group.path.join("desktop.ini")).is_ok()
                && fs::metadata(self.marker(group)).is_ok_and(|m| m.len() == 0))
    }
    fn sync_preview(&self, group: &Source) -> Reply<Vec<files::Entry>> {
        // Startup, library thumbnails and the open group can request the same icon.
        let _guard = self.preview_lock.lock().map_err(err)?;
        let list = self.ordered_members(group)?;
        // A failed preview must never turn an already completed move into an error.
        if self.update_icon(group, &list).is_ok() {
            self.tile_dirty
                .store(true, std::sync::atomic::Ordering::Release);
        }
        Ok(list)
    }
    fn update_icon(&self, group: &Source, list: &[files::Entry]) -> Reply<PathBuf> {
        let changed = "การตั้งค่าโฟลเดอร์ถูกแก้ไข";
        if !self.can_customize(group) {
            return Err(changed.into());
        }
        let keys: Vec<_> = list
            .iter()
            .take(9)
            .map(|e| (label(&e.path), e.is_dir))
            .collect();
        let signature = serde_json::to_vec(&keys).map_err(err)?;
        let stamp = self.preview_stamp(group);
        // A concurrent slider commit may change the next render, but never
        // the relationship between this cache key and the encoded pixels.
        let style = *self.icon_style.lock().map_err(err)?;
        let path = self.grid_icon(group, &signature, style);
        let bound = self.bound_icon(group);
        // Explorer's folder customization API strips SYSTEM when rewriting
        // desktop.ini. While a tile is active update only the private pixels.
        if let Some(resource) = bound
            .as_ref()
            .filter(|_| crate::tiles::managed(self, group))
        {
            let key = label(&path);
            if !fs::read(&stamp).is_ok_and(|old| old == key.as_bytes()) {
                let paths: Vec<_> = list.iter().take(9).map(|e| e.path.clone()).collect();
                shortcut::group_icon(resource, &paths, style)?;
                let mut file = tempfile::NamedTempFile::new_in(&self.data).map_err(err)?;
                file.write_all(key.as_bytes()).map_err(err)?;
                file.persist(stamp).map_err(err)?;
            }
            return Ok(resource.clone());
        }
        let current =
            bound.as_ref() == Some(&path) && fs::read(&stamp).is_ok_and(|old| old == signature);
        if current {
            return Ok(path);
        }
        let paths: Vec<_> = list.iter().take(9).map(|e| e.path.clone()).collect();
        shortcut::group_icon(&path, &paths, style)?;
        self.ensure(group)?;
        if bound.as_ref() == Some(&path) {
            shortcut::refresh(&group.path, &path)?;
        } else {
            // Ask Windows for the expected bytes in a scratch folder. Only
            // replay already trusted settings, never a live copy from the desktop.
            let scratch = tempfile::tempdir_in(&self.data).map_err(err)?;
            let saved = fs::read(self.marker(group)).map_err(err)?;
            if !saved.is_empty() {
                fs::write(scratch.path().join("desktop.ini"), saved).map_err(err)?;
            }
            shortcut::customize(scratch.path(), &path)?;
            let expected = fs::read(scratch.path().join("desktop.ini")).map_err(err)?;
            let mut pending = tempfile::NamedTempFile::new_in(&self.data).map_err(err)?;
            pending.write_all(&expected).map_err(err)?;
            pending.persist(self.pending_marker(group)).map_err(err)?;
            self.ensure(group)?;
            if !self.can_customize(group) {
                return Err(changed.into());
            }
            shortcut::customize(&group.path, &path)?;
            if !self.owns_ini(group) {
                return Err(changed.into());
            }
        }
        let mut file = tempfile::NamedTempFile::new_in(&self.data).map_err(err)?;
        file.write_all(&signature).map_err(err)?;
        file.persist(stamp).map_err(err)?;
        if let Some(old) = bound.filter(|p| *p != path) {
            shortcut::retire_icon(&old);
        }
        Ok(path)
    }
    pub fn ungroup(&self, group: &Source) -> Reply<()> {
        self.remove_group(group, false)
    }
    pub fn delete_empty(&self, group: &Source) -> Reply<()> {
        self.remove_group(group, true)
    }
    pub fn is_empty_group(&self, group: &Source) -> bool {
        self.ensure(group).is_ok()
            && fs::read_dir(&group.path).is_ok_and(|mut entries| {
                entries.all(|entry| {
                    entry.is_ok_and(|e| {
                        label(&e.path()).eq_ignore_ascii_case("desktop.ini") && self.owns_ini(group)
                    })
                })
            })
    }
    fn remove_group(&self, group: &Source, empty_only: bool) -> Reply<()> {
        let _guard = self.preview_lock.lock().map_err(err)?;
        self.ensure(group)?;
        let mut sources = Vec::new();
        let mut ini = None;
        for entry in fs::read_dir(&group.path).map_err(err)? {
            let p = entry.map_err(err)?.path();
            if label(&p).eq_ignore_ascii_case("desktop.ini") {
                if !self.owns_ini(group) {
                    return Err("การตั้งค่าโฟลเดอร์ถูกแก้ไข กรุณาย้ายรายการออกทีละรายการ".into());
                }
                ini = Some(p);
            } else {
                if empty_only {
                    return Err("กลุ่มนี้มีรายการอยู่ จึงยังลบไม่ได้".into());
                }
                sources.push(Source::capture(&p)?)
            }
        }
        let own_icon = self.bound_icon(group);
        if !empty_only {
            self.restore_members(&sources)?;
        }
        if let Some(p) = ini {
            if !self.owns_ini(group) {
                return Err("คืนรายการแล้ว แต่การตั้งค่าโฟลเดอร์เปลี่ยนไป".into());
            }
            fs::remove_file(p).map_err(err)?;
        }
        // Only an empty directory may be removed. A late arrival stays on disk.
        if let Ok(meta) = fs::metadata(&group.path) {
            let mut perm = meta.permissions();
            if perm.readonly() {
                // Windows marks customized icon folders read-only. Only clear that
                // flag on the empty group itself to allow RemoveDirectoryW.
                #[allow(clippy::permissions_set_readonly_false)]
                perm.set_readonly(false);
                fs::set_permissions(&group.path, perm).map_err(err)?;
            }
        }
        fs::remove_dir(&group.path).map_err(err)?;
        crate::tiles::forget(self, group);
        self.tile_dirty
            .store(true, std::sync::atomic::Ordering::Release);
        if self.desktop.is_some() {
            desktop::notify_folder(&group.path, false);
        }
        let _ = fs::remove_file(self.marker(group));
        let _ = fs::remove_file(self.pending_marker(group));
        let _ = fs::remove_file(self.preview_stamp(group));
        let _ = fs::remove_file(self.order_file(group));
        if let Some(icon) = own_icon {
            shortcut::retire_icon(&icon);
        }
        Ok(())
    }
}

#[cfg(test)]
#[path = "live_probe.rs"]
mod live_probe;

#[cfg(test)]
mod tests {
    use super::*;
    fn setup() -> (tempfile::TempDir, Groups, Vec<PathBuf>) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Desktop");
        fs::create_dir(&root).unwrap();
        let groups = Groups::new(root.clone(), tmp.path().join("cache")).unwrap();
        let src = vec![root.join("ลูกค้า"), root.join("รูปภาพ"), root.join("test.txt")];
        for dir in &src[..2] {
            fs::create_dir(dir).unwrap();
        }
        fs::write(src[0].join("original.txt"), "abc").unwrap();
        fs::write(&src[2], "ทดสอบ").unwrap();
        (tmp, groups, src)
    }
    #[test]
    fn delete_empty_checks_disk_again_and_never_moves_files() {
        let (_tmp, g, _) = setup();
        let group = g.create_empty("Empty").unwrap();
        assert!(g.is_empty_group(&group));
        let late = group.path.join("late.txt");
        fs::write(&late, "user data").unwrap();
        assert!(!g.is_empty_group(&group));
        assert!(g.delete_empty(&group).is_err());
        assert_eq!(fs::read_to_string(&late).unwrap(), "user data");
        fs::remove_file(late).unwrap();
        g.delete_empty(&group).unwrap();
        assert!(!group.path.exists());
        assert!(g.groups().unwrap().is_empty());
    }

    #[test]
    fn extracting_one_of_two_rebinds_the_shell_grid_and_retires_the_old_icon() {
        use std::time::Duration;
        let (_tmp, groups, paths) = setup();
        let g = groups.background_previews().unwrap();
        g.set_icon_style(
            crate::settings::Settings {
                theme: crate::settings::GLASS,
                ..Default::default()
            }
            .icon_style(),
        );
        let s = g
            .create("กลุ่มใหม่", &g.capture(&paths[..2]).unwrap())
            .unwrap();
        let preview = || {
            assert!(g.flush_previews(Duration::from_secs(10)));
            let path = g.bound_icon(&s).unwrap();
            let bytes = fs::read(&path).unwrap();
            let entry = bytes[6..]
                .chunks_exact(16)
                .take(9)
                .find(|e| e[..2] == [48, 48])
                .unwrap();
            let pos = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
            let len = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
            let pixels = image::load_from_memory_with_format(
                &bytes[pos..pos + len],
                image::ImageFormat::Png,
            )
            .unwrap()
            .into_rgba8();
            assert!(pixels.get_pixel(12, 12)[3] > 235);
            (path, pixels.get_pixel(24, 12)[3] > 210)
        };
        let (two, occupied) = preview();
        assert!(occupied);
        g.extract(&s, &s.path.join("ลูกค้า")).unwrap();
        assert_eq!(g.members(&s).unwrap().len(), 1);
        let (one, occupied) = preview();
        assert!(!occupied);
        assert_ne!(one, two);
        assert!(!two.exists());
        assert!(paths[0].is_dir());
        assert!(!paths[1].exists());
        let added = g.capture(&paths[..1]).unwrap();
        g.add(&s, &added).unwrap();
        assert!(preview().1);
        assert!(!one.exists());
        g.undo_add(&s, &added).unwrap();
        assert_eq!(preview(), (one.clone(), false));
        g.ungroup(&s).unwrap();
        assert!(!one.exists());
        assert!(paths.iter().all(|p| p.exists()));
    }

    #[test]
    fn returned_items_are_checked_once_after_successful_moves_only() {
        use std::time::{Duration, Instant};
        let (_tmp, groups, paths) = setup();
        let changes = Restored::new(groups.root.clone());
        let g = groups.on_live_desktop(changes.clone());
        let due = || changes.due(Instant::now() + Duration::from_secs(1));
        let s = g.create("Example", &g.capture(&paths).unwrap()).unwrap();
        assert!(due().is_empty());
        let file = s.path.join("test.txt");
        fs::write(&paths[2], "collision").unwrap();
        assert!(g.extract(&s, &file).is_err());
        assert!(due().is_empty());
        fs::remove_file(&paths[2]).unwrap();
        let before = Instant::now();
        g.extract(&s, &file).unwrap();
        assert!(changes.due(before).is_empty());
        assert_eq!(due(), paths[2..]);
        assert!(due().is_empty());
        let original = g.capture(&paths[2..]).unwrap();
        g.add(&s, &original).unwrap();
        assert!(due().is_empty());
        g.undo_add(&s, &original).unwrap();
        assert_eq!(due(), paths[2..]);
        g.ungroup(&s).unwrap();
        let batch = due();
        assert_eq!(batch.len(), 2);
        assert!(paths[..2].iter().all(|p| batch.contains(p)));
    }

    #[test]
    fn background_uses_last_order_and_never_blocks_grid_reads() {
        let (_tmp, groups, paths) = setup();
        let g = groups.background_previews().unwrap();
        let lock = g.preview_lock.lock().unwrap();
        let original = g.create("work", &g.capture(&paths).unwrap()).unwrap();
        let mut rows = g.members(&original).unwrap();
        for _ in 0..5 {
            g.reorder(&original, &rows, 0, 2).unwrap();
            rows = g.members(&original).unwrap();
        }
        assert!(g.bound_icon(&original).is_none());
        drop(lock);
        let renamed = g.rename(&original, "renamed").unwrap();
        assert!(g.flush_previews(std::time::Duration::from_secs(15)));
        let active = g.bound_icon(&renamed).unwrap();
        assert!(active.is_file());
        let keys: Vec<(String, bool)> =
            serde_json::from_slice(&fs::read(g.preview_stamp(&renamed)).unwrap()).unwrap();
        assert_eq!(
            keys,
            rows.iter()
                .map(|e| (label(&e.path), e.is_dir))
                .collect::<Vec<_>>()
        );
        g.ungroup(&renamed).unwrap();
        g.refresh_preview(&renamed);
        assert!(g.flush_previews(std::time::Duration::from_secs(15)));
        assert!(!active.exists());
        assert!(paths.iter().all(|p| p.exists()));
    }
    #[test]
    #[ignore = "local timing experiment with Windows Shell and temporary Desktop data"]
    fn benchmark_reorder_response() {
        use std::time::{Duration, Instant};
        for background in [false, true] {
            let (_tmp, g, mut paths) = setup();
            for name in [
                "plan.txt",
                "cost.csv",
                "info.md",
                "art.png",
                "tasks.txt",
                "demo.pdf",
            ] {
                let p = g.root.join(name);
                fs::write(&p, b"sample").unwrap();
                paths.push(p);
            }
            let g = if background {
                g.background_previews().unwrap()
            } else {
                g
            };
            let group = g.create("demo", &g.capture(&paths).unwrap()).unwrap();
            let mut rows = g.members(&group).unwrap();
            assert!(g.flush_previews(Duration::from_secs(15)));
            let mut elapsed = Vec::new();
            for n in 0..42 {
                let start = Instant::now();
                g.reorder(&group, &rows, 0, 8).unwrap();
                rows = g.members(&group).unwrap();
                let ms = start.elapsed().as_secs_f64() * 1000.0;
                // Drain outside the timed section so each sample renders a new preview.
                assert!(g.flush_previews(Duration::from_secs(15)));
                assert!(g.preview_stamp(&group).exists());
                if n >= 2 {
                    elapsed.push(ms);
                }
            }
            elapsed.sort_by(f64::total_cmp);
            eprintln!(
                "Reorder and reload, background={background}, 40 moves, median={:.2}ms p95={:.2}ms",
                (elapsed[19] + elapsed[20]) / 2.0,
                elapsed[37]
            );
        }
    }
    #[test]
    fn rename_keeps_the_original_group_and_never_replaces_an_existing_item() {
        let (_tmp, g, paths) = setup();
        let group = g
            .create("ทดสอบ1", &g.capture(&paths[..2]).unwrap())
            .unwrap();
        let order = fs::read(g.order_file(&group)).unwrap();
        let icon = g.bound_icon(&group).unwrap();
        assert!(g.rename(&group, "test.txt").is_err());
        assert_eq!(fs::read_to_string(&paths[2]).unwrap(), "ทดสอบ");
        let renamed = g.rename(&group, "  ทดสอบ555  ").unwrap();
        assert_eq!(renamed.id, group.id);
        assert_eq!(label(&renamed.path), "ทดสอบ555");
        assert!(!group.path.exists());
        assert_eq!(g.bound_icon(&renamed), Some(icon));
        assert_eq!(fs::read(g.order_file(&renamed)).unwrap(), order);
        assert_eq!(
            fs::read_to_string(renamed.path.join("ลูกค้า/original.txt")).unwrap(),
            "abc"
        );
        assert!(g.rename(&group, "stale").is_err());
    }

    #[test]
    fn real_folders_round_trip_with_rename_add_and_extract() {
        let (_tmp, g, paths) = setup();
        let s = g.create("งาน", &g.capture(&paths[..2]).unwrap()).unwrap();
        assert!(paths[..2].iter().all(|p| !p.exists()));
        assert_eq!(g.groups().unwrap().len(), 1);
        g.add(&s, &g.capture(&paths[2..]).unwrap()).unwrap();
        let s = g.rename(&s, "งานใหม่").unwrap();
        assert!(g.group(&s.path).is_some());
        g.extract(&s, &s.path.join("test.txt")).unwrap();
        assert_eq!(fs::read_to_string(&paths[2]).unwrap(), "ทดสอบ");
        g.ungroup(&s).unwrap();
        assert_eq!(
            fs::read_to_string(paths[0].join("original.txt")).unwrap(),
            "abc"
        );
        assert!(!s.path.exists());
    }
    #[test]
    fn moves_between_pages_change_only_the_order_not_file_paths() {
        let (_tmp, g, mut paths) = setup();
        for i in 1..=9 {
            let path = g.root.join(format!("page-{i}.txt"));
            fs::write(&path, i.to_string()).unwrap();
            paths.push(path);
        }
        let s = g.create("Project", &g.capture(&paths).unwrap()).unwrap();
        let initial = g.members(&s).unwrap();
        assert_eq!(initial.len(), 12);
        assert_eq!(initial[0].name, "ลูกค้า");
        g.reorder(&s, &initial, 11, 0).unwrap();
        assert!(g.reorder(&s, &initial, 2, 1).is_err());
        assert_eq!(fs::read_to_string(s.path.join("page-9.txt")).unwrap(), "9");
        let reopened = Groups::new(g.root.clone(), g.data.clone()).unwrap();
        let s = reopened.rename(&s, "โครงการ").unwrap();
        assert_eq!(reopened.members(&s).unwrap()[0].name, "page-9.txt");
        assert_eq!(
            reopened.preview_data(&s.path).unwrap().dimensions(),
            (256, 256)
        );
        reopened.ungroup(&s).unwrap();
        assert!(paths.iter().all(|p| p.exists()));
    }
    #[test]
    fn restyling_existing_groups_preserves_members_and_skips_unchanged_icons() {
        use crate::settings::{Settings, GLASS};
        let (_tmp, groups, paths) = setup();
        let g = groups.background_previews().unwrap();
        let wait = || assert!(g.flush_previews(std::time::Duration::from_secs(10)));
        let group = g
            .create("Project", &g.capture(&paths[..2]).unwrap())
            .unwrap();
        let empty = g.create_empty("Empty").unwrap();
        wait();
        let old_icon = g.bound_icon(&group).unwrap();
        let old_empty = g.bound_icon(&empty).unwrap();
        let members = || {
            g.ordered_members(&group)
                .unwrap()
                .into_iter()
                .map(|item| (item.path.clone(), identity(&item.path).unwrap()))
                .collect::<Vec<_>>()
        };
        let initial = members();
        let mut settings = Settings {
            theme: GLASS,
            transparency: 100,
            ..Default::default()
        };
        assert!(g.set_icon_style(settings.icon_style()));
        g.upgrade_previews();
        wait();
        let glass_icon = g.bound_icon(&group).unwrap();
        assert_ne!(glass_icon, old_icon);
        assert_ne!(g.bound_icon(&empty).unwrap(), old_empty);
        assert!(!old_icon.exists() && !old_empty.exists());
        assert_eq!(
            g.preview_data(&group.path).unwrap().get_pixel(128, 128)[3],
            0
        );
        let ini = group.path.join("desktop.ini");
        let modified = fs::metadata(&ini).unwrap().last_write_time();
        settings.blur = 60;
        settings.labels = false;
        assert!(!g.set_icon_style(settings.icon_style()));
        g.upgrade_previews();
        wait();
        assert_eq!(g.bound_icon(&group).unwrap(), glass_icon);
        assert_eq!(fs::metadata(&ini).unwrap().last_write_time(), modified);
        for transparency in [90, 65, 40] {
            settings.transparency = transparency;
            assert!(g.set_icon_style(settings.icon_style()));
            g.upgrade_previews();
        }
        wait();
        assert_ne!(g.bound_icon(&group).unwrap(), glass_icon);
        assert_eq!(
            g.preview_data(&group.path).unwrap().get_pixel(128, 128)[3],
            153
        );
        assert_eq!(initial, members());
        assert!(g.owns_ini(&group));
    }

    #[test]
    fn explorer_edits_rebind_preview_only_when_the_grid_changes() {
        let (_tmp, g, paths) = setup();
        let s = g
            .create("Project", &g.capture(&paths[..2]).unwrap())
            .unwrap();
        let ini = s.path.join("desktop.ini");
        let before = fs::metadata(&ini).unwrap().last_write_time();
        let original_icon = g.bound_icon(&s).unwrap();
        let initial = fs::read(&original_icon).unwrap();
        assert_eq!(g.members(&s).unwrap().len(), 2);
        assert_eq!(fs::metadata(&ini).unwrap().last_write_time(), before);
        let added = s.path.join("New");
        fs::create_dir(&added).unwrap();
        assert_eq!(g.members(&s).unwrap().len(), 3);
        let three = g.bound_icon(&s).unwrap();
        assert_ne!(three, original_icon);
        assert_ne!(fs::read(&three).unwrap(), initial);
        assert!(!original_icon.exists());
        fs::remove_dir(added).unwrap();
        assert!(g.preview_data(&s.path).is_some());
        assert_eq!(g.bound_icon(&s).unwrap(), original_icon);
        assert_eq!(fs::read(&original_icon).unwrap(), initial);
        assert!(!three.exists());
    }
    #[test]
    fn retry_interrupted_icon_binding_and_marker_commit() {
        let (_tmp, g, paths) = setup();
        let s = g
            .create("Project", &g.capture(&paths[..2]).unwrap())
            .unwrap();
        let ini = s.path.join("desktop.ini");
        let new = g.bound_icon(&s).unwrap();
        let old = g.data.join(format!("{}-grid.ico", s.id));
        shortcut::group_icon(&old, &[], IconStyle::default()).unwrap();
        shortcut::customize(&s.path, &old).unwrap();
        let old_ini = fs::read(&ini).unwrap();
        fs::write(g.marker(&s), &old_ini).unwrap();
        // The new icon exists, but Explorer is still bound to the old icon.
        g.upgrade_previews();
        assert_eq!(shortcut::owned_icon(&s.path, &g.data), Some(new));
        let expected = fs::read(&ini).unwrap();
        assert_eq!(fs::read(g.marker(&s)).unwrap(), expected);
        fs::write(g.pending_marker(&s), &expected).unwrap();
        fs::write(g.marker(&s), old_ini).unwrap();
        g.upgrade_previews();
        assert_eq!(fs::read(g.marker(&s)).unwrap(), expected);
        assert!(!g.pending_marker(&s).exists());
        g.ungroup(&s).unwrap();
    }
    #[test]
    fn never_claim_extra_desktop_settings_on_refresh_or_recovery() {
        let (_tmp, g, paths) = setup();
        let s = g
            .create("Project", &g.capture(&paths[..2]).unwrap())
            .unwrap();
        let ini = s.path.join("desktop.ini");
        let expected = fs::read(&ini).unwrap();
        fs::write(g.pending_marker(&s), &expected).unwrap();
        let mut file = OpenOptions::new().append(true).open(&ini).unwrap();
        file.write_all(b"\r\nInfoTip=Personal\r\n").unwrap();
        drop(file);
        let edited = fs::read(&ini).unwrap();
        g.upgrade_previews();
        assert_eq!(g.members(&s).unwrap().len(), 2);
        assert!(g.ungroup(&s).is_err());
        assert_eq!(fs::read(&ini).unwrap(), edited);
        assert_eq!(fs::read(g.marker(&s)).unwrap(), expected);
        assert!(s.path.join("ลูกค้า").is_dir());
    }
    #[test]
    fn never_replace_on_ungroup() {
        let (_tmp, g, paths) = setup();
        let s = g.create("งาน", &g.capture(&paths).unwrap()).unwrap();
        fs::write(&paths[2], "existing").unwrap();
        assert!(g.ungroup(&s).is_err());
        assert_eq!(fs::read_to_string(&paths[2]).unwrap(), "existing");
        assert!(s.path.join("ลูกค้า").exists());
        assert!(s.path.join("รูปภาพ").exists());
        assert!(s.path.join("test.txt").exists());
    }
    #[test]
    fn reject_other_paths_stale_selection_and_bad_names() {
        let (tmp, g, paths) = setup();
        let outside = tmp.path().join("other");
        fs::write(&outside, "x").unwrap();
        assert!(g.capture(&[outside]).is_err());
        let items = g.capture(&paths).unwrap();
        for n in [
            "..",
            "x\\a",
            "con",
            "NUL.txt",
            "งาน/ใหม่",
            "ลูกค้า",
            "x:y",
            " ",
        ] {
            assert!(g.create(n, &items).is_err());
        }
        fs::rename(&paths[1], g.root.join("archived")).unwrap();
        assert!(g.create("งาน", &items).is_err());
        assert!(!g.root.join("งาน").exists());
    }
}
