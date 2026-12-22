//! Optional Explorer integration check. Never touch a pre-existing Desktop item.
use super::*;
use std::time::{Duration, Instant};

const SAMPLE: &[u8] = b"DeskNest temporary icon check";

// Measure Explorer and disk stages independently without generating input, changing
// selection, touching the live icon bindings or printing file names.
#[test]
#[ignore = "read-only timing, requires Explorer and an existing DeskNest group"]
fn benchmark_group_open() {
    fn measure<T>(label: &str, mut run: impl FnMut() -> T) {
        let mut times = Vec::new();
        for _ in 0..20 {
            let start = Instant::now();
            std::hint::black_box(run());
            times.push(start.elapsed().as_secs_f64() * 1000.);
        }
        let cold = times[0];
        times.sort_by(f64::total_cmp);
        eprintln!(
            "{label}: first {cold:.2} ms, median {:.2} ms, p95 {:.2} ms",
            (times[9] + times[10]) / 2.,
            times[18]
        );
    }
    let data = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
        .join("local.desknest.desktop/DesktopGroups");
    if !data.is_dir() {
        return;
    }
    let g = Groups::new(desktop::desktop_dir().unwrap(), data).unwrap();
    let (items, _) = desktop::items_with_metrics().unwrap();
    let groups = g.groups().unwrap();
    eprintln!("Desktop icons {}, groups {}", items.len(), groups.len());
    let _com = files::Apartment::enter();
    measure("Explorer selection", || desktop::selected().unwrap());
    measure("Explorer selection and position", || {
        desktop::selected_with_metrics().unwrap()
    });
    if let Some(entry) = groups.first() {
        let list = g.ordered_members(&g.group(&entry.path).unwrap()).unwrap();
        eprintln!("Group members {}", list.len());
        measure("Group lookup and list", || {
            g.ordered_members(&g.group(&entry.path).unwrap()).unwrap()
        });
        if let Some(first) = list.iter().find(|e| !e.is_dir) {
            measure("First Shell icon", || files::large_icon(&first.path));
            measure("First icon via cache", || {
                files::cached_icon(&first.path).unwrap()
            });
        }
    }
    measure("Explorer full grid", || {
        desktop::items_with_metrics().unwrap()
    });
}
struct Probe {
    groups: Groups,
    group: Source,
    files: Vec<Source>,
}

impl Drop for Probe {
    fn drop(&mut self) {
        let group_valid = self.group.verify().is_ok();
        for file in &self.files {
            let desktop = self.groups.root.join(file.path.file_name().unwrap());
            for path in [&file.path, &desktop] {
                if (path == &desktop || group_valid)
                    && identity(path).as_ref().ok() == Some(&file.id)
                    && fs::read(path).is_ok_and(|bytes| bytes == SAMPLE)
                {
                    let _ = fs::remove_file(path);
                }
            }
        }
        if group_valid
            && fs::read_dir(&self.group.path).is_ok_and(|mut items| {
                items.all(|item| item.is_ok_and(|e| e.file_name() == "desktop.ini"))
            })
        {
            let _ = self.groups.ungroup(&self.group);
        }
    }
}

fn shell_slots(path: &Path) -> Option<[u8; 2]> {
    let pixels = files::icon(path)?;
    let n = pixels.width();
    Some([
        pixels.get_pixel(n / 4, n / 4)[3],
        pixels.get_pixel(n / 2, n / 4)[3],
    ])
}

#[test]
#[ignore = "read-only comparison of the first two Shell icon slots on the live Desktop"]
fn inspect_desktop_previews() {
    let data = PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap())
        .join("local.desknest.desktop")
        .join("DesktopGroups");
    if !data.is_dir() {
        return;
    }
    let groups = Groups::new(desktop::desktop_dir().unwrap(), data).unwrap();
    for entry in groups.groups().unwrap() {
        let Some(group) = groups.group(&entry.path) else {
            continue;
        };
        let members = groups.ordered_members(&group).unwrap().len();
        let slots = shell_slots(&group.path);
        let versioned = groups
            .bound_icon(&group)
            .is_some_and(|p| label(&p).contains("-grid-"));
        // Sample a point below the second row on a sparsely populated grid,
        // away from the miniatures, rounded corners and frame.
        let tint = (1..=6)
            .contains(&members)
            .then(|| {
                files::icon(&group.path)
                    .map(|img| img.get_pixel(img.width() / 2, img.height() * 3 / 4).0)
            })
            .flatten();
        eprintln!("Members {members}, versioned {versioned}, Shell alpha {slots:?}, background RGBA {tint:?}");
    }
}

#[test]
#[ignore = "opt-in, renames one temporary group in the live Windows Desktop view"]
fn live_rename_probe() {
    if std::env::var_os("DESKNEST_TEST_DESKTOP").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return;
    }
    let root = desktop::desktop_dir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let name = format!("DeskNest QA {}", label(cache.path()));
    let restored = Restored::new(root.clone());
    let groups = Groups::new(root, cache.path().to_owned())
        .unwrap()
        .on_live_desktop(restored.clone())
        .background_previews()
        .unwrap();
    // Leave a gap after the desktop manager has assigned a stable cell.
    // A scripted position change itself can be transient on managed Desktops.
    let count = std::env::var("DESKNEST_TEST_SPACERS")
        .ok()
        .and_then(|s| s.parse::<usize>().ok())
        .unwrap_or(1)
        .clamp(1, 8);
    let spacers: Vec<_> = (0..count)
        .map(|i| Probe {
            groups: groups.clone(),
            group: groups.create_empty(&format!("{name} Spacer {i}")).unwrap(),
            files: vec![],
        })
        .collect();
    assert!(groups.flush_previews(Duration::from_secs(5)));
    std::thread::sleep(Duration::from_millis(700));
    let group = groups.create_empty(&name).unwrap();
    let mut probe = Probe {
        groups,
        group,
        files: vec![],
    };
    let pause = |ms| std::thread::sleep(Duration::from_millis(ms));
    let center = |path: &Path| {
        let (items, _) = desktop::items_with_metrics().ok()?;
        items
            .into_iter()
            .find(|i| same(&i.path, path))
            .map(|i| (i.x, i.y))
    };
    assert!(probe.groups.flush_previews(Duration::from_secs(5)));
    pause(500);
    let original = center(&probe.group.path).expect("test group not visible");
    eprintln!("Test group {original:?} with {count} spacers");
    drop(spacers);
    pause(800);
    let before = center(&probe.group.path).unwrap();
    eprintln!("Before rename {before:?}");
    pause(450);
    assert_eq!(center(&probe.group.path), Some(before));
    let old = probe.group.clone();
    let renamed_name = format!("{name} ใหม่");
    probe.group = probe.groups.rename(&old, &renamed_name).unwrap();
    let start = Instant::now();
    for ms in [0, 80, 160, 320, 450, 700] {
        pause(ms);
        eprintln!(
            "At {:?} after rename: {:?}",
            start.elapsed(),
            center(&probe.group.path)
        );
    }
    let result = center(&probe.group.path);
    assert_eq!(old.id, probe.group.id);
    let renamed = probe.group.path.clone();
    drop(probe);
    assert!(!old.path.exists() && !renamed.exists());
    assert_eq!(result, Some(before));
}

#[test]
#[ignore = "opt-in, creates and cleans up a temporary group on the live Windows Desktop"]
fn live_return_probe() {
    if std::env::var_os("DESKNEST_TEST_DESKTOP").as_deref() != Some(std::ffi::OsStr::new("1")) {
        return;
    }
    let root = desktop::desktop_dir().unwrap();
    let cache = tempfile::tempdir().unwrap();
    let name = format!("DeskNest QA {}", label(cache.path()));
    let restored = Restored::new(root.clone());
    let groups = Groups::new(root, cache.path().to_owned())
        .unwrap()
        .on_live_desktop(restored.clone())
        .background_previews()
        .unwrap();
    let group = groups.create_empty(&name).unwrap();
    let mut probe = Probe {
        groups,
        group,
        files: vec![],
    };
    for n in 0..2 {
        let path = probe.group.path.join(format!("{name}-{n}.txt"));
        let mut out = OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(&path)
            .unwrap();
        out.write_all(SAMPLE).unwrap();
        drop(out);
        probe.files.push(Source::capture(&path).unwrap());
    }
    let g = &probe.groups;
    let s = &probe.group;
    assert_eq!(g.members(s).unwrap().len(), 2);
    assert!(g.flush_previews(Duration::from_secs(10)));
    let to = g.root.join(probe.files[0].path.file_name().unwrap());
    let visible = |path: &Path| {
        desktop::items_with_metrics()
            .is_ok_and(|(items, _)| items.iter().any(|entry| same(path, &entry.path)))
    };
    let pause = || std::thread::sleep(Duration::from_millis(60));
    for _ in 0..25 {
        if visible(&s.path) && shell_slots(&s.path).is_some_and(|[a, b]| a > 210 && b > 210) {
            break;
        }
        pause();
    }
    let before = shell_slots(&s.path);
    eprintln!(
        "Before extraction: Shell alpha {before:?}, group visible {}",
        visible(&s.path)
    );
    let start = Instant::now();
    g.extract(s, &probe.files[0].path).unwrap();
    assert!(g.flush_previews(Duration::from_secs(10)));
    let mut refreshed = false;
    for _ in 0..30 {
        let paths = restored.due(Instant::now());
        if !paths.is_empty() {
            assert_eq!(paths, std::slice::from_ref(&to));
            refreshed = desktop::refresh_if_missing(&paths).unwrap();
        }
        if visible(&to) && shell_slots(&s.path).is_some_and(|[a, b]| a > 210 && b < 210) {
            break;
        }
        pause();
    }
    let after = shell_slots(&s.path);
    let shown = visible(&to);
    let group_path = s.path.clone();
    eprintln!("After extraction: Shell alpha {after:?}, returned item visible {shown}, fallback {refreshed}, elapsed {:?}",start.elapsed());
    assert_eq!(identity(&to).unwrap(), probe.files[0].id);
    drop(probe);
    assert!(!to.exists() && !group_path.exists());
    assert!(before.is_some_and(|[a, b]| a > 210 && b > 210));
    assert!(after.is_some_and(|[a, b]| a > 210 && b < 210));
    assert!(shown);
}
