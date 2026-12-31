//! Widths are logical pixels, after subtracting the vertical tab strip.
#[derive(Clone, Copy, Debug)]
pub struct StudioLayout {
    pub button: f32,
    pub gap: f32,
    pub pad: f32,
    pub new_label: bool,
    pub left: usize,
    pub right: usize,
    pub settings: bool,
}

impl StudioLayout {
    pub const NEW_WIDTH: f32 = 82.;

    // Every fixed control has one gap towards the address field. The four
    // navigation controls and the final More button never overflow.
    fn fixed_width(self) -> f32 {
        let slots = 5 + self.left + self.right + usize::from(self.settings);
        2. * self.pad + slots as f32 * (self.button + self.gap)
            + if self.new_label { Self::NEW_WIDTH - self.button } else { 0. }
    }

    pub fn fit(width: f32, picker: bool, commands: bool, settings: bool) -> Self {
        // Increase spacing only when all controls still fit at the new density.
        let (button, gap, pad) = if width >= 948. { (32., 8., 14.) }
            else if width >= 800. { (30., 4., 8.) }
            else { (26., 2., 4.) };
        let mut bar = Self { button, gap, pad, left: 0, right: 1, settings: false, new_label: false };
        // Search stays visible. Add View and Inspector before file commands,
        // keeping enough space to enter a path even at the smallest snap size.
        let reserve = if width >= 948. { 190. } else if width >= 800. { 154. } else { 132. };
        let fits = |candidate: Self| candidate.fixed_width() + reserve <= width;
        for right in [2, 3] {
            if fits(Self { right, ..bar }) { bar.right = right; }
        }
        bar.settings = settings && fits(Self { settings: true, ..bar });
        if commands {
            // New, clipboard as a group, rename/delete, terminal/split.
            for left in [1, 4, 6, 8] {
                if picker && left > 6 { break; }
                if fits(Self { left, ..bar }) { bar.left = left; }
            }
            bar.new_label = bar.left == if picker { 6 } else { 8 } && fits(Self { new_label: true, ..bar });
        }
        bar
    }
}

#[cfg(test)]
mod tests {
    use super::StudioLayout;

    #[test]
    fn full_row_matches_the_desktop_spacing() {
        let bar = StudioLayout::fit(2559., false, true, false);
        assert_eq!((bar.left, bar.right, bar.new_label), (8, 3, true));
        assert_eq!(bar.pad + bar.button / 2., 30.);
        assert_eq!(bar.button + bar.gap, 40.);
        assert_eq!(bar.fixed_width(), 718.);
    }

    #[test]
    fn snap_widths_keep_the_address_field_and_never_split_the_clipboard() {
        for w in 264..=1600 {
            for picker in [true, false] {
                for settings in [true, false] {
                    let bar = StudioLayout::fit(w as f32, picker, true, settings);
                    assert!(w as f32 - bar.fixed_width() >= 88., "{w} {bar:?}");
                    assert!(matches!(bar.left, 0 | 1 | 4 | 6 | 8));
                    assert!(!picker || bar.left <= 6);
                    assert!((1..=3).contains(&bar.right));
                    assert!(!bar.new_label || bar.left > 0);
                    assert!(!bar.settings || settings);
                    let next = StudioLayout::fit((w + 1) as f32, picker, true, settings);
                    assert!(next.left >= bar.left && next.right >= bar.right, "{w} {bar:?} {next:?}");
                    assert!(!bar.new_label || next.new_label);
                }
            }
        }
    }

    #[test]
    fn file_command_switch_and_picker_keep_navigation_and_view_controls() {
        let off = StudioLayout::fit(1200., false, false, true);
        assert_eq!((off.left, off.right, off.new_label, off.settings), (0, 3, false, true));
        let picker = StudioLayout::fit(1200., true, true, false);
        assert_eq!((picker.left, picker.right, picker.new_label), (6, 3, true));
        let narrow = StudioLayout::fit(264., false, true, true);
        assert_eq!((narrow.left, narrow.right, narrow.settings), (0, 1, false));
    }
}
