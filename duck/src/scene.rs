//! The 3D view: the duck at its link poses among the simulated world's things, and the picture of
//! its head camera over a corner, rendered for the simulator and received from a robot.
//!
//! What is lit is [`Stage`]'s; the floor and the markers are drawn here, over it in the same pass.
//! Cost: one instance a part, thing and marker, for each of the two passes, and only when something
//! moved. Nothing here allocates.
use crate::daemon::tof::{direction, place, turn, sensor_m, HEAD_LINK};
use crate::duck_model::{Colorway, LAMP, RECORDING};
use crate::duck_stage::{to_render, Stage, BACKDROP};
use crate::link::TOF_ZONES;
use crate::mesh_upload::{cube, sphere};
use crate::projector::holo::{self, Beam, DrawHolo, Glow};
use crate::projector::SlideKind;
use crate::stream::video_router::StampedFrame;
use crate::ai::room::Shift;
use crate::types::{tof_is_usable, DuckSnapshot, DuckSource, FallRecoveryBadge, OperatorStop, NO_POLICY};
use crate::world::render_data::{Line, WorldOverlayMesh};
use crate::world::voxel_map::ChunkKey;
use fab_microduck::behavior::DuckMode;
use fab_microduck::sim::{LinkPose, LINK_POSES};
use makepad_render::{set_pass_camera, DrawSceneSky, DrawSceneSkinned};
use makepad_widgets::*;
use std::fmt::Write;

script_mod! {
    use mod.prelude.widgets.*
    use mod.widgets.*
    use mod.math.*
    use mod.shader.*
    use mod.draw
    use mod.geom

    mod.draw.DuckSurface = mod.std.set_type_default() do #(DuckSurface::script_shader(vm)){
        ..mod.draw.SunCascades,
        alpha_blend: false
        cull_mode: @None
        csm_map: texture_depth(float)
        vertex_pos: vertex_position(vec4f)
        fb0: fragment_output(0, vec4f)
        draw_call: uniform_buffer(draw.DrawCallUniforms)
        draw_pass: uniform_buffer(draw.DrawPassUniforms)
        draw_list: uniform_buffer(draw.DrawListUniforms)
        geom: vertex_buffer(geom.IcoVertex, geom.IcoGeom)
        world: varying(vec3f)
        own_color: varying(vec3f)

        // Z is up here, and Y for the cameras.
        vertex: fn() {
            let p = self.model * self.geom.pos
            self.world = p.xyz
            // The map's squares bring their own colour, three bytes in one number, and are lit from above.
            let packed = self.geom.normal.w
            let red = floor(packed / 65536.0)
            let green = floor((packed - red * 65536.0) / 256.0)
            self.own_color = vec3(red, green, packed - red * 65536.0 - green * 256.0) / 255.0 * (0.62 + 0.38 * abs(self.geom.normal.z))
            self.vertex_pos = self.draw_pass.camera_projection * (self.draw_pass.camera_view * vec4(p.x, p.z, -p.y, 1.0))
        }

        // How much of the pixel a line `wide` of a pixel covers, on a grid of side 1. Lines closer
        // than a few pixels fade before they would swim.
        grid_line: fn(p: vec2, wide: float) -> float {
            let step = max(vec2(length(vec2(dFdx(p.x), dFdy(p.x))), length(vec2(dFdx(p.y), dFdy(p.y)))), vec2(0.00001))
            let d = abs(fract(p + vec2(0.5)) - vec2(0.5)) / step
            let line = clamp(vec2(wide * 0.5 + 0.5) - d, vec2(0.0), vec2(1.0)) * clamp(vec2(0.35) / step - vec2(1.0), vec2(0.0), vec2(1.0))
            return max(line.x, line.y)
        }

        // The dark where a foot or the body keeps the room's light off the floor.
        shade: fn(p: vec2, blob: vec4) -> float {
            let d = (p - blob.xy) / max(blob.z, 0.001)
            return blob.w * exp(-dot(d, d))
        }

        // The lamp in the face, a cone that fades with the distance.
        lamp: fn(p: vec3) -> vec3 {
            let to = p - self.lamp_from.xyz
            let far = max(length(to), 0.001)
            let cone = smoothstep(0.80, 0.96, dot(to / far, self.lamp_along.xyz))
            return self.lamp_color.xyz * (cone * 0.75 / (1.0 + 6.0 * far * far))
        }

        pixel: fn() {
            if self.finish > 1.5 {
                return vec4(self.own_color, 1.0)
            }
            if self.finish > 0.5 {
                return vec4(self.color.xyz, 1.0)
            }
            let p = self.world
            let from_duck = p.xy - self.shadow_body.xy
            let near = dot(from_duck, from_duck)
            let pool = exp(-near * 1.1)
            let sun = self.csm_vis(vec3(p.x, p.z, -p.y), vec3(0.0, 1.0, 0.0), 0.75)
            let open = (1.0 - self.shade(p.xy, self.shadow_body)) * (1.0 - self.shade(p.xy, self.shadow_left)) * (1.0 - self.shade(p.xy, self.shadow_right))
            let ground = mix(vec3(0.096, 0.106, 0.120), vec3(0.205, 0.216, 0.232), pool)
            let lines = self.grid_line(p.xy * 100.0, 0.8) * 0.10 * pool + self.grid_line(p.xy * 10.0, 1.1) * 0.30 + self.grid_line(p.xy * 2.0, 1.6) * 0.40
            let lit = (ground + vec3(0.105, 0.122, 0.140) * lines) * mix(0.34, 1.0, sun) * open + self.lamp(p)
            let c = mix(self.color.xyz, lit, exp(-near * 0.28))
            // A dark slope on 8 bits needs some noise, or it shows its steps.
            let noise = fract(52.9829189 * fract(dot(self.vertex_pos.xy, vec2(0.06711056, 0.00583715)))) - 0.5
            return vec4(c + vec3(noise / 255.0), 1.0)
        }
        fragment: fn(){ self.fb0 = self.pixel() }
    }

    mod.widgets.DuckScene = set_type_default() do #(DuckScene::register_widget(vm)){
        width: Fill
        height: Fill
        draw_surface: mod.draw.DuckSurface{}
        draw_holo: mod.draw.DuckHolo{}
        draw_image +: {
            image: texture_2d(float)
            pixel: fn(){
                let dx = dFdx(self.pos)*0.23
                let dy = dFdy(self.pos)*0.23
                return (self.image.sample(self.pos+dx+dy)+self.image.sample(self.pos+dx-dy)+self.image.sample(self.pos-dx+dy)+self.image.sample(self.pos-dx-dy))*0.25
            }
        }
        draw_eye +: {
            image: texture_2d(float)
            pixel: fn(){
                return vec4(self.image.sample(self.pos).xyz, 1.0)
            }
        }
        draw_frame +: {color: #x0c1114}
        draw_text +: {color: #xc5d1d4 text_style: theme.font_regular{font_size: 9.5}}
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DuckSurface {
    #[deref] draw_vars: DrawVars,
    #[live] model: Mat4f,
    #[live] color: Vec4f,
    /// 0 the floor, which fades to its colour far away; 1 its plain colour; 2 the colours of a map's mesh.
    #[live] finish: f32,
    #[live] shadow_body: Vec4f,
    #[live] shadow_left: Vec4f,
    #[live] shadow_right: Vec4f,
    #[live] lamp_from: Vec4f,
    #[live] lamp_along: Vec4f,
    #[live] lamp_color: Vec4f,
}

/// Where the duck was sent, and the named places: known ones, and those of a robot that was away since.
const GOAL: Vec4f = Vec4f { x: 0.30, y: 0.92, z: 1., w: 1. };
const GOAL_EDGE: Vec4f = Vec4f { x: 0.98, y: 0.74, z: 0.28, w: 1. };
const PLACE: Vec4f = Vec4f { x: 0.62, y: 0.95, z: 0.62, w: 1. };
const DOUBTED: Vec4f = Vec4f { x: 0.55, y: 0.60, z: 0.62, w: 1. };

const FLOOR: f32 = 0.;
const PLAIN: f32 = 1.;
const MAPPED: f32 = 2.;

impl DuckSurface {
    fn draw(&mut self, cx: &mut Cx2d, geometry: &Geometry, model: Mat4f, color: Vec4f, finish: f32) {
        (self.model, self.color, self.finish) = (model, color, finish);
        self.draw_vars.geometry_id = Some(geometry.geometry_id());
        if self.draw_vars.can_instance() {
            let area = cx.add_instance(&mut self.draw_vars);
            self.draw_vars.area = cx.update_area_refs(self.draw_vars.area, area);
        }
    }
}

pub fn narrow(p: [f64; 3]) -> Vec3f {
    vec3(p[0] as f32, p[1] as f32, p[2] as f32)
}

fn affine(x: Vec3f, y: Vec3f, z: Vec3f, t: Vec3f) -> Mat4f {
    Mat4f { v: [x.x, x.y, x.z, 0., y.x, y.y, y.z, 0., z.x, z.y, z.z, 0., t.x, t.y, t.z, 1.] }
}

/// A chunk of the map on the GPU.
struct MappedChunk {
    key: ChunkKey,
    version: u32,
    geometry: Geometry,
}

/// The map of the room as it is drawn: a copy, as the world's thread goes on with its own.
#[derive(Default)]
struct MapView {
    chunks: Vec<MappedChunk>,
    lines: Vec<Line>,
    /// What is written beside things and places, and where, in the map's frame.
    names: Vec<([f32; 3], String, Vec4f)>,
    shift: Shift,
    goal: Option<[f32; 2]>,
    /// Buffers that the GPU gave back.
    spare: (Vec<u32>, Vec<f32>),
}

/// What the map has beside its mesh.
pub struct MapNotes<'a, 'b> {
    pub shift: Shift,
    pub goal: Option<[f32; 2]>,
    /// Named places, and whether each is still sure to be there.
    pub places: &'a mut (dyn Iterator<Item = (&'b str, [f32; 2], bool)> + 'b),
}

fn color_of([r, g, b, a]: [u8; 4]) -> Vec4f {
    // Nothing here is seen through: what should be faint is dark.
    let part = f32::from(a) / 255. / 255.;
    vec4(f32::from(r) * part, f32::from(g) * part, f32::from(b) * part, 1.)
}

pub fn model(pose: &LinkPose) -> Mat4f {
    let axis = |v| narrow(turn(pose.quat, v));
    affine(axis([1., 0., 0.]), axis([0., 1., 0.]), axis([0., 0., 1.]), narrow(pose.pos))
}

/// `part` of the way from one pose to the other.
fn between(a: &LinkPose, b: &LinkPose, part: f64) -> LinkPose {
    // A quaternion and its negative turn alike; take the one on the near side.
    let near = if (0..4).map(|i| a.quat[i] * b.quat[i]).sum::<f64>() < 0. { -1. } else { 1. };
    let quat: [f64; 4] = std::array::from_fn(|i| a.quat[i] + (near * b.quat[i] - a.quat[i]) * part);
    let length = quat.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-9);
    LinkPose { pos: std::array::from_fn(|i| a.pos[i] + (b.pos[i] - a.pos[i]) * part), quat: quat.map(|v| v / length) }
}

/// Where a camera stands, what it looks at and what is up for it, in m with Z up.
type Look = (Vec3f, Vec3f, Vec3f);

/// The corners of the convex outline around `points`, counterclockwise, and how many they are.
fn outline(points: &mut [[f64; 2]]) -> ([[f64; 2]; 8], usize) {
    points.sort_unstable_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    let (mut out, mut count) = ([[0.; 2]; 8], 0);
    if points.len() < 3 {
        out[..points.len()].copy_from_slice(points);
        return (out, points.len());
    }
    let turns = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    // The lower side from left to right, then the upper one back.
    let mut chain = [[0.; 2]; 17];
    let mut base = 0;
    for back in [false, true] {
        for i in 0..points.len() {
            let point = points[if back { points.len() - 1 - i } else { i }];
            while count >= base + 2 && turns(chain[count - 2], chain[count - 1], point) <= 0. {
                count -= 1;
            }
            chain[count] = point;
            count += 1;
        }
        // The last point begins the next chain.
        count -= 1;
        base = count;
    }
    out[..count].copy_from_slice(&chain[..count]);
    (out, count)
}

const FIELD_OF_VIEW: f32 = 38.;
/// The head camera's place in the drawn duck's head and in the stock robot's, in m, and its vertical
/// field of view in degrees.
const EYE_M: [f64; 3] = [0.047, 0., 0.024];
const STOCK_EYE_M: [f64; 3] = [0.057, 0., 0.012];
/// Where the lamp shines, in the head's frame: a little down.
pub const LAMP_ALONG: [f64; 3] = [0.993, 0., -0.119];

/// The lamp's place in either head, in m.
pub fn lamp_m(is_stock_body: bool) -> [f64; 3] {
    if is_stock_body { LAMP.map(|mm| mm * 1e-3) } else { [EYE_M[0] - 0.004, 0., EYE_M[2] + 0.012] }
}

/// How far the projector's picture hangs before the eye, m, how wide its cone is there, and how much it
/// points upwards, rad.
const BEAM_M: f32 = 0.34;
const BEAM_WIDTH: f32 = 0.42;
const BEAM_RISE: f32 = 0.16;

const EYE_FIELD: f32 = 52.;
const EYE_NEAR: f32 = 0.004;
const EYE_SIZE: Vec2d = Vec2d { x: 240., y: 135. };

/// The most of [`EYE_SIZE`] that a picture of this shape can fill.
fn fit_eye(width: usize, height: usize) -> Vec2d {
    let size = dvec2(width as f64, height as f64);
    size * (EYE_SIZE.x / size.x).min(EYE_SIZE.y / size.y)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum View3d {
    /// From behind, turning with nothing but moving with the duck.
    #[default]
    Follow,
    Studio,
    Front,
    Top,
    /// Through the head camera.
    Head,
}

impl View3d {
    pub const ALL: [Self; 5] = [Self::Follow, Self::Studio, Self::Front, Self::Top, Self::Head];
}

/// The first `parts` of: the model, its mode, what the duck does, and how long the policy thinks.
fn policy_caption(s: &DuckSnapshot, parts: usize, out: &mut String) {
    let live = s.source == DuckSource::LiveLink;
    if live && !s.connected {
        out.push_str("RL: no robot");
        if s.operator_stop == OperatorStop::Unsent {
            out.push_str("  ·  stop unsent");
        }
        return;
    }
    let t = &s.telemetry;
    out.push_str("RL: ");
    out.push_str(if t.policy_model.is_empty() { "not told" } else { t.policy_model.as_str() });
    if parts > 1 && t.policy_mode.as_str() != NO_POLICY[0] {
        out.push_str("  ·  ");
        out.push_str(t.policy_mode.as_str());
    }
    if parts > 2 {
        out.push_str("  ·  ");
        out.push_str(match s.recovery {
            // It may still move until it says that it stopped.
            _ if s.operator_stop == OperatorStop::Unsent => "stop unsent",
            _ if s.operator_stop == OperatorStop::Unconfirmed => "stopping...",
            _ if s.operator_stop == OperatorStop::Holds || live && s.mode == DuckMode::EmergencyStop => "stopped",
            _ if live => "live",
            FallRecoveryBadge::Armed if s.mode == DuckMode::Walk => "walking",
            recovery => recovery.name(),
        });
    }
    if parts > 3 && s.policy.eval_us > 0. {
        let _ = write!(out, "  ·  {:.0} µs", s.policy.eval_us);
    }
}

#[derive(Clone, Copy)]
struct Camera {
    yaw: f32,
    pitch: f32,
    radius: f32,
    /// From the duck, or from the origin where the camera stands still.
    target: Vec3f,
}

impl Camera {
    fn of(view: View3d) -> Self {
        use std::f32::consts::{FRAC_PI_2, PI};
        let (yaw, pitch, radius) = match view {
            View3d::Follow => (PI * 0.82, 0.38, 0.85),
            View3d::Studio | View3d::Head => (-0.62, 0.26, 0.72),
            View3d::Front => (0., 0.08, 0.62),
            View3d::Top => (PI, FRAC_PI_2 - 0.001, 1.3),
        };
        Self { yaw, pitch, radius, target: vec3(0., 0., 0.13) }
    }

    /// From the target towards the camera.
    fn back(&self) -> Vec3f {
        vec3(self.yaw.cos() * self.pitch.cos(), self.yaw.sin() * self.pitch.cos(), self.pitch.sin())
    }

    fn right(&self) -> Vec3f {
        vec3(-self.yaw.sin(), self.yaw.cos(), 0.)
    }
}

#[derive(Clone, Debug, Default)]
pub enum DuckSceneAction {
    #[default]
    None,
    /// The floor was clicked there, in m.
    Floor([f32; 2]),
}

/// A picture on its way from the GPU, or there: RGBA, rows packed.
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgba: Vec<u8>,
}

/// The drawn duck glides from pose to pose, as snapshots come at 50 Hz and a slowed simulator's at
/// 12, whatever the display's rate.
struct Glide {
    from: [LinkPose; LINK_POSES],
    to: [LinkPose; LINK_POSES],
    now: [LinkPose; LINK_POSES],
    since: f64,
    /// How long one glide lasts: the usual time between two new poses, as the display sees them.
    takes: f64,
}

impl Glide {
    fn at(poses: &[LinkPose; LINK_POSES], now: f64) -> Self {
        Self { from: *poses, to: *poses, now: *poses, since: now, takes: 0.02 }
    }

    /// Moves on to `now`, and from there towards the new poses, if any came. Going first to where
    /// the last ones led matters: at 50 frames a second and fewer, every frame brings new ones.
    /// Returns whether it is still under way.
    fn advance(&mut self, new: Option<&[LinkPose; LINK_POSES]>, now: f64) -> bool {
        let part = ((now - self.since) / self.takes).clamp(0., 1.);
        for (shown, (from, to)) in self.now.iter_mut().zip(self.from.iter().zip(&self.to)) {
            *shown = between(from, to, part);
        }
        let Some(to) = new else { return part < 1. };
        self.takes += ((now - self.since).clamp(0.01, 0.1) - self.takes) * 0.1;
        (self.from, self.to, self.since) = (self.now, *to, now);
        true
    }
}

#[derive(Script, Widget)]
pub struct DuckScene {
    #[uid] uid: WidgetUid,
    #[walk] walk: Walk,
    #[redraw] #[rust] area: Area,
    #[live] draw_surface: DuckSurface,
    #[live] draw_holo: DrawHolo,
    #[live] draw_image: DrawQuad,
    #[live] draw_eye: DrawQuad,
    #[live] draw_frame: DrawColor,
    #[live] draw_text: DrawText,
    #[live] draw_sky: DrawSceneSky,
    #[live] draw_models: DrawSceneSkinned,
    #[new] pass: DrawPass,
    #[new] draw_list: DrawList,
    #[new] lit_list: DrawList,
    #[new] color_texture: Texture,
    #[new] depth_texture: Texture,
    #[new] eye_pass: DrawPass,
    #[new] eye_list: DrawList,
    #[new] eye_lit_list: DrawList,
    #[new] eye_texture: Texture,
    #[new] eye_depth: Texture,
    /// The last picture a robot sent.
    #[new] live_texture: Texture,
    #[rust] live_size: Option<(usize, usize)>,
    #[rust] live_fps: f32,
    #[rust] live_at: f64,
    #[rust] stage: Option<Stage>,
    #[rust] shapes: Option<(Geometry, Geometry)>,
    /// The projector's cone, and the square that its rings and its picture are drawn on.
    #[rust] glows: Option<(Geometry, Geometry)>,
    #[rust] beam: Beam,
    /// What the beam shows in the air, and the pass that draws it.
    #[rust] picture: Option<(Texture, DrawPassId)>,
    #[rust] now: f64,
    #[rust(DuckSnapshot::new(DuckSource::Sim))] snapshot: DuckSnapshot,
    #[rust] glide: Option<Glide>,
    #[rust] view: View3d,
    #[rust(Camera::of(View3d::Follow))] camera: Camera,
    /// Where the camera's middle has followed the duck to.
    #[rust] followed: Vec3f,
    #[rust(true)] pub shows_balance: bool,
    #[rust] pub shows_rays: bool,
    /// The map of the room, while it is shown.
    #[rust] map: Option<MapView>,
    /// Where the duck was sent, in its own frame.
    #[rust] goal: Option<[f32; 2]>,
    #[rust] last_drag: Vec2d,
    #[rust] pans: bool,
    #[rust] caption: String,
    /// Where the head camera's picture was last drawn, with its frame.
    #[rust] eye_rect: Option<Rect>,
    #[rust] asked: Option<ReadbackTicket>,
}

impl ScriptHook for DuckScene {
    fn on_after_new(&mut self, vm: &mut ScriptVm) {
        vm.with_cx_mut(|cx| {
            self.stage = Some(Stage::new(cx));
            self.shapes = Some((cube(cx), sphere(cx)));
            self.glows = Some((holo::cone(cx), holo::square(cx)));
            self.live_texture = Texture::new_with_format(cx, TextureFormat::VecBGRAu8_32 { width: 1, height: 1, data: Some(vec![0xff00_0000]), updated: TextureUpdated::Full });
            for (pass, color, depth) in [(&self.pass, &mut self.color_texture, &mut self.depth_texture), (&self.eye_pass, &mut self.eye_texture, &mut self.eye_depth)] {
                *color = Texture::new_with_format(cx, TextureFormat::RenderBGRAu8 { size: TextureSize::Auto, initial: true });
                *depth = Texture::new_with_format(cx, TextureFormat::DepthD32 { size: TextureSize::Auto, initial: true });
                pass.set_color_texture(cx, color, DrawPassClearColor::ClearWith(BACKDROP));
                pass.set_depth_texture(cx, depth, DrawPassClearDepth::ClearWith(1.));
                pass.set_keep_camera_matrix(cx, true);
            }
        });
    }
}

impl DuckScene {
    /// Takes the newest state and moves the drawn duck on. Returns whether it still moves.
    pub fn advance(&mut self, cx: &mut Cx, snapshot: &DuckSnapshot, now: f64) -> bool {
        let glide = self.glide.get_or_insert_with(|| Glide::at(&snapshot.link_poses, now));
        let is_new = snapshot.step != self.snapshot.step || snapshot.source != self.snapshot.source;
        if snapshot.is_stock_body != self.snapshot.is_stock_body {
            // Another body does not grow out of the last one.
            *glide = Glide::at(&snapshot.link_poses, now);
        }
        if is_new {
            self.snapshot = *snapshot;
        }
        let glides = glide.advance(is_new.then_some(&self.snapshot.link_poses), now);
        let duck = narrow(glide.now[0].pos);
        let to = vec3(duck.x, duck.y, 0.) - self.followed;
        // Far away it is a reset or another duck, not a walk.
        self.followed += if to.length() > 0.5 { to } else { to * 0.12 };
        let settles = self.stage.as_mut().is_some_and(|stage| stage.poll(cx) || stage.settles(cx));
        let shines = self.beam.advance((now - self.now) as f32);
        self.now = now;
        let moves = glides || to.length() > 1e-4 || settles || shines || self.goal.is_some();
        if moves {
            self.area.redraw(cx);
        }
        moves
    }

    /// The projector's beam for a slide of that kind, with its picture if it is one; or none any more.
    pub fn set_beam(&mut self, kind: Option<SlideKind>, picture: Option<(Texture, DrawPassId)>) {
        self.beam.set(kind);
        // Going out, the beam keeps its last picture, and no longer.
        if kind.is_some() || self.beam.level == 0. {
            self.picture = picture;
            if self.picture.is_none() {
                self.draw_holo.set_picture(None);
            }
        }
    }

    pub fn set_colors(&mut self, cx: &mut Cx, colors: Colorway) {
        if let Some(stage) = &mut self.stage {
            stage.colors = colors;
        }
        self.area.redraw(cx);
    }

    pub fn set_view(&mut self, cx: &mut Cx, view: View3d) {
        (self.view, self.camera) = (view, Camera::of(view));
        self.area.redraw(cx);
    }

    pub fn show_overlays(&mut self, cx: &mut Cx, balance: bool, rays: bool) {
        (self.shows_balance, self.shows_rays) = (balance, rays);
        self.area.redraw(cx);
    }

    /// Shows the map, or hides it. Only chunks that changed go to the GPU.
    pub fn show_map(&mut self, cx: &mut Cx, mesh: Option<&WorldOverlayMesh>, notes: MapNotes) {
        let goal = notes.goal.map(|at| notes.shift.apply(at));
        let mut is_new = std::mem::replace(&mut self.goal, goal) != goal;
        let Some(mesh) = mesh else {
            if self.map.take().is_some() || is_new {
                self.area.redraw(cx);
            }
            return;
        };
        let map = self.map.get_or_insert_default();
        is_new |= map.chunks.len() > mesh.chunks.len();
        map.chunks.truncate(mesh.chunks.len());
        for (i, chunk) in mesh.chunks.iter().enumerate() {
            if let Some(from) = map.chunks.iter().skip(i).position(|shown| shown.key == chunk.key) {
                map.chunks.swap(i, i + from);
            } else {
                map.chunks.push(MappedChunk { key: chunk.key, version: 0, geometry: Geometry::new(cx) });
                let last = map.chunks.len() - 1;
                map.chunks.swap(i, last);
            }
            let shown = &mut map.chunks[i];
            if shown.version == chunk.version {
                continue;
            }
            (shown.version, is_new) = (chunk.version, true);
            let (indices, vertices) = &mut map.spare;
            indices.clear();
            vertices.clear();
            indices.extend_from_slice(&chunk.indices);
            for vertex in &chunk.vertices {
                let ([x, y, z], [nx, ny, nz, _], [r, g, b, _]) = (vertex.at, vertex.normal.map(|v| f32::from(v) / 127.), vertex.rgba.map(f32::from));
                vertices.extend_from_slice(&[x, y, z, 1., nx, ny, nz, r * 65536. + g * 256. + b]);
            }
            shown.geometry.update_with_recycled_buffers(cx, indices, vertices);
        }
        map.chunks.truncate(mesh.chunks.len());
        if map.lines != mesh.lines {
            map.lines.clone_from(&mesh.lines);
            is_new = true;
        }
        is_new |= (map.shift, map.goal) != (notes.shift, notes.goal);
        (map.shift, map.goal) = (notes.shift, notes.goal);
        let mut count = 0;
        let mut name = |at: [f32; 3], text: &str, color: Vec4f| {
            match map.names.get_mut(count) {
                Some(kept) if kept.0 == at && kept.1 == text && kept.2 == color => {}
                Some(kept) => {
                    (kept.0, kept.2, is_new) = (at, color, true);
                    kept.1.clear();
                    kept.1.push_str(text);
                }
                None => {
                    map.names.push((at, text.into(), color));
                    is_new = true;
                }
            }
            count += 1;
        };
        mesh.tags.iter().for_each(|tag| name(tag.at, tag.label.as_str(), color_of(tag.rgba)));
        for (text, [x, y], is_sure) in notes.places {
            name([x, y, 0.1], text, if is_sure { PLACE } else { DOUBTED });
        }
        is_new |= map.names.len() > count;
        map.names.truncate(count);
        if is_new {
            self.area.redraw(cx);
        }
    }

    /// Shows a picture that came from the robot. The texture's memory is used again.
    pub fn show_picture(&mut self, cx: &mut Cx, frame: &StampedFrame, now: f64) {
        let size = (frame.width, frame.height);
        let mut pixels = self.live_texture.take_vec_u32(cx);
        pixels.clear();
        pixels.extend(frame.rgb.as_chunks::<3>().0.iter().map(|&[r, g, b]| u32::from_be_bytes([255, r, g, b])));
        self.live_texture.set_data_u32(cx, size.0, size.1, pixels);
        let fps = 1. / (now - self.live_at).max(1e-3) as f32;
        self.live_fps = if self.live_size.is_some() { self.live_fps + (fps - self.live_fps) * 0.15 } else { 0. };
        (self.live_size, self.live_at) = (Some(size), now);
        self.area.redraw(cx);
    }

    /// The robot is gone, and its picture with it.
    pub fn forget_picture(&mut self, cx: &mut Cx) {
        if self.live_size.take().is_some() {
            self.area.redraw(cx);
        }
    }

    /// Asks for what the head camera sees now. A robot's picture is there at once; the simulator's
    /// comes from the GPU, through [`Self::take_capture`]. Nothing waits for it.
    pub fn capture_eye(&mut self, cx: &mut Cx) -> Result<Option<Picture>, ReadbackError> {
        if self.snapshot.source == DuckSource::LiveLink {
            let (width, height) = self.live_size.ok_or(ReadbackError::NotRendered)?;
            let TextureFormat::VecBGRAu8_32 { data: Some(pixels), .. } = self.live_texture.get_format(cx) else { return Err(ReadbackError::NotRendered) };
            let rgba = pixels.iter().flat_map(|&pixel| { let [a, r, g, b] = pixel.to_be_bytes(); [r, g, b, a] }).collect();
            return Ok(Some(Picture { width, height, rgba }));
        }
        // One at a time: a second ticket would leave the first one's picture with the GPU for good.
        if self.asked.is_some() {
            return Ok(None);
        }
        self.asked = Some(self.eye_texture.read_back(cx, ReadbackRequest { next_render: false })?);
        Ok(None)
    }

    /// Whether a picture is on its way from the GPU.
    pub fn is_capturing(&self) -> bool {
        self.asked.is_some()
    }

    /// The picture asked for, once the GPU has handed it over.
    pub fn take_capture(&mut self, cx: &mut Cx) -> Option<Result<Picture, ReadbackError>> {
        let done = cx.try_take_texture_readbacks_for(&[self.asked?]).pop()?;
        self.asked = None;
        Some(done.data.map(|rgba| Picture { width: done.width, height: done.height, rgba: rgba.to_vec() }))
    }

    fn poses(&self) -> &[LinkPose; LINK_POSES] {
        self.glide.as_ref().map_or(&self.snapshot.link_poses, |glide| &glide.now)
    }

    fn eye_m(&self) -> [f64; 3] {
        if self.snapshot.is_stock_body { STOCK_EYE_M } else { EYE_M }
    }

    /// Where whoever looks at the simulated duck would stand or crouch in its room.
    pub fn viewer(&self) -> Option<[f32; 3]> {
        if self.view == View3d::Head {
            return None;
        }
        let at = self.middle() + self.camera.back() * self.camera.radius;
        Some([at.x, at.y, at.z.clamp(0.3, 1.6)])
    }

    fn middle(&self) -> Vec3f {
        // Half the way to the projector's picture, so that both are in the view. The body leads there, as the
        // head never rests.
        let ahead = narrow(turn(self.poses()[0].quat, [1., 0., 0.]));
        let aside = vec3(ahead.x, ahead.y, 0.12) * (BEAM_M * 0.55 * self.beam.level);
        self.camera.target + aside + if self.view == View3d::Studio { vec3(0., 0., 0.) } else { self.followed }
    }

    /// How far the camera is from there: further in a narrow view, for the projector's picture.
    fn distance(&self, aspect: f32) -> f32 {
        let wide = 0.85 * (FIELD_OF_VIEW.to_radians() * 0.5).tan() * aspect;
        self.camera.radius * (1. + self.beam.level * (BEAM_M * 1.05 / wide.max(1e-3)).clamp(1.2, 1.9) - self.beam.level)
    }

    /// Where a point of the view is on the floor, if it shows floor.
    fn floor_at(&self, rect: Rect, abs: Vec2d) -> Option<[f32; 2]> {
        // The head camera's picture lies over it.
        if self.view == View3d::Head || self.eye_rect.is_some_and(|eye| eye.contains(abs)) {
            return None;
        }
        let half = (FIELD_OF_VIEW.to_radians() * 0.5).tan();
        let x = ((abs.x - rect.pos.x) / rect.size.x * 2. - 1.) as f32 * half * (rect.size.x / rect.size.y) as f32;
        let y = (1. - (abs.y - rect.pos.y) / rect.size.y * 2.) as f32 * half;
        let (back, right) = (self.camera.back(), self.camera.right());
        let ray = right * x + Vec3f::cross(back, right) * y - back;
        let from = self.middle() + back * self.distance((rect.size.x / rect.size.y) as f32);
        let far = -from.z / ray.z;
        let at = from + ray * far;
        // Beyond this it is the horizon that was clicked.
        (ray.z < 0. && far > 0. && (at - self.followed).length() < 4.).then_some([at.x, at.y])
    }

    /// Where a point of the scene is in the view, if that is before the camera and in the view.
    fn place_in(&self, rect: Rect, at: Vec3f) -> Option<Vec2d> {
        let (back, right) = (self.camera.back(), self.camera.right());
        let from = at - (self.middle() + back * self.camera.radius);
        let far = -from.dot(back);
        if self.view == View3d::Head || far < 0.02 {
            return None;
        }
        let half = (FIELD_OF_VIEW.to_radians() * 0.5).tan() * far;
        let (x, y) = (f64::from(from.dot(right) / half) * rect.size.y / rect.size.x, f64::from(from.dot(Vec3f::cross(back, right)) / half));
        (x.abs() < 1. && y.abs() < 1.).then(|| rect.pos + dvec2((x + 1.) * 0.5 * rect.size.x, (1. - y) * 0.5 * rect.size.y))
    }

    fn segment(&mut self, cx: &mut Cx2d, a: Vec3f, b: Vec3f, width: f32, color: Vec4f) {
        let along = b - a;
        if along.length() < 1e-5 {
            return;
        }
        let d = along.normalize();
        let up = if d.z.abs() > 0.95 { vec3(0., 1., 0.) } else { vec3(0., 0., 1.) };
        let side = Vec3f::cross(d, up).normalize();
        let model = affine(side * width, Vec3f::cross(d, side) * width, along, (a + b) * 0.5);
        if let Some((cube, _)) = &self.shapes {
            self.draw_surface.draw(cx, cube, model, color, PLAIN);
        }
    }

    fn dot(&mut self, cx: &mut Cx2d, at: Vec3f, size: f32, color: Vec4f) {
        if let Some((_, sphere)) = &self.shapes {
            self.draw_surface.draw(cx, sphere, Mat4f::nonuniform_scaled_translation(vec3(size, size, size), at), color, PLAIN);
        }
    }

    fn block(&mut self, cx: &mut Cx2d, size: Vec3f, at: Vec3f, color: Vec4f, finish: f32) {
        if let Some((cube, _)) = &self.shapes {
            self.draw_surface.draw(cx, cube, Mat4f::nonuniform_scaled_translation(size, at), color, finish);
        }
    }

    /// What both cameras see beside the lit scene: the floor and the lights that shine by themselves.
    fn draw_floor(&mut self, cx: &mut Cx2d) {
        let (body, head) = (narrow(self.poses()[0].pos), self.poses()[HEAD_LINK]);
        // The feet's shadows are dark on the floor and fade as a foot lifts.
        let foot = |first: usize| {
            let corners = &self.snapshot.foot_contacts[first..first + 4];
            let at = corners.iter().fold(vec3(0., 0., 0.), |sum, corner| sum + narrow(corner.point) * 0.25);
            vec4(at.x, at.y, 0.040, 0.50 * (1. - at.z.max(0.) * 25.).max(0.))
        };
        (self.draw_surface.shadow_left, self.draw_surface.shadow_right) = (foot(0), foot(4));
        self.draw_surface.shadow_body = vec4(body.x, body.y, 0.095, 0.30);
        let lamp = self.snapshot.flashlight_rgb.map(|c| f32::from(c) / 255.);
        let is_stock = self.snapshot.is_stock_body;
        let lamp_at = narrow(place(&head, lamp_m(is_stock)));
        (self.draw_surface.lamp_from, self.draw_surface.lamp_along) = (lamp_at.to_vec4(), narrow(turn(head.quat, LAMP_ALONG)).to_vec4());
        self.draw_surface.lamp_color = vec4(lamp[0], lamp[1], lamp[2], 1.);
        if let Some(stage) = &self.stage {
            stage.renderer.bind_sun_cascades(cx, &mut self.draw_surface.draw_vars);
        }
        self.block(cx, vec3(24., 24., 0.01), vec3(body.x, body.y, -0.005), BACKDROP, FLOOR);

        let on = lamp != [0.; 3];
        if on {
            let glow = vec4(0.4 + 0.6 * lamp[0], 0.4 + 0.6 * lamp[1], 0.4 + 0.6 * lamp[2], 1.);
            self.dot(cx, lamp_at, if is_stock { 0.0046 } else { 0.0064 }, glow);
        }
        if is_stock {
            // Red while its picture goes somewhere.
            let records = self.snapshot.source == DuckSource::Sim || self.live_size.is_some();
            self.dot(cx, narrow(place(&head, RECORDING.map(|mm| mm * 1e-3))), 0.0026, if records { vec4(1., 0.16, 0.12, 1.) } else { vec4(0.20, 0.05, 0.05, 1.) });
        }
    }

    /// The surfaces that the duck knows, its own way, and what it takes for floor and for an edge.
    fn draw_map(&mut self, cx: &mut Cx2d, stroke: f32) {
        // Taken out, as drawing borrows the rest.
        let Some(map) = self.map.take() else { return };
        let (sin, cos) = map.shift.turn.sin_cos();
        let [x, y] = map.shift.apply([0., 0.]);
        let model = affine(vec3(cos, sin, 0.), vec3(-sin, cos, 0.), vec3(0., 0., 1.), vec3(x, y, 0.));
        for chunk in &map.chunks {
            self.draw_surface.draw(cx, &chunk.geometry, model, vec4(1., 1., 1., 1.), MAPPED);
        }
        let to_scene = |[x, y, z]: [f32; 3]| {
            let [x, y] = map.shift.apply([x, y]);
            vec3(x, y, z)
        };
        for line in &map.lines {
            self.segment(cx, to_scene(line.from), to_scene(line.to), stroke * line.width, color_of(line.rgba));
        }
        for (at, _, color) in map.names.iter().filter(|(_, _, color)| *color == PLACE || *color == DOUBTED) {
            let top = to_scene(*at);
            self.segment(cx, vec3(top.x, top.y, 0.), top, stroke * 1.6, *color);
            self.dot(cx, top, stroke * 8., *color);
        }
        self.map = Some(map);
    }

    /// Where the duck was sent: a ring that breathes, and a dashed line to it.
    fn draw_goal(&mut self, cx: &mut Cx2d, stroke: f32) {
        const SIDES: usize = 28;
        const DASH_M: f32 = 0.025;
        let Some([x, y]) = self.goal else { return };
        let breath = (cx.time() as f32 * 3.6).sin() * 0.5 + 0.5;
        for (radius, color, width) in [(0.045 + 0.006 * breath, GOAL, 3.), (0.060 + 0.016 * breath, GOAL_EDGE * (1. - 0.6 * breath), 1.6)] {
            let at = |i: usize| {
                let (sin, cos) = (i as f32 * std::f32::consts::TAU / SIDES as f32).sin_cos();
                vec3(x + cos * radius, y + sin * radius, 0.004)
            };
            for i in 0..SIDES {
                self.segment(cx, at(i), at(i + 1), stroke * width, vec4(color.x, color.y, color.z, 1.));
            }
        }
        // Straight ahead where no map shows the way that it takes.
        if self.map.is_none() {
            let (duck, goal) = (narrow(self.poses()[0].pos), vec3(x, y, 0.004));
            let from = vec3(duck.x, duck.y, 0.004);
            let long = (goal - from).length();
            let along = (goal - from) * (1. / long.max(1e-3));
            for dash in 0..(long / (DASH_M * 2.)) as usize {
                let start = from + along * (dash as f32 * DASH_M * 2.);
                self.segment(cx, start, start + along * DASH_M, stroke * 2., GOAL);
            }
        }
    }

    /// The names of things and places, over the picture.
    fn draw_names(&mut self, cx: &mut Cx2d, scene: Rect) {
        let Some(map) = self.map.take() else { return };
        for ([x, y, z], text, color) in &map.names {
            let [x, y] = map.shift.apply([*x, *y]);
            let Some(at) = self.place_in(scene, vec3(x, y, *z)) else { continue };
            let size = self.draw_text.layout(cx, 0., 0., None, false, Align::default(), text).size_in_lpxs;
            let size = dvec2(f64::from(size.width) + 12., f64::from(size.height) + 6.);
            let frame = Rect { pos: at - dvec2(size.x * 0.5, size.y + 6.), size };
            self.draw_frame.draw_abs(cx, frame);
            let usual = std::mem::replace(&mut self.draw_text.color, *color);
            self.draw_text.draw_abs(cx, frame.pos + dvec2(6., 3.), text);
            self.draw_text.color = usual;
        }
        self.map = Some(map);
    }

    /// Markers for whoever watches, which the head camera does not see. `stroke` is about a pixel.
    fn draw_overlays(&mut self, cx: &mut Cx2d, stroke: f32) {
        self.draw_map(cx, stroke);
        self.draw_goal(cx, stroke);
        if let Some([x, y]) = self.snapshot.waypoint {
            self.block(cx, vec3(0.03, 0.03, 0.003), vec3(x, y, 0.002), vec4(0.98, 0.78, 0.30, 1.), PLAIN);
            self.segment(cx, vec3(x, y, 0.), vec3(x, y, 0.06), stroke * 2., vec4(0.98, 0.78, 0.30, 1.));
        }
        if self.shows_balance {
            let feet = self.snapshot.foot_contacts;
            let (mut loaded, mut count) = ([[0.; 2]; 8], 0);
            for foot in feet.iter().filter(|foot| foot.force[2] > 0.05) {
                loaded[count] = [foot.point[0], foot.point[1]];
                count += 1;
            }
            let (corners, count) = outline(&mut loaded[..count]);
            for i in 0..count {
                let [a, b] = [corners[i], corners[(i + 1) % count]].map(|p| vec3(p[0] as f32, p[1] as f32, 0.003));
                self.segment(cx, a, b, stroke * 1.6, vec4(0.25, 0.85, 0.75, 1.));
            }
            let soles = [0, 4].map(|first| feet[first..first + 4].iter().fold(vec3(0., 0., 0.), |sum, corner| sum + narrow(corner.point) * 0.25));
            for (foot, load) in self.snapshot.foot_loads.into_iter().enumerate() {
                // Outside the foot, 1 cm high for each newton.
                let out = soles[foot] - soles[1 - foot];
                let at = soles[foot] + vec3(out.x, out.y, 0.0001).normalize() * 0.045;
                self.segment(cx, vec3(at.x, at.y, 0.), vec3(at.x, at.y, load.max(0.) as f32 * 0.01), stroke * 5., vec4(0.35, 0.65, 0.98, 1.));
            }
            if self.snapshot.com_world != [0.; 3] {
                let com = narrow(self.snapshot.com_world);
                self.segment(cx, com, vec3(com.x, com.y, 0.), stroke, vec4(0.98, 0.60, 0.30, 1.));
                self.dot(cx, vec3(com.x, com.y, 0.004), stroke * 9., vec4(0.98, 0.60, 0.30, 1.));
            }
        }
        if self.shows_rays {
            let head = self.poses()[HEAD_LINK];
            let from = place(&head, sensor_m(self.snapshot.is_stock_body));
            for zone in 0..TOF_ZONES {
                if !tof_is_usable(self.snapshot.tof_status[zone]) {
                    continue;
                }
                let far = f64::from(self.snapshot.tof_dist_mm[zone]) * 1e-3;
                let along = turn(head.quat, direction(zone));
                let at = narrow([0, 1, 2].map(|i| from[i] + along[i] * far));
                let near = 1. - (far as f32 / 1.5).min(1.);
                let color = vec4(0.25 + 0.75 * near, 0.75 - 0.35 * near, 0.95 - 0.75 * near, 1.);
                // The cone's edges as lines, every zone as a dot where it ends.
                if matches!(zone, 0 | 7 | 56 | 63) {
                    self.segment(cx, narrow(from), at, stroke, color);
                }
                self.dot(cx, at, stroke * 5., color);
            }
        }
    }

    /// The projector's light, out of the eye and a little upwards, after all that it shines on.
    fn draw_beam(&mut self, cx: &mut Cx2d) {
        let Some((cone, square)) = self.glows.as_ref().filter(|_| self.beam.level > 0.) else { return };
        let (from, ahead, up) = self.eye_camera();
        let ahead = (ahead - from) * BEAM_RISE.cos() + up * BEAM_RISE.sin();
        let left = Vec3f::cross(up, ahead).normalize();
        let up = Vec3f::cross(ahead, left);
        // It grows out of the eye as it comes on.
        let far = BEAM_M * (0.35 + 0.65 * self.beam.level);
        let place = |along: f32, wide: f32, high: f32| affine(to_render(ahead * far), to_render(left * wide), to_render(up * high), to_render(from + ahead * along));
        let holo = &mut self.draw_holo;
        let color = self.beam.color;
        (holo.color, holo.time) = (vec4(color.x, color.y, color.z, self.beam.level), (self.now % 1000.) as f32);
        let radius = far * BEAM_WIDTH;
        holo.draw(cx, cone, place(0., radius, radius), Glow::Cone);
        for part in [0.38, 1.] {
            holo.draw(cx, square, place(far * part, radius * part * 1.06, radius * part * 1.06), Glow::Ring);
        }
        if let Some((_, pass)) = &self.picture {
            cx.read_pass_id(*pass);
        }
        holo.set_picture(self.picture.as_ref().map(|(picture, _)| picture));
        // The picture's corners touch the ring.
        holo.draw(cx, square, place(far, radius * 0.80, radius * 0.45), Glow::Screen);
    }

    /// The lit scene and the floor under it, as seen from there.
    fn draw_scene(&mut self, cx: &mut Cx2d, (from, to, up): Look, projection: Mat4f, size: Vec2d, first: bool) {
        let state = SceneState3D {
            time: cx.time(), camera_pos: to_render(from), view: Mat4f::look_at(to_render(from), to_render(to), to_render(up)), projection,
            viewport_rect: Rect { pos: dvec2(0., 0.), size },
        };
        let (pass, list) = if first { (&self.pass, &mut self.lit_list) } else { (&self.eye_pass, &mut self.eye_lit_list) };
        set_pass_camera(cx.cx, pass, &state);
        if let Some(stage) = &mut self.stage {
            stage.draw(&mut Cx3d::new(cx.cx), list, &mut self.draw_sky, &mut self.draw_models, state, first);
        }
        self.draw_floor(cx);
    }

    fn eye_camera(&self) -> Look {
        let head = &self.poses()[HEAD_LINK];
        let from = narrow(place(head, self.eye_m()));
        let axis = |v| narrow(turn(head.quat, v));
        (from, from + axis([1., 0., 0.]), axis([0., 0., 1.]))
    }

    /// The policy at work and what the duck does, in a corner of the view.
    fn draw_policy(&mut self, cx: &mut Cx2d, scene: Rect) {
        // In a narrow view the name of the policy stays, and the rest goes from the end.
        for parts in (1..=4).rev() {
            self.caption.clear();
            policy_caption(&self.snapshot, parts, &mut self.caption);
            let text = self.draw_text.layout(cx, 0., 0., None, false, Align::default(), &self.caption).size_in_lpxs;
            let size = dvec2(24. + f64::from(text.width), 26.);
            if size.x + 28. <= scene.size.x || parts == 1 {
                let frame = Rect { pos: scene.pos + dvec2(14., 12.), size };
                self.draw_frame.draw_abs(cx, frame);
                self.draw_text.draw_abs(cx, frame.pos + dvec2(12., (size.y - f64::from(text.height)) * 0.5), &self.caption);
                return;
            }
        }
    }

    fn draw_eye_view(&mut self, cx: &mut Cx2d, scene: Rect) {
        let live = self.snapshot.source == DuckSource::LiveLink;
        self.caption.clear();
        let size = match self.live_size {
            _ if !live => {
                let _ = write!(self.caption, "Head camera  ·  simulated");
                Some(EYE_SIZE)
            }
            Some((width, height)) => {
                let _ = write!(self.caption, "Head camera  ·  {width}×{height}  ·  {:.0} fps", self.live_fps);
                Some(fit_eye(width, height))
            }
            None => {
                let _ = write!(self.caption, "Head camera  ·  no picture yet");
                None
            }
        };
        self.eye_rect = None;
        const EDGE: f64 = 5.;
        const CAPTION: f64 = 20.;
        // On a narrow view it gives way to the duck.
        let scale = (scene.size.x * 0.32 / EYE_SIZE.x).min(scene.size.y * 0.42 / EYE_SIZE.y).min(1.);
        if scale < 0.4 {
            return;
        }
        let shown = size.unwrap_or(EYE_SIZE) * scale;
        if shown.x < EYE_SIZE.x * 0.9 {
            // Only what it is: the rest would not fit under it.
            self.caption.truncate("Head camera".len());
        }
        let frame = Rect { pos: scene.pos + scene.size - shown - dvec2(14. + 2. * EDGE, 14. + EDGE + CAPTION), size: shown + dvec2(2. * EDGE, EDGE + CAPTION) };
        self.draw_frame.draw_abs(cx, frame);
        self.eye_rect = Some(frame);
        if size.is_some() {
            self.draw_eye.draw_vars.set_texture(0, if live { &self.live_texture } else { &self.eye_texture });
            self.draw_eye.draw_abs(cx, Rect { pos: frame.pos + dvec2(EDGE, EDGE), size: shown });
        }
        self.draw_text.draw_abs(cx, frame.pos + dvec2(EDGE + 2., frame.size.y - CAPTION + 4.), &self.caption);
    }
}

impl Widget for DuckScene {
    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle(walk);
        if rect.size.x < 1. || rect.size.y < 1. {
            return DrawStep::done();
        }
        let aspect = (rect.size.x / rect.size.y) as f32;
        let (look, projection, far) = if self.view == View3d::Head {
            (self.eye_camera(), Mat4f::perspective(EYE_FIELD, aspect, EYE_NEAR, 25.), 0.8)
        } else {
            let (middle, radius) = (self.middle(), self.distance(aspect));
            ((middle + self.camera.back() * radius, middle, vec3(0., 0., 1.)), Mat4f::perspective(FIELD_OF_VIEW, aspect, 0.02, radius + 18.), radius)
        };
        let (poses, duck) = (*self.poses(), narrow(self.poses()[0].pos));
        if let Some(stage) = &mut self.stage {
            stage.pose(&poses, &self.snapshot);
            stage.frame_shadows(vec3(duck.x, duck.y, 0.), far);
        }
        self.pass.set_size(cx, rect.size);
        cx.make_child_pass(&self.pass);
        let sample_dpi = cx.current_dpi_factor() * 1.5;
        cx.begin_pass(&self.pass, Some(sample_dpi));
        self.draw_list.begin_always(cx);
        self.draw_scene(cx, look, projection, rect.size, true);
        if self.view != View3d::Head {
            self.draw_overlays(cx, (self.camera.radius / rect.size.y as f32).clamp(0.0003, 0.002));
            self.draw_beam(cx);
        }
        self.draw_list.end(cx);
        cx.end_pass(&self.pass);

        if self.snapshot.source == DuckSource::Sim {
            self.eye_pass.set_size(cx, EYE_SIZE);
            cx.make_child_pass(&self.eye_pass);
            // 480x270 pixels on every screen: what a model gets to see does not depend on it.
            cx.begin_pass(&self.eye_pass, Some(2.));
            self.eye_list.begin_always(cx);
            let projection = Mat4f::perspective(EYE_FIELD, (EYE_SIZE.x / EYE_SIZE.y) as f32, EYE_NEAR, 25.);
            self.draw_scene(cx, self.eye_camera(), projection, EYE_SIZE, false);
            self.eye_list.end(cx);
            cx.end_pass(&self.eye_pass);
        }

        self.draw_image.draw_vars.set_texture(0, &self.color_texture);
        self.draw_image.draw_abs(cx, rect);
        self.area = self.draw_image.area();
        cx.set_pass_area(&self.pass, self.area);
        self.draw_names(cx, rect);
        self.draw_eye_view(cx, rect);
        self.draw_policy(cx, rect);
        DrawStep::done()
    }

    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        let rect = self.area.rect(cx);
        match event.hits(cx, self.area) {
            Hit::FingerHoverIn(_) => cx.set_cursor(MouseCursor::Grab),
            Hit::FingerDown(e) => {
                (self.last_drag, self.pans) = (e.abs, e.modifiers.shift);
                // Away from a text field, so that the keys drive the duck again.
                cx.set_key_focus(self.area);
                cx.set_cursor(MouseCursor::Grabbing);
            }
            Hit::FingerMove(e) => {
                let delta = e.abs - self.last_drag;
                self.last_drag = e.abs;
                if self.view == View3d::Head {
                    return;
                }
                if self.pans {
                    let (right, scale) = (self.camera.right(), self.camera.radius * 0.7 / rect.size.y.max(1.) as f32);
                    let up = Vec3f::cross(self.camera.back(), right);
                    self.camera.target = self.camera.target - right * (delta.x as f32 * scale) + up * (delta.y as f32 * scale);
                } else {
                    self.camera.yaw -= delta.x as f32 * 0.008;
                    self.camera.pitch = (self.camera.pitch + delta.y as f32 * 0.008).clamp(-0.05, 1.5698);
                }
                self.area.redraw(cx);
            }
            Hit::FingerUp(e) => {
                cx.set_cursor(MouseCursor::Grab);
                if e.was_tap() {
                    if let Some(at) = self.floor_at(rect, e.abs) {
                        cx.widget_action(self.uid, DuckSceneAction::Floor(at));
                    }
                }
            }
            Hit::FingerScroll(e) => {
                let zoom = (e.scroll.y as f32 * 0.003).clamp(-1., 1.).exp();
                self.camera.radius = (self.camera.radius * zoom).clamp(0.25, 6.);
                self.area.redraw(cx);
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_caption_names_the_model_of_either_duck() {
        let mut out = String::with_capacity(128);
        let mut caption = |s: &DuckSnapshot, parts: usize| {
            out.clear();
            policy_caption(s, parts, &mut out);
            out.clone()
        };
        let mut s = DuckSnapshot::new(DuckSource::Sim);
        s.telemetry.policy_mode.set("walk");
        s.telemetry.policy_model.set("velstand.onnx");
        s.policy.eval_us = 41.2;
        assert_eq!(caption(&s, 4), "RL: velstand.onnx  ·  walk  ·  standing  ·  41 µs");
        assert_eq!(caption(&s, 1), "RL: velstand.onnx");
        (s.telemetry.policy_mode, s.telemetry.policy_model, s.policy.eval_us) = (Default::default(), Default::default(), 0.);
        s.telemetry.policy_mode.set(NO_POLICY[0]);
        s.telemetry.policy_model.set(NO_POLICY[1]);
        assert_eq!(caption(&s, 4), "RL: none (procedural)  ·  standing");
        let mut s = DuckSnapshot::new(DuckSource::LiveLink);
        assert_eq!(caption(&s, 4), "RL: no robot");
        s.connected = true;
        s.telemetry.policy_mode.set("held");
        assert_eq!(caption(&s, 4), "RL: not told  ·  held  ·  live");
        s.telemetry.policy_model.set("velstand.onnx");
        assert_eq!(caption(&s, 4), "RL: velstand.onnx  ·  held  ·  live");
        // Stopped is only what the robot says that it is.
        for (stop, word) in [(OperatorStop::Unsent, "stop unsent"), (OperatorStop::Unconfirmed, "stopping..."), (OperatorStop::Holds, "stopped")] {
            s.operator_stop = stop;
            assert_eq!(caption(&s, 4), format!("RL: velstand.onnx  ·  held  ·  {word}"));
        }
        (s.operator_stop, s.mode) = (OperatorStop::None, DuckMode::EmergencyStop);
        assert_eq!(caption(&s, 4), "RL: velstand.onnx  ·  held  ·  stopped", "by somebody else");
        (s.operator_stop, s.connected) = (OperatorStop::Unsent, false);
        assert_eq!(caption(&s, 4), "RL: no robot  ·  stop unsent");
    }

    #[test]
    fn a_place_is_drawn_where_a_click_finds_it() {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        cx.init_cx_os();
        let root = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            makepad_render::script_mod(vm);
            holo::script_mod(vm);
            super::script_mod(vm);
            let value = script_eval!(vm, {use mod.widgets.* DuckScene{}});
            WidgetRef::script_from_value(vm, value)
        });
        let mut scene = root.borrow_mut::<DuckScene>().unwrap();
        let rect = Rect { pos: dvec2(40., 60.), size: dvec2(900., 600.) };
        for view in [View3d::Follow, View3d::Studio, View3d::Top] {
            scene.set_view(&mut cx, view);
            for at in [[0.1, 0.05], [-0.12, 0.08], [0., -0.1]] {
                let on_screen = scene.place_in(rect, vec3(at[0], at[1], 0.)).unwrap();
                let [x, y] = scene.floor_at(rect, on_screen).unwrap();
                assert!((x - at[0]).abs() < 1e-3 && (y - at[1]).abs() < 1e-3, "{view:?}: {at:?} became {x} {y}");
            }
        }
        assert!(scene.viewer().unwrap()[2] >= 0.3);
        // The head camera's picture is no floor, and next to it there is some.
        let at = scene.place_in(rect, vec3(0.1, 0.05, 0.)).unwrap();
        scene.eye_rect = Some(Rect { pos: at - dvec2(5., 5.), size: dvec2(10., 10.) });
        assert!(scene.floor_at(rect, at).is_none() && scene.floor_at(rect, at + dvec2(8., 0.)).is_some());
        scene.set_view(&mut cx, View3d::Head);
        assert!(scene.viewer().is_none() && scene.place_in(rect, vec3(0.1, 0., 0.)).is_none());
    }

    #[test]
    fn the_outline_goes_around_the_loaded_corners() {
        let mut feet = [[0.04, 0.04], [0.04, 0.01], [-0.03, 0.04], [-0.03, 0.01], [0.04, -0.01], [0.04, -0.04], [-0.03, -0.01], [-0.03, -0.04]];
        let (corners, count) = outline(&mut feet);
        assert_eq!(corners[..count], [[-0.03, -0.04], [0.04, -0.04], [0.04, 0.04], [-0.03, 0.04]]);
        assert_eq!(outline(&mut [[1., 0.], [0., 0.]]).1, 2);
        assert_eq!(outline(&mut []).1, 0);
    }

    #[test]
    fn a_glide_ends_at_its_poses_and_takes_the_short_way() {
        let a = LinkPose { pos: [0.; 3], quat: [1., 0., 0., 0.] };
        // A small turn, written with the other sign.
        let b = LinkPose { pos: [1., 0., 0.], quat: [-(0.1f64.cos()), 0., 0., -(0.1f64.sin())] };
        let half = between(&a, &b, 0.5);
        assert!((half.pos[0] - 0.5).abs() < 1e-12 && (half.quat[3] - 0.05f64.sin()).abs() < 1e-9, "{half:?}");
        assert!((turn(between(&a, &b, 1.).quat, [1., 0., 0.])[1] - 0.2f64.sin()).abs() < 1e-9);
    }

    /// Shows a body that walks at 1 m/s, its poses coming at 50 Hz, on a display of `fps`.
    #[test]
    fn a_walking_duck_moves_in_every_frame_at_any_rate() {
        let poses = |x: f64| [LinkPose { pos: [x, 0., 0.], quat: [1., 0., 0., 0.] }; LINK_POSES];
        for fps in [12., 16., 30., 50., 60., 120.] {
            let mut glide = Glide::at(&poses(0.), 0.);
            let (mut seen, mut last) = (0, 0.);
            for frame in 1..=(2. * fps) as u32 {
                let now = f64::from(frame) / fps;
                let step = (now * 50. + 1e-6) as u32;
                let new = (step != seen).then(|| poses(f64::from(step) * 0.02));
                seen = step;
                assert!(glide.advance(new.as_ref(), now));
                let x = glide.now[0].pos[0];
                if now > 0.5 {
                    // One new pose and one frame behind at most, and never at rest.
                    let behind = now - x;
                    assert!((0. ..=0.045 + 1. / fps).contains(&behind), "{fps} fps: {behind} m behind at {now} s");
                    let moved = (x - last) * fps;
                    assert!((0.05..3.).contains(&moved), "{fps} fps: {moved} m/s at {now} s");
                }
                last = x;
            }
            // It arrives, and then rests.
            let end = f64::from(seen) * 0.02;
            assert!(!glide.advance(None, 3.) && (glide.now[0].pos[0] - end).abs() < 1e-9);
        }
    }

    #[test]
    fn a_picture_of_any_shape_stays_in_its_corner() {
        for (width, height) in [(320, 180), (640, 480), (65535, 1), (1, 65535)] {
            let size = fit_eye(width, height);
            assert!(size.x <= EYE_SIZE.x + 1e-9 && size.y <= EYE_SIZE.y + 1e-9, "{width}x{height}: {size:?}");
            assert!((size.x - EYE_SIZE.x).abs() < 1e-9 || (size.y - EYE_SIZE.y).abs() < 1e-9);
        }
    }
}
