//! Logical controls and motion for the native flyout. No HWND or file I/O here.
use crate::{scene::*, session::Page};
use std::{
    collections::BTreeSet,
    time::{Duration, Instant},
};

pub type Point = (f32, f32);
const SIDE: f32 = 348.0;
const HEIGHT: f32 = 414.;
const EXTRACT_MARGIN: f32 = 12.;
const EXTRACT_HINT: &str = "ปล่อยเพื่อย้ายกลับไปที่ Desktop";
const PER_PAGE: usize = 9;
const SLIDE: f32 = 0.205;
const SHIFT: f32 = 0.155;
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Mode {
    #[default]
    Browse,
    Rename,
    Find,
}
#[derive(Clone, Copy, Debug)]
pub struct Press {
    pub hit: Option<Hit>,
    pub start: Point,
    pub now: Point,
    pub began: Instant,
}
#[derive(Clone, Copy, Debug)]
pub struct Drag {
    pub from: usize,
    pub to: usize,
    pub position: Point,
    offset: Point,
    edge_since: Option<(i32, Instant)>,
}
#[derive(Default)]
pub struct View {
    pub page: Page,
    pub screen: usize,
    pub selected: BTreeSet<usize>,
    pub visible: Vec<usize>,
    pub mode: Mode,
    pub query: String,
    pub busy: bool,
    pub hover: Option<Hit>,
    pub focus: Option<Hit>,
    pub press: Option<Press>,
    pub drag: Option<Drag>,
    pub reduced: bool,
    pub popup_icons: u8,
    pub drag_out_disabled: bool,
    slide: Option<(usize, Instant)>,
    shift: Option<(usize, Instant)>,
    landing: Option<(usize, Point, Instant)>,
    added: Option<Instant>,
    notice: Option<(String, Instant)>,
    pub reorder_to: Option<usize>,
}
fn elapsed(start: Instant, now: Instant, duration: f32) -> f32 {
    (now.saturating_duration_since(start).as_secs_f32() / duration).min(1.)
}
fn ease(t: f32) -> f32 {
    1. - (1. - t).powi(3)
}
fn mix(a: Point, b: Point, t: f32) -> Point {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}
fn outside((x, y): Point) -> bool {
    x < -EXTRACT_MARGIN
        || y < -EXTRACT_MARGIN
        || x > SIDE + EXTRACT_MARGIN
        || y > HEIGHT + EXTRACT_MARGIN
}
fn slot(i: usize, from: usize, to: usize) -> usize {
    if i == from {
        to
    } else if from < i && i <= to {
        i - 1
    } else if to <= i && i < from {
        i + 1
    } else {
        i
    }
}
impl Rect {
    fn contains(&self, (x, y): Point) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}
fn button(hit: Hit, text: &str, x: f32, y: f32, w: f32, h: f32, primary: bool) -> Button {
    Button {
        hit,
        label: crate::i18n::tr(text).to_owned(),
        rect: Rect { x, y, w, h },
        primary,
        disabled: false,
    }
}

impl View {
    pub fn reset(&mut self, page: Page, op: Option<&str>, now: Instant) {
        let editing = self.mode == Mode::Rename && matches!(op, Some("extract" | "reorder"));
        let keep = self.page.kind == page.kind
            && matches!(op, Some("refresh" | "rename" | "extract" | "undo_add"));
        let dest = self.reorder_to.take();
        let screen = if page.added != 0 {
            page.items.len().saturating_sub(page.added) / 9
        } else if op == Some("reorder") {
            dest.map(|n| n / 9).unwrap_or(self.screen)
        } else if keep {
            self.screen
        } else {
            0
        };
        let landing = if op == Some("reorder") {
            self.landing.take()
        } else {
            None
        };
        let reduced = self.reduced;
        *self = Self {
            visible: (0..page.items.len()).collect(),
            added: (page.added > 0 && !reduced).then_some(now),
            page,
            screen,
            mode: if editing { Mode::Rename } else { Mode::Browse },
            reduced,
            drag_out_disabled: self.drag_out_disabled,
            popup_icons: self.popup_icons,
            landing,
            ..Self::default()
        };
        self.screen = self.screen.min(self.pages() - 1);
    }
    pub fn edit(&self) -> bool {
        self.mode != Mode::Browse || self.kind() == "create"
    }
    pub fn kind(&self) -> &str {
        &self.page.kind
    }
    pub fn picking(&self) -> bool {
        matches!(self.kind(), "pick" | "pick_add")
    }
    pub fn forming(&self) -> bool {
        matches!(self.kind(), "add" | "create")
    }
    pub fn browsing(&self) -> bool {
        matches!(self.kind(), "group" | "folder")
    }
    pub fn can_reorder(&self) -> bool {
        self.kind() == "group" && self.mode != Mode::Find && self.query.is_empty()
    }
    fn extracting_at(&self, pt: Point) -> bool {
        !self.drag_out_disabled && self.can_reorder() && outside(pt)
    }
    fn can_pair(&self) -> bool {
        self.kind() == "pick" && self.mode == Mode::Browse && self.query.is_empty()
    }
    pub fn search(&mut self, text: String) {
        // The drag slots are absolute item indices. Never keep a gesture through a filter change.
        self.cancel();
        self.query = text.trim().to_lowercase();
        self.visible = self
            .page
            .items
            .iter()
            .enumerate()
            .filter(|(_, e)| self.query.is_empty() || e.name.to_lowercase().contains(&self.query))
            .map(|(i, _)| i)
            .collect();
        self.screen = 0;
        self.focus = None;
        self.slide = None;
        self.hover = None;
    }
    pub fn pages(&self) -> usize {
        self.visible.len().div_ceil(PER_PAGE).max(1)
    }
    pub fn current(&self) -> &[usize] {
        let from = self.screen * PER_PAGE;
        &self.visible[from..self.visible.len().min(from + PER_PAGE)]
    }
    pub fn icon_indices(&self) -> Vec<usize> {
        let mut ids = self.current().to_vec();
        if let Some(d) = self.drag {
            for i in [
                d.from,
                (self.screen * 9).saturating_sub(1),
                self.screen * 9 + 9,
            ] {
                if i < self.page.items.len() && !ids.contains(&i) {
                    ids.push(i);
                }
            }
        }
        ids
    }
    pub fn go(&mut self, n: usize, now: Instant) -> bool {
        let n = n.min(self.pages() - 1);
        if n == self.screen {
            return false;
        }
        self.slide = (!self.reduced).then_some((self.screen, now));
        self.screen = n;
        self.focus = None;
        self.hover = None;
        true
    }
    pub fn flip(&mut self, dir: i32, now: Instant) -> bool {
        self.go(self.screen.saturating_add_signed(dir as isize), now)
    }
    pub fn toast(&mut self, msg: impl Into<String>) {
        self.notice = Some((msg.into(), Instant::now()));
    }
    pub fn cancel(&mut self) {
        self.press = None;
        self.drag = None;
        self.shift = None;
        self.landing = None;
        self.hover = None;
    }
    pub fn active(&self, now: Instant) -> bool {
        let running = |s: Instant, d: f32| elapsed(s, now, d) < 1.;
        self.slide.is_some_and(|(_, s)| running(s, SLIDE))
            || self.shift.is_some_and(|(_, s)| running(s, SHIFT))
            || self.landing.is_some_and(|(_, _, s)| running(s, 0.17))
            || self.added.is_some_and(|s| running(s, 0.32))
            || self.drag.is_some_and(|d| d.edge_since.is_some())
    }
    pub fn notify_pending(&self) -> bool {
        self.notice.is_some()
    }
    pub fn tick(&mut self, now: Instant) -> bool {
        if self
            .notice
            .as_ref()
            .is_some_and(|(_, s)| now.saturating_duration_since(*s) >= Duration::from_millis(2400))
        {
            self.notice = None;
        }
        let Some((dir, start)) = self.drag.and_then(|d| d.edge_since) else {
            return false;
        };
        if now.saturating_duration_since(start) < Duration::from_millis(410) {
            return false;
        }
        let moved = self.flip(dir, now);
        let reorder = self.can_reorder();
        let end = self.visible.len().saturating_sub(1);
        let first = self.screen * 9;
        if let Some(d) = &mut self.drag {
            d.edge_since = if moved { Some((dir, now)) } else { None };
            if moved && reorder {
                d.to = if dir > 0 { first } else { (first + 8).min(end) };
                self.shift = None;
            }
        }
        moved
    }
    fn compact(&self) -> bool {
        self.forming() || self.picking() || matches!(self.kind(), "library" | "target" | "error")
    }
    fn icon_scale(&self) -> f32 {
        if self.compact() || self.popup_icons == 0 {
            1.
        } else {
            self.popup_icons as f32 / 100.
        }
    }
    fn center(&self, n: usize) -> Point {
        let y = if self.compact() {
            92. + (n % 9 / 3) as f32 * 87.
        } else {
            107. + (n % 9 / 3) as f32 * 102.
        };
        (70. + (n % 3) as f32 * 104., y)
    }
    fn destination(&self, (x, y): Point) -> Option<usize> {
        if !(8.0..340.).contains(&x) || !(48.0..365.).contains(&y) {
            return None;
        }
        let col = ((x - 18.) / 104.).floor().clamp(0., 2.) as usize;
        let row = ((y - 56.) / 102.).floor().clamp(0., 2.) as usize;
        Some((self.screen * 9 + row * 3 + col).min(self.page.items.len().saturating_sub(1)))
    }
    fn pair_target(&self, from: usize, (x, y): Point) -> Option<usize> {
        // Unlike reordering, dropping onto a vacant cell cannot select the last item.
        self.current().iter().copied().find(|&id| {
            let (cx, cy) = self.center(id);
            id != from && (x - cx).abs() <= 47. && (cy - 35. ..cy + 51.).contains(&y)
        })
    }
    pub fn start(&mut self, pt: Point, now: Instant) {
        self.focus = None;
        let hit = self.hit(pt, now);
        self.press = Some(Press {
            hit,
            start: pt,
            now: pt,
            began: now,
        });
        self.hover = hit;
    }
    pub fn motion(&mut self, pt: Point, now: Instant) {
        if let Some(mut press) = self.press {
            press.now = pt;
            self.press = Some(press);
            if let Some(Hit::Item(i)) = press.hit {
                if (self.can_reorder() || self.can_pair())
                    && self.drag.is_none()
                    && (pt.0 - press.start.0).hypot(pt.1 - press.start.1) > 5.
                {
                    let center = self.center(i);
                    self.drag = Some(Drag {
                        from: i,
                        to: i,
                        position: center,
                        offset: (center.0 - press.start.0, center.1 - press.start.1),
                        edge_since: None,
                    });
                    self.hover = None;
                    self.landing = None;
                    self.added = None;
                }
            }
        }
        let dest = if self.can_reorder() {
            self.destination(pt)
        } else {
            None
        };
        let edge_zone = (0.0..SIDE).contains(&pt.0)
            && (48.0..if self.compact() { 320. } else { 365. }).contains(&pt.1);
        let can_next = self.screen + 1 < self.pages();
        if let Some(d) = &mut self.drag {
            d.position = (pt.0 + d.offset.0, pt.1 + d.offset.1);
            let edge = if !edge_zone {
                0
            } else if pt.0 < 17. && self.screen > 0 {
                -1
            } else if pt.0 > 331. && can_next {
                1
            } else {
                0
            };
            if edge == 0 {
                d.edge_since = None;
            } else if d.edge_since.is_none_or(|(dir, _)| dir != edge) {
                d.edge_since = Some((edge, now));
            }
            if let Some(to) = dest.filter(|to| *to != d.to) {
                self.shift = (!self.reduced).then_some((d.to, now));
                d.to = to;
            }
        } else {
            self.hover = self.hit(pt, now);
        }
    }
    pub fn release(&mut self, pt: Point, now: Instant) -> Option<Release> {
        let press = self.press.take()?;
        if let Some(d) = self.drag.take() {
            self.shift = None;
            if self.extracting_at(pt) {
                return Some(Release::Extract(d.from));
            }
            if self.can_pair() {
                if let Some(target) = self.pair_target(d.from, pt) {
                    return Some(Release::Pair(target, d.from));
                }
            }
            if self.can_reorder() && d.from != d.to && self.destination(pt).is_some() {
                self.reorder_to = Some(d.to);
                self.landing = (!self.reduced).then_some((d.to, d.position, now));
                self.drag = Some(Drag {
                    edge_since: None,
                    ..d
                });
                return Some(Release::Reorder(d.from, d.to));
            }
            self.go(d.from / 9, now);
            self.landing = (!self.reduced).then_some((d.from, d.position, now));
            return None;
        }
        let dx = pt.0 - press.start.0;
        if dx.abs() > 48.
            && dx.abs() > 1.4 * (pt.1 - press.start.1).abs()
            && (55.0..350.).contains(&press.start.1)
        {
            return Some(Release::Turn(if dx < 0. { 1 } else { -1 }));
        }
        let hit = self.hit(pt, now)?;
        (Some(hit) == press.hit).then_some(Release::Click(hit))
    }
    pub fn min_selection(&self) -> usize {
        if self.kind() == "pick_add" {
            1
        } else {
            2
        }
    }
    fn controls(&self) -> (Option<Button>, Option<Button>, Vec<Button>) {
        let back =
            self.mode != Mode::Browse || matches!(self.kind(), "folder" | "pick_add" | "pick");
        let left = (back || self.kind() != "group").then(|| {
            button(
                if back { Hit::Back } else { Hit::Close },
                "",
                16.,
                15.,
                34.,
                34.,
                false,
            )
        });
        let right = match self.mode {
            Mode::Rename | Mode::Find => Some(button(Hit::Done, "เสร็จ", 284., 17., 48., 30., true)),
            _ if self.forming() || self.browsing() => None,
            _ => Some(button(Hit::More, "", 298., 15., 34., 34., false)),
        };
        let pair = |a: &str, b: &str| {
            vec![
                button(Hit::First, a, 20., 367., 148., 35., false),
                button(Hit::Second, b, 178., 367., 150., 35., true),
            ]
        };
        let buttons = match self.kind() {
            "library" => pair("สร้างกลุ่มเปล่า", "เลือกไอคอน"),
            "error" => vec![button(Hit::First, "กลุ่มทั้งหมด", 94., 366., 160., 35., true)],
            "create" => pair("ยกเลิก", "สร้างกลุ่ม"),
            "add" => pair("ยกเลิก", "ย้ายเข้ากลุ่ม"),
            "pick" | "pick_add" => {
                let mut text = if self.kind() == "pick_add" {
                    crate::i18n::tr("ถัดไป").to_owned()
                } else {
                    crate::i18n::tr("จัดกลุ่ม").to_owned()
                };
                if !self.selected.is_empty() {
                    text.push_str(&format!(" ({})", self.selected.len()));
                }
                let mut b = button(Hit::Second, &text, 94., 367., 160., 35., true);
                b.disabled = self.selected.len() < self.min_selection();
                vec![b]
            }
            "group" if self.page.items.is_empty() && !self.edit() => {
                vec![button(Hit::First, "เพิ่มรายการ", 90., 218., 168., 38., true)]
            }
            "group" if self.page.added > 0 && !self.edit() => {
                vec![button(Hit::Undo, "เลิกทำ", 252., 378., 82., 28., false)]
            }
            _ => vec![],
        };
        (left, right, buttons)
    }
    fn message(&self) -> String {
        if self.visible.is_empty() {
            if !self.query.is_empty() {
                return "ไม่พบรายการที่ค้นหา".into();
            }
            if self.page.message.is_empty() && self.kind() == "folder" {
                return "โฟลเดอร์นี้ว่างอยู่".into();
            }
        }
        self.page.message.clone()
    }
    pub fn hit(&self, pt: Point, now: Instant) -> Option<Hit> {
        let (left, right, buttons) = self.controls();
        for b in left.iter().chain(&right).chain(&buttons) {
            if !b.disabled && b.rect.contains(pt) {
                return Some(b.hit);
            }
        }
        let (x, y) = pt;
        if self.edit() && (x - 262.).hypot(y - 32.) <= 14. {
            return Some(Hit::Clear);
        }
        if self.kind() == "group"
            && !self.edit()
            && (54.0..292.).contains(&x)
            && (10.0..55.).contains(&y)
        {
            return Some(Hit::Title);
        }
        let dots_y = if self.compact() { 333. } else { 392. };
        if (y - dots_y).abs() <= 13. && self.pages() > 1 {
            let count = self.pages().min(7);
            let start = self
                .screen
                .saturating_sub(count / 2)
                .min(self.pages() - count);
            let local = ((x - 174.) / 16. + (count - 1) as f32 / 2.).round();
            if local >= 0. && local < count as f32 {
                return Some(Hit::Dot(start + local as usize));
            }
        }
        if self.forming()
            || self
                .slide
                .is_some_and(|(_, s)| elapsed(s, now, SLIDE) < 0.75)
        {
            return None;
        }
        for (pos, &index) in self.current().iter().enumerate() {
            let (a, b) = self.center(pos);
            if self.mode == Mode::Rename
                && (x - a + 28. * self.icon_scale()).hypot(y - b + 27. * self.icon_scale()) <= 14.
            {
                return Some(Hit::Remove(index));
            }
            if (x - a).abs() <= 47.
                && y >= b - (35. * self.icon_scale()).max(35.)
                && y < b + if self.compact() { 51. } else { 60. }
            {
                return Some(Hit::Item(index));
            }
        }
        None
    }
    pub fn cycle_focus(&mut self, reverse: bool) {
        let (left, right, buttons) = self.controls();
        let mut order: Vec<_> = left.into_iter().map(|b| b.hit).collect();
        if self.kind() == "group" && !self.edit() {
            order.push(Hit::Title);
        }
        if let Some(right) = right {
            order.push(right.hit);
        }
        if !self.forming() {
            for &i in self.current() {
                order.push(Hit::Item(i));
                if self.mode == Mode::Rename {
                    order.push(Hit::Remove(i));
                }
            }
        }
        order.extend(buttons.into_iter().filter(|b| !b.disabled).map(|b| b.hit));
        let len = order.len();
        if len == 0 {
            self.focus = None;
            return;
        }
        let current = order.iter().position(|&v| Some(v) == self.focus);
        let next = match (current, reverse) {
            (Some(i), true) => (i + len - 1) % len,
            (Some(i), false) => (i + 1) % len,
            (None, true) => len - 1,
            (None, false) => 0,
        };
        self.focus = Some(order[next]);
    }
    pub fn scene(&self, now: Instant) -> Scene {
        let (left, right, buttons) = self.controls();
        let drag = self.drag;
        let mut tiles = Vec::with_capacity(20);
        let slide = self
            .slide
            .map(|(old, start)| (old, ease(elapsed(start, now, SLIDE))))
            .filter(|(_, v)| *v < 1.);
        let width = SIDE;
        let coord = |i: usize| {
            let mut pt = self.center(i);
            let page = i / 9;
            let dir = slide
                .map(|(old, _)| if old > self.screen { -1. } else { 1. })
                .unwrap_or(1.);
            pt.0 += match slide {
                Some((_, progress)) if page == self.screen => width * dir * (1. - progress),
                Some((old, progress)) if page == old => -width * dir * progress,
                _ => width * (page as f32 - self.screen as f32),
            };
            pt
        };
        let mut slots = Vec::with_capacity(24);
        for page in [Some(self.screen), slide.map(|s| s.0)]
            .into_iter()
            .flatten()
        {
            let range = if drag.is_some() {
                (page * 9).saturating_sub(1)..(page * 9 + 10).min(self.visible.len())
            } else {
                page * 9..(page * 9 + 9).min(self.visible.len())
            };
            slots.extend(range);
        }
        if let Some(d) = drag {
            slots.push(d.from);
        }
        slots.sort_unstable();
        slots.dedup();
        for n in slots {
            let Some(&index) = self.visible.get(n) else {
                continue;
            };
            let entry = &self.page.items[index];
            let dragging = drag.is_some_and(|d| d.from == index);
            let mut opacity = 1.;
            let mut scale = if self.compact() { 0.84 } else { 1. };
            let mut pos = if let Some(d) = drag {
                if dragging {
                    if self.can_pair() {
                        // Keep the destination ring visible even at exact overlap.
                        opacity = 0.74;
                    } else {
                        scale = 1.09;
                    }
                    d.position
                } else {
                    let end = coord(slot(n, d.from, d.to));
                    if let Some((previous, start)) = self.shift {
                        mix(
                            coord(slot(n, d.from, previous)),
                            end,
                            ease(elapsed(start, now, SHIFT)),
                        )
                    } else {
                        end
                    }
                }
            } else {
                coord(n)
            };
            if !dragging && drag.is_none() {
                if let Some((_, from, time)) = self.landing.filter(|(i, _, _)| *i == index) {
                    let t = ease(elapsed(time, now, 0.17));
                    pos = mix(from, coord(n), t);
                    if self.can_pair() {
                        opacity = 0.74 + 0.26 * t;
                    } else {
                        scale += 0.09 * (1. - t);
                    }
                }
                if let Some(start) = self.added {
                    let first = self.page.items.len().saturating_sub(self.page.added);
                    if index >= first {
                        let t = elapsed(
                            start + Duration::from_millis(((index - first) % 9) as u64 * 12),
                            now,
                            0.19,
                        );
                        scale *=
                            1. - 0.20 * (1. - ease(t)) + 0.04 * (t * std::f32::consts::PI).sin();
                        opacity = 0.4 + 0.6 * ease(t);
                    }
                }
            }
            if !dragging && !(-55.0..403.).contains(&pos.0) {
                continue;
            }
            tiles.push(Tile {
                index,
                name: entry.name.clone(),
                folder: entry.is_dir && self.kind() != "library",
                selected: self.selected.contains(&index),
                dragging,
                x: pos.0,
                y: pos.1,
                scale,
                icon_scale: self.icon_scale(),
                opacity,
            });
        }
        let pointer = drag.zip(self.press).map(|(d, p)| (d.from, p.now));
        let extracting = pointer.is_some_and(|(_, pt)| self.extracting_at(pt));
        let pair = pointer
            .filter(|_| self.can_pair())
            .and_then(|(from, pt)| self.pair_target(from, pt))
            .map(Hit::Item);
        let toast = if extracting {
            EXTRACT_HINT.to_owned()
        } else {
            self.notice
                .as_ref()
                .map(|(s, _)| s.clone())
                .unwrap_or_default()
        };
        Scene {
            title: if matches!(self.kind(), "library" | "pick" | "target") {
                crate::i18n::tr(&self.page.title).to_owned()
            } else {
                self.page.title.clone()
            },
            left,
            right,
            editing: self.mode == Mode::Rename,
            show_input: self.edit(),
            tiles,
            screen: self.screen,
            pages: self.pages(),
            demo: self.page.demo,
            message: crate::i18n::tr(&self.message()).to_owned(),
            buttons,
            hover: self.hover,
            focus: pair.or(self.focus),
            busy: self.busy,
            toast: crate::i18n::tr(&toast).to_owned(),
            gap: drag
                .filter(|_| self.can_reorder() && !extracting)
                .map(|d| coord(d.to)),
        }
    }
}
#[derive(Debug, PartialEq)]
pub enum Release {
    Click(Hit),
    Turn(i32),
    Reorder(usize, usize),
    Extract(usize),
    Pair(usize, usize),
}

#[cfg(test)]
mod tests {
    use super::*;
    fn panel(count: usize) -> View {
        let items = (0..count)
            .map(|i| crate::files::Entry {
                name: format!("item{i}"),
                path: format!("item{i}").into(),
                is_dir: true,
                missing: false,
                ext: String::new(),
            })
            .collect();
        let mut v = View::default();
        v.reset(
            Page {
                kind: "group".into(),
                items,
                ..Default::default()
            },
            None,
            Instant::now(),
        );
        v
    }
    #[test]
    fn popup_icon_size_survives_open_refresh_and_reorder() {
        for pct in [65, 100, 115] {
            let mut v = View {
                popup_icons: pct,
                ..Default::default()
            };
            for op in [None, Some("refresh"), Some("reorder"), None] {
                let now = Instant::now();
                v.reset(panel(2).page, op, now);
                let scene = v.scene(now);
                assert_eq!(scene.tiles.len(), 2);
                assert!(scene
                    .tiles
                    .iter()
                    .all(|t| t.icon_scale == f32::from(pct) / 100.));
            }
        }
    }
    #[test]
    fn popup_icon_size_tracks_edit_hit_area() {
        let mut v = panel(2);
        v.mode = Mode::Rename;
        for pct in [65, 100, 115] {
            v.popup_icons = pct;
            let k = f32::from(pct) / 100.;
            let now = Instant::now();
            assert_eq!(v.scene(now).tiles[0].icon_scale, k);
            assert_eq!(
                v.hit((70. - 28. * k, 107. - 27. * k), now),
                Some(Hit::Remove(0))
            );
        }
    }
    #[test]
    fn group_header_has_no_hidden_buttons_or_focus_stops() {
        let mut v = panel(2);
        let now = Instant::now();
        let scene = v.scene(now);
        assert!(scene.left.is_none() && scene.right.is_none());
        for x in [33., 315.] {
            assert_eq!(v.hit((x, 32.), now), None);
        }
        v.cycle_focus(false);
        assert_eq!(v.focus, Some(Hit::Title));
        v.cycle_focus(false);
        assert_eq!(v.focus, Some(Hit::Item(0)));
        v.mode = Mode::Rename;
        assert_eq!(v.hit((33., 32.), now), Some(Hit::Back));
        assert_eq!(v.hit((307., 32.), now), Some(Hit::Done));
    }
    #[test]
    fn opening_shows_items_immediately_without_cpu_animation() {
        let v = panel(9);
        let now = Instant::now();
        assert_eq!(v.scene(now).tiles.len(), 9);
        assert!(!v.active(now));
    }
    #[test]
    fn drag_previews_order_and_releases_once() {
        let now = Instant::now();
        let mut v = panel(9);
        v.start((70., 107.), now);
        v.motion((278., 209.), now);
        let frame = v.scene(now + Duration::from_millis(300));
        assert_eq!(frame.gap, Some((278., 209.)));
        assert_eq!(frame.tiles.iter().find(|t| t.index == 1).unwrap().x, 70.);
        assert_eq!(v.release((278., 209.), now), Some(Release::Reorder(0, 5)));
        assert!(v.release((278., 209.), now).is_none());
    }
    #[test]
    fn edge_turn_and_undo_target() {
        let mut v = panel(12);
        let now = Instant::now();
        v.start((70., 107.), now);
        v.motion((335., 205.), now);
        assert!(v.tick(now + Duration::from_millis(450)));
        assert_eq!(v.screen, 1);
        v.motion((174., 107.), now);
        assert_eq!(v.release((174., 107.), now), Some(Release::Reorder(0, 10)));
        v.cancel();
        let mut p = v.page.clone();
        p.added = 1;
        v.reset(p, Some("add"), now);
        assert_eq!(v.screen, 1);
        assert_eq!(v.hit((284., 390.), now), Some(Hit::Undo));
    }
    #[test]
    fn search_returns_original_item_indices_and_disables_drag() {
        let mut v = panel(13);
        v.search("Item11".into());
        let now = Instant::now();
        assert_eq!(v.current(), [11]);
        assert!(!v.can_reorder());
        assert_eq!(v.hit((70., 107.), now), Some(Hit::Item(11)));
        v.search("missing".into());
        assert!(v.scene(now).tiles.is_empty());
    }
    #[test]
    fn single_click_does_not_extract_and_cancellation_does_not_drop() {
        let mut v = panel(2);
        v.mode = Mode::Rename;
        let now = Instant::now();
        v.start((42., 80.), now);
        assert_eq!(
            v.release((42., 80.), now),
            Some(Release::Click(Hit::Remove(0)))
        );
        v.start((70., 107.), now);
        v.motion((174., 107.), now);
        v.cancel();
        assert_eq!(v.release((174., 107.), now), None);
    }
    #[test]
    fn disabling_drag_out_preserves_reorder_and_the_remove_button() {
        let now = Instant::now();
        let mut v = panel(3);
        v.drag_out_disabled = true;
        v.reset(v.page.clone(), Some("refresh"), now);
        v.start((70., 107.), now);
        v.motion((174., 107.), now);
        v.motion((390., 107.), now);
        assert!(v.scene(now).toast.is_empty());
        assert_eq!(v.release((390., 107.), now), None);
        assert!(v.drag.is_none());
        let settled = now + Duration::from_millis(300);
        assert_eq!(v.scene(settled).tiles[0].x, 70.);
        v.start((70., 107.), settled);
        v.motion((174., 107.), settled);
        assert_eq!(
            v.release((174., 107.), settled),
            Some(Release::Reorder(0, 1))
        );
        v.reset(v.page.clone(), Some("reorder"), settled);
        v.mode = Mode::Rename;
        assert!(v.drag_out_disabled);
        assert_eq!(v.hit((42., 80.), settled), Some(Hit::Remove(0)));
    }
    #[test]
    fn leaving_the_popup_cancels_edge_paging_and_extracts_once() {
        let now = Instant::now();
        for point in [(-13., 107.), (361., 107.), (100., -13.), (100., 427.)] {
            let mut v = panel(15);
            v.start((174., 107.), now);
            v.motion((336., 107.), now);
            v.motion(point, now);
            assert!(!v.tick(now + Duration::from_secs(1)));
            assert_eq!(v.screen, 0);
            assert_eq!(v.scene(now).toast, EXTRACT_HINT);
            assert_eq!(v.release(point, now), Some(Release::Extract(1)));
            assert_eq!(v.release(point, now), None);
            assert!(v.scene(now).toast.is_empty());
        }
    }
    #[test]
    fn returning_from_desktop_clears_hint_and_resumes_reorder() {
        let now = Instant::now();
        let mut v = panel(3);
        v.start((70., 107.), now);
        v.motion((361., 107.), now);
        v.motion((360., 107.), now);
        assert!(v.scene(now).toast.is_empty());
        v.motion((174., 107.), now);
        assert_eq!(v.release((174., 107.), now), Some(Release::Reorder(0, 1)));
    }
    #[test]
    fn picking_highlights_a_stationary_target_and_pairs_destination_first() {
        let now = Instant::now();
        let mut v = panel(12);
        v.page.kind = "pick".into();
        v.start((70., 92.), now);
        v.motion((174., 92.), now);
        let frame = v.scene(now);
        assert_eq!(frame.focus, Some(Hit::Item(1)));
        assert_eq!(frame.gap, None);
        assert_eq!(frame.tiles.iter().find(|t| t.index == 1).unwrap().x, 174.);
        v.motion((335., 92.), now);
        assert!(v.tick(now + Duration::from_secs(1)));
        v.motion((174., 92.), now);
        assert_eq!(v.release((174., 92.), now), Some(Release::Pair(10, 0)));
    }
    #[test]
    fn picking_does_not_pair_on_empty_cells_or_extract_or_drag_while_filtered() {
        let now = Instant::now();
        let mut v = panel(2);
        v.page.kind = "pick".into();
        for point in [(278., 92.), (370., 92.)] {
            v.start((70., 92.), now);
            v.motion(point, now);
            assert!(v.scene(now).toast.is_empty());
            assert_eq!(v.release(point, now), None);
        }
        v.start((70., 92.), now);
        v.motion((174., 92.), now);
        v.search("item1".into());
        assert!(v.drag.is_none());
        assert_eq!(v.release((174., 92.), now), None);
        v.start((70., 92.), now);
        v.motion((174., 92.), now);
        assert!(v.drag.is_none());
        v.cancel();
        v.search(String::new());
        v.page.kind = "pick_add".into();
        v.start((70., 92.), now);
        v.motion((174., 92.), now);
        assert!(v.drag.is_none());
    }
}
