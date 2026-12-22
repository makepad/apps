//! A QR code: dark modules on white with the 4-module quiet zone a
//! scanner needs. The module pitch is a whole number of points and the origin
//! is snapped, so module edges stay sharp.
#[cfg(not(target_arch = "wasm32"))]
use makepad_device_pair::qr::QrMatrix;
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*

    mod.widgets.DsoQrViewBase = #(DsoQrView::register_widget(vm))

    mod.widgets.DsoQrView = set_type_default() do mod.widgets.DsoQrViewBase{
        width: 196
        height: 196
        draw_module +: {color: #fff}
    }
}

/// Modules of white margin on every side.
const QUIET_ZONE: usize = 4;

/// The module pitch, top-left and side of the white square centred in `rect`.
fn placement(modules: usize, rect: Rect) -> (f64, Vec2d, f64) {
    let cells = (modules + 2 * QUIET_ZONE) as f64;
    let side = rect.size.x.min(rect.size.y);
    let pitch = (side / cells).floor().max(1.0);
    let full = pitch * cells;
    let at = dvec2(
        (rect.pos.x + (rect.size.x - full) * 0.5).floor(),
        (rect.pos.y + (rect.size.y - full) * 0.5).floor(),
    );
    (pitch, at, full)
}

/// Each row's dark modules as `(x, y, length)`, one quad per run.
#[cfg(not(target_arch = "wasm32"))]
fn dark_runs(size: usize, dark: impl Fn(usize, usize) -> bool) -> Vec<(usize, usize, usize)> {
    let mut runs = Vec::new();
    for y in 0..size {
        let mut x = 0;
        while x < size {
            let start = x;
            while x < size && dark(x, y) {
                x += 1;
            }
            if x > start {
                runs.push((start, y, x - start));
            } else {
                x += 1;
            }
        }
    }
    runs
}

#[derive(Script, ScriptHook, Widget)]
pub struct DsoQrView {
    #[uid]
    uid: WidgetUid,
    #[source]
    source: ScriptObjectRef,
    #[walk]
    walk: Walk,
    #[redraw]
    #[area]
    area: Area,
    #[live]
    draw_module: DrawColor,
    #[rust]
    modules: usize,
    #[cfg(not(target_arch = "wasm32"))]
    #[rust]
    text: String,
    #[rust]
    runs: Vec<(usize, usize, usize)>,
}

impl DsoQrView {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_matrix(&mut self, cx: &mut Cx, matrix: Option<&QrMatrix>) {
        let (modules, runs) = matrix.map(|m| (m.size(), dark_runs(m.size(), |x, y| m.get(x, y)))).unwrap_or_default();
        self.show(cx, modules, runs);
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn show(&mut self, cx: &mut Cx, modules: usize, runs: Vec<(usize, usize, usize)>) {
        if (self.modules, &self.runs) != (modules, &runs) {
            (self.modules, self.runs) = (modules, runs);
            self.area.redraw(cx);
        }
    }
}

impl Widget for DsoQrView {
    fn handle_event(&mut self, _cx: &mut Cx, _event: &Event, _scope: &mut Scope) {}

    // No `text`: a code may hold a one-time link, which no script should read back.
    fn set_bound(&mut self, cx: &mut Cx, prop: LiveId, value: &BoundValue) -> bool {
        if prop != live_id!(text) { return false; }
        value.with_text(|text| self.set_text(cx, text));
        true
    }

    /// Shows `v` as a code. A text no code holds, or none, shows nothing.
    #[cfg(not(target_arch = "wasm32"))]
    fn set_text(&mut self, cx: &mut Cx, v: &str) {
        if self.text == v { return; }
        self.text = v.to_owned();
        let code = if v.is_empty() { None } else { makepad_qr::Qr::encode(v.as_bytes()).ok() };
        let (modules, runs) = code.map(|qr| (qr.size, dark_runs(qr.size, |x, y| qr.get(x, y)))).unwrap_or_default();
        self.show(cx, modules, runs);
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle_with_area(&mut self.area, walk);
        if self.modules == 0 {
            return DrawStep::done();
        }
        let (pitch, at, full) = placement(self.modules, rect);
        self.draw_module.color = vec4(1.0, 1.0, 1.0, 1.0);
        self.draw_module.draw_abs(cx, Rect { pos: at, size: dvec2(full, full) });
        self.draw_module.color = vec4(0.0, 0.0, 0.0, 1.0);
        let quiet = QUIET_ZONE as f64;
        for &(x, y, len) in &self.runs {
            let pos = dvec2(
                at.x + (x as f64 + quiet) * pitch,
                at.y + (y as f64 + quiet) * pitch,
            );
            let size = dvec2(len as f64 * pitch, pitch);
            self.draw_module.draw_abs(cx, Rect { pos, size });
        }
        DrawStep::done()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pairing_code_fits_with_sharp_modules_and_its_quiet_zone() {
        let matrix = QrMatrix::encode(
            b"makepad-scope://pair?h=192.0.2.200&p=5560&c=482917&fp=a1b2c3d4e5f60718a1b2c3d4e5f60718",
        )
        .unwrap();
        let size = matrix.size();
        let mut covered = vec![false; size * size];
        for (x, y, len) in dark_runs(size, |x, y| matrix.get(x, y)) {
            for x in x..x + len {
                assert!(matrix.get(x, y) && !std::mem::replace(&mut covered[y * size + x], true));
            }
        }
        for i in 0..size * size {
            assert_eq!(covered[i], matrix.get(i % size, i / size));
        }
        let rect = Rect { pos: dvec2(10.3, 20.7), size: dvec2(200.0, 200.0) };
        let (pitch, at, full) = placement(size, rect);
        assert!(pitch >= 3.0 && pitch.fract() == 0.0, "{pitch}");
        assert_eq!((at.x.fract(), at.y.fract()), (0.0, 0.0));
        assert_eq!(full, pitch * (size + 8) as f64);
        assert!(full <= 200.0 && at.x >= 10.0 && at.y >= 20.0);
    }

    #[test]
    fn a_code_follows_its_bound_text_and_gives_none_back() {
        let (mut cx, mut app) = crate::panels::panel_app();
        app.prewarm_boot_settings(&mut cx);
        let code = app.panel.widget(&cx, ids!(web_url_qr));
        let modules = || code.borrow::<DsoQrView>().unwrap().modules;
        assert!(code.set_bound(&mut cx, live_id!(text), &BoundValue::Text("http://192.0.2.200/".into())));
        assert!(modules() > 0 && code.text().is_empty());
        assert!(code.set_bound(&mut cx, live_id!(text), &BoundValue::Nil));
        assert_eq!(modules(), 0);
    }
}
