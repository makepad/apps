//! The mesh-generating effect engines.
//!
//! Every engine follows the same split:
//!   * **build/regen (CPU, slow path)** — runs at load time, on document
//!     change, or once per frame with recycled, capacity-stable buffers.
//!   * **animate (GPU, fast path)** — the vertex stream carries per-element
//!     data (id, birth order, depth, seed, radius…) and the vertex shader
//!     animates from time/beat uniforms.
//!
//! The families are Splash kits (engine_kit.rs, `kits/<family>.splash`);
//! the Rust engines left here are the ones not yet written as kits.
//!
//! The splash interpreter is never in the frame path: documents are
//! evaluated at load, compiled into these configs, and from then on a frame
//! is Rust `regen` (usually a no-op) + uniform writes.

use super::expr::Signals;
use makepad_geom3d::fx_mesh::FxMesh;
use makepad_widgets::*;

/// Per-frame camera the engine suggests; the document can override knobs.
#[derive(Clone, Copy)]
pub struct CamPose {
    pub eye: Vec3f,
    pub target: Vec3f,
    pub fov: f32,
}

/// Extra per-engine uniform payload (u_shape / u_flow in the shaders).
#[derive(Clone, Copy, Default)]
pub struct EngineUniforms {
    pub shape: Vec4f,
    pub flow: Vec4f,
}

// ---------------------------------------------------------------------------
// The engine wrapper
// ---------------------------------------------------------------------------

pub enum Engine {
    /// Kinetic type: the picked text on a kinetic kit (kinetic_host.rs;
    /// drawn by the view, no mesh).
    Kinetic(super::kinetic_host::KineticSpec),
    /// A document's engine while a worker builds it
    /// ([`super::view::VjFxView::take_engine`]): no geometry.
    Taken,
    /// A family written as a Splash kit (engine_kit.rs).
    Kit(super::engine_kit::KitEngine),
}

impl Engine {
    /// The engine's draw shader in `mod.draw` (see `shaders.rs`): the base
    /// a document's `shader:` hooks subclass.
    pub fn draw_shader(&self) -> LiveId {
        match self {
            // Only drawn when the document declares a `shader:` block;
            // otherwise the screen path skips the scene pass entirely.
            Engine::Kinetic(_) | Engine::Taken => live_id!(DrawVjFxBase),
            Engine::Kit(e) => e.def.shader,
        }
    }

    pub fn name(&self) -> &'static str {
        match self {
            Engine::Kinetic(_) => "kinetic",
            Engine::Taken => "taken",
            Engine::Kit(e) => e.def.static_name,
        }
    }

    /// Per-frame CPU work. Returns `true` when `mesh` was (re)filled and
    /// must be re-uploaded. Static engines return `true` exactly once.
    pub fn regen(&mut self, dt: f32, sig: &Signals, mesh: &mut FxMesh) -> bool {
        match self {
            Engine::Taken | Engine::Kinetic(_) => false,
            Engine::Kit(e) => e.regen(dt, sig, mesh),
        }
    }

    pub fn uniforms(&self) -> EngineUniforms {
        match self {
            Engine::Taken | Engine::Kinetic(_) => EngineUniforms::default(),
            Engine::Kit(e) => e.uniforms(),
        }
    }

    /// Engine-authored camera, if it insists on one (a kit's frame kernel
    /// flies its own: the tunnel); `None` = the view's orbit rig applies.
    /// `cycle` is THE CYCLE's seconds (effects/timeline.rs) when the
    /// document declares `loop_secs` (a kit reads `cycle_secs` itself).
    pub fn camera(&self, _time: f32, _cycle: Option<f32>) -> Option<CamPose> {
        match self {
            Engine::Kit(e) => e.camera(),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A kit's engine, registered in a test VM.
    fn headless(engine: &str, params: &[(&str, f32)], texts: &[(&str, &str)], seed: u32) -> Result<super::super::engine_kit::KitEngine, String> {
        let mut cx = super::super::doc::test_cx();
        cx.with_vm(|vm| super::super::engine_kit::headless(vm, engine, params, texts, seed))
    }

    /// A signal vector with just the clock set, for the regen calls.
    fn sig_at(time: f32, dt: f32) -> Signals {
        let mut s = Signals([0.0; super::super::expr::SIG_COUNT]);
        s.0[Signals::TIME] = time;
        s.0[Signals::DT] = dt;
        s
    }

    #[test]
    fn the_particle_sheet_builds_exactly_once() {
        let mut e = headless("particles", &[("n", 4000.0)], &[], 1).unwrap();
        let mut mesh = FxMesh::default();
        assert!(e.regen(0.016, &sig_at(0.0, 0.016), &mut mesh));
        assert_eq!(mesh.vertex_count(), 4000 * 4);
        assert!(!e.regen(0.016, &sig_at(0.1, 0.016), &mut mesh), "a static sheet must not rebuild");
        assert!(e.error.is_none(), "{:?}", e.error);
    }

    #[test]
    fn ribbons_regen_every_frame_with_stable_capacity_and_move() {
        let mut e = headless("ribbons", &[], &[], 11).unwrap();
        let mut mesh = FxMesh::default();
        assert!(e.regen(0.016, &sig_at(0.0, 0.016), &mut mesh));
        let len = mesh.verts.len();
        assert!(len > 0 && e.error.is_none(), "{:?}", e.error);
        let head = mesh.verts[0..3].to_vec();
        assert!(e.regen(0.016, &sig_at(0.016, 0.016), &mut mesh));
        assert_eq!(mesh.verts.len(), len, "the ribbon buffer must be capacity-stable");
        assert_ne!(mesh.verts[0..3], head[..], "the heads move");
        assert!(mesh.verts.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn the_tunnel_and_the_terrain_build_their_geometry() {
        let mut mesh = FxMesh::default();
        let mut e = headless("tunnel", &[], &[], 1).unwrap();
        assert!(e.regen(0.016, &sig_at(0.0, 0.016), &mut mesh));
        assert!(e.error.is_none(), "{:?}", e.error);
        // 720 rings of 22 sides, two triangles a quad.
        assert_eq!(mesh.triangle_count(), 720 * 22 * 2);
        assert!(mesh.verts.iter().all(|v| v.is_finite()));
        let mut e = headless("heightmap", &[("res", 64.0)], &[], 1).unwrap();
        assert!(e.regen(0.016, &sig_at(0.0, 0.016), &mut mesh));
        assert!(e.error.is_none(), "{:?}", e.error);
        // 64 rows of 65 columns, and the sun's quad.
        assert_eq!(mesh.triangle_count(), 64 * 64 * 2 + 2);
    }

    #[test]
    fn emitters_draw_what_a_script_spawns_for_its_life() {
        let mut e = headless("emitters", &[("particles", 256.0)], &[], 1).unwrap();
        let mut mesh = FxMesh::default();
        e.regen(0.016, &sig_at(0.0, 0.016), &mut mesh);
        assert!(e.error.is_none(), "{:?}", e.error);
        // Only the idle frame's invisible spark (size 0).
        assert_eq!(mesh.triangle_count(), 2);
        // One burst (24 words: kind slot pos vel life speed seed size
        // fraction gravity stagger spread colour colour2).
        let spawn = [0.0, 3.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 5.0, 2.0, 0.2, 1.0, 1.0, 0.0, 1.0, 1.0, 0.5, 0.2, 1.0, 0.2, 0.4, 1.0, 1.0];
        e.set_input("spawns", spawn.iter().map(|v: &f32| v.to_bits()).collect());
        e.set_param("spawns_count", 1.0);
        e.regen(0.016, &sig_at(0.016, 0.016), &mut mesh);
        // The host's records are one frame's (a kit with `script:` drops
        // them itself; this headless kit has none).
        e.set_input("spawns", Vec::new());
        e.set_param("spawns_count", 0.0);
        for k in 2..10 {
            e.regen(0.016, &sig_at(k as f32 * 0.016, 0.016), &mut mesh);
        }
        assert!(e.error.is_none(), "{:?}", e.error);
        assert!(mesh.triangle_count() >= 256 * 2, "{}", mesh.triangle_count());
        assert_eq!(e.buffer_word("live", 0), Some(1.0));
        // Its life (1 s) runs out (the per-frame mesh keeps its high-water
        // size: what is left is padding).
        for k in 10..90 {
            e.regen(0.016, &sig_at(k as f32 * 0.016, 0.016), &mut mesh);
        }
        assert_eq!(e.buffer_word("live", 0), Some(0.0));
        let real = mesh.idx.chunks(3).filter(|t| !(t[0] == t[1] && t[1] == t[2])).count();
        assert_eq!(real, 2, "only the idle spark and padding are left");
    }
}
