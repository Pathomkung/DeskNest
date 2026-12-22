use std::{
    collections::VecDeque,
    fs,
    mem::size_of,
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
    ptr::{null, null_mut},
    sync::Mutex,
    time::{Duration, Instant},
};

use image::RgbaImage;
use windows::{
    core::{Owned, PCWSTR},
    Win32::{
        Foundation::SIZE,
        UI::Shell::{
            IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK,
            SIIGBF_ICONONLY, SIIGBF_THUMBNAILONLY,
        },
    },
};
use windows_sys::Win32::{
    Foundation::{ERROR_CANCELLED, ERROR_NO_ASSOCIATION, RPC_E_CHANGED_MODE},
    Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GdiFlush, GetDIBits,
        GetObjectW, SelectObject, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    },
    Storage::FileSystem::{FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN},
    System::Com::{
        CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE,
    },
    UI::{
        Shell::{
            SHGetFileInfoW, ShellExecuteExW, SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC,
            SHELLEXECUTEINFOW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON, SHGFI_USEFILEATTRIBUTES,
        },
        WindowsAndMessaging::{
            DestroyIcon, DrawIconEx, GetSystemMetrics, DI_NORMAL, HICON, SM_CXICON, SW_SHOWNORMAL,
        },
    },
};

#[derive(serde::Serialize, Clone, Debug)]
#[serde(rename_all = "camelCase")]
pub struct Entry {
    pub path: PathBuf,
    pub name: String,
    pub is_dir: bool,
    pub missing: bool,
    pub ext: String,
}

fn entry(path: PathBuf, attrs: Option<u32>) -> Entry {
    let is_dir = attrs.is_some_and(|a| a & FILE_ATTRIBUTE_DIRECTORY != 0);
    let ext = if is_dir {
        String::new()
    } else {
        path.extension()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase()
    };
    let label = if matches!(ext.as_str(), "lnk" | "url") {
        path.file_stem()
    } else {
        path.file_name()
    };
    let name = label
        .unwrap_or(path.as_os_str())
        .to_string_lossy()
        .into_owned();
    Entry {
        path,
        name,
        is_dir,
        missing: attrs.is_none(),
        ext,
    }
}

pub fn describe(path: &Path) -> Entry {
    entry(
        path.to_owned(),
        fs::metadata(path).ok().map(|m| m.file_attributes()),
    )
}

pub fn list(path: &Path) -> Result<Vec<Entry>, String> {
    let children = fs::read_dir(path).map_err(|e| format!("เปิดโฟลเดอร์ไม่ได้ ({e})"))?;
    let mut items = Vec::new();
    for child in children {
        let child = child.map_err(|e| format!("อ่านรายการในโฟลเดอร์ไม่ได้ ({e})"))?;
        // Windows returns the attributes with the directory entry. Don't resolve links here.
        let Ok(meta) = child.metadata() else { continue };
        let attrs = meta.file_attributes();
        if attrs & FILE_ATTRIBUTE_HIDDEN == 0 && child.file_name().to_str().is_some() {
            items.push(entry(child.path(), Some(attrs)));
        }
    }
    items.sort_by_cached_key(|item| (!item.is_dir, item.name.to_lowercase()));
    Ok(items)
}

fn wide(path: &Path) -> Option<Vec<u16>> {
    let mut s: Vec<_> = path.as_os_str().encode_wide().collect();
    if !path.is_absolute() || s.contains(&0) {
        return None;
    }
    s.push(0);
    Some(s)
}

// Shell operations can run on pooled threads. Balance S_OK and S_FALSE, but leave an
// existing apartment of another type alone.
pub(crate) struct Apartment(bool);

impl Apartment {
    pub(crate) fn enter() -> Option<Self> {
        let flags = COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE;
        let result = unsafe { CoInitializeEx(null(), flags as u32) };
        (result >= 0 || result == RPC_E_CHANGED_MODE).then_some(Self(result >= 0))
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

pub fn open(path: &Path) -> Result<(), String> {
    let file = wide(path).ok_or("ตำแหน่งไฟล์ไม่ถูกต้อง")?;
    fs::metadata(path).map_err(|e| format!("ไม่พบไฟล์หรือไม่มีสิทธิ์เข้าถึง ({e})"))?;
    let _apartment = Apartment::enter().ok_or("เชื่อมต่อกับ Windows ไม่ได้")?;
    // Let the shell choose the default verb. The full path is a separate UTF-16 field.
    let mut request = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: file.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    if unsafe { ShellExecuteExW(&mut request) } != 0 {
        return Ok(());
    }
    let error = std::io::Error::last_os_error();
    match error.raw_os_error().map(|code| code as u32) {
        Some(ERROR_NO_ASSOCIATION) => Err("ยังไม่ได้ตั้งแอปสำหรับไฟล์ชนิดนี้ใน Windows".into()),
        Some(ERROR_CANCELLED) => Err("ยกเลิกการเปิดไฟล์แล้ว".into()),
        _ => Err(format!("เปิดรายการนี้ไม่ได้ ({error})")),
    }
}

struct ShellIcon(HICON);

impl Drop for ShellIcon {
    fn drop(&mut self) {
        unsafe { DestroyIcon(self.0) };
    }
}

impl ShellIcon {
    fn load(path: &Path) -> Option<Self> {
        let wide_path = wide(path)?;
        Self::query(&wide_path, 0, 0).or_else(|| {
            // A shell extension can decline a live icon. Ask the system image list
            // for the standard icon for this type, without opening the item again.
            let attrs = fs::metadata(path).ok()?.file_attributes();
            Self::query(&wide_path, attrs, SHGFI_USEFILEATTRIBUTES)
        })
    }
    fn query(path: &[u16], attrs: u32, flags: u32) -> Option<Self> {
        let mut info = SHFILEINFOW::default();
        // SHGFI_ICON returns a caller-owned handle.
        let result = unsafe {
            SHGetFileInfoW(
                path.as_ptr(),
                attrs,
                &mut info,
                size_of::<SHFILEINFOW>() as u32,
                SHGFI_ICON | SHGFI_LARGEICON | flags,
            )
        };
        if result == 0 || info.hIcon.is_null() {
            None
        } else {
            Some(Self(info.hIcon))
        }
    }

    fn rgba(&self, size: i32) -> Option<Vec<u8>> {
        if !(1..=128).contains(&size) {
            return None;
        }
        // Draw over black and white to recover straight alpha even for legacy mask icons.
        let info = top_down_bgra(size, 2 * size);
        let len = (size * size * 4) as usize;
        let mut pixels = null_mut();
        // The top-down 32-bit DIB has two contiguous size × size halves, no row padding.
        // Flush before reading the bitmap and restore the previous GDI selection before deletion.
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            if dc.is_null() {
                return None;
            }
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut pixels, null_mut(), 0);
            if bitmap.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap);
            let result = if !old.is_null() && !pixels.is_null() {
                let ptr = pixels.cast::<u8>();
                ptr.write_bytes(0, len);
                ptr.add(len).write_bytes(255, len);
                let draw = |y| DrawIconEx(dc, 0, y, self.0, size, size, 0, null_mut(), DI_NORMAL);
                let drawn = draw(0) != 0 && draw(size) != 0;
                if GdiFlush() != 0 && drawn {
                    Some(std::slice::from_raw_parts(ptr, 2 * len).to_vec())
                } else {
                    None
                }
            } else {
                None
            };
            if !old.is_null() {
                SelectObject(dc, old);
            }
            DeleteObject(bitmap);
            DeleteDC(dc);
            result
        }
        .map(|mut data| {
            let (black, white) = data.split_at_mut(len);
            for (b, w) in black.chunks_exact_mut(4).zip(white.chunks_exact(4)) {
                b[3] = 255 - w[1].saturating_sub(b[1]);
                to_straight_rgba(b);
            }
            data.truncate(len);
            data
        })
    }
}

fn top_down_bgra(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..Default::default()
        },
        ..Default::default()
    }
}

// Shell images are premultiplied BGRA. Keep the same straight RGBA format
// for on-screen icons and for composition into the group's ICO.
fn to_straight_rgba(pixel: &mut [u8]) {
    let alpha = u32::from(pixel[3]);
    if alpha == 0 {
        pixel.fill(0);
        return;
    }
    pixel.swap(0, 2);
    if alpha < 255 {
        for channel in &mut pixel[..3] {
            *channel = ((u32::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
        }
    }
}

fn small_icon(path: &Path) -> Option<RgbaImage> {
    let _apartment = Apartment::enter()?;
    let size = unsafe { GetSystemMetrics(SM_CXICON) }.clamp(32, 128);
    let rgba = ShellIcon::load(path)?.rgba(size)?;
    RgbaImage::from_raw(size as u32, size as u32, rgba)
}

pub fn icon(path: &Path) -> Option<RgbaImage> {
    // Either Shell API can transiently miss an icon while Explorer refreshes.
    small_icon(path).or_else(|| shell_image(path, false))
}

pub fn large_icon(path: &Path) -> Option<RgbaImage> {
    shell_image(path, false).or_else(|| small_icon(path))
}

// Four pages of 256px RGBA icons occupy at most 9 MiB. The expiry also
// catches changes to a shortcut's target that leave the .lnk file untouched.
const ICON_LIMIT: usize = 36;
const ICON_TTL: Duration = Duration::from_secs(30);

#[derive(PartialEq)]
struct FileStamp {
    created: u64,
    modified: u64,
    size: u64,
}

fn file_stamp(path: &Path) -> Option<FileStamp> {
    let m = fs::symlink_metadata(path).ok()?;
    m.is_file().then(|| FileStamp {
        created: m.creation_time(),
        modified: m.last_write_time(),
        size: m.file_size(),
    })
}

struct CachedIcon {
    path: PathBuf,
    stamp: FileStamp,
    loaded: Instant,
    image: RgbaImage,
}

#[derive(Default)]
struct IconCache {
    generation: u64,
    entries: VecDeque<CachedIcon>,
}

impl IconCache {
    fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.entries.clear();
    }
}

static ICONS: Mutex<IconCache> = Mutex::new(IconCache {
    generation: 0,
    entries: VecDeque::new(),
});

// Only popup workers load file contents. Desktop tiles and Explorer's persistent
// group .ico keep their ordinary icons, including when a group is closed.
static THUMBNAILS: std::sync::LazyLock<Mutex<IconCache>> =
    std::sync::LazyLock::new(Default::default);

pub fn invalidate_icons() {
    THUMBNAILS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .invalidate();
    ICONS.lock().unwrap_or_else(|e| e.into_inner()).invalidate();
}

pub fn cached_icon(path: &Path) -> Option<RgbaImage> {
    load_cached(&ICONS, path, large_icon)
}

fn load_cached(
    cache: &Mutex<IconCache>,
    path: &Path,
    load: impl FnOnce(&Path) -> Option<RgbaImage>,
) -> Option<RgbaImage> {
    let Some(stamp) = file_stamp(path) else {
        // A folder preview depends on its members and must always be fetched fresh.
        return load(path);
    };
    let generation = {
        let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
        let entries = &mut cache.entries;
        if let Some(i) = entries.iter().position(|item| item.path == path) {
            let hit = entries.remove(i)?;
            if hit.stamp == stamp && hit.loaded.elapsed() < ICON_TTL {
                let image = hit.image.clone();
                entries.push_back(hit);
                return Some(image);
            }
        }
        cache.generation
    };

    // Never hold the cache lock while a Shell extension runs. A concurrent
    // refresh or file replacement must also invalidate an in-flight result.
    let image = load(path)?;
    if image.width() <= 256 && image.height() <= 256 && file_stamp(path).as_ref() == Some(&stamp) {
        let mut cache = cache.lock().unwrap_or_else(|e| e.into_inner());
        if generation == cache.generation {
            cache.entries.retain(|item| item.path != path);
            if cache.entries.len() == ICON_LIMIT {
                cache.entries.pop_front();
            }
            cache.entries.push_back(CachedIcon {
                path: path.to_owned(),
                stamp,
                loaded: Instant::now(),
                image: image.clone(),
            });
        }
    }
    Some(image)
}

pub fn popup_image(path: &Path) -> Option<RgbaImage> {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "png"
            | "apng"
            | "jpg"
            | "jpeg"
            | "jfif"
            | "bmp"
            | "gif"
            | "webp"
            | "tif"
            | "tiff"
            | "heic"
            | "heif"
            | "avif"
            | "jxl"
            | "svg"
            | "dng"
            | "cr2"
            | "cr3"
            | "nef"
            | "arw"
    ) {
        return cached_icon(path);
    }
    let local = fs::symlink_metadata(path).is_ok_and(|m| {
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
            FILE_ATTRIBUTE_RECALL_ON_OPEN,
        };
        m.is_file()
            && m.file_attributes()
                & (FILE_ATTRIBUTE_OFFLINE
                    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS
                    | FILE_ATTRIBUTE_RECALL_ON_OPEN)
                == 0
    });
    if !local {
        return cached_icon(path);
    }
    load_cached(&THUMBNAILS, path, |p| {
        // Keep the original alpha channel of small stickers even when a Shell
        // provider flattens transparency or thumbnail generation is disabled.
        let direct = match ext.as_str() {
            "png" | "apng" => small_preview(p, image::ImageFormat::Png),
            "gif" => small_preview(p, image::ImageFormat::Gif),
            _ => None,
        };
        direct
            .or_else(|| shell_image(p, true))
            .filter(|img| img.pixels().any(|p| p[3] != 0))
    })
    .or_else(|| cached_icon(path))
}

fn small_preview(path: &Path, format: image::ImageFormat) -> Option<RgbaImage> {
    let mut reader = image::ImageReader::open(path).ok()?;
    reader.set_format(format);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(1024);
    limits.max_image_height = Some(1024);
    limits.max_alloc = Some(16 * 1024 * 1024);
    reader.limits(limits);
    let image = reader.decode().ok()?;
    if image.width().max(image.height()) <= 256 {
        return Some(image.into_rgba8());
    }
    let longest = image.width().max(image.height());
    let fit = |n: u32| ((n * 256 + longest / 2) / longest).max(1);
    let (w, h) = (fit(image.width()), fit(image.height()));
    Some(crate::shortcut::scaled_to(image.into_rgba8(), w, h))
}

fn shell_image(path: &Path, thumbnail: bool) -> Option<RgbaImage> {
    let name = wide(path)?;
    let _apartment = Apartment::enter()?;
    let factory: IShellItemImageFactory =
        unsafe { SHCreateItemFromParsingName(PCWSTR(name.as_ptr()), None) }.ok()?;
    let flags = if thumbnail {
        SIIGBF_THUMBNAILONLY
    } else {
        SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK
    };
    let size = SIZE { cx: 192, cy: 192 };
    // GetImage transfers ownership of the HBITMAP to us.
    let bitmap = unsafe { Owned::new(factory.GetImage(size, flags).ok()?) };
    let handle = (*bitmap).0;
    let mut desc = BITMAP::default();
    let len = size_of::<BITMAP>() as i32;
    if unsafe { GetObjectW(handle, len, std::ptr::from_mut(&mut desc).cast()) } != len {
        return None;
    }
    let (width, height) = (desc.bmWidth, desc.bmHeight.checked_abs()?);
    if !(1..=1024).contains(&width)
        || !(1..=1024).contains(&height)
        || !(desc.bmBitsPixel == 32 || thumbnail && desc.bmBitsPixel == 24)
    {
        return None;
    }
    let mut info = top_down_bgra(width, height);
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    // A 32-bit DIB has no row padding. GetDIBits requires an unselected bitmap.
    let lines = unsafe {
        let dc = CreateCompatibleDC(null_mut());
        if dc.is_null() {
            return None;
        }
        let count = GetDIBits(
            dc,
            handle,
            0,
            height as u32,
            pixels.as_mut_ptr().cast(),
            &mut info,
            DIB_RGB_COLORS,
        );
        DeleteDC(dc);
        count
    };
    if lines != height {
        return None;
    }
    let has_alpha = pixels.chunks_exact(4).any(|p| p[3] != 0);
    if thumbnail && (desc.bmBitsPixel == 24 || !has_alpha) {
        for pixel in pixels.chunks_exact_mut(4) {
            pixel[3] = 255;
        }
    } else if !has_alpha {
        return None;
    }
    for pixel in pixels.chunks_exact_mut(4) {
        to_straight_rgba(pixel);
    }
    RgbaImage::from_raw(width as u32, height as u32, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows_sys::Win32::Storage::FileSystem::SetFileAttributesW;

    #[test]
    fn popup_thumbnails_preserve_aspect_alpha_and_refresh() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("ภาพ 01.PNG");
        let mut src = RgbaImage::new(90, 180);
        src.put_pixel(45, 90, image::Rgba([222, 36, 19, 144]));
        src.save(&file).unwrap();
        assert_eq!(popup_image(&file).unwrap(), src);
        let wide = RgbaImage::from_pixel(600, 300, image::Rgba([47, 180, 70, 255]));
        wide.save(&file).unwrap();
        let thumb = popup_image(&file).unwrap();
        assert_eq!(thumb.dimensions(), (256, 128));
        assert_eq!(thumb.get_pixel(100, 50)[1], 180);
        let broken = dir.path().join("broken.png");
        fs::write(&broken, "not an image").unwrap();
        assert!(popup_image(&broken).is_some());
    }

    #[test]
    fn shell_thumbnail_for_large_photo() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("large.png");
        RgbaImage::from_pixel(1800, 1200, image::Rgba([214, 43, 63, 255]))
            .save(&path)
            .unwrap();
        let thumb = popup_image(&path).unwrap();
        assert!(thumb.width() > thumb.height(), "{:?}", thumb.dimensions());
        let p = thumb.get_pixel(thumb.width() / 2, thumb.height() / 2);
        assert!(p[0] > 190 && p[1] < 70 && p[2] < 90);
    }

    #[test]
    fn cached_icons_follow_file_changes_and_refresh() {
        let cache = Mutex::new(IconCache::default());
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("sample.lnk");
        fs::write(&path, "before").unwrap();
        let read = |size| {
            load_cached(&cache, &path, |_| Some(RgbaImage::new(size, size)))
                .unwrap()
                .width()
        };
        assert_eq!(read(1), 1);
        assert_eq!(read(2), 1);
        fs::write(&path, "replacement").unwrap();
        assert_eq!(read(3), 3);
        cache.lock().unwrap().invalidate();
        assert_eq!(read(4), 4);
        cache.lock().unwrap().entries[0].loaded -= ICON_TTL;
        assert_eq!(read(5), 5);
    }

    #[test]
    fn refresh_during_load_does_not_repopulate_cache() {
        let cache = Mutex::new(IconCache::default());
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("sample.txt");
        fs::write(&path, "sample").unwrap();
        load_cached(&cache, &path, |_| {
            cache.try_lock().unwrap().invalidate();
            Some(RgbaImage::new(32, 32))
        })
        .unwrap();
        load_cached(&cache, temp.path(), |_| Some(RgbaImage::new(32, 32))).unwrap();
        load_cached(&cache, &path, |_| Some(RgbaImage::new(257, 257))).unwrap();
        assert!(cache.lock().unwrap().entries.is_empty());
    }

    #[test]
    fn lists_one_level_folders_first_and_hides_hidden_files() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path();
        fs::create_dir(root.join("โปรเจกต์.v2")).unwrap();
        fs::write(root.join("โปรเจกต์.v2/child.txt"), "").unwrap();
        fs::write(root.join("B.md"), "").unwrap();
        fs::write(root.join("a & 1.TXT"), "").unwrap();
        let hidden = root.join("hidden.txt");
        fs::write(&hidden, "").unwrap();
        assert_ne!(
            unsafe { SetFileAttributesW(wide(&hidden).unwrap().as_ptr(), FILE_ATTRIBUTE_HIDDEN) },
            0
        );
        let items = list(root).unwrap();
        let names: Vec<_> = items.iter().map(|item| item.name.as_str()).collect();
        assert_eq!(names, ["โปรเจกต์.v2", "a & 1.TXT", "B.md"]);
        assert!(items[0].is_dir && items[0].ext.is_empty());
        assert_eq!(items[1].ext, "txt");
        assert!(!items[1].missing);
    }

    #[test]
    fn invalid_paths_do_not_reach_the_shell() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("ลิงก์ทดสอบ.LNK");
        let item = describe(&path);
        assert!(item.missing);
        assert_eq!(item.name, "ลิงก์ทดสอบ");
        assert_eq!(item.ext, "lnk");
        assert!(open(&path).is_err());
        assert!(list(&path).is_err());
        assert!(wide(Path::new("relative")).is_none());
        assert!(wide(&temp.path().join("a\0b")).is_none());
    }

    #[test]
    fn premultiplied_bgra_converts_to_straight_rgba() {
        for (mut pixel, expected) in [
            ([99, 1, 43, 0], [0, 0, 0, 0]),
            ([32, 64, 128, 128], [255, 128, 64, 128]),
            ([0, 1, 2, 1], [255, 255, 0, 1]),
            ([7, 99, 201, 255], [201, 99, 7, 255]),
        ] {
            to_straight_rgba(&mut pixel);
            assert_eq!(pixel, expected);
        }
    }

    #[test]
    fn shell_icons_have_straight_rgba_pixels() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("งาน #1.txt");
        fs::write(&file, "ข้อความ").unwrap();
        for (kind, image) in [
            ("folder", icon(temp.path())),
            ("text file", icon(&file)),
            ("large folder", large_icon(temp.path())),
            ("large text file", large_icon(&file)),
        ] {
            let image = image.unwrap_or_else(|| panic!("No Shell icon for {kind}"));
            assert_eq!(image.width(), image.height());
            assert!(image.pixels().any(|p| p[3] > 0));
            assert!(image.pixels().any(|p| p[3] < 255));
        }
    }
}
