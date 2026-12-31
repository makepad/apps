//! Calibrated 3D history views. Fixed ring slots hold panel vertices and
//! normals while one index buffer orders the visible strips front to back.
use super::*;
use crate::{desktop_mode::CardKind, desktop_theme::Ink};

/// The drag, in points, that the camera's gain refers to: turning feels the same in every pane.
const ORBIT_SPAN: f64 = 290.;
const BADGE: f64 = 52.;
const TOUCH: f64 = 60.;

#[inline]
pub(super) fn ring_slot(next: usize, slots: usize, age_order: usize) -> usize {
    (next + slots - 1 - age_order) % slots
}

#[inline]
fn slot_center(slot: usize, slots: usize) -> f32 {
    (slot as f32 + 0.5) / slots as f32
}

/// Rectified orthographic projection. Keep the front sweep horizontal so
/// cursors, live samples and the graticule all use the same calibration.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Camera {
    yaw: f64,
    tilt: f64,
}

impl Default for Camera {
    fn default() -> Self { Self { yaw: 0.46, tilt: 0.61 } }
}

impl Camera {
    fn orbit(self, travel: Vec2d) -> Self {
        Self {
            yaw: (self.yaw + 2.4 * travel.x / ORBIT_SPAN).clamp(-0.94, 0.94),
            tilt: (self.tilt - 1.6 * travel.y / ORBIT_SPAN).clamp(0.13, 1.18),
        }
    }

    pub(super) fn project(self, pane: Rect, depth: f64) -> Projection {
        let span = depth.clamp(0.2, 1.0);
        let x = 0.84 * span * self.yaw.tan();
        let y = 1.6 * span * self.tilt.tan() / self.yaw.cos();
        let extent = dvec2(0.92 * pane.size.x, 0.84 * pane.size.y);
        let size = dvec2(extent.x / (1.0 + x.abs()), extent.y / (1.0 + y));
        let shift = dvec2(size.x * x, -size.y * y);
        let pos = pane.pos + (pane.size - size - shift) * 0.5;
        Projection { front: Rect { pos, size }, shift }
    }
}

#[derive(Clone, Copy)]
pub(super) struct Projection {
    pub(super) front: Rect,
    shift: Vec2d,
}

/// GPUs with hardware depth writes draw 3D histories front-to-back for early-Z rejection.
/// Backends without depth writes (e.g. Midgard Mali-T860 on MakepadOS) draw back-to-front
/// so front sweeps paint over older skirts instead of older skirts erasing front sweeps.
pub(super) const FRONT_TO_BACK: bool = !cfg!(makepad_os);

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum SpectrumView {
    #[default]
    Trace,
    Surface,
    Waterfall,
}

#[derive(Clone, Copy)]
enum Handle {
    Orbit,
}

/// The handle that turns the 3D views. The rest of the pane stays free for swipes.
#[derive(Clone, Copy, Debug, PartialEq)]
struct RotateGizmo {
    badge: Rect,
    touch: Rect,
}

impl RotateGizmo {
    /// Takes the first corner below `top`, the end of the pane's header, that no card covers.
    fn place(pane: Rect, top: f64, cards: &[Rect]) -> Option<Self> {
        let end = pane.pos + pane.size;
        let side = BADGE.min(pane.size.x * 0.2).min((end.y - top) * 0.56).floor();
        if side < 32. { return None; }
        let (left, right) = (pane.pos.x + 10., end.x - 10. - side);
        // The last row belongs to the scale.
        let low = (end.y - 28. - side).max(top);
        let reach = ((TOUCH - side) * 0.5).max(4.);
        [(right, top), (left, top), (right, low), (left, low)].into_iter().map(|(x, y)| {
            let badge = rectangle(x, y, side, side);
            let room = (dvec2(pane.pos.x, top - 4.), end);
            Self { badge, touch: badge.add_margin(dvec2(reach, reach)).clip(room) }
        }).find(|g| !cards.iter().any(|card| card.intersects(g.touch)))
    }
}

#[derive(Clone, Copy)]
struct Press {
    digit: DigitId,
    start: Vec2d,
    rect: Rect,
    camera: Camera,
    handle: Handle,
}

impl Press {
    fn turned(&self, pos: Vec2d) -> Camera { self.camera.orbit(pos - self.start) }

    /// The camera after letting go: a tap leaves it alone and a second one resets it.
    fn released(&self, pos: Vec2d, taps: u32, cancelled: bool) -> Camera {
        match taps {
            _ if cancelled => self.camera,
            0 => self.turned(pos),
            2 => Camera::default(),
            _ => self.camera,
        }
    }
}

#[derive(Default)]
pub(super) struct HistoryControls {
    handles: Vec<(Rect, Handle)>,
    press: Option<Press>,
    hover: Option<Rect>,
}

impl HistoryControls {
    pub(super) fn clear(&mut self) { self.handles.clear(); }

    pub(super) fn cancel(&mut self) { self.press = None; }

    fn hit(&self, pos: Vec2d) -> Option<(Rect, Handle)> {
        self.handles.iter().rev().copied().find(|(rect, _)| rect.contains(pos))
    }

    fn press(&mut self, pos: Vec2d, digit: DigitId, camera: Camera) -> bool {
        let Some((rect, handle)) = self.hit(pos) else { return false; };
        self.press = Some(Press { digit, start: pos, rect, handle, camera });
        true
    }

    pub(super) fn is_dragging(&self) -> bool { self.press.is_some() }

    fn accepts(state: &Instrument, stage_active: bool) -> bool {
        !state.touch_locked && (state.focus || state.desk.on || stage_active) && state.raw.source.is_none()
    }
}

impl DsoPlot {
    pub(crate) fn hover_rotate(&mut self, cx: &mut Cx, pos: Option<Vec2d>) {
        if self.controls.handles.is_empty() && self.controls.hover.is_none() { return; }
        let Some(state) = cx.get_global_ref::<Instrument>() else { return; };
        if !HistoryControls::accepts(state, self.stage_active) {
            if self.controls.hover.take().is_some() { self.area.redraw(cx); }
            return;
        }
        let over = pos.and_then(|p| self.controls.hit(p));
        if over.is_some() {
            cx.set_cursor(MouseCursor::Grab);
        }
        let hover = over.map(|(rect, _)| rect);
        if self.controls.hover != hover {
            self.controls.hover = hover;
            self.area.redraw(cx);
        }
    }

    pub(crate) fn press_rotate(&mut self, cx: &mut Cx, pos: Vec2d, digit: DigitId) -> bool {
        if self.controls.press.is_some() { return true; }
        let Some(state) = cx.get_global_ref::<Instrument>() else { return false; };
        if !HistoryControls::accepts(state, self.stage_active) { return false; }
        if self.controls.press(pos, digit, self.camera) {
            self.area.redraw(cx);
            return true;
        }
        false
    }

    pub(crate) fn move_rotate(&mut self, cx: &mut Cx, pos: Vec2d, digit: DigitId) -> bool {
        let Some(p) = self.controls.press.filter(|p| p.digit == digit) else { return false; };
        if matches!(p.handle, Handle::Orbit) {
            cx.set_cursor(MouseCursor::Grabbing);
            self.camera = p.turned(pos);
            self.area.redraw(cx);
        }
        true
    }

    pub(crate) fn release_rotate(&mut self, cx: &mut Cx, pos: Vec2d, digit: DigitId, taps: u32, cancelled: bool) -> bool {
        let Some(p) = self.controls.press.filter(|p| p.digit == digit) else { return false; };
        self.controls.cancel();
        match p.handle {
            Handle::Orbit => self.camera = p.released(pos, taps, cancelled),
        }
        self.area.redraw(cx);
        true
    }

    pub(super) fn history_event(&mut self, cx: &mut Cx, event: &Event) {
        if self.controls.handles.is_empty() && self.controls.press.is_none() && self.controls.hover.is_none() { return; }
        let Some(state) = cx.get_global_ref::<Instrument>() else { return; };
        if !HistoryControls::accepts(state, self.stage_active) {
            self.controls.cancel();
            self.controls.hover = None;
            return;
        }
        let hit = {
            let controls = &self.controls;
            event.hits_with_test(cx, self.area, |pos, rect, _| rect.contains(pos) && controls.hit(pos).is_some())
        };
        match hit {
            Hit::FingerHoverIn(e) | Hit::FingerHoverOver(e) => self.hover_rotate(cx, Some(e.abs)),
            Hit::FingerHoverOut(_) => self.hover_rotate(cx, None),
            Hit::FingerDown(e) if e.is_primary_hit() => { self.press_rotate(cx, e.abs, e.digit_id); }
            Hit::FingerMove(e) => { self.move_rotate(cx, e.abs, e.digit_id); }
            Hit::FingerUp(e) => {
                self.release_rotate(cx, e.abs, e.digit_id, if e.was_tap() { e.tap_count } else { 0 }, e.cancelled);
            }
            _ => {}
        }
    }

    /// Draws the handle that turns the view, as a small box seen by the same camera, and returns
    /// its place. `top` is the end of the pane's header.
    pub(super) fn rotate_gizmo(&mut self, cx: &mut Cx2d, pane: Rect, top: f64, pixel: f64) -> Option<Rect> {
        let state = cx.get_global_ref::<Instrument>().filter(|s| HistoryControls::accepts(s, self.stage_active))?;
        let theme = state.theme;
        let mut cards = [Rect::default(); CardKind::ALL.len()];
        let mut open = 0;
        for card in CardKind::ALL.map(|kind| state.desk.card(kind)).into_iter().filter(|card| state.desk.on && card.open) {
            let rect = card.rect(state.gizmos.card_room.of(card));
            // A card can hold this pane.
            if pane.is_inside_of(rect) { continue; }
            cards[open] = rect;
            open += 1;
        }
        let RotateGizmo { badge, touch } = RotateGizmo::place(pane, top, &cards[..open])?;
        let held = self.controls.press.is_some_and(|p| matches!(p.handle, Handle::Orbit) && p.rect == touch);
        let lit = held || self.controls.hover == Some(touch);
        let turned = self.camera != Camera::default();
        self.controls.handles.push((touch, Handle::Orbit));

        let ground = self.surface_color;
        let accent = Ink::Accent.color(theme);
        let shade = |ink: Vec4f, part: f32| Vec4f::from_lerp(ground, ink, part);
        let text = self.draw_text.color;
        self.draw_gizmo.ink = vec4f(ground.x, ground.y, ground.z, if lit { 0.92 } else { 0.76 });
        self.draw_gizmo.radius = (badge.size.x * 0.5) as f32;
        self.draw_gizmo.dash = vec2f(0., 0.);
        self.draw_gizmo.draw_abs(cx, badge);

        let center = badge.center();
        let radius = badge.size.x * 0.5;
        let view = self.camera.project(badge.add_margin(dvec2(-0.2, -0.2) * badge.size.x), 0.65);
        let Rect { pos, size } = view.front;
        let corners = [pos, pos + dvec2(size.x, 0.), pos + size, pos + dvec2(0., size.y)];
        let draw = &mut self.draw_meter_stroke;
        draw.begin_stroke(cx, if lit { accent } else { shade(text, 0.42) }, if held { 2. } else { pixel }, pixel);
        const ARC: usize = 40;
        let rim = |i: usize| {
            let (sin, cos) = (i as f64 * std::f64::consts::TAU / ARC as f64).sin_cos();
            center + dvec2(cos, sin) * (radius - 0.5)
        };
        for i in 0..ARC { draw.stroke_segment(cx, rim(i), rim(i + 1)); }
        draw.end_many_instances(cx);

        draw.begin_stroke(cx, shade(text, if lit { 0.75 } else { 0.55 }), 1., pixel);
        for i in 0..4 {
            draw.stroke_segment(cx, corners[i], corners[i] + view.shift);
            draw.stroke_segment(cx, corners[i] + view.shift, corners[(i + 1) % 4] + view.shift);
        }
        if radius >= 22. {
            for side in [-1., 1.] {
                let tip = center + dvec2(side * (radius - 4.5), 0.);
                for y in [-3.5, 3.5] { draw.stroke_segment(cx, tip, tip + dvec2(-side * 3., y)); }
            }
        }
        draw.end_many_instances(cx);

        draw.begin_stroke(cx, if lit || turned { accent } else { text }, 1.6, pixel);
        for i in 0..4 { draw.stroke_segment(cx, corners[i], corners[(i + 1) % 4]); }
        draw.end_many_instances(cx);
        Some(badge)
    }

    /// Label the receding edge in actual sweep ordinals. Acquisition
    /// intervals can vary, so equally spaced ticks do not imply seconds.
    /// Labels leave room for the rotate gizmo.
    pub(super) fn history_scale(&mut self, cx: &mut Cx2d, pane: Rect, projection: Projection, count: usize, pixel: f64, gizmo: Option<Rect>) {
        let Projection { front, shift } = projection;
        if count < 3 || pane.size.x < 520. || shift.x.abs() < 96. || -shift.y < 105. { return; }
        let sign = shift.x.signum();
        let base = front.pos + dvec2(if sign > 0. { front.size.x } else { 0. }, front.size.y);
        let point = |n: usize| base + shift * (n as f64 / (count - 1) as f64);
        let draw = &mut self.draw_meter_stroke;
        draw.begin_stroke(cx, self.axis_color, pixel, pixel);
        draw.stroke_segment(cx, base, base + shift);
        let steps = 8.min(count - 1);
        for i in 0..=steps {
            let at = point(i * (count - 1) / steps);
            draw.stroke_segment(cx, at, at + dvec2(sign * if i % 4 == 0 { 8. } else { 4. }, 0.));
        }
        draw.end_many_instances(cx);
        for n in [0, (count - 1) / 2, count - 1] {
            let label = match n {
                0 => rewrite(&mut self.line_text, "Latest"),
                _ => rewrite(&mut self.line_text, format_args!("-{n}{}", if n == count - 1 { "" } else { " sweeps" })),
            };
            let width = Self::text_width(&self.draw_text, cx, label);
            let at = point(n);
            let x = if sign > 0. { at.x + 12. } else { at.x - 12. - width };
            let covered = gizmo.is_some_and(|r| r.intersects(rectangle(x - 4., at.y - 10., width + 8., 20.)));
            if !covered && x > pane.pos.x + 2. && x + width < pane.pos.x + pane.size.x - 2. {
                self.draw_text.draw_abs(cx, dvec2(x, at.y - 7.), label);
            }
        }
    }
}

/// One list per visible mesh, including both pages of a swipe. Hold the
/// paint-order counter while the vertices use its reserved steps for depth.
#[derive(Default)]
pub(super) struct HistoryLayers {
    frame: Option<u64>,
    used: usize,
    lists: Vec<DrawList2d>,
}

impl HistoryLayers {
    pub(super) fn begin(&mut self, cx: &mut Cx2d, draw: &mut DrawWaterfall, projection: Projection,
        ink: Vec4f, ridge: f32, preview: bool) -> &mut DrawList2d
    {
        const STEPS: u32 = 16;
        let pass = cx.current_pass_id();
        if preview && cx.passes[pass].depth_texture.is_none() {
            // The detached settings tiles own colour-only targets by default.
            let depth = Texture::new_with_format(cx, TextureFormat::DepthD32 { size: TextureSize::Auto, initial: true });
            cx.passes[pass].depth_texture = Some(depth);
            cx.passes[pass].clear_depth = DrawPassClearDepth::ClearWith(1.0);
        }
        if self.frame.replace(cx.drawing_id()) != Some(cx.drawing_id()) { self.used = 0; }
        if self.used == self.lists.len() { self.lists.push(DrawList2d::new(cx)); }
        let list = &mut self.lists[self.used];
        self.used += 1;
        list.begin_always(cx);
        cx.draw_lists[list.id()].zbias_hold = Some(STEPS);
        let mvp = DsoPlot::panel_surface_mvp(cx, projection.front);
        draw.draw_vars.set_uniform(cx, id!(mvp), &mvp.v);
        let span = (STEPS - 1) as f32 * cx.passes[pass].zbias_step;
        draw.ink = ink;
        draw.camera = vec4f(projection.shift.x as f32, projection.shift.y as f32, span, ridge);
        list
    }
}

impl DrawWaterfall {
    /// Each instance joins two sweeps (surface) or one sweep to its own
    /// baseline (waterfall). Draws front-to-back when depth writes are stored,
    /// and back-to-front otherwise so front sweeps occlude older ones.
    pub(super) fn strips(&mut self, cx: &mut Cx2d, rect: Rect, next: usize, slots: usize, count: usize) {
        self.strips_ordered(cx, rect, next, slots, count, FRONT_TO_BACK);
    }

    pub(super) fn strips_ordered(&mut self, cx: &mut Cx2d, rect: Rect, next: usize, slots: usize, count: usize, front_to_back: bool) {
        let surface = self.format.x > 0.5;
        let dz = 1.0 / (count - 1).max(1) as f32;
        let total = count - usize::from(surface);
        self.begin_many_instances(cx);
        for step in 0..total {
            let rank = if front_to_back { step } else { total - 1 - step };
            let far = rank + usize::from(surface);
            let near_slot = ring_slot(next, slots, rank);
            self.pair = vec4f(slot_center(near_slot, slots), slot_center(ring_slot(next, slots, far), slots),
                rank as f32 * dz, far as f32 * dz);
            self.ink.w = if near_slot % 4 == 0 { 1.0 } else { 0.0 };
            self.draw_abs(cx, rect);
        }
        self.end_many_instances(cx);
    }
}

/// The indices of a history's strips in drawing order, newest first where strips are drawn front
/// to back. A sweep writes its own strip before the others and blanks the oldest: the rest stay
/// where they are, on the GPU too, until the room in front is used up.
pub(super) struct StripOrder {
    /// Indices each strip has room for; those it does not need draw nothing.
    room: usize,
    /// Blank strips in front after all are laid out anew.
    spare: usize,
    head: usize,
    count: usize,
    indices: Vec<u32>,
}

impl StripOrder {
    /// Back to front, every sweep moves all the strips.
    pub(super) fn new(room: usize, strips: usize) -> Self {
        Self { room, spare: if FRONT_TO_BACK { strips.div_ceil(4) } else { 0 }, head: 0, count: 0, indices: Vec::new() }
    }

    /// Orders `count` strips. `strip` appends the indices of the one of a rank, 0 the newest.
    /// `one_sweep` says that only the newest was added since the last time.
    pub(super) fn lay(&mut self, cx: &mut Cx, geometry: &Geometry, count: usize, one_sweep: bool, strip: impl Fn(usize, &mut Vec<u32>)) {
        let room = self.room;
        self.indices.clear();
        if one_sweep && self.head > 0 && (self.count..=self.count + 1).contains(&count) {
            self.head -= 1;
            strip(0, &mut self.indices);
            self.indices.resize(room, 0);
            geometry.update_index_slice_u32(cx, self.head * room, &self.indices);
            if count == self.count {
                self.indices.fill(0);
                geometry.update_index_slice_u32(cx, (self.head + count) * room, &self.indices);
            }
        } else {
            self.head = self.spare;
            self.indices.resize(self.spare * room, 0);
            for step in 0..count {
                strip(if FRONT_TO_BACK { step } else { count - 1 - step }, &mut self.indices);
                self.indices.resize((self.spare + step + 1) * room, 0);
            }
            geometry.update_indices_with_recycled_buffer(cx, &mut self.indices);
        }
        self.count = count;
    }
}

struct StripCache {
    slots: usize,
    dirty: Vec<bool>,
    max_strip_verts: usize,
    max_strip_floats: usize,
    slot_vert_counts: Vec<usize>,
    scratch: Vec<f32>,
    near: Vec<f32>,
    far: Vec<f32>,
    assembled: Option<(usize, usize)>,
}

impl StripCache {
    fn new(slots: usize, bins: usize) -> Self {
        let max_strip_verts = (bins * 2).saturating_sub(1) * 6;
        let max_strip_floats = max_strip_verts * 8;
        Self {
            slots,
            dirty: vec![true; slots],
            max_strip_verts,
            max_strip_floats,
            slot_vert_counts: vec![0; slots],
            scratch: Vec::with_capacity(max_strip_floats),
            near: vec![0.0; bins * 4],
            far: vec![0.0; bins * 4],
            assembled: None,
        }
    }

    fn invalidate(&mut self, slot: usize) {
        self.dirty[slot] = true;
        let next = (slot + 1) % self.slots;
        self.dirty[next] = true;
    }

    /// The indices of the strip of a rank, 0 the newest.
    fn strip(&self, next: usize, rank: usize) -> std::ops::Range<u32> {
        let near = ring_slot(next, self.slots, rank);
        let base = (near * self.max_strip_verts) as u32;
        base..base + self.slot_vert_counts[near] as u32
    }

    /// Writes each changed strip to its fixed slot. Returns whether the strips changed, and
    /// whether only by those of one more sweep.
    fn sync(
        &mut self,
        rows: &[f32],
        next: usize,
        len: usize,
        mut write_slot: impl FnMut(usize, &[f32]),
    ) -> (bool, bool) {
        let stride = rows.len() / self.slots;
        let (mut newest, mut older) = (false, false);

        for rank in 1..len {
            let far = ring_slot(next, self.slots, rank);
            let near = ring_slot(next, self.slots, rank - 1);
            if self.dirty[near] {
                pack_history_row(&rows[near * stride..(near + 1) * stride], &mut self.near);
                pack_history_row(&rows[far * stride..(far + 1) * stride], &mut self.far);
                self.scratch.clear();
                surface_strip_vertices(&self.near, &self.far, near as f32, &mut self.scratch);
                self.slot_vert_counts[near] = self.scratch.len() / 8;
                write_slot(near, &self.scratch);
                self.dirty[near] = false;
                if rank == 1 { newest = true } else { older = true }
            }
        }

        let before = self.assembled.replace((next, len));
        let one_sweep = newest && !older
            && before.is_some_and(|(at, count)| (at + 1) % self.slots == next && (count == len || count + 1 == len));
        (newest || older || before != self.assembled, one_sweep)
    }
}

pub(super) struct PanelSurface {
    geometry: Geometry,
    cache: StripCache,
    order: StripOrder,
}

impl PanelSurface {
    pub(super) fn new(cx: &mut Cx, slots: usize, bins: usize) -> Self {
        let cache = StripCache::new(slots, bins);
        let geometry = Geometry::new(cx);
        geometry.resize_vertices_f32(cx, slots * cache.max_strip_floats);
        let order = StripOrder::new(cache.max_strip_verts, slots);
        Self { geometry, cache, order }
    }

    pub(super) fn invalidate(&mut self, slot: usize) {
        self.cache.invalidate(slot);
    }

    pub(super) fn batch(
        &mut self,
        cx: &mut Cx,
        rows: &[f32],
        next: usize,
        len: usize,
    ) -> GeometryId {
        let slot_floats = self.cache.max_strip_floats;
        let (changed, one_sweep) = self.cache.sync(rows, next, len, |slot, data| {
            self.geometry.update_vertex_slice_f32(cx, slot * slot_floats, data);
        });
        if changed {
            let cache = &self.cache;
            self.order.lay(cx, &self.geometry, len.saturating_sub(1), one_sweep, |rank, indices| indices.extend(cache.strip(next, rank)));
        }
        self.geometry.geometry_id()
    }
}

fn surface_strip_vertices(near: &[f32], far: &[f32], slot: f32, vertices: &mut Vec<f32>) {
    let knot = |row: &[f32], index: usize, edge: f32| {
        let x = row[2 * index];
        [x.clamp(0.0, 1.0), row[2 * index + 1].clamp(0.0, 1.0), edge, (x >= 0.0) as u8 as f32]
    };
    for i in 0..near.len() / 2 - 1 {
        let (a, b) = (knot(near, i, 0.0), knot(near, i + 1, 0.0));
        let (c, d) = (knot(far, i, 1.0), knot(far, i + 1, 1.0));
        // The same diagonals and winding as history_geometry. In model space Y points
        // up. Every vertex of a face shares its normal. The shader scales X/Y
        // by the sweep spacing and recovers the ring slot from normal.w.
        for [p, q, r] in [[a, c, b], [b, c, d]] {
            if p[3] + q[3] + r[3] < 3.0 { continue; }
            let (ux, uy, uz) = (q[0]-p[0], p[1]-q[1], q[2]-p[2]);
            let (vx, vy, vz) = (r[0]-p[0], p[1]-r[1], r[2]-p[2]);
            let normal = [uy*vz - uz*vy, uz*vx - ux*vz, ux*vy - uy*vx, slot];
            for point in [p, q, r] {
                vertices.extend_from_slice(&point);
                vertices.extend_from_slice(&normal);
            }
        }
    }
}

#[cfg(test)]
fn surface_strip(near: &[f32], far: &[f32], slot: f32, indices: &mut Vec<u32>, vertices: &mut Vec<f32>) {
    let start_vert = (vertices.len() / 8) as u32;
    surface_strip_vertices(near, far, slot, vertices);
    let end_vert = (vertices.len() / 8) as u32;
    indices.extend(start_vert..end_vert);
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    fn controls_in(pane: Rect) -> (HistoryControls, RotateGizmo) {
        let gizmo = RotateGizmo::place(pane, pane.pos.y + 40., &[]).unwrap();
        let mut controls = HistoryControls::default();
        controls.handles.push((gizmo.touch, Handle::Orbit));
        (controls, gizmo)
    }

    #[test]
    fn only_the_rotate_gizmo_takes_a_drag_from_the_pane() {
        let pane = rectangle(120., 60., 800., 360.);
        let (mut controls, gizmo) = controls_in(pane);
        let digit: DigitId = live_id!(finger).into();
        for x in 0..80 {
            for y in 0..36 {
                let at = pane.pos + dvec2(x as f64 + 0.5, y as f64 + 0.5) * 10.;
                assert_eq!(controls.press(at, digit, Camera::default()), gizmo.touch.contains(at));
            }
        }
        controls.cancel();
        assert!(!controls.press(pane.center(), digit, Camera::default()) && controls.press.is_none());
        assert!(gizmo.touch.size.x * gizmo.touch.size.y < 0.02 * pane.size.x * pane.size.y);
        controls.clear();
        assert!(controls.hit(gizmo.badge.center()).is_none());
    }

    #[test]
    fn the_rotate_gizmo_turns_the_camera_smoothly_and_a_double_tap_resets_it() {
        let (mut controls, gizmo) = controls_in(rectangle(0., 0., 1024., 600.));
        let from = gizmo.badge.center();
        assert!(controls.press(from, live_id!(finger).into(), Camera::default()));
        let press = controls.press.unwrap();
        assert!(matches!(press.handle, Handle::Orbit));
        let mut last = press.camera;
        for step in 1..=60 {
            let now = press.turned(from + dvec2(-step as f64, step as f64));
            assert!(now.yaw < last.yaw && now.tilt < last.tilt);
            assert!(last.yaw - now.yaw < 0.01 && last.tilt - now.tilt < 0.01);
            last = now;
        }
        // The whole range lies within a comfortable drag, far beyond the gizmo itself.
        assert!(press.turned(from - dvec2(100., 0.)).yaw > -0.94);
        assert_eq!(press.turned(from - dvec2(290., -290.)), Camera { yaw: -0.94, tilt: 0.13 });

        let to = from + dvec2(-60., 60.);
        assert_eq!(press.released(to, 0, false), last);
        assert_eq!(press.released(to, 0, true), press.camera);
        assert!(controls.press(from, live_id!(finger).into(), last));
        let press = controls.press.unwrap();
        assert_eq!(press.released(from + dvec2(2., 1.), 1, false), last);
        assert_eq!(press.released(from, 2, false), Camera::default());
    }

    #[test]
    fn the_rotate_gizmo_stays_in_the_pane_clear_of_its_header_and_the_cards() {
        for (w, h) in [(1440., 800.), (1024., 600.), (512., 600.), (512., 300.), (1024., 150.), (256., 560.), (280., 160.)] {
            let pane = rectangle(30., 20., w, h);
            let top = pane.pos.y + 40.;
            let g = RotateGizmo::place(pane, top, &[]).unwrap();
            assert!(g.touch.is_inside_of(pane) && g.badge.is_inside_of(g.touch));
            assert!(g.badge.pos.y >= top && g.touch.pos.y >= pane.pos.y + 32.);
            assert!((32. ..=BADGE).contains(&g.badge.size.x));
        }
        let pane = rectangle(0., 0., 1024., 600.);
        assert_eq!(RotateGizmo::place(pane, 40., &[]).unwrap().touch.size, dvec2(TOUCH, TOUCH));
        for (w, h) in [(150., 90.), (120., 200.), (300., 70.)] {
            assert!(RotateGizmo::place(rectangle(0., 0., w, h), 40., &[]).is_none());
        }
        let cards = [rectangle(700., 36., 320., 250.), rectangle(4., 36., 300., 160.)];
        let g = RotateGizmo::place(pane, 40., &cards).unwrap();
        assert!(cards.iter().all(|card| !card.intersects(g.touch)) && g.touch.is_inside_of(pane));
        assert!(RotateGizmo::place(pane, 40., &[pane]).is_none());
    }

    #[test]
    fn rotate_gizmo_accepts_fullscreen_views_stage_and_desktop_but_not_covered_tabs() {
        let mut state = Instrument::default();
        assert!(HistoryControls::accepts(&state, false), "fullscreen scope");
        state.focus = false;
        assert!(!HistoryControls::accepts(&state, false), "covered settings tab");
        assert!(HistoryControls::accepts(&state, true), "Views stage reveals the live scope");
        state.desk.on = true;
        assert!(HistoryControls::accepts(&state, false), "desktop mode keeps scope beside sheet");
        state.touch_locked = true;
        assert!(!HistoryControls::accepts(&state, true), "touch lock blocks gizmo");
        state.touch_locked = false;
        state.raw.source = Some(Channel::Ch1);
        assert!(!HistoryControls::accepts(&state, true), "raw inspection blocks gizmo");
    }

    #[test]
    fn orbit_keeps_the_front_and_rear_planes_inside_the_pane() {
        let pane = rectangle(10., 30., 720., 400.);
        for dx in [-2000., 0., 2000.] {
            for dy in [-2000., 0., 2000.] {
                let camera = Camera::default().orbit(dvec2(dx, dy));
                for depth in [0.2, 0.65, 1.0] {
                    let p = camera.project(pane, depth);
                    assert!(p.front.is_inside_of(pane));
                    assert!(p.front.translate(p.shift).is_inside_of(pane));
                    assert!(p.front.size.x > 0. && p.front.size.y > 0. && p.shift.y < 0.);
                    assert_eq!(p.shift.x < 0., dx < 0.);
                }
            }
        }
    }

    #[test]
    fn wrapped_history_is_one_opaque_draw_inside_the_reserved_depth_range() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut plot = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            super::super::script_mod(vm);
            DsoPlot::script_new_with_default(vm)
        });
        let pass = DrawPass::new(&mut cx);
        let mut list = DrawList2d::new(&mut cx);
        let pane = rectangle(0., 0., 640., 320.);
        pass.set_size(&mut cx, pane.size);
        let event = DrawEvent::default();
        let mut draw = CxDraw::new(&mut cx, &event);
        let mut cx = Cx2d::new(&mut draw);
        cx.begin_pass(&pass, Some(1.0));
        list.begin_always(&mut cx);
        cx.begin_root_turtle(pane.size, Layout::flow_down());
        let projection = plot.camera.project(pane, 0.65);
        let slots = 193;
        let count = DESKTOP_HISTORY_ROWS;
        let next = 7;
        let rows = vec![0.; slots * 64 * 4];
        let texture = history_atlas(&mut cx, HistoryDetail::Bins64, &rows, slots);
        for (surface, front_to_back) in [(false, true), (true, true), (false, false), (true, false)] {
            let draw = &mut plot.draw_waterfall;
            let layer = plot.history_layers.begin(&mut cx, draw, projection, plot.trace_color, 1., true);
            draw.format = vec4f(if surface { 1. } else { 0. }, 1. / 64., 0., 0.);
            draw.draw_vars.geometry_id = Some(history_geometry(&mut cx, HistoryDetail::Bins64));
            draw.draw_vars.set_texture(0, &texture);
            draw.strips_ordered(&mut cx, projection.front, next, slots, count, front_to_back);
            layer.end(&mut cx);
            let list = &cx.draw_lists[layer.id()];
            assert!(cx.passes[cx.current_pass_id()].depth_texture.is_some());
            assert_eq!(list.draw_items.len(), 1);
            let item = &list.draw_items[0];
            let call = item.draw_call().unwrap();
            assert!(call.options.depth_write && !call.options.depth_test_greater && !call.options.alpha_blend);
            let map = &cx.draw_shaders[call.draw_shader_id.index].mapping.instances;
            let pair = map.find(id!(pair)).unwrap().offset;
            let camera = map.find(id!(camera)).unwrap().offset;
            let instances = item.instances.as_ref().unwrap().chunks_exact(map.total_slots);
            let total = count - usize::from(surface);
            assert_eq!(instances.len(), total);
            let step = cx.passes[cx.current_pass_id()].zbias_step;
            let mut last = if front_to_back { list.zbias_hold.unwrap() as f32 * step } else { -1.0 };
            for (idx, row) in instances.enumerate() {
                let rank = if front_to_back { idx } else { total - 1 - idx };
                let expected = |age| slot_center(ring_slot(next, slots, age), slots);
                assert_eq!(row[pair], expected(rank));
                assert_eq!(row[pair + 1], expected(rank + usize::from(surface)));
                let depth = row[camera + 2] * (1. - row[pair + 2]);
                // A D24 attachment in a 200-unit ortho volume.
                if front_to_back {
                    assert!(depth >= 0. && last - depth > 200. / 16_777_216.);
                } else {
                    assert!(depth >= 0. && depth - last > 200. / 16_777_216.);
                }
                last = depth;
            }
        }
        cx.end_pass_sized_turtle();
        list.end(&mut cx);
        cx.end_pass(&pass);
    }

    #[test]
    fn panel_surface_shader_reads_the_cached_face_normal() {
        use makepad_widgets::makepad_script::script_eval;

        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut plot = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            super::super::script_mod(vm);
            let value = script_eval!(vm, {
                mod.shader.test_compile_draw_source(mod.widgets.DsoPlot.draw_panel_surface, "glsl", false)
            });
            let source = vm.heap().string_with(value, |_heap, text| text.to_owned())
                .expect("the shader compiler returns generated GLES source");
            assert!(!source.starts_with("ERRORS:"), "{source}");
            assert!(source.contains("normal") && source.contains("facet"), "{source}");
            assert!(source.contains("mvp"), "draw_panel_surface must use pre-multiplied mvp: {source}");
            DsoPlot::script_new_with_default(vm)
        });
        plot.draw_panel_surface.draw_vars.ensure_compiled(&mut cx);
        let shader = plot.draw_panel_surface.draw_vars.draw_shader_id
            .expect("the live Surface draw object has a compiled shader");
        let mapping = &cx.draw_shaders[shader.index].mapping;
        assert_eq!(mapping.geometries.total_slots, 8,
            "the renderer must fetch a vec4 position and vec4 normal for each vertex");
        let mvp = mapping.dyn_uniforms.find(id!(mvp))
            .expect("draw_panel_surface must expose mat4x4f dyn uniform `mvp`");
        assert_eq!(mvp.slots, 16, "mvp uniform must occupy 16 float slots");
    }

    #[test]
    fn panel_facets_match_the_measured_knots_and_projected_normals() {
        let near = [0.02, 0.47, 0.23, 0.73, 0.51, 0.01, 0.8, 0.21];
        let far = [0.01, 0.50, 0.40, 0.55, 0.64, 0.46, 0.9, 0.52];
        let (mut i, mut v) = (Vec::new(), Vec::new());
        surface_strip(&near, &far, 0.25, &mut i, &mut v);
        assert_eq!(i.len(), 18);
        assert_eq!(&v[0..4], &[near[0], near[1], 0.0, 1.0]);
        assert_eq!(&v[8..12], &[far[0], far[1], 1.0, 1.0]);
        assert_eq!(&v[16..20], &[near[2], near[3], 0.0, 1.0]);
        for face in v.chunks_exact(24) {
            assert_eq!(face[7], 0.25);
            for dz in [0.0001, 0.7] {
                let position = |v: &[f32]| vec3f(v[0], 1.0-v[1], v[2]*dz);
                let a = position(face);
                let b = position(&face[8..]);
                let c = position(&face[16..]);
                let n = Vec3f::cross(b-a, c-a);
                let stored = vec3f(face[4]*dz, face[5]*dz, face[6]);
                assert!((n-stored).length() < 1e-6);
            }
        }
    }

    #[test]
    fn panel_surface_premultiplied_mvp_matches_three_matrix_path() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next_f32 = |lo: f32, hi: f32| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            let t = ((seed >> 40) as f32) / ((1u32 << 24) as f32);
            lo + (hi - lo) * t
        };
        for strip in 0..100 {
            let left = next_f32(-64.0, 128.0);
            let width = next_f32(256.0, 1920.0);
            let top = next_f32(-64.0, 128.0);
            let height = next_f32(200.0, 1080.0);
            let proj = Mat4f::ortho(left, left + width, top, top + height, 100.0, -100.0, 1.0, 1.0);
            let view = if strip % 3 == 0 {
                Mat4f::identity()
            } else {
                Mat4f::txyz_s_ry_rx_txyz(
                    vec3f(next_f32(-200.0, 200.0), next_f32(-120.0, 120.0), next_f32(-10.0, 10.0)),
                    next_f32(0.75, 1.25),
                    next_f32(-0.5, 0.5),
                    next_f32(-0.5, 0.5),
                    vec3f(next_f32(-100.0, 100.0), next_f32(-100.0, 100.0), 0.0),
                )
            };
            let model = if strip % 2 == 0 {
                Mat4f::identity()
            } else {
                Mat4f::txyz_s_ry_rx_txyz(
                    vec3f(next_f32(-50.0, 50.0), next_f32(-50.0, 50.0), next_f32(-2.0, 2.0)),
                    next_f32(0.8, 1.2),
                    next_f32(-0.25, 0.25),
                    next_f32(-0.25, 0.25),
                    vec3f(next_f32(-20.0, 20.0), next_f32(-20.0, 20.0), 0.0),
                )
            };
            let mvp = compose_mvp(&proj, &view, &model);
            for _ in 0..16 {
                let local = vec4f(
                    next_f32(left, left + width),
                    next_f32(top, top + height),
                    next_f32(-5.0, 5.0),
                    1.0,
                );
                let world = model.transform_vec4(local);
                let three_step = proj.transform_vec4(view.transform_vec4(world));
                let one_step = mvp.transform_vec4(local);
                let d = one_step - three_step;
                let err = d.x.abs().max(d.y.abs()).max(d.z.abs()).max(d.w.abs());
                assert!(err < 1e-5, "strip {strip}: mvp delta {err} ({one_step:?} vs {three_step:?})");
            }
        }
    }

    #[test]
    fn batched_panel_surface_partial_update_matches_per_strip() {
        let slots = DEVICE_HISTORY_ROWS;
        let stored_bins = 256usize;
        let detail_bins = HistoryDetail::Bins128 as usize;
        let stride = stored_bins * 4;
        let mut stored_rows = vec![-1.0f32; slots * stride];
        let mut stamps = vec![0.0f32; slots];
        let mut next = 0usize;
        let mut len = 0usize;
        let mut cache = StripCache::new(slots, detail_bins);
        let slot_floats = cache.max_strip_floats;
        let mut fixed_vb = vec![0.0; slots * slot_floats];
        let (mut ref_near, mut ref_far) = (vec![0.0f32; detail_bins * 4], vec![0.0f32; detail_bins * 4]);

        for sweep in 0..50usize {
            let slot = next;
            cache.invalidate(slot);
            next = (next + 1) % slots;
            len = (len + 1).min(slots);
            stamps[slot] = 10.0 + sweep as f32 * 0.017;

            let row = &mut stored_rows[slot * stride..(slot + 1) * stride];
            for bin in 0..stored_bins {
                // Leave occasional gaps to verify skipped invalid triangles match too.
                if (bin + sweep) % 37 == 0 {
                    row[bin * 4..bin * 4 + 4].fill(-1.0);
                } else {
                    let x0 = (bin as f32 + 0.15) / stored_bins as f32;
                    let x1 = (bin as f32 + 0.85) / stored_bins as f32;
                    let phase = (bin as f32 * 0.09) + (sweep as f32 * 0.31);
                    let y0 = (0.5 + 0.35 * phase.sin()).clamp(0.0, 1.0);
                    let y1 = (0.5 + 0.35 * (phase + 0.4).cos()).clamp(0.0, 1.0);
                    row[bin * 4..bin * 4 + 4].copy_from_slice(&[x0, y0, x1, y1]);
                }
            }

            if len <= 1 {
                continue;
            }
            let mut retessellated = 0;
            let (changed, one_sweep) = cache.sync(&stored_rows, next, len, |slot, data| {
                let start = slot * slot_floats;
                fixed_vb[start..start + data.len()].copy_from_slice(data);
                retessellated += 1;
            });
            assert!(changed && one_sweep == (sweep >= 2), "sweep {sweep}");
            if sweep >= 2 {
                assert_eq!(retessellated, 1, "sweep {sweep}: only the newly-arrived strip should re-tessellate");
            }

            // Steady-state frame with no new acquisition must perform zero work.
            let again = cache.sync(&stored_rows, next, len, |_, _| panic!("unchanged strip write"));
            assert_eq!(again, (false, false), "sweep {sweep}: unchanged frame must not rebuild");

            // Reference: build every strip independently in exact front-to-back rank order.
            let (mut ref_v, mut ref_i) = (Vec::new(), Vec::new());
            for rank in 1..len {
                let far = ring_slot(next, slots, rank);
                let near = ring_slot(next, slots, rank - 1);
                pack_history_row(&stored_rows[near * stride..(near + 1) * stride], &mut ref_near);
                pack_history_row(&stored_rows[far * stride..(far + 1) * stride], &mut ref_far);
                surface_strip(&ref_near, &ref_far, near as f32, &mut ref_i, &mut ref_v);

                let offset = near * slot_floats;
                for vertex in fixed_vb[offset..offset + cache.slot_vert_counts[near] * 8].chunks_exact(8) {
                    let slot = vertex[7] as usize;
                    assert_eq!(slot, near);
                    assert_eq!((next + slots - 1 - slot) % slots, rank - 1);
                    assert!(stamps[slot] > stamps[far]);
                }
            }

            let batch_i: Vec<u32> = (0..len - 1).flat_map(|rank| cache.strip(next, rank)).collect();
            assert_indexed_surface(&fixed_vb, &batch_i, &ref_v);
        }
    }

    /// The strips that draw something, without their blank room.
    pub(in super::super) fn strips_drawn(indices: &[u32], room: usize) -> Vec<Vec<u32>> {
        indices.chunks_exact(room).map(|strip| {
            let used = strip.chunks_exact(3).take_while(|corners| **corners != [0; 3]).count() * 3;
            assert!(strip[used..].iter().all(|&index| index == 0));
            strip[..used].to_vec()
        }).filter(|strip| !strip.is_empty()).collect()
    }

    fn assert_indexed_surface(vertices: &[f32], indices: &[u32], reference: &[f32]) {
        assert_eq!(indices.len() * 8, reference.len());
        let actual = indices.iter().flat_map(|&i| {
            let start = i as usize * 8;
            vertices[start..start + 8].iter().map(|x| x.to_bits())
        });
        assert!(actual.eq(reference.iter().map(|x| x.to_bits())), "indexed triangle list differs from reference");
    }

    #[test]
    fn panel_surface_ring_uploads_single_strip_only() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let slots = 32;
        let bins = HistoryDetail::Bins128 as usize;
        let stride = bins * 4;
        let mut panel = PanelSurface::new(&mut cx, slots, bins);
        let mut rows = vec![0.0; slots * stride];
        let fill = |row: &mut [f32], sweep: usize| {
            for (bin, pair) in row.chunks_exact_mut(4).enumerate() {
                if (bin + sweep) % 17 < 3 {
                    pair.fill(-1.0);
                } else {
                    let x = bin as f32 / bins as f32;
                    let y = ((5 * bin + sweep) % 31) as f32 / 32.0;
                    pair.copy_from_slice(&[x, y, x + 0.5 / bins as f32, y + 0.02]);
                }
            }
        };
        // Measure a full, scrolling history. The companion test covers growth from empty.
        for (i, row) in rows.chunks_exact_mut(stride).enumerate() {
            fill(row, i);
        }
        let (mut near, mut far) = (vec![0.0; stride], vec![0.0; stride]);
        let (mut ref_v, mut ref_i) = (Vec::new(), Vec::new());
        for sweep in 0..50 {
            let slot = sweep % slots;
            let next = (slot + 1) % slots;
            fill(&mut rows[slot * stride..(slot + 1) * stride], sweep + slots);
            panel.invalidate(slot);
            let gid = panel.batch(&mut cx, &rows, next, slots);
            let g = &mut cx.geometries[gid];
            let full = g.dirty_vertices;
            let mut uploaded: usize = g.dirty_vertex_ranges.drain(..).map(|r| r.len()).sum();
            if full { uploaded = g.vertices.byte_len(); }
            let order_uploaded: usize = if g.dirty_indices { g.indices.as_bytes().len() } else { g.dirty_index_ranges.iter().map(|r| r.len()).sum() };
            g.dirty_index_ranges.clear();
            g.dirty_vertices = false;
            g.dirty_indices = false;
            g.dirty = false;
            let room = panel.cache.max_strip_verts;
            assert!(order_uploaded == if sweep % 9 == 0 { (slots - 1 + 8) * room * 4 } else { 2 * room * 4 }, "sweep {sweep}: {order_uploaded}");
            let indices = &strips_drawn(g.indices.as_u32().unwrap(), room).concat();
            let vertices = g.vertices.as_f32().unwrap();
            if sweep >= 2 {
                let full_active_vb_bytes = indices.len() * 8 * 4;
                assert!(uploaded > 0 && uploaded <= full_active_vb_bytes / 20, "sweep {sweep}: uploaded {uploaded}");
            }
            ref_v.clear();
            ref_i.clear();
            for rank in 1..slots {
                let n = ring_slot(next, slots, rank - 1);
                let f = ring_slot(next, slots, rank);
                pack_history_row(&rows[n * stride..(n + 1) * stride], &mut near);
                pack_history_row(&rows[f * stride..(f + 1) * stride], &mut far);
                surface_strip(&near, &far, n as f32, &mut ref_i, &mut ref_v);
            }
            assert_indexed_surface(vertices, indices, &ref_v);
            panel.batch(&mut cx, &rows, next, slots);
            let g = &cx.geometries[gid];
            assert!(!g.dirty_vertices && g.dirty_vertex_ranges.is_empty() && !g.dirty_indices);
        }
    }

    #[test]
    fn history_detail_prefers_high_resolution_on_rigol_panel() {
        assert_eq!(HistoryDetail::select(1024, 0, false, 1), HistoryDetail::Bins256);
        assert_eq!(HistoryDetail::select(1024, 0, false, 2), HistoryDetail::Bins256);
        assert_eq!(HistoryDetail::select(1024, 0, false, 3), HistoryDetail::Bins128);
        assert_eq!(HistoryDetail::select(1024, 0, false, 4), HistoryDetail::Bins128);
        assert_eq!(HistoryDetail::select(512, 0, false, 2), HistoryDetail::Bins128);
        assert_eq!(HistoryDetail::select(512, 0, false, 4), HistoryDetail::Bins128);
        assert_eq!(HistoryDetail::select(239, 0, false, 1), HistoryDetail::Bins64);
        assert_eq!(HistoryDetail::select(1024, 64, false, 1), HistoryDetail::Bins64);
        assert_eq!(HistoryDetail::select(1920, 0, true, 1), HistoryDetail::Bins1024);
    }
}
