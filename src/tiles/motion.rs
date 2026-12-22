use super::{Point, Shape};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Frame {
    pub size: Point,
    pub origin: Point,
    pub slots: Vec<(i32, i32, i32)>,
}
impl Frame {
    pub fn new(shape: Shape, size: Point, origin: Point, icons: u8) -> Self {
        Self {
            size,
            origin,
            slots: shape.slots(size, icons),
        }
    }
    // Interpolate each icon independently so it stays square while the panel stretches.
    fn blend(&self, end: &Self, t: f32) -> Self {
        if t >= 1. {
            return end.clone();
        }
        if t <= 0. {
            return self.clone();
        }
        let mix = |a: i32, b: i32| a + ((b - a) as f32 * t).round() as i32;
        let point = |a: Point, b: Point| (mix(a.0, b.0), mix(a.1, b.1));
        let icon = |frame: &Self, i: usize| {
            frame.slots.get(i).copied().unwrap_or_else(|| {
                let &(x, y, n) = frame.slots.last().unwrap();
                (x + n / 2, y + n / 2, 0)
            })
        };
        let slots = (0..self.slots.len().max(end.slots.len()))
            .map(|i| {
                let (x, y, n) = icon(self, i);
                let (u, v, m) = icon(end, i);
                (mix(x, u), mix(y, v), mix(n, m))
            })
            .collect();
        Self {
            size: point(self.size, end.size),
            origin: point(self.origin, end.origin),
            slots,
        }
    }
}

pub(super) struct Motion {
    from: Frame,
    target: Frame,
    shown: Frame,
    start: Instant,
    last: Instant,
    dragging: bool,
}
impl Motion {
    pub fn new(frame: Frame, now: Instant) -> Self {
        Self {
            from: frame.clone(),
            target: frame.clone(),
            shown: frame,
            start: now,
            last: now,
            dragging: true,
        }
    }
    pub fn aim(&mut self, frame: Frame, dragging: bool, now: Instant) {
        if self.target == frame && self.dragging == dragging {
            return;
        }
        self.from = self.shown.clone();
        self.target = frame;
        self.start = if dragging {
            self.last.max(now - Duration::from_millis(12))
        } else {
            now
        };
        self.dragging = dragging;
    }
    pub fn sample(&mut self, now: Instant) -> Option<(Frame, bool)> {
        if now.saturating_duration_since(self.last) < Duration::from_millis(8) {
            return None;
        }
        let elapsed = now.saturating_duration_since(self.start).as_secs_f32();
        let t = (elapsed / if self.dragging { 0.066 } else { 0.155 }).min(1.);
        let done = t >= 1. && !self.dragging;
        let frame = self.from.blend(&self.target, 1. - (1. - t).powi(3));
        if !done && frame == self.shown {
            return None;
        }
        self.last = now;
        self.shown = frame.clone();
        Some((frame, done))
    }
}
#[test]
fn reversal_continues_from_last_frame_and_lands_exactly() {
    let start = Instant::now();
    let at = |ms| start + Duration::from_millis(ms);
    let small = Frame::new(Shape::Compact, (48, 48), (30, 50), 100);
    let large = Frame::new(Shape::Wide, (276, 146), (30, 50), 100);
    let mut motion = Motion::new(small.clone(), start);
    motion.aim(large, true, start);
    let (mid, done) = motion.sample(at(12)).unwrap();
    assert!(!done && mid.size.0 > 48 && mid.size.0 < 276);
    motion.aim(small.clone(), false, at(13));
    assert_eq!(motion.from, mid);
    let (next, _) = motion.sample(at(30)).unwrap();
    assert!(next.size.0 < mid.size.0 && next.size.0 > 48);
    assert_eq!(motion.sample(at(170)), Some((small, true)));
}
