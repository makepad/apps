//! `FabToolOverlay` — everything the tools draw over the plate view.
//!
//! The plate view (`ui/stage.rs`) stacks one over the viewport. It is a 2D
//! overlay: it never renders geometry, it projects world points with
//! `api::ViewProjector` and draws lines, markers and labels.
//!
//! What it draws, all of it from `AppState` + `tools::session`:
//!
//! * finished measurements — dimension line, end ticks, halo label
//! * the measurement being placed — rubber band to the snapped cursor, live
//!   value, and the snap glyph that says *why* the point is where it is
//! * section planes (outline + normal arrow) and the section box (12 edges),
//!   with grab handles that `ToolSet` drags
//! * the tool's one-line feedback and the plate notice
//! * in the Force render mode: each fixture's mark and each load's arrow on the studied part,
//!   its weakest point, the colour key and the study's state in a line (`draw_force`)
//! * in Mechanics, the joint check's marks: each joint's region, the closest gap and its value,
//!   the layers a bead could tack the parts in, each turn's stop and its range, and what binds a
//!   joint that is not free (`draw_mech_check`)
//!
//! It owns one `NextFrame` for the section animate-in.

use crate::api::*;
use crate::api::PaneId;
use crate::tools::{measure, picks, section, session, snap};
use makepad_widgets_core::*;
use std::sync::Arc;

script_mod! {
    use mod.prelude.fab.*
    use mod.widgets.*
    use mod.math.*
    use mod.shader.*
    use mod.draw

    // A screen-space segment: one quad over the segment's bounding box, the
    // distance to the line computed in the pixel shader. Dashed when dash > 0.
    mod.draw.DrawToolLine = mod.std.set_type_default() do #(DrawToolLine::script_shader(vm)){
        ..mod.draw.DrawQuad
        color: vec4(1.0, 1.0, 1.0, 1.0)
        line_a: vec2(0.0, 0.0)
        line_b: vec2(1.0, 1.0)
        line_width: 1.5
        dash: 0.0
        pixel: fn() {
            let p = self.pos * self.rect_size
            let ba = self.line_b - self.line_a
            let pa = p - self.line_a
            let h = clamp(dot(pa, ba) / max(dot(ba, ba), 0.0001), 0.0, 1.0)
            let d = length(pa - ba * h)
            let cover = 1.0 - smoothstep(self.line_width * 0.5 - 0.7, self.line_width * 0.5 + 0.7, d)
            let t = h * length(ba)
            let period = max(self.dash, 0.0001)
            let on = 1.0 - step(0.5, self.dash) * (1.0 - step(fract(t / period), 0.58))
            let a = cover * on * self.color.w
            return vec4(self.color.xyz * a, a)
        }
    }

    // Point marker. shape 0 = disc, 1 = diamond, 2 = square.
    mod.draw.DrawToolMarker = mod.std.set_type_default() do #(DrawToolMarker::script_shader(vm)){
        ..mod.draw.DrawQuad
        color: vec4(1.0, 1.0, 1.0, 1.0)
        shape: 0.0
        hollow: 0.0
        pixel: fn() {
            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
            let w = self.rect_size.x
            let h = self.rect_size.y
            let r = min(w, h) * 0.5 - 1.0
            if self.shape < 0.5 {
                sdf.circle(w * 0.5, h * 0.5, r)
            } else {
                if self.shape < 1.5 {
                    sdf.rotate(0.785398, w * 0.5, h * 0.5)
                    sdf.box(w * 0.5 - r * 0.68, h * 0.5 - r * 0.68, r * 1.36, r * 1.36, 0.5)
                } else {
                    sdf.box(w * 0.5 - r * 0.78, h * 0.5 - r * 0.78, r * 1.56, r * 1.56, 0.5)
                }
            }
            sdf.fill_keep(vec4(self.color.xyz, self.color.w * (1.0 - self.hollow)))
            sdf.stroke(vec4(self.color.xyz, self.color.w), 1.25)
            return sdf.result
        }
    }

    // A list's backing (Select Other): a rounded dark box.
    mod.draw.DrawToolPanel = mod.std.set_type_default() do #(DrawToolPanel::script_shader(vm)){
        ..mod.draw.DrawQuad
        color: vec4(0.06, 0.06, 0.07, 0.92)
        pixel: fn() {
            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
            sdf.box(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0, 5.0)
            sdf.fill(self.color)
            return sdf.result
        }
    }

    // A marquee being dragged: a faint accent wash, its edge in the accent.
    mod.draw.DrawToolMarquee = mod.draw.DrawToolPanel{
        color: vec4(0.3, 0.6, 1.0, 1.0)
        pixel: fn() {
            let sdf = Sdf2d.viewport(self.pos * self.rect_size)
            sdf.rect(0.5, 0.5, self.rect_size.x - 1.0, self.rect_size.y - 1.0)
            sdf.fill_keep(vec4(self.color.xyz, 0.12))
            sdf.stroke(vec4(self.color.xyz, 0.85), 1.0)
            return sdf.result
        }
    }

    mod.draw.DrawToolQuad = mod.std.set_type_default() do #(DrawToolQuad::script_shader(vm)){
        ..mod.draw.DrawQuad
        color: #x3b82f655
        p0: vec2(0.0, 0.0)
        p1: vec2(1.0, 0.0)
        p2: vec2(1.0, 1.0)
        p3: vec2(0.0, 1.0)

        edge_dist: fn(p: vec2f, a: vec2f, b: vec2f) -> float {
            let e = b - a
            let len = max(length(e), 0.0001)
            return ((p.x - a.x) * e.y - (p.y - a.y) * e.x) / len
        }

        pixel: fn() {
            let p = self.pos * self.rect_size
            let d0 = self.edge_dist(p, self.p0, self.p1)
            let d1 = self.edge_dist(p, self.p1, self.p2)
            let d2 = self.edge_dist(p, self.p2, self.p3)
            let d3 = self.edge_dist(p, self.p3, self.p0)
            let inside_ccw = max(max(d0, d1), max(d2, d3))
            let inside_cw = max(max(-d0, -d1), max(-d2, -d3))
            let d = min(inside_ccw, inside_cw)
            let a = clamp(0.5 - d, 0.0, 1.0) * self.color.w
            if a <= 0.001 {
                discard()
            }
            return vec4(self.color.xyz * a, a)
        }
    }

    mod.widgets.FabToolOverlayBase = #(FabToolOverlay::register_widget(vm))
    mod.widgets.FabToolOverlay = set_type_default() do mod.widgets.FabToolOverlayBase{
        width: Fill
        height: Fill
        color_overlap: fab.color_error
        color_notice_warn: fab.color_warning
        color_measure: fab.color_vp_measure
        color_section: fab.color_vp_section
        color_accent: fab.color_accent
        color_force_text: #xd8d8d8
        color_fixed: #x5a8cff
        color_force: #xff5ad9
        color_pressure: #xffa633
        color_torque: #x4dffa6
        draw_line: mod.draw.DrawToolLine{}
        draw_marker: mod.draw.DrawToolMarker{}
        draw_panel: mod.draw.DrawToolPanel{}
        draw_marquee: mod.draw.DrawToolMarquee{ color: fab.color_accent }
        draw_quad: mod.draw.DrawToolQuad{}
        draw_text: mod.draw.DrawText{
            text_style: theme.font_bold{
                font_size: fab.font_size_small
            }
            color: fab.color_vp_measure
        }
        draw_text_small: mod.draw.DrawText{
            text_style: theme.font_regular{
                font_size: fab.font_size_small
            }
            color: fab.color_text_dim
        }
    }
}

#[derive(Script, ScriptHook, Debug)]
#[repr(C)]
pub struct DrawToolLine {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    pub color: Vec4f,
    #[live]
    pub line_a: Vec2f,
    #[live]
    pub line_b: Vec2f,
    #[live(1.5)]
    pub line_width: f32,
    #[live(0.0)]
    pub dash: f32,
}

#[derive(Script, ScriptHook, Debug)]
#[repr(C)]
pub struct DrawToolMarker {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    pub color: Vec4f,
    #[live(0.0)]
    pub shape: f32,
    #[live(0.0)]
    pub hollow: f32,
}

#[derive(Script, ScriptHook, Debug)]
#[repr(C)]
pub struct DrawToolPanel {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    pub color: Vec4f,
}

#[derive(Script, ScriptHook, Debug)]
#[repr(C)]
pub struct DrawToolQuad {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    pub color: Vec4f,
    #[live]
    pub p0: Vec2f,
    #[live]
    pub p1: Vec2f,
    #[live]
    pub p2: Vec2f,
    #[live]
    pub p3: Vec2f,
}

/// Where the view's top-left lines start: right of the tool rail (its 10 pt inset and 38 pt
/// width, with a gap), and further right by a tool strip's width when one is open beside it.
const RAIL_RIGHT: f64 = 56.0;
const STRIP_WIDTH: f64 = 42.0;

/// A tool's strip is open beside the rail (Paint's, Sculpt's, Force's, Edit shape's).
fn strip_open(state: &AppState) -> bool {
    state.tool == Tool::MeasureFit || crate::tools::paint::active(state)
        || crate::tools::sculpt::active(state)
        || state.force_tool()
        || (state.ui.gizmo == GizmoMode::Shape && state.tool == Tool::Select && state.ui.in_mode(PlateMode::Design))
}

/// Marker shapes.
const DISC: f32 = 0.0;
const DIAMOND: f32 = 1.0;
const SQUARE: f32 = 2.0;
/// The tick along a crease under the pointer, long (points).
const TICK_PX: f64 = 22.0;

/// The ring as drawn, retained for semantic queries between frames.
struct DrawnMenu {
    opening: Option<u64>,
    repeat_key: Option<u64>,
    bounds: Rect,
    layout: Arc<picks::MenuLayout>,
    items: Vec<picks::MenuItem>,
}

impl DrawnMenu {
    fn part_key(&self, slot: u8) -> Option<u64> {
        if slot == 0 { self.repeat_key } else { Some(4 + u64::from(slot)) }
    }
}

#[derive(Script, ScriptHook, WidgetRef, WidgetRegister)]
pub struct FabToolOverlay {
    #[uid]
    uid: WidgetUid,
    #[source]
    source: ScriptObjectRef,
    #[walk]
    walk: Walk,
    #[layout]
    layout: Layout,
    #[live]
    color_notice_warn: Vec4f,
    #[live]
    color_overlap: Vec4f,
    #[live]
    color_measure: Vec4f,
    #[live]
    color_section: Vec4f,
    #[live]
    color_accent: Vec4f,
    /// The Force render mode's text and its load kinds' colours.
    #[live]
    color_force_text: Vec4f,
    #[live]
    color_fixed: Vec4f,
    #[live]
    color_force: Vec4f,
    #[live]
    color_pressure: Vec4f,
    #[live]
    color_torque: Vec4f,
    #[live]
    draw_line: DrawToolLine,
    #[live]
    draw_marker: DrawToolMarker,
    #[live]
    draw_panel: DrawToolPanel,
    #[live]
    draw_marquee: DrawToolPanel,
    #[live]
    draw_quad: DrawToolQuad,
    #[live]
    draw_text: DrawText,
    #[live]
    draw_text_small: DrawText,
    #[rust]
    area: Area,
    #[rust(PaneId::PLATE_ZERO)]
    pub pane: PaneId,
    #[rust]
    next_frame: NextFrame,
    #[rust]
    blink_timer: Timer,
    #[rust]
    last_time: f64,
    #[rust]
    readout_shown: bool,
    #[rust]
    notice_revision: u64,
    /// The plate notice as drawn this frame (its words and where), for the semantic tree.
    #[rust]
    notice_shown: Option<(String, Rect)>,
    /// Whether the plate drawn this frame is a drag's preview, not committed (`PlateInfo::preview`),
    /// for the semantic tree: the view shows it by its shape, a reader by this.
    #[rust]
    preview_shown: bool,
    /// Select Other's rows as drawn (window points), for the pointer.
    #[rust]
    other_rows: Vec<Rect>,
    #[rust]
    menu_shown: Option<DrawnMenu>,
}

/// The colours a sketch and its handles draw in.
struct SketchPalette {
    ink: Vec4f,
    shape_idle: Vec4f,
    shape_lit: Vec4f,
    shape_hot: Vec4f,
    model_col: Vec4f,
    model_hot: Vec4f,
    fillet_col: Vec4f,
    chamfer_col: Vec4f,
    widget_col: Vec4f,
    widget_hot: Vec4f,
    halo: Vec4f,
    proj_idle: Vec4f,
    proj_sel: Vec4f,
}

impl SketchPalette {
    fn new(ink: Vec4f) -> Self {
        let fillet_col = vec4(0.16, 0.88, 0.96, 1.00);
        Self {
            ink,
            // 2D shape editing palette (warm amber / gold)
            shape_idle: vec4(0.95, 0.56, 0.20, 0.90),
            shape_lit: vec4(1.00, 0.78, 0.24, 1.00),
            shape_hot: vec4(1.00, 0.95, 0.72, 1.00),
            // 3D model editing palette (cool sky-blue / cyan; violet for chamfer)
            model_col: vec4(0.24, 0.74, 1.00, 1.00),
            model_hot: vec4(0.68, 0.92, 1.00, 1.00),
            fillet_col,
            chamfer_col: vec4(0.76, 0.50, 1.00, 1.00),
            // Helper widget palette (baby blue matching the bevel gizmos, cleanly distinct from shapes)
            widget_col: fillet_col,
            widget_hot: vec4(0.62, 0.97, 1.00, 1.00),
            halo: vec4(0.04, 0.05, 0.07, 0.82),
            proj_idle: vec4(0.16, 0.78, 0.84, 0.94),
            proj_sel: vec4(0.24, 0.96, 0.92, 1.00),
        }
    }
}

/// The sketch handles a frame drew, and where the value fields stand beside them.
#[derive(Default)]
struct SketchHandles {
    shape_grip: bool,
    lift: bool,
    bevel: bool,
    taper: bool,
    twist: bool,
    lathe_wall: bool,
    thickness: bool,
    fill: bool,
    end_shape: bool,
    lift_tip: Option<DVec2>,
    thickness_at: Option<DVec2>,
}

/// Where the next point of a sketch lands, to head its hint.
fn workplane_prefix(wp: &super::sketch::ResolvedWorkplane) -> String {
    if wp.on_surface {
        "On surface".to_string()
    } else if wp.plane.is_some() {
        if wp.z.abs() > 0.05 {
            format!("{} · {:+.0} mm", wp.label, wp.z)
        } else {
            wp.label.to_string()
        }
    } else {
        format!("{:.0} mm", wp.z)
    }
}

impl FabToolOverlay {
    /// True while the size readout is up (the overlay wants frames to take it down).
    fn draw_brush(&mut self, cx: &mut Cx2d, state: &AppState, proj: &ViewProjector) -> bool {
        let sculpt = crate::tools::sculpt::active(state);
        if !sculpt && !crate::tools::paint::active(state) { return false; }
        let (hit, size_at) = session::with(|s| if sculpt { (s.sculpt.hover, s.sculpt.size_at) } else { (s.paint.hover, s.paint.size_at) });
        let Some(hit) = hit else { return false };
        let radius_mm = if sculpt { state.ui.sculpt_radius } else { state.ui.paint_radius };
        let n = hit.normal;
        let axis = if n.z.abs() < 0.9 { vec3(0.0, 0.0, 1.0) } else { vec3(0.0, 1.0, 0.0) };
        let u = Vec3f::cross(n, axis).normalize();
        let v = Vec3f::cross(n, u).normalize();
        let radius = radius_mm as f32 * 0.001;
        let mut circle = Vec::with_capacity(48);
        for i in 0..48 {
            let angle = i as f32 * std::f32::consts::TAU / 48.0;
            if let Some(p) = proj.project(hit.point + (u * angle.cos() + v * angle.sin()) * radius) { circle.push(p); }
        }
        // A dark halo keeps the physical-size disc legible on light filaments.
        self.polyline(cx, &circle, true, vec4(0.0, 0.0, 0.0, 0.8), 3.5, false);
        // Erase and cutting brushes have a dashed, red-tinted ring.
        let erase = if sculpt { matches!(crate::tools::sculpt::operation(state), fab_paint_field::StrokeOp::Lower | fab_paint_field::StrokeOp::Crease | fab_paint_field::StrokeOp::ClayCarve) } else { crate::tools::paint::erasing(state) };
        let [r, g, b] = if erase { [1.0, 0.35, 0.3] } else if sculpt { [0.8, 0.8, 0.85] } else { state.ui.paint_color };
        self.polyline(cx, &circle, true, vec4(r, g, b, 1.0), 1.8, erase);
        if let Some(p) = proj.project(hit.point) { self.marker(cx, p, 2.5, vec4(r, g, b, 1.0), DISC, erase); }
        // The size readout by the ring while Shift+scroll sizes it: a floating label, no layout.
        let since = Cx::time_now() - size_at;
        if since < crate::tools::paint::SIZE_READOUT_SECS {
            let side = circle.iter().map(|p| p.x).fold(f64::MIN, f64::max);
            if let Some(c) = proj.project(hit.point) {
                self.halo_text(cx, dvec2(side.max(c.x) + 8.0, c.y - 6.0), &format!("{} mm", crate::tools::paint::diameter_text(radius_mm * 2.0)), vec4(1.0, 1.0, 1.0, 1.0));
            }
            return true;
        }
        false
    }

    // ---- picks -----------------------------------------------------------

    /// The picks for the AI ([`crate::tools::picks`]): a ring at each pick's spot with its words
    /// (a dashed box round a pick named without a spot), the one whose chat chip is under the
    /// pointer brighter; what a click would take, in words at the pointer (a short tick along a
    /// crease there); Select Other's list. An exact part's face and edge outlines are the
    /// viewport's (`DrawFabPickLines`), and a field part's edits are tinted where it draws them.
    fn draw_picks(&mut self, cx: &mut Cx2d, state: &AppState, proj: &ViewProjector, rect: Rect) {
        use crate::tools::picks::{on_plate, on_plate_for};
        let picks = &state.picks;
        // Pick commands (Round, Chamfer, Pull, Hole, Shell) live in the top-center contextual
        // `pick_bar` (`stage.rs`) and right-click marking menu.
        let at = |p: [f64; 3]| proj.project(vec3(p[0] as f32 * 0.001, p[1] as f32 * 0.001, p[2] as f32 * 0.001));
        let halo = vec4(0.04, 0.04, 0.04, 0.85);
        // Mode-specific corner vertex dots so Vertex (and subtly Any) selection modes immediately show selectable corners.
        if picks::active(state)
            && picks.filter.has_vertex()
            && state.params.command.is_none()
        {
            let is_vertex_mode = !picks.filter.is_any_preset();
            let dot_r = if is_vertex_mode { 4.1 } else { 2.5 };
            let dot_col = if is_vertex_mode {
                vec4(0.54, 0.84, 1.0, 0.96)
            } else {
                vec4(0.54, 0.84, 1.0, 0.55)
            };
            let has_sel = !state.scene_state.selection.set.is_empty();
            let mut drawn = 0usize;
            'verts: for part in &state.plate.parts {
                if part.hidden || part.insert || part.engine != PartEngine::Exact { continue; }
                if has_sel && !part.element.is_some_and(|el| state.scene_state.selection.contains(el)) {
                    continue;
                }
                let Some(topo) = &part.sub_topology else { continue };
                for &v in &topo.vertices {
                    if drawn >= 256 { break 'verts; }
                    let Some(plate_mm) = on_plate(state, &part.object, v) else { continue };
                    let plate_m = vec3(plate_mm[0] as f32 * 0.001, plate_mm[1] as f32 * 0.001, plate_mm[2] as f32 * 0.001);
                    let Some(sp) = proj.project(plate_m) else { continue };
                    if rect.contains(sp) && picks::vertex_visible(state, self.pane, proj, plate_m, sp) {
                        self.marker(cx, sp, dot_r + 1.4, halo, DISC, true);
                        self.marker(cx, sp, dot_r, dot_col, DISC, false);
                        drawn += 1;
                    }
                }
            }
        }
        // what a click would take on a crease (a tick along it) or a corner vertex (a snapped point dot)
        if let (Some(under), None, None) = (&picks.under, &picks.other, &picks.menu) {
            if under.view == (*state.view.camera(self.pane), rect) {
                if let Some((p, d)) = under.tick {
                    let ends = [0.0, 0.5].map(|k| on_plate(state, &under.object, [p[0] + d[0] * k, p[1] + d[1] * k, p[2] + d[2] * k]).and_then(at));
                    if let [Some(a), Some(b)] = ends {
                        let way = b - a;
                        let l = way.length();
                        if l > 1e-6 {
                            let half = way * (TICK_PX * 0.5 / l);
                            self.seg(cx, a - half, a + half, halo, 4.4, false);
                            self.seg(cx, a - half, a + half, self.color_measure, 2.2, false);
                        }
                    }
                }
                if let Some(vp) = under.point.and_then(|p| on_plate(state, &under.object, p)).and_then(at) {
                    self.marker(cx, vp, 7.6, halo, DISC, true);
                    self.marker(cx, vp, 5.6, self.color_measure, DISC, false);
                }
            }
        }
        let quiet_bevel_obj = state
            .params
            .command
            .as_ref()
            .filter(|c| c.param.label == "Edge bevel")
            .map(|c| c.object.as_str());
        for pick in picks.list.iter() {
            let lit = picks.lit.as_deref() == Some(pick.id.as_str());
            let quiet = !lit && quiet_bevel_obj == Some(pick.object.as_str());
            let color = if lit { vec4(1.0, 1.0, 1.0, 1.0) } else { self.color_accent };
            if matches!(pick.kind.as_str(), "vertex" | "spot") {
                if let Some(p) = pick.at.and_then(|(p, _)| on_plate_for(state, &pick.object, Some(pick.label.as_str()), p)).and_then(at) {
                    let r = if lit { 7.5 } else if quiet { 4.8 } else { 5.8 };
                    self.marker(cx, p, r + 1.5, halo, DISC, true);
                    self.marker(cx, p, r, color, DISC, false);
                }
            } else if pick.at.is_none()
                && pick.outline.is_empty()
                && pick.surface.is_none()
                && pick.tint.is_empty()
            {
                if let Some((lo, hi)) = pick.bounds {
                    let corner = |c: usize| on_plate_for(state, &pick.object, Some(pick.label.as_str()), [if c & 1 == 0 { lo[0] } else { hi[0] }, if c & 2 == 0 { lo[1] } else { hi[1] }, if c & 4 == 0 { lo[2] } else { hi[2] }]).and_then(at);
                    let corners: Vec<Option<DVec2>> = (0..8).map(corner).collect();
                    for (a, b) in [(0, 1), (2, 3), (4, 5), (6, 7), (0, 2), (1, 3), (4, 6), (5, 7), (0, 4), (1, 5), (2, 6), (3, 7)] {
                        if let (Some(a), Some(b)) = (corners[a], corners[b]) {
                            self.seg(cx, a, b, color, if lit { 2.0 } else { 1.3 }, true);
                        }
                    }
                }
            }
        }
        if let (Some(under), None, None) = (&picks.under, &picks.other, &picks.menu) {
            if under.view == (*state.view.camera(self.pane), rect) {
                let tw = self.draw_text_small.prepare_single_line_run(cx, &under.words)
                    .map(|r| r.width_in_lpxs as f64)
                    .unwrap_or_else(|| under.words.chars().count() as f64 * 6.5);
                let size = dvec2(tw + 14.0, 20.0);
                let mut pos = under.at + dvec2(14.0, 14.0);
                if pos.x + size.x > rect.pos.x + rect.size.x - 6.0 {
                    pos.x = (under.at.x - size.x - 10.0).max(rect.pos.x + 6.0);
                }
                if pos.y + size.y > rect.pos.y + rect.size.y - 6.0 {
                    pos.y = (under.at.y - size.y - 10.0).max(rect.pos.y + 6.0);
                }
                self.draw_panel.color = vec4(0.06, 0.06, 0.07, 0.90);
                self.draw_panel.draw_abs(cx, Rect { pos, size });
                self.small_text(cx, pos + dvec2(7.0, 4.0), &under.words, self.color_measure);
            }
        }
        self.other_rows.clear();
        if let Some(other) = &picks.other {
            const ROW: f64 = 20.0;
            let width = other.rows.iter().map(|r| r.kind.len() + r.label.len() + 2).max().unwrap_or(8) as f64 * 6.5 + 28.0;
            let top = other.at + dvec2(12.0, 8.0);
            let height = ROW * other.rows.len().max(1) as f64 + 8.0;
            self.draw_panel.draw_abs(cx, Rect { pos: top, size: dvec2(width, height) });
            if other.rows.is_empty() {
                self.small_text(cx, top + dvec2(10.0, 7.0), "nothing along the pointer", self.color_measure);
            }
            for (i, row) in other.rows.iter().enumerate() {
                let rect = Rect { pos: top + dvec2(0.0, 4.0 + ROW * i as f64), size: dvec2(width, ROW) };
                let hover = other.hover == Some(i);
                if hover {
                    self.marker(cx, rect.pos + dvec2(9.0, ROW * 0.5), 3.0, self.color_accent, DISC, false);
                }
                self.small_text(cx, rect.pos + dvec2(18.0, 4.0), &format!("{}  {}", row.kind, row.label), if hover { vec4(1.0, 1.0, 1.0, 1.0) } else { self.color_measure });
                self.other_rows.push(rect);
            }
        }
        if let Some(menu) = picks.menu.as_ref().filter(|m| m.pane == self.pane) {
            self.draw_menu(cx, menu, rect, halo);
        }
    }

    fn shape_handles(&self, cx: &Cx) -> WidgetRef {
        let tree = cx.widget_tree();
        tree.parent_of(self.uid).map(|parent| tree.find_within(parent, ids!(shape_handles))).unwrap_or_default()
    }

    fn draw_menu(&mut self, cx: &mut Cx2d, menu: &picks::MarkingMenu, view: Rect, halo: Vec4f) {
        let dark = vec4(0.06, 0.06, 0.07, 0.95);
        let white = vec4(1.0, 1.0, 1.0, 1.0);
        let previous_panel = self.draw_panel.color;
        if menu.stroke {
            self.seg(cx, menu.at, menu.pointer, halo, 4.4, false);
            self.seg(cx, menu.at, menu.pointer, self.color_accent, 2.2, false);
        }
        self.marker(cx, menu.at, picks::HUB_RADIUS + 2.0, halo, DISC, true);
        self.marker(cx, menu.at, picks::HUB_RADIUS, self.color_accent, DISC, true);
        for (slot, rect, lines) in &menu.layout.pills {
            let hot = menu.hot == Some(*slot);
            let panel = if hot { self.color_accent } else { dark };
            let disabled = menu.items.iter().any(|item| item.slot == *slot && item.disabled);
            let text = if disabled { vec4(0.55, 0.55, 0.55, 1.0) } else if hot { white } else { self.color_measure };
            self.menu_pill(cx, *rect, lines, panel, text);
        }
        // what the stroke will do: its words beside the hot pill, away from the hub
        if let Some(item) = menu.items.iter().find(|item| Some(item.slot) == menu.hot) {
            if let Some((rect, lines)) = picks::chip_rect(view, &menu.layout, item.slot, menu.pointer, &item.words) {
                self.menu_pill(cx, rect, &lines, dark, white);
            }
        }
        self.draw_panel.color = previous_panel;
        if self.menu_shown.as_ref().is_none_or(|shown| shown.opening.is_none() || !Arc::ptr_eq(&shown.layout, &menu.layout)) {
            let hub = Rect { pos: menu.at, size: DVec2::default() }.add_margin(DVec2::all(picks::HUB_RADIUS));
            let bounds = menu.layout.pills.iter().fold(hub, |bounds, (_, rect, _)| bounds.hull(*rect));
            let (opening, repeat_key) = self.shape_handles(cx).borrow::<super::handles::FabShapeHandles>()
                .filter(|handles| handles.pane == self.pane)
                .map_or((None, None), |handles| (handles.opening(), handles.repeat_part_key()));
            self.menu_shown = Some(DrawnMenu { opening, repeat_key, bounds, layout: menu.layout.clone(), items: menu.items.clone() });
        }
    }

    fn menu_pill(&mut self, cx: &mut Cx2d, rect: Rect, lines: &[String], panel: Vec4f, text: Vec4f) {
        self.draw_panel.color = panel;
        self.draw_panel.draw_abs(cx, rect);
        for (i, line) in lines.iter().enumerate() {
            self.small_text(cx, rect.pos + dvec2(9.0, 4.0 + i as f64 * 14.0), line, text);
        }
    }

    /// Select Other is the pointer's while it is open: a row under it lights up, a press picks
    /// that row or closes the list, Esc closes it.
    fn other_event(&mut self, cx: &mut Cx, event: &Event, state: &mut AppState) {
        use crate::tools::picks::PickAction;
        let Some(other) = &mut state.picks.other else { return };
        match event {
            Event::MouseMove(e) => {
                let hover = self.other_rows.iter().position(|r| r.contains(e.abs));
                if hover != other.hover {
                    other.hover = hover;
                    self.area.redraw(cx);
                }
            }
            Event::MouseDown(e) => cx.action(PickAction::Row(self.other_rows.iter().position(|r| r.contains(e.abs)))),
            Event::KeyDown(ke) if ke.key_code == KeyCode::Escape => cx.action(PickAction::Row(None)),
            _ => {}
        }
    }

    // ---- the marker's marks ---------------------------------------------

    /// The marks the person drew for the AI: the raw line while the worker resolves a stroke,
    /// then the stroke as it sits on the model (it turns with the camera and moves with its
    /// part), a halo under one bright line, a number beside each.
    fn draw_marks(&mut self, cx: &mut Cx2d, state: &AppState, proj: &ViewProjector, rect: Rect) {
        use crate::tools::annotate::{lines, COLOR, WIDTH};
        let halo = vec4(0.04, 0.04, 0.04, 0.85);
        for line in lines(state, proj, self.pane) {
            let points: Vec<DVec2> = line.points.iter().map(|p| *p + rect.pos).collect();
            if points.len() == 1 {
                self.marker(cx, points[0], WIDTH + 2.0, halo, DISC, false);
                self.marker(cx, points[0], WIDTH, COLOR, DISC, false);
            } else {
                self.polyline(cx, &points, line.closed, halo, WIDTH + 2.5, false);
                self.polyline(cx, &points, line.closed, COLOR, WIDTH, false);
            }
            if let Some(number) = line.number {
                let top = points.iter().fold(points[0], |a, p| if p.y < a.y { *p } else { a });
                self.halo_text(cx, top + dvec2(6.0, -18.0), &number.to_string(), COLOR);
            }
        }
    }

    // ---- primitives ---------------------------------------------------

    fn seg(&mut self, cx: &mut Cx2d, a: DVec2, b: DVec2, color: Vec4f, width: f64, dash: bool) {
        self.seg_dash(cx, a, b, color, width, if dash { 9.0 } else { 0.0 })
    }

    /// `dash_px` is the dash period in points; 0 draws a solid line.
    fn seg_dash(&mut self, cx: &mut Cx2d, a: DVec2, b: DVec2, color: Vec4f, width: f64, dash_px: f64) {
        let pad = width + 3.0;
        let pos = dvec2(a.x.min(b.x) - pad, a.y.min(b.y) - pad);
        let size = dvec2(
            (a.x - b.x).abs() + pad * 2.0,
            (a.y - b.y).abs() + pad * 2.0,
        );
        if size.x > 8000.0 || size.y > 8000.0 || !size.x.is_finite() || !size.y.is_finite() {
            return;
        }
        self.draw_line.color = color;
        self.draw_line.line_a = vec2((a.x - pos.x) as f32, (a.y - pos.y) as f32);
        self.draw_line.line_b = vec2((b.x - pos.x) as f32, (b.y - pos.y) as f32);
        self.draw_line.line_width = width as f32;
        self.draw_line.dash = dash_px as f32;
        self.draw_line.draw_abs(cx, Rect { pos, size });
    }

    fn marker(&mut self, cx: &mut Cx2d, p: DVec2, r: f64, color: Vec4f, shape: f32, hollow: bool) {
        if !p.x.is_finite() || !p.y.is_finite() {
            return;
        }
        self.draw_marker.color = color;
        self.draw_marker.shape = shape;
        self.draw_marker.hollow = if hollow { 1.0 } else { 0.0 };
        self.draw_marker.draw_abs(
            cx,
            Rect {
                pos: p - dvec2(r, r),
                size: dvec2(r * 2.0, r * 2.0),
            },
        );
    }

    /// Text with a dark halo, so it reads over any shading mode.
    fn halo_text(&mut self, cx: &mut Cx2d, p: DVec2, text: &str, color: Vec4f) {
        let dark = vec4(0.04, 0.04, 0.04, 0.9);
        self.draw_text.color = dark;
        for (dx, dy) in [(-1.0, 0.0), (1.0, 0.0), (0.0, -1.0), (0.0, 1.0)] {
            self.draw_text.draw_abs(cx, p + dvec2(dx, dy), text);
        }
        self.draw_text.color = color;
        self.draw_text.draw_abs(cx, p, text);
    }

    fn small_text(&mut self, cx: &mut Cx2d, p: DVec2, text: &str, color: Vec4f) {
        self.draw_text_small.color = color;
        self.draw_text_small.draw_abs(cx, p, text);
    }

    /// One or more closed polygon loops (outer + optional holes, screen points) filled with
    /// diagonal lines `gap` apart using even-odd scanline pairing so holes stay clear.
    fn hatch_loops(&mut self, cx: &mut Cx2d, loops: &[Vec<DVec2>], gap: f64, color: Vec4f) {
        let mut lo = f64::MAX;
        let mut hi = f64::MIN;
        let u = |p: DVec2| p.x + p.y;
        let mut any = false;
        for poly in loops {
            if poly.len() < 3 { continue; }
            any = true;
            for p in poly {
                let up = u(*p);
                lo = lo.min(up);
                hi = hi.max(up);
            }
        }
        if !any || !lo.is_finite() || !hi.is_finite() {
            return;
        }
        let mut k = (lo / gap).ceil() * gap;
        while k < hi {
            let mut hits: Vec<DVec2> = Vec::new();
            for poly in loops {
                let n = poly.len();
                if n < 3 { continue; }
                for i in 0..n {
                    let (a, b) = (poly[i], poly[(i + 1) % n]);
                    let (ua, ub) = (u(a), u(b));
                    if (ua > k) != (ub > k) {
                        let t = (k - ua) / (ub - ua);
                        hits.push(a + (b - a) * t);
                    }
                }
            }
            hits.sort_by(by_x);
            for pair in hits.chunks(2) {
                if let [a, b] = pair {
                    self.seg(cx, *a, *b, color, 1.0, false);
                }
            }
            k += gap;
        }
    }

    /// A closed polygon (screen points) filled with diagonal lines `gap` apart: a shape's fill.
    /// O(edges x lines).
    fn hatch(&mut self, cx: &mut Cx2d, poly: &[DVec2], gap: f64, color: Vec4f) {
        if poly.len() < 3 {
            return;
        }
        // along the diagonal u = x + y: each line u = k gap crosses the edges an even number of times
        let u = |p: DVec2| p.x + p.y;
        let (lo, hi) = poly.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| (lo.min(u(*p)), hi.max(u(*p))));
        let mut k = (lo / gap).ceil() * gap;
        let n = poly.len();
        while k < hi {
            let mut hits: Vec<DVec2> = Vec::new();
            for i in 0..n {
                let (a, b) = (poly[i], poly[(i + 1) % n]);
                let (ua, ub) = (u(a), u(b));
                if (ua > k) != (ub > k) {
                    let t = (k - ua) / (ub - ua);
                    hits.push(a + (b - a) * t);
                }
            }
            hits.sort_by(by_x);
            for pair in hits.chunks(2) {
                if let [a, b] = pair {
                    self.seg(cx, *a, *b, color, 1.0, false);
                }
            }
            k += gap;
        }
    }

    fn fill_quad(&mut self, cx: &mut Cx2d, pts: [DVec2; 4], color: Vec4f) {
        let min_x = pts.iter().map(|p| p.x).fold(f64::INFINITY, f64::min) - 1.5;
        let min_y = pts.iter().map(|p| p.y).fold(f64::INFINITY, f64::min) - 1.5;
        let max_x = pts.iter().map(|p| p.x).fold(f64::NEG_INFINITY, f64::max) + 1.5;
        let max_y = pts.iter().map(|p| p.y).fold(f64::NEG_INFINITY, f64::max) + 1.5;
        if !(max_x > min_x && max_y > min_y) {
            return;
        }
        let pos = dvec2(min_x, min_y);
        let size = dvec2(max_x - min_x, max_y - min_y);
        self.draw_quad.color = color;
        self.draw_quad.p0 = vec2((pts[0].x - pos.x) as f32, (pts[0].y - pos.y) as f32);
        self.draw_quad.p1 = vec2((pts[1].x - pos.x) as f32, (pts[1].y - pos.y) as f32);
        self.draw_quad.p2 = vec2((pts[2].x - pos.x) as f32, (pts[2].y - pos.y) as f32);
        self.draw_quad.p3 = vec2((pts[3].x - pos.x) as f32, (pts[3].y - pos.y) as f32);
        self.draw_quad.draw_abs(cx, Rect { pos, size });
    }

    /// Render the inline 3D text editing caret, perspective-projected selection highlights, edit
    /// frame, and OS IME anchor directly on the 2D or 3D text's plane.
    fn draw_inline_text_edit(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect) {
        let Some(te) = super::sketch::active_text_edit() else { return };
        if te.pane != self.pane {
            return;
        }
        let Some(layout) = te.current.layout() else { return };
        let extra_h = super::text_editor::edit_plane_z_offset(state, &te, self.pane);
        let z = te.base.z + extra_h;
        let pane = self.pane;
        let proj = ViewProjector::new(*state.view.camera(pane), rect);
        let to_screen = |local: [f64; 2]| -> Option<DVec2> {
            let pl_pt = te.current.place_pt(local);
            let p3 = match te.base.plane {
                Some(pl) => pl.to_plate(pl_pt, z),
                None => [pl_pt[0], pl_pt[1], z],
            };
            proj.project(super::transform::mm_to_world(p3))
        };
        let accent = self.color_accent;
        // Subtle dashed edit frame around the active text bounds (even when temporarily empty).
        let (b0, b1) = layout.bounds();
        let pad = (te.current.size * 0.14).clamp(0.6, 3.0);
        let frame_pts: Vec<DVec2> = [
            [b0[0] - pad, b0[1] - pad],
            [b1[0] + pad, b0[1] - pad],
            [b1[0] + pad, b1[1] + pad],
            [b0[0] - pad, b1[1] + pad],
        ]
        .into_iter()
        .filter_map(to_screen)
        .collect();
        if frame_pts.len() == 4 {
            self.polyline(cx, &frame_pts, true, vec4(accent.x, accent.y, accent.z, 0.72), 1.4, true);
        }

        // Perspective-projected selection highlights across all selected lines.
        if te.cursor != te.anchor {
            let sel_col = vec4(accent.x, accent.y, accent.z, 0.34);
            let sel_edge = vec4(accent.x, accent.y, accent.z, 0.75);
            for (r0, r1) in layout.selection_rects(te.anchor, te.cursor) {
                if let (Some(q0), Some(q1), Some(q2), Some(q3)) = (
                    to_screen([r0[0], r0[1]]),
                    to_screen([r1[0], r0[1]]),
                    to_screen([r1[0], r1[1]]),
                    to_screen([r0[0], r1[1]]),
                ) {
                    self.fill_quad(cx, [q0, q1, q2, q3], sel_col);
                    self.polyline(cx, &[q0, q1, q2, q3], true, sel_edge, 1.0, false);
                }
            }
        }

        // Crisp blinking 3D-projected caret + OS IME anchor rect.
        let (c_bot, c_top) = layout.caret_segment(te.cursor);
        if let (Some(a), Some(b)) = (to_screen(c_bot), to_screen(c_top)) {
            let elapsed = (Cx::time_now() - te.blink_epoch).max(0.0);
            let caret_on = elapsed < 0.55 || ((elapsed * 2.0) as u64) % 2 == 0;
            if caret_on {
                let halo = vec4(0.04, 0.05, 0.07, 0.90);
                self.seg(cx, a, b, halo, 4.0, false);
                self.seg(cx, a, b, vec4(1.0, 1.0, 1.0, 0.98), 2.0, false);
            }
            let min_x = a.x.min(b.x);
            let min_y = a.y.min(b.y);
            let h = (a.y - b.y).abs().max(14.0);
            let ime_rect = Rect { pos: dvec2(min_x, min_y), size: dvec2(2.0, h) };
            super::sync_creation_ime_rect(cx, self.area, ime_rect);
        }
    }

    fn polyline(&mut self, cx: &mut Cx2d, pts: &[DVec2], closed: bool, color: Vec4f, width: f64, dash: bool) {
        if pts.len() < 2 {
            return;
        }
        for w in pts.windows(2) {
            self.seg(cx, w[0], w[1], color, width, dash);
        }
        if closed && pts.len() > 2 {
            self.seg(cx, pts[pts.len() - 1], pts[0], color, width, dash);
        }
    }

    /// A crisp chevron arrowhead at `tip`, pointing along unit vector `dir`, with a dark halo.
    fn arrow_head(&mut self, cx: &mut Cx2d, tip: DVec2, dir: DVec2, len: f64, spread: f64, width: f64, color: Vec4f) {
        let l = dir.length();
        if l < 1e-6 {
            return;
        }
        let u = dir / l;
        let n = dvec2(-u.y, u.x);
        let left = tip - u * len + n * spread;
        let right = tip - u * len - n * spread;
        let halo = vec4(0.04, 0.05, 0.07, 0.85);
        self.seg(cx, tip, left, halo, width + 2.2, false);
        self.seg(cx, tip, right, halo, width + 2.2, false);
        self.seg(cx, tip, left, color, width, false);
        self.seg(cx, tip, right, color, width, false);
    }

    /// A double-headed arrow centered at `at` along `dir` (`<===>`), with dark halo for contrast.
    fn double_arrow(&mut self, cx: &mut Cx2d, at: DVec2, dir: DVec2, half_len: f64, width: f64, color: Vec4f) {
        let l = dir.length();
        let u = if l > 1e-6 { dir / l } else { dvec2(1.0, 0.0) };
        let a = at - u * half_len;
        let b = at + u * half_len;
        let halo = vec4(0.04, 0.05, 0.07, 0.85);
        self.seg(cx, a, b, halo, width + 2.2, false);
        self.seg(cx, a, b, color, width, false);
        self.arrow_head(cx, a, dvec2(-u.x, -u.y), 6.5, 4.2, width, color);
        self.arrow_head(cx, b, u, 6.5, 4.2, width, color);
    }

    /// Hover tooltip bubble beside an on-canvas handle, clamped to `rect`, with a domain-coded
    /// accent strip along its left edge (warm amber for 2D shapes, cool blue/cyan for 3D model,
    /// violet for chamfer).
    fn tooltip_box(&mut self, cx: &mut Cx2d, rect: Rect, at: DVec2, title: &str, hint: &str, accent: Vec4f) {
        let title_w = self.draw_text.prepare_single_line_run(cx, title)
            .map(|r| r.width_in_lpxs as f64)
            .unwrap_or(title.chars().count() as f64 * 6.8);
        let hint_w = if hint.is_empty() {
            0.0
        } else {
            self.draw_text_small.prepare_single_line_run(cx, hint)
                .map(|r| r.width_in_lpxs as f64)
                .unwrap_or(hint.chars().count() as f64 * 6.2)
        };
        let pad_left = 12.0;
        let pad_right = 10.0;
        let w = title_w.max(hint_w) + pad_left + pad_right;
        let h = if hint.is_empty() { 24.0 } else { 38.0 };
        let mut x = at.x + 16.0;
        let mut y = at.y - h - 10.0;
        if x + w > rect.pos.x + rect.size.x - 8.0 {
            x = (at.x - w - 16.0).max(rect.pos.x + 8.0);
        }
        if y < rect.pos.y + 8.0 {
            y = (at.y + 16.0).min((rect.pos.y + rect.size.y - h - 8.0).max(rect.pos.y + 8.0));
        }
        let box_rect = Rect { pos: dvec2(x, y), size: dvec2(w, h) };
        let prev = self.draw_panel.color;
        self.draw_panel.color = vec4(0.06, 0.07, 0.09, 0.94);
        self.draw_panel.draw_abs(cx, box_rect);
        // Domain-coded accent bar along the left edge of the tooltip.
        self.seg(cx, dvec2(x + 4.0, y + 5.0), dvec2(x + 4.0, y + h - 5.0), accent, 2.5, false);
        self.draw_panel.color = prev;
        self.draw_text.color = vec4(0.96, 0.97, 0.99, 1.0);
        self.draw_text.draw_abs(cx, dvec2(x + pad_left, y + 5.0), title);
        if !hint.is_empty() {
            self.small_text(cx, dvec2(x + pad_left, y + 20.0), hint, vec4(0.68, 0.73, 0.80, 1.0));
        }
    }

    /// Render dynamic inline textual dimension inputs positioned beside a primitive or sketch object.
    /// Pills automatically avoid overlapping each other and stay clamped inside `rect`.
    fn draw_dim_pills(
        &mut self,
        cx: &mut Cx2d,
        rect: Rect,
        pills: &[super::dim_input::DimPill],
        accent: Vec4f,
        hint: &str,
    ) -> Vec<Rect> {
        if pills.is_empty() {
            return Vec::new();
        }
        let pad_x = 7.0;
        let gap = 5.0;
        let pill_h = 24.0;
        let measure = |this: &mut Self, cx: &mut Cx2d, s: &str, small: bool| -> f64 {
            if s.is_empty() {
                return 0.0;
            }
            if small {
                this.draw_text_small
                    .prepare_single_line_run(cx, s)
                    .map(|r| r.width_in_lpxs as f64)
                    .unwrap_or(s.chars().count() as f64 * 6.0)
            } else {
                this.draw_text
                    .prepare_single_line_run(cx, s)
                    .map(|r| r.width_in_lpxs as f64)
                    .unwrap_or(s.chars().count() as f64 * 6.8)
            }
        };

        // Measure and compute initial screen-clamped rects for each pill.
        let mut laid: Vec<(Rect, f64, f64, f64)> = Vec::with_capacity(pills.len());
        for p in pills {
            let lbl_w = measure(self, cx, &p.label, true);
            let val_str = if p.text.is_empty() { " " } else { p.text.as_str() };
            let val_w = measure(self, cx, val_str, false).max(16.0);
            let unit_w = if p.unit.is_empty() { 0.0 } else { measure(self, cx, p.unit, true) + 3.0 };
            let w = pad_x + lbl_w + gap + val_w + unit_w + pad_x + 4.0;
            let x = (p.anchor.x - w * 0.5)
                .clamp(rect.pos.x + 8.0, (rect.pos.x + rect.size.x - w - 8.0).max(rect.pos.x + 8.0));
            let y = (p.anchor.y - pill_h * 0.5)
                .clamp(rect.pos.y + 8.0, (rect.pos.y + rect.size.y - pill_h - 28.0).max(rect.pos.y + 8.0));
            laid.push((Rect { pos: dvec2(x, y), size: dvec2(w, pill_h) }, lbl_w, val_w, unit_w));
        }

        // De-overlap pills vertically so multi-field objects (e.g. Box W/D/H in top-down view) never collide.
        for _ in 0..4 {
            for i in 0..laid.len() {
                for j in (i + 1)..laid.len() {
                    let ri = laid[i].0;
                    let rj = laid[j].0;
                    let ox = ri.pos.x < rj.pos.x + rj.size.x + 4.0 && rj.pos.x < ri.pos.x + ri.size.x + 4.0;
                    let oy = ri.pos.y < rj.pos.y + rj.size.y + 4.0 && rj.pos.y < ri.pos.y + ri.size.y + 4.0;
                    if ox && oy {
                        let ny = (ri.pos.y + ri.size.y + 6.0)
                            .min((rect.pos.y + rect.size.y - rj.size.y - 28.0).max(rect.pos.y + 8.0));
                        if (ny - rj.pos.y).abs() < 1.0 {
                            laid[j].0.pos.y = (ri.pos.y - rj.size.y - 6.0).max(rect.pos.y + 8.0);
                        } else {
                            laid[j].0.pos.y = ny;
                        }
                    }
                }
            }
        }

        let prev_panel = self.draw_panel.color;
        let border_err = vec4(0.98, 0.40, 0.40, 1.0);
        let mut active_rect: Option<Rect> = None;

        // Draw inactive pills first so the focused pill always renders cleanly on top.
        for pass in [false, true] {
            for (idx, p) in pills.iter().enumerate() {
                if p.active != pass {
                    continue;
                }
                let (r, lbl_w, val_w, _) = laid[idx];
                if p.active {
                    active_rect = Some(r);
                }
                // Subtle leader tick from exact geometric anchor to pill edge if de-overlapped.
                let cx_p = r.pos.x + r.size.x * 0.5;
                let cy_p = r.pos.y + r.size.y * 0.5;
                if (dvec2(cx_p, cy_p) - p.anchor).length() > pill_h * 0.8 {
                    let leader_col = if p.active {
                        vec4(accent.x, accent.y, accent.z, 0.55)
                    } else {
                        vec4(0.55, 0.62, 0.72, 0.35)
                    };
                    self.seg_dash(cx, p.anchor, dvec2(cx_p, cy_p), leader_col, 1.0, 3.0);
                    self.marker(cx, p.anchor, 2.5, leader_col, DISC, false);
                }

                // Background panel.
                self.draw_panel.color = if p.active {
                    vec4(0.06, 0.11, 0.16, 0.97)
                } else {
                    vec4(0.06, 0.08, 0.11, 0.88)
                };
                self.draw_panel.draw_abs(cx, r);

                // Crisp border outline.
                let border_col = if p.invalid {
                    border_err
                } else if p.active {
                    accent
                } else {
                    vec4(0.38, 0.46, 0.56, 0.62)
                };
                let bw = if p.active { 1.75 } else { 1.0 };
                let x0 = r.pos.x;
                let y0 = r.pos.y;
                let x1 = r.pos.x + r.size.x;
                let y1 = r.pos.y + r.size.y;
                let frame = [dvec2(x0, y0), dvec2(x1, y0), dvec2(x1, y1), dvec2(x0, y1)];
                self.polyline(cx, &frame, true, border_col, bw, false);

                // Label text.
                let lbl_col = if p.active {
                    vec4(accent.x, accent.y, accent.z, 0.95)
                } else {
                    vec4(0.62, 0.70, 0.80, 0.90)
                };
                self.small_text(cx, dvec2(x0 + pad_x, y0 + 6.0), &p.label, lbl_col);

                // Value text (+ selection highlight when freshly tabbed, or caret while typing).
                let val_x = x0 + pad_x + lbl_w + gap;
                if p.active && p.selected_all && !p.text.is_empty() {
                    self.draw_panel.color = vec4(accent.x * 0.45, accent.y * 0.55, accent.z * 0.65, 0.42);
                    self.draw_panel.draw_abs(cx, Rect { pos: dvec2(val_x - 2.0, y0 + 3.0), size: dvec2(val_w + 4.0, pill_h - 6.0) });
                }
                self.draw_text.color = if p.invalid {
                    vec4(1.0, 0.62, 0.62, 1.0)
                } else if p.active {
                    vec4(0.98, 0.99, 1.0, 1.0)
                } else {
                    vec4(0.84, 0.88, 0.93, 0.92)
                };
                self.draw_text.draw_abs(cx, dvec2(val_x, y0 + 4.5), &p.text);

                if p.active && !p.selected_all {
                    let typed_w = measure(self, cx, &p.text, false);
                    let cx_caret = val_x + typed_w + 1.5;
                    self.seg(cx, dvec2(cx_caret, y0 + 4.5), dvec2(cx_caret, y1 - 4.5), accent, 1.6, false);
                }

                // Unit suffix.
                if !p.unit.is_empty() {
                    let ux = val_x + val_w + 3.0;
                    self.small_text(cx, dvec2(ux, y0 + 6.0), p.unit, vec4(0.55, 0.62, 0.72, 0.90));
                }
            }
        }

        // Subtle single-line keyboard hint right beneath the focused pill.
        if !hint.is_empty() {
            if let Some(ar) = active_rect {
                let hw = measure(self, cx, hint, true) + 12.0;
                let hx = (ar.pos.x + ar.size.x * 0.5 - hw * 0.5)
                    .clamp(rect.pos.x + 8.0, (rect.pos.x + rect.size.x - hw - 8.0).max(rect.pos.x + 8.0));
                let hy = (ar.pos.y + ar.size.y + 5.0)
                    .min((rect.pos.y + rect.size.y - 20.0).max(rect.pos.y + 8.0));
                self.draw_panel.color = vec4(0.05, 0.06, 0.08, 0.86);
                self.draw_panel.draw_abs(cx, Rect { pos: dvec2(hx, hy), size: dvec2(hw, 17.0) });
                self.small_text(cx, dvec2(hx + 6.0, hy + 2.5), hint, vec4(0.70, 0.77, 0.86, 0.95));
            }
        }
        if let Some(ar) = active_rect {
            if !cx.cx.key_focus_takes_text() {
                super::sync_creation_ime_rect(
                    cx.cx,
                    self.area,
                    Rect { pos: ar.pos - rect.pos, size: ar.size },
                );
            }
        }
        self.draw_panel.color = prev_panel;
        laid.into_iter().map(|(r, ..)| r).collect()
    }

    fn draw_post_op_dim(&mut self, cx: &mut Cx2d, proj: &ViewProjector, rect: Rect) {
        let Some((hint, pills)) = super::post_op::overlay_pills(self.pane, proj, rect) else {
            return;
        };
        let rects = self.draw_dim_pills(cx, rect, &pills, self.color_accent, &hint);
        super::post_op::set_pill_rects(rects);
    }

    // ---- interactive 3D primitive preview (`primitive`) ---------------------

    fn draw_primitive(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect) {
        let Some(spec) = super::primitive::preview_geometry(state) else { return };
        let pane = self.pane;
        let pt = |p: [f64; 3]| {
            let plate = match spec.plane {
                Some(pl) => pl.to_plate([p[0], p[1]], p[2]),
                None => p,
            };
            super::sketch::screen_3d(state, rect, pane, plate)
        };
        let accent = vec4(0.16, 0.88, 0.96, 1.0);
        let accent_hot = vec4(0.62, 0.97, 1.00, 1.0);
        let wire_col = if spec.dragging {
            vec4(0.24, 0.88, 0.98, 0.95)
        } else {
            vec4(0.24, 0.88, 0.98, 0.58)
        };
        let rib_col = if spec.dragging {
            vec4(0.24, 0.88, 0.98, 0.65)
        } else {
            vec4(0.24, 0.88, 0.98, 0.36)
        };
        let width = if spec.dragging { 1.8 } else { 1.35 };
        let [cx0, cy0] = spec.at;
        let z0 = spec.z;

        // Draw a small placement reticle at the center / anchor on the active plane.
        let reticle_at = spec.anchor.unwrap_or(spec.at);
        if let Some(s) = pt([reticle_at[0], reticle_at[1], z0]) {
            self.marker(cx, s, 4.0, accent, DISC, !spec.dragging);
        }
        // Draw active object/sketch snap indicator for 3D primitive placement.
        if let Some(sn) = super::primitive::draft().snapped.as_ref() {
            let halo = vec4(0.05, 0.06, 0.08, 0.92);
            let snap_col = match sn.kind {
                super::sketch::SnapKind::FaceCenter
                | super::sketch::SnapKind::CircleCenter
                | super::sketch::SnapKind::ObjVertex
                | super::sketch::SnapKind::ObjMidpoint
                | super::sketch::SnapKind::ObjEdge => vec4(0.24, 0.88, 0.98, 1.0),
                _ => vec4(0.98, 0.66, 0.24, 1.0),
            };
            let plate = match sn.plane {
                Some(pl) => pl.to_plate(sn.at, sn.z),
                None => [sn.at[0], sn.at[1], sn.z],
            };
            if let Some(at) = super::sketch::screen_3d(state, rect, pane, plate) {
                let (shape, r) = match sn.kind {
                    super::sketch::SnapKind::FaceCenter | super::sketch::SnapKind::CircleCenter => (DISC, 8.2),
                    super::sketch::SnapKind::ObjVertex | super::sketch::SnapKind::Origin => (SQUARE, 7.2),
                    super::sketch::SnapKind::ObjMidpoint | super::sketch::SnapKind::Endpoint => (DIAMOND, 7.2),
                    _ => (DISC, 6.4),
                };
                self.marker(cx, at, r + 1.4, halo, shape, true);
                self.marker(cx, at, r, snap_col, shape, true);
                if matches!(sn.kind, super::sketch::SnapKind::FaceCenter | super::sketch::SnapKind::CircleCenter) {
                    self.marker(cx, at, 2.8, snap_col, DISC, false);
                    let tick = 5.5;
                    self.seg(cx, at - dvec2(tick, 0.0), at + dvec2(tick, 0.0), snap_col, 1.3, false);
                    self.seg(cx, at - dvec2(0.0, tick), at + dvec2(0.0, tick), snap_col, 1.3, false);
                }
                self.halo_text(cx, at + dvec2(10.0, -18.0), sn.what, snap_col);
            }
        }
        let cross_r = 4.0;
        for (a, b) in [
            ([reticle_at[0] - cross_r, reticle_at[1], z0], [reticle_at[0] + cross_r, reticle_at[1], z0]),
            ([reticle_at[0], reticle_at[1] - cross_r, z0], [reticle_at[0], reticle_at[1] + cross_r, z0]),
        ] {
            if let (Some(pa), Some(pb)) = (pt(a), pt(b)) {
                self.seg(cx, pa, pb, vec4(accent.x, accent.y, accent.z, 0.55), 1.0, false);
            }
        }
        if let (Some(a), Some(b)) = (spec.anchor, spec.cursor) {
            if let (Some(pa), Some(pb)) = (pt([a[0], a[1], z0]), pt([b[0], b[1], z0])) {
                self.seg(cx, pa, pb, vec4(accent_hot.x, accent_hot.y, accent_hot.z, 0.88), 1.25, true);
                self.marker(cx, pb, 3.5, accent_hot, DISC, false);
            }
        }
        // Highlight placed intermediate points for 2-Point / 3-Point primitive creation workflows.
        let mut prev_bp: Option<DVec2> = None;
        for bp in spec.base_pts.into_iter().flatten() {
            if let Some(sp) = pt([bp[0], bp[1], z0]) {
                self.marker(cx, sp, 5.2, vec4(0.05, 0.06, 0.08, 0.92), DISC, false);
                self.marker(cx, sp, 3.8, accent_hot, DISC, false);
                if let Some(prev) = prev_bp {
                    self.seg(cx, prev, sp, vec4(accent_hot.x, accent_hot.y, accent_hot.z, 0.90), 1.6, false);
                }
                prev_bp = Some(sp);
            }
        }
        use super::primitive::PreviewStage;

        let ellipse_xy = |cx_: f64, cy_: f64, rx: f64, ry: f64, z: f64, segs: usize| -> Vec<DVec2> {
            (0..segs)
                .filter_map(|i| {
                    let a = i as f64 / segs as f64 * std::f64::consts::TAU;
                    pt([cx_ + rx * a.cos(), cy_ + ry * a.sin(), z])
                })
                .collect()
        };

        let draw_base_footprint = |this: &mut Self, cx: &mut Cx2d, z_base: f64, col: Vec4f, w_line: f64, dashed: bool| {
            match (spec.kind, spec.size) {
                (PrimitiveKind::Box, PrimitiveSize::Box { width: w, depth: d, .. }) => {
                    let (hx, hy) = (w * 0.5, d * 0.5);
                    let b: [Option<DVec2>; 4] = [
                        pt([cx0 - hx, cy0 - hy, z_base]),
                        pt([cx0 + hx, cy0 - hy, z_base]),
                        pt([cx0 + hx, cy0 + hy, z_base]),
                        pt([cx0 - hx, cy0 + hy, z_base]),
                    ];
                    for i in 0..4 {
                        let j = (i + 1) % 4;
                        if let (Some(p0), Some(p1)) = (b[i], b[j]) {
                            this.seg(cx, p0, p1, col, w_line, dashed);
                        }
                    }
                    if let (Some(p0), Some(p2)) = (b[0], b[2]) {
                        this.seg(cx, p0, p2, vec4(col.x, col.y, col.z, 0.35), 1.0, true);
                    }
                    if let (Some(p1), Some(p3)) = (b[1], b[3]) {
                        this.seg(cx, p1, p3, vec4(col.x, col.y, col.z, 0.35), 1.0, true);
                    }
                }
                (_, PrimitiveSize::Radial { radius: rx, radius_y, .. })
                | (_, PrimitiveSize::Torus { radius: rx, radius_y, .. }) => {
                    let ry = radius_y.unwrap_or(rx);
                    let ring = ellipse_xy(cx0, cy0, rx, ry, z_base, 44);
                    this.polyline(cx, &ring, true, col, w_line, dashed);
                    for a in [0.0, std::f64::consts::FRAC_PI_2] {
                        if let (Some(p0), Some(p1)) = (
                            pt([cx0 - rx * a.cos(), cy0 - ry * a.sin(), z_base]),
                            pt([cx0 + rx * a.cos(), cy0 + ry * a.sin(), z_base]),
                        ) {
                            this.seg(cx, p0, p1, vec4(col.x, col.y, col.z, 0.35), 1.0, true);
                        }
                    }
                }
                _ => {}
            }
        };

        let draw_3d_wire = spec.stage == PreviewStage::Hover
            || spec.stage == PreviewStage::Typing
            || (spec.stage == PreviewStage::Height && spec.secondary_moved)
            || spec.stage == PreviewStage::Tube;

        // Stage 1: draw only the flat base footprint / Torus ring (no premature 3D height).
        if spec.stage == PreviewStage::Base && spec.dragging {
            draw_base_footprint(self, cx, spec.base_z, wire_col, width, false);
        }

        // Stage 2 (Height) before pointer moves: highlight locked base + vertical pull cue.
        if spec.stage == PreviewStage::Height {
            if spec.secondary_moved {
                if let (Some(p0), Some(p1)) = (
                    pt([cx0, cy0, spec.base_z]),
                    pt([cx0, cy0, spec.base_z + spec.signed_height]),
                ) {
                    self.seg(cx, p0, p1, accent_hot, 2.0, false);
                    self.marker(cx, p1, 5.5, accent_hot, DIAMOND, false);
                }
            } else {
                draw_base_footprint(self, cx, spec.base_z, accent_hot, width, false);
                let cue_h = match spec.size {
                    PrimitiveSize::Box { width: w, depth: d, .. } => ((w + d) * 0.25).clamp(8.0, 24.0),
                    PrimitiveSize::Radial { radius, .. } => (radius * 0.75).clamp(8.0, 24.0),
                    PrimitiveSize::Torus { radius, .. } => (radius * 0.5).clamp(6.0, 20.0),
                };
                if let (Some(p0), Some(p1)) = (
                    pt([cx0, cy0, spec.base_z]),
                    pt([cx0, cy0, spec.base_z + cue_h]),
                ) {
                    self.seg_dash(cx, p0, p1, accent_hot, 1.8, 4.0);
                    self.marker(cx, p1, 5.0, accent_hot, DIAMOND, true);
                }
            }
        }

        // Stage 2 (Tube): highlight locked ring centerline + radial tube thickness gauge.
        if spec.stage == PreviewStage::Tube {
            if let PrimitiveSize::Torus { radius: rx, radius_y, tube } = spec.size {
                let ry = radius_y.unwrap_or(rx);
                let zc = z0 + tube;
                let center_ring = ellipse_xy(cx0, cy0, rx, ry, zc, 44);
                self.polyline(cx, &center_ring, true, accent_hot, 1.6, true);
                if let (Some(p0), Some(p1)) = (pt([cx0 + rx, cy0, zc]), pt([cx0 + rx + tube, cy0, zc])) {
                    self.seg(cx, p0, p1, accent_hot, 2.0, !spec.secondary_moved);
                    self.marker(cx, p1, 5.0, accent_hot, DIAMOND, !spec.secondary_moved);
                }
            }
        }

        let ghost_wire = spec.stage == PreviewStage::Hover || (spec.stage == PreviewStage::Tube && !spec.secondary_moved);
        let wire_c = if ghost_wire { vec4(accent.x, accent.y, accent.z, 0.58) } else { wire_col };
        let rib_c = if ghost_wire { vec4(accent.x, accent.y, accent.z, 0.36) } else { rib_col };
        let wire_w = if ghost_wire { 1.35 } else { width };

        if draw_3d_wire {
            match (spec.kind, spec.size) {
                (PrimitiveKind::Box, PrimitiveSize::Box { width: w, depth: d, height: h }) => {
                    let (hx, hy) = (w * 0.5, d * 0.5);
                    let z1 = z0 + h;
                    let b: [Option<DVec2>; 4] = [
                        pt([cx0 - hx, cy0 - hy, z0]),
                        pt([cx0 + hx, cy0 - hy, z0]),
                        pt([cx0 + hx, cy0 + hy, z0]),
                        pt([cx0 - hx, cy0 + hy, z0]),
                    ];
                    let t: [Option<DVec2>; 4] = [
                        pt([cx0 - hx, cy0 - hy, z1]),
                        pt([cx0 + hx, cy0 - hy, z1]),
                        pt([cx0 + hx, cy0 + hy, z1]),
                        pt([cx0 - hx, cy0 + hy, z1]),
                    ];
                    for i in 0..4 {
                        let j = (i + 1) % 4;
                        if let (Some(p0), Some(p1)) = (b[i], b[j]) {
                            self.seg(cx, p0, p1, wire_c, wire_w, ghost_wire);
                        }
                        if let (Some(p0), Some(p1)) = (t[i], t[j]) {
                            self.seg(cx, p0, p1, wire_c, wire_w, false);
                        }
                        if let (Some(p0), Some(p1)) = (b[i], t[i]) {
                            self.seg(cx, p0, p1, rib_c, wire_w * 0.85, false);
                        }
                    }
                }
                (PrimitiveKind::Cylinder, PrimitiveSize::Radial { radius: rx, radius_y, height }) => {
                    let ry = radius_y.unwrap_or(rx);
                    let h = height.unwrap_or(rx + ry);
                    let bot = ellipse_xy(cx0, cy0, rx, ry, z0, 36);
                    let top = ellipse_xy(cx0, cy0, rx, ry, z0 + h, 36);
                    self.polyline(cx, &bot, true, wire_c, wire_w, ghost_wire);
                    self.polyline(cx, &top, true, wire_c, wire_w, false);
                    for k in 0..4 {
                        let a = k as f64 * std::f64::consts::FRAC_PI_2;
                        if let (Some(p0), Some(p1)) = (
                            pt([cx0 + rx * a.cos(), cy0 + ry * a.sin(), z0]),
                            pt([cx0 + rx * a.cos(), cy0 + ry * a.sin(), z0 + h]),
                        ) {
                            self.seg(cx, p0, p1, rib_c, wire_w * 0.85, false);
                        }
                    }
                }
                (PrimitiveKind::Sphere, PrimitiveSize::Radial { radius: rx, radius_y, height }) => {
                    let ry = radius_y.unwrap_or(rx);
                    let rz = height.map_or((rx + ry) * 0.5, |h| (h * 0.5).max(0.5));
                    let zc = z0 + rz;
                    let eq = ellipse_xy(cx0, cy0, rx, ry, zc, 36);
                    let xz: Vec<DVec2> = (0..36)
                        .filter_map(|i| {
                            let a = i as f64 / 36.0 * std::f64::consts::TAU;
                            pt([cx0 + rx * a.cos(), cy0, zc + rz * a.sin()])
                        })
                        .collect();
                    let yz: Vec<DVec2> = (0..36)
                        .filter_map(|i| {
                            let a = i as f64 / 36.0 * std::f64::consts::TAU;
                            pt([cx0, cy0 + ry * a.cos(), zc + rz * a.sin()])
                        })
                        .collect();
                    self.polyline(cx, &eq, true, wire_c, wire_w, false);
                    self.polyline(cx, &xz, true, rib_c, wire_w * 0.9, ghost_wire);
                    self.polyline(cx, &yz, true, rib_c, wire_w * 0.9, ghost_wire);
                }
                (PrimitiveKind::Cone, PrimitiveSize::Radial { radius: rx, radius_y, height }) => {
                    let ry = radius_y.unwrap_or(rx);
                    let h = height.unwrap_or(rx + ry);
                    let base = ellipse_xy(cx0, cy0, rx, ry, z0, 36);
                    self.polyline(cx, &base, true, wire_c, wire_w, ghost_wire);
                    if let Some(apex) = pt([cx0, cy0, z0 + h]) {
                        self.marker(cx, apex, 3.0, wire_c, DISC, false);
                        for k in 0..8 {
                            let a = k as f64 * std::f64::consts::FRAC_PI_4;
                            if let Some(p0) = pt([cx0 + rx * a.cos(), cy0 + ry * a.sin(), z0]) {
                                self.seg(cx, p0, apex, rib_c, wire_w * 0.85, false);
                            }
                        }
                    }
                }
                (PrimitiveKind::Torus, PrimitiveSize::Torus { radius: rx, radius_y, tube }) => {
                    let ry = radius_y.unwrap_or(rx);
                    let major = rx.max(ry);
                    let (sx, sy) = (rx / major, ry / major);
                    let zc = z0 + tube;
                    let outer_ring = ellipse_xy(cx0, cy0, (major + tube) * sx, (major + tube) * sy, zc, 40);
                    let inner_ring = ellipse_xy(cx0, cy0, (major - tube).max(0.2) * sx, (major - tube).max(0.2) * sy, zc, 32);
                    let top_ring = ellipse_xy(cx0, cy0, major * sx, major * sy, zc + tube, 36);
                    let bot_ring = ellipse_xy(cx0, cy0, major * sx, major * sy, z0, 36);
                    self.polyline(cx, &outer_ring, true, wire_c, wire_w, ghost_wire);
                    self.polyline(cx, &inner_ring, true, rib_c, wire_w * 0.85, ghost_wire);
                    self.polyline(cx, &top_ring, true, wire_c, wire_w * 0.9, ghost_wire);
                    self.polyline(cx, &bot_ring, true, rib_c, wire_w * 0.85, ghost_wire);
                    for k in 0..4 {
                        let phi = k as f64 * std::f64::consts::FRAC_PI_2;
                        let (cp, sp) = (phi.cos(), phi.sin());
                        let ring: Vec<DVec2> = (0..20)
                            .filter_map(|i| {
                                let th = i as f64 / 20.0 * std::f64::consts::TAU;
                                let rr = major + tube * th.cos();
                                pt([cx0 + rr * cp * sx, cy0 + rr * sp * sy, zc + tube * th.sin()])
                            })
                            .collect();
                        self.polyline(cx, &ring, true, rib_c, wire_w * 0.8, ghost_wire);
                    }
                }
                (PrimitiveKind::Torus, PrimitiveSize::Radial { radius: rx, radius_y, .. }) => {
                    let ry = radius_y.unwrap_or(rx);
                    let outer = rx.max(ry);
                    let (sx, sy) = (rx / outer, ry / outer);
                    let (major, tube) = super::primitive::torus_major_tube(outer);
                    let zc = z0 + tube;
                    let outer_ring = ellipse_xy(cx0, cy0, (major + tube) * sx, (major + tube) * sy, zc, 40);
                    let inner_ring = ellipse_xy(cx0, cy0, (major - tube).max(0.2) * sx, (major - tube).max(0.2) * sy, zc, 32);
                    let top_ring = ellipse_xy(cx0, cy0, major * sx, major * sy, zc + tube, 36);
                    let bot_ring = ellipse_xy(cx0, cy0, major * sx, major * sy, z0, 36);
                    self.polyline(cx, &outer_ring, true, wire_c, wire_w, false);
                    self.polyline(cx, &inner_ring, true, rib_c, wire_w * 0.85, false);
                    self.polyline(cx, &top_ring, true, wire_c, wire_w * 0.9, false);
                    self.polyline(cx, &bot_ring, true, rib_c, wire_w * 0.85, ghost_wire);
                }
                (PrimitiveKind::Loft, PrimitiveSize::Radial { radius: rx, radius_y, height }) => {
                    let ry = radius_y.unwrap_or(rx);
                    let h = height.unwrap_or(rx + ry);
                    let (rx_mid, ry_mid) = ((rx * (7.0 / 12.0)).max(1.0), (ry * (7.0 / 12.0)).max(1.0));
                    let (rx_top, ry_top) = ((rx * (10.0 / 12.0)).max(1.0), (ry * (10.0 / 12.0)).max(1.0));
                    let c0 = ellipse_xy(cx0, cy0, rx, ry, z0, 32);
                    let c1 = ellipse_xy(cx0, cy0, rx_mid, ry_mid, z0 + h * 0.5, 32);
                    let c2 = ellipse_xy(cx0, cy0, rx_top, ry_top, z0 + h, 32);
                    self.polyline(cx, &c0, true, wire_c, wire_w, ghost_wire);
                    self.polyline(cx, &c1, true, rib_c, wire_w * 0.9, false);
                    self.polyline(cx, &c2, true, wire_c, wire_w, false);
                    for k in 0..4 {
                        let a = k as f64 * std::f64::consts::FRAC_PI_2;
                        let (ca, sa) = (a.cos(), a.sin());
                        let pts: Vec<DVec2> = [
                            pt([cx0 + rx * ca, cy0 + ry * sa, z0]),
                            pt([cx0 + rx_mid * ca, cy0 + ry_mid * sa, z0 + h * 0.5]),
                            pt([cx0 + rx_top * ca, cy0 + ry_top * sa, z0 + h]),
                        ]
                        .into_iter()
                        .flatten()
                        .collect();
                        self.polyline(cx, &pts, false, rib_c, wire_w * 0.85, false);
                    }
                }
                (PrimitiveKind::Sweep, PrimitiveSize::Radial { radius: rx, radius_y, height }) => {
                    let ry = radius_y.unwrap_or(rx);
                    let r_max = rx.max(ry);
                    let (sx, sy) = (rx / r_max, ry / r_max);
                    let scale = (r_max / 10.0).max(0.2);
                    let tube = (4.0 * scale).clamp(0.8, 40.0);
                    let bend = (6.0 * scale).clamp(1.0, 60.0) * sy;
                    let h = height.unwrap_or(30.0 * scale);
                    let spine_3d = [
                        [cx0, cy0, z0],
                        [cx0, cy0 - bend, z0 + h / 3.0],
                        [cx0, cy0 + bend, z0 + h * 2.0 / 3.0],
                        [cx0, cy0, z0 + h],
                    ];
                    let spine: Vec<DVec2> = spine_3d.iter().filter_map(|&p| pt(p)).collect();
                    self.polyline(cx, &spine, false, wire_c, wire_w, false);
                    for p in spine_3d {
                        let ring = ellipse_xy(p[0], p[1], tube * sx, tube * sy, p[2], 24);
                        self.polyline(cx, &ring, true, rib_c, wire_w * 0.9, ghost_wire);
                    }
                }
                (PrimitiveKind::Revolve, PrimitiveSize::Radial { radius: rx, radius_y, height }) => {
                    let ry = radius_y.unwrap_or(rx);
                    let h = height.unwrap_or(rx + ry);
                    let (rx_top, ry_top) = ((rx * 0.75).max(1.0), (ry * 0.75).max(1.0));
                    let bot = ellipse_xy(cx0, cy0, rx, ry, z0, 36);
                    let top = ellipse_xy(cx0, cy0, rx_top, ry_top, z0 + h, 36);
                    self.polyline(cx, &bot, true, wire_c, wire_w, ghost_wire);
                    self.polyline(cx, &top, true, wire_c, wire_w, false);
                    for k in 0..4 {
                        let a = k as f64 * std::f64::consts::FRAC_PI_2;
                        let (ca, sa) = (a.cos(), a.sin());
                        if let (Some(p0), Some(p1)) = (
                            pt([cx0 + rx * ca, cy0 + ry * sa, z0]),
                            pt([cx0 + rx_top * ca, cy0 + ry_top * sa, z0 + h]),
                        ) {
                            self.seg(cx, p0, p1, rib_c, wire_w * 0.85, false);
                        }
                    }
                    if let (Some(a0), Some(a1)) = (pt([cx0, cy0, z0]), pt([cx0, cy0, z0 + h])) {
                        self.seg(cx, a0, a1, vec4(accent.x, accent.y, accent.z, 0.5), 1.0, true);
                    }
                }
                _ => {}
            }
        }

        // Dynamic inline textual inputs (when Tab is active) or cursor tooltip / live readout.
        if spec.typing {
            if let Some(dim) = super::primitive::draft().dim_input {
                let has_ry = dim.fields.get(1).is_some_and(|f| f.label == "Ry");
                let has_h = dim.fields.last().is_some_and(|f| f.label == "H");
                let anchors: Vec<Option<DVec2>> = match (spec.kind, spec.size) {
                    (PrimitiveKind::Box, PrimitiveSize::Box { width: w, depth: d, height: h }) => {
                        let (hx, hy) = (w * 0.5, d * 0.5);
                        vec![
                            pt([cx0, cy0 - hy, z0]),
                            pt([cx0 + hx, cy0, z0]),
                            pt([cx0 + hx, cy0 - hy, z0 + h * 0.5]),
                        ]
                    }
                    (PrimitiveKind::Sphere, PrimitiveSize::Radial { radius: rx, radius_y, height }) => {
                        let ry = radius_y.unwrap_or(rx);
                        let rz = height.map_or((rx + ry) * 0.5, |h| (h * 0.5).max(0.5));
                        if let (Some(c0), Some(c1)) = (pt([cx0, cy0, z0 + rz]), pt([cx0 + rx, cy0, z0 + rz])) {
                            self.seg_dash(cx, c0, c1, accent_hot, 1.25, 4.0);
                        }
                        let mut out = vec![pt([cx0 + rx * 0.5, cy0, z0 + rz])];
                        if has_ry {
                            out.push(pt([cx0, cy0 + ry * 0.5, z0 + rz]));
                        }
                        if has_h {
                            out.push(pt([cx0, cy0, z0 + rz * 2.0]));
                        }
                        out
                    }
                    (PrimitiveKind::Torus, PrimitiveSize::Torus { radius: rx, radius_y, tube }) => {
                        let ry = radius_y.unwrap_or(rx);
                        let zc = z0 + tube;
                        if let (Some(c0), Some(c1)) = (pt([cx0, cy0, zc]), pt([cx0 + rx, cy0, zc])) {
                            self.seg_dash(cx, c0, c1, accent_hot, 1.25, 4.0);
                        }
                        if has_ry {
                            vec![
                                pt([cx0 + rx * 0.5, cy0, zc]),
                                pt([cx0, cy0 + ry * 0.5, zc]),
                                pt([cx0 + rx + tube * 0.5, cy0, zc]),
                            ]
                        } else {
                            vec![
                                pt([cx0 + rx * 0.5, cy0, zc]),
                                pt([cx0 + rx + tube * 0.5, cy0, zc]),
                            ]
                        }
                    }
                    (PrimitiveKind::Sweep, PrimitiveSize::Radial { radius: rx, radius_y, height }) => {
                        let ry = radius_y.unwrap_or(rx);
                        let scale = (rx.max(ry) / 10.0).max(0.2);
                        let h = height.unwrap_or(30.0 * scale);
                        if has_ry {
                            vec![
                                pt([cx0 + rx * 0.5, cy0, z0]),
                                pt([cx0, cy0 + ry * 0.5, z0]),
                                pt([cx0, cy0, z0 + h * 0.5]),
                            ]
                        } else {
                            vec![
                                pt([cx0 + rx * 0.5, cy0, z0]),
                                pt([cx0, cy0, z0 + h * 0.5]),
                            ]
                        }
                    }
                    (_, PrimitiveSize::Radial { radius: rx, radius_y, height }) => {
                        let ry = radius_y.unwrap_or(rx);
                        let h = height.unwrap_or(rx + ry);
                        if let (Some(c0), Some(c1)) = (pt([cx0, cy0, z0]), pt([cx0 + rx, cy0, z0])) {
                            self.seg_dash(cx, c0, c1, accent_hot, 1.25, 4.0);
                        }
                        if has_ry {
                            vec![
                                pt([cx0 + rx * 0.5, cy0, z0]),
                                pt([cx0, cy0 + ry * 0.5, z0]),
                                pt([cx0 + rx, cy0, z0 + h * 0.5]),
                            ]
                        } else {
                            vec![
                                pt([cx0 + rx * 0.5, cy0, z0]),
                                pt([cx0 + rx, cy0, z0 + h * 0.5]),
                            ]
                        }
                    }
                    _ => Vec::new(),
                };
                let fallback = pt([cx0, cy0, z0]).unwrap_or_else(|| rect.pos + rect.size * 0.5);
                let pills: Vec<super::dim_input::DimPill> = dim
                    .fields
                    .iter()
                    .enumerate()
                    .map(|(i, f)| super::dim_input::DimPill {
                        anchor: anchors.get(i).copied().flatten().unwrap_or(fallback),
                        label: f.label.clone(),
                        text: f.text.clone(),
                        unit: f.unit,
                        active: i == dim.focus,
                        selected_all: i == dim.focus && dim.replace_on_type,
                        invalid: f.is_invalid(),
                    })
                    .collect();
                let hint = if pills.len() > 1 {
                    "Tab: next field · Enter: create · Esc: cancel"
                } else {
                    "Type value · Enter: create · Esc: cancel"
                };
                self.draw_dim_pills(cx, rect, &pills, accent, hint);
            }
        } else {
            let tip_anchor = match spec.stage {
                PreviewStage::Height => {
                    let tip_z = if spec.secondary_moved { spec.base_z + spec.signed_height } else { spec.base_z };
                    pt([cx0, cy0, tip_z])
                }
                PreviewStage::Tube => {
                    let (rx, tube) = match spec.size {
                        PrimitiveSize::Torus { radius, tube, .. } => (radius, tube),
                        _ => (14.0, 4.0),
                    };
                    pt([cx0 + rx + tube, cy0, z0 + tube]).or_else(|| pt([cx0, cy0, z0]))
                }
                _ => spec.cursor.and_then(|c| pt([c[0], c[1], z0])).or_else(|| pt([cx0, cy0, z0])),
            };
            if let Some(at) = tip_anchor {
                match spec.stage {
                    PreviewStage::Height => {
                        let title = super::primitive::preview_label(&spec);
                        let hint = match spec.kind {
                            PrimitiveKind::Box => "Move to set height · Click or Enter to create · Shift: cube · Tab: type · Backspace: back",
                            PrimitiveKind::Sphere => "Move to set height · Click or Enter to create · Shift: sphere · Tab: type · Backspace: back",
                            _ => "Move to set height · Click or Enter to create · Shift: 1:1 · Tab: type · Backspace: back",
                        };
                        self.tooltip_box(cx, rect, at, &title, hint, accent);
                    }
                    PreviewStage::Tube => {
                        let title = super::primitive::preview_label(&spec);
                        let hint = "Move radially to set tube thickness · Click or Enter to create · Tab: type · Backspace: back";
                        self.tooltip_box(cx, rect, at, &title, hint, accent);
                    }
                    PreviewStage::Base if spec.dragging => {
                        let title = super::primitive::preview_label(&spec);
                        let hint = match spec.kind {
                            PrimitiveKind::Box => "Release or click to set height · Shift: square · Alt: center · Tab: type",
                            PrimitiveKind::Torus => "Release or click to set tube thickness · Shift: circle · Tab: type",
                            _ => "Release or click to set height · Shift: circle · Tab: type",
                        };
                        self.tooltip_box(cx, rect, at, &title, hint, accent);
                    }
                    PreviewStage::Base => {
                        let title = format!("{} base", spec.kind.label());
                        let hint = if spec.kind == PrimitiveKind::Torus {
                            "Move to size ring and click · Enter: default · Tab: type · Backspace: back"
                        } else {
                            "Move to size base and click · Enter: default · Tab: type · Backspace: back"
                        };
                        self.tooltip_box(cx, rect, at, &title, hint, accent);
                    }
                    PreviewStage::Hover | PreviewStage::Typing => {
                        let title = if spec.on_surface {
                            format!("{} (on surface)", spec.kind.label())
                        } else {
                            spec.kind.label().to_string()
                        };
                        let hint = if spec.kind == PrimitiveKind::Torus {
                            "Click or drag to define ring · Tab: type · Esc: cancel"
                        } else {
                            "Click or drag to define base · Tab: type · Esc: cancel"
                        };
                        self.tooltip_box(cx, rect, at, &title, hint, accent);
                    }
                }
            }
        }
    }

    // ---- splines (`sketch`) -------------------------------------------------

    /// Every spline of the plate (they are not parts: this draws them), the selected ones lit
    /// with their control points (the picked ones filled) and, while no point is picked, the
    /// transform widget; a change under way drawn as it will be; the spline being drawn with the
    /// way to the pointer, its first point ringed while a click there would close it.
    ///
    /// Color coding:
    /// * Warm amber/gold = 2D shape / sketch editing (outlines, fills, vertices, shape grips).
    /// * Cool sky-blue/cyan = 3D model editing (height arrow, taper double-arrow, fillet bevels).
    /// * Violet = chamfer (when dragging a bevel handle outward past the rim).
    /// O(points x curve steps).
    fn draw_sketch(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect) {
        use super::sketch::{changed, EditKind};
        let d = super::sketch::draft();
        let pane = self.pane;
        let colours = SketchPalette::new(self.color_measure);

        let moved = changed(state, &d);
        let posed_list: Vec<Option<crate::api::SketchSpline>> = state
            .plate
            .sketches
            .iter()
            .map(|s| {
                moved
                    .iter()
                    .find(|m| m.instance == s.instance && m.name == s.name)
                    .cloned()
                    .or_else(|| crate::tools::transform::spline_shown(state, s))
            })
            .collect();
        let pending_extra: Vec<crate::api::SketchSpline> = d
            .pending_inset_splines
            .iter()
            .filter(|ps| {
                d.selected.contains(&(ps.instance.clone(), ps.name.clone()))
                    && !state
                        .plate
                        .sketches
                        .iter()
                        .any(|s| s.instance == ps.instance && s.name == ps.name)
            })
            .cloned()
            .collect();
        let has_live_pose = posed_list.iter().any(Option::is_some) || !pending_extra.is_empty();
        let live_splines: Option<Vec<crate::api::SketchSpline>> = has_live_pose.then(|| {
            let mut list: Vec<crate::api::SketchSpline> = state
                .plate
                .sketches
                .iter()
                .zip(posed_list.iter())
                .map(|(s, p)| p.clone().unwrap_or_else(|| s.clone()))
                .collect();
            list.extend(pending_extra);
            list
        });
        let shown_splines: &[crate::api::SketchSpline] = live_splines.as_deref().unwrap_or(&state.plate.sketches);
        let base_arr = super::sketch::arrangement(state);
        // Rebuilding the full 2D planar arrangement on every frame of a 3D part `nudge` drag
        // (rotate/move/scale) would stall the UI thread when no 2D sketch edit or overlapping
        // spline cluster is affected.
        let needs_live_arr = !moved.is_empty()
            || (has_live_pose
                && state
                    .plate
                    .sketches
                    .iter()
                    .zip(posed_list.iter())
                    .any(|(s, p)| p.is_some() && base_arr.overlapping_splines.contains(&(s.instance.clone(), s.name.clone()))));
        let arr = if needs_live_arr {
            super::sketch_regions::cached_arrangement(shown_splines)
        } else {
            base_arr
        };
        let composed_sel = super::sketch::composed_selection(state, &d);
        let active_part_key = d.selected.is_empty().then(|| {
            super::sketch::selected_part_extrusion(state)
                .filter(|(es, ..)| !es.name.is_empty())
                .map(|(es, _, _)| (es.instance.clone(), es.name.clone()))
        }).flatten();
        let mut shown = SketchHandles::default();
        self.draw_splines(cx, state, rect, &d, &colours, &mut shown, shown_splines, &arr, active_part_key.as_ref());
        self.draw_sketch_ops(cx, state, rect, &d, &colours);
        if !arr.clusters.is_empty() {
            self.draw_regions(cx, state, rect, &d, &colours, &arr, &composed_sel);
        }
        self.draw_sketch_widget(cx, state, rect, &d, &colours);
        // Live 3D axis guide & readout for modal G/R/S and active Move/Scale drags.
        if let Some(hud) = super::sketch::active_transform_hud(state, rect, pane, &d) {
            let axis_cols = [vec4(0.94, 0.30, 0.33, 1.0), vec4(0.45, 0.80, 0.25, 1.0), vec4(0.25, 0.55, 0.98, 1.0)];
            if let Some((a, b, idx)) = hud.axis_guide {
                let c = axis_cols[idx.min(2)];
                self.seg(cx, a, b, vec4(c.x, c.y, c.z, 0.55), 1.4, true);
            }
            let already_drawn_rot = d.change.as_ref().is_some_and(|e| e.held && matches!(e.kind, EditKind::Turn | EditKind::Tilt(_)));
            if !already_drawn_rot {
                let col = hud.color_idx.map_or(colours.widget_hot, |i| {
                    let c = axis_cols[i.min(2)];
                    vec4((c.x + 0.35).min(1.0), (c.y + 0.35).min(1.0), (c.z + 0.35).min(1.0), 1.0)
                });
                self.halo_text(cx, hud.anchor, &hud.label, col);
            }
        }
        self.draw_snap(cx, state, rect, &d, &colours);
        self.draw_lift_arrow(cx, state, rect, &d, &colours, &mut shown);
        self.draw_extrusion_handles(cx, state, rect, &d, &colours, &mut shown);
        self.draw_wall_handles(cx, state, rect, &d, &colours, &mut shown);
        self.draw_wall_dims(cx, rect, &d, &colours, &shown);
        self.draw_handle_tip(cx, state, rect, &d, &colours, &shown);
        self.draw_sketch_picks(cx, state, rect, &d, &colours);
        if state.tool != Tool::Sketch {
            return;
        }
        let busy = d.hover_widget.is_some() || d.lift.is_some() || d.grip.is_some() || d.change.is_some();
        let locked = !d.points.is_empty() || super::sketch::shape_in_progress(&d);
        let wp = super::sketch::resolve_workplane(state, pane, &d, if busy && !locked { None } else { d.hover_surface });
        if wp.on_surface {
            self.draw_workplane(cx, state, rect, &d, &colours, &wp, locked);
        }
        let hint_col = if wp.on_surface && !locked { colours.model_hot } else { colours.ink };
        if d.text_mode {
            self.draw_text_hint(cx, state, rect, &d, &colours, &wp, busy, hint_col);
        } else if let Some(kind) = d.shape {
            self.draw_shape_draft(cx, state, rect, &d, &colours, &wp, kind, busy, hint_col);
        } else {
            self.draw_spline_draft(cx, state, rect, &d, &colours, &wp, busy, hint_col);
        }
    }

    /// Every spline of the plate with its handles, the selected ones lit.
    fn draw_splines(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect, d: &super::sketch::SketchDraft, colours: &SketchPalette, shown: &mut SketchHandles, shown_splines: &[crate::api::SketchSpline], arr: &super::sketch_regions::Arrangement, active_part_key: Option<&super::sketch::Key>) {
        use super::sketch::{screen_3d, screen_on, Grip, HoverWidget};
        let SketchPalette { shape_idle, shape_lit, widget_col, widget_hot, halo, proj_idle, proj_sel, .. } = *colours;
        let pane = self.pane;
        let on_pl = |pl: Option<crate::api::SketchPlane>, p: [f64; 2], z: f64| screen_on(state, rect, pane, pl, p, z);
        for s in shown_splines {
            let key = (s.instance.clone(), s.name.clone());
            let selected = d.selected.contains(&key);
            let part_base = active_part_key == Some(&key) || d.grip.as_ref().is_some_and(|ag| ag.key == key);
            let in_overlap = arr.overlapping_splines.contains(&key);
            let projected = s.project.is_some().then(|| super::sketch::project_spline_live(state, s)).flatten();
            // Overlapping clusters draw disjoint elementary fill regions and split segments below;
            // isolated shapes (or a double-click whole-shape selection) draw their full fill & outline here.
            if let Some(pc) = &projected {
                for (seg, nrms) in pc.segments.iter().zip(&pc.normals) {
                    let screen_pts: Vec<DVec2> = seg.iter().zip(nrms).filter_map(|(p, n)| {
                        screen_3d(state, rect, pane, [p[0] + n[0] * 0.15, p[1] + n[1] * 0.15, p[2] + n[2] * 0.15])
                    }).collect();
                    if screen_pts.len() >= 2 {
                        self.polyline(cx, &screen_pts, false, halo, if selected { 4.6 } else { 3.6 }, false);
                        self.polyline(cx, &screen_pts, false, if selected { proj_sel } else { proj_idle }, if selected { 2.7 } else { 2.0 }, false);
                    }
                }
                if selected {
                    // Subtle source-plane ghost while selected so 2D move/scale/vertex edits stay clear.
                    let line: Vec<DVec2> = super::sketch::spline_curve_3d(s, 12)
                    .into_iter()
                    .filter_map(|p| screen_3d(state, rect, pane, p))
                    .collect();
                    self.polyline(cx, &line, false, vec4(shape_lit.x, shape_lit.y, shape_lit.z, 0.32), 1.25, true);
                }
            } else if let Some(txt) = &s.text {
                let editing_this = d.text_edit.as_ref().is_some_and(|te| te.key.0 == s.instance && te.key.1 == s.name);
                let col = if editing_this {
                    widget_col
                } else if selected || part_base {
                    shape_lit
                } else {
                    shape_idle
                };
                let fill_col = if editing_this {
                    vec4(widget_col.x, widget_col.y, widget_col.z, 0.28)
                } else if selected {
                    vec4(shape_lit.x, shape_lit.y, shape_lit.z, 0.34)
                } else {
                    vec4(shape_idle.x, shape_idle.y, shape_idle.z, 0.14)
                };
                for r in txt.glyph_regions() {
                    let mut loops: Vec<Vec<DVec2>> = Vec::with_capacity(1 + r.holes.len());
                    let outer: Vec<DVec2> = r.outer.iter().filter_map(|p| on_pl(s.plane, *p, s.z)).collect();
                    if outer.len() >= 3 {
                        loops.push(outer);
                    }
                    for h in &r.holes {
                        let hs: Vec<DVec2> = h.iter().filter_map(|p| on_pl(s.plane, *p, s.z)).collect();
                        if hs.len() >= 3 {
                            loops.push(hs);
                        }
                    }
                    if !loops.is_empty() {
                        self.hatch_loops(cx, &loops, if selected || editing_this { 4.5 } else { 6.5 }, fill_col);
                        for ring in &loops {
                            if selected || editing_this {
                                self.polyline(cx, ring, true, halo, 3.8, false);
                            }
                            self.polyline(cx, ring, true, col, if selected || editing_this { 2.2 } else { 1.6 }, false);
                        }
                    }
                }
                if selected || editing_this {
                    let bbox: Vec<DVec2> = s.points.iter().filter_map(|p| on_pl(s.plane, *p, s.z)).collect();
                    if bbox.len() >= 3 {
                        let box_col = if editing_this {
                            vec4(widget_col.x, widget_col.y, widget_col.z, 0.92)
                        } else {
                            vec4(shape_lit.x, shape_lit.y, shape_lit.z, 0.42)
                        };
                        self.polyline(cx, &bbox, true, box_col, if editing_this { 1.8 } else { 1.2 }, true);
                    }
                }
            } else if !in_overlap || selected {
                if let Some(poly) = super::sketch::fill_polygon(state, rect, pane, s) {
                    let col = if selected { vec4(shape_lit.x, shape_lit.y, shape_lit.z, 0.40) } else { vec4(shape_idle.x, shape_idle.y, shape_idle.z, 0.14) };
                    let mut skip_inner_hatch = false;
                    let mut hole_polys: Vec<Vec<DVec2>> = Vec::new();
                    if selected && d.selected.len() >= 2 && s.closed && s.points.len() >= 3 {
                        let area_2d = |pts: &[[f64; 2]]| -> f64 {
                            let mut a = 0.0;
                            for i in 0..pts.len() {
                                let p = pts[i];
                                let q = pts[(i + 1) % pts.len()];
                                a += p[0] * q[1] - q[0] * p[1];
                            }
                            0.5 * a.abs()
                        };
                        let pip_2d = |pt: [f64; 2], ring: &[[f64; 2]]| -> bool {
                            let mut inside = false;
                            let mut j = ring.len().saturating_sub(1);
                            for i in 0..ring.len() {
                                let (xi, yi) = (ring[i][0], ring[i][1]);
                                let (xj, yj) = (ring[j][0], ring[j][1]);
                                if ((yi > pt[1]) != (yj > pt[1]))
                                    && (pt[0] < (xj - xi) * (pt[1] - yi) / (yj - yi) + xi)
                                {
                                    inside = !inside;
                                }
                                j = i;
                            }
                            inside
                        };
                        let same_pl = |a: &crate::api::SketchSpline, b: &crate::api::SketchSpline| -> bool {
                            let na = a.plane.map_or([0.0, 0.0, 1.0], |pl| pl.normal);
                            let nb = b.plane.map_or([0.0, 0.0, 1.0], |pl| pl.normal);
                            let dot_n = na[0] * nb[0] + na[1] * nb[1] + na[2] * nb[2];
                            if dot_n.abs() < 0.995 {
                                return false;
                            }
                            let pa = a.plane.map_or([0.0, 0.0, a.z], |pl| pl.to_plate([0.0, 0.0], a.z));
                            let pb = b.plane.map_or([0.0, 0.0, b.z], |pl| pl.to_plate([0.0, 0.0], b.z));
                            ((pb[0] - pa[0]) * na[0] + (pb[1] - pa[1]) * na[1] + (pb[2] - pa[2]) * na[2]).abs() <= 0.25
                        };
                        let to_s_2d = |other: &crate::api::SketchSpline| -> Vec<[f64; 2]> {
                            super::sketch::spline_curve_3d(other, 8)
                                .into_iter()
                                .map(|p| match s.plane {
                                    Some(pl) => pl.project_plate(p).0,
                                    None => [p[0], p[1]],
                                })
                                .collect()
                        };
                        let my_pts = to_s_2d(s);
                        let my_area = area_2d(&my_pts);
                        let my_c = if !my_pts.is_empty() {
                            let inv = 1.0 / my_pts.len() as f64;
                            [
                                my_pts.iter().map(|p| p[0]).sum::<f64>() * inv,
                                my_pts.iter().map(|p| p[1]).sum::<f64>() * inv,
                            ]
                        } else {
                            [0.0, 0.0]
                        };
                        for other in shown_splines {
                            let ok = (other.instance.clone(), other.name.clone());
                            if ok == key || !d.selected.contains(&ok) || !other.closed || other.points.len() < 3 || !same_pl(s, other) {
                                continue;
                            }
                            let o_pts = to_s_2d(other);
                            let o_area = area_2d(&o_pts);
                            if o_area > my_area + 1e-3 && pip_2d(my_c, &o_pts) {
                                skip_inner_hatch = true;
                                break;
                            } else if my_area > o_area + 1e-3 && !o_pts.is_empty() {
                                let inv = 1.0 / o_pts.len() as f64;
                                let oc = [
                                    o_pts.iter().map(|p| p[0]).sum::<f64>() * inv,
                                    o_pts.iter().map(|p| p[1]).sum::<f64>() * inv,
                                ];
                                if pip_2d(oc, &my_pts) {
                                    if let Some(hp) = super::sketch::fill_polygon(state, rect, pane, other) {
                                        hole_polys.push(hp);
                                    }
                                }
                            }
                        }
                    }
                    if !skip_inner_hatch {
                        if !hole_polys.is_empty() {
                            let mut loops = Vec::with_capacity(1 + hole_polys.len());
                            loops.push(poly);
                            loops.extend(hole_polys);
                            self.hatch_loops(cx, &loops, if selected { 5.0 } else { 7.0 }, col);
                        } else {
                            self.hatch(cx, &poly, if selected { 5.0 } else { 7.0 }, col);
                        }
                    }
                }
                let line: Vec<DVec2> = super::sketch::spline_curve_3d(s, 12)
                    .into_iter()
                    .filter_map(|p| screen_3d(state, rect, pane, p))
                    .collect();
                if selected {
                    self.polyline(cx, &line, false, halo, 4.2, false);
                }
                self.polyline(cx, &line, false, if selected || part_base { shape_lit } else { shape_idle }, if selected { 2.5 } else { 1.75 }, false);
            }
            // a basic shape shows its 2D parametric helper handles (corners, rounding, radii) in
            // baby blue so they read clearly against the warm amber shape outline and fill
            let show_shape_grips = (selected && d.selected.len() == 1) || (d.selected.is_empty() && d.selected_end.is_none() && part_base);
            if let (Some(shape), true) = (s.shape, show_shape_grips) {
                shown.shape_grip = true;
                if shape.kind == ShapeKind::Spiral {
                    if let Some(cs) = on_pl(s.plane, shape.center, s.z) {
                        self.marker(cx, cs, 3.2, widget_col, DISC, true);
                        if shape.is_3d_spiral() {
                            if let Some(ct) = on_pl(s.plane, shape.center, s.z + shape.height) {
                                let axis_col = vec4(widget_col.x, widget_col.y, widget_col.z, 0.42);
                                self.seg_dash(cx, cs, ct, axis_col, 1.15, 4.0);
                                self.marker(cx, ct, 2.8, widget_col, DISC, true);
                            }
                        }
                    }
                }
                if shape.kind == ShapeKind::Arc {
                    let r = shape.size[0].abs().max(0.5);
                    let a0 = shape.turn.to_radians();
                    let a1 = (shape.turn + shape.size[1]).to_radians();
                    let p0 = [shape.center[0] + r * a0.cos(), shape.center[1] + r * a0.sin()];
                    let p1 = [shape.center[0] + r * a1.cos(), shape.center[1] + r * a1.sin()];
                    if let Some(cs) = on_pl(s.plane, shape.center, s.z) {
                        let guide = vec4(widget_col.x, widget_col.y, widget_col.z, 0.48);
                        if let Some(s0) = on_pl(s.plane, p0, s.z) {
                            self.seg_dash(cx, cs, s0, guide, 1.1, 4.0);
                        }
                        if let Some(s1) = on_pl(s.plane, p1, s.z) {
                            self.seg_dash(cx, cs, s1, guide, 1.1, 4.0);
                        }
                        self.marker(cx, cs, 3.0, widget_col, DISC, true);
                    }
                }
                for (g, p, eh) in super::sketch::grips_3d(&shape) {
                    if let Some(at) = on_pl(s.plane, p, s.z + eh) {
                        let hov = matches!(d.hover_widget, Some(HoverWidget::ShapeGrip { grip, .. }) if grip == g);
                        let dragging_g = d.grip.as_ref().is_some_and(|ag| ag.key == key && ag.grip == g);
                        let col = if hov || dragging_g { widget_hot } else { widget_col };
                        let r = if hov || dragging_g { 5.5 } else { 4.5 };
                        self.marker(cx, at, r + 1.5, halo, DISC, false);
                        self.marker(cx, at, r, col, DISC, false);
                    }
                }
                if let Some((base_sc, top_sc, handle_sc)) = super::sketch::spiral_height_grip_screen(state, rect, pane, s.plane, s.z, &shape) {
                    let hov = matches!(d.hover_widget, Some(HoverWidget::ShapeGrip { grip: Grip::Height, .. }));
                    let dragging_h = d.grip.as_ref().is_some_and(|ag| ag.key == key && ag.grip == Grip::Height);
                    let col = if hov || dragging_h { widget_hot } else { widget_col };
                    if shape.is_3d_spiral() {
                        self.seg_dash(cx, base_sc, top_sc, vec4(col.x, col.y, col.z, 0.50), 1.15, 4.0);
                    }
                    self.seg(cx, top_sc, handle_sc, vec4(col.x, col.y, col.z, 0.85), 1.5, false);
                    let r = if hov || dragging_h { 6.2 } else { 5.2 };
                    self.marker(cx, handle_sc, r + 1.5, halo, DIAMOND, false);
                    self.marker(cx, handle_sc, r, col, DIAMOND, false);
                    if dragging_h {
                        let lbl = if shape.height.abs() < 0.05 {
                            "Height 0.0 mm (flat)".to_string()
                        } else {
                            format!("Height {:+.1} mm", shape.height)
                        };
                        self.halo_text(cx, handle_sc + dvec2(12.0, -10.0), &lbl, col);
                    }
                }
                continue;
            }
            if !selected || s.shape.is_some() || s.text.is_some() {
                continue;
            }
            // Freeform 2D spline control vertices: baby-blue round handles clearly distinct from
            // the amber spline curve.
            let picked = d.picked.as_ref() == Some(&key);
            for (i, p) in s.points.iter().enumerate() {
                let Some(at) = on_pl(s.plane, *p, s.z) else { continue };
                let hot = picked && d.picked_points.contains(&i);
                let hov = matches!(d.hover_widget, Some(HoverWidget::Vertex { index, .. }) if index == i);
                let col = if hov || hot { widget_hot } else { widget_col };
                let r = if hov { 5.5 } else if hot { 5.0 } else { 4.2 };
                self.marker(cx, at, r + 1.3, halo, DISC, !hot && !hov);
                self.marker(cx, at, r, col, DISC, !hot && !hov);
            }
        }
    }

    /// The operations under way: a vertex to insert, an offset, a face inset, a bridge, an edge loop cut.
    fn draw_sketch_ops(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect, d: &super::sketch::SketchDraft, colours: &SketchPalette) {
        use super::sketch::{curve_with_handles, screen_3d, screen_on};
        let SketchPalette { halo, .. } = *colours;
        let pane = self.pane;
        let on_pl = |pl: Option<crate::api::SketchPlane>, p: [f64; 2], z: f64| screen_on(state, rect, pane, pl, p, z);
        // Live Ctrl-hover preview for inserting a new control vertex onto a spline segment.
        if let Some(ins) = d.hover_insert.as_ref() {
            if let Some(at) = on_pl(ins.plane, ins.point_2d, ins.z) {
                let ins_col = vec4(0.32, 0.94, 0.56, 1.0);
                self.marker(cx, at, 8.2, halo, DISC, false);
                self.marker(cx, at, 6.8, ins_col, DISC, true);
                let arm = 3.8;
                self.seg(cx, at - dvec2(arm, 0.0), at + dvec2(arm, 0.0), ins_col, 1.6, false);
                self.seg(cx, at - dvec2(0.0, arm), at + dvec2(0.0, arm), ins_col, 1.6, false);
                self.halo_text(cx, at + dvec2(10.0, -16.0), "Insert vertex", ins_col);
            }
        }
        // Interactive Offset Curve preview & perpendicular distance drag gizmo.
        if let Some(og) = super::sketch::offset_gizmo_screen(state, rect, pane, d) {
            let off_col = vec4(0.24, 0.92, 0.72, 1.0);
            let off_hot = vec4(0.62, 1.0, 0.88, 1.0);
            for sec in &og.previews {
                let screen_pts: Vec<DVec2> = if let Some(sh) = sec.shape.filter(|sh| sh.is_3d_spiral()) {
                    sh.spiral_curve_3d(sec.plane, sec.z, 24)
                        .into_iter()
                        .filter_map(|p| screen_3d(state, rect, pane, p))
                        .collect()
                } else {
                    let pts = curve_with_handles(&sec.points, &sec.handles, sec.smooth, sec.closed, 12);
                    pts.into_iter().filter_map(|p| on_pl(sec.plane, p, sec.z)).collect()
                };
                if screen_pts.len() >= 2 {
                    self.polyline(cx, &screen_pts, false, halo, 4.4, false);
                    self.polyline(cx, &screen_pts, false, off_col, 2.4, false);
                }
            }
            self.seg_dash(cx, og.anchor, og.knob, vec4(off_col.x, off_col.y, off_col.z, 0.78), 1.4, 4.0);
            self.marker(cx, og.anchor, 3.6, off_col, DISC, false);
            let knob_col = if og.dragging { off_hot } else { off_col };
            let r = if og.dragging { 7.8 } else { 6.6 };
            self.marker(cx, og.knob, r + 1.6, halo, DIAMOND, false);
            self.marker(cx, og.knob, r, knob_col, DIAMOND, false);
            let label = format!("Offset {:+.1} mm · Enter / MMB: apply", og.distance);
            self.halo_text(cx, og.knob + dvec2(12.0, -14.0), &label, knob_col);
        }
        // Interactive Face Inset (`I`) live preview curves on the selected face(s) + HUD readout.
        if let Some(ig) = super::sketch::face_inset_gizmo_screen(state, rect, pane, d) {
            let in_col = vec4(0.24, 0.92, 0.72, 1.0);
            let in_hot = vec4(0.62, 1.0, 0.88, 1.0);
            for (sec, host_obj, normal_plate, planar) in &ig.previews {
                let mut polylines: Vec<Vec<DVec2>> = Vec::new();
                if !planar {
                    let temp = SketchSpline {
                        instance: String::new(),
                        name: String::new(),
                        points: sec.points.clone(),
                        z: sec.z,
                        smooth: sec.smooth,
                        closed: sec.closed,
                        handles: sec.handles.clone(),
                        shape: sec.shape,
                        text: None,
                        plane: sec.plane,
                        project: Some(SketchProject {
                            target: host_obj.clone(),
                            dir: [-normal_plate[0], -normal_plate[1], -normal_plate[2]],
                        }),
                    };
                    if let Some(proj) = super::sketch::project_spline_live(state, &temp) {
                        for seg in proj.segments {
                            let sc: Vec<DVec2> = seg.into_iter().filter_map(|p| screen_3d(state, rect, pane, p)).collect();
                            if sc.len() >= 2 {
                                polylines.push(sc);
                            }
                        }
                    }
                }
                if polylines.is_empty() {
                    let pts = curve_with_handles(&sec.points, &sec.handles, sec.smooth, sec.closed, 12);
                    let sc: Vec<DVec2> = pts.into_iter().filter_map(|p| on_pl(sec.plane, p, sec.z)).collect();
                    if sc.len() >= 2 {
                        polylines.push(sc);
                    }
                }
                for screen_pts in polylines {
                    self.polyline(cx, &screen_pts, false, halo, 4.4, false);
                    self.polyline(cx, &screen_pts, false, in_col, 2.4, false);
                }
            }
            self.seg_dash(cx, ig.anchor, ig.knob, vec4(in_col.x, in_col.y, in_col.z, 0.78), 1.4, 4.0);
            self.marker(cx, ig.anchor, 3.6, in_col, DISC, false);
            self.marker(cx, ig.knob, 7.6, halo, DIAMOND, false);
            self.marker(cx, ig.knob, 6.2, in_hot, DIAMOND, false);
            let label = if !ig.typed.is_empty() {
                format!("Inset {}_ mm · Enter: apply · Esc: cancel", ig.typed)
            } else {
                format!("Inset {:.1} mm · Click / Enter: apply · Esc: cancel", ig.inset)
            };
            self.halo_text(cx, ig.knob + dvec2(12.0, -14.0), &label, in_hot);
        }
        // Interactive Bridge Splines preview & smoothness control gizmo.
        if let Some(bg) = super::sketch::bridge_gizmo_screen(state, rect, pane, d) {
            let br_col = vec4(0.24, 0.88, 1.0, 1.0);
            let br_hot = vec4(0.68, 0.96, 1.0, 1.0);
            let tang_col = vec4(0.98, 0.76, 0.28, 0.90);
            let curve_sc: Vec<DVec2> = bg
                .preview
                .curve
                .iter()
                .filter_map(|p| on_pl(bg.preview.plane, *p, bg.preview.z))
                .collect();
            if curve_sc.len() >= 2 {
                self.polyline(cx, &curve_sc, false, halo, 4.8, false);
                self.polyline(cx, &curve_sc, false, br_col, 2.6, false);
            }
            // Endpoint connection rings.
            for ep in [bg.a_sc, bg.b_sc] {
                self.marker(cx, ep, 6.2, halo, DISC, false);
                self.marker(cx, ep, 4.8, br_col, DISC, true);
            }
            // Tangent control whisker arms (scale live with smoothness).
            if bg.smoothness >= 0.04 {
                self.seg_dash(cx, bg.a_sc, bg.c1_sc, tang_col, 1.25, 4.0);
                self.seg_dash(cx, bg.b_sc, bg.c2_sc, tang_col, 1.25, 4.0);
                let h1 = bg.dragging_handle == Some(1);
                let h2 = bg.dragging_handle == Some(2);
                self.marker(cx, bg.c1_sc, if h1 { 6.2 } else { 4.8 } + 1.3, halo, DISC, false);
                self.marker(cx, bg.c1_sc, if h1 { 6.2 } else { 4.8 }, if h1 { br_hot } else { tang_col }, DISC, !h1);
                self.marker(cx, bg.c2_sc, if h2 { 6.2 } else { 4.8 } + 1.3, halo, DISC, false);
                self.marker(cx, bg.c2_sc, if h2 { 6.2 } else { 4.8 }, if h2 { br_hot } else { tang_col }, DISC, !h2);
            }
            // Smoothness slider track & draggable diamond gizmo standing off bridge midpoint.
            self.seg_dash(cx, bg.mid_sc, bg.track_end, vec4(br_col.x, br_col.y, br_col.z, 0.55), 1.3, 4.0);
            self.marker(cx, bg.mid_sc, 3.4, br_col, DISC, false);
            self.marker(cx, bg.track_start, 2.6, vec4(br_col.x, br_col.y, br_col.z, 0.7), DISC, false);
            let k_hot = bg.dragging_handle == Some(0);
            let kr = if k_hot { 8.0 } else { 6.8 };
            self.marker(cx, bg.knob_sc, kr + 1.6, halo, DIAMOND, false);
            self.marker(cx, bg.knob_sc, kr, if k_hot { br_hot } else { br_col }, DIAMOND, false);
            let label = if bg.smoothness < 0.02 {
                "Smoothness 0.00 (Straight) · Enter / MMB: apply".to_string()
            } else {
                format!("Smoothness {:.2} · Enter / MMB: apply", bg.smoothness)
            };
            self.halo_text(cx, bg.knob_sc + dvec2(12.0, -14.0), &label, if k_hot { br_hot } else { br_col });
        }
        // Interactive Edge Loop Cut (`Ctrl+R`) ghost preview: vivid evenly spaced loops over the
        // hovered extruded/lofted/wall structure + cut-count HUD readout.
        if let Some(ref el_op) = d.edge_loop_op {
            let loop_col = vec4(0.98, 0.34, 0.78, 0.96);
            let loop_glow = vec4(0.98, 0.34, 0.78, 0.34);
            let edge_col = vec4(0.32, 0.90, 1.00, 0.80);
            if let Some(ghost) = super::edge_loop::ghost_preview(state, el_op) {
                if let Some((ea, eb)) = ghost.hovered_edge {
                    if let (Some(a_sc), Some(b_sc)) = (screen_3d(state, rect, pane, ea), screen_3d(state, rect, pane, eb)) {
                        self.seg(cx, a_sc, b_sc, halo, 4.2, false);
                        self.seg(cx, a_sc, b_sc, edge_col, 2.2, true);
                    }
                }
                for gl in &ghost.loops {
                    let sc: Vec<DVec2> = gl
                        .points_3d
                        .iter()
                        .filter_map(|&p| screen_3d(state, rect, pane, p))
                        .collect();
                    if sc.len() >= 2 {
                        self.polyline(cx, &sc, gl.closed, halo, 5.4, false);
                        self.polyline(cx, &sc, gl.closed, loop_glow, 4.2, false);
                        self.polyline(cx, &sc, gl.closed, loop_col, 2.4, false);
                    }
                    for &vp in &gl.vertices_3d {
                        if let Some(vs) = screen_3d(state, rect, pane, vp) {
                            self.marker(cx, vs, 4.4, halo, DISC, false);
                            self.marker(cx, vs, 3.1, loop_col, DISC, false);
                        }
                    }
                }
                let dir_word = match ghost.target.axis {
                    crate::api::EdgeLoopAxis::Horizontal { .. } => "Horizontal",
                    crate::api::EdgeLoopAxis::Vertical { .. } => "Vertical",
                };
                let cuts_word = if ghost.cuts == 1 { "1 cut".to_string() } else { format!("{} cuts", ghost.cuts) };
                let title = format!("Edge loop · {cuts_word} · {dir_word}");
                let hint = "Scroll: cuts · MMB / LMB / Enter: execute · Esc: cancel";
                let at = el_op
                    .pointer
                    .or_else(|| screen_3d(state, rect, pane, ghost.target.anchor_3d))
                    .unwrap_or(rect.pos + rect.size * 0.5);
                self.tooltip_box(cx, rect, at, &title, hint, loop_col);
            } else if let Some(ptr) = el_op.pointer {
                let cuts_word = if el_op.cuts == 1 { "1 cut".to_string() } else { format!("{} cuts", el_op.cuts) };
                self.tooltip_box(
                    cx,
                    rect,
                    ptr,
                    &format!("Edge loop · {cuts_word}"),
                    "Hover an edge to preview · Scroll: cuts · Esc: cancel",
                    loop_col,
                );
            }
        }
    }

    /// Overlapping clusters: draw individual elementary fill regions and split line/arc segments
    /// with hover highlights, additive selection composition, and open-endpoint markers.
    fn draw_regions(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect, d: &super::sketch::SketchDraft, colours: &SketchPalette, arr: &super::sketch_regions::Arrangement, composed_sel: &super::sketch::ComposedSelection) {
        use super::sketch::screen;
        let SketchPalette { shape_idle, shape_lit, shape_hot, halo, .. } = *colours;
        let pane = self.pane;
        let on = |p: [f64; 2], z: f64| screen(state, rect, pane, p, z);
        if !arr.clusters.is_empty() {
            let project_loops = |outer: &[[f64; 2]], holes: &[Vec<[f64; 2]>], z: f64| -> Vec<Vec<DVec2>> {
                let mut loops = Vec::with_capacity(1 + holes.len());
                let out: Vec<DVec2> = outer.iter().filter_map(|p| on(*p, z)).collect();
                if out.len() >= 3 {
                    loops.push(out);
                }
                for h in holes {
                    let hs: Vec<DVec2> = h.iter().filter_map(|p| on(*p, z)).collect();
                    if hs.len() >= 3 {
                        loops.push(hs);
                    }
                }
                loops
            };
            for cl in &arr.clusters {
                // 1. Disjoint elementary fills (idle or hovered).
                for r in &cl.regions {
                    let is_sel = d.selected_regions.contains(&r.id);
                    if is_sel {
                        continue; // Drawn cleanly below as composed union!
                    }
                    let is_hov = d.hover_region == Some(r.id);
                    let loops = project_loops(&r.outer, &r.holes, r.z);
                    if !loops.is_empty() {
                        let col = if is_hov {
                            vec4(shape_hot.x, shape_hot.y, shape_hot.z, 0.30)
                        } else {
                            vec4(shape_idle.x, shape_idle.y, shape_idle.z, 0.14)
                        };
                        self.hatch_loops(cx, &loops, if is_hov { 5.5 } else { 7.0 }, col);
                    }
                }
                // 2. Individual line/arc segments (idle first, then hovered/selected on top).
                for seg in &cl.segments {
                    if d.selected_segments.contains(&seg.id) || d.hover_segment == Some(seg.id) {
                        continue;
                    }
                    let line: Vec<DVec2> = seg.points.iter().filter_map(|p| on(*p, seg.z)).collect();
                    self.polyline(cx, &line, false, shape_idle, 1.75, false);
                }
                for seg in &cl.segments {
                    let is_sel = d.selected_segments.contains(&seg.id);
                    let is_hov = d.hover_segment == Some(seg.id);
                    if !is_sel && !is_hov {
                        continue;
                    }
                    let line: Vec<DVec2> = seg.points.iter().filter_map(|p| on(*p, seg.z)).collect();
                    self.polyline(cx, &line, false, halo, if is_sel { 4.8 } else { 4.2 }, false);
                    self.polyline(cx, &line, false, if is_hov { shape_hot } else { shape_lit }, if is_hov { 3.2 } else { 2.8 }, false);
                }
            }
            // 3. Composed active selection (union of selected fills, or closed shape from selected segments).
            match &composed_sel {
                super::sketch::ComposedSelection::Regions { regions, .. }
                | super::sketch::ComposedSelection::SegmentsClosed { regions, .. } => {
                    for r in regions {
                        let loops = project_loops(&r.outer, &r.holes, r.z);
                        if !loops.is_empty() {
                            self.hatch_loops(cx, &loops, 4.8, vec4(shape_lit.x, shape_lit.y, shape_lit.z, 0.42));
                            for ring in &loops {
                                self.polyline(cx, ring, true, halo, 4.4, false);
                                self.polyline(cx, ring, true, shape_lit, 2.6, false);
                            }
                        }
                    }
                }
                super::sketch::ComposedSelection::SegmentsOpen { z, open_ends, .. } => {
                    for p in open_ends {
                        if let Some(at) = on(*p, *z) {
                            self.marker(cx, at, 5.5, halo, DISC, false);
                            self.marker(cx, at, 4.0, shape_hot, DISC, true);
                        }
                    }
                }
                super::sketch::ComposedSelection::None => {}
            }
        }
    }

    /// The 2D shape / vertex transform widget: Move axes by default, with Rotate / Scale / Extrude
    /// toggled through the center pie menu (single-vertex Bezier tangent whiskers stay always accessible)
    fn draw_sketch_widget(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect, d: &super::sketch::SketchDraft, colours: &SketchPalette) {
        use super::sketch::{widget, EditKind, HoverWidget};
        let SketchPalette { widget_col, widget_hot, halo, .. } = *colours;
        let pane = self.pane;
        if let Some(w) = widget(state, rect, pane, d) {
            let axis = d.change.as_ref().and_then(|e| e.axis);
            let drag_kind = d.change.as_ref().filter(|e| e.held).map(|e| e.kind);
            let (base_mv, base_rt, base_sc, _) = super::sketch::sketch_gizmo_modes(state, rect, pane, d);
            let show_mv = base_mv || matches!(drag_kind, Some(EditKind::Grab | EditKind::GrabPlane(_)));
            let show_rt = base_rt || matches!(drag_kind, Some(EditKind::Turn | EditKind::Tilt(_)));
            let show_sc = base_sc || drag_kind == Some(EditKind::Scale);
            let ring_hot = drag_kind == Some(EditKind::Turn)
                || matches!(d.hover_widget, Some(HoverWidget::Widget { kind: EditKind::Turn, .. }));
            let tilt_hot = [
                drag_kind == Some(EditKind::Tilt(0))
                    || matches!(d.hover_widget, Some(HoverWidget::Widget { kind: EditKind::Tilt(0), .. })),
                drag_kind == Some(EditKind::Tilt(1))
                    || matches!(d.hover_widget, Some(HoverWidget::Widget { kind: EditKind::Tilt(1), .. })),
            ];
            let scale_hot = drag_kind == Some(EditKind::Scale)
                || matches!(d.hover_widget, Some(HoverWidget::Widget { kind: EditKind::Scale, .. }));
            let tan_in_hot = drag_kind == Some(EditKind::Tangent { out: false })
                || matches!(d.hover_widget, Some(HoverWidget::Widget { kind: EditKind::Tangent { out: false }, .. }));
            let tan_out_hot = drag_kind == Some(EditKind::Tangent { out: true })
                || matches!(d.hover_widget, Some(HoverWidget::Widget { kind: EditKind::Tangent { out: true }, .. }));
            let tan_any_hot = tan_in_hot || tan_out_hot;
            let colours = [vec4(0.94, 0.30, 0.33, 1.0), vec4(0.45, 0.80, 0.25, 1.0), vec4(0.25, 0.55, 0.98, 1.0)];
            // Single-vertex Bezier tangent handles: draggable dots that rotate & scale the curve tangent live.
            if let Some(vw) = w.vertex {
                if let Some((t_in, t_out)) = vw.tangents {
                    let t_col = if ring_hot || scale_hot || tan_any_hot {
                        vec4(widget_hot.x, widget_hot.y, widget_hot.z, 0.95)
                    } else {
                        vec4(widget_col.x, widget_col.y, widget_col.z, 0.82)
                    };
                    let tw = if ring_hot || scale_hot || tan_any_hot { 1.8 } else { 1.35 };
                    for (tip, hot) in [(t_in, tan_in_hot), (t_out, tan_out_hot)] {
                        if (tip - w.at).length() > 2.0 {
                            let dot_r = if hot { 5.4 } else { 4.1 };
                            let dot_col = if hot { widget_hot } else { t_col };
                            self.seg(cx, w.at, tip, halo, tw + 1.6, false);
                            self.seg(cx, w.at, tip, dot_col, tw, true);
                            self.marker(cx, tip, dot_r + 1.4, halo, DISC, false);
                            self.marker(cx, tip, dot_r, dot_col, DISC, false);
                        }
                    }
                    if let Some(EditKind::Tangent { out }) = drag_kind {
                        let tip = if out { t_out } else { t_in };
                        let sign = if vw.turn > 0.05 { "+" } else { "" };
                        let label = if vw.scale < 0.01 {
                            format!("Tangent {sign}{:.0}° · Pointy (0%)", vw.turn)
                        } else {
                            format!("Tangent {sign}{:.0}° · {:.0}%", vw.turn, vw.scale * 100.0)
                        };
                        self.halo_text(cx, tip + dvec2(14.0, -8.0), &label, widget_hot);
                    }
                }
                if show_sc {
                    if let Some((tr_in, tr_out)) = vw.scale_track {
                        let tr_col = if scale_hot {
                            vec4(widget_hot.x, widget_hot.y, widget_hot.z, 0.85)
                        } else {
                            vec4(widget_col.x, widget_col.y, widget_col.z, 0.45)
                        };
                        self.seg(cx, tr_in, tr_out, tr_col, if scale_hot { 1.6 } else { 1.2 }, true);
                        // Subtle anchor dot at the pointy (0%) inner end of the radial track.
                        self.marker(cx, tr_in, 2.2, tr_col, DISC, false);
                    }
                }
            }
            if show_rt {
                if let Some(vw) = w.vertex {
                    if ring_hot {
                        self.polyline(cx, &w.ring, false, halo, 3.6, false);
                    }
                    let ring_col = if ring_hot { widget_hot } else { vec4(widget_col.x, widget_col.y, widget_col.z, 0.88) };
                    self.polyline(cx, &w.ring, false, ring_col, if ring_hot { 2.2 } else { 1.5 }, false);
                    // Rotation direction cue on the vertex ring (with tangent chevrons when active/hovered).
                    if let Some(tick) = vw.ring_tick {
                        let rad = tick - w.at;
                        let rlen = rad.length();
                        let tcol = if ring_hot { widget_hot } else { widget_col };
                        if ring_hot && rlen > 4.0 {
                            let tang = dvec2(-rad.y / rlen, rad.x / rlen);
                            self.arrow_head(cx, tick + tang * 9.5, tang, 3.6, 2.8, 1.6, tcol);
                            self.arrow_head(cx, tick - tang * 9.5, dvec2(-tang.x, -tang.y), 3.6, 2.8, 1.6, tcol);
                        }
                        let tr = if ring_hot { 4.8 } else { 3.4 };
                        self.marker(cx, tick, tr + 1.3, halo, DISC, false);
                        self.marker(cx, tick, tr, tcol, DISC, false);
                        if drag_kind == Some(EditKind::Turn) {
                            let sign = if vw.turn > 0.05 { "+" } else { "" };
                            self.halo_text(cx, tick + dvec2(14.0, -8.0), &format!("Rotate {sign}{:.0}°", vw.turn), widget_hot);
                        }
                    }
                } else {
                    // Whole-shape / 2D text 3-axis rotation sphere: blue Z/N ring + red X/U & green Y/V tilt rings.
                    if drag_kind.is_none_or(|k| k == EditKind::Turn) {
                        if ring_hot {
                            self.polyline(cx, &w.ring, false, halo, 3.8, false);
                        }
                        let z_col = if ring_hot { widget_hot } else { vec4(colours[2].x, colours[2].y, colours[2].z, 0.88) };
                        self.polyline(cx, &w.ring, false, z_col, if ring_hot { 2.4 } else { 1.7 }, false);
                    }
                    for (k, pts) in w.tilt.iter().enumerate() {
                        if pts.len() >= 2 && drag_kind.is_none_or(|dk| dk == EditKind::Tilt(k as u8)) {
                            let hot = tilt_hot[k];
                            if hot {
                                self.polyline(cx, pts, false, halo, 3.8, false);
                            }
                            let c_ax = colours[k];
                            let col = if hot { widget_hot } else { vec4(c_ax.x, c_ax.y, c_ax.z, 0.85) };
                            self.polyline(cx, pts, false, col, if hot { 2.4 } else { 1.7 }, false);
                        }
                    }
                    if let Some(e) = d.change.as_ref().filter(|e| e.held) {
                        match e.kind {
                            EditKind::Turn => {
                                let deg = super::sketch::effective_turn_deg(e);
                                self.halo_text(cx, e.to + dvec2(14.0, -8.0), &format!("Z {deg:+.1}°"), widget_hot);
                            }
                            EditKind::Tilt(a) => {
                                let deg = super::sketch::effective_tilt_deg(e);
                                let lbl = if a == 0 { "X" } else { "Y" };
                                self.halo_text(cx, e.to + dvec2(14.0, -8.0), &format!("{lbl} {deg:+.1}°"), widget_hot);
                            }
                            _ => {}
                        }
                    }
                }
            }
            if show_mv {
                // Translucent planar 3D move squares (YZ red, XZ green, XY blue) for whole-shape positioning in space.
                for (i, quad) in w.planes.iter().enumerate() {
                    let Some(quad) = quad else { continue };
                    let pl_axis = [super::sketch::Axis::X, super::sketch::Axis::Y, super::sketch::Axis::Z][i];
                    let active = drag_kind == Some(EditKind::GrabPlane(pl_axis));
                    let hovered = matches!(d.hover_widget, Some(HoverWidget::Widget { kind: EditKind::GrabPlane(a), .. }) if a == pl_axis);
                    if drag_kind.is_some() && !active {
                        continue;
                    }
                    let c = colours[i];
                    let fill_a = if active { 0.42 } else if hovered { 0.34 } else { 0.16 };
                    let edge_a = if active || hovered { 0.98 } else { 0.72 };
                    let fill = vec4(c.x, c.y, c.z, fill_a);
                    let edge = if active || hovered { widget_hot } else { vec4(c.x, c.y, c.z, edge_a) };
                    self.hatch(cx, quad, 3.0, fill);
                    self.polyline(cx, quad, true, halo, if active || hovered { 2.8 } else { 2.0 }, false);
                    self.polyline(cx, quad, true, edge, if active || hovered { 1.9 } else { 1.2 }, false);
                }
                for (i, end) in w.arms.iter().enumerate() {
                    let Some(end) = end else { continue };
                    let ax = [super::sketch::Axis::X, super::sketch::Axis::Y, super::sketch::Axis::Z][i];
                    let on_axis = axis.is_some_and(|a| a as usize == i)
                        || matches!(d.hover_widget, Some(HoverWidget::Widget { kind: EditKind::Grab, axis: Some(a), .. }) if a == ax);
                    let dir = *end - w.at;
                    let len = dir.length();
                    let col = if on_axis { widget_hot } else { colours[i] };
                    let sw = if on_axis { 2.8 } else { 2.1 };
                    self.seg(cx, w.at, *end, halo, sw + 1.8, false);
                    self.seg(cx, w.at, *end, col, sw, false);
                    if len > 4.0 {
                        let dn = dir / len;
                        self.arrow_head(cx, *end, dn, 7.5, 4.6, sw, col);
                    } else {
                        self.marker(cx, *end, 4.5, col, DISC, false);
                    }
                }
            }
            if show_sc {
                if let Some(sq) = w.square {
                    let sq_col = if scale_hot { widget_hot } else { widget_col };
                    if let Some(vw) = w.vertex {
                        // Radial pointy <-> soft scale handle with inward/outward chevrons.
                        let rad = sq - w.at;
                        let rlen = rad.length();
                        let r = if scale_hot { 5.8 } else { 5.0 };
                        if rlen > 4.0 {
                            let dir = rad / rlen;
                            let cw = if scale_hot { 1.8 } else { 1.4 };
                            self.arrow_head(cx, sq + dir * (r + 5.5), dir, 3.6, 2.8, cw, sq_col);
                            self.arrow_head(cx, sq - dir * (r + 5.5), dvec2(-dir.x, -dir.y), 3.6, 2.8, cw, sq_col);
                        }
                        self.marker(cx, sq, r + 1.5, halo, SQUARE, false);
                        self.marker(cx, sq, r, sq_col, SQUARE, false);
                        if drag_kind == Some(EditKind::Scale) {
                            let label = if vw.scale < 0.01 {
                                "Pointy (0%)".to_string()
                            } else {
                                format!("Softness {:.0}%", vw.scale * 100.0)
                            };
                            self.halo_text(cx, sq + dvec2(14.0, -8.0), &label, widget_hot);
                        }
                    } else {
                        self.marker(cx, sq, if scale_hot { 5.8 } else { 5.0 } + 1.4, halo, SQUARE, false);
                        self.marker(cx, sq, if scale_hot { 5.8 } else { 5.0 }, sq_col, SQUARE, false);
                    }
                }
            }
            let center_hov = matches!(d.hover_widget, Some(HoverWidget::Widget { kind: EditKind::Grab, axis: None, .. }));
            self.marker(cx, w.at, if center_hov { 7.0 } else { 6.0 }, if center_hov { widget_hot } else { widget_col }, DISC, true);
        }
    }

    /// What the pointer snapped to: visual axis/alignment guide line, distinct marker glyph,
    /// and crisp label.
    fn draw_snap(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect, d: &super::sketch::SketchDraft, colours: &SketchPalette) {
        use super::sketch::screen_on;
        let SketchPalette { halo, .. } = *colours;
        let pane = self.pane;
        let on_pl = |pl: Option<crate::api::SketchPlane>, p: [f64; 2], z: f64| screen_on(state, rect, pane, pl, p, z);
        if let Some(sn) = d.snapped.as_ref() {
            let axis_col = |ax: super::sketch::Axis| match ax {
                super::sketch::Axis::X => vec4(0.96, 0.36, 0.32, 0.95),
                super::sketch::Axis::Y => vec4(0.34, 0.86, 0.46, 0.95),
                super::sketch::Axis::Z => vec4(0.38, 0.70, 1.0, 0.96),
            };
            let amber = vec4(0.98, 0.66, 0.24, 1.0);
            let obj_cyan = vec4(0.24, 0.88, 0.98, 1.0);
            let snap_col = match sn.guide {
                Some(super::sketch::SnapGuide::Segment { axis: Some(ax), .. }) => axis_col(ax),
                _ => match sn.kind {
                    super::sketch::SnapKind::AxisZ => axis_col(super::sketch::Axis::Z),
                    super::sketch::SnapKind::FaceCenter
                    | super::sketch::SnapKind::CircleCenter
                    | super::sketch::SnapKind::ObjVertex
                    | super::sketch::SnapKind::ObjMidpoint
                    | super::sketch::SnapKind::ObjEdge => obj_cyan,
                    _ => amber,
                },
            };
            if let Some(super::sketch::SnapGuide::Segment { from, to, axis }) = sn.guide {
                if let (Some(a), Some(b)) = (on_pl(sn.plane, from, sn.z), on_pl(sn.plane, to, sn.z)) {
                    let g_col = match axis {
                        Some(ax) => {
                            let c = axis_col(ax);
                            vec4(c.x, c.y, c.z, 0.82)
                        }
                        None => vec4(amber.x, amber.y, amber.z, 0.75),
                    };
                    self.seg(cx, a, b, g_col, if axis.is_some() { 1.6 } else { 1.25 }, true);
                    if axis.is_none() {
                        self.marker(cx, a, 3.6, g_col, DISC, false);
                    }
                }
            }
            if let Some(at) = on_pl(sn.plane, sn.at, sn.z) {
                let (shape, r) = match sn.kind {
                    super::sketch::SnapKind::Endpoint => (DIAMOND, 7.6),
                    super::sketch::SnapKind::Origin => (SQUARE, 7.4),
                    super::sketch::SnapKind::FaceCenter | super::sketch::SnapKind::CircleCenter => (DISC, 8.2),
                    super::sketch::SnapKind::ObjVertex => (SQUARE, 7.2),
                    super::sketch::SnapKind::ObjMidpoint => (DIAMOND, 7.2),
                    super::sketch::SnapKind::ObjEdge => (DISC, 6.2),
                    super::sketch::SnapKind::AxisU | super::sketch::SnapKind::AxisV | super::sketch::SnapKind::AxisZ => (DIAMOND, 7.0),
                    super::sketch::SnapKind::AlignU | super::sketch::SnapKind::AlignV => (DISC, 6.2),
                    _ => (DISC, 7.0),
                };
                self.marker(cx, at, r + 1.4, halo, shape, true);
                self.marker(cx, at, r, snap_col, shape, true);
                if matches!(sn.kind, super::sketch::SnapKind::FaceCenter | super::sketch::SnapKind::CircleCenter) {
                    // Crisp inner center dot + crosshair ticks for face/circle center snaps.
                    self.marker(cx, at, 2.8, snap_col, DISC, false);
                    let tick = 5.5;
                    self.seg(cx, at - dvec2(tick, 0.0), at + dvec2(tick, 0.0), snap_col, 1.3, false);
                    self.seg(cx, at - dvec2(0.0, tick), at + dvec2(0.0, tick), snap_col, 1.3, false);
                }
                self.halo_text(cx, at + dvec2(10.0, -18.0), sn.what, snap_col);
            }
        }
    }

    /// 3D model editing: the extrusion/wall height arrow (cool sky-blue), unified across
    /// both 2D shape selection and 3D object selection.
    fn draw_lift_arrow(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect, d: &super::sketch::SketchDraft, colours: &SketchPalette, shown: &mut SketchHandles) {
        use super::sketch::{curve_with_handles, screen, screen_3d, screen_on, HoverWidget};
        let SketchPalette { model_col, model_hot, halo, .. } = *colours;
        let pane = self.pane;
        let on = |p: [f64; 2], z: f64| screen(state, rect, pane, p, z);
        let on_pl = |pl: Option<crate::api::SketchPlane>, p: [f64; 2], z: f64| screen_on(state, rect, pane, pl, p, z);
        if let Some((foot, tip, h)) = super::sketch::lift_arrow_shown(state, rect, pane, d) {
            shown.lift = true;
            shown.lift_tip = Some(tip);
            let dragging_h = d.lift.as_ref().is_some_and(|l| l.taper.is_none() && l.twist.is_none() && l.bevel.is_none() && l.lathe_wall.is_none() && l.sheet_thickness.is_none());
            let hov_h = matches!(d.hover_widget, Some(HoverWidget::Height { .. }));
            let active_surf = d.lift.as_ref().and_then(|l| (l.fresh && l.surface_target.is_some()).then_some(l.height));
            let active_proj_cut = d.lift.as_ref().is_some_and(|l| l.fresh && l.project_extrude.is_some() && l.height < 0.0);
            let is_sub_preview = active_surf.is_some_and(|v| v < 0.0) || active_proj_cut;
            let is_union_preview = active_surf.is_some_and(|v| v > 0.0);
            let sub_col = vec4(0.98, 0.36, 0.36, 1.0);
            let union_col = vec4(0.28, 0.90, 0.58, 1.0);
            let col = if is_sub_preview {
                sub_col
            } else if is_union_preview {
                union_col
            } else if dragging_h || hov_h {
                model_hot
            } else {
                model_col
            };
            let w = if dragging_h || hov_h { 2.8 } else { 2.2 };
            self.seg(cx, foot, tip, halo, w + 2.0, false);
            self.seg(cx, foot, tip, col, w, true);
            let dir = tip - foot;
            let dir_n = if dir.length() > 1e-4 { dir / dir.length() } else { dvec2(0.0, -1.0) };
            self.arrow_head(cx, tip, dir_n, 8.0, 5.0, w, col);
            // Subtle opposite-direction chevron while idle on a fresh shape to signal bidirectional extrude.
            if !dragging_h && h.abs() < 1e-4 {
                self.arrow_head(cx, foot - dir_n * 11.0, dvec2(-dir_n.x, -dir_n.y), 4.5, 3.2, 1.5, vec4(col.x, col.y, col.z, 0.55));
            }
            // a fill, open spline (sheet), projected curve, or composed region being pushed up or down:
            // draw its wireframe preview until let go
            if let Some(l) = d.lift.as_ref().filter(|l| l.fresh && l.height.abs() > 0.0) {
                let wire_col = if is_sub_preview { sub_col } else if is_union_preview { union_col } else { model_col };
                if let Some((_, dir, conformal)) = l.project_extrude {
                    if let Some(of) = super::sketch::spline_of(&l.make) {
                        if let Some(s) = state.plate.sketches.iter().find(|s| s.instance == l.instance && s.name == of) {
                            if let Some(pc) = super::sketch::project_spline_live(state, s) {
                                let out = [-dir[0], -dir[1], -dir[2]];
                                let t_max = pc.segments.iter().flatten()
                                    .map(|p| p[0] * out[0] + p[1] * out[1] + p[2] * out[2])
                                    .fold(f64::MIN, f64::max);
                                let lift_pt = |p: [f64; 3]| -> [f64; 3] {
                                    let dh = if conformal {
                                        l.height
                                    } else {
                                        let t = p[0] * out[0] + p[1] * out[1] + p[2] * out[2];
                                        (t_max - t) + l.height
                                    };
                                    [p[0] + out[0] * dh, p[1] + out[1] * dh, p[2] + out[2] * dh]
                                };
                                for seg in &pc.segments {
                                    let top: Vec<DVec2> = seg.iter().filter_map(|&p| screen_3d(state, rect, pane, lift_pt(p))).collect();
                                    if top.len() >= 2 {
                                        self.polyline(cx, &top, false, halo, 3.6, false);
                                        self.polyline(cx, &top, false, if is_sub_preview { sub_col } else { model_hot }, 1.9, false);
                                    }
                                    let step = (seg.len() / 8).max(1);
                                    for &p in seg.iter().step_by(step) {
                                        if let (Some(a), Some(b)) = (
                                            screen_3d(state, rect, pane, p),
                                            screen_3d(state, rect, pane, lift_pt(p)),
                                        ) {
                                            self.seg(cx, a, b, vec4(wire_col.x, wire_col.y, wire_col.z, 0.65), 1.25, false);
                                        }
                                    }
                                }
                            }
                        }
                    }
                } else if super::sketch::spline_of(&l.make).is_some() {
                    for (inst, make) in std::iter::once((&l.instance, &l.make))
                        .chain(l.extra_makes.iter().map(|(i, m)| (i, m)))
                    {
                        let Some(of) = super::sketch::spline_of(make) else { continue };
                        let Some(s) = super::sketch::find_live(state, d, &(inst.clone(), of.to_string())) else { continue };
                        if let Some(txt) = &s.text {
                            for r in txt.glyph_regions() {
                                for loop_pts in std::iter::once(&r.outer).chain(&r.holes) {
                                    let top: Vec<DVec2> = loop_pts.iter().filter_map(|p| on_pl(s.plane, *p, s.z + l.height)).collect();
                                    self.polyline(cx, &top, true, wire_col, 1.6, false);
                                }
                            }
                            for p in &s.points {
                                if let (Some(a), Some(b)) = (on_pl(s.plane, *p, s.z), on_pl(s.plane, *p, s.z + l.height)) {
                                    self.seg(cx, a, b, vec4(wire_col.x, wire_col.y, wire_col.z, 0.55), 1.25, true);
                                }
                            }
                        } else {
                            let ring = curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, 12);
                            let top: Vec<DVec2> = ring.iter().filter_map(|p| on_pl(s.plane, *p, s.z + l.height)).collect();
                            self.polyline(cx, &top, s.closed, wire_col, 1.75, false);
                            for p in s.points.iter().step_by((s.points.len() / 8).max(1)) {
                                if let (Some(a), Some(b)) = (on_pl(s.plane, *p, s.z), on_pl(s.plane, *p, s.z + l.height)) {
                                    self.seg(cx, a, b, vec4(wire_col.x, wire_col.y, wire_col.z, 0.6), 1.25, false);
                                }
                            }
                        }
                    }
                } else {
                    for (_, make) in std::iter::once((&l.instance, &l.make))
                        .chain(l.extra_makes.iter().map(|(i, m)| (i, m)))
                    {
                        if let SketchMake::ExtrudeRegion { z, outer, holes, .. } = make {
                            for ring in std::iter::once(outer).chain(holes.iter()) {
                                let top: Vec<DVec2> = ring.iter().filter_map(|p| on(*p, *z + l.height)).collect();
                                self.polyline(cx, &top, true, wire_col, 1.75, false);
                                for p in ring.iter().step_by((ring.len() / 8).max(1)) {
                                    if let (Some(a), Some(b)) = (on(*p, *z), on(*p, *z + l.height)) {
                                        self.seg(cx, a, b, vec4(wire_col.x, wire_col.y, wire_col.z, 0.6), 1.25, false);
                                    }
                                }
                            }
                        }
                    }
                }
            }
            if dragging_h {
                let count = d.lift.as_ref().map_or(1, |l| 1 + l.extra_makes.len());
                let prefix = if count > 1 { format!("{count} × ") } else { String::new() };
                let all_sheets = d.lift.as_ref().is_some_and(|l| {
                    std::iter::once(&l.make)
                        .chain(l.extra_makes.iter().map(|(_, m)| m))
                        .all(|m| matches!(m, SketchMake::Wall { sheet: true, .. }))
                });
                let label = if is_sub_preview {
                    format!("Subtract {prefix}{:.1} mm", h.abs())
                } else if is_union_preview {
                    format!("Union {prefix}+{:.1} mm", h.abs())
                } else if all_sheets {
                    format!("Sheet {prefix}{h:.1} mm")
                } else {
                    format!("Height {prefix}{h:.1} mm")
                };
                self.halo_text(cx, tip + dvec2(12.0, -8.0), &label, col);
            }
        }
    }

    /// The selected extrusion's end shape and its twist, bevel and taper handles.
    fn draw_extrusion_handles(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect, d: &super::sketch::SketchDraft, colours: &SketchPalette, shown: &mut SketchHandles) {
        use super::sketch::HoverWidget;
        let SketchPalette { shape_lit, shape_hot, model_col, model_hot, fillet_col, chamfer_col, widget_col, widget_hot, halo, .. } = *colours;
        let pane = self.pane;
        // Extruded end shape at `z + height`: always visible when an extrusion is selected so the
        // user sees the top profile directly, can hover/click to select it, scale (taper), rotate
        // (twist), or convert it into an editable vector spline.
        if let Some(end) = super::sketch::end_shape_overlay(state, rect, pane, d) {
            shown.end_shape = true;
            let active_end = d.lift.as_ref().is_some_and(|l| l.taper.is_some() || l.twist.is_some())
                || matches!(d.hover_widget, Some(HoverWidget::Taper { .. } | HoverWidget::Twist { .. }));
            let hov_end = matches!(d.hover_widget, Some(HoverWidget::EndShape { .. }));
            let (col, w) = if end.selected {
                (if hov_end { shape_hot } else { shape_lit }, 2.6)
            } else if active_end || hov_end {
                (model_hot, 2.5)
            } else {
                (model_col, 2.0)
            };
            if end.selected {
                self.hatch_loops(cx, &end.loops, 5.2, vec4(shape_lit.x, shape_lit.y, shape_lit.z, 0.30));
            } else if hov_end {
                self.hatch_loops(cx, &end.loops, 6.2, vec4(model_hot.x, model_hot.y, model_hot.z, 0.16));
            }
            for &(a, b) in &end.guides {
                self.seg(cx, a, b, vec4(model_col.x, model_col.y, model_col.z, 0.55), 1.25, false);
            }
            for ring in &end.loops {
                self.polyline(cx, ring, true, halo, w + 1.8, false);
                self.polyline(cx, ring, true, col, w, false);
            }
        }
        // Top end-shape rotation (twist) ring & draggable handle on the top plane `z + height`.
        if let Some(knob) = super::sketch::twist_knob(state, rect, pane, d) {
            shown.twist = true;
            let dragging_tw = d.lift.as_ref().is_some_and(|l| l.twist.is_some());
            let hov_tw = matches!(d.hover_widget, Some(HoverWidget::Twist { .. }));
            let hot = dragging_tw || hov_tw;
            let ring_col = if hot {
                vec4(widget_hot.x, widget_hot.y, widget_hot.z, 0.95)
            } else {
                vec4(widget_col.x, widget_col.y, widget_col.z, 0.62)
            };
            let knob_col = if hot { widget_hot } else { widget_col };
            if hot {
                self.polyline(cx, &knob.ring, false, halo, 3.6, false);
            }
            self.polyline(cx, &knob.ring, false, ring_col, if hot { 2.0 } else { 1.4 }, false);
            if hot {
                self.seg(cx, knob.center_screen, knob.at, vec4(ring_col.x, ring_col.y, ring_col.z, 0.55), 1.25, true);
            }
            // Tangent rotation chevrons on either side of the twist knob.
            let rad = knob.at - knob.center_screen;
            let rlen = rad.length();
            if rlen > 4.0 {
                let tang = dvec2(-rad.y / rlen, rad.x / rlen);
                let cw = if hot { 1.8 } else { 1.4 };
                let r = if hot { 5.8 } else { 4.8 };
                self.arrow_head(cx, knob.at + tang * (r + 5.0), tang, 3.8, 3.0, cw, knob_col);
                self.arrow_head(cx, knob.at - tang * (r + 5.0), dvec2(-tang.x, -tang.y), 3.8, 3.0, cw, knob_col);
                self.marker(cx, knob.at, r + 1.5, halo, DISC, false);
                self.marker(cx, knob.at, r, knob_col, DISC, false);
            } else {
                self.marker(cx, knob.at, 5.5, halo, DISC, false);
                self.marker(cx, knob.at, 4.5, knob_col, DISC, false);
            }
            if dragging_tw {
                let tw_disp = knob.twist.round();
                let sign = if tw_disp > 0.0 { "+" } else { "" };
                self.halo_text(cx, knob.at + dvec2(14.0, -8.0), &format!("Rotate {sign}{tw_disp:.0}°"), knob_col);
            }
        }
        // 3D model bevel / chamfer handles: diamond + bidirectional vertical ticks standing off
        // the model edge on a short leader so they never masquerade as 2D shape vertices when 0.
        for knob in super::sketch::bevel_knobs(state, rect, pane, d) {
            shown.bevel = true;
            let dragging_b = d.lift.as_ref().and_then(|l| l.bevel).is_some_and(|(t, _, _)| t == knob.is_top);
            let hov_b = matches!(d.hover_widget, Some(HoverWidget::Bevel { is_top, .. }) if is_top == knob.is_top);
            let base_col = if knob.chamfer { chamfer_col } else { fillet_col };
            let col = if dragging_b || hov_b {
                vec4((base_col.x + 0.25).min(1.0), (base_col.y + 0.25).min(1.0), (base_col.z + 0.25).min(1.0), 1.0)
            } else {
                base_col
            };
            // Leader tick from the solid's side wall to the handle + small anchor tick on the rim.
            self.seg(cx, knob.rim, knob.at, halo, 3.4, false);
            self.seg(cx, knob.rim, knob.at, vec4(col.x, col.y, col.z, 0.9), 1.6, false);
            self.marker(cx, knob.rim, 2.5, col, DISC, false);
            // Small bidirectional drag chevrons above & below the diamond (fillet vs chamfer).
            let r = if dragging_b || hov_b { 6.2 } else { 5.2 };
            let up_tip = knob.at + knob.up * (r + 5.5);
            let dn_tip = knob.at - knob.up * (r + 5.5);
            let chev_w = if dragging_b || hov_b { 1.8 } else { 1.4 };
            self.arrow_head(cx, up_tip, knob.up, 3.8, 3.0, chev_w, if knob.is_top { chamfer_col } else { fillet_col });
            self.arrow_head(cx, dn_tip, dvec2(-knob.up.x, -knob.up.y), 3.8, 3.0, chev_w, if knob.is_top { fillet_col } else { chamfer_col });
            // Diamond core with dark halo.
            self.marker(cx, knob.at, r + 1.5, halo, DIAMOND, false);
            self.marker(cx, knob.at, r, col, DIAMOND, false);
            if dragging_b {
                let edge = if knob.is_top { "Top" } else { "Bottom" };
                let kind = if knob.value <= 0.0 { "bevel" } else if knob.chamfer { "chamfer" } else { "fillet" };
                let text = format!("{edge} {kind} {:.1} mm", knob.value);
                let label_dx = if knob.out.x > 0.25 { 14.0 } else { -132.0 };
                self.halo_text(cx, knob.at + dvec2(label_dx, -10.0), &text, col);
            }
        }
        // 3D model taper handle: double-headed radial arrow (<===>) on the top rim.
        if let Some(knob) = super::sketch::taper_knob(state, rect, pane, d) {
            shown.taper = true;
            let dragging_t = d.lift.as_ref().is_some_and(|l| l.taper.is_some());
            let hov_t = matches!(d.hover_widget, Some(HoverWidget::Taper { .. }));
            let col = if dragging_t || hov_t { model_hot } else { model_col };
            let w = if dragging_t || hov_t { 2.8 } else { 2.2 };
            self.double_arrow(cx, knob.at, knob.dir, if dragging_t || hov_t { 12.5 } else { 11.0 }, w, col);
            self.marker(cx, knob.at, 2.8, halo, DISC, false);
            self.marker(cx, knob.at, 2.0, col, DISC, false);
            if dragging_t {
                let text = if (knob.taper[0] - knob.taper[1]).abs() < 1e-4 {
                    format!("Taper {:.0}% · Shift: non-uniform", knob.taper[0] * 100.0)
                } else {
                    format!("Taper {:.0}% × {:.0}%", knob.taper[0] * 100.0, knob.taper[1] * 100.0)
                };
                self.halo_text(cx, knob.at + dvec2(16.0, -8.0), &text, col);
            }
        }
    }

    /// The wall handles: a Lathe's thickness, a sheet's or wall's thickness, and a closed sheet's cap.
    fn draw_wall_handles(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect, d: &super::sketch::SketchDraft, colours: &SketchPalette, shown: &mut SketchHandles) {
        use super::sketch::HoverWidget;
        let SketchPalette { model_col, model_hot, halo, .. } = *colours;
        let pane = self.pane;
        // Open Lathe wall-thickness drag handle right beside the spline + live offset-wall preview.
        if let Some(knob) = super::sketch::lathe_wall_knob(state, rect, pane, d) {
            shown.lathe_wall = true;
            let dragging_w = d.lift.as_ref().is_some_and(|l| l.lathe_wall.is_some());
            let hov_w = matches!(d.hover_widget, Some(HoverWidget::LatheWall { .. }));
            let hot = dragging_w || hov_w;
            let col = if hot { model_hot } else { model_col };
            let solid_mode = knob.wall.abs() < 0.05;
            if !solid_mode && (hot || !knob.preview_curve.is_empty()) {
                let prev_col = if hot {
                    vec4(col.x, col.y, col.z, 0.92)
                } else {
                    vec4(col.x, col.y, col.z, 0.52)
                };
                if knob.preview_curve.len() >= 2 {
                    self.polyline(cx, &knob.preview_curve, false, prev_col, if hot { 2.0 } else { 1.4 }, true);
                }
                for &(a, b) in &knob.preview_caps {
                    self.seg(cx, a, b, prev_col, if hot { 1.8 } else { 1.2 }, false);
                }
            }
            // Leader stem from spline anchor to handle + anchor dot on the spline.
            self.seg(cx, knob.rim, knob.at, halo, 3.4, false);
            self.seg(cx, knob.rim, knob.at, vec4(col.x, col.y, col.z, 0.92), if hot { 2.0 } else { 1.6 }, solid_mode);
            self.marker(cx, knob.rim, 2.8, col, DISC, false);
            // Bidirectional outward/inward drag handle (`<===>` + diamond core).
            let r = if hot { 6.0 } else { 5.0 };
            let cw = if hot { 1.9 } else { 1.5 };
            self.arrow_head(cx, knob.at + knob.dir * (r + 5.5), knob.dir, 4.0, 3.0, cw, col);
            self.arrow_head(cx, knob.at - knob.dir * (r + 5.5), dvec2(-knob.dir.x, -knob.dir.y), 4.0, 3.0, cw, col);
            self.marker(cx, knob.at, r + 1.5, halo, DIAMOND, false);
            self.marker(cx, knob.at, r, col, DIAMOND, solid_mode);
            if dragging_w {
                let text = if solid_mode {
                    "Solid (closed)".to_string()
                } else if knob.wall > 0.0 {
                    format!("Wall {:.1} mm (out)", knob.wall)
                } else {
                    format!("Wall {:.1} mm (in)", knob.wall.abs())
                };
                self.halo_text(cx, knob.at + dvec2(16.0, -8.0), &text, col);
            }
        }
        // Flat Sheet / Wall perpendicular thickness extrude handle: dragging a flat sheet outward
        // or inward extrudes it into a printable solid, and dragging a solid wall across zero flips
        // outward/inward or collapses back to a flat sheet.
        if let Some(knob) = super::sketch::sheet_thickness_knob(state, rect, pane, d) {
            shown.thickness = true;
            shown.thickness_at = Some(knob.at);
            let dragging_s = d.lift.as_ref().is_some_and(|l| l.sheet_thickness.is_some());
            let editing_s = matches!(d.dim_entry, Some(super::sketch::SketchDimEntry { mode: super::sketch::SketchDimMode::WallParams { .. }, .. }));
            let hov_s = matches!(d.hover_widget, Some(HoverWidget::SheetThickness { .. }));
            let hot = dragging_s || hov_s || editing_s;
            let col = if hot { model_hot } else { model_col };
            let wire_col = if hot {
                vec4(col.x, col.y, col.z, 0.90)
            } else {
                vec4(col.x, col.y, col.z, 0.45)
            };
            if knob.preview_bottom.len() >= 2 {
                self.polyline(cx, &knob.preview_bottom, false, halo, 3.2, false);
                self.polyline(cx, &knob.preview_bottom, false, wire_col, 1.8, false);
            }
            if knob.preview_top.len() >= 2 {
                self.polyline(cx, &knob.preview_top, false, halo, 3.2, false);
                self.polyline(cx, &knob.preview_top, false, wire_col, 1.8, false);
            }
            for &(a, b) in &knob.preview_struts {
                self.seg(cx, a, b, vec4(col.x, col.y, col.z, 0.65), 1.3, false);
            }
            if !knob.preview_curve.is_empty() && knob.preview_bottom.is_empty() {
                if knob.preview_curve.len() >= 2 {
                    self.polyline(cx, &knob.preview_curve, false, wire_col, if hot { 2.0 } else { 1.4 }, true);
                }
            }
            for &(a, b) in &knob.preview_caps {
                self.seg(cx, a, b, wire_col, if hot { 1.8 } else { 1.2 }, false);
            }
            self.seg(cx, knob.rim, knob.at, halo, 3.4, false);
            self.seg(cx, knob.rim, knob.at, vec4(col.x, col.y, col.z, 0.92), if hot { 2.0 } else { 1.6 }, knob.is_sheet);
            self.marker(cx, knob.rim, 2.8, col, DISC, false);
            // Subtle opposite-side chevron on flat sheets to signal bidirectional outward/inward drag.
            if knob.is_sheet && !dragging_s {
                self.arrow_head(cx, knob.rim - knob.dir * 13.0, dvec2(-knob.dir.x, -knob.dir.y), 4.2, 3.0, 1.5, vec4(col.x, col.y, col.z, 0.55));
            }
            let r = if hot { 6.0 } else { 5.0 };
            let cw = if hot { 1.9 } else { 1.5 };
            self.arrow_head(cx, knob.at + knob.dir * (r + 5.5), knob.dir, 4.0, 3.0, cw, col);
            self.arrow_head(cx, knob.at - knob.dir * (r + 5.5), dvec2(-knob.dir.x, -knob.dir.y), 4.0, 3.0, cw, col);
            self.marker(cx, knob.at, r + 1.5, halo, DIAMOND, false);
            self.marker(cx, knob.at, r, col, DIAMOND, knob.is_sheet);
            if dragging_s {
                let text = if knob.is_sheet {
                    "Flat sheet (0.0 mm)".to_string()
                } else {
                    let side = if knob.outward { "out" } else { "in" };
                    format!("Solid {:.1} mm ({side})", knob.thickness)
                };
                self.halo_text(cx, knob.at + dvec2(16.0, -8.0), &text, col);
            }
        }
        // Closed flat Sheet top-cap handle: clicking caps & fills the closed sheet into a solid extrusion.
        if let Some(knob) = super::sketch::sheet_fill_knob(state, rect, pane, d) {
            shown.fill = true;
            let hov_f = matches!(d.hover_widget, Some(HoverWidget::SheetFill { .. }));
            let col = if hov_f { model_hot } else { model_col };
            if hov_f && knob.top_loop.len() >= 3 {
                self.hatch(cx, &knob.top_loop, 7.0, vec4(model_hot.x, model_hot.y, model_hot.z, 0.24));
                self.polyline(cx, &knob.top_loop, false, halo, 3.4, false);
                self.polyline(cx, &knob.top_loop, false, model_hot, 1.8, false);
            }
            let r = if hov_f { 6.5 } else { 5.5 };
            self.marker(cx, knob.at, r + 1.8, halo, SQUARE, false);
            self.marker(cx, knob.at, r, col, SQUARE, false);
            // Inner crisp cross/cap cue inside the square badge.
            let inner = r * 0.48;
            let ink_in = vec4(0.08, 0.11, 0.16, 0.95);
            self.seg(cx, knob.at - dvec2(inner, 0.0), knob.at + dvec2(inner, 0.0), ink_in, 1.5, false);
            self.seg(cx, knob.at - dvec2(0.0, inner), knob.at + dvec2(0.0, inner), ink_in, 1.5, false);
        }
    }

    /// Dynamic inline numeric pills for Sheet/Wall Height & signed Thickness (activated by Tab or double-click).
    fn draw_wall_dims(&mut self, cx: &mut Cx2d, rect: Rect, d: &super::sketch::SketchDraft, colours: &SketchPalette, shown: &SketchHandles) {
        let SketchPalette { model_col, .. } = *colours;
        if let Some(entry) = d.dim_entry.as_ref().filter(|e| matches!(e.mode, super::sketch::SketchDimMode::WallParams { .. })) {
            let fallback = shown.lift_tip.or(shown.thickness_at).unwrap_or_else(|| rect.pos + rect.size * 0.5);
            let anchors = [
                shown.lift_tip.unwrap_or(fallback),
                shown.thickness_at.unwrap_or(fallback + dvec2(0.0, 28.0)),
            ];
            let pills: Vec<super::dim_input::DimPill> = entry
                .input
                .fields
                .iter()
                .enumerate()
                .map(|(i, f)| super::dim_input::DimPill {
                    anchor: anchors.get(i).copied().unwrap_or(fallback),
                    label: f.label.clone(),
                    text: f.text.clone(),
                    unit: f.unit,
                    active: i == entry.input.focus,
                    selected_all: i == entry.input.focus && entry.input.replace_on_type,
                    invalid: f.is_invalid(),
                })
                .collect();
            self.draw_dim_pills(
                cx,
                rect,
                &pills,
                model_col,
                "Tab: next · +/− mm: out/in (0 = sheet) · Enter: apply · Esc: cancel",
            );
        }
    }

    /// Hover tooltip for the active on-canvas widget (hidden while actively dragging or typing).
    fn draw_handle_tip(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect, d: &super::sketch::SketchDraft, colours: &SketchPalette, shown: &SketchHandles) {
        use super::sketch::{EditKind, Grip, HoverWidget};
        let SketchPalette { shape_lit, model_col, fillet_col, chamfer_col, widget_col, .. } = *colours;
        let pane = self.pane;
        if d.lift.is_none() && d.grip.is_none() && d.change.is_none() && !matches!(d.dim_entry, Some(super::sketch::SketchDimEntry { mode: super::sketch::SketchDimMode::WallParams { .. }, .. })) {
            if let Some(hw) = d.hover_widget {
                let valid = match hw {
                    HoverWidget::Bevel { .. } => shown.bevel,
                    HoverWidget::Taper { .. } => shown.taper,
                    HoverWidget::Twist { .. } => shown.twist,
                    HoverWidget::LatheWall { .. } => shown.lathe_wall,
                    HoverWidget::SheetThickness { .. } => shown.thickness,
                    HoverWidget::SheetFill { .. } => shown.fill,
                    HoverWidget::Height { .. } => shown.lift,
                    HoverWidget::EndShape { .. } => shown.end_shape,
                    HoverWidget::ShapeGrip { .. } => shown.shape_grip,
                    HoverWidget::Vertex { .. } | HoverWidget::Widget { .. } => !d.selected.is_empty(),
                };
                if valid {
                    match hw {
                        HoverWidget::LatheWall { wall, at } => {
                            let title = if wall.abs() < 0.05 {
                                "Lathe wall · Solid".to_string()
                            } else if wall > 0.0 {
                                format!("Lathe wall · {:.1} mm (outward)", wall)
                            } else {
                                format!("Lathe wall · {:.1} mm (inward)", wall.abs())
                            };
                            self.tooltip_box(cx, rect, at, &title, "Drag outward/inward to set thickness · drag to Z axis for solid", model_col);
                        }
                        HoverWidget::SheetThickness { thickness, outward, is_sheet, at } => {
                            let title = if is_sheet {
                                "Extrude sheet to solid".to_string()
                            } else {
                                format!("Wall thickness · {:.1} mm ({})", thickness, if outward { "outward" } else { "inward" })
                            };
                            let hint = if is_sheet {
                                "Drag outward or inward to extrude solid · double-click or Tab to type"
                            } else {
                                "Drag outward/inward · drag to 0 for flat sheet · double-click or Tab to type"
                            };
                            self.tooltip_box(cx, rect, at, &title, hint, model_col);
                        }
                        HoverWidget::SheetFill { at } => {
                            self.tooltip_box(
                                cx,
                                rect,
                                at,
                                "Fill solid",
                                "Click to cap and fill this closed flat sheet into a solid extrusion",
                                model_col,
                            );
                        }
                        HoverWidget::Bevel { is_top, value, chamfer, at } => {
                            let side = if is_top { "Top" } else { "Bottom" };
                            let title = if value <= 0.0 {
                                format!("{side} bevel · 0.0 mm")
                            } else if chamfer {
                                format!("{side} chamfer · {value:.1} mm")
                            } else {
                                format!("{side} fillet · {value:.1} mm")
                            };
                            let hint = if is_top {
                                "Drag down for fillet · drag up for chamfer"
                            } else {
                                "Drag up for fillet · drag down for chamfer"
                            };
                            let accent = if chamfer && value > 0.0 { chamfer_col } else { fillet_col };
                            self.tooltip_box(cx, rect, at, &title, hint, accent);
                        }
                        HoverWidget::Taper { taper, at } => {
                            let title = if (taper[0] - taper[1]).abs() < 1e-4 {
                                format!("Taper · {:.0}%", taper[0] * 100.0)
                            } else {
                                format!("Taper · {:.0}% × {:.0}%", taper[0] * 100.0, taper[1] * 100.0)
                            };
                            self.tooltip_box(cx, rect, at, &title, "Drag in or out to scale extruded end · Shift: non-uniform", model_col);
                        }
                        HoverWidget::Twist { twist, at } => {
                            let sign = if twist > 0.0 { "+" } else { "" };
                            let title = format!("Rotate end · {sign}{twist:.0}°");
                            self.tooltip_box(cx, rect, at, &title, "Drag ring or handle to twist top · Shift snaps 15°", widget_col);
                        }
                        HoverWidget::Height { height, fresh, at } => {
                            let batch_count = if fresh && d.selected.len() > 1 { d.selected.len() } else { 1 };
                            let on_surface = fresh && super::sketch::selected_surface_host(state, d).is_some();
                            let (title, hint) = if on_surface {
                                let t = if batch_count > 1 {
                                    format!("Extrude {batch_count} shapes on surface")
                                } else {
                                    "Extrude on surface".to_string()
                                };
                                (t, "Drag up to union · drag down to subtract from object")
                            } else if fresh {
                                let t = if batch_count > 1 {
                                    format!("Extrude {batch_count} shapes")
                                } else {
                                    "Extrude shape".to_string()
                                };
                                (t, "Drag up or down to extrude")
                            } else if let Some((_, _, SketchMake::Wall { sheet, .. })) = super::sketch::sheet_target(state, d) {
                                let kind = if sheet { "Sheet" } else { "Wall" };
                                (format!("{kind} height · {height:.1} mm"), "Drag up or down · double-click or Tab to type exact height")
                            } else {
                                (format!("Model height · {height:.1} mm"), "Drag up or down to change extrusion height")
                            };
                            self.tooltip_box(cx, rect, at, &title, hint, model_col);
                        }
                        HoverWidget::EndShape { at, can_to_spline, selected } => {
                            let (title, hint, accent) = if !can_to_spline {
                                ("Extruded end shape", "End shapes with inner holes cannot be converted to a spline", model_col)
                            } else if selected {
                                ("Extruded shape (selected)", "Click \"To spline\" above or double-click to edit vectors", shape_lit)
                            } else {
                                ("Extruded end shape", "Click to select · double-click to convert to spline", model_col)
                            };
                            self.tooltip_box(cx, rect, at, title, hint, accent);
                        }
                        HoverWidget::ShapeGrip { grip, at } => {
                            let (title, hint) = match grip {
                                Grip::Corner(_) => ("Shape corner", "Drag to resize 2D shape"),
                                Grip::Rounding => ("Corner rounding", "Drag along edge to round corners"),
                                Grip::Radius => ("Shape radius", "Drag to resize 2D radius"),
                                Grip::RadiusX => ("Shape width radius", "Drag to resize horizontal radius"),
                                Grip::Inner => ("Inner radius", "Drag to adjust inner radius"),
                                Grip::ArcStart => ("Arc start", "Drag to adjust arc start angle"),
                                Grip::ArcEnd => ("Arc end", "Drag to adjust arc end angle"),
                                Grip::Height => ("Spiral height", "Drag up or down to set 3D spiral height (Shift snaps 5 mm)"),
                            };
                            self.tooltip_box(cx, rect, at, title, hint, widget_col);
                        }
                        HoverWidget::Vertex { index, at } => {
                            let title = format!("Shape vertex #{}", index + 1);
                            self.tooltip_box(cx, rect, at, &title, "Drag to reshape 2D spline · Shift-click to add", widget_col);
                        }
                        HoverWidget::Widget { kind, axis, at, vertex } => {
                            let move_on = super::sketch::sketch_gizmo_modes(state, rect, pane, d).0;
                            let (title, hint) = match (vertex, kind, axis) {
                                (Some(_), EditKind::Grab, None) if move_on => ("Move vertex".to_string(), "Drag to move · Click for gizmo pie"),
                                (Some(_), EditKind::Grab, None) => ("Gizmo menu".to_string(), "Click for gizmo pie"),
                                (Some(_), EditKind::Grab, Some(a)) => (format!("Move vertex along {a:?}"), "Drag along axis"),
                                (Some([turn, _]), EditKind::Turn, _) => {
                                    let sign = if turn > 0.05 { "+" } else { "" };
                                    (format!("Rotate vertex · {sign}{turn:.0}°"), "Drag ring to rotate curve tangent · Shift snaps 15°")
                                }
                                (Some([_, scale]), EditKind::Scale, _) => {
                                    let title = if scale < 0.01 {
                                        "Scale vertex · Pointy (0%)".to_string()
                                    } else {
                                        format!("Scale vertex · {:.0}%", scale * 100.0)
                                    };
                                    (title, "Drag in for pointy · drag out for soft · Shift snaps 25%")
                                }
                                (Some([turn, scale]), EditKind::Tangent { .. }, _) => {
                                    let sign = if turn > 0.05 { "+" } else { "" };
                                    let title = if scale < 0.01 {
                                        format!("Spline tangent · {sign}{turn:.0}° · Pointy (0%)")
                                    } else {
                                        format!("Spline tangent · {sign}{turn:.0}° · {:.0}%", scale * 100.0)
                                    };
                                    (title, "Drag handle to rotate & adjust smoothness · Shift snaps")
                                }
                                (None, EditKind::Grab, None) if move_on => ("Move shape in 3D".to_string(), "Drag to move · Click for gizmo pie"),
                                (None, EditKind::Grab, None) => ("Gizmo menu".to_string(), "Click for gizmo pie"),
                                (None, EditKind::Grab, Some(a)) => (format!("Move shape along {a:?}"), "Drag along axis"),
                                (_, EditKind::GrabPlane(a), _) => {
                                    let pl = match a {
                                        super::sketch::Axis::X => "YZ",
                                        super::sketch::Axis::Y => "XZ",
                                        super::sketch::Axis::Z => "XY",
                                    };
                                    (format!("Move shape in {pl} plane"), "Drag freely across plane")
                                }
                                (None, EditKind::Turn, _) => ("Rotate around Z".to_string(), "Drag ring to rotate on plane"),
                                (_, EditKind::Tilt(0), _) => ("Rotate around X".to_string(), "Drag ring to tilt around X · Shift snaps 5°"),
                                (_, EditKind::Tilt(_), _) => ("Rotate around Y".to_string(), "Drag ring to tilt around Y · Shift snaps 5°"),
                                (None, EditKind::Scale, _) => ("Scale 2D shape".to_string(), "Drag square to scale shape"),
                                (None, EditKind::Tangent { .. }, _) => ("Spline tangent".to_string(), "Drag handle to reshape spline"),
                            };
                            self.tooltip_box(cx, rect, at, &title, hint, widget_col);
                        }
                    }
                }
            }
        }
    }

    /// What a change under way or a target pick shows: the end a drag closes on, its values, and the
    /// projection, cut or sweep over the hovered object.
    fn draw_sketch_picks(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect, d: &super::sketch::SketchDraft, colours: &SketchPalette) {
        use super::sketch::{screen_3d, screen_on, EditKind};
        let SketchPalette { widget_col, halo, proj_sel, .. } = *colours;
        let pane = self.pane;
        let on_pl = |pl: Option<crate::api::SketchPlane>, p: [f64; 2], z: f64| screen_on(state, rect, pane, pl, p, z);
        if let Some((at, smooth)) = super::sketch::drag_close_target(state, rect, pane, d) {
            let glow = vec4(1.00, 0.90, 0.36, 0.36);
            let ring = vec4(1.00, 0.92, 0.42, 1.00);
            let core = vec4(1.00, 0.98, 0.84, 1.00);
            self.marker(cx, at, 14.5, glow, DISC, false);
            self.marker(cx, at, 10.8, halo, DISC, true);
            self.marker(cx, at, 9.4, ring, DISC, true);
            self.marker(cx, at, 5.2, core, DISC, false);
            let title = if smooth { "Close spline" } else { "Close polyline" };
            self.tooltip_box(cx, rect, at, title, "Release to close loop", ring);
        }
        if let Some(e) = d.change.as_ref().filter(|e| e.started && !e.held) {
            let single_vertex = e.points && d.picked_points.len() == 1;
            if single_vertex && matches!(e.kind, EditKind::Turn | EditKind::Scale | EditKind::Tangent { .. }) {
                let what = match e.kind {
                    EditKind::Turn => "Rotate vertex · Snaps H/V/45°/chords · Shift 15°",
                    EditKind::Scale => "Scale vertex (pointy ↔ soft) · Shift snaps 25%",
                    EditKind::Tangent { .. } => "Spline tangent · Snaps H/V/45°/chords · Shift 15°",
                    EditKind::Grab | EditKind::GrabPlane(_) | EditKind::Tilt(_) => "Move vertex",
                };
                self.halo_text(cx, e.to + dvec2(14.0, 10.0), &format!("{what} · click or Enter applies · Esc"), widget_col);
            } else {
                let what = match (e.kind, e.axis) {
                    (super::sketch::EditKind::Grab, None) => "Move".to_string(),
                    (super::sketch::EditKind::Grab, Some(a)) => format!("Move along {a:?}"),
                    (super::sketch::EditKind::GrabPlane(a), _) => {
                        let pl = match a {
                            super::sketch::Axis::X => "YZ",
                            super::sketch::Axis::Y => "XZ",
                            super::sketch::Axis::Z => "XY",
                        };
                        format!("Move in {pl} plane")
                    }
                    (super::sketch::EditKind::Turn, _) => format!("Rotate Z {:+.1}°", super::sketch::effective_turn_deg(e)),
                    (super::sketch::EditKind::Tilt(0), _) => format!("Rotate X {:+.1}°", super::sketch::effective_tilt_deg(e)),
                    (super::sketch::EditKind::Tilt(_), _) => format!("Rotate Y {:+.1}°", super::sketch::effective_tilt_deg(e)),
                    (super::sketch::EditKind::Scale, None) => "Scale".to_string(),
                    (super::sketch::EditKind::Scale, Some(a)) => format!("Scale along {a:?}"),
                    (super::sketch::EditKind::Tangent { .. }, _) => "Tangent".to_string(),
                };
                self.halo_text(cx, e.to + dvec2(14.0, 10.0), &format!("{what} · X Y Z lock · click or Enter applies · Esc", ), widget_col);
            }
        }
        // Interactive projection target preview: glow the draped 3D curve over the hovered 3D object.
        if d.project_pick {
            if let Some((ref target_obj, target_el, hit_mm, hit_n)) = d.project_hover {
                let mut label_at = None;
                for s in super::sketch::selected(state) {
                    if let Some((_, pc)) = super::sketch::resolve_projection_for_hit(state, s, target_obj, target_el, hit_mm, hit_n) {
                        for (seg, nrms) in pc.segments.iter().zip(&pc.normals) {
                            let screen_pts: Vec<DVec2> = seg.iter().zip(nrms).filter_map(|(p, n)| {
                                screen_3d(state, rect, pane, [p[0] + n[0] * 0.2, p[1] + n[1] * 0.2, p[2] + n[2] * 0.2])
                            }).collect();
                            if screen_pts.len() >= 2 {
                                self.polyline(cx, &screen_pts, false, halo, 5.0, false);
                                self.polyline(cx, &screen_pts, false, proj_sel, 2.8, false);
                            }
                        }
                        if label_at.is_none() {
                            label_at = screen_3d(state, rect, pane, pc.center);
                        }
                    }
                }
                if let Some(at) = label_at.or_else(|| screen_3d(state, rect, pane, hit_mm)) {
                    self.tooltip_box(cx, rect, at, "Project onto surface", "Click to project · Esc to cancel", proj_sel);
                }
            }
        }
        // Interactive cut/slice target preview: glow the cutting spline(s) immediately and label
        // the hovered 3D object.
        if d.slice_pick {
            for s in super::sketch::selected(state) {
                let ring = super::sketch::curve_with_handles(&s.points, &s.handles, s.smooth, s.closed, 12);
                let screen_pts: Vec<DVec2> = ring.iter().filter_map(|p| on_pl(s.plane, *p, s.z)).collect();
                if screen_pts.len() >= 2 {
                    self.polyline(cx, &screen_pts, s.closed, halo, 5.2, false);
                    self.polyline(cx, &screen_pts, s.closed, proj_sel, 2.8, false);
                }
            }
            if let Some((ref target_obj, _, hit_mm)) = d.slice_hover {
                if let Some(at) = screen_3d(state, rect, pane, hit_mm) {
                    let short = target_obj.rsplit('/').next().unwrap_or(target_obj);
                    self.tooltip_box(cx, rect, at, &format!("Cut {short}"), "Click to cut · Esc to cancel", proj_sel);
                }
            }
        }
        // Interactive sweep rail picking preview: highlight the profile and glow the hovered rail
        // (supporting 2D/3D workplane shapes, 3D spirals, and curves projected onto 3D surfaces).
        if let Some(ref prof_key) = d.sweep_pick {
            if let Some(prof) = state.plate.sketches.iter().find(|s| s.instance == prof_key.0 && s.name == prof_key.1) {
                let ring = super::sketch::curve_with_handles(&prof.points, &prof.handles, prof.smooth, prof.closed, 12);
                let screen_pts: Vec<DVec2> = ring.iter().filter_map(|p| on_pl(prof.plane, *p, prof.z)).collect();
                if screen_pts.len() >= 2 {
                    self.polyline(cx, &screen_pts, prof.closed, halo, 4.8, false);
                    self.polyline(cx, &screen_pts, prof.closed, widget_col, 2.4, false);
                }
            }
            if let Some(ref rail_key) = d.sweep_hover {
                if let Some(rail) = state.plate.sketches.iter().find(|s| s.instance == rail_key.0 && s.name == rail_key.1) {
                    let mut label_at: Option<DVec2> = None;
                    if rail.project.is_some() {
                        if let Some(pc) = super::sketch::project_spline_live(state, rail) {
                            for (seg, nrms) in pc.segments.iter().zip(&pc.normals) {
                                let close_seg = rail.closed && pc.segments.len() == 1;
                                let screen_pts: Vec<DVec2> = seg.iter().zip(nrms).filter_map(|(p, n)| {
                                    screen_3d(state, rect, pane, [p[0] + n[0] * 0.2, p[1] + n[1] * 0.2, p[2] + n[2] * 0.2])
                                }).collect();
                                if screen_pts.len() >= 2 {
                                    self.polyline(cx, &screen_pts, close_seg, halo, 5.4, false);
                                    self.polyline(cx, &screen_pts, close_seg, proj_sel, 3.0, false);
                                }
                            }
                            label_at = screen_3d(state, rect, pane, pc.center);
                        }
                    } else if rail.is_3d_spiral() {
                        let pts3 = super::sketch::spline_curve_3d(rail, 12);
                        let screen_pts: Vec<DVec2> = pts3.iter().filter_map(|&p| screen_3d(state, rect, pane, p)).collect();
                        if screen_pts.len() >= 2 {
                            self.polyline(cx, &screen_pts, false, halo, 5.4, false);
                            self.polyline(cx, &screen_pts, false, proj_sel, 3.0, false);
                            label_at = screen_pts.get(screen_pts.len() / 2).copied();
                        }
                    } else {
                        let ring = super::sketch::curve_with_handles(&rail.points, &rail.handles, rail.smooth, rail.closed, 12);
                        let screen_pts: Vec<DVec2> = ring.iter().filter_map(|p| on_pl(rail.plane, *p, rail.z)).collect();
                        if screen_pts.len() >= 2 {
                            self.polyline(cx, &screen_pts, rail.closed, halo, 5.4, false);
                            self.polyline(cx, &screen_pts, rail.closed, proj_sel, 3.0, false);
                            label_at = screen_pts.get(screen_pts.len() / 2).copied();
                        }
                    }
                    if let Some(at) = label_at {
                        self.tooltip_box(cx, rect, at, &format!("Sweep along {}", rail.name), "Click to sweep · Esc to cancel", proj_sel);
                    }
                }
            }
        }
    }

    /// Compact surface reticle when snapping onto an existing 3D part face (both horizontal
    /// top faces and vertical/sloped/curved faces); axis-aligned views rely on the normal
    /// viewport grid rather than an ephemeral blue plane overlay.
    fn draw_workplane(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect, d: &super::sketch::SketchDraft, colours: &SketchPalette, wp: &super::sketch::ResolvedWorkplane, locked: bool) {
        use super::sketch::screen_3d;
        let SketchPalette { model_col, .. } = *colours;
        let pane = self.pane;
        let draw_pl = wp.plane;
        let draw_z = wp.z;
        if let Some((pl, z_base)) = draw_pl
            .map(|pl| (pl, draw_z))
            .or_else(|| d.hover_surface.map(|(pl, _)| (pl, 0.0)))
        {
            let half = if locked { 14.0 } else { 8.0 };
            let grid_col = if locked {
                vec4(model_col.x, model_col.y, model_col.z, 0.40)
            } else {
                vec4(model_col.x, model_col.y, model_col.z, 0.62)
            };
            let corners: Vec<DVec2> = [[-half, -half], [half, -half], [half, half], [-half, half]]
                .into_iter()
                .filter_map(|q| screen_3d(state, rect, pane, pl.to_plate(q, z_base + 0.05)))
                .collect();
            if corners.len() == 4 {
                self.polyline(cx, &corners, true, grid_col, 1.25, false);
            }
            if let (Some(u0), Some(u1)) = (
                screen_3d(state, rect, pane, pl.to_plate([-half, 0.0], z_base + 0.05)),
                screen_3d(state, rect, pane, pl.to_plate([half, 0.0], z_base + 0.05)),
            ) {
                self.seg(cx, u0, u1, vec4(grid_col.x, grid_col.y, grid_col.z, grid_col.w * 0.65), 1.0, false);
            }
            if let (Some(v0), Some(v1)) = (
                screen_3d(state, rect, pane, pl.to_plate([0.0, -half], z_base + 0.05)),
                screen_3d(state, rect, pane, pl.to_plate([0.0, half], z_base + 0.05)),
            ) {
                self.seg(cx, v0, v1, vec4(grid_col.x, grid_col.y, grid_col.z, grid_col.w * 0.65), 1.0, false);
            }
            if let (Some(o), Some(n_tip)) = (
                screen_3d(state, rect, pane, pl.to_plate([0.0, 0.0], z_base + 0.05)),
                screen_3d(state, rect, pane, pl.to_plate([0.0, 0.0], z_base + 7.0)),
            ) {
                self.seg(cx, o, n_tip, model_col, 1.6, false);
                let dir = n_tip - o;
                if dir.length() > 2.0 {
                    self.arrow_head(cx, n_tip, dir, 4.5, 3.0, 1.5, model_col);
                }
            }
        }
    }

    /// Text being placed (live hover preview at default size, drag-to-size, or Tab textual sizing)
    fn draw_text_hint(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect, d: &super::sketch::SketchDraft, colours: &SketchPalette, wp: &super::sketch::ResolvedWorkplane, busy: bool, hint_col: Vec4f) {
        use super::sketch::screen_on;
        let SketchPalette { ink, widget_col, .. } = *colours;
        let pane = self.pane;
        let on_draw = |p: [f64; 2]| screen_on(state, rect, pane, wp.plane, p, wp.z);
        let text_pair = if let Some(super::sketch::SketchDimEntry { mode: super::sketch::SketchDimMode::Text { center }, .. }) = d.dim_entry.as_ref() {
            Some((*center, *center))
        } else {
            d.anchor.zip(d.hover).or_else(|| (!busy).then_some(d.hover).flatten().map(|h| (h, h)))
        };
        if let Some((a, b)) = text_pair {
            let txt = super::sketch::drawn_text(d, a, b);
            let solid_col = d.anchor.is_some() || d.dim_entry.is_some();
            let col = if solid_col { ink } else { vec4(ink.x, ink.y, ink.z, 0.72) };
            for r in txt.glyph_regions() {
                for loop_pts in std::iter::once(&r.outer).chain(&r.holes) {
                    let pts: Vec<DVec2> = loop_pts.iter().copied().filter_map(on_draw).collect();
                    self.polyline(cx, &pts, true, col, if solid_col { 2.0 } else { 1.5 }, false);
                }
            }
            if let Some(entry) = d.dim_entry.as_ref() {
                let anchors = super::sketch::dim_pill_anchors_2d(entry);
                let fallback = on_draw(a).unwrap_or_else(|| rect.pos + rect.size * 0.5);
                let pills: Vec<super::dim_input::DimPill> = entry
                    .input
                    .fields
                    .iter()
                    .enumerate()
                    .map(|(i, f)| super::dim_input::DimPill {
                        anchor: anchors.get(i).and_then(|p| on_draw(*p)).unwrap_or(fallback),
                        label: f.label.clone(),
                        text: f.text.clone(),
                        unit: f.unit,
                        active: i == entry.input.focus,
                        selected_all: i == entry.input.focus && entry.input.replace_on_type,
                        invalid: f.is_invalid(),
                    })
                    .collect();
                self.draw_dim_pills(cx, rect, &pills, widget_col, "Type value · Enter: place · Esc: cancel");
            } else if let Some(h) = d.hover.and_then(on_draw) {
                let msg = if d.anchor.is_some() {
                    format!("Size {:.1} mm · release to place · Tab: type", txt.size)
                } else {
                    format!("{} · click to place \"{}\" ({:.0} mm), drag, or Tab: type", workplane_prefix(wp), txt.text, txt.size)
                };
                self.small_text(cx, h + dvec2(12.0, 14.0), &msg, hint_col);
            }
        }
    }

    /// Parametric shapes (Circle, Arc, Rect, Polygon, Star) across all creation methods.
    fn draw_shape_draft(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect, d: &super::sketch::SketchDraft, colours: &SketchPalette, wp: &super::sketch::ResolvedWorkplane, kind: ShapeKind, busy: bool, hint_col: Vec4f) {
        use super::sketch::{curve, screen_3d, screen_on};
        let SketchPalette { ink, shape_hot, widget_col, widget_hot, halo, .. } = *colours;
        let pane = self.pane;
        let on_pl = |pl: Option<crate::api::SketchPlane>, p: [f64; 2], z: f64| screen_on(state, rect, pane, pl, p, z);
        let on_draw = |p: [f64; 2]| screen_on(state, rect, pane, wp.plane, p, wp.z);
        let draw_pl = wp.plane;
        let draw_z = wp.z;
        use super::sketch::{ArcMode, CircleMode, PolyMode, RectMode, TangentGeom, TangentRef, tangent_point_on};
        let guide_col = vec4(ink.x, ink.y, ink.z, 0.48);
        let tan_picked_col = shape_hot;
        let tan_hover_col = vec4(0.32, 0.88, 1.00, 0.95);

        // Highlight picked tangent constraints (warm amber) and hovered tangent candidate (cyan).
        let draw_tangent_ref = |this: &mut Self, cx: &mut Cx2d, tr: &TangentRef, pl: Option<SketchPlane>, z_off: f64, col: Vec4| {
            match tr.geom {
                TangentGeom::Line { a, b } => {
                    if let (Some(sa), Some(sb)) = (on_pl(pl, a, z_off), on_pl(pl, b, z_off)) {
                        this.seg(cx, sa, sb, halo, 4.6, false);
                        this.seg(cx, sa, sb, col, 2.4, false);
                    }
                }
                TangentGeom::Circle { center, radius } => {
                    let pts: Vec<DVec2> = (0..=48)
                        .filter_map(|i| {
                            let ang = std::f64::consts::TAU * (i as f64) / 48.0;
                            on_pl(pl, [center[0] + radius * ang.cos(), center[1] + radius * ang.sin()], z_off)
                        })
                        .collect();
                    if pts.len() >= 3 {
                        this.polyline(cx, &pts, false, halo, 4.4, false);
                        this.polyline(cx, &pts, false, col, 2.2, false);
                    }
                }
            }
            if let Some(sp) = on_pl(pl, tr.pick, z_off) {
                this.marker(cx, sp, 6.2, halo, DISC, false);
                this.marker(cx, sp, 4.8, col, DISC, !tr.at_endpoint);
                if tr.at_endpoint {
                    let tip_2d = [tr.pick[0] + tr.tangent[0] * 10.0, tr.pick[1] + tr.tangent[1] * 10.0];
                    if let Some(st) = on_pl(pl, tip_2d, z_off) {
                        this.seg_dash(cx, sp, st, col, 1.5, 3.0);
                        let dir = st - sp;
                        if dir.length() > 3.0 {
                            this.arrow_head(cx, st, dir, 5.0, 3.5, 1.6, col);
                        }
                    }
                }
            }
        };
        for tr in &d.tangent_refs {
            draw_tangent_ref(self, cx, tr, draw_pl, draw_z, tan_picked_col);
        }
        if let Some(ht) = d.hover_tangent {
            let (hpl, hz) = d.hover_tangent_plane.unwrap_or((draw_pl, draw_z));
            draw_tangent_ref(self, cx, &ht, hpl, hz, tan_hover_col);
        }

        let live = super::sketch::preview_shape(d, d.hover);
        if let Some(shape) = live {
            let pts: Vec<DVec2> = if shape.is_3d_spiral() {
                shape
                    .spiral_curve_3d(draw_pl, draw_z, 24)
                    .into_iter()
                    .filter_map(|p| screen_3d(state, rect, pane, p))
                    .collect()
            } else {
                let (points, smooth) = shape.outline();
                let closed = shape.is_closed();
                curve(&points, smooth, closed, 12).into_iter().filter_map(on_draw).collect()
            };
            if pts.len() >= 2 {
                self.polyline(cx, &pts, false, halo, 4.0, false);
                self.polyline(cx, &pts, false, ink, 2.2, false);
            }
            // Shape-specific construction guides
            match shape.kind {
                ShapeKind::Circle => {
                    if let Some(cs) = on_draw(shape.center) {
                        self.marker(cx, cs, 3.5, widget_col, DISC, true);
                        match super::sketch::effective_circle_mode(d) {
                            CircleMode::Center => {
                                if let Some(hs) = d.hover.and_then(on_draw) {
                                    self.seg_dash(cx, cs, hs, guide_col, 1.3, 4.0);
                                }
                            }
                            CircleMode::TwoPoint => {
                                if let (Some(a), Some(b)) = (d.anchor.or_else(|| d.shape_points.first().copied()).and_then(on_draw), d.hover.and_then(on_draw)) {
                                    self.seg_dash(cx, a, b, guide_col, 1.3, 4.0);
                                }
                            }
                            CircleMode::ThreePoint => {}
                            CircleMode::Tangent => {
                                let mut refs_all: Vec<TangentRef> = d.tangent_refs.clone();
                                if let Some(t3) = d.hover_tangent {
                                    refs_all.push(t3);
                                }
                                for tr in &refs_all {
                                    let tp = tangent_point_on(tr.geom, shape.center);
                                    if let Some(ts) = on_draw(tp) {
                                        self.seg_dash(cx, cs, ts, guide_col, 1.2, 4.0);
                                        self.marker(cx, ts, 4.2, widget_hot, DISC, false);
                                    }
                                }
                            }
                        }
                    }
                }
                ShapeKind::Arc => {
                    let r = shape.size[0].abs().max(0.5);
                    let a0 = shape.turn.to_radians();
                    let a1 = (shape.turn + shape.size[1]).to_radians();
                    let p0 = [shape.center[0] + r * a0.cos(), shape.center[1] + r * a0.sin()];
                    let p1 = [shape.center[0] + r * a1.cos(), shape.center[1] + r * a1.sin()];
                    if let Some(cs) = on_draw(shape.center) {
                        if let Some(s0) = on_draw(p0) {
                            self.seg_dash(cx, cs, s0, guide_col, 1.2, 4.0);
                        }
                        if let Some(s1) = on_draw(p1) {
                            self.seg_dash(cx, cs, s1, guide_col, 1.2, 4.0);
                        }
                        self.marker(cx, cs, 3.5, widget_col, DISC, true);
                    }
                    if d.arc_mode == ArcMode::ThreePoint && d.shape_points.len() == 2 {
                        if let (Some(s0), Some(s1)) = (on_draw(d.shape_points[0]), on_draw(d.shape_points[1])) {
                            self.seg_dash(cx, s0, s1, vec4(ink.x, ink.y, ink.z, 0.30), 1.0, 4.0);
                        }
                    }
                }
                ShapeKind::Rect if d.rect_mode == RectMode::ThreePoint && d.shape_points.len() == 2 => {
                    if let (Some(s0), Some(s1)) = (on_draw(d.shape_points[0]), on_draw(d.shape_points[1])) {
                        self.seg(cx, s0, s1, shape_hot, 1.8, false);
                    }
                }
                ShapeKind::Polygon if super::sketch::effective_poly_mode(d) == PolyMode::Edge => {
                    if let (Some(a), Some(b)) = (d.anchor.or_else(|| d.shape_points.first().copied()).and_then(on_draw), d.hover.and_then(on_draw)) {
                        self.seg(cx, a, b, shape_hot, 2.0, false);
                    }
                }
                ShapeKind::Spiral => {
                    if let Some(cs) = on_draw(shape.center) {
                        self.marker(cx, cs, 3.5, widget_col, DISC, true);
                        if shape.is_3d_spiral() {
                            if let Some(ct) = on_pl(draw_pl, shape.center, draw_z + shape.height) {
                                self.seg_dash(cx, cs, ct, guide_col, 1.2, 4.0);
                                self.marker(cx, ct, 3.0, widget_col, DISC, true);
                            }
                        }
                    }
                    if d.spiral_stage2.is_some() || shape.is_3d_spiral() {
                        let p_inner = super::sketch::spiral_inner_uv(&shape);
                        if let (Some(b0), Some(t0)) = (on_draw(p_inner), on_pl(draw_pl, p_inner, draw_z + shape.height)) {
                            if shape.is_3d_spiral() {
                                self.seg_dash(cx, b0, t0, widget_hot, 1.4, 4.0);
                            }
                            self.marker(cx, t0, 5.4, halo, DIAMOND, false);
                            self.marker(cx, t0, 4.2, widget_hot, DIAMOND, false);
                        }
                    }
                }
                _ => {}
            }
        } else {
            // Provisional construction guides while placing intermediate points
            let placed: Vec<[f64; 2]> = if !d.shape_points.is_empty() {
                d.shape_points.clone()
            } else if d.tangent_refs.is_empty() {
                d.anchor.into_iter().collect()
            } else {
                Vec::new()
            };
            match (placed.as_slice(), d.hover) {
                ([p0], Some(h)) => {
                    if let (Some(s0), Some(sh)) = (on_draw(*p0), on_draw(h)) {
                        self.seg_dash(cx, s0, sh, guide_col, 1.4, 4.0);
                    }
                    if kind == ShapeKind::Arc && d.arc_mode == ArcMode::Center {
                        let r = (h[0] - p0[0]).hypot(h[1] - p0[1]);
                        if r >= 1.0 {
                            let ring: Vec<DVec2> = (0..=48)
                                .filter_map(|i| {
                                    let ang = std::f64::consts::TAU * (i as f64) / 48.0;
                                    on_draw([p0[0] + r * ang.cos(), p0[1] + r * ang.sin()])
                                })
                                .collect();
                            if ring.len() >= 3 {
                                self.polyline(cx, &ring, false, vec4(ink.x, ink.y, ink.z, 0.30), 1.1, true);
                            }
                        }
                    }
                }
                ([p0, p1], _) => {
                    if let (Some(s0), Some(s1)) = (on_draw(*p0), on_draw(*p1)) {
                        self.seg_dash(cx, s0, s1, guide_col, 1.4, 4.0);
                    }
                }
                _ => {}
            }
        }

        // Placed intermediate point markers
        for &p in &d.shape_points {
            if let Some(at) = on_draw(p) {
                self.marker(cx, at, 5.2, halo, DISC, false);
                self.marker(cx, at, 3.8, widget_col, DISC, false);
            }
        }
        if d.shape_points.is_empty() && d.tangent_refs.is_empty() {
            if let Some(at) = d.anchor.and_then(on_draw) {
                self.marker(cx, at, 5.2, halo, DISC, false);
                self.marker(cx, at, 3.8, widget_col, DISC, false);
            }
        }

        if let Some(entry) = d.dim_entry.as_ref() {
            if let Some(sh) = live.as_ref() {
                if matches!(sh.kind, ShapeKind::Circle | ShapeKind::Polygon | ShapeKind::Star | ShapeKind::Spiral) {
                    let dir = match &entry.mode {
                        super::sketch::SketchDimMode::Circle { dir, .. } => *dir,
                        _ => [1.0, 0.0],
                    };
                    let rim = [sh.center[0] + dir[0] * sh.size[0], sh.center[1] + dir[1] * sh.size[0]];
                    if let (Some(c0), Some(c1)) = (on_draw(sh.center), on_draw(rim)) {
                        self.seg_dash(cx, c0, c1, widget_hot, 1.25, 4.0);
                    }
                }
            }
            let anchors = super::sketch::dim_pill_anchors_3d(entry);
            let fallback = live
                .as_ref()
                .and_then(|sh| on_pl(draw_pl, sh.center, draw_z + sh.spiral_height() * 0.5))
                .or_else(|| d.hover.and_then(on_draw))
                .unwrap_or_else(|| rect.pos + rect.size * 0.5);
            let pills: Vec<super::dim_input::DimPill> = entry
                .input
                .fields
                .iter()
                .enumerate()
                .map(|(i, f)| super::dim_input::DimPill {
                    anchor: anchors.get(i).and_then(|(p, eh)| on_pl(draw_pl, *p, draw_z + *eh)).unwrap_or(fallback),
                    label: f.label.clone(),
                    text: f.text.clone(),
                    unit: f.unit,
                    active: i == entry.input.focus,
                    selected_all: i == entry.input.focus && entry.input.replace_on_type,
                    invalid: f.is_invalid(),
                })
                .collect();
            let hint = if pills.len() > 1 {
                "Tab: next field · Enter: create · Esc: cancel"
            } else {
                "Type value · Enter: create · Esc: cancel"
            };
            self.draw_dim_pills(cx, rect, &pills, widget_col, hint);
        } else if !busy {
            let anchor_screen = if d.spiral_stage2.is_some() {
                live.as_ref().and_then(|sh| {
                    let p_inner = super::sketch::spiral_inner_uv(sh);
                    on_pl(draw_pl, p_inner, draw_z + sh.spiral_height())
                })
            } else {
                None
            }
            .or_else(|| d.hover.and_then(on_draw))
            .or_else(|| {
                d.hover_tangent.and_then(|ht| {
                    let (hpl, hz) = d.hover_tangent_plane.unwrap_or((draw_pl, draw_z));
                    on_pl(hpl, ht.pick, hz)
                })
            });
            if let Some(h) = anchor_screen {
                let text = super::sketch::shape_cursor_hint(d, &workplane_prefix(wp), live.as_ref());
                if !text.is_empty() {
                    self.small_text(cx, h + dvec2(12.0, 10.0), &format!("{text} · Tab: type"), hint_col);
                }
            }
        }
    }

    /// The spline being drawn, with the way to the pointer.
    fn draw_spline_draft(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect, d: &super::sketch::SketchDraft, colours: &SketchPalette, wp: &super::sketch::ResolvedWorkplane, busy: bool, hint_col: Vec4f) {
        use super::sketch::{curve, screen_on};
        let SketchPalette { ink, shape_lit, shape_hot, widget_col, halo, .. } = *colours;
        let pane = self.pane;
        let on_draw = |p: [f64; 2]| screen_on(state, rect, pane, wp.plane, p, wp.z);
        let close_hov = d.hover_close && d.points.len() >= 3;
        if close_hov {
            let closed_pts: Vec<DVec2> = curve(&d.points, d.smooth, true, 12).into_iter().filter_map(on_draw).collect();
            if closed_pts.len() >= 3 {
                self.hatch(cx, &closed_pts, 6.0, vec4(shape_lit.x, shape_lit.y, shape_lit.z, 0.24));
            }
            self.polyline(cx, &closed_pts, false, halo, 4.2, false);
            self.polyline(cx, &closed_pts, false, shape_hot, 2.4, false);
        } else {
            let mut drawing = d.points.clone();
            if let Some(h) = d.hover {
                drawing.push(h);
            }
            if drawing.len() >= 2 {
                let pts: Vec<DVec2> = curve(&drawing, d.smooth, false, 12).into_iter().filter_map(on_draw).collect();
                self.polyline(cx, &pts, false, ink, 2.0, false);
            }
        }
        for (i, p) in d.points.iter().enumerate() {
            let Some(at) = on_draw(*p) else { continue };
            if i == 0 && close_hov {
                continue;
            }
            self.marker(cx, at, 3.5, if close_hov { shape_lit } else { ink }, DISC, false);
        }
        if let (Some(first), true) = (d.points.first().copied().and_then(on_draw), d.points.len() >= 3) {
            if close_hov {
                // Illuminated start point: soft luminous halo + bright ring + hot core to signal closing.
                let glow = vec4(1.00, 0.90, 0.36, 0.36);
                let ring = vec4(1.00, 0.92, 0.42, 1.00);
                let core = vec4(1.00, 0.98, 0.84, 1.00);
                self.marker(cx, first, 15.0, glow, DISC, false);
                self.marker(cx, first, 11.0, halo, DISC, true);
                self.marker(cx, first, 9.6, ring, DISC, true);
                self.marker(cx, first, 5.4, core, DISC, false);
                let title = if d.smooth { "Close spline" } else { "Close polyline" };
                self.tooltip_box(cx, rect, first, title, "Click start point to close loop", ring);
            } else {
                self.marker(cx, first, 8.0, shape_lit, DISC, true);
            }
        }
        if let Some(entry) = d.dim_entry.as_ref() {
            let anchors = super::sketch::dim_pill_anchors_2d(entry);
            let fallback = d.hover.and_then(on_draw).unwrap_or_else(|| rect.pos + rect.size * 0.5);
            let pills: Vec<super::dim_input::DimPill> = entry
                .input
                .fields
                .iter()
                .enumerate()
                .map(|(i, f)| super::dim_input::DimPill {
                    anchor: anchors.get(i).and_then(|p| on_draw(*p)).unwrap_or(fallback),
                    label: f.label.clone(),
                    text: f.text.clone(),
                    unit: f.unit,
                    active: i == entry.input.focus,
                    selected_all: i == entry.input.focus && entry.input.replace_on_type,
                    invalid: f.is_invalid(),
                })
                .collect();
            self.draw_dim_pills(cx, rect, &pills, widget_col, "Tab: next field · Enter: add point · Esc: cancel");
        } else if !busy && !close_hov {
            if let Some(h) = d.hover.and_then(on_draw) {
                let hint = if d.points.len() >= 3 {
                    "  · click start to close · Tab: type · Enter confirms"
                } else if d.points.len() >= 2 {
                    "  · Tab: type · Enter confirms"
                } else {
                    "  · Tab: type"
                };
                self.small_text(cx, h + dvec2(12.0, 8.0), &format!("{}{hint}", workplane_prefix(wp)), hint_col);
            }
        }
    }

    /// Draw glowing wireframe highlights on eligible target objects while `merge::OverlapPick`
    /// is active (the active boolean option is shown and cycled directly in `merge_bar`).
    fn draw_overlap_pick(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect) {
        let Some(pick) = super::merge::active_overlap_pick() else { return };
        let accent = match pick.op {
            ComposeOp::Combine => vec4(0.14, 0.84, 0.94, 1.0),
            ComposeOp::Subtract => vec4(0.98, 0.48, 0.28, 1.0),
            ComposeOp::Intersect => vec4(0.75, 0.50, 0.98, 1.0),
        };
        let dim = vec4(accent.x, accent.y, accent.z, 0.55);
        let halo = vec4(0.05, 0.07, 0.10, 0.85);
        const EDGES: [(usize, usize); 12] = [
            (0, 1), (1, 3), (3, 2), (2, 0),
            (4, 5), (5, 7), (7, 6), (6, 4),
            (0, 4), (1, 5), (2, 6), (3, 7),
        ];
        for cand in &pick.candidates {
            let Some(part) = state.plate.parts.iter().find(|p| !p.hidden && p.object == *cand) else { continue };
            let hovered = pick.hover.as_ref().is_some_and(|(o, _)| o == cand);
            let pose = part.element.and_then(|el| state.scene_state.pose(el));
            let corners: [Option<DVec2>; 8] = std::array::from_fn(|k| {
                let raw = [
                    if k & 1 == 0 { part.min_mm[0] } else { part.max_mm[0] },
                    if k & 2 == 0 { part.min_mm[1] } else { part.max_mm[1] },
                    if k & 4 == 0 { part.min_mm[2] } else { part.max_mm[2] },
                ];
                let p = pose.as_ref().map_or(raw, |m| super::merge::pose_point_mm(m, raw));
                super::merge::project_mm(state, rect, self.pane, p)
            });
            for (a, b) in EDGES {
                if let (Some(p0), Some(p1)) = (corners[a], corners[b]) {
                    if hovered {
                        self.seg(cx, p0, p1, halo, 4.2, false);
                        self.seg(cx, p0, p1, accent, 2.2, false);
                    } else {
                        self.seg(cx, p0, p1, dim, 1.5, true);
                    }
                }
            }
        }
    }

    /// Draw live ghost previews, guide paths, pivot crosshair, and interactive drag handles for
    /// the active 2D/3D Object Array tool (`Line`, `Grid`, or `Circular`).
    fn draw_array(&mut self, cx: &mut Cx2d, state: &AppState, proj: &ViewProjector, rect: Rect) {
        let d = super::array::draft();
        if !d.active {
            return;
        }
        let to_sc = |p: [f64; 3]| -> Option<DVec2> {
            proj.project(vec3((p[0] / 1000.0) as f32, (p[1] / 1000.0) as f32, (p[2] / 1000.0) as f32))
        };
        let ghost_col = vec4(0.32, 0.84, 1.00, 0.85);
        let ghost_dim = vec4(0.32, 0.84, 1.00, 0.48);
        let guide_col = vec4(0.28, 0.90, 0.68, 0.72);
        let hot_col = vec4(1.00, 0.84, 0.34, 1.0);
        let halo = vec4(0.05, 0.07, 0.10, 0.85);

        // 1. Guide path (line rail, 2D/3D grid boundary, or circular ring).
        let guide_pts: Vec<DVec2> = super::array::preview_guide_path(&d)
            .into_iter()
            .filter_map(to_sc)
            .collect();
        if guide_pts.len() >= 2 {
            self.polyline(cx, &guide_pts, false, halo, 3.0, false);
            self.polyline(cx, &guide_pts, false, guide_col, 1.5, true);
        }
        for (a3, b3) in super::array::preview_guide_extra_segments(&d) {
            if let (Some(a), Some(b)) = (to_sc(a3), to_sc(b3)) {
                self.seg(cx, a, b, halo, 3.0, false);
                self.seg(cx, a, b, guide_col, 1.5, true);
            }
        }

        // 2. 2D spline copy ghosts.
        for (pts3, closed) in super::array::preview_2d_curves(state, &d) {
            let sc: Vec<DVec2> = pts3.into_iter().filter_map(to_sc).collect();
            if sc.len() >= 2 {
                self.polyline(cx, &sc, closed, halo, 3.2, false);
                self.polyline(cx, &sc, closed, ghost_col, 1.75, false);
            }
        }

        // 3. 3D object bounding-box ghosts.
        const BOX_EDGES: [(usize, usize); 12] = [
            (0, 1), (1, 2), (2, 3), (3, 0),
            (4, 5), (5, 6), (6, 7), (7, 4),
            (0, 4), (1, 5), (2, 6), (3, 7),
        ];
        for (corners, center) in super::array::preview_3d_boxes(state, &d) {
            let sc: [Option<DVec2>; 8] = corners.map(to_sc);
            for (a, b) in BOX_EDGES {
                if let (Some(p0), Some(p1)) = (sc[a], sc[b]) {
                    self.seg(cx, p0, p1, ghost_dim, 1.35, false);
                }
            }
            if let Some(c_sc) = to_sc(center) {
                self.marker(cx, c_sc, 2.8, ghost_col, DISC, false);
            }
        }

        // 4. Circular pivot crosshair & radius spoke.
        if let Some(piv) = super::array::pivot_3d(&d) {
            if let (Some(p_sc), Some(a_sc)) = (to_sc(piv), to_sc(d.anchor_3d)) {
                self.seg(cx, p_sc, a_sc, guide_col, 1.4, true);
                let sz = 7.0;
                self.seg(cx, p_sc - dvec2(sz, 0.0), p_sc + dvec2(sz, 0.0), guide_col, 1.6, false);
                self.seg(cx, p_sc - dvec2(0.0, sz), p_sc + dvec2(0.0, sz), guide_col, 1.6, false);
            }
        }

        // 5. Interactive drag handles + Grid extension coordinate gizmo (X/Y/Z axis arrows).
        let active_kind = d.drag.as_ref().map(|dr| dr.kind).or(d.hover);
        let drag_kind = d.drag.as_ref().map(|dr| dr.kind);
        for h in super::array::handles(state, rect, self.pane, &d) {
            let hot = active_kind == Some(h.kind);
            let col = if hot { hot_col } else { guide_col };
            let r = if hot { 6.5 } else { 5.2 };
            self.seg(cx, h.anchor, h.at, vec4(col.x, col.y, col.z, 0.45), 1.3, true);
            self.marker(cx, h.at, r + 1.6, halo, DIAMOND, false);
            self.marker(cx, h.at, r, col, DIAMOND, false);
            if hot || d.drag.is_some() {
                self.halo_text(cx, h.at + dvec2(12.0, -8.0), &h.label, col);
            }
        }
        if let Some(gizmo) = super::array::grid_gizmo(state, rect, self.pane, &d) {
            use super::array::ArrayHandleKind;
            use crate::handle_style::{AXIS_X, AXIS_Y, AXIS_Z};
            let to_v4 = |c: [f32; 4]| vec4(c[0], c[1], c[2], c[3]);
            for (tip, kind, base_col, tag, label) in [
                (gizmo.x_tip, ArrayHandleKind::GridCornerX, to_v4(AXIS_X), "X", gizmo.label_x.as_str()),
                (gizmo.y_tip, ArrayHandleKind::GridCornerY, to_v4(AXIS_Y), "Y", gizmo.label_y.as_str()),
                (gizmo.z_tip, ArrayHandleKind::GridCornerZ, to_v4(AXIS_Z), "Z", gizmo.label_z.as_str()),
            ] {
                let Some(t) = tip else { continue };
                let dir = t - gizmo.origin;
                let len = dir.length();
                if len < 4.0 {
                    continue;
                }
                let u = dir / len;
                let perp = dvec2(-u.y, u.x);
                let hot = active_kind == Some(kind);
                let dimmed = drag_kind.is_some_and(|dk| dk != kind);
                let col = if hot {
                    hot_col
                } else if dimmed {
                    vec4(base_col.x, base_col.y, base_col.z, 0.35)
                } else {
                    base_col
                };
                if drag_kind == Some(kind) {
                    // Subtle extended dashed axis guide while dragging axis-aligned.
                    self.seg(cx, gizmo.origin - u * 160.0, t + u * 160.0, vec4(col.x, col.y, col.z, 0.38), 1.2, true);
                }
                let w = if hot { 2.8 } else { 2.2 };
                self.seg(cx, gizmo.origin, t, halo, w + 2.0, false);
                self.seg(cx, gizmo.origin, t, col, w, false);
                // Crisp arrowhead wings at the tip.
                let head = if hot { 9.5 } else { 8.0 };
                let spread = if hot { 4.5 } else { 3.8 };
                let wing1 = t - u * head + perp * spread;
                let wing2 = t - u * head - perp * spread;
                self.seg(cx, t, wing1, halo, w + 1.8, false);
                self.seg(cx, t, wing2, halo, w + 1.8, false);
                self.seg(cx, t, wing1, col, w, false);
                self.seg(cx, t, wing2, col, w, false);
                if hot {
                    self.halo_text(cx, t + u * 10.0 + dvec2(4.0, -6.0), label, col);
                } else if !dimmed {
                    self.halo_text(cx, t + u * 8.0 - dvec2(3.0, 5.0), tag, col);
                }
            }
            // Re-draw center diamond on top of the 3 arrow roots so free XY grab stays crisp.
            let center_hot = active_kind == Some(ArrayHandleKind::GridCorner);
            let c_col = if center_hot { hot_col } else { guide_col };
            let cr = if center_hot { 6.5 } else { 5.2 };
            self.marker(cx, gizmo.origin, cr + 1.6, halo, DIAMOND, false);
            self.marker(cx, gizmo.origin, cr, c_col, DIAMOND, false);
        }
    }

    /// Draw exact intersection seam lines on merged B-rep objects and the interactive
    /// fillet/chamfer diamond handle on the selected merged object's intersection seam.
    fn draw_merged_seams(&mut self, cx: &mut Cx2d, state: &AppState, rect: Rect) {
        if state.plate.merged_seams.is_empty() {
            return;
        }
        let d = super::merge::draft();
        let active_obj = super::merge::active_seam(state).map(|s| s.object.as_str());
        let fillet_col = vec4(0.14, 0.84, 0.94, 1.0);
        let chamfer_col = vec4(0.75, 0.50, 0.98, 1.0);
        let halo = vec4(0.05, 0.07, 0.10, 0.85);
        let brighten = |c: Vec4f| vec4((c.x + 0.22).min(1.0), (c.y + 0.22).min(1.0), (c.z + 0.22).min(1.0), 1.0);

        let subpick = super::picks::explicit_subpick(state);
        // 1. Draw the intersection seam line(s) on every visible merged object, fading back-facing
        //    segments so the front silhouette stays crisp while the full loop remains legible.
        for seam in &state.plate.merged_seams {
            let visible = state
                .plate
                .parts
                .iter()
                .find(|p| p.object == seam.object)
                .is_some_and(|p| !p.hidden);
            if !visible {
                continue;
            }
            // Hide stale intersection seam curves while a subobject of this merged part is being
            // dragged relative to its siblings (the updated exact seam reappears once committed).
            // Whole-part moves/rotations/scales transform the seam in realtime via `seam_pose`.
            if super::merge::is_subobject_moving(state, seam) {
                continue;
            }
            let pose = super::merge::seam_pose(state, seam);
            let xf_p = |p: [f64; 3]| pose.as_ref().map_or(p, |m| super::merge::pose_point_mm(m, p));
            let xf_n = |n: [f64; 3]| pose.as_ref().map_or(n, |m| super::merge::pose_normal(m, n));
            let seam_normal = xf_n(seam.normal);
            let is_active = active_obj == Some(seam.object.as_str());
            let is_dragging = d.drag.as_ref().is_some_and(|dr| dr.object == seam.object);
            let is_hovered = match &d.hover {
                Some(super::merge::SeamHover::Knob { object, .. })
                | Some(super::merge::SeamHover::Line { object, .. }) => *object == seam.object,
                None => false,
            };
            let (cur_val, cur_ch) = match &d.drag {
                Some(dr) if dr.object == seam.object => (dr.value, dr.chamfer),
                _ => (seam.value, seam.chamfer),
            };
            let base = if cur_ch && cur_val > 0.0 { chamfer_col } else { fillet_col };
            let col = if is_dragging || is_hovered {
                brighten(base)
            } else if subpick {
                vec4(base.x, base.y, base.z, 0.35)
            } else if is_active {
                base
            } else {
                vec4(base.x, base.y, base.z, 0.78)
            };
            let back_col = vec4(col.x, col.y, col.z, if subpick && !is_dragging { 0.12 } else if is_active || is_dragging { 0.28 } else { 0.16 });
            let width = if is_dragging || is_hovered {
                3.2
            } else if subpick {
                1.4
            } else if is_active {
                2.5
            } else {
                1.9
            };
            // Solid crisp line when sharp (0 mm) or active drag/hover; dashed subtle reference once beveled or in subpick mode.
            let dashed = (cur_val > 0.0 || subpick) && !is_dragging && !is_hovered;
            let mut front_runs: Vec<Vec<DVec2>> = Vec::new();
            let mut back_runs: Vec<Vec<DVec2>> = Vec::new();
            for (ci, curve) in seam.curves.iter().enumerate() {
                if curve.len() < 2 {
                    continue;
                }
                let norms = seam.curve_normals.get(ci);
                let mut cur_run: Vec<DVec2> = Vec::new();
                let mut cur_front: Option<bool> = None;
                for i in 0..(curve.len() - 1) {
                    let (p0, p1) = (xf_p(curve[i]), xf_p(curve[i + 1]));
                    let (Some(s0), Some(s1)) = (
                        super::merge::project_mm(state, rect, self.pane, p0),
                        super::merge::project_mm(state, rect, self.pane, p1),
                    ) else {
                        if cur_run.len() >= 2 {
                            if cur_front == Some(true) {
                                front_runs.push(std::mem::take(&mut cur_run));
                            } else {
                                back_runs.push(std::mem::take(&mut cur_run));
                            }
                        } else {
                            cur_run.clear();
                        }
                        cur_front = None;
                        continue;
                    };
                    let seg_front = match norms.and_then(|ns| Some((ns.get(i)?, ns.get(i + 1)?))) {
                        Some((&n0, &n1)) => {
                            let mid = [(p0[0] + p1[0]) * 0.5, (p0[1] + p1[1]) * 0.5, (p0[2] + p1[2]) * 0.5];
                            let (n0, n1) = (xf_n(n0), xf_n(n1));
                            let n = [n0[0] + n1[0], n0[1] + n1[1], n0[2] + n1[2]];
                            let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
                            let n = if l > 1e-9 { [n[0] / l, n[1] / l, n[2] / l] } else { seam_normal };
                            super::merge::point_facing(state, self.pane, mid, n) >= -0.12
                        }
                        None => true,
                    };
                    if cur_front != Some(seg_front) {
                        if cur_run.len() >= 2 {
                            if cur_front == Some(true) {
                                front_runs.push(std::mem::take(&mut cur_run));
                            } else {
                                back_runs.push(std::mem::take(&mut cur_run));
                            }
                        } else {
                            cur_run.clear();
                        }
                        cur_front = Some(seg_front);
                        cur_run.push(s0);
                    }
                    cur_run.push(s1);
                }
                if cur_run.len() >= 2 {
                    if cur_front == Some(true) {
                        front_runs.push(cur_run);
                    } else {
                        back_runs.push(cur_run);
                    }
                }
            }
            for pts in &back_runs {
                self.polyline(cx, pts, false, back_col, (width * 0.65).max(1.2), true);
            }
            for pts in &front_runs {
                self.polyline(cx, pts, false, halo, width + 2.2, dashed);
                self.polyline(cx, pts, false, col, width, dashed);
            }
        }

        // 2. Draw the unified bevel/chamfer diamond handle on the active merged object's seam.
        //    Hide the floating knob while explicit Face/Edge selection mode is active so inner
        //    hole edges stay unobstructed and clickable.
        if let Some(knob) = (!subpick || d.drag.is_some())
            .then(|| super::merge::seam_knob(state, rect, self.pane, &d))
            .flatten()
        {
            let dragging = d.drag.as_ref().is_some_and(|dr| dr.object == knob.object);
            let hovered = matches!(&d.hover, Some(super::merge::SeamHover::Knob { object, .. }) if *object == knob.object);
            let cap_amber = vec4(0.98, 0.72, 0.24, 1.0);
            let base_col = if knob.chamfer && knob.value > 0.0 { chamfer_col } else { fillet_col };
            let col = if knob.capped.is_some() {
                cap_amber
            } else if dragging || hovered {
                brighten(base_col)
            } else {
                base_col
            };

            // Leader tick from intersection seam anchor to diamond handle.
            self.seg(cx, knob.rim, knob.at, halo, 3.4, false);
            self.seg(cx, knob.rim, knob.at, vec4(col.x, col.y, col.z, 0.92), 1.6, false);
            self.marker(cx, knob.rim, 2.8, col, DISC, false);

            // Bidirectional drag chevrons (+dir = Round fillet, -dir = Chamfer).
            let r = if dragging || hovered { 6.2 } else { 5.2 };
            let out_tip = knob.at + knob.dir * (r + 5.5);
            let in_tip = knob.at - knob.dir * (r + 5.5);
            let chev_w = if dragging || hovered { 1.8 } else { 1.4 };
            self.arrow_head(cx, out_tip, knob.dir, 3.8, 3.0, chev_w, fillet_col);
            self.arrow_head(cx, in_tip, dvec2(-knob.dir.x, -knob.dir.y), 3.8, 3.0, chev_w, chamfer_col);

            // Diamond core with dark halo (amber cap ring when held at geometric max).
            if knob.capped.is_some() {
                self.marker(cx, knob.at, r + 3.0, cap_amber, DIAMOND, true);
            }
            self.marker(cx, knob.at, r + 1.5, halo, DIAMOND, false);
            self.marker(cx, knob.at, r, col, DIAMOND, false);

            if dragging {
                let kind = if knob.value <= 0.0 { "sharp" } else if knob.chamfer { "chamfer" } else { "fillet" };
                let text = if knob.capped.is_some() {
                    format!("Intersection {kind} {:.1} mm (max)", knob.value)
                } else if knob.value <= 0.0 {
                    "Intersection sharp · 0.0 mm".to_string()
                } else {
                    format!("Intersection {kind} {:.1} mm", knob.value)
                };
                self.halo_text(cx, knob.at + dvec2(14.0, -10.0), &text, col);
            }
        }

        // 3. Hover tooltip matching the sketch bevel handle tooltip style.
        if d.drag.is_none() {
            if let Some(hover) = &d.hover {
                match hover {
                    super::merge::SeamHover::Knob { value, chamfer, at, .. } => {
                        let title = if *value <= 0.0 {
                            "Intersection bevel · 0.0 mm".to_string()
                        } else if *chamfer {
                            format!("Intersection chamfer · {value:.1} mm")
                        } else {
                            format!("Intersection fillet · {value:.1} mm")
                        };
                        let accent = if *chamfer && *value > 0.0 { chamfer_col } else { fillet_col };
                        self.tooltip_box(cx, rect, *at, &title, "Drag outward for fillet · drag inward for chamfer", accent);
                    }
                    super::merge::SeamHover::Line { selected, value, chamfer, at, .. } => {
                        let title = if *value <= 0.0 {
                            "Intersection line".to_string()
                        } else if *chamfer {
                            format!("Intersection chamfer · {value:.1} mm")
                        } else {
                            format!("Intersection fillet · {value:.1} mm")
                        };
                        let hint = if *selected {
                            "Drag to fillet or chamfer intersection"
                        } else {
                            "Click to select merged object & bevel intersection"
                        };
                        let accent = if *chamfer && *value > 0.0 { chamfer_col } else { fillet_col };
                        self.tooltip_box(cx, rect, *at, &title, hint, accent);
                    }
                }
            }
        }
    }

    // ---- a part's centre of mass (`params::mass_marked`) -----------------

    /// The centre of mass, a plumb line to the base it stands on and that base's outline: in
    /// the measure colour when it stands, the accent when it tips over.
    fn draw_mass(&mut self, cx: &mut Cx2d, state: &AppState, proj: &ViewProjector) {
        let Some(f) = crate::params::mass_marked(state) else { return };
        let at = |p: [f64; 3]| proj.project(vec3((p[0] * 1e-3) as f32, (p[1] * 1e-3) as f32, (p[2] * 1e-3) as f32));
        let colour = if f.stands { self.color_measure } else { self.color_accent };
        let base: Vec<DVec2> = f.base.iter().filter_map(|p| at(*p)).collect();
        if base.len() == f.base.len() {
            self.polyline(cx, &base, true, colour, 1.5, true);
        }
        if let (Some(c), Some(foot)) = (at(f.com), at(f.foot)) {
            self.seg(cx, c, foot, colour, 1.5, true);
            self.marker(cx, foot, 3.0, colour, DISC, false);
            self.marker(cx, c, 8.0, colour, DISC, true);
            self.marker(cx, c, 3.5, colour, DISC, false);
            self.halo_text(cx, c + dvec2(12.0, -9.0), "centre of mass", colour);
        }
    }

    // ---- Printability Analysis 3D overlays (CoM stability hull, warp corners, severity pins & callout) ----

    fn draw_analysis(&mut self, cx: &mut Cx2d, state: &AppState, proj: &ViewProjector, rect: Rect) {
        use fab_printability::Severity;
        let report = state.print.report();
        let lens = state.ui.analysis_lens;
        let mm = |p: [f64; 3]| proj.project(vec3(p[0] as f32 * 0.001, p[1] as f32 * 0.001, p[2] as f32 * 0.001));
        let halo = vec4(0.05, 0.06, 0.08, 0.85);

        // 1. Bed Contact Convex Hull, Center-of-Mass plumb-line, and sharp warp-corner accents
        //    (shown in All & Flimsy lenses).
        if matches!(lens, AnalysisLens::All | AnalysisLens::Flimsy) {
            for obj in &report.objects {
                let st = &obj.stability;
                let hull_col = if st.com_mm.is_some() && st.com_margin_mm < -0.5 {
                    vec4(0.95, 0.22, 0.24, 0.92)
                } else if st.com_mm.is_some() && st.com_margin_mm < 2.5 && obj.bounds.max[2] - obj.bounds.min[2] > 15.0 {
                    vec4(0.98, 0.68, 0.16, 0.88)
                } else {
                    vec4(0.32, 0.80, 0.50, 0.72)
                };
                if st.bed_hull_xy.len() >= 3 {
                    let pts: Vec<DVec2> = st
                        .bed_hull_xy
                        .iter()
                        .filter_map(|p| mm([p[0], p[1], st.base_z_mm]))
                        .collect();
                    if pts.len() == st.bed_hull_xy.len() {
                        self.polyline(cx, &pts, true, halo, 3.2, false);
                        self.polyline(cx, &pts, true, hull_col, 1.8, false);
                    }
                }
                // Center of Mass plumb-line dropping vertically to the build plate.
                if let Some(com) = st.com_mm {
                    let foot = [com[0], com[1], st.base_z_mm];
                    if let (Some(p_com), Some(p_foot)) = (mm(com), mm(foot)) {
                        self.seg(cx, p_com, p_foot, halo, 3.0, true);
                        self.seg(cx, p_com, p_foot, hull_col, 1.6, true);
                        self.marker(cx, p_com, 6.0, halo, DISC, false);
                        self.marker(cx, p_com, 4.2, hull_col, DISC, false);
                        self.marker(cx, p_foot, 6.5, halo, DIAMOND, true);
                        self.marker(cx, p_foot, 5.2, hull_col, DIAMOND, false);
                        if st.com_margin_mm < -0.5 {
                            self.halo_text(cx, p_foot + dvec2(9.0, -7.0), "CoM outside base!", hull_col);
                        } else if lens == AnalysisLens::Flimsy {
                            self.halo_text(cx, p_com + dvec2(8.0, -7.0), "CoM", hull_col);
                        }
                    }
                }
                // Subtle corner rings on warp-prone sharp bed corners.
                for &(pos, _, _) in &st.warp_corners {
                    if let Some(p) = mm(pos) {
                        let col = vec4(0.98, 0.62, 0.16, 0.90);
                        self.marker(cx, p, 7.5, halo, SQUARE, true);
                        self.marker(cx, p, 5.5, col, SQUARE, true);
                    }
                }
            }
        }

        // 2. Filtered 2D-projected severity pins + crisp floating callout for hovered/picked issue.
        let picked = state.print.picked_issue;
        let hovered = crate::ui::analysis_side::hovered_issue()
            .or_else(crate::ui::analysis_side::hovered_viewport_issue);
        let focus_idx = hovered.or(picked);

        if !state.print.hide_markers {
            for (i, issue) in report.issues.iter().enumerate() {
                if !lens.matches_kind(issue.kind) {
                    continue;
                }
                let Some(p) = mm(issue.at_mm) else { continue };
                let col = match issue.severity {
                    Severity::Error => vec4(0.95, 0.22, 0.28, 0.98),
                    Severity::Warning => vec4(0.98, 0.66, 0.16, 0.98),
                    Severity::Info => vec4(0.36, 0.72, 0.96, 0.95),
                };
                let hot = focus_idx == Some(i);
                let shape = match issue.severity {
                    Severity::Error => DIAMOND,
                    Severity::Warning => DISC,
                    Severity::Info => SQUARE,
                };
                if hot {
                    self.marker(cx, p, 12.5, vec4(1.0, 1.0, 1.0, 0.95), shape, true);
                    self.marker(cx, p, 8.5, halo, shape, false);
                    self.marker(cx, p, 6.5, col, shape, false);
                } else {
                    self.marker(cx, p, 7.0, halo, shape, false);
                    self.marker(cx, p, 5.0, col, shape, false);
                }
            }
        }

        // Floating callout pill over the hovered or selected issue.
        if let Some(idx) = focus_idx {
            if let Some(issue) = report.issues.get(idx).filter(|iss| lens.matches_kind(iss.kind)) {
                if let Some(p) = mm(issue.at_mm) {
                    let title = crate::ui::analysis_side::issue_title(issue.kind);
                    let sev_col = match issue.severity {
                        Severity::Error => vec4(0.98, 0.36, 0.38, 1.0),
                        Severity::Warning => vec4(0.99, 0.74, 0.26, 1.0),
                        Severity::Info => vec4(0.45, 0.78, 0.98, 1.0),
                    };
                    let l1 = if let Some(obj) = &issue.object {
                        if state.plate.parts.len() > 1 {
                            format!("{title} · {obj}")
                        } else {
                            title.to_string()
                        }
                    } else {
                        title.to_string()
                    };
                    let trunc = |s: &str, max_c: usize| -> String {
                        if s.chars().count() > max_c {
                            let mut out: String = s.chars().take(max_c.saturating_sub(1)).collect();
                            out.push('…');
                            out
                        } else {
                            s.to_string()
                        }
                    };
                    let l2 = trunc(&issue.message, 64);
                    let l3 = trunc(&issue.hint, 68);
                    let lines = vec![l1, l2, l3];
                    let max_chars = lines.iter().map(|s| s.len()).max().unwrap_or(16);
                    let w = (max_chars as f64 * 6.4 + 20.0).clamp(160.0, 420.0);
                    let h = lines.len() as f64 * 14.0 + 10.0;
                    let mut x = p.x + 14.0;
                    let mut y = p.y - h - 10.0;
                    let right_edge = rect.pos.x + rect.size.x - if state.ui.analysis_sidebar { 360.0 } else { 12.0 };
                    if x + w > right_edge {
                        x = (p.x - w - 14.0).max(rect.pos.x + 56.0);
                    }
                    if y < rect.pos.y + 44.0 {
                        y = (p.y + 14.0).min(rect.pos.y + rect.size.y - h - 10.0);
                    }
                    let pill = Rect { pos: dvec2(x, y), size: dvec2(w, h) };
                    let prev_panel = self.draw_panel.color;
                    self.draw_panel.color = vec4(0.08, 0.09, 0.11, 0.93);
                    self.draw_panel.draw_abs(cx, pill);
                    self.draw_panel.color = prev_panel;
                    self.small_text(cx, pill.pos + dvec2(9.0, 4.0), &lines[0], sev_col);
                    self.small_text(cx, pill.pos + dvec2(9.0, 18.0), &lines[1], vec4(0.92, 0.94, 0.96, 1.0));
                    self.small_text(cx, pill.pos + dvec2(9.0, 32.0), &lines[2], vec4(0.68, 0.72, 0.78, 1.0));
                }
            }
        }
    }

    // ---- the Mechanics joint check -------------------------------------

    fn draw_mech_check(&mut self, cx: &mut Cx2d, state: &AppState, proj: &ViewProjector, view: Rect) {
        let c = &state.mech.check;
        let colour = |k: MechMarkKind| match k {
            MechMarkKind::Region => vec4(0.55, 0.62, 0.75, 0.7),
            MechMarkKind::Gap => vec4(0.35, 0.8, 1.0, 1.0),
            MechMarkKind::Tack => vec4(0.95, 0.66, 0.15, 1.0),
            MechMarkKind::Stop => vec4(0.45, 0.85, 0.5, 1.0),
            MechMarkKind::Bind => vec4(1.0, 0.3, 0.28, 1.0),
        };
        let at = |p: [f32; 3]| proj.project(vec3(p[0], p[1], p[2]));
        for (pts, kind) in &c.lines {
            let on: Vec<DVec2> = pts.iter().filter_map(|p| at(*p)).collect();
            if on.len() == pts.len() {
                self.polyline(cx, &on, false, colour(*kind), if *kind == MechMarkKind::Region { 1.0 } else { 2.0 }, *kind == MechMarkKind::Region);
            }
        }
        // Each mark, then its label beside it where there is room in the view: the problems first,
        // then the gaps, the stops and the tacks. A label with no room on any side of its mark is left
        // out (the joint's row in the panel says it), so a crowd of joints never runs a column of
        // labels down past the piece.
        let shown: Vec<(DVec2, &MechMark)> = c.marks.iter().filter_map(|m| Some((at(m.at)?, m))).collect();
        for (p, m) in &shown {
            let k = colour(m.kind);
            let shape = match m.kind {
                MechMarkKind::Tack => SQUARE,
                MechMarkKind::Bind => DIAMOND,
                _ => DISC,
            };
            self.marker(cx, *p, 5.0, k, shape, false);
            self.marker(cx, *p, 8.0, k, shape, true);
        }
        let first = |k: MechMarkKind| match k {
            MechMarkKind::Bind => 0,
            MechMarkKind::Gap => 1,
            MechMarkKind::Stop => 2,
            MechMarkKind::Tack => 3,
            MechMarkKind::Region => 4,
        };
        let mut order: Vec<&(DVec2, &MechMark)> = shown.iter().filter(|(_, m)| !m.label.is_empty()).collect();
        order.sort_by_key(|(_, m)| first(m.kind));
        let inside = |r: &Rect| r.pos.x >= view.pos.x && r.pos.y >= view.pos.y && r.pos.x + r.size.x <= view.pos.x + view.size.x && r.pos.y + r.size.y <= view.pos.y + view.size.y;
        let mut placed: Vec<Rect> = Vec::new();
        for (p, m) in order {
            let size = self.draw_text.layout(cx, 0.0, 0.0, None, false, Align::default(), &m.label).size_in_lpxs;
            let scale = self.draw_text.font_scale as f64;
            let (w, h) = (size.width as f64 * scale, size.height as f64 * scale);
            // right of the mark, left of it, then above and below either side
            let sides = [dvec2(10.0, -h * 0.5), dvec2(-10.0 - w, -h * 0.5), dvec2(10.0, -h - 8.0), dvec2(10.0, 8.0), dvec2(-10.0 - w, -h - 8.0), dvec2(-10.0 - w, 8.0)];
            let room = sides.iter().map(|d| Rect { pos: *p + *d, size: dvec2(w, h) }).find(|r| inside(r) && !placed.iter().any(|o| o.intersects(*r)));
            if let Some(r) = room {
                placed.push(r);
                self.halo_text(cx, r.pos, &m.label, colour(m.kind));
            }
        }
    }

    // ---- the Force render mode ----------------------------------------

    fn kind_color(&self, k: ForceKind) -> Vec4f {
        match k {
            ForceKind::Fixed => self.color_fixed,
            ForceKind::Force => self.color_force,
            ForceKind::Pressure => self.color_pressure,
            ForceKind::Torque => self.color_torque,
        }
    }

    /// An arrow on screen from `a` to `b`, its head at `b`.
    fn arrow(&mut self, cx: &mut Cx2d, a: DVec2, b: DVec2, color: Vec4f) {
        self.seg(cx, a, b, color, 2.5, false);
        let d = b - a;
        let l = d.length();
        if l < 1e-3 {
            return;
        }
        let u = d / l;
        let side = dvec2(-u.y, u.x);
        let head = 9.0f64.min(l * 0.5);
        self.seg(cx, b, b - u * head + side * head * 0.5, color, 2.5, false);
        self.seg(cx, b, b - u * head - side * head * 0.5, color, 2.5, false);
    }

    /// Over the studied part: each fixture's mark and each load's arrow (a force along its
    /// vector, a pressure into its face, a torque's turn about its axis) at its region's centre,
    /// the weakest point's ring, the largest stress's diamond, the colour key, and what the
    /// study is doing or needs.
    fn draw_force(&mut self, cx: &mut Cx2d, state: &AppState, proj: &ViewProjector, rect: Rect, line_at: DVec2) {
        let f = &state.force;
        let at = |p: [f64; 3]| proj.project(vec3((p[0] * 1e-3) as f32, (p[1] * 1e-3) as f32, (p[2] * 1e-3) as f32));
        let scene = f.scene.as_ref().filter(|_| state.heatmap_part().is_some());
        if let Some(s) = scene {
            let len = glyph_len(s);
            for (i, l) in f.loads.iter().enumerate() {
                let c = self.kind_color(l.kind);
                let Some(p) = at(l.centroid) else { continue };
                // a load a handle holds shows the value it is dragged to
                let value = f.held.filter(|(h, _)| *h == i).map_or(l.value, |(_, v)| v);
                match l.kind {
                    ForceKind::Fixed => {
                        self.marker(cx, p, 6.0, c, DISC, false);
                        self.marker(cx, p, 9.0, c, DISC, true);
                    }
                    ForceKind::Force => {
                        let m = (value[0] * value[0] + value[1] * value[1] + value[2] * value[2]).sqrt();
                        if m > 0.0 {
                            if let Some(t) = at(std::array::from_fn(|a| l.centroid[a] - value[a] / m * len)) {
                                self.arrow(cx, t, p, c);
                            }
                        }
                    }
                    ForceKind::Pressure => {
                        let s = if value[0] >= 0.0 { 1.0 } else { -1.0 };
                        if let Some(t) = at(std::array::from_fn(|a| l.centroid[a] + s * l.normal[a] * len * PRESSURE_LEN)) {
                            self.arrow(cx, t, p, c);
                        }
                    }
                    ForceKind::Torque => {
                        let (t, b) = torque_frame(l);
                        let r = TORQUE_RADIUS * len;
                        let turn = if value[0] >= 0.0 { 1.0 } else { -1.0 };
                        let pts: Vec<Option<DVec2>> = (0..=20).map(|k| {
                            let a = turn * k as f64 / 20.0 * TORQUE_SWEEP;
                            at(std::array::from_fn(|i| l.centroid[i] + r * (a.cos() * t[i] + a.sin() * b[i])))
                        }).collect();
                        for w in pts.windows(2) {
                            if let (Some(a), Some(b)) = (w[0], w[1]) {
                                self.seg(cx, a, b, c, 2.5, false);
                            }
                        }
                        if let (Some(a), Some(b)) = (pts[18], pts[20]) {
                            self.arrow(cx, a, b, c);
                        }
                    }
                }
            }
            if let Some((p, _)) = s.weakest.filter(|_| s.answer.is_some()) {
                if let Some(p) = at(p.map(|v| v as f64)) {
                    self.marker(cx, p, 7.0, vec4(1.0, 1.0, 1.0, 1.0), DISC, true);
                }
            }
            if let Some(p) = s.peak.filter(|_| s.answer.is_some()) {
                if let Some(p) = at(p.map(|v| v as f64)) {
                    self.marker(cx, p, 5.0, vec4(1.0, 1.0, 1.0, 1.0), DIAMOND, true);
                }
            }
            if let Some(answer) = &s.answer {
                self.draw_force_key(cx, rect, f, answer);
            }
        }
        // what the study is doing or still needs (what a click of the Force tool takes is the
        // pointer's floating tip)
        let line = match scene {
            _ if !f.note.is_empty() => f.note.clone(),
            Some(s) if s.answer.is_some() && f.status.starts_with("Done") => format!("{}; white ring: the lowest safety factor, diamond: the largest von Mises stress", f.field.label()),
            _ => f.headline(),
        };
        if !line.is_empty() {
            self.halo_text(cx, line_at, line.trim_end_matches('.'), self.color_force_text);
        }
    }

    /// The colour scale's key along the view's bottom.
    fn draw_force_key(&mut self, cx: &mut Cx2d, rect: Rect, f: &ForceView, answer: &ForceAnswer) {
        let n = 32;
        let w = (rect.size.x - 24.0).min(260.0);
        let y = rect.pos.y + rect.size.y - 40.0;
        let x0 = rect.pos.x + 16.0;
        for k in 0..n {
            let t = k as f64 / (n - 1) as f64;
            let c = match f.field {
                ForceField::Principal => crate::ui::force::diverge(t * 2.0 - 1.0),
                _ => crate::ui::force::ramp(t),
            };
            let a = dvec2(x0 + w * k as f64 / n as f64, y);
            self.seg(cx, a, a + dvec2(w / n as f64, 0.0), c, 6.0, false);
        }
        let k = f.field.index();
        let (left, right) = force_key_ends(f.field, answer.display.scale[k] as f64, answer.display.peak[k] as f64);
        let color = self.color_force_text;
        self.halo_text(cx, dvec2(x0, y - 20.0), &left, color);
        self.halo_text(cx, dvec2(x0 + w - 7.0 * right.len() as f64, y - 20.0), &right, color);
    }

    // ---- measurements --------------------------------------------------

    fn draw_feature_measurement(&mut self, cx: &mut Cx2d, m: &Measurement, units: &Units, proj: &ViewProjector, color: Vec4f) {
        let dimension;
        let line;
        if let Some(circle) = m.circle {
            let center = measure::world(circle.center);
            let normal = measure::world(circle.normal);
            let radial = m.points[0] - center;
            let u = (radial - normal * radial.dot(normal)).normalize();
            let v = Vec3f::cross(normal, u);
            let radius = circle.radius as f32;
            let mut last = None;
            for i in 0..=96 {
                let angle = std::f32::consts::TAU * i as f32 / 96.0;
                let p = proj.project(center + (u * angle.cos() + v * angle.sin()) * radius);
                if let (Some(a), Some(b)) = (last, p) { self.seg(cx, a, b, color, 1.6, false); }
                last = p;
            }
            dimension = [center, center + u * radius];
            line = &dimension[..];
        } else if m.gap.is_some_and(|gap| gap.parallel) {
            let normal = m.normals[0].normalize();
            let end = m.points[0] + normal * (m.points[1] - m.points[0]).dot(normal);
            if let (Some(a), Some(b)) = (proj.project(end), proj.project(m.points[1])) {
                self.seg(cx, a, b, color, 1.0, true);
            }
            dimension = [m.points[0], end];
            line = &dimension[..];
        } else {
            line = &m.points[..];
        }
        for pair in line.windows(2) {
            if let (Some(a), Some(b)) = (proj.project(pair[0]), proj.project(pair[1])) {
                self.seg(cx, a, b, color, 2.0, false);
            }
        }
        if let (Some(first), Some(last)) = (line.first(), line.last()) {
            for point in [first, last] {
                if let Some(p) = proj.project(*point) { self.marker(cx, p, 3.5, color, DISC, false); }
            }
            if let Some(p) = measure::label_position(m, proj) {
                self.halo_text(cx, p, &measure::measurement_label(m, units), color);
            }
        }
    }

    fn draw_fit(&mut self, cx: &mut Cx2d, state: &AppState, proj: &ViewProjector, view: Rect) {
        let at = |point| proj.project(super::transform::mm_to_world(point));
        session::with(|s| {
            let Some(Ok(fit)) = &s.fit.result else {
                if let Some(p) = s.fit.a.as_ref().and_then(|pick| at(pick.point)) {
                    self.marker(cx, p, 5.0, self.color_accent, DIAMOND, true);
                }
                return;
            };
            if let Some(bounds) = &fit.overlap_bounds {
                let corners = bounds.map(at);
                for i in 0..8 {
                    for bit in [1, 2, 4] {
                        if i & bit != 0 { continue; }
                        if let (Some(a), Some(b)) = (corners[i], corners[i | bit]) {
                            self.seg(cx, a, b, self.color_overlap, 2.0, false);
                        }
                    }
                }
            }
            let mut placed = Vec::<Rect>::new();
            for (i, gap) in fit.gaps.iter().enumerate() {
                let Some(gap) = gap else { continue };
                let (Some(a), Some(b)) = (at(gap.from), at(gap.to)) else { continue };
                let smallest = fit.smallest == Some(i);
                let color = if smallest { self.color_accent } else { self.color_measure };
                let width = if smallest { 2.5 } else { 1.5 };
                self.seg(cx, a, b, color, width, false);
                let along = at(std::array::from_fn(|k| gap.from[k] + gap.direction[k])).map_or(b - a, |p| p - a);
                let unit = if along.length() > 1e-6 { along / along.length() } else { dvec2(1.0, 0.0) };
                let tick = dvec2(-unit.y, unit.x) * 3.5;
                for p in [a, b] { self.seg(cx, p - tick, p + tick, color, width, false); }

                let label = super::fit::length(&state.units, gap.distance_mm);
                let size = self.draw_text.layout(cx, 0.0, 0.0, None, false, Align::default(), &label).size_in_lpxs;
                let size = dvec2(size.width as f64, size.height as f64) * self.draw_text.font_scale as f64;
                let mid = (a + b) * 0.5;
                let offset = unit * 12.0;
                let base = mid + offset - dvec2(if unit.x < 0.0 { size.x } else { 0.0 }, size.y * 0.5);
                let mut rect = Rect { pos: base, size };
                // Four gaps may project onto almost the same pixel at plate scale.
                for row in [0.0, 1.0, -1.0, 2.0, -2.0, 3.0, -3.0] {
                    let top = base + dvec2(0.0, row * (size.y + 3.0));
                    rect.pos = dvec2(top.x.clamp(view.pos.x, (view.pos.x + view.size.x - size.x).max(view.pos.x)),
                        top.y.clamp(view.pos.y, (view.pos.y + view.size.y - size.y).max(view.pos.y)));
                    if placed.iter().all(|other| !rect.intersects(*other)) { break; }
                }
                let end = dvec2(mid.x.clamp(rect.pos.x, rect.pos.x + size.x), mid.y.clamp(rect.pos.y, rect.pos.y + size.y));
                self.seg(cx, mid, end, color, 1.0, false);
                self.halo_text(cx, rect.pos, &label, color);
                placed.push(rect);
            }
        });
    }

    fn draw_measurements(&mut self, cx: &mut Cx2d, state: &AppState, proj: &ViewProjector) {
        let units = state.units;
        session::with(|session| {
            for (index, saved) in state.measurements.iter().enumerate() {
                let m = session.measure_drag.as_ref().filter(|d| d.index == index).map_or(saved, |d| &d.preview);
                let selected = state.selected_measure == Some(index);
                let color = if selected { self.color_accent } else { self.color_measure };
                if selected && state.tool == Tool::Select {
                    for point in &m.points {
                        if let Some(p) = proj.project(*point) { self.marker(cx, p, 6.0, color, SQUARE, false); }
                    }
                }
                if matches!(m.kind, MeasureKind::EdgeLength | MeasureKind::Radius | MeasureKind::FaceDistance) {
                    self.draw_feature_measurement(cx, m, &units, proj, color);
                    continue;
                }
                let pts: Vec<DVec2> = m.points.iter().filter_map(|p| proj.project(*p)).collect();
                if pts.len() < m.points.len() || pts.is_empty() {
                    continue;
                }
                let closed = m.kind == MeasureKind::Area;
                self.polyline(cx, &pts, closed, color, 1.6, false);
                for p in &pts {
                    self.marker(cx, *p, 3.5, color, DISC, false);
                }
                // Extension ticks on a distance, the way a dimension line reads.
                if m.kind == MeasureKind::Distance && pts.len() == 2 {
                    let d = pts[1] - pts[0];
                    let len = d.length();
                    if len > 1.0 {
                        let n = dvec2(-d.y / len, d.x / len) * 4.0;
                        self.seg(cx, pts[0] - n, pts[0] + n, color, 1.6, false);
                        self.seg(cx, pts[1] - n, pts[1] + n, color, 1.6, false);
                    }
                }
                if let Some(a) = measure::label_position(m, proj) {
                    self.halo_text(cx, a, &measure::measurement_label(m, &units), color);
                }
            }
        });
    }

    fn draw_draft(&mut self, cx: &mut Cx2d, state: &AppState, proj: &ViewProjector) {
        let (draft_points, draft_snaps, draft_normals, kind, preview) = session::with(|s| {
            (
                s.measure.points.clone(),
                s.measure.snaps.clone(),
                s.measure.normals.clone(),
                s.measure.kind,
                s.measure.preview,
            )
        });
        let color = self.color_measure;
        let pts: Vec<DVec2> = draft_points.iter().filter_map(|p| proj.project(*p)).collect();
        for (i, p) in pts.iter().enumerate() {
            let shape = draft_snaps
                .get(i)
                .map(|k| snap_shape(*k))
                .unwrap_or(DISC);
            self.marker(cx, *p, 4.0, color, shape, false);
        }
        self.polyline(cx, &pts, false, color, 1.6, false);

        // Rubber band from the last placed point to the snapped cursor.
        if let Some(h) = preview {
            if let Some(s) = proj.project(h.point) {
                if let Some(last) = pts.last().copied() {
                    self.seg(cx, last, s, color, 1.4, true);
                    if kind == MeasureKind::Area && pts.len() >= 2 {
                        self.seg(cx, s, pts[0], color, 1.0, true);
                    }
                    let units = state.units;
                    let points = draft_live(&draft_points, h.point, kind);
                    let mut normals = draft_normals.clone();
                    normals.push(h.normal.unwrap_or_default());
                    let value = measure::value_of(kind, &points, &normals);
                    let gap = if kind == MeasureKind::FaceDistance { measure::face_gap(&points, &normals) } else { None };
                    let text = match gap {
                        Some(gap) if !gap.parallel => units.format_angle(gap.angle_deg),
                        _ => measure::format(kind, value, &units),
                    };
                    if value.is_finite() && (kind != MeasureKind::FaceDistance || h.kind == SnapKind::Face) {
                        self.halo_text(cx, s + dvec2(10.0, -16.0), &text, color);
                    }
                }
                // Snap reticle: haloed shape + readable label showing what feature/measurement caught.
                self.draw_measure_snap(cx, s, h.kind);
            }
        }
    }

    fn draw_measure_snap(&mut self, cx: &mut Cx2d, s: DVec2, kind: SnapKind) {
        let halo = vec4(0.05, 0.06, 0.08, 0.92);
        let col = match kind {
            SnapKind::MeasurePoint | SnapKind::MeasureMidpoint | SnapKind::MeasureLine => self.color_measure,
            SnapKind::Vertex | SnapKind::CircleCenter | SnapKind::FaceCenter | SnapKind::EdgeMidpoint | SnapKind::Edge => {
                vec4(0.24, 0.88, 0.98, 1.0)
            }
            SnapKind::Face | SnapKind::Ground => self.color_accent,
        };
        let shape = snap_shape(kind);
        self.marker(cx, s, 7.2, halo, shape, true);
        self.marker(cx, s, 5.8, col, shape, true);
        if matches!(kind, SnapKind::CircleCenter | SnapKind::FaceCenter) {
            self.marker(cx, s, 2.2, col, DISC, false);
            self.seg(cx, s - dvec2(5.5, 0.0), s + dvec2(5.5, 0.0), col, 1.1, false);
            self.seg(cx, s - dvec2(0.0, 5.5), s + dvec2(0.0, 5.5), col, 1.1, false);
        }
        let label = match kind {
            SnapKind::Face | SnapKind::Ground => snap::tag(kind),
            _ => snap::label(kind),
        };
        self.halo_text(cx, s + dvec2(10.0, 1.0), label, col);
    }

    // ---- section --------------------------------------------------------

    fn draw_section(&mut self, cx: &mut Cx2d, state: &AppState, proj: &ViewProjector) {
        let sec = &state.scene_state.section;
        if !sec.enabled {
            return;
        }
        let bounds = state.scene.bounds;
        if aabb_is_empty(&bounds) {
            return;
        }
        let color = self.color_section;
        for p in sec.planes.iter().filter(|p| p.enabled) {
            let quad = section::plane_quad(&p.plane, &bounds);
            let pts: Vec<DVec2> = quad.iter().filter_map(|q| proj.project(*q)).collect();
            if pts.len() == 4 {
                self.polyline(cx, &pts, true, color, 1.4, true);
            }
            // Normal arrow: which half survives.
            let anchor = section::plane_anchor(&p.plane, &bounds);
            let n = section::normal(&p.plane).normalize();
            let tip = anchor + n * (aabb_radius(&bounds) * 0.18);
            if let (Some(a), Some(b)) = (proj.project(anchor), proj.project(tip)) {
                self.seg(cx, a, b, color, 1.6, false);
                let d = b - a;
                let l = d.length().max(1e-6);
                let u = d / l;
                let v = dvec2(-u.y, u.x);
                self.seg(cx, b, b - u * 7.0 + v * 4.0, color, 1.6, false);
                self.seg(cx, b, b - u * 7.0 - v * 4.0, color, 1.6, false);
            }
        }
        if let Some(b) = sec.boxed {
            let corners = section::box_corners(&b);
            let pts: Vec<Option<DVec2>> = corners.iter().map(|c| proj.project(*c)).collect();
            for (i, j) in section::BOX_EDGES {
                if let (Some(a), Some(b)) = (pts[i], pts[j]) {
                    self.seg(cx, a, b, color, 1.3, true);
                }
            }
        }
        // Handles.
        let hover = session::with(|s| s.section_hover);
        for (handle, world, _) in section::handles(sec, &bounds) {
            if let Some(s) = proj.project(world) {
                let on = hover == Some(handle);
                let c = if on { self.color_accent } else { color };
                self.marker(cx, s, if on { 7.0 } else { 5.5 }, c, SQUARE, !on);
            }
        }
    }

    // ---- animation -------------------------------------------------------

    /// Advance the section animate-in. Returns true while it still wants
    /// frames.
    fn animate(&mut self, cx: &mut Cx, dt: f32) -> bool {
        let mut wants = false;

        let step = session::with(|s| {
            let anim = s.section_anim.as_mut()?;
            anim.t = (anim.t + dt / anim.duration.max(1e-3)).min(1.0);
            let done = anim.t >= 1.0;
            let f = section::ease(anim.t);
            let next = section::lerp_section(&anim.from, &anim.to, f);
            if done {
                s.section_anim = None;
            }
            Some((next, done))
        });
        if let Some((next, done)) = step {
            cx.action(ShellAction::SetSection(next));
            wants |= !done;
        }
        wants
    }
}

/// Marker shape for a snap kind, so the glyph says what it caught.
fn snap_shape(kind: SnapKind) -> f32 {
    match kind {
        SnapKind::Vertex | SnapKind::MeasurePoint => SQUARE,
        SnapKind::EdgeMidpoint | SnapKind::MeasureMidpoint | SnapKind::Edge | SnapKind::MeasureLine => DIAMOND,
        SnapKind::CircleCenter | SnapKind::FaceCenter | SnapKind::Face | SnapKind::Ground => DISC,
    }
}

/// The point list a live value is computed from (draft + cursor).
fn draft_live(points: &[Vec3f], preview: Vec3f, _kind: MeasureKind) -> Vec<Vec3f> {
    let mut v = points.to_vec();
    v.push(preview);
    v
}

impl WidgetNode for FabToolOverlay {
    fn widget_uid(&self) -> WidgetUid {
        self.uid
    }
    fn walk(&mut self, _cx: &mut Cx) -> Walk {
        self.walk
    }
    fn area(&self) -> Area {
        self.area
    }
    fn redraw(&mut self, cx: &mut Cx) {
        self.area.redraw(cx);
    }
}

impl FabToolOverlay {
    pub(crate) fn handle_viewport_input(&mut self, cx: &mut Cx, input: &ViewportInput, state: &AppState) {
        if state.picks.menu.is_some() || state.tool != Tool::Select || !state.view.overlays.measurements { return; }
        if let ViewportInputKind::PointerMove { pos, buttons: 0, .. } = input.kind {
            let proj = ViewProjector::new(*state.view.camera(self.pane), input.rect);
            if measure::point_at(state, &proj, pos).is_some() { cx.set_cursor(MouseCursor::Hand); }
        }
    }
}

impl Widget for FabToolOverlay {
    /// The plate notice, as a status the way it reads, and whether the plate shows a drag's
    /// preview ("Plate preview"): what the view says in words and shows by its shape.
    fn semantics_parts(&self, cx: &Cx, out: &mut Vec<(u64, Option<u64>, a11y_tree::Node)>) {
        if let Some((text, rect)) = &self.notice_shown {
            let mut node = a11y_tree::Node { role: a11y_tree::Role::Status, bounds: makepad_platform::a11y::semantic_rect(*rect), ..Default::default() };
            makepad_platform::a11y::set_string(&mut node.name, text);
            out.push((1, None, node));
        }
        if self.preview_shown {
            let mut node = a11y_tree::Node { role: a11y_tree::Role::Status, bounds: makepad_platform::a11y::semantic_rect(self.area.rect(cx)), ..Default::default() };
            makepad_platform::a11y::set_string(&mut node.name, "Plate preview");
            out.push((2, None, node));
        }
        if let Some(menu) = &self.menu_shown {
            const MENU: u64 = 3;
            let mut node = a11y_tree::Node {
                role: a11y_tree::Role::Menu, bounds: makepad_platform::a11y::semantic_rect(menu.bounds),
                set_size: menu.layout.pills.len() as u32, ..Default::default()
            };
            makepad_platform::a11y::set_string(&mut node.name, "Marking menu");
            out.push((MENU, None, node));
            for (i, (slot, rect, _)) in menu.layout.pills.iter().enumerate() {
                let Some(item) = menu.items.iter().find(|item| item.slot == *slot) else { continue };
                let Some(key) = menu.part_key(*slot) else { continue };
                let mut node = a11y_tree::Node {
                    role: a11y_tree::Role::MenuItem, bounds: makepad_platform::a11y::semantic_rect(*rect),
                    pos_in_set: i as u32 + 1, ..Default::default()
                };
                node.states.set(a11y_tree::States::DISABLED, item.disabled);
                if !item.disabled { node.actions = a11y_tree::Actions::PRESS; }
                makepad_platform::a11y::set_string(&mut node.name, &item.label);
                makepad_platform::a11y::set_string(&mut node.description, &item.words);
                out.push((key, Some(MENU), node));
            }
        }
    }

    fn handle_action(&mut self, cx: &mut Cx, request: &a11y_tree::ActionRequest, scope: &mut Scope) -> a11y_tree::ActionResult {
        use a11y_tree::{ActionResult, Actions};
        if request.node == a11y_tree::NodeId::widget(self.uid.0) || !matches!(request.action, Actions::PRESS | Actions::SELECT | Actions::TOGGLE) {
            return ActionResult::Unhandled;
        }
        if request.action != Actions::PRESS { return ActionResult::Unsupported; }
        let key = cx.a11y.action_part_key(request.node);
        if matches!(key, Some(1..=3)) { return ActionResult::Unsupported; }
        if let (Some(key), Some(shown), Some(state)) = (key, &self.menu_shown, scope.data.get_mut::<AppState>()) {
            let Some(drawn) = shown.items.iter().find(|item| shown.part_key(item.slot) == Some(key)) else {
                return ActionResult::Unsupported;
            };
            let slot = drawn.slot;
            let current = state.picks.menu.as_ref().filter(|m| m.pane == self.pane && picks::active(state))
                .and_then(|m| m.items.iter().find(|item| item.slot == slot));
            if let Some(current) = current.filter(|item| item.command == drawn.command && item.label == drawn.label) {
                let sibling = self.shape_handles(cx);
                if let Some(mut handles) = sibling.borrow_mut::<super::handles::FabShapeHandles>() {
                    if handles.pane == self.pane && shown.opening.is_some() && shown.opening == handles.opening() {
                        if drawn.disabled || current.disabled { return ActionResult::Disabled; }
                        // The pill's label is the opening's snapshot: a press keyed to it never runs a
                        // Repeat binding that changed since (the pointer release keeps its live lookup).
                        if slot == 0 && !handles.repeat_unchanged(state) {
                            log!("FabToolOverlay: the marking menu's Repeat binding changed since it was drawn");
                            return ActionResult::Unsupported;
                        }
                        return handles.activate_menu_slot(cx, state, slot);
                    }
                };
            }
        }
        log!("FabToolOverlay: no current marking menu slot for {:?}", request.node);
        ActionResult::Unsupported
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, scope: &mut Scope) {
        if self.blink_timer.is_event(event).is_some() {
            if super::sketch::text_editing() {
                self.area.redraw(cx);
            } else {
                cx.stop_timer(self.blink_timer);
                self.blink_timer = Timer::empty();
            }
        }
        if let Some(ne) = self.next_frame.is_event(event) {
            let dt = if self.last_time > 0.0 {
                (ne.time - self.last_time).clamp(0.0, 0.25) as f32
            } else {
                1.0 / 60.0
            };
            self.last_time = ne.time;
            // The brush's size readout is on for a moment: redraw to show it, once more to clear it.
            let readout = Cx::time_now() - session::with(|s| s.paint.size_at.max(s.sculpt.size_at)) < crate::tools::paint::SIZE_READOUT_SECS;
            if readout || self.readout_shown { self.area.redraw(cx); }
            self.readout_shown = readout;
            if self.animate(cx, dt) || readout {
                self.next_frame = cx.new_next_frame();
            } else {
                self.last_time = 0.0;
            }
        }
        let Some(state) = scope.data.get_mut::<AppState>() else { return };
        if self.notice_revision != state.ui.notices.revision {
            self.area.redraw(cx);
        }
        // In Mechanics the pointer belongs to its picker.
        if state.ui.in_mode(PlateMode::Mechanics) || state.picks.menu.is_some() { return; }
        if let Event::MouseDown(e) = event {
            if super::post_op::active_pane() == Some(self.pane) {
                if e.button.is_primary() {
                    if super::post_op::handle_pointer_down(cx, e.abs) {
                        e.handled.set(self.area);
                        return;
                    }
                } else {
                    super::post_op::commit_or_cancel_on_blur(cx);
                }
            }
        }
        self.other_event(cx, event, state);
        if state.tool != Tool::Select || !state.view.overlays.measurements { return; }
        let proj = ViewProjector::new(*state.view.camera(self.pane), self.area.rect(cx));
        let dragging = session::with(|s| s.measure_drag.is_some());
        if let Event::KeyDown(ke) = event {
            if dragging && ke.key_code == KeyCode::Escape {
                session::with(|s| { s.measure_drag = None; s.snap_cursor = None; });
                // Measurement drafts and snap feedback live in the viewport overlay; commits update the tree.
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                return;
            }
        }
        // Like shape handles, only capture a press that actually hits a handle.
        // The viewport's primary-button navigation never sees an endpoint drag.
        if matches!(event, Event::MouseMove(_)) && !dragging { return; }
        if let Event::MouseDown(e) = event {
            if !e.button.is_primary() || measure::point_at(state, &proj, e.abs).is_none() { return; }
        }
        if let Event::TouchUpdate(e) = event {
            if !dragging && !e.touches.iter().any(|t| measure::point_at(state, &proj, t.abs).is_some()) { return; }
        }
        match event.hits(cx, self.area) {
            Hit::FingerDown(fe) if fe.device.is_primary_hit() => {
                if let Some((index, point)) = measure::point_at(state, &proj, fe.abs) {
                    cx.set_key_focus(self.area);
                    state.ui.set_plate_key(self.pane, self.area);
                    state.view.pressed_plate = self.pane;
                    measure::start_drag(state, &proj, fe.abs, index, point);
                    cx.set_cursor(MouseCursor::Grabbing);
                    // Measurement drafts and snap feedback live in the viewport overlay; commits update the tree.
                    crate::ui::redraw(cx, &[ids!(tool_overlay)]);
                }
            }
            Hit::FingerMove(fe) if dragging => {
                measure::drag_to(state, self.pane, &proj, fe.abs);
                cx.set_cursor(MouseCursor::Grabbing);
                // Measurement drafts and snap feedback live in the viewport overlay; commits update the tree.
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            }
            Hit::FingerUp(fe) if dragging => {
                if fe.cancelled {
                    session::with(|s| { s.measure_drag = None; s.snap_cursor = None; });
                } else {
                    measure::drag_to(state, self.pane, &proj, fe.abs);
                    measure::finish_drag(cx);
                }
                // Measurement drafts and snap feedback live in the viewport overlay; commits update the tree.
                crate::ui::redraw(cx, &[ids!(tool_overlay)]);
            }
            Hit::KeyDown(ke) if !ke.is_repeat && matches!(ke.key_code, KeyCode::Delete | KeyCode::Backspace) => {
                super::delete_measurement(cx, state, ke.key_code);
            }
            _ => {}
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, walk: Walk) -> DrawStep {
        cx.begin_turtle(walk, self.layout);
        let rect = cx.turtle().rect();
        let mut wants_frames = false;
        self.notice_shown = None;
        self.preview_shown = false;
        let menu = scope.data.get_mut::<AppState>().filter(|s| picks::active(s)).and_then(|s| s.picks.menu.as_mut())
            .filter(|m| m.pane == self.pane && rect.size.x > 2.0 && rect.size.y > 2.0);
        if let Some(menu) = menu {
            menu.fit(rect);
        } else {
            self.menu_shown = None;
        }
        if rect.size.x > 2.0 && rect.size.y > 2.0 {
            if let Some(state) = scope.data.get_mut::<AppState>() {
                let state: &AppState = state;
                let vs = &state.view;
                let proj = ViewProjector::new(*vs.camera(self.pane), rect);
                let mechanics = state.ui.in_mode(PlateMode::Mechanics);
                let left = RAIL_RIGHT + if strip_open(state) { STRIP_WIDTH } else { 0.0 };
                let full = rect.size.x - left - 16.0;
                let (line_width, mut line_y) = (full, 46.0);
                if mechanics {
                    self.draw_mech_check(cx, state, &proj, rect);
                } else {
                    self.draw_marks(cx, state, &proj, rect);
                    self.draw_picks(cx, state, &proj, rect);
                    self.draw_mass(cx, state, &proj);
                    let readout = self.draw_brush(cx, state, &proj);
                    wants_frames = readout || session::with(|s| s.wants_frames());

                    if vs.overlays.measurements {
                        self.draw_measurements(cx, state, &proj);
                        if matches!(state.tool, Tool::Measure(_)) {
                            self.draw_draft(cx, state, &proj);
                        } else if let Some(h) = session::with(|s| s.measure_drag.as_ref().and(s.snap_cursor)) {
                            if let Some(s) = proj.project(h.point) {
                                self.draw_measure_snap(cx, s, h.kind);
                            }
                        }
                    }
                    if vs.overlays.section_planes {
                        self.draw_section(cx, state, &proj);
                    }
                    if state.analysis_mode() {
                        self.draw_analysis(cx, state, &proj, rect);
                    }
                    if state.ui.in_mode(PlateMode::Design) {
                        if state.modeling() {
                            self.draw_sketch(cx, state, rect);
                            self.draw_primitive(cx, state, rect);
                        }
                        self.draw_merged_seams(cx, state, rect);
                        self.draw_overlap_pick(cx, state, rect);
                        self.draw_array(cx, state, &proj, rect);
                    }
                    // a marquee being dragged in this view (drawn on top of 2D sketches & seams)
                    if let Some((_, a, b)) = state.ui.marquee.filter(|(pane, _, _)| *pane == self.pane) {
                        let lo = dvec2(a.x.min(b.x), a.y.min(b.y));
                        let hi = dvec2(a.x.max(b.x), a.y.max(b.y));
                        self.draw_marquee.draw_abs(cx, Rect { pos: lo, size: hi - lo });
                    }
                    // Measure Fit's reading, under the view's top edge and right of the rail (and of
                    // a tool's strip beside it); the tool's hint is the status bar's
                    // (`statusbar::tool_hint`)
                    let fitting = super::fit::in_pane(state, self.pane);
                    let hint = if fitting {
                        self.draw_fit(cx, state, &proj, rect);
                        session::with(|s| s.fit.label(&state.units))
                    } else { String::new() };
                    // wrapped at the lines' width, so a long reading never runs under the gizmo
                    if fitting && !hint.is_empty() && line_width > 0.0 {
                        let walk = Walk::new(Size::Fixed(line_width), Size::fit()).with_abs_pos(rect.pos + dvec2(left, line_y));
                        self.draw_text_small.color = self.color_measure;
                        let drawn = self.draw_text_small.draw_walk_with_wrap(cx, walk, Align::default(), true, &hint);
                        line_y += (drawn.size.y + 4.0).max(20.0);
                    }
                    self.draw_post_op_dim(cx, &proj, rect);
                    self.draw_inline_text_edit(cx, state, rect);
                }
                self.notice_revision = state.ui.notices.revision;
                self.preview_shown = state.plate.preview;
                // (the plate notice is the status bar's: `statusbar`)
                // The Force render mode's loads, key and state (whatever the tool)
                if !mechanics && state.force_shown() {
                    self.draw_force(cx, state, &proj, rect, rect.pos + dvec2(left, line_y));
                }
            }
        }
        let old_area = self.area;
        cx.end_turtle_with_area(&mut self.area);
        if let Some(state) = scope.data.get_mut::<AppState>() {
            state.ui.refresh_plate_keys(old_area, self.area);
        }
        if wants_frames {
            self.next_frame = cx.new_next_frame();
        }
        if super::sketch::active_text_edit().is_some_and(|te| te.pane == self.pane) {
            if self.blink_timer.is_empty() {
                self.blink_timer = cx.start_interval(0.5);
            }
        } else if !self.blink_timer.is_empty() {
            cx.stop_timer(self.blink_timer);
            self.blink_timer = Timer::empty();
        }
        DrawStep::done()
    }
}

/// How long a load's arrow is drawn (mm): a share of the part's largest extent.
pub fn glyph_len(s: &ForceScene) -> f64 {
    0.18 * (0..3).map(|a| (s.hi[a] - s.lo[a]) as f64).fold(0.0, f64::max)
}

/// A pressure's arrow, as a share of [`glyph_len`].
pub const PRESSURE_LEN: f64 = 0.6;
/// A torque's arc radius, as a share of [`glyph_len`].
pub const TORQUE_RADIUS: f64 = 0.08 / 0.18;
/// How far round a torque's arc goes (radians); its head shows which way it turns.
pub const TORQUE_SWEEP: f64 = 1.5 * std::f64::consts::PI;

/// The plane a torque's arc lies in: two unit vectors square to its axis (the hole's, else the
/// face's normal).
pub fn torque_frame(l: &ForceLoad) -> ([f64; 3], [f64; 3]) {
    let axis = l.axis.unwrap_or(l.normal);
    let o = if axis[0].abs() < 0.9 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let cross = |a: [f64; 3], b: [f64; 3]| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    let t = cross(axis, o);
    let tl = (t[0] * t[0] + t[1] * t[1] + t[2] * t[2]).sqrt().max(1e-12);
    let t = t.map(|v| v / tl);
    (t, cross(axis, t))
}

/// The colour key's two ends. The scale stops short of a concentrated corner so the rest of the
/// part reads: where the part goes past it, the key says so and how far.
fn force_key_ends(field: ForceField, top: f64, peak: f64) -> (String, String) {
    let unit = match field {
        ForceField::Displacement => "mm",
        _ => "MPa",
    };
    let past = peak > top * 1.005;
    let right = match past {
        true => format!("{top:.3}+ {unit}, largest {peak:.3}"),
        false => format!("{top:.3} {unit}"),
    };
    match field {
        ForceField::Safety => ("safety factor 4+".to_string(), "1 (fails)".to_string()),
        ForceField::Principal => (format!("-{top:.3}{} {unit}", if past { "+" } else { "" }), right),
        ForceField::VonMises | ForceField::Displacement => (format!("0.000 {unit}"), right),
    }
}

fn by_x(a: &DVec2, b: &DVec2) -> std::cmp::Ordering {
    a.x.total_cmp(&b.x)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::handles::FabShapeHandles;
    use crate::ui::shell::tests::PartTest;
    use a11y_tree::{ActionArg, ActionRequest, ActionResult, Actions as A};

    #[test]
    fn marking_menu_press_runs_only_the_drawn_slot() {
        let mut test = PartTest::new(|vm| {
            crate::tools::handles::script_mod(vm);
            super::script_mod(vm);
            let value = vm.eval(script! { use mod.prelude.fab.* use mod.widgets.* View{ flow: Overlay
                tool_overlay := FabToolOverlay{} shape_handles := FabShapeHandles{}
            } });
            WidgetRef::script_from_value(vm, value)
        });
        {
            let mut state = test.state.borrow_mut();
            state.ui.enter(Workspace::Design);
            state.ui.gizmo = GizmoMode::Shape;
            state.plate.preview = true;
            state.picks.list = Arc::new(vec![picks::PickView { id: "edge".into(), kind: "edge".into(), label: "Edge".into(),
                object: "body".into(), at: None, bounds: None, outline: Arc::default(), surface: None, tint: Vec::new() }]);
            state.picks.repeat = Some(picks::Repeat { command: "round".into(), value: 2., words: "Round 2 mm".into() });
        }
        test.draw();
        let overlay = test.root.widget(&test.cx, ids!(tool_overlay));
        let handles = test.root.widget(&test.cx, ids!(shape_handles));
        let open = |t: &mut PartTest| {
            let view = overlay.area().rect(&t.cx);
            let mut state = t.state.borrow_mut();
            handles.borrow_mut::<FabShapeHandles>().unwrap().open_menu_at(&mut t.cx, &mut state, overlay.area(), view.center(), view.center());
            let ring = state.picks.menu.as_mut().expect("one edge opens its ring");
            ring.items.iter_mut().find(|it| it.command == "chamfer").unwrap().disabled = true;
            ring.hot = Some(4);
        };
        open(&mut test);
        test.draw();
        let opening = handles.borrow::<FabShapeHandles>().unwrap().opening().expect("the drawn ring holds the viewport lock");
        assert_eq!(overlay.borrow::<FabToolOverlay>().unwrap().menu_shown.as_ref().and_then(|menu| menu.opening), Some(opening),
            "the overlay records the same-pane opening that owns its lock");
        let menu = test.named("Marking menu").id;
        let round = test.named("Round").id;
        let repeat = test.named("Repeat Round 2 mm").id;
        let disabled = test.named("Chamfer").id;
        for n in test.tree.children(menu) {
            assert_eq!(n.actions, if n.id == disabled { A::empty() } else { A::PRESS }, "only enabled pills offer PRESS: {}", n.name);
        }
        for node in [menu, test.named("Plate preview").id] {
            assert!(test.tree.node(node).unwrap().actions.is_empty(), "descriptive overlay parts advertise no actions");
            for verb in [A::PRESS, A::SELECT, A::TOGGLE] {
                assert_eq!(test.act(node, verb).0, ActionResult::Unsupported, "the overlay refuses {verb:?} on descriptive parts");
            }
        }
        let req = ActionRequest { req: 1, node: disabled, action: A::PRESS, arg: ActionArg::None };
        let disabled_result = overlay.borrow_mut::<FabToolOverlay>().unwrap().handle_action(&mut test.cx, &req,
            &mut Scope::with_data(&mut *test.state.borrow_mut()));
        assert_eq!(disabled_result, ActionResult::Disabled, "the owner itself refuses a disabled pill");
        assert!(test.state.borrow().picks.menu.is_some(), "disabled PRESS leaves the ring open");
        for verb in [A::SELECT, A::TOGGLE] {
            let (result, actions) = test.act(round, verb);
            assert!(result == ActionResult::Unsupported && actions.is_empty(), "the menu item refuses {verb:?} without activation");
        }
        let (result, actions) = test.act(round, A::PRESS);
        assert_eq!(result, ActionResult::Handled, "the requested enabled slot handles PRESS");
        let commands: Vec<_> = actions.iter().filter_map(|action| match action.downcast_ref() {
            Some(ShellAction::Command(cmd)) => Some(cmd.as_str()), _ => None,
        }).collect();
        assert_eq!(commands, ["round"], "the requested slot runs exactly once even with Insert Selector hot");
        assert!(test.state.borrow().picks.menu.is_none() && test.cx.sweep_lock_area().is_none(), "activation closes the ring and releases the lock");
        assert_eq!(test.act(round, A::PRESS).0, ActionResult::Unsupported, "a closed ring refuses the old slot");
        open(&mut test);
        assert_eq!(test.act(round, A::PRESS).0, ActionResult::Unsupported, "a replacement ring cannot receive PRESS before its first draw");
        test.draw();
        assert_eq!(test.named("Repeat Round 2 mm").id, repeat, "reopening with the same Repeat binding preserves its id");
        test.state.borrow_mut().picks.repeat.as_mut().unwrap().value = 2.0001;
        let (result, actions) = test.act(repeat, A::PRESS);
        assert!(result == ActionResult::Unsupported && actions.is_empty() && test.state.borrow().picks.menu.is_some(),
            "a changed exact Repeat value with the same words leaves the ring open and emits no command");
        assert_eq!(test.act(round, A::PRESS).0, ActionResult::Handled, "the fixed Round slot still closes the ring");
        open(&mut test);
        test.draw();
        let new_repeat = test.named("Repeat Round 2 mm").id;
        assert_ne!(new_repeat, repeat, "a different exact Repeat value gets a new id even with identical words");
        let (result, actions) = test.act(repeat, A::PRESS);
        assert_eq!(result, ActionResult::NoSuchNode, "the reopened ring has retired the old Repeat node");
        assert!(actions.is_empty() && test.state.borrow().picks.menu.is_some(), "pressing the old Repeat id runs nothing and leaves the ring open");
        let (result, actions) = test.act(new_repeat, A::PRESS);
        assert_eq!(result, ActionResult::Handled, "the new Repeat id activates the reopened binding");
        let commands: Vec<_> = actions.iter().filter_map(|action| match action.downcast_ref() {
            Some(ShellAction::Command(cmd)) => Some(cmd.as_str()), _ => None,
        }).collect();
        assert_eq!(commands, ["repeat last"], "the new Repeat pill runs its command exactly once");
    }
}
