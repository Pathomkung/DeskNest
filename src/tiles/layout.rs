use super::{Groups, Point, Reply, Source};
use crate::{files, settings::IconStyle, shortcut};
use image::{imageops::overlay, RgbaImage};
use std::path::PathBuf;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Shape {
    #[default]
    Compact,
    Horizontal,
    Vertical,
    Square,
    Wide,
}
pub(super) const SHAPES: [Shape; 5] = [
    Shape::Compact,
    Shape::Horizontal,
    Shape::Vertical,
    Shape::Square,
    Shape::Wide,
];
impl Shape {
    pub fn extra(self, (x, y): Point) -> Point {
        match self {
            Self::Compact => (0, 0),
            Self::Horizontal => (x, 0),
            Self::Vertical => (0, y),
            Self::Square => (x, y),
            Self::Wide => (3 * x, y),
        }
    }
    pub fn dragged(self, delta: Point, step: Point) -> Self {
        let (x, y) = self.extra(step);
        let wide = 2 * (x + delta.0) >= step.0;
        let tall = 2 * (y + delta.1) >= step.1;
        match (wide, tall) {
            (false, false) => Self::Compact,
            (true, false) => Self::Horizontal,
            (false, true) => Self::Vertical,
            (true, true) if x + delta.0 >= 2 * step.0 => Self::Wide,
            _ => Self::Square,
        }
    }
    fn matrix(self, percent: u8) -> Point {
        if percent > 110 {
            return match self {
                Self::Horizontal => (2, 1),
                Self::Vertical => (1, 2),
                Self::Square => (2, 2),
                Self::Wide if percent <= 130 => (5, 2),
                Self::Wide => (4, 2),
                Self::Compact => (1, 1),
            };
        }
        match self {
            Self::Horizontal => (3, 1),
            Self::Vertical => (1, 3),
            Self::Square => (3, 3),
            Self::Wide => (6, 3),
            Self::Compact => (1, 1),
        }
    }
    // The last cell opens the folder. Its four miniatures are a single target.
    pub(super) fn slots(self, (w, h): Point, percent: u8) -> Vec<(i32, i32, i32)> {
        if self == Self::Compact {
            let n = w.min(h);
            return (0..9)
                .filter_map(|i| shortcut::compact_slot(i, percent))
                .map(|(x, y, s)| {
                    (
                        (w - n) / 2 + x * n / 256,
                        (h - n) / 2 + y * n / 256,
                        s * n / 256,
                    )
                })
                .collect();
        }
        let (cols, rows) = self.matrix(percent);
        let margin = if cols == 1 || rows == 1 { 0.28 } else { 0.48 };
        let unit = (w as f32 / (cols as f32 + margin)).min(h as f32 / (rows as f32 + margin));
        let (base_cols, base_rows) = self.matrix(100);
        let base =
            (w as f32 / (base_cols as f32 + margin)).min(h as f32 / (base_rows as f32 + margin));
        let size = (base * 0.86 * f32::from(percent) / 100.)
            .min(unit * 0.95)
            .round()
            .max(3.) as i32;
        let mut result = Vec::new();
        for i in 0..cols * rows {
            let x = (w as f32 / 2. + (i % cols * 2 + 1 - cols) as f32 * unit / 2.).round() as i32
                - size / 2;
            let y = (h as f32 / 2. + (i / cols * 2 + 1 - rows) as f32 * unit / 2.).round() as i32
                - size / 2;
            if i + 1 == cols * rows {
                let mini = (size * 45 / 100).max(1);
                for j in 0..4 {
                    result.push((x + j % 2 * (size - mini), y + j / 2 * (size - mini), mini));
                }
            } else {
                result.push((x, y, size));
            }
        }
        result
    }
}

#[derive(Default)]
pub(super) struct Contents {
    pub(super) style: IconStyle,
    live_size: Option<u8>,
    icons: Vec<(PathBuf, RgbaImage)>,
    small: Vec<RgbaImage>,
}
impl Contents {
    pub fn icon_percent(&self) -> u8 {
        self.live_size.unwrap_or(self.style.icons)
    }
    // Keep the live slider separate from the asynchronous Shell preview.
    pub fn set_icon_percent(&mut self, percent: u8) -> bool {
        let previous = self.icon_percent();
        self.live_size = (60..=150).contains(&percent).then_some(percent);
        previous != self.icon_percent()
    }
    pub fn refresh(&mut self, g: &Groups, s: &Source, force: bool) -> Reply<bool> {
        let paths: Vec<_> = g
            .ordered_members(s)?
            .into_iter()
            .take(21)
            .map(|e| e.path)
            .collect();
        let style = g.tile_style();
        if !force && style == self.style && self.icons.iter().map(|v| &v.0).eq(&paths) {
            return Ok(false);
        }
        self.style = style;
        self.icons = paths
            .into_iter()
            .map(|path| {
                let icon = if path.is_dir() {
                    shortcut::folder(&path)
                } else {
                    files::cached_icon(&path).unwrap_or_else(|| shortcut::folder(&path))
                };
                (path, icon)
            })
            .collect();
        self.small = self
            .icons
            .iter()
            .map(|(_, img)| {
                if img.width() <= 64 {
                    img.clone()
                } else {
                    shortcut::scaled(img.clone(), 64)
                }
            })
            .collect();
        Ok(true)
    }
    pub fn direct(&self, shape: Shape, size: Point, (u, v): Point) -> Option<PathBuf> {
        if shape == Shape::Compact {
            return None;
        }
        let slots = shape.slots(size, self.icon_percent());
        let i = slots[..slots.len() - 4]
            .iter()
            .position(|&(x, y, n)| (x..x + n).contains(&u) && (y..y + n).contains(&v))?;
        self.icons.get(i).map(|p| p.0.clone())
    }
    pub fn image(&self, shape: Shape, size: Point, preview: &RgbaImage) -> RgbaImage {
        let (w, h) = size;
        if shape == Shape::Compact {
            return shortcut::scaled(preview.clone(), w as u32);
        }
        self.compose((w, h), &shape.slots(size, self.icon_percent()), false)
    }
    pub fn compose(&self, (w, h): Point, slots: &[(i32, i32, i32)], moving: bool) -> RgbaImage {
        let mut img = shortcut::panel(self.style, w as u32, h as u32, false);
        if self.icons.is_empty() {
            static PLUS: std::sync::LazyLock<RgbaImage> = std::sync::LazyLock::new(|| {
                let mut plus = RgbaImage::new(256, 256);
                shortcut::empty_group(&mut plus);
                plus
            });
            let n = w.min(h);
            let plus = image::imageops::resize(
                &*PLUS,
                n as u32,
                n as u32,
                image::imageops::FilterType::Triangle,
            );
            overlay(&mut img, &plus, ((w - n) / 2).into(), ((h - n) / 2).into());
        }
        for (index, ((_, icon), &(x, y, n))) in self.icons.iter().zip(slots).enumerate() {
            if n <= 0 {
                continue;
            }
            let icon = if moving {
                image::imageops::resize(
                    self.small.get(index).unwrap_or(icon),
                    n as u32,
                    n as u32,
                    image::imageops::FilterType::Triangle,
                )
            } else {
                shortcut::scaled(icon.clone(), n as u32)
            };
            overlay(&mut img, &icon, x.into(), y.into());
        }
        img
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wide_tile_live_icon_pixels_and_clicks() {
        let mut content = Contents::default();
        content.style.icons = 100;
        let red = image::Rgba([255, 0, 0, 255]);
        for i in 0..4 {
            content
                .icons
                .push((i.to_string().into(), RgbaImage::from_pixel(64, 64, red)));
        }
        let size = (288, 174);
        let preview = RgbaImage::new(1, 1);
        for (percent, width) in [(60, 23), (100, 38), (150, 57), (100, 38)] {
            assert!(content.set_icon_percent(percent));
            assert!(!content.set_icon_percent(percent));
            let img = content.image(Shape::Wide, size, &preview);
            assert_eq!(img.dimensions(), (288, 174));
            assert_eq!(
                img.pixels().filter(|p| **p == red).count(),
                4 * width * width
            );
            for (i, (x, y, n)) in Shape::Wide
                .slots(size, percent)
                .into_iter()
                .take(4)
                .enumerate()
            {
                let center = (x + n / 2, y + n / 2);
                assert_eq!(
                    content.direct(Shape::Wide, size, center),
                    Some(i.to_string().into())
                );
                assert_eq!(content.direct(Shape::Wide, size, (x - 1, center.1)), None);
            }
        }
    }
    #[test]
    fn resized_slots_fit_all_shapes_and_preserve_direct_launch() {
        let mut content = Contents::default();
        for i in 0..21 {
            content
                .icons
                .push((i.to_string().into(), RgbaImage::new(1, 1)));
        }
        for shape in SHAPES {
            for (side, sx, sy) in [(16, 76, 75), (60, 76, 114), (105, 133, 200)] {
                let (dx, dy) = shape.extra((sx, sy));
                let size = (side + dx, side + dy);
                for percent in [60, 100, 110, 111, 130, 150] {
                    content.style.icons = percent;
                    let slots = shape.slots(size, percent);
                    for (i, &(x, y, n)) in slots.iter().enumerate() {
                        assert!(n > 0 && x >= 0 && y >= 0 && x + n <= size.0 && y + n <= size.1);
                        let direct = shape != Shape::Compact && i + 4 < slots.len();
                        assert_eq!(
                            content.direct(shape, size, (x + n / 2, y + n / 2)),
                            direct.then(|| i.to_string().into())
                        );
                    }
                }
            }
        }
    }
    #[test]
    fn render_expanded_tiles() {
        let mut content = Contents::default();
        let mut sheet = RgbaImage::from_pixel(720, 350, image::Rgba([23, 39, 71, 255]));
        for i in 0..21 {
            let path = PathBuf::from(format!("Folder {i}"));
            content.icons.push((path.clone(), shortcut::folder(&path)));
        }
        for (shape, x, y) in [
            (Shape::Horizontal, 34, 24),
            (Shape::Vertical, 34, 123),
            (Shape::Square, 144, 123),
            (Shape::Wide, 360, 123),
        ] {
            let (dx, dy) = shape.extra((92, 118));
            let img = content.image(shape, (70 + dx, 70 + dy), &RgbaImage::new(1, 1));
            assert_eq!(img.get_pixel(0, 0)[3], 0);
            assert!(img.pixels().any(|p| p[3] == 255));
            overlay(&mut sheet, &img, x, y);
        }
        if std::env::var_os("DESKNEST_LAYOUT_PREVIEW").is_some() {
            sheet.save("target/layout-preview.png").unwrap();
        }
    }
    #[test]
    fn hit_regions_match_large_icons_but_never_launch_miniatures() {
        let mut content = Contents::default();
        for i in 0..21 {
            content
                .icons
                .push((i.to_string().into(), RgbaImage::new(1, 1)));
        }
        for (shape, count) in SHAPES.into_iter().zip([0, 2, 2, 8, 17]) {
            let (dx, dy) = shape.extra((76, 103));
            let size = (48 + dx, 48 + dy);
            assert_eq!(Shape::Compact.dragged((dx, dy), (76, 103)), shape);
            assert_eq!(shape.dragged((-dx, -dy), (76, 103)), Shape::Compact);
            for (i, (x, y, n)) in shape.slots(size, 100).into_iter().enumerate() {
                assert!(x >= 0 && y >= 0 && x + n <= size.0 && y + n <= size.1);
                assert_eq!(
                    content.direct(shape, size, (x + n / 2, y + n / 2)),
                    (i < count).then(|| PathBuf::from(i.to_string()))
                );
            }
        }
    }
}
