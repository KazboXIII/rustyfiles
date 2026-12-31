//! One pointer and one selection transition per surface, independent of the row count.
use std::time::Instant;

// The 30 fps reference settles over roughly three frames of hover, five of
// selection, and nine of press. Use elapsed time on high refresh displays.
const HOVER_MS: f32 = 105.;
const SELECT_MS: f32 = 155.;
const PRESS_MS: f32 = 285.;

#[derive(Clone, Copy)]
struct Edge {
    key: u64,
    from: f32,
    at: Instant,
}

impl Edge {
    fn remaining(self, now: Instant, ms: f32) -> f32 {
        let t = (now.saturating_duration_since(self.at).as_secs_f32() * 1000. / ms).min(1.);
        (1. - t) * (1. - t)
    }
}

#[derive(Default)]
pub(crate) struct Fade {
    incoming: Option<Edge>,
    outgoing: Option<Edge>,
}

impl Fade {
    fn amount(&self, key: u64, now: Instant, ms: f32) -> f32 {
        if let Some(e) = self.incoming.filter(|e| e.key == key) {
            1. - (1. - e.from) * e.remaining(now, ms)
        } else if let Some(e) = self.outgoing.filter(|e| e.key == key) {
            e.from * e.remaining(now, ms)
        } else {
            0.
        }
    }

    fn change(&mut self, to: Option<u64>, now: Instant, ms: f32, animate: bool) {
        if !animate {
            self.incoming = to.map(|key| Edge { key, from: 1., at: now });
            self.outgoing = None;
        } else if self.incoming.map(|e| e.key) != to {
            // Enter and leave can arrive in either order. Reverse from the current shade.
            let arriving = to.map(|key| Edge { key, from: self.amount(key, now, ms), at: now });
            if let Some(old) = self.incoming {
                self.outgoing = Some(Edge { from: self.amount(old.key, now, ms), at: now, ..old });
            }
            self.incoming = arriving;
        }
    }

    fn moving(&self, now: Instant, ms: f32) -> bool {
        self.incoming.is_some_and(|e| e.from < 1. && e.remaining(now, ms) > 0.)
            || self.outgoing.is_some_and(|e| e.from > 0. && e.remaining(now, ms) > 0.)
    }

    pub(crate) fn select(&mut self, key: u64, now: Instant, animate: bool) -> bool {
        self.change(Some(key), now, SELECT_MS, animate && self.incoming.is_some());
        self.moving(now, SELECT_MS)
    }

    pub(crate) fn selection(&self, key: u64, now: Instant) -> f32 {
        self.amount(key, now, SELECT_MS)
    }
}

#[derive(Default)]
pub(crate) struct Pointer {
    hover: Fade,
    press: Option<Edge>,
}

impl Pointer {
    pub(crate) fn hovered(&self) -> Option<u64> { self.hover.incoming.map(|e| e.key) }

    pub(crate) fn hover(&mut self, key: u64, on: bool, now: Instant) {
        if on || self.hovered() == Some(key) {
            self.hover.change(on.then_some(key), now, HOVER_MS, true);
        }
    }

    pub(crate) fn press(&mut self, key: u64, now: Instant) {
        self.press = Some(Edge { key, at: now, from: 1. });
    }

    pub(crate) fn frame(&mut self, now: Instant, animate: bool) -> bool {
        if !animate {
            // GPUI's static hover style takes over. A mouse leave during this
            // period must not leave a stale highlight when motion resumes.
            *self = Self::default();
            return false;
        }
        self.hover.moving(now, HOVER_MS) || self.press.is_some_and(|e| e.remaining(now, PRESS_MS) > 0.)
    }

    pub(crate) fn levels(&self, key: u64, now: Instant) -> (f32, f32) {
        let press = self.press.filter(|e| e.key == key).map_or(0., |e| e.remaining(now, PRESS_MS));
        (self.hover.amount(key, now, HOVER_MS), press)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn first_selection_is_steady_and_navigation_crossfades_only_two_rows() {
        let mut fade = Fade::default();
        let now = Instant::now();
        assert!(!fade.select(7, now, true));
        assert_eq!(fade.selection(7, now), 1.);
        assert!(fade.select(8, now, true));
        let mid = now + Duration::from_millis(65);
        assert!(fade.select(8, mid, true));
        assert!(fade.selection(7, mid) > 0. && fade.selection(8, mid) > 0.);
        assert_eq!(fade.selection(9, mid), 0.);
        assert!(!fade.select(8, now + Duration::from_millis(160), true));
    }

    #[test]
    fn late_leave_and_reversal_do_not_flash_or_cancel_the_new_hover() {
        let mut p = Pointer::default();
        let now = Instant::now();
        p.hover(1, true, now);
        let mid = now + Duration::from_millis(45);
        let level = p.levels(1, mid).0;
        p.hover(2, true, mid);
        p.hover(1, false, mid);
        assert_eq!(p.hovered(), Some(2));
        assert_eq!(p.levels(1, mid).0, level);
        p.hover(1, true, mid);
        assert!((p.levels(1, mid).0 - level).abs() < 0.001);
        assert!(!p.frame(mid + Duration::from_millis(110), true));
    }

    #[test]
    fn reference_press_outlasts_hover_then_stops_requesting_frames() {
        let mut p = Pointer::default();
        let now = Instant::now();
        let at = |n: u64| now + Duration::from_secs_f64(n as f64 / 30.);
        p.hover(2, true, now);
        p.press(2, now);
        assert!(p.levels(2, at(1)).0 > 0.45);
        assert!(p.levels(2, at(3)).0 > 0.99);
        assert!(p.frame(at(5), true));
        assert!(p.levels(2, at(5)).1 < 0.2);
        assert!(!p.frame(at(9), true));
        assert_eq!(p.levels(2, at(9)), (1., 0.));
    }

    #[test]
    fn press_finishes_without_a_release_and_reduced_motion_settles_immediately() {
        let mut p = Pointer::default();
        let now = Instant::now();
        p.press(3, now);
        assert_eq!(p.levels(3, now).1, 1.);
        assert_eq!(p.levels(4, now).1, 0.);
        assert!(!p.frame(now + Duration::from_millis(300), true));
        p.hover(3, true, now);
        assert!(!p.frame(now, false));
        assert_eq!(p.levels(3, now), (0., 0.));
        assert!(!p.frame(now, true));
        let mut selection = Fade::default();
        selection.select(1, now, true);
        selection.select(2, now, true);
        assert!(!selection.select(2, now, false));
        assert_eq!(selection.selection(2, now), 1.);
        assert_eq!(selection.selection(1, now), 0.);
    }
}
