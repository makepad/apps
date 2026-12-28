//! What shares the scope screen: the analog traces, the logic lanes and the USB device. The
//! traces tile among themselves in the plot; here the channel layout places the USB pane.
#![forbid(unsafe_code)]
use super::*;

/// The FPS badge over the top right corner, with its margins.
const FPS_BADGE: f64 = 70.;
/// The window's own buttons over the top left corner on macOS.
const WINDOW_KEYS: f64 = 76.;

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Panes {
    pub traces: bool,
    pub logic: bool,
    pub usb: bool,
    /// The USB pane stands right of the signals, not below them.
    pub beside: bool,
    pub usb_size: Vec2d,
    /// Room at the ends of the USB pane's bar for the buttons that lie over it.
    pub usb_inset: (f64, f64),
}

impl Panes {
    pub fn new(layout: ChannelLayout, size: Vec2d, analog: bool, logic: bool, usb: bool, fps: bool) -> Self {
        // An empty screen shows the plot, whose grid says what the instrument is waiting for.
        let traces = analog || !(logic || usb);
        let signals = traces || logic;
        let beside = signals && match layout {
            ChannelLayout::Rows => false,
            ChannelLayout::Columns => true,
            ChannelLayout::Grid | ChannelLayout::Overlay => size.x >= size.y,
        };
        let usb_size = match (signals, beside) {
            (false, _) => size,
            (_, true) => dvec2(size.x * 0.5, size.y),
            // Fingers need more height than a trace: the weights in instrument.splash.
            (_, false) => dvec2(size.x, size.y * 0.6),
        };
        let left = if cfg!(target_os = "macos") && !signals { WINDOW_KEYS } else { 0. };
        let right = if fps && (beside || !signals) { FPS_BADGE } else { 0. };
        Self { traces, logic, usb, beside, usb_size, usb_inset: (left, right) }
    }
}

impl App {
    pub(super) fn panes(&self, cx: &mut Cx, analog: bool, fps: bool) -> Panes {
        let size = self.scope_stage.map_or_else(|| self.ui.window(cx, ids!(main_window)).get_inner_size(cx), |r| r.size);
        let s = inst(cx);
        let bench = s.desk.on;
        let logic = self.has_logic_pane && if bench {
            s.desk.space == desktop_mode::Space::Mixed
        } else {
            s.logic_enabled() == Some(true)
                && !CHANNELS.iter().any(|&ch| s.shown_overlay(ch, pane_overlays::PaneOverlay::Logic))
        };
        Panes::new(s.channel_layout, size, analog || bench, logic, s.usb_gadget.open, fps)
    }

    pub(super) fn show_panes(&mut self, cx: &mut Cx, panes: Panes) {
        self.shown_panes = Some(panes);
        let ui = &mut self.panel.ui(cx);
        ui.show(id!(scope_panel), panes.traces)
            .show(id!(logic_pane), panes.logic)
            .show(id!(signal_panes), panes.traces || panes.logic)
            .show(id!(usb_gadget_workspace), panes.usb);
        if let Some(mut scene) = ui.at(id!(scope_scene)).borrow_mut::<View>() {
            scene.layout.flow = if panes.beside { Flow::right() } else { Flow::Down };
        };
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::panels::{panel_app, test_frame};

    const LCD: Vec2d = Vec2d { x: 1024., y: 600. };

    #[test]
    fn the_usb_pane_follows_the_channel_layout() {
        let panes = |layout, size, analog, logic, usb| Panes::new(layout, size, analog, logic, usb, true);
        use ChannelLayout::*;
        let idle = panes(Grid, LCD, false, false, false);
        assert!(idle.traces && !idle.usb);
        let solo = panes(Rows, LCD, false, false, true);
        assert!(!solo.traces && solo.usb_size == LCD && solo.usb_inset.1 == FPS_BADGE);
        let grid = panes(Grid, LCD, true, false, true);
        assert!(grid.traces && grid.beside && grid.usb_size == dvec2(512., 600.) && grid.usb_inset.1 == FPS_BADGE);
        let rows = panes(Rows, LCD, true, true, true);
        assert!(!rows.beside && rows.usb_size == dvec2(1024., 360.) && rows.usb_inset.1 == 0.);
        let logic = panes(Columns, LCD, false, true, true);
        assert!(!logic.traces && logic.logic && logic.beside);
        assert!(!panes(Grid, dvec2(390., 800.), true, false, true).beside);
    }

    #[test]
    fn usb_is_a_channel_beside_the_traces_and_stays_on_under_settings() {
        let (mut cx, mut app) = panel_app();
        let mut frame = test_frame(&mut cx);
        let shown = |cx: &Cx, app: &App, id: LiveId| app.panel.widget(cx, &[id]).visible();
        let rect = |cx: &Cx, app: &App, id: LiveId| app.panel.widget(cx, &[id]).area().rect(cx);
        inst(&mut cx).usb_channel(true);
        app.tick(&mut cx, true);
        // Only USB is on: it has the whole scope screen, with no button over it.
        assert!(shown(&cx, &app, id!(instrument_workspace)) && shown(&cx, &app, id!(usb_gadget_workspace)));
        assert!(!shown(&cx, &app, id!(signal_panes)) && !shown(&cx, &app, id!(controls_toggle)));
        frame(&mut cx, &app.panel);
        assert_eq!(rect(&cx, &app, id!(usb_gadget_workspace)).size, LCD);
        for (layout, usb, plot) in [
            (ChannelLayout::Grid, (512., 0., 512., 600.), (512., 600.)),
            (ChannelLayout::Rows, (0., 240., 1024., 360.), (1024., 240.)),
        ] {
            let panes = Panes::new(layout, LCD, true, false, true, true);
            app.show_panes(&mut cx, panes);
            app.fit_usb(&mut cx, panes);
            cx.redraw_all();
            frame(&mut cx, &app.panel);
            let r = rect(&cx, &app, id!(usb_gadget_workspace));
            assert_eq!((r.pos.x, r.pos.y, r.size.x, r.size.y), usb, "{layout:?}");
            assert_eq!(rect(&cx, &app, id!(scope_panel)).size, dvec2(plot.0, plot.1), "{layout:?}");
            // Every control of the pane lies inside it, clear of the FPS badge.
            for id in [id!(usb_connect), id!(usb_debug), id!(usb_piano), id!(usb_composite), id!(usb_deck)] {
                let c = rect(&cx, &app, id);
                assert!(c.size.y > 20. && c.pos.x >= r.pos.x && c.pos.x + c.size.x <= r.pos.x + r.size.x, "{id:?} {c:?}");
                assert!(c.pos.y > 44. || c.pos.x + c.size.x <= LCD.x - panes.usb_inset.1, "{id:?} {c:?}");
            }
        }
        // Settings cover the pane: the device stays attached and lets go of its keys.
        inst(&mut cx).set_focus(false);
        app.tick(&mut cx, true);
        assert!(inst(&mut cx).usb_gadget.open && !inst(&mut cx).usb_gadget.reachable);
        inst(&mut cx).set_focus(true);
        app.tick(&mut cx, true);
        assert!(inst(&mut cx).usb_gadget.open && inst(&mut cx).usb_gadget.reachable);
        inst(&mut cx).usb_channel(false);
        app.tick(&mut cx, true);
        assert!(!shown(&cx, &app, id!(usb_gadget_workspace)) && shown(&cx, &app, id!(scope_panel)));
    }

    #[test]
    fn the_script_calls_switch_the_channel() {
        let (mut cx, mut app) = panel_app();
        let on = cx.with_vm(|vm| script_eval!(vm, { mod.dso.usb_device_open(true, "media") }));
        assert_eq!(on.as_bool(), Some(true));
        inst(&mut cx).set_focus(false);
        app.tick(&mut cx, true);
        let open = cx.with_vm(|vm| script_eval!(vm, { mod.dso.usb_device_status().open }));
        assert_eq!(open.as_bool(), Some(true));
        let off = cx.with_vm(|vm| script_eval!(vm, { mod.dso.usb_device_open(false) }));
        assert!(off.as_bool() == Some(true) && !inst(&mut cx).usb_gadget.open);
    }

    #[test]
    fn passthrough_fits_every_pane() {
        use crate::usb_gadget_deck::Mode;
        let (mut cx, mut app) = panel_app();
        let mut frame = test_frame(&mut cx);
        let rect = |cx: &Cx, app: &App, id: LiveId| app.panel.widget(cx, &[id]).area().rect(cx);
        inst(&mut cx).usb_channel(true);
        cx.with_vm(|vm| script_eval!(vm, { mod.dso.usb_device_open(true, "passthrough") }));
        assert!(inst(&mut cx).usb_gadget.deck.mode == Mode::Passthrough);
        app.tick(&mut cx, true);
        for (layout, analog, picked) in [(ChannelLayout::Grid, false, false), (ChannelLayout::Grid, true, false), (ChannelLayout::Grid, true, true), (ChannelLayout::Rows, true, true)] {
            inst(&mut cx).usb_gadget.passthrough.selected = picked.then_some(1);
            let panes = Panes::new(layout, LCD, analog, false, true, true);
            app.show_panes(&mut cx, panes);
            app.fit_usb(&mut cx, panes);
            cx.redraw_all();
            frame(&mut cx, &app.panel);
            let pane = rect(&cx, &app, id!(usb_gadget_workspace));
            for id in [id!(usb_passthrough), id!(usb_auto), id!(usb_front_list), id!(usb_trig_off), id!(usb_trig_custom), id!(usb_show_all),
                id!(usb_show_ep), id!(usb_sync), id!(usb_packets_clear), id!(usb_packet_log), id!(usb_packet_detail)] {
                if id == id!(usb_packet_detail) && !app.panel.widget(&cx, &[id]).visible() {
                    assert!(analog && !picked);
                    continue;
                }
                let c = rect(&cx, &app, id);
                assert!(c.size.x > 20. && c.size.y > 20., "{layout:?} {analog} {id:?} {c:?}");
                assert!(id != id!(usb_packet_log) || c.size.y > 60., "{layout:?} {analog} {picked} {c:?}");
                assert!(c.pos.x >= pane.pos.x - 0.5 && c.pos.x + c.size.x <= pane.pos.x + pane.size.x + 0.5 && c.pos.y + c.size.y <= pane.pos.y + pane.size.y + 0.5,
                    "{layout:?} {analog} {id:?} {c:?} {pane:?}");
            }
            assert!(!app.panel.widget(&cx, ids!(usb_connect)).visible() && !app.panel.widget(&cx, ids!(usb_deck)).visible());
        }
    }

    #[test]
    fn the_audio_view_fits_every_pane() {
        use crate::{usb_audio_panel::Tab, usb_gadget_deck::Mode};
        let (mut cx, mut app) = panel_app();
        let mut frame = test_frame(&mut cx);
        let rect = |cx: &Cx, app: &App, id: LiveId| app.panel.widget(cx, &[id]).area().rect(cx);
        cx.with_vm(|vm| script_eval!(vm, { mod.dso.usb_device_open(true, "audio") }));
        assert!(inst(&mut cx).usb_gadget.deck.mode == Mode::Audio);
        // Its own threads bring the simulated host's stream.
        let end = Instant::now() + Duration::from_secs(5);
        while inst(&mut cx).usb_gadget.audio.streams().is_empty() {
            assert!(Instant::now() < end);
            inst(&mut cx).usb_gadget.service();
            std::thread::yield_now();
        }
        app.tick(&mut cx, true);
        for (layout, analog, tab) in [(ChannelLayout::Grid, false, Tab::Sources), (ChannelLayout::Grid, true, Tab::Sources), (ChannelLayout::Grid, true, Tab::Monitor),
            (ChannelLayout::Rows, true, Tab::Sources), (ChannelLayout::Rows, true, Tab::Monitor)] {
            inst(&mut cx).usb_gadget.audio.tab = tab;
            let panes = Panes::new(layout, LCD, analog, false, true, true);
            app.show_panes(&mut cx, panes);
            // The bars wrap in a narrow pane; their height is known once they are drawn.
            for _ in 0..2 {
                app.fit_usb(&mut cx, panes);
                cx.redraw_all();
                frame(&mut cx, &app.panel);
            }
            let pane = rect(&cx, &app, id!(usb_gadget_workspace));
            let tabs = analog;
            for (id, shown, least) in [(id!(usb_audio_device), true, 30.), (id!(usb_audio_plot), true, 170.), (id!(usb_audio_spectrum), true, 30.), (id!(usb_audio_hold), true, 30.),
                (id!(usb_audio_list), !tabs || tab == Tab::Sources, 100.), (id!(usb_audio_generator), !tabs || tab == Tab::Monitor, 30.),
                (id!(usb_audio_more), !tabs || tab == Tab::Monitor, 30.), (id!(usb_audio_difference), !tabs || tab == Tab::Monitor, 30.),
                (id!(usb_audio_probe), !tabs || tab == Tab::Monitor, 30.), (id!(usb_audio_probe_channel), !tabs || tab == Tab::Monitor, 30.),
                (id!(usb_audio_state), !tabs || tab == Tab::Monitor, 8.), (id!(usb_audio_tab_monitor), tabs, 30.)] {
                let group = [id!(usb_audio_list)].contains(&id);
                assert_eq!(app.panel.widget(&cx, &[if group { id!(usb_audio_sources) } else if shown { id } else { id!(usb_audio_monitor) }]).visible(),
                    if group || shown { shown } else { tab == Tab::Monitor && tabs || !tabs }, "{layout:?} {analog} {tab:?} {id:?}");
                if !shown {
                    continue;
                }
                let c = rect(&cx, &app, id);
                assert!(c.size.x > 30. && c.size.y >= least, "{layout:?} {analog} {tab:?} {id:?} {c:?}");
                assert!(c.pos.x >= pane.pos.x - 0.5 && c.pos.x + c.size.x <= pane.pos.x + pane.size.x + 0.5 && c.pos.y + c.size.y <= pane.pos.y + pane.size.y + 0.5,
                    "{layout:?} {analog} {tab:?} {id:?} {c:?} {pane:?}");
            }
            assert!(!app.panel.widget(&cx, ids!(usb_deck)).visible() && app.panel.widget(&cx, ids!(usb_connect)).visible());
            let at = rect(&cx, &app, id!(usb_audio_plot)).center();
            assert!(app.on_usb_control(&mut cx, at));
        }
        inst(&mut cx).usb_gadget.shut_down();
    }
}
