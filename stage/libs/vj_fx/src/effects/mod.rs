//! # VJ effects — mesh-generating, splash-configured, beat-driven
//!
//! A **vj effect** is a normal makepad component ([`view::VjFxView`]) whose
//! entire configuration surface is a splash document (a makepad-script
//! source evaluated at load time) plus a shader-hook API. The document names
//! one mesh-generating ENGINE, sets its parameters (including little
//! programs like L-system rules), declares an optional multi-stage render
//! chain, and — this is the part that makes it authorable — **carries the
//! family's LOOK FUNCTION inline**, as source it can rewrite. The effect
//! asset of the future is exactly such a document: AI-authorable text where
//! the pixel math is in the file, not locked in a Rust engine.
//!
//! Architecture laws (why it is shaped this way):
//! * **Splash is configuration, never the frame loop.** Documents are
//!   evaluated once at load; a frame is Rust engine update (usually a
//!   no-op) + uniform writes + GPU draw.
//! * **Data rides the vertex stream.** Engines encode what they know onto
//!   per-vertex attributes (particle id/seed, branch depth, birth order,
//!   trail age, tube radius) once; the vertex shader animates from those
//!   attributes plus time/beat uniforms every frame. Mesh regeneration is
//!   the slow path (metaballs, ribbons — capacity-stable recycled buffers);
//!   attribute-driven shader animation is the fast path (particles,
//!   l-system, heightmap, tunnel upload their geometry exactly once).
//! * **Little interpreters run at load.** The L-system text compiles to a
//!   bytecode op stream and a turtle emits the mesh — at (re)build time,
//!   never per frame.
//!
//! ---------------------------------------------------------------------------
//! # THE EFFECT DOCUMENT CONTRACT (what an LLM writes)
//!
//! A document is a `.splash` file: makepad-script whose **last expression is
//! one flat object**. `let` bindings and expressions above it are fine.
//! Missing keys default; wrong-typed keys default with a warning; unknown
//! keys are ignored. Colors are literals like `#x40f0ff` (always use the
//! `#x` prefix). Everything is flat and named — no nesting except `post`
//! and `shader`.
//!
//! ```text
//! {
//!     name: "Neon Growth"          // display name
//!     engine: "lsystem"            // REQUIRED: particles | lsystem |
//!                                  // metaballs | heightmap | ribbons | tunnel
//!     seed: 7                      // any integer; reroll for variation
//!
//!     // ---- shared animation (all engines) ----
//!     speed: 1.0                   // master time multiplier
//!     beat_pulse: 0.5              // 0..2 how hard the beat pumps scale/glow
//!     beat_rate: 1.0               // pulses per beat (2 = eighths)
//!     sway: 0.4                    // vertex sway amplitude (mesh engines)
//!     sway_freq: 0.9               // sway oscillations /sec
//!     twist: 0.0                   // static twist around Y by height
//!     fog: 0.045                   // distance fade density (0 = none)
//!     glow: 1.0                    // emissive gain
//!     grow: "loop"                 // off | loop | pingpong — sweeps the
//!                                  // growth front over birth order
//!     grow_beats: 8                // beats per growth sweep
//!     loop_secs: 6.0               // THE CYCLE: the one loop (1..20 s) the
//!                                  // deck transport drives; absent = none
//!
//!     // ---- palette ----
//!     color_bg: #x05060f           // clear/fog color
//!     color_a: #x40f0ff            // primary
//!     color_b: #xff40a0            // secondary (gradient end)
//!     color_c: #xffffff            // accent / beat flash
//!
//!     // ---- camera (auto-framed when omitted) ----
//!     cam_dist: 8.0                // orbit distance
//!     cam_height: 2.5              // eye height
//!     cam_orbit: 0.12              // radians/sec orbit (0 = locked)
//!     cam_fov: 50.0
//!
//!     // ---- texture input (the "extra slot") ----
//!     input0: "test"               // "test" = gallery test pattern; in the
//!                                  // VJ a channel's main content lands here
//!
//!     // ---- post: kits and passes on the render graph (ordered, max 4
//!     // for a live unit; graph_post.rs) ----
//!     post: [
//!         Glow{gate: 1 threshold: 0.5 strength: 0.35 radius: 0.75}
//!         Feedback{amount: 0.86 zoom: 1.012 rotate: 0.004 dim: 0.97}
//!         Blur{levels: 2}
//!         // frame latch: grab every `beats` (0 = trigger only) or on the
//!         // rising edge of `trigger`; `bands` > 1 releases the held frame
//!         // band by band across the beat (`axis: "h"` rows / "v" columns,
//!         // `stagger` 0 = in order, 1 = hashed order)
//!         Hold{beats: 2 trigger: "step(0.55, p1)" mix: 1.0
//!          bands: 1 stagger: 0.0 axis: "h"}
//!     ]
//!
//!     // ---- THE LOOK: this document's own shader ----
//!     // Not optional and not advanced — EVERY shipped preset carries its
//!     // family's look function inline, so the file is a complete forkable
//!     // unit an AI can rewrite into a new look. The engine keeps the same
//!     // code as its default, so a document without the block still
//!     // renders. It must SUBCLASS the family's draw shader; signatures
//!     // and inputs per family are in CONTRACT.md, "The shader hooks".
//!     shader: draw.DrawVjFxMesh {
//!         fx_color: fn(t: float, attr: vec4, normal: vec3, wpos: vec3) -> vec4 {
//!             return vec4(fract(t * 3.0), 0.5, 1.0 - t, 1.0)
//!         }
//!     }
//! }
//! ```
//!
//! ## Engine parameter reference
//!
//! ### `engine: "particles"` — stateless GPU particles (kits/particles.splash)
//! The sheet is built ONCE; the vertex shader re-derives every position per
//! frame from (id, seeds, time, beat) and draws each particle as a streak
//! along its motion over its life. Keys:
//! * `mode`: `burst` (staggered firework shells) | `fountain` | `tunnel`
//!   (rings streaming past the camera) | `vortex` (rising helix swarm) |
//!   `rain` | `galaxy` (spiral disc with a bulge) | `image` (particles
//!   carry input0's pixels and dissolve on the beat — needs `input0`) |
//!   `clouds` | `phyllo`
//! * `count` (4000, ≤30000), `spread` (6.0, world extent), `size` (0.10)
//! * `rate` (0.4 respawn cycles/sec), `gravity` (1.0), `swirl` (1.0),
//!   `stretch` (1.0, sprite elongation), `streak` (1.0, the trail: 0.3 s of
//!   life a unit), `heat` (1.0, the newborn HDR burn)
//! * hooks: `fx_center(mode, id, dir, t01, cyc, r0, r1) -> vec3` (motion
//!   program!), `fx_sprite(uv, tint) -> vec4`, `fx_color`
//!
//! ### `engine: "lsystem"` — L-system growth (the program-parameterised one)
//! * `axiom`: start string, e.g. `"X"`
//! * `rules`: list of `"SYMBOL=REPLACEMENT"`, e.g.
//!   `["X=F[+X][-X]FX" "F=FF"]`. Alphabet: `F` draw, `f` move, `+ -` yaw,
//!   `& ^` pitch, `/ \\` roll, `[ ]` push/pop branch, `!` shrink radius,
//!   `'` shift hue; other letters are structure symbols.
//! * `iterations` (5, ≤12 — expansion stops at a 60k-segment budget),
//!   `angle` (25.7°), `angle_jitter` (0), `step` (0.16), `radius` (0.045),
//!   `radius_decay` (0.82 per `!`), `sides` (5, tube cross-section 3..8),
//!   `copies` (1, plants arranged in a ring)
//! * Growth animation: set `grow: "loop"` + `grow_beats` — branch depth
//!   sways, segments appear in birth order. hooks: `fx_displace`, `fx_color`
//!   (t = birth order, attr = (depth, birth, hue, radius)).
//!
//! ### `engine: "metaballs"` — marching-tetrahedra iso-surface
//! Regenerated on the CPU every frame (the honest slow path; see perf notes
//! in the module). Blob orbits are closed-form.
//! * `blobs` (6, ≤12), `grid` (30, ≤48 cells/axis), `extent` (3.0),
//!   `blob_radius` (0.95), `orbit` (1.5), `orbit_speed` (0.7),
//!   `beat_swell` (0.35 — radii pump on the beat)
//!
//! ### `engine: "heightmap"` — terrain flythrough (kits/heightmap.splash)
//! Static grid; height = 3-octave fbm scrolled by time (or input0
//! luminance); lit land, an anti-aliased neon grid, horizon haze.
//! * `res` (110, ≤220), `size` (30), `height` (2.4), `noise_scale` (0.16),
//!   `scroll` (2.2 world-units/sec), `ridged` (0..1 canyon shaping),
//!   `tex_displace` (0..1 blend to input0-driven height — needs `input0`),
//!   `cells` (40 grid cells across), `sun` (0; 1 raises a striped sun)
//! * hooks: `height_at(uv) -> float` (0..1)
//! * hook: `fx_color(t = height 0..1, attr = (slope shade, grid line,
//!   grid uv.x, grid uv.y), content = the drape texel, cmix)` — the
//!   whole neon-grid look, pixel stage
//!
//! ### `engine: "ribbons"` — flow-field ribbon trails (kits/ribbons.splash)
//! A kernel pass steps the heads through the field and shifts the trails
//! (state kept across frames); strips rebuilt per frame (capacity-stable),
//! expanded view-facing in the shader.
//! * `ribbons` (28, ≤96), `trail` (56 points, ≤160), `width` (0.10),
//!   `flow_speed` (2.0), `swirl` (1.6), `bound` (5.0), `field` (`curl` |
//!   `lorenz` | `aizawa`)
//! * hook: `fx_color` (t = trail age 0..1)
//!
//! ### `engine: "tunnel"` — torus-knot tube flown from inside (kits/tunnel.splash)
//! Static tube (parallel-transported frames); the frame kernel flies the
//! camera along the knot; neon rings sweep with the BEAT.
//! * `knot_p` (2), `knot_q` (3), `major` (6 path radius), `tube` (1.35),
//!   `rings` (720), `sides` (22), `fly` (3.2 laps/min), `bands` (90 ring
//!   count along the tube), `path` (`knot` | `lissajous`)
//! * hooks: `fx_color(t, attr, normal, wpos, content, cmix)` (vertex),
//!   `fx_wall(uv, content, cmix, ring) -> vec3` (pixel)
//!
//! ### `engine: "firefly"` — a meadow of fireflies synced by the music
//! Static grass + fly sprites; blink phase = mix(intrinsic clock, beat
//! phase, sync) — quiet = chaos, loud = one heartbeat.
//! * `flies` (700), `blades` (6000), `area` (8), `fly_height` (1.7),
//!   `fly_size` (0.10), `sync` (0.35 base), `blink_rate` (0.5/s),
//!   `blink_sharp` (7), `wander` (0.55), `moon` (0.35), `grass_height`
//!   (0.8), `clump` (0.5)
//! * bindings: `p0` ADDS to sync (the emotional arc), `p1` scales wander
//! * hooks: `fx_color` (blades AND flies — one hook, `attr.y` tells them
//!   apart), `fx_sprite` (see kits/firefly.splash)
//!
//! ### `engine: "harmonograph"` — damped pendulum ribbon, morphing per bars
//! Position is pure vertex-shader math; a new figure is drawn from a hash
//! every `morph_beats` beats and eased in; `grow: "loop"` draws pen-first.
//! * `segments` (1600), `strands` (1..6), `freq_x`/`freq_y`/`freq_z`
//!   (2/3/1 — the figure family), `damping` (0.45), `detune` (0.08),
//!   `turns` (5), `width` (0.07), `morph_beats` (16)
//! * bindings: `p0` scales detune, `p1` pumps width, `p2` adds z-depth,
//!   `p3` spins hue; hooks: `fx_color` (see engines_harmonograph.rs)
//!
//! ### `engine: "domino"` — toppling run, front = beat * per_beat
//! Thousands of dominoes toppling in tempo on a polished floor, the front carrying a light. A Splash kit:
//! `stage/resources/effects/kits/domino.splash` documents its keys, bindings
//! and hooks.
//!
//! ### `engine: "forge"` — kick-launched shard pile on a drum membrane
//! A shard pile on a drumhead launched by every kick, with HDR sparks and a ringing membrane. A Splash kit:
//! `stage/resources/effects/kits/forge.splash` documents its keys, bindings
//! and hooks.
//!
//! ### `engine: "copperbars"` — rasterbar slabs with beat choreography
//! Rasterbars as polished 3D slabs with beat choreography (sine / pile / scissor / curtain, crossfaded by p3). A Splash kit:
//! `stage/resources/effects/kits/copperbars.splash` documents its keys, bindings
//! and hooks.
//!
//! ### `engine: "tiles"` — the input image shattered into a tile grid
//! One textured quad per tile; each tile carries its uv window + grid
//! coords + seeds on the stream and the vertex shader runs an endless
//! motion program. The pixel stage samples input0 (animated dummy when
//! nothing is bound). The engine flies its own gently swaying front-on
//! camera (doc cam keys ignored, tunnel-style).
//! * `mode`: `wave` (traveling swell, tiles tilt with the slope) |
//!   `shatter` (BAR-SYNCED explode + pixel-perfect reassembly) |
//!   `conveyor` (endless belt, alternate rows opposite ways, edge rolls) |
//!   `spiral` (differential whirlpool with a beat funnel) |
//!   `hook` (no engine motion — the document's vertex hooks are the whole
//!   choreography)
//! * `grid` (24, 4..64 per side), `spread` (7 plane width), `aspect` (1.0),
//!   `gap` (0.06 grout), `amp` (0.5), `freq` (1.0 — wave freq / conveyor
//!   speed / spiral spin), `spin` (1.0 shatter tumble), `scatter` (1.2
//!   shatter flight distance), `extrude` (0 — LUMA RELIEF: each tile is
//!   pushed along the plane normal by its own centre texel's brightness,
//!   and shaded by its own height so the relief reads)
//! * bindings: `p0` ADDS shatter drive (strobe the explosion), `p1` scales
//!   wave amp, `p2` adds grout glow; hooks: `fx_color` (t = highlight
//!   drive) plus the per-tile MOTION pair, applied on top of the mode:
//!   `fx_tile(id, grid, uv_window, t) -> (dx, dy, dz, scale)` and
//!   `fx_tile_spin(id, grid, uv_window, t) -> (axis.xyz, angle)` — both
//!   VERTEX stage, both free to read input0 with `sample_nearest`
//!
//! ### `engine: "videomesh"` — live video mapped onto parametric 3D shapes
//! One indexed mesh built at load from a shape catalogue, stamped
//! `instances` times; the DOCUMENT choreographs every instance through
//! vertex hooks and owns the pixel look. `tex1` is bound too, so a
//! `decks: 2` doc is a two-deck transition (p3 = the crossfader).
//! * `shape`: `box` | `sphere` | `torus` | `disc` | `cylinder` | `capsule`
//!   | `octahedron` | `star_prism` | `facets` | `grid` | `corridor`
//! * `instances` (1, ≤64), `size` (1.6), `spread` (3.0 ring radius /
//!   corridor pitch), `detail` (24), `points` (5), `aspect` (1.0),
//!   `spin` (1.0), `relief` (0 — input0-luma displacement),
//!   `uv_split` (`none`/`bands_x`/`bands_y`/`cells` — per-instance video
//!   windows), `cam` (`orbit`/`inside`/`corridor`), `fly` (1.0),
//!   `alt` (auto), `backdrop` (0/1 — full-frame quad behind the scene),
//!   `decks` (1; 2 = two-deck transition)
//! * bindings: `p0` adds spin, `p1` gains relief/pump, `p2` edge glow,
//!   `p3` = crossfader (two-deck docs)
//! * hooks: vertex `fx_place(id, hash, t) -> vec4` (pos + spin angle),
//!   `fx_axis(id, hash) -> vec3`, `fx_scale(id, hash, t) -> float`;
//!   pixel `fx_color(t, attr, content, cmix)`, `fx_backdrop(uv, t)`
//!   (see engines_videomesh.rs)
//!
//! ### `engine: "flock"` — boid murmuration of oriented gliders
//! A boids murmuration stepped every frame on the kernel pool, with comet trails and a beat-driven goal and predator. A Splash kit:
//! `stage/resources/effects/kits/flock.splash` documents its keys, bindings
//! and hooks.
//!
//! ### `engine: "grass"` — waving meadow (thousands of blades)
//! * `blades` (7000, ≤20000), `area` (9 half-extent), `height` (0.85),
//!   `width` (0.035), `clump` (0..1 clustering). Gusts travel: the wind is
//!   the same continuous field the L-systems sway in.
//!
//! ### `engine: "emitters"` — scriptable emitters (kits/emitters.splash)
//! * `particles` (768 sparks an emitter), plus the per-frame
//!   `frame: fn(fx) { ... return [spawns] }` tick (the kit's `script:`,
//!   kit_script.rs) — see CONTRACT.md for the spawn-object keys, budget,
//!   and the slot-respawn = move rule.
//! * hooks: `fx_color(t = life 0..1, attr = (id, seconds alive, ignition
//!   rnd, spread rnd), content, cmix)`, `fx_sprite(uv, tint)`
//!
//! ### `engine: "raymarch"` — fullscreen SDF raymarcher, subclassable scene
//! A fullscreen SDF raymarcher; the `scene_sdf` shader-hook subclass is the variant mechanism. A Splash kit:
//! `stage/resources/effects/kits/raymarch.splash` documents its keys, bindings
//! and hooks.
//!
//! ### `engine: "mountainjet"` — endless mountains + a foreground fighter jet
//! Endless mountains and a view-space fighter jet with a beat-pulsed afterburner and nav lights. A Splash kit:
//! `stage/resources/effects/kits/mountainjet.splash` documents its keys, bindings
//! and hooks.
//!
//! ### `engine: "city"` — procedural city flyover, banking camera
//! A procedural night city flyover (night / retro / tron) with traffic, tiered towers and a banking camera. A Splash kit:
//! `stage/resources/effects/kits/city.splash` documents its keys, bindings
//! and hooks.
//!
//! ### `engine: "pipes"` — the 3D-pipes lattice, growth replayed in tempo
//! The 3D-pipes lattice, its growth replayed in tempo, light packets coursing the pipes. A Splash kit:
//! `stage/resources/effects/kits/pipes.splash` documents its keys, bindings
//! and hooks.
//!
//! ### `engine: "stockcharts"` — candlestick terminal (regen family)
//! Random-walk OHLC on the CPU; candles COMMIT at `per_beat` per beat
//! (beats detected from the phase wrap), the live candle ticks with
//! beat-spiked volatility, cascades slam multi-beat crashes. NO text/
//! numbers (no glyph path in the fx stack — ticks are dash quads).
//! * `candles` (96, ≤400), `per_beat` (1), `vol` (0.9 %/step), `drift`
//!   (0), `spike` (1.2), `cascade` (0..1 chance/bar), `bar` (4),
//!   `width`/`height` (14/7), `body_w` (0.62), `ma` (12, 0 = off),
//!   `grid_x` (4), `grid_y` (7), `scan` (14 scanlines, 0 = off)
//! * bindings: `p0` = brightness, `p1` = crosshair glow, `p2` = panic red
//!   wash 0..1; hook: `fx_color` (engines_charts.rs)
//!
//! ### `engine: "screen"` — fullscreen family (no mesh)
//! input0 goes straight into the post chain; the warp kits (`Kaleido`,
//! `Mirror`, `Chroma`, `Pixelate`, `Swirl`, `Ripple`, `Glitch`,
//! `Posterize`, `RadialBlur`, `WarpTunnel`) plus `Blur`/`Glow`/
//! `TiltShift`/`Feedback` do the work.
//!
//! ## Binding expressions (per-frame music sync)
//! Most numeric animation keys and all numeric post parameters accept a
//! STRING expression evaluated every frame against the music signals
//! (`time dt beat phase bar bpm pulse energy bass mid high`; fns
//! `sin cos abs floor fract sqrt tri saw env min max pow step clamp mix`).
//! Full grammar + the standard shader signal block: `CONTRACT.md`.
//!
//! ## THE AUDIO PICTURE (live sound, sampleable from any hook)
//! Every fx shader carries one float texture rewritten each frame from the
//! SAME stream the beat-sync analysis listens to — no source picker, and
//! the tap is read-only so beat sync stays the single authority. Three
//! things are in scope in every hook of every family:
//! * `self.audio_fft(f, age)` — spectrum 0..1; `f` = log frequency 0..1
//!   (30 Hz .. 16 kHz), `age` = how far back 0..1 (0 = now, 1 ≈ 5.5 s).
//! * `self.audio_wave(t)` — waveform -1..1 across ≈1.4 s (`t` 1 = newest).
//! * `self.audio_env` — (bass, mid, high, rms), smoothed 0..1, no sample.
//!
//! `age` is a real axis: the texture keeps a spectrogram RING, so a look
//! can draw seconds of sound at once (a landscape, a tunnel whose depth is
//! time, rings that are old kicks still travelling) instead of one FFT
//! frame. THE IDLE LAW: silence reads 0 everywhere — floor every level
//! with a small figure off the beat clock or a quiet rig goes black.
//! Implementation and exact layout: `effects/audio_tex.rs`.
//!
//! ## Hosting modes
//! * **Primary**: the effect IS a channel's content — `VjFxView` in the
//!   slot, `composite: false`, host composites `output_texture()`.
//! * **Effect-pass**: the channel's main content renders to a texture and
//!   arrives as `input0`; the effect's output replaces the channel output
//!   (`image` particles and `tex_displace` heightmap are built for this).
//!   With nothing bound, a built-in ANIMATED test pattern stands in — a
//!   texture effect always renders something.
//! ---------------------------------------------------------------------------

pub mod admit;
pub mod audio_tex;
pub mod automix;
pub mod colors_used;
pub mod deck_pattern;
pub mod depth_host;
pub mod doc;
pub mod doc_edit;
pub mod engines;
pub mod karaoke_tempo;
pub mod kinetic_host;
pub mod expr;
pub mod gallery_state;
pub mod gradient_wipe;
pub mod graph_post;
pub mod prepare;
pub mod engine_kit;
pub mod palette;
pub mod palette_anim;
pub mod kit_script;
pub mod ratings;
pub mod seed;
pub mod shaders;
pub mod text_feed;
pub mod text_sources;
pub mod timeline;
pub mod time_ring;
pub mod view;
pub mod view_gizmo;
pub mod wipe_library;

pub use view::VjFxView;
use makepad_widgets::*;

/// Register the fx draw shaders + the widget. Call from the app's
/// registration chain after `makepad_widgets::script_mod`.
pub fn script_mod(vm: &mut ScriptVm) {
    // `mod.shared`: the shared Splash stdlib in scope in every document
    // (`doc.rs` `DOC_PRELUDE`); a shader hook that calls one compiles it
    // in, a document's own name wins.
    if makepad_script_compute::module::register_shared_std(vm) {
        makepad_tween_script::install_ease(vm);
    }
    makepad_render_graph::script_mod_passes(vm);
    makepad_render_lines::script_mod(vm);
    graph_post::install(vm);
    shaders::script_mod(vm);
    engine_kit::script_mod(vm);
    view::script_mod(vm);
    // The families written as Splash kits (after every base they name).
    engine_kit::register_kits(vm);
}
