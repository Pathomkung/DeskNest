//! Native Windows group folders and their nine-item preview icons.
use crate::settings::IconStyle;
use std::{
    ffi::OsString,
    fs,
    io::{self, Read},
    mem::size_of,
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

use image::{
    codecs::ico::{IcoEncoder, IcoFrame},
    imageops::{blur, crop_imm, overlay, resize, FilterType},
    ExtendedColorType, Rgba, RgbaImage,
};
use tempfile::TempPath;
use windows::{
    core::{HSTRING, PWSTR},
    Win32::{
        Foundation::{MAX_PATH, RPC_E_CHANGED_MODE},
        System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
        },
        UI::Shell::{
            SHChangeNotify, SHGetFileInfoW, SHGetSetFolderCustomSettings, SHUpdateImageW,
            FCSM_ICONFILE, FCS_FORCEWRITE, FCS_READ, SHCNE_UPDATEITEM, SHCNF_FLUSHNOWAIT,
            SHCNF_PATHW, SHFILEINFOW, SHFOLDERCUSTOMSETTINGS, SHGFI_SYSICONINDEX,
        },
    },
};

fn shell_path(path: &Path) -> bool {
    path.is_absolute()
        && !path.as_os_str().as_encoded_bytes().contains(&0)
        && path.as_os_str().encode_wide().count() < MAX_PATH as usize
}

const ICON_MARK: &str = "DeskNest group v1";

fn valid_path(path: &Path, extension: &str) -> bool {
    shell_path(path)
        && path.extension().is_some_and(|s| {
            s.as_encoded_bytes()
                .eq_ignore_ascii_case(extension.as_bytes())
        })
        && !path
            .file_name()
            .unwrap_or_default()
            .as_encoded_bytes()
            .contains(&b':')
}

struct Apartment;
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

fn error(e: impl std::fmt::Display) -> String {
    format!("บันทึกไอคอนกลุ่มไม่ได้ ({e})")
}

// Commit completed files only. Preserve foreign files.
fn commit(temp: TempPath, dest: &Path, owned: impl FnOnce() -> bool) -> Result<(), String> {
    match fs::symlink_metadata(dest) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => temp.persist_noclobber(dest),
        Err(e) => return Err(error(e)),
        Ok(m) if m.is_file() && owned() => temp.persist(dest),
        Ok(_) => return Err(format!("มีไฟล์ชื่อ {} อยู่แล้ว", dest.display())),
    }
    .map_err(error)
}

fn apartment() -> windows::core::Result<Option<Apartment>> {
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) };
    if hr == RPC_E_CHANGED_MODE {
        return Ok(None);
    }
    hr.ok()?;
    Ok(Some(Apartment))
}

fn settings(path: &mut [u16], read: bool) -> SHFOLDERCUSTOMSETTINGS {
    SHFOLDERCUSTOMSETTINGS {
        dwSize: size_of::<SHFOLDERCUSTOMSETTINGS>() as u32,
        dwMask: FCSM_ICONFILE,
        pszIconFile: PWSTR(path.as_mut_ptr()),
        cchIconFile: if read { path.len() as u32 } else { 0 },
        ..Default::default()
    }
}

// Validate the icon before using an INI value for a local file operation.
// Return a path built from the trusted directory, never the INI string directly.
pub fn owned_icon(folder: &Path, icon_dir: &Path) -> Option<PathBuf> {
    if !shell_path(folder)
        || !icon_dir.is_absolute()
        || !fs::symlink_metadata(folder).ok()?.is_dir()
        || !fs::symlink_metadata(folder.join("desktop.ini"))
            .ok()?
            .is_file()
    {
        return None;
    }
    let _guard = apartment().ok()?;
    let mut buf = [0; MAX_PATH as usize];
    let mut config = settings(&mut buf, true);
    unsafe {
        SHGetSetFolderCustomSettings(&mut config, &HSTRING::from(folder.as_os_str()), FCS_READ)
    }
    .ok()?;
    let n = buf.iter().position(|u| *u == 0)?;
    let path = PathBuf::from(OsString::from_wide(&buf[..n]));
    if config.iIconIndex != 0
        || !valid_path(&path, "ico")
        || !path
            .parent()?
            .as_os_str()
            .as_encoded_bytes()
            .eq_ignore_ascii_case(icon_dir.as_os_str().as_encoded_bytes())
    {
        return None;
    }
    let candidate = icon_dir.join(path.file_name()?);
    if !fs::symlink_metadata(&candidate).ok()?.is_file() || !generated_icon(&candidate) {
        return None;
    }
    Some(candidate)
}

pub fn customize(folder: &Path, icon: &Path) -> Result<(), String> {
    if !shell_path(folder) || !fs::symlink_metadata(folder).map_err(error)?.is_dir() {
        return Err("ตำแหน่งโฟลเดอร์ไม่ถูกต้องหรือยาวเกินไป".into());
    }
    let icon_dir = icon.parent().ok_or("ไม่พบโฟลเดอร์ไอคอน")?;
    if !valid_path(icon, "ico")
        || !fs::symlink_metadata(icon).map_err(error)?.is_file()
        || !generated_icon(icon)
    {
        return Err("ไม่พบไอคอนที่สร้างโดย DeskNest".into());
    }
    match fs::symlink_metadata(folder.join("desktop.ini")) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(error(e)),
        Ok(_) if owned_icon(folder, icon_dir).is_some() => {}
        Ok(_) => return Err("โฟลเดอร์นี้มีการตั้งค่า desktop.ini ของผู้ใช้อยู่แล้ว".into()),
    }
    let _guard = apartment().map_err(error)?;
    let target = HSTRING::from(folder.as_os_str());
    let mut path = icon
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let mut config = settings(&mut path, false);
    unsafe {
        SHGetSetFolderCustomSettings(&mut config, &target, FCS_FORCEWRITE).map_err(error)?;
    }
    if owned_icon(folder, icon_dir).as_deref() != Some(icon) {
        return Err("Windows ไม่ได้บันทึกไอคอนที่เลือกไว้".into());
    }
    // A new resource already has a different image-list key. Invalidate the
    // folder, without trying to replace a potentially shared old image index.
    notify_folder_icon(&target);
    Ok(())
}

fn notify_folder_icon(target: &HSTRING) {
    unsafe {
        SHChangeNotify(
            SHCNE_UPDATEITEM,
            SHCNF_PATHW | SHCNF_FLUSHNOWAIT,
            Some(target.as_ptr().cast()),
            None,
        );
    }
}

// Only used for repairs where the resource is already bound at this path.
pub fn refresh(folder: &Path, icon: &Path) -> Result<(), String> {
    let _guard = apartment().map_err(error)?;
    let target = HSTRING::from(folder.as_os_str());
    unsafe {
        let ico = HSTRING::from(icon.as_os_str());
        let mut info = SHFILEINFOW::default();
        if SHGetFileInfoW(
            &target,
            Default::default(),
            Some(&mut info),
            size_of::<SHFILEINFOW>() as u32,
            SHGFI_SYSICONINDEX,
        ) != 0
        {
            SHUpdateImageW(&ico, 0, 0, info.iIcon);
        }
    }
    notify_folder_icon(&target);
    Ok(())
}

// Signed distance to a rounded rectangle, in pixels.
fn edge(x: f32, y: f32, half_w: f32, half_h: f32, r: f32) -> f32 {
    let dx = x.abs() - half_w + r;
    let dy = y.abs() - half_h + r;
    dx.max(0.).hypot(dy.max(0.)) + dx.max(dy).min(0.) - r
}

fn background(style: IconStyle) -> RgbaImage {
    panel(style, 256, 256, true)
}
pub(crate) fn panel(style: IconStyle, w: u32, h: u32, shell: bool) -> RgbaImage {
    let (hw, hh) = (w as f32 / 2., h as f32 / 2.);
    let scale = w.min(h) as f32 / 256.;
    let inset = if shell { 3. } else { 0.6 };
    let rim_width = if shell { 5.5 } else { 1.2 };
    let radius = f32::from(style.radius)
        * scale
        * if shell {
            1.
        } else {
            (95. / w.min(h) as f32).clamp(0.76, 1.)
        };
    let tint = 1. - f32::from(style.transparency) / 100.;
    let stroke = if style.glass { 0.48 } else { 0.28 };
    RgbaImage::from_fn(w, h, |x, y| {
        let (x, y) = (x as f32 + 0.5, y as f32 + 0.5);
        let d = edge(x - hw, y - hh, hw - inset, hh - inset, radius);
        // Keep the outline distinct at Explorer's usual 48 px even at
        // full transparency. Only the background uses the tint opacity.
        let rim = (d + rim_width).clamp(0., 1.) * stroke;
        let fill = tint * (1. - rim);
        let alpha = fill + rim;
        let coverage = (0.5 - d).clamp(0., 1.);
        if alpha == 0. || coverage == 0. {
            return Rgba([0; 4]);
        }
        let t = 0.36 * x / w as f32 + 0.64 * y / h as f32;
        let channel = |shift: u32| {
            let value = |rgb: u32| ((rgb >> shift) & 255) as f32;
            let base = value(style.top) * (1. - t) + value(style.bottom) * t;
            ((base * fill + value(style.ink) * rim) / alpha).round() as u8
        };
        Rgba([
            channel(16),
            channel(8),
            channel(0),
            (255. * coverage * alpha).round() as u8,
        ])
    })
}

const CELL: u32 = 56;

pub(crate) fn folder(path: &Path) -> RgbaImage {
    // Match the folder swatches in the expanded view, including Thai names.
    let colors = [
        [22., 138., 255.],
        [0., 183., 157.],
        [116., 102., 246.],
        [255., 89., 80.],
        [255., 155., 25.],
        [237., 66., 144.],
    ];
    let key: usize = path
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .chars()
        .map(|c| c as usize)
        .sum();
    let color = colors[key % colors.len()];
    let img = RgbaImage::from_fn(192, 192, |x, y| {
        let (x, y) = ((x as f32 + 0.5) * 0.5, (y as f32 + 0.5) * 0.5);
        let d = edge(x - 48., y - 48., 47., 47., 21.);
        let a = ((0.5 - d * 2.).clamp(0., 1.) * 255.) as u8;
        let outline = edge(x - 48., y - 51., 30., 21., 6.).min(edge(x - 31., y - 32., 13., 9., 6.));
        if outline < 0. || (38.0..49.0).contains(&x) && y >= 23. + (x - 38.) * 0.74 && y < 32. {
            return Rgba([255, 255, 255, a]);
        }
        let [r, g, b] =
            color.map(|v| (v * (1. - 0.08 * y / 96.) + (255. - v) * 0.25 * (1. - y / 96.)) as u8);
        Rgba([r, g, b, a])
    });
    scaled(img, CELL)
}

// Resample premultiplied pixels so transparent icon edges don't acquire black fringes.
pub(crate) fn scaled(src: RgbaImage, n: u32) -> RgbaImage {
    scaled_to(src, n, n)
}
pub(crate) fn scaled_to(mut src: RgbaImage, width: u32, height: u32) -> RgbaImage {
    for p in src.pixels_mut() {
        let alpha = p[3] as u16;
        for c in &mut p.0[..3] {
            *c = ((*c as u16 * alpha + 127) / 255) as u8;
        }
    }
    let mut out = resize(&src, width, height, FilterType::CatmullRom);
    for p in out.pixels_mut() {
        let alpha = p[3].max(1) as u16;
        for c in &mut p.0[..3] {
            *c = ((*c as u16 * 255 + alpha / 2) / alpha).min(255) as u8;
        }
    }
    out
}

fn preview(path: &Path) -> Option<RgbaImage> {
    let img = crate::files::icon(path)?;
    if img.width() != img.height() {
        return Some(scaled(img, CELL));
    }
    // Shell icons can have generous transparent borders. Trim symmetric margins only.
    let n = img.width();
    let pad = img
        .enumerate_pixels()
        .filter(|(_, _, p)| p[3] > 40)
        .map(|(x, y, _)| x.min(y).min(n - 1 - x).min(n - 1 - y))
        .min()?;
    Some(scaled(
        crop_imm(&img, pad, pad, n - pad * 2, n - pad * 2).to_image(),
        CELL,
    ))
}

pub(crate) fn empty_group(canvas: &mut RgbaImage) {
    // Eight translucent placeholders leave room for a larger add button in the middle.
    let slot = RgbaImage::from_fn(48, 48, |x, y| {
        let d = edge(x as f32 - 23.5, y as f32 - 23.5, 23., 23., 11.);
        let rim = (d + 2.).clamp(0., 1.);
        let alpha = (0.5 - d).clamp(0., 1.) * (46. + 46. * rim);
        Rgba([246, 250, 255, alpha as u8])
    });
    for y in [28, 104, 180] {
        for x in [28, 104, 180] {
            if (x, y) != (104, 104) {
                overlay(canvas, &slot, x, y);
            }
        }
    }

    let shadow = RgbaImage::from_fn(128, 128, |x, y| {
        let d = (x as f32 - 63.5).hypot(y as f32 - 63.5);
        Rgba([
            9,
            40,
            109,
            (88. * ((64. - d) / 16.).clamp(0., 1.).powi(2)) as u8,
        ])
    });
    overlay(canvas, &shadow, 64, 68);
    let button = RgbaImage::from_fn(104, 104, |x, y| {
        let (x, y) = (x as f32 - 51.5, y as f32 - 51.5);
        let d = x.hypot(y) - 51.;
        let plus = edge(x, y, 32., 7., 7.).min(edge(y, x, 32., 7., 7.));
        let white = (0.5 - plus)
            .clamp(0., 1.)
            .max(0.58 * (d + 2.).clamp(0., 1.));
        let t = (y + 52.) / 104.;
        let [r, g, b] =
            [36. - 25. * t, 162. - 68. * t, 255. - 12. * t].map(|c| (c + (255. - c) * white) as u8);
        Rgba([r, g, b, (255. * (0.5 - d).clamp(0., 1.)) as u8])
    });
    overlay(canvas, &button, 76, 76);
}

pub(crate) fn compact_slot(index: usize, percent: u8) -> Option<(i32, i32, i32)> {
    let cols = if percent > 110 { 2 } else { 3 };
    if index >= cols * cols {
        return None;
    }
    let side = (CELL as i32 * i32::from(percent) + 50) / 100;
    let step = if cols == 2 { 96 } else { 64 };
    let offset = (256 - step * (cols as i32 - 1) - side) / 2;
    Some((
        offset + (index % cols) as i32 * step,
        offset + (index / cols) as i32 * step,
        side,
    ))
}
fn compose(paths: &[PathBuf], style: IconStyle) -> RgbaImage {
    let mut canvas = background(style);
    if paths.is_empty() {
        empty_group(&mut canvas);
        return canvas;
    }
    for (i, path) in paths.iter().take(9).enumerate() {
        let Some((x, y, side)) = compact_slot(i, style.icons) else {
            break;
        };
        let (x, y, n) = (i64::from(x), i64::from(y), side as u32);
        let is_dir = path.is_dir();
        let item = if is_dir {
            folder(path)
        } else {
            preview(path).unwrap_or_else(|| folder(path))
        };
        let item = if n == CELL { item } else { scaled(item, n) };
        // A dark app icon would otherwise vanish on a black wallpaper.
        if style.glass && !is_dir {
            let mut outline = RgbaImage::new(n + 8, n + 8);
            for (u, v, pixel) in item.enumerate_pixels() {
                let a = pixel[3] / 2;
                if a == 0 {
                    continue;
                }
                for (dx, dy) in [
                    (0, 4),
                    (8, 4),
                    (4, 0),
                    (4, 8),
                    (1, 1),
                    (1, 7),
                    (7, 1),
                    (7, 7),
                ] {
                    let p = outline.get_pixel_mut(u + dx, v + dy);
                    *p = Rgba([255, 255, 255, p[3].max(a)]);
                }
            }
            overlay(&mut canvas, &outline, x - 4, y - 4);
        }
        let shadow =
            RgbaImage::from_fn(n, n, |u, v| Rgba([10, 17, 40, item.get_pixel(u, v)[3] / 4]));
        overlay(&mut canvas, &blur(&shadow, 1.6), x, y + 2);
        overlay(&mut canvas, &item, x, y);
    }
    canvas
}

fn generated_icon(path: &Path) -> bool {
    let mut header = [0; 512];
    let Ok(mut file) = fs::File::open(path) else {
        return false;
    };
    let Ok(n) = file.read(&mut header) else {
        return false;
    };
    header.starts_with(&[0, 0, 1, 0])
        && header[..n]
            .windows(ICON_MARK.len())
            .any(|s| s == ICON_MARK.as_bytes())
}

pub fn retire_icon(path: &Path) {
    if fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) && generated_icon(path) {
        let _ = fs::remove_file(path);
    }
}

pub fn group_icon(dest: &Path, paths: &[PathBuf], style: IconStyle) -> Result<(), String> {
    if !valid_path(dest, "ico") {
        return Err("ตำแหน่งไฟล์ไอคอนไม่ถูกต้อง".into());
    }
    let canvas = compose(paths, style);
    let mut frames = Vec::new();
    for size in [256, 128, 96, 64, 48, 40, 32, 24, 16] {
        let img = if size == 256 {
            canvas.clone()
        } else {
            scaled(canvas.clone(), size)
        };
        let mut bytes = Vec::new();
        let mut encoder = png::Encoder::new(&mut bytes, size, size);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder.set_compression(png::Compression::Fast);
        encoder
            .add_text_chunk("Software".into(), ICON_MARK.into())
            .map_err(error)?;
        let mut png = encoder.write_header().map_err(error)?;
        png.write_image_data(&img).map_err(error)?;
        png.finish().map_err(error)?;
        frames.push(
            IcoFrame::with_encoded(bytes, size, size, ExtendedColorType::Rgba8).map_err(error)?,
        );
    }
    let mut f =
        tempfile::NamedTempFile::new_in(dest.parent().ok_or("ไม่พบโฟลเดอร์ไอคอน")?).map_err(error)?;
    IcoEncoder::new(f.as_file_mut())
        .encode_images(&frames)
        .map_err(error)?;
    commit(f.into_temp_path(), dest, || generated_icon(dest))
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::ImageFormat;

    fn glass(transparency: u8) -> IconStyle {
        crate::settings::Settings {
            theme: crate::settings::GLASS,
            transparency,
            ..Default::default()
        }
        .icon_style()
    }

    #[test]
    fn icon_tint_does_not_fade_contents_or_rim() {
        let directory = tempfile::tempdir().unwrap();
        let entries = [directory.path().to_owned()];
        for (transparency, expected) in [(0, 255), (58, 107), (100, 0)] {
            let icon = scaled(compose(&entries, glass(transparency)), 48);
            assert_eq!(icon.get_pixel(24, 24)[3], expected);
            assert_eq!(icon.get_pixel(0, 0)[3], 0);
            assert!(icon.get_pixel(24, 1)[3] > 30);
            assert!(icon.get_pixel(12, 12)[3] > 245);
        }
        let ocean = crate::settings::Settings {
            theme: 5,
            ..Default::default()
        }
        .icon_style();
        let tile = background(ocean);
        let [r, _, b, a] = tile.get_pixel(128, 128).0;
        assert!(b > r + 50);
        assert_eq!(a, 107);
    }

    #[test]
    fn empty_group_keeps_a_legible_plus_in_the_48px_shell_frame() {
        let dir = tempfile::tempdir().unwrap();
        let icon = dir.path().join("empty.ico");
        group_icon(&icon, &[], glass(58)).unwrap();
        let bytes = fs::read(&icon).unwrap();
        let frame = bytes[6..]
            .chunks_exact(16)
            .take(9)
            .find(|e| e[..2] == [48, 48])
            .unwrap();
        let len = u32::from_le_bytes(frame[8..12].try_into().unwrap()) as usize;
        let start = u32::from_le_bytes(frame[12..16].try_into().unwrap()) as usize;
        let img = image::load_from_memory_with_format(&bytes[start..start + len], ImageFormat::Png)
            .unwrap()
            .into_rgba8();
        assert_eq!(img.dimensions(), (48, 48));
        assert_eq!(img.get_pixel(0, 0)[3], 0);
        for (x, y) in [(24, 20), (24, 27), (20, 24), (27, 24)] {
            let [r, g, b, a] = img.get_pixel(x, y).0;
            assert!(r > 220 && g > 220 && b > 220 && a >= 250);
        }
        let [r, _, b, a] = img.get_pixel(27, 27).0;
        assert!(r < 60 && b > 225 && a >= 250);
        let plain = scaled(background(glass(58)), 48);
        for y in [9, 24, 38] {
            for x in [9, 24, 38] {
                assert!(img.get_pixel(x, y)[3] > plain.get_pixel(x, y)[3]);
            }
        }
    }

    #[test]
    fn preview_fills_rows_from_top_left_and_stops_at_nine() {
        let dir = tempfile::tempdir().unwrap();
        let icons = vec![dir.path().to_owned(); 10];
        let empty = background(IconStyle::default());
        for count in [1, 4, 8, 9, 10] {
            let grid = compose(&icons[..count], IconStyle::default());
            for i in 0..9 {
                let (x, y) = (64 + 64 * (i % 3), 64 + 64 * (i / 3));
                assert_eq!(
                    grid.get_pixel(x, y) != empty.get_pixel(x, y),
                    (i as usize) < count
                );
            }
            assert_eq!(grid.get_pixel(128, 19), empty.get_pixel(128, 19));
        }
    }

    #[test]
    #[ignore = "Set DESKNEST_ICON_PREVIEW to a new directory directly beneath TEMP"]
    fn export_native_icon_preview() {
        let Some(out) = std::env::var_os("DESKNEST_ICON_PREVIEW") else {
            return;
        };
        let out = PathBuf::from(out);
        assert_eq!(out.parent(), Some(std::env::temp_dir().as_path()));
        fs::create_dir(&out).expect("choose a new, non-existing preview directory");
        let tmp = tempfile::tempdir().unwrap();
        let paths: Vec<_> = [
            "งาน",
            "รูปภาพ",
            "Project.pdf",
            "Landscape.png",
            "Budget.xlsx",
            "Notes.txt",
            "Artwork.zip",
            "Plan.docx",
            "Presentation.pptx",
        ]
        .iter()
        .map(|s| tmp.path().join(s))
        .collect();
        for p in &paths[..2] {
            fs::create_dir(p).unwrap();
        }
        for p in &paths[2..] {
            fs::write(p, b"").unwrap();
        }
        fs::write(&paths[3], include_bytes!("../icons/icon.png")).unwrap();
        for n in [0, 2, 5, 9] {
            let ico = out.join(format!("group-{n}.ico"));
            group_icon(&ico, &paths[..n], glass(58)).unwrap();
            let bytes = fs::read(&ico).unwrap();
            let size = u32::from_le_bytes(bytes[14..18].try_into().unwrap()) as usize;
            let start = u32::from_le_bytes(bytes[18..22].try_into().unwrap()) as usize;
            let frame = &bytes[start..start + size];
            let img = image::load_from_memory_with_format(frame, ImageFormat::Png).unwrap();
            assert_eq!((img.width(), img.height()), (256, 256));
            fs::write(ico.with_extension("png"), frame).unwrap();
        }
    }

    #[test]
    fn customize_real_group_and_update_preview() {
        let dir = tempfile::tempdir().unwrap();
        let group = dir.path().join("โครงการ & งาน");
        let cache = dir.path().join("ไอคอน");
        fs::create_dir(&group).unwrap();
        fs::create_dir(&cache).unwrap();
        let first = cache.join("A1.ico");
        let next = cache.join("B2.ico");
        group_icon(&first, &[], IconStyle::default()).unwrap();
        group_icon(&next, &[], IconStyle::default()).unwrap();
        customize(&group, &first).unwrap();
        assert_eq!(owned_icon(&group, &cache), Some(first));
        assert!(owned_icon(&group, dir.path()).is_none());
        customize(&group, &next).unwrap();
        assert_eq!(owned_icon(&group, &cache), Some(next));
    }

    #[test]
    fn preserves_unrelated_folder_settings() {
        let dir = tempfile::tempdir().unwrap();
        let group = dir.path().join("Existing");
        fs::create_dir(&group).unwrap();
        let ini = group.join("desktop.ini");
        let original = b"[.ShellClassInfo]\r\nInfoTip=Original folder\r\n";
        fs::write(&ini, original).unwrap();
        let icon = dir.path().join("next.ico");
        group_icon(&icon, &[], IconStyle::default()).unwrap();
        assert!(customize(&group, &icon).is_err());
        assert!(owned_icon(&group, dir.path()).is_none());
        assert_eq!(fs::read(&ini).unwrap(), original);
    }

    #[test]
    fn icon_preview_and_update_preserve_foreign_files() {
        let dir = tempfile::tempdir().unwrap();
        let icon = dir.path().join("group.ico");
        let folder = dir.path().to_owned();
        group_icon(&icon, std::slice::from_ref(&folder), IconStyle::default()).unwrap();
        let bytes = fs::read(&icon).unwrap();
        assert_eq!(&bytes[..6], &[0, 0, 1, 0, 9, 0]);
        let img = image::load_from_memory_with_format(&bytes, ImageFormat::Ico)
            .unwrap()
            .into_rgba8();
        assert_eq!(img.dimensions(), (256, 256));
        assert_eq!(img.get_pixel(0, 0)[3], 0);
        assert_ne!(
            img.get_pixel(74, 74),
            background(IconStyle::default()).get_pixel(74, 74)
        );
        group_icon(&icon, &[folder.clone(), folder], IconStyle::default()).unwrap();
        assert_ne!(bytes, fs::read(&icon).unwrap());
        fs::write(&icon, b"foreign").unwrap();
        assert!(group_icon(&icon, &[], IconStyle::default()).is_err());
        assert_eq!(fs::read(icon).unwrap(), b"foreign");
    }
}
