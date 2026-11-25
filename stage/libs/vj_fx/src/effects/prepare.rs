//! Geometry preparation off the UI thread.
//!
//! An [`Engine`] and an [`FxMesh`] are plain owned data: no `Cx`, no VM, no
//! GPU handle. The first `regen` of a built-once engine is where its whole
//! cost is (an L-system can emit tens of thousands of segments), so a live
//! host takes the engine out of a parsed document, builds it here on a
//! worker, and installs the result with
//! [`super::view::VjFxView::install_prebuilt`]. The engine comes back with
//! the mesh: several engines keep what they learned while building (the
//! tunnel's sampled camera path, an L-system's framing).

use super::engines::Engine;
use makepad_geom3d::fx_mesh::{FxMesh, VERT_FLOATS};
use makepad_widgets::*;

pub struct Prebuilt {
    pub engine: Engine,
    pub mesh: FxMesh,
    /// The mesh's bounding box, when it has vertices.
    pub bounds: Option<(Vec3f, Vec3f)>,
    /// The mesh is rebuilt every frame: its size is only known as it runs,
    /// so a host charges what it built and what it grows to, and holds it
    /// to a bound ([`clip_mesh`]).
    pub per_frame: bool,
}

impl Prebuilt {
    /// Bytes of GPU geometry the first build takes.
    pub fn built_bytes(&self) -> u64 {
        ((self.mesh.verts.len() + self.mesh.idx.len()) * 4) as u64
    }
}

/// The most bytes a mesh rebuilt every frame may take unless its host sets
/// another bound: the most one live unit may build.
pub const MAX_PER_FRAME_MESH_BYTES: usize = 64 << 20;

/// Hold a rebuilt mesh to `cap` bytes of vertices and indices: the tail
/// goes (whole triangles whose vertices are all kept) when a frame builds
/// more than the host allows. True when something was cut.
pub fn clip_mesh(mesh: &mut FxMesh, cap: usize) -> bool {
    if (mesh.verts.len() + mesh.idx.len()) * 4 <= cap {
        return false;
    }
    let mut keep = mesh.verts.len() / VERT_FLOATS;
    loop {
        let tris = mesh.idx.chunks(3).take_while(|t| t.iter().all(|i| (*i as usize) < keep)).count();
        if (keep * VERT_FLOATS + tris * 3) * 4 <= cap || keep == 0 {
            mesh.idx.truncate(tris * 3);
            mesh.verts.truncate(keep * VERT_FLOATS);
            return true;
        }
        keep = keep * 9 / 10 / 4 * 4;
    }
}

/// Run the engine's first build. For an engine without geometry (`screen`)
/// this is a no-op that returns an empty mesh.
pub fn prebuild(mut engine: Engine) -> Prebuilt {
    let mut mesh = FxMesh::default();
    engine.regen(0.0, &super::expr::Signals([0.0; super::expr::SIG_COUNT]), &mut mesh);
    let per_frame = matches!(&engine, Engine::Kit(e) if e.mesh_per_frame());
    let mut bounds = None;
    if !mesh.verts.is_empty() {
        let mut min = vec3f(f32::MAX, f32::MAX, f32::MAX);
        let mut max = vec3f(f32::MIN, f32::MIN, f32::MIN);
        for vertex in mesh.verts.chunks(VERT_FLOATS) {
            min.x = min.x.min(vertex[0]);
            min.y = min.y.min(vertex[1]);
            min.z = min.z.min(vertex[2]);
            max.x = max.x.max(vertex[0]);
            max.y = max.y.max(vertex[1]);
            max.z = max.z.max(vertex[2]);
        }
        bounds = Some((min, max));
    }
    Prebuilt { engine, mesh, bounds, per_frame }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quads(n: usize) -> FxMesh {
        let mut mesh = FxMesh::default();
        for q in 0..n as u32 {
            let a = mesh.push_vert(vec3(0.0, 0.0, 0.0), q as f32, vec3(0.0, 0.0, 1.0), 0.0, vec2(0.0, 0.0), 0.0, 0.0);
            let (b, c, d) = (
                mesh.push_vert(vec3(1.0, 0.0, 0.0), q as f32, vec3(0.0, 0.0, 1.0), 0.0, vec2(1.0, 0.0), 0.0, 0.0),
                mesh.push_vert(vec3(1.0, 1.0, 0.0), q as f32, vec3(0.0, 0.0, 1.0), 0.0, vec2(1.0, 1.0), 0.0, 0.0),
                mesh.push_vert(vec3(0.0, 1.0, 0.0), q as f32, vec3(0.0, 0.0, 1.0), 0.0, vec2(0.0, 1.0), 0.0, 0.0),
            );
            mesh.push_quad(a, b, c, d);
        }
        mesh
    }

    #[test]
    fn a_mesh_over_its_bound_is_cut_to_whole_triangles_under_it() {
        let mut mesh = quads(100);
        let whole = (mesh.verts.len() + mesh.idx.len()) * 4;
        assert!(!clip_mesh(&mut mesh, whole), "at the bound nothing is cut");
        assert!(clip_mesh(&mut mesh, whole / 3));
        assert!((mesh.verts.len() + mesh.idx.len()) * 4 <= whole / 3);
        assert!(!mesh.idx.is_empty() && mesh.idx.len() % 3 == 0);
        let verts = (mesh.verts.len() / VERT_FLOATS) as u32;
        assert!(mesh.idx.iter().all(|i| *i < verts), "every kept triangle's vertices are kept");
        assert!(clip_mesh(&mut mesh, 0));
        assert!(mesh.verts.is_empty() && mesh.idx.is_empty());
    }

    #[test]
    fn a_build_is_charged_what_it_built() {
        let mesh = quads(10);
        let built = ((mesh.verts.len() + mesh.idx.len()) * 4) as u64;
        let prebuilt = Prebuilt { engine: Engine::Taken, mesh, bounds: None, per_frame: true };
        assert_eq!(prebuilt.built_bytes(), built);
    }
}
