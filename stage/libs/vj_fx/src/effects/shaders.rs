//! The fx draw shaders: where the vertex-stream data comes alive.
//!
//! The engine families' shaders are their kits' (`kits/<family>.splash`,
//! engine_kit.rs); what is left here is shared: the content backdrop, the
//! present quad and the time ring's tile write. Every fx shader reads the CubeVertex layout and
//! animates it from time/beat carried as instance data.
//!
//! # The standard signal block (every fx shader has it, automatically)
//!
//! | field          | contents                                            |
//! |----------------|-----------------------------------------------------|
//! | `self.time_beat` | (time, beat position, beat phase 0..1, eased pulse) |
//! | `self.sig`     | (bar phase 0..1, bpm, audio energy 0..1, dt)        |
//! | `self.user`    | (p0, p1, p2, p3) — document-bound user parameters   |
//! | `self.user_b`  | (p4, p5, p6, p7)                                    |
//! | `self.user_c`  | (p8, p9, p10, p11)                                  |
//! | `self.anim`    | (sway, sway_freq, growth, twist)                    |
//! | `self.shape` `self.flow` | engine-specific (engines.rs uniforms()) |
//! | `self.col_a/b/c/bg` | the document palette                           |
//! | `self.fog`     | (fog density, emissive gain, CONTENT MIX, unused)   |
//!
//! CONTENT COUPLING: `self.fog.z` is the document's `content` strength,
//! PRE-GATED by the host to 0 when input0 holds no real channel video (the
//! animated fallback). Every family folds input0 into its look scaled by
//! it — 0 = exactly the classic standalone look. `tex0` carries input0;
//! `has_content: uniform(0.0)` is the raw gate for behavioral switches.
//!
//! THE LOOK LIVES IN THE DOCUMENT. Everything a family paints is behind a
//! named hook a `shader:` subclass replaces, and every shipped preset
//! carries that hook inline — the defaults here are the fallback for a
//! document that declares none, not the place a preset's look lives. The
//! families' hooks (`fx_color`, `fx_center`, `fx_sprite`, `fx_wall`,
//! `height_at` ...) are declared in their kits. Signatures and inputs:
//! CONTRACT.md, "The shader hooks".
//!
//! All instance fields are `vec4`/float — never `vec3` (instance vec3
//! misaligns in the shader ABI; see the firework shader's war story). Keep
//! additions modest: the script shader compiler has a silent size budget.

use makepad_widgets::*;

script_mod! {
    use mod.prelude.widgets_internal.*
    use mod.draw
    use mod.geom

    // ---------------------------------------------------------------------
    // THE CONTENT BACKDROP — the shared structural coupling.
    //
    // A family whose classic look is BRIGHT SPARSE GEOMETRY over a near
    // black field (particles, sparks, ribbons, plants, flies, pipes,
    // shards, bars, dominoes, swarms) can never read as "the video is
    // playing" from a tint alone: there is not enough surface to carry a
    // picture. Those families get this quad drawn FIRST, at the far plane,
    // writing no depth — the channel video dimmed behind the effect, the
    // same structure the murmuration and the stock tape already prove.
    //
    // Level = fog.z (the pre-gated `content` strength) x fog.w (the
    // per-family dim published by view.rs `backdrop_level`). The host skips
    // the draw entirely when either is zero, so `content: 0` and the
    // standalone fallback stay bit-exact classic BY CONSTRUCTION.
    // ---------------------------------------------------------------------
    mod.draw.DrawVjFxBackdrop = set_type_default() do #(DrawVjFxBackdrop::script_shader(vm)){
        vertex_pos: vertex_position(vec4f)
        fb0: fragment_output(0, vec4f)
        draw_call: uniform_buffer(draw.DrawCallUniforms)
        draw_pass: uniform_buffer(draw.DrawPassUniforms)
        draw_list: uniform_buffer(draw.DrawListUniforms)
        geom: vertex_buffer(geom.CubeVertex, geom.CubeGeom)
        tex0: texture_2d(float)
        backface_culling: false
        alpha_blend: false
        depth_write: false

        v_uv: varying(vec2f)

        vertex: fn() {
            // Clip-space passthrough at the far plane: the camera never
            // moves it, nothing can be drawn behind it, and it writes no
            // depth so every engine draws straight over it.
            self.v_uv = self.geom.geom_uv
            self.vertex_pos = vec4(
                self.geom.geom_pos.x,
                self.geom.geom_pos.y,
                0.9999,
                1.0
            )
            return self.vertex_pos
        }

        pixel: fn() {
            let tx = self.tex0.sample(self.v_uv)
            // Beat lift + a soft vignette so the effect keeps the centre.
            let lvl = clamp(
                self.fog.z * self.fog.w * (1.0 + self.time_beat.w * 0.14),
                0.0,
                1.0
            )
            let r = length(self.v_uv - vec2(0.5, 0.5))
            let vig = 1.0 - 0.35 * smoothstep(0.28, 0.78, r)
            let rgb = self.col_bg.xyz.mix(tx.xyz, lvl * vig)
            return vec4(rgb, 1.0)
        }

        fragment: fn() {
            self.fb0 = self.pixel()
        }
    }

    // Final present: the chain's output onto the widget rect.
    set_type_default() do #(DrawVjFxPresent::script_shader(vm)){
        ..mod.draw.DrawQuad
        tex_out: texture_2d(float)

        pixel: fn() {
            return self.tex_out.sample(self.pos)
        }
    }

    // The time ring's tile write (time_ring.rs): the picture into one tile
    // of the kept texture. The tile must be a raw copy, never blended: the
    // texture is never cleared between frames, so a blended write of a
    // picture with its own alpha would mix in the frame the tile held
    // before (or another document's, after a reused ring).
    set_type_default() do #(DrawVjFxRingWrite::script_shader(vm)){
        ..mod.draw.DrawQuad
        alpha_blend: false
        tex_in: texture_2d(float)

        pixel: fn() {
            return self.tex_in.sample(self.pos)
        }
    }
}

// ---------------------------------------------------------------------------
// Rust structs. Mesh family: every #[live] field AFTER #[deref] draw_vars is
// an INSTANCE field (vec4/f32 only). One instance = one engine draw.
// ---------------------------------------------------------------------------

macro_rules! fx_mesh_draw_struct {
    ($name:ident) => {
        #[derive(Script, ScriptHook)]
        #[repr(C)]
        pub struct $name {
            #[deref]
            pub draw_vars: DrawVars,
            /// (time, beat position, beat phase 0..1, eased pulse).
            #[live(vec4(0.0, 0.0, 0.0, 0.0))]
            pub time_beat: Vec4f,
            /// (bar phase 0..1, bpm, audio energy 0..1, dt).
            #[live(vec4(0.0, 120.0, 0.0, 0.0))]
            pub sig: Vec4f,
            /// Document-bound user parameters p0..p3.
            #[live(vec4(0.0, 0.0, 0.0, 0.0))]
            pub user: Vec4f,
            /// p4..p7.
            #[live(vec4(0.0, 0.0, 0.0, 0.0))]
            pub user_b: Vec4f,
            /// p8..p11.
            #[live(vec4(0.0, 0.0, 0.0, 0.0))]
            pub user_c: Vec4f,
            /// (sway, sway_freq, growth 0..1, twist).
            #[live(vec4(0.0, 1.0, 1.0, 0.0))]
            pub anim: Vec4f,
            /// Engine-specific (see engines.rs).
            #[live(vec4(0.0, 0.0, 0.0, 0.0))]
            pub shape: Vec4f,
            #[live(vec4(0.0, 0.0, 0.0, 0.0))]
            pub flow: Vec4f,
            #[live(vec4(0.28, 0.94, 1.0, 1.0))]
            pub col_a: Vec4f,
            #[live(vec4(1.0, 0.25, 0.63, 1.0))]
            pub col_b: Vec4f,
            #[live(vec4(1.0, 1.0, 1.0, 1.0))]
            pub col_c: Vec4f,
            #[live(vec4(0.01, 0.012, 0.03, 1.0))]
            pub col_bg: Vec4f,
            /// (fog density, emissive gain, tex mix, unused).
            #[live(vec4(0.05, 1.0, 0.0, 0.0))]
            pub fog: Vec4f,
        }
    };
}

// The shared content backdrop (above): standard signal block, and it
// reads only `fog.z` (pre-gated content strength) x `fog.w` (the family
// dim) plus `col_bg`.
fx_mesh_draw_struct!(DrawVjFxBackdrop);

#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawVjFxPresent {
    #[deref]
    pub draw_super: DrawQuad,
}

/// The time ring's tile write: a raw copy into the kept texture.
#[derive(Script, ScriptHook)]
#[repr(C)]
pub struct DrawVjFxRingWrite {
    #[deref]
    pub draw_super: DrawQuad,
}

