//! image: a dumb picture viewer. `image <path>` opens fit-to-window (a
//! second `image <path>` shows the picture in the running viewer),
//! centered on a system theme background. `image --preview <path>` sizes
//! the window as a small popup instead.

pub use makepad_widgets;
use makepad_widgets::*;
use makepad_ai_services::port::{AiServicePort, PortEvent};
use makepad_ai_services::wire::{ServiceCall, ToolResult};
use makepad_app_image::ai;
use makepad_app_image::preview::{PreviewAction, PreviewState};
use makepad_app_image::widget::{MpImageAction, MpImageView, PICTURE_EXTENSIONS};
use makepad_widgets::makepad_platform::file_dialogs::{FileDialog, FileDialogAction};
use makepad_print_ui::{is_print_shortcut, PrintRequest, PrintSheetWidgetRefExt};
use std::path::Path;

const PICK_PICTURE: LiveId = live_id!(pick_picture);

app_main!(App);

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*

    startup() do #(App::script_component(vm)){
        ui: Root{
            main_window := Window{
                window.inner_size: vec2(1200, 800)
                window.title: "image"
                pass +: { clear_color: theme.color_bg_app }
                body +: {
                    root := View{
                        width: Fill
                        height: Fill
                        flow: Down
                        spacing: 0
                        padding: 0

                        picture := View{
                            width: Fill
                            height: Fill
                            flow: Overlay

                            viewer := MpImageView{
                                width: Fill
                                height: Fill
                            }

                            // What a window with no picture shows.
                            empty := View{
                                width: Fill
                                height: Fill
                                flow: Down
                                spacing: 12
                                align: Align{x: 0.5 y: 0.5}

                                Label{
                                    text: "No picture open"
                                    draw_text +: {
                                        color: theme.color_text
                                        text_style: theme.font_regular{font_size: 14}
                                    }
                                }
                                open_picture := ButtonFlat{text: "Open a Picture"}
                            }
                        }

                        status_row := RectView{
                            width: Fill
                            height: 22
                            align: Align{y: 0.5}
                            padding: Inset{left: 10 right: 10 top: 0 bottom: 0}
                            draw_bg +: { color: theme.color_bg_container }

                            status := Label{
                                width: Fill
                                max_lines: 1
                                text_overflow: TextOverflow.Ellipsis
                                text: ""
                                draw_text +: {
                                    color: theme.color_text_meta
                                    text_style: theme.font_regular{font_size: 9}
                                }
                            }
                        }

                        print_sheet := PrintSheet{}
                    }
                }
            }
        }
    }
}

#[derive(Script, ScriptHook)]
pub struct App {
    #[live]
    ui: WidgetRef,
    /// The Quick Look v2 warm-viewer state: whether this run is a preview
    /// panel, and what it currently shows. See `preview.rs`.
    #[rust]
    preview: PreviewState,
    /// The assistant's way in. A Quick Look panel has none.
    #[rust]
    ai_port: Option<AiServicePort>,
    #[rust]
    ai_context: String,
}

impl MatchEvent for App {
    fn handle_startup(&mut self, cx: &mut Cx) {
        // The picture itself arrives as the launch's `Event::AppOpen`.
        let preview = is_preview_launch();

        // The pass uses the same system theme ground as the viewer.
        if let Some(color) = cx.with_vm(|vm| theme_tokens::color(vm, "color_bg_app")) {
            let mut window = self.ui.window(cx, ids!(main_window));
            script_apply_eval!(cx, window, {
                pass +: { clear_color: #(color) }
            });
        }

        self.preview = PreviewState::new(preview, None);
        if !preview {
            self.ai_port = AiServicePort::open(cx, ai::manifest());
        }

        if let Some(mut viewer) = self.ui.widget(cx, ids!(viewer)).borrow_mut::<MpImageView>() {
            viewer.set_preview(preview);
        }
        // A preview panel is never without its picture for long: no prompt in it.
        self.ui.view(cx, ids!(empty)).set_visible(cx, !preview);

        self.set_title(cx);
        // A --stdin-loop child is tiled by the compositor, which owns the
        // window size; a standalone --preview run gets the popup size.
        if preview && std::env::var("STUDIO_HOST").is_err() {
            self.ui
                .window(cx, ids!(main_window))
                .resize(cx, dvec2(900.0, 700.0));
        }
    }

    fn handle_key_down(&mut self, cx: &mut Cx, e: &KeyEvent) {
        if is_print_shortcut(e) {
            self.print(cx);
        }
    }

    fn handle_actions(&mut self, cx: &mut Cx, actions: &Actions) {
        if self.ui.button(cx, ids!(open_picture)).clicked(actions) {
            let dialog = FileDialog::new()
                .set_id(PICK_PICTURE)
                .set_title("Open a Picture".to_string())
                .add_filter("Picture".to_string(), PICTURE_EXTENSIONS.iter().map(|e| e.to_string()).collect())
                .add_filter("All Files".to_string(), vec!["*".to_string()]);
            cx.open_select_file_dialog(dialog);
        }
        for action in actions {
            if let Some(picked) = action.downcast_ref::<FileDialogAction>().filter(|p| p.id() == PICK_PICTURE) {
                if let Some(path) = picked.path() {
                    self.show(cx, path);
                }
            }
            let Some(widget_action) = action.as_widget_action() else {
                continue;
            };
            if let MpImageAction::Status { name, width, height, zoom_pct } = widget_action.cast() {
                let text = if name.is_empty() {
                    // An unloaded warm viewer has nothing to say.
                    String::new()
                } else if width > 0 && height > 0 {
                    format!("{}    {}\u{00d7}{}    {}%", name, width, height, zoom_pct)
                } else {
                    format!("{}    loading\u{2026}", name)
                };
                self.ui.label(cx, ids!(status)).set_text(cx, &text);
                self.ui.view(cx, ids!(empty)).set_visible(cx, name.is_empty());
                self.refresh_ai_context(cx);
            }
        }
    }
}

impl App {
    /// Open the Print sheet on the picture on show.
    fn print(&mut self, cx: &mut Cx) {
        let viewer = self.ui.widget(cx, ids!(viewer));
        let Some(path) = viewer.borrow::<MpImageView>().and_then(|v| v.path().map(Path::to_path_buf)) else {
            return;
        };
        self.ui.print_sheet(cx, ids!(print_sheet)).open(cx, PrintRequest::image_file(path));
    }

    /// `image <path>`, Finder's "Open With", or a later `image <path>` while
    /// this one runs: show the first file.
    fn open(&mut self, cx: &mut Cx, event: &AppOpenEvent) {
        let Some(path) = event.paths().next() else {
            return;
        };
        self.show(cx, path);
    }

    fn show(&mut self, cx: &mut Cx, path: &Path) {
        self.preview.show(path);
        if let Some(mut viewer) = self.ui.widget(cx, ids!(viewer)).borrow_mut::<MpImageView>() {
            viewer.open(cx, path);
        }
        self.set_title(cx);
    }

    /// Quick Look v2: `StudioToApp::Custom` from wm reaches a hosted app
    /// as `Event::Custom(json)`; this is what the viewer half of the
    /// protocol does with it. `PreviewUnload` never ends the process.
    fn handle_wm_event(&mut self, cx: &mut Cx, event: &makepad_wm_api::WmEvent) {
        match self.preview.on_wm_event(event) {
            PreviewAction::Show(path) => {
                if let Some(mut viewer) =
                    self.ui.widget(cx, ids!(viewer)).borrow_mut::<MpImageView>()
                {
                    viewer.open(cx, &path);
                }
                self.set_title(cx);
            }
            PreviewAction::Unload => {
                if let Some(mut viewer) =
                    self.ui.widget(cx, ids!(viewer)).borrow_mut::<MpImageView>()
                {
                    viewer.unload(cx);
                }
                self.set_title(cx);
            }
            PreviewAction::Close => cx.quit(),
            PreviewAction::Ignore => {}
        }
    }

    fn drain_ai_port(&mut self, cx: &mut Cx, event: &Event) {
        let Some(port) = self.ai_port.as_mut() else { return };
        for ev in port.handle_event(cx, event) {
            match ev {
                PortEvent::Registered(_) => {
                    self.ai_context = String::new();
                    self.refresh_ai_context(cx);
                }
                PortEvent::Call(call) => {
                    let result = self.ai_answer(cx, &call);
                    if let Some(port) = self.ai_port.as_ref() {
                        port.reply(result);
                    }
                }
                PortEvent::Cancel { .. } | PortEvent::ChatOpen { .. } => {}
                PortEvent::Subscribe { .. } | PortEvent::Unsubscribe { .. } => {}
            }
        }
    }

    fn ai_answer(&mut self, cx: &mut Cx, call: &ServiceCall) -> ToolResult {
        let widget = self.ui.widget(cx, ids!(viewer));
        let Some(mut viewer) = widget.borrow_mut::<MpImageView>() else {
            return ToolResult::unavailable(&call.call_id, "the viewer is gone");
        };
        let command = match ai::parse(call) {
            Ok(command) => command,
            Err(refused) => return refused,
        };
        if command != ai::Command::State && !viewer.is_loaded() {
            return ToolResult::unavailable(&call.call_id, "no picture is open");
        }
        let decoding = || ToolResult::unavailable(&call.call_id, "the picture is still loading");
        match command {
            ai::Command::State => {}
            ai::Command::Metadata => return ai::metadata_result(&call.call_id, &viewer.snapshot()),
            ai::Command::ZoomPercent(percent) => {
                if !viewer.set_zoom_percent(cx, percent) {
                    return decoding();
                }
            }
            ai::Command::ZoomStep { closer } => {
                if !viewer.zoom_step(cx, closer) {
                    return decoding();
                }
            }
            ai::Command::Fit => viewer.fit_window(cx),
            ai::Command::ActualSize => viewer.actual_size(cx),
            ai::Command::Rotate(quarters) => viewer.rotate(cx, quarters),
        }
        ai::state_result(&call.call_id, &viewer.snapshot())
    }

    /// Told only when the picture changes (or finishes decoding).
    fn refresh_ai_context(&mut self, cx: &mut Cx) {
        let Some(port) = self.ai_port.as_ref() else { return };
        let widget = self.ui.widget(cx, ids!(viewer));
        let Some(viewer) = widget.borrow::<MpImageView>() else { return };
        let text = ai::context(&viewer.snapshot());
        if text != self.ai_context {
            port.set_context(&text);
            self.ai_context = text;
        }
    }

    /// The window's own caption, and the title the WM shows for the tile.
    fn set_title(&mut self, cx: &mut Cx) {
        let title = self.preview.title("image");
        self.ui.window(cx, ids!(main_window)).set_title(cx, &title);
        makepad_wm_api::set_title(cx, &title);
    }
}

impl AppMain for App {
    fn script_mod(vm: &mut ScriptVm) -> ScriptValue {
        #[cfg(feature = "tweaker")]
        makepad_widgets_tweaker::link(vm);
        crate::makepad_widgets::script_mod(vm);
        makepad_print_ui::script_mod(vm);
        makepad_app_image::widget::script_mod(vm);
        self::script_mod(vm)
    }

    /// One viewer window per user: opening another picture shows it there.
    /// A `--preview` viewer belongs to its requester and runs on its own.
    fn single_instance() -> bool {
        !is_preview_launch()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event) {
        if let Event::AppOpen(open) = event {
            self.open(cx, open);
        }
        if let Event::Custom(json) = event {
            if let Some(wm) = makepad_wm_api::WmEvent::parse(json) {
                self.handle_wm_event(cx, &wm);
            }
        }
        self.drain_ai_port(cx, event);
        if self.ui.print_sheet(cx, ids!(print_sheet)).intercept(cx, event) {
            return;
        }
        self.match_event(cx, event);
        self.ui.handle_event(cx, event, &mut Scope::empty());
    }
}

/// `image --preview <path>`: a Quick Look viewer, sized as a popup.
fn is_preview_launch() -> bool {
    std::env::args().skip(1).any(|arg| arg == "--preview")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn print_opens_the_sheet_on_the_picture() {
        let path = std::env::temp_dir().join(format!("image-print-{}.png", std::process::id()));
        std::fs::write(&path, Cx::encode_rgba_as_png(1, 1, &[0, 0, 0, 255]).unwrap()).unwrap();
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let mut app = cx.with_vm(|vm| App::from_script_mod(vm, <App as AppMain>::script_mod));
        let sheet = app.ui.print_sheet(&cx, ids!(print_sheet));
        sheet.borrow_mut().unwrap().set_backend(Box::new(makepad_print_ui::controls::NoPrinters));
        app.print(&mut cx);
        assert!(!sheet.is_open(), "nothing to print without a picture");
        app.show(&mut cx, &path);
        app.print(&mut cx);
        let name = path.file_name().unwrap().to_str().unwrap();
        assert_eq!(sheet.borrow().unwrap().title(), Some(name));
        std::fs::remove_file(path).unwrap();
    }
}
