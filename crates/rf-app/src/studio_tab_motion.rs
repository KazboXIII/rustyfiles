//! Paint-only transitions for the horizontal Studio strip. Keys follow views
//! across reordering, never slots. Opening a tab moves the + immediately.
use std::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    Tab(u64),
    Plus,
}

// At 30 fps the new underline settles in about three frames, the previous
// one disappears in five to six, and the blue tint lasts about nine.
const IN_MS: f32 = 110.;
const OUT_MS: f32 = 180.;
const PULSE_MS: f32 = 300.;

fn progress(start: Instant, now: Instant, ms: f32) -> f32 {
    (now.saturating_duration_since(start).as_secs_f32() * 1000. / ms).min(1.)
}

#[derive(Default)]
struct Fade {
    on: bool,
    start: Option<(Instant, f32)>,
}

impl Fade {
    fn set(&mut self, on: bool, now: Instant) {
        if self.on != on {
            self.start = Some((now, self.value(now)));
            self.on = on;
        }
    }

    fn value(&self, now: Instant) -> f32 {
        let end = if self.on { 1. } else { 0. };
        let Some((start, from)) = self.start else { return end };
        let t = progress(start, now, if self.on { IN_MS } else { OUT_MS });
        from + (end - from) * t * t * (3. - 2. * t)
    }
}

struct Track {
    target: Target,
    selection: Fade,
    hover: Fade,
    press: Option<Instant>,
}

#[derive(Default)]
pub(crate) struct Paint {
    pub selection: f32,
    pub hover: f32,
    pub pulse: f32,
}

#[derive(Default)]
pub(crate) struct Strip {
    active: Option<u64>,
    tracks: Vec<Track>,
}

impl Strip {
    fn track(&mut self, target: Target) -> &mut Track {
        if let Some(i) = self.tracks.iter().position(|t| t.target == target) {
            return &mut self.tracks[i];
        }
        self.tracks.push(Track { target, selection: Fade::default(), hover: Fade::default(), press: None });
        self.tracks.last_mut().unwrap()
    }

    pub fn hover(&mut self, target: Target, on: bool, now: Instant) {
        // A tab closed under the pointer may never receive a leave event.
        if on {
            for track in &mut self.tracks {
                if track.target != target { track.hover.set(false, now); }
            }
        }
        self.track(target).hover.set(on, now);
    }

    pub fn press(&mut self, target: Target, now: Instant) {
        let track = self.track(target);
        track.press = Some(now);
        if target == Target::Plus {
            // The pointer stays behind when the button moves to its new position.
            track.hover = Fade::default();
        }
    }

    /// Called once per frame. A settled strip never requests another one.
    pub fn frame(&mut self, active: u64, now: Instant, animate: bool) -> bool {
        if !animate {
            self.tracks.clear();
            self.active = None;
            return false;
        }
        if self.active != Some(active) {
            if let Some(old) = self.active {
                let old = self.track(Target::Tab(old));
                old.selection.set(false, now);
                old.press = None;
                self.track(Target::Tab(active)).selection.set(true, now);
            } else {
                self.track(Target::Tab(active)).selection.on = true;
            }
            self.active = Some(active);
        }
        let mut running = false;
        self.tracks.retain_mut(|track| {
            for fade in [&mut track.selection, &mut track.hover] {
                let ms = if fade.on { IN_MS } else { OUT_MS };
                if fade.start.is_some_and(|(start, _)| progress(start, now, ms) >= 1.) {
                    fade.start = None;
                }
            }
            track.press = track.press.filter(|&start| progress(start, now, PULSE_MS) < 1.);
            let moving = track.selection.start.is_some() || track.hover.start.is_some() || track.press.is_some();
            running |= moving;
            moving || track.selection.on || track.hover.on
        });
        running
    }

    pub fn paint(&self, target: Target, now: Instant) -> Paint {
        let Some(track) = self.tracks.iter().find(|t| t.target == target) else { return Paint::default() };
        Paint {
            selection: track.selection.value(now),
            hover: track.hover.value(now),
            pulse: track.press.map_or(0., |start| (1. - progress(start, now, PULSE_MS)).powi(2)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Strip, Target::{Plus, Tab}};
    use std::time::{Duration, Instant};

    #[test]
    fn press_settles_after_the_underline_and_old_fill_fade() {
        let mut strip = Strip::default();
        let t = Instant::now();
        assert!(!strip.frame(1, t, true));
        assert_eq!(strip.paint(Tab(1), t).selection, 1.);
        strip.press(Tab(2), t);
        assert!(strip.frame(2, t, true));
        assert_eq!(strip.paint(Tab(2), t).pulse, 1.);
        assert_eq!(strip.paint(Tab(2), t).selection, 0.);
        let mid = t + Duration::from_millis(110);
        assert!(strip.frame(2, mid, true));
        assert_eq!(strip.paint(Tab(2), mid).selection, 1.);
        assert!((0.2..0.5).contains(&strip.paint(Tab(1), mid).selection));
        let tail = t + Duration::from_millis(190);
        assert!(strip.frame(2, tail, true));
        assert_eq!(strip.paint(Tab(1), tail).selection, 0.);
        assert!(strip.paint(Tab(2), tail).pulse > 0.);
        let end = t + Duration::from_millis(300);
        assert!(!strip.frame(2, end, true));
        assert_eq!(strip.paint(Tab(2), end).pulse, 0.);
        assert_eq!(strip.tracks.len(), 1);
    }

    #[test]
    fn new_tab_is_selected_without_borrowing_the_plus_pulse() {
        let mut strip = Strip::default();
        let t = Instant::now();
        strip.frame(1, t, true);
        strip.hover(Plus, true, t);
        strip.press(Plus, t);
        assert!(strip.frame(2, t, true));
        assert_eq!(strip.paint(Plus, t).pulse, 1.);
        assert_eq!(strip.paint(Tab(2), t).pulse, 0.);
        let end = t + Duration::from_millis(310);
        assert!(!strip.frame(2, end, true));
        assert_eq!(strip.paint(Plus, end).hover, 0.);
        assert_eq!(strip.paint(Tab(2), end).selection, 1.);
    }

    #[test]
    fn reversing_a_switch_starts_at_the_current_fill() {
        let mut strip = Strip::default();
        let t = Instant::now();
        strip.frame(1, t, true);
        strip.frame(2, t, true);
        let mid = t + Duration::from_millis(45);
        let before = strip.paint(Tab(1), mid).selection;
        assert!(before > 0. && before < 1.);
        assert!(strip.frame(1, mid, true));
        assert_eq!(strip.paint(Tab(1), mid).selection, before);
        assert!(!strip.frame(1, mid + Duration::from_millis(200), true));
    }

    #[test]
    fn reduced_motion_cancels_pending_frames_and_hover_sleeps_at_rest() {
        let mut strip = Strip::default();
        let t = Instant::now();
        strip.frame(1, t, true);
        strip.hover(Tab(2), true, t);
        assert!(strip.frame(1, t, true));
        let rest = t + Duration::from_millis(200);
        assert!(!strip.frame(1, rest, true));
        assert_eq!(strip.paint(Tab(2), rest).hover, 1.);
        strip.press(Tab(2), rest);
        assert!(!strip.frame(2, rest, false));
        assert!(strip.tracks.is_empty());
        assert!(!strip.frame(2, rest, true));
        assert_eq!(strip.paint(Tab(2), rest).selection, 1.);
    }
}
