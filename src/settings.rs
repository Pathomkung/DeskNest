//! User preferences are independent of group metadata and the sample Desktop.
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;
use windows::Win32::Graphics::Dwm::DwmGetColorizationColor;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[repr(u8)]
#[serde(rename_all = "snake_case")]
pub enum GroupName {
    #[default]
    Always,
    Hidden,
    Hover,
}
impl GroupName {
    pub fn from_index(value: u8) -> Self {
        match value {
            1 => Self::Hidden,
            2 => Self::Hover,
            _ => Self::Always,
        }
    }
    pub fn visible(self, hovered: bool) -> bool {
        self == Self::Always || (self == Self::Hover && hovered)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub theme: usize,
    pub transparency: u8,
    pub blur: u8,
    pub border_enabled: bool,
    pub border_color: Option<u32>,
    pub system_accent: bool,
    pub size: usize,
    pub radius: usize,
    pub desktop_corner: u8,
    pub desktop_icons: u8,
    pub popup_icons: u8,
    pub group_name: GroupName,
    pub labels: bool,
    pub animation: bool,
    pub wheel: bool,
    pub long_press: bool,
    pub drag_out: bool,
    pub confirm_drop: bool,
    pub paused: bool,
    pub language: usize,
    pub auto_update: bool,
    pub close_outside: bool,
    pub single_click: bool,
    pub show_library: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            theme: 0,
            transparency: 58,
            blur: 22,
            border_enabled: true,
            border_color: None,
            system_accent: false,
            size: 1,
            radius: 1,
            desktop_corner: 24,
            desktop_icons: 100,
            popup_icons: 100,
            group_name: GroupName::default(),
            labels: true,
            animation: true,
            wheel: true,
            long_press: true,
            drag_out: true,
            confirm_drop: false,
            paused: false,
            language: 0,
            auto_update: true,
            close_outside: true,
            single_click: true,
            show_library: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    pub name: &'static str,
    pub top: u32,
    pub bottom: u32,
    pub ink: u32,
    pub accent: u32,
    pub light: bool,
}

/// Only settings that change the pixels of the Explorer resource. The
/// wallpaper shows through its alpha channel. Live blur belongs to the HWND.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct IconStyle {
    pub top: u32,
    pub bottom: u32,
    pub ink: u32,
    pub radius: u8,
    pub icons: u8,
    pub transparency: u8,
    pub glass: bool,
}

impl Default for IconStyle {
    fn default() -> Self {
        Settings::default().icon_style()
    }
}

const fn dark(name: &'static str, top: u32, bottom: u32, accent: u32) -> Palette {
    Palette {
        name,
        top,
        bottom,
        ink: 0xffffff,
        accent,
        light: false,
    }
}

// Colors are 0xRRGGBB, as expected by the Direct2D brush helpers.
pub const GLASS: usize = 11;
pub const THEMES: [Palette; 12] = [
    dark("Graphite", 0x494950, 0x33323b, 0x79beff),
    dark("Midnight", 0x212942, 0x111629, 0x96acff),
    dark("Mono", 0x393939, 0x222222, 0xe3e3e3),
    dark("Black", 0x111111, 0x000000, 0xffffff),
    Palette {
        name: "Light",
        top: 0xffffff,
        bottom: 0xe7ebf3,
        ink: 0x1c2330,
        accent: 0x185dbb,
        light: true,
    },
    dark("Ocean", 0x124c72, 0x092749, 0x69d7ff),
    dark("Forest", 0x1c5144, 0x0c2c27, 0x72e5ab),
    dark("Sunset", 0x803f32, 0x401e38, 0xffbc77),
    dark("Rose", 0x71324e, 0x381e38, 0xffa1c5),
    dark("Violet", 0x503880, 0x241b45, 0xc7adff),
    dark("Lagoon", 0x0c565d, 0x122d49, 0x63e9de),
    dark("Glass", 0x264752, 0x122029, 0x75f3fa),
];

const ZOOM: [f32; 3] = [0.85, 1., 1.15];
const CORNER: [f32; 3] = [12., 30., 46.];

impl Settings {
    fn validated(mut self) -> Self {
        if self.language >= crate::i18n::LANGUAGES.len() {
            self.language = 0;
        }
        if self.theme >= THEMES.len() {
            self.theme = 0;
        }
        self.transparency = self.transparency.min(100);
        self.blur = self.blur.min(60);
        self.desktop_corner = self.desktop_corner.min(32);
        self.desktop_icons = self.desktop_icons.clamp(60, 150);
        self.popup_icons = self.popup_icons.clamp(65, 115);
        self.border_color = self.border_color.filter(|&rgb| rgb <= 0xffffff);
        if self.size >= ZOOM.len() {
            self.size = 1;
        }
        if self.radius >= CORNER.len() {
            self.radius = 1;
        }
        self
    }

    pub fn effects_changed(&self, previous: &Self) -> bool {
        self.transparency != previous.transparency
            || (self.translucent() && self.blur != previous.blur)
    }

    pub fn translucent(&self) -> bool {
        self.transparency > 0
    }

    pub fn border(&self, palette: Palette) -> Option<(u32, u8)> {
        self.border_enabled.then_some(match self.border_color {
            Some(rgb) => (rgb, 255),
            None => (palette.ink, if palette.light { 61 } else { 100 }),
        })
    }

    pub fn icon_style(&self) -> IconStyle {
        let p = THEMES.get(self.theme).copied().unwrap_or(THEMES[0]);
        IconStyle {
            top: p.top,
            bottom: p.bottom,
            ink: p.ink,
            radius: ((self.desktop_corner.min(32) as u16 * 256 + 50) / 100) as u8,
            icons: self.desktop_icons.clamp(60, 150),
            transparency: self.transparency.min(100),
            glass: self.translucent(),
        }
    }

    pub fn zoom(&self) -> f32 {
        ZOOM.get(self.size).copied().unwrap_or(ZOOM[1])
    }

    pub fn corner(&self) -> f32 {
        CORNER.get(self.radius).copied().unwrap_or(CORNER[1])
    }

    pub fn palette(&self) -> Palette {
        let mut palette = THEMES.get(self.theme).copied().unwrap_or(THEMES[0]);
        if self.system_accent {
            let mut argb = 0;
            let mut opaque = Default::default();
            if unsafe { DwmGetColorizationColor(&mut argb, &mut opaque) }.is_ok() {
                palette.accent = argb & 0xffffff;
            }
        }
        palette
    }
}

fn path_under(root: &Path, demo: bool) -> PathBuf {
    root.join("local.desknest.desktop").join(if demo {
        "settings-demo.json"
    } else {
        "settings.json"
    })
}

fn path(demo: bool) -> Result<PathBuf, String> {
    let root = std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .ok_or("ไม่พบโฟลเดอร์ LocalAppData")?;
    Ok(path_under(&root, demo))
}

fn read_settings(path: &Path) -> io::Result<Settings> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Settings::default()),
        Err(e) => return Err(e),
    };
    // A damaged preferences file must not prevent the tray from starting.
    const LIMIT: u64 = 64 * 1024;
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > LIMIT {
        return Ok(Settings::default());
    }
    Ok(serde_json::from_slice::<Settings>(&bytes)
        .unwrap_or_default()
        .validated())
}

fn write_settings(path: &Path, settings: &Settings) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let mut temp = NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(&mut temp, &settings.clone().validated())?;
    temp.write_all(b"\n")?;
    temp.flush()?;
    temp.persist(path).map_err(|e| e.error)?;
    Ok(())
}

pub fn load(demo: bool) -> Result<Settings, String> {
    read_settings(&path(demo)?).map_err(|e| format!("อ่านการตั้งค่าไม่ได้ ({e})"))
}

pub fn save(demo: bool, settings: &Settings) -> Result<(), String> {
    write_settings(&path(demo)?, settings).map_err(|e| format!("บันทึกการตั้งค่าไม่ได้ ({e})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_and_popup_dimensions_are_independent_and_persist() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let mut prefs = Settings::default();
        let icon = prefs.icon_style();
        prefs.radius = 0;
        prefs.popup_icons = 115;
        assert_eq!(prefs.icon_style(), icon);
        prefs.desktop_corner = 0;
        prefs.desktop_icons = 150;
        assert_eq!(prefs.icon_style().radius, 0);
        assert_eq!(prefs.corner(), 12.);
        write_settings(&path, &prefs).unwrap();
        assert_eq!(read_settings(&path).unwrap(), prefs);
        prefs.desktop_icons = 0;
        prefs.popup_icons = 255;
        prefs.desktop_corner = 255;
        let valid = prefs.validated();
        assert_eq!(
            (valid.desktop_corner, valid.desktop_icons, valid.popup_icons),
            (32, 60, 115)
        );
    }
    #[test]
    fn popup_border_round_trip_keeps_icon_and_old_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, br#"{"theme":4}"#).unwrap();
        let mut s = read_settings(&path).unwrap();
        assert_eq!(s.border(s.palette()), Some((s.palette().ink, 61)));
        let icon = s.icon_style();
        s.border_color = Some(0xe83279);
        s.border_enabled = false;
        write_settings(&path, &s).unwrap();
        let mut saved = read_settings(&path).unwrap();
        assert_eq!(saved.border(saved.palette()), None);
        saved.border_enabled = true;
        assert_eq!(saved.border(saved.palette()), Some((0xe83279, 255)));
        assert_eq!(saved.icon_style(), icon);
    }

    #[test]
    fn glass_options_preserve_existing_themes_and_bound_slider_values() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        fs::write(&path, br#"{"theme":10}"#).unwrap();
        let mut prefs = read_settings(&path).unwrap();
        assert_eq!(prefs.palette().name, "Lagoon");
        assert!(prefs.translucent());
        assert_eq!((prefs.transparency, prefs.blur), (58, 22));
        prefs.theme = GLASS;
        assert!(prefs.translucent());
        assert_eq!(prefs.palette().name, "Glass");
        for (a, b, expected) in [(0, 0, (0, 0)), (76, 14, (76, 14)), (255, 255, (100, 60))] {
            prefs.transparency = a;
            prefs.blur = b;
            write_settings(&path, &prefs).unwrap();
            let saved = read_settings(&path).unwrap();
            assert_eq!((saved.transparency, saved.blur), expected);
            assert_eq!(saved.translucent(), expected.0 > 0);
        }
    }

    #[test]
    fn absent_damaged_and_partial_settings_use_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        assert_eq!(read_settings(&path).unwrap(), Settings::default());
        assert!(!path.exists());
        fs::write(&path, b"{").unwrap();
        assert_eq!(read_settings(&path).unwrap(), Settings::default());
        fs::write(
            &path,
            br#"{"theme":4,"labels":false,"side":2,"unknown":true}"#,
        )
        .unwrap();
        let settings = read_settings(&path).unwrap();
        assert_eq!(
            settings,
            Settings {
                theme: 4,
                labels: false,
                ..Settings::default()
            }
        );
        assert!(settings.palette().light);
    }

    #[test]
    fn saves_replace_preferences_and_isolate_demo() {
        let dir = tempfile::tempdir().unwrap();
        let real = path_under(dir.path(), false);
        let demo = path_under(dir.path(), true);
        let mut prefs = Settings {
            theme: 8,
            language: 5,
            auto_update: false,
            confirm_drop: true,
            ..Settings::default()
        };
        write_settings(&real, &prefs).unwrap();
        assert_eq!(read_settings(&demo).unwrap(), Settings::default());
        write_settings(&demo, &Settings::default()).unwrap();
        prefs.radius = 2;
        write_settings(&real, &prefs).unwrap();
        assert_eq!(read_settings(&real).unwrap(), prefs);
        assert_eq!(read_settings(&demo).unwrap(), Settings::default());
    }

    #[test]
    fn invalid_options_cannot_index_past_choices() {
        let prefs = Settings {
            size: 3,
            radius: 99,
            theme: usize::MAX,
            language: usize::MAX,
            ..Settings::default()
        };
        assert_eq!(prefs.palette(), THEMES[0]);
        assert_eq!(prefs.zoom(), 1.);
        assert_eq!(prefs.corner(), 30.);
        assert_eq!(prefs.validated(), Settings::default());
    }
}
