//! The demo stage: two procedural sources rendered offscreen every source
//! frame, a datamosh engine fed from them, and the result on screen with
//! the two sources as picture-in-picture.
//!
//! - **Grid flight**: a raymarched flight through a beam lattice (after the
//!   classic reprojection shadertoy). It knows its own camera, so besides
//!   its picture it renders EXACT motion vectors: each hit point projected
//!   into the previous frame's camera.
//! - **Shapes**: a 2D animation with pan, zoom, rotation and orbits. It has
//!   no vectors; the engine estimates them.

use makepad_datamosh::{
    Datamosh, DriftMode, MoshParams, TransitionParams, TransitionPhase, TransitionTiming,
    VectorFormat, VectorKind,
};
use makepad_widgets::*;

/// Source render size (16:9). The mosh runs at the same size.
pub const SRC_W: usize = 960;
pub const SRC_H: usize = 540;

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*

    set_type_default() do #(DrawGridScene::script_shader(vm)){
        ..mod.draw.DrawQuad
        color_format: @Rgba16F
        vertex: fn() {
            let clipped = self.geom.pos * self.rect_size + self.rect_pos
            self.pos = self.geom.pos
            self.world = vec4(clipped.x, clipped.y, self.draw_depth, 1.0)
            return self.draw_pass.camera_projection * (self.draw_pass.camera_view * self.world)
        }
        // Beams along all three axes through every cell centre.
        map: fn(p: vec3) -> float {
            let q0 = abs(fract(p) - vec3(0.5, 0.5, 0.5))
            let q = min(q0, vec3(q0.z, q0.x, q0.y))
            return max(max(q.x, q.y), q.z) - 0.1
        }
        trace: fn(ro: vec3, rd: vec3) -> float {
            let mut t = 0.1
            let mut i = 0.0
            loop {
                if i > 160.0 { break }
                let m = self.map(ro + rd * t)
                t = t + m
                if m < 0.002 { break }
                if t > 16.0 { break }
                i = i + 1.0
            }
            return t
        }
        // The camera flies down the gap between beams, swaying and
        // looking around.
        cam_pos: fn(t: float) -> vec3 {
            return vec3(0.1 * sin(t * 0.9), 0.1 * cos(1.1 * t), 0.7 * t + 0.25 * sin(t * 0.6))
        }
        cam_dir: fn(t: float) -> vec3 {
            return normalize(vec3(0.35 * sin(t * 0.31), 0.25 * sin(t * 0.23 + 1.0), 1.0))
        }
        cam_up: fn(t: float) -> vec3 {
            return normalize(vec3(0.45 * sin(t * 0.17), 1.0, 0.0))
        }
        palette: fn(h: float) -> vec3 {
            let k = vec3(h, h, h) + vec3(0.0, 0.33, 0.67)
            return vec3(0.5, 0.5, 0.5) + vec3(0.5, 0.5, 0.5) * cos(k * 6.2831853)
        }
        cell_hash: fn(c: vec3) -> float {
            return fract(sin(dot(c, vec3(12.9898, 78.233, 37.719))) * 43758.5453)
        }
        pixel: fn() {
            let aspect = self.aspect
            let s = vec2((self.pos.x * 2.0 - 1.0) * aspect, 1.0 - self.pos.y * 2.0)
            let t = self.time
            let ro = self.cam_pos(t)
            let cw = self.cam_dir(t)
            let cu = normalize(cross(self.cam_up(t), cw))
            let cv = cross(cw, cu)
            let rd = normalize(cu * s.x + cv * s.y + cw * 1.2)
            let dist = self.trace(ro, rd)
            let p = ro + rd * min(dist, 16.0)
            // VECTORS: where this surface point was on screen one source
            // frame ago, as forward motion in uv.
            if self.out_vectors > 0.5 {
                let pt = self.prev_time
                let pro = self.cam_pos(pt)
                let pw = self.cam_dir(pt)
                let pu = normalize(cross(self.cam_up(pt), pw))
                let pv = cross(pw, pu)
                let od = p - pro
                let z = dot(od, pw)
                if z < 0.01 {
                    return vec4(0.0, 0.0, 0.0, 1.0)
                }
                let ps = vec2(dot(od, pu), dot(od, pv)) * (1.2 / z)
                let prev_uv = vec2((ps.x / aspect + 1.0) * 0.5, (1.0 - ps.y) * 0.5)
                let d = self.pos - prev_uv
                return vec4(d.x, d.y, 0.0, 1.0)
            }
            let e = 0.002
            let n = normalize(vec3(
                self.map(p + vec3(e, 0.0, 0.0)) - self.map(p - vec3(e, 0.0, 0.0)),
                self.map(p + vec3(0.0, e, 0.0)) - self.map(p - vec3(0.0, e, 0.0)),
                self.map(p + vec3(0.0, 0.0, e)) - self.map(p - vec3(0.0, 0.0, e))
            ))
            let h = self.cell_hash(floor(p * 2.0))
            let base = self.palette(h * 0.7 + t * 0.03)
            let checker = abs(modf(floor(p.x * 8.0) + floor(p.y * 8.0) + floor(p.z * 8.0), 2.0))
            let light = normalize(vec3(0.4, 0.7, -0.5))
            let diffuse = max(dot(n, light), 0.0) * 0.7 + 0.3
            let surf = base * diffuse * (0.7 + 0.3 * checker)
            let sky = mix(vec3(0.02, 0.02, 0.05), vec3(0.10, 0.06, 0.18), self.pos.y)
            let hit = 1.0 - step(16.0, dist)
            let col = mix(sky, surf, exp(0.0 - dist * 0.16) * hit)
            return vec4(col.x, col.y, col.z, 1.0)
        }
    }

    set_type_default() do #(DrawShapesScene::script_shader(vm)){
        ..mod.draw.DrawQuad
        color_format: @Rgba16F
        vertex: fn() {
            let clipped = self.geom.pos * self.rect_size + self.rect_pos
            self.pos = self.geom.pos
            self.world = vec4(clipped.x, clipped.y, self.draw_depth, 1.0)
            return self.draw_pass.camera_projection * (self.draw_pass.camera_view * self.world)
        }
        pixel: fn() {
            let t = self.time
            let p = vec2((self.pos.x - 0.5) * self.aspect, self.pos.y - 0.5)
            // A panning, breathing floor with texture everywhere, so block
            // matching has something to lock onto.
            let zoom = 1.0 + 0.25 * sin(t * 0.5)
            let bg = p * zoom + vec2(t * 0.12, 0.04 * sin(t * 0.7))
            let checker = abs(modf(floor(bg.x * 10.0) + floor(bg.y * 10.0), 2.0))
            let stripes = 0.5 + 0.5 * sin((bg.x - bg.y) * 60.0)
            let mut col = mix(vec3(0.05, 0.12, 0.20), vec3(0.85, 0.80, 0.70), checker * 0.35 + stripes * 0.08)
            // A spinning pinwheel.
            let r = length(p)
            let ang = atan2(p.y, p.x) - t * 1.3
            let blades = step(0.0, sin(ang * 7.0))
            let wheel = (1.0 - smoothstep(0.26, 0.27, r)) * smoothstep(0.05, 0.06, r)
            let wheel_col = mix(vec3(0.95, 0.30, 0.15), vec3(1.0, 0.85, 0.20), blades) * (0.75 + 0.25 * sin(r * 80.0))
            col = mix(col, wheel_col, wheel)
            // Three balls on Lissajous orbits.
            let mut i = 0.0
            loop {
                if i > 2.5 { break }
                let ph = t * (0.6 + i * 0.25) + i * 2.0944
                let bc = vec2(cos(ph) * 0.55, sin(ph * 1.3) * 0.28)
                let d = length(p - bc)
                let ball = 1.0 - smoothstep(0.075, 0.08, d)
                let k = vec3(i * 0.31, i * 0.31, i * 0.31) + vec3(0.55, 0.85, 0.15)
                let hue = vec3(0.5, 0.5, 0.5) + vec3(0.5, 0.5, 0.5) * cos(k * 6.2831853)
                let rings = 0.6 + 0.4 * sin(d * 120.0 - t * 4.0)
                col = mix(col, hue * rings, ball)
                i = i + 1.0
            }
            return vec4(col.x, col.y, col.z, 1.0)
        }
    }

    set_type_default() do #(DrawTexView::script_shader(vm)){
        ..mod.draw.DrawQuad
        tex: texture_2d(float)
        pixel: fn() {
            let c = self.tex.sample(self.pos)
            let px = self.pos * self.rect_size
            let rim = min(min(px.x, px.y), min(self.rect_size.x - px.x, self.rect_size.y - px.y))
            let frame = (1.0 - step(2.0, rim)) * self.border
            let rgb = mix(vec3(c.x, c.y, c.z), vec3(1.0, 1.0, 1.0), frame)
            return vec4(rgb.x, rgb.y, rgb.z, 1.0)
        }
    }

    mod.widgets.MoshStageBase = #(MoshStage::register_widget(vm))
    mod.widgets.MoshStage = set_type_default() do mod.widgets.MoshStageBase{
        width: Fill
        height: Fill
    }
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawGridScene {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    time: f32,
    #[live]
    prev_time: f32,
    #[live]
    aspect: f32,
    #[live]
    out_vectors: f32,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawShapesScene {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    time: f32,
    #[live]
    aspect: f32,
}

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawTexView {
    #[deref]
    draw_super: DrawQuad,
    #[live]
    border: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Grid,
    Shapes,
}

impl Source {
    pub const ALL: [Source; 2] = [Source::Grid, Source::Shapes];

    pub fn other(self) -> Source {
        match self {
            Source::Grid => Source::Shapes,
            Source::Shapes => Source::Grid,
        }
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|s| *s == self).unwrap_or(0)
    }
}

/// Whose motion moves the picture, and how it is obtained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MotionChoice {
    /// The flight's own exact vectors (and its residual).
    GridVectors,
    /// The flight's motion estimated from its pictures.
    GridEstimated,
    /// The shapes' motion estimated from their pictures.
    ShapesEstimated,
}

impl MotionChoice {
    pub const ALL: [MotionChoice; 3] = [
        MotionChoice::GridVectors,
        MotionChoice::GridEstimated,
        MotionChoice::ShapesEstimated,
    ];
}

/// A VJ mixer's handful of 0..1 sliders, mapped onto the engine's
/// parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Mixer {
    /// 0 no drift; then each pattern forwards and reversed, one slot each;
    /// the very top is Random (a new pick each time the slider gets there).
    pub drift: f32,
    /// Drift amount in pixels per step; the slot gives its sign.
    pub amount: f32,
    /// Block size, 1 px at 0 to 64 px at 1 (log scale).
    pub block: f32,
    /// Codec damage and the incoming clip's residual, and the transition's
    /// hold as 1 - dirty.
    pub dirty: f32,
}

impl Mixer {
    /// Slots on the drift slider: none, five patterns times two
    /// directions, random.
    pub const RANDOM_SLOT: usize = 1 + 2 * DriftMode::PATTERNS.len();

    pub fn drift_slot(&self) -> usize {
        (self.drift.clamp(0.0, 1.0) * Self::RANDOM_SLOT as f32).round() as usize
    }

    /// Pattern and sign for a non-random slot.
    pub fn drift_for_slot(slot: usize) -> (DriftMode, f32) {
        match slot {
            0 => (DriftMode::None, 0.0),
            n => {
                let pattern = DriftMode::PATTERNS[((n - 1) / 2).min(DriftMode::PATTERNS.len() - 1)];
                (pattern, if n % 2 == 1 { 1.0 } else { -1.0 })
            }
        }
    }

    pub fn drift_label(&self) -> String {
        match self.drift_slot() {
            Self::RANDOM_SLOT => "random".into(),
            0 => "none".into(),
            slot => {
                let (mode, sign) = Self::drift_for_slot(slot);
                format!("{}{}", mode.label(), if sign < 0.0 { " reversed" } else { "" })
            }
        }
    }

    pub fn block_size(&self) -> f32 {
        2f32.powf(self.block.clamp(0.0, 1.0) * 6.0).round()
    }
}

impl Default for Mixer {
    fn default() -> Self {
        Self {
            drift: 0.0,
            amount: 3.0,
            block: 4.0 / 6.0,
            dirty: 0.4,
        }
    }
}

/// Everything the control panel sets.
#[derive(Clone, Copy, Debug)]
pub struct StageSettings {
    /// Transition mode: the picture stays clean and only the transition
    /// moshes. Effect mode: the effect runs continuously.
    pub transition_mode: bool,
    /// VJ mode: the mixer's few sliders set drift, block size and dirtiness
    /// in place of the full panel's (see [`Mixer`]).
    pub vj: bool,
    pub mixer: Mixer,
    /// The full panel's Random drift: a new pick (none, or any pattern
    /// either way round) on every transition and every I-frame.
    pub random_drift: bool,
    pub picture: Source,
    pub motion: MotionChoice,
    /// Off: a keyframe every frame, the clean picture.
    pub mosh_on: bool,
    /// Duplicate the last P-frame instead of taking new motion (bloom).
    pub freeze: bool,
    /// The sources' frame rate: the decoder steps only on a new frame.
    pub source_fps: f64,
    /// Seconds between automatic keyframes; 0 never.
    pub auto_iframe: f64,
    pub params: MoshParams,
    pub transition: TransitionParams,
    pub transition_secs: f64,
}

impl Default for StageSettings {
    fn default() -> Self {
        Self {
            transition_mode: true,
            vj: false,
            // Zoom (slot 7 of 11) at amount 0, 1 px blocks, dirty 0.1.
            mixer: Mixer {
                drift: 0.636,
                amount: 0.0,
                block: 0.0,
                dirty: 0.1,
            },
            random_drift: false,
            picture: Source::Shapes,
            motion: MotionChoice::GridVectors,
            mosh_on: true,
            freeze: false,
            source_fps: 30.0,
            auto_iframe: 4.0,
            params: MoshParams {
                drift: 0.0,
                drift_mode: DriftMode::Zoom,
                block_size: 1.0,
                entropy: 0.0,
                ..MoshParams::default()
            },
            transition: TransitionParams {
                hold: 0.9,
                fade_out: 0.58,
                residual: 0.16,
                ..TransitionParams::default()
            },
            transition_secs: 1.2,
        }
    }
}

struct SourcePass {
    pass: DrawPass,
    draw_list: DrawList,
    tex: Texture,
}

impl SourcePass {
    fn new(cx: &mut Cx) -> Self {
        Self {
            pass: DrawPass::new(cx),
            draw_list: DrawList::new(cx),
            tex: Texture::new_with_format(
                cx,
                TextureFormat::RenderRGBAf16 {
                    size: TextureSize::Fixed {
                        width: SRC_W,
                        height: SRC_H,
                    },
                    initial: true,
                },
            ),
        }
    }

    fn begin(&mut self, cx: &mut Cx2d) -> Rect {
        let size = dvec2(SRC_W as f64, SRC_H as f64);
        self.pass.set_size(cx, size);
        self.pass.clear_color_textures(cx.cx);
        self.pass.set_color_texture(
            cx,
            &self.tex,
            DrawPassClearColor::ClearWith(vec4(0.0, 0.0, 0.0, 1.0)),
        );
        cx.begin_pass(&self.pass, Some(1.0));
        self.pass.set_size(cx, size);
        self.pass.set_dpi_factor(cx, 1.0);
        self.draw_list.begin_always(cx);
        let pass_size = cx.current_pass_size();
        cx.begin_root_turtle(pass_size, Layout::flow_overlay());
        Rect {
            pos: dvec2(0.0, 0.0),
            size,
        }
    }

    fn end(&mut self, cx: &mut Cx2d) {
        cx.end_pass_sized_turtle();
        self.draw_list.end(cx);
        cx.end_pass(&self.pass);
    }
}

struct Sources {
    grid: SourcePass,
    grid_vectors: SourcePass,
    shapes: SourcePass,
}

struct RunningTransition {
    from: Source,
    to: Source,
    start: f64,
    /// The engine has shown the incoming clip's keyframe.
    landed: bool,
    /// VJ mode: the crossfader position this leg started at, and the end
    /// (0 or 1) it heads for. Turning the crossfader around starts a new
    /// leg from what is on screen.
    leg_from: f32,
    leg_end: f32,
    /// The crossfader scrubs the drift: 1 playing it forward (away from
    /// the resting clip), -1 backward (toward it).
    drift_sign: f32,
    /// The leg starts from a mosh already on screen (the crossfader turned
    /// around): it repairs toward its clip from the start, no pure-mosh
    /// hold.
    turned: bool,
}

#[derive(Script, ScriptHook, Widget)]
pub struct MoshStage {
    #[uid]
    uid: WidgetUid,
    #[walk]
    walk: Walk,
    #[layout]
    layout: Layout,
    #[redraw]
    #[live]
    draw_view: DrawTexView,
    #[live]
    draw_grid: DrawGridScene,
    #[live]
    draw_shapes: DrawShapesScene,
    #[live]
    mosh: Datamosh,
    #[rust]
    sources: Option<Sources>,
    #[rust]
    next_frame: NextFrame,
    #[rust]
    area: Area,
    #[rust]
    settings: StageSettings,
    /// Wall clock of the animation, seconds.
    #[rust]
    time: f64,
    #[rust]
    last_tick: Option<f64>,
    /// The time of the source frame currently rendered, and of the one
    /// before it (the vectors point back to that one).
    #[rust]
    src_time: Option<f64>,
    #[rust]
    prev_src_time: f64,
    #[rust]
    last_iframe: f64,
    #[rust]
    iframe_requested: bool,
    #[rust]
    transition: Option<RunningTransition>,
    /// Set when a transition changed the picture source, for the panel.
    #[rust]
    picture_changed: Option<Source>,
    /// The demo's Random drift: the pattern currently standing in.
    #[rust]
    /// Pattern and sign (0 = no drift at all).
    drift_pick: Option<(DriftMode, f32)>,
    #[rust]
    rng: u32,
    /// VJ mode's crossfader, 0..1, where the transition is. Its two ends
    /// are the two clips: leaving the end the picture rests at starts a
    /// transition, reaching the other end lands it, coming back cancels it.
    /// It glides toward `crossfade_target` like a motorised fader.
    #[rust]
    crossfade: f32,
    /// Where the slider (or the transition button) wants the crossfader.
    #[rust]
    crossfade_target: f32,
    /// The end (0 or 1) where the current picture rests.
    #[rust]
    crossfade_rest: f32,
    #[rust]
    crossfade_tick: Option<f64>,
    /// The transition button is moving the crossfader: the slider follows.
    #[rust]
    wiping: bool,
    /// Set when the crossfader moved by itself, for the panel.
    #[rust]
    crossfade_moved: bool,
    /// The crossfader's travel since the decoder last stepped, in
    /// motion-clip frames at the transition's pace: the drift it scrubbed.
    #[rust]
    drift_scrub: f32,
}

impl MoshStage {
    pub fn settings(&self) -> StageSettings {
        self.settings
    }

    pub fn set_settings(&mut self, settings: StageSettings) {
        let was_random = self.random_drift();
        if settings.vj != self.settings.vj {
            // A transition never crosses between the crossfader and the
            // timed button: drop it and park the crossfader on the picture.
            self.transition = None;
            self.wiping = false;
            self.crossfade = self.crossfade_rest;
            self.crossfade_target = self.crossfade_rest;
            self.crossfade_tick = None;
            self.crossfade_moved = true;
            self.mosh.end_transition();
        }
        self.settings = settings;
        // Random picks when it is switched on (in VJ mode: when the slider
        // ARRIVES at the end).
        if !was_random && self.random_drift() {
            self.roll_drift();
        }
        self.push_params();
    }

    fn random_drift(&self) -> bool {
        if self.settings.vj {
            self.settings.mixer.drift_slot() == Mixer::RANDOM_SLOT
        } else {
            self.settings.random_drift
        }
    }

    /// The engine's parameters: the full panel's, or in VJ mode with the
    /// mixer sliders mapped onto them.
    fn push_params(&mut self) {
        let settings = self.settings;
        let random = self.drift_pick.unwrap_or((DriftMode::None, 0.0));
        let mut params = settings.params;
        if settings.vj {
            let mixer = settings.mixer;
            let pick = match mixer.drift_slot() {
                Mixer::RANDOM_SLOT => random,
                slot => Mixer::drift_for_slot(slot),
            };
            // The pattern, and the amount times 1, -1 or 0.
            params.drift_mode = pick.0;
            params.drift = mixer.amount * pick.1;
            params.block_size = mixer.block_size();
            params.entropy = mixer.dirty;
            if let Some(tr) = &self.transition {
                params.drift *= tr.drift_sign;
            }
        } else if settings.random_drift {
            params.drift_mode = random.0;
            params.drift *= random.1;
        }
        self.mosh.set_params(params);
    }

    /// The transition's parameters: the full panel's, or in VJ mode with
    /// the mixer's dirtiness as incoming residual and 1 - hold, and the
    /// incoming clip always following the drift: the crossfader sets how
    /// far the drift has displaced A, and B carries the reverse of what is
    /// left, so at B's end B is not displaced at all.
    fn transition_params(&self) -> TransitionParams {
        let mut transition = self.settings.transition;
        if self.settings.vj {
            transition.residual = self.settings.mixer.dirty;
            transition.hold = 1.0 - self.settings.mixer.dirty;
            transition.follow_drift = true;
        }
        // Turned around mid-way, the intra refresh and heal repair toward
        // the clip all the way back instead of after a hold.
        if self.transition.as_ref().is_some_and(|tr| tr.turned) {
            transition.hold = 0.0;
        }
        transition
    }

    /// The full panel's Random drift picks again at every cut.
    fn reroll_drift(&mut self) {
        if !self.settings.vj && self.settings.random_drift {
            self.roll_drift();
            self.push_params();
        }
    }

    /// A new random drift among the slider's own settings (none, or any
    /// pattern either way round), never the same as the last one.
    fn roll_drift(&mut self) {
        let mut x = self.rng ^ (self.time * 1000.0) as u32 ^ 0x2545_f491;
        loop {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let pick = Mixer::drift_for_slot(x as usize % Mixer::RANDOM_SLOT);
            if Some(pick) != self.drift_pick {
                self.drift_pick = Some(pick);
                break;
            }
        }
        self.rng = x;
    }

    pub fn request_iframe(&mut self) {
        self.iframe_requested = true;
    }

    /// Move the crossfader by hand (VJ mode); the transition follows at its
    /// own pace. Takes over from the transition button.
    pub fn set_crossfade(&mut self, value: f32) {
        self.wiping = false;
        self.crossfade_target = value.clamp(0.0, 1.0);
    }

    /// Where the crossfader moved by itself, once, for the panel.
    pub fn take_crossfade(&mut self) -> Option<f32> {
        std::mem::take(&mut self.crossfade_moved).then_some(self.crossfade)
    }

    /// Glide the crossfader toward its target, and start or cancel its
    /// transition.
    fn update_crossfade(&mut self) {
        // A motorised fader: the transition moves toward the slider at its
        // own pace (a full travel takes the duration), so a flick of the
        // slider plays like the button, a slow drag slower, and a reversal
        // turns smoothly.
        let dt = self.crossfade_tick.map_or(0.0, |tick| (self.time - tick).max(0.0));
        self.crossfade_tick = Some(self.time);
        let pace = (dt / self.settings.transition_secs.max(0.1)) as f32;
        let delta = (self.crossfade_target - self.crossfade).clamp(-pace, pace);
        self.crossfade += delta;
        // The drift is scrubbed by the crossfader, like a video of it: it
        // plays as far as the crossfader travels and stands still with it.
        let pace_frames = self.settings.transition_secs.max(0.1) * self.settings.source_fps.max(1.0);
        self.drift_scrub += delta.abs() * pace_frames as f32;
        if self.wiping {
            self.crossfade_moved = true;
            self.wiping = self.crossfade != self.crossfade_target;
        }
        let fader = self.crossfade;
        let rest = self.crossfade_rest;
        let picture = self.settings.picture;
        let clip_at = |end: f32| if end == rest { picture } else { picture.other() };
        let heading = (self.crossfade_target - fader).signum();
        match &self.transition {
            None if (fader - rest).abs() > 1e-4 => {
                // Off the resting end: a leg toward the other clip.
                self.transition = Some(RunningTransition {
                    from: picture,
                    to: picture.other(),
                    start: self.time,
                    landed: false,
                    leg_from: rest,
                    leg_end: 1.0 - rest,
                    drift_sign: 1.0,
                    turned: false,
                });
                self.push_params();
            }
            Some(tr) if !tr.landed && self.crossfade_target != fader => {
                if heading != (tr.leg_end - tr.leg_from).signum() {
                    // Turned around: a new leg from exactly what is on
                    // screen to the clip at the other end, over the travel
                    // that is left, so it heals and lands there smoothly.
                    let end = 1.0 - tr.leg_end;
                    self.transition = Some(RunningTransition {
                        from: tr.to,
                        to: clip_at(end),
                        start: self.time,
                        landed: false,
                        leg_from: fader,
                        leg_end: end,
                        // Back toward the resting clip, the drift plays back.
                        drift_sign: if end == rest { -1.0 } else { 1.0 },
                        turned: true,
                    });
                    self.drift_scrub = 0.0;
                    self.mosh.keyframe_from_output();
                    self.push_params();
                }
            }
            _ => {}
        }
    }

    /// Cut to the other source with a datamosh transition. In VJ mode the
    /// crossfader glides to its other end instead, and the slider with it.
    pub fn start_transition(&mut self) {
        if self.settings.vj {
            self.crossfade_target = 1.0 - self.crossfade_rest;
            self.wiping = true;
            return;
        }
        if self.transition.is_some() {
            return;
        }
        self.reroll_drift();
        let from = self.settings.picture;
        self.transition = Some(RunningTransition {
            from,
            to: from.other(),
            start: self.time,
            landed: false,
            leg_from: 0.0,
            leg_end: 1.0,
            drift_sign: 1.0,
            turned: false,
        });
    }

    /// The picture source a finished transition switched to, once.
    pub fn take_picture_changed(&mut self) -> Option<Source> {
        self.picture_changed.take()
    }

    fn source_tex(sources: &Sources, source: Source) -> Texture {
        match source {
            Source::Grid => sources.grid.tex.clone(),
            Source::Shapes => sources.shapes.tex.clone(),
        }
    }

    /// Render the sources for source time `t` (and the flight's vectors
    /// back to `prev`), declaring them upstream of the engine.
    fn render_sources(&mut self, cx: &mut Cx2d, t: f64, prev: f64) {
        let Some(sources) = self.sources.as_mut() else {
            return;
        };
        let aspect = SRC_W as f32 / SRC_H as f32;
        self.draw_grid.time = t as f32;
        self.draw_grid.prev_time = prev as f32;
        self.draw_grid.aspect = aspect;
        for (pass, vectors) in [(&mut sources.grid, 0.0), (&mut sources.grid_vectors, 1.0)] {
            let r = pass.begin(cx);
            self.draw_grid.out_vectors = vectors;
            self.draw_grid.draw_abs(cx, r);
            pass.end(cx);
            self.mosh.depends_on(&pass.pass);
        }
        self.draw_shapes.time = t as f32;
        self.draw_shapes.aspect = aspect;
        let r = sources.shapes.begin(cx);
        self.draw_shapes.draw_abs(cx, r);
        sources.shapes.end(cx);
        self.mosh.depends_on(&sources.shapes.pass);
    }

    /// Tell the engine what this display frame is: a transition frame, a
    /// clean frame, or a mosh step (only when the sources advanced, by
    /// `frames` source frames).
    fn feed(&mut self, frames: u32) {
        let advanced = frames > 0;
        let Some(sources) = self.sources.as_ref() else {
            return;
        };
        let settings = self.settings;
        let transition = self.transition_params();
        let fader = self.crossfade;
        if let Some(tr) = self.transition.as_mut() {
            let secs = settings.transition_secs.max(0.1);
            // The decoder steps once per source frame: the frames still to
            // come before the end. The crossfader gets there at the
            // duration's pace when it heads for the end.
            let fps = settings.source_fps.max(1.0);
            let frames_until = |end: f64| ((end * fps).floor() - (self.time * fps).floor()).max(0.0);
            let timing = if settings.vj {
                // Along the leg; never 0, which would key the outgoing clip
                // over a leg that starts from the screen. The drift is the
                // travel scrubbed since the last step, and what is left of
                // the leg in frames at the transition's pace.
                let span = tr.leg_end - tr.leg_from;
                TransitionTiming {
                    progress: ((fader - tr.leg_from) / span).clamp(1e-4, 1.0),
                    steps_left: ((tr.leg_end - fader).abs() as f64 * secs * fps) as f32,
                    frames,
                    drift_frames: if advanced {
                        std::mem::take(&mut self.drift_scrub)
                    } else {
                        0.0
                    },
                }
            } else {
                let progress = ((self.time - tr.start) / secs) as f32;
                TransitionTiming::timed(progress, frames_until(tr.start + secs) as f32, frames)
            };
            let from = Self::source_tex(sources, tr.from);
            let to = Self::source_tex(sources, tr.to);
            let phase = self.mosh.drive_transition(&from, &to, &transition, timing);
            if phase == TransitionPhase::After {
                tr.landed = true;
            }
            return;
        }
        if settings.transition_mode {
            // Waiting for the cut: the current clip clean, the motion
            // history already following the clip that will come in.
            let from = Self::source_tex(sources, settings.picture);
            let to = Self::source_tex(sources, settings.picture.other());
            self.mosh.drive_transition(
                &from,
                &to,
                &transition,
                TransitionTiming::timed(0.0, 0.0, frames),
            );
            return;
        }
        self.mosh.end_transition();
        let picture = Self::source_tex(sources, settings.picture);
        self.mosh.set_picture(Some(&picture));
        if !advanced {
            if self.iframe_requested {
                self.iframe_requested = false;
                self.mosh.keyframe();
                self.reroll_drift();
            }
            return;
        }
        match settings.motion {
            // Freezing keeps the motion history out of it: the last field
            // repeats as it is.
            _ if settings.freeze && settings.mosh_on => self.mosh.repeat_step(),
            MotionChoice::GridVectors => self.mosh.push_motion_vectors(
                &sources.grid_vectors.tex,
                VectorFormat::uv(VectorKind::Forward),
                Some(&sources.grid.tex),
            ),
            MotionChoice::GridEstimated => self.mosh.push_motion_frame(&sources.grid.tex),
            MotionChoice::ShapesEstimated => self.mosh.push_motion_frame(&sources.shapes.tex),
        }
        let auto =
            settings.auto_iframe > 0.0 && self.time - self.last_iframe >= settings.auto_iframe;
        if !settings.mosh_on || self.iframe_requested || auto {
            if settings.mosh_on {
                self.reroll_drift();
            }
            self.iframe_requested = false;
            self.last_iframe = self.time;
            self.mosh.keyframe();
        }
    }

    /// Fit `aspect` inside `outer`, centred.
    fn fit(outer: Rect, aspect: f64) -> Rect {
        let mut size = outer.size;
        if size.x / size.y.max(1.0) > aspect {
            size.x = size.y * aspect;
        } else {
            size.y = size.x / aspect;
        }
        Rect {
            pos: outer.pos + (outer.size - size) * 0.5,
            size,
        }
    }
}

impl Widget for MoshStage {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        if let Some(ne) = self.next_frame.is_event(event) {
            if let Some(last) = self.last_tick {
                // Clamp the step so a stall does not jump the animation.
                self.time += (ne.time - last).clamp(0.0, 0.1);
            }
            self.last_tick = Some(ne.time);
            let landed = self.transition.as_ref().is_some_and(|tr| tr.landed);
            if let Some(tr) = landed.then(|| self.transition.take()).flatten() {
                self.settings.picture = tr.to;
                self.picture_changed = Some(tr.to);
                self.last_iframe = self.time;
                self.mosh.end_transition();
                if self.settings.vj {
                    self.crossfade_rest = tr.leg_end;
                    self.push_params();
                }
            }
            self.area.redraw(cx);
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        cx.begin_turtle(walk, self.layout);
        let rect = cx.turtle().rect();
        if self.sources.is_none() {
            self.sources = Some(Sources {
                grid: SourcePass::new(cx.cx),
                grid_vectors: SourcePass::new(cx.cx),
                shapes: SourcePass::new(cx.cx),
            });
            self.mosh.set_frame_size(SRC_W, SRC_H);
            self.push_params();
        }
        // The sources run at their own frame rate; the decoder steps only
        // when they have a new frame.
        let fps = self.settings.source_fps.max(1.0);
        let t = (self.time * fps).floor() / fps;
        let advanced = self.src_time != Some(t);
        let mut frames = 0;
        if advanced {
            self.prev_src_time = self.src_time.unwrap_or(t);
            self.src_time = Some(t);
            let prev = self.prev_src_time;
            // A slow display frame can cover several source frames.
            frames = (((t - prev) * fps).round() as u32).max(1);
            self.render_sources(cx, t, prev);
        }
        if self.settings.vj {
            self.update_crossfade();
        }
        self.feed(frames);
        self.mosh.render(cx);

        let main = Self::fit(rect, SRC_W as f64 / SRC_H as f64);
        if let Some(out) = self.mosh.output_texture() {
            self.draw_view.border = 0.0;
            self.draw_view.draw_vars.set_texture(0, &out);
            self.draw_view.draw_abs(cx, main);
        }
        if let Some(sources) = self.sources.as_ref() {
            // Picture bottom-left, motion bottom-right; in VJ mode the two
            // decks, A (the crossfader's left end) and B (its right end),
            // which stay put like a VJ mixer's.
            let thumb = dvec2(main.size.x * 0.22, main.size.y * 0.22);
            let margin = 10.0;
            let y = main.pos.y + main.size.y - thumb.y - margin;
            let (picture, motion) = if self.settings.vj {
                let rest = self.crossfade_rest;
                let at = |end: f32| {
                    if end == rest {
                        self.settings.picture
                    } else {
                        self.settings.picture.other()
                    }
                };
                (
                    Self::source_tex(sources, at(0.0)),
                    Self::source_tex(sources, at(1.0)),
                )
            } else {
                let picture = match &self.transition {
                    Some(tr) => Self::source_tex(sources, tr.to),
                    None => Self::source_tex(sources, self.settings.picture),
                };
                let motion = match self.settings.motion {
                    MotionChoice::GridVectors | MotionChoice::GridEstimated => {
                        sources.grid.tex.clone()
                    }
                    MotionChoice::ShapesEstimated => sources.shapes.tex.clone(),
                };
                (picture, motion)
            };
            self.draw_view.border = 1.0;
            for (tex, x) in [
                (picture, main.pos.x + margin),
                (motion, main.pos.x + main.size.x - thumb.x - margin),
            ] {
                self.draw_view.draw_vars.set_texture(0, &tex);
                self.draw_view.draw_abs(
                    cx,
                    Rect {
                        pos: dvec2(x, y),
                        size: thumb,
                    },
                );
            }
        }
        cx.end_turtle_with_area(&mut self.area);
        self.next_frame = cx.new_next_frame();
        DrawStep::done()
    }
}
