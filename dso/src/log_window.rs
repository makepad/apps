//! The desktop logger is a second native window, independent of the mirrored panel.
use crate::{
    bus_log,
    data_log::{self, book, Filter, Tab},
};
use makepad_widgets::{
    makepad_platform::thread::{Class, TaskHandle},
    *,
};
use std::{
    io,
    path::PathBuf,
    time::{Duration, Instant},
};

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    mod.widgets.LogGrid = set_type_default() do #(LogGrid::register_widget(vm)){
        width: Fill height: Fill
        grid := DataGrid{
            width: Fill height: Fill rows: 0 cols: 12 row_header_width: 44.0
            default_col_width: 96.0 default_row_height: 26.0 zebra_stripes: true
        }
    }
    let Bar = View{width: Fill height: Fit flow: Right spacing: 8 align: Align{y: 0.5}}
    let Key = Button{width: Fit height: 32}
    let TabKey = Key{
        draw_bg +: {
            active: instance(0.0)
            pixel: fn() {
                let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, self.draw_pass.dpi_factor)
                sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, 5.0)
                sdf.fill(mix(#x273431, #x255a46, self.active))
                sdf.stroke(mix(#x45605a, #x72c79e, self.active), 1.0)
                return sdf.result
            }
        }
        draw_text +: {color: #xeef7f3 color_hover: #xffffff}
    }
    let Readout = Label{width: Fill draw_text.color: #xe2ece7 draw_text.text_style: theme.font_regular{font_size: 11}}
    mod.widgets.DsoLogWindow = Window{
        create_on_start: false window.title: "DSO Data Log" window.inner_size: vec2(1030, 550)
        body +: {
            show_bg: true draw_bg.color: #x192421
            flow: Down spacing: 10 padding: 12
            Bar{
                log_record := Key{text: "Start"}
                log_counts := Readout{text: "Stopped"}
                log_clear := Key{text: "Clear…"}
                log_cancel := Key{visible: false text: "Cancel"}
                log_save := Key{text: "Save CSV"}
            }
            Bar{
                log_measure := TabKey{text: "Measurements"}
                log_events := TabKey{text: "Decoded bus events"}
                log_filter := Key{visible: false text: "All events"}
            }
            log_source := Readout{text: "Calibrated channel measurements"}
            log_table := LogGrid{}
            log_message := Readout{text: "CSV destination · Documents / Makepad DSO"}
        }
    }
}

#[derive(Script, ScriptHook, Widget)]
struct LogGrid {
    #[deref]
    view: View,
    #[rust]
    tab: Tab,
    #[rust]
    filter: Filter,
    #[rust]
    labels: Option<Tab>,
}
impl Widget for LogGrid {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        while let Some(step) = self.view.draw_walk(cx, scope, walk).step() {
            if let Some(mut grid) = step.as_data_grid().borrow_mut() {
                let n = book().lock().unwrap().count(self.tab, self.filter);
                grid.set_grid_size(n, self.tab.headers().len());
                if self.labels != Some(self.tab) {
                    self.labels = Some(self.tab);
                    grid.set_col_labels(self.tab.headers().iter().map(|s| s.to_string()).collect());
                    let widths: &[f64] = match self.tab {
                        Tab::Measurements => &[
                            115., 80., 76., 105., 105., 105., 105., 105., 105., 132., 118., 72.,
                        ],
                        Tab::Events => &[
                            115., 78., 74., 112., 86., 72., 70., 68., 136., 138., 138., 255., 116.,
                            72., 90., 90., 232.,
                        ],
                    };
                    for (i, &w) in widths.iter().enumerate() {
                        grid.set_col_width(i, w);
                    }
                }
                let mut cached = None;
                while let Some(cell) = grid.next_cell(cx) {
                    if cached.as_ref().map(|(i, _)| *i) != Some(cell.row) {
                        cached = book()
                            .lock()
                            .unwrap()
                            .row(self.tab, self.filter, cell.row)
                            .cloned()
                            .map(|r| (cell.row, r));
                    }
                    if let Some((_, r)) = &cached {
                        grid.cell_text(cx, &cell, &r.display_cell(cell.col));
                    }
                }
            }
        }
        DrawStep::done()
    }
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        self.view.handle_event(cx, event, scope);
    }
}

#[derive(Default)]
pub struct DesktopLog {
    open: bool,
    focused: bool,
    tab: Tab,
    filter: Filter,
    confirm: bool,
    collector: bus_log::Collector,
    pending: Option<bus_log::Batch>,
    export: Option<TaskHandle<io::Result<PathBuf>>>,
    notice: String,
    last_paint: Option<Instant>,
    last_size: Option<(Tab, Filter, usize)>,
    last_recording: Option<bool>,
}
impl DesktopLog {
    pub fn local_input(&mut self, cx: &mut Cx, ui: &WidgetRef, event: &Event) -> bool {
        if !self.open {
            return false;
        }
        let window = ui.window(cx, ids!(log_window));
        let Some(id) = window.window_id() else {
            return false;
        };
        let local = match event {
            Event::WindowGotFocus(w) => {
                self.focused = *w == id;
                *w == id
            }
            Event::WindowLostFocus(w) => {
                if *w == id {
                    self.focused = false;
                }
                *w == id
            }
            Event::WindowCloseRequested(e) if e.window_id == id => {
                e.accept_close.set(false);
                window.set_visible(cx, false);
                self.open = false;
                self.focused = false;
                self.confirm = false;
                return true;
            }
            Event::MouseDown(e) => e.window_id == id,
            Event::MouseUp(e) => e.window_id == id,
            Event::MouseMove(e) => e.window_id == id,
            Event::Scroll(e) => e.window_id == id,
            Event::TouchUpdate(e) => e.window_id == id,
            Event::KeyDown(_) | Event::KeyUp(_) | Event::TextCopy(_) | Event::TextInput(_) => {
                self.focused
            }
            _ => false,
        };
        if local {
            ui.widget(cx, ids!(log_window))
                .handle_event(cx, event, &mut Scope::empty());
        }
        local
    }
    pub fn actions(
        &mut self,
        cx: &mut Cx,
        ui: &WidgetRef,
        panel: &WidgetRef,
        actions: &Actions,
    ) -> bool {
        if panel.button(cx, ids!(data_log_open)).clicked(actions) {
            ui.window(cx, ids!(log_window)).show(cx);
            self.open = true;
            self.focused = true;
            self.last_paint = None;
            self.last_size = None;
            self.refresh(cx, ui, panel);
            return true;
        }
        if !self.open {
            return false;
        }
        let mut acted = false;
        for id in ui.clicks(cx, actions) {
            let confirm = std::mem::take(&mut self.confirm);
            match id {
                id!(log_cancel) => {}
                id!(log_clear) if confirm => {
                    self.collector.reset();
                    self.pending = None;
                    *book().lock().unwrap() = Default::default();
                    self.notice = "Log cleared".into();
                }
                id!(log_clear) => self.confirm = true,
                id!(log_record) => {
                    let mut b = book().lock().unwrap();
                    if b.recording {
                        b.recording = false;
                    } else if b.limit.is_empty() && !self.collector.draining() {
                        b.start(crate::inst(cx).capture.as_ref());
                        self.last_size = None;
                    }
                }
                id!(log_measure) => self.tab = Tab::Measurements,
                id!(log_events) => self.tab = Tab::Events,
                id!(log_filter) => self.filter = crate::cycle(&[Filter::All, Filter::Framing, Filter::Errors], self.filter),
                id!(log_save) => self.save(cx),
                _ => {
                    self.confirm = confirm;
                    continue;
                }
            }
            acted = true;
        }
        if acted {
            self.refresh(cx, ui, panel);
        }
        acted
    }
    fn save(&mut self, cx: &mut Cx) {
        if self.export.is_some() {
            return;
        }
        let (tab, filter) = (self.tab, self.filter);
        let rows = book().lock().unwrap().snapshot(tab, filter);
        let count = rows.len();
        self.notice = match cx.task_pool().submit(Class::Background, move || data_log::export(rows, tab, filter)) {
            Ok(job) => {
                self.export = Some(job);
                format!("Saving {count} rows…")
            }
            Err(e) => format!("CSV export failed · {e}"),
        };
    }
    pub fn tick(&mut self, cx: &mut Cx, ui: &WidgetRef, panel: &WidgetRef) {
        if !self.open && self.last_recording.is_none() {
            return;
        }
        let recording = book().lock().unwrap().recording;
        if let Some(batch) = self.collector.poll(cx, recording) {
            // Publish only whole decoded records, including transactions that span worker batches.
            if batch.first_event == 0 {
                self.pending = Some(batch);
            } else if let Some(b) = &mut self.pending {
                if b.hardware == batch.hardware
                    && b.session == batch.session
                    && b.events.len() == batch.first_event
                {
                    b.events.extend(batch.events);
                } else {
                    self.pending = None;
                }
            }
            if self
                .pending
                .as_ref()
                .is_some_and(|b| b.events.len() == b.total_events)
            {
                book().lock().unwrap().append(self.pending.take().unwrap());
            }
        }
        if let Some(done) = self.export.as_mut().and_then(|j| j.try_take()) {
            self.export = None;
            self.notice = match done
                .map_err(|e| e.to_string())
                .and_then(|r| r.map_err(|e| e.to_string()))
            {
                Ok(path) => format!("Saved · {}", path.display()),
                Err(e) => format!("CSV export failed · {e}"),
            };
            self.last_paint = None;
        }
        if self
            .last_paint
            .is_none_or(|t| t.elapsed() >= Duration::from_millis(125))
        {
            self.refresh(cx, ui, panel);
        }
    }
    fn refresh(&mut self, cx: &mut Cx, ui: &WidgetRef, panel: &WidgetRef) {
        self.last_paint = Some(Instant::now());
        let b = book().lock().unwrap();
        let recording = b.recording;
        let measurements = b.count(Tab::Measurements, Filter::All);
        let events = b.count(Tab::Events, Filter::All);
        let shown = b.count(self.tab, self.filter);
        let limit = b.limit.clone();
        drop(b);
        if self.last_recording != Some(recording) {
            self.last_recording = Some(recording);
            panel.ui(cx).text(id!(data_log_open), if recording { "Data log   ·   Recording" } else { "Data log" });
        }
        if !self.open {
            return;
        }
        let draining = !recording && self.collector.draining();
        let events_tab = self.tab == Tab::Events;
        let state = if recording {
            "Recording"
        } else if draining {
            "Finishing decode"
        } else {
            "Stopped"
        };
        let source = if !limit.is_empty() {
            limit.clone()
        } else if !events_tab {
            "Acquisition elapsed time and calibrated channel voltages".into()
        } else {
            format!("Latest observed bus record · {}   ·   {shown} shown   ·   {} superseded / {} unsupported · Setup in Logic › Bus decode",
                if self.collector.status.is_empty() {"Waiting for acquisition"} else {&self.collector.status},
                self.collector.skipped_records,self.collector.unsupported_records)
        };
        let message = if self.confirm {
            "Clear both tabs and stop recording? Save Measurements and All events first to keep the full log."
        } else if !self.notice.is_empty() {
            &self.notice
        } else {
            "CSV destination · Documents / Makepad DSO"
        };
        ui.ui(cx)
            .text(id!(log_record), if recording { "Stop" } else { "Start" })
            .enable(id!(log_record), limit.is_empty() && !draining)
            .text(id!(log_clear), if self.confirm { "Confirm clear" } else { "Clear…" })
            .enable(id!(log_clear), measurements + events > 0 || recording || !limit.is_empty())
            .show(id!(log_cancel), self.confirm)
            .active(id!(log_measure), !events_tab)
            .active(id!(log_events), events_tab)
            .text(id!(log_filter), self.filter.label())
            .show(id!(log_filter), events_tab)
            .text(id!(log_save), if events_tab && self.filter != Filter::All { "Save filtered CSV" } else { "Save CSV" })
            .enable(id!(log_save), shown > 0 && self.export.is_none() && !draining)
            .text(id!(log_counts), format_args!("{state}   ·   {measurements} measurements   ·   {events} bus events"))
            .text(id!(log_source), source)
            .text(id!(log_message), message);
        let size = (self.tab, self.filter, shown);
        if self.last_size != Some(size) {
            // A whole decoder batch can land on the same tick that draining ends.
            // Growth of the current view also follows that final accepted record.
            let grew = self.last_size.is_some_and(|(tab, filter, rows)| {
                tab == self.tab && filter == self.filter && shown > rows
            });
            self.last_size = Some(size);
            let table = ui.widget(cx, ids!(log_table));
            if let Some(mut grid) = table.borrow_mut::<LogGrid>() {
                grid.tab = self.tab;
                grid.filter = self.filter;
                if shown > 0 && (recording || draining || grew) {
                    let data = grid.view.data_grid(cx, ids!(grid));
                    // Set the extent before the next layout clamps the scroll position.
                    data.set_grid_size(shown, self.tab.headers().len());
                    data.set_scroll(cx, dvec2(data.scroll_pos().x, f64::MAX));
                }
            }
            table.redraw(cx);
        }
    }
}
