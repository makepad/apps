# VJ Effects — the working contract

This file is the coordination contract for agents working on the VJ effect
renderstack in parallel. Read it top to bottom before touching anything.

**Editing documents while the VJ runs:** `apps/vj/LIVECODING.md`. Drop a
`.splash` into `local/vjfx/` (or edit one in `resources/effects/`) and the
store publishes a new revision of `vjfx/<file-stem>` without copying the
file; the grid tile, its animated thumbnail and any slot RUNNING that
document all follow within a second, and the compile verdict —
`compile ok` or the shader compiler's own error text — lands in
`local/vjfx/status/<stem>.status`. This file still owns what a document
IS; that one owns the edit → live cycle.

## THE FIRST THING TO KNOW: a document carries its own shader

**A `.splash` effect document is a complete, forkable unit. The pixel math
it runs is IN THE FILE.** Open `09_synthwave.splash` and the neon-grid
terrain shader is there, in the document, as source you can edit; change a
line and the effect looks different. That is the point of this design:
these documents are authored by AIs, and an author who can only re-tune
`amp: 0.6` can only ever produce a variation. An author who owns the
fragment code can produce a NEW LOOK.

So the law for every shipped preset (pinned by
`seed::registry_tests::every_bundled_preset_carries_its_own_shader`):

- every preset carries a `shader:` block subclassing its engine's draw
  shader, with the family's look function written out inline;
- several presets of one family each carry their own copy of the same
  default — **self-containedness beats DRY here.** Do not factor them back
  together; each file has to read as the whole effect;
- the ENGINE still holds the same code as its default, so a document that
  declares no hook (an old doc, a third-party one, a quick sketch) renders
  exactly as before. The hook is an override, never a requirement.

The engine keeps what is STRUCTURAL — geometry, motion, the camera, which
texture is sampled where, the content-coupling plumbing and the beat. The
document owns THE LOOK.

## Build state (update when it changes)

- `cargo build --release -p makepad-vj --example effect_gallery` and the
  `makepad-vj` app — GREEN, `cargo test -p makepad-vj --example
  effect_gallery` green (65 tests: expr, lsys, engines, seed/registry +
  the sibling engines' tests).
- Verified visually via the gallery + remote bridge: particles (burst /
  tunnel / vortex / rain / galaxy / image / clouds / phyllo), lsystem,
  metaballs, heightmap, ribbons (curl / lorenz / aizawa), tunnel (knot /
  lissajous, seam-free), grass, emitters (scripted fireworks), screen +
  warp/glow/feedback/tiltshift post kits; sibling engines firefly /
  harmonograph / domino verified by their builder. 72 presets shipped
  (resources/effects + MANIFEST.md), all compiled into the binary by
  `seed.rs` and seeded publish-if-absent into the local store when the VJ
  connects (`AssetKind::VjEffect`, alias `vjfx/<name>`). Known rough edges
  are tracked in the private idea ledger.

## Architecture in one paragraph

A **vj effect** is a normal makepad widget (`VjFxView`) configured by a
**splash document** (makepad-script, evaluated at LOAD time only). The
document picks one mesh-generating **engine** written in Rust, parameterises
it (including little programs: L-system rules, per-frame emitter scripts),
declares an ordered `post:` list of **render-graph kits** (Glow, Blur,
Feedback, TiltShift, the warps — the multipass graph), binds any animatable parameter to **music
signals** via compiled expression strings, and may **subclass the engine's
draw shader** to override hook functions. Engines encode everything they
know onto the **vertex stream** once; the **vertex shader** animates from
those attributes plus time/beat uniforms every frame. Per-frame CPU work is:
signal build + binding eval (nanoseconds), engine regen (no-op for static
engines), and — for the emitters engine only — a bounded splash tick.

## File map and ownership

| file | contents | parallel policy |
|---|---|---|
| `apps/vj/src/effects/mod.rs` | module root, `script_mod` registration chain, contract doc | SHARED — additive edits only (add your `script_mod` call + `pub mod` line) |
| `mesh.rs` | `FxMesh` buffer, vertex layout, rng | FROZEN — extend only with new push helpers |
| `expr.rs` | `Signals`; bindings read as Splash expressions and compiled into makepad-script-compute kernels (no VM of its own) | add signals additively |
| `doc.rs` | document evaluation, `EffectDoc`, `Reader` helpers | SHARED — engines are kits now (`engine_kit.rs`), not parse arms |
| `engine_kit.rs` + `resources/effects/kits/*.splash` | a family as a Splash kit: its base shader, kernels (`mesh`, passes, `frame`, `lines`), dials, camera, `post:`/`sims:` defaults | new families are kit files |
| `graph_post.rs` | the document's render graph (makepad-render-graph): `post:` (the graph's kits and this module's display kits, Splash templates), `sims:`, the display transform | new looks are Splash passes/kits, not Rust |
| `engines.rs` | all engines + `Engine` wrapper | SHARED today; NEW ENGINES GO IN THEIR OWN FILE (`engines_<name>.rs`) with a small arm added to the `Engine` enum/match blocks |
| `lsys.rs` | L-system compiler + turtle | owned by the core session |
| `shaders.rs` | all draw shaders + registration | SHARED — new engines add their own shader in their own file's `script_mod!` and register it from `mod.rs`; do NOT grow the existing shaders (silent shader size budget!) |
| `view.rs` | the widget: clocks, signals, passes, draw dispatch | owned by the core session; new engines need one `Engine::draw_shader` arm — keep it a 5-line diff |
| `apps/vj/resources/effects/*.splash` | THE PRESET LIBRARY | OPEN — add freely, follow the naming + doc conventions below |
| `apps/vj/examples/effect_gallery.rs` | the preview/verify rig | owned by the core session |
| `kinetic_host.rs` | `engine: "kinetic"` documents and the `input0: "text"` picture on makepad-kinetic-type-live kits (engine/resources/kits/kinetic) | owned by the kinetic-type work; looks live in the kits, not here |
| `text_feed.rs` | the named text channels + the pick policy (a pure function of the feed and the beat) | SHARED — new sources additive (`SOURCES`, `resolve_at`) |
| `text_sources.rs` | the view-filled channels: `rss` fetch + cache, `file` watch | owned by the kinetic-text work |
| `timeline.rs` | the three clocks and the deck transport's model of an effect's cycle (play, pause, reverse, rewind, modes, sweep, jog, scrub, the beat delta); pure, no `Cx` | owned by the transport work; every law has a named unit test |
| `colors_used.rs` | which of its four colours a document draws with: the measured table (`resources/effects/colors_used.txt`, written by `examples/colors_used.rs`) by the digest of the text, and for a text the table does not hold a rule from the text and its engine that errs toward used; pure, no `Cx` | the table is the tool's output, never edited by hand; `BASES` follows the base shaders (a test holds it to them) |

Registration: `effects::script_mod(vm)` (mod.rs) calls each submodule's
`script_mod`. The vj app calls it in `AppMain::script_mod` (main.rs); the
gallery example does the same. A new engine = new file + `pub mod` +
one `script_mod` call + `Engine` enum arm + doc.rs parse arm + `Engine::draw_shader`
arm.

## The effect document

A `.splash` file: makepad-script whose **last expression is one object**.
`let` bindings above it are fine. Evaluated once at load with this prelude
already in scope: `mod.std.*`, `mod.pod.*` (type names `float`, `vec2`,
`vec3`, `vec4`), `mod.math.*`, `mod.shader.*` (`instance`, `uniform`),
`draw` (= `mod.draw`, for shader subclassing), the stdlib `mod.shared.*`
and the documents' shared helpers `mod.vjlib.*` (effects/vj_lib.splash:
`hash_sin2 hash_sin1 inside_open edge_side in_triangle nonzero` ...), which
a look calls by name; a document's own function of the same name wins. A
helper several documents need goes there, not into each document.

Reading is forgiving: missing key = default, wrong type = default + warning
(surfaced in the widget status), unknown keys ignored. Colors are literals —
**always write `#x` hex** (`#x40f0ff`); rely on nothing after a bare `#`.

```text
{
    name: "Neon Growth"
    engine: "lsystem"       // REQUIRED — see the engine list
    category: "generative"  // generative | transform | hybrid — see
                            // "What an effect does to the picture"
    seed: 7                 // a kit family's kernels also take a binding
                            // here, and every kit kernel param key (count,
                            // blades, size ...) takes one too: evaluated
                            // every frame, the mesh rebuilt when a value
                            // it reads moves (a static mesh on a dial)

    // shared animation — every one of these ACCEPTS A NUMBER OR A BINDING
    // STRING (see Signals below) unless marked const. The values shown
    // are the defaults: a key left out keeps its default.
    speed: 1.0              // master time multiplier; a binding string is
                            // a RATE the view integrates (time never jumps)
    beat_pulse: 0.5         // 0..2, how hard the beat pumps scale/glow
    beat_rate: 1.0          // const: pulses per beat
    bar_beats: 4            // const: beats per bar for the `bar` signal
    sway: 0.4               // wind amplitude (mesh engines)
    sway_freq: 0.9
    twist: 0.0
    fog: 0.045
    glow: 1.0
    grow: "loop"            // off | loop | pingpong (u_growth sweep)
    grow_beats: 8           // const
    loop_secs: 6.0          // const: THE CYCLE, the period in document seconds
                            // (1..20) of the document's main loop, the one
                            // the deck transport drives; absent = no cycle
                            // and no transport (see "THE THREE CLOCKS")
    p0: "0.5 + 0.5*env(phase)"          // free params -> self.user in shaders; a
                                        // constant or a binding (untouched: the dial's default)

    // SELF-DESCRIBING DIALS: name the levers that mean something to THIS
    // effect, so a host can label real knobs ("SYNC", "DRIVE") instead of
    // dead "P1/P2" dials. A document or kit declares FOUR TO TEN, a
    // kinetic kit (and a document on its engine) FOUR TO SIXTEEN (doc.rs
    // `MIN_DIALS`, `MAX_DIALS`, `KIT_MAX_DIALS`; the readers drop the rest, and seed.rs
    // holds every bundled effect and kit to it, its pending lists naming
    // the ones not yet authored). Each binds one of `p0`..`p2`,
    // `p4`..`p16`, NEVER `p3`: p3 is the HOST'S LEVER (doc.rs
    // `HOST_LEVER`): the transition slot drives it with
    // triangle(program_mix), a layer with its opacity, an adjustment with
    // its amount, so bind transition intensity to p3 and declare no dial
    // on it (`bind: "p3"` is skipped with a warning). LIST ORDER IS THE
    // KNOB ORDER: the VJ card shows SPD and the first three of the list,
    // whatever slots they bind (view.rs `set_card_dials`; three fixed
    // knobs, so MIDI mappings survive effect swaps), so the three
    // strongest levers come first; a card knob past the list does
    // nothing. Shaders read p0..p3 as `self.user`, p4..p7 as
    // `self.user_b` and p8..p11 as `self.user_c`.
    // `default` is the knob's resting position, and the param's value
    // while the knob is untouched — an untouched knob never overrides a
    // doc's own binding. (A short form also reads: an entry without
    // `bind` drives the param of its place, skipping p3, so places 0, 1,
    // 2, 3 drive p0, p1, p2, p4, and `"NAME"` alone rests at 0.5; prefer
    // `bind`, which survives reordering.) A doc with no block inherits
    // its ENGINE's default set (doc.rs `engine_default_dials`; empty for
    // engines whose stock shader reads no user params). AI-generated
    // effects should always declare their dials.
    dials: [
        {name: "SWEEP", bind: "p0", default: 0.5},
        {name: "DRIVE", bind: "p1", default: 0.3},
        {name: "GRAIN", bind: "p2", default: 0.5},
        {name: "HUE", bind: "p4", default: 0.0}
    ]

    // palette
    color_bg: #x05060f   color_a: #x40f0ff
    color_b: #xff40a0    color_c: #xffffff

    // camera (auto-framed when omitted; tunnel flies its own path)
    cam_dist: 8.0  cam_height: 2.5  cam_orbit: 0.12  cam_fov: 50.0
    // each camera key also takes a binding string (a bound cam_orbit is a
    // RATE, integrated); cam_cut: "<binding>" re-seeds the orbit angle on
    // each rising edge above 0.5 (a phrase cut)

    // texture input 0 — the "extra slot". In the VJ's effect-pass mode the
    // channel's main content lands here; when nothing is bound the runtime
    // substitutes a built-in ANIMATED test pattern, so every texture effect
    // always renders something. "test" documents the intent.
    input0: "test"

    // ordered post kits, max 4 for a live unit (numeric params are
    // bindable). Glow `gate: 1` thresholds luma, soft over 0.35:
    post: [
        Glow{gate: 1 threshold: 0.5 strength: 0.35 radius: 0.75},
        Feedback{amount: "0.7 + pulse * 0.25" zoom: 1.012
         rotate: 0.004 dim: 0.97},
        TiltShift{focus: 0.55 width: 0.22 levels: 3},
        Kaleido{p1: 0.7 p2: "0.2 + pulse"},
        // two warps for ANY engine (they move the finished picture):
        // Shake (p1 shake amount, p2 zoom punch; bind to a beat
        // envelope) and Strobe (p1 flash toward white through the
        // picture's own colour, p2 negative-image mix).
        Shake{p1: "env(phase) * kick" p2: "drop"},
        // FRAME LATCH. Grabs the incoming frame every `beats` (0 = never on
        // the clock) and on the RISING EDGE of `trigger` above 0.5, then
        // shows it back over the live frame at `mix`. `bands` > 1 indexes
        // the hold by position — band n releases to live when the beat
        // phase passes n/bands — which is a scanline (`axis: "h"`) or strip
        // (`axis: "v"`) delay off ONE stored frame; `stagger` 0 releases in
        // order, 1 in hashed order.
        Hold{beats: 2 trigger: "step(0.55, p1)" mix: 1.0
         bands: 1 stagger: 0.0 axis: "h"}
    ]

    // THE LOOK — a SUBCLASS of the engine's draw shader (never a plain
    // object — that would replace the whole shader def and is rejected).
    // Every shipped preset carries this block; see "The shader hooks"
    // below for the family's signature and inputs:
    shader: draw.DrawVjFxMesh {
        fx_color: fn(t: float, attr: vec4, normal: vec3, wpos: vec3) -> vec4 {
            return vec4(fract(t * 3.0), 0.5, 1.0 - t, 1.0)
        }
    }

    // per-frame tick (emitters engine only; bounded — see below):
    frame: fn(fx) { ... return [ {spawn objects} ] }
}
```

### Signals and binding expressions

Any animatable parameter (and every post kit number) may be a
STRING: a tiny expression compiled once at load, evaluated per frame.

Signals: `time dt beat phase bar bpm pulse energy bass mid high`
(`beat` = continuous beat position; `phase` = 0..1 at `beat_rate`; `bar` =
0..1 over `bar_beats`; `pulse` = beat envelope `exp(-5 phase)`; audio ones
are 0 until the host feeds `set_signals`), and `p0` .. `p11` — the
RESOLVED user params for this frame (a touched host dial wins, else the
doc's own `p0:` binding; `p3` is the host's lever), so ANY binding can
route a dial:
`sway: "0.8 * (0.25 + 1.5*p0)"`. A p-param's OWN binding sees the other
p's as 0 — no cycles by construction. This is THE dial-routing idiom:
pick the expression so the dial's declared `default` reproduces the
stock value exactly (mid-knob multipliers like `(0.2 + 1.6*pN)` = 1.0
at pN 0.5); the param rests at that default (a `pN:` constant may
restate it). The
emitters `frame:` tick sees the same values as `fx.p0..fx.p11`.
Constants `pi`, `tau`.
Functions: `sin cos abs floor fract sqrt tri saw env` (1-arg),
`min max pow step` (2), `clamp mix` (3). Grammar: `+ - * /`, unary `-`,
parentheses. Examples: `"0.3 + 0.5*env(phase)"`, `"sin(bar*tau)*0.02"`,
`"mix(0.2, 1.0, energy)"`.

### The standard shader signal block

EVERY fx draw shader carries these instance fields — hook code and
subclasses can always read them, no ceremony:

- `self.time_beat` = (time, beat, phase, pulse)
- `self.sig` = (bar, bpm, energy, dt)
- `self.user` = (p0, p1, p2, p3) — the document's bound user params
  (`self.user.w`, p3, is the host's lever)
- `self.user_b` = (p4, p5, p6, p7)
- `self.user_c` = (p8, p9, p10, p11)
- `self.anim` = (sway, sway_freq, growth, twist)
- `self.shape`, `self.flow` — engine-specific (see engines.rs)
- `self.col_a/col_b/col_c/col_bg`, `self.fog` = (density, glow, CONTENT
  MIX, 0)

### THE AUDIO — the live show's sound, sampleable

Every fx draw shader ALSO carries the audio picture: one float texture
rewritten every frame from exactly the stream the beat-sync analysis is
listening to (`effects/audio_tex.rs` owns it, and the tap is read-only —
beat sync stays the single authority over its ring). There is no source
picker: whatever beat sync hears, a look sees.

Two helpers, in scope in every hook of every family:

- **`self.audio_fft(f, age) -> float`** — spectrum magnitude 0..1. `f` is
  log frequency 0..1 (0 = 30 Hz, 1 = 16 kHz); `age` is how far back in
  time 0..1 (0 = now, 1 ≈ 5.5 s ago). 0 = −72 dBFS, 1 = 0 dBFS.
- **`self.audio_wave(t) -> float`** — the waveform, −1..1. `t` runs 0..1
  across the stored window (≈1.4 s); 1 is the newest sample.
- **`self.audio_env`** = (bass, mid, high, rms), already smoothed 0..1 —
  a level with no texture read at all.
- **`self.audio_wave2(t) -> vec2`** — the stereo pair (L, R) at `t`, from
  a SIDE ring beside the waveform ring. A mono source reads side 0, so
  L = R = the waveform; `self.audio_drive.w` is 1 while a stereo source
  feeds `AudioTexBus::pump_stereo`.

And the HIT SIGNALS (audio_tex.rs `FrameUniforms`, bound on every family
including the sim update passes; an undeclared name is a silent no-op):

- **`self.audio_hit`** = (kick, snare, hat, loud): per-band spectral-flux
  onsets 0..1 (auto-gained, so a real kick reads ~1 on a mastered track)
  and loudness against its recent maximum.
- **`self.audio_drive`** = (travel, hitpulse, lift, stereo 0/1).
- **`self.audio_norm`** = (bass, mid, high, rms) auto-gained against their
  own recent floor and ceiling — the raw levels barely move on mastered
  music, these swing 0..1.
- **`self.audio_form`** = (drop, section, 0, 0): song form.
- **`self.view_size`** = (aspect w/h, width px, height px, 1/aspect) of the
  pass being drawn — the real frame shape.
- **`self.cycle`** = THE CYCLE (phase 0..1, seconds into it, the period,
  the direction +1 or -1); (0, 0, 0, 1) for a document without
  `loop_secs` (see "THE THREE CLOCKS").

The binding language reads the same facts as signals: `kick snare hat
loud lift travel hitpulse bassn midn highn energyn drop section`, and the
cycle as `cycle` (its phase) and `cycle_secs` (expr.rs).

The texture is a pair of RINGS (256 log bins × 256 spectrum rows + 64
waveform rows, one row of each per ~21 ms hop), and the helpers do the
unwrap from the write cursors for you. **Sample it through the helpers**;
the raw uniforms (`audio_dim`, `audio_meta`, `audio_tex`) exist so an
exotic look can, but a hand-rolled ring read is a bug waiting to happen.

Because `age` is an axis, a look can draw the last several seconds of
sound at once — a spectrogram landscape, a tunnel whose depth is time,
rings that are old kicks still travelling (see 264_spectrum_sea,
263_waveform_tunnel, 265_level_pulse_rings). That is the whole point of
keeping history rather than one FFT frame.

**THE IDLE LAW.** With nothing playing every helper reads 0 — and that is
also what an unbound texture slot reads, so a look can never tell "no
analysis" from "silence", and neither can go to a false full scale. A
preset that draws the reading raw would therefore go BLACK on a silent
rig, which is dead air. Every shipped visualiser floors its level with a
small figure off the free-running beat clock: loud audio always wins,
silence still performs.

### The shared stdlib (in scope in every document and hook)

`mod.shared` (the text kernels import as `std.shared`, from
`makepad_script_compute::module::SHARED_STD`): `knob(x)` (the mid-knob
multiplier `0.2 + 1.6·clamp(x)`), `rot2(p, a)`, `luma(rgb)`, `inside(uv)`,
`wrap(x, n)`, `palette(t, a, b, c, d)`, `hsv2rgb(c)`, `sd_circle sd_box
sd_round_box sd_segment sd_ring`, `aa_step aa_fill isoline` (screen-space
antialiasing), `bayer4(p)`, and Motion's eases `ease_{in,out}_{quad,cubic,expo}`,
`ease_in_out_{cubic,expo}`. A hook that calls one compiles it in; a
document's own function of the same name wins.

### The engine surface: HDR, post, sims, lines

Effects render on the shared engine (KERNELS.md §8.6):

- **HDR frame.** The scene pass is RGBA16F and display-referred: a look's
  0..1 colours show as authored, and what it makes brighter than 1 is kept
  (an emissive over 1 glows). `tone:` picks the display transform
  (`@shoulder` default: identity to 1, a hue-kept roll to white above;
  `@clamp @reinhard @aces @agx @filmic`), `exposure:` scales first.
- **`post: [...]`** — the render graph's kits by their Scene3D names
  (`Glow Halation Aberration Grain Vignette FramePost Lut DepthOfField
  Outline`) and raw `Pass{at reads slots scale size format uniforms helpers
  pixel history}`. A pass's shader is Splash code, never a string:
  `pixel: fn() -> vec4 { return self.color.sample(self.uv()) * self.k }`,
  and `helpers:` an object of functions it calls as `self.<name>(..)`
  (`helpers: {wave: fn(x: float) -> float { ... }}`, or one shared object,
  or one derived from it: `helpers: shared{mine: fn..}`). The functions are
  compiled from their text: what they use comes through `self` (the
  `reads` slots, `uniforms`, helpers, the pass block `uv() texel() size()
  aspect() time() ...`), never a script variable around them. A kit
  composes by passing functions as values: a template takes a pixel
  function as an argument, or places a document's hook functions among a
  pass's helpers. A kit object's `post:` applies when a document has no
  `post:`. Feedback and Hold are history passes (realtime only; locked time
  refuses them).
- **Uniform values** — a number, a colour, a binding string, `{value: x
  mul: k}`, a list of 2..4 of those (one vector), host values `@col_bg
  @col_a @col_b @col_c @seed` and `@pointer` (the hover over the view as
  (x, y, dx, dy) in the uv the draw reads, zeros without one, x above 0
  while there is one; a host feeds it with `VjFxView::set_pointer`, once a
  frame step), and events `{rise: x}` / `{steps: x scale: s}` (1 on the
  frame it happens). A binding may also be a Splash
  function whose parameters name the signals it reads: `fn(beat) {
  return floor(beat) }`; a parameter that is no signal takes its value
  from beside it, `{bind: fn(beat, seed) {..} seed: 7}`. Its body is the
  kernel language (`fract(x)` is `x - floor(x)`; the string form's
  sign-keeping `fract` is `x - trunc(x)`), compiled from its text: nothing
  around it is visible. `{value: x min: lo max: hi}` holds a value within
  bounds. Kits compose bindings this way, never by joining text.
- **`sims: [...]`** (kit, possibly `fn(doc)`, and document) — `@pre` passes:
  named state before the scene, `history: true` to keep it, `size:
  vec2(w, h)`, `format: @rgba32f`; a kit binds a state into its draw with
  `bind: {slot: "name"}`. The GPU sim kits take the document's step as
  functions: `update: draw.DrawVjFxSimSwarm { force: fn(p: vec3, v: vec3,
  id: float) -> vec3 {..} pixel: fn() {..} }` (simswarm) and `update:
  draw.DrawVjFxFluidAdvect {..}` / `dye_update: draw.DrawVjFxFluidDye {
  source: fn(uv: vec2, prev: vec4) -> vec4 {..} }` (fluid). Those names are
  the kits' default hook objects (`mod.vjsimswarm.hooks`,
  `mod.vjfluid.flow_hooks` / `dye_hooks`): a function of the same name
  replaces the default, a new one is added, and `pixel` (optional)
  replaces the pass's step. The kit hands the object to the pass as its
  `helpers` and its `pixel`, so every hook may call every other as
  `self.<name>(..)`. The audio uniforms (`audio_env audio_hit audio_drive
  audio_norm audio_form cycle`) and the level helpers `audio_fft` /
  `audio_wave` are bound on every sim pass.
- **Kit `lines:`** — hairlines (makepad-render-lines) over the mesh,
  `LineSegment` records from a kernel, `line_style:` for blend and width.
- **Bindings** are Splash expressions compiled into kernels; the kernel's
  maths (`smoothstep`, `atan2`, ...) are allowed beside the old functions.
- **Audio** comes from makepad-audio-reactive (the same uniforms and
  helpers as below), and every view reserves its targets in the platform's
  device-wide GPU ledger.
- **`time_ring: <seconds>`** (a `screen` document; 0.5..4, time_ring.rs) —
  the view keeps input 0's past: a tile of the picture every 1/30 s of
  REAL time (SPD never changes the reach), at the picture's size up to
  640x360 a tile, in one texture. The document's shader subclasses
  `draw.DrawVjFxScreenRing` and calls `self.ring_back(uv, secs)`: the
  picture `secs` seconds ago, blended between the two recorded frames
  around that moment, the live picture at 0 and until a frame is held,
  held at the oldest frame. Charged in frames of the picture (120 at
  640x360, 30 at 1280x720), 16 frames in a thumbnail, refused by edits.
  The slit-scan family 720-723 is built on it.
- **`wipe: "<name>"`** (any document; wipe_library.rs) — a gradient wipe
  from the lab, by its name in the wipes folder (`stage-product/wipes` in
  the Makepad home, or `VJFX_WIPES`): a 16-bit PNG whose map says where a
  picture changes first. `self.wipe_at(uv)` on `draw.DrawVjFxScreenRing`
  is that map at uv, 0 (reached first) .. 1 (last), stretched over the
  frame and read at its full 16 bits; with no wipe (no `wipe:`, an empty
  name, or a name the folder lacks) it is `uv.y` (top to bottom), and
  `self.wipe_info.x` is 1 when one is bound, else 0. On a screen
  document `wipe_at` lives on the ring class, so a document that only
  reads a wipe still carries `time_ring:` or the parser warns. A two-deck
  transition reads one through `draw.DrawVjFxDuoWipe` (the transition
  kit's subclass of `DrawVjFxDuo`, with the same `wipe_at`), so no other
  transition carries the slot. The host may show another wipe over the
  document's: by name (`VjFxView::set_wipe`), or a wipe it decoded from
  any folder (`VjFxView::set_wipe_image`, over the name; a Stage deck's
  wipe row shows for an effect on the deck with a `wipe:` line and gives
  it this way, while a transition runs on the crossfade, not on a deck,
  and takes the wipe its own line names). The `wipe:` line, an empty
  name too, is how a document says it reads a wipe (as `wipe_input: 1`
  does on the grid kit): the host's image reaches a draw only then or on
  a `grid` draw, so a time ring without the line (720-722) never takes
  it. 723 Time Wipe makes it the time: in the plain case the wipe alone,
  `ring_back(uv, wipe_at(uv) * depth)`, and it also shifts, bands and
  flips it. 645 Distortion pushes its decks along it in place of its
  drawn pattern, and draws the pattern as before without one.

### The shader hooks — one look function per family

Every family exposes a named entry point the document replaces. The style
is the same everywhere: **`fx_color(t, attr, …) -> vec4`**, where `t` is
the family's primary look parameter and `attr` its raw vertex channels
(the per-engine table further down says what each channel holds). The
remaining arguments come in two shapes, decided by where the family's
content coupling lives:

- **`(normal: vec3, wpos: vec3)`** — the engine folds the content sample
  in AROUND the hook (a different shader stage, or a structural backdrop).
  Return whatever you like: the coupling keeps working.
- **`(content: vec4, cmix: float)`** — the classic look and the content
  sample compose in the SAME expression, so both live in the hook.
  `content` is the input0 texel the engine sampled for this fragment,
  `cmix` the pre-gated strength (`self.fog.z`, **0 whenever no real
  channel video is bound** — see Content coupling below). A rewritten look
  that ignores `cmix` simply has no coupling; it can never leak the
  fallback pattern, because the host gates the strength, not the hook.

| family (engine keys) | shader type | hooks — stage, signature |
|---|---|---|
| lsystem, grass, metaballs | `DrawVjFxMesh` | vertex: `fx_displace(pos, normal, attr) -> vec3`, `fx_color(t = arc/height 0..1, attr, normal, wpos)` |
| …with `wind_field:` | `DrawVjFxMeshField` | same two, same meaning (the wind comes from a sim field instead of the analytic sway) |
| heightmap | `DrawVjFxTerrain` | pixel: `fx_color(t = height 0..1, attr = (slope shade, grid line, grid uv.x, grid uv.y), content = drape texel, cmix)` |
| ribbons | `DrawVjFxRibbon` | vertex: `fx_color(t = trail age 0..1, attr, normal = tangent, wpos)` |
| tunnel | `DrawVjFxTunnel` | vertex: `fx_color(t = along the bore 0..1, attr, normal = inward, wpos, content = the wall texel at this vertex, cmix)`; pixel: `fx_wall(uv = the wall uv, content, cmix, ring = this fragment's beat-ring intensity) -> vec3` — THE DRAPE. At `content: 1` the engine mixes the wall entirely to what `fx_wall` returns, so that hook owns every wall pixel; its default is the stock papered bore |
| particles | `DrawVjFxParticles` | vertex: `fx_center(mode, id, dir, t01, cyc, r0, r1) -> vec3` (the MOTION program), `fx_color(t = life 0..1, attr, dir, wpos)`; pixel: `fx_sprite(uv, tint)` |
| depthcloud | `DrawVjFxDepthCloud` | pixel: `fx_color(t = depth 0..1 (0 the nearest), attr = (u, v, depth, point id), content = input0 under this bit of the point, cmix)`, `fx_sprite(uv = the sprite, y up; tint) -> vec4` (opaque: w below 0.5 is cut away; the line styles draw no sprite, the ribbon is the line). The mesh is the view's depth host's static grid (depth_host.rs), not a kernel's; the vertex shader reads each point's depth from `depth_tex` (the host's one-channel map) at (u, v) with `sample_nearest(uv, 0.0)`; STYLE (`ext.w`: 0 points, 1 rows, 2 columns, 3 grid) turns each quad into a ribbon joining two neighbouring points |
| emitters | `DrawVjFxEmitter` | vertex: `fx_color(t = life 0..1, attr = (id, seconds alive, ignition rnd, spread rnd), content, cmix)`; pixel: `fx_sprite(uv, tint)` |
| firefly | `DrawVjFxFirefly` | vertex: `fx_color(t, attr, content, cmix)` — ONE hook for both kinds, `attr.y < 1.5` a grass blade (t = along), `>= 2` a fly (t = blink brightness); pixel: `fx_sprite(uv, tint)` |
| harmonograph | `DrawVjFxHarmono` | vertex: `fx_color(t = curve position 0..1, attr, normal, wpos)` |
| domino | `DrawVjFxDomino` | vertex: `fx_color(t = topple ease 0..1, attr, normal, wpos)` |
| forge | `DrawVjFxForge` | vertex: `fx_color(t = flight heat 0..1, attr, normal, wpos)` |
| copperbars | `DrawVjFxCopper` | pixel: `fx_color(t = bar gradient axis 0..1, attr, normal, wpos)` |
| tiles | `DrawVjFxTiles` | pixel: `fx_color(t = mode highlight drive, attr = (tile shade, edge 0..1, stagger rnd, tumble rnd), content = this tile's texel, cmix)`; vertex: `fx_tile(id, grid = this tile's (gx, gy), uv_window = (u0, v0, u1, v1), t = doc time) -> (dx, dy, dz, scale)` and `fx_tile_spin(same args) -> (axis.xyz, angle)` — the per-tile MOTION, applied on top of the mode's own (so `mode: "hook"`, which moves nothing, hands the whole choreography to the document). Both may read input0 with `sample_nearest(uv, 0.0)` — the vertex-legal sampler — which is how a doc lights its own relief |
| tiles | `DrawVjFxTiles` | pixel: `fx_color(t = mode highlight drive, attr = (tile shade, edge 0..1, stagger rnd, tumble rnd), content = this tile's texel, cmix)` |
| videomesh | `DrawVjFxVideomesh` | vertex: `fx_place(id, hash, t) -> vec4` (instance position + w = spin angle), `fx_axis(id, hash) -> vec3` (spin axis), `fx_scale(id, hash, t) -> float`, `fx_size(id, hash, t) -> vec2` (stretch the instance's LOCAL x and y, after the warp and before `fx_scale`; the normal follows; default (1, 1), the shape as built), `fx_warp(pos, normal, uv, t) -> vec3` (bend the LOCAL vertex before scale/spin/place — a twist, a wave, a crumple; the engine re-derives the normal by finite differences, so the warp must be smooth in `pos`: a per-vertex hash must be interpolated over pos, see 389; the box bends only with `detail` > 1, the grid with its `detail`/4 lattice, the knot and spiral with their `detail` rings); pixel: `fx_color(t = light drive, attr = (instance hash, face id, edge 0..1, instance id), content = input0 at the surface uv, cmix)`, `fx_backdrop(uv, t = crossfader) -> vec4` (the optional full-frame quad, `backdrop: 1`). `self.deck_a(uv)` / `self.deck_b(uv)` sample tex0/tex1 (pixel stage) — a `decks: 2` doc is a two-deck transition, p3 = the crossfader |
| flock | `DrawVjFxFlock` | vertex: `fx_color(t = speed 0..1, attr, normal = banked up, wpos)` |
| mountainjet | `DrawVjFxJet` | pixel: `fx_color(t = element look parameter, attr = (class 0 land / 1 jet / 2 burner, same parameter, secondary, distance), content = drape texel, cmix)`, plus the hull-only `fx_jet_color(shade, part, edge)` |
| city | `DrawVjFxCity` | vertex: `fx_color(t = height 0..1, attr = (class, id, hash, height/phase), normal, wpos)` |
| pipes | `DrawVjFxPipes` | vertex: `fx_color(t = birth order 0..1, attr, normal, wpos)` |
| stockcharts | `DrawVjFxCharts` | vertex: `fx_color(t = candle age 0..1, attr = (element class 0..6, age, up/down, move size), normal, wpos)` |
| simswarm | `DrawVjFxSimSwarmDraw` | vertex: `fx_color(t = age 0..1, attr = (id, speed, rnd, state age), normal, wpos)`; pixel: `fx_sprite(uv, tint)` |
| fluid | `DrawVjFxFluidView` | pixel: `fx_shade(uv, dye, flow, base) -> vec4` — the ink over the (optionally warped) base |
| spectrum | `DrawVjFxSpectrum` | vertex: `fx_level(f, v) -> float` (reshape a raw 0..1 level); pixel: `fx_color(t = level at this height, attr = (bar position 0..1, part 0 bar / 1 cap / 2 wave, frequency 0..1, the bar's level), normal, wpos) -> vec4`. Front-on camera with a slow sway unless the doc sets another `cam_orbit` |
| scope | `DrawVjFxScope` | pixel: `fx_color(t, attr, normal, wpos) -> vec4` over the beam (see engines_scope.rs for t/attr). Modes `xy` / `polar` / `line` / `stereo`, `mode_b` the `p4` morph target (MORPH, `self.user_b.x`) |
| spectrogram | `DrawVjFxSpectrogram` | pixel: `fx_color(t = level 0..1, attr = (frequency 0..1, age 0..1, ridge 0..1, level), normal, wpos) -> vec4`. Styles `surface` / `lines` |
| lasers | `DrawVjFxLasers` | pixel: `fx_color(t = beam intensity 0..1, attr = (head 0..1, beam 0..1, part 0 beam / 1 flare, along 0..1), normal, wpos) -> vec4`; vertex: `fx_aim(h, b, t) -> vec4` (the document's own aim program: yaw, pitch, intensity, weight) |
| raymarch | `DrawVjFxRaymarch` | pixel: `scene_sdf(p) -> vec2` (THE scene — distance + material), `fx_palette(t) -> vec3` |
| transition | `DrawVjFxDuo` | pixel: `trans(uv, t) -> vec4` — the whole two-deck fragment |
| screen | `DrawVjFxScreen` | pixel: `fx_color(uv, content = input0 at uv, cmix) -> vec4` — THE WHOLE FRAME. OPT-IN: a screen doc with no `shader:` block keeps the classic path (input0 straight into the stage chain, no scene pass at all), because routing it through a blit would resample the input before the chain saw it. Declare the block and the pass runs — the cheapest way there is to author an effect from nothing (113_scan_sermon) |
| grid | `DrawVjFxGrid` | pixel: `fx_color(uv, content, cmix) -> vec4` — THE WHOLE FRAME, as the screen kit's, plus `self.tex_state` (the kit's 64 x 64 history pass: the cell with index (i, j), the grid centred on the frame, is texel (i + 32, j + 32); x and y are its push in frame heights), `self.wipe_tex` (a gradient wipe, gradient_wipe.rs: the texel's four channels are the map's high byte, its low byte, the motion right, the motion up) and `self.mirror(uv)` (mirror tiling). The pass reads `@pointer` (the hover, or a virtual mouse gliding on the beat when there is none) and writes the trail while DRIVE is MOUSE. A document on it that takes a wipe declares `wipe_input: 1`, and a console then shows its wipe row. |

Rules that hold for every hook:

- **A hook binds to ONE stage.** A fn the vertex path calls cannot also be
  called from `pixel` — the generated Metal signature mismatches and the
  whole shader dies. The table says which stage each hook runs in; write
  code for that stage.
- Hooks are methods: `self.time_beat`, `self.sig`, `self.user`,
  `self.user_b`, `self.user_c`, `self.anim`, `self.shape`, `self.flow`,
  `self.col_a/b/c/bg`, `self.fog` and the family's varyings (`self.v_*`)
  are all in scope, as are the shader's own helpers (`self.hash1`,
  `self.vnoise`, …).
- The block SUBCLASSES the engine's draw shader: `shader: draw.DrawVjFxMesh
  { … }`, or just `shader: { … }`, which the reader derives from the
  engine's own base (`Engine::draw_shader`); the two are the same
  object.
- Every distinct document body evaluates in its own content-addressed
  module, so 119 documents with 119 inline shaders is 119 shader modules
  compiled lazily on first draw — that is the design, not a leak. Measured
  cost of the whole migration: document load 0.42 → 0.83 ms each; a full
  load-and-render walk of the 119-document library 239 s → 241 s (+0.9%).

### Authoring a whole effect as pure document

The shortest path to a NEW look is: pick the family whose geometry and
motion you want, copy the preset closest to it, and rewrite its `fx_color`.
Nothing else is required — no Rust, no rebuild.

```text
// SONAR RINGS — a terrain flythrough that stops being neon-synthwave and
// becomes a depth sounder: concentric rings sweeping out of the horizon.
{
    name: "Sonar Rings"
    engine: "heightmap"          // geometry + motion come from the engine
    seed: 3
    size: 60.0  cells: 120  amp: 3.2  scroll: 2.4  ridged: 0.2
    beat_pulse: 0.4  fog: 0.045
    color_bg: #x00120e  color_a: #x0affc0  color_b: #x006a5a
    color_c: #xd8fff4
    dials: [{name: "SWEEP", bind: "p0", default: 0.5}]
    post: [Glow{gate: 1 threshold: 0.4 strength: 0.325 radius: 0.75}]

    shader: draw.DrawVjFxTerrain {
        // t = height 0..1, attr = (slope shade, grid line, uv.x, uv.y),
        // content = the input0 texel on the land, cmix = its strength.
        fx_color: fn(t: float, attr: vec4, content: vec4, cmix: float) -> vec4 {
            // Range rings: distance from the sounder, swept by the beat.
            let d = length(vec2(attr.z - 0.5, attr.w - 0.5)) * 2.0
            let ring = fract(d * 9.0 - self.time_beat.y * 0.5)
            let edge = pow(1.0 - min(ring, 1.0 - ring) * 2.0, 12.0)
            // The land itself is a dark wash; the rings carry the picture.
            let bed = self.col_b.xyz * (0.10 + 0.35 * attr.x) * (0.4 + t)
            let lit = self.col_a.xyz * edge * (1.0 + self.time_beat.w * 1.4)
                + self.col_c.xyz * edge * t * 0.5
            // Content: the clip washes the bed, the rings stay the effect.
            let paint = bed.mix(content.xyz * (0.3 + 0.7 * attr.x), clamp(cmix * 1.2, 0.0, 1.0))
            return vec4(paint + lit, 1.0)
        }
    }
}
```

Drop that in `apps/vj/resources/effects/`, register it in `seed.rs`, and
`VJFX_DOC=<name> ./target/release/examples/effect_gallery` shows it. The
same file is what the store publishes and what the next author forks.

### Verifying a look change (the capture instrument)

The gallery renders deterministically on demand, which is how the shader
migration proved it changed no pixel:

- `VJFX_CAPTURE=<frames>` (or `<frames>@<dt>`) — after each document load
  the widget advances by a FIXED step for exactly that many frames, resets
  the beat with the document, then freezes. Whatever is on screen is a
  pure function of the document.
- `VJFX_SWEEP=<dir>` — walk every document, write one PNG each, quit.
  Existing PNGs are skipped, so an interrupted sweep resumes.
- `VJFX_ONLY=a,b,c` — restrict the sweep to matching document names.
- `VJFX_DIR=<dir>` — read documents from somewhere else (how one binary
  timed the pre- and post-migration document sets).
- `VJFX_INPUT=<image>` — bind real content on input 0; the coupling
  verify lever. Grab standalone AND with content.

The sweep runs on the native HAL GPU, ~4 minutes for the whole library.
Use `MAKEPAD_HIDE_WINDOWS=1` for hidden offscreen windows; leave
`MAKEPAD_HAL_BACKEND` unset or select a real GPU backend. Headless does not
rasterize and cannot provide pixel evidence. The run self-terminates when the sweep
finishes; if you drive an instance by hand, `gq` it when you are done —
never leave a window on the user's screen.

Two sweeps of two builds compare pixel for pixel. The floor is ±1 LSB:
feedback stages accumulate in float and a run can differ from itself by
one unit in the last place.

A document's frame used to depend on which document was shown BEFORE it:
`PostChain::configure` re-allocates its stage textures out of the platform
texture pool and cannot clear them, so the first frames of a `feedback`
chain re-projected the outgoing document's picture. Fixed by the COLD-START
LAW (post.rs): a stage that samples its own texture across frames carries a
`ColdStart`, and while it is cold it does not read that texture at all —
feedback binds the live frame in its place with the trail amount forced to
zero, `hold` takes a fresh grab first. `ColdStart::new` is the only
constructor and it starts cold, so a stage added later cannot forget.
**Any new self-sampling stage must take one.**

Measured with `VJFX_CAPTURE=1` (the grab IS the first frame after the load,
where the leak used to live), each document run twice with a DIFFERENT
document ahead of it: `47_hyperdrive` (no self-sampling stage; retired
from the bundle 2026-09-24) and
`222_freeze` (the `hold` stage, whose frame at `mix: 1` is nothing but the
latched texture — so a leak would be the whole picture) both come back
BIT-IDENTICAL. Repeating a run is bit-identical too, so the harness itself
is deterministic.

What is still order-sensitive at a ONE-frame capture is trail depth, not
content: a frozen frame can be re-drawn a varying number of times before the
grab, and each redraw is another feedback iteration (or another
latch-versus-live blend). The diffs are the document's own structure at a
different trail depth — no trace of the previous document's picture. This is
the same float-accumulation caveat as above; take parity grabs at the normal
budget.

### What an effect does to the picture (`category:`)

Every effect that is not a transition says which of two jobs it does, and
the VJ files it by that: the explorer's GENERATIVE and TRANSFORM chips, and
where a click on its tile sends it.

- **`"generative"`** — it MAKES its own moving picture out of time, the
  beat and the sound (fireworks, plants, cities, spectrum bars). A click
  cues it onto the standby deck as that deck's picture, the way a clip is
  cued.
- **`"transform"`** — it works ON a picture that is already there: it reads
  `input0` and the picture stays recognizable (warps, mirrors, colour and
  time looks, the picture cut into tiles or hung on shapes). A click loads
  it into the standby deck's effect slot, over whatever that deck plays —
  a clip, or a generative.
- **`"hybrid"`** — it reads `input0` but leaves the picture barely
  recognizable (the picture broken into particles, its brightness raised
  into terrain). Not a third job: a holding state for an effect nobody has
  filed yet. It lists under both chips, and a click goes where the chip it
  was clicked under sends it. The operator decides these; do not invent new
  hybrids to avoid deciding.

The rule of thumb: an effect that needs an input picture to mean anything
is a transform. Every content-coupled generative engine ALSO takes the
video into its look when it runs in a slot (next section) — that does not
make it a transform.

A document without the key is filed by its engine: `screen`, `tiles` and
`videomesh` are transforms, every other engine is generative, and no engine
makes a hybrid. **Every bundled preset declares the key anyway**
(`seed::registry_tests::every_bundled_effect_declares_its_category`), so a
forked file keeps its chip — which matters most for the audio visualizers,
generative documents on the `screen` engine. A transition declares no
category: it has its own lane.

The reader is `makepad_asset_store::effect_doc` (a line scanner, like the
transition flag): the seed pass and the observer tag the catalog row
`generative`, `transform`, or `hybrid` + both, and change the line and the
next start (or the observer, for a livecoded file) re-files the effect.

### Content coupling (every engine PLAYS the video, it does not tint with it)

When a real channel video is bound to input 0 (the VJ's effect-pass
mode), EVERY engine family folds it into its look. **THE BAR: at the
default strength a viewer must INSTANTLY SEE THE VIDEO PLAYING in the
effect — a picture, not a tint.** Judge it at arm's length on a
with-content grab; "the palette shifted" is a fail. The effect's
identity stays primary (its geometry, motion and beat still own the
frame), but the clip has to be legible in it. The shared plumbing
(pinned names):

- Doc key **`content`** (animatable, 0..1, default 0.75): the coupling
  strength. It reaches every fx shader as **`self.fog.z`**, PRE-GATED by
  the host to 0.0 whenever input0 holds no real content — the animated
  fallback pattern and `field:` inputs gate it off, so a coupling can
  never leak the test pattern and `fog.z == 0` is BY LAW exactly the
  classic standalone look. Mix your classic term toward your content term
  by `self.fog.z`; tune so 0.75 reads plainly and 1.0 is video-dominant.
  (The first pass shipped 0.5 with ~0.35-0.65 family gains and was
  rejected live as "I can barely make out the video".)
- Uniform **`has_content: uniform(0.0)`** (declared on every fx family
  shader): the raw gate — 1.0 real content, 0.0 fallback/field — for
  BEHAVIORAL switches (engines like tiles/terrain/particles-image that
  deliberately render the fallback keep doing so; new couplings that
  want real-only behavior read this).
- Texture **`tex0`**: input0 is bound to texture slot 0 on every engine
  draw automatically (view.rs `draw_engine!`), EXCEPT the sim consumers
  — `DrawVjFxMeshField` (wind_tex) and `DrawVjFxSimSwarmDraw` (state_tex)
  own slot 0, their `tex0` is declared second and fed on slot 1 — and
  the duo transition engine (deck textures, never the fallback). Vertex
  stage sampling: `sample_nearest(uv, 0.0)`.
- Presets: a doc may re-bind `content` (`content: "0.3 + 0.6*p2"`) or
  declare a dial on a p-param routed into it — but never break an
  existing dial set for it; a bare `content:` key without a dial is
  fine. Docs that omit the key get the 0.75 default.

**STRUCTURE BEATS GAIN.** Two shapes of coupling, chosen by what the
family actually puts on screen:

- **Drape / project / mirror** — families that fill the frame with
  surface (terrain, mountainjet's range, tunnel bore, city facades and
  streets, raymarch materials, tiles, metaball glass, pipe and copper and
  forge metal). The video becomes the surface: it REPLACES the base
  colour under the family's own lighting rather than tinting it, because
  a tint on a dark ramp is a mood, not a picture. Pick the mapping that
  glues it to the geometry — scrolled grid uv for terrain, per-tower
  facade uv for the city, planar-by-dominant-normal for the marcher,
  screen uv nudged by the normal for anything that reads as metal or
  glass (a mirror-direction env map squeezes a whole frame into a few
  degrees of normal and always reads as a smear).
- **The shared CONTENT BACKDROP** — families whose classic look is
  BRIGHT SPARSE GEOMETRY over a near-black field (particles, emitters,
  ribbons, plants, flies, pen, dominoes, pipes, shards, bars, swarms).
  No gain on a few thousand thin triangles can carry a picture, so the
  picture goes BEHIND them: `DrawVjFxBackdrop` (shaders.rs) draws one
  clip-space quad at the far plane, writing no depth, before the engine
  draw. Per-family dim lives in ONE table — `VjFxView::backdrop_level`
  (view.rs); 0 opts a family out and the host then skips the draw
  entirely, which is what keeps `content: 0` bit-exact. Flock and
  stockcharts predate it and keep their own in-mesh backdrop quads.
  The two shapes compose: a backdrop family should ALSO take the video
  into its geometry, so the effect paints the clip instead of floating
  over it.

### Vertex attribute conventions (the CubeVertex layout, 12 floats)

`geom_pos`(3) `geom_id`(a_id) `geom_normal`(3) `geom_pad`(a_aux)
`geom_uv`(2) `geom_tail_pad_0`(a_r0) `geom_tail_pad_1`(a_r1).

| engine | a_id | a_aux | a_r0 | a_r1 | uv | normal |
|---|---|---|---|---|---|---|
| lsystem | branch depth | arc from root 0..1 | hue | tube radius | (ring angle, branch hash) | radial |
| particles | particle id | spawn phase | rnd | rnd | corner | direction seed |
| depthcloud | point index | 0 (the depth is `depth_tex` at (u, v): 0 = on the picture plane, the nearest, to 1) | rnd | point spacing (picture heights) | sprite corner (0..1, y up) | (u, v, 0) (pos = the point on the picture plane, `((u - 0.5) * aspect, 0.5 - v, 0)`) |
| depthcloud (line styles) | the start point's index | the other end's v | rnd (one a segment) | point spacing (picture heights) | (along 0 start .. 1 end, side 0..1) | (u, v, the other end's u) (pos and (u, v) are this vertex's own end) |
| metaballs | dominant blob | height 0..1 | blob hue | dist to blob | (polar angle, field) | -∇field |
| heightmap | checker cell | radial 0..1 | vertex hash | 0 | grid uv | +Y |
| ribbons | ribbon idx | trail age | hue | side ±1 | (speed01, age) | tangent |
| tunnel | around 0..1 | along 0..1 | ring hash | tube radius | (around, along) | inward radial |
| emitters | particle id | 0 | rnd | rnd | corner | direction seed |
| firefly (blades) | row 0..2 | along 0..1 | hue | half width | (side, phase hash) | lateral dir |
| firefly (flies) | fly id | 2.0 + height class | blink phase | blink rate rnd | corner | ANCHOR POSITION |
| harmonograph | strand idx | curve t 0..1 | strand rnd | side ±1 | (t, strand01) | strand seed vec |
| domino | branch id | arc index (dominoes) | tile hash | yaw (rad) | GROUND PIVOT (x, z) | LOCAL face normal (pos = LOCAL corner) |
| tiles | tile index (grid coords + uv window derive from it) | radial 0..1 from plane centre | rnd (stagger/shade) | rnd (tumble) | corner 0/1 (tile-local uv) | SHATTER FLIGHT VECTOR (unit dir × flight distance, baked; pos = rest centre) |
| videomesh | instance id | face id (-1 = the backdrop quad, clip-space) | per-instance hash | per-face hash | surface uv (windowed per instance by `uv_split`) | LOCAL surface normal (pos = LOCAL shape coords; the doc's fx_place/fx_axis/fx_scale/fx_size place and stretch the instance) |
| flock | bird id | speed01 (2.0 = the content-backdrop quad, clip-space, screen uv) | hue | FLAP AMPLITUDE at this vertex (0 spine, wingspan at tips) | (along-body 0..1, flap phase hash) | banked UP vector (the flap axis) |
| city | tower/trail id | CLASS: 0 tower 1 ground 2 sky 3 trail | tower hash / trail hue | tower height / trail phase | tower: facade uv in WINDOW units; ground: world xz; sky: (azimuth01, h01); trail: (arc01, h01) | face normal |
| pipes | pipe id | birth order 0..1 (THE growth axis) | pipe hue | local radius (balls bulged) | (around01, along/elevation) | radial outward |
| stockcharts | element class 0..6 (body/wick/grid/crosshair/MA/tick/content-backdrop) | candle age 0..1 | up/down (crosshair: axis) | move size 0..1 | quad-local uv | +Z |
| raymarch | corner idx | 0 | 0 | 0 | screen uv (0,0 = top-left) | +Z (pos = CLIP-SPACE corner; the pixel shader is the whole effect) |
| mountainjet (terrain) | checker cell | 0 | vertex hash | 0 | grid uv | +Y |
| mountainjet (jet hull) | 0 | 2.0 + part hash | face shade tint | 0 | face uv (edge-wire material) | LOCAL face normal (pos = LOCAL jet coords, nose = -z) |
| mountainjet (burner) | 0 | 4.0 + flicker seed | flicker seed | along plume 0..1 | (across, along) | +Z |
| text | glyph ordinal (-1 = floor) | face class: 0 front / 1 back / 2 side / 3 bevel / 4 letter voxel / 5 waste voxel / 6 floor / 7 + orig/16 mirrored letter / 8 dying / 9 born voxel (+0.5 waste) | word + 0.5 when CHANGED | line (grid row, voxel layer, cloud weight) + 1000 * copy | rest centre (ring/helix/tunnel: arc, height; grid: x, z) | face normal; VOXEL: the morph FROM centre (face normal derived from the local position) |

Encode MORE data when your engine knows more — spare channels are the
vertex shader's raw material. Document any new channel here.

### Engines (today)

`particles` (modes burst/fountain/tunnel/vortex/rain/galaxy/image),
`lsystem`, `metaballs`, `heightmap`, `ribbons`, `tunnel`, `emitters`
(script-driven, below), `firefly` (synced meadow, engines_firefly.rs),
`harmonograph` (pendulum ribbon, engines_harmonograph.rs), `domino`
(topple run, kits/domino.splash), `tiles` (input texture as a tile grid:
wave/shatter/conveyor/spiral, engines_tiles.rs), `flock` (boid
murmuration of gliders, kits/flock.splash), `city` (flyover:
night/retro/tron styles + light-cycle trails, kits/city.splash), `pipes`
(the 3D-pipes lattice, growth replayed on the beat, kits/pipes.splash),
`stockcharts` (beat-clocked candlestick terminal, engines_charts.rs),
`videomesh` (live video on parametric 3D shapes — box/sphere/torus/disc/
cylinder/capsule/octahedron/star_prism/facets/grid/corridor, and the tube
shapes knot (a (p, q) torus knot: `knot_p` 2, `knot_q` 3, `tube` 0.35 of
size) and spiral (a helix: `helix_turns` 6, `helix_pitch` 0.6 of size a
turn, `tube` 0.25), both `detail` segments along (8..1024 — ask for 256+)
and 12 around with uv = (along, around), the knot seamless in u, and the
ribbon (a gymnast's ribbon: the strip is `ribbon_secs` 3 of the tip's
travel along a seeded cubic B-spline whose knots meander round the axis
`ribbon_turn` 0.9 radians a knot with radius and height drifting on slow
sines, `ribbon_speed` 1.3 knots a second, `ribbon_curl` 1 circle a
second round the line of travel, `tube` 0.16 of
size wide, `detail` 32..2048 steps at EQUAL ARC LENGTH so the words keep
their size, 4 quads across, uv = (tail 0..tip 1, across); rebuilt every
frame; p0 = CURL circles round the line of travel, p1 = WHIP a sideways
swing once a bar that runs down the strip as the history it is, p2 =
TWIST turns laid along the strip (half a turn at mid) — the dials reach the engine through
the signal vector `regen` takes); the box
cut `detail` × `detail` a face when a document asks (its default stays 1,
the plain box) — instances placed and stretched (`fx_size`) by DOC vertex
hooks, shapes bent by `fx_warp`, per-instance uv windows, luma relief,
orbit/inside/corridor rigs (the orbit clears the knot's and the spiral's
real reach); tex1 bound
too, `decks: 2` = a two-deck transition — engines_videomesh.rs),
`raymarch` (fullscreen SDF marcher; the scene is a `scene_sdf` shader
SUBCLASS — kits/raymarch.splash documents the contract + SDF toolkit),
`mountainjet` (endless range + view-space fighter jet, three looks,
kits/mountainjet.splash),
`kinetic` (kinetic type: `kit: "<name>"` names a kinetic kit, which owns the
layout, motion, look and dials; the document picks the words — kinetic_host.rs),
`depthcloud` (the deck's picture through the depth model as a cloud of points:
the view's depth host reads input0 back every EVERY frames, the host's
depth worker (`set_depth_worker`; Stage's is the depth-cloud crate's) makes
the map, the points are a static grid built again only
when POINTS, STYLE (points, or lines joining rows, columns or both) or the
picture's aspect changes, and the map goes into the
one-channel `depth_tex` the vertex shader reads: what a live deck pays per
map is one R32F texture upload (308 x 196, about 240 KB) on the UI thread,
plus the readback of a 308-wide grab, never a mesh rebuild; without the
host's depth worker or a model file, the flat picture and a status saying why —
depth_host.rs, kits/depthcloud.splash),
`screen` (no mesh — input0 straight into the stage chain: the fullscreen
effect family; a doc that declares a `shader:` block gets a real
clip-space pass through its own `fx_color` instead, which is the whole
effect — see 113_scan_sermon). Engine keys: see the module docs in
`mod.rs` (kept current) and `engines.rs`.

### Text — kinetic letters, and text as a texture

Text reaches a look two ways, and both read the SAME request keys:

- **`engine: "kinetic"`** makes REAL LETTERS: `kit: "<name>"` names a kinetic
  type kit (engine/resources/kits/kinetic, makepad-kinetic-kits) that lays
  out, moves and lights the glyphs (kinetic_host.rs over makepad-kinetic-type-live;
  KINETIC-TYPE.md). Presets 313-499 are short documents naming their kit
  (313-410 the first library; 411 on: title moves and whole designs).
- **`input0: "text"`** on ANY engine makes a PICTURE of letters: the picked
  text drawn by a picture kit into a texture that lands in `tex0`.

The kit never reads text itself. The VIEW resolves the request against the
feed (text_feed.rs) and hands the kit the shown lines and when they changed;
the kit's glyph kernel places every letter each frame.

#### What to show — the text request keys (every engine)

| key | default | meaning |
|---|---|---|
| `text` | "" | the document's own text; also THE FALLBACK every other source shows while it is empty. `\n` splits lines |
| `text_source` | "literal" | where the lines come from (table below); an unknown word warns and shows `text:` |
| `rss` | — | the feed url for `text_source: "rss"` |
| `text_file` | — | the file for `text_source: "file"`: a sample that ships in the app (`resources/text/book.txt`, `resources/text/glyphs.txt` — read from the binary, the same on every machine), an absolute path, `resources/...` under the app's own folder, or anything else relative to the data root. Read up to 4 MB |
| `pick` | per source | `all` / `sequential` / `random_line` / `random_word` / `shuffle` |
| `pick_beats` | 4 | beats per pick slot; the slot is `floor(beat / pick_beats)`, `<= 0` = one slot forever |
| `pick_count` | 1 | lines (or words) per pick, clamped 1..512 |
| `case` | "as_is" | `as_is` / `upper` / `lower`, applied after the pick |
| `scramble_beats` | 0 | > 0: every CHANGED pick arrives as junk and decodes over this many beats (at most 64): each character starts at its share of the first half of the window and settles a third of the window later, junk before, flickering between, itself after; spaces stay. The shown string (and its revision) changes eight times a beat during the window — the text engine rebuilds its mesh each time (tenths of a millisecond once the junk glyphs were shaped), the texture redraws one small pass (text_feed.rs "Scramble"). 343 |
| `scramble_chars` | symbols + digits | the junk alphabet (`#%&*+=?!<>/[]{}$@0123456789`); white space in it is ignored |
| `font` | "sans" | `sans` / `bold` / `italic` / `mono` (the theme families) |

| source | filled by | lines | `progress` (text_a.x) |
|---|---|---|---|
| `literal` | the document | `text:` | 0 |
| `input` | the deck's own text field (the picker's textfield entry); empty in the FX slots, so the document's `text:` shows | the deck card | 0 |
| `lyrics` | the live deck's karaoke | the line being sung | its SUNG FRACTION 0..1 |
| `lyrics_next` | the live deck | the line after it | 0 |
| `lyrics_window` | the live deck | two lines before the current one, it, and five after | the current line's INDEX / window length — not a sung fraction |
| `lyrics_words` | the live deck | every word of the lines up to and including the current one, one per line | 0 |
| `title`, `artist` | the live track | one line | 0 |
| `chat` | the chat transcript | one line per message | 0 |
| `clock` | the view (local wall time) | `HH:MM:SS` | the fraction of the current second |
| `date` | the view | the long local date | 0 |
| `bpm` | the view | `<n> BPM` | 0 |
| `rss` | the view's fetcher | the feed's item titles (every ten minutes; redirects followed, at most five hops; a reply over 4 MB refused; last good reply cached under `local/vjfx/text/`) | 0 |
| `file` | the view | the file's lines (re-read when it changes) | 0 |

Only `lyrics` and `lyrics_next` carry a SUNG fraction; the text engine
lifts and sweeps by the progress on those two alone (`text_g.w` = 1), and
the text texture's karaoke rows and B channel follow it on those two
alone. Every other source's figure (the clock's second, the window's
index) is data a look reads from `text_a.x` itself.

Picks: `lyrics_window`, `lyrics_words`, `chat`, `rss` and `file` default
to `sequential` (slot n shows line n), everything else to `all`. The random
modes hash (slot, seed) — no RNG state, a slot always shows the same text,
and cueing an hour in lands mid-pattern. A multi-line pick reaches the
layout joined by `\n`, so `pick_count: 4` of `lyrics_words` is FOUR ROWS,
not one line of four words (326 turns the rows over into a pile). There is
no "latest word" pick: `cur_word` is not reachable from `lyrics_words`;
walk it `sequential` with `pick_beats: 1`, or read the sung flag.
`random_word` splits the lines on white space (punctuation trimmed; a
token that is one symbol is a word of its own), so a glyph sheet — single
glyphs separated by spaces — picks glyph by glyph: 351 draws 336 cells.

**THE IDLE LAW FOR TEXT.** An empty source shows the document's `text:`,
cased like a pick, and `text:` is required in spirit: every shipped
document carries one, so a silent deck, an unreachable feed or a missing
file still shows words, never a blank frame. Motion is the same bounded
function of the clock as everywhere else — the pick slot is a pure
function of the beat, and every stock mode and camera rig is periodic.

#### Writing a kinetic look

The motion and the look are a kit: `engine/resources/kits/kinetic/<name>.splash`
(`Kinetic{text size depth bevel layout camera colors dials glyph: fn(g, o)
look: fn() backdrop: fn() post: [...]}`), documented in the kinetic type design
(KINETIC-TYPE.md) and in `engine/kinetic_type` (records, stock motions in
kinetic.splash, the look's helpers). Fork a kit to make a new look; the VJ
document then names it with `engine: "kinetic" kit: "<name>"`.

**THE BEAT DIAL.** Every kinetic kit whose motion follows the beat declares
`beat_amt` (default 0.25), labelled BEAT (kinetic_host.rs `dial_label`):
how hard the beat drives it. At 1 the kit is its full beat self; at 0 nothing
moves in ticks or hits on the beat — stepped moves glide at the same average
pace (blend the clock, `mix(steady, stepped, beat_amt)`), kicks, pulses and
flashes on the beat scale away, steps that rest to be read come off the beat
instead (each letter or card at its own time through the bar), and the words
keep coming. Phrase structure, tempo and the sound stay. It is the last dial,
so the others keep their places; three 16-dial families (411, 421, 428) gave
it their own beat dial's place. The console sets it per effect through the
FxSource/FxEffect `beat` control (VjFxView::set_console_beat); a kit without
beat influence has no BEAT dial. The engine's shared shading pumps on the
beat too (the default look and floor, the neon finish): a kit with BEAT
draws its own copy of what it uses, scaled.

### The emitters engine + `frame:` tick

The document's `frame: fn(fx)` runs once per frame INSIDE the script VM,
bounded by a 200k-instruction limit (overrun = loud status clip, never a
stall). `fx` = `{time, dt, beat, phase, bar, pulse, energy, emitters}`.
It returns an ARRAY OF SPAWN OBJECTS (or nil); each spawns one emitter:
`{kind: "burst"|"jet"|"sparkle"|"ring", pos: vec3, vel: vec3, life, speed,
size, gravity, stagger, fraction, spread, color, color2, seed, slot}`.
Re-spawning an existing `slot` MOVES that emitter (script-animated
persistent emitters). Emitters cap at 192; each is ONE draw instance whose
particles are stateless vertex-shader work. The tick touches emitters only
— never individual particles, never per-vertex loops.

### Hosting modes + thumbnails

- Primary: `VjFxView` with `composite: false`; host composites
  `output_texture()` (re-fetch per frame — feedback ping-pongs identity).
- Effect-pass: host renders channel content to a texture,
  `set_input_texture(0, tex)`; the effect's output replaces the channel.
- Beat: `set_beat(beat_pos, bpm)` per frame + `set_signals([energy,bass,
  mid,high])`; free-runs at `set_bpm` otherwise.
- Thumbnails (lazy, animated — VJ-side): host a hidden `VjFxView` in slot
  mode (pass renders at SLOT_PASS; a host can wrap it in a small widget
  rect with composite on), feed a few beats, grab frames. The VJ-side
  cache is fx_thumbs.rs. TRANSITION docs sheet the COMPLETE sweep:
  frame k of N renders with `p3 = k/(N-1)` (frame-indexed — first frame
  pure deck A, last pure deck B), never a wall-clock capture window.
- Offscreen heartbeat idiom (status quo): every offscreen host (fx slots,
  thumbs, mesh/splat/flow) lives as a 4x4 widget in the always-drawn top
  bar — its draw_walk both orchestrates the child pass AND issues the
  sample draw that IS the pass dependency. The 4x4s stack in ONE overlay
  slot under a bar-colored cover so no sampled pixel shows. The cleaner
  design — no parked widgets, passes driven per frame via
  `Cx::repaint_pass` from the pump — first requires lifting the hosts'
  pass orchestration out of draw_walk (they only run when walked); until
  that refactor, the cover-quad idiom is the law.
- Host param overrides (the VJ's EFFECT-SLOT knobs, fx_slot.rs):
  `set_user_override([Option<f32>; USER_SLOTS])` pins any of `p0..p16`
  over the document's binding (`None` = the doc's value stays in
  charge); `set_card_dials(&[Option<f32>], lever)` is the card's form of
  it: knob k drives the slot of the document's k-th dial (the first three
  of the list, whatever slots they bind), `lever` drives p3, and every
  other slot is left to the document. `set_speed_scale(f32)` multiplies
  the document's own clock (the card's SPD). TRANSITION
  slot convention: two-input (`engine: "transition"`) docs get `p3` = the
  crossfader position itself, and the doc-declared `engage:` profile
  ("triangle" default, "ramp" for overlay/key docs that stay applied at
  the B end) decides how the host rides them. Input0-only docs keep the
  premix path: the host drives `p3` with `triangle(program_mix)` (0 at
  the fader ends, 1 mid-fade), so a transition-suited document can bind its
  intensity to `p3`. Transition-suited presets carry the `transition`
  catalog tag (seed.rs `TRANSITION_PRESETS`/`TRANSITION_TAG`).
- Host colour override (a channel's palette, fx_colors.rs):
  `set_color_override(Option<[Vec4f; 4]>)` replaces the document's four
  colours, in its order `color_bg`, `color_a`, `color_b`, `color_c`,
  wherever the view draws with them: every draw, the pass clear, the sim
  upload and the text texture's default colours (above). `None` = the
  document's own; `color_override()` reads it back and
  `document_palette()` gives the document's own under any override. It
  reloads nothing and keeps the clock, the mesh and the trails: a change
  only asks for a redraw. It survives a document reload, like the text
  override. Not reached: colour literals inside a preset's hooks and the
  emitter presets' per-spawn colours.
- Host view (the deck monitors' gizmo, view_gizmo.rs): `set_zoom(f32)` is
  the ZOOM knob (a dolly for cameras, a uv scale for the camera-less
  families, below), and `set_view_override(Option<ViewOverride>)` turns the scene
  about the camera's target (yaw, pitch, roll in the stock camera's axes)
  and then pans it in camera space (eye-to-target distances, clamped to
  +-2). It lands after the document camera AND the zoom, for every rig
  (orbit, front, engine-authored), so `camera_pos`, `camera_view` and
  `camera_inv` all follow; identity is the stock picture bit for bit. A
  kinetic document's kit takes both the same way on its own camera, after
  its framing and `camera_fn`, about the kit's own up
  (`KineticView::set_camera_over`): what it draws in the frame turns (its
  glyphs, floor and grid surface, a `screen: true` pass, a backdrop
  reading `self.eye()` or `self.ray(uv)`); a backdrop drawn at screen uv
  stays, and a picture kit's flat picture pass keeps its own fixed camera,
  so a picture form with neither a grid nor a screen pass (its frame is a
  backdrop reading the picture) neither turns nor dollies, and a kit that
  declares `flat: true` (its backdrop draws at screen uv what its letters
  stand in, 467's box) takes neither; both take the flat view below
  instead. `is_3d()` says whether it applies:
  screen, fluid, the raymarcher and the two-deck transition have no pass
  camera and ignore it, and a kinetic document asks the form its kit
  shows (`KitValues::turns_with_camera`: false for those picture forms and
  a flat kit; it follows a form dial). A document never
  sees the override; do not bake framing that fights it. Gallery lever:
  `VJFX_VIEW=yaw,pitch,roll,pan_x,pan_y[,zoom]` (the zoom 1 when left out).
- THE FLAT VIEW (the deck's 2D gizmo, view_gizmo.rs `flat_view_uv`): a
  one-deck fullscreen kit (screen, grid, fluid, the raymarcher; `is_2d()`,
  `gizmo()` says which gizmo a deck shows) takes the override's `roll`,
  `pan_x`, `pan_y` and the zoom in its plane: the effect scaled, turned
  (counterclockwise) and moved (frame heights, right and up) about the
  frame's centre, in square units, on the uv it DRAWS AT, never on a
  picture of its output. The view draws the frame on its own quads
  (`flat_tiles`), each corner carrying the uv the effect draws at there,
  in place of the kit's quad, and hands the kit no zoom of its own (rm.y
  0, stock); the kits' shaders and the documents run unchanged. Past the
  edge of its frame EVERY flat effect folds back in by mirror tiling (a
  quad per mirror tile, its uv reflected), generative and transform alike,
  so its uv never leaves 0..1: whatever it reads there (`content`, its own
  picture reads, a fluid's ink) is read inside the frame, and past the
  edge is never an edge, a stretch or a void. The raymarcher turns and
  moves its image plane (its `v_uv`, folded too) and keeps the zoom as its
  dolly: the zoom alone leaves it its own quad. `@pointer` comes in the
  same uv (the fold included). At the stock view (no roll, no pan, zoom 1;
  `flat_is_identity`) the kit draws its own quad bit for bit as before;
  `yaw` and `pitch` are no part of it. A document's spatial post stages
  (a kaleidoscope, a swirl about the frame's centre) run on the finished
  picture and keep their centre where it is, as under the camera gizmo.
  The two-deck transition keeps its own zoom (`zoom_uv`) and no flat view:
  it runs on the crossfade, not a deck. A kinetic document whose shown form
  keeps its own camera (a picture form read flat by its backdrop, a `flat`
  kit; `is_2d()` asks the form, as `is_3d()` does) takes the same roll, pan
  and zoom on the kit's frame (`KineticView::set_screen_over`): its
  backdrop drawn as the same mirror tiles of the kit's frame (its uv
  folded, its picture and `content` reads inside the frame) and its glyphs
  drawn in the frame carried by the map, so letters stay in the box their
  backdrop draws for them; the picture's own pass is never moved, and the
  letters are not repeated in the reflected tiles.
- Host pointer and wipe (a Stage deck's monitor and its wipe row, the
  app's deck_pointer.rs and deck_wipe.rs): `set_pointer(Option<[f32; 2]>)`:
  the hover over the view in the picture's uv, once a frame step; a graph
  pass reads it as `@pointer`. `set_wipe_image(Option<Arc<WipeImage>>)`:
  the gradient wipe a `grid` draw reads as `wipe_tex`, and a document with
  a `wipe:` line or `wipe_input: 1` over its wipe by name (only those: a
  draw that reads no wipe never binds it); `None` goes back to the wipe by
  name, or on a `grid` draw without one to the built-in sweep (a left to
  right ramp). A Stage deck sends both to each of its two stages (the
  transform and the generator) every pump: the hover over its monitor,
  None while the pointer is elsewhere, and the wipe its row holds to a
  stage whose effect reads one (`wipe_input: 1` or a `wipe:` line,
  `seed::source_reads_wipe`), None to the others. The row shows while one
  runs: a drop target for a wipe PNG and a combo box with search over the
  gradient wipes in the folder the last one came from; the folder and
  each deck's wipe are kept. In the gallery a hover over the picture is
  the pointer, and `VJFX_WIPE=<png>` the image.
- THE THREE CLOCKS (timeline.rs, "The three clocks"). Every parameter of
  an effect runs on the clock its author chose where he wrote that
  parameter: THE BEAT (the song, or the karaoke deck for karaoke text:
  `time_beat.y .z .w`, the hit signals, the levels and the audio
  picture), RUN TIME (endless document time: the `time` signal,
  `time_beat.x`; it just continues at its own tempo, always) or THE CYCLE
  (one loop per document, present only when the document declares
  `loop_secs`, a period of 1 to 20 document seconds; outside that range
  the status warns and there is none). Shaders read the cycle as the
  per-view uniform `self.cycle` = (phase 0..1, seconds into the cycle,
  the period, the direction +1 or -1), (0, 0, 0, 1) without a cycle; the
  binding language as `cycle` (the phase) and `cycle_secs`; processor
  engines in the signal vector (`Signals::CYCLE`, `Signals::CYCLE_SECS`).
  UNTOUCHED MEANS UNCHANGED: until the operator touches the transport the
  cycle is run time folded into the period (`cycle_secs_at`), so a
  parameter moved from `time` onto the cycle looks exactly the same.
  Write it on the cycle's SECONDS at the old rate (`time * k` becomes
  `self.cycle.y * k`): inside the first period they ARE run time, bit for
  bit, where the phase scaled back up (`self.cycle.x * k * period`)
  rounds differently. On the videomesh `cycle` is an instance field
  beside `time_beat`, not a uniform, so a read in `fx_color` travels the
  same interpolated path as run time does and matches it bit for bit.
  WHAT EARNS A CYCLE: the document's MAIN looping motion, with a period of
  1 to 20 seconds and a real share of the picture. Long loops (a day, a
  slow camera), short ones and small details (a blink, a flicker, grain)
  stay on run time; beat-driven things stay on the beat. A loop that
  moves a small part while the main motion is not a loop earns none
  (the mountain jet's weave over its endless range). Some engine rigs
  follow the cycle's seconds instead of run time when, and only when, the
  document declares `loop_secs`, so every other document of that engine
  is unchanged bit for bit: the tunnel's lap (60 / `fly` seconds), the
  videomesh corridor flight (1 / (0.4 * `fly`) seconds), the text WAVE
  travel (2 pi / 2.2 seconds at DRIVE 0), the particle VORTEX spin (2 pi /
  (0.9 * `swirl`) seconds) and the `warp_tunnel` stage's depth travel (1 / p1
  seconds); a document that uses one declares that period exactly. A knob
  that scales a cycled rate makes the motion jump once per cycle away
  from its default; the default is seamless.
- Host transport (a deck's play and pause, instant reverse, rewind, the
  play mode, beats per sweep, the jog wheel and the scrub strip for an
  effect cued as its content): THE TRANSPORT DRIVES THE CYCLE AND NOTHING
  ELSE. A pause holds the cycle only, a rewind zeroes the cycle only; run
  time and the beat are never held, zeroed, scrubbed, reversed or wrapped
  by it, and the picture always keeps drawing. Touching it ENGAGES the
  transport at the run time's place in the cycle, so nothing jumps; from
  then on the host hands the view `set_cycle(Some(FxFeed { secs, dir }))`
  every frame (`FxTimeline::feed`). The cycle moves by the run time's
  delta when beats per sweep is free, else by period / sweep per song
  beat. FORWARD wraps up, REVERSE wraps down, BOUNCE folds at both ends,
  SINGLE stops at the end and holds. The mode and beats per sweep ride the
  sticky profile for documents with a cycle. A document that is not
  periodic in its `loop_secs` shows a hard cut at the wrap, so the cycled
  parameter must be. Gallery levers, each holding one clock and
  independent of the others: `VJFX_TIME=<run time seconds>`,
  `VJFX_BEAT=<beats>` (with `VJFX_BPM`) and `VJFX_CYCLE=<phase 0..1>`.
- THE KARAOKE TEMPO (`karaoke_tempo.rs` in the app, every law a named
  unit test): a host whose words come from karaoke takes its BEAT AXIS
  from the music deck the lyrics belong to, not from the house clock, so
  pulses, pick cadences, the scramble decode and every other beat-driven
  part run in time with the singing. What counts is the host's EFFECTIVE
  text source (the document's own under the console override, so a
  picker entry replaces a document's lyric source and a document reading
  a lyric channel counts while nothing overrides it): `lyrics_a` and its
  `_next` / `_window` / `_words` forms are deck A, `lyrics_b` deck B, the
  unsuffixed channels (the picker's karaoke auto) the live deck. The beat
  is that deck's analysed grid at its playback position (plus the grid's
  downbeat phase, so the bar is the song's), the tempo the grid's tempo at
  the deck's rate; a deck with no grid or not playing gives the house
  clock. A change of axis (or feeding resumed after a frame without a
  beat) moves the handed beat by the whole number of bars that puts it at
  or within one bar after where the host's beat stood, so the beat never
  runs backwards: no pick slot comes back, no scramble counts negative
  beats, and phase, pulse and bar stay the song's. An engaged cycle with a
  beats-per-sweep pick on such a host advances by that deck's beat delta
  (0 on the frame the axis changes). Every other host gets the house
  beat and the house delta bit for bit. The rack slots (no picker) key on
  the document's own source.
- No cycle (no `loop_secs`, `loop_secs()` on the view is `None`): the deck
  card shows NO transport row and NO scrub strip at all (the knob band,
  the text row and the eject stay), whatever else the document does over
  time, including a document that builds on its own past; every transport
  verb is refused, a stored mode or beats pick is ignored (kept on file),
  and the play key and its learnable do nothing. The removed keys
  `timeline` and `loop_beats` are not read.

## Preset conventions

- Directory: `apps/vj/resources/effects/*.splash`. Naming:
  `NN_snake_name.splash` (NN orders the gallery; name is the identity).
- Every preset: distinct look (rules/geometry/bindings, not a recolor),
  comments that TEACH the pattern it demonstrates, `#x` colors, and at
  least one beat-aware element.
- **Every preset carries its own `shader:` block** — the family's look
  function written out inline, even when it is the family default and even
  when its neighbour carries the same code. That is what makes the file a
  forkable unit (see the top of this file). The ten shipped `screen`
  presets are the one exception: that family's classic path has no scene
  pass to carry (its look IS the stage list). A screen doc that DOES
  declare a shader gets a real fullscreen pass — 113_scan_sermon.
- Verify before calling done: `VJFX_DOC=<name> ./target/release/examples/
  effect_gallery --remote`, grab via `makepad-remote app <socket> grab`, LOOK at the PNG.
  Cycle: `text t=n` (next), `text t=p` (prev), `text t=g<name>` (jump). Close
  with `gq`. Never leave an instance running. `VJFX_INPUT=<image path>`
  binds a real image as channel content — when touching a content
  coupling, grab the family standalone AND with content (the standalone
  grab must stay its classic self).
- Then measure the colours it draws with:
  `COLORS_USED_STALE=1 cargo run --release -p makepad-stage-vj-fx
  --example colors_used`, hidden, muted and on scratch data. It
  measures only the documents whose text has no line in
  `resources/effects/colors_used.txt`; the library's tests fail while
  one has none.

## Rules that bit us already (do not relearn)

- **A look must be a BOUNDED function of `time` and `beat`.** Both signals
  are unbounded and, on a deck, neither starts at zero: `beat` is the
  host's SONG clock (`beat_clock.position_at`), so an effect cued an hour
  into a set gets its FIRST frame at beat ~6000, and `time` free-runs for
  as long as the slot holds the document. Anything that steers geometry —
  a fold angle, a scale, a domain size — must therefore be periodic
  (`sin`/`cos`/`fract` of the clock), or clamped, or both. A term like
  `angle = 0.52 + beat * 0.010` reads beautifully in the gallery, whose
  captures never run past a couple of seconds, and shows BLACK on the deck
  (86_fractal_descent, since retired, shipped that way and was reported as "doesn't render
  in the video channels"). "Never repeats" is still available honestly:
  sum two slow sines whose frequency ratio is not a simple fraction.
  A monotone term is only safe under `fract`/`floor`-hash (the city's
  per-beat window re-roll) or as a phase fed straight to `sin`.
  THE INSTRUMENT: `VJFX_CAPTURE=600@1.0` renders the document at t = 600 s
  (the widget's beat restarts with the document and advances at the same
  fixed step), so grabbing a family at 0 / 60 / 600 / 3600 s is a
  five-minute sweep and every frame must still hold a picture.
- Instance fields are vec4/f32 only, AFTER `#[deref] draw_vars`.
- The shader compiler has a silent size budget — keep shaders modest; new
  looks go in NEW shaders, not new branches of old ones.
- `shader:` hooks MUST subclass: a plain object applied as is replaced the
  def and used to abort the whole app. The reader now subclasses a plain
  `{...}` from the engine's base itself (`doc.rs` `derive_hooks`).
- Frame path is panic-free BY LAW: clamp/log/skip, never unwrap on doc
  data. A panic in the macOS timer callback aborts the entire VJ.
- Buffer sizes stay constant per frame (pad to high water) — a changed
  byte length reallocates the GPU buffer every frame.
- Vertex-stage texture fetch: `sample_nearest(uv, 0.0)`.
- A shader helper fn binds to ONE stage: a fn the vertex path calls
  (directly or transitively) cannot also be called from `pixel` — the
  generated Metal signature mismatches and the whole shader dies. Inline
  the math on the second stage instead (kits/mountainjet.splash grain).
- Wind/growth displacement must be a function of CONTINUOUS per-vertex
  data (rest position, arc length) or connected geometry tears.
- **Endless-terrain scroll sign.** The heightmap grid (and the jet's twin
  of it) runs `uv.y` 0 at `z = -size/2` and 1 at `z = +size/2`, and the
  camera sits at `+z` looking down `-z` — so `uv.y` INCREASES toward the
  viewer. Sampling the field at `uv + scroll` walks features to
  DECREASING `uv.y` as scroll grows: away from the camera, which reads as
  flying BACKWARDS (it shipped that way and was reported). The scroll is
  NEGATIVE; grid lines and the content drape must carry the same sign or
  the land and its markings slide against each other.
- Content couplings that BRIGHTEN (papered tunnel walls, drapes, mirror
  reflections) run under the family's bloom/glow stages: a coupling tuned
  to full level on the raw pass blooms the whole frame to white. Keep
  the transferred level under 1 and check a preset that ships bloom.


## Library curation (2026-09-24)

53 weak or duplicate bundled effects were deleted after a critic's review.
A deleted stem is gone: a saved project naming one is refused like any
unknown effect, and seeding never touches a user's local store (it is
publish-if-absent and never deletes). Never reuse a deleted stem.
