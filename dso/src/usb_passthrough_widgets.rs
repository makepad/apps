//! The drawn parts of USB passthrough: the front devices, the packet log and the bytes of the
//! selected packet. Each reads its state from the panel.
#![forbid(unsafe_code)]
use crate::{
    app_actions::is_tap,
    readout::{rewrite, TextLines},
    usb_decode::{endpoint, Kind},
    usb_gadget_panel::Panel,
    usb_passthrough::{classes, protection, route, speed},
    usb_strip::{mix, Skin},
    usb_sync::{seconds_between, signed_time},
    Instrument,
};
use makepad_os_dwc3_gadget::port::FrontDeviceInfo;
use makepad_widgets::*;
use std::fmt::{self, Write};

pub const DEVICE_ROW: f64 = 66.;

script_mod! {
    use mod.prelude.widgets_internal.*
    set_type_default() do #(DrawUsbPlate::script_shader(vm)){
        ..mod.draw.DrawQuad
        pixel: fn(){
            let sdf = Sdf2d.viewport_px(self.pos * self.rect_size, self.draw_pass.dpi_factor)
            sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, self.radius)
            sdf.fill_keep(self.face)
            sdf.stroke(self.edge, 1.0)
            return sdf.result
        }
    }
    mod.widgets.UsbFrontList = set_type_default() do #(UsbFrontList::register_widget(vm)){
        width: Fill height: Fill
        draw_text +: {text_style: theme.font_regular{font_size: 12}}
        draw_bold +: {text_style: theme.font_bold{font_size: 12}}
    }
    mod.widgets.UsbPacketLog = set_type_default() do #(UsbPacketLog::register_widget(vm)){
        width: Fill height: Fill
        draw_text +: {text_style: theme.font_code{font_size: 9.5}}
    }
    mod.widgets.UsbPacketDetail = set_type_default() do #(UsbPacketDetail::register_widget(vm)){
        width: Fill height: Fill
        draw_text +: {text_style: theme.font_code{font_size: 9.5}}
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawUsbPlate {
    #[deref] draw_super: DrawQuad,
    #[live] face: Vec4f,
    #[live] edge: Vec4f,
    #[live] radius: f32,
}
impl DrawUsbPlate {
    pub(crate) fn put(&mut self, cx: &mut Cx2d, x: f64, y: f64, w: f64, h: f64, radius: f64, face: Vec4f, edge: Vec4f) {
        (self.face, self.edge, self.radius) = (face, edge, radius as f32);
        self.draw_abs(cx, Rect { pos: dvec2(x, y), size: dvec2(w, h) });
    }
}

/// The advance of a line, and its height.
pub(crate) fn size(cx: &mut Cx2d, draw: &DrawText, text: &str) -> Vec2d {
    let s = draw.layout(cx, 0., 0., None, false, Align::default(), text).size_in_lpxs;
    dvec2(f64::from(s.width), f64::from(s.height))
}
/// A line from `x`, centred on `y`, cut where its room ends.
pub(crate) fn write(cx: &mut Cx2d, draw: &mut DrawText, x: f64, y: f64, room: f64, ink: Vec4f, text: &str) -> f64 {
    let s = size(cx, draw, text);
    draw.color = ink;
    if s.x <= room {
        draw.draw_abs(cx, dvec2(x, (y - s.y * 0.5).round()), text);
        return s.x;
    }
    // Close from the average advance; a proportional line then loses a letter or two more.
    let mut keep = ((text.chars().count() as f64 * room / s.x) as usize).saturating_sub(1);
    let dots = size(cx, draw, "…").x;
    loop {
        let cut = text.char_indices().nth(keep).map_or(text, |(end, _)| &text[..end]);
        let wide = if cut.is_empty() { 0. } else { size(cx, draw, cut).x };
        if wide + dots <= room {
            let y = (y - s.y * 0.5).round();
            if !cut.is_empty() { draw.draw_abs(cx, dvec2(x, y), cut); }
            draw.draw_abs(cx, dvec2(x + wide, y), "…");
        }
        if wide + dots <= room || keep == 0 { return wide + dots; }
        keep -= 1;
    }
}
pub(crate) fn skin(cx: &Cx2d) -> Option<Skin> {
    Some(Skin::new(cx.get_global_ref::<Instrument>()?.theme))
}

// ---- the front devices ----------------------------------------------------------------------------

#[derive(Script, ScriptHook, Widget)]
pub struct UsbFrontList {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[area] #[rust] area: Area,
    #[redraw] #[live] draw_plate: DrawUsbPlate,
    #[live] draw_text: DrawText,
    #[live] draw_bold: DrawText,
    #[rust] offset: f64,
    #[rust] drag_from: Option<(f64, f64)>,
    #[rust] devices: Vec<FrontDeviceInfo>,
    #[rust] line: String,
    /// The buttons that can be pressed, by device.
    #[rust] buttons: Vec<(Rect, u32)>,
}
impl UsbFrontList {
    fn button_at(&self, at: Vec2d) -> Option<u32> {
        self.buttons.iter().find(|b| b.0.contains(at)).map(|b| b.1)
    }
}
impl Widget for UsbFrontList {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _: &mut Scope) {
        match event.hits(cx, self.area) {
            Hit::FingerDown(e) if e.is_primary_hit() => self.drag_from = Some((e.abs.y, self.offset)),
            Hit::FingerMove(e) => {
                let Some((y, offset)) = self.drag_from else { return };
                self.offset = offset + y - e.abs.y;
            }
            Hit::FingerUp(e) => {
                self.drag_from = None;
                let Some(dev_id) = self.button_at(e.abs).filter(|_| is_tap(&e)) else { return };
                let Some(panel) = Panel::from_cx(cx).filter(|p| p.reachable) else { return };
                panel.with_passthrough(|usb, port, status| usb.toggle(port, status, dev_id));
            }
            Hit::FingerScroll(e) => self.offset += e.scroll.y,
            Hit::FingerHoverIn(e) | Hit::FingerHoverOver(e) => {
                cx.set_cursor(if self.button_at(e.abs).is_some() { MouseCursor::Hand } else { MouseCursor::Default });
                return;
            }
            _ => return,
        }
        self.area.redraw(cx);
    }
    fn draw_walk(&mut self, cx: &mut Cx2d, _: &mut Scope, walk: Walk) -> DrawStep {
        cx.begin_turtle(walk, Layout { clip_x: true, clip_y: true, ..Default::default() });
        let area = cx.turtle().rect();
        self.buttons.clear();
        let Some(skin) = skin(cx) else {
            cx.end_turtle_with_area(&mut self.area);
            return DrawStep::done();
        };
        self.devices.clear();
        let (forwarding, able) = {
            let usb = &cx.get_global::<Instrument>().usb_gadget.passthrough;
            self.devices.extend_from_slice(&usb.devices);
            (usb.forwarding(), usb.able)
        };
        // The one that goes comes first, also where the list has room for one row, and the ones
        // that never can come last.
        self.devices.sort_by_key(|d| (forwarding != Some(d.dev_id), protection(d.protected).is_some()));
        self.offset = self.offset.clamp(0., (self.devices.len() as f64 * DEVICE_ROW - area.size.y).max(0.));
        if self.devices.is_empty() {
            let text = if able { "Plug a device into the front USB port" } else { "Front devices need a newer system image" };
            self.draw_plate.put(cx, area.pos.x, area.pos.y, area.size.x, 48f64.min(area.size.y), 8., skin.card, skin.edge);
            write(cx, &mut self.draw_text, area.pos.x + 12., area.pos.y + 24., area.size.x - 24., skin.dim, text);
        }
        let amber = skin.ink(Kind::Setup);
        for (i, d) in self.devices.iter().enumerate() {
            let (x, y) = (area.pos.x, area.pos.y + i as f64 * DEVICE_ROW - self.offset);
            if y + DEVICE_ROW < area.pos.y || y > area.pos.y + area.size.y {
                continue;
            }
            let (w, h) = (area.size.x, DEVICE_ROW - 6.);
            let on = forwarding == Some(d.dev_id);
            let locked = protection(d.protected);
            self.draw_plate.put(cx, x, y, w, h, 8., skin.card, if on { skin.accent } else { skin.edge });
            let button = if locked.is_some() { 150. } else if on { 134. } else { 96. };
            let room = w - button - 26.;
            let mid = y + h * 0.5;
            // Name and numbers, then where it is and how fast.
            let name = if d.name().is_empty() { "USB device" } else { d.name() };
            write(cx, &mut self.draw_bold, x + 12., y + 13., room, skin.text, name);
            let what = rewrite(&mut self.line, format_args!("{:04X}:{:04X}  {}", d.vendor, d.product, classes(d)));
            self.draw_text.text_style.font_size = 10.;
            write(cx, &mut self.draw_text, x + 12., y + 30., room, skin.dim, what);
            self.draw_text.text_style.font_size = 9.;
            let mut left = x + 12.;
            for (is_speed, ink) in [(false, skin.dim), (true, skin.ink(if d.speed >= 3 { Kind::In } else { Kind::Bus }))] {
                let badge = if is_speed { speed(d) } else { rewrite(&mut self.line, route(d)) };
                let bw = size(cx, &self.draw_text, badge).x + 10.;
                if left + bw > x + 12. + room { break; }
                self.draw_plate.put(cx, left, y + 40., bw, 15., 4., mix(skin.card, ink, 0.14), mix(skin.card, ink, 0.5));
                write(cx, &mut self.draw_text, left + 5., y + 47.5, bw, ink, badge);
                left += bw + 5.;
            }
            let r = Rect { pos: dvec2(x + w - button - 8., mid - 21.), size: dvec2(button, 42.) };
            let (text, face, edge, ink) = match locked {
                Some(why) => (why, mix(skin.card, amber, 0.12), mix(skin.card, amber, 0.6), amber),
                None if on => ("Forwarding · Stop", skin.accent, skin.accent, skin.on_ink()),
                None if able => ("Forward", mix(skin.card, skin.accent, 0.18), skin.accent, skin.text),
                None => ("Forward", skin.card, skin.edge, skin.dim),
            };
            self.draw_plate.put(cx, r.pos.x, r.pos.y, r.size.x, r.size.y, 7., face, edge);
            self.draw_text.text_style.font_size = if locked.is_some() { 10. } else { 11.5 };
            let lock = if locked.is_some() { 16. } else { 0. };
            let tw = size(cx, &self.draw_text, text).x;
            let tx = r.pos.x + (r.size.x - tw - lock) * 0.5;
            if lock > 0. {
                // A padlock: the shackle, then the body over its lower half.
                self.draw_plate.put(cx, tx + 2., mid - 7., 7., 9., 3.5, face, ink);
                self.draw_plate.put(cx, tx, mid - 2., 11., 8., 1.5, ink, ink);
            } else if able {
                self.buttons.push((r, d.dev_id));
            }
            write(cx, &mut self.draw_text, tx + lock, mid, r.size.x, ink, text);
        }
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}

// ---- the log --------------------------------------------------------------------------------------

#[derive(Script, ScriptHook, Widget)]
pub struct UsbPacketLog {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[area] #[rust] area: Area,
    #[redraw] #[live] draw_plate: DrawUsbPlate,
    #[live] draw_text: DrawText,
    /// The packet at the bottom edge and how much of it is below; `None` follows the newest.
    #[rust] anchor: Option<(u32, f64)>,
    #[rust] drag_from: Option<(f64, f64)>,
    /// Pixels to move at the next draw, up being older.
    #[rust] moved: f64,
    #[rust] rows: Vec<(Rect, u32)>,
    /// The places in the log of the packets that pass the filter.
    #[rust] passed: Vec<usize>,
    #[rust] shown: Vec<Row>,
    /// The time, the place and the text of each row shown.
    #[rust] texts: TextLines,
}
#[derive(Clone, Copy)]
struct Row { seq: u32, kind: Kind, selected: bool, triggered: bool }
impl UsbPacketLog {
    const ROW: f64 = 30.;
}
impl Widget for UsbPacketLog {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _: &mut Scope) {
        match event.hits(cx, self.area) {
            Hit::FingerDown(e) if e.is_primary_hit() => self.drag_from = Some((e.abs.y, 0.)),
            Hit::FingerMove(e) => {
                let Some((y, _)) = self.drag_from else { return };
                self.moved += e.abs.y - y;
                self.drag_from = Some((e.abs.y, 0.));
            }
            Hit::FingerUp(e) => {
                self.drag_from = None;
                let Some(seq) = self.rows.iter().find(|r| r.0.contains(e.abs)).map(|r| r.1).filter(|_| is_tap(&e)) else { return };
                cx.get_global::<Instrument>().select_usb_packet(seq, false);
            }
            Hit::FingerScroll(e) => self.moved -= e.scroll.y,
            _ => return,
        }
        self.area.redraw(cx);
    }
    fn draw_walk(&mut self, cx: &mut Cx2d, _: &mut Scope, walk: Walk) -> DrawStep {
        cx.begin_turtle(walk, Layout { clip_x: true, clip_y: true, ..Default::default() });
        let area = cx.turtle().rect();
        self.rows.clear();
        let Some(skin) = skin(cx) else {
            cx.end_turtle_with_area(&mut self.area);
            return DrawStep::done();
        };
        self.draw_plate.put(cx, area.pos.x, area.pos.y, area.size.x, area.size.y, 6., skin.page, skin.edge);
        let shown = (area.size.y / Self::ROW).max(1.);
        let mut below = 0.;
        self.shown.clear();
        self.texts.clear();
        let empty = {
            let usb = &mut cx.get_global::<Instrument>().usb_gadget.passthrough;
            let all = &mut self.passed;
            all.clear();
            all.extend(usb.log.iter().enumerate().filter(|(_, p)| usb.filter.takes(p)).map(|(at, _)| at));
            let start = usb.log.front().map_or(0, |p| p.event.seq);
            let after = |seq: u32| all.partition_point(|&at| usb.log[at].event.seq.wrapping_sub(start) <= seq.wrapping_sub(start));
            // `end` counts rows from the oldest to the bottom edge.
            let last = all.len() as f64;
            let least = last.min(shown);
            let mut end = self.anchor.map_or(last, |(seq, rest)| after(seq) as f64 - rest);
            end -= std::mem::take(&mut self.moved) / Self::ROW;
            if usb.reveal {
                if let Some(at) = usb.selected.map(after) {
                    let at = at as f64;
                    if at > end || at - 1. < end - shown {
                        end = at + (shown * 0.5).floor();
                    }
                }
            }
            end = end.clamp(least, last);
            let whole = end.ceil();
            self.anchor = (end < last - 0.01).then(|| all.get(whole as usize - 1).map(|&at| (usb.log[at].event.seq, whole - end))).flatten();
            let first = (end - shown).floor().max(0.) as usize;
            if last > shown { below = whole - end; }
            let selected = usb.selected;
            let origin = usb.log.front().map_or(0, |p| p.event.t_ns);
            for &at in &all[first.min(whole as usize)..whole as usize] {
                let p = &usb.log[at];
                self.shown.push(Row { seq: p.event.seq, kind: p.kind, selected: selected == Some(p.event.seq), triggered: p.triggered() });
                self.texts.push(format_args!("{:.6}", seconds_between(origin, p.event.t_ns)));
                self.texts.push(fmt::from_fn(|f| if p.kind == Kind::Bus { Ok(()) } else { write!(f, "EP{:02X}", endpoint(&p.event)) }));
                self.texts.push(&p.decoded.text);
            }
            let empty = if usb.log.is_empty() {
                if usb.forwarding().is_some() { "Waiting for the first packet" } else { "Forward a device to log its packets" }
            } else {
                "No packet passes the filter"
            };
            usb.reveal = false;
            empty
        };
        let (rows, texts) = (&self.shown, &self.texts);
        if rows.is_empty() {
            write(cx, &mut self.draw_text, area.pos.x + 12., area.pos.y + area.size.y * 0.5, area.size.x - 24., skin.dim, empty);
        }
        // A log that does not fill its room starts at the top; a longer one ends at the bottom.
        let full = rows.len() as f64 * Self::ROW + 4. > area.size.y;
        let top = if full { area.pos.y + area.size.y - (rows.len() as f64 - below) * Self::ROW } else { area.pos.y + 2. };
        let narrow = area.size.x < 520.;
        for (i, row) in rows.iter().enumerate() {
            let (x, y) = (area.pos.x, top + i as f64 * Self::ROW);
            let mid = y + Self::ROW * 0.5;
            let ink = skin.ink(row.kind);
            if row.selected {
                self.draw_plate.put(cx, x + 2., y + 1., area.size.x - 4., Self::ROW - 2., 5., mix(skin.page, skin.accent, 0.24), skin.accent);
            }
            let mut left = x + 10.;
            if !narrow {
                write(cx, &mut self.draw_text, left, mid, 76., skin.dim, texts.get(3 * i));
                left += 80.;
            }
            self.draw_plate.put(cx, left, mid - 9., 46., 18., 5., mix(skin.page, ink, 0.2), mix(skin.page, ink, 0.6));
            let tw = size(cx, &self.draw_text, row.kind.name()).x;
            write(cx, &mut self.draw_text, left + (46. - tw) * 0.5, mid, 46., ink, row.kind.name());
            left += 53.;
            write(cx, &mut self.draw_text, left, mid, 36., skin.dim, texts.get(3 * i + 1));
            left += 38.;
            let mut room = area.pos.x + area.size.x - left - 10.;
            if row.triggered {
                room -= 48.;
                self.draw_plate.put(cx, left + room + 4., mid - 8., 44., 16., 4., skin.accent, skin.accent);
                write(cx, &mut self.draw_text, left + room + 10., mid, 38., skin.on_ink(), "TRIG");
            }
            write(cx, &mut self.draw_text, left, mid, room, skin.text, texts.get(3 * i + 2));
            self.rows.push((Rect { pos: dvec2(x, y), size: dvec2(area.size.x, Self::ROW) }, row.seq));
        }
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}

// ---- the selected packet ----------------------------------------------------------------------------

#[derive(Script, ScriptHook, Widget)]
pub struct UsbPacketDetail {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[area] #[rust] area: Area,
    #[redraw] #[live] draw_plate: DrawUsbPlate,
    #[live] draw_text: DrawText,
    #[rust] offset: f64,
    #[rust] drag_from: Option<(f64, f64)>,
    #[rust] shown: Option<u32>,
    #[rust] title: String,
    #[rust] line: String,
    #[rust] hex: TextLines,
    #[rust] facts: TextLines,
}
/// Offset, sixteen or eight bytes, and their characters.
fn hex_rows(bytes: &[u8], columns: usize, out: &mut TextLines) {
    out.clear();
    for (i, part) in bytes.chunks(columns).enumerate() {
        out.push(fmt::from_fn(|f| {
            write!(f, "{:02X}  ", i * columns)?;
            part.iter().try_for_each(|b| write!(f, "{b:02X} "))?;
            write!(f, "{:w$} ", "", w = (columns - part.len()) * 3)?;
            part.iter().try_for_each(|&b| f.write_char(if b.is_ascii_graphic() || b == b' ' { b.into() } else { '.' }))
        }));
    }
}
impl Widget for UsbPacketDetail {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _: &mut Scope) {
        match event.hits(cx, self.area) {
            Hit::FingerDown(e) if e.is_primary_hit() => self.drag_from = Some((e.abs.y, self.offset)),
            Hit::FingerMove(e) => {
                let Some((y, offset)) = self.drag_from else { return };
                self.offset = offset + y - e.abs.y;
            }
            Hit::FingerUp(_) => self.drag_from = None,
            Hit::FingerScroll(e) => self.offset += e.scroll.y,
            _ => return,
        }
        self.area.redraw(cx);
    }
    fn draw_walk(&mut self, cx: &mut Cx2d, _: &mut Scope, walk: Walk) -> DrawStep {
        cx.begin_turtle(walk, Layout { clip_x: true, clip_y: true, ..Default::default() });
        let area = cx.turtle().rect();
        let Some(skin) = skin(cx) else {
            cx.end_turtle_with_area(&mut self.area);
            return DrawStep::done();
        };
        self.draw_plate.put(cx, area.pos.x, area.pos.y, area.size.x, area.size.y, 6., skin.card, skin.edge);
        let picked = {
            let s = cx.get_global::<Instrument>();
            let frames = s.display_frames();
            let usb = &s.usb_gadget.passthrough;
            let clock = frames.iter().flatten().next().and_then(|f| usb.clock_of(f));
            usb.selection().map(|p| {
                rewrite(&mut self.title, &p.decoded.text);
                self.facts.clear();
                for i in 0..p.decoded.facts.len() { self.facts.push(p.decoded.facts.get(i)); }
                (p.event, p.kind, clock.map(|c| c.time_of(p.event.t_ns)))
            })
        };
        let Some((event, kind, t)) = picked else {
            self.shown = None;
            write(cx, &mut self.draw_text, area.pos.x + 12., area.pos.y + area.size.y * 0.5, area.size.x - 24., skin.dim,
                "Tap a packet for its bytes, its fields and its place on the scope");
            cx.end_turtle_with_area(&mut self.area);
            return DrawStep::done();
        };
        if self.shown.replace(event.seq) != Some(event.seq) {
            self.offset = 0.;
        }
        let cell = size(cx, &self.draw_text, "00000000");
        let (advance, line) = (cell.x / 8., cell.y.ceil() + 2.);
        let columns = if area.size.x >= advance * 72. + 24. { 16 } else { 8 };
        let hex_width = advance * (4 * columns + 5) as f64;
        let (hex, facts) = (&mut self.hex, &self.facts);
        hex_rows(event.preview(), columns, hex);
        if event.wire_len as usize > event.preview().len() {
            hex.push(format_args!("the first {} of {} bytes", event.preview().len(), event.wire_len));
        } else if hex.len() == 0 {
            hex.push("no data");
        }
        let beside = area.size.x >= hex_width + 200.;
        let head = 30.;
        let lines = if beside { hex.len().max(facts.len()) } else { hex.len() + facts.len() };
        self.offset = self.offset.clamp(0., (lines as f64 * line - (area.size.y - head - 8.)).max(0.));
        let (x, body) = (area.pos.x + 12., area.pos.y + head - self.offset);
        let mut at = (if beside { x + hex_width + 16. } else { x }, if beside { body } else { body + hex.len() as f64 * line });
        let visible = |y: f64| y >= area.pos.y + head - 1. && y < area.pos.y + area.size.y;
        for i in 0..hex.len() {
            let y = body + i as f64 * line;
            if visible(y) { write(cx, &mut self.draw_text, x, y + line * 0.5, area.size.x - 24., skin.text, hex.get(i)); }
        }
        for i in 0..facts.len() {
            if visible(at.1) { write(cx, &mut self.draw_text, at.0, at.1 + line * 0.5, area.pos.x + area.size.x - at.0 - 10., skin.dim, facts.get(i)); }
            at.1 += line;
        }
        let place = fmt::from_fn(|f| if kind == Kind::Bus { Ok(()) } else { write!(f, " EP{:02X}  {} B", endpoint(&event), event.wire_len) });
        let mid = area.pos.y + 15.;
        let w = write(cx, &mut self.draw_text, x, mid, area.size.x, skin.ink(kind), rewrite(&mut self.line, format_args!("{}{place}", kind.name()))) + 14.;
        let when = rewrite(&mut self.line, fmt::from_fn(|f| t.map_or(Ok(()), |t| write!(f, "t = {}", signed_time(t)))));
        let right = size(cx, &self.draw_text, when).x;
        write(cx, &mut self.draw_text, x + w, mid, area.size.x - w - right - 40., skin.text, &self.title);
        write(cx, &mut self.draw_text, area.pos.x + area.size.x - right - 12., mid, right + 1., skin.accent, when);
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex_rows(bytes: &[u8], columns: usize) -> Vec<String> {
        let mut out = TextLines::default();
        super::hex_rows(bytes, columns, &mut out);
        (0..out.len()).map(|i| out.get(i).to_owned()).collect()
    }
    #[test]
    fn hex_rows_keep_their_columns() {
        let rows = hex_rows(b"hello\r\n makepad!!", 16);
        assert_eq!(rows[0], "00  68 65 6C 6C 6F 0D 0A 20 6D 61 6B 65 70 61 64 21  hello.. makepad!");
        assert_eq!(rows[1].find('!'), Some(rows[0].len() - 16));
        assert_eq!(hex_rows(&[1, 2], 8), ["00  01 02                    .."]);
        assert!(hex_rows(&[], 16).is_empty());
    }
}
