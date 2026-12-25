//! What a pane draws over its traces, and which channels share it.
#![forbid(unsafe_code)]
use super::*;

/// A second kind of picture on the time axis of a pane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PaneOverlay { Math, Fft, Logic }

impl PaneOverlay {
    pub(crate) const ALL: [Self; 3] = [Self::Math, Self::Fft, Self::Logic];

    pub(crate) fn name(self) -> &'static str {
        match self { Self::Math => "math", Self::Fft => "fft", Self::Logic => "la" }
    }

    pub(crate) fn from_name(name: &str) -> Option<Self> { Self::ALL.into_iter().find(|kind| kind.name() == name) }
}

/// The overlays each channel carries. A pane shows those of all its members, so that they stay
/// when another member is selected, and leave with the channel that brought them.
pub(crate) type CarriedOverlays = [[bool; PaneOverlay::ALL.len()]; 4];

impl Instrument {
    /// The member of the pane of `ch` that carries this overlay.
    pub(crate) fn overlay_carrier(&self, ch: Channel, kind: PaneOverlay) -> Option<usize> {
        let mask = self.group_mask(ch);
        (0..4).find(|&i| mask & (1 << i) != 0 && self.carried_overlays[i][kind as usize])
    }

    pub(crate) fn pane_overlay(&self, ch: Channel, kind: PaneOverlay) -> bool { self.overlay_carrier(ch, kind).is_some() }

    /// The overlays of the pane of `ch` that its view has a time axis for.
    pub(crate) fn shown_overlay(&self, ch: Channel, kind: PaneOverlay) -> bool {
        self.display_mask().is_some_and(|on| on[ch.index()]) && self.pane_preset(ch).is_wave() && self.pane_overlay(ch, kind)
    }

    pub(crate) fn set_pane_overlay(&mut self, ch: Channel, kind: PaneOverlay, on: bool) -> Result<(), String> {
        if on != self.pane_overlay(ch, kind) {
            let mask = self.group_mask(ch);
            for i in (0..4).filter(|i| mask & (1 << i) != 0) { self.carried_overlays[i][kind as usize] = false; }
            self.carried_overlays[ch.index()][kind as usize] = on;
            self.dirty = true;
        }
        // The lanes need the digital inputs.
        if on && kind == PaneOverlay::Logic && self.logic_enabled() == Some(false) { return self.set(Control::LogicEnabled(true)); }
        Ok(())
    }

    /// The view that the pane of `ch` shows: that of its selected or last selected member.
    pub(crate) fn pane_preset(&self, ch: Channel) -> Preset {
        let on = self.display_mask().unwrap_or([false; 4]);
        let visible = (0..4).filter(|&i| on[i]).fold(0, |mask, i| mask | 1 << i);
        self.preset(CHANNELS[self.pane_primary(self.group_mask(ch) & visible)])
    }

    /// The visible channels all share one pane.
    pub(crate) fn one_pane(&self) -> bool {
        let Some(on) = self.control_channel_mask() else { return false; };
        let mut groups = (0..4).filter(|&i| on[i]).map(|i| self.view_groups[i]);
        let Some(first) = groups.next() else { return false; };
        let mut others = groups.peekable();
        others.peek().is_some() && others.all(|group| group == first)
    }

    /// The layout the panes have, as the keys show it.
    pub(crate) fn shown_layout(&self) -> ChannelLayout { if self.one_pane() { ChannelLayout::Overlay } else { self.channel_layout } }

    /// A tap on a channel's chip: into the pane of `pane`, or out of it.
    pub(crate) fn toggle_in_pane(&mut self, pane: Channel, ch: Channel) -> Result<(), String> {
        let on = self.control_channel_mask().ok_or("Waiting for channel visibility")?;
        if !on[ch.index()] {
            self.set(Control::ChannelEnabled(ch, true))?;
            if on[pane.index()] { self.join_groups(pane, ch); }
        } else if on[pane.index()] {
            if self.view_groups[pane.index()] == self.view_groups[ch.index()] { self.unmerge_channel(ch); }
            else { self.join_groups(pane, ch); }
        }
        Ok(())
    }
}

/// What a member of a pane draws: its own view of the time axis, else the pane's view.
pub(crate) fn member_preset(own: Preset, pane: Preset) -> Preset {
    if own.is_wave() && pane.is_wave() { own } else { pane }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Channel::{Ch1, Ch2, Ch3, Ch4};

    fn scope(on: [bool; 4]) -> Instrument {
        let mut s = Instrument::default();
        show(&mut s, on);
        s
    }

    fn show(s: &mut Instrument, on: [bool; 4]) {
        s.accept_snapshot(Arc::new(Snapshot {
            channel_enabled: Some(on), active_channel: Some(Ch1), setup: Default::default(), frames: Default::default(),
            frame: None, trigger: None, ethernet_ip: None, status: "Connected".into(),
        }));
    }

    #[test]
    fn overlay_puts_every_channel_in_one_pane_and_the_other_layouts_separate_them() {
        let mut s = scope([true, true, true, false]);
        s.set_channel_layout(ChannelLayout::Columns);
        s.set_channel_layout(ChannelLayout::Overlay);
        assert!(s.view_groups == [0; 4] && s.shown_layout() == ChannelLayout::Overlay);
        // A channel that is turned on later joins them.
        show(&mut s, [true; 4]);
        assert!(s.one_pane());
        for layout in [ChannelLayout::Rows, ChannelLayout::Columns, ChannelLayout::Grid] {
            s.set_channel_layout(ChannelLayout::Overlay);
            s.set_channel_layout(layout);
            assert!(s.view_groups == [0, 1, 2, 3] && s.shown_layout() == layout);
        }
        // Taking one out of the overlay gives it a pane in the layout before.
        s.set_channel_layout(ChannelLayout::Rows);
        s.set_channel_layout(ChannelLayout::Overlay);
        s.toggle_in_pane(Ch1, Ch3).unwrap();
        assert!(s.view_groups == [0, 0, 2, 0] && s.shown_layout() == ChannelLayout::Rows);
        // Pairs made by hand keep to each other in another layout.
        s.set_channel_layout(ChannelLayout::Grid);
        assert_eq!(s.view_groups, [0, 0, 2, 0]);
        // Merged by hand to the last, they are an overlay too.
        s.toggle_in_pane(Ch1, Ch3).unwrap();
        assert_eq!(s.shown_layout(), ChannelLayout::Overlay);
        s.set_channel_layout(ChannelLayout::Grid);
        assert_eq!(s.view_groups, [0, 1, 2, 3]);
    }

    #[test]
    fn overlays_belong_to_the_pane_and_move_with_the_channel_that_brought_them() {
        use PaneOverlay::{Fft, Math};
        let mut s = scope([true; 4]);
        for ch in CHANNELS { s.set_channel_render_mode(ch, RenderMode::Trace); }
        s.set_pane_overlay(Ch1, Fft, true).unwrap();
        s.set_pane_overlay(Ch2, Math, true).unwrap();
        assert!(!s.pane_overlay(Ch2, Fft));
        s.merge_channels(Ch1, Ch2);
        assert!(CHANNELS[..2].iter().all(|&ch| s.pane_overlay(ch, Fft) && s.pane_overlay(ch, Math)));
        assert_eq!(s.overlay_carrier(Ch1, Math), Some(1));
        // Either member turns the pane's overlay off.
        s.set_pane_overlay(Ch2, Fft, false).unwrap();
        assert!(!s.pane_overlay(Ch1, Fft));
        s.unmerge_channel(Ch2);
        assert!(s.pane_overlay(Ch2, Math) && !s.pane_overlay(Ch1, Math));
        // Only a view with a time axis has room for them.
        assert!(s.shown_overlay(Ch2, Math));
        s.set_channel_render_mode(Ch2, RenderMode::Spectrum);
        assert!(!s.shown_overlay(Ch2, Math) && !s.shown_overlay(Ch4, Math) && s.pane_overlay(Ch2, Math));
    }

    #[test]
    fn members_keep_their_own_view_of_a_shared_time_axis() {
        let wave = Preset::Wave;
        assert!(member_preset(wave(RenderMode::Phosphor), wave(RenderMode::Trace)) == wave(RenderMode::Phosphor));
        assert!(member_preset(wave(RenderMode::Spectrum), wave(RenderMode::Trace)) == wave(RenderMode::Trace));
        assert!(member_preset(wave(RenderMode::Trace), wave(RenderMode::Spectrum)) == wave(RenderMode::Spectrum));
        assert!(member_preset(Preset::Meter, wave(RenderMode::Surface)) == wave(RenderMode::Surface));
        assert_eq!(PaneOverlay::ALL.map(|kind| PaneOverlay::from_name(kind.name())), PaneOverlay::ALL.map(Some));
    }
}
