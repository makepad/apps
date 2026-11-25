//! `VjFxView` — the VJ-effect host widget.
//!
//! A normal makepad widget (registered like every other) that owns one
//! offscreen 3D pass + an optional post chain, exactly the `VjMeshView`
//! embedding pattern. Load a document with [`VjFxView::set_effect_source`];
//! the widget then runs it forever off its own `NextFrame` clock.
//!
//! Per frame (the ONLY per-frame work — the splash interpreter never runs
//! here except the emitters engine's bounded `frame:` tick):
//!   1. advance clocks, build the [`Signals`] vector
//!   2. evaluate the document's compiled bindings into uniform values
//!   3. run the engine's `regen` (usually a no-op) + the emitters tick
//!   4. draw the scene pass, then the post chain, then present
//!
//! Two hosting modes, mirroring the mesh slot:
//!   * `composite: true` (default, the gallery): the final texture is drawn
//!     onto the widget rect.
//!   * `composite: false` (VJ slot mode): the host pulls
//!     [`VjFxView::output_texture`] every frame and composites it itself
//!     (`VideoProgram` style). Re-fetch per frame: a feedback chain
//!     ping-pongs its output texture identity.
//!
//! Beat: the host feeds [`VjFxView::set_beat`] from its clock (the VJ's
//! `BeatClock::position_at`) and [`VjFxView::set_signals`] with audio
//! energies; without a host the widget free-runs at [`VjFxView::set_bpm`]
//! (default 120) so effects always pulse.

use super::audio_tex::{bind_frame, FrameUniforms};
use makepad_audio_reactive::AudioFrame;
use super::doc::{EffectDoc, GrowMode, Origin};
use super::engines::{CamPose, Engine};
use super::view_gizmo::{flat_is_identity, flat_tiles, flat_view_uv, mirror_uv, override_pose, GizmoKind, ViewOverride};
use super::engine_kit::DrawVjFxBase;
use super::depth_host::DepthHost;
use super::gradient_wipe::{WipeHost, WipeImage};
use std::sync::Arc;
use makepad_kinetic_type_live::KineticHost;
use makepad_kinetic_type_live::{CameraOver, Karaoke, KineticCamera, KineticFrame, ScreenOver};
use super::expr::{Signals, USER_SLOTS};
use makepad_geom3d::fx_mesh::FxMesh;
use super::graph_post::PostRun;
use makepad_render_graph::Accumulator;
use super::shaders::*;
use super::text_feed::{self, PickCache, TextFeed, TextOverride, TextPick, TextRequest};
use super::timeline::{cycle_secs_at, FxFeed};
use super::text_sources::TextSources;
use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.widgets.*

    mod.widgets.VjFxViewBase = #(VjFxView::register_widget(vm))
    mod.widgets.VjFxView = set_type_default() do mod.widgets.VjFxViewBase{
        width: Fill
        height: Fill
    }
}

/// Offscreen resolution for slot mode (independent of the widget rect, the
/// mesh slot's convention).
const SLOT_PASS: DVec2 = dvec2(1280.0, 720.0);

/// The host zoom's range ([`VjFxView::set_zoom`]): out to half, in to twice.
pub const ZOOM_MIN: f32 = 0.5;
pub const ZOOM_MAX: f32 = 2.0;

/// THE ZOOM DOLLY: the eye moves along its line to the target, its distance
/// divided by `zoom` (2 = twice as close, 0.5 = twice as far); the target,
/// the up direction and the lens stay. `zoom` is clamped to the host range
/// and a non-finite one is stock.
pub fn zoom_pose(pose: CamPose, zoom: f32) -> CamPose {
    let zoom = if zoom.is_finite() { zoom.clamp(ZOOM_MIN, ZOOM_MAX) } else { 1.0 };
    if (zoom - 1.0).abs() <= 1e-6 {
        return pose;
    }
    let t = pose.target;
    let e = pose.eye;
    CamPose {
        eye: vec3f(t.x + (e.x - t.x) / zoom, t.y + (e.y - t.y) / zoom, t.z + (e.z - t.z) / zoom),
        target: t,
        fov: pose.fov,
    }
}

/// THE ZOOM UV of the two-deck transition, exactly its shader's law
/// (kits/transition.splash): `uv = (uv - 0.5) / zoom + 0.5`, clamped to
/// the frame. The deck families without a camera (screen, grid, fluid)
/// read the zoom with the rest of the flat view instead
/// ([`super::view_gizmo::flat_view_uv`], not clamped: [`VjFxView::is_2d`]).
pub fn zoom_uv(uv: [f32; 2], zoom: f32) -> [f32; 2] {
    let zoom = if zoom.is_finite() { zoom.clamp(ZOOM_MIN, ZOOM_MAX) } else { 1.0 };
    uv.map(|c| ((c - 0.5) / zoom + 0.5).clamp(0.0, 1.0))
}

/// The flat view a frame draws with ([`VjFxView::flat_view`]): whether it
/// carries the zoom (the raymarcher keeps the zoom as its dolly and takes
/// only the turn and the move in its image plane). Past the frame's edge
/// every flat view folds the effect's uv back in by mirror tiling.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FlatView {
    scales: bool,
}


#[derive(Script, ScriptHook, WidgetRef, WidgetRegister)]
pub struct VjFxView {
    #[uid]
    uid: WidgetUid,
    #[source]
    source: ScriptObjectRef,
    #[walk]
    walk: Walk,
    #[layout]
    layout: Layout,

    // Mesh-family shaders (one per engine family).
    #[live]
    #[live]
    #[live]
    #[live]
    #[live]
    #[live]
    /// Every family written as a kit (engine_kit.rs) draws through this
    /// one, with the kit's shader applied.
    #[live]
    draw_kit: DrawVjFxBase,
    #[live]
    #[live]
    #[live]
    #[live]
    #[live]
    /// THE CONTENT BACKDROP (shaders.rs): one far-plane quad of the channel
    /// video drawn UNDER the sparse-geometry families, so "the video is
    /// playing" reads at a glance instead of surviving only as a tint.
    /// Skipped entirely unless real content is bound AND the family asks
    /// for it — `content: 0` and standalone stay bit-exact classic.
    #[live]
    draw_backdrop: DrawVjFxBackdrop,
    // The present quad (the post is the document's render graph).
    #[live]
    draw_present: DrawVjFxPresent,
    /// The time ring's tile write: a raw copy, never blended (shaders.rs).
    #[live]
    draw_ring: DrawVjFxRingWrite,

    /// Draw the final texture onto the widget rect. Slot views turn this
    /// off and composite `output_texture()` themselves.
    #[live(true)]
    composite: bool,

    #[new]
    pass: DrawPass,
    #[new]
    draw_list: DrawList,
    #[new]
    color_texture: Texture,
    #[new]
    depth_texture: Texture,

    #[rust]
    area: Area,
    #[rust(false)]
    initialized: bool,
    #[rust]
    next_frame: NextFrame,

    #[rust]
    doc: Option<EffectDoc>,
    #[rust]
    mesh: FxMesh,
    #[rust]
    geometry: Option<Geometry>,
    /// The content backdrop's own geometry: one clip-space quad, built once.
    #[rust]
    backdrop_geometry: Option<Geometry>,
    #[rust]
    post: PostRun,
    #[rust]
    out_texture: Option<Texture>,
    /// The live seam: a prebuilt mesh waits for its one upload.
    #[rust]
    live_upload: bool,
    /// For a mesh rebuilt every frame: the bytes no frame's upload may pass
    /// ([`super::prepare::clip_mesh`]), and the most any frame built before
    /// that (what a host charges as the mesh grows).
    #[rust]
    mesh_cap: Option<usize>,
    #[rust]
    mesh_high: usize,
    /// The live seam: keep the first stand-in input instead of redrawing it.
    #[rust]
    static_fallback: bool,
    /// Whether the last frame encoded the scene pass (see `live_passes`).
    #[rust]
    live_scene_pass: bool,
    /// This view's entry in the device-wide GPU ledger, and what it holds
    /// now: the scene's targets and the graph's ([`Self::admit_gpu`]).
    #[rust]
    gpu_doc: Option<makepad_widgets::makepad_platform::gpu_admission::GpuDocument>,
    /// LOCKED-TIME MOTION BLUR (a document's `MotionBlur{}` under a host
    /// clock, [`Self::set_time`]): the sub-frame accumulator, the frame it
    /// is averaging (time, beat, shutter seconds), whether the host set the
    /// clock, whether the last output is the finished average, and the
    /// span of passes the last sub-frame recorded.
    #[rust]
    accum: Accumulator,
    #[rust]
    accum_frame: Option<(f64, f64, f64)>,
    #[rust]
    host_clock: bool,
    #[rust(true)]
    exact: bool,
    #[rust]
    live_span: Option<(DrawPassId, DrawPassId)>,
    #[rust]
    gather_wait: bool,
    /// Draws a kit's hairlines (`lines:`), made on first use.
    #[rust]
    line_renderer: Option<makepad_render_lines::LineRenderer>,
    #[rust]
    gpu_hold: Option<(u64, makepad_widgets::makepad_platform::gpu_admission::GpuReservation)>,
    /// The paint the scene pass was last recorded in: the graph is linked
    /// after it only when both are recorded in the same paint (the capture
    /// tool records them a paint apart).
    #[rust]
    scene_paint: Option<u64>,
    /// Repaint in which the last live frame was recorded. History cannot
    /// advance again until that entire submission has painted cleanly.
    #[rust]
    live_submission: Option<u64>,
    /// Slot-mode pass size override (default [`SLOT_PASS`]): a thumbnail
    /// host renders small, the program slot renders full size.
    #[rust]
    slot_size: Option<DVec2>,
    /// Mesh bounds captured at build (l-systems auto-frame from them).
    #[rust]
    bounds: Option<(Vec3f, Vec3f)>,

    // Clock. `local_time` is document time (already speed-scaled).
    #[rust]
    last_time: Option<f64>,
    #[rust]
    local_time: f64,
    #[rust]
    frame_dt: f32,
    /// Continuous beat position; advanced by the internal clock unless the
    /// host feeds `set_beat`.
    #[rust]
    beat_pos: f64,
    #[rust(120.0f64)]
    bpm: f64,
    #[rust]
    host_beat: bool,
    /// DETERMINISTIC CAPTURE (parity harness — [`VjFxView::set_capture`]):
    /// (fixed dt, frame budget). `None` = the free-running wall clock.
    #[rust]
    capture: Option<(f64, u32)>,
    /// Frames advanced since the last document load in capture mode.
    #[rust]
    capture_frame: u32,
    /// Audio levels fed by the host ([energy, bass, mid, high]); zero until
    /// something feeds them (the contract exists ahead of the wiring).
    #[rust]
    audio: [f32; 4],
    /// THE HIT SIGNALS from the bus: (kick, snare, hat, loud), + lift.
    #[rust]
    hit: [f32; 4],
    #[rust]
    lift: f32,
    #[rust]
    stereo: bool,
    /// Auto-gained (bass, mid, high, rms).
    #[rust]
    norm: [f32; 4],
    /// Song form (drop, section).
    #[rust]
    form: [f32; 2],
    /// Integral of loudness over document time (wraps at 4096).
    #[rust]
    travel: f64,
    /// How hard the kick hit on the current beat (latched per beat).
    #[rust]
    beat_hit: f32,
    #[rust]
    beat_hit_index: f64,
    /// Integrated yaw for a BOUND `cam_orbit` (a rate), and the angle
    /// offset the last `cam_cut` re-seeded.
    #[rust]
    cam_yaw: f32,
    #[rust]
    cam_cut_offset: f32,
    #[rust]
    cam_cut_prev: f32,
    #[rust]
    cam_cut_count: u32,
    /// THE AUDIO PICTURE the whole engines layer samples (`audio_tex.rs`):
    /// the live spectrogram/waveform texture plus its layout uniforms, fed
    /// by the host every frame. `None` = no analysis running; every shader
    /// helper still returns a legal silent reading.
    #[rust]
    audio_bind: Option<AudioFrame>,

    /// Host overrides for the document's `p0..p11` user params (the effect
    /// slots' general knobs). `None` leaves the document's own — possibly
    /// music-bound — value in charge.
    #[rust]
    user_override: [Option<f32>; USER_SLOTS],
    /// THE COLOUR OVERRIDE ([`VjFxView::set_color_override`]): four
    /// colours in the document's order bg, a, b, c that the view draws
    /// with in place of the document's palette. `None` = the document's.
    #[rust]
    color_override: Option<[Vec4f; 4]>,
    /// A changed override not drawn yet: the next event asks for a frame,
    /// so a view whose clock is not ticking shows the change too.
    #[rust]
    color_redraw: bool,
    /// Host multiplier on the document's own clock (the slots' SPD knob).
    #[rust(1.0f32)]
    speed_scale: f32,
    /// THE HOST ZOOM (the slots' and decks' ZOOM knob), 0.5..2, 1 = stock:
    /// a dolly toward the target for every camera, a uv scale about the
    /// centre for the camera-less families ([`VjFxView::set_zoom`]).
    #[rust(1.0f32)]
    zoom: f32,
    /// THE VIEW OVERRIDE (the deck monitor's gizmo): a turn of the scene
    /// about the camera's target and a camera-space pan, applied after the
    /// document camera and the host zoom ([`override_pose`]). Identity =
    /// the stock picture. A document without a camera ([`Self::is_2d`])
    /// reads its roll and pan in the plane (the flat view).
    #[rust]
    view_override: ViewOverride,
    /// The scene pass's width over its height, as the last frame drew it:
    /// the flat view's square units for the pointer
    /// ([`Self::pointer_host_value`]).
    #[rust(1.7777778f32)]
    pass_aspect: f32,
    /// THE FLAT VIEW'S QUADS ([`flat_tiles`]) a fullscreen kit draws its
    /// frame with while the flat view is off its stock, and what they were
    /// built for (aspect, view, zoom): rebuilt only on a change.
    #[rust]
    flat_geometry: Option<Geometry>,
    #[rust]
    flat_built: Option<(f32, ViewOverride, f32)>,
    /// The hover over this view in the picture's uv as the host last said
    /// ([`VjFxView::set_pointer`]); None without one.
    #[rust]
    pointer: Option<[f32; 2]>,
    /// The pointer's (x, y, dx, dy) as of the last call, in the picture's
    /// uv: the move since the call before.
    #[rust]
    pointer_frame: [f32; 4],

    #[rust]
    input0: Option<Texture>,
    /// Texture input 1: deck B, for the two-deck transition engine. Never
    /// substituted by the fallback — an unbound deck samples black.
    #[rust]
    input1: Option<Texture>,
    /// The built-in ANIMATED stand-in for input 0: every texture-input
    /// effect renders something meaningful with no channel bound (gallery,
    /// thumbnails, empty channels). Beat-aware so even the dummy pulses.
    #[rust]
    fallback_input: Option<Texture>,
    #[rust]
    fallback_data: Vec<u32>,

    #[rust(true)]
    live: bool,
    #[rust]
    paused: bool,
    /// HOST-DRIVEN CLOCK (the thumbnail renderer, fx_thumbs.rs): the widget
    /// stops advancing its own clock on `NextFrame` and moves exactly the
    /// document time a [`VjFxView::tick_manual`] call asks for. That lets a
    /// host render a fixed span of document time as fast as the GPU allows
    /// (and identically on any machine) instead of in wall-clock real time.
    #[rust]
    manual_clock: bool,

    // -- THE CYCLE (effects/timeline.rs, "The three clocks"): the one
    // clock a deck transport drives. Run time and the beat never are.
    /// The cycle a touched deck transport hands the view each frame
    /// ([`VjFxView::set_cycle`]); `None` derives it from the view's own run
    /// time, folded into the period. A load or a clear drops it.
    #[rust]
    cycle_feed: Option<FxFeed>,
    /// THE RUN TIME LEVER (rigs only: the gallery's `VJFX_TIME`): run time
    /// held at this many document seconds ([`VjFxView::hold_run_time`]).
    /// A load or a clear drops it.
    #[rust]
    run_hold: Option<f64>,

    /// Status line: what loaded, its cost, any document warnings.
    #[rust]
    pub status: String,
    /// CPU cost of the last mesh regen (ms).
    #[rust]
    pub regen_ms: f32,
    /// Cost of the last frame tick (ms) + instructions used.
    #[rust]
    pub tick_ms: f32,
    #[rust]
    pub tick_instructions: u64,
    /// Last frame-tick error (kept loud in the status, never a stall).
    #[rust]
    pub tick_error: Option<String>,
    /// Which shader family currently carries document hook overrides, so
    /// the next load can restore that shader to its registered base first.
    #[rust]
    hooked_kind: Option<LiveId>,

    /// The sequential bake path's staged scene (sig, chain input) awaiting
    /// its chain beat — see [`VjFxView::seq_scene_step`].
    #[rust]
    seq_staged: Option<(Signals, Texture)>,
    /// The sequential path's alternate scene target: scene N+1 encodes
    /// into the OTHER texture while step N's chain still reads this one,
    /// so both may share a paint with no ordering assumption at all.
    #[rust]
    seq_color_alt: Option<Texture>,
    /// Monotonic mesh content version: bumped on every dirty regen, so a
    /// pooled step knows whether its own geometry copy is current.
    #[rust]
    mesh_version: u64,

    // -- KINETIC TYPE (text_feed / kinetic_host) ------------------------------
    /// The host's text channels ([`VjFxView::set_text_feed`]) plus the
    /// rss/file channels this view fills itself; clock/date/bpm resolve
    /// from the wall clock and the beat clock, so a hostless view has them.
    #[rust]
    text_feed: TextFeed,
    /// The rss fetcher and the file reader behind the `rss` / `file` sources.
    #[rust]
    text_sources: TextSources,
    /// The pick revision the kinetic engine last showed; None = a new
    /// document (its first words arrive at time 0 on a locked clock).
    #[rust]
    text_rev: Option<u64>,
    /// The document's kit running (engine "kinetic").
    #[rust]
    kinetic: Option<KineticHost>,
    /// This frame's words for the kit, and when they arrived.
    #[rust]
    kinetic_text: (String, f32, f32),
    /// The memoised picks of the kinetic engine's and the text picture's
    /// requests (text_feed.rs, "Cost"): redone only when a channel, the
    /// slot or the clock second moves.
    #[rust]
    text_pick_engine: PickCache,
    #[rust]
    text_pick_tex: PickCache,
    /// The console's override of the document's text source (a deck's
    /// source picker); `None` = the document's own `text_source`.
    #[rust]
    text_override: Option<TextOverride>,
    /// The console's font for a kinetic document's letters (a deck's font
    /// picker): a font file in place of the kit's own `font:`; `None` = the
    /// kit's.
    #[rust]
    font_override: Option<std::path::PathBuf>,
    /// The text picture behind `input0: "text"` (a kinetic kit drawing the
    /// words flat), made on first use, and when its words arrived.
    #[rust]
    text_picture: Option<KineticHost>,
    #[rust]
    text_picture_rev: Option<u64>,
    #[rust]
    text_picture_at: f32,
    /// This frame's text texture — bound as input0 when the doc asks.
    #[rust]
    text_frame: Option<Texture>,
    /// The document's own status line; text build warnings append to it.
    #[rust]
    status_doc: String,
    /// The depth cloud's host (engine "depthcloud", depth_host.rs): the
    /// picture's trip to the depth model and the points it lays.
    #[rust]
    depth: Option<DepthHost>,
    /// `VJFX_PERF=1`: the frame profiling probe ([`PerfProbe`]).
    #[rust]
    perf: PerfProbe,
    /// THE TIME RING (time_ring.rs) of a document that declares one.
    #[rust]
    ring: Option<super::time_ring::TimeRing>,
    /// The host's limit on ring frames (a thumbnail keeps fewer).
    #[rust]
    ring_cap: Option<u32>,
    /// The ring's write when this frame recorded one: the frame's first
    /// pass, so the host orders the input's producer before it.
    #[rust]
    ring_first: Option<DrawPassId>,
    /// A kinetic document's kit passes when this frame recorded them: the
    /// frame's first passes, ahead of the graph that reads their picture.
    #[rust]
    kit_passes: Option<makepad_kinetic_type_live::KitPasses>,
    /// The host's wipe over the document's ([`VjFxView::set_wipe`]).
    #[rust]
    wipe_override: Option<String>,
    /// The host's wipe image a draw with a `wipe_tex` slot reads
    /// ([`VjFxView::set_wipe_image`], gradient_wipe.rs): host-owned, so it
    /// survives document loads.
    #[rust]
    wipe_image: WipeHost,
}

/// TRAVEL's steady rate per document second and its wrap (the figures
/// `advance_drive` integrates with; a held run time shows the steady part).
const DRIVE_STEADY: f64 = 0.25;
const DRIVE_WRAP: f64 = 4096.0;




impl VjFxView {
    /// Evaluate + load an effect document. `key` names the document slot
    /// (stable per file so re-loading replaces instead of accreting).
    /// Returns the effect name, or the evaluation error. Untrusted unless
    /// the text is a bundled document's ([`EffectDoc::parse`]).
    pub fn set_effect_source(
        &mut self,
        cx: &mut Cx,
        key: &str,
        source: &str,
    ) -> Result<String, String> {
        self.set_effect_source_from(cx, key, source, Origin::Store)
    }

    /// [`VjFxView::set_effect_source`] for a document from `origin`
    /// ([`EffectDoc::parse_from`]).
    pub fn set_effect_source_from(&mut self, cx: &mut Cx, key: &str, source: &str, origin: Origin) -> Result<String, String> {
        let doc = cx.with_vm(|vm| EffectDoc::parse_from(vm, key, source, origin))?;
        Ok(self.install_doc(cx, doc))
    }

    /// Make a parsed document this view's effect: the second half of
    /// [`VjFxView::set_effect_source`], shared with the live path's
    /// [`VjFxView::install_prebuilt`].
    fn install_doc(&mut self, cx: &mut Cx, doc: EffectDoc) -> String {
        let name = doc.name.clone();
        // The document's render graph (targets are allocated on its first
        // frame, for what the passes ask).
        self.post.load(cx, &doc.post);
        // A new document has its own admission entry, reserved on its first frame.
        self.gpu_hold = None;
        self.gpu_doc = None;
        self.live_submission = None;
        self.live_scene_pass = false;
        self.out_texture = None;
        // The kit's draw call lets go of the old ring's texture before the
        // shader changes (its slot is found on the shader that has it); a
        // ring this document reuses is bound again on its first frame. The
        // wipe's texture likewise.
        super::time_ring::TimeRing::unbind(cx, &mut self.draw_kit.draw_vars);
        super::wipe_library::unbind(cx, &mut self.draw_kit.draw_vars);
        // A previous document's hook overrides must not leak into this one:
        // restore that shader family to its registered base first.
        if let Some(kind) = self.hooked_kind.take() {
            self.apply_shader_value(cx, kind, None);
        }
        // Apply the document's shader hooks (a SUBCLASS object of the base
        // shader — validated at parse): recompiles the family's draw shader
        // with the doc's fn overrides.
        if let Some(hooks) = &doc.shader_hooks {
            let value: ScriptValue = hooks.as_object().into();
            let kind = doc.engine.draw_shader();
            self.apply_shader_value(cx, kind, Some(value));
            self.hooked_kind = Some(kind);
        } else {
            // Every kit draws through the one `draw_kit`: a document with
            // no hooks still needs its kit's shader on it.
            self.apply_shader_value(cx, doc.engine.draw_shader(), None);
        }
        let warn = if doc.warnings.is_empty() {
            String::new()
        } else {
            format!(" — {}", doc.warnings.join("; "))
        };
        self.status = format!("{} [{}]{}", name, doc.engine.name(), warn);
        self.status_doc = self.status.clone();
        self.text_rev = None;
        self.text_frame = None;
        self.text_pick_engine = PickCache::default();
        self.text_pick_tex = PickCache::default();
        self.text_picture_rev = None;
        // Glyph records belong to this document, including arriving and dying words.
        self.text_picture = None;
        self.kinetic = match &doc.engine {
            Engine::Kinetic(k) => Some(KineticHost::new(&k.kit, &k.source)),
            _ => None,
        };
        self.depth = match &doc.engine {
            Engine::Kit(e) if e.def.engine == super::depth_host::ENGINE => Some(DepthHost::from_env()),
            _ => None,
        };
        self.show_depth_status();
        self.cycle_feed = None;
        self.run_hold = None;
        // A ring of the document's length (cut to the host's cap); a ring
        // of the same length is reused, forgetting what it held.
        let frames = super::admit::doc_ring_frames(&doc, self.ring_cap);
        self.ring_first = None;
        self.ring = if frames == 0 {
            None
        } else {
            match self.ring.take() {
                Some(mut ring) if ring.frames() == frames.max(2) => {
                    ring.reset();
                    Some(ring)
                }
                _ => Some(super::time_ring::TimeRing::new(cx, frames)),
            }
        };
        self.doc = Some(doc);
        // A document that shows a wipe looks at the wipes folder as it is
        // now, so a file added since the last look is found; a frame then
        // asks the library for the wipe by name, a lookup and never a scan.
        if self.wipe_name().is_some() {
            super::wipe_library::with_library(|library| library.scan());
        }
        self.mesh.forget_high_water();
        self.mesh_cap = None;
        self.mesh_high = 0;
        self.bounds = None;
        self.local_time = 0.0;
        self.last_time = None;
        self.capture_frame = 0;
        // Everything integrated over the previous document's clock starts
        // again with this one: the frame's dt, travel, the orbit and cut
        // camera, the kick latch, the motion-blur frame (the post graph is
        // new: `load`).
        // Otherwise a document's picture depends on what played before it.
        self.frame_dt = 0.0;
        self.travel = 0.0;
        self.cam_yaw = 0.0;
        self.cam_cut_offset = 0.0;
        self.cam_cut_prev = 0.0;
        self.cam_cut_count = 0;
        self.beat_hit = 0.0;
        self.beat_hit_index = 0.0;
        self.accum_frame = None;
        // In capture mode the BEAT restarts with the document too. It
        // otherwise free-runs across the whole app session, which would
        // make a grab depend on how many documents were shown before it —
        // the one thing a deterministic capture must not do.
        if self.capture.is_some() {
            self.beat_pos = 0.0;
        }
        self.tick_error = None;
        self.seq_staged = None;
        self.next_frame = cx.new_next_frame();
        self.area.redraw(cx);
        name
    }

    // -- THE LIVE SEAM (a frame graph host; unused by the ordinary view) ----

    /// Parse a document for a live frame graph and run the admission gate
    /// (`admit.rs`). Nothing is installed: the caller takes the engine out
    /// with [`VjFxView::take_engine`], builds it on a worker
    /// (`prepare::prebuild`) and comes back with
    /// [`VjFxView::install_prebuilt`]. Parsing needs the UI's VM, because a
    /// document may subclass a draw shader; it is bounded and happens once
    /// per document, never per frame.
    pub fn parse_for_live(cx: &mut Cx, key: &str, source: &str) -> Result<EffectDoc, String> {
        Self::parse_for_live_from(cx, key, source, Origin::Store)
    }

    /// [`VjFxView::parse_for_live`] for a document from `origin`: its
    /// kernels run as admitted jobs unless it is a bundled document.
    pub fn parse_for_live_from(cx: &mut Cx, key: &str, source: &str, origin: Origin) -> Result<EffectDoc, String> {
        let doc = cx.with_vm(|vm| EffectDoc::parse_from(vm, key, source, origin))?;
        super::admit::admit(&doc)?;
        Ok(doc)
    }

    /// The document's engine, leaving [`Engine::Taken`] in its place until
    /// [`VjFxView::install_prebuilt`] puts the built one back.
    pub fn take_engine(doc: &mut EffectDoc) -> Engine {
        std::mem::replace(&mut doc.engine, Engine::Taken)
    }

    /// Install a document whose engine was built off this thread. The mesh
    /// is uploaded on the next draw and the engine never runs its first
    /// build here. Returns the effect's name.
    pub fn install_prebuilt(&mut self, cx: &mut Cx, mut doc: EffectDoc, prebuilt: super::prepare::Prebuilt) -> String {
        let per_frame = prebuilt.per_frame;
        doc.engine = prebuilt.engine;
        let name = self.install_doc(cx, doc);
        self.mesh_cap = per_frame.then_some(super::prepare::MAX_PER_FRAME_MESH_BYTES);
        self.mesh = prebuilt.mesh;
        self.bounds = prebuilt.bounds;
        self.mesh_version = self.mesh_version.wrapping_add(1);
        self.live_upload = true;
        name
    }

    /// The most bytes a frame of a mesh rebuilt every frame has built so
    /// far (before any clip): what a host charges as it grows. `None` for a
    /// mesh built once.
    pub fn mesh_high_water(&self) -> Option<u64> {
        self.mesh_cap.map(|_| self.mesh_high as u64)
    }

    /// Hold a per-frame mesh to `bytes` of vertices and indices (a host that
    /// cannot charge it more); `None` leaves it as large as its kernel makes it.
    pub fn set_mesh_cap(&mut self, bytes: Option<usize>) {
        self.mesh_cap = bytes;
    }

    /// Slot mode without a DSL: a view made with `script_new_with_default`
    /// renders offscreen and is composited by its host.
    pub fn set_composite(&mut self, composite: bool) {
        self.composite = composite;
    }

    /// Upload the stand-in for an unbound input once and keep it, instead
    /// of drawing a new 192x192 picture on the CPU every frame. Whether an
    /// input is *bound* is unchanged, so content coupling reads the same.
    pub fn set_static_fallback(&mut self, on: bool) {
        self.static_fallback = on;
    }

    /// Most frames a time ring keeps here (`None` = what the document
    /// asks); set before a document loads.
    pub fn set_ring_cap(&mut self, frames: Option<u32>) {
        self.ring_cap = frames;
    }

    /// THE HOST'S WIPE: `Some(name)` shows that gradient wipe
    /// (wipe_library.rs) in place of the document's `wipe:`, an empty name
    /// shows none (the plain top to bottom), and `None` goes back to the
    /// document's. Kept across documents, as the colour override is; a
    /// document whose shader never calls `wipe_at` shows no difference. A
    /// new name looks at the wipes folder again, so a file added since
    /// (a drop the host imported) is found.
    pub fn set_wipe(&mut self, name: Option<String>) {
        let name = name.map(|name| name.trim().to_string());
        if name != self.wipe_override {
            self.wipe_override = name;
            if self.wipe_name().is_some() {
                super::wipe_library::with_library(|library| library.scan());
            }
        }
    }

    /// The wipe this view shows by name: the host's
    /// ([`VjFxView::set_wipe`]), else the document's; None for none. A name
    /// the folder lacks is still returned (and shows as none).
    pub fn wipe_name(&self) -> Option<String> {
        match &self.wipe_override {
            Some(name) => Some(name.clone()).filter(|name| !name.is_empty()),
            None => self.doc.as_ref().and_then(|doc| doc.wipe.clone()),
        }
    }

    /// THE HOST'S WIPE IMAGE (gradient_wipe.rs), a gradient wipe the host
    /// decoded from a file of its own choosing: `Some(image)` is the wipe a
    /// draw with a `wipe_tex` slot reads when it reads one (a `grid` draw; a
    /// document with a `wipe:` line or `wipe_input: 1`, such as 723 Time
    /// Wipe's `wipe_at`), over the wipe by name ([`VjFxView::set_wipe`] or
    /// the document's `wipe:`); a time ring without a `wipe:` line (720-722)
    /// never takes it. `None` goes back to that, or, on a `grid` draw that
    /// shows no wipe by name, to the built-in sweep from left to right. The
    /// same image again (the same `Arc`) costs a pointer compare, so a host
    /// may set it every tick. Kept across documents; a document that reads
    /// no wipe shows no difference.
    pub fn set_wipe_image(&mut self, wipe: Option<Arc<WipeImage>>) {
        self.wipe_image.set(wipe);
    }

    /// The wipe a kit's draw binds on `wipe_tex` this frame, and its size in
    /// texels: the host's image ([`VjFxView::set_wipe_image`]) on a draw
    /// with the slot that reads a wipe (a `grid` draw, or a document with a
    /// `wipe:` line or `wipe_input: 1`, [`EffectDoc::reads_wipe`]), else the
    /// wipe by name. A time ring with the slot and no such line (720-722)
    /// never takes the image, so a deck's wipe cannot reach it for the
    /// frames before the host hears of the switch. The wipe by name comes
    /// from the library, decoded on its first use and kept; none, or a name
    /// the folder lacks, binds none and `wipe_at` runs top to bottom. The
    /// library is asked only when the shader has a `wipe_tex` slot, so a
    /// document that cannot show a wipe never decodes one. A `grid` draw
    /// always reads one (gradient_wipe.rs): the built-in sweep without
    /// either.
    fn kit_wipe(&mut self, cx: &mut Cx) -> Option<(Texture, (usize, usize))> {
        self.kit_wipe_from(cx, |cx, name| super::wipe_library::with_library(|library| library.texture(cx, name)))
    }

    /// [`Self::kit_wipe`] with the wipe by name looked up by `by_name`.
    fn kit_wipe_from(
        &mut self,
        cx: &mut Cx,
        by_name: impl FnOnce(&mut Cx, &str) -> Option<(Texture, (usize, usize))>,
    ) -> Option<(Texture, (usize, usize))> {
        let Some(doc) = self.doc.as_ref() else { return None };
        let Engine::Kit(e) = &doc.engine else { return None };
        super::wipe_library::wipe_slot(cx, &self.draw_kit.draw_vars)?;
        let grid = e.def.engine == super::gradient_wipe::ENGINE;
        let image = (grid || doc.reads_wipe) && self.wipe_image.has_image();
        let named = if image { None } else { self.wipe_name().and_then(|name| by_name(cx, &name)) };
        if grid || image {
            Some(self.wipe_image.pick(cx, named))
        } else {
            named
        }
    }

    /// The shape warm-up (on by default): a text pick waits for its glyph
    /// shapes, built a budget per frame, before it reaches the engine. A
    /// host that renders a few frames once (a thumbnail lane) turns it off,
    /// so its first frame already shows the text. Capture mode and the
    /// bake pool never warm up: their frames must not depend on frame time.
        // A host-locked clock (the edit renderer) draws every frame whole.

    /// One offscreen frame of `pixels` PHYSICAL pixels, for a host that
    /// schedules drawing itself: the scene half and the chain half of
    /// `draw_walk`, without a turtle, a widget rect or a present. Call it
    /// while a pass is being drawn; the passes it encodes become children of
    /// that pass. Sim fields are stepped: the graph's `@pre` passes run ahead of
    /// the scene pass, once per recorded frame (a retry of a pending frame
    /// does not step them again).
    ///
    /// The scene pass inherits the enclosing pass's DPI factor and the chain
    /// asks for the current one, so a logical size would be multiplied by it
    /// (four times the pixels on a 2x display). The size is divided by that
    /// factor here: what a host admitted in pixels is what gets allocated.
    /// For an HDR host (a Motion frame at `color: @hdr`): the output is
    /// f16 in linear light, the document's range kept (no display curve,
    /// no 8-bit encode). The inputs (input0/1, the host's canvas) are
    /// sampled as they come, display-referred: an HDR host hands them
    /// sRGB-encoded (f16, over 1 kept). Call before `render_live`; a
    /// change re-plans the graph.
    pub fn set_linear_output(&mut self, on: bool) {
        self.post.set_linear_output(on);
    }

    /// Give the GPU storage of the scene and the graph back while nothing
    /// shows this view (a hidden page's effect): history starts cold, and
    /// the next `render_live` allocates and records everything again. A
    /// view that was never rendered holds nothing to give back.
    pub fn release_gpu(&mut self, cx: &mut Cx) {
        if !self.initialized {
            return;
        }
        self.post.release(cx);
        self.color_texture.release(cx);
        self.depth_texture.release(cx);
        self.out_texture = None;
        self.live_submission = None;
    }

    pub fn render_live(&mut self, cx: &mut Cx2d, pixels: DVec2) -> Option<Texture> {
        self.doc.as_ref()?;
        // Recording steps whatever the document keeps between frames: sim
        // state, feedback, a script's records, geometry integrated per frame.
        let history = self.needs_stepped_time();
        if history && self.live_submission.is_some_and(|after| after == cx.repaint_id() || !self.live_output_painted(cx, after)) {
            // Recording flips feedback buffers and updates a hold's latch
            // state. Never do either twice in one paint or before the
            // prior submission actually wrote them. Retry its recorded
            // passes instead; clocks may advance, so delayed video drops
            // steps rather than running a catch-up loop on the UI thread.
            if self.live_scene_pass {
                let ring_pass = match (&self.ring, self.ring_first) {
                    (Some(ring), Some(_)) => Some(ring.reattach(cx)),
                    _ => None,
                };
                cx.make_child_pass(&self.pass);
                if let Some(rp) = ring_pass {
                    cx.set_pass_parent(rp, self.pass.draw_pass_id());
                }
            }
            self.post.reattach(cx);
            if let (true, Some((first, _))) = (self.live_scene_pass, self.post.last_run()) {
                self.pass.set_pass_parent(cx, first);
            }
            // A kit records its passes only when it draws: none this paint.
            self.kit_passes = None;
            return self.out_texture.clone();
        }
        self.ensure_initialized(cx.cx);
        let perf_t0 = Cx::monotonic_now();
        let dpi = cx.current_dpi_factor().max(0.25);
        let pass_rect = Rect { pos: dvec2(0.0, 0.0), size: dvec2(pixels.x / dpi, pixels.y / dpi) };
        self.live_span = None;
        if let Some(blur) = self.doc.as_ref().and_then(|d| d.post.motion_blur).filter(|_| self.host_clock) {
            return self.render_blurred(cx, pass_rect, pixels, blur);
        }
        self.exact = true;
        let sig = self.signals();
        let chain_input = self.render_scene(cx, pass_rect, &sig);
        let final_texture = self.render_chain(cx, pass_rect, &sig, chain_input);
        self.out_texture = Some(final_texture.clone());
        self.live_submission = Some(cx.repaint_id());
        let name = self.doc.as_ref().map(|d| d.name.as_str()).unwrap_or("");
        self.perf.frame_end(name, PerfProbe::since(perf_t0), self.local_time);
        Some(final_texture)
    }

    /// One paint of a motion-blurred frame in locked time: a sub-frame at
    /// its shutter offset into the accumulator, or, once it converged, the
    /// average through the graph. [`Self::live_output_exact`] says which;
    /// a host records the frame again until it is.
    fn render_blurred(&mut self, cx: &mut Cx2d, pass_rect: Rect, pixels: DVec2, blur: super::graph_post::MotionBlur) -> Option<Texture> {
        use makepad_render_graph::{AdaptiveSampling, Sampling, Step};
        let size = (pixels.x.round().max(1.0) as u32, pixels.y.round().max(1.0) as u32);
        let shutter = self.frame_dt.max(0.0) as f64 * blur.shutter as f64 / 360.0;
        let frame = (self.local_time, self.beat_pos, shutter);
        if self.accum_frame != Some(frame) {
            self.accum_frame = Some(frame);
            self.exact = false;
            self.accum.begin(Sampling::Adaptive(AdaptiveSampling { min: 4, max: blur.samples, tol: blur.tol }));
        } else if self.exact {
            // The frame is done: nothing new to record.
            return self.out_texture.clone();
        }
        self.gather_wait = false;
        match self.accum.step(cx.cx) {
            Step::Render { u, .. } => {
                let (t0, b0) = (self.local_time, self.beat_pos);
                let dt_doc = shutter * u as f64;
                self.local_time = t0 + dt_doc;
                self.beat_pos = b0 + dt_doc * self.bpm / 60.0;
                let sig = self.signals();
                let scene = self.render_scene(cx, pass_rect, &sig);
                self.local_time = t0;
                self.beat_pos = b0;
                // A stand-in until the average is done (not exact).
                if self.out_texture.is_none() {
                    self.out_texture = Some(scene.clone());
                }
                if let Some(first) = self.accum.add(cx, &scene, size, None) {
                    if self.live_scene_pass {
                        self.pass.set_pass_parent(cx, first);
                    }
                    let last = self.accum.recorded_ids().last().copied().unwrap_or(first);
                    let head = if self.live_scene_pass { self.pass.draw_pass_id() } else { first };
                    self.live_span = Some((head, last));
                }
                self.exact = false;
            }
            // A measurement is on its way back: nothing to record, and
            // nothing for the host to wait on (it records again).
            Step::Wait | Step::Idle => self.gather_wait = true,
            Step::Finish { .. } => {
                if let Some((avg, id)) = self.accum.finish(cx, size, None) {
                    self.live_scene_pass = false;
                    let sig = self.signals();
                    let out = self.render_chain(cx, pass_rect, &sig, avg);
                    if let Some((first, _)) = self.post.last_run() {
                        cx.set_pass_parent(id, first);
                    }
                    let last = self.post.last_run().map_or(id, |(_, last)| last);
                    self.live_span = Some((id, last));
                    self.out_texture = Some(out);
                    self.exact = true;
                }
            }
        }
        self.live_submission = Some(cx.repaint_id());
        self.out_texture.clone().or_else(|| Some(self.color_texture.clone()))
    }

    /// Whether the last output is the whole frame: false while a
    /// motion-blurred frame in locked time is still gathering sub-frames
    /// (the host records it again once what it recorded has painted).
    pub fn live_output_exact(&self) -> bool {
        self.exact
    }

    /// The actual live submission, unchanged by a retry of pending history.
    pub fn live_submission_serial(&self) -> Option<u64> {
        self.live_submission
    }

    /// The first and the last pass the last [`VjFxView::render_live`]
    /// encoded, for a host that states producer/consumer order as pass
    /// parents (the way the render graph links its own passes). `None` when
    /// the frame needed no pass at all: a `screen` document without a
    /// shader or stages hands its input straight through.
    pub fn live_passes(&self) -> Option<(DrawPassId, DrawPassId)> {
        if let Some(span) = self.live_span {
            return Some(span);
        }
        let scene = self.live_scene_pass.then(|| self.pass.draw_pass_id());
        // The ring's write runs first when this frame recorded one: the
        // host puts the input's producer before a unit's first pass.
        let head = self.ring_first.filter(|_| scene.is_some());
        // So do a kinetic document's kit passes, which draw its scene.
        let kit = self.kit_passes.filter(|_| scene.is_none());
        match (scene, self.post.last_run()) {
            (Some(scene), Some((_, last))) => Some((head.unwrap_or(scene), last)),
            (Some(scene), None) => Some((head.unwrap_or(scene), scene)),
            (None, Some((first, last))) => Some((kit.map_or(first, |kit| kit.first), last)),
            (None, None) => kit.map(|kit| (kit.first, kit.last)),
        }
    }

    /// Whether this admitted live view has painted its submitted output,
    /// including every post pass. A Metal pass may have a paint serial yet
    /// remain dirty while its pipeline compiles; that is not a ready image.
    pub fn live_output_painted(&self, cx: &Cx, after: u64) -> bool {
        if self.gather_wait && !self.exact {
            return true;
        }
        if self.out_texture.is_none() {
            return false;
        }
        let Some((mut id, last)) = self.live_passes() else {
            return true;
        };
        let final_serial = cx.passes[last].painted_serial;
        // One scene pass (or a kit's), the accumulator's passes (a
        // motion-blurred frame) and the graph's passes, first to last.
        for _ in 0..8 + self.post.pass_count() + self.kit_passes.map_or(0, |kit| kit.count) {
            let pass = &cx.passes[id];
            if pass.paint_dirty || pass.painted_serial <= after || pass.painted_serial > final_serial {
                return false;
            }
            if id == last {
                return true;
            }
            let CxDrawPassParent::DrawPass(parent) = pass.parent else { return false };
            id = parent;
        }
        false
    }

    /// Suspend an admitted live view without retaining its old producers.
    /// Call once on entering bypass. Keep this view's charged targets and
    /// geometry; a later `render_live` records its draw lists anew.
    pub fn clear_live_inputs(&mut self, cx: &mut Cx) {
        self.input0 = None;
        self.input1 = None;
        self.out_texture = None;
        self.live_submission = None;
        // The shader objects keep their own texture clones independently
        // of input0/input1 and the recorded calls. Clear those too.
        macro_rules! clear {
            ($($draw:ident),* $(,)?) => { $(self.$draw.draw_vars.texture_slots = Default::default();)* };
        }
        clear!(
            draw_kit, draw_backdrop,
            draw_present, draw_ring,
        );
        self.pass.withdraw(cx);
        let items = &mut cx.draw_lists[self.draw_list.id()].draw_items;
        items.clear();
        items.finish_recording();
        self.post.reset(cx);
        if let Some(ring) = &mut self.ring {
            ring.reset();
            ring.withdraw(cx);
        }
        self.ring_first = None;
        self.kit_passes = None;
        self.live_scene_pass = false;
    }

    pub fn clear_effect(&mut self, cx: &mut Cx) {
        self.doc = None;
        self.depth = None;
        super::time_ring::TimeRing::unbind(cx, &mut self.draw_kit.draw_vars);
        super::wipe_library::unbind(cx, &mut self.draw_kit.draw_vars);
        self.ring = None;
        self.ring_first = None;
        self.kit_passes = None;
        self.gpu_hold = None;
        self.gpu_doc = None;
        self.cycle_feed = None;
        self.run_hold = None;
        self.status.clear();
        self.area.redraw(cx);
    }

    /// Apply `value` onto the family's draw shader; `None` re-applies the
    /// REGISTERED BASE definition (`mod.draw.DrawVjFx…`), restoring any
    /// hook overrides a previous document compiled in.
    fn apply_shader_value(&mut self, cx: &mut Cx, kind: LiveId, value: Option<ScriptValue>) {
        cx.with_vm(|vm| {
            let value = match value {
                Some(v) => v,
                None => {
                    let name = kind;
                    let modules = vm.modules();
                    let draw_mod = vm.value(modules, live_id!(draw));
                    let Some(dm) = draw_mod.as_object() else { return };
                    let base = vm.value(dm, name);
                    if base.is_err() || base.is_nil() {
                        return;
                    }
                    base
                }
            };
            let mut scope = Scope::default();
            self.draw_kit.script_apply(vm, &Apply::Eval, &mut scope, value)
        });
    }

    /// THE CLIP-SPACE QUAD, built once and shared by every fullscreen
    /// draw (the content backdrop and the `screen` family's own pass). It
    /// lives in clip space, so no camera and no pass size can invalidate
    /// it; uv runs (0,0) top-left.
    fn clip_quad_id(&mut self, cx: &mut Cx) -> GeometryId {
        if self.backdrop_geometry.is_none() {
            let mut quad = FxMesh::default();
            let n0 = vec3f(0.0, 0.0, 1.0);
            let a = quad.push_vert(vec3f(-1.0, -1.0, 0.0), 0.0, n0, 0.0, vec2f(0.0, 1.0), 0.0, 0.0);
            let b = quad.push_vert(vec3f(1.0, -1.0, 0.0), 1.0, n0, 0.0, vec2f(1.0, 1.0), 0.0, 0.0);
            let c = quad.push_vert(vec3f(1.0, 1.0, 0.0), 2.0, n0, 0.0, vec2f(1.0, 0.0), 0.0, 0.0);
            let d = quad.push_vert(vec3f(-1.0, 1.0, 0.0), 3.0, n0, 0.0, vec2f(0.0, 0.0), 0.0, 0.0);
            quad.push_quad(a, b, c, d);
            let g = Geometry::new(cx);
            g.update(cx, quad.idx.clone(), quad.verts.clone());
            self.backdrop_geometry = Some(g);
        }
        self.backdrop_geometry.as_ref().expect("clip quad").geometry_id()
    }

    /// The final output (scene, or last post stage). Re-fetch every frame in
    /// slot mode — feedback stages ping-pong the texture identity.
    pub fn output_texture(&self) -> Option<Texture> {
        self.out_texture.clone()
    }

    pub fn has_effect(&self) -> bool {
        self.doc.is_some()
    }

    /// The loaded document's declared dials (name + p-index + default) —
    /// the host labels its knobs from these. Empty = no meaningful levers.
    pub fn dials(&self) -> &[super::doc::DialDecl] {
        self.doc.as_ref().map(|d| d.dials.as_slice()).unwrap_or(&[])
    }

    /// Feed the host's beat clock (continuous beat position). Call once per
    /// frame; the widget derives phase and pulse.
    pub fn set_beat(&mut self, beat_pos: f64, bpm: f64) {
        self.beat_pos = beat_pos;
        self.bpm = bpm.clamp(20.0, 300.0);
        self.host_beat = true;
    }

    /// Free-running tempo when no host clock feeds `set_beat`.
    pub fn set_bpm(&mut self, bpm: f64) {
        self.bpm = bpm.clamp(20.0, 300.0);
    }

    /// The continuous beat position the widget is at (host-fed or its own
    /// free-running clock) — what a host building a text feed keys on.
    pub fn beat_position(&self) -> f64 {
        self.beat_pos
    }

    /// THE TEXT FEED (kinetic text): the host's channels for this frame —
    /// input, lyrics…, title, artist, chat. Shared, not copied (a channel
    /// costs a pointer); call once per frame beside `set_beat`. The view
    /// adds clock/date/bpm/rss/file itself and keeps its own rss/file
    /// channels across the hand-over, and a channel whose lines did not
    /// change keeps its revision, so an unchanged feed costs nothing
    /// downstream.
    pub fn set_text_feed(&mut self, feed: &TextFeed) {
        self.text_feed.adopt(feed);
    }

    /// THE SOURCE OVERRIDE (a deck's source picker): `Some` replaces the
    /// document's text source (and, for `literal`, its text) with the
    /// console's choice, keeping the document's pick policy
    /// ([`text_feed::apply_override`]); `None` lets the document speak.
    /// Survives a document reload, so a livecoded edit keeps the choice.
    pub fn set_text_override(&mut self, over: Option<TextOverride>) {
        if self.text_override != over {
            self.text_override = over;
        }
    }

    /// The console's text source override as set (`None`: the document
    /// speaks).
    pub fn text_override(&self) -> Option<&TextOverride> {
        self.text_override.as_ref()
    }

    /// THE FONT OVERRIDE (a deck's font picker): `Some(file)` sets a
    /// kinetic document's letters, and the text picture's, in that font;
    /// `None` returns them to the kit's own. The letters are rebuilt on the
    /// next frame at the same arrival time, so a switch does not replay
    /// the entrance. Survives a document reload, like the text override.
    pub fn set_font_override(&mut self, font: Option<std::path::PathBuf>) {
        if self.font_override != font {
            self.font_override = font;
            self.color_redraw = true;
        }
    }

    /// The font override as set (`None`: the kit's own font).
    pub fn font_override(&self) -> Option<&std::path::PathBuf> {
        self.font_override.as_ref()
    }

    /// The request as this view resolves it: the document's, under the
    /// console override when one is set.
    fn effective_request(over: Option<&TextOverride>, req: &TextRequest) -> TextRequest {
        match over {
            Some(over) => text_feed::apply_override(req, over),
            None => req.clone(),
        }
    }

    /// The loaded document shows text: the text engine, or the text
    /// texture (`input0: "text"`). What a host asks before it hands over
    /// the feed — the parsed document, so every way of writing it counts.
    pub fn shows_text(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| {
            matches!(d.engine, Engine::Kinetic(_)) || d.input0.as_deref() == Some("text")
        })
    }

    /// The source the loaded document names for its words, as written (no
    /// console override): `None` when it shows no text.
    pub fn own_text_source(&self) -> Option<&str> {
        self.own_text_request().map(|r| r.source.trim())
    }

    /// The loaded document's whole text request as written (source, rss
    /// url, file path, pick...), no console override: `None` when it shows
    /// no text.
    pub fn own_text_request(&self) -> Option<&TextRequest> {
        if !self.shows_text() {
            return None;
        }
        self.doc.as_ref().map(|d| &d.text_request)
    }

    /// Audio levels for the binding signals: [energy, bass, mid, high],
    /// each 0..1.
    pub fn set_signals(&mut self, audio: [f32; 4]) {
        self.audio = audio;
    }

    /// THE AUDIO PICTURE (see `audio_tex.rs`): the live spectrogram +
    /// waveform texture, its layout uniforms, and the same analysis as the
    /// four binding levels. One call feeds both the shader side and the
    /// document-binding side, so a host can never wire up half of it.
    pub fn set_audio(&mut self, binding: Option<AudioFrame>) {
        if let Some(b) = &binding {
            self.audio = b.levels;
            self.hit = [b.hit.x, b.hit.y, b.hit.z, b.hit.w];
            self.lift = b.lift;
            self.stereo = b.stereo;
            self.norm = [b.norm.x, b.norm.y, b.norm.z, b.norm.w];
            self.form = [b.form.x, b.form.y];
        }
        self.audio_bind = binding;
    }

    /// Texture input 0 (the "extra slot" — a still, or the channel's main
    /// content in effect-pass mode).
    pub fn set_input_texture(&mut self, index: usize, texture: Option<Texture>) {
        match index {
            0 => self.input0 = texture,
            1 => self.input1 = texture,
            _ => {}
        }
    }

    /// True when the loaded document is a two-deck transition — the host
    /// should feed deck A into input 0 and deck B into input 1, and drive
    /// `p3` with the crossfader position (not the triangle). The duo engine
    /// always is; a videomesh doc opts in with `decks: 2`.
    pub fn wants_deck_inputs(&self) -> bool {
        match self.doc.as_ref().map(|d| &d.engine) {
            Some(Engine::Kit(e)) => e.decks == 2,
            _ => false,
        }
    }

    /// A screen-engine doc: its whole look is a function of the content on
    /// input 0, so a preview bake must feed it a structured picture.
    pub fn is_screen_engine(&self) -> bool {
        matches!(self.doc.as_ref().map(|d| &d.engine), Some(Engine::Kit(e)) if screen_like(&e.def.engine))
    }

    /// Host overrides for the document's `p0..p11` user params; `None` per
    /// entry keeps the document's binding.
    pub fn set_user_override(&mut self, over: [Option<f32>; USER_SLOTS]) {
        self.user_override = over;
    }

    /// The host overrides as set ([`Self::set_user_override`],
    /// [`Self::set_card_dials`]); `None` per slot = the document's own.
    pub fn user_override(&self) -> [Option<f32>; USER_SLOTS] {
        self.user_override
    }

    /// THE CARD'S KNOBS, BY LIST ORDER: knob k drives the slot of the
    /// document's k-th dial ([`Self::dials`], first three), `lever` drives
    /// p3 (the host's lever), and every other slot is left to the
    /// document's own binding. Replaces the whole override. A card knob
    /// never reaches p3: the dial readers refuse `bind: "p3"` and the short
    /// form skips it (`doc::slot_for_place`), so the lever always owns it.
    /// A knob past the document's dials does nothing, and a slot out of
    /// range is ignored rather than trusted.
    pub fn set_card_dials(&mut self, card: &[Option<f32>], lever: Option<f32>) {
        let mut over = [None; USER_SLOTS];
        for (k, value) in card.iter().enumerate().take(3) {
            if let Some(d) = self.dials().get(k) {
                if let Some(slot) = over.get_mut(d.index) {
                    *slot = *value;
                }
            }
        }
        over[3] = lever;
        self.user_override = over;
    }

    /// THE CONSOLE'S BEAT CONTROL: how hard the beat drives a kinetic
    /// kit, on the kit's BEAT dial (`beat_amt`, labelled BEAT): `Some`
    /// sets it over the document's default (0 no influence of the beat, 1
    /// the full beat), `None` leaves it. Call after
    /// [`VjFxView::set_card_dials`], which clears the overrides. A
    /// document without a BEAT dial ignores it.
    pub fn set_console_beat(&mut self, beat: Option<f32>) {
        let Some(beat) = beat else { return };
        if let Some(slot) = self.dials().iter().find(|d| d.label == super::kinetic_host::BEAT_LABEL).map(|d| d.index) {
            self.user_override[slot] = Some(beat.clamp(0.0, 1.0));
        }
    }

    /// THE COLOUR OVERRIDE (a channel's palette): `Some` draws with these
    /// four colours, in the document's order bg, a, b, c, wherever the view
    /// would draw with the document's, and the text texture's colours the
    /// document left at their defaults follow them
    /// ([`EffectDoc::text_colors`]); `None` lets the document's palette
    /// speak. Read at draw time, so a change redraws and rebuilds nothing:
    /// the effect keeps its clock, its mesh and its trails. Survives a
    /// document reload, like the text override.
    pub fn set_color_override(&mut self, colors: Option<[Vec4f; 4]>) {
        if self.color_override != colors {
            self.color_override = colors;
            self.color_redraw = true;
        }
    }

    /// The colour override as set; `None` = the document's palette.
    pub fn color_override(&self) -> Option<[Vec4f; 4]> {
        self.color_override
    }

    /// The loaded document's own four colours (bg, a, b, c), whatever the
    /// override says; `None` with no document.
    pub fn document_palette(&self) -> Option<[Vec4f; 4]> {
        self.doc.as_ref().map(|doc| Self::resolve_palette(doc, None))
    }

    /// THE PALETTE RESOLVER, the one place the view reads a document's
    /// palette: the override while one is set, else the document's own.
    /// Every draw, pass clear and sim upload takes its colours from here,
    /// so none can go on drawing the document's under an override.
    fn resolve_palette(doc: &EffectDoc, over: Option<[Vec4f; 4]>) -> [Vec4f; 4] {
        over.unwrap_or(doc.palette)
    }

    /// The four colours this frame draws with (black with no document,
    /// which draws nothing).
    fn colors(&self) -> [Vec4f; 4] {
        self.doc
            .as_ref()
            .map(|doc| Self::resolve_palette(doc, self.color_override))
            .unwrap_or_default()
    }

    /// Host multiplier on the document's clock (1.0 = the document's own
    /// `speed`). Clamped to a sane performance range.
    pub fn set_speed_scale(&mut self, scale: f32) {
        self.speed_scale = scale.clamp(0.05, 20.0);
    }

    /// THE HOST ZOOM, for EVERY document (not a document dial): 0.5..2.0,
    /// 1.0 = the document's own framing. Documents with a camera (every
    /// mesh family, the tunnel, videomesh, the text engine — engine rigs
    /// included — the raymarcher and the kinetic kits) dolly toward the
    /// target ([`zoom_pose`]); the screen, grid and fluid families scale
    /// the uv they draw at about the centre, with the rest of the flat view
    /// ([`Self::is_2d`]), and the two-deck transition scales its own
    /// ([`zoom_uv`]).
    pub fn set_zoom(&mut self, zoom: f32) {
        self.zoom = if zoom.is_finite() { zoom.clamp(ZOOM_MIN, ZOOM_MAX) } else { 1.0 };
    }

    /// THE VIEW OVERRIDE, for every document that renders through a
    /// camera ([`Self::is_3d`]): the scene turned about the camera's
    /// target, then panned in camera space ([`override_pose`]). A document
    /// without one ([`Self::is_2d`]) takes its roll and pan in the plane
    /// instead, with the zoom: THE FLAT VIEW (view_gizmo.rs,
    /// [`flat_view_uv`]). `None` (or an identity override) is the stock
    /// picture, bit for bit. Angles wrap and the pan clamps
    /// ([`ViewOverride::sanitized`]).
    pub fn set_view_override(&mut self, over: Option<ViewOverride>) {
        self.view_override = over.map(ViewOverride::sanitized).unwrap_or_default();
    }

    /// The view override in force (identity when none was set).
    pub fn view_override(&self) -> ViewOverride {
        self.view_override
    }

    /// The hover over this view, in the picture's uv (0..1, top left origin);
    /// `None` when there is none. Call it once per frame step, with the same
    /// value while the pointer rests: the view takes the move between two
    /// calls, so a pointer that does not move pushes nothing. A graph pass
    /// reads it as `@pointer` ([`VjFxView::post_host_values`]).
    pub fn set_pointer(&mut self, at: Option<[f32; 2]>) {
        let at = at.filter(|p| p[0].is_finite() && p[1].is_finite()).map(|p| [p[0].clamp(0.0, 1.0), p[1].clamp(0.0, 1.0)]);
        self.pointer_frame = match (at, self.pointer) {
            (Some(now), Some(before)) => [now[0], now[1], now[0] - before[0], now[1] - before[1]],
            (Some(now), None) => [now[0], now[1], 0.0, 0.0],
            (None, _) => [0.0; 4],
        };
        self.pointer = at;
    }

    /// `@pointer`: (x, y, dx, dy) in the uv the draw reads. The draw reads the
    /// picture through the host zoom (`uv = (uv - 0.5) / zoom + 0.5`), so the
    /// pointer's place and move go through the same map; zeros without a
    /// pointer, and x is held above 0 so "there is a pointer" reads as x > 0.
    /// Under the flat view ([`Self::flat_view`]) the map is the flat view's
    /// and its fold, the move the difference of the two places mapped.
    fn pointer_host_value(&self) -> [f32; 4] {
        if self.pointer.is_none() {
            return [0.0; 4];
        }
        let p = self.pointer_frame;
        if let Some(flat) = self.flat_view() {
            let zoom = if flat.scales { self.zoom } else { 1.0 };
            let map = |q: [f32; 2]| mirror_uv(flat_view_uv(q, self.pass_aspect, &self.view_override, zoom));
            let now = map([p[0], p[1]]);
            let before = map([p[0] - p[2], p[1] - p[3]]);
            return [now[0].max(0.0005), now[1], now[0] - before[0], now[1] - before[1]];
        }
        let z = self.zoom.max(0.01);
        [((p[0] - 0.5) / z + 0.5).max(0.0005), (p[1] - 0.5) / z + 0.5, p[2] / z, p[3] / z]
    }

    /// The loaded document renders through a camera, so the view override
    /// moves its picture. False with no document and for the camera-less
    /// families: screen, grid, fluid, the raymarcher (its rays are built in
    /// the shader) and the two-deck transition. A kinetic document asks the
    /// form its kit shows (`KitValues::turns_with_camera`; before the kit's
    /// view is made, the form it shows first): false for a picture form
    /// read flat by the backdrop and for a `flat` kit.
    pub fn is_3d(&self) -> bool {
        match self.doc.as_ref().map(|d| &d.engine) {
            None => false,
            Some(Engine::Taken) => false,
            Some(Engine::Kit(e)) => !e.def.fullscreen,
            Some(Engine::Kinetic(k)) => self.kinetic.as_ref().and_then(|h| h.built()).map_or(k.turns, |v| v.values.turns_with_camera()),
        }
    }

    /// The loaded document has no camera to turn but draws its whole frame
    /// at a uv the FLAT VIEW can move, turn and scale (view_gizmo.rs): the
    /// deck shows the 2D gizmo over it. True for the one-deck fullscreen
    /// kits (the screen, grid and fluid families and the raymarcher) and
    /// for a kinetic document whose shown form keeps its own camera (a
    /// picture form read flat by its backdrop, a `flat` kit), which takes
    /// the flat view on its backdrop's screen uv and its glyphs together
    /// (`KineticView::set_screen_over`). False with no document, for every
    /// document with a camera ([`Self::is_3d`]) and for the two-deck
    /// transition, which runs on the crossfade and not on a deck.
    pub fn is_2d(&self) -> bool {
        match self.doc.as_ref().map(|d| &d.engine) {
            Some(Engine::Kit(e)) => e.def.fullscreen && e.def.decks < 2,
            Some(Engine::Kinetic(_)) => !self.is_3d(),
            _ => false,
        }
    }

    /// The gizmo a deck shows over this document: the camera's
    /// ([`Self::is_3d`]), the flat one ([`Self::is_2d`]), or none.
    pub fn gizmo(&self) -> Option<GizmoKind> {
        if self.is_3d() {
            Some(GizmoKind::Camera)
        } else if self.is_2d() {
            Some(GizmoKind::Flat)
        } else {
            None
        }
    }

    /// THE FLAT VIEW in force this frame: `None` for a document it does not
    /// reach ([`Self::is_2d`]) and at the stock view ([`flat_is_identity`]),
    /// where the kits draw exactly as before.
    fn flat_view(&self) -> Option<FlatView> {
        if !self.is_2d() {
            return None;
        }
        let doc = self.doc.as_ref()?;
        let Engine::Kit(e) = &doc.engine else { return None };
        // The raymarcher keeps the zoom as its dolly (its own quad, as
        // before): only a turn or a move is a flat view there.
        let raymarch = e.def.engine == "raymarch";
        let zoom = if raymarch { 1.0 } else { self.zoom };
        if flat_is_identity(&self.view_override, zoom) {
            return None;
        }
        Some(FlatView { scales: !raymarch })
    }

    /// The flat view's quads for this frame ([`flat_tiles`], folded: past the
    /// frame's edge every effect shows mirror tiled, never an edge, a
    /// stretch or a void) as a clip-space geometry in the fullscreen kits'
    /// vertex layout (the kit's own quad emits the same: position in clip
    /// space, uv (0, 0) top left), rebuilt only when the view, the zoom or
    /// the aspect changed.
    fn flat_geometry_id(&mut self, cx: &mut Cx, flat: FlatView, aspect: f32) -> GeometryId {
        let zoom = if flat.scales { self.zoom } else { 1.0 };
        let key = (aspect, self.view_override, zoom);
        if self.flat_built != Some(key) || self.flat_geometry.is_none() {
            let mut mesh = FxMesh::default();
            let n0 = vec3f(0.0, 0.0, 1.0);
            for quad in flat_tiles(aspect, &self.view_override, zoom, true) {
                let [a, b, c, d] = std::array::from_fn(|k| {
                    let (q, uv) = quad[k];
                    mesh.push_vert(vec3f(q[0] * 2.0 - 1.0, 1.0 - q[1] * 2.0, 0.0), k as f32, n0, 0.0, vec2f(uv[0], uv[1]), 0.0, 0.0)
                });
                mesh.push_quad(a, b, c, d);
            }
            let g = self.flat_geometry.get_or_insert_with(|| Geometry::new(cx));
            g.update(cx, mesh.idx.clone(), mesh.verts.clone());
            self.flat_built = Some(key);
        }
        self.flat_geometry.as_ref().expect("the flat view's quads").geometry_id()
    }

    /// One user param for this frame: already resolved into the signal
    /// vector by `signals()` (host override, else the doc's binding).
    fn user_value(&self, index: usize, sig: &Signals) -> f32 {
        sig.0[Signals::P0 + index]
    }

    pub fn set_live(&mut self, cx: &mut Cx, live: bool) {
        if self.live == live {
            return;
        }
        self.live = live;
        if live {
            self.last_time = None;
            self.next_frame = cx.new_next_frame();
            self.area.redraw(cx);
        }
    }

    pub fn set_paused(&mut self, paused: bool) {
        self.paused = paused;
    }

    /// Switch the clock to host control (see `manual_clock`). While on, the
    /// widget's own `NextFrame` tick advances nothing; the host calls
    /// [`VjFxView::tick_manual`] once per frame it wants rendered.
    pub fn set_manual_clock(&mut self, on: bool) {
        self.manual_clock = on;
        self.last_time = None;
    }

    /// Paused ([`VjFxView::set_paused`]): the own clock stands still.
    pub fn is_paused(&self) -> bool {
        self.paused
    }

    /// THE CYCLE ENTRY POINT (effects/timeline.rs): a touched deck
    /// transport hands the view its cycle every frame (seconds into it and
    /// the direction it runs); `None` gives the cycle back to the view's
    /// own run time. Run time and the beat are never touched here, so the
    /// picture keeps drawing whatever the transport does. A figure that is
    /// not a number is no feed.
    pub fn set_cycle(&mut self, feed: Option<FxFeed>) {
        self.cycle_feed = feed.filter(|f| f.secs.is_finite() && f.dir.is_finite());
    }

    /// THE RUN TIME LEVER (rigs only, never a deck: the gallery's
    /// `VJFX_TIME`): `Some(t)` holds run time at `t` document seconds while
    /// the beat keeps its own clock (TRAVEL shows its steady part at `t`,
    /// DT reads 0, and a text change counts as arrived at run time zero);
    /// `None` lets it run again. A load drops it.
    pub fn hold_run_time(&mut self, time: Option<f64>) {
        self.run_hold = time.filter(|t| t.is_finite()).map(|t| t.max(0.0));
        self.apply_run_hold();
    }

    fn apply_run_hold(&mut self) {
        if let Some(t) = self.run_hold {
            self.local_time = t;
            self.frame_dt = 0.0;
            self.travel = (DRIVE_STEADY * t).rem_euclid(DRIVE_WRAP);
        }
    }

    /// The loaded document's cycle (`loop_secs`, document seconds), `None`
    /// without one: then a deck shows it no transport at all.
    pub fn loop_secs(&self) -> Option<f64> {
        self.doc.as_ref().and_then(|d| d.loop_secs)
    }

    /// THE CYCLE this frame: (phase 0..1, seconds into it, the period, the
    /// direction +1 or -1); (0, 0, 0, 1) without a cycle. Untouched it is
    /// the run time folded into the period ([`cycle_secs_at`]), so a
    /// parameter moved from `time` onto the cycle looks the same until a
    /// transport is touched; then it is the transport's position.
    pub fn cycle_state(&self) -> [f64; 4] {
        let Some(period) = self.loop_secs() else { return [0.0, 0.0, 0.0, 1.0] };
        let (secs, dir) = match self.cycle_feed {
            Some(f) => (f.secs.clamp(0.0, period), f.dir),
            None => (cycle_secs_at(self.local_time, period), 1.0),
        };
        [secs / period, secs, period, dir]
    }

    /// Document seconds per wall second: the document's speed times the
    /// host's SPD (1 with no document).
    pub fn time_rate(&self) -> f64 {
        match &self.doc {
            Some(doc) => self.doc_speed(doc) as f64 * self.speed_scale as f64,
            None => 1.0,
        }
    }

    /// The document time (seconds, speed-scaled) the view is at.
    pub fn document_time(&self) -> f64 {
        self.local_time
    }

    /// The run time a text change is stamped with: now, or run time zero
    /// under the run time lever (a rig holding run time shows the text as
    /// having arrived at zero, so its entrance counts from there).
    fn text_stamp(&self) -> f32 {
        if self.run_hold.is_some() {
            0.0
        } else {
            self.local_time as f32
        }
    }

    /// Advance the document clock by `dt` SECONDS OF WALL TIME the host is
    /// pretending passed (the document's own `speed` and the host's
    /// `speed_scale` still scale it, exactly as the real clock does), then
    /// run the per-frame script tick. One call = one frame the host is about
    /// to draw. No-op unless [`VjFxView::set_manual_clock`] is on.
    pub fn tick_manual(&mut self, cx: &mut Cx, dt: f64) {
        if !self.manual_clock {
            return;
        }
        // The ring records on real time, paused or not (time_ring.rs).
        if let Some(ring) = &mut self.ring {
            ring.advance(dt);
        }
        if self.paused {
            return;
        }
        if let Some(doc) = &self.doc {
            let speed = self.doc_speed(doc) as f64 * self.speed_scale as f64;
            self.local_time += dt * speed;
            self.frame_dt = (dt * speed) as f32;
            self.advance_drive(dt * speed);
        }
        if !self.host_beat {
            self.beat_pos += dt * self.bpm / 60.0;
        }
        self.latch_beat_hit();
        self.run_frame_tick(cx);
    }

    /// THE SEEKABLE CLOCK (edit renders, where a frame depends only on its time): put the document
    /// at `local_time` seconds of host time and at `beat` beats, instead of
    /// integrating a step. `local_time` is scaled by the document's `speed`
    /// and the host's `speed_scale` exactly as [`VjFxView::tick_manual`]
    /// scales its steps, so stepping from zero and setting agree; `dt` is
    /// the host's frame step (1/fps), what the `dt` signal reports. The
    /// picture is then a function of these three numbers, and seeking
    /// backwards is as valid as forwards, for documents without hidden
    /// integrated state ([`VjFxView::seek_refusal`]); for the others it
    /// only moves the clock. Works whether or not the manual clock is on,
    /// and while paused.
    pub fn set_time(&mut self, cx: &mut Cx, local_time: f64, beat: f64, dt: f64) {
        if let Some(doc) = &self.doc {
            let speed = self.doc_speed(doc) as f64 * self.speed_scale as f64;
            self.local_time = local_time * speed;
            self.frame_dt = (dt * speed) as f32;
            // `advance_drive` integrates loudness; at a constant level (an
            // edit feeds none) that integral is a product.
            let rate = 0.25 + 1.5 * self.hit[3] as f64;
            self.travel = (self.local_time.max(0.0) * rate).rem_euclid(4096.0);
        }
        self.beat_pos = beat;
        self.host_clock = true;
        // The per-beat kick latch, as the stepped clock leaves it at a
        // constant kick level.
        self.beat_hit_index = beat.floor();
        self.beat_hit = self.hit[0];
        self.last_time = None;
        self.run_frame_tick(cx);
    }

    /// Why this document's picture is NOT a function of its clock alone, or
    /// `None` when [`VjFxView::set_time`] can seek it: history the frames
    /// accumulate ([`VjFxView::needs_stepped_time`]), geometry integrated
    /// on the CPU per frame, a clock rate, camera orbit or camera cut that
    /// is bound to a signal (integrated or edge-triggered), or words from
    /// the wall clock or the network. Edits refuse such effects.
    pub fn seek_refusal(doc: &EffectDoc) -> Option<String> {
        let why = if matches!(&doc.engine, Engine::Kit(e) if e.def.has_sims()) {
            "it keeps GPU simulation state"
        } else if doc.frame_fn.is_some() {
            "it runs a script every frame"
        } else if doc.post.has_history() {
            "a trails, hold or history pass reads its own earlier frames"
        } else if doc.time_ring.is_some() {
            "it keeps a ring of its earlier input frames"
        } else if matches!(&doc.engine, Engine::Kit(e) if e.def.passes.iter().any(|(_, k)| k.swap.is_some())) {
            "it integrates its geometry frame by frame"
        } else if doc.speed_anim.is_some() {
            "its clock rate is bound to a signal"
        } else if doc.cam.orbit_anim.is_some() || doc.cam.cut.is_some() {
            "its camera orbit or cut is bound to a signal"
        } else if (matches!(doc.engine, Engine::Kinetic(_)) || doc.input0.as_deref() == Some("text"))
            && matches!(doc.text_request.source.trim(), "clock" | "date" | "rss" | "file")
        {
            "its words come from the wall clock or outside the edit"
        } else {
            return None;
        };
        Some(format!("effect `{}` cannot be seeked: {why}", doc.name))
    }

    /// [`VjFxView::seek_refusal`] of the loaded document (`false` without one).
    pub fn is_seekable(&self) -> bool {
        self.doc.as_ref().is_some_and(|doc| Self::seek_refusal(doc).is_none())
    }

    /// True when the picture depends on the ITERATION HISTORY of the frames
    /// before it — sim fields carry GPU state, feedback stages re-project
    /// their own last output, hold stages latch a frame and show it back,
    /// a time ring records the input's earlier frames for the shader to read
    /// back, emitters accumulate what the frame tick spawned. A host stepping a
    /// span of document time must feed those in small steps; everything
    /// else is a pure function of the clock and can be jumped straight to
    /// the moment it wants.
    pub fn needs_stepped_time(&self) -> bool {
        self.doc.as_ref().is_some_and(|doc| {
            doc.frame_fn.is_some()
                || doc.post.has_history()
                || doc.time_ring.is_some()
                // A kit that integrates its geometry frame by frame.
                || matches!(&doc.engine, Engine::Kit(e) if e.def.passes.iter().any(|(_, k)| k.swap.is_some()))
        })
    }

    /// DETERMINISTIC CAPTURE MODE — the parity instrument.
    ///
    /// With a capture set, the widget ignores the wall clock: every frame
    /// after a document load advances the document by exactly `dt`
    /// seconds, and after `frames` of them the widget FREEZES (stops
    /// advancing and stops asking for frames), so whatever the grab lands
    /// on is a pure function of the document plus (dt, frames). That is
    /// what makes a before/after render comparison meaningful across
    /// machines and load: feedback stages, CPU sims and the emitters
    /// script tick all see the same frame sequence every run.
    ///
    /// `None` restores the free-running wall clock (the live default).
    pub fn set_capture(&mut self, capture: Option<(f64, u32)>) {
        self.capture = capture;
        self.capture_frame = 0;
    }

    /// Slot-mode offscreen resolution (composite off). Thumbnail hosts set
    /// a small one; the program slot keeps the [`SLOT_PASS`] default.
    pub fn set_slot_size(&mut self, size: DVec2) {
        self.slot_size = Some(DVec2 {
            x: size.x.clamp(8.0, 4096.0),
            y: size.y.clamp(8.0, 4096.0),
        });
    }

    fn ensure_initialized(&mut self, cx: &mut Cx) {
        if self.initialized {
            return;
        }
        self.initialized = true;
        // THE HDR FRAME: display-referred half float, so what a look makes
        // brighter than 1 is kept for the graph (a glow, the shoulder).
        self.color_texture = Texture::new_with_format(
            cx,
            TextureFormat::RenderRGBAf16 { size: TextureSize::Auto, initial: true },
        ).label(cx, "vj/effect-color");
        self.depth_texture = Texture::new_with_format(
            cx,
            TextureFormat::DepthD32 { size: TextureSize::Auto, initial: true },
        ).label(cx, "vj/effect-depth");
        self.pass.set_color_texture(
            cx,
            &self.color_texture,
            DrawPassClearColor::ClearWith(vec4(0.0, 0.0, 0.0, 1.0)),
        );
        self.pass
            .set_depth_texture(cx, &self.depth_texture, DrawPassClearDepth::ClearWith(1.0));
        self.pass.set_keep_camera_matrix(cx, true);
        self.next_frame = cx.new_next_frame();
    }

    const FALLBACK_SIZE: usize = 192;

    /// The animated procedural stand-in for input 0: a colorful gradient
    /// sweep with a traveling ring and grid, brightening on the beat.
    /// ~37k pixels per update — negligible, and only paid when an effect
    /// actually samples an unbound input.
    fn update_fallback_input(&mut self, cx: &mut Cx, time: f32, pulse: f32) -> Texture {
        const W: usize = VjFxView::FALLBACK_SIZE;
        if self.static_fallback {
            if let Some(texture) = &self.fallback_input {
                return texture.clone();
            }
        }
        self.fallback_data.resize(W * W, 0);
        let boost = 1.0 + pulse * 0.4;
        let sweep = time * 0.35;
        let (rx, ry) = ((time * 0.5).cos() * 0.22, (time * 0.37).sin() * 0.22);
        for y in 0..W {
            let v = y as f32 / W as f32;
            for x in 0..W {
                let u = x as f32 / W as f32;
                // Hue sweep diagonal.
                let h = (u * 0.8 + v * 0.5 + sweep).fract() * std::f32::consts::TAU;
                let mut r = 0.5 + 0.5 * h.sin();
                let mut g = 0.5 + 0.5 * (h + 2.094).sin();
                let mut b = 0.5 + 0.5 * (h + 4.188).sin();
                // A traveling ring.
                let dx = u - 0.5 - rx;
                let dy = v - 0.5 - ry;
                let d = (dx * dx + dy * dy).sqrt();
                if (d - 0.16).abs() < 0.025 {
                    r = 1.0;
                    g = 1.0;
                    b = 1.0;
                }
                // Grid lines.
                if x % 24 == 0 || y % 24 == 0 {
                    r *= 0.45;
                    g *= 0.45;
                    b *= 0.45;
                }
                let (r8, g8, b8) = (
                    ((r * boost).min(1.0) * 255.0) as u32,
                    ((g * boost).min(1.0) * 255.0) as u32,
                    ((b * boost).min(1.0) * 255.0) as u32,
                );
                self.fallback_data[y * W + x] = 0xff00_0000 | (r8 << 16) | (g8 << 8) | b8;
            }
        }
        match &self.fallback_input {
            Some(tex) => {
                // set_data_u32 takes the Vec; keep our copy by cloning (37k
                // u32 — trivial against the pixels we just wrote).
                tex.set_data_u32(cx, W, W, self.fallback_data.clone());
                tex.clone()
            }
            None => {
                let tex = Texture::new_with_format(
                    cx,
                    TextureFormat::VecBGRAu8_32 {
                        width: W,
                        height: W,
                        data: Some(self.fallback_data.clone()),
                        updated: TextureUpdated::Full,
                    },
                ).label(cx, "vj/fallback-image");
                self.fallback_input = Some(tex.clone());
                tex
            }
        }
    }

    /// The document clock rate this frame: the constant `speed`, or its
    /// binding (clamped 0..8; integrated by the caller, so time never
    /// jumps when the rate changes).
    fn doc_speed(&self, doc: &EffectDoc) -> f32 {
        match &doc.speed_anim {
            Some(a) => {
                let v = a.value(&self.signals());
                if v.is_finite() { v.clamp(0.0, 8.0) } else { 1.0 }
            }
            None => doc.speed,
        }
    }

    /// The view's OWN clock by `dt` wall seconds (the `NextFrame` path):
    /// run time at the document's speed times SPD, the drive, and the
    /// free-running beat unless a host feeds it. No transport ever holds
    /// it; only a rig's run time lever does ([`VjFxView::hold_run_time`]),
    /// and then the beat, its latch and the cut edge still move.
    fn advance_own_clock(&mut self, dt: f64) {
        if let Some(doc) = &self.doc {
            let speed = self.doc_speed(doc) as f64 * self.speed_scale as f64;
            if self.run_hold.is_some() {
                self.apply_run_hold();
                self.advance_cam(None, true);
            } else {
                self.local_time += dt * speed;
                self.frame_dt = (dt * speed) as f32;
                self.advance_drive(dt * speed);
            }
        }
        if !self.host_beat {
            self.beat_pos += dt * self.bpm / 60.0;
        }
        self.latch_beat_hit();
    }

    /// TRAVEL: integrate loudness over document time (`dt_doc` already
    /// speed-scaled; zero while paused, so travel freezes with the picture).
    fn advance_drive(&mut self, dt_doc: f64) {
        let rate = 0.25 + 1.5 * self.hit[3] as f64;
        self.travel = (self.travel + dt_doc.max(0.0) * rate).rem_euclid(4096.0);
        self.advance_cam(Some(dt_doc), true);
    }

    /// The bindable camera's state: the orbit rate integrated over
    /// `orbit_dt` document seconds (None: the orbit stays) and, with
    /// `edge`, the cam_cut rising edge. Both only move while a clock runs.
    fn advance_cam(&mut self, orbit_dt: Option<f64>, edge: bool) {
        let Some(doc) = &self.doc else { return };
        if doc.cam.orbit_anim.is_none() && doc.cam.cut.is_none() {
            return;
        }
        let sig = self.signals();
        let Some(doc) = &self.doc else { return };
        if let (Some(orbit), Some(dt_doc)) = (&doc.cam.orbit_anim, orbit_dt) {
            let w = orbit.value(&sig);
            if w.is_finite() {
                self.cam_yaw = (self.cam_yaw + w * dt_doc as f32).rem_euclid(std::f32::consts::TAU);
            }
        }
        if let Some(cut) = doc.cam.cut.as_ref().filter(|_| edge) {
            let c = cut.value(&sig);
            if c > 0.5 && self.cam_cut_prev <= 0.5 {
                self.cam_cut_count = self.cam_cut_count.wrapping_add(1);
                let h = ((self.cam_cut_count as f32 * 0.618_034 + 0.31).fract() * 2.0 - 1.0).clamp(-1.0, 1.0);
                // Never the same angle twice in a row: at least a quarter
                // turn away (front-on families scale it down in camera()).
                self.cam_cut_offset = (self.cam_cut_offset + std::f32::consts::FRAC_PI_2
                    + h.abs() * std::f32::consts::PI)
                    .rem_euclid(std::f32::consts::TAU);
            }
            self.cam_cut_prev = if c.is_finite() { c } else { 0.0 };
        }
    }

    /// HITPULSE latch: the kick strength seen in the first fifth of each
    /// beat scales that beat's pulse (no kick on the beat = no pulse).
    fn latch_beat_hit(&mut self) {
        let index = self.beat_pos.floor();
        if index != self.beat_hit_index {
            self.beat_hit_index = index;
            self.beat_hit = self.hit[0];
        } else if self.beat_pos - index < 0.2 {
            self.beat_hit = self.beat_hit.max(self.hit[0]);
        }
    }

    /// The per-view uniforms beside the audio picture (audio_tex.rs
    /// `FrameUniforms`) for a pass of `size` pixels.
    fn frame_uniforms(&self, sig: &Signals, size: DVec2) -> FrameUniforms {
        let c = self.cycle_state();
        let w = size.x.max(1.0) as f32;
        let h = size.y.max(1.0) as f32;
        FrameUniforms {
            hit: vec4(self.hit[0], self.hit[1], self.hit[2], self.hit[3]),
            drive: vec4(
                sig.0[Signals::TRAVEL],
                sig.0[Signals::HITPULSE],
                sig.0[Signals::LIFT],
                if self.stereo { 1.0 } else { 0.0 },
            ),
            view: vec4(w / h, w, h, h / w),
            norm: vec4(self.norm[0], self.norm[1], self.norm[2], self.norm[3]),
            form: vec4(self.form[0], self.form[1], 0.0, 0.0),
            cycle: vec4(sig.0[Signals::CYCLE], sig.0[Signals::CYCLE_SECS], c[2] as f32, c[3] as f32),
        }
    }

    /// This frame's signal vector for the binding layer.
    fn signals(&self) -> Signals {
        let doc = self.doc.as_ref();
        let beat_rate = doc.map(|d| d.beat_rate).unwrap_or(1.0) as f64;
        let bar_beats = doc.map(|d| d.bar_beats).unwrap_or(4.0) as f64;
        let phase = (self.beat_pos * beat_rate).fract() as f32;
        let mut s = [0.0f32; super::expr::SIG_COUNT];
        s[Signals::TIME] = self.local_time as f32;
        s[Signals::DT] = self.frame_dt;
        s[Signals::BEAT] = self.beat_pos as f32;
        s[Signals::PHASE] = phase;
        s[Signals::BAR] = (self.beat_pos / bar_beats).fract() as f32;
        s[Signals::BPM] = self.bpm as f32;
        s[Signals::PULSE] = makepad_kinetic_type_live::beat_pulse(phase);
        s[Signals::ENERGY] = self.audio[0];
        s[Signals::BASS] = self.audio[1];
        s[Signals::MID] = self.audio[2];
        s[Signals::HIGH] = self.audio[3];
        s[Signals::KICK] = self.hit[0];
        s[Signals::SNARE] = self.hit[1];
        s[Signals::HAT] = self.hit[2];
        s[Signals::LOUD] = self.hit[3];
        s[Signals::LIFT] = if self.audio_bind.is_some() { self.lift } else { 0.5 };
        s[Signals::TRAVEL] = self.travel as f32;
        s[Signals::HITPULSE] = s[Signals::PULSE] * self.beat_hit;
        s[Signals::BASSN] = self.norm[0];
        s[Signals::MIDN] = self.norm[1];
        s[Signals::HIGHN] = self.norm[2];
        s[Signals::ENERGYN] = self.norm[3];
        s[Signals::DROP] = self.form[0];
        s[Signals::SECTION] = self.form[1];
        let cycle = self.cycle_state();
        s[Signals::CYCLE] = cycle[0] as f32;
        s[Signals::CYCLE_SECS] = cycle[1] as f32;
        // p0..p11 as signals, so any binding can route a dial ("0.4+p1*1.2").
        // Host override (a touched knob) wins; else the doc's own p binding,
        // evaluated against the BASE signals — a p-param's own binding sees
        // the other p's as 0, never itself (no cycles by construction).
        let base = Signals(s);
        for i in 0..USER_SLOTS {
            s[Signals::P0 + i] = self.user_override[i].unwrap_or_else(|| {
                doc.map(|d| d.params[i].value(&base)).unwrap_or(0.0)
            });
        }
        Signals(s)
    }

    /// The camera under the host zoom ([`zoom_pose`]): applied after the
    /// pose is known, so the engines' own rigs (the fly and crawl rigs,
    /// the tunnel's path) zoom exactly like the orbit rig.
    fn camera(&self, time: f32, sig: &Signals) -> CamPose {
        zoom_pose(self.doc_camera(time, sig), self.zoom)
    }

    /// The camera: engine-authored (tunnel) or the orbit rig. L-systems
    /// auto-frame from their mesh bounds; other engines have config-derived
    /// defaults; the document's cam_* keys win over everything.
    fn doc_camera(&self, time: f32, sig: &Signals) -> CamPose {
        let Some(doc) = &self.doc else {
            return CamPose { eye: vec3f(0.0, 2.0, 8.0), target: Vec3f::default(), fov: 50.0 };
        };
        // THE CYCLE's seconds for an engine rig that loops on it (the
        // tunnel's lap, the corridor flight), only when the document
        // declares `loop_secs`; `None` keeps them on run time.
        let cycle = doc.loop_secs.map(|_| self.cycle_state()[1] as f32);
        if let Some(pose) = doc.engine.camera(time, cycle) {
            return pose;
        }
        // THE FRONT-ON FAMILIES (audio geometry): they face the viewer, so
        // the default orbit would show them edge-on. At the default
        // `cam_orbit` they hold a fixed frontal camera with a slow sway (a
        // pure function of time: paused = still); any other `cam_orbit`
        // hands them to the orbit rig below.
        if let Some((target, dist, height)) = Self::front_frame(&doc.engine) {
            let (dist, height, fov) = self.cam_levels(doc, sig, dist, height);
            if (doc.cam.orbit - 0.12).abs() < 1.0e-4 {
                let period = std::f32::consts::TAU / 0.11;
                // A cam_cut swings a front-on family only a little (it must
                // stay readable from the front).
                let cut = (self.cam_cut_offset / std::f32::consts::PI - 1.0) * 0.35;
                let sway = ((time.rem_euclid(period)) * 0.11).sin() * 0.12 + cut;
                return CamPose {
                    eye: vec3f(target.x + sway.sin() * dist, height, target.z + sway.cos() * dist),
                    target,
                    fov,
                };
            }
            let yaw = self.cam_yaw_at(doc, time);
            return CamPose {
                eye: vec3f(target.x + yaw.sin() * dist, height, target.z + yaw.cos() * dist),
                target,
                fov,
            };
        }
        // Config-derived defaults per engine family.
        let (target, mut dist, height) = match &doc.engine {
            Engine::Kit(e) if e.framing().is_some() => e.framing().unwrap(),
            _ => (vec3f(0.0, 1.2, 0.0), 7.0, 1.8),
        };
        if let Some(d) = doc.cam.dist {
            dist = d;
        }
        let height = doc.cam.height.unwrap_or(height);
        let (dist, height, fov) = self.cam_levels(doc, sig, dist, height);
        let yaw = self.cam_yaw_at(doc, time);
        CamPose {
            eye: vec3f(target.x + yaw.sin() * dist, height, target.z + yaw.cos() * dist),
            target,
            fov,
        }
    }

    /// Resolve the bindable camera levels: a bound key wins over the
    /// constant/framing value it was handed.
    fn cam_levels(&self, doc: &EffectDoc, sig: &Signals, dist: f32, height: f32) -> (f32, f32, f32) {
        let pick = |a: &Option<super::expr::Animatable>, base: f32| match a {
            Some(a) => {
                let v = a.value(sig);
                if v.is_finite() { v } else { base }
            }
            None => base,
        };
        let dist = pick(&doc.cam.dist_anim, dist).clamp(0.05, 1000.0);
        let height = pick(&doc.cam.height_anim, height).clamp(-1000.0, 1000.0);
        let fov = pick(&doc.cam.fov_anim, doc.cam.fov).clamp(20.0, 120.0);
        (dist, height, fov)
    }

    /// Orbit yaw: time x constant rate, or the integrated bound rate, plus
    /// the last cam_cut offset.
    fn cam_yaw_at(&self, doc: &EffectDoc, time: f32) -> f32 {
        let base = if doc.cam.orbit_anim.is_some() { self.cam_yaw } else { time * doc.cam.orbit };
        base + self.cam_cut_offset
    }

    /// Frontal framing (target, distance, eye height) for the audio-
    /// geometry families; `None` for everything else.
    fn front_frame(engine: &Engine) -> Option<(Vec3f, f32, f32)> {
        Some(match engine {
            Engine::Kit(e) if e.def.front => e.framing()?,
            _ => return None,
        })
    }

    /// The per-frame script tick: a kit that takes a `script:` (the
    /// emitters) has the document's `frame:` function called with a
    /// snapshot and its returned records packed into the kit's buffer
    /// (kit_script.rs), bounded by an instruction limit — a runaway script
    /// clips loudly (status) and never stalls the frame.
    fn run_frame_tick(&mut self, cx: &mut Cx) {
        let Some(doc) = &self.doc else { return };
        let Some(frame_fn) = &doc.frame_fn else { return };
        let Engine::Kit(e) = &doc.engine else { return };
        let Some(script) = e.def.script.clone() else { return };
        let fn_obj = frame_fn.as_object();
        let sig = self.signals();
        let Some(Engine::Kit(e)) = self.doc.as_mut().map(|d| &mut d.engine) else { return };
        let report = super::kit_script::run(cx, &script, fn_obj, &sig, e);
        self.tick_ms = report.ms;
        self.tick_instructions = report.instructions;
        if report.error.is_some() {
            self.tick_error = report.error;
        }
    }

    fn draw_scene(&mut self, cx: &mut Cx2d, pass_rect: Rect, sig: &Signals) {
        let lines_only = matches!(self.doc.as_ref().map(|d| &d.engine), Some(Engine::Kit(e)) if e.def.mesh.is_none() && e.def.lines.is_some());
        let Some(doc) = self.doc.as_mut() else { return };
        let time = sig.0[Signals::TIME];
        let beat = sig.0[Signals::BEAT];
        let phase = sig.0[Signals::PHASE];
        let pulse = sig.0[Signals::PULSE] * doc.beat_pulse.value(sig);
        let growth = match doc.grow {
            GrowMode::Off => 1.3,
            GrowMode::Loop => ((self.beat_pos / doc.grow_beats as f64).fract() as f32) * 1.3,
            GrowMode::PingPong => {
                let t = ((self.beat_pos / doc.grow_beats as f64).fract() as f32) * 2.0;
                (if t > 1.0 { 2.0 - t } else { t }) * 1.2
            }
        };

        // CPU path: regen if the engine needs it (static engines: once).
        let t0 = Cx::monotonic_now();
        let mut dirty = doc.engine.regen(self.frame_dt, sig, &mut self.mesh);
        // The depth cloud's points, on the levers the kit just wrote.
        if let (Some(host), Engine::Kit(kit)) = (self.depth.as_mut(), &mut doc.engine) {
            dirty |= host.regen(kit, &mut self.mesh);
        }
        if let Some(cap) = self.mesh_cap.filter(|_| dirty) {
            self.mesh_high = self.mesh_high.max((self.mesh.verts.len() + self.mesh.idx.len()) * 4);
            if super::prepare::clip_mesh(&mut self.mesh, cap) {
                self.status = format!("{} — geometry held to its {} KiB bound", self.status_doc, cap >> 10);
            }
        }
        let regen_ms = PerfProbe::since(t0);
        self.perf.cur[P_REGEN] += regen_ms;
        if dirty {
            self.perf.rebuilds += 1;
            self.regen_ms = ((Cx::monotonic_now() - t0).max(0.0) * 1000.0) as f32;
            self.mesh_version = self.mesh_version.wrapping_add(1);
            self.note_mesh_bounds();
        }
        self.show_depth_status();
        // Upload when the mesh changed — and, on a pooled bake step, when
        // THIS step's geometry copy has never seen the current mesh (its
        // `geometry` was swapped in by bake_begin, so the upload below
        // lands in the step's own buffer, never a shared one).
        // The prebuilt-mesh flag is consumed on every draw: left set by a
        // first draw that was `dirty` anyway (a text engine rebuilds on its
        // first draw once its text is set), it would upload again next
        // draw — the recycled, now EMPTY mesh — and leave the geometry
        // without buffers ("vertex_buffer None", nothing drawn).
        let live_upload = std::mem::take(&mut self.live_upload);
        // A prebuilt mesh (the live seam) was never `dirty` here.
        let upload = dirty || live_upload;
        if upload {
            let perf_up = Cx::monotonic_now();
            self.perf.uploads += 1;
            self.perf.verts = self.mesh.vertex_count();
            self.perf.tris = self.mesh.triangle_count();
            self.perf.upload_bytes += (self.mesh.verts.len() + self.mesh.idx.len()) * 4;
            let geometry = self.geometry.get_or_insert_with(|| Geometry::new(cx.cx));
            geometry.update_with_recycled_buffers(cx.cx, &mut self.mesh.idx, &mut self.mesh.verts);
            self.perf.cur[P_UPLOAD] += PerfProbe::since(perf_up);
        }
        // A kit of hairlines alone has no mesh: its lines still draw.
        let geometry_id = self.geometry.as_ref().map(|g| g.geometry_id());
        if geometry_id.is_none() && !lines_only {
            return;
        }

        let backdrop_geometry_id = Some(self.clip_quad_id(cx.cx));

        // Camera → pass uniforms (the view override last, so camera_pos,
        // camera_inv and everything a shader derives from them follow).
        let (cam, view) = pass_view(self.camera(time, sig), &self.view_override);
        let aspect = (pass_rect.size.x / pass_rect.size.y).max(0.001) as f32;
        let scene_state = SceneState3D {
            time: self.local_time,
            camera_pos: cam.eye,
            view,
            projection: Mat4f::perspective(cam.fov, aspect, 0.05, 300.0),
            viewport_rect: pass_rect,
        };
        self.pass.set_camera(cx.cx, scene_state.view, scene_state.projection);

        // CONTENT COUPLING GATE: true only when REAL host content sits in
        // input0 (channel video in effect-pass mode). The animated fallback
        // pattern and a doc-requested sim field both gate to false, so a
        // coupling can never leak the test pattern into the standalone look.
        let has_content = {
            let field_request = self
                .doc
                .as_ref()
                .and_then(|d| d.input0.as_deref())
                .is_some_and(|s| s.starts_with("field:"));
            // The text texture counts as real content: the document asked
            // for it (`input0: "text"`), so the couplings paper it.
            self.text_frame.is_some() || (self.input0.is_some() && !field_request)
        };
        let (eng_u, user, user_b, user_c, anim, fog, palette) = {
            let doc = self.doc.as_ref().unwrap();
            (
                doc.engine.uniforms(),
                vec4(
                    sig.0[Signals::P0],
                    sig.0[Signals::P1],
                    sig.0[Signals::P2],
                    sig.0[Signals::P3],
                ),
                vec4(
                    sig.0[Signals::P4],
                    sig.0[Signals::P5],
                    sig.0[Signals::P6],
                    sig.0[Signals::P7],
                ),
                vec4(
                    sig.0[Signals::P8],
                    sig.0[Signals::P9],
                    sig.0[Signals::P10],
                    sig.0[Signals::P11],
                ),
                vec4(
                    doc.sway.value(sig),
                    doc.sway_freq.value(sig),
                    growth,
                    doc.twist.value(sig),
                ),
                vec4(
                    doc.fog.value(sig).max(0.0),
                    doc.glow.value(sig),
                    // fog.z = the doc's `content` strength, pre-gated: 0
                    // means "exactly the classic standalone look" by law.
                    if has_content {
                        doc.content.value(sig).clamp(0.0, 1.0)
                    } else {
                        0.0
                    },
                    0.0,
                ),
                Self::resolve_palette(doc, self.color_override),
            )
        };
        let time_beat = vec4(time, beat, phase, pulse);
        let sig_v = vec4(
            sig.0[Signals::BAR],
            sig.0[Signals::BPM],
            sig.0[Signals::ENERGY],
            sig.0[Signals::DT],
        );

        // Texture input 0: a doc-requested graph state wins ("field:<name>",
        // a kit's or the document's `sims:` pass), then the host's texture,
        // then the animated fallback.
        let field_input = self
            .doc
            .as_ref()
            .and_then(|d| d.input0.as_deref())
            .and_then(|s| s.strip_prefix("field:"))
            .and_then(|n| self.post.state(n));
        // `input0: "text"` wins over both: the document's request.
        let text_in = self.text_frame.clone();
        let input0 = match text_in.clone().or(field_input).or_else(|| self.input0.clone()) {
            Some(tex) => Some(tex),
            None => Some(self.update_fallback_input(cx.cx, time, pulse)),
        };
        // A real channel video bound while the document asks for text is
        // offered as input1 instead (design section 6).
        let input1 = self
            .input1
            .clone()
            .or_else(|| text_in.as_ref().and(self.input0.clone()));
        // Lifted out of `self` before the draw calls borrow their own
        // fields: the macro below cannot re-borrow `self` while it holds
        // `&mut self.draw_<family>`.
        let audio_bind = self.audio_bind.clone();
        let frame_u = self.frame_uniforms(sig, pass_rect.size);
        let wipe = self.kit_wipe(cx.cx);
        // THE FLAT VIEW: off its stock, a fullscreen kit draws its frame
        // on the view's quads (the uv it draws at in each corner) in place
        // of its own quad, and reads no zoom of its own (rm.y 0 is stock to
        // the screen, grid and fluid kits; the raymarcher keeps the zoom as
        // its dolly). At the stock view nothing here changes.
        let flat = self.flat_view();
        let flat_quads = flat.map(|f| self.flat_geometry_id(cx.cx, f, aspect));
        let rm_zoom = match flat {
            Some(f) if f.scales => 0.0,
            _ => self.zoom,
        };
        let doc = self.doc.as_ref().unwrap();
        let cx3d = &mut Cx3d::new(cx.cx);
        self.draw_list.begin_always(cx3d);
        let uniforms_gen = cx3d.cx.next_uniform_gen();
        cx3d.cx.draw_lists[self.draw_list.id()]
            .set_uniform_view_transform(&Mat4f::identity(), uniforms_gen);

        let shader = doc.engine.draw_shader();

        // THE CONTENT BACKDROP, drawn FIRST so every engine paints over it.
        // Three gates, all of which must hold: real content bound, a
        // non-zero `content` strength, and a family that asked for one.
        // Skipping the draw is what makes `content: 0` bit-exact classic.
        let bd_level = super::engine_kit::backdrop_of(shader);
        if has_content && fog.z > 0.001 && bd_level > 0.0 {
            if let (Some(tex), Some(bg_id)) = (&input0, backdrop_geometry_id) {
                let d = &mut self.draw_backdrop;
                d.draw_vars.set_texture(0, tex);
                d.time_beat = time_beat;
                d.sig = sig_v;
                d.col_bg = palette[0];
                // fog.w = the family's dim; fog.z = pre-gated strength.
                d.fog = vec4(fog.x, fog.y, fog.z, bd_level);
                d.draw_vars.geometry_id = Some(bg_id);
                if d.draw_vars.can_instance() {
                    let new_area = cx3d.add_instance(&mut d.draw_vars);
                    d.draw_vars.area = cx3d.update_area_refs(d.draw_vars.area, new_area);
                }
            }
        }

        {
            // Deck A in 0, deck B in 1 for a two-deck kit (a missing
            // deck samples empty, never the animated fallback); else
            // input0 in 0. `rm` = (aspect, host zoom).
            if let Engine::Kit(e) = &doc.engine {
                // The kit's graph states (its `sims:`), bound by name.
                let states: Vec<(LiveId, Texture)> =
                    e.def.binds.iter().filter_map(|(slot, state)| self.post.state(state).map(|t| (*slot, t))).collect();
                let ring = self.ring.as_ref();
                let d = &mut self.draw_kit;
                if let Some(sid) = d.draw_vars.draw_shader_id {
                    let textures = &cx3d.cx.draw_shaders[sid.index].mapping.textures;
                    let slots: Vec<(usize, Texture)> = states
                        .into_iter()
                        .filter_map(|(slot, tex)| textures.iter().position(|t| t.id == slot).map(|i| (i, tex)))
                        .collect();
                    for (i, tex) in slots {
                        d.draw_vars.set_texture(i, &tex);
                    }
                }
                if let Some(ring) = ring {
                    ring.bind(cx3d.cx, &mut d.draw_vars);
                }
                super::wipe_library::bind(cx3d.cx, &mut d.draw_vars, wipe.as_ref());
                match (&input0, &self.input0, e.decks) {
                    (_, Some(tex), 2) => d.draw_vars.set_texture(0, tex),
                    (_, None, 2) => d.draw_vars.empty_texture(0),
                    (Some(tex), _, _) => d.draw_vars.set_texture(0, tex),
                    _ => {}
                }
                // tex1: deck B, or the channel video a text document
                // offers beside its text; an unbound slot samples empty.
                match &input1 {
                    Some(tex) => d.draw_vars.set_texture(1, tex),
                    None => d.draw_vars.empty_texture(1),
                }
                d.rm = vec4(aspect, rm_zoom, 0.0, 0.0);
                d.set_kit_frame(cx3d.cx, &e.out);
                // The depth cloud's map (depth_host.rs) on `depth_tex`: a
                // new map is one small upload, the grid stays as it is.
                if let Some(host) = self.depth.as_mut() {
                    host.bind(cx3d.cx, &mut d.draw_vars);
                }
            }
            let d = &mut self.draw_kit;
            // The audio picture, bound by name (a shader that declares
            // no `audio_tex` ignores it), then the frame's uniforms.
            bind_frame(cx3d.cx, &mut d.draw_vars, audio_bind.as_ref(), &frame_u);
            d.time_beat = time_beat;
            d.sig = sig_v;
            d.user = user;
            d.user_b = user_b;
            d.user_c = user_c;
            d.anim = anim;
            d.shape = eng_u.shape;
            d.flow = eng_u.flow;
            d.col_bg = palette[0];
            d.col_a = palette[1];
            d.col_b = palette[2];
            d.col_c = palette[3];
            d.fog = fog;
            d.draw_vars.set_uniform(cx3d.cx, live_id!(has_content), &[if has_content { 1.0 } else { 0.0 }]);
            d.draw_vars.geometry_id = flat_quads.or(geometry_id);
            if d.draw_vars.geometry_id.is_some() && d.draw_vars.can_instance() {
                let new_area = cx3d.add_instance(&mut d.draw_vars);
                d.draw_vars.area = cx3d.update_area_refs(d.draw_vars.area, new_area);
            }
            // The kit's hairlines over its mesh, through the same camera
            // (makepad-render-lines: linear, may exceed 1 and bloom).
            if let Engine::Kit(e) = &doc.engine {
                if !e.lines.is_empty() {
                    if self.line_renderer.is_none() {
                        self.line_renderer = makepad_render_lines::LineRenderer::new(cx3d.cx.cx);
                    }
                    if let Some(lr) = &mut self.line_renderer {
                        let mut style = e.def.line_style;
                        style.time = self.local_time as f32;
                        let mut batch = makepad_render_lines::LineBatch::new(style);
                        batch.push_segment_records(&e.lines);
                        let dpi = cx3d.cx.current_dpi_factor() as f32;
                        let px = ((pass_rect.size.x as f32 * dpi).max(1.0), (pass_rect.size.y as f32 * dpi).max(1.0));
                        let view = makepad_render_lines::LineView::world(&scene_state.view, &scene_state.projection, px, dpi);
                        lr.draw_lines(cx3d.cx, &view, &batch);
                    }
                }
            }
        }
        self.draw_list.end(cx3d);
    }
}

/// A kinetic kit's camera under the host zoom and the view override, the
/// way every other camera takes them ([`zoom_pose`], then [`pass_view`]'s
/// [`override_pose`]): after the kit's own framing and `camera_fn`, about
/// the kit's own up. Stock zoom and identity give back what came in.
fn kinetic_view(c: KineticCamera, zoom: f32, over: &ViewOverride) -> KineticCamera {
    let pose = zoom_pose(CamPose { eye: c.eye, target: c.target, fov: c.fov }, zoom);
    let (pose, up) = override_pose(pose, c.up, over);
    KineticCamera { eye: pose.eye, target: pose.target, up, fov: pose.fov }
}

/// The pass camera for the (zoomed) document pose under the view override
/// ([`override_pose`]): the pose the eye ends up at and the view matrix.
/// Identity is exactly the stock `look_at` with the world up.
fn pass_view(cam: CamPose, over: &ViewOverride) -> (CamPose, Mat4f) {
    let (cam, up) = override_pose(cam, vec3f(0.0, 1.0, 0.0), over);
    (cam, Mat4f::look_at(cam.eye, cam.target, up))
}

/// The kit engines whose look is the picture on input 0 drawn again: the
/// screen kit and the grid kit.
fn screen_like(engine: &str) -> bool {
    matches!(engine, "screen" | "grid")
}

impl WidgetNode for VjFxView {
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

impl Widget for VjFxView {
    fn handle_event(&mut self, cx: &mut Cx, event: &Event, _scope: &mut Scope) {
        // The rss source's replies (text_sources.rs).
        if matches!(event, Event::NetworkResponses(_)) {
            let wall = cx.seconds_since_app_start();
            if self.text_sources.handle_event(event, wall) {
                self.area.redraw(cx);
            }
        }
        // A new colour override: a ticking view would draw it next frame
        // anyway, one that is not ticking (not live, a frozen capture) only
        // when asked.
        if std::mem::take(&mut self.color_redraw) {
            self.area.redraw(cx);
        }
        if self.next_frame.is_event(event).is_some() && self.live && !self.manual_clock {
            let perf_t0 = Cx::monotonic_now();
            let time = cx.seconds_since_app_start();
            let last = self.last_time.replace(time).unwrap_or(time);
            let mut dt = (time - last).clamp(0.0, 0.1);
            // Deterministic capture: fixed step for a fixed budget, then
            // freeze (no clock, no redraw) so the grab is reproducible.
            if let Some((fixed, frames)) = self.capture {
                if self.capture_frame >= frames {
                    return;
                }
                self.capture_frame += 1;
                dt = fixed;
            }
            // The ring records on real time, paused or not: the picture
            // under the effect keeps playing.
            if let Some(ring) = &mut self.ring {
                ring.advance(dt);
            }
            if !self.paused {
                self.advance_own_clock(dt);
                // The bounded per-frame script tick (a kit's `script:`).
                self.run_frame_tick(cx);
            }
            if self.doc.is_some() {
                self.area.redraw(cx);
            }
            self.next_frame = cx.new_next_frame();
            self.perf.cur[P_TICK] += PerfProbe::since(perf_t0);
        }
    }

    fn draw_walk(&mut self, cx: &mut Cx2d, _scope: &mut Scope, walk: Walk) -> DrawStep {
        let rect = cx.walk_turtle_with_area(&mut self.area, walk);
        if self.doc.is_none() {
            return DrawStep::done();
        }
        let perf_t0 = Cx::monotonic_now();
        self.ensure_initialized(cx.cx);
        let pass_rect = if self.composite && rect.size.x > 1.0 && rect.size.y > 1.0 {
            Rect { pos: dvec2(0.0, 0.0), size: rect.size }
        } else {
            Rect { pos: dvec2(0.0, 0.0), size: self.slot_size.unwrap_or(SLOT_PASS) }
        };
        let sig = self.signals();
        let chain_input = self.render_scene(cx, pass_rect, &sig);
        // The frame's step is taken: a draw before the clock moves again (a
        // redraw while paused or frozen, the grab's repaint, the draw
        // between a load and its first tick) steps the CPU kit and the sims
        // by nothing, rather than by this frame's dt once more per draw.
        self.frame_dt = 0.0;
        let final_texture = self.render_chain(cx, pass_rect, &sig, chain_input);
        self.out_texture = Some(final_texture.clone());

        // -- present -------------------------------------------------------
        if self.composite && rect.size.x > 1.0 && rect.size.y > 1.0 {
            self.draw_present.draw_vars.set_texture(0, &final_texture);
            self.draw_present.draw_abs(cx, rect);
            self.area = self.draw_present.area();
            cx.set_pass_area(&self.pass, self.area);
        }
        let name = self.doc.as_ref().map(|d| d.name.as_str()).unwrap_or("");
        self.perf.frame_end(name, PerfProbe::since(perf_t0), self.local_time);
        DrawStep::done()
    }
}

impl VjFxView {
    /// The offscreen SCENE HALF of one frame: the engine's own pass (or the
    /// screen family's quad pass / the fluid view pass), producing the
    /// texture the stage chain reads. Extracted from `draw_walk` verbatim so
    /// the bake seam can encode it into a pooled step.
    /// ADMISSION: reserve what this frame's targets take (the half-float
    /// scene with its depth, and the graph's plan) in the device-wide GPU
    /// admission client. Its HAL snapshot includes actual device usage; pending plans
    /// share the Cx's reservations (decks, layers, previews). A frame that does not fit is
    /// not drawn: the view keeps its last picture and says why.
    fn admit_gpu(&mut self, cx: &Cx2d, pass_rect: Rect) -> bool {
        let dpi = cx.current_dpi_factor().max(0.25);
        let (w, h) = ((pass_rect.size.x * dpi).round().max(1.0) as u64, (pass_rect.size.y * dpi).round().max(1.0) as u64);
        if let Some(ring) = &mut self.ring {
            ring.fit((w as u32, h as u32));
        }
        let ring = self.ring.as_ref().map_or(0, |r| r.bytes());
        let Some(need) = w.checked_mul(h).and_then(|n| n.checked_mul(8 + 4)).and_then(|n| n.checked_add(self.post.plan_bytes())).and_then(|n| n.checked_add(ring)) else {
            self.status = format!("{} — not drawn: GPU target size overflow", self.status_doc);
            return false;
        };
        if self.gpu_hold.as_ref().is_some_and(|(held, _)| *held == need) {
            return true;
        }
        let label = self.doc.as_ref().map_or_else(|| "effect".to_string(), |d| format!("effect {}", d.name));
        let doc = self.gpu_doc.get_or_insert_with(|| cx.gpu_admission().register(label));
        self.gpu_hold = None;
        match doc.admit(need) {
            Ok(r) => {
                self.gpu_hold = Some((need, r));
                true
            }
            Err(e) => {
                let why = format!("{} — not drawn: {e}", self.status_doc);
                if self.status != why {
                    log!("vj effect: {e}");
                    self.status = why;
                }
                false
            }
        }
    }

    fn render_scene(&mut self, cx: &mut Cx2d, pass_rect: Rect, sig: &Signals) -> Texture {
        let perf_t0 = Cx::monotonic_now();
        self.kit_passes = None;
        if !self.admit_gpu(cx, pass_rect) {
            self.live_scene_pass = false;
            return self.out_texture.clone().unwrap_or_else(|| self.color_texture.clone());
        }
        let out = self.render_scene_inner(cx, pass_rect, sig);
        self.perf.cur[P_SCENE] += PerfProbe::since(perf_t0);
        out
    }

    fn render_scene_inner(&mut self, cx: &mut Cx2d, pass_rect: Rect, sig: &Signals) -> Texture {
        let sig = *sig;
        self.live_scene_pass = true;
        self.ring_first = None;
        self.scene_paint = Some(cx.cx.repaint_id());
        // The flat view's square units (the pointer reads them below).
        self.pass_aspect = (pass_rect.size.x / pass_rect.size.y.max(1e-6)).max(0.001) as f32;
        // -- text (pick, layout, the text texture) BEFORE any scene pass
        // begins: the text pass attaches as a child of the host's pass and
        // so renders ahead of the scene that samples it.
        self.update_text(cx);
        // -- simulation state: the graph's `@pre` passes, parented under the
        // scene pass that samples them ([`VjFxView::graph_state`]).
        if self.post.has_pre() {
            let dpi = cx.current_dpi_factor().max(0.25);
            let pixels = ((pass_rect.size.x * dpi).round().max(1.0) as u32, (pass_rect.size.y * dpi).round().max(1.0) as u32);
            let stand_in = self.color_texture.clone();
            let host = self.post_host_values();
            if let Err(e) = self.post.run_pre(cx, &stand_in, pixels, &sig, &host, self.pass.draw_pass_id()) {
                self.status = format!("{} — post: {e}", self.status_doc);
                log!("vj post: {e}");
            }
        }
        // -- a kinetic document: its kit draws the whole scene.
        if self.kinetic.is_some() {
            self.live_scene_pass = false;
            let dpi = cx.current_dpi_factor().max(0.25);
            let px = ((pass_rect.size.x * dpi).round().max(1.0) as u32, (pass_rect.size.y * dpi).round().max(1.0) as u32);
            let frame = self.kinetic_frame(&sig, self.kinetic_text.2);
            let (text, at, colors) = (self.kinetic_text.0.clone(), self.kinetic_text.1, self.color_override);
            let font = self.font_override.clone().map(makepad_kinetic_type_live::FontSource::Path);
            let camera = self.kinetic_camera_over();
            let screen = self.kinetic_screen_over();
            let shown = self.kinetic.as_mut().and_then(|h| h.view(cx.cx)).and_then(|view| {
                view.set_colors(colors);
                // The deck's zoom and view gizmo on the kit's camera; the
                // flat view on a form that keeps its own (the kit's view
                // gives each form the one it takes).
                view.set_camera_over(camera);
                view.set_screen_over(screen);
                // Before the text: a new font clears the shaped text, so
                // the same words at the same arrival time are rebuilt.
                view.set_font(font);
                view.set_text(cx.cx, &text, at);
                view.render(cx, px, &frame)
            });
            if let Some(t) = shown {
                // Linked ahead of the graph's first pass (`render_chain`).
                self.kit_passes = self.kinetic.as_ref().and_then(|h| h.passes());
                return t;
            }
            return self.color_texture.clone();
        }
        // -- the depth cloud's picture for the depth model (depth_host.rs):
        // its grab pass attaches here, ahead of the scene that draws the
        // points.
        if let Some(host) = self.depth.as_mut() {
            host.grab(cx, self.input0.as_ref());
        }
        // -- the time ring: this frame's tile of input 0, written before
        // the scene pass that samples it.
        let ring_pass = if self.ring.is_some() {
            let time = sig.0[Signals::TIME];
            let pulse = sig.0[Signals::PULSE] * self.doc.as_ref().map_or(0.0, |d| d.beat_pulse.value(&sig));
            let source = match self.input0.clone() {
                Some(tex) => tex,
                None => self.update_fallback_input(cx.cx, time, pulse),
            };
            let ring = self.ring.as_mut().unwrap();
            ring.record(cx, &mut self.draw_ring, &source)
        } else {
            None
        };
        // -- scene pass --------------------------------------------------
        let clear = self.colors()[0];
        self.pass.set_size(cx, pass_rect.size);
        self.pass.set_color_texture(
            cx,
            &self.color_texture,
            DrawPassClearColor::ClearWith(clear),
        );
        self.pass.set_depth_texture(
            cx,
            &self.depth_texture,
            DrawPassClearDepth::ClearWith(1.0),
        );
        cx.make_child_pass(&self.pass);
        if let Some(ring_pass) = ring_pass {
            cx.set_pass_parent(ring_pass, self.pass.draw_pass_id());
            self.ring_first = Some(ring_pass);
        }
        self.link_text_consumer(cx.cx, self.pass.draw_pass_id());
        cx.begin_pass(&self.pass, None);
        self.pass.set_size(cx, pass_rect.size);
        self.draw_scene(cx, pass_rect, &sig);
        cx.end_pass(&self.pass);
        self.color_texture.clone()
    }

    /// What the document's graph reads from the host beside the signals:
    /// the live palette (the colour override included), the seed and the
    /// hover ([`VjFxView::set_pointer`]).
    fn post_host_values(&self) -> super::graph_post::HostValues {
        let c = self.colors();
        super::graph_post::HostValues {
            palette: [0, 1, 2, 3].map(|i| [c[i].x, c[i].y, c[i].z, c[i].w]),
            seed: self.doc.as_ref().map_or(0.0, |d| d.seed as f32),
            pointer: self.pointer_host_value(),
        }
    }

    /// A named pass's output of the document's graph (simulation state,
    /// `@pre`), for a draw that samples it.
    pub fn graph_state(&self, name: &str) -> Option<Texture> {
        self.post.state(name)
    }

    /// The CHAIN HALF: the document's graph over the scene output (every
    /// document has one: its display transform is a pass).
    fn render_chain(
        &mut self,
        cx: &mut Cx2d,
        pass_rect: Rect,
        sig: &Signals,
        chain_input: Texture,
    ) -> Texture {
        if self.post.is_empty() {
            return chain_input;
        }
        let perf_t0 = Cx::monotonic_now();
        let dpi = cx.current_dpi_factor().max(0.25);
        let pixels = ((pass_rect.size.x * dpi).round().max(1.0) as u32, (pass_rect.size.y * dpi).round().max(1.0) as u32);
        let depth = self.live_scene_pass.then(|| self.depth_texture.clone());
        let host = self.post_host_values();
        let out = match self.post.run(cx, &chain_input, depth.as_ref(), pixels, sig, &host) {
            Ok(Some(out)) => out,
            // Compiling: the previous frame stays up (or the scene).
            Ok(None) => self.out_texture.clone().unwrap_or(chain_input),
            Err(e) => {
                self.status = format!("{} — post: {e}", self.status_doc);
                log!("vj post: {e}");
                self.out_texture.clone().unwrap_or(chain_input)
            }
        };
        // The scene pass produces what the graph's first pass reads: say so
        // as a pass parent, so the order never depends on pass-pool ids.
        let same_paint = self.scene_paint == Some(cx.cx.repaint_id());
        if let (true, true, Some((first, _))) = (self.live_scene_pass, same_paint, self.post.last_run()) {
            self.pass.set_pass_parent(cx, first);
        }
        // So does a kinetic document's kit: left under the pass being drawn,
        // its passes painted after a graph the host orders deeper, which then
        // read a picture still to paint, every frame, and so did whatever
        // read the graph (a transition then never counted as painted).
        if let (Some(kit), true, Some((first, _))) = (self.kit_passes, same_paint, self.post.last_run()) {
            cx.set_pass_parent(kit.last, first);
        }
        self.perf.cur[P_CHAIN] += PerfProbe::since(perf_t0);
        out
    }

    // -- KINETIC TEXT, the slow path ----------------------------------------

    /// Once per frame before the scene: resolve the document's text request
    /// against the feed for its kit, and draw the text picture for
    /// `input0: "text"`. Cheap when nothing
    /// changed: one resolve (a hash of the picked lines) and a spec compare.
    fn update_text(&mut self, cx: &mut Cx2d) {
        let perf_t0 = Cx::monotonic_now();
        self.update_text_inner(cx);
        self.perf.cur[P_TEXT] += PerfProbe::since(perf_t0);
    }

    fn update_text_inner(&mut self, cx: &mut Cx2d) {
        self.text_frame = None;
        let over = self.text_override.as_ref();
        let (engine_req, pic_req, seed) = match &self.doc {
            Some(doc) => (
                matches!(doc.engine, Engine::Kinetic(_)).then(|| Self::effective_request(over, &doc.text_request)),
                (doc.input0.as_deref() == Some("text")).then(|| Self::effective_request(over, &doc.text_request)),
                doc.seed,
            ),
            None => return,
        };
        if engine_req.is_none() && pic_req.is_none() {
            return;
        }
        self.text_feed.bpm = self.bpm as f32;
        let wall = cx.cx.seconds_since_app_start();
        for req in [engine_req.as_ref(), pic_req.as_ref()].into_iter().flatten() {
            self.text_sources.poll(cx.cx, req, wall, self.local_time, &mut self.text_feed);
        }
        if let Some(req) = engine_req {
            let t = Cx::monotonic_now();
            self.text_pick_engine.first_beat = self.manual_clock.then_some(0.0);
            // A document's first text is its own, there from time 0: its
            // picture must not depend on where rendering started (a seek on
            // a host-locked clock) or on whether the first draw came before
            // or after the first tick.
            let stamp = if self.text_rev.is_none() { 0.0 } else { self.text_stamp() };
            let pick = self.text_pick_engine.resolve(&self.text_feed, &req, self.beat_pos, seed);
            let (lines, progress, revision) = (Self::shown_lines(pick, &req), pick.progress, pick.revision);
            if self.text_rev != Some(revision) {
                self.text_rev = Some(revision);
                self.perf.relayouts += 1;
                self.kinetic_text.1 = stamp;
            }
            self.kinetic_text.0 = lines.join("\n");
            // The sung fraction only from a karaoke source.
            self.kinetic_text.2 = if text_feed::is_lyric_source(&req.source) { progress } else { -1.0 };
            self.perf.cur[P_LAYOUT] += PerfProbe::since(t);
        }
        if let Some(req) = pic_req {
            let t = Cx::monotonic_now();
            let stamp = if self.text_picture_rev.is_none() { 0.0 } else { self.text_stamp() };
            let pick = self.text_pick_tex.resolve(&self.text_feed, &req, self.beat_pos, seed);
            let (lines, progress, revision) = (Self::shown_lines(pick, &req), pick.progress, pick.revision);
            if self.text_picture_rev != Some(revision) {
                self.text_picture_rev = Some(revision);
                self.text_picture_at = stamp;
            }
            let sung = if text_feed::is_lyric_source(&req.source) { progress } else { -1.0 };
            let frame = self.kinetic_frame(&self.signals(), sung);
            let at = self.text_picture_at;
            let host = self.text_picture.get_or_insert_with(|| match makepad_kinetic_kits::kit("text_picture") {
                Some(source) => KineticHost::new("text_picture", source),
                None => KineticHost::failed("text_picture", "no kinetic kit `text_picture`".into()),
            });
            let font = self.font_override.clone().map(makepad_kinetic_type_live::FontSource::Path);
            self.text_frame = host.view(cx.cx).and_then(|view| {
                view.set_colors(None);
                view.set_font(font);
                view.set_text(cx.cx, &lines.join("\n"), at);
                view.render(cx, (1024, 256), &frame)
            });
            self.perf.cur[P_TEXTEX] += PerfProbe::since(t);
        }
    }

    /// The host's hand on a kinetic kit's camera ([`kinetic_view`]): the
    /// zoom and the view override as this frame has them; `None` at the
    /// stock view and for a `flat` kit, so the kit's camera is left alone.
    /// (A picture form read flat by the backdrop is passed over by the kit's
    /// view itself, on the frame its form dial picks it.)
    fn kinetic_camera_over(&self) -> Option<CameraOver> {
        let (zoom, over) = (self.zoom, self.view_override);
        let flat = matches!(self.doc.as_ref().map(|d| &d.engine), Some(Engine::Kinetic(k)) if k.flat);
        if flat || ((zoom - 1.0).abs() <= 1e-6 && over.is_identity()) {
            return None;
        }
        Some(Box::new(move |c| kinetic_view(c, zoom, &over)))
    }

    /// THE FLAT VIEW for a kinetic kit's flat form (`ScreenOver`: the roll,
    /// the pan and the zoom, about the frame's centre): `None` at the stock
    /// view ([`flat_is_identity`]). The kit's view hands it only to a form
    /// that keeps its own camera ([`Self::is_2d`]); a form that turns takes
    /// [`Self::kinetic_camera_over`] instead.
    fn kinetic_screen_over(&self) -> Option<ScreenOver> {
        let over = self.view_override;
        if !matches!(self.doc.as_ref().map(|d| &d.engine), Some(Engine::Kinetic(_))) || flat_is_identity(&over, self.zoom) {
            return None;
        }
        Some(ScreenOver { roll: over.roll, pan_x: over.pan_x, pan_y: over.pan_y, zoom: self.zoom })
    }

    /// The frame a kit is drawn with: the view's clocks and levels, the
    /// dials, the channel's picture, the sound, and the sung fraction
    /// (`sung` < 0: none).
    fn kinetic_frame(&self, sig: &Signals, sung: f32) -> KineticFrame {
        let s = &sig.0;
        KineticFrame {
            time: s[Signals::TIME],
            beat: self.beat_pos as f32,
            bpm: s[Signals::BPM],
            energy: s[Signals::ENERGY],
            bands: self.audio_bind.as_ref().map_or([0.0; 3], |a| [a.env.x, a.env.y, a.env.z]),
            // Kit dial k is the document's k-th dial, on that dial's slot (a
            // kit's own list: p0 p1 p2 p4 .. p10, `KineticSpec::read`; never
            // the host's lever p3); past the list the kit keeps its default.
            dials: std::array::from_fn(|k| self.dials().get(k).map(|d| self.user_value(d.index, sig))),
            karaoke: if sung >= 0.0 { Karaoke::Progress(sung) } else { Karaoke::None },
            content: self.input0.clone(),
            audio: self.audio_bind.clone(),
        }
    }

    /// Parent the text picture's pass under the pass that SAMPLES it this
    /// frame, so the graph (never pass-pool id order) runs it first.
    fn link_text_consumer(&self, cx: &mut Cx, consumer: DrawPassId) {
        if self.text_frame.is_none() {
            return;
        }
        if let Some(pass) = self.text_picture.as_ref().and_then(|h| h.scene_pass()) {
            if pass != consumer {
                cx.set_pass_parent(pass, consumer);
            }
        }
    }

    /// The pick's lines, or the document's `text:` (cased like a pick) when
    /// the pick is empty — THE IDLE LAW for text: a document with words
    /// never shows a blank frame because its source is silent.
    fn shown_lines(pick: &TextPick, req: &TextRequest) -> Vec<String> {
        if !pick.lines.is_empty() {
            return pick.lines.clone();
        }
        text_feed::literal_lines(&req.literal)
            .iter()
            .map(|l| req.case.apply(l))
            .collect()
    }

    /// Mesh bounds captured on the first non-empty regen (l-system
    /// auto-framing reads them).
    fn note_mesh_bounds(&mut self) {
        if self.bounds.is_some() || self.mesh.verts.is_empty() {
            return;
        }
        let floats = makepad_geom3d::fx_mesh::VERT_FLOATS;
        let mut min = vec3f(f32::MAX, f32::MAX, f32::MAX);
        let mut max = vec3f(f32::MIN, f32::MIN, f32::MIN);
        for v in self.mesh.verts.chunks(floats) {
            min.x = min.x.min(v[0]);
            min.y = min.y.min(v[1]);
            min.z = min.z.min(v[2]);
            max.x = max.x.max(v[0]);
            max.y = max.y.max(v[1]);
            max.z = max.z.max(v[2]);
        }
        self.bounds = Some((min, max));
    }

    // -- THE CAPTURE SEAM (the colours-used tool) ----------------------------

    /// True when a captured step's chain should run in the NEXT paint:
    /// the tool alternates scene and chain beats for documents with a
    /// graph (every document: its display transform is a pass).
    pub fn bake_needs_chain_beat(&self) -> bool {
        !self.post.is_empty()
    }

    /// CPU-only preroll advance for batchable documents: run the engine
    /// regen exactly as a drawn preroll frame would (same dt sequence,
    /// same state), skipping the render whose pixels nobody ever saw.
    /// Never used for sequential documents — their preroll draws feed
    /// feedback/sim state and keep the classic one-draw-per-paint path.
    pub fn bake_advance_only(&mut self) {
        let sig = self.signals();
        let Some(doc) = self.doc.as_mut() else { return };
        let mut dirty = doc.engine.regen(self.frame_dt, &sig, &mut self.mesh);
        if let (Some(host), Engine::Kit(kit)) = (self.depth.as_mut(), &mut doc.engine) {
            dirty |= host.regen(kit, &mut self.mesh);
        }
        if dirty {
            self.mesh_version = self.mesh_version.wrapping_add(1);
            self.note_mesh_bounds();
        }
        self.show_depth_status();
    }

    /// What the document's host says about it, for a host to show where
    /// the effect is: the depth cloud's why the cloud is what it is (its
    /// model missing, waiting, running). `None` for a document without one.
    pub fn host_note(&self) -> Option<&str> {
        self.depth.as_ref().map(|host| host.note())
    }

    /// The depth cloud's words (how many points, and why the cloud is what
    /// it is) after the document's status, when they change.
    fn show_depth_status(&mut self) {
        if let Some(words) = self.depth.as_mut().and_then(|host| host.take_status()) {
            self.status = format!("{} — {words}", self.status_doc);
        }
    }

    /// SEQUENTIAL TWO-BEAT SEAM — the same ordering law as the pooled
    /// steps, applied to the view's OWN pass set for documents that must
    /// step one frame per paint (feedback/hold/sim state). The scene (and
    /// the sim update feeding it) encodes in one paint; the chain runs in
    /// the NEXT, reading a scene that has settled — because sibling pass
    /// execution order follows recycled pass ids, a chain encoded beside
    /// its scene may execute first and read a stale frame (live this is a
    /// one-frame lag nobody sees; in a sheet bake it is cells that
    /// alternate between two time streams, which is a flickering tile).
    pub fn seq_scene_step(&mut self, cx: &mut Cx2d) {
        if self.doc.is_none() {
            return;
        }
        self.ensure_initialized(cx.cx);
        // PING-PONG the scene target: with alternating textures, this
        // paint's chain (reading LAST step's scene) and this scene encode
        // never touch the same texture, so the host may put a chain run
        // and the next scene into ONE paint — full one-step-per-paint
        // throughput with zero pass-order assumptions. Sim-field documents
        // must not pipeline (their scene IS the sim state) — the host
        // checks [`VjFxView::bake_seq_pipeline`] before sharing a paint,
        // but the ping-pong itself is always harmless.
        let alt = self.seq_color_alt.get_or_insert_with(|| {
            Texture::new_with_format(
                cx.cx,
                TextureFormat::RenderRGBAf16 { size: TextureSize::Auto, initial: true },
            ).label(cx.cx, "vj/effect-color-alt")
        });
        std::mem::swap(alt, &mut self.color_texture);
        let pass_rect =
            Rect { pos: dvec2(0.0, 0.0), size: self.slot_size.unwrap_or(SLOT_PASS) };
        let sig = self.signals();
        let chain_input = self.render_scene(cx, pass_rect, &sig);
        self.seq_staged = Some((sig, chain_input));
    }

    /// True when a sequential document's chain beat may SHARE a paint
    /// with the next scene encode: the ping-pong makes the textures
    /// disjoint, EXCEPT for sim-field documents, whose chain input is the
    /// sim's own state texture — the next scene's sim update would rewrite
    /// it under the chain. Those keep strict alternation.
    pub fn bake_seq_pipeline(&self) -> bool {
        self.doc.as_ref().is_some_and(|d| !matches!(&d.engine, Engine::Kit(e) if e.def.has_sims()))
    }

    /// The deferred chain half of [`Self::seq_scene_step`]. For a
    /// stage-less document this is free (the scene texture comes straight
    /// back) and safe in the SAME paint; staged documents call it in the
    /// next. Returns the finished frame.
    pub fn seq_chain_step(&mut self, cx: &mut Cx2d) -> Option<Texture> {
        let (sig, chain_input) = self.seq_staged.take()?;
        let pass_rect =
            Rect { pos: dvec2(0.0, 0.0), size: self.slot_size.unwrap_or(SLOT_PASS) };
        let out = self.render_chain(cx, pass_rect, &sig, chain_input);
        self.out_texture = Some(out.clone());
        Some(out)
    }

}

// -- VJFX_PERF=1: the frame profiling probe ----------------------------------

const P_WALL: usize = 0;
const P_FRAME: usize = 1;
const P_TICK: usize = 2;
const P_TEXT: usize = 3;
const P_LAYOUT: usize = 4;
const P_TEXTEX: usize = 5;
const P_REGEN: usize = 6;
const P_UPLOAD: usize = 7;
const P_SCENE: usize = 8;
const P_CHAIN: usize = 9;
const P_DOCDT: usize = 10;
/// Shapes the warm-up built this frame, and the ms it spent on them.
const P_WARMED: usize = 11;
const P_WARM: usize = 12;
const PERF_SLOTS: usize = 13;
const PERF_NAMES: [&str; PERF_SLOTS] = [
    "wall", "frame", "tick", "text", "layout", "textex", "regen", "upload", "scene", "chain", "docdt", "warmed",
    "warm",
];

/// `VJFX_PERF=1`: the CPU milliseconds of one view's frame, split into the
/// tick, the text slow path (layout and the text texture), the engine
/// regen, the geometry upload, the whole scene half and the chain half,
/// plus the wall interval between frames, summarised every 60 frames per
/// document. Off, it costs one cached flag test per frame.
#[derive(Default)]
struct PerfProbe {
    enabled: Option<bool>,
    cur: [f64; PERF_SLOTS],
    rows: Vec<[f64; PERF_SLOTS]>,
    last_end: Option<f64>,
    last_doc_time: Option<f64>,
    doc: String,
    chunk: u32,
    relayouts: u32,
    rebuilds: u32,
    uploads: u32,
    upload_bytes: usize,
    tex_renders: u64,
    tex_renders_at: u64,
    verts: usize,
    tris: usize,
    /// Shapes the warm-up built, and frames a pick waited for them.
    warmed: u64,
    held_frames: u32,
}

impl PerfProbe {
    fn since(t0: f64) -> f64 {
        (Cx::monotonic_now() - t0).max(0.0) * 1000.0
    }

    fn on(&mut self) -> bool {
        *self.enabled.get_or_insert_with(|| std::env::var("VJFX_PERF").is_ok_and(|v| v == "1"))
    }

    fn reset_counts(&mut self) {
        self.rows.clear();
        self.relayouts = 0;
        self.rebuilds = 0;
        self.uploads = 0;
        self.upload_bytes = 0;
        self.tex_renders_at = self.tex_renders;
        self.warmed = 0;
        self.held_frames = 0;
    }

    fn frame_end(&mut self, doc: &str, frame_ms: f64, doc_time: f64) {
        if !self.on() {
            self.cur = [0.0; PERF_SLOTS];
            return;
        }
        let now = Cx::monotonic_now();
        if self.doc != doc {
            self.doc = doc.to_string();
            self.chunk = 0;
            self.last_end = None;
            self.last_doc_time = None;
            self.reset_counts();
        }
        // The document time the picture advanced by since the last shown
        // frame: steady motion needs this steady, not only the wall interval.
        self.cur[P_DOCDT] = self.last_doc_time.map(|l| (doc_time - l) * 1000.0).unwrap_or(f64::NAN);
        self.last_doc_time = Some(doc_time);
        self.cur[P_WALL] = self.last_end.map(|l| (now - l) * 1000.0).unwrap_or(f64::NAN);
        self.cur[P_FRAME] = frame_ms;
        self.last_end = Some(now);
        // A frame over 2 ms of CPU or 20 ms of wall is logged on its own,
        // with its text split: the load frame and a rebuild frame show up
        // by name.
        if frame_ms > 2.0 || self.cur[P_WALL] > 20.0 {
            log!(
                "vjfx perf frame: doc={:?} frame={} wall={:.2} ms={:.3} layout={:.3} warm={:.3} warmed={} regen={:.3} upload={:.3}",
                self.doc,
                self.chunk as usize * 60 + self.rows.len(),
                self.cur[P_WALL],
                frame_ms,
                self.cur[P_LAYOUT],
                self.cur[P_WARM],
                self.cur[P_WARMED],
                self.cur[P_REGEN],
                self.cur[P_UPLOAD]
            );
        }
        self.rows.push(self.cur);
        self.cur = [0.0; PERF_SLOTS];
        if self.rows.len() >= 60 {
            let mut line = format!("vjfx perf: doc={:?} chunk={} n={}", self.doc, self.chunk, self.rows.len());
            for (i, name) in PERF_NAMES.iter().enumerate() {
                let mut v: Vec<f64> = self.rows.iter().map(|r| r[i]).filter(|x| x.is_finite()).collect();
                if v.is_empty() {
                    continue;
                }
                v.sort_by(|a, b| a.partial_cmp(b).unwrap());
                let avg = v.iter().sum::<f64>() / v.len() as f64;
                let p = |q: f64| v[((v.len() - 1) as f64 * q).round() as usize];
                line.push_str(&format!(
                    " {}={:.3}/{:.3}/{:.3}/{:.3}",
                    name, avg, p(0.5), p(0.95), v[v.len() - 1]
                ));
            }
            let slow = self.rows.iter().filter(|r| r[P_WALL] > 20.0).count();
            // Frames whose document step is off the wall interval by >4 ms
            // (a clock that jumps or stalls while the display keeps pace).
            let jerk = self.rows.iter().filter(|r| (r[P_DOCDT] - r[P_WALL]).abs() > 4.0).count();
            line.push_str(&format!(" jerk4={}", jerk));
            line.push_str(&format!(
                " slow20={} relayouts={} rebuilds={} uploads={} upload_kb={} texrenders={} verts={} tris={} warmed_total={} held={} epoch={:.3}",
                slow,
                self.relayouts,
                self.rebuilds,
                self.uploads,
                self.upload_bytes / 1024,
                self.tex_renders - self.tex_renders_at,
                self.verts,
                self.tris,
                self.warmed,
                self.held_frames,
                Cx::time_now()
            ));
            log!("{}", line);
            self.chunk += 1;
            self.reset_counts();
        }
    }
}

#[cfg(test)]
mod zoom_tests {
    use super::*;

    fn close(a: Vec3f, b: Vec3f) -> bool {
        (a.x - b.x).abs() < 1e-5 && (a.y - b.y).abs() < 1e-5 && (a.z - b.z).abs() < 1e-5
    }

    fn dist(p: &CamPose) -> f32 {
        let d = vec3f(p.eye.x - p.target.x, p.eye.y - p.target.y, p.eye.z - p.target.z);
        (d.x * d.x + d.y * d.y + d.z * d.z).sqrt()
    }

    #[test]
    fn the_zoom_dollies_the_eye_toward_the_target() {
        let pose = CamPose { eye: vec3f(3.0, 5.0, 10.0), target: vec3f(1.0, 1.0, -2.0), fov: 50.0 };
        // Stock: untouched.
        let same = zoom_pose(pose, 1.0);
        assert!(close(same.eye, pose.eye) && close(same.target, pose.target));
        // In 2x: half the distance, on the same line, same target and lens.
        let near = zoom_pose(pose, 2.0);
        assert!(close(near.eye, vec3f(2.0, 3.0, 4.0)), "{:?}", (near.eye.x, near.eye.y, near.eye.z));
        assert!(close(near.target, pose.target));
        assert_eq!(near.fov, pose.fov);
        assert!((dist(&near) - dist(&pose) / 2.0).abs() < 1e-4);
        // Out 0.5x: twice the distance.
        let far = zoom_pose(pose, 0.5);
        assert!(close(far.eye, vec3f(5.0, 9.0, 22.0)));
        assert!((dist(&far) - dist(&pose) * 2.0).abs() < 1e-4);
        // The host range clamps; a non-finite zoom is stock.
        assert!(close(zoom_pose(pose, 9.0).eye, near.eye));
        assert!(close(zoom_pose(pose, 0.01).eye, far.eye));
        assert!(close(zoom_pose(pose, f32::NAN).eye, pose.eye));
        // A fly rig looking down its path: the eye slides toward what it
        // looks at, so the rig still flies the same path.
        let fly = CamPose { eye: vec3f(0.0, 1.0, -40.0), target: vec3f(0.0, 1.0, -45.0), fov: 70.0 };
        assert!(close(zoom_pose(fly, 2.0).eye, vec3f(0.0, 1.0, -42.5)));
    }

    #[test]
    fn the_zoom_scales_the_uv_about_the_centre_clamped() {
        assert_eq!(zoom_uv([0.25, 0.8], 1.0), [0.25, 0.8]);
        // In: the centre stays, the corners pull in.
        assert_eq!(zoom_uv([0.5, 0.5], 2.0), [0.5, 0.5]);
        assert_eq!(zoom_uv([0.0, 1.0], 2.0), [0.25, 0.75]);
        // Out: the frame shrinks and the edge clamps.
        assert_eq!(zoom_uv([0.25, 0.75], 0.5), [0.0, 1.0]);
        assert_eq!(zoom_uv([0.0, 1.0], 0.5), [0.0, 1.0]);
        let mid = zoom_uv([0.4, 0.6], 0.5);
        assert!((mid[0] - 0.3).abs() < 1e-6 && (mid[1] - 0.7).abs() < 1e-6, "{mid:?}");
        assert_eq!(zoom_uv([0.0, 1.0], f32::INFINITY), [0.0, 1.0]);
    }

    #[test]
    fn the_view_override_leaves_stock_bit_identical_and_a_yaw_turns_it() {
        let bits = |m: &Mat4f| m.v.map(f32::to_bits);
        for pose in [
            CamPose { eye: vec3f(3.0, 5.0, 10.0), target: vec3f(1.0, 1.0, -2.0), fov: 50.0 },
            zoom_pose(CamPose { eye: vec3f(0.0, 1.0, -40.0), target: vec3f(0.0, 1.0, -45.0), fov: 70.0 }, 1.7),
        ] {
            let stock = Mat4f::look_at(pose.eye, pose.target, vec3f(0.0, 1.0, 0.0));
            let (cam, view) = pass_view(pose, &ViewOverride::default());
            assert_eq!(bits(&view), bits(&stock));
            assert_eq!(bits(&view.invert()), bits(&stock.invert()));
            assert_eq!(
                [cam.eye.x, cam.eye.y, cam.eye.z, cam.fov].map(f32::to_bits),
                [pose.eye.x, pose.eye.y, pose.eye.z, pose.fov].map(f32::to_bits)
            );
            let yaw = ViewOverride { yaw: 0.8, ..Default::default() };
            let (cam2, view2) = pass_view(pose, &yaw);
            assert!(bits(&view2) != bits(&stock));
            assert!((cam2.eye.x - pose.eye.x).abs() + (cam2.eye.z - pose.eye.z).abs() > 1e-3);
            assert_eq!(cam2.fov, pose.fov);
        }
    }

    /// A kinetic kit's camera takes the zoom and the view override as every
    /// other camera does (the dolly, then the turn and pan), about the kit's
    /// own up; the stock zoom with identity hands it back bit for bit.
    #[test]
    fn a_kinetic_kits_camera_takes_the_zoom_and_the_view_override() {
        let bits = |c: &KineticCamera| [c.eye.x, c.eye.y, c.eye.z, c.target.x, c.target.y, c.target.z, c.up.x, c.up.y, c.up.z, c.fov].map(f32::to_bits);
        let kit = KineticCamera { eye: vec3f(0.4, 1.2, 9.5), target: vec3f(0.3, 0.1, 0.0), up: vec3f(0.0, 1.0, 0.0), fov: 30.0 };
        assert_eq!(bits(&kinetic_view(kit, 1.0, &ViewOverride::default())), bits(&kit));
        // The pose and the view matrix every other camera gets.
        let over = ViewOverride { yaw: 0.6, pitch: -0.3, roll: 0.4, pan_x: 0.2, pan_y: -0.1 };
        let (cam, view) = pass_view(zoom_pose(CamPose { eye: kit.eye, target: kit.target, fov: kit.fov }, 1.6), &over);
        let k = kinetic_view(kit, 1.6, &over);
        assert!(close(k.eye, cam.eye) && close(k.target, cam.target) && k.fov == cam.fov);
        assert_eq!(Mat4f::look_at(k.eye, k.target, k.up).v.map(f32::to_bits), view.v.map(f32::to_bits));
        // The dolly alone halves the distance and keeps the kit's up.
        let near = kinetic_view(kit, 2.0, &ViewOverride::default());
        let d = |c: &KineticCamera| CamPose { eye: c.eye, target: c.target, fov: c.fov };
        assert!((dist(&d(&near)) - dist(&d(&kit)) / 2.0).abs() < 1e-4 && near.up == kit.up);
        // A kit whose camera is rolled (its up along x) rolls on from there:
        // the line of sight stays, the up turns by the roll.
        let rolled = KineticCamera { up: vec3f(1.0, 0.0, 0.0), ..kit };
        let r = kinetic_view(rolled, 1.0, &ViewOverride { roll: 0.5, ..Default::default() });
        assert!(close(r.eye, kit.eye) && close(r.target, kit.target));
        let back = vec3f(kit.eye.x - kit.target.x, kit.eye.y - kit.target.y, kit.eye.z - kit.target.z);
        assert!((r.up.x * back.x + r.up.y * back.y + r.up.z * back.z).abs() < 1e-4, "the up stays square to the line of sight");
        let side = vec3f(0.0, back.z, -back.y);
        let ls = (side.y * side.y + side.z * side.z).sqrt();
        let turned = (r.up.y * side.y + r.up.z * side.z) / ls;
        assert!((turned.abs() - 0.5f32.sin()).abs() < 2e-2 && (r.up.x - 0.5f32.cos()).abs() < 2e-2, "{:?}", (r.up.x, r.up.y, r.up.z));
    }
}

#[cfg(test)]
mod tests {
    use super::super::timeline::{cycle_secs_at, fx_run_delta, FxMode, FxTimeline};
    use super::*;

    /// A document without a cycle: a tunnel at speed 1.5.
    const PURE: &str = "{ name: \"Probe\" engine: \"tunnel\" speed: 1.5 }";
    /// The same tunnel with a cycle of six document seconds.
    const CYCLED: &str = "{ name: \"Probe\" engine: \"tunnel\" speed: 1.5 loop_secs: 6 }";

    /// `n` views loaded with `source`, on a Cx with no window and no
    /// graphics device (never `init_cx_os`).
    fn rig(n: usize, source: &str) -> (Cx, Vec<VjFxView>) {
        let mut cx = Cx::new(Box::new(|_, _| {}));
        let mut views = cx.with_vm(|vm| {
            makepad_widgets::script_mod(vm);
            super::super::script_mod(vm);
            (0..n)
                .map(|_| {
                    let value = script_eval!(vm, { use mod.widgets.* VjFxView{} });
                    VjFxView::script_from_value(vm, value)
                })
                .collect::<Vec<_>>()
        });
        for view in &mut views {
            view.set_effect_source(&mut cx, "probe", source).expect("the probe loads");
        }
        (cx, views)
    }

    fn bits(view: &VjFxView) -> Vec<u32> {
        view.signals().0.iter().map(|v| v.to_bits()).collect()
    }

    fn sig(view: &VjFxView, i: usize) -> f32 {
        view.signals().0[i]
    }

    /// RUN TIME AND THE BEAT, bit for bit: every signal but the cycle's
    /// two, and the own clock's run time, beat and travel.
    fn same_axes(view: &VjFxView, twin: &VjFxView) {
        let axes = |v: &VjFxView| -> Vec<u32> {
            v.signals()
                .0
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != Signals::CYCLE && *i != Signals::CYCLE_SECS)
                .map(|(_, x)| x.to_bits())
                .collect()
        };
        assert_eq!(axes(view), axes(twin));
        assert_eq!(view.local_time.to_bits(), twin.local_time.to_bits(), "run time");
        assert_eq!(view.beat_pos.to_bits(), twin.beat_pos.to_bits(), "the beat");
        assert_eq!(view.travel.to_bits(), twin.travel.to_bits(), "travel");
    }

    /// The song for these tests: 120 bpm, a frame of a sixtieth of a second.
    const BPM: f64 = 120.0;
    const FRAME: f64 = 1.0 / 60.0;

    /// One deck: its transport, its song and the run time it last read.
    struct Deck {
        tl: FxTimeline,
        song: f64,
        run_prev: Option<f64>,
    }

    impl Deck {
        fn of(view: &VjFxView) -> Deck {
            Deck {
                tl: FxTimeline::new(view.loop_secs().unwrap_or(0.0), FxMode::Forward, 0),
                song: 3.25,
                run_prev: None,
            }
        }
    }

    /// ONE FRAME as the deck's pump and the view's own `NextFrame` run it:
    /// the song moves a frame and its beat goes to the view, an engaged
    /// transport steps by the run time and the song and hands the view the
    /// cycle (held under a finger on the strip), then the own clock ticks.
    fn frame(view: &mut VjFxView, deck: &mut Deck, scrubbing: bool) {
        let db = FRAME * BPM / 60.0;
        deck.song += db;
        view.set_beat(deck.song, BPM);
        let run = view.document_time();
        let drt = fx_run_delta(deck.run_prev.replace(run), run);
        if deck.tl.engaged {
            let (drt, db) = if scrubbing { (0.0, 0.0) } else { (drt, db) };
            view.set_cycle(deck.tl.feed(drt, db));
        } else {
            deck.tl.show_untouched(run);
        }
        view.advance_own_clock(FRAME);
    }

    /// The same frame for a view no transport ever touched.
    fn plain(view: &mut VjFxView, song: &mut f64) {
        *song += FRAME * BPM / 60.0;
        view.set_beat(*song, BPM);
        view.advance_own_clock(FRAME);
    }

    /// A cycled view and its untouched twin, played `n` frames on one song.
    fn pair(n: usize) -> (Cx, VjFxView, VjFxView, Deck, f64) {
        let (cx, mut v) = rig(2, CYCLED);
        let mut twin = v.pop().unwrap();
        let mut view = v.pop().unwrap();
        let mut deck = Deck::of(&view);
        let mut song = deck.song;
        for _ in 0..n {
            frame(&mut view, &mut deck, false);
            plain(&mut twin, &mut song);
        }
        (cx, view, twin, deck, song)
    }

    /// A DROPPED RING LETS GO OF ITS TEXTURE: the kit's draw call keeps no
    /// clone of it in the `ring_tex` slot once a document without a ring
    /// loads, or once the effect is cleared.
    #[test]
    fn a_dropped_ring_leaves_no_texture_in_the_kit_slot() {
        const RING: &str = "{ name: \"Ring\" engine: \"screen\" time_ring: 1 shader: draw.DrawVjFxScreenRing { \
            fx_color: fn(uv: vec2, content: vec4, cmix: float) -> vec4 { return self.ring_back(uv, 0.5) } } }";
        let (mut cx, mut v) = rig(1, RING);
        let mut view = v.pop().unwrap();
        // The slot the ring is bound to, and the ring bound as a frame binds it.
        let bind = |cx: &Cx, view: &mut VjFxView| -> usize {
            let sid = view.draw_kit.draw_vars.draw_shader_id.expect("the ring shader is compiled");
            let slot = cx.draw_shaders[sid.index].mapping.textures.iter().position(|t| t.id == live_id!(ring_tex));
            let slot = slot.expect("the ring shader has a ring_tex slot");
            view.ring.as_ref().expect("a ring").bind(cx, &mut view.draw_kit.draw_vars);
            assert!(view.draw_kit.draw_vars.texture_slots[slot].is_some(), "the ring is bound");
            slot
        };
        let slot = bind(&cx, &mut view);
        view.set_effect_source(&mut cx, "probe", "{ name: \"Plain\" engine: \"screen\" }").expect("loads");
        assert!(view.ring.is_none());
        assert!(view.draw_kit.draw_vars.texture_slots[slot].is_none(), "the next document keeps the old ring alive");
        view.set_effect_source(&mut cx, "probe", RING).expect("loads");
        let slot = bind(&cx, &mut view);
        view.clear_effect(&mut cx);
        assert!(view.draw_kit.draw_vars.texture_slots[slot].is_none(), "a cleared effect keeps its ring alive");
    }

    /// THE WIPE BY NAME: the document's `wipe:`, or the host's over it (an
    /// empty name for none, kept across documents); and a wipe bound to the
    /// kit's `wipe_tex` slot is let go of with its document, as the ring is.
    #[test]
    fn a_wipe_is_named_by_the_document_or_the_host_and_let_go_with_it() {
        const WIPE: &str = "{ name: \"Wipe\" engine: \"screen\" time_ring: 1 wipe: \"polka\" shader: draw.DrawVjFxScreenRing { \
            fx_color: fn(uv: vec2, content: vec4, cmix: float) -> vec4 { return self.ring_back(uv, self.wipe_at(uv)) } } }";
        let (mut cx, mut v) = rig(1, WIPE);
        let mut view = v.pop().unwrap();
        assert_eq!(view.wipe_name().as_deref(), Some("polka"));
        view.set_wipe(Some("clockwork".to_string()));
        assert_eq!(view.wipe_name().as_deref(), Some("clockwork"));
        view.set_wipe(Some(" ".to_string()));
        assert_eq!(view.wipe_name(), None, "an empty name is none");
        view.set_wipe(None);
        assert_eq!(view.wipe_name().as_deref(), Some("polka"), "back to the document's");

        // A texture as the library makes one, bound as a frame binds it.
        let texture = Texture::new_with_format(
            &mut cx,
            TextureFormat::VecBGRAu8_32 { width: 2, height: 1, data: Some(vec![0, 0xffff_ffff]), updated: TextureUpdated::Full },
        );
        let wipe = (texture, (2, 1));
        let sid = view.draw_kit.draw_vars.draw_shader_id.expect("the ring shader is compiled");
        let slot = cx.draw_shaders[sid.index].mapping.textures.iter().position(|t| t.id == live_id!(wipe_tex));
        let slot = slot.expect("the ring shader has a wipe_tex slot");
        super::super::wipe_library::bind(&cx, &mut view.draw_kit.draw_vars, Some(&wipe));
        assert!(view.draw_kit.draw_vars.texture_slots[slot].is_some(), "the wipe is bound");
        super::super::wipe_library::bind(&cx, &mut view.draw_kit.draw_vars, None);
        assert!(view.draw_kit.draw_vars.texture_slots[slot].is_none(), "none empties the slot");

        super::super::wipe_library::bind(&cx, &mut view.draw_kit.draw_vars, Some(&wipe));
        view.set_wipe(Some("clockwork".to_string()));
        view.set_effect_source(&mut cx, "probe", "{ name: \"Plain\" engine: \"screen\" }").expect("loads");
        assert!(view.draw_kit.draw_vars.texture_slots[slot].is_none(), "the next document keeps the old wipe alive");
        assert_eq!(view.wipe_name().as_deref(), Some("clockwork"), "the host's wipe outlives the document");
        view.set_effect_source(&mut cx, "probe", WIPE).expect("loads");
        super::super::wipe_library::bind(&cx, &mut view.draw_kit.draw_vars, Some(&wipe));
        view.clear_effect(&mut cx);
        assert!(view.draw_kit.draw_vars.texture_slots[slot].is_none(), "a cleared effect keeps its wipe alive");
    }

    /// THE TWO-DECK WIPE: a transition on `draw.DrawVjFxDuoWipe` has the
    /// `wipe_tex` slot a frame binds its wipe to (645 Distortion is one),
    /// so its `wipe:` reaches the shader; a plain `DrawVjFxDuo` transition
    /// has none, so it never asks the library for a wipe.
    #[test]
    fn a_two_deck_wipe_class_carries_the_slot_and_a_plain_transition_none() {
        const DUO_WIPE: &str = "{ name: \"Duo wipe\" engine: \"transition\" wipe: \"polka\" shader: draw.DrawVjFxDuoWipe { \
            trans: fn(uv: vec2, t: float) -> vec4 { return self.deck_a(uv).mix(self.deck_b(uv), step(self.wipe_at(uv), t)) } } }";
        const DUO: &str = "{ name: \"Duo\" engine: \"transition\" shader: draw.DrawVjFxDuo { \
            trans: fn(uv: vec2, t: float) -> vec4 { return self.deck_a(uv).mix(self.deck_b(uv), t) } } }";
        let (mut cx, mut v) = rig(1, DUO_WIPE);
        let mut view = v.pop().unwrap();
        assert_eq!(view.wipe_name().as_deref(), Some("polka"));
        let slot = super::super::wipe_library::wipe_slot(&cx, &view.draw_kit.draw_vars);
        let slot = slot.expect("the two-deck wipe class has a wipe_tex slot");
        let texture = Texture::new_with_format(
            &mut cx,
            TextureFormat::VecBGRAu8_32 { width: 2, height: 1, data: Some(vec![0, 0xffff_ffff]), updated: TextureUpdated::Full },
        );
        super::super::wipe_library::bind(&cx, &mut view.draw_kit.draw_vars, Some(&(texture, (2, 1))));
        assert!(view.draw_kit.draw_vars.texture_slots[slot].is_some(), "the wipe is bound");
        super::super::wipe_library::bind(&cx, &mut view.draw_kit.draw_vars, None);
        assert!(view.draw_kit.draw_vars.texture_slots[slot].is_none(), "none empties the slot");

        view.set_effect_source(&mut cx, "probe", DUO).expect("loads");
        assert!(super::super::wipe_library::wipe_slot(&cx, &view.draw_kit.draw_vars).is_none(), "a plain transition has no wipe slot");

        let distortion = super::super::seed::bundled_source("645_trans_distortion").expect("645 is bundled");
        view.set_effect_source(&mut cx, "645_trans_distortion", distortion).expect("645 loads");
        assert!(super::super::wipe_library::wipe_slot(&cx, &view.draw_kit.draw_vars).is_some(), "645 reads a wipe");
        assert_eq!(view.wipe_name(), None, "and names none: its drawn patterns show");
    }

    /// THE WIPE A DRAW READS (gradient_wipe.rs): the grid kit's `wipe_tex`
    /// slot holds the host's image, else the wipe by name, else the built-in
    /// sweep; a screen kit with the slot (the time ring's) holds the host's
    /// image when its document reads a wipe (a `wipe:` line), else the wipe
    /// by name, else nothing; a shader without the slot takes neither.
    #[test]
    fn a_grid_draw_binds_the_host_image_else_the_named_wipe_else_the_ramp() {
        let (mut cx, mut v) = rig(1, "{ name: \"Grid\" engine: \"grid\" }");
        let mut view = v.pop().unwrap();
        let sid = view.draw_kit.draw_vars.draw_shader_id.expect("the grid shader is compiled");
        let slot = cx.draw_shaders[sid.index].mapping.textures.iter().position(|t| t.id == live_id!(wipe_tex));
        let slot = slot.expect("the grid shader has a wipe_tex slot");
        // The library, as far as this test goes: a texture for `polka` and
        // nothing for any other name.
        let polka = Texture::new_with_format(
            &mut cx,
            TextureFormat::VecBGRAu8_32 { width: 2, height: 1, data: Some(vec![0, 0xffff_ffff]), updated: TextureUpdated::Full },
        );
        let library = |_: &mut Cx, name: &str| (name == "polka").then(|| (polka.clone(), (2, 1)));
        // One frame's choice, bound as the draw binds it: the texture in the
        // slot and the size of the wipe chosen.
        let frame = |cx: &mut Cx, view: &mut VjFxView| {
            let wipe = view.kit_wipe_from(cx, library);
            super::super::wipe_library::bind(cx, &mut view.draw_kit.draw_vars, wipe.as_ref());
            (view.draw_kit.draw_vars.texture_slots[slot].as_ref().map(|t| t.texture_id()), wipe.map(|(_, size)| size))
        };
        let polka_id = Some(polka.texture_id());

        let (ramp, size) = frame(&mut cx, &mut view);
        assert!(ramp.is_some() && ramp != polka_id && size == Some((256, 2)), "neither: the built-in sweep");
        view.set_wipe(Some("polka".to_string()));
        assert_eq!(frame(&mut cx, &mut view), (polka_id, Some((2, 1))), "no image: the wipe by name");
        let image = WipeImage { name: "image".to_string(), width: 3, height: 1, texels: vec![0x8000_00ff; 3], json: String::new() };
        view.set_wipe_image(Some(Arc::new(image)));
        let (held, size) = frame(&mut cx, &mut view);
        assert!(held.is_some() && held != polka_id && size == Some((3, 1)), "the host's image over the name");
        view.set_wipe_image(None);
        assert_eq!(frame(&mut cx, &mut view), (polka_id, Some((2, 1))), "no image again: the name");
        view.set_wipe(Some("missing".to_string()));
        assert_eq!(frame(&mut cx, &mut view).1, Some((256, 2)), "a name the library lacks: the built-in sweep");

        // A screen kit with the slot (the time ring's, 723 Time Wipe's)
        // takes the host's image over its wipe by name, and has no sweep:
        // without either it binds nothing.
        const RING: &str = "{ name: \"Wipe\" engine: \"screen\" time_ring: 1 wipe: \"polka\" shader: draw.DrawVjFxScreenRing { \
            fx_color: fn(uv: vec2, content: vec4, cmix: float) -> vec4 { return self.ring_back(uv, self.wipe_at(uv)) } } }";
        view.set_effect_source(&mut cx, "probe", RING).expect("loads");
        view.set_wipe(None);
        let size = |wipe: Option<(Texture, (usize, usize))>| wipe.map(|(t, size)| (Some(t.texture_id()), size));
        assert_eq!(size(view.kit_wipe_from(&mut cx, library)), Some((polka_id, (2, 1))), "the document's wipe by name");
        let image = WipeImage { name: "image".to_string(), width: 3, height: 1, texels: vec![0x8000_00ff; 3], json: String::new() };
        view.set_wipe_image(Some(Arc::new(image)));
        let (held, at) = size(view.kit_wipe_from(&mut cx, library)).expect("the image");
        assert!(held.is_some() && held != polka_id && at == (3, 1), "the host's image over the document's wipe");
        view.set_wipe_image(None);
        assert_eq!(size(view.kit_wipe_from(&mut cx, library)), Some((polka_id, (2, 1))), "no image: the document's wipe by name");
        view.set_wipe(Some("missing".to_string()));
        assert!(view.kit_wipe_from(&mut cx, library).is_none(), "a screen kit has no sweep to fall back on");
        // A time ring with the slot and no `wipe:` line (720-722) reads no
        // wipe: the host's image stays out, a name the host shows still
        // binds; an empty `wipe:` line (723's) takes the image.
        const RING_ONLY: &str = "{ name: \"Ring\" engine: \"screen\" time_ring: 1 shader: draw.DrawVjFxScreenRing { \
            fx_color: fn(uv: vec2, content: vec4, cmix: float) -> vec4 { return self.ring_back(uv, 0.5) } } }";
        view.set_effect_source(&mut cx, "probe", RING_ONLY).expect("loads");
        assert!(super::super::wipe_library::wipe_slot(&cx, &view.draw_kit.draw_vars).is_some(), "the ring shader has the slot");
        view.set_wipe(None);
        view.set_wipe_image(Some(Arc::new(WipeImage::ramp())));
        assert!(view.kit_wipe_from(&mut cx, library).is_none(), "no wipe line: the host's image stays out");
        view.set_wipe(Some("polka".to_string()));
        assert_eq!(size(view.kit_wipe_from(&mut cx, library)), Some((polka_id, (2, 1))), "no wipe line: a name the host shows binds");
        view.set_wipe(None);
        view.set_effect_source(&mut cx, "probe", &RING_ONLY.replace("time_ring: 1", "time_ring: 1 wipe: \"\"")).expect("loads");
        let (held, at) = size(view.kit_wipe_from(&mut cx, library)).expect("the image");
        assert!(held.is_some() && held != polka_id && at == (256, 2), "an empty wipe line takes the host's image");
        // A shader without the slot takes no image.
        view.set_effect_source(&mut cx, "probe", "{ name: \"Plain\" engine: \"screen\" }").expect("loads");
        view.set_wipe_image(Some(Arc::new(WipeImage::ramp())));
        assert!(view.kit_wipe_from(&mut cx, library).is_none(), "no wipe_tex slot: nothing to bind");
    }

    /// THE GATE on the bundled documents: the host's image reaches the ones
    /// that read a wipe (191 Grid Shift, 645 Distortion on the two-deck wipe
    /// class, 723 Time Wipe) and never the time rings that only carry the
    /// slot (720-722), which bind nothing.
    #[test]
    fn the_host_image_reaches_only_the_bundled_documents_that_read_a_wipe() {
        let (mut cx, mut v) = rig(1, "{ name: \"Plain\" engine: \"screen\" }");
        let mut view = v.pop().unwrap();
        let image = WipeImage { name: "image".to_string(), width: 3, height: 1, texels: vec![0x8000_00ff; 3], json: String::new() };
        view.set_wipe_image(Some(Arc::new(image)));
        for (stem, reads) in [("720_time_sweep", false), ("721_time_rings", false), ("722_time_melt", false), ("723_time_wipe", true), ("191_grid_shift", true), ("645_trans_distortion", true)] {
            let (_, source) = super::super::seed::bundled_presets().iter().find(|(s, _)| *s == stem).expect(stem);
            view.set_effect_source(&mut cx, stem, source).unwrap_or_else(|e| panic!("{stem}: {e}"));
            assert!(super::super::wipe_library::wipe_slot(&cx, &view.draw_kit.draw_vars).is_some(), "{stem}: the slot");
            let bound = view.kit_wipe_from(&mut cx, |_, _| None).map(|(_, size)| size);
            assert_eq!(bound, reads.then_some((3, 1)), "{stem}");
        }
    }

    /// The screen kit and the grid kit are drawn from the picture on input 0, so
    /// a thumbnail bake must feed them a structured picture.
    #[test]
    fn the_screen_and_the_grid_kit_are_screen_like() {
        assert!(screen_like("screen") && screen_like("grid"));
        assert!(!screen_like("tiles") && !screen_like("fluid") && !screen_like("tunnel"));
    }

    /// UNTOUCHED MEANS UNCHANGED: the own clock is the arithmetic it
    /// always was, and a view run through the whole untouched pump (the
    /// song's beat, an untouched transport asked every question, every
    /// cycle question to the view) reads bit for bit what a view that was
    /// never asked one reads, with or without a cycle.
    #[test]
    fn untouched_view_is_bit_identical() {
        let (_cx, mut v) = rig(2, PURE);
        let mut twin = v.pop().unwrap();
        let mut view = v.pop().unwrap();
        for w in [&mut view, &mut twin] {
            w.set_bpm(128.0);
            w.set_speed_scale(0.8);
        }
        let speed = 1.5f32 as f64 * 0.8f32 as f64;
        let (mut local, mut beat, mut travel) = (0.0f64, 0.0f64, 0.0f64);
        for dt in [0.016, 0.0167, 0.1, 0.033, 0.0, 0.05, 0.0166] {
            view.advance_own_clock(dt);
            twin.advance_own_clock(dt);
            let _ = (twin.beat_position(), twin.document_time(), twin.time_rate(), twin.loop_secs(), twin.cycle_state());
            twin.set_cycle(None);
            local += dt * speed;
            beat += dt * 128.0 / 60.0;
            travel = (travel + (dt * speed).max(0.0) * (0.25 + 1.5 * 0.0f32 as f64)).rem_euclid(4096.0);
            assert_eq!(view.local_time.to_bits(), local.to_bits());
            assert_eq!(view.beat_pos.to_bits(), beat.to_bits());
            assert_eq!(view.travel.to_bits(), travel.to_bits());
            assert_eq!(bits(&view), bits(&twin));
        }
        assert_eq!(view.time_rate(), speed);
        assert_eq!(view.document_time(), view.local_time);
        assert_eq!(twin.cycle_state(), [0.0, 0.0, 0.0, 1.0], "no cycle");
        assert!(twin.cycle_feed.is_none() && twin.run_hold.is_none());
        for source in [PURE, CYCLED] {
            let (_cx, mut v) = rig(2, source);
            let mut other = v.pop().unwrap();
            let mut pumped = v.pop().unwrap();
            let mut deck = Deck::of(&pumped);
            let mut song = deck.song;
            for _ in 0..900 {
                frame(&mut pumped, &mut deck, false);
                plain(&mut other, &mut song);
                assert_eq!(bits(&pumped), bits(&other));
            }
            assert!(!deck.tl.engaged && pumped.cycle_feed.is_none());
        }
    }

    /// UNTOUCHED, THE CYCLE IS RUN TIME FOLDED INTO THE PERIOD: exactly,
    /// every frame, in the signals and the uniform alike; the strip shows
    /// the same place.
    #[test]
    fn untouched_the_cycle_is_run_time_folded_into_the_period() {
        let (_cx, mut view, _twin, mut deck, _) = pair(0);
        assert_eq!(view.loop_secs(), Some(6.0));
        let mut wraps = 0;
        let mut last = 0.0;
        for _ in 0..800 {
            frame(&mut view, &mut deck, false);
            let want = cycle_secs_at(view.document_time(), 6.0);
            let c = view.cycle_state();
            assert_eq!(c[1].to_bits(), want.to_bits());
            assert_eq!((c[0], c[2], c[3]), (want / 6.0, 6.0, 1.0));
            assert_eq!(sig(&view, Signals::CYCLE_SECS), want as f32);
            assert_eq!(sig(&view, Signals::CYCLE), (want / 6.0) as f32);
            let u = view.frame_uniforms(&view.signals(), dvec2(640.0, 360.0)).cycle;
            assert_eq!((u.x, u.y, u.z, u.w), ((want / 6.0) as f32, want as f32, 6.0, 1.0));
            if want < last {
                wraps += 1;
            }
            last = want;
        }
        assert!(wraps >= 2, "{wraps} wraps in 800 frames at 1.5x");
        // The strip shows the run time the pump read, folded the same way.
        assert_eq!(deck.tl.shown, cycle_secs_at(deck.run_prev.unwrap(), 6.0));
    }

    /// A SEEK moves the cycle to the fraction asked and holds it there under
    /// the finger; run time and the beat stay where an untouched view has
    /// them.
    #[test]
    fn a_seek_of_the_cycle_leaves_run_time_and_the_beat() {
        let (_cx, mut view, mut twin, mut deck, mut song) = pair(40);
        deck.tl.engage(view.document_time());
        assert!(deck.tl.seek(0.25));
        for i in 0..40 {
            frame(&mut view, &mut deck, i < 10);
            plain(&mut twin, &mut song);
            same_axes(&view, &twin);
            if i < 10 {
                assert_eq!(view.cycle_state()[1], 1.5, "held at a quarter of six seconds");
            }
        }
        assert!(view.cycle_state()[1] > 1.5, "then it runs on from there");
    }

    /// A PAUSE holds the cycle only: run time and the beat keep going.
    #[test]
    fn a_pause_of_the_cycle_leaves_run_time_and_the_beat() {
        let (_cx, mut view, mut twin, mut deck, mut song) = pair(50);
        deck.tl.engage(view.document_time());
        deck.tl.set_playing(false);
        frame(&mut view, &mut deck, false);
        plain(&mut twin, &mut song);
        let held = view.cycle_state();
        let mut run = view.document_time();
        for _ in 0..60 {
            frame(&mut view, &mut deck, false);
            plain(&mut twin, &mut song);
            same_axes(&view, &twin);
            assert_eq!(view.cycle_state(), held, "the cycle holds");
            assert!(view.document_time() > run, "run time runs");
            run = view.document_time();
            assert_eq!(view.beat_position(), song, "the beat is the song's");
        }
    }

    /// A REVERSE runs the cycle down (direction -1) while run time and the
    /// beat go up.
    #[test]
    fn a_reverse_of_the_cycle_leaves_run_time_and_the_beat() {
        let (_cx, mut view, mut twin, mut deck, mut song) = pair(90);
        deck.tl.engage(view.document_time());
        deck.tl.flip_now();
        frame(&mut view, &mut deck, false);
        plain(&mut twin, &mut song);
        let mut last = view.cycle_state()[1];
        let mut downs = 0;
        for _ in 0..200 {
            frame(&mut view, &mut deck, false);
            plain(&mut twin, &mut song);
            same_axes(&view, &twin);
            let c = view.cycle_state();
            assert_eq!(c[3], -1.0);
            if c[1] < last {
                downs += 1;
            }
            last = c[1];
        }
        assert!(downs >= 198, "the cycle runs down ({downs} of 200)");
    }

    /// A REWIND zeroes the cycle only.
    #[test]
    fn a_rewind_of_the_cycle_leaves_run_time_and_the_beat() {
        let (_cx, mut view, mut twin, mut deck, mut song) = pair(130);
        deck.tl.engage(view.document_time());
        assert!(deck.tl.rewind());
        view.set_cycle(deck.tl.feed(0.0, 0.0));
        assert_eq!(view.cycle_state()[..2], [0.0, 0.0]);
        same_axes(&view, &twin);
        assert!(view.document_time() > 3.0, "run time was not zeroed");
        for _ in 0..30 {
            frame(&mut view, &mut deck, false);
            plain(&mut twin, &mut song);
            same_axes(&view, &twin);
        }
        let c = view.cycle_state()[1];
        assert!((c - 30.0 * FRAME * 1.5).abs() < 1e-9, "the cycle ran on from 0: {c}");
    }

    /// A WRAP of the cycle (forward, bounce and single) never wraps run
    /// time or the beat.
    #[test]
    fn a_wrap_of_the_cycle_leaves_run_time_and_the_beat() {
        for mode in [FxMode::Forward, FxMode::Bounce, FxMode::Single] {
            let (_cx, mut view, mut twin, mut deck, mut song) = pair(10);
            deck.tl.engage(view.document_time());
            deck.tl.set_mode(mode);
            let mut turns = 0;
            let mut last = view.cycle_state();
            for _ in 0..720 {
                frame(&mut view, &mut deck, false);
                plain(&mut twin, &mut song);
                same_axes(&view, &twin);
                let c = view.cycle_state();
                if c[1] < last[1] || c[3] != last[3] {
                    turns += 1;
                }
                last = c;
            }
            match mode {
                FxMode::Single => assert!(deck.tl.held, "single stops at its end"),
                _ => assert!(turns >= 2, "{mode:?}: {turns} turns"),
            }
        }
    }

    /// RUN TIME NEVER WRAPS: ten minutes under a looping, bouncing and
    /// scrubbed transport, run time only ever rises, at the untouched pace.
    #[test]
    fn run_time_never_wraps_over_ten_minutes() {
        let (_cx, mut view, _twin, mut deck, _) = pair(0);
        deck.tl.engage(0.0);
        deck.tl.set_mode(FxMode::Bounce);
        let mut last = view.document_time();
        let mut expect = 0.0f64;
        for i in 0..36_000 {
            if i % 3600 == 1800 {
                deck.tl.seek(0.5);
            }
            frame(&mut view, &mut deck, i % 3600 < 60);
            expect += FRAME * (1.5f32 as f64);
            assert!(view.document_time() > last, "frame {i}");
            last = view.document_time();
        }
        assert_eq!(view.document_time().to_bits(), expect.to_bits());
        assert!(view.document_time() > 899.0);
    }

    /// `loop_secs` from 1 to 20 is a cycle; outside that range, or not a
    /// number, there is none and the status says why. The removed keys
    /// give no cycle.
    #[test]
    fn a_period_outside_one_to_twenty_gives_no_cycle_and_a_warning() {
        let (mut cx, mut v) = rig(1, PURE);
        let mut view = v.pop().unwrap();
        assert_eq!(view.loop_secs(), None);
        for (key, want) in [("1", Some(1.0)), ("6.2832", Some(6.2832)), ("20", Some(20.0))] {
            let source = format!("{{ engine: \"tunnel\" loop_secs: {key} }}");
            view.set_effect_source(&mut cx, "probe", &source).unwrap();
            assert_eq!(view.loop_secs(), want, "{key}");
            assert!(!view.status.contains("loop_secs"), "{}", view.status);
        }
        for key in ["0.5", "0", "20.5", "600", "-6", "\"slow\""] {
            let source = format!("{{ engine: \"tunnel\" loop_secs: {key} }}");
            view.set_effect_source(&mut cx, "probe", &source).unwrap();
            assert_eq!(view.loop_secs(), None, "{key}");
            assert!(view.status.contains("loop_secs"), "{key}: {}", view.status);
            assert_eq!(view.cycle_state(), [0.0, 0.0, 0.0, 1.0]);
            assert!(!FxTimeline::new(view.loop_secs().unwrap_or(0.0), FxMode::Forward, 0).has_cycle());
        }
        for old in ["loop_beats: 24", "timeline: false", "timeline: true"] {
            let source = format!("{{ engine: \"tunnel\" {old} }}");
            view.set_effect_source(&mut cx, "probe", &source).unwrap();
            assert_eq!(view.loop_secs(), None, "{old}");
        }
    }

    /// A LOAD GIVES THE CYCLE BACK to the view's own run time, and drops
    /// the run time lever.
    #[test]
    fn a_load_gives_the_cycle_back() {
        let (mut cx, mut view, _twin, _deck, _) = pair(20);
        view.set_cycle(Some(FxFeed { secs: 4.0, dir: -1.0 }));
        assert_eq!(view.cycle_state(), [4.0 / 6.0, 4.0, 6.0, -1.0]);
        view.set_cycle(Some(FxFeed { secs: f64::NAN, dir: 1.0 }));
        assert!(view.cycle_feed.is_none(), "not a number is no feed");
        view.set_cycle(Some(FxFeed { secs: 4.0, dir: 1.0 }));
        view.hold_run_time(Some(2.0));
        view.set_effect_source(&mut cx, "probe", CYCLED).unwrap();
        assert!(view.cycle_feed.is_none() && view.run_hold.is_none());
        view.set_cycle(Some(FxFeed { secs: 4.0, dir: 1.0 }));
        view.clear_effect(&mut cx);
        assert!(view.cycle_feed.is_none());
    }

    /// THE RUN TIME LEVER (the gallery's `VJFX_TIME`): run time held, the
    /// beat on its own clock, a text change stamped at run time zero.
    #[test]
    fn the_run_time_lever_holds_run_time_while_the_beat_runs() {
        let (_cx, mut v) = rig(1, CYCLED);
        let mut view = v.pop().unwrap();
        view.hold_run_time(Some(9.0));
        for _ in 0..30 {
            let beat = view.beat_position();
            view.advance_own_clock(FRAME);
            assert_eq!(view.document_time(), 9.0);
            assert_eq!(sig(&view, Signals::DT), 0.0);
            assert!(view.beat_position() > beat, "the beat runs");
        }
        assert_eq!(view.text_stamp(), 0.0);
        assert_eq!(view.cycle_state()[1], 3.0, "untouched, nine seconds fold to three");
        view.hold_run_time(None);
        view.advance_own_clock(FRAME);
        assert!(view.document_time() > 9.0);
        assert_eq!(view.text_stamp(), view.local_time as f32);
    }

    /// THE DOCUMENTS WITH A CYCLE, exactly: each one's main looping motion
    /// of 1 to 20 seconds (the document's own `loop_secs`, or an engine rig
    /// that follows it: the tunnel lap, the corridor flight, the text wave,
    /// the vortex spin, the warp tunnel's depth). Every other bundled
    /// document has none, so its deck shows no transport. The mountain jet
    /// (90) has none: its weave is a loop, but the picture is the endless
    /// range, so a cycle would move half a percent of it. Only bundled
    /// documents are listed.
    const CYCLED_DOCUMENTS: [&str; 34] = [
        "12_wormhole", "20_pulse_wormhole", "51_uv_maelstrom", "156_pixel_drift",
        "159_pixel_helix", "160_pixel_swell", "167_rotozoom", "179_strip",
        "183_mirror_strip", "190_endless_frame", "201_hue_cycle", "227_spin_cube", "231_mirror_ball", "232_video_torus_3d", "233_star_prism",
        "234_octa_star", "236_corridor", "237_maze_run", "239_sphere_relief",
        "241_slat_depth", "272_test_sine_rect", "313_wave_line", "371_voxel_wave",
        "375_glass_slab", "377_holo_foil", "382_endless_knot", "383_swirl_globe",
        "384_twisted_bar", "385_relax_wave", "387_spiral_tube", "389_waterfall",
        "400_frame_tunnel", "620_gloss_sweep", "621_edge_runner",
    ];

    /// THE REGISTRY: no bundled document declares a removed transport key,
    /// every one that declares a cycle declares a legal one (1 to 20
    /// seconds), exactly [`CYCLED_DOCUMENTS`] declare one, every file keeps
    /// one line ending throughout, and every
    /// signal an existing document reads (all of them, the cycle's two
    /// included) is bit for bit what a view that was never asked a cycle
    /// question reads; without a cycle those two read 0 and the uniform
    /// (0, 0, 0, 1).
    #[test]
    fn every_signal_an_existing_document_reads_is_bit_identical() {
        let (mut cx, mut v) = rig(2, PURE);
        let mut never = v.pop().unwrap();
        let mut asked = v.pop().unwrap();
        let mut cycled = Vec::new();
        for (name, source) in super::super::seed::bundled_presets() {
            for line in source.lines().map(|l| l.trim()) {
                assert!(!line.starts_with("timeline") && !line.starts_with("loop_beats"), "{name}: {line}");
            }
            let (lines, crlf) = (source.matches('\n').count(), source.matches("\r\n").count());
            assert!(!source.contains("\r\r") && (crlf == 0 || crlf == lines), "{name}: {crlf} of {lines} lines end CRLF");
            asked.set_effect_source(&mut cx, name, source).unwrap_or_else(|e| panic!("{name}: {e}"));
            never.set_effect_source(&mut cx, name, source).unwrap();
            let declares = source.lines().any(|l| l.trim().starts_with("loop_secs:"));
            assert_eq!(asked.loop_secs().is_some(), declares, "{name}: {}", asked.status);
            assert!(!asked.status.contains("loop_secs"), "{name}: {}", asked.status);
            if let Some(period) = asked.loop_secs() {
                assert!((1.0..=20.0).contains(&period), "{name}: {period}");
            }
            if declares {
                cycled.push(*name);
            }
            let mut deck = Deck::of(&asked);
            let mut song = deck.song;
            for _ in 0..6 {
                frame(&mut asked, &mut deck, false);
                let _ = (asked.loop_secs(), asked.cycle_state());
                plain(&mut never, &mut song);
                assert_eq!(bits(&asked), bits(&never), "{name}");
            }
            if !declares {
                assert_eq!((sig(&asked, Signals::CYCLE), sig(&asked, Signals::CYCLE_SECS)), (0.0, 0.0), "{name}");
                let u = asked.frame_uniforms(&asked.signals(), dvec2(640.0, 360.0)).cycle;
                assert_eq!((u.x, u.y, u.z, u.w), (0.0, 0.0, 0.0, 1.0), "{name}");
            }
        }
        cycled.sort_unstable();
        let mut want = CYCLED_DOCUMENTS.to_vec();
        want.sort_unstable();
        assert_eq!(cycled, want);
    }

    /// TWELVE USER SLOTS: the document's own `p4..p11` reach the signal
    /// vector (and so `self.user_b`, `self.user_c`), a host override
    /// reaches every slot, and the card's knobs drive the document's dials
    /// in list order, the lever p3, and leave every other slot to the
    /// document's own binding.
    #[test]
    fn twelve_user_slots_reach_the_signals_and_the_card_maps_by_list_order() {
        let (mut cx, mut v) = rig(1, "{\n    engine: \"screen\"\n    dials: [{name: \"B\", bind: \"p5\", default: 0.2}, {name: \"A\", bind: \"p0\", default: 0.1}, {name: \"C\", bind: \"p9\"}, {name: \"D\", bind: \"p1\"}]\n    p7: 0.25\n    p10: \"0.35\"\n    shader: draw.DrawVjFxScreen { fx_color: fn(uv: vec2, content: vec4, cmix: float) -> vec4 { return vec4(self.user_b.y, self.user_c.y, self.user.x, 1.0) } }\n}");
        let mut view = v.pop().unwrap();
        assert!(!view.status.contains(" — "), "no warnings: {}", view.status);
        let sig = view.signals();
        assert!((sig.0[Signals::P0 + 5] - 0.2).abs() < 1e-6 && (sig.0[Signals::P0] - 0.1).abs() < 1e-6, "the dials' defaults");
        assert!((sig.0[Signals::P0 + 7] - 0.25).abs() < 1e-6 && (sig.0[Signals::P0 + 10] - 0.35).abs() < 1e-6, "the document's own p7 and p10");
        view.set_card_dials(&[Some(0.9), None, Some(0.3)], Some(0.7));
        let sig = view.signals();
        assert!((sig.0[Signals::P0 + 5] - 0.9).abs() < 1e-6, "card knob 1 drives the first entry, p5");
        assert!((sig.0[Signals::P0] - 0.1).abs() < 1e-6, "card knob 2 untouched keeps p0's default");
        assert!((sig.0[Signals::P0 + 9] - 0.3).abs() < 1e-6, "card knob 3 drives p9");
        assert!((sig.0[Signals::P0 + 3] - 0.7).abs() < 1e-6, "the lever is p3");
        assert!((sig.0[Signals::P0 + 7] - 0.25).abs() < 1e-6, "a slot off the card keeps the document's own");
        let mut over = [None; USER_SLOTS];
        over[11] = Some(0.6);
        view.set_user_override(over);
        let sig = view.signals();
        assert!((sig.0[Signals::P0 + 11] - 0.6).abs() < 1e-6, "an override reaches p11");
        assert!((sig.0[Signals::P0 + 5] - 0.2).abs() < 1e-6 && sig.0[Signals::P0 + 3] == 0.0, "and replaces the card's");
        // Two dials: the card's third knob has no dial and reaches no slot.
        view.set_effect_source(&mut cx, "two", "{\n    engine: \"screen\"\n    dials: [{name: \"A\", bind: \"p4\", default: 0.1}, {name: \"B\", bind: \"p8\", default: 0.2}]\n}").expect("two dials load");
        view.set_card_dials(&[Some(0.4), Some(0.6), Some(0.8)], None);
        let sig = view.signals();
        assert!((sig.0[Signals::P0 + 4] - 0.4).abs() < 1e-6 && (sig.0[Signals::P0 + 8] - 0.6).abs() < 1e-6, "two knobs drive the two dials");
        assert!((0..USER_SLOTS).filter(|s| *s != 4 && *s != 8).all(|s| sig.0[Signals::P0 + s] == 0.0), "the third knob is ignored");
        // The kit's draw shader carries the fields: the hook compiles.
        let code = "use mod.pod.*\nuse mod.math.*\nlet sh = mod.draw.DrawVjFxScreen{ fx_color: fn(uv: vec2, content: vec4, cmix: float) -> vec4 { return vec4(self.user_b.y, self.user_c.y, self.user.x, 1.0) } }\nmod.shader.test_compile_draw_source(sh, \"hlsl\", false)\n";
        let (errors, failed, text) = cx.with_vm(|vm| {
            vm.capture_errors();
            let v = vm.eval(ScriptMod { file: "test/twelve_user_slots".into(), code: code.into(), ..Default::default() });
            (vm.take_errors(), v.is_err(), vm.heap().string_with(v, |_, s| s.to_string()).unwrap_or_default())
        });
        assert!(errors.is_empty() && !failed && !text.is_empty() && !text.starts_with("ERRORS"), "{errors:?} {text}");
    }

    /// A KINETIC DOCUMENT'S DIALS ARE ITS KIT'S: the document declares no
    /// list and names a kit, whose dials only the VM reads, so the loaded
    /// view knows them and the text does not (no list, and no engine kit
    /// is called "kinetic"). A host labels a card's knobs from the view.
    #[test]
    fn a_kinetic_document_takes_its_dials_from_its_kit() {
        let (_, source) = super::super::seed::resolve_preset("313_wave_line").expect("313_wave_line is bundled");
        let (mut cx, v) = rig(1, source);
        let names: Vec<String> = v[0].dials().iter().map(|d| d.label.clone()).collect();
        // The kit's own list, read the way the host reads it (the kits are
        // being authored to four or more dials; the original three stay first).
        let kit_source = makepad_kinetic_kits::kit("313_wave_line").expect("the kit is bundled");
        let kit = cx.with_vm(|vm| super::super::kinetic_host::KineticSpec::read(vm, "313_wave_line", kit_source));
        let want: Vec<String> = kit.dials.iter().map(|d| d.label.clone()).collect();
        assert_eq!(names, want, "the kit's dials, in its order");
        assert!(names.len() >= 4 && names.starts_with(&["SWING".to_string(), "DRIVE".to_string(), "SPLIT".to_string()]), "the original three first, then the authored ones: {names:?}");
        assert_eq!(super::super::doc::dials_from_text(source), None, "the document has no list of its own");
        assert!(super::super::doc::engine_default_dials("kinetic").is_empty(), "the text route has no kit to ask");
    }

    /// A KINETIC KIT CARRIES UP TO SIXTEEN DIALS: kit dial k takes the slot
    /// of its place (p0 p1 p2 p4 .. p16), never the host's lever p3, and the frame
    /// the kit draws with carries the document's dials in list order, each
    /// on its slot, and nothing past the list (the kit keeps its default);
    /// a document's own `dials:` list points the kit's dials at its binds.
    #[test]
    fn a_kinetic_kit_carries_its_dials_on_their_slots() {
        let (_, source) = super::super::seed::resolve_preset("313_wave_line").expect("313_wave_line is bundled");
        let (mut cx, mut v) = rig(1, source);
        let n = v[0].dials().len();
        assert!((4..=10).contains(&n), "an authored kit: {n} dials");
        let places: Vec<usize> = (0..n).map(super::super::doc::slot_for_place).collect();
        assert_eq!(v[0].dials().iter().map(|d| d.index).collect::<Vec<_>>(), places, "kit dial k on the slot of its place: p0 p1 p2 p4 ..");
        // At rest the frame's dials are the kit's defaults, none past them.
        let frame = v[0].kinetic_frame(&v[0].signals(), -1.0);
        let rest: Vec<Option<f32>> = (0..16).map(|k| v[0].dials().get(k).map(|d| d.default)).collect();
        assert_eq!(frame.dials.to_vec(), rest, "the kit's defaults, none past the list");
        assert_eq!(&rest[..3], &[Some(0.0), Some(0.0), Some(0.5)], "swing 0, drive 0, split 0.5");
        // Every slot its own value, the lever 0.99.
        let value = |slot: usize| if slot == 3 { 0.99 } else { 0.05 * slot as f32 };
        let every: [Option<f32>; USER_SLOTS] = std::array::from_fn(|slot| Some(value(slot)));
        v[0].set_user_override(every);
        let frame = v[0].kinetic_frame(&v[0].signals(), -1.0);
        let want: Vec<Option<f32>> = (0..16).map(|k| (k < n).then(|| value(super::super::doc::slot_for_place(k)))).collect();
        assert_eq!(frame.dials.to_vec(), want, "each dial carries its slot's value, the lever none");
        // A document's own list of ten: kit dial k follows the k-th entry's
        // bind, in list order, and the lever is in none.
        let binds = [9, 0, 11, 2, 4, 1, 10, 5, 8, 6];
        let entries: Vec<String> = binds.iter().enumerate().map(|(k, b)| format!("{{name: \"D{k}\", bind: \"p{b}\"}}")).collect();
        let own = source.replacen("engine: \"kinetic\"", &format!("engine: \"kinetic\"\n    dials: [{}]", entries.join(", ")), 1);
        v[0].set_effect_source(&mut cx, "own", &own).expect("the document with its own list loads");
        assert_eq!(v[0].dials().iter().map(|d| d.index).collect::<Vec<_>>(), binds, "the document's list");
        v[0].set_user_override(every);
        let frame = v[0].kinetic_frame(&v[0].signals(), -1.0);
        let want: Vec<Option<f32>> = binds.iter().map(|b| Some(value(*b))).chain(std::iter::repeat(None).take(6)).collect();
        assert_eq!(frame.dials.to_vec(), want, "the ten entries' slots in list order, none past them");
        assert!(!frame.dials.contains(&Some(0.99)), "the lever is no dial");
        // A kit with six dials: six knobs, on p0 p1 p2 p4 p5 p6.
        let six = "Kinetic{\n  dials: {a_amt: 0.1 b_amt: 0.2 c_amt: 0.3 d_amt: 0.4 e_amt: 0.5 f_amt: 0.6}\n}\n";
        let spec = cx.with_vm(|vm| super::super::kinetic_host::KineticSpec::read(vm, "six", six));
        let got: Vec<(&str, usize, f32)> = spec.dials.iter().map(|d| (d.label.as_str(), d.index, d.default)).collect();
        assert_eq!(got, [("A_AMT", 0, 0.1), ("B_AMT", 1, 0.2), ("C_AMT", 2, 0.3), ("D_AMT", 4, 0.4), ("E_AMT", 5, 0.5), ("F_AMT", 6, 0.6)]);
    }

    /// The deck's zoom and view gizmo reach a kinetic document's kit: the
    /// view keeps its hand off the kit's camera at the stock view and puts
    /// it on under a turn, a pan or a zoom.
    #[test]
    fn a_kinetic_document_takes_the_view_gizmo() {
        let (_, source) = super::super::seed::resolve_preset("343_scramble_decode").expect("343_scramble_decode is bundled");
        let (_cx, mut v) = rig(1, source);
        assert!(v[0].is_3d(), "the deck shows the gizmo");
        assert!(v[0].kinetic_camera_over().is_none(), "stock: the kit's own camera");
        v[0].set_view_override(Some(ViewOverride::default()));
        assert!(v[0].kinetic_camera_over().is_none(), "identity: the kit's own camera");
        let kit = KineticCamera { eye: vec3f(0.0, 0.5, 8.0), target: vec3f(0.0, 0.5, 0.0), up: vec3f(0.0, 1.0, 0.0), fov: 40.0 };
        for over in [ViewOverride { yaw: 0.6, ..Default::default() }, ViewOverride { pitch: 0.4, ..Default::default() }, ViewOverride { roll: 0.6, ..Default::default() }, ViewOverride { pan_x: 0.3, ..Default::default() }] {
            v[0].set_view_override(Some(over));
            let hand = v[0].kinetic_camera_over().expect("a turn or a pan takes the kit's camera");
            let c = hand(kit);
            assert_eq!((c.eye, c.target, c.up), { let w = kinetic_view(kit, 1.0, &over); (w.eye, w.target, w.up) });
            assert!(c != kit, "{over:?} moves the camera");
        }
        v[0].set_view_override(None);
        v[0].set_zoom(2.0);
        let hand = v[0].kinetic_camera_over().expect("the dolly takes the kit's camera");
        assert_eq!(hand(kit).eye, vec3f(0.0, 0.5, 4.0));
        v[0].set_zoom(1.0);
        assert!(v[0].kinetic_camera_over().is_none());
    }

    /// The deck shows the gizmo over a kinetic document only where the form
    /// its kit shows draws through the camera: not over a picture kit read
    /// flat by its backdrop, nor over a `flat` kit (467), which also takes
    /// no hand under a turn or the dolly; a picture kit with a grid turns;
    /// a kit with forms follows its form dial (416: the flat WAVE WALL, then
    /// TYPE MELT, which has no picture).
    #[test]
    fn a_kinetic_documents_gizmo_follows_the_form_its_kit_shows() {
        let doc = |stem: &str| super::super::seed::resolve_preset(stem).unwrap_or_else(|| panic!("{stem} is bundled")).1;
        for (stem, three_d) in [("364_text_stripes", false), ("440_panorama_wall", true), ("422_ring_band", true), ("467_screen_bounce", false), ("343_scramble_decode", true)] {
            let (_cx, v) = rig(1, doc(stem));
            assert_eq!(v[0].is_3d(), three_d, "{stem}");
        }
        let (_cx, mut v) = rig(1, doc("467_screen_bounce"));
        v[0].set_view_override(Some(ViewOverride { yaw: 0.6, ..Default::default() }));
        v[0].set_zoom(2.0);
        assert!(v[0].kinetic_camera_over().is_none(), "a flat kit keeps its camera under a turn and the dolly");
        // It takes the flat view instead: the 2D gizmo, the roll, the pan
        // and the zoom; nothing at the stock view.
        assert_eq!(v[0].gizmo(), Some(GizmoKind::Flat));
        assert_eq!(v[0].kinetic_screen_over(), Some(ScreenOver { roll: 0.0, pan_x: 0.0, pan_y: 0.0, zoom: 2.0 }));
        v[0].set_view_override(Some(ViewOverride { roll: 0.5, pan_x: 0.2, pan_y: -0.1, ..Default::default() }));
        v[0].set_zoom(0.8);
        assert_eq!(v[0].kinetic_screen_over(), Some(ScreenOver { roll: 0.5, pan_x: 0.2, pan_y: -0.1, zoom: 0.8 }));
        v[0].set_view_override(Some(ViewOverride { yaw: 0.6, pitch: 0.2, ..Default::default() }));
        v[0].set_zoom(1.0);
        assert_eq!(v[0].kinetic_screen_over(), None, "a yaw and a pitch are no flat view");
        for (stem, gizmo) in [("364_text_stripes", GizmoKind::Flat), ("440_panorama_wall", GizmoKind::Camera), ("343_scramble_decode", GizmoKind::Camera)] {
            let (_cx, v) = rig(1, doc(stem));
            assert_eq!(v[0].gizmo(), Some(gizmo), "{stem}");
        }
        let (mut cx, mut v) = rig(1, doc("416_wave_wall"));
        assert!(!v[0].is_3d(), "before the kit's view is made: the form shown first, WAVE WALL, a flat picture");
        let kit = v[0].kinetic.as_mut().unwrap().view(&mut cx).expect("the kit builds");
        assert_eq!((kit.form().1, kit.values.turns_with_camera()), ("WAVE WALL", false));
        assert!(!v[0].is_3d(), "the made view, WAVE WALL");
        v[0].kinetic.as_mut().unwrap().view(&mut cx).unwrap().set_dials(&[Some(0.35)]);
        assert_eq!(v[0].kinetic.as_ref().unwrap().built().unwrap().form().1, "TYPE MELT");
        assert!(v[0].is_3d(), "TYPE MELT draws its letters in the frame");
    }

    /// The documents that fold run time into a loop themselves
    /// (`fract(self.time_beat.x` or `modf(self.time_beat.x`) and were ruled
    /// out of a cycle, each for its reason: 173 (the tiles repeat only every
    /// 83 s), 263 and 266 (the spin rests at 0 at the default knob; the
    /// audio is the picture), 270 (28.6 s), 260 (the sparks' rise, a detail
    /// over the bars, which are the sound) and the mountain jet 90 (the
    /// drape grid wraps every few seconds and the grain every second, but
    /// the range under it is endless).
    const RULED_OUT_FOLDS: [&str; 6] = [
        "90_ridge_runner", "173_tile", "260_spectrum_bar_field",
        "263_waveform_tunnel", "266_spectro_kaleido", "270_harmonic_petals",
    ];

    /// WHAT EARNS A CYCLE, where the code says so: a document without a
    /// cycle that folds run time into a loop has been ruled out by name, so
    /// a missed loop (a band scroll of a few seconds) cannot hide. And
    /// UNTOUCHED MEANS UNCHANGED: a document that moved `time * k` onto the
    /// cycle reads the cycle's SECONDS, `self.cycle.y * k`, which inside the
    /// first period are run time bit for bit; the phase scaled back up
    /// (`self.cycle.x * k * period`) rounds differently, so none reads it.
    #[test]
    fn a_document_that_folds_run_time_has_a_cycle_or_a_ruling() {
        for (name, source) in super::super::seed::bundled_presets() {
            let code: String = source
                .lines()
                .map(|l| l.split("//").next().unwrap_or(""))
                .collect::<Vec<_>>()
                .join(" ");
            let declares = source.lines().any(|l| l.trim().starts_with("loop_secs:"));
            let folds = code.contains("fract(self.time_beat.x") || code.contains("modf(self.time_beat.x");
            let ruled = RULED_OUT_FOLDS.contains(name);
            if declares {
                assert!(!ruled, "{name} declares a cycle and is ruled out");
            } else {
                assert_eq!(folds, ruled, "{name}: folds run time {folds}, ruled out {ruled}");
            }
            assert!(!code.contains("self.cycle.x"), "{name} reads the phase; read self.cycle.y * rate");
        }
    }

    /// The hover: zeros without one; with one, its place in the uv the draw
    /// reads and its move since the call before; x is never 0 while there is a pointer.
    #[test]
    fn the_pointer_reads_zeros_without_one_and_its_move_with_one() {
        let (_cx, mut views) = rig(1, PURE);
        let view = &mut views[0];
        assert_eq!(view.post_host_values().pointer, [0.0; 4]);
        view.set_pointer(Some([0.25, 0.5]));
        assert_eq!(view.post_host_values().pointer, [0.25, 0.5, 0.0, 0.0], "the first call has no move");
        view.set_pointer(Some([0.5, 0.25]));
        assert_eq!(view.post_host_values().pointer, [0.5, 0.25, 0.25, -0.25]);
        view.set_pointer(Some([0.5, 0.25]));
        assert_eq!(view.post_host_values().pointer, [0.5, 0.25, 0.0, 0.0], "a pointer at rest does not move");
        view.set_pointer(None);
        assert_eq!(view.post_host_values().pointer, [0.0; 4]);
        view.set_pointer(Some([0.0, 1.0]));
        assert!(view.post_host_values().pointer[0] > 0.0, "x is never 0 while there is a pointer");
        view.set_pointer(Some([f32::NAN, 0.5]));
        assert_eq!(view.post_host_values().pointer, [0.0; 4], "a non-finite pointer is none");
    }

    /// The draw reads the picture through the host zoom, so the pointer is
    /// handed over in the uv the draw reads.
    #[test]
    fn the_host_zoom_is_undone_in_the_pointer() {
        let (_cx, mut views) = rig(1, PURE);
        let view = &mut views[0];
        view.set_zoom(2.0);
        view.set_pointer(Some([0.75, 0.5]));
        assert_eq!(view.post_host_values().pointer, [0.625, 0.5, 0.0, 0.0]);
        view.set_pointer(Some([0.85, 0.5]));
        let p = view.post_host_values().pointer;
        assert!((p[0] - 0.675).abs() < 1e-6 && (p[2] - 0.05).abs() < 1e-6, "{p:?}");
    }

    /// THE FLAT VIEW reaches the one-deck fullscreen kits (the screen, grid
    /// and fluid families, the raymarcher): the deck shows the flat gizmo
    /// over them, the camera's over a document with a camera, none over a
    /// transition. At the stock view nothing is in force; off it every one
    /// folds past the frame's edge, and the raymarcher, whose zoom is its
    /// dolly, takes only a turn or a move: with the zoom alone it draws its
    /// own quad and reads the pointer the old way.
    #[test]
    fn the_flat_gizmo_reaches_the_documents_without_a_camera() {
        let doc = |stem: &str| super::super::seed::resolve_preset(stem).unwrap_or_else(|| panic!("{stem} is bundled")).1;
        for (stem, gizmo) in [
            ("201_hue_cycle", Some(GizmoKind::Flat)),
            ("164_stretch", Some(GizmoKind::Flat)),
            ("291_chroma_spiral", Some(GizmoKind::Flat)),
            ("191_grid_shift", Some(GizmoKind::Flat)),
            ("95_dye_wash", Some(GizmoKind::Flat)),
            ("305_flow_suminagashi", Some(GizmoKind::Flat)),
            ("85_pillar_sanctum", Some(GizmoKind::Flat)),
            ("01_fireworks", Some(GizmoKind::Camera)),
            ("101_trans_dissolve", None),
        ] {
            let raymarch = stem == "85_pillar_sanctum";
            let flat = gizmo == Some(GizmoKind::Flat);
            let (_cx, mut v) = rig(1, doc(stem));
            assert_eq!(v[0].gizmo(), gizmo, "{stem}");
            assert_eq!(v[0].is_2d(), flat, "{stem}");
            assert_eq!(v[0].flat_view(), None, "{stem}: nothing at the stock view");
            v[0].set_view_override(Some(ViewOverride { yaw: 0.5, pitch: 0.3, ..Default::default() }));
            assert_eq!(v[0].flat_view(), None, "{stem}: a yaw and a pitch are no flat view");
            v[0].set_view_override(Some(ViewOverride { roll: 0.3, ..Default::default() }));
            assert_eq!(v[0].flat_view(), flat.then_some(FlatView { scales: !raymarch }), "{stem}: a turn");
            v[0].set_view_override(None);
            v[0].set_zoom(0.7);
            assert_eq!(v[0].flat_view(), (flat && !raymarch).then_some(FlatView { scales: true }), "{stem}: the zoom alone");
        }
        // The raymarcher with the zoom alone: its own quad and the old
        // pointer law (the zoom undone about the centre).
        let (_cx, mut v) = rig(1, doc("85_pillar_sanctum"));
        v[0].set_zoom(2.0);
        v[0].set_pointer(Some([0.75, 0.5]));
        assert_eq!(v[0].flat_view(), None);
        assert_eq!(v[0].post_host_values().pointer, [0.625, 0.5, 0.0, 0.0]);
        // Under a turn it folds the pointer as it draws.
        v[0].set_view_override(Some(ViewOverride { roll: 0.4, pan_x: 1.3, ..Default::default() }));
        v[0].set_pointer(Some([0.75, 0.5]));
        let aspect = v[0].pass_aspect;
        let want = mirror_uv(flat_view_uv([0.75, 0.5], aspect, &ViewOverride { roll: 0.4, pan_x: 1.3, ..Default::default() }, 1.0));
        let p = v[0].post_host_values().pointer;
        assert_eq!([p[0], p[1]], want);
    }

    /// Under the flat view the pointer is handed over in the uv the effect
    /// draws at: the flat view's map and its fold; its move is the
    /// difference of the two places mapped.
    #[test]
    fn the_flat_view_is_undone_in_the_pointer() {
        let (_, source) = super::super::seed::resolve_preset("191_grid_shift").expect("191_grid_shift is bundled");
        let (_cx, mut views) = rig(1, source);
        let view = &mut views[0];
        let over = ViewOverride { roll: 0.5, pan_x: 0.6, pan_y: -0.2, ..Default::default() };
        view.set_view_override(Some(over));
        view.set_zoom(0.6);
        let aspect = view.pass_aspect;
        let map = |q: [f32; 2]| mirror_uv(flat_view_uv(q, aspect, &over, 0.6));
        view.set_pointer(Some([0.3, 0.4]));
        let p = view.post_host_values().pointer;
        assert_eq!([p[0], p[1]], map([0.3, 0.4]));
        assert_eq!([p[2], p[3]], [0.0, 0.0], "the first call has no move");
        view.set_pointer(Some([0.35, 0.42]));
        let p = view.post_host_values().pointer;
        let (a, b) = (map([0.35, 0.42]), map([0.3, 0.4]));
        assert_eq!([p[0], p[1]], a);
        assert!((p[2] - (a[0] - b[0])).abs() < 1e-6 && (p[3] - (a[1] - b[1])).abs() < 1e-6, "{p:?}");
        // Back at the stock view: the plain map again.
        view.set_view_override(None);
        view.set_zoom(1.0);
        view.set_pointer(Some([0.25, 0.5]));
        view.set_pointer(Some([0.25, 0.5]));
        assert_eq!(view.post_host_values().pointer, [0.25, 0.5, 0.0, 0.0]);
    }
}

#[cfg(test)]
mod color_override_tests {
    use super::super::doc::{test_cx, test_doc};
    use super::*;

    const SCREEN: &str = r#"{
        name: "colour override"
        engine: "screen"
        color_bg: #x102030  color_a: #x405060  color_b: #x708090  color_c: #xa0b0c0
    }"#;

    /// Unlike the documents, with a see-through bg so an opaque ground
    /// shows it was made opaque.
    fn over() -> [Vec4f; 4] {
        [
            vec4(0.9, 0.1, 0.1, 0.5),
            vec4(0.1, 0.9, 0.1, 1.0),
            vec4(0.1, 0.1, 0.9, 1.0),
            vec4(0.5, 0.5, 0.5, 1.0),
        ]
    }

    #[test]
    fn the_override_replaces_what_the_draws_take_and_off_restores_the_documents() {
        let mut cx = test_cx();
        cx.with_vm(super::super::script_mod);
        let mut view = cx.with_vm(|vm| VjFxView::script_new_with_default(vm));
        view.doc = Some(test_doc(&mut cx, SCREEN));
        let own = view.document_palette().expect("a document is loaded");
        assert_eq!(view.colors(), own, "no override: the document's colours");
        assert_eq!(view.color_override(), None);

        view.local_time = 7.25;
        view.set_color_override(Some(over()));
        assert_eq!(view.colors(), over(), "every draw takes the override");
        assert_eq!(view.color_override(), Some(over()));
        assert_eq!(view.document_palette(), Some(own), "the document keeps its own");
        assert!(view.color_redraw, "a change asks for a frame");
        // Nothing reloaded: the same document, the clock where it was.
        assert_eq!(view.local_time, 7.25);
        assert!(view.doc.as_ref().is_some_and(|doc| doc.name == "colour override"));

        view.color_redraw = false;
        view.set_color_override(Some(over()));
        assert!(!view.color_redraw, "the same colours again ask for nothing");

        view.set_color_override(None);
        assert_eq!(view.colors(), own, "off: the document's colours again");
        assert!(view.color_redraw);
        assert_eq!(view.document_palette(), Some(own));
    }

}

#[cfg(test)]
mod set_time_tests {
    use super::super::seed::bundled_presets;
    use super::*;

    fn register(vm: &mut ScriptVm) {
        makepad_widgets::script_mod(vm);
        crate::script_mod(vm);
    }

    fn view(cx: &mut Cx, name: &str, source: &str) -> Option<VjFxView> {
        let mut view = cx.with_vm(|vm| VjFxView::script_new_with_default(vm));
        view.set_composite(false);
        view.set_effect_source(cx, &format!("set-time/{name}"), source).ok()?;
        view.set_bpm(120.0);
        view.set_manual_clock(true);
        Some(view)
    }

    fn assert_same(name: &str, a: &Signals, b: &Signals) {
        for (i, (x, y)) in a.0.iter().zip(b.0.iter()).enumerate() {
            assert!((x - y).abs() <= 1e-4 * x.abs().max(1.0), "{name}: signal {i} stepped {x} set {y}");
        }
    }

    /// For every bundled preset `set_time` can seek, 137 stepped frames and
    /// one jump to the same moment give the same signal vector (everything
    /// a frame reads besides geometry built once), and a jump back to it
    /// from later still does.
    #[test]
    fn stepping_and_setting_agree_for_seekable_presets() {
        makepad_widgets::test_cx::on_test_cx(|| {
            let mut cx = makepad_widgets::test_cx::checkout_test_cx(register);
            const DT: f64 = 1.0 / 60.0;
            // Off a beat boundary: a stepped sum lands a hair below it.
            const FRAMES: usize = 137;
            let (mut seekable, mut refused) = (0, 0);
            for (name, source) in bundled_presets() {
                let Some(mut stepped) = view(&mut cx, name, source) else { continue };
                let doc = stepped.doc.as_ref().expect("loaded");
                if VjFxView::seek_refusal(doc).is_some() {
                    assert!(!stepped.is_seekable());
                    refused += 1;
                    continue;
                }
                seekable += 1;
                for _ in 0..FRAMES {
                    stepped.tick_manual(&mut cx, DT);
                }
                let mut set = view(&mut cx, name, source).expect("parsed once already");
                let t = FRAMES as f64 * DT;
                set.set_time(&mut cx, t * 3.0, t * 6.0, DT);
                set.set_time(&mut cx, t, t * 120.0 / 60.0, DT);
                assert_same(name, &stepped.signals(), &set.signals());
                let sig = set.signals();
                let doc = set.doc.as_ref().expect("loaded");
                let time = sig.0[Signals::TIME];
                assert_eq!(stepped.cam_yaw_at(doc, time), set.cam_yaw_at(doc, time), "{name}: camera yaw");
            }
            assert!(seekable > 100, "only {seekable} seekable presets");
            assert!(refused > 0, "no preset was refused");
        });
    }

    /// The documents with hidden state are the ones refused.
    #[test]
    fn integrated_state_is_not_seekable() {
        makepad_widgets::test_cx::on_test_cx(|| {
            let mut cx = makepad_widgets::test_cx::checkout_test_cx(register);
            let cases = [
                ("feedback", r#"{name: "F" engine: "particles" post: [Feedback{amount: 0.8}]}"#),
                ("ribbons", r#"{name: "R" engine: "ribbons"}"#),
                ("orbit", r#"{name: "O" engine: "particles" cam_orbit: "0.1+bass"}"#),
            ];
            for (name, source) in cases {
                let view = view(&mut cx, name, source).expect(name);
                assert!(!view.is_seekable(), "{name} must be refused");
            }
            let plain = view(&mut cx, "plain", r#"{name: "P" engine: "particles" cam_orbit: 0.3}"#).expect("plain");
            assert!(plain.is_seekable());
        });
    }
}

#[cfg(test)]
mod catalogue_tests {
    use super::super::{admit, seed::bundled_presets};
    use super::*;

    fn register(vm: &mut ScriptVm) {
        makepad_widgets::script_mod(vm);
        crate::script_mod(vm);
    }

    /// THE CATALOGUE CHECK: every bundled effect loads, its draw shader
    /// compiles (a kit that calls a method it does not have is a draw
    /// shader that is never drawn, and its previews and live units never
    /// paint), the live path admits it exactly when its source text says it
    /// will, and the render targets reserved from the text cover what the
    /// parsed document allocates (a flow revision is refused otherwise).
    /// Prints one row per effect; `--nocapture` lists them.
    #[test]
    fn every_bundled_effect_compiles_and_is_admitted_as_its_text_says() {
        makepad_widgets::test_cx::on_test_cx(|| {
            let mut cx = makepad_widgets::test_cx::checkout_test_cx(register);
            let mut failures = Vec::new();
            let mut refused = 0;
            for (name, source) in bundled_presets() {
                let facts = admit::scan(source);
                let _ = makepad_widgets::makepad_platform::shader_error::take();
                let mut view = cx.with_vm(|vm| VjFxView::script_new_with_default(vm));
                view.set_composite(false);
                let loaded = view.set_effect_source(&mut cx, &format!("catalogue/{name}"), source);
                let compile = makepad_widgets::makepad_platform::shader_error::take();
                let live = VjFxView::parse_for_live(&mut cx, &format!("catalogue-live/{name}"), source);
                // At the shipped picture size (a time ring's charge depends on it).
                let reserved = facts.target_frames((640, 360));
                let needed = live.as_ref().ok().map(|doc| admit::doc_target_frames(doc, (640, 360), None));
                println!("{name:36} loaded={} compiled={} text_admits={} live_admits={} reserved={reserved:.2} needed={}",
                    loaded.is_ok(), compile.is_none(), facts.refusal().is_none(), live.is_ok(),
                    needed.map_or("-".into(), |n| format!("{n:.2}")));
                if let Err(error) = &loaded { failures.push(format!("{name}: does not load: {error}")); }
                if let Some(error) = &compile { failures.push(format!("{name}: draw shader failed to compile: {error}")); }
                match (facts.refusal(), &live) {
                    (None, Err(error)) => failures.push(format!("{name}: text admits it, the live path refuses it: {error}")),
                    (Some(why), Ok(_)) => failures.push(format!("{name}: text refuses it ({why}), the live path admits it")),
                    (Some(_), Err(_)) => refused += 1,
                    (None, Ok(_)) => {}
                }
                if let Some(needed) = needed {
                    if needed > reserved + 0.01 {
                        failures.push(format!("{name}: needs {needed:.2} frames of render target, {reserved:.2} reserved from its text"));
                    }
                }
            }
            println!("{refused} effects are refused by the live path");
            assert!(failures.is_empty(), "{} effects fail:\n{}", failures.len(), failures.join("\n"));
        });
    }

    /// Engines that rebuild their geometry every frame or keep GPU
    /// simulation state: the live path admits them, charges what they keep
    /// and steps them.
    const STATEFUL: &[&str] = &["emitters", "flock", "metaballs", "ribbons", "stockcharts", "fluid", "simswarm"];

    /// Record one frame of `view` into an offscreen pass of a Cx without a
    /// device, the way a live host does (`render_live` between a pass's
    /// begin and end).
    fn record(cx: &mut Cx, view: &mut VjFxView, pass: &DrawPass, list: &mut DrawList2d) -> bool {
        let size = dvec2(192.0, 120.0);
        let event = DrawEvent::default();
        let mut draw = CxDraw::new(cx, &event);
        let cx2d = &mut Cx2d::new(&mut draw);
        pass.set_size(cx2d, size);
        cx2d.begin_pass(pass, Some(1.0));
        list.begin_always(cx2d);
        cx2d.begin_root_turtle(size, Layout::flow_overlay());
        let out = view.render_live(cx2d, size);
        cx2d.end_pass_sized_turtle();
        list.end(cx2d);
        cx2d.end_pass(pass);
        out.is_some()
    }

    /// THE STATEFUL CATALOGUE: every bundled effect on a simulation or
    /// per-frame-geometry engine is admitted live exactly as its text says,
    /// its fixed GPU state and render targets fit what was reserved from the
    /// text, its geometry is built and charged at a bound, and it draws
    /// frames in which its simulation steps and its mesh is rebuilt.
    /// Prints one row per effect (`--nocapture`).
    #[test]
    fn every_stateful_effect_is_admitted_charged_drawn_and_stepped() {
        makepad_widgets::test_cx::on_test_cx(|| {
            let mut cx = makepad_widgets::test_cx::checkout_test_cx(register);
            let mut failures = Vec::new();
            let mut rows = 0;
            for (name, source) in bundled_presets() {
                let facts = admit::scan(source);
                let Some(engine) = facts.engine.as_deref().filter(|e| STATEFUL.contains(e) || ["blobs", "murmuration", "charts", "candles", "swarm", "gpuparticles"].contains(e)) else { continue };
                rows += 1;
                let _ = makepad_widgets::makepad_platform::shader_error::take();
                let doc = match VjFxView::parse_for_live(&mut cx, &format!("stateful/{name}"), source) {
                    Ok(doc) => doc,
                    Err(error) => { failures.push(format!("{name}: the live path refuses it: {error}")); continue }
                };
                if let Some(why) = facts.refusal() { failures.push(format!("{name}: text refuses it: {why}")); }
                let (reserved, needed) = (facts.target_frames((192, 120)), admit::doc_target_frames(&doc, (192, 120), None));
                let (fixed_reserved, fixed) = (facts.fixed_bytes(), admit::doc_fixed_bytes(&doc));
                if needed > reserved + 0.01 { failures.push(format!("{name}: needs {needed:.2} frames of target, {reserved:.2} reserved")); }
                if fixed > fixed_reserved { failures.push(format!("{name}: keeps {fixed} bytes of state, {fixed_reserved} reserved from its kit")); }
                let mut doc = doc;
                let engine_taken = VjFxView::take_engine(&mut doc);
                let built = super::super::prepare::prebuild(engine_taken);
                let geometry = built.built_bytes();
                let per_frame = built.per_frame;
                let mut view = cx.with_vm(|vm| VjFxView::script_new_with_default(vm));
                view.set_composite(false);
                view.set_manual_clock(true);
                view.set_static_fallback(true);
                view.set_bpm(120.0);
                view.install_prebuilt(&mut cx, doc, built);
                let stepped = view.needs_stepped_time();
                let (pass, mut list) = (DrawPass::new(&mut cx), DrawList2d::new(&mut cx));
                let version0 = view.mesh_version;
                let (mut drawn, mut regen_ms) = (0, 0.0);
                const FRAMES: usize = 40;
                for _ in 0..FRAMES {
                    view.tick_manual(&mut cx, 1.0 / 30.0);
                    let t0 = std::time::Instant::now();
                    if record(&mut cx, &mut view, &pass, &mut list) { drawn += 1; }
                    regen_ms += t0.elapsed().as_secs_f64() * 1000.0;
                    // The host's paint serial moves on, so a stateful view
                    // records its next step.
                    view.live_submission = None;
                }
                let steps = view.post.steps();
                // What the emitters hold alive (their kernel's own count).
                let alive = match view.doc.as_ref().map(|d| &d.engine) { Some(Engine::Kit(e)) => e.buffer_word("live", 0).unwrap_or(-1.0), _ => -1.0 };
                let tick = view.tick_error.clone();
                let rebuilds = view.mesh_version.wrapping_sub(version0);
                let compile = makepad_widgets::makepad_platform::shader_error::take();
                println!("{name:28} {engine:10} text_admits={} live_admits=true stepped_clock={stepped} state_kib={}/{} target_frames={needed:.2}/{reserved:.2} geometry_kib={}/{} per_frame={per_frame} drawn={drawn}/{FRAMES} sim_steps={steps} mesh_rebuilds={rebuilds} alive={alive} tick_error={tick:?} record_ms={:.2}",
                    facts.refusal().is_none(), fixed >> 10, fixed_reserved >> 10, geometry >> 10, view.mesh_high_water().unwrap_or(0) >> 10, regen_ms / FRAMES as f64);
                if view.status.contains("geometry held") { failures.push(format!("{name}: its geometry was clipped to the bound it was charged ({})", view.status)); }
                if let Some(error) = compile { failures.push(format!("{name}: draw shader failed to compile: {error}")); }
                if drawn != FRAMES { failures.push(format!("{name}: drew {drawn} of {FRAMES} frames ({})", view.status)); }
                if fixed > 0 && steps < FRAMES as u64 { failures.push(format!("{name}: its simulation stepped {steps} of {FRAMES} frames")); }
                if per_frame && rebuilds < FRAMES as u64 { failures.push(format!("{name}: its geometry was rebuilt {rebuilds} of {FRAMES} frames")); }
                view.release_gpu(&mut cx);
            }
            println!("{rows} stateful effects");
            assert!(rows >= 14, "only {rows} stateful effects found");
            assert!(failures.is_empty(), "{} effects fail:\n{}", failures.len(), failures.join("\n"));
        });
    }

    /// A kinetic document's kit draws its scene in passes of its own, and
    /// they paint first: the kit's last pass hangs under the first pass of
    /// the graph that reads its picture, and the frame's passes (what a
    /// host orders a unit by, `live_passes`) run from the kit's first pass
    /// to the graph's last. Left under the pass being drawn, a host that
    /// orders its units as pass parents painted the graph before them, every
    /// frame, so the graph and whatever read it (a transition) were always
    /// still to paint.
    #[test]
    fn a_kinetic_documents_kit_passes_paint_before_its_graph() {
        makepad_widgets::test_cx::on_test_cx(|| {
            let mut cx = makepad_widgets::test_cx::checkout_test_cx(register);
            let source = bundled_presets().into_iter().find(|(name, _)| *name == "383_swirl_globe").map(|(_, source)| source).expect("bundled");
            let mut view = cx.with_vm(|vm| VjFxView::script_new_with_default(vm));
            view.set_composite(false);
            view.set_manual_clock(true);
            view.set_bpm(120.0);
            view.set_effect_source(&mut cx, "kit-passes/383_swirl_globe", source).expect("the document loads");
            let (pass, mut list) = (DrawPass::new(&mut cx), DrawList2d::new(&mut cx));
            let mut drew = None;
            for _ in 0..8 {
                view.tick_manual(&mut cx, 1.0 / 30.0);
                assert!(record(&mut cx, &mut view, &pass, &mut list), "a frame is recorded");
                view.live_submission = None;
                let kit = view.kinetic.as_ref().and_then(|host| host.built()).filter(|kit| kit.has_text()).map(|kit| kit.scene_pass());
                if let (Some(scene), Some((graph, _))) = (kit, view.post.last_run()) {
                    drew = Some((scene, graph));
                    break;
                }
            }
            let (scene, graph) = drew.expect("the kit drew and the graph ran");
            let up = |from: DrawPassId| {
                let mut walk = vec![from];
                while let CxDrawPassParent::DrawPass(parent) = cx.passes[*walk.last().unwrap()].parent {
                    walk.push(parent);
                    if walk.len() > 64 { break }
                }
                walk
            };
            assert!(up(scene).contains(&graph), "the kit's scene pass paints before the graph's first pass: its parents are {:?}, the graph's first is {graph:?}", up(scene));
            let (first, last) = view.live_passes().expect("the frame recorded passes");
            let span = up(first);
            assert!(span.contains(&scene) && span.contains(&last), "the frame's passes run from the kit through the graph: {span:?} (kit scene {scene:?}, last {last:?})");
        });
    }
}
