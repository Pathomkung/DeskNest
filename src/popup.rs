//! Position a compact group window in the selected monitor's physical work area.

// Keep the original right-first placement for the regression tests.
#[cfg(test)]
fn place(
    area: (i32, i32, u32, u32),
    scale: f64,
    point: Option<(i32, i32)>,
    icon_half_width: i32,
) -> (i32, i32, u32, u32) {
    place_with_side(area, scale, point, icon_half_width, 1)
}

/// Side 0 uses the roomier side, 1 prefers right, and 2 prefers left.
pub fn place_with_side(
    area: (i32, i32, u32, u32),
    scale: f64,
    point: Option<(i32, i32)>,
    icon_half_width: i32,
    side: usize,
) -> (i32, i32, u32, u32) {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let px = |logical: f64| ((logical * scale).round() as u32).max(1);
    let width = px(348.0).min(area.2);
    let height = px(414.0).min(area.3);
    let gap = i64::from(px(12.0));

    // Keep signed monitor origins and unsigned dimensions in the same range.
    let (left, top) = (i64::from(area.0), i64::from(area.1));
    let max_x = left + i64::from(area.2 - width);
    let max_y = top + i64::from(area.3 - height);
    let (w, h) = (i64::from(width), i64::from(height));
    let (x, y) = if let Some((cx, cy)) = point {
        let (cx, cy) = (i64::from(cx), i64::from(cy));
        // The icon size is already in physical pixels. Only scale the gap.
        let offset = i64::from(icon_half_width.max(0)) + gap;
        let room_left = cx - offset - w - left;
        let room_right = max_x - (cx + offset);
        let prefer_left = match side {
            1 => false,
            2 => true,
            _ => room_left > room_right,
        };
        if room_right >= 0 && (!prefer_left || room_left < 0) {
            (cx + offset, cy - h / 2)
        } else if room_left >= 0 {
            (cx - offset - w, cy - h / 2)
        } else {
            // On a narrow screen prefer below, then above. If neither fits,
            // use the side with more room and clamp the window to the screen.
            let below = cy + offset;
            let above = cy - offset - h;
            let overflow_below = (below - max_y).max(0);
            let overflow_above = (top - above).max(0);
            let y = if overflow_below <= overflow_above {
                below
            } else {
                above
            };
            (cx - w / 2, y)
        }
    } else {
        (max_x - gap, max_y - gap)
    };
    (
        x.clamp(left, max_x.min(i32::MAX.into())) as i32,
        y.clamp(top, max_y.min(i32::MAX.into())) as i32,
        width,
        height,
    )
}

#[cfg(test)]
mod tests {
    use super::{place, place_with_side};

    #[test]
    fn side_preference_yields_to_space_at_edges() {
        let at = |x, side| place_with_side((-1920, 0, 1920, 1000), 1., Some((x, 500)), 24, side).0;
        assert_eq!(at(-800, 0), -1184);
        assert_eq!(at(-1100, 0), -1064);
        assert_eq!(at(-960, 0), -924);
        assert_eq!(at(-800, 1), -764);
        assert_eq!(at(-1100, 2), -1484);
        assert_eq!(at(-60, 1), -444);
        assert_eq!(at(-1890, 2), -1854);
        for side in 0..=2 {
            assert_eq!(
                place_with_side((0, 0, 400, 1000), 1., Some((200, 200)), 24, side),
                (26, 236, 348, 414)
            );
        }
    }
    #[test]
    fn desktop_group_on_the_right_opens_to_the_left() {
        let anchor = (1641, 376);
        let (left, top, w, h) = place((0, 0, 1920, 1032), 1.0, Some(anchor), 38);
        assert_eq!(left + w as i32, anchor.0 - 50);
        assert_eq!(top + h as i32 / 2, anchor.1);
    }

    #[test]
    fn prefers_right_then_left_and_clamps_to_work_area() {
        let at = |x, y| place((0, 40, 1920, 1000), 1.0, Some((x, y)), 24);
        assert_eq!(at(300, 500), (336, 293, 348, 414));
        assert_eq!(at(1536, 60), (1572, 40, 348, 414));
        assert_eq!(at(1537, 1020), (1153, 626, 348, 414));
    }

    #[test]
    fn scales_the_window_and_gap_but_not_the_physical_icon() {
        let area = (-2560, -640, 2560, 1440);
        assert_eq!(
            place(area, 1.5, Some((-1550, -10)), 36),
            (-1496, -320, 522, 621)
        );
        assert_eq!(
            place(area, 1.5, Some((-100, 630)), 36),
            (-676, 179, 522, 621)
        );
    }

    #[test]
    fn narrow_monitor_uses_below_or_above_the_icon() {
        let at = |y| place((0, 0, 400, 1000), 1.0, Some((200, y)), 24);
        assert_eq!(at(200), (26, 236, 348, 414));
        assert_eq!(at(800), (26, 350, 348, 414));
    }

    #[test]
    fn tray_opens_in_the_inset_bottom_right_corner() {
        assert_eq!(
            place((-1920, -200, 1920, 1080), 1.25, None, 24),
            (-450, 347, 435, 518)
        );
    }

    #[test]
    fn tiny_work_area_caps_both_dimensions() {
        let area = (-500, 100, 320, 300);
        assert_eq!(place(area, 2.0, Some((-450, 315)), 48), area);
        assert_eq!(place(area, 2.0, None, 48), area);
    }
}
