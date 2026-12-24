//! Draws any picture of the core: flat scenes, scenes in space, grids, maps, scores and sound, each to be explored in
//! place. A drag pans or turns, a pinch or the wheel zooms, a double click goes back, a locator's drag is told to the host.

use crate::figure::{axis_ticks, image_corners, short, Figure, Panel, Solid, Texels, LABEL, TITLE};
use crate::land::{LAKES, LAND};
use makepad_explore_kit::pan_fling::{Fling, VelocityTracker};
use makepad_explore_kit::wheel_zoom::WHEEL_ZOOM_GAIN;
use makepad_maths_core::graphics::{Aspect, AudioGraphic, Color, Frame2, Gap, GeoGraphic, GeoNode, GeoPoint, Graphic, Graphic2D, Node2, Point2, Round, ScoreGraphic, Size as Length, Style};
use makepad_maths_core::syntax::typeset;
use makepad_maths_core::Expr;
use makepad_score_view::{build_pitched_score, BuildOptions, PitchedNote, ScoreView};
use makepad_widgets::makepad_draw::shader::draw_vector::DrawVector;
use makepad_widgets::makepad_draw::vector::{LineCap, LineJoin};
use makepad_widgets::makepad_latex_math::MathNode;
use makepad_widgets::math_view::MathView;
use makepad_widgets::*;
use std::sync::Arc;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    use mod.math.*
    use mod.shader.*
    use mod.draw
    use mod.geom

    mod.draw.MathsSurface = mod.std.set_type_default() do #(DrawSurface::script_shader(vm)){
        alpha_blend: false
        cull_mode: @None
        vertex_pos: vertex_position(vec4f)
        fb0: fragment_output(0, vec4f)
        draw_call: uniform_buffer(draw.DrawCallUniforms)
        draw_pass: uniform_buffer(draw.DrawPassUniforms)
        draw_list: uniform_buffer(draw.DrawListUniforms)
        geom: vertex_buffer(geom.IcoVertex, geom.IcoGeom)
        world: varying(vec3f)
        normal: varying(vec3f)
        tint: varying(vec3f)
        finish: varying(float)

        vertex: fn() {
            let at = vec3(self.geom.pos.x, self.geom.pos.y, self.geom.pos.z)
            self.world = at
            self.normal = self.geom.normal.xyz
            self.finish = self.geom.normal.w
            // A line on a surface comes a little closer along the line of sight: it moves nowhere on the screen, and never
            // sinks into its surface.
            let eye = (self.draw_pass.camera_inv * vec4(0.0, 0.0, 0.0, 1.0)).xyz
            let flat = (step(0.5, self.finish) * step(self.finish, 1.5) + step(self.finish, -1.5)) * 0.0016
            let near = at + (eye - at) * flat
            let p = vec4(near.x, near.y, near.z, 1.0)
            // Red, green and blue in one number.
            let c = self.geom.pos.w
            let b = floor(c / 65536.0)
            let g = floor((c - b * 65536.0) / 256.0)
            self.tint = vec3(c - b * 65536.0 - g * 256.0, g, b) / 255.0
            self.vertex_pos = self.draw_pass.camera_projection * (self.draw_pass.camera_view * p)
        }

        pixel: fn() {
            let p = self.world
            let eye = (self.draw_pass.camera_inv * vec4(0.0, 0.0, 0.0, 1.0)).xyz
            let v = normalize(eye - p)
            if self.finish > 3.5 && self.finish < 4.5 {
                if v.z < 0.0 { discard() }
                let pool = exp(-dot(p.xy, p.xy) * 2.6)
                return vec4(mix(self.ground.xyz, self.pool.xyz, pool), 1.0)
            }
            if self.finish > 1.5 && self.finish < 3.5 {
                if dot(self.normal, v) > 0.0 { discard() }
                if self.finish > 2.5 { return vec4(self.wall_line.xyz, 1.0) }
                let fade = clamp(0.5 + p.z, 0.0, 1.0)
                return vec4(mix(self.wall.xyz, self.ground.xyz, fade * 0.55), 1.0)
            }
            if self.finish > 0.5 && self.finish < 1.5 {
                return vec4(self.tint * self.line_shade, 1.0)
            }
            if self.finish < -1.5 {
                let alpha = -2.0 - self.finish
                return vec4(self.tint * self.line_shade * alpha, alpha)
            }
            let raw = normalize(self.normal)
            let facing = dot(raw, v)
            let n = raw * sign(facing + 0.000001)
            let nv = clamp(abs(facing), 0.0, 1.0)
            let l = normalize(self.light.xyz)
            let h = normalize(l + v)
            let r = 2.0 * dot(v, n) * n - v
            // A warm key over the reader's shoulder, a cool light from behind, the floor's glow from below.
            let key = max(dot(n, l), 0.0)
            let wrap = clamp(dot(n, l) * 0.5 + 0.5, 0.0, 1.0)
            let rim = pow(1.0 - nv, 3.0)
            let below = clamp(0.5 - 0.5 * n.z, 0.0, 1.0)
            let soft = smoothstep(0.72, 0.97, dot(r, l))
            let body = self.tint * (vec3(0.25, 0.27, 0.31) + vec3(0.62, 0.59, 0.54) * key + vec3(0.17, 0.18, 0.20) * wrap + vec3(0.05, 0.07, 0.10) * below)
            let shine = vec3(1.0, 0.95, 0.86) * (0.13 * soft + 0.34 * pow(max(dot(n, h), 0.0), 56.0))
            let edge = vec3(0.30, 0.52, 0.72) * rim * self.rim
            if self.finish > 4.5 {
                // Polished: the colour stays full in the shade, and the highlights take it on as a metal's do.
                let glow = self.tint * (0.50 + 0.42 * key + 0.16 * wrap)
                let gleam = mix(vec3(1.0, 1.0, 1.0), self.tint, 0.45) * (0.22 * soft + 0.62 * pow(max(dot(n, h), 0.0), 38.0))
                return vec4(min(glow + gleam + self.tint * rim * 0.35, vec3(1.0, 1.0, 1.0)), 1.0)
            }
            if self.finish < 0.0 {
                // Glass: its own colour, denser where it is seen from the side, and the light on it.
                let alpha = clamp(-self.finish + rim * 0.22, 0.0, 1.0)
                let gleam = shine * 0.7
                let glow = self.tint * (0.12 + 0.28 * rim) * (1.0 - alpha)
                return vec4(self.tint * (0.80 + 0.20 * wrap) * alpha + glow + gleam, clamp(alpha + gleam.x, 0.0, 1.0))
            }
            return vec4(body + shine + edge, 1.0)
        }
        fragment: fn(){ self.fb0 = self.pixel() }
    }
    // What is seen through: after all the rest, hidden by it but hiding nothing.
    mod.draw.MathsGlass = mod.draw.MathsSurface{alpha_blend: true depth_write: false}

    mod.widgets.FigureViewBase = #(FigureView::register_widget(vm))
    mod.widgets.FigureView = set_type_default() do mod.widgets.FigureViewBase{
        width: Fill
        height: Fit
        surface: mod.draw.MathsSurface{}
        glass: mod.draw.MathsGlass{}
        draw_image +: {
            image: texture_2d(float)
            pixel: fn(){
                let c = self.image.sample(self.pos)
                return vec4(c.xyz * c.w, c.w)
            }
        }
        // The scene is drawn at one and a half times the screen's resolution.
        draw_solid +: {
            image: texture_2d(float)
            pixel: fn(){
                let dx = dFdx(self.pos) * 0.25
                let dy = dFdy(self.pos) * 0.25
                let c = (self.image.sample(self.pos + dx + dy) + self.image.sample(self.pos + dx - dy) + self.image.sample(self.pos - dx + dy) + self.image.sample(self.pos - dx - dy)) * 0.25
                return vec4(c.xyz, 1.0)
            }
        }
        draw_text +: {text_style: theme.font_regular{font_size: 9}}
        draw_over_text +: {text_style: theme.font_regular{font_size: 9}}
        math: MathView{}
        score: ScoreView{width: Fill height: Fill fit: mod.widgets.ScoreFit.Content hide_labels: true dark: mod.maths.dark draw_bg +: {color: mod.maths.card}}
        ink: mod.maths.ink
        ink_dim: mod.maths.ink_dim
        ground: mod.maths.card
        line: mod.maths.grid
        chip: mod.maths.raised
        accent: mod.maths.cyan
        water: mod.maths.water
        land: mod.maths.land
        coast: mod.maths.coast
        surface +: {
            ground: mod.maths.card
            wall: mod.maths.wall
            wall_line: mod.maths.wall_line
            pool: mod.maths.pool
            rim: mod.maths.rim
            line_shade: mod.maths.line_shade
        }
        glass +: {
            rim: mod.maths.rim
            line_shade: mod.maths.line_shade
        }
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawSurface {
    #[deref]
    draw_vars: DrawVars,
    #[live]
    ground: Vec4f,
    #[live]
    wall: Vec4f,
    #[live]
    wall_line: Vec4f,
    #[live]
    pool: Vec4f,
    #[live]
    light: Vec4f,
    #[live]
    rim: f32,
    #[live]
    line_shade: f32,
}

impl DrawSurface {
    fn draw(&mut self, cx: &mut Cx2d, geometry: &Geometry, light: Vec3f) {
        self.light = vec4(light.x, light.y, light.z, 0.0);
        self.draw_vars.geometry_id = Some(geometry.geometry_id());
        if self.draw_vars.can_instance() {
            let area = cx.add_instance(&mut self.draw_vars);
            self.draw_vars.area = cx.update_area_refs(self.draw_vars.area, area);
        }
    }
}

#[derive(Clone, Debug, Default)]
pub enum FigureAction {
    #[default]
    None,
    /// A locator moved here; `done` when it was let go.
    Moved { name: Arc<str>, at: Point2, done: bool },
}

const FIELD_OF_VIEW: f32 = 30.0;

#[derive(Clone, Copy, Debug, PartialEq)]
struct Camera {
    yaw: f32,
    pitch: f32,
    /// How much closer than the distance that shows the whole box.
    zoom: f32,
    target: Vec3f,
    parallel: bool,
}

impl Camera {
    fn new(solid: &Solid) -> Camera {
        let [x, y, z] = solid.view_point;
        Camera { yaw: y.atan2(x), pitch: z.atan2(x.hypot(y)).clamp(-1.5, 1.5), zoom: 1.0, target: vec3(0.0, 0.0, 0.0), parallel: false }
    }

    fn forward(&self) -> Vec3f {
        vec3(self.yaw.cos() * self.pitch.cos(), self.yaw.sin() * self.pitch.cos(), self.pitch.sin())
    }

    /// To the right and up on the screen.
    fn across(&self) -> (Vec3f, Vec3f) {
        let side = vec3(-self.yaw.sin(), self.yaw.cos(), 0.0);
        (side, Vec3f::cross(self.forward(), side))
    }

    /// Half the height of the picture at the target that shows a box, whichever way it is turned.
    fn reach(&self, half: [f32; 3], aspect: f32) -> f32 {
        let tan = (FIELD_OF_VIEW.to_radians() * 0.5).tan();
        let (round, high) = (half[0].hypot(half[1]), half[2]);
        let (sin, cos) = (self.pitch.sin().abs(), self.pitch.cos());
        // How far away the corner that comes closest to the side is just inside, and the ones closest to the top and bottom.
        let wide = round * cos.hypot(1.0 / (tan * aspect)) + high * sin;
        let tall = (round * sin + high * cos) / tan + (round * cos - high * sin).abs();
        wide.max(tall) * tan
    }

    /// The view and the projection for a picture that is twice `reach` high at the target.
    fn matrices(&self, reach: f32, aspect: f32) -> (Mat4f, Mat4f) {
        let tan = (FIELD_OF_VIEW.to_radians() * 0.5).tan();
        let half = reach / self.zoom;
        let distance = if self.parallel { 12.0 } else { half / tan };
        let view = Mat4f::look_at(self.target + self.forward() * distance, self.target, vec3(0.0, 0.0, 1.0));
        let (near, far) = ((distance - 3.5).max(0.02), distance + 3.5);
        let projection = if self.parallel {
            let mut m = Mat4f::identity();
            m.v[0] = 1.0 / (half * aspect);
            m.v[5] = 1.0 / half;
            m.v[10] = 2.0 / (near - far);
            m.v[14] = (far + near) / (near - far);
            m
        } else {
            Mat4f::perspective(FIELD_OF_VIEW, aspect, near, far)
        };
        (view, projection)
    }
}

/// Where a point of the box is on the screen.
fn project(view: &Mat4f, projection: &Mat4f, rect: Rect, p: [f32; 3]) -> Option<Vec2d> {
    let clip = projection.transform_vec4(view.transform_vec4(vec4(p[0], p[1], p[2], 1.0)));
    if !(clip.w > 1e-5) {
        return None;
    }
    let (x, y) = ((clip.x / clip.w) as f64, (clip.y / clip.w) as f64);
    Some(dvec2(rect.pos.x + (x * 0.5 + 0.5) * rect.size.x, rect.pos.y + (0.5 - y * 0.5) * rect.size.y))
}

/// What a scene in space is drawn into and with.
struct Stage {
    pass: DrawPass,
    draw_list: DrawList,
    color: Texture,
    geometry: Geometry,
    glass: Geometry,
    /// The scene in the geometries, and the direction its glass was sorted for.
    shown: Option<Arc<Solid>>,
    sorted: Vec3f,
}

impl Stage {
    fn new(cx: &mut Cx) -> Stage {
        let pass = DrawPass::new(cx);
        let color = Texture::new_with_format(cx, TextureFormat::RenderBGRAu8 { size: TextureSize::Auto, initial: true });
        let depth = Texture::new_with_format(cx, TextureFormat::DepthD32 { size: TextureSize::Auto, initial: true });
        pass.set_depth_texture(cx, &depth, DrawPassClearDepth::ClearWith(1.0));
        pass.set_keep_camera_matrix(cx, true);
        Stage { draw_list: DrawList::new(cx), geometry: Geometry::new(cx), glass: Geometry::new(cx), pass, color, shown: None, sorted: vec3(0.0, 0.0, 0.0) }
    }
}

/// One picture of the figure: what the reader did with it, and what it is drawn with.
#[derive(Default)]
struct Pane {
    rect: Rect,
    /// The rectangle of the coordinates, inside the margins.
    plot: Rect,
    /// What the reader moved to, in places of the axes; `None`: all of it.
    view: Option<[[f64; 2]; 2]>,
    /// What `plot` showed when it was last drawn.
    shown: [[f64; 2]; 2],
    images: Vec<(Arc<Texels>, Texture)>,
    camera: Option<Camera>,
    stage: Option<Stage>,
    /// The switches of a scene in space.
    switches: [Rect; 2],
    turning: bool,
    /// The locators and where they are on the screen.
    handles: Vec<(Arc<str>, Vec2d)>,
}

#[derive(Clone, Debug, PartialEq)]
enum Drag {
    Pan(usize),
    Orbit(usize),
    Slide(usize),
    Locator(usize, Arc<str>, Vec2d),
}

/// A label waiting for the drawing below it to finish.
struct Mark {
    text: Expr,
    at: Vec2d,
    anchor: Point2,
    size: f64,
    color: Vec4f,
}

#[derive(Script, ScriptHook, Widget)]
pub struct FigureView {
    #[uid]
    uid: WidgetUid,
    #[source]
    source: ScriptObjectRef,
    #[walk]
    walk: Walk,
    #[redraw]
    #[area]
    #[rust]
    area: Area,
    #[live]
    surface: DrawSurface,
    #[live]
    glass: DrawSurface,
    #[live]
    draw_image: DrawQuad,
    #[live]
    draw_solid: DrawQuad,
    #[live]
    draw_vector: DrawVector,
    #[live]
    draw_over: DrawVector,
    #[live]
    draw_text: DrawText,
    #[live]
    draw_over_text: DrawText,
    #[live]
    math: MathView,
    #[live]
    score: ScoreView,
    #[live]
    ink: Vec4f,
    #[live]
    ink_dim: Vec4f,
    #[live]
    ground: Vec4f,
    #[live]
    line: Vec4f,
    #[live]
    chip: Vec4f,
    #[live]
    accent: Vec4f,
    #[live]
    water: Vec4f,
    #[live]
    land: Vec4f,
    #[live]
    coast: Vec4f,
    /// The wheel zooms at once, without a press first: for a figure that stands on a page of its own.
    #[live]
    alone: bool,
    /// Fills the height it is given instead of taking what suits the picture.
    #[live]
    fills: bool,
    #[rust]
    key: u64,
    #[rust]
    figure: Option<Arc<Figure>>,
    #[rust]
    panes: Vec<Pane>,
    #[rust]
    marks: Vec<Mark>,
    #[rust]
    drag: Option<Drag>,
    #[rust]
    last: Vec2d,
    #[rust]
    velocity: VelocityTracker,
    #[rust]
    fling: Option<(Drag, Fling)>,
    #[rust]
    hover: Option<Vec2d>,
    /// Where the figure was when it drew itself; what contains it may move it after that.
    #[rust]
    drawn: Vec2d,
    /// Pressed since the pointer came: the wheel is the figure's.
    #[rust]
    held: bool,
    #[rust]
    next_frame: NextFrame,
    #[rust]
    last_time: Option<f64>,
}

fn rgba(c: Color, opacity: f64) -> Vec4f {
    vec4(c.r as f32, c.g as f32, c.b as f32, (c.a * opacity) as f32)
}

fn inset(r: Rect, left: f64, top: f64, right: f64, bottom: f64) -> Rect {
    Rect { pos: dvec2(r.pos.x + left, r.pos.y + top), size: dvec2((r.size.x - left - right).max(1.0), (r.size.y - top - bottom).max(1.0)) }
}

/// Between places of the axes and the screen.
#[derive(Clone, Copy)]
struct Map {
    plot: Rect,
    view: [[f64; 2]; 2],
    scale: [makepad_maths_core::graphics::AxisScale; 2],
}

impl Map {
    fn to_screen(self, p: Point2) -> Vec2d {
        let [x, y] = self.view;
        let part = |v: f64, r: [f64; 2]| (v - r[0]) / (r[1] - r[0]);
        dvec2(self.plot.pos.x + part(self.scale[0].place(p[0]), x) * self.plot.size.x, self.plot.pos.y + (1.0 - part(self.scale[1].place(p[1]), y)) * self.plot.size.y)
    }

    fn to_plane(self, at: Vec2d) -> Point2 {
        let [x, y] = self.view;
        let part = [(at.x - self.plot.pos.x) / self.plot.size.x, 1.0 - (at.y - self.plot.pos.y) / self.plot.size.y];
        [self.scale[0].value(x[0] + part[0] * (x[1] - x[0])), self.scale[1].value(y[0] + part[1] * (y[1] - y[0]))]
    }

    /// Points per unit along each axis.
    fn unit(self) -> [f64; 2] {
        [self.plot.size.x / (self.view[0][1] - self.view[0][0]), self.plot.size.y / (self.view[1][1] - self.view[1][0])]
    }

    fn length(self, size: Length) -> f64 {
        match size {
            Length::Scaled(x) => x * self.plot.size.x,
            Length::Points(x) => x,
        }
    }
}

/// The parts of a line that lie in `r` or close to it: a pole's branch is a million points high.
fn clipped(points: impl Iterator<Item = Vec2d>, r: Rect) -> Vec<Vec<Vec2d>> {
    let (lo, hi) = (r.pos - dvec2(40.0, 40.0), r.pos + r.size + dvec2(40.0, 40.0));
    let mut out: Vec<Vec<Vec2d>> = Vec::new();
    let mut before: Option<Vec2d> = None;
    for p in points {
        if !(p.x.is_finite() && p.y.is_finite()) {
            before = None;
            continue;
        }
        if let Some(a) = before {
            let d = p - a;
            let (mut from, mut to) = (0.0f64, 1.0f64);
            for (a, d, lo, hi) in [(a.x, d.x, lo.x, hi.x), (a.y, d.y, lo.y, hi.y)] {
                if d == 0.0 {
                    if a < lo || a > hi {
                        to = -1.0;
                    }
                } else {
                    let (s, t) = ((lo - a) / d, (hi - a) / d);
                    from = from.max(s.min(t));
                    to = to.min(s.max(t));
                }
            }
            if from <= to {
                let (s, e) = (a + d * from, a + d * to);
                match out.last_mut() {
                    Some(run) if from == 0.0 && run.last() == Some(&s) => run.push(e),
                    _ => out.push(vec![s, e]),
                }
            }
        }
        before = Some(p);
    }
    out
}

/// Cuts a line into dashes: lengths of dash, gap, dash, ... in points.
fn dashed(run: &[Vec2d], pattern: &[f64]) -> Vec<Vec<Vec2d>> {
    if pattern.iter().sum::<f64>() < 1.0 {
        return vec![run.to_vec()];
    }
    let (mut out, mut dash) = (Vec::new(), vec![run[0]]);
    let (mut k, mut left) = (0, pattern[0]);
    for w in run.windows(2) {
        let (mut a, d) = (w[0], w[1] - w[0]);
        let mut rest = d.length();
        while rest > left {
            a = a + d * (left / d.length());
            rest -= left;
            dash.push(a);
            if k % 2 == 0 {
                out.push(std::mem::take(&mut dash));
            }
            dash = vec![a];
            k += 1;
            left = pattern[k % pattern.len()].max(0.01);
        }
        left -= rest;
        dash.push(w[1]);
    }
    if k % 2 == 0 && dash.len() > 1 {
        out.push(dash);
    }
    out
}

fn trace(dv: &mut DrawVector, points: impl IntoIterator<Item = Vec2d>) {
    for (i, p) in points.into_iter().enumerate() {
        if i == 0 { dv.move_to(p.x as f32, p.y as f32) } else { dv.line_to(p.x as f32, p.y as f32) }
    }
}

fn paint(dv: &mut DrawVector, c: Vec4f) {
    dv.set_color(c.x, c.y, c.z, c.w);
}

fn stroke(dv: &mut DrawVector, run: &[Vec2d], width: f64, color: Vec4f) {
    if run.len() < 2 {
        return;
    }
    paint(dv, color);
    trace(dv, run.iter().copied());
    dv.stroke_opts(width as f32, LineCap::Round, LineJoin::Round, 4.0, 1.0);
}

fn dot(dv: &mut DrawVector, at: Vec2d, r: f64, color: Vec4f) {
    paint(dv, color);
    dv.circle(at.x as f32, at.y as f32, r as f32);
    dv.fill();
}

fn ring(dv: &mut DrawVector, at: Vec2d, r: f64, width: f64, color: Vec4f) {
    paint(dv, color);
    dv.circle(at.x as f32, at.y as f32, r as f32);
    dv.stroke(width as f32);
}

/// The rim of a circle, an ellipse or an arc, as points.
fn rim(c: &Round) -> Vec<Point2> {
    let [from, to] = c.arc.unwrap_or([0.0, std::f64::consts::TAU]);
    let n = 96;
    (0..=n).map(|i| from + (to - from) * i as f64 / n as f64).map(|t| [c.center[0] + c.radii[0] * t.cos(), c.center[1] + c.radii[1] * t.sin()]).collect()
}

/// Everything of a flat scene but its images, its labels and its locators.
fn draw_scene(dv: &mut DrawVector, g: &Graphic2D, map: Map, ink: Vec4f, ground: Vec4f, marks: &mut Vec<Mark>, depth: usize) {
    g.walk(&mut |node, style| draw_node(dv, node, style, map, ink, ground, marks, depth));
}

#[allow(clippy::too_many_arguments)]
fn draw_node(dv: &mut DrawVector, node: &Node2, style: &Style, map: Map, ink: Vec4f, ground: Vec4f, marks: &mut Vec<Mark>, depth: usize) {
    let color = style.color.map_or(vec4(ink.x, ink.y, ink.z, ink.w * style.opacity as f32), |c| rgba(c, style.opacity));
    let face = style.face.map_or(color, |c| rgba(c, style.opacity));
    let width = map.length(style.thickness).max(0.6);
    let screen = |points: &[Point2]| points.iter().map(|p| map.to_screen(*p)).collect::<Vec<_>>();
    let line = |dv: &mut DrawVector, points: &[Point2], width: f64, color: Vec4f, dash: &[f64]| {
        for run in clipped(points.iter().map(|p| map.to_screen(*p)), map.plot) {
            if dash.is_empty() {
                stroke(dv, &run, width, color);
            } else {
                dashed(&run, dash).iter().for_each(|d| stroke(dv, d, width, color));
            }
        }
    };
    let dash: Vec<f64> = style.dash.iter().map(|d| d * map.plot.size.x).collect();
    let shape = |dv: &mut DrawVector, corners: Vec<Point2>| {
        if style.filled {
            paint(dv, face);
            trace(dv, screen(&corners));
            dv.close();
            dv.fill();
        }
        if let Some(edge) = style.edge {
            let closed: Vec<Point2> = corners.iter().chain(corners.first()).copied().collect();
            line(dv, &closed, width, rgba(edge, style.opacity.sqrt()), &dash);
        }
    };
    match node {
        Node2::Points(points) => {
            let r = map.length(style.point_size) / 2.0;
            screen(points).into_iter().for_each(|p| dot(dv, p, r.max(1.0), color));
        }
        Node2::Line(points) => line(dv, points, width, color, &dash),
        Node2::Polygon(points) => shape(dv, points.clone()),
        Node2::Bezier(points) => {
            let p = screen(points);
            let Some(first) = p.first() else { return };
            paint(dv, color);
            dv.move_to(first.x as f32, first.y as f32);
            for c in p[1..].chunks_exact(3) {
                dv.bezier_to(c[0].x as f32, c[0].y as f32, c[1].x as f32, c[1].y as f32, c[2].x as f32, c[2].y as f32);
            }
            dv.stroke_opts(width as f32, LineCap::Round, LineJoin::Round, 4.0, 1.0);
        }
        Node2::Arrow(points) => {
            let p = screen(points);
            let [.., from, tip] = p[..] else { return };
            let d = tip - from;
            let size = d.length();
            if size < 0.5 {
                return;
            }
            let along = d * (1.0 / size);
            let head = (4.0 + 2.4 * width).min(size * 0.55);
            let (neck, side) = (tip - along * head, dvec2(-along.y, along.x) * (head * 0.42));
            let mut shaft = p.clone();
            *shaft.last_mut().unwrap() = neck;
            stroke(dv, &shaft, width, color);
            paint(dv, color);
            trace(dv, [tip, neck + side, neck - side]);
            dv.close();
            dv.fill();
        }
        Node2::Circle(c) => line(dv, &rim(c), width, color, &dash),
        Node2::Disk(c) => {
            let mut points = rim(c);
            if c.arc.is_some() {
                points.push(c.center);
            }
            shape(dv, points);
        }
        Node2::Rectangle { min, max } => shape(dv, vec![*min, [max[0], min[1]], *max, [min[0], max[1]]]),
        Node2::Text(label) => marks.push(Mark { text: label.content.clone(), at: map.to_screen(label.at), anchor: label.anchor, size: style.font_size * 0.8, color }),
        Node2::Curve(run) => {
            // A soft glow lifts a thin line off the paper.
            let glow = vec4(color.x, color.y, color.z, color.w * 0.13);
            for seg in &run.segs {
                line(dv, &seg.points, width * 3.6, glow, &[]);
            }
            for seg in &run.segs {
                line(dv, &seg.points, width, color, &dash);
            }
            for gap in &run.gaps {
                match gap {
                    Gap::Hole { at } => {
                        let at = map.to_screen(*at);
                        dot(dv, at, 5.0, ground);
                        ring(dv, at, 4.6, 2.0, color);
                    }
                    Gap::Filled { at } => dot(dv, map.to_screen(*at), 4.6, color),
                    Gap::Pole { x } => {
                        let at = map.to_screen([*x, 1.0]).x;
                        let wall = [dvec2(at, map.plot.pos.y), dvec2(at, map.plot.pos.y + map.plot.size.y)];
                        let faint = vec4(color.x, color.y, color.z, color.w * 0.55);
                        dashed(&wall, &[6.0, 5.0]).iter().for_each(|d| stroke(dv, d, 1.2, faint));
                    }
                    Gap::Jump { .. } => {}
                }
            }
        }
        Node2::Inset { graphic, at, size } => {
            let Graphic::D2(inner) = &**graphic else { return };
            if depth > 3 {
                return;
            }
            let view = inner.view();
            let size = size.unwrap_or_else(|| {
                let w = 0.25 * (map.view[0][1] - map.view[0][0]);
                [w, w * (view[1][1] - view[1][0]) / (view[0][1] - view[0][0])]
            });
            let (a, b) = (map.to_screen([at[0] - size[0] / 2.0, at[1] + size[1] / 2.0]), map.to_screen([at[0] + size[0] / 2.0, at[1] - size[1] / 2.0]));
            draw_scene(dv, inner, Map { plot: Rect { pos: a, size: b - a }, view, scale: Default::default() }, ink, ground, marks, depth + 1);
        }
        // Images and locators are drawn by the view, below and above all this.
        _ => {}
    }
}

/// Where a place lies on the map: true to scale at the latitude of the Mediterranean.
fn geo_place(p: GeoPoint) -> Point2 {
    [p.longitude * GEO_SQUEEZE, p.latitude]
}
const GEO_SQUEEZE: f64 = 0.7934;

/// The shortest way from `a` to `b`, in pieces that stop at the edge of the map.
fn great_circle(a: GeoPoint, b: GeoPoint) -> Vec<Vec<GeoPoint>> {
    let ball = |p: GeoPoint| {
        let (lat, lon) = (p.latitude.to_radians(), p.longitude.to_radians());
        [lat.cos() * lon.cos(), lat.cos() * lon.sin(), lat.sin()]
    };
    let (u, v) = (ball(a), ball(b));
    let angle = u.iter().zip(v).map(|(x, y)| x * y).sum::<f64>().clamp(-1.0, 1.0).acos();
    if angle < 1e-9 {
        return Vec::new();
    }
    let n = ((angle.to_degrees()) as usize).clamp(8, 180);
    let mut out: Vec<Vec<GeoPoint>> = vec![Vec::new()];
    for i in 0..=n {
        let t = i as f64 / n as f64;
        let (s, e) = (((1.0 - t) * angle).sin() / angle.sin(), (t * angle).sin() / angle.sin());
        let p: [f64; 3] = std::array::from_fn(|k| s * u[k] + e * v[k]);
        let p = GeoPoint { latitude: p[2].atan2(p[0].hypot(p[1])).to_degrees(), longitude: p[1].atan2(p[0]).to_degrees() };
        let run = out.last_mut().unwrap();
        match run.last().copied() {
            Some(q) if (q.longitude - p.longitude).abs() > 180.0 => {
                // Over the edge: end one piece there and start the next on the other side.
                let side = 180f64.copysign(q.longitude);
                let far = p.longitude + 2.0 * side;
                let latitude = q.latitude + (p.latitude - q.latitude) * (side - q.longitude) / (far - q.longitude);
                run.push(GeoPoint { latitude, longitude: side });
                out.push(vec![GeoPoint { latitude, longitude: -side }, p]);
            }
            _ => run.push(p),
        }
    }
    out
}

impl FigureView {
    /// Shows `figure`. `key` names what it is a picture of: while that stays, so does the reader's view of it.
    pub fn set_figure(&mut self, cx: &mut Cx, key: u64, figure: &Arc<Figure>) {
        if self.key == key && self.figure.as_ref().is_some_and(|f| Arc::ptr_eq(f, figure)) {
            return;
        }
        let same = self.key == key && self.figure.as_ref().is_some_and(|f| {
            f.panels.len() == figure.panels.len() && f.panels.iter().zip(&figure.panels).all(|(a, b)| std::mem::discriminant(a) == std::mem::discriminant(b))
        });
        if !same {
            self.panes.clear();
            self.drag = None;
            self.fling = None;
        }
        self.panes.resize_with(figure.panels.len(), Pane::default);
        self.key = key;
        for panel in &figure.panels {
            if let Panel::Score(g) = panel {
                if let Graphic::Score(s) = &**g {
                    self.set_score(cx, s);
                }
            }
        }
        self.figure = Some(figure.clone());
        self.area.redraw(cx);
    }

    fn set_score(&mut self, cx: &mut Cx, s: &ScoreGraphic) {
        let end = s.notes.iter().map(|n| n.start + n.beats).fold(1.0, f64::max);
        let notes: Vec<PitchedNote> = s.notes.iter().flat_map(|n| {
            n.pitches.iter().map(|p| PitchedNote { onset_beats: n.start, duration_beats: n.beats, midi: (60 + p).clamp(0, 127) as u8, velocity: n.loudness as f32 })
        }).collect();
        let options = BuildOptions { bars: (end / 4.0).ceil() as u32, bpm: Some(s.tempo), ..Default::default() };
        self.score.set_score(cx, build_pitched_score(&notes, &options));
    }

    /// Draws a label with the point `anchor` of its box at `at`; a string is text, anything else a formula.
    fn draw_mark(&mut self, cx: &mut Cx2d, scope: &mut Scope, m: &Mark) {
        if let Expr::Str(text) = &m.text {
            self.draw_text.color = m.color;
            self.draw_text.text_style.font_size = m.size as f32;
            let size = self.draw_text.layout(cx, 0.0, 0.0, None, false, Align::default(), text).size_in_lpxs;
            let at = m.at - dvec2(size.width as f64 * (m.anchor[0] + 1.0) / 2.0, size.height as f64 * (1.0 - m.anchor[1]) / 2.0);
            self.draw_text.draw_abs(cx, at, text);
            return;
        }
        self.math.color = m.color;
        self.math.font_size = m.size;
        self.math.set_math_node(cx, MathNode::Group(typeset::expr(&m.text)), false);
        let part = dvec2((m.anchor[0] + 1.0) / 2.0, (1.0 - m.anchor[1]) / 2.0);
        let room = dvec2(900.0, 300.0);
        let walk = Walk { abs_pos: Some(dvec2(m.at.x - room.x * part.x, m.at.y - room.y * part.y)), width: Size::Fixed(room.x), height: Size::Fixed(room.y), ..Walk::default() };
        cx.begin_turtle(walk, Layout { align: Align { x: part.x, y: part.y }, clip_x: false, clip_y: false, ..Layout::default() });
        let _ = self.math.draw_walk(cx, scope, Walk::fit());
        cx.end_turtle();
    }

    fn draw_images(&mut self, cx: &mut Cx2d, i: usize, images: &[Arc<Texels>], places: &[Rect]) {
        let pane = &mut self.panes[i];
        pane.images.truncate(images.len());
        for (k, (texels, rect)) in images.iter().zip(places).enumerate() {
            let data = || texels.bgra.clone();
            match pane.images.get_mut(k) {
                Some((shown, _)) if Arc::ptr_eq(shown, texels) => {}
                Some((shown, texture)) if (shown.width, shown.height) == (texels.width, texels.height) => {
                    texture.set_data_u32(cx, texels.width, texels.height, data());
                    *shown = texels.clone();
                }
                old => {
                    let format = TextureFormat::VecBGRAu8_32 { width: texels.width, height: texels.height, data: Some(data()), updated: TextureUpdated::Full };
                    let new = (texels.clone(), Texture::new_with_format(cx, format));
                    match old {
                        Some(old) => *old = new,
                        None => pane.images.push(new),
                    }
                }
            }
            self.draw_image.draw_vars.set_texture(0, &pane.images[k].1);
            cx.begin_turtle(abs_walk(pane.plot), Layout::default());
            self.draw_image.draw_abs(cx, *rect);
            cx.end_turtle();
        }
    }

    /// Lays out a flat picture and draws its images, then its lines; labels wait in `marks`.
    fn draw_flat(&mut self, cx: &mut Cx2d, i: usize, g: &Graphic2D, images: &[Arc<Texels>]) {
        let f = &g.frame;
        let framed = f.axes || f.frame || f.grid;
        let top = if f.title.is_some() { TITLE } else { 12.0 };
        let rect = self.panes[i].rect;
        let mut plot = if framed { framed_plot(rect, top, f) } else { inset(rect, 10.0, top, 10.0, 10.0) };
        let scale = [f.x.scale, f.y.scale];
        let ranges = g.view();
        let whole: [[f64; 2]; 2] = std::array::from_fn(|k| ranges[k].map(|x| scale[k].place(x)));
        if f.aspect == Aspect::Equal {
            let ratio = (whole[1][1] - whole[1][0]) / (whole[0][1] - whole[0][0]);
            let size = if plot.size.x * ratio > plot.size.y { dvec2(plot.size.y / ratio, plot.size.y) } else { dvec2(plot.size.x, plot.size.x * ratio) };
            plot = Rect { pos: plot.pos + (plot.size - size) * 0.5, size };
        }
        let view = self.panes[i].view.unwrap_or(whole);
        let map = Map { plot, view, scale };
        (self.panes[i].plot, self.panes[i].shown) = (plot, view);

        let mut places = Vec::new();
        g.walk(&mut |node, _| if let Some([min, max]) = image_corners(node) {
            let (a, b) = (map.to_screen([min[0], max[1]]), map.to_screen([max[0], min[1]]));
            places.push(Rect { pos: a, size: b - a });
        });
        self.draw_images(cx, i, images, &places);

        self.draw_vector.begin();
        if framed {
            self.draw_axes(f, map, !images.is_empty());
        }
        // Anything beyond the frame is cut off, but not the labels.
        self.draw_vector.end(cx);
        cx.begin_turtle(abs_walk(plot), Layout::default());
        self.draw_vector.begin();
        draw_scene(&mut self.draw_vector, g, map, self.ink, self.ground, &mut self.marks, 0);
        self.draw_vector.end(cx);
        cx.end_turtle();

        if let Some(title) = &f.title {
            self.marks.push(Mark { text: title.clone(), at: dvec2(plot.pos.x + plot.size.x / 2.0, rect.pos.y + 15.0), anchor: [0.0, 0.0], size: 10.5, color: self.ink });
        }
        let mut colors = Vec::new();
        g.walk(&mut |node, style| if matches!(node, Node2::Curve(_)) { colors.push(style.color.map_or(self.ink, |c| rgba(c, 1.0))) });
        for (k, (name, color)) in f.legend.iter().zip(colors).enumerate() {
            let at = dvec2(plot.pos.x + plot.size.x - 10.0, plot.pos.y + 14.0 + 20.0 * k as f64);
            self.marks.push(Mark { text: name.clone(), at, anchor: [1.0, 0.0], size: 9.5, color });
        }
        self.panes[i].handles = g.locators().into_iter().filter_map(|l| Some((l.name?, map.to_screen(l.at)))).collect();
    }

    fn draw_axes(&mut self, f: &Frame2, map: Map, image: bool) {
        let Map { plot, view, scale } = map;
        let (right, bottom) = (plot.pos.x + plot.size.x, plot.pos.y + plot.size.y);
        let values: [[f64; 2]; 2] = std::array::from_fn(|k| view[k].map(|x| scale[k].value(x)));
        let xs = axis_ticks(&f.x, values[0], (plot.size.x / 80.0).max(2.0) as usize);
        let ys = axis_ticks(&f.y, values[1], (plot.size.y / 36.0).max(3.0) as usize);
        let (dim, line) = (self.ink_dim, self.line);
        for (x, text) in xs {
            let at = map.to_screen([x, values[1][0]]).x;
            if !image {
                stroke(&mut self.draw_vector, &[dvec2(at, plot.pos.y), dvec2(at, bottom)], 1.0, if f.grid || f.axes { line } else { vec4(0.0, 0.0, 0.0, 0.0) });
            }
            stroke(&mut self.draw_vector, &[dvec2(at, bottom), dvec2(at, bottom + 4.0)], 1.0, dim);
            self.marks.push(Mark { text, at: dvec2(at, bottom + 14.0), anchor: [0.0, 0.0], size: 9.0, color: dim });
        }
        for (y, text) in ys {
            let at = map.to_screen([values[0][0], y]).y;
            if !image {
                stroke(&mut self.draw_vector, &[dvec2(plot.pos.x, at), dvec2(right, at)], 1.0, if f.grid || f.axes { line } else { vec4(0.0, 0.0, 0.0, 0.0) });
            }
            stroke(&mut self.draw_vector, &[dvec2(plot.pos.x - 4.0, at), dvec2(plot.pos.x, at)], 1.0, dim);
            self.marks.push(Mark { text, at: dvec2(plot.pos.x - 8.0, at), anchor: [1.0, 0.0], size: 9.0, color: dim });
        }
        let axis = vec4(dim.x, dim.y, dim.z, dim.w * 0.8);
        if f.axes {
            let zero = map.to_screen([0.0, 0.0]);
            if scale[1].place(0.0) > view[1][0] && view[1][1] > 0.0 && scale[1].place(0.0).is_finite() {
                stroke(&mut self.draw_vector, &[dvec2(plot.pos.x, zero.y), dvec2(right, zero.y)], 1.2, axis);
            }
            if scale[0].place(0.0) > view[0][0] && view[0][1] > 0.0 && scale[0].place(0.0).is_finite() {
                stroke(&mut self.draw_vector, &[dvec2(zero.x, plot.pos.y), dvec2(zero.x, bottom)], 1.2, axis);
            }
        }
        paint(&mut self.draw_vector, if image || f.frame { dim } else { line });
        self.draw_vector.rect(plot.pos.x as f32, plot.pos.y as f32, plot.size.x as f32, plot.size.y as f32);
        self.draw_vector.stroke(1.0);
        let label = |e: &Option<Expr>, at: Vec2d, anchor: Point2| e.clone().map(|text| Mark { text, at, anchor, size: 10.0, color: self.ink_dim });
        self.marks.extend(label(&f.x.label, dvec2(plot.pos.x + plot.size.x / 2.0, bottom + 32.0), [0.0, 0.0]));
        self.marks.extend(label(&f.y.label, dvec2(plot.pos.x, plot.pos.y - 11.0), [-1.0, 0.0]));
    }

    fn draw_solid_panel(&mut self, cx: &mut Cx2d, i: usize, solid: &Arc<Solid>) {
        let pane = &mut self.panes[i];
        let rect = inset(pane.rect, 1.0, 1.0, 1.0, 1.0);
        pane.plot = rect;
        let camera = *pane.camera.get_or_insert_with(|| Camera::new(solid));
        let stage = pane.stage.get_or_insert_with(|| Stage::new(cx));
        if !stage.shown.as_ref().is_some_and(|s| Arc::ptr_eq(s, solid)) {
            stage.geometry.update(cx, solid.opaque.indices.clone(), solid.opaque.vertices.clone());
            stage.shown = Some(solid.clone());
            stage.sorted = vec3(0.0, 0.0, 0.0);
        }
        let eye = camera.forward();
        if !solid.glass.indices.is_empty() && stage.sorted != eye {
            stage.glass.update(cx, solid.glass.from_behind([eye.x, eye.y, eye.z]), solid.glass.vertices.clone());
            stage.sorted = eye;
        }
        let aspect = (rect.size.x / rect.size.y) as f32;
        let [a, b, c] = solid.half;
        // Room for the numbers beside the box; a scene without one rarely reaches its corners.
        let reach = camera.reach(solid.half, aspect) * if solid.boxed { 1.14 } else { 0.94 };
        let (view, projection) = camera.matrices(reach, aspect);
        let (side, up) = camera.across();
        let light = camera.forward() * 0.62 + side * -0.48 + up * 0.66;
        let ground = self.ground;
        stage.pass.set_color_texture(cx, &stage.color, DrawPassClearColor::ClearWith(vec4(ground.x, ground.y, ground.z, 1.0)));
        stage.pass.set_size(cx, rect.size);
        stage.pass.set_camera(cx, view, projection);
        cx.make_child_pass(&stage.pass);
        let sharp = cx.current_dpi_factor() * 1.5;
        cx.begin_pass(&stage.pass, Some(sharp));
        stage.draw_list.begin_always(cx);
        self.surface.draw(cx, &stage.geometry, light);
        if !solid.glass.indices.is_empty() {
            self.glass.draw(cx, &stage.glass, light);
        }
        stage.draw_list.end(cx);
        cx.end_pass(&stage.pass);
        self.draw_solid.draw_vars.set_texture(0, &stage.color);
        self.draw_solid.draw_abs(cx, rect);
        let shown = self.draw_solid.area();
        cx.set_pass_area(&stage.pass, shown);

        let at = |p: [f32; 3]| project(&view, &projection, rect, p);
        let (dim, ink) = (self.ink_dim, self.ink);
        // The numbers stand along the edges of the box that lie in front of nothing.
        let near = [eye.x, eye.y, eye.z].map(|x| if x >= 0.0 { 1.0f32 } else { -1.0 });
        let floor = -near[2] * c;
        // Of the two upright edges beside the reader the one on the left.
        let edges = [[-near[0] * a, near[1] * b], [near[0] * a, -near[1] * b]];
        let left = edges.into_iter().min_by(|p, q| (p[0] * side.x + p[1] * side.y).total_cmp(&(q[0] * side.x + q[1] * side.y))).unwrap_or(edges[0]);
        let center = at([0.0, 0.0, 0.0]).unwrap_or(rect.pos + rect.size * 0.5);
        let mut taken: Vec<(Vec2d, Vec2d)> = Vec::new();
        for axis in 0..3 {
            let place = |t: f32| match axis {
                0 => [t, near[1] * b, floor],
                1 => [near[0] * a, t, floor],
                _ => [left[0], left[1], t],
            };
            let away = |p: Vec2d, d: f64| {
                let mut out = p - center;
                if axis == 2 {
                    out = dvec2(-1.0, 0.0);
                }
                p + out * (d / out.length().max(1.0))
            };
            for (t, text) in &solid.ticks[axis] {
                let Some(p) = at(place(*t)).map(|p| away(p, 15.0)) else { continue };
                // Where edges meet or run away from the reader, the first number keeps its place.
                let half = dvec2(2.9 * text.to_string().trim_matches('"').chars().count() as f64 + 2.0, 6.5);
                if taken.iter().all(|(q, other)| (p.x - q.x).abs() > half.x + other.x || (p.y - q.y).abs() > half.y + other.y) {
                    taken.push((p, half));
                    self.marks.push(Mark { text: text.clone(), at: p, anchor: [0.0, 0.0], size: 8.5, color: dim });
                }
            }
            if let (Some(label), Some(p)) = (&solid.axis_labels[axis], at(place(0.0))) {
                self.marks.push(Mark { text: label.clone(), at: away(p, 34.0), anchor: [0.0, 0.0], size: 10.0, color: ink });
            }
        }
        for (p, label) in &solid.labels {
            if let Some(at) = at(*p) {
                self.marks.push(Mark { text: label.content.clone(), at, anchor: label.anchor, size: 10.0, color: ink });
            }
        }
        if let Some(title) = &solid.title {
            self.marks.push(Mark { text: title.clone(), at: dvec2(rect.pos.x + rect.size.x / 2.0, rect.pos.y + 15.0), anchor: [0.0, 0.0], size: 10.5, color: ink });
        }

        let row = dvec2(rect.pos.x + 10.0, rect.pos.y + rect.size.y - 32.0);
        self.panes[i].switches = [Rect { pos: row, size: dvec2(26.0, 22.0) }, Rect { pos: row + dvec2(32.0, 0.0), size: dvec2(74.0, 22.0) }];
    }

    fn draw_geo(&mut self, cx: &mut Cx2d, i: usize, g: &GeoGraphic) {
        let top = if g.title.is_some() { 30.0 } else { 1.0 };
        let rect = inset(self.panes[i].rect, 1.0, top, 1.0, 1.0);
        let corners = g.range.unwrap_or([GeoPoint { latitude: -58.0, longitude: -180.0 }, GeoPoint { latitude: 80.0, longitude: 180.0 }]).map(geo_place);
        let whole = [[corners[0][0], corners[1][0]], [corners[0][1], corners[1][1]]];
        let view = self.panes[i].view.unwrap_or_else(|| {
            // The map fills the panel, keeping its proportions.
            let (w, h) = (whole[0][1] - whole[0][0], whole[1][1] - whole[1][0]);
            let (cx, cy) = ((whole[0][0] + whole[0][1]) / 2.0, (whole[1][0] + whole[1][1]) / 2.0);
            let per = (w / rect.size.x).max(h / rect.size.y);
            [[cx - per * rect.size.x / 2.0, cx + per * rect.size.x / 2.0], [cy - per * rect.size.y / 2.0, cy + per * rect.size.y / 2.0]]
        });
        (self.panes[i].plot, self.panes[i].shown) = (rect, view);
        let map = Map { plot: rect, view, scale: Default::default() };
        let at = |lon: f64, lat: f64| map.to_screen([lon * GEO_SQUEEZE, lat]);

        cx.begin_turtle(abs_walk(rect), Layout::default());
        self.draw_vector.begin();
        let dv = &mut self.draw_vector;
        paint(dv, self.water);
        dv.rect(rect.pos.x as f32, rect.pos.y as f32, rect.size.x as f32, rect.size.y as f32);
        dv.fill();
        for (shapes, face) in [(LAND, self.land), (LAKES, self.water)] {
            for shape in shapes {
                let points: Vec<Vec2d> = shape.iter().map(|(lon, lat)| at(f64::from(*lon), f64::from(*lat))).collect();
                paint(dv, face);
                trace(dv, points.iter().copied());
                dv.close();
                dv.fill();
                paint(dv, self.coast);
                trace(dv, points);
                dv.close();
                dv.stroke_opts(1.1, LineCap::Round, LineJoin::Round, 4.0, 1.0);
            }
        }
        let grid = vec4(self.ink_dim.x, self.ink_dim.y, self.ink_dim.z, 0.16);
        for lon in (-180..=180).step_by(30) {
            stroke(dv, &[at(f64::from(lon), -90.0), at(f64::from(lon), 90.0)], if lon == 0 { 1.3 } else { 0.8 }, grid);
        }
        for lat in (-60..=60).step_by(30) {
            stroke(dv, &[at(-180.0, f64::from(lat)), at(180.0, f64::from(lat))], if lat == 0 { 1.3 } else { 0.8 }, grid);
        }
        let style = Style { thickness: Length::Points(2.0), ..Style::default() };
        draw_geo_nodes(dv, &g.nodes, style, map, (self.accent, self.ink), &mut self.marks);
        self.draw_vector.end(cx);
        cx.end_turtle();
        if let Some(title) = &g.title {
            self.marks.push(Mark { text: title.clone(), at: dvec2(rect.pos.x + rect.size.x / 2.0, rect.pos.y - 15.0), anchor: [0.0, 0.0], size: 10.5, color: self.ink });
        }
    }

    fn draw_audio(&mut self, cx: &mut Cx2d, i: usize, a: &AudioGraphic, image: Option<&Arc<Texels>>) {
        let mut frame = Frame2 { axes: image.is_none(), ..Default::default() };
        frame.x.label = Some(Expr::string("seconds"));
        frame.y.label = image.map(|_| Expr::string("kHz"));
        let plot = framed_plot(self.panes[i].rect, 12.0, &frame);
        let seconds = a.channels.iter().map(|c| c.len()).max().unwrap_or(0) as f64 / a.rate.max(1e-9);
        let whole = [[0.0, seconds.max(1e-9)], if image.is_some() { [0.0, a.rate / 2000.0] } else { [-1.0, 1.0] }];
        let view = self.panes[i].view.unwrap_or(whole);
        (self.panes[i].plot, self.panes[i].shown) = (plot, view);
        let map = Map { plot, view, scale: Default::default() };
        if let Some(image) = image {
            let (from, to) = (map.to_screen([whole[0][0], whole[1][1]]), map.to_screen([whole[0][1], whole[1][0]]));
            self.draw_images(cx, i, &[image.clone()], &[Rect { pos: from, size: to - from }]);
        }
        self.draw_vector.begin();
        self.draw_axes(&frame, map, image.is_some());
        self.draw_vector.end(cx);
        if image.is_some() {
            return;
        }
        cx.begin_turtle(abs_walk(plot), Layout::default());
        self.draw_vector.begin();
        let columns = plot.size.x as usize;
        for (k, channel) in a.channels.iter().enumerate() {
            let c = if k == 0 { self.accent } else { rgba(Color::of_series(k), 1.0) };
            // The highest and lowest sample behind every column, and how strong they are on average.
            let mut reach: Vec<(Vec2d, Vec2d, f64)> = Vec::with_capacity(columns);
            for x in 0..columns {
                let time = |x: usize| view[0][0] + (view[0][1] - view[0][0]) * x as f64 / columns as f64;
                let from = ((time(x) * a.rate).max(0.0) as usize).min(channel.len());
                let to = ((time(x + 1) * a.rate).max(0.0).ceil() as usize).clamp(from, channel.len());
                let some = &channel[from..to];
                if some.is_empty() {
                    continue;
                }
                let (lo, hi) = some.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), y| (lo.min(*y), hi.max(*y)));
                let mean = (some.iter().map(|y| y * y).sum::<f64>() / some.len() as f64).sqrt();
                let at = |y: f64| dvec2(plot.pos.x + x as f64 + 0.5, map.to_screen([0.0, y]).y);
                reach.push((at(hi), at(lo), at(mean).y));
            }
            let zero = map.to_screen([0.0, 0.0]).y;
            for (rows, alpha) in [(reach.iter().map(|r| (r.0, r.1)).collect::<Vec<_>>(), 0.42), (reach.iter().map(|r| (dvec2(r.0.x, r.2), dvec2(r.0.x, 2.0 * zero - r.2))).collect(), 0.95)] {
                if rows.is_empty() {
                    continue;
                }
                paint(&mut self.draw_vector, vec4(c.x, c.y, c.z, alpha));
                trace(&mut self.draw_vector, rows.iter().map(|r| r.0 - dvec2(0.0, 0.5)).chain(rows.iter().rev().map(|r| r.1 + dvec2(0.0, 0.5))));
                self.draw_vector.close();
                self.draw_vector.fill();
            }
        }
        self.draw_vector.end(cx);
        cx.end_turtle();
    }

    /// What follows the pointer: the crosshair with its numbers, the locators, a scene's switches.
    fn draw_over_all(&mut self, cx: &mut Cx2d, figure: &Figure) {
        self.draw_over.begin();
        let mut texts: Vec<(String, Vec2d, Vec4f)> = Vec::new();
        for (i, panel) in figure.panels.iter().enumerate() {
            let pane = &self.panes[i];
            let (plot, view) = (pane.plot, pane.shown);
            let over = self.hover.filter(|h| plot.contains(*h) && !matches!(self.drag, Some(Drag::Pan(_) | Drag::Orbit(_) | Drag::Slide(_))));
            let mut readout = None;
            match panel {
                Panel::Flat(g, _) => {
                    let Graphic::D2(g) = &**g else { continue };
                    let map = Map { plot, view, scale: [g.frame.x.scale, g.frame.y.scale] };
                    let framed = g.frame.axes || g.frame.frame || g.frame.grid;
                    if let Some(h) = over.filter(|_| framed) {
                        let at = map.to_plane(h);
                        let mut text = format!("{}, {}", short(at[0]), short(at[1]));
                        let faint = vec4(self.ink.x, self.ink.y, self.ink.z, 0.35);
                        let nearest = nearest_point(g, map, h);
                        let cross = nearest.map_or(h, |(p, _)| map.to_screen(p));
                        for line in [[dvec2(plot.pos.x, cross.y), dvec2(plot.pos.x + plot.size.x, cross.y)], [dvec2(cross.x, plot.pos.y), dvec2(cross.x, plot.pos.y + plot.size.y)]] {
                            dashed(&line, &[4.0, 4.0]).iter().for_each(|d| stroke(&mut self.draw_over, d, 1.0, faint));
                        }
                        if let Some((p, color)) = nearest {
                            let color = color.map_or(self.ink, |c| rgba(c, 1.0));
                            dot(&mut self.draw_over, cross, 5.5, self.ground);
                            dot(&mut self.draw_over, cross, 4.0, color);
                            text = format!("{}, {}", short(p[0]), short(p[1]));
                        } else if let Some(v) = value_under(g, at) {
                            text = format!("{text}: {}", short(v));
                        }
                        readout = Some(text);
                    }
                    for (name, at) in &pane.handles {
                        let grown = match &self.drag {
                            Some(Drag::Locator(k, n, _)) => *k == i && n == name,
                            _ => self.hover.is_some_and(|h| (h - *at).length() < GRIP),
                        };
                        let c = self.accent;
                        dot(&mut self.draw_over, *at, if grown { 16.0 } else { 12.0 }, vec4(c.x, c.y, c.z, 0.22));
                        dot(&mut self.draw_over, *at, 6.5, c);
                        ring(&mut self.draw_over, *at, 6.5, 2.0, vec4(1.0, 1.0, 1.0, 1.0));
                    }
                }
                Panel::Geo(_) => {
                    readout = over.map(|h| {
                        let p = Map { plot, view, scale: Default::default() }.to_plane(h);
                        let (lat, lon) = (p[1], p[0] / GEO_SQUEEZE);
                        format!("{:.1}° {}, {:.1}° {}", lat.abs(), if lat < 0.0 { "S" } else { "N" }, lon.abs(), if lon < 0.0 { "W" } else { "E" })
                    });
                }
                Panel::Audio(a, image) => {
                    let Graphic::Audio(a) = &**a else { continue };
                    readout = over.map(|h| {
                        let p = Map { plot, view, scale: Default::default() }.to_plane(h);
                        if image.is_some() {
                            return format!("{} s, {} Hz", short(p[0]), (p[1] * 1000.0).round());
                        }
                        let y = a.channels.first().and_then(|c| c.get((p[0] * a.rate).max(0.0) as usize)).copied().unwrap_or(0.0);
                        format!("{} s, {}", short(p[0]), short(y))
                    });
                }
                Panel::Solid(_) => {
                    let Some(camera) = pane.camera else { continue };
                    let [play, lens] = pane.switches;
                    for r in [play, lens] {
                        let lit = self.hover.is_some_and(|h| r.contains(h));
                        paint(&mut self.draw_over, vec4(self.chip.x, self.chip.y, self.chip.z, if lit { 1.0 } else { 0.86 }));
                        self.draw_over.rounded_rect(r.pos.x as f32, r.pos.y as f32, r.size.x as f32, r.size.y as f32, 6.0);
                        self.draw_over.fill();
                    }
                    let c = play.pos + play.size * 0.5;
                    paint(&mut self.draw_over, self.ink);
                    if pane.turning {
                        for x in [-4.0, 1.0] {
                            self.draw_over.rect((c.x + x) as f32, c.y as f32 - 4.5, 3.0, 9.0);
                            self.draw_over.fill();
                        }
                    } else {
                        trace(&mut self.draw_over, [c + dvec2(-3.0, -5.0), c + dvec2(5.0, 0.0), c + dvec2(-3.0, 5.0)]);
                        self.draw_over.close();
                        self.draw_over.fill();
                    }
                    texts.push((if camera.parallel { "Parallel" } else { "Perspective" }.into(), lens.pos + lens.size * 0.5, self.ink));
                }
                _ => {}
            }
            if let Some(text) = readout {
                let size = self.draw_over_text.layout(cx, 0.0, 0.0, None, false, Align::default(), &text).size_in_lpxs;
                let (w, h) = (size.width as f64 + 16.0, 20.0);
                let at = dvec2(plot.pos.x + plot.size.x - w - 8.0, plot.pos.y + 8.0);
                paint(&mut self.draw_over, vec4(self.chip.x, self.chip.y, self.chip.z, 0.94));
                self.draw_over.rounded_rect(at.x as f32, at.y as f32, w as f32, h as f32, 6.0);
                self.draw_over.fill();
                texts.push((text, at + dvec2(w, h) * 0.5, self.ink));
            }
        }
        self.draw_over.end(cx);
        for (text, at, color) in texts {
            self.draw_over_text.color = color;
            let size = self.draw_over_text.layout(cx, 0.0, 0.0, None, false, Align::default(), &text).size_in_lpxs;
            self.draw_over_text.draw_abs(cx, at - dvec2(size.width as f64, size.height as f64) * 0.5, &text);
        }
    }

    fn pane_at(&self, abs: Vec2d) -> Option<usize> {
        self.panes.iter().position(|p| p.rect.contains(abs))
    }

    fn handle_at(&self, i: usize, abs: Vec2d) -> Option<(Arc<str>, Vec2d)> {
        let near = |at: &Vec2d| (*at - abs).length();
        self.panes[i].handles.iter().filter(|(_, at)| near(at) < GRIP).min_by(|a, b| near(&a.1).total_cmp(&near(&b.1))).map(|(n, at)| (n.clone(), *at - abs))
    }

    fn is_solid(&self, i: usize) -> bool {
        self.panes[i].camera.is_some()
    }

    fn moves(&self, i: usize) -> bool {
        self.figure.as_ref().is_some_and(|f| matches!(f.panels.get(i), Some(Panel::Flat(..) | Panel::Geo(_) | Panel::Audio(..))))
    }

    fn move_by(&mut self, cx: &mut Cx, drag: &Drag, d: Vec2d) {
        match drag {
            Drag::Pan(i) => {
                let Some(pane) = self.panes.get_mut(*i) else { return };
                let [x, y] = pane.shown;
                let (dx, dy) = (d.x * (x[1] - x[0]) / pane.plot.size.x, d.y * (y[1] - y[0]) / pane.plot.size.y);
                pane.shown = [[x[0] - dx, x[1] - dx], [y[0] + dy, y[1] + dy]];
                pane.view = Some(pane.shown);
            }
            Drag::Orbit(i) => {
                let Some(camera) = self.panes.get_mut(*i).and_then(|p| p.camera.as_mut()) else { return };
                camera.yaw -= d.x as f32 * 0.008;
                camera.pitch = (camera.pitch + d.y as f32 * 0.008).clamp(-1.55, 1.55);
            }
            Drag::Slide(i) => {
                let Some(pane) = self.panes.get_mut(*i) else { return };
                let Some(camera) = pane.camera.as_mut() else { return };
                let (side, up) = camera.across();
                let s = 1.6 / camera.zoom / pane.rect.size.y.max(1.0) as f32;
                camera.target = camera.target - side * (d.x as f32 * s) + up * (d.y as f32 * s);
            }
            Drag::Locator(..) => return,
        }
        self.area.redraw(cx);
    }

    fn zoom(&mut self, cx: &mut Cx, i: usize, abs: Vec2d, factor: f64) {
        let moves = self.moves(i);
        let pane = &mut self.panes[i];
        if let Some(camera) = &mut pane.camera {
            camera.zoom = (camera.zoom * factor as f32).clamp(0.25, 40.0);
        } else if moves {
            let part = [(abs.x - pane.plot.pos.x) / pane.plot.size.x, 1.0 - (abs.y - pane.plot.pos.y) / pane.plot.size.y].map(|p| p.clamp(0.0, 1.0));
            let view: [[f64; 2]; 2] = std::array::from_fn(|k| {
                let [a, b] = pane.shown[k];
                let fixed = a + (b - a) * part[k];
                [fixed - (fixed - a) / factor, fixed + (b - fixed) / factor]
            });
            // Closer than numbers can tell apart there is nothing to see.
            if view.iter().all(|[a, b]| (b - a) > 1e-12 * a.abs().max(b.abs()) && (b - a).is_finite()) {
                (pane.shown, pane.view) = (view, Some(view));
            }
        }
        self.area.redraw(cx);
    }

    fn animate(&mut self, cx: &mut Cx) {
        if self.fling.is_some() || self.panes.iter().any(|p| p.turning) {
            self.next_frame = cx.new_next_frame();
        } else {
            self.last_time = None;
        }
    }

    fn cursor(&self, cx: &mut Cx, abs: Vec2d) {
        let Some(i) = self.pane_at(abs) else { return };
        let on_switch = self.panes[i].switches.iter().any(|r| r.contains(abs));
        cx.set_cursor(match () {
            _ if on_switch || self.handle_at(i, abs).is_some() => MouseCursor::Hand,
            _ if self.is_solid(i) => MouseCursor::Grab,
            _ if self.moves(i) => MouseCursor::Crosshair,
            _ => MouseCursor::Default,
        });
    }
}

/// How close to a locator a press has to come, in points.
const GRIP: f64 = 18.0;

/// The rectangle of the coordinates: room for the numbers and names of the axes is left around it.
fn framed_plot(rect: Rect, top: f64, f: &Frame2) -> Rect {
    let room = |a: &Option<Expr>| if a.is_some() { LABEL } else { 0.0 };
    inset(rect, 46.0, top + room(&f.y.label), 14.0, 26.0 + room(&f.x.label))
}

fn abs_walk(r: Rect) -> Walk {
    Walk { abs_pos: Some(r.pos), width: Size::Fixed(r.size.x), height: Size::Fixed(r.size.y), ..Walk::default() }
}

/// The point of a curve at the pointer's x, on the curve that is closest to it.
fn nearest_point(g: &Graphic2D, map: Map, at: Vec2d) -> Option<(Point2, Option<Color>)> {
    let x = map.to_plane(at)[0];
    let mut best: Option<(f64, Point2, Option<Color>)> = None;
    g.walk(&mut |node, style| if let Node2::Curve(run) = node {
        for seg in &run.segs {
            let k = seg.points.partition_point(|p| p[0] < x);
            let (Some(a), Some(b)) = (k.checked_sub(1).and_then(|k| seg.points.get(k)), seg.points.get(k)) else { continue };
            let y = a[1] + (b[1] - a[1]) * (x - a[0]) / (b[0] - a[0]);
            let off = (map.to_screen([x, y]).y - at.y).abs();
            if off.is_finite() && off < 60.0 && best.as_ref().is_none_or(|b| off < b.0) {
                best = Some((off, [x, y], style.color));
            }
        }
    });
    best.map(|(_, p, c)| (p, c))
}

/// The number a raster shows at a point; none where its colours are an index of their own.
fn value_under(g: &Graphic2D, at: Point2) -> Option<f64> {
    let mut found = None;
    g.walk(&mut |node, _| if let Node2::Raster(r) = node {
        let rows = r.values.len() / r.columns.max(1);
        let place = |k: usize, n: usize| {
            let part = (at[k] - r.min[k]) / (r.max[k] - r.min[k]);
            (0.0..1.0).contains(&part).then_some((part * n as f64) as usize)
        };
        let phases = matches!(&r.colors, makepad_maths_core::graphics::ColorMap::Custom(c) if c.len() > 256);
        if let (Some(i), Some(j), false) = (place(0, r.columns), place(1, rows), phases) {
            found = r.values.get(j * r.columns + i).copied();
        }
    });
    found
}

fn draw_geo_nodes(dv: &mut DrawVector, nodes: &[GeoNode], mut style: Style, map: Map, (accent, ink): (Vec4f, Vec4f), marks: &mut Vec<Mark>) {
    for node in nodes {
        let color = style.color.map_or(accent, |c| rgba(c, style.opacity));
        let width = map.length(style.thickness).max(1.0);
        let screen = |p: &GeoPoint| map.to_screen(geo_place(*p));
        match node {
            GeoNode::Group(inner) => draw_geo_nodes(dv, inner, style.clone(), map, (accent, ink), marks),
            GeoNode::Style(d) => style.apply(d),
            GeoNode::Path(points) => {
                for w in points.windows(2) {
                    for run in great_circle(w[0], w[1]) {
                        let run: Vec<Vec2d> = run.iter().map(screen).collect();
                        stroke(dv, &run, width * 3.4, vec4(color.x, color.y, color.z, color.w * 0.2));
                        stroke(dv, &run, width, color);
                    }
                }
            }
            GeoNode::Polygon(points) => {
                let corners: Vec<Vec2d> = points.iter().map(screen).collect();
                paint(dv, vec4(color.x, color.y, color.z, color.w * 0.35));
                trace(dv, corners.iter().copied());
                dv.close();
                dv.fill();
                let closed: Vec<Vec2d> = corners.iter().chain(corners.first()).copied().collect();
                stroke(dv, &closed, width, color);
            }
            GeoNode::Disk { center, radius } => {
                let (lat, lon, reach) = (center.latitude.to_radians(), center.longitude.to_radians(), radius / 6_371_000.0);
                let points: Vec<Vec2d> = (0..=96).map(|i| {
                    let turn = std::f64::consts::TAU * f64::from(i) / 96.0;
                    let to = (lat.sin() * reach.cos() + lat.cos() * reach.sin() * turn.cos()).clamp(-1.0, 1.0).asin();
                    let along = lon + (turn.sin() * reach.sin() * lat.cos()).atan2(reach.cos() - lat.sin() * to.sin());
                    screen(&GeoPoint { latitude: to.to_degrees(), longitude: along.to_degrees() })
                }).collect();
                paint(dv, vec4(color.x, color.y, color.z, color.w * 0.28));
                trace(dv, points.iter().copied());
                dv.close();
                dv.fill();
                stroke(dv, &points, width, color);
            }
            GeoNode::Marker { at, label } => {
                let at = screen(at);
                dot(dv, at, 8.0, vec4(color.x, color.y, color.z, 0.25));
                dot(dv, at, 4.2, color);
                ring(dv, at, 4.2, 1.6, vec4(1.0, 1.0, 1.0, 1.0));
                if let Some(label) = label {
                    // Towards the middle, so the edge of the map does not cut it.
                    let left = at.x > map.plot.pos.x + map.plot.size.x * 0.75;
                    let (at, anchor) = if left { (at - dvec2(12.0, 0.0), [1.0, 0.0]) } else { (at + dvec2(12.0, 0.0), [-1.0, 0.0]) };
                    marks.push(Mark { text: label.clone(), at, anchor, size: 10.0, color: ink });
                }
            }
        }
    }
}

impl Widget for FigureView {
    fn draw_walk(&mut self, cx: &mut Cx2d, scope: &mut Scope, mut walk: Walk) -> DrawStep {
        let figure = self.figure.clone();
        if !self.fills {
            let width = cx.peek_walk_turtle(Walk { height: Size::Fixed(10.0), ..walk }).size.x;
            walk.height = Size::Fixed(figure.as_ref().map_or(1.0, |f| f.height(width)));
        }
        // A turtle of its own, so the names of axes do not count for the size of what is around.
        cx.begin_turtle(walk, Layout::default());
        let rect = cx.turtle().rect();
        self.drawn = rect.pos;
        if let Some(figure) = figure.filter(|_| rect.size.x >= 20.0 && rect.size.y >= 20.0) {
            self.draw_figure(cx, scope, &figure, rect);
        }
        cx.end_turtle_with_area(&mut self.area);
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        if let Some(frame) = self.next_frame.is_event(event) {
            let dt = self.last_time.map_or(0.0, |t| (frame.time - t).clamp(0.0, 0.1));
            self.last_time = Some(frame.time);
            for camera in self.panes.iter_mut().filter(|p| p.turning).filter_map(|p| p.camera.as_mut()) {
                camera.yaw += 0.35 * dt as f32;
            }
            if let Some((drag, mut fling)) = self.fling.take() {
                let d = fling.step(frame.time);
                self.move_by(cx, &drag, d);
                if !fling.done(0.5) {
                    self.fling = Some((drag, fling));
                }
            }
            self.area.redraw(cx);
            self.animate(cx);
        }
        // From the window to where the figure was drawn.
        let moved = self.drawn - self.area.rect(cx).pos;
        let hit = event.hits(cx, self.area);
        match hit {
            Hit::FingerHoverIn(e) | Hit::FingerHoverOver(e) => {
                self.hover = Some(e.abs + moved);
                self.cursor(cx, e.abs + moved);
                self.area.redraw(cx);
            }
            Hit::FingerHoverOut(_) => {
                self.hover = None;
                self.held = false;
                self.area.redraw(cx);
            }
            Hit::FingerDown(e) if e.is_primary_hit() => {
                let Some(i) = self.pane_at(e.abs + moved) else { return };
                self.held = true;
                self.fling = None;
                self.last = e.abs + moved;
                self.velocity.clear();
                self.velocity.push(e.time, dvec2(0.0, 0.0));
                if let Some(k) = self.panes[i].switches.iter().position(|r| r.contains(e.abs + moved)) {
                    if k == 0 {
                        self.panes[i].turning ^= true;
                    } else if let Some(camera) = &mut self.panes[i].camera {
                        camera.parallel ^= true;
                    }
                    self.animate(cx);
                } else if e.tap_count == 2 {
                    self.panes[i].view = None;
                    if let Some(Panel::Solid(solid)) = self.figure.as_ref().and_then(|f| f.panels.get(i)) {
                        self.panes[i].camera = Some(Camera::new(solid));
                    }
                } else if let Some((name, off)) = self.handle_at(i, e.abs + moved) {
                    self.drag = Some(Drag::Locator(i, name, off));
                    cx.set_cursor(MouseCursor::Grabbing);
                } else if self.is_solid(i) {
                    self.drag = Some(if e.modifiers.shift { Drag::Slide(i) } else { Drag::Orbit(i) });
                    cx.set_cursor(MouseCursor::Grabbing);
                } else if self.moves(i) {
                    self.drag = Some(Drag::Pan(i));
                    cx.set_cursor(MouseCursor::Grabbing);
                }
                self.area.redraw(cx);
            }
            Hit::FingerMove(e) => {
                self.hover = Some(e.abs + moved);
                let d = e.abs + moved - self.last;
                self.last = e.abs + moved;
                self.velocity.push(e.time, e.abs - e.abs_start);
                match self.drag.clone() {
                    Some(Drag::Locator(i, name, off)) => self.move_locator(cx, i, name, e.abs + moved + off, false),
                    Some(drag) => self.move_by(cx, &drag, d),
                    None => {}
                }
            }
            Hit::FingerUp(e) => {
                match self.drag.take() {
                    Some(Drag::Locator(i, name, off)) => self.move_locator(cx, i, name, e.abs + moved + off, true),
                    Some(drag) => {
                        self.fling = Fling::start(self.velocity.velocity(e.time), e.time, 6.0).map(|f| (drag, f));
                        self.animate(cx);
                    }
                    None => {}
                }
                self.cursor(cx, e.abs + moved);
                self.area.redraw(cx);
            }
            Hit::FingerScroll(e) if self.alone || self.held || e.modifiers.logo || e.modifiers.control => {
                let Some(i) = self.pane_at(e.abs + moved).filter(|i| self.is_solid(*i) || self.moves(*i)) else { return };
                self.zoom(cx, i, e.abs + moved, (-e.scroll.y * WHEEL_ZOOM_GAIN * 0.7).clamp(-1.0, 1.0).exp());
                if let Event::Scroll(e) = event {
                    e.handled_x.set(true);
                    e.handled_y.set(true);
                }
            }
            Hit::FingerPinch(e) => {
                if let Some(i) = self.pane_at(e.abs + moved) {
                    self.zoom(cx, i, e.abs + moved, (1.0 + e.scale).clamp(0.5, 2.0));
                }
            }
            _ => {}
        }
    }
}

impl FigureView {
    fn draw_figure(&mut self, cx: &mut Cx2d, scope: &mut Scope, figure: &Figure, rect: Rect) {
        self.marks.clear();
        let head = if figure.title.is_some() { 34.0 } else { 0.0 };
        if let Some(title) = &figure.title {
            self.marks.push(Mark { text: title.clone(), at: dvec2(rect.pos.x + rect.size.x / 2.0, rect.pos.y + 18.0), anchor: [0.0, 0.0], size: 12.0, color: self.ink });
        }
        let cell = dvec2(rect.size.x / figure.columns as f64, (rect.size.y - head) / figure.rows() as f64);
        for (i, panel) in figure.panels.iter().enumerate() {
            let at = dvec2((i % figure.columns) as f64 * cell.x, head + (i / figure.columns) as f64 * cell.y);
            self.panes[i].rect = Rect { pos: rect.pos + at, size: cell };
            match panel {
                Panel::Flat(g, images) => if let Graphic::D2(g) = &**g {
                    self.draw_flat(cx, i, g, images);
                },
                Panel::Solid(solid) => self.draw_solid_panel(cx, i, solid),
                Panel::Geo(g) => if let Graphic::Geo(g) = &**g {
                    self.draw_geo(cx, i, g);
                },
                Panel::Audio(g, image) => if let Graphic::Audio(a) = &**g {
                    self.draw_audio(cx, i, a, image.as_ref());
                },
                Panel::Score(_) => {
                    let _ = self.score.draw_walk(cx, scope, abs_walk(inset(self.panes[i].rect, 8.0, 8.0, 8.0, 8.0)));
                }
                Panel::Value(e) => {
                    let r = self.panes[i].rect;
                    self.marks.push(Mark { text: e.clone(), at: r.pos + r.size * 0.5, anchor: [0.0, 0.0], size: 13.0, color: self.ink });
                }
                Panel::Empty => {}
            }
        }
        for m in std::mem::take(&mut self.marks) {
            self.draw_mark(cx, scope, &m);
        }
        self.draw_over_all(cx, figure);
    }

    fn move_locator(&mut self, cx: &mut Cx, i: usize, name: Arc<str>, abs: Vec2d, done: bool) {
        let pane = &self.panes[i];
        let map = Map { plot: pane.plot, view: pane.shown, scale: Default::default() };
        let inside = dvec2(abs.x.clamp(pane.plot.pos.x, pane.plot.pos.x + pane.plot.size.x), abs.y.clamp(pane.plot.pos.y, pane.plot.pos.y + pane.plot.size.y));
        // No more digits than a point on the screen is wide.
        let unit = map.unit();
        let at = map.to_plane(inside);
        let at = std::array::from_fn(|k| {
            let step = 10f64.powf((1.0 / unit[k]).log10().floor());
            let digits = (-step.log10()).round().clamp(0.0, 15.0) as usize;
            format!("{:.digits$}", at[k]).parse().unwrap_or(at[k])
        });
        cx.widget_action(self.uid, FigureAction::Moved { name, at, done });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_line_is_cut_at_the_frame() {
        let r = Rect { pos: dvec2(0.0, 0.0), size: dvec2(100.0, 100.0) };
        let runs = clipped([dvec2(-1e6, 50.0), dvec2(1e6, 50.0), dvec2(1e6, 1e6), dvec2(50.0, 50.0)].into_iter(), r);
        assert_eq!(runs.len(), 2);
        assert!(runs.iter().flatten().all(|p| p.x >= -40.01 && p.x <= 140.01 && p.y >= -40.01 && p.y <= 140.01));
        let dashes = dashed(&[dvec2(0.0, 0.0), dvec2(20.0, 0.0)], &[4.0, 4.0]);
        assert_eq!(dashes.len(), 3);
        assert_eq!(dashes[1][0].x, 8.0);
    }

    #[test]
    fn the_way_to_tokyo_goes_north() {
        let place = |latitude, longitude| GeoPoint { latitude, longitude };
        let way = great_circle(place(52.3, 4.8), place(35.6, 139.8));
        assert!(way.len() == 1 && way[0].iter().any(|p| p.latitude > 65.0));
        // Over the Pacific the line leaves the map on one side and comes back on the other.
        let way = great_circle(place(35.6, 139.8), place(37.6, -122.4));
        assert_eq!((way.len(), way[0].last().unwrap().longitude, way[1][0].longitude), (2, 180.0, -180.0));
    }

    #[test]
    fn a_camera_keeps_the_box_in_the_picture() {
        let rect = Rect { pos: dvec2(10.0, 20.0), size: dvec2(400.0, 300.0) };
        for parallel in [false, true] {
            let camera = Camera { yaw: -1.0, pitch: 0.5, zoom: 1.0, target: vec3(0.0, 0.0, 0.0), parallel };
            for half in [[0.5, 0.5, 0.5], [0.2, 0.5, 0.1], [0.1, 0.1, 0.5]] {
                let (view, projection) = camera.matrices(camera.reach(half, 400.0 / 300.0), 400.0 / 300.0);
                let corners: Vec<Vec2d> = (0..8).map(|k| {
                    let p = std::array::from_fn(|i| if k >> i & 1 == 0 { -half[i] } else { half[i] });
                    project(&view, &projection, rect, p).unwrap()
                }).collect();
                assert!(corners.iter().all(|at| at.x > 9.0 && at.x < 411.0 && at.y > 19.0 && at.y < 321.0), "{corners:?}");
                // It is not lost in it either.
                let [low, high] = [f64::min as fn(f64, f64) -> f64, f64::max].map(|f| corners.iter().copied().reduce(|a, b| dvec2(f(a.x, b.x), f(a.y, b.y))).unwrap());
                assert!(high.x - low.x > 240.0 || high.y - low.y > 200.0, "{corners:?}");
            }
        }
    }
}
