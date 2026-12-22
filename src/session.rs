use crate::{
    desktop,
    files::{self, Entry},
    groups::{label, same, Groups, Reply, Source},
    watch::Gesture,
};
use serde::Serialize;
use std::path::PathBuf;

#[derive(Default, Clone, Serialize)]
pub struct Page {
    pub version: u64,
    pub kind: String,
    pub title: String,
    pub items: Vec<Entry>,
    pub message: String,
    pub demo: bool,
    pub added: usize,
    pub removed_copy: bool,
}
#[derive(Default)]
pub struct Session {
    pub page: Page,
    group: Option<Source>,
    stack: Vec<PathBuf>,
    sources: Vec<Source>,
    undo: Vec<Source>,
    origin: Option<(i32, i32)>,
    pub demo: bool,
}
impl Session {
    pub fn origin(&self) -> Option<(i32, i32)> {
        self.origin
    }
    fn page(&mut self, kind: &str, title: &str, items: Vec<Entry>, message: &str) -> Page {
        self.undo.clear();
        self.page = Page {
            added: 0,
            removed_copy: false,
            version: self.page.version + 1,
            kind: kind.into(),
            title: title.into(),
            items,
            message: message.into(),
            demo: self.demo,
        };
        self.page.clone()
    }
    fn clear(&mut self) {
        self.undo.clear();
        self.group = None;
        self.stack.clear();
        self.sources.clear();
        self.origin = None;
    }
    pub fn problem(&mut self, e: String) -> Page {
        self.clear();
        self.page("error", "DeskNest", vec![], &e)
    }
    pub fn library(&mut self, g: &Groups) -> Reply<Page> {
        self.clear();
        let groups = g.groups()?;
        let message = if groups.is_empty() {
            "ลากไอคอนบน Desktop ทับกัน แล้วปล่อยเมื่อเห็นสีฟ้า เพื่อตั้งชื่อกลุ่มแรก"
        } else {
            ""
        };
        Ok(self.page("library", "กลุ่มบน Desktop", groups, message))
    }
    fn desktop_choices(g: &Groups) -> Reply<Vec<Entry>> {
        let mut items = files::list(&g.root)?;
        if let Some(dir) = &g.public {
            if let Ok(shared) = files::list(dir) {
                items.extend(shared.into_iter().filter(|e| g.public_shortcut(&e.path)));
            }
        }
        items.retain(|e| g.eligible(&e.path) && g.group(&e.path).is_none());
        Ok(items)
    }
    pub fn picker(&mut self, g: &Groups) -> Reply<Page> {
        self.clear();
        Ok(self.page(
            "pick",
            "เลือกไอคอน",
            Self::desktop_choices(g)?,
            "ลากทับกัน หรือเลือกอย่างน้อยสองรายการจาก Desktop",
        ))
    }
    fn add_destination(&self, g: &Groups) -> Reply<&Source> {
        let group = self.group.as_ref().ok_or("ไม่พบกลุ่ม")?;
        group.verify()?;
        if g.group(&group.path).is_none() {
            return Err("ไม่พบกลุ่มบน Desktop".into());
        }
        Ok(group)
    }
    fn add_picker(&mut self, g: &Groups) -> Reply<Page> {
        let title =
            crate::i18n::tr("เพิ่มใน “{}”").replace("{}", &label(&self.add_destination(g)?.path));
        let items = Self::desktop_choices(g)?;
        let message = if items.is_empty() {
            "ไม่มีรายการบน Desktop ที่เพิ่มได้"
        } else {
            "เลือกไฟล์หรือโฟลเดอร์จาก Desktop อย่างน้อยหนึ่งรายการ"
        };
        self.sources.clear();
        Ok(self.page("pick_add", &title, items, message))
    }
    fn folder(&mut self, g: &Groups) -> Reply<Page> {
        let root = self.group.as_ref().ok_or("ไม่พบกลุ่ม")?;
        root.verify()?;
        let dir = self.stack.last().unwrap_or(&root.path);
        let mut entries = if self.stack.is_empty() {
            g.members(root)?
        } else {
            files::list(dir)?
        };
        entries.retain(|e| !e.name.eq_ignore_ascii_case("desktop.ini"));
        Ok(self.page(
            if self.stack.is_empty() {
                "group"
            } else {
                "folder"
            },
            &label(dir),
            entries,
            "",
        ))
    }
    fn show_group(&mut self, g: &Groups, s: Source) -> Reply<Page> {
        self.clear();
        self.group = Some(s);
        self.folder(g)
    }
    fn prepare(&mut self, g: &Groups, target: Option<PathBuf>) -> Reply<Page> {
        if let Some(p) = target {
            if let Some(s) = g.group(&p) {
                self.group = Some(s)
            } else {
                let mut first = g.capture(&[p])?;
                first.append(&mut self.sources);
                self.sources = first;
            }
        }
        let entries = self
            .sources
            .iter()
            .map(|s| files::describe(&s.path))
            .collect();
        let shared = self.sources.iter().any(|s| g.public_shortcut(&s.path));
        if let Some(group) = &self.group {
            Ok(self.page(
                "add",
                &label(&group.path),
                entries,
                if shared {
                    "คัดลอกทางลัดส่วนกลาง ย้ายเฉพาะรายการส่วนตัว"
                } else {
                    "ย้ายรายการเหล่านี้เข้าโฟลเดอร์กลุ่มบน Desktop"
                },
            ))
        } else {
            Ok(self.page(
                "create",
                &g.next_name(),
                entries,
                if shared {
                    "คัดลอกทางลัดส่วนกลาง ย้ายเฉพาะรายการส่วนตัว"
                } else {
                    "รายการเหล่านี้จะย้ายเข้าโฟลเดอร์ใหม่บน Desktop"
                },
            ))
        }
    }
    pub fn desktop_event(
        &mut self,
        g: &Groups,
        event: Gesture,
        direct: bool,
    ) -> Reply<Option<Page>> {
        let single_target = matches!(&event, Gesture::Drop {targets,..} if targets.len()==1);
        let page = self.gesture(g, event)?;
        if single_target && direct && !self.demo && page.as_ref().is_some_and(|p| p.kind == "add") {
            return self.act(g, "add", &[], "").map(Some);
        }
        Ok(page)
    }
    pub fn gesture(&mut self, g: &Groups, event: Gesture) -> Reply<Option<Page>> {
        match event {
            Gesture::Selected(path, _, _) => {
                // Recheck the directory and marker, and always list current members.
                let Some(group) = g.group(&path) else {
                    return Ok(None);
                };
                self.show_group(g, group).map(Some)
            }
            Gesture::Click(paths, _, _) => {
                let mut groups = paths.iter().filter_map(|p| g.group(p)).peekable();
                if groups.peek().is_none() {
                    return Ok(None);
                }
                // Check what Explorer selected, especially when another organizer stacks icons.
                let selected = desktop::selected().unwrap_or_default();
                if selected.len() == 1 {
                    if let Some(s) = groups.find(|s| same(&s.path, &selected[0])) {
                        return self.show_group(g, s).map(Some);
                    }
                } else if selected.is_empty() && paths.len() == 1 {
                    if let Some(s) = groups.next() {
                        return self.show_group(g, s).map(Some);
                    }
                }
                Ok(None)
            }
            Gesture::Drop {
                paths,
                targets,
                anchor,
                ..
            } => {
                self.clear();
                self.sources = g.capture(&paths)?;
                if self.sources.is_empty() {
                    return Ok(None);
                }
                let mut possible: Vec<_> = targets
                    .into_iter()
                    .filter(|p| g.eligible(p) || g.group(p).is_some())
                    .collect();
                if possible.is_empty() {
                    return Err(
                        "เลือกไฟล์บน Desktop ของคุณ หรือทางลัด .lnk และ .url บน Public Desktop".into(),
                    );
                }
                self.origin = Some(anchor);
                if possible.len() == 1 {
                    return self.prepare(g, possible.pop()).map(Some);
                }
                let choices = possible.iter().map(|p| files::describe(p)).collect();
                Ok(Some(self.page(
                    "target",
                    "เลือกไอคอนปลายทาง",
                    choices,
                    "Windows แสดงหลายไอคอนตรงจุดที่วาง เลือกรายการที่จะรวมด้วย",
                )))
            }
            Gesture::Error(e) => Err(e),
        }
    }
    pub fn act(&mut self, g: &Groups, op: &str, indices: &[usize], name: &str) -> Reply<Page> {
        let items = indices
            .iter()
            .map(|i| {
                self.page
                    .items
                    .get(*i)
                    .map(|e| e.path.clone())
                    .ok_or_else(|| "ไม่พบรายการ".to_string())
            })
            .collect::<Reply<Vec<_>>>()?;
        let item = || items.first().cloned().ok_or("เลือกรายการก่อน");
        let kind = self.page.kind.clone();
        match (op, kind.as_str()) {
            ("library", _) | ("refresh", "library") => self.library(g),
            ("empty", "library") => self.show_group(g, g.create_empty(&g.next_name())?),
            ("picker", _) | ("refresh", "pick") => self.picker(g),
            ("add_picker", "group") | ("refresh", "pick_add") => self.add_picker(g),
            ("back", "pick_add") => self.folder(g),
            ("back", "add") if self.origin.is_none() => self.add_picker(g),
            ("select", "pick" | "pick_add") => {
                let sources = g.capture(&items)?;
                if kind == "pick_add" {
                    self.add_destination(g)?;
                    if sources.is_empty() {
                        return Err("เลือกอย่างน้อยหนึ่งรายการ".into());
                    }
                } else if sources.len() < 2 {
                    return Err("เลือกอย่างน้อยสองรายการ".into());
                }
                self.sources = sources;
                self.prepare(g, None)
            }
            ("select", "target") => self.prepare(g, Some(item()?)),
            ("select", "library") => {
                self.show_group(g, g.group(&item()?).ok_or("ไม่พบกลุ่มบน Desktop")?)
            }
            ("create", "create") => {
                let s = g.create(name, &self.sources)?;
                self.show_group(g, s)
            }
            ("add", "add") => {
                let group = self.group.clone().ok_or("ไม่พบกลุ่ม")?;
                let added = g.add(&group, &self.sources)?;
                self.show_group(g, group)?;
                self.page.added = added.len();
                self.undo = added;
                Ok(self.page.clone())
            }
            ("undo_add", "group") => {
                g.undo_add(self.add_destination(g)?, &self.undo)?;
                self.folder(g)
            }
            ("select", "group" | "folder") => {
                let p = item()?;
                if !p.is_dir() {
                    return Err("ไม่พบโฟลเดอร์".into());
                }
                self.stack.push(p);
                let result = self.folder(g);
                if result.is_err() {
                    self.stack.pop();
                }
                result
            }
            ("back", "folder") => {
                self.stack.pop();
                self.folder(g)
            }
            ("refresh", "group" | "folder") => self.folder(g),
            ("rename", "group") => {
                let updated = g.rename(self.group.as_ref().ok_or("ไม่พบกลุ่ม")?, name)?;
                self.show_group(g, updated)
            }
            ("reorder", "group") => {
                let [from, to] = indices else {
                    return Err("เลือกตำแหน่งต้นทางและปลายทาง".into());
                };
                g.reorder(
                    self.group.as_ref().ok_or("ไม่พบกลุ่ม")?,
                    &self.page.items,
                    *from,
                    *to,
                )?;
                self.folder(g)
            }
            ("extract", "group") => {
                let removed_copy = g.extract(self.group.as_ref().ok_or("ไม่พบกลุ่ม")?, &item()?)?;
                let mut page = self.folder(g)?;
                page.removed_copy = removed_copy;
                Ok(page)
            }
            ("ungroup", "group") => {
                g.ungroup(self.group.as_ref().ok_or("ไม่พบกลุ่ม")?)?;
                self.library(g)
            }
            ("delete_empty", "group") => {
                g.delete_empty(self.group.as_ref().ok_or("ไม่พบกลุ่ม")?)?;
                self.library(g)
            }
            _ => Err("รายการเปลี่ยนไปแล้ว กรุณาลองอีกครั้ง".into()),
        }
    }
    pub fn open_path(&self, index: Option<usize>) -> Reply<PathBuf> {
        if !matches!(self.page.kind.as_str(), "group" | "folder") {
            return Err("เลือกไฟล์ในกลุ่มก่อน".into());
        }
        if let Some(i) = index {
            return self
                .page
                .items
                .get(i)
                .map(|e| e.path.clone())
                .ok_or_else(|| "ไม่พบรายการ".to_string());
        }
        self.stack
            .last()
            .or_else(|| self.group.as_ref().map(|g| &g.path))
            .cloned()
            .ok_or_else(|| "ไม่พบกลุ่ม".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn demo() -> (tempfile::TempDir, Groups, Session) {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("Desktop");
        fs::create_dir(&root).unwrap();
        let groups = Groups::new(root, tmp.path().join("settings")).unwrap();
        let session = Session {
            demo: true,
            ..Default::default()
        };
        (tmp, groups, session)
    }

    #[test]
    fn public_shortcut_drop_mixed_undo_and_picker() {
        let (tmp, mut g, mut session) = demo();
        session.demo = false;
        let public = tmp.path().join("Public Desktop");
        fs::create_dir(&public).unwrap();
        g.public = Some(public.clone());
        let shortcut = public.join("Brave.LNK");
        let personal = g.root.join("notes.txt");
        fs::write(&shortcut, b"shortcut").unwrap();
        fs::write(&personal, b"notes").unwrap();
        let outside = tmp.path().join("other.lnk");
        fs::write(&outside, b"other").unwrap();
        for blocked in [outside, public.join("other.txt"), public.join("Brave.exe")] {
            fs::write(&blocked, b"x").unwrap();
            assert!(g.capture(&[blocked]).is_err());
        }
        fs::create_dir(public.join("folder.lnk")).unwrap();
        let picker = session.picker(&g).unwrap();
        assert_eq!(picker.items.len(), 2);
        assert!(picker.items.iter().any(|e| e.path == shortcut));
        let group = g.create_empty("Browsers").unwrap();
        let event = || Gesture::Drop {
            paths: vec![shortcut.clone(), personal.clone()],
            targets: vec![group.path.clone()],
            anchor: (10, 10),
            release: (10, 10),
        };
        let page = session.desktop_event(&g, event(), true).unwrap().unwrap();
        assert_eq!(page.added, 2);
        assert_eq!(fs::read(&shortcut).unwrap(), b"shortcut");
        assert_eq!(fs::read(group.path.join("Brave.LNK")).unwrap(), b"shortcut");
        assert!(!personal.exists());
        session.act(&g, "undo_add", &[], "").unwrap();
        assert_eq!(fs::read(&personal).unwrap(), b"notes");
        assert_eq!(fs::read(&shortcut).unwrap(), b"shortcut");
        assert!(!g.root.join("Brave.LNK").exists());
        assert!(g.is_empty_group(&group));
        fs::write(group.path.join("Brave.LNK"), b"existing").unwrap();
        assert!(session.desktop_event(&g, event(), true).is_err());
        assert_eq!(fs::read(group.path.join("Brave.LNK")).unwrap(), b"existing");
        assert_eq!(fs::read(&personal).unwrap(), b"notes");
        assert_eq!(fs::read(&shortcut).unwrap(), b"shortcut");
    }
    #[test]
    fn public_shortcut_create_extract_ungroup_preserves_changes() {
        let (tmp, mut g, _) = demo();
        let public = tmp.path().join("Public Desktop");
        fs::create_dir(&public).unwrap();
        g.public = Some(public.clone());
        let link = public.join("Brave.lnk");
        let url = public.join("News.url");
        fs::write(&link, b"original").unwrap();
        fs::write(&url, b"[InternetShortcut]").unwrap();
        let group = g
            .create("Web", &g.capture(&[link.clone(), url.clone()]).unwrap())
            .unwrap();
        let copy = group.path.join("Brave.lnk");
        assert!(link.exists() && url.exists());
        g.extract(&group, &copy).unwrap();
        assert!(!g.root.join("Brave.lnk").exists() && !copy.exists());
        g.add(&group, &g.capture(std::slice::from_ref(&link)).unwrap())
            .unwrap();
        fs::write(&copy, b"edited").unwrap();
        g.ungroup(&group).unwrap();
        assert_eq!(fs::read(&link).unwrap(), b"original");
        assert_eq!(fs::read(g.root.join("Brave.lnk")).unwrap(), b"edited");
        assert!(url.exists() && !g.root.join("News.url").exists());
    }
    #[test]
    fn public_desktop_real_link_in_sandbox() {
        let (tmp, mut g, _) = demo();
        let public = desktop::public_desktop_dir().unwrap();
        assert!(public.is_absolute());
        let Some(link) = files::list(&public)
            .unwrap_or_default()
            .into_iter()
            .find(|e| e.ext == "lnk" && !e.is_dir)
        else {
            return;
        };
        let sandbox = tmp.path().join("Shared");
        fs::create_dir(&sandbox).unwrap();
        let path = sandbox.join("Brave.lnk");
        fs::copy(link.path, &path).unwrap();
        g.public = Some(sandbox);
        let group = g.create_empty("Tools").unwrap();
        let receipt = g
            .add(&group, &g.capture(std::slice::from_ref(&path)).unwrap())
            .unwrap();
        assert_eq!(
            fs::read(&path).unwrap(),
            fs::read(group.path.join("Brave.lnk")).unwrap()
        );
        g.undo_add(&group, &receipt).unwrap();
        assert!(path.exists() && g.is_empty_group(&group));
    }
    #[test]
    fn prepared_click_rechecks_group_and_current_members_before_opening() {
        let (_tmp, g, mut s) = demo();
        let group = g.create_empty("กลุ่ม").unwrap();
        let click = || Gesture::Selected(group.path.clone(), 25, 25);
        let file = group.path.join("sample.txt");
        fs::write(&file, "sample").unwrap();
        let page = s.gesture(&g, click()).unwrap().unwrap();
        assert_eq!(page.items.len(), 1);
        assert_eq!(page.items[0].path, file);
        g.extract(&group, &file).unwrap();
        assert!(s.gesture(&g, click()).unwrap().unwrap().items.is_empty());
        g.ungroup(&group).unwrap();
        fs::create_dir(&group.path).unwrap();
        assert!(s.gesture(&g, click()).unwrap().is_none());
    }
    #[test]
    fn empty_group_accepts_one_desktop_item_only_after_confirmation() {
        let (_tmp, g, mut s) = demo();
        g.create_empty("เดิม").unwrap();
        let file = g.root.join("ใบงาน.txt");
        fs::write(&file, "งาน").unwrap();
        fs::write(g.root.join("desktop.ini"), "").unwrap();
        s.library(&g).unwrap();
        let name = g.next_name();
        let group = s.act(&g, "empty", &[], "").unwrap();
        assert_eq!(group.kind, "group");
        assert_eq!(group.title, name);
        assert!(group.items.is_empty());
        let dest = g.root.join(name);
        assert!(g.group(&dest).is_some());
        assert_eq!(s.open_path(None).unwrap(), dest);
        assert!(s.act(&g, "empty", &[], "").is_err());

        let picker = s.act(&g, "add_picker", &[], "").unwrap();
        assert_eq!(picker.kind, "pick_add");
        assert_eq!(picker.items.len(), 1);
        assert_eq!(picker.items[0].path, file);
        assert!(s.act(&g, "select", &[], "").is_err());
        let folder = g.root.join("รูป");
        fs::create_dir(&folder).unwrap();
        let items = s.act(&g, "refresh", &[], "").unwrap().items;
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].path, folder);
        let confirm = s.act(&g, "select", &[0, 1], "").unwrap();
        assert_eq!(confirm.kind, "add");
        assert_eq!(confirm.items.len(), 2);
        assert_eq!(s.act(&g, "back", &[], "").unwrap().kind, "pick_add");
        assert_eq!(s.act(&g, "back", &[], "").unwrap().kind, "group");
        assert_eq!(s.open_path(None).unwrap(), dest);

        s.act(&g, "add_picker", &[], "").unwrap();
        let confirm = s.act(&g, "select", &[1], "").unwrap();
        assert_eq!(confirm.kind, "add");
        assert_eq!(confirm.items.len(), 1);
        assert_eq!(confirm.items[0].path, file);
        assert!(file.exists() && folder.exists());
        let updated = s.act(&g, "add", &[], "").unwrap();
        assert_eq!(updated.kind, "group");
        assert_eq!(updated.items.len(), 1);
        assert_eq!(updated.items[0].path, dest.join("ใบงาน.txt"));
        assert!(!file.exists() && folder.exists());
    }

    #[test]
    fn direct_drop_is_the_default_for_a_verified_existing_group() {
        let (_tmp, g, mut s) = demo();
        let a = g.root.join("doc.txt");
        let b = g.root.join("second.txt");
        fs::write(&a, "alpha").unwrap();
        fs::write(&b, "beta").unwrap();
        let group = g.create_empty("team").unwrap();
        let drop_on = |targets: Vec<PathBuf>| Gesture::Drop {
            paths: vec![a.clone()],
            targets,
            anchor: (100, 100),
            release: (112, 90),
        };
        let onto_group = || drop_on(vec![group.path.clone()]);
        let control = crate::watch::Control::default();
        assert!(control.immediate_drops());
        s.demo = true;
        assert_eq!(
            s.desktop_event(&g, onto_group(), true)
                .unwrap()
                .unwrap()
                .kind,
            "add"
        );
        s.demo = false;
        control
            .confirm_drop
            .store(true, std::sync::atomic::Ordering::Relaxed);
        assert_eq!(
            s.desktop_event(&g, onto_group(), control.immediate_drops())
                .unwrap()
                .unwrap()
                .kind,
            "add"
        );
        assert_eq!(
            s.desktop_event(&g, drop_on(vec![group.path.clone(), b.clone()]), true)
                .unwrap()
                .unwrap()
                .kind,
            "target"
        );
        assert_eq!(
            s.desktop_event(&g, drop_on(vec![b.clone()]), true)
                .unwrap()
                .unwrap()
                .kind,
            "create"
        );
        assert!(a.exists() && b.exists());
        let restarted = crate::watch::Control::default();
        let page = s
            .desktop_event(&g, onto_group(), restarted.immediate_drops())
            .unwrap()
            .unwrap();
        assert_eq!(page.kind, "group");
        assert_eq!(page.added, 1);
        assert!(!a.exists() && b.exists());
        s.act(&g, "undo_add", &[], "").unwrap();
        assert_eq!(fs::read_to_string(&a).unwrap(), "alpha");
    }
    #[test]
    fn undo_is_atomic_and_only_restores_the_actual_drop() {
        let (_tmp, g, mut s) = demo();
        let files = [g.root.join("a.txt"), g.root.join("b.txt")];
        for file in &files {
            fs::write(file, "original").unwrap();
        }
        let group = g.create_empty("group").unwrap();
        let event = Gesture::Drop {
            paths: files.to_vec(),
            targets: vec![group.path.clone()],
            anchor: (100, 200),
            release: (100, 200),
        };
        assert_eq!(s.gesture(&g, event).unwrap().unwrap().kind, "add");
        let added = s.act(&g, "add", &[], "").unwrap();
        assert_eq!(added.added, 2);
        fs::write(&files[1], "new desktop file").unwrap();
        assert!(s.act(&g, "undo_add", &[], "").is_err());
        assert!(!files[0].exists());
        assert_eq!(fs::read_to_string(&files[1]).unwrap(), "new desktop file");
        fs::rename(&files[1], g.root.join("saved.txt")).unwrap();
        let second = group.path.join("b.txt");
        let backup = group.path.join("backup.txt");
        fs::rename(&second, &backup).unwrap();
        fs::write(&second, "replacement").unwrap();
        assert!(s.act(&g, "undo_add", &[], "").is_err());
        assert!(!files[0].exists());
        fs::rename(&second, group.path.join("replacement.txt")).unwrap();
        fs::rename(&backup, &second).unwrap();
        let restored = s.act(&g, "undo_add", &[], "").unwrap();
        assert_eq!(restored.added, 0);
        assert_eq!(restored.items.len(), 1);
        for file in files {
            assert_eq!(fs::read_to_string(file).unwrap(), "original")
        }
        assert!(s.act(&g, "undo_add", &[], "").is_err());
    }
    #[test]
    fn add_picker_rejects_replaced_group_at_the_same_path() {
        let (_tmp, g, mut s) = demo();
        let file = g.root.join("note.txt");
        fs::write(&file, "keep").unwrap();
        s.library(&g).unwrap();
        let name = s.act(&g, "empty", &[], "").unwrap().title;
        s.act(&g, "add_picker", &[], "").unwrap();
        let old = g.group(&g.root.join(&name)).unwrap();
        g.rename(&old, "เดิม").unwrap();
        g.create_empty(&name).unwrap();
        assert!(s.act(&g, "refresh", &[], "").is_err());
        assert!(s.act(&g, "select", &[0], "").is_err());
        assert!(s.act(&g, "back", &[], "").is_err());
        assert!(file.exists());
    }

    #[test]
    fn ambiguous_drop_waits_for_target_and_name_then_browses() {
        let (_tmp, g, mut s) = demo();
        let paths = ["a", "b", "c"].map(|n| g.root.join(n));
        for p in &paths {
            fs::create_dir(p).unwrap();
        }
        fs::write(paths[0].join("note.txt"), "ทดสอบ").unwrap();
        let evt = Gesture::Drop {
            paths: paths[..1].to_vec(),
            targets: paths[1..].to_vec(),
            anchor: (-190, 246),
            release: (-191, 248),
        };
        assert_eq!(s.gesture(&g, evt).unwrap().unwrap().kind, "target");
        assert_eq!(s.act(&g, "select", &[0], "").unwrap().kind, "create");
        assert_eq!(s.origin(), Some((-190, 246)));
        assert!(paths.iter().all(|p| p.exists()));
        assert_eq!(s.act(&g, "create", &[], "งาน").unwrap().kind, "group");
        assert_eq!(s.origin(), None);
        assert!(paths[2].exists());
        assert_eq!(
            s.act(&g, "select", &[1], "").unwrap().items[0].name,
            "note.txt"
        );
        assert!(s.act(&g, "ungroup", &[], "").is_err());
        s.act(&g, "back", &[], "").unwrap();
        s.act(&g, "ungroup", &[], "").unwrap();
        assert!(paths.iter().all(|p| p.exists()));
    }
}
