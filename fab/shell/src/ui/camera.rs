//! The Camera panel: the linked printer's live view (the Monitor workspace,
//! or the plate view's corner). The stream runs only while it is shown: the printer
//! serves one live viewer, so a panel that stops drawing lets its feed tear
//! the session down within a few seconds.
//!
//! Both views draw the same texture. A visible draw takes the latest decoded frame,
//! if any, and uploads it once (about 3 MB at 1080p). Signals only request a redraw.

use crate::api::AppState;
use crate::print::PrinterChoice;
use fab_printer_link::{ConnectionStatus, Snapshot};
use makepad_video::{DecodedFrame, StreamVideoCodec, VideoColor, VideoStreamDecoder};
use makepad_widgets_core::makepad_draw::shader::draw_nv12::DrawNv12;
use makepad_widgets_core::*;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

#[derive(Default, PartialEq, Eq)]
enum CameraSource {
    #[default]
    None,
    Virtual(PrinterChoice),
    Real { config: String },
}

/// The camera presented by both the Monitor panel and the plate's picture-in-picture.
#[derive(Default)]
pub struct PrinterCamera {
    source: CameraSource,
    live: Option<LiveView>,
    #[cfg(test)]
    fake_open: Option<Box<dyn Fn(&str, Arc<Feed>)>>,
}

impl PrinterCamera {
    /// Called by the owner of the link on a report or unlink, even when both views are hidden.
    pub fn update_source(&mut self, picked: &PrinterChoice, held_real: bool, snapshot: Option<&Snapshot>) {
        let source = match (picked, snapshot) {
            (_, Some(p)) if p.virtual_printer => CameraSource::Virtual(picked.clone()),
            (PrinterChoice::Real(config), Some(p)) if held_real && p.status == ConnectionStatus::Connected && p.state.camera => {
                CameraSource::Real { config: config.clone() }
            }
            _ => CameraSource::None,
        };
        if self.source != source {
            self.live = None;
            self.source = source;
        }
    }
}

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.prelude.fab.*
    mod.widgets.FabPrinterCameraBase = #(FabPrinterCamera::register_widget(vm))
    mod.widgets.FabPrinterCamera = set_type_default() do mod.widgets.FabPrinterCameraBase{
        width: Fill
        height: Fill
        draw_bg +: {color: #x101214}
        draw_nv12: mod.draw.DrawNv12{}
        label: FabLabelDim{ text: "" }
    }

    mod.widgets.FabCameraPip = mod.widgets.FabFloat{
        width: 320
        height: 206
        flow: Overlay
        padding: 3
        cam_box := View{ width: Fill height: Fill camera := mod.widgets.FabPrinterCamera{} }
        pip_head := View{
            width: Fill height: Fit flow: Right padding: 4
            Filler{}
            show_bg: true
            draw_bg +: { color: #x00000000 }
            mod.widgets.FabTip{ text: "Dock the camera as a panel"
                pip_dock := mod.widgets.FabIconButton{ a11y: {label: "Dock camera"} draw_bg +: { color: #x000000a0 } draw_icon +: { svg: crate_resource("self://resources/icons/maximize.svg") color: #xffffffd0 } }
            }
            mod.widgets.FabTip{ text: "Hide the camera"
                pip_close := mod.widgets.FabIconButton{ a11y: {label: "Hide camera"} draw_bg +: { color: #x000000a0 } draw_icon +: { svg: crate_resource("self://resources/icons/close.svg") color: #xffffffd0 } }
            }
        }
    }

    mod.widgets.FabCameraPanelBase = #(FabCameraPanel::register_widget(vm))
    mod.widgets.FabCameraPanel = set_type_default() do mod.widgets.FabCameraPanelBase{
        width: Fill
        height: Fill
        flow: Overlay
        show_bg: true
        draw_bg +: { color: #x101214 }
        cam_box := View{ width: Fill height: Fill camera := mod.widgets.FabPrinterCamera{} }
        moved := View{
            visible: false
            width: Fill height: Fill align: Align{x: 0.5 y: 0.5}
            mod.widgets.FabLabelDim{ text: "The camera is showing in the corner of the plate view." }
        }
        head := View{
            width: Fill height: Fit flow: Right padding: 6
            Filler{}
            mod.widgets.FabTip{ text: "Show the camera in the corner of the plate view"
                pop := mod.widgets.FabButton{ text: "In the view" }
            }
        }
    }
}

/// The Camera panel and its button for moving the shared live view into the plate's corner.
#[derive(Script, ScriptHook, Widget)]
pub struct FabCameraPanel {
    #[deref]
    view: View,
}

impl Widget for FabCameraPanel {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::Group;
        makepad_platform::a11y::set_string(&mut node.name, "Camera");
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
        if let Event::Actions(actions) = event {
            if self.view.button(cx, ids!(head.pop)).clicked(actions) {
                cx.action(crate::ui::stage::StageAction::CameraPip(true));
            }
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let pip = scope.data.get::<AppState>().is_some_and(|s| s.ui.camera_pip);
        self.view.view(cx, ids!(cam_box)).set_visible(cx, !pip);
        self.view.view(cx, ids!(moved)).set_visible(cx, pip);
        self.view.view(cx, ids!(head)).set_visible(cx, !pip);
        self.view.draw_walk(cx, scope, walk)
    }
}

/// What the feed thread shares with the widget.
#[derive(Default)]
struct Feed {
    frame: Mutex<Option<DecodedFrame>>,
    status: Mutex<String>,
    /// Milliseconds since `epoch` of the panel's last draw: the thread stops when it goes stale.
    seen_ms: AtomicU64,
    stop: AtomicBool,
    pictures: AtomicU64,
}

const IDLE_STOP: Duration = Duration::from_secs(3);

fn run_feed(conf: String, feed: Arc<Feed>, epoch: Instant) {
    let shown = |feed: &Feed| {
        let seen = Duration::from_millis(feed.seen_ms.load(Ordering::Relaxed));
        !feed.stop.load(Ordering::Acquire) && epoch.elapsed().saturating_sub(seen) < IDLE_STOP
    };
    let say = |feed: &Feed, text: String| { *feed.status.lock().unwrap_or_else(|e| e.into_inner()) = text; makepad_widgets_core::makepad_platform::SignalToUI::set_ui_signal(); };
    while shown(&feed) {
        say(&feed, "Connecting to the printer camera…".into());
        let result = (|| -> Result<(), String> {
            if !shown(&feed) { return Ok(()); }
            let mut rtsp = fab_printer_link::camera::open(&conf).map_err(|e| e.message())?;
            if !shown(&feed) { return Ok(()); }
            let track = rtsp.start().map_err(|e| e.message())?;
            let mut depacketizer = fab_printer_link::camera::Depacketizer::new(track.parameter_sets.clone());
            let mut decoder = VideoStreamDecoder::new(StreamVideoCodec::H264).map_err(|e| format!("camera decoder: {e:?}"))?;
            say(&feed, String::new());
            let mut keepalive = Instant::now();
            let mut started = false;
            let result = loop {
                if !shown(&feed) { break Ok(()); }
                if keepalive.elapsed() >= fab_printer_link::camera::KEEPALIVE {
                    if let Err(e) = rtsp.keepalive() { break Err(e.message()); }
                    keepalive = Instant::now();
                }
                let packet = match rtsp.next() {
                    Ok(fab_printer_link::camera::Incoming::Rtp { channel: 0, packet }) => packet,
                    Ok(_) => continue,
                    Err(e) => break Err(e.message()),
                };
                for unit in depacketizer.push(&packet) {
                    // Decoding starts at a keyframe.
                    started |= unit.keyframe;
                    if !started { continue; }
                    let pts = unit.timestamp as i64 * 1000 / 9; // 90 kHz -> 100 ns
                    match decoder.push_packet(&unit.annex_b, pts) {
                        Ok(frames) => if let Some(frame) = frames.into_iter().last() {
                            *feed.frame.lock().unwrap_or_else(|e| e.into_inner()) = Some(frame);
                            feed.pictures.fetch_add(1, Ordering::Relaxed);
                            makepad_widgets_core::makepad_platform::SignalToUI::set_ui_signal();
                        },
                        Err(e) => { started = false; log!("fab camera: decode: {e:?}"); }
                    }
                }
            };
            rtsp.teardown().shutdown();
            result
        })();
        match result {
            Ok(()) => break,
            Err(e) => {
                say(&feed, format!("Camera: {e}"));
                // Retry while shown; one viewer at a time, so do not hammer the printer.
                let until = Instant::now() + Duration::from_secs(5);
                while Instant::now() < until && shown(&feed) { std::thread::sleep(Duration::from_millis(200)); }
            }
        }
    }
    say(&feed, String::new());
}

#[derive(Script, ScriptHook, Widget)]
pub struct FabPrinterCamera {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[redraw]
    #[live]
    draw_bg: DrawColor,
    #[live]
    draw_nv12: DrawNv12,
    #[live]
    label: WidgetRef,
    /// Accessibility can read the status of the displayed slot without keeping a retired feed alive.
    #[rust]
    displayed: Weak<Feed>,
}

/// A fresh slot for each opening, including a return to the same config. A retiring
/// worker can only publish to its own slot. Only this view can upload a slot's frames.
struct LiveView {
    feed: Arc<Feed>,
    epoch: Instant,
    texture: Option<(Texture, [u32; 2], VideoColor)>,
}

impl Drop for LiveView {
    fn drop(&mut self) {
        self.feed.stop.store(true, Ordering::Release);
    }
}

impl PrinterCamera {
    fn open_feed(&self, cx: &Cx, config: &str, feed: Arc<Feed>, epoch: Instant) -> bool {
        #[cfg(test)]
        if let Some(open) = &self.fake_open {
            open(config, feed);
            return true;
        }
        let name = config.to_owned();
        cx.spawn_worker_with(makepad_platform::thread::ThreadOptions {
            name: Some("fab-camera".into()), ..Default::default()
        }, move || run_feed(name, feed, epoch)).map(|worker| worker.detach()).is_ok()
    }

    fn show(&mut self, cx: &mut Cx) -> Option<&LiveView> {
        let CameraSource::Real { config } = &self.source else { return None };
        // The worker drops its reference when both views have been hidden long enough.
        if self.live.as_ref().is_none_or(|v| Arc::strong_count(&v.feed) == 1) {
            let feed = Arc::new(Feed::default());
            let epoch = Instant::now();
            if !self.open_feed(cx, config, feed.clone(), epoch) { return None; }
            self.live = Some(LiveView { feed, epoch, texture: None });
        }
        let live = self.live.as_mut()?;
        live.feed.seen_ms.store(live.epoch.elapsed().as_millis() as u64, Ordering::Relaxed);
        let frame = live.feed.frame.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some(frame) = frame {
            let size = [frame.width, frame.height];
            match &mut live.texture {
                Some((t, s, color)) if *s == size => {
                    let _ = t.take_vec_u8(cx);
                    t.put_back_vec_u8(cx, frame.nv12, None);
                    *color = frame.color;
                }
                _ => live.texture = Some((Texture::new_nv12(cx, frame.width, frame.height, frame.nv12), size, frame.color)),
            }
        }
        Some(live)
    }
}

impl Widget for FabPrinterCamera {
    fn semantics(&self, _cx: &Cx, node: &mut a11y_tree::Node) {
        node.role = a11y_tree::Role::Image;
        makepad_platform::a11y::set_string(&mut node.name, "Printer camera");
        let status = self.displayed.upgrade().filter(|f| !f.stop.load(Ordering::Acquire)).map(|f| {
            let status = f.status.lock().unwrap_or_else(|e| e.into_inner());
            if status.is_empty() && f.pictures.load(Ordering::Relaxed) > 0 { "live".into() } else { status.clone() }
        }).unwrap_or_default();
        makepad_platform::a11y::set_string(&mut node.value, &status);
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        if matches!(event, Event::Signal) && self.displayed.strong_count() > 0 {
            self.draw_bg.redraw(cx);
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(walk);
        self.draw_bg.draw_abs(cx, rect);
        let print = scope.data.get_mut::<AppState>().map(|s| &mut s.print);
        let mut displayed = Weak::new();
        let text = match print {
            Some(p) if matches!(p.camera.source, CameraSource::Real { .. }) => {
                if let Some(live) = p.camera.show(cx) {
                    displayed = Arc::downgrade(&live.feed);
                    if let Some((tex, [w, h], color)) = &live.texture {
                        let scale = (rect.size.x / *w as f64).min(rect.size.y / *h as f64);
                        let size = dvec2(*w as f64 * scale, *h as f64 * scale);
                        self.draw_nv12.set_nv12(tex, *w, *h, *color, None);
                        self.draw_nv12.draw_abs(cx, Rect { pos: rect.pos + (rect.size - size) * 0.5, size });
                        // The submitted draw holds the texture for this frame. A hidden widget
                        // must not retain another reference after its source is retired.
                        self.draw_nv12.draw_vars.empty_texture(0);
                        self.draw_nv12.draw_vars.empty_texture(1);
                    }
                    live.feed.status.lock().unwrap_or_else(|e| e.into_inner()).clone()
                } else { String::new() }
            }
            Some(p) if matches!(p.camera.source, CameraSource::Virtual(_)) => "Virtual printer: it has no camera yet.".into(),
            _ => match print.and_then(|p| p.printer.as_deref()) {
                None => "No printer is linked. Pick a virtual printer in the Printer panel, or add yours in ~/.makepad/fab/printers.".into(),
                Some(p) if p.status != ConnectionStatus::Connected => p.status.label().into(),
                Some(_) => "This printer offers no live view (check the camera setting on the printer).".into(),
            },
        };
        self.displayed = displayed;
        self.label.set_text(cx, &text);
        if !text.is_empty() {
            // It wraps short of the panel's button at the top right.
            let inner = Rect { pos: rect.pos + dvec2(16.0, 16.0), size: dvec2((rect.size.x - 32.0 - 100.0).max(0.0), 40.0) };
            self.label.draw_walk_all(cx, scope, Walk::abs_rect(inner));
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_connected_real_link_with_a_camera_can_supply_a_config() {
        let pick = PrinterChoice::Real("fixture".into());
        let mut report = Snapshot { status: ConnectionStatus::Connected, ..Default::default() };
        Arc::make_mut(&mut report.state).camera = true;
        let mut camera = PrinterCamera::default();
        camera.update_source(&pick, false, Some(&report));
        assert!(matches!(camera.source, CameraSource::None), "the owner must hold a real link");
        camera.update_source(&PrinterChoice::Virtual("fixture".into()), true, Some(&report));
        assert!(matches!(camera.source, CameraSource::None), "a standalone choice has no config");
        Arc::make_mut(&mut report.state).camera = false;
        camera.update_source(&pick, true, Some(&report));
        assert!(matches!(camera.source, CameraSource::None), "the printer must report a camera");
        Arc::make_mut(&mut report.state).camera = true;
        report.status = ConnectionStatus::Connecting;
        camera.update_source(&pick, true, Some(&report));
        assert!(matches!(camera.source, CameraSource::None), "the printer must be connected");
    }

    #[test]
    fn dock_and_pip_share_only_the_current_printers_feed() {
        use makepad_widgets_core::makepad_draw::cx_draw::CxDraw;
        use std::{cell::RefCell, rc::Rc};

        let mut cx = Cx::new(Box::new(|_, _| {}));
        let root = cx.with_vm(|vm| {
            makepad_widgets_core::script_mod_with(vm, WindowFamilies::default(), &[makepad_widgets_fab::fab_mod]);
            makepad_xr_stream::serve_script_mod(vm);
            crate::theme::script_mod(vm);
            crate::ui::script_mod_kit(vm);
            vm.capture_errors();
            super::script_mod(vm);
            let value = vm.eval(script! {
                use mod.prelude.widgets_internal.*
                use mod.widgets.*
                View{width: Fill height: Fill flow: Overlay dock := FabCameraPanel{} pip := FabCameraPip{}}
            });
            let root = WidgetRef::script_from_value(vm, value);
            assert!(vm.take_errors().is_empty(), "both camera hosts must register and instantiate");
            root
        });
        let views = [root.widget(&cx, ids!(dock.cam_box.camera)),
            root.widget(&cx, ids!(pip.cam_box.camera))];
        let pass = DrawPass::new(&mut cx);
        let mut list = DrawList2d::new(&mut cx);
        let mut draw = |cx: &mut Cx, state: &mut AppState| {
            let size = dvec2(320.0, 206.0);
            pass.set_size(cx, size);
            cx.redraw_all();
            let event = std::mem::take(&mut cx.new_draw_event);
            {
                let mut draw = CxDraw::new(cx, &event);
                let mut frame = Cx2d::new(&mut draw);
                frame.begin_pass(&pass, Some(1.0));
                list.begin_always(&mut frame);
                frame.begin_root_turtle(size, Layout::default());
                root.draw_all(&mut frame, &mut Scope::with_data(state));
                frame.end_pass_sized_turtle();
                list.end(&mut frame);
                frame.end_pass(&pass);
            }
            views.each_ref().map(|v| v.borrow::<FabPrinterCamera>().unwrap().draw_nv12.draw_vars.area.is_valid(cx))
        };
        let status = |cx: &Cx| views.each_ref().map(|v| {
            let mut node = a11y_tree::Node::default();
            v.borrow::<FabPrinterCamera>().unwrap().semantics(cx, &mut node);
            node.value
        });
        let mut state = AppState::default();
        let opens = Rc::new(RefCell::new(Vec::new()));
        let worker = opens.clone();
        state.print.camera.fake_open = Some(Box::new(move |key, slot| worker.borrow_mut().push((key.to_owned(), slot))));
        let before = fab_printer_link::entry_counts().camera_open;
        let config = "fixture";
        state.print.links.picked = PrinterChoice::Real(config.into());
        let report = |state: &mut AppState, held_real, virtual_printer, display: &str| {
            let mut snapshot = Snapshot { name: display.into(), status: ConnectionStatus::Connected, virtual_printer, ..Default::default() };
            Arc::make_mut(&mut snapshot.state).camera = true;
            state.print.camera.update_source(&state.print.links.picked, held_real, Some(&snapshot));
            state.print.printer = Some(Arc::new(snapshot));
        };
        report(&mut state, false, true, config);
        assert_eq!(draw(&mut cx, &mut state), [false; 2]);
        // Even a report inconsistent with the held link must never open a real feed.
        report(&mut state, true, true, config);
        assert_eq!(draw(&mut cx, &mut state), [false; 2]);
        assert!(opens.borrow().is_empty(), "a virtual snapshot opened a camera feed");
        assert_eq!(fab_printer_link::entry_counts().camera_open, before);

        report(&mut state, true, false, "display");
        assert_eq!(draw(&mut cx, &mut state), [false; 2]);
        assert_eq!(opens.borrow().len(), 1, "dock and PiP must share the one real viewer");
        let (key, old) = opens.borrow()[0].clone();
        assert!(key == config, "the feed must open under the picked config");
        let publish = |slot: &Feed, value| {
            *slot.frame.lock().unwrap() = Some(DecodedFrame {
                width: 2, height: 2, nv12: vec![value; 6], pts_100ns: 0, gpu: None, color: VideoColor::default(),
            });
            *slot.status.lock().unwrap() = "Receiving video".into();
            slot.pictures.fetch_add(1, Ordering::Relaxed);
        };
        publish(&old, 81);
        report(&mut state, true, false, "another display");
        assert_eq!(draw(&mut cx, &mut state), [true; 2], "both views drew the shared NV12 frame");
        let texture = &state.print.camera.live.as_ref().unwrap().texture.as_ref().unwrap().0;
        let bytes = texture.take_vec_u8(&mut cx);
        assert_eq!(bytes, [81; 6]);
        texture.put_back_vec_u8(&mut cx, bytes, None);
        assert_eq!(status(&cx), ["Receiving video"; 2]);

        report(&mut state, false, true, config);
        assert!(old.stop.load(Ordering::Acquire), "the switch stops the worker before either view draws");
        assert!(state.print.camera.live.is_none(), "the old frame slot and texture are detached");
        assert_eq!(status(&cx), [""; 2], "both views released the old stream's status");
        publish(&old, 99);
        assert_eq!(draw(&mut cx, &mut state), [false; 2], "a late real frame was drawn in Virtual");
        assert_eq!(opens.borrow().len(), 1);
        report(&mut state, true, false, "display");
        assert_eq!(draw(&mut cx, &mut state), [false; 2], "a reconnect reused an old frame");
        assert_eq!(opens.borrow().len(), 2, "reconnecting opens exactly one new feed");
        let (key, new) = opens.borrow()[1].clone();
        assert!(key == config && !Arc::ptr_eq(&old, &new));
        assert_eq!(status(&cx), [""; 2]);
        assert_eq!(fab_printer_link::entry_counts().camera_open, before, "the fake never enters RTSP");
    }
}
