//! Live clay in part-local millimetres. A single worker owns replay and meshing.
//! Both viewport passes share the resident geometry for each dirty chunk.
use super::*;
use crate::tools::sculpt;
use fab_sdf_engine::clay_gpu::{ClayGpuReplayResult, ClayGpuRunner, ClayMaterializeRequest, ClayReplayPlan, ClayReplayRequest, GPU_MATERIALIZE_THRESHOLD, GPU_REPLAY_DAB_THRESHOLD};
use fab_sdf_engine::gpu_jobs::JobClass;
use makepad_csg_sdf::clay::{
    affected_mesh_bricks, apply_rigid, apply_rigid_dir, chunk_of_brick, decode_oct_normal, dirty_chunks, region_brick_coords, stroke_op_to_clay, AnchorStatus,
    ClayAnchor, ClayBrickEntry, ClayBrickMesh, ClayBrushOp, ClayDab, ClayIsland, ClayReplayBrick, BAND_HALF_CELLS, DEFAULT_PITCH_MM, IDENTITY_RIGID,
};
use makepad_csg_sdf::clay_regen::{execute_tier3_partial_replay, LocalBaseField, Tier3ReplayPlan, TriMesh};
use makepad_csg_sdf::strokes::{StrokeOp, Strokes};
use makepad_csg_sdf::{distance, SdfNode, SdfShape};
use makepad_widgets_core::makepad_platform::thread::ThreadOptions;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::{mpsc, Mutex};
use std::time::Instant;

type Coord = [i32; 3];
type Frame = [[f64; 4]; 3];
type ShapeKey = [u8; 32];
/// A brick a replay's sprays painted without making it: its colour and its finish texels.
type SprayedBrick = (Coord, Option<Box<[[u8; 4]; 512]>>, Option<Box<[[u8; 4]; 512]>>);

script_mod! {
    use mod.prelude.fab.*
    use mod.math.*
    use mod.shader.*
    use mod.draw
    mod.fab_clay_geom = {
        Vertex: #(vertex_pod(vm))
        Geom: #(placeholder(vm))
    }
    mod.draw.DrawFabClay = mod.std.set_type_default() do #(DrawFabClay::script_shader(vm)){
        alpha_blend: false
        depth_write: true
        cull_mode: @None
        vertex_pos: vertex_position(vec4f)
        fb0: fragment_output(0, vec4f)
        draw_call: uniform_buffer(draw.DrawCallUniforms)
        draw_pass: uniform_buffer(draw.DrawPassUniforms)
        draw_list: uniform_buffer(draw.DrawListUniforms)
        geom: vertex_buffer(mod.fab_clay_geom.Vertex, mod.fab_clay_geom.Geom)
        v_view: varying(vec3f)
        v_normal: varying(vec3f)
        v_vnormal: varying(vec3f)
        v_color: varying(vec4f)
        // roughness, metallic
        v_finish: varying(vec2f)
        // The sun's direction and the world's up, in view space.
        v_light: varying(vec3f)
        v_up: varying(vec3f)
        u_sun_dir: uniform(vec4(0.35, -0.45, 0.8, 1.0))
        u_sun_color: uniform(vec4(0.72, 0.72, 0.72, 1.0))
        u_sun_sky: uniform(vec4(0.28, 0.28, 0.28, 0.0))
        u_sun_ground: uniform(vec4(0.28, 0.28, 0.28, 0.0))
        vertex: fn() {
            let p = vec4(self.geom.pos, 1.0)
            var wp = vec3(dot(self.row0, p), dot(self.row1, p), dot(self.row2, p)) * 0.001
            let n = self.geom.normal
            var wn = normalize(self.n0.xyz * n.x + self.n1.xyz * n.y + self.n2.xyz * n.z)
            self.v_normal = wn
            self.v_color = self.geom.color
            self.v_finish = vec2(self.geom.roughness, self.geom.metallic)
            var sun = normalize(self.u_sun_dir.xyz)
            var up = vec3(0.0, 0.0, 1.0)
            if self.space.x > 0.5 {
                wp = vec3(wp.x, wp.z, 0.0 - wp.y)
                wn = vec3(wn.x, wn.z, 0.0 - wn.y)
                sun = vec3(sun.x, sun.z, 0.0 - sun.y)
                up = vec3(0.0, 1.0, 0.0)
            }
            let view4 = self.draw_pass.camera_view * vec4(wp, 1.0)
            self.v_view = view4.xyz
            self.v_vnormal = (self.draw_pass.camera_view * vec4(wn, 0.0)).xyz
            self.v_light = (self.draw_pass.camera_view * vec4(sun, 0.0)).xyz
            self.v_up = (self.draw_pass.camera_view * vec4(up, 0.0)).xyz
            let clip = self.draw_pass.camera_projection * view4
            self.vertex_pos = vec4(clip.xyz - vec3(0.0, 0.0, 0.0000001 * clip.w), clip.w)
        }
        pixel: fn() -> vec4f {
            var n = normalize(self.v_normal)
            var nv = normalize(self.v_vnormal)
            if dot(nv, self.v_view) > 0.0 {
                n = 0.0 - n
                nv = 0.0 - nv
            }
            // Toward the eye: along the pixel's ray, or up the view's axis orthographic.
            let persp = clamp((self.draw_pass.camera_projection * vec4(0.0, 0.0, -1.0, 0.0)).w, 0.0, 1.0)
            let v = normalize(vec3(0.0, 0.0, 1.0 - persp) - self.v_view * persp)
            let rough = clamp(self.v_finish.x, 0.06, 1.0)
            let metal = clamp(self.v_finish.y, 0.0, 1.0)
            let base = self.v_color.xyz
            let albedo = pow(max(base, vec3(0.0, 0.0, 0.0)), vec3(2.2, 2.2, 2.2))
            let l = normalize(self.u_sun_dir.xyz)
            let ndl = max(dot(n, l), 0.0)
            let ndv = max(dot(nv, v), 0.0001)
            let h = normalize(normalize(self.v_light) + v)
            let ndh = max(dot(nv, h), 0.0)
            let vdh = max(dot(v, h), 0.0)
            // Cook-Torrance: the GGX lobe, Smith-Schlick visibility, Schlick's Fresnel.
            let a = rough * rough
            let a2 = a * a
            let lobe = ndh * ndh * (a2 - 1.0) + 1.0
            let k = a * 0.5
            let spec = a2 / (3.14159265 * lobe * lobe * 4.0 * (ndl * (1.0 - k) + k) * (ndv * (1.0 - k) + k))
            let f0 = mix(vec3(0.04, 0.04, 0.04), albedo, metal)
            let fresnel = f0 + (vec3(1.0, 1.0, 1.0) - f0) * pow(1.0 - vdh, 5.0)
            let hemi = mix(self.u_sun_ground.xyz, self.u_sun_sky.xyz, clamp(n.z * 0.5 + 0.5, 0.0, 1.0))
            // The mirrored ray reads the same two-colour hemisphere; a rough face reflects less
            // of it at a grazing angle.
            let up = clamp(2.0 * ndv * n.z - dot(v, normalize(self.v_up)), -1.0, 1.0)
            let env = mix(self.u_sun_ground.xyz, self.u_sun_sky.xyz, up * 0.5 + 0.5)
            let gloss = 1.0 - rough
            let fresnel_env = f0 + (max(vec3(gloss, gloss, gloss), f0) - f0) * pow(1.0 - ndv, 5.0)
            let diffuse = albedo * (1.0 - metal) * (hemi + self.u_sun_color.xyz * ndl)
            let lit = (diffuse + fresnel * spec * ndl * self.u_sun_color.xyz + fresnel_env * env) * self.u_sun_dir.w
            if self.u_sun_color.w < 0.5 {
                return vec4(lit, 1.0)
            }
            let mapped = clamp(
                (lit * (lit * 2.51 + vec3(0.03, 0.03, 0.03)))
                    / (lit * (lit * 2.43 + vec3(0.59, 0.59, 0.59)) + vec3(0.14, 0.14, 0.14)),
                vec3(0.0, 0.0, 0.0),
                vec3(1.0, 1.0, 1.0)
            )
            return vec4(pow(mapped, vec3(0.4545454, 0.4545454, 0.4545454)), 1.0)
        }

        fragment: fn() {
            self.fb0 = self.pixel()
        }
    }


    mod.draw.DrawFabClayAux = mod.std.set_type_default() do #(DrawFabClayAux::script_shader(vm)){
        ..mod.draw.DrawFabClay
        color_format: @Rgba32F
        oct_encode: fn(n: vec3f) -> vec2f {
            let l1 = abs(n.x) + abs(n.y) + abs(n.z)
            if l1 < 0.00000001 {
                return vec2(0.0, 0.0)
            }
            let e = n / l1
            if e.z >= 0.0 {
                return vec2(e.x, e.y)
            }
            let sx = step(0.0, e.x) * 2.0 - 1.0
            let sy = step(0.0, e.y) * 2.0 - 1.0
            return vec2((1.0 - abs(e.y)) * sx, (1.0 - abs(e.x)) * sy)
        }
        pixel: fn() -> vec4f {
            var n = normalize(self.v_vnormal)
            // toward the pixel's ray: from the eye, or down the view's axis orthographic
            let persp = clamp((self.draw_pass.camera_projection * vec4(0.0, 0.0, -1.0, 0.0)).w, 0.0, 1.0)
            if dot(n, self.v_view * persp + vec3(0.0, 0.0, persp - 1.0)) > 0.0 {
                n = 0.0 - n
            }
            let e = self.oct_encode(n)
            return vec4(length(self.v_view), e.x, e.y, 16000008.0 + 8.0 * floor(self.space.y + 0.5))
        }
    }
}

// The scalars occupy the std140 gaps after each vec3 (roughness, metallic).
#[repr(C)]
#[derive(Clone, Script, ScriptHook)]
pub struct ClayGpuVertex {
    #[live]
    pub pos: Vec3f,
    #[live]
    pub roughness: f32,
    #[live]
    pub normal: Vec3f,
    #[live]
    pub metallic: f32,
    #[live]
    pub color: Vec4f,
}
const _: () = assert!(std::mem::size_of::<ClayGpuVertex>() == 48);

fn vertex_pod(vm: &mut ScriptVm) -> ScriptValue {
    let v = ClayGpuVertex::script_pod(vm).expect("ClayGpuVertex pod");
    vm.heap_mut().pod_type_name_set(v, id_lut!(ClayGpuVertex));
    v.into()
}

fn placeholder(vm: &mut ScriptVm) -> ScriptValue {
    let id = vm.cx_mut().shared_geometry(id!(FabClayGeometry), |cx| {
        let g = Geometry::new(cx);
        g.update(cx, vec![0, 1, 2], vec![0.0; 36]);
        g
    });
    Geometry::new_borrowed(id).into_script_handle(vm)
}

macro_rules! clay_draw {
    ($name:ident) => {
        #[derive(Script, ScriptHook, Debug)]
        #[repr(C)]
        pub struct $name {
            #[deref]
            pub draw_vars: DrawVars,
            #[live]
            pub row0: Vec4f,
            #[live]
            pub row1: Vec4f,
            #[live]
            pub row2: Vec4f,
            #[live]
            pub n0: Vec4f,
            #[live]
            pub n1: Vec4f,
            #[live]
            pub n2: Vec4f,
            #[live]
            pub space: Vec4f,
        }
        impl $name {
            fn place(&mut self, frame: Frame, inverse: Frame, code: f32, lit: bool) {
                let row = |r: [f64; 4]| vec4(r[0] as f32, r[1] as f32, r[2] as f32, r[3] as f32);
                [self.row0, self.row1, self.row2] = frame.map(row);
                [self.n0, self.n1, self.n2] = inverse.map(row);
                self.space = vec4(u32::from(lit) as f32, code, 0., 0.);
            }
            fn draw(&mut self, cx: &mut CxDraw, g: &Geometry) {
                self.draw_vars.geometry_id = Some(g.geometry_id());
                if self.draw_vars.can_instance() {
                    let area = cx.add_instance(&mut self.draw_vars);
                    self.draw_vars.area = cx.update_area_refs(self.draw_vars.area, area);
                }
            }
        }
    };
}
clay_draw!(DrawFabClay);
clay_draw!(DrawFabClayAux);

fn grid(op: StrokeOp) -> bool {
    matches!(op, StrokeOp::ClayAdd | StrokeOp::ClayCarve | StrokeOp::Smooth | StrokeOp::Flatten | StrokeOp::Spraypaint { .. } | StrokeOp::Grab | StrokeOp::SurfaceFollow)
}

pub(super) fn routed(part: &PlatePart, drafts: &[&sculpt::Stroke]) -> bool {
    part.sdf
        .as_ref()
        .is_some_and(|s| matches!(s.shape.sculpt_root(), SdfNode::Clay { .. }) || drafts.iter().any(|d| grid(d.op) || d.color.is_some() || d.finish.is_some()))
}

#[derive(Clone)]
struct Base {
    object: String,
    key: ShapeKey,
    shape: Arc<SdfShape>,
    to_printer: Frame,
    albedo: [f32; 3],
    pitch: f32,
    epoch: u64,
}

/// A partial replay for a part's clay after its body changed under it: the strokes of `plan`
/// replayed on `mesh` in the plan's bricks, in the background.
pub struct Tier3Job {
    pub object: String,
    /// The key of the part's field holding the transferred island the plan was made for.
    pub tier2_key: ShapeKey,
    pub mesh: Arc<TriMesh>,
    pub strokes: Arc<Strokes>,
    pub plan: Tier3ReplayPlan,
}

/// `a * b`: `b`, then `a`.
fn mul_affine(a: Frame, b: Frame) -> Frame {
    std::array::from_fn(|r| std::array::from_fn(|c| a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c] + if c == 3 { a[r][3] } else { 0. }))
}

/// The inverse of `printer_from_model * from_canonical`, from the two inverses.
fn mul_linear_inv(model_from_printer: Frame, to_canonical: Frame) -> Frame {
    mul_affine(to_canonical, model_from_printer)
}

enum ClayCmd {
    SyncBase(Base),
    /// The part's anchor face moved and nothing else did: the same bricks and meshes under a
    /// new base and pose.
    Transport(Base),
    RegenTier3 {
        object: String,
        epoch: u64,
        tier2_key: ShapeKey,
        mesh: Arc<TriMesh>,
        strokes: Arc<Strokes>,
        plan: Tier3ReplayPlan,
    },
    HoverPrewarm {
        object: String,
        epoch: u64,
        point: [f64; 3],
        radius: f64,
    },
    /// Pristine base bricks sampled elsewhere (the GPU's bulk materialize) for the cursor's
    /// neighbourhood: they join the hover cache a dab reads, and publish nothing.
    InstallWarmBricks {
        object: String,
        epoch: u64,
        pitch: f32,
        coords: Vec<Coord>,
        entries: Vec<ClayBrickEntry>,
    },
    /// A legacy stroke log replayed elsewhere (the GPU's bulk replay) for the field keyed
    /// `key`: kept for the part's first dab, which takes it in place of replaying the log
    /// here. It publishes nothing (a hover alone never changes what is drawn), and it outlives
    /// the part's preview, so a cursor that comes back asks for no second replay.
    InstallGpuReplay {
        object: String,
        key: ShapeKey,
        pitch: f32,
        bricks: Vec<ClayReplayBrick>,
        sprayed: Vec<SprayedBrick>,
    },
    /// The part's field moved on, or the part left the plate: its kept replay goes.
    ForgetReplay(String),
    ApplyDabs {
        object: String,
        epoch: u64,
        draft: u64,
        dabs: Vec<ClayDab>,
        finish: bool,
    },
    ClearPreview(String),
    #[cfg(test)]
    InspectWarm(mpsc::Sender<usize>),
}

// For each chunk, 512 brick flags. Only hide the base strictly inside the
// materialized collar. A deleted surface still needs this mask.
type Mask = [u16; 32];
struct ChunkUpdate {
    coord: Coord,
    vertices: Vec<f32>,
    indices: Vec<u32>,
    mask: Mask,
}
struct ClayChunkDelta {
    object: String,
    base_key: ShapeKey,
    epoch: u64,
    revision: u64,
    to_printer: Frame,
    updated_chunks: Vec<ChunkUpdate>,
    /// For a transported island, every mask in the part's frame ([`BrickOccupancy::transformed_part_masks`]):
    /// they replace the chunks' own, which are canonical.
    part_masks: Option<BTreeMap<Coord, Mask>>,
    live: LiveSdf,
    finished: Option<u64>,
    active_bounds_mm: Option<([f32; 3], [f32; 3])>,
    dab_ms: f64,
    mesh_ms: f64,
    /// The island is its transfer's partial replay with nothing drawn on it since: its
    /// bricks' and colours' signatures, as the committed field of that replay will have them.
    tier3_sig: Option<(u64, u64)>,
}

/// Occupied bricks, in eight x bits per row. Matches island.bricks membership,
/// including solid and exterior entries. The eroded mask for a new upload can
/// then read its complete halo without a thousand independent HAMT traversals.
#[derive(Default)]
struct BrickOccupancy(HashMap<Coord, [u8; 64]>);

impl BrickOccupancy {
    fn set(&mut self, b: Coord, occupied: bool) {
        let c = chunk_of_brick(b);
        let [x, y, z] = b.map(|x| x.rem_euclid(8) as usize);
        if occupied {
            self.0.entry(c).or_insert([0; 64])[y + 8 * z] |= 1 << x;
        } else if let Some(rows) = self.0.get_mut(&c) {
            rows[y + 8 * z] &= !(1 << x);
            if rows.iter().all(|&row| row == 0) {
                self.0.remove(&c);
            }
        }
    }

    fn brick_mask(&self, chunk: Coord) -> Mask {
        let neighbors: [&[u8; 64]; 27] = std::array::from_fn(|i| {
            let at = [
                chunk[0] + (i % 3) as i32 - 1,
                chunk[1] + (i / 3 % 3) as i32 - 1,
                chunk[2] + (i / 9) as i32 - 1,
            ];
            self.0.get(&at).unwrap_or(&[0; 64])
        });
        let mut rows = [[0u16; 10]; 10];
        for (z, plane) in rows.iter_mut().enumerate() {
            for (y, row) in plane.iter_mut().enumerate() {
                let left = 3 * ((y + 7) >> 3) + 9 * ((z + 7) >> 3);
                let idx = ((y + 7) & 7) + 8 * ((z + 7) & 7);
                let bits = u16::from(neighbors[left][idx] >> 7)
                    | (u16::from(neighbors[left + 1][idx]) << 1)
                    | (u16::from(neighbors[left + 2][idx] & 1) << 9);
                *row = bits & (bits >> 1) & (bits >> 2);
            }
        }
        let mut mask = [0; 32];
        for z in 0..8 {
            for y in 0..8 {
                let mut inside = 255;
                for plane in &rows[z..z + 3] {
                    for &row in &plane[y..y + 3] {
                        inside &= row;
                    }
                }
                mask[z * 4 + y / 2] |= inside << (8 * (y % 2));
            }
        }
        mask
    }

    /// The masks of a transported island, by chunk and brick of the part's frame (what the base
    /// surface's shader indexes): a part brick is masked only when all eight of its corners
    /// map, by `to_canonical`, into canonical bricks that [`Self::brick_mask`] masks (occupied
    /// with all their neighbours). A cube is no wider than a brick, so it then lies wholly in
    /// occupied bricks: the base is hidden nowhere the clay does not cover it, and no shader
    /// changes. Cost: the part bricks of the moved box, eight lookups each.
    fn transformed_part_masks(&self, from_canonical: &Frame, to_canonical: &Frame, pitch: f32) -> BTreeMap<Coord, Mask> {
        let edge = 8. * f64::from(pitch);
        let mut eroded: HashMap<Coord, Mask> = HashMap::new();
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for (&chunk, rows) in &self.0 {
            if rows.iter().all(|&r| r == 0) {
                continue;
            }
            let mask = self.brick_mask(chunk);
            if mask.iter().all(|&bits| bits == 0) {
                continue;
            }
            eroded.insert(chunk, mask);
            for corner in 0..8 {
                let c: [f64; 3] = std::array::from_fn(|k| f64::from((chunk[k] + ((corner >> k) & 1)) * 8) * edge);
                let q = apply_rigid(from_canonical, c);
                for k in 0..3 {
                    lo[k] = lo[k].min(q[k]);
                    hi[k] = hi[k].max(q[k]);
                }
            }
        }
        let mut out: BTreeMap<Coord, Mask> = BTreeMap::new();
        if eroded.is_empty() {
            return out;
        }
        let masked = |b: Coord| {
            let [x, y, z] = b.map(|v| v.rem_euclid(8) as usize);
            eroded.get(&chunk_of_brick(b)).is_some_and(|m| (m[z * 4 + y / 2] >> (8 * (y % 2) + x)) & 1 != 0)
        };
        let (first, last) = (lo.map(|v| (v / edge).floor() as i32), hi.map(|v| (v / edge).ceil() as i32));
        for z in first[2]..last[2] {
            for y in first[1]..last[1] {
                for x in first[0]..last[0] {
                    let b = [x, y, z];
                    let inside = (0..8).all(|corner| {
                        let c: [f64; 3] = std::array::from_fn(|k| f64::from(b[k] + ((corner >> k) & 1)) * edge);
                        masked(apply_rigid(to_canonical, c).map(|v| (v / edge).floor() as i32))
                    });
                    if inside {
                        let [bx, by, bz] = b.map(|v| v.rem_euclid(8) as usize);
                        out.entry(chunk_of_brick(b)).or_insert([0; 32])[bz * 4 + by / 2] |= 1 << (8 * (by % 2) + bx);
                    }
                }
            }
        }
        out
    }
}

/// The part's own colour as the clay mesh bakes it under the painted clay.
fn base_rgba(albedo: [f32; 3]) -> [u8; 4] {
    let [r, g, b] = albedo.map(|c| (c.clamp(0., 1.) * 255.).round() as u8);
    [r, g, b, 255]
}

/// A baked vertex colour as the shader reads it: the part's own albedo exactly where no clay
/// is painted, so an unpainted part draws as it did.
fn shown_color(rgba: [u8; 4], own: [u8; 4], albedo: [f32; 3]) -> [f32; 4] {
    let alpha = f32::from(rgba[3]) / 255.;
    if rgba[..3] == own[..3] {
        let [r, g, b] = albedo;
        return [r, g, b, alpha];
    }
    let [r, g, b] = [rgba[0], rgba[1], rgba[2]].map(|c| f32::from(c) / 255.);
    [r, g, b, alpha]
}

/// A baked vertex finish as the shader reads it: roughness and metallic over 0..1.
fn shown_finish(uv: [u16; 2]) -> [f32; 2] {
    uv.map(|c| f32::from(c) / 65535.)
}

/// One brick's packed vertices, and its extracted mesh: a colour-only dab bakes the mesh's
/// colours and finish anew and repacks them, with no extraction.
struct CachedBrickMesh {
    vertices: Vec<f32>,
    mesh: ClayBrickMesh,
}

impl CachedBrickMesh {
    fn new(mesh: ClayBrickMesh, albedo: [f32; 3]) -> Self {
        let mut vertices = Vec::with_capacity(mesh.vertices.len() * 12);
        let own = base_rgba(albedo);
        for v in &mesh.vertices {
            let [x, y, z] = v.pos;
            let [nx, ny, nz] = decode_oct_normal(v.oct_normal);
            let [r, g, b, a] = shown_color(v.rgba, own, albedo);
            let [roughness, metallic] = shown_finish(v.uv);
            vertices.extend_from_slice(&[x, y, z, roughness, nx, ny, nz, metallic, r, g, b, a]);
        }
        Self { vertices, mesh }
    }

    /// Bake the colours and the finish anew from `island`. Returns whether any vertex changed.
    fn recolor(&mut self, island: &ClayIsland, albedo: [f32; 3]) -> bool {
        let before: Vec<([u8; 4], [u16; 2])> = self.mesh.vertices.iter().map(|v| (v.rgba, v.uv)).collect();
        let own = base_rgba(albedo);
        island.recolor_brick_mesh(own, &mut self.mesh);
        let mut changed = false;
        for ((v, was), packed) in self.mesh.vertices.iter().zip(before).zip(self.vertices.chunks_exact_mut(12)) {
            if (v.rgba, v.uv) != was {
                packed[8..].copy_from_slice(&shown_color(v.rgba, own, albedo));
                [packed[3], packed[7]] = shown_finish(v.uv);
                changed = true;
            }
        }
        changed
    }
}

struct Working {
    occupancy: BrickOccupancy,
    brick_cache: HashMap<Coord, CachedBrickMesh>,
    chunk_bricks: HashMap<Coord, BTreeSet<Coord>>,
    // The first update to a resident clay chunk must include its committed surface.
    seeded_chunks: Option<BTreeSet<Coord>>,
    base: Base,
    island: ClayIsland,
    warm: ClayIsland,
    // Press starts with a sphere. When the second point comes, cold replay uses
    // only the first segment. Roll the provisional sphere back before extending.
    singleton: Option<ClayIsland>,
    // The island as the open surface follow gesture found it: every dab of the gesture lifts
    // that surface, as the cold replay's does.
    stroke_start: Option<ClayIsland>,
    dirty: BTreeSet<Coord>,
    // The bricks the open gesture has recoloured: rolled back with the provisional sphere.
    color_dirty: BTreeSet<Coord>,
    // Surface extractions so far: a colour-only dab adds none.
    extractions: usize,
    active: Option<u64>,
    finished: Option<u64>,
    replay_legacy: bool,
    /// The legacy log replayed in bulk before any dab ([`ClayCmd::InstallGpuReplay`]): the
    /// first dab's island, in place of the replay it would run here.
    preplayed_legacy: Option<ClayIsland>,
    revision: u64,
    points: Strokes,
    /// Set by a partial replay, until a dab writes the island ([`ClayChunkDelta::tier3_sig`]).
    tier3_sig: Option<(u64, u64)>,
}
/// Bricks the hover cache holds before an install starts it afresh: installs add to it, and a
/// cursor that wanders would otherwise keep every neighbourhood it passed.
const WARM_BRICKS: usize = 4096;

/// How far round the cursor a dab of `radius` reads the base (canonical mm).
fn hover_reach(radius: f64, pitch: f32) -> f64 {
    radius * 1.45 + f64::from(BAND_HALF_CELLS * pitch)
}

fn underlying(shape: &SdfShape) -> &SdfNode {
    match shape.sculpt_root() {
        SdfNode::Sculpt { of, .. } | SdfNode::Clay { of, .. } => of,
        node => node,
    }
}
fn value(node: &SdfNode, [x, y, z]: [f64; 3]) -> f64 {
    distance(node, makepad_csg_math::Vec3d::new(x, y, z))
}

impl Working {
    fn new(base: Base) -> Self {
        let island = match base.shape.sculpt_root() {
            SdfNode::Clay { island, .. } => island.as_ref().clone(),

            _ => ClayIsland::new(base.pitch),
        };
        let mut occupancy = BrickOccupancy::default();
        for (coord, _) in island.bricks.iter() {
            occupancy.set(coord, true);
        }
        Self {
            occupancy,
            brick_cache: HashMap::new(),
            chunk_bricks: HashMap::new(),
            seeded_chunks: matches!(base.shape.sculpt_root(), SdfNode::Clay { .. }).then(BTreeSet::new),
            warm: ClayIsland::new(island.pitch),
            replay_legacy: matches!(base.shape.sculpt_root(), SdfNode::Sculpt { .. }),
            preplayed_legacy: None,
            finished: None,
            base,
            island,
            singleton: None,
            stroke_start: None,
            dirty: BTreeSet::new(),
            color_dirty: BTreeSet::new(),
            extractions: 0,
            active: None,
            revision: 0,
            points: Strokes::default(),
            tier3_sig: None,
        }
    }

    fn prewarm(&mut self, p: [f64; 3], radius: f64) {
        let reach = hover_reach(radius, self.island.pitch);
        // Keep only the latest cursor neighbourhood. Seed it from the previous
        // one through apply_dab_cached's same pristine-brick store.
        let root = underlying(&self.base.shape);
        // The island's lattice is canonical: a moved island warms round the cursor's canonical place.
        let (from, moved) = (self.island.from_canonical, !self.island.is_identity_transport);
        let p = if moved { apply_rigid(&self.island.to_canonical, p) } else { p };
        self.warm
            .prewarm_region(p.map(|x| x - reach), p.map(|x| x + reach), &|p| value(root, if moved { apply_rigid(&from, p) } else { p }));
    }

    /// Bricks of this base sampled for the cursor on the GPU join the hover cache. Ones from
    /// another pitch are dropped (the worker's epoch check drops another base's).
    fn install_warm(&mut self, pitch: f32, coords: Vec<Coord>, entries: Vec<ClayBrickEntry>) {
        if self.island.pitch != pitch {
            return;
        }
        if self.warm.bricks.len() + coords.len() > WARM_BRICKS {
            self.warm = ClayIsland::new(self.island.pitch);
        }
        self.warm.install_warm_bricks(coords.into_iter().zip(entries));
    }

    /// The part's state for `base`, with the bulk replay kept for that very field (`replays`,
    /// by part) as its first dab's island. A replay kept for another field of the part goes.
    fn synced(base: Base, replays: &mut HashMap<String, (ShapeKey, ClayIsland)>) -> Self {
        let mut working = Self::new(base);
        match replays.get(&working.base.object) {
            // A clone shares every brick.
            Some((key, island)) if *key == working.base.key && island.pitch == working.base.pitch => working.preplayed_legacy = working.replay_legacy.then(|| island.clone()),
            Some(_) => {
                replays.remove(&working.base.object);
            }
            None => {}
        }
        working
    }

    /// The part's anchor face moved (a Tier 1 regeneration): take the new base and pose. The
    /// bricks, their extracted meshes and the resident chunks are canonical and stay as they
    /// are. Returns whether `base` is this island moved (else it needs a full sync).
    fn transport(&mut self, base: Base) -> bool {
        let SdfNode::Clay { island, .. } = base.shape.sculpt_root() else { return false };
        if base.epoch != self.base.epoch || island.pitch != self.island.pitch {
            return false;
        }
        let (anchor, status) = (island.anchor.clone(), island.anchor_status.clone());
        self.island.set_anchor(anchor.clone(), status.clone());
        if let Some(before) = &mut self.singleton {
            before.set_anchor(anchor, status);
        }
        // The cursor's warm bricks were sampled round the old pose.
        self.warm = ClayIsland::new(self.island.pitch);
        self.base = base;
        true
    }

    /// Replay `plan` on `mesh` ([`execute_tier3_partial_replay`]) and take the refined island.
    /// Returns the bricks whose field and whose colour changed; `None` when cancelled, the
    /// island then as it was.
    fn regen_tier3(&mut self, mesh: &TriMesh, strokes: &Strokes, plan: &Tier3ReplayPlan, cancelled: &dyn Fn() -> bool) -> Option<(Vec<Coord>, Vec<Coord>)> {
        let h = f64::from(self.island.pitch);
        let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
        for b in &plan.replay_bricks {
            for k in 0..3 {
                lo[k] = lo[k].min(f64::from(b[k] * 8) * h);
                hi[k] = hi[k].max(f64::from(b[k] * 8 + 8) * h);
            }
        }
        // A brick, the band and two cells past the bricks: all a replay reads of the base.
        let margin = (10. + f64::from(BAND_HALF_CELLS)) * h;
        let local = LocalBaseField::build(mesh, &self.island.to_canonical, (lo.map(|v| v - margin), hi.map(|v| v + margin)));
        let (island, sdf, color) = execute_tier3_partial_replay(&self.island, &local, strokes, plan, cancelled)?;
        self.island = island;
        self.tier3_sig = Some((self.island.bricks.signature(), self.island.colors.signature()));
        Some((sdf, color))
    }

    /// `touched`: the bricks whose field changed; `recolored`: those whose colour did.
    fn apply(&mut self, draft: u64, dabs: &[ClayDab], finish: bool, touched: &mut BTreeSet<Coord>, recolored: &mut BTreeSet<Coord>) {
        let node = underlying(&self.base.shape);
        // Dabs come in the part's frame; a transported island takes them, and reads the base,
        // in its canonical one.
        let (from, to, moved) = (self.island.from_canonical, self.island.to_canonical, !self.island.is_identity_transport);
        let sample = |p: [f64; 3]| value(node, if moved { apply_rigid(&from, p) } else { p });
        let place = |p: [f64; 3]| if moved { apply_rigid(&to, p) } else { p };
        if !dabs.is_empty() {
            // A stroke on it: no longer the replay's own island.
            self.tier3_sig = None;
        }
        if std::mem::take(&mut self.replay_legacy) {
            if let SdfNode::Sculpt { strokes, .. } = self.base.shape.sculpt_root() {
                // The log replayed in bulk while the cursor hovered, else replayed here.
                self.island = match self.preplayed_legacy.take() {
                    Some(island) => island,
                    None => ClayIsland::from_strokes(self.base.pitch, strokes, &sample),
                };
                // Changing from analytic tubes to ordered grid replay also changes
                // the surface of any earlier strokes, including distant ones.
                touched.extend(self.island.bricks.iter().map(|(coord, _)| coord));
            }
        }
        for &dab in dabs {
            let first = self.active != Some(draft);
            if first {
                self.singleton = Some(self.island.clone());
                self.stroke_start = (dab.op == ClayBrushOp::SurfaceFollow).then(|| self.island.clone());
                self.active = Some(draft);
                self.color_dirty.clear();
                self.points = Strokes::default();
                // Strokes owns FABSTRK2 point quantization and long-segment splitting.
                let op = match dab.op {
                    ClayBrushOp::Raise => StrokeOp::Raise,
                    ClayBrushOp::Lower => StrokeOp::Lower,
                    ClayBrushOp::Crease => StrokeOp::Crease,
                    ClayBrushOp::ClayAdd => StrokeOp::ClayAdd,
                    ClayBrushOp::ClayCarve => StrokeOp::ClayCarve,
                    ClayBrushOp::Smooth => StrokeOp::Smooth,
                    ClayBrushOp::Flatten => StrokeOp::Flatten,
                    ClayBrushOp::Spraypaint => StrokeOp::Spraypaint { slot: 0 },
                    ClayBrushOp::Grab => StrokeOp::Grab,
                    ClayBrushOp::SurfaceFollow => StrokeOp::SurfaceFollow,
                };
                self.points.begin(op, dab.radius, dab.strength);
            } else if let Some(before) = self.singleton.take() {
                self.island = before;
                touched.extend(self.dirty.iter().copied());
                self.dirty.clear();
                recolored.extend(std::mem::take(&mut self.color_dirty));
            }
            let n = self.points.stroke_points(0).len();
            self.points.extend(&[dab.b]);
            let points = self.points.stroke_points(0);
            for k in n..points.len() {
                let canonical = ClayDab {
                    a: place(points[k.saturating_sub(1)]),
                    b: place(points[k]),
                    radius: dab.radius as f32 as f64,
                    strength: dab.strength as f32 as f64,
                    plane: dab.plane.map(|(o, n)| if moved { (apply_rigid(&to, o), apply_rigid_dir(&to, n)) } else { (o, n) }),
                    ..dab
                };
                let dirty = self.island.apply_dab_with_start(&canonical, &sample, Some(&self.warm.bricks), self.stroke_start.as_ref());
                touched.extend(dirty.sdf.iter().copied());
                self.dirty.extend(dirty.sdf);
                recolored.extend(dirty.color.iter().copied());
                self.color_dirty.extend(dirty.color);
            }
        }
        if finish && self.active == Some(draft) {
            let dirty: Vec<_> = std::mem::take(&mut self.dirty).into_iter().collect();
            self.island.redistance_bricks(&dirty, &sample);
            // Redistance updates all data bricks in the 26-neighbour halo.
            for b in dirty {
                for z in -1..=1 {
                    for y in -1..=1 {
                        for x in -1..=1 {
                            let c = [b[0] + x, b[1] + y, b[2] + z];
                            if self.island.bricks.get(c).is_some() {
                                touched.insert(c);
                            }
                        }
                    }
                }
            }
            self.singleton = None;
            self.stroke_start = None;
            self.color_dirty.clear();
            self.active = None;
            self.finished = Some(draft);
        }
    }

    fn chunk(&self, coord: Coord) -> ChunkUpdate {
        let bricks = self.chunk_bricks.get(&coord).into_iter().flatten().map(|b| &self.brick_cache[b]);
        let (nv, ni) = bricks
            .clone()
            .fold((0, 0), |(nv, ni), b| (nv + b.vertices.len(), ni + b.mesh.indices.len()));
        let mut vertices = Vec::with_capacity(nv);
        let mut indices = Vec::with_capacity(ni);
        for b in bricks {
            let offset = (vertices.len() / 12) as u32;
            vertices.extend_from_slice(&b.vertices);
            indices.extend(b.mesh.indices.iter().map(|&i| i + offset));
        }
        ChunkUpdate {
            coord,
            vertices,
            indices,
            mask: self.occupancy.brick_mask(coord),
        }
    }

    /// Remesh the bricks round `touched`; of those round `recolored` that keep their mesh, only
    /// bake the colours anew. Each chunk that changed is packed again.
    fn publish(&mut self, touched: BTreeSet<Coord>, recolored: BTreeSet<Coord>, started: Instant) -> ClayChunkDelta {
        let before_mesh = Instant::now();
        let touched: Vec<_> = touched.into_iter().collect();
        for &b in &touched {
            self.occupancy.set(b, self.island.bricks.get(b).is_some());
        }
        let mut chunks: BTreeSet<_> = dirty_chunks(&touched).into_iter().collect();
        let mut affected = affected_mesh_bricks(&touched);
        // A vertex reads the colour of its brick and the next one up each axis.
        let repaint = affected_mesh_bricks(&recolored.into_iter().collect::<Vec<_>>());
        if let Some(seeded) = &mut self.seeded_chunks {
            // A recoloured chunk of the committed surface is extracted once, like an edited one.
            let resident: BTreeSet<_> = chunks.iter().copied().chain(repaint.iter().map(|&b| chunk_of_brick(b))).collect();
            for &chunk in &resident {
                if seeded.insert(chunk) {
                    let origin = chunk.map(|v| v * 8);
                    for i in 0..512 {
                        affected.push([origin[0] + i % 8, origin[1] + i / 8 % 8, origin[2] + i / 64]);
                    }
                }
            }
            affected.sort_unstable();
            affected.dedup();
        }
        let root = underlying(&self.base.shape);
        let own = base_rgba(self.base.albedo);
        let (from, moved) = (self.island.from_canonical, !self.island.is_identity_transport);
        for &brick in &affected {
            let mesh = self.island.mesh_brick_colored(brick, &|p| value(root, if moved { apply_rigid(&from, p) } else { p }), own);
            self.extractions += 1;
            let chunk = chunk_of_brick(brick);
            if mesh.indices.is_empty() {
                if self.brick_cache.remove(&brick).is_some() {
                    let bricks = self.chunk_bricks.get_mut(&chunk).unwrap();
                    bricks.remove(&brick);
                    if bricks.is_empty() {
                        self.chunk_bricks.remove(&chunk);
                    }
                    chunks.insert(chunk);
                }
            } else {
                self.brick_cache.insert(brick, CachedBrickMesh::new(mesh, self.base.albedo));
                self.chunk_bricks.entry(chunk).or_default().insert(brick);
                chunks.insert(chunk);
            }
        }
        for brick in repaint {
            // Both lists are in coordinate order; a remeshed brick has its colours already.
            if affected.binary_search(&brick).is_ok() {
                continue;
            }
            if self.brick_cache.get_mut(&brick).is_some_and(|cached| cached.recolor(&self.island, self.base.albedo)) {
                chunks.insert(chunk_of_brick(brick));
            }
        }
        let updated_chunks = chunks.into_iter().map(|c| self.chunk(c)).collect();
        let part_masks = moved.then(|| self.occupancy.transformed_part_masks(&from, &self.island.to_canonical, self.island.pitch));
        let mesh_ms = before_mesh.elapsed().as_secs_f64() * 1000.;
        self.revision += 1;
        let live = self.live_shape(started);
        ClayChunkDelta {
            object: self.base.object.clone(),
            base_key: self.base.key,
            epoch: self.base.epoch,
            revision: self.revision,
            to_printer: self.base.to_printer,
            updated_chunks,
            part_masks,
            live,
            finished: self.finished,
            active_bounds_mm: self.island.bounds.map(|(a, b)| (a.map(|x| x as f32), b.map(|x| x as f32))),
            dab_ms: started.elapsed().as_secs_f64() * 1000.,
            mesh_ms,
            tier3_sig: self.tier3_sig,
        }
    }

    fn live_shape(&self, started: Instant) -> LiveSdf {
        let mut shape = self.base.shape.as_ref().clone();
        let mut node = &mut shape.root;
        let mut scale = [1.; 3];
        if let SdfNode::Deform {
            deform: makepad_csg_sdf::SdfDeform::Stretch { scale: s },
            of,
            ..
        } = node
        {
            scale = *s;
            node = of;
        }
        let of = match node {
            SdfNode::Sculpt { of, .. } | SdfNode::Clay { of, .. } => of.clone(),
            node => Box::new(node.clone()),
        };
        let node = match &mut shape.root {
            SdfNode::Deform {
                deform: makepad_csg_sdf::SdfDeform::Stretch { .. },
                of,
                ..
            } => of.as_mut(),
            node => node,
        };
        *node = SdfNode::Clay {
            island: Arc::new(self.island.clone()),
            of,
        };
        if let Some((lo, hi)) = self.island.bounds {
            for i in 0..3 {
                shape.min[i] = shape.min[i].min(lo[i] * scale[i]);
                shape.max[i] = shape.max[i].max(hi[i] * scale[i]);
            }
        }
        let key = shape.key();
        LiveSdf {
            object: self.base.object.clone(),
            sdf: PartSdf {
                key,
                shape: Arc::new(shape),
                to_printer: self.base.to_printer,
            },
            asked: started,
            compile_ms: started.elapsed().as_secs_f64() * 1000.,
        }
    }
}

/// A bounded wake channel for an ordered mailbox. Hover is replaceable. Brush
/// input always survives backpressure and adjacent commands share one remesh.
struct ClayWorker {
    inbox: Arc<Mutex<VecDeque<ClayCmd>>>,
    wake: mpsc::SyncSender<()>,
    output: mpsc::Receiver<ClayChunkDelta>,
    signal: SignalToUI,
    stopped: Arc<std::sync::atomic::AtomicBool>,
}

impl ClayWorker {
    fn start(cx: &Cx) -> Result<Self, String> {
        let (worker, run) = Self::channel();
        cx.thread_spawner()
            .spawn_worker(
                ThreadOptions {
                    name: Some("fab-clay-worker".into()),
                    ..Default::default()
                },
                run,
            )
            .map_err(|e| e.to_string())?
            .detach();
        Ok(worker)
    }

    fn channel() -> (Self, impl FnOnce() + Send) {
        let (wake, rx) = mpsc::sync_channel(1);
        let (tx, output) = mpsc::channel();
        let inbox = Arc::new(Mutex::new(VecDeque::<ClayCmd>::new()));
        let signal = SignalToUI::new();
        let stopped = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let worker = Self {
            stopped: stopped.clone(),
            inbox: inbox.clone(),
            wake,
            output,
            signal: signal.clone(),
        };
        (worker, move || {
            let mut parts = HashMap::<String, Working>::new();
            // Legacy logs replayed in bulk, by part, each for the field it was asked for.
            let mut replays = HashMap::<String, (ShapeKey, ClayIsland)>::new();
            while rx.recv().is_ok() {
                // This wake's commands, taken one at a time: those still waiting stay in the
                // inbox, where a running replay sees what supersedes it.
                let batch = inbox.lock().unwrap().len();
                let mut edits = BTreeMap::<String, (Instant, BTreeSet<Coord>, BTreeSet<Coord>)>::new();
                for _ in 0..batch {
                    if stopped.load(std::sync::atomic::Ordering::Acquire) {
                        return;
                    }
                    let Some(cmd) = inbox.lock().unwrap().pop_front() else { break };
                    match cmd {
                        #[cfg(test)]
                        ClayCmd::InspectWarm(reply) => {
                            reply.send(parts.values().map(|p| p.warm.bricks.len()).sum()).unwrap();
                        }
                        ClayCmd::SyncBase(base) => {
                            edits.remove(&base.object);
                            parts.insert(base.object.clone(), Working::synced(base, &mut replays));
                        }
                        ClayCmd::Transport(base) => {
                            let object = base.object.clone();
                            if parts.get_mut(&object).is_some_and(|p| p.transport(base.clone())) {
                                // One delta with no chunk: the live field and the masks at the new pose.
                                edits.entry(object).or_insert_with(|| (Instant::now(), BTreeSet::new(), BTreeSet::new()));
                            } else {
                                edits.remove(&object);
                                parts.insert(object, Working::synced(base, &mut replays));
                            }
                        }
                        ClayCmd::RegenTier3 { object, epoch, tier2_key, mesh, strokes, plan } => {
                            // A drawn stroke is on the island already: its replay waits for the next build.
                            if let Some(p) = parts.get_mut(&object).filter(|p| p.base.epoch == epoch && p.base.key == tier2_key && p.active.is_none()) {
                                let cancelled = || stopped.load(std::sync::atomic::Ordering::Acquire) || has_newer_epoch(&inbox, &object, epoch);
                                if let Some((sdf, color)) = p.regen_tier3(&mesh, &strokes, &plan, &cancelled) {
                                    let (_, touched, recolored) = edits.entry(object).or_insert_with(|| (Instant::now(), BTreeSet::new(), BTreeSet::new()));
                                    touched.extend(sdf);
                                    recolored.extend(color);
                                }
                            }
                        }
                        ClayCmd::ClearPreview(object) => {
                            parts.remove(&object);
                            edits.remove(&object);
                        }
                        ClayCmd::HoverPrewarm {
                            object,
                            epoch,
                            point,
                            radius,
                        } => {
                            if let Some(p) = parts.get_mut(&object).filter(|p| p.base.epoch == epoch) {
                                p.prewarm(point, radius);
                            }
                        }
                        ClayCmd::InstallWarmBricks { object, epoch, pitch, coords, entries } => {
                            if let Some(p) = parts.get_mut(&object).filter(|p| p.base.epoch == epoch) {
                                p.install_warm(pitch, coords, entries);
                            }
                        }
                        ClayCmd::InstallGpuReplay { object, key, pitch, bricks, sprayed } => {
                            let mut island = ClayIsland::new(pitch);
                            island.install_replay_bricks(bricks);
                            island.install_replay_colors(sprayed);
                            // No delta: the part is drawn as it was until a dab lands on it.
                            if let Some(p) = parts.get_mut(&object).filter(|p| p.replay_legacy && p.base.key == key && p.base.pitch == pitch) {
                                p.preplayed_legacy = Some(island.clone());
                            }
                            replays.insert(object, (key, island));
                        }
                        ClayCmd::ForgetReplay(object) => {
                            replays.remove(&object);
                            if let Some(p) = parts.get_mut(&object) {
                                p.preplayed_legacy = None;
                            }
                        }
                        ClayCmd::ApplyDabs {
                            object,
                            epoch,
                            draft,
                            dabs,
                            finish,
                        } => {
                            if let Some(p) = parts.get_mut(&object).filter(|p| p.base.epoch == epoch) {
                                let (_, touched, recolored) = edits.entry(object).or_insert_with(|| (Instant::now(), BTreeSet::new(), BTreeSet::new()));
                                p.apply(draft, &dabs, finish, touched, recolored);
                            }
                        }
                    }
                }
                for (object, (started, touched, recolored)) in edits {
                    if stopped.load(std::sync::atomic::Ordering::Acquire) {
                        return;
                    }
                    let delta = parts.get_mut(&object).unwrap().publish(touched, recolored, started);
                    if tx.send(delta).is_err() {
                        return;
                    }
                    signal.set();
                }
            }
        })
    }

    fn send(&self, cmd: ClayCmd) {
        self.send_all([cmd]);
    }

    /// Several commands the worker sees together.
    fn send_all(&self, cmds: impl IntoIterator<Item = ClayCmd>) {
        let mut inbox = self.inbox.lock().unwrap();
        for cmd in cmds {
            Self::push(&mut inbox, cmd);
        }
        drop(inbox);
        let _ = self.wake.try_send(());
    }

    fn push(inbox: &mut VecDeque<ClayCmd>, cmd: ClayCmd) {
        if matches!(cmd, ClayCmd::HoverPrewarm { .. }) && matches!(inbox.back(), Some(ClayCmd::HoverPrewarm { .. })) {
            inbox.pop_back();
        }
        inbox.push_back(cmd);
    }
}

/// Whether a command waiting in the inbox supersedes `object`'s work of `epoch`: a newer base
/// or replay for it, or its preview cleared. A lock held for a scan of the waiting commands.
fn has_newer_epoch(inbox: &Mutex<VecDeque<ClayCmd>>, object: &str, epoch: u64) -> bool {
    inbox.lock().unwrap().iter().any(|cmd| match cmd {
        ClayCmd::SyncBase(base) | ClayCmd::Transport(base) => base.object == object && base.epoch > epoch,
        ClayCmd::RegenTier3 { object: o, epoch: e, .. } => o == object && *e > epoch,
        ClayCmd::ClearPreview(o) => o == object,
        _ => false,
    })
}

// Disconnecting the wake channel ends an idle worker. An active worker stops
// between commands without a join on the UI thread.
impl Drop for ClayWorker {
    fn drop(&mut self) {
        self.stopped.store(true, std::sync::atomic::Ordering::Release);
    }
}

/// Geometry and its base-surface exclusion mask are installed together, including
/// the mask of a chunk whose last triangle was carved away.
struct PartClayChunks {
    key: ShapeKey,
    epoch: u64,
    sent: Vec<(u64, usize, bool)>,
    hover: Option<([f64; 3], f64)>,
    revision: u64,
    chunks: HashMap<Coord, Geometry>,
    masks: BTreeMap<Coord, Mask>,
    pending: BTreeMap<Coord, ChunkUpdate>,
    live: Option<LiveSdf>,
    mask_texture: Option<Texture>,
    mask_size: [f32; 2],
    to_printer: Frame,
    model_from_printer: Frame,
    pitch: f32,
    scale: [f32; 3],
    element: Option<ElementId>,
    code: f32,
    finishing: bool,
    finished: Option<u64>,
    /// The island's rigid map from its canonical frame (the chunks' own) to the part's, its
    /// inverse, and whether it moves anything.
    from_canonical: Frame,
    to_canonical: Frame,
    is_identity_transport: bool,
    anchor_status: AnchorStatus,
    /// What the base's island holds (its bricks' and colours' signatures): a new base with the
    /// same is this island moved.
    clay_sig: Option<(u64, u64)>,
    /// A transported island's masks, in the part's frame: shown in place of `masks`.
    part_masks: Option<BTreeMap<Coord, Mask>>,
    /// The masks of the newest delta, installed once its chunks are uploaded.
    next_part_masks: Option<Option<BTreeMap<Coord, Mask>>>,
    mask_dirty: bool,
    /// The transferred field a partial replay was asked for.
    tier3_sent: Option<ShapeKey>,
    /// That replay's delta came: the chunks show the refined island.
    tier3_landed: bool,
    /// The GPU sampled bricks for this part's hover cache: its live island may be a quantized
    /// unit from the committed field's f64 bricks, so its key need not match the commit's.
    gpu_warmed: bool,
    /// A bulk replay of this part's stroke log is on the GPU: the hover's bricks go to the
    /// worker meanwhile (the runner holds one item a part).
    gpu_replaying: bool,
}

impl Default for PartClayChunks {
    fn default() -> Self {
        Self {
            key: [0; 32],
            epoch: 0,
            sent: Vec::new(),
            hover: None,
            revision: 0,
            chunks: HashMap::new(),
            masks: BTreeMap::new(),
            pending: BTreeMap::new(),
            live: None,
            mask_texture: None,
            mask_size: [0.; 2],
            to_printer: [[0.; 4]; 3],
            model_from_printer: [[0.; 4]; 3],
            pitch: 0.,
            scale: [0.; 3],
            element: None,
            code: 0.,
            finishing: false,
            finished: None,
            from_canonical: IDENTITY_RIGID,
            to_canonical: IDENTITY_RIGID,
            is_identity_transport: true,
            anchor_status: AnchorStatus::Bound,
            clay_sig: None,
            part_masks: None,
            next_part_masks: None,
            mask_dirty: false,
            tier3_sent: None,
            tier3_landed: false,
            gpu_warmed: false,
            gpu_replaying: false,
        }
    }
}

impl PartClayChunks {
    /// Ask the GPU to replay a legacy sculpt's whole stroke log (the island the worker would
    /// otherwise replay on the part's first dab), when the log has enough dabs over enough
    /// bricks and the base has a GPU route. Returns whether it took the request.
    ///
    /// Cost on the UI thread, once per field shown: a count of the log's points, and for a
    /// log past the threshold its plan (each dab's brick boxes; one base sample per brick a
    /// spray reaches) and the item's buffers. Nothing waits: the answer comes through
    /// [`ClayLayer::install_gpu_replay`], and a dab that arrives first makes the worker
    /// replay the log itself. Asked once for a field: [`ClayLayer`] keeps what it asked for
    /// across the part's previews.
    fn gpu_replay(&mut self, cx: &mut Cx, clay_gpu: &mut Option<ClayGpuRunner>, object: &str, field: &PartSdf) -> bool {
        let SdfNode::Sculpt { strokes, of } = field.shape.sculpt_root() else { return false };
        if !ClayGpuRunner::is_supported(cx, of) {
            return false;
        }
        let dabs: usize = strokes.applied().map(|(i, _)| strokes.stroke_points(i).len().saturating_sub(1).max(1)).sum();
        if dabs < GPU_REPLAY_DAB_THRESHOLD {
            return false;
        }
        let plan = ClayReplayPlan::from_strokes(self.pitch, strokes, &|p| value(of, p));
        let bricks = plan.born_dab.iter().filter(|b| **b != u32::MAX).count();
        if plan.dabs() < GPU_REPLAY_DAB_THRESHOLD || bricks < GPU_MATERIALIZE_THRESHOLD {
            return false;
        }
        let request = ClayReplayRequest {
            object: object.into(),
            base_key: self.key,
            epoch: self.epoch,
            from_canonical: self.from_canonical.map(|r| r.map(|v| v as f32)),
            plan,
            class: JobClass::Interactive,
        };
        match clay_gpu.get_or_insert_with(ClayGpuRunner::new).enqueue_replay(cx, of, request) {
            Ok(()) => {
                self.gpu_warmed = true;
                self.gpu_replaying = true;
                true
            }
            Err(e) => {
                log!("fab clay: {object} stroke log replays on the worker: {e}");
                false
            }
        }
    }

    /// Ask the GPU for the pristine bricks round the cursor that the committed island lacks,
    /// when there are enough of them and the base has a GPU route. Returns whether it took the
    /// request (else the worker samples them). Cost on the UI thread: the region's brick
    /// coordinates, one lookup each, and a job's buffers; a base's first request also lowers it
    /// and compiles its kernels.
    fn gpu_prewarm(&mut self, cx: &mut Cx, clay_gpu: &mut Option<ClayGpuRunner>, object: &str, field: &PartSdf, point: [f64; 3], radius: f64) -> bool {
        let base = underlying(&field.shape);
        if self.gpu_replaying || !ClayGpuRunner::is_supported(cx, base) {
            return false;
        }
        // The lattice is canonical: a moved island warms round the cursor's canonical place.
        let at = if self.is_identity_transport { point } else { apply_rigid(&self.to_canonical, point) };
        let reach = hover_reach(radius, self.pitch);
        let island = match field.shape.sculpt_root() {
            SdfNode::Clay { island, .. } => Some(island),
            _ => None,
        };
        let coords: Vec<Coord> = region_brick_coords(self.pitch, at.map(|x| x - reach), at.map(|x| x + reach))
            .into_iter()
            .filter(|&b| island.is_none_or(|island| island.bricks.get(b).is_none()))
            .collect();
        if coords.len() < GPU_MATERIALIZE_THRESHOLD {
            return false;
        }
        let request = ClayMaterializeRequest {
            object: object.into(),
            base_key: self.key,
            epoch: self.epoch,
            pitch: self.pitch,
            from_canonical: self.from_canonical.map(|r| r.map(|v| v as f32)),
            coords,
            class: JobClass::Interactive,
        };
        match clay_gpu.get_or_insert_with(ClayGpuRunner::new).enqueue_materialize(cx, base, request) {
            Ok(()) => {
                self.gpu_warmed = true;
                true
            }
            Err(e) => {
                log!("fab clay: {object} hover bricks stay on the worker: {e}");
                false
            }
        }
    }

    /// The island's pose, as the chunks are drawn with it.
    fn pose(&mut self, island: &ClayIsland) {
        self.from_canonical = island.from_canonical;
        self.to_canonical = island.to_canonical;
        self.is_identity_transport = island.is_identity_transport;
        self.anchor_status = island.anchor_status.clone();
        self.clay_sig = Some((island.bricks.signature(), island.colors.signature()));
    }

    /// Whether `island` (the field keyed `key`) is the one these chunks show under another
    /// key, with the very bricks and colours: moved with its face (anchored and bound), or
    /// where it was, as the committed field of the partial replay these chunks show already
    /// (the model's own replay of the same transfer). Nothing of it is uploaded again.
    fn is_transport_of(&self, key: ShapeKey, island: &ClayIsland) -> bool {
        let replayed_here = self.tier3_landed && self.tier3_sent == Some(self.key) && self.from_canonical == island.from_canonical && self.anchor_status == island.anchor_status;
        self.key != key
            && self.clay_sig == Some((island.bricks.signature(), island.colors.signature()))
            && ((island.anchor != ClayAnchor::PartLocal && island.anchor_status == AnchorStatus::Bound) || replayed_here)
    }

    /// A Tier 1 move: the new key and pose. Every resident chunk stays (nothing is uploaded);
    /// the masks, canonical, are held back until the worker sends them for the new pose, so
    /// the base is hidden nowhere the moved clay may not cover it.
    fn transport(&mut self, key: ShapeKey, island: &ClayIsland) -> bool {
        if !self.is_transport_of(key, island) {
            return false;
        }
        self.key = key;
        self.pose(island);
        self.part_masks = (!island.is_identity_transport).then(BTreeMap::new);
        self.next_part_masks = None;
        self.mask_dirty = true;
        true
    }

    /// The masks the base's shader reads: the part-frame ones of a moved island, else the chunks' own.
    fn shown_masks(&self) -> &BTreeMap<Coord, Mask> {
        self.part_masks.as_ref().unwrap_or(&self.masks)
    }

    fn install<G>(chunks: &mut HashMap<Coord, G>, coord: Coord, empty: bool, allocate: impl FnOnce() -> G) -> Option<&G> {
        if empty {
            chunks.remove(&coord);
            None
        } else {
            Some(chunks.entry(coord).or_insert_with(allocate))
        }
    }

    fn upload(&mut self, cx: &mut Cx, remaining: &mut usize) -> bool {
        let mut masks_changed = false;
        let mut changed = false;
        while *remaining > 0 {
            let Some((coord, chunk)) = self.pending.pop_first() else { break };
            if let Some(g) = Self::install(&mut self.chunks, coord, chunk.indices.is_empty(), || Geometry::new(cx)) {
                g.update(cx, chunk.indices, chunk.vertices);
            }
            if chunk.mask.iter().all(|&bits| bits == 0) {
                masks_changed |= self.masks.remove(&coord).is_some();
            } else if self.masks.get(&coord) != Some(&chunk.mask) {
                self.masks.insert(coord, chunk.mask);
                masks_changed = true;
            }
            *remaining -= 1;
            changed = true;
        }
        if self.pending.is_empty() {
            if let Some(next) = self.next_part_masks.take() {
                self.part_masks = next;
                self.mask_dirty = true;
            }
        }
        if masks_changed || std::mem::take(&mut self.mask_dirty) {
            changed = true;
            // Ordered headers for binary search, followed by 512 packed bits per chunk.
            // Sixteen RGBA texels per entry keep rows and blocks aligned.
            let masks = self.part_masks.as_ref().unwrap_or(&self.masks);
            let blocks = masks.len().clamp(1, 64);
            let width = blocks * 16;
            let height = masks.len().max(1).div_ceil(blocks);
            let mut data = vec![0.; width * height * 4];
            for (record, (coord, bits)) in data.chunks_exact_mut(64).zip(masks) {
                for k in 0..3 {
                    record[k] = coord[k] as f32;
                }
                for (dst, &v) in record[4..].iter_mut().zip(bits) {
                    *dst = f32::from(v);
                }
            }
            self.mask_size = [width as f32, height as f32];
            self.mask_texture = (!masks.is_empty()).then(|| {
                Texture::new_with_format(
                    cx,
                    TextureFormat::VecRGBAf32 {
                        width,
                        height,
                        data: Some(data),
                        updated: TextureUpdated::Full,
                    },
                )
            });
        }
        changed
    }
}

#[derive(Default)]
pub struct ClayLayer {
    worker: Option<ClayWorker>,
    parts: HashMap<String, PartClayChunks>,
    epoch: u64,
    /// Partial replays offered before their part's chunks showed the transferred field: sent
    /// by the sync that shows it, dropped by one that shows another.
    tier3_waiting: HashMap<String, Tier3Job>,
    /// The legacy logs asked of the GPU in bulk, by part: the field and pitch each was asked
    /// for, and whether its answer went to the worker (else it still runs). A field is asked
    /// once, however often the cursor leaves the part and comes back.
    legacy_replays: HashMap<String, (ShapeKey, f32, bool)>,
}

/// Offer `job` to the views' clay layer ([`ClayLayer::enqueue_tier3`]): taken when the job's
/// part has live clay there (a sculpt in progress), so the view refines without waiting for
/// the model. Returns whether it was. One bounded send at most; nothing here waits.
pub fn enqueue_tier3(state: &AppState, cx: &mut Cx, job: Tier3Job) -> bool {
    state.scene_gpu.try_borrow_mut().is_ok_and(|mut scene| scene.clay_layer.enqueue_tier3(cx, job))
}

/// A part's clay to replay on the GPU at another pitch (a pitch switch), planned off the UI
/// thread from the part's log: what [`enqueue_pitch_replay`] takes.
pub struct ClayPitchReplay {
    pub object: String,
    pub pitch_mm: f32,
    /// The part's field the plan was made of, and its key: the clay at its root gives the
    /// base the replay samples and the anchor the new island keeps.
    pub field_key: ShapeKey,
    pub shape: Arc<SdfShape>,
    /// The log at the new pitch, as the model names it (`fab_model::clay_regen::pitch_log_key`).
    pub strokes_key: u64,
    /// `ClayReplayPlan::from_anchored` of the log at `pitch_mm` for that anchor, and the map
    /// from the island's canonical frame it gave.
    pub plan: ClayReplayPlan,
    pub from_canonical: Frame,
}

impl std::fmt::Debug for ClayPitchReplay {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClayPitchReplay").field("part", &self.object).field("pitch_mm", &self.pitch_mm).field("bricks", &self.plan.coords.len()).field("dabs", &self.plan.dabs()).finish()
    }
}

/// A part's clay as the GPU replayed its log at `pitch_mm`, for the model to take with the
/// pitch switch (in place of baking the log itself).
#[derive(Clone)]
pub struct ClayPitchReady {
    pub object: String,
    pub pitch_mm: f32,
    pub field_key: ShapeKey,
    pub strokes_key: u64,
    pub island: Arc<ClayIsland>,
}

impl std::fmt::Debug for ClayPitchReady {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClayPitchReady").field("part", &self.object).field("pitch_mm", &self.pitch_mm).field("bricks", &self.island.bricks.len()).finish()
    }
}

/// How a pitch switch sent to the GPU ended ([`enqueue_pitch_replay`]), posted to the app.
#[derive(Clone, Debug)]
pub enum ClayPitchAction {
    Ready { bed: u64, ready: ClayPitchReady },
    /// The GPU did not replay it (refused, failed or lost): the model bakes the log itself.
    Cpu { bed: u64, object: String, pitch_mm: f32 },
}

/// A pitch switch replaying on the GPU: what its answer is made into.
pub(super) struct ClayPitchReplaying {
    pub(super) bed: u64,
    pub(super) seq: u64,
    pub(super) object: String,
    pub(super) pitch_mm: f32,
    pub(super) field_key: ShapeKey,
    pub(super) strokes_key: u64,
    pub(super) anchor: ClayAnchor,
    pub(super) anchor_status: AnchorStatus,
}

/// Whether `object`'s clay can be replayed at another pitch on the GPU: the part has clay
/// bound to its anchor, over a base the device has a compute route for. A lookup of the part;
/// whether its log is long enough is the plan's to say.
pub fn pitch_replay_supported(state: &AppState, cx: &Cx, object: &str) -> bool {
    state.plate.parts.iter().find(|p| p.object == object).and_then(|p| p.sdf.as_ref()).is_some_and(|field| match field.shape.sculpt_root() {
        SdfNode::Clay { island, of } => island.anchor_status == AnchorStatus::Bound && ClayGpuRunner::is_supported(cx, of),
        _ => false,
    })
}

/// Start `job` on the GPU ([`SceneGpu::enqueue_clay_pitch`]): its answer is posted as a
/// [`ClayPitchAction`]. Returns whether it started (else the model bakes the log). On the UI
/// thread this uploads the plan's lists and the dabs; a base's first request also lowers it
/// and compiles its kernels. Nothing waits.
pub fn enqueue_pitch_replay(state: &AppState, cx: &mut Cx, bed: u64, job: ClayPitchReplay) -> bool {
    state.scene_gpu.try_borrow_mut().is_ok_and(|mut scene| scene.enqueue_clay_pitch(cx, bed, job))
}

/// End the previous pitch switch when its target changes.
pub fn cancel_pitch_replay(state: &AppState, cx: &mut Cx, object: &str) {
    state.scene_gpu.borrow_mut().cancel_clay_pitch(cx, object);
}

/// Collect clay completions even while all raster panes are hidden.
pub fn pump_gpu(state: &AppState, cx: &mut Cx) {
    if let Ok(mut scene) = state.scene_gpu.try_borrow_mut() {
        scene.pump_clay_gpu(cx);
    }
}

impl ClayLayer {
    pub(super) fn has_chunks(&self) -> bool {
        self.parts.values().any(|p| !p.chunks.is_empty())
    }
    pub(super) fn take_woke(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| w.signal.check_and_clear())
    }

    /// A part whose clay holds its last pose because its face was split or is gone: the status
    /// and its candidate faces, for a badge. `None` for a part with no live clay, or bound.
    pub fn anchor_warning(&self, object: &str) -> Option<&AnchorStatus> {
        self.parts.get(object).map(|p| &p.anchor_status).filter(|s| matches!(s, AnchorStatus::NeedsReanchor { .. }))
    }

    /// Ask the worker to refine a part's transferred clay in the background. Taken only for a
    /// part with live clay, once for a field: sent at once when its chunks show that very
    /// field (`job.tier2_key`), else kept for the sync that shows it (the plate that brings
    /// the job is synced after it is offered). A newer base for the part (a new epoch) ends a
    /// replay still running, and its result is never shown. Returns whether it was taken.
    /// One bounded send at most: nothing here waits.
    pub fn enqueue_tier3(&mut self, _cx: &mut Cx, job: Tier3Job) -> bool {
        let Some(p) = self.parts.get(&job.object) else { return false };
        if p.tier3_sent == Some(job.tier2_key) {
            return false;
        }
        if p.key != job.tier2_key {
            self.tier3_waiting.insert(job.object.clone(), job);
            return true;
        }
        self.send_tier3(job)
    }

    fn send_tier3(&mut self, job: Tier3Job) -> bool {
        let (Some(worker), Some(p)) = (&self.worker, self.parts.get_mut(&job.object)) else { return false };
        if p.key != job.tier2_key || p.tier3_sent == Some(job.tier2_key) {
            return false;
        }
        p.tier3_sent = Some(job.tier2_key);
        p.tier3_landed = false;
        worker.send(ClayCmd::RegenTier3 { object: job.object, epoch: p.epoch, tier2_key: job.tier2_key, mesh: job.mesh, strokes: job.strokes, plan: job.plan });
        true
    }

    /// Bricks the GPU sampled for `object`'s hover cache go to the worker, if the part still
    /// shows the field, epoch and pitch they were asked for. One bounded send; nothing is
    /// redrawn for it.
    pub(super) fn install_warm_bricks(&mut self, object: String, base_key: ShapeKey, epoch: u64, pitch: f32, coords: Vec<Coord>, entries: Vec<ClayBrickEntry>) {
        let (Some(worker), Some(p)) = (&self.worker, self.parts.get(&object)) else { return };
        if p.key == base_key && p.epoch == epoch && p.pitch == pitch {
            worker.send(ClayCmd::InstallWarmBricks { object, epoch, pitch, coords, entries });
        }
    }

    /// A stroke log the GPU replayed for `object` goes to the worker, if it is the one still
    /// asked for: kept there for the part's first dab. One bounded send; nothing is redrawn
    /// for it, and the part need not be under the cursor any more.
    pub(super) fn install_gpu_replay(&mut self, object: String, base_key: ShapeKey, pitch: f32, result: ClayGpuReplayResult) {
        let (Some(worker), Some(asked)) = (&self.worker, self.legacy_replays.get_mut(&object)) else { return };
        if (asked.0, asked.1) != (base_key, pitch) {
            return;
        }
        asked.2 = true;
        if let Some(p) = self.parts.get_mut(&object).filter(|p| p.key == base_key) {
            p.gpu_replaying = false;
        }
        let (bricks, sprayed) = result.into_install();
        worker.send(ClayCmd::InstallGpuReplay { object, key: base_key, pitch, bricks, sprayed });
    }

    /// The GPU could not replay the stroke log asked for `object`'s field `base_key`: the
    /// worker replays it on the part's first dab, as it does without a GPU.
    pub(super) fn replay_failed(&mut self, object: &str, base_key: ShapeKey) {
        if self.legacy_replays.get(object).is_some_and(|asked| asked.0 == base_key) {
            self.legacy_replays.remove(object);
        }
        if let Some(p) = self.parts.get_mut(object).filter(|p| p.key == base_key) {
            p.gpu_replaying = false;
        }
    }

    /// The GPU could not sample `object`'s hover bricks: the worker samples them round the
    /// cursor, if it is still there.
    pub(super) fn warm_failed(&mut self, object: &str, epoch: u64) {
        let (Some(worker), Some(p)) = (&self.worker, self.parts.get(object)) else { return };
        if let Some((point, radius)) = p.hover.filter(|_| p.epoch == epoch) {
            worker.send(ClayCmd::HoverPrewarm { object: object.into(), epoch, point, radius });
        }
    }

    pub(super) fn sync(&mut self, cx: &mut Cx, state: &AppState, sdf: &mut sdf::SdfLayer, clay_gpu: &mut Option<ClayGpuRunner>) -> bool {
        let hover = sculpt::hover_model(state);
        let mut changed = false;
        // A bulk replay is of one field: when its part shows another, or left the plate, the
        // replay goes (running or kept). A scan of the plate's parts per replay asked, none
        // while no legacy sculpt was hovered.
        if !self.legacy_replays.is_empty() {
            let (worker, parts) = (&self.worker, &mut self.parts);
            self.legacy_replays.retain(|object, (key, _, done)| {
                if state.plate.parts.iter().any(|part| part.object == *object && part.sdf.as_ref().is_some_and(|f| f.key == *key)) {
                    return true;
                }
                if !*done {
                    if let Some(runner) = clay_gpu.as_mut() {
                        runner.cancel_object(cx, object);
                    }
                    if let Some(p) = parts.get_mut(object) {
                        p.gpu_replaying = false;
                    }
                }
                if let Some(w) = worker {
                    w.send(ClayCmd::ForgetReplay(object.clone()));
                }
                false
            });
        }
        sculpt::with_drafts(|strokes, drawing| {
            if strokes.is_empty() && hover.is_none() && self.parts.is_empty() {
                return;
            }
            let mut keep = BTreeSet::new();
            for part in &state.plate.parts {
                let Some(field) = &part.sdf else { continue };
                let group: Vec<_> = strokes
                    .iter()
                    .filter(|s| !s.model.is_empty() && sdf::instance_of(s.object()) == sdf::instance_of(&part.object))
                    .collect();
                let routed = routed(part, &group);
                let drafts = if routed { &group[..] } else { &[][..] };
                let cursor = hover
                    .as_ref()
                    .filter(|(index, _, _)| state.plate.parts[*index].object == part.object)
                    .map(|(_, p, r)| (*p, *r));
                let old = self.parts.get(&part.object);
                // Keep the preview while each pane's tracer switches to the committed shape.
                if let Some(p) = old.filter(|p| {
                    !p.sent.is_empty()
                        && drafts.is_empty()
                        && p.key != field.key
                        && matches!(field.shape.sculpt_root(), SdfNode::Clay { .. })
                }) {
                    let &(last, _, sent_finish) = p.sent.last().unwrap();
                    let waiting = p.finished != Some(last);
                    let matched = p.live.as_ref().is_some_and(|l| l.sdf.key == field.key);
                    // GPU-warmed bricks may be a unit from the commit's: its key is not waited for.
                    if (waiting || matched || p.gpu_warmed) && !sdf.draws_committed(&part.object, field.key) {
                        if !sent_finish {
                            self.worker.as_ref().unwrap().send(ClayCmd::ApplyDabs {
                                object: part.object.clone(),
                                epoch: p.epoch,
                                draft: last,
                                dabs: Vec::new(),
                                finish: true,
                            });
                        }
                        keep.insert(part.object.clone());
                        let p = self.parts.get_mut(&part.object).unwrap();
                        p.sent.last_mut().unwrap().2 = true;
                        changed |= !p.finishing;
                        p.finishing = true;
                        continue;
                    }
                }
                if drafts.is_empty() && cursor.is_none() {
                    // A replay asked of the field still shown: its chunks stay until its
                    // delta lands, so the refined clay is not dropped half way.
                    if old.is_some_and(|p| p.key == field.key && p.tier3_sent == Some(p.key) && !p.tier3_landed) {
                        keep.insert(part.object.clone());
                    }
                    continue;
                }
                if self.worker.is_none() {
                    match ClayWorker::start(cx) {
                        Ok(worker) => self.worker = Some(worker),
                        Err(e) => {
                            log!("fab clay worker: {e}");
                            return;
                        }
                    }
                }
                keep.insert(part.object.clone());
                let worker = self.worker.as_ref().unwrap();
                let island = match field.shape.sculpt_root() {
                    SdfNode::Clay { island, .. } => Some(island),
                    _ => None,
                };
                let rewound = old.is_some_and(|p| p.sent.len() > drafts.len() || p.sent.iter().zip(drafts).any(|(&(id, n, _), s)| id != s.id || n > s.model.len()));
                // Tier 1: the island moved with its face and nothing else changed. The resident
                // chunks stay as they are (no upload, no extraction); only the pose is new.
                let transported = !rewound && old.zip(island).is_some_and(|(p, island)| p.is_transport_of(field.key, island));
                let reset = !transported && (rewound || old.is_none_or(|p| p.key != field.key));
                let albedo = || {
                    sdf::tile_look(&field.shape.materials, part.color, state.view.colours, None)
                        .albedo
                        .map(|c| c.max(0.).powf(1. / 2.2))
                };
                if transported {
                    let p = self.parts.get_mut(&part.object).unwrap();
                    p.transport(field.key, island.unwrap());
                    worker.send(ClayCmd::Transport(Base {
                        object: part.object.clone(),
                        key: field.key,
                        shape: field.shape.clone(),
                        to_printer: field.to_printer,
                        epoch: p.epoch,
                        albedo: albedo(),
                        pitch: p.pitch,
                    }));
                    changed = true;
                }
                // This field's legacy log is asked of the GPU already (and its answer kept, or
                // still to come): nothing of it is asked again.
                let asked = self.legacy_replays.get(&part.object).filter(|asked| asked.0 == field.key).map(|asked| asked.2);
                if reset {
                    // Bricks asked for the field shown before are no longer wanted.
                    if let Some(runner) = clay_gpu.as_mut().filter(|_| asked != Some(false)) {
                        runner.cancel_object(cx, &part.object);
                    }
                    self.epoch += 1;
                    let pitch = island.map_or(DEFAULT_PITCH_MM, |island| island.pitch);
                    let scale = match &field.shape.root {
                        SdfNode::Deform {
                            deform: makepad_csg_sdf::SdfDeform::Stretch { scale },
                            ..
                        } => scale.map(|x| x as f32),
                        _ => [1.; 3],
                    };
                    let mut part_chunks = PartClayChunks {
                        epoch: self.epoch,
                        key: field.key,
                        pitch,
                        scale,
                        ..Default::default()
                    };
                    if let Some(island) = island {
                        part_chunks.pose(island);
                    }
                    changed |= self
                        .parts
                        .insert(part.object.clone(), part_chunks)
                        .is_some_and(|p| p.live.is_some());
                    let albedo = albedo();
                    worker.send(ClayCmd::SyncBase(Base {
                        object: part.object.clone(),
                        key: field.key,
                        shape: field.shape.clone(),
                        to_printer: field.to_printer,
                        epoch: self.epoch,
                        albedo,
                        pitch,
                    }));
                }
                // A replay offered for the field now shown goes to the worker, behind its base.
                let waiting = self.tier3_waiting.remove(&part.object);
                let p = self.parts.get_mut(&part.object).unwrap();
                if let Some(job) = waiting.filter(|job| job.tier2_key == p.key && p.tier3_sent != Some(job.tier2_key)) {
                    p.tier3_sent = Some(job.tier2_key);
                    p.tier3_landed = false;
                    worker.send(ClayCmd::RegenTier3 { object: job.object, epoch: p.epoch, tier2_key: job.tier2_key, mesh: job.mesh, strokes: job.strokes, plan: job.plan });
                }
                if reset {
                    // A legacy sculpt's log: replayed in bulk on the GPU when it is long enough,
                    // once for the field.
                    match asked {
                        Some(done) => (p.gpu_warmed, p.gpu_replaying) = (true, !done),
                        None => {
                            if p.gpu_replay(cx, clay_gpu, &part.object, field) {
                                self.legacy_replays.insert(part.object.clone(), (p.key, p.pitch, false));
                            }
                        }
                    }
                }
                p.finishing = false;
                p.to_printer = field.to_printer;
                for r in &mut p.to_printer {
                    for k in 0..3 {
                        r[k] *= f64::from(p.scale[k]);
                    }
                }
                p.model_from_printer = part.model_from_printer;
                p.element = part.element;
                p.code = part.element.map_or(0., |e| {
                    let sel = &state.scene_state.selection;
                    let st = if sel.active == Some(e) {
                        elements::STATE_ACTIVE
                    } else if sel.contains(e) {
                        elements::STATE_SELECTED
                    } else {
                        elements::STATE_VISIBLE
                    };
                    1. + 4. * e.0 as f32 + st
                });
                if drawing.is_none() && cursor != p.hover {
                    p.hover = cursor;
                    if let Some((point, radius)) = cursor {
                        if !p.gpu_prewarm(cx, clay_gpu, &part.object, field, point, radius) {
                            worker.send(ClayCmd::HoverPrewarm {
                                object: part.object.clone(),
                                epoch: p.epoch,
                                point,
                                radius,
                            });
                        }
                    }
                }
                for (i, s) in drafts.iter().enumerate() {
                    let (_, n, finished) = p.sent.get(i).copied().unwrap_or((s.id, 0, false));
                    let finish = drawing != Some(s.id);
                    if n == s.model.len() && finished == finish {
                        continue;
                    }
                    let op = stroke_op_to_clay(s.op).unwrap();
                    let plane = s.plane.map(|(o, n)| (o.map(f64::from), n.map(f64::from)));
                    let color = s.color.map(|rgb| {
                        let [r, g, b] = rgb.map(makepad_csg_sdf::strokes::srgb_u8);
                        [r, g, b, 255]
                    });
                    let dabs = (n..s.model.len())
                        .map(|k| ClayDab {
                            op,
                            a: s.model[k.saturating_sub(1)],
                            b: s.model[k],
                            radius: s.radius,
                            strength: s.strength,
                            plane,
                            color,
                            finish: s.finish,
                        })
                        .collect();
                    if std::mem::take(&mut p.gpu_replaying) {
                        // The worker replays the log for this dab: the GPU's answer is obsolete.
                        if let Some(runner) = clay_gpu.as_mut() {
                            runner.cancel_object(cx, &part.object);
                        }
                        self.legacy_replays.remove(&part.object);
                    }
                    worker.send(ClayCmd::ApplyDabs {
                        object: part.object.clone(),
                        epoch: p.epoch,
                        draft: s.id,
                        dabs,
                        finish,
                    });
                    let sent = (s.id, s.model.len(), finish);
                    if i == p.sent.len() {
                        p.sent.push(sent);
                    } else {
                        p.sent[i] = sent;
                    }
                }
            }
            self.tier3_waiting.retain(|object, _| keep.contains(object));
            self.parts.retain(|object, p| {
                if keep.contains(object) {
                    return true;
                }
                if let Some(w) = &self.worker {
                    w.send(ClayCmd::ClearPreview(object.clone()));
                }
                // A bulk replay of the part's log runs on: its answer is kept for the next hover.
                if let Some(runner) = clay_gpu.as_mut().filter(|_| !p.gpu_replaying) {
                    runner.cancel_object(cx, object);
                }
                changed |= p.live.is_some();
                false
            });
        });
        if let Some(w) = &self.worker {
            for delta in w.output.try_iter() {
                let Some(p) = self
                    .parts
                    .get_mut(&delta.object)
                    .filter(|p| p.key == delta.base_key && p.epoch == delta.epoch && p.revision < delta.revision)
                else {
                    continue;
                };
                // One revision is one coherent set: its chunks, its masks and its live field.
                p.revision = delta.revision;
                for chunk in delta.updated_chunks {
                    p.pending.insert(chunk.coord, chunk);
                }
                p.next_part_masks = Some(delta.part_masks);
                if p.live.is_none() || delta.finished != p.finished {
                    log!(
                        "fab clay: {} revision {}, {} chunks, {:.2} ms worker ({:.2} ms meshing and packing), bounds {:?}",
                        delta.object,
                        delta.revision,
                        p.pending.len(),
                        delta.dab_ms,
                        delta.mesh_ms,
                        delta.active_bounds_mm
                    );
                }
                p.finished = delta.finished;
                if let Some(sig) = delta.tier3_sig.filter(|_| p.tier3_sent == Some(p.key)) {
                    // The committed field of this replay is these very chunks under a new key.
                    p.clay_sig = Some(sig);
                    p.tier3_landed = true;
                }
                p.live = Some(delta.live);
                debug_assert_eq!(delta.to_printer, p.live.as_ref().unwrap().sdf.to_printer);
                changed = true;
            }
        }
        let mut remaining = 16;
        for p in self.parts.values_mut() {
            changed |= p.upload(cx, &mut remaining);
        }
        if self.parts.values().any(|p| !p.pending.is_empty()) {
            self.worker.as_ref().unwrap().signal.set();
        }
        if changed {
            sdf.clay_fields = self
                .parts
                .values()
                .filter(|p| !p.finishing)
                .filter_map(|p| p.live.clone())
                .collect();
            sdf.clay_bases = self
                .parts
                .iter()
                .filter(|(_, p)| p.live.is_some())
                .map(|(object, _)| object.clone())
                .collect();
            sculpt::preview_changed();
        }
        changed
    }

    pub(super) fn bind_mask(&self, cx: &Cx, object: &str, dv: &mut DrawVars) {
        let Some(p) = self.parts.get(object).filter(|p| p.mask_texture.is_some()) else {
            dv.set_uniform(cx, id!(clay_mask_info), &[0.; 4]);
            return;
        };
        let slot = dv.draw_shader_id.and_then(|s| {
            cx.draw_shaders[s.index]
                .mapping
                .textures
                .iter()
                .position(|t| t.id == id!(clay_mask))
        });
        if let Some(slot) = slot {
            dv.set_texture(slot, p.mask_texture.as_ref().unwrap());
            dv.set_uniform(
                cx,
                id!(clay_mask_info),
                &[p.shown_masks().len() as f32, p.mask_size[0], p.mask_size[1], 1. / (8. * p.pitch)],
            );
            dv.set_uniform(cx, id!(clay_mask_scale), &[1. / p.scale[0], 1. / p.scale[1], 1. / p.scale[2], 0.]);
        }
    }

    pub(super) fn draw(
        &self,
        cx: &mut Cx3d,
        state: &AppState,
        pane: PaneId,
        lit: Option<&TileLight>,
        aux: &mut DrawFabClayAux,
        shade: &mut DrawFabClay,
    ) -> u32 {
        let mut count = 0;
        for p in self
            .parts
            .values()
            .filter(|p| p.element.is_some_and(|e| state.is_drawn_in(e, pane)) && !p.chunks.is_empty())
        {
            // The chunks are canonical: a moved island draws them through its pose, as they are.
            let (frame, inverse) = if p.is_identity_transport {
                (p.to_printer, p.model_from_printer)
            } else {
                (mul_affine(p.to_printer, p.from_canonical), mul_linear_inv(p.model_from_printer, p.to_canonical))
            };
            if let Some(light) = lit {
                shade.place(frame, inverse, p.code, true);
                super::print::bind_light(&mut shade.draw_vars, cx.cx, light);
                for g in p.chunks.values() {
                    shade.draw(cx.cx, g);
                }
            } else {
                aux.place(frame, inverse, p.code, false);
                for g in p.chunks.values() {
                    aux.draw(cx.cx, g);
                }
            }
            count += p.chunks.len() as u32;
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ID: Frame = [[1., 0., 0., 0.], [0., 1., 0., 0.], [0., 0., 1., 0.]];

    fn base() -> Base {
        let shape = Arc::new(SdfShape {
            root: SdfNode::Box {
                size: [40., 40., 20.],
                radius: 0.,
            },
            min: [-20., -20., -10.],
            max: [20., 20., 10.],
            materials: vec![],
        });
        Base {
            object: "box".into(),
            key: shape.key(),
            shape,
            to_printer: ID,
            pitch: DEFAULT_PITCH_MM,
            albedo: [0.8, 0.6, 0.4],
            epoch: 1,
        }
    }

    fn send(w: &ClayWorker, draft: u64, dab: ClayDab, finish: bool) -> ClayChunkDelta {
        w.send(ClayCmd::ApplyDabs {
            object: "box".into(),
            epoch: 1,
            draft,
            dabs: vec![dab],
            finish,
        });
        w.output.recv().unwrap()
    }

    #[test]
    fn clay_worker_install_warm_bricks_feeds_dab_without_recomputing_base() {
        let base = base();
        let (w, run) = ClayWorker::channel();
        let thread = std::thread::spawn(run);
        w.send(ClayCmd::SyncBase(base.clone()));
        let (point, radius) = ([0., 0., 10.], 0.75);
        let reach = hover_reach(radius, DEFAULT_PITCH_MM);
        let (lo, hi) = (point.map(|x| x - reach), point.map(|x| x + reach));
        // The cursor's bricks as a bulk sampler hands them over.
        let root = underlying(&base.shape);
        let mut sampled = ClayIsland::new(DEFAULT_PITCH_MM);
        sampled.materialize_region(lo, hi, &|p| value(root, p));
        let coords = region_brick_coords(DEFAULT_PITCH_MM, lo, hi);
        let entries: Vec<ClayBrickEntry> = coords.iter().map(|&b| sampled.base_at_bake.get(b).unwrap().clone()).collect();
        let warm_after = |epoch: u64, pitch: f32| {
            w.send(ClayCmd::InstallWarmBricks { object: "box".into(), epoch, pitch, coords: coords.clone(), entries: entries.clone() });
            let (tx, rx) = mpsc::channel();
            w.send(ClayCmd::InspectWarm(tx));
            rx.recv().unwrap()
        };
        assert_eq!(warm_after(2, DEFAULT_PITCH_MM), 0, "bricks of another epoch are ignored");
        assert_eq!(warm_after(1, 0.4), 0, "bricks of another pitch are ignored");
        assert_eq!(warm_after(1, DEFAULT_PITCH_MM), coords.len(), "the matching install fills the hover cache");
        assert!(w.output.try_recv().is_err(), "an install must never publish a mesh");
        let d = send(&w, 0, ClayDab { op: ClayBrushOp::ClayAdd, a: point, b: point, radius, strength: 0.7, plane: None, color: None, finish: None }, false);
        assert!(!d.updated_chunks.is_empty(), "the dab over the warmed region publishes its chunks");
        // Every base brick the dab created is the installed allocation itself: none was sampled again.
        let SdfNode::Clay { island, .. } = d.live.sdf.shape.sculpt_root() else { panic!("the live field is clay") };
        let mut taken = 0;
        for (b, entry) in island.base_at_bake.iter() {
            let at = coords.iter().position(|&c| c == b).unwrap_or_else(|| panic!("brick {b:?} lies outside the warmed region"));
            match (entry, &entries[at]) {
                (ClayBrickEntry::Data(got), ClayBrickEntry::Data(installed)) => {
                    assert!(Arc::ptr_eq(got, installed), "brick {b:?} was sampled again");
                    taken += 1;
                }
                (got, installed) => assert_eq!(got, installed, "brick {b:?}"),
            }
        }
        assert!(taken > 0 && island.base_at_bake.len() > taken, "the dab took data and absent bricks from the cache ({taken} data of {})", island.base_at_bake.len());
        drop(w);
        thread.join().unwrap();
    }

    /// The hover-pop regression: a legacy sculpt's log replayed in bulk while the cursor hovers
    /// changes nothing drawn, and is the island the first dab builds on.
    #[test]
    fn clay_worker_keeps_a_legacy_gpu_replay_unpublished_until_the_first_dab_takes_it() {
        use fab_sdf_engine::clay_gpu::{materialize_raw_twin, replay_twin, ClayPreparedBase};
        // A legacy sculpt: 4 gestures of 24 dabs on the box's top, one coloured.
        let of = SdfNode::Box { size: [40., 40., 20.], radius: 0. };
        let mut log = Strokes::default();
        for (row, op) in [StrokeOp::ClayAdd, StrokeOp::Raise, StrokeOp::Smooth, StrokeOp::ClayCarve].into_iter().enumerate() {
            log.begin_styled(op, 0.75, 0.7, None, 0, None, (row == 0).then_some([40, 200]));
            log.extend(&(0..7).map(|i| [-1.5 + 0.5 * i as f64, -1.2 + 0.8 * row as f64, 10.]).collect::<Vec<_>>());
        }
        let shape = Arc::new(SdfShape { root: SdfNode::Sculpt { strokes: Arc::new(log.clone()), of: Box::new(of.clone()) }, min: [-20., -20., -10.], max: [20., 20., 10.], materials: vec![] });
        let base = Base { key: shape.key(), shape, ..base() };
        let (key, pitch) = (base.key, base.pitch);
        // The log replayed in bulk, as the GPU's twin replays it.
        let sample = |p: [f64; 3]| value(&of, p);
        let plan = ClayReplayPlan::from_strokes(pitch, &log, &sample);
        assert!(plan.dabs() >= GPU_REPLAY_DAB_THRESHOLD && plan.born_dab.iter().filter(|b| **b != u32::MAX).count() >= GPU_MATERIALIZE_THRESHOLD, "a log the viewport sends to the GPU");
        let prepared = ClayPreparedBase::compile(&of).unwrap();
        let raw = materialize_raw_twin(&prepared.program, &prepared.slots, &plan.coords, pitch, IDENTITY_RIGID.map(|r| r.map(|v| v as f32)));
        let replayed = replay_twin(&plan, &raw);
        // The replay's own base allocations: the island that holds them was not replayed here.
        let replay_bases: HashMap<Coord, Arc<makepad_csg_sdf::clay::ClayBrick>> = replayed.clone().into_install().0.into_iter().filter_map(|b| match b.base {
            ClayBrickEntry::Data(data) => Some((b.coord, data)),
            _ => None,
        }).collect();
        assert!(!replay_bases.is_empty());
        let install = |key: ShapeKey, pitch: f32| {
            let (bricks, sprayed) = replayed.clone().into_install();
            ClayCmd::InstallGpuReplay { object: "box".into(), key, pitch, bricks, sprayed }
        };
        let (w, run) = ClayWorker::channel();
        let thread = std::thread::spawn(run);
        let settled = || {
            let (tx, rx) = mpsc::channel();
            w.send(ClayCmd::InspectWarm(tx));
            rx.recv().unwrap();
        };
        let far = [12., 12., 10.];
        let dab = ClayDab { op: ClayBrushOp::ClayAdd, a: far, b: far, radius: 0.75, strength: 0.7, plane: None, color: None, finish: None };
        // Whether the island a dab left holds the replay's base allocations (all, or none: the
        // worker's own replay of the log allocates its own).
        let from_replay = |d: &ClayChunkDelta| {
            let SdfNode::Clay { island, .. } = d.live.sdf.shape.sculpt_root() else { panic!("the live field is clay") };
            let shared = replay_bases.iter().filter(|(b, data)| matches!(island.base_at_bake.get(**b), Some(ClayBrickEntry::Data(got)) if Arc::ptr_eq(got, data))).count();
            assert!(shared == 0 || shared == replay_bases.len(), "{shared} of {} replay bricks", replay_bases.len());
            (shared != 0, island.clone())
        };

        // The cursor hovers: the base is synced and the replay comes in. Nothing is published.
        w.send(ClayCmd::SyncBase(base.clone()));
        w.send(install(key, pitch));
        settled();
        assert!(w.output.try_recv().is_err(), "a replay installed on hover alone must not publish a delta");
        // The cursor leaves and comes back (a new epoch): still nothing drawn, no second replay
        // needed, and the first dab builds on the kept replay without replaying the log here.
        w.send(ClayCmd::ClearPreview("box".into()));
        w.send(ClayCmd::SyncBase(Base { epoch: 2, ..base.clone() }));
        settled();
        assert!(w.output.try_recv().is_err(), "coming back to the part publishes nothing either");
        w.send(ClayCmd::ApplyDabs { object: "box".into(), epoch: 2, draft: 0, dabs: vec![dab], finish: true });
        let d = w.output.recv().unwrap();
        assert!(d.updated_chunks.iter().any(|c| !c.indices.is_empty()), "the first dab publishes the clay: {} chunks", d.updated_chunks.len());
        let (taken, island) = from_replay(&d);
        assert!(taken, "the first dab's island is the kept replay, not a replay of the log on the worker");
        // Under the dab (far from the log's strokes) that island is the cold f64 replay's,
        // within the GPU's f32 units.
        let cold = ClayIsland::from_strokes(pitch, &log, &sample);
        assert!(island.bricks.len() > cold.bricks.len(), "the dab adds its bricks to the log's");
        assert_eq!((island.colors.len(), island.finishes.len()), (cold.colors.len(), cold.finishes.len()), "the log's painted bricks");
        assert!(island.finishes.len() > 0, "the coloured gesture's finish");
        let mut worst = 0;
        for (b, exact) in cold.bricks.iter() {
            let got = island.bricks.get(b).unwrap_or_else(|| panic!("brick {b:?} is missing"));
            for i in 0..512 {
                worst = worst.max((i32::from(got.voxel(i).unwrap()) - i32::from(exact.voxel(i).unwrap())).abs());
            }
        }
        assert!(worst <= 2, "the field is {worst} units from the cold replay");

        // A replay of another field or pitch is never taken, nor one that was forgotten: the
        // first dab then replays the log here, as it does without a GPU.
        for (case, cmd) in [("another field", install([7; 32], pitch)), ("another pitch", install(key, 0.4)), ("forgotten", ClayCmd::ForgetReplay("box".into()))] {
            w.send(ClayCmd::ClearPreview("box".into()));
            w.send(ClayCmd::ForgetReplay("box".into()));
            w.send(ClayCmd::SyncBase(Base { epoch: 3, ..base.clone() }));
            if case == "forgotten" {
                w.send(install(key, pitch));
            }
            w.send(cmd);
            settled();
            assert!(w.output.try_recv().is_err(), "{case}: nothing is published before a dab");
            w.send(ClayCmd::ApplyDabs { object: "box".into(), epoch: 3, draft: 0, dabs: vec![dab], finish: true });
            assert!(!from_replay(&w.output.recv().unwrap()).0, "{case}: the worker replays the log itself");
        }
        drop(w);
        thread.join().unwrap();
    }

    #[test]
    fn clay_worker_hover_prewarm_and_incremental_dab_uploads_only_dirty_chunks() {
        let base = base();
        let (w, run) = ClayWorker::channel();
        let thread = std::thread::spawn(run);
        w.send(ClayCmd::SyncBase(base.clone()));
        let mut p = [0., 0., 10.];
        let r = 0.75;
        w.send(ClayCmd::HoverPrewarm {
            object: "box".into(),
            epoch: 1,
            point: p,
            radius: r,
        });
        let (tx, rx) = mpsc::channel();
        w.send(ClayCmd::InspectWarm(tx));
        assert!(rx.recv().unwrap() > 0, "hover must sample base bricks");
        assert!(w.output.try_recv().is_err(), "hover alone must never publish a mesh");
        let mut live_key = [0; 32];
        let mut log = Strokes::default();
        for (i, (op, clay_op)) in [
            (StrokeOp::ClayAdd, ClayBrushOp::ClayAdd),
            (StrokeOp::Smooth, ClayBrushOp::Smooth),
            (StrokeOp::Flatten, ClayBrushOp::Flatten),
        ]
        .into_iter()
        .enumerate()
        {
            let plane = (op == StrokeOp::Flatten).then_some(([0., 0., 10.], [0., 0., 1.]));
            log.begin_anchored(op, r, 0.7, plane, 0);
            for k in 0..10 {
                let a = p;
                p[0] += 0.125;
                log.extend(&[p]);
                let d = send(
                    &w,
                    i as u64,
                    ClayDab {
                        op: clay_op,
                        a,
                        b: p,
                        radius: r,
                        strength: 0.7,
                        plane: plane.map(|(o, n)| (o.map(f64::from), n.map(f64::from))),
                        color: None, finish: None,
                    },
                    k == 9,
                );
                live_key = d.live.sdf.key;
                assert!(d.dab_ms.is_finite() && d.active_bounds_mm.is_some());
                for c in &d.updated_chunks {
                    assert!(
                        (-1..=0).contains(&c.coord[0]) && (-1..=0).contains(&c.coord[1]) && (0..=1).contains(&c.coord[2]),
                        "unrelated chunk {:?}",
                        c.coord
                    );
                    for v in c.vertices.chunks_exact(12) {
                        let n2 = v[4..7].iter().map(|v| v * v).sum::<f32>();
                        assert!((n2 - 1.).abs() < 1e-4, "invalid surface normal");
                    }
                    assert!(c.indices.iter().all(|&j| (j as usize) < c.vertices.len() / 12));
                }
                if k == 0 && i == 0 {
                    assert!(
                        d.updated_chunks.iter().any(|c| !c.indices.is_empty()),
                        "first dab should publish surface triangles"
                    );
                }
            }
        }
        let cold = (*base.shape).clone().clay_sculpted(Arc::new(log), base.pitch);
        assert_eq!(live_key, cold.key(), "hover and the provisional first point must not change replay");
        drop(w);
        thread.join().unwrap();
    }

    #[test]
    fn clay_worker_500_dab_stress_p99_and_determinism() {
        let base = base();
        let (w, run) = ClayWorker::channel();
        let thread = std::thread::spawn(run);
        w.send(ClayCmd::SyncBase(base.clone()));
        let mut log = Strokes::default();
        let radius = 1.;
        log.begin(StrokeOp::ClayAdd, radius, 0.67);
        let mut times = Vec::new();
        let mut last = [-16., 3., 10.];
        let mut live_key = [0; 32];
        let mut previous_bricks = 0;
        for i in 0..500 {
            let p = [-16. + f64::from(i) / 16., 3., 10.];
            log.extend(&[p]);
            let delta = send(
                &w,
                1,
                ClayDab {
                    op: ClayBrushOp::ClayAdd,
                    a: last,
                    b: p,
                    radius,
                    strength: 0.67,
                    plane: None,
                    color: None, finish: None,
                },
                i == 499,
            );
            last = p;
            let SdfNode::Clay { island, .. } = delta.live.sdf.shape.sculpt_root() else {
                panic!("missing clay field")
            };
            let bricks = island.bricks.len();
            times.push((
                delta.dab_ms,
                delta.mesh_ms,
                i,
                bricks.saturating_sub(previous_bricks),
                delta.updated_chunks.len(),
            ));
            previous_bricks = bricks;
            live_key = delta.live.sdf.key;
        }
        drop(w);
        thread.join().unwrap();
        assert_eq!(
            live_key,
            (*base.shape).clone().clay_sculpted(Arc::new(log), base.pitch).key(),
            "incremental differs from cold chronological replay"
        );
        times.sort_by(|a, b| a.0.total_cmp(&b.0));
        let (p99, mesh, point, created, chunks) = times[494];
        eprintln!("clay worker: 500 individual dabs, p99 {p99:.3} ms ({mesh:.3} ms meshing and packing, dab {point}, {created} new bricks, {chunks} chunks)");
        if !cfg!(debug_assertions) {
            assert!(p99 < 2., "release worker dab plus dirty-chunk mesh p99 {p99:.3} ms exceeds 2 ms");
        }
    }

    #[test]
    fn clay_worker_grab_and_surface_follow_match_cold_replay_and_pack_pbr_vertex() {
        use makepad_csg_sdf::clay::{composite_clay_finish, DEFAULT_METALLIC_U8, DEFAULT_ROUGHNESS_U8};
        let base = base();
        let (w, run) = ClayWorker::channel();
        let thread = std::thread::spawn(run);
        w.send(ClayCmd::SyncBase(base.clone()));
        let mut log = Strokes::default();
        let mut chunks: HashMap<Coord, ChunkUpdate> = HashMap::new();
        let mut live = None;
        let mut stream = |draft: u64, op: ClayBrushOp, radius: f64, finish: Option<[u8; 2]>, points: &[[f64; 3]]| {
            let mut last = points[0];
            for (k, &p) in points.iter().enumerate() {
                let dab = ClayDab { op, a: last, b: p, radius, strength: 1., plane: None, color: None, finish };
                let d = send(&w, draft, dab, k + 1 == points.len());
                last = p;
                for c in d.updated_chunks {
                    chunks.insert(c.coord, c);
                }
                live = Some(d.live);
            }
        };
        // A grab pulls the box's top up past one brush radius, dab by dab.
        let grab: Vec<[f64; 3]> = (0..=10).map(|k| [0., 0., 10. + 0.25 * f64::from(k)]).collect();
        log.begin(StrokeOp::Grab, 2., 1.);
        log.extend(&grab);
        stream(1, ClayBrushOp::Grab, 2., None, &grab);
        // A glossy metal layer traced back and forth three times over one arc of the flat top.
        let finish = [30, 220];
        let ks = (0..=12).chain((0..12).rev()).chain(1..=12);
        let follow: Vec<[f64; 3]> = ks.map(|k| [-3. + 0.5 * f64::from(k), 6., 10.]).collect();
        log.begin_styled(StrokeOp::SurfaceFollow, 1.5, 1., None, 0, None, Some(finish));
        log.extend(&follow);
        stream(2, ClayBrushOp::SurfaceFollow, 1.5, Some(finish), &follow);
        drop(stream);
        drop(w);
        thread.join().unwrap();
        let live = live.unwrap();
        let cold = (*base.shape).clone().clay_sculpted(Arc::new(log), base.pitch);
        assert_eq!(live.sdf.key, cold.key(), "the worker's grab and surface follow differ from the cold replay");
        let SdfNode::Clay { island, .. } = live.sdf.shape.sculpt_root() else { panic!("missing clay field") };
        let SdfNode::Clay { island: cold_island, .. } = cold.sculpt_root() else { panic!("missing cold clay field") };
        assert_eq!((island.finishes.signature(), island.bricks.signature()), (cold_island.finishes.signature(), cold_island.bricks.signature()));
        // Every packed vertex carries the finish the island bakes there, in slots 3 and 7.
        let (mut glossy, mut plain) = (0, 0);
        for c in chunks.values() {
            for v in c.vertices.chunks_exact(12) {
                let uv = composite_clay_finish(island.sample_finish([v[0], v[1], v[2]].map(f64::from)), [DEFAULT_ROUGHNESS_U8, DEFAULT_METALLIC_U8]);
                assert_eq!([v[3], v[7]].map(f32::to_bits), shown_finish(uv).map(f32::to_bits));
                let on_layer = (v[0].abs() < 2.5) && ((v[1] - 6.).abs() < 0.25) && v[2] > 10.35;
                if on_layer {
                    assert!(v[3] < 0.35 && v[7] > 0.6, "the layer's crown is glossy metal: {} {}", v[3], v[7]);
                    glossy += 1;
                } else if (v[0].abs() > 6. || v[1] < 3.) && v[2] > 9.9 && v[2] < 10.1 {
                    assert_eq!([v[3], v[7]], shown_finish([u16::from(DEFAULT_ROUGHNESS_U8) * 257, u16::from(DEFAULT_METALLIC_U8) * 257]));
                    plain += 1;
                }
            }
        }
        assert!(glossy > 10 && plain > 10, "{glossy} glossy and {plain} plain vertices");
    }

    #[test]
    fn clay_brick_cache_preserves_committed_surface_in_a_partially_edited_chunk() {
        let mut b = base();
        let mut log = Strokes::default();
        log.begin(StrokeOp::ClayAdd, 0.6, 1.);
        log.extend(&[[2., 2., 10.]]);
        b.shape = Arc::new((*b.shape).clone().clay_sculpted(Arc::new(log), b.pitch));
        b.key = b.shape.key();
        let mut work = Working::new(b);
        let mut dab = ClayDab {
            op: ClayBrushOp::ClayCarve,
            a: [9., 7., 10.],
            b: [9., 7., 10.],
            radius: 0.7,
            strength: 1.,
            plane: None,
            color: None, finish: None,
        };
        for finish in [false, true] {
            let mut dirty = BTreeSet::new();
            if finish {
                dab.b[0] += 0.75;
            }
            work.apply(1, &[dab], finish, &mut dirty, &mut BTreeSet::new());
            let d = work.publish(dirty, BTreeSet::new(), Instant::now());
            let chunk = d.updated_chunks.iter().find(|c| c.coord == [0; 3]).unwrap();
            for update in &d.updated_chunks {
                for bit in 0..512 {
                    let [x, y, z] = update.coord.map(|q| 8 * q);
                    let b = [x + bit % 8, y + bit / 8 % 8, z + bit / 64];
                    let occupied = (0..27).all(|i| {
                        work.island
                            .bricks
                            .get([b[0] + i % 3 - 1, b[1] + i / 3 % 3 - 1, b[2] + i / 9 - 1])
                            .is_some()
                    });
                    assert_eq!((update.mask[bit as usize / 16] >> (bit % 16)) & 1 != 0, occupied);
                }
            }
            let cold = work.island.mesh_chunk(chunk.coord, &|p| value(underlying(&work.base.shape), p));
            // The cache packs bricks in coordinate order. Compare indexed, wound triangles
            // by position and normal so iteration order cannot mask a missing resident surface.
            let index_triangles = |indices: &[u32], vertex: &dyn Fn(usize) -> [u32; 6]| {
                let mut tris: Vec<_> = indices
                    .chunks_exact(3)
                    .map(|t| [vertex(t[0] as usize), vertex(t[1] as usize), vertex(t[2] as usize)])
                    .collect();
                tris.sort_unstable();
                tris
            };
            let cached = index_triangles(&chunk.indices, &|i| {
                let v = &chunk.vertices[12 * i..];
                [v[0], v[1], v[2], v[4], v[5], v[6]].map(f32::to_bits)
            });
            let expected = index_triangles(&cold.indices, &|i| {
                let v = cold.vertices[i];
                let [x, y, z] = v.pos;
                let [a, b, c] = decode_oct_normal(v.oct_normal);
                [x, y, z, a, b, c].map(f32::to_bits)
            });
            assert!(!expected.is_empty());
            assert_eq!(cached, expected, "incremental upload disagrees with a cold 64-cell mesh");
        }
    }

    #[test]
    fn clay_spraypaint_recolors_cached_bricks_with_no_extraction() {
        let mut b = base();
        let mut log = Strokes::default();
        log.begin(StrokeOp::ClayAdd, 0.6, 1.);
        log.extend(&[[2., 2., 10.]]);
        b.shape = Arc::new((*b.shape).clone().clay_sculpted(Arc::new(log), b.pitch));
        b.key = b.shape.key();
        let albedo = b.albedo;
        let mut work = Working::new(b);
        let publish = |work: &mut Working, draft: u64, dab: ClayDab| {
            let (mut touched, mut recolored) = (BTreeSet::new(), BTreeSet::new());
            work.apply(draft, &[dab], true, &mut touched, &mut recolored);
            let sdf = touched.len();
            let d = work.publish(touched, recolored, Instant::now());
            (sdf, d.updated_chunks.into_iter().find(|c| c.coord == [0; 3]).expect("the blob's chunk"), d.live.sdf.key)
        };
        let colors = |c: &ChunkUpdate| c.vertices.chunks_exact(12).map(|v| [v[8], v[9], v[10]].map(f32::to_bits)).collect::<Vec<_>>();
        let geometry = |c: &ChunkUpdate| c.vertices.chunks_exact(12).map(|v| [v[0], v[1], v[2], v[4], v[5], v[6]].map(f32::to_bits)).collect::<Vec<_>>();
        let own = albedo.map(f32::to_bits);
        // Red clay on the committed blob: remeshed, its new surface baked red, the rest the part's own.
        let add = ClayDab { op: ClayBrushOp::ClayAdd, a: [2., 2., 10.4], b: [2., 2., 10.4], radius: 0.6, strength: 1., plane: None, color: Some([255, 0, 0, 255]), finish: None };
        let (sdf, added, added_key) = publish(&mut work, 1, add);
        let extracted = work.extractions;
        assert!(sdf > 0 && extracted > 0);
        let red = colors(&added).iter().filter(|c| **c == [1f32, 0., 0.].map(f32::to_bits)).count();
        let plain = colors(&added).iter().filter(|c| **c == own).count();
        assert!(red > 20 && plain > 20, "{red} red and {plain} unpainted vertices");
        // A green spray from above: no brick's field moves, no surface is extracted, and the
        // one chunk is packed again with the same vertices in new colours.
        let top = [2., 2., 11.];
        let spray = ClayDab { op: ClayBrushOp::Spraypaint, a: top, b: top, radius: 2., strength: 1., plane: Some((top, [0., 0., 1.])), color: Some([0, 255, 0, 255]), finish: None };
        let hash = work.island.content_hash;
        let (sdf, sprayed, sprayed_key) = publish(&mut work, 2, spray);
        assert_eq!((sdf, work.extractions, work.island.content_hash), (0, extracted, hash));
        assert_eq!(sprayed_key, added_key, "a colour-only dab keeps the live field's key");
        assert_eq!((geometry(&sprayed), &sprayed.indices, sprayed.mask), (geometry(&added), &added.indices, added.mask));
        let changed: Vec<_> = colors(&sprayed).into_iter().zip(colors(&added)).zip(geometry(&sprayed)).filter(|((now, was), _)| now != was).collect();
        assert!(changed.len() > 10, "{} vertices recoloured", changed.len());
        for (_, at) in &changed {
            assert!(f32::from_bits(at[2]) > 9.9, "the spray stayed on the surfaces that face it");
        }
        assert!(changed.iter().any(|((now, _), _)| f32::from_bits(now[1]) > 0.8 && f32::from_bits(now[0]) < 0.5), "the brush's centre is green");
        // Every packed colour is what the painted island bakes at that vertex now.
        let own_rgba = base_rgba(albedo);
        for (at, packed) in geometry(&sprayed).into_iter().zip(colors(&sprayed)) {
            let clay = work.island.sample_color([at[0], at[1], at[2]].map(|c| f64::from(f32::from_bits(c))));
            let rgba = makepad_csg_sdf::clay::composite_clay_color(clay, own_rgba);
            assert_eq!(packed, [0, 1, 2].map(|k| shown_color(rgba, own_rgba, albedo)[k].to_bits()));
        }
    }

    #[test]
    fn clay_layer_removes_emptied_chunks_and_preserves_untouched_chunks() {
        let mut b = base();
        let center = [6., 6., 6.];
        let ball = SdfNode::Capsule {
            a: center,
            b: center,
            radius: 0.65,
        };
        b.shape = Arc::new(SdfShape {
            root: ball,
            min: [5.35; 3],
            max: [6.65; 3],
            materials: vec![],
        });
        b.key = b.shape.key();
        let (w, run) = ClayWorker::channel();
        let thread = std::thread::spawn(run);
        w.send(ClayCmd::SyncBase(b));
        let press = ClayDab {
            op: ClayBrushOp::ClayAdd,
            a: center,
            b: center,
            radius: 0.8,
            strength: 1.,
            plane: None,
            color: None, finish: None,
        };
        let added = send(&w, 1, press, true);
        let mut cache = HashMap::from([([1, 0, 0], 9)]);
        for c in added.updated_chunks {
            PartClayChunks::install(&mut cache, c.coord, c.indices.is_empty(), || 7);
        }
        assert_eq!(cache.get(&[0, 0, 0]), Some(&7), "the materialized surface must allocate its chunk");
        assert_eq!(
            PartClayChunks::install(&mut cache, [0, 0, 0], false, || panic!("replaced resident geometry")),
            Some(&7)
        );
        let carved = send(
            &w,
            2,
            ClayDab {
                op: ClayBrushOp::ClayCarve,
                radius: 1.75,
                ..press
            },
            true,
        );
        assert!(carved.updated_chunks.iter().any(|c| c.coord == [0, 0, 0] && c.indices.is_empty()));
        for c in carved.updated_chunks {
            assert_ne!(c.coord, [1, 0, 0], "the carving dab touched an unrelated chunk");
            PartClayChunks::install(&mut cache, c.coord, c.indices.is_empty(), || 8);
        }
        assert_eq!(cache, HashMap::from([([1, 0, 0], 9)]));
        drop(w);
        thread.join().unwrap();
    }
    fn box_mesh(half: [f64; 3]) -> TriMesh {
        let mut m = TriMesh::new();
        m.vertices = (0..8).map(|c| makepad_csg_math::Vec3d::new(if c & 1 == 0 { -half[0] } else { half[0] }, if c & 2 == 0 { -half[1] } else { half[1] }, if c & 4 == 0 { -half[2] } else { half[2] })).collect();
        // Each face's four corners, counter-clockwise seen from outside.
        for [a, b, c, d] in [[0, 4, 6, 2], [1, 3, 7, 5], [0, 1, 5, 4], [2, 6, 7, 3], [0, 2, 3, 1], [4, 5, 7, 6]] {
            m.triangles.extend([[a, b, c], [a, c, d]]);
        }
        m
    }

    /// `island` over the test box, its box grown to hold the island as a build's field is.
    fn clay_shape(island: ClayIsland, of: SdfNode) -> Arc<SdfShape> {
        let (mut min, mut max) = ([-20., -20., -10.], [20., 20., 10.]);
        if let Some((lo, hi)) = island.bounds {
            for k in 0..3 {
                min[k] = f64::min(min[k], lo[k]);
                max[k] = f64::max(max[k], hi[k]);
            }
        }
        Arc::new(SdfShape { root: SdfNode::Clay { island: Arc::new(island), of: Box::new(of) }, min, max, materials: vec![] })
    }

    /// The base with a red bump on its top face, the island anchored to that face.
    fn anchored_base() -> (Base, Strokes) {
        use makepad_csg_sdf::clay::{AnchorFace, AnchorFeature, AnchorRole, RigidPose};
        use makepad_csg_sdf::strokes::{StrokeAnchorRecord, Swatch};
        let mut b = base();
        let top = RigidPose { origin: [0., 0., 10.], ..RigidPose::IDENTITY };
        let record = StrokeAnchorRecord { feature: AnchorFeature { id: "box".into(), instance: 0 }, role: AnchorRole::Named(AnchorFace::Top), bake_pose: top };
        let mut log = Strokes::default();
        let red = log.slot_for(Swatch { rgb: [1., 0., 0.], filament: None });
        let anchor = log.register_anchor(record.clone());
        log.begin_colored(StrokeOp::ClayAdd, 2., 1., None, anchor, Some(red));
        log.extend(&[[0., 0., 10.], [1., 0.5, 10.]]);
        let root = b.shape.root.clone();
        let island = makepad_csg_sdf::clay_regen::bake_island(b.pitch, &log, Some((&record, top, AnchorStatus::Bound)), &|p| value(&root, p));
        b.shape = clay_shape(island, root);
        b.key = b.shape.key();
        (b, log)
    }

    #[test]
    fn clay_layer_tier1_transport_keeps_resident_chunks_and_conservative_mask() {
        use makepad_csg_sdf::clay::RigidPose;
        let (b, _) = anchored_base();
        let SdfNode::Clay { island, of } = b.shape.sculpt_root() else { panic!("no clay") };
        let (island, of) = (island.clone(), of.clone());
        let mut work = Working::new(b.clone());
        // The committed surface, resident: every chunk of the island extracted and installed.
        let all: BTreeSet<Coord> = island.bricks.iter().map(|(c, _)| c).collect();
        let seeded = work.publish(all, BTreeSet::new(), Instant::now());
        assert!(seeded.part_masks.is_none(), "an unmoved island's masks are its chunks' own");
        let mut part = PartClayChunks { key: b.key, epoch: b.epoch, pitch: b.pitch, scale: [1.; 3], ..Default::default() };
        part.pose(&island);
        let mut resident: HashMap<Coord, usize> = HashMap::new();
        for (n, c) in seeded.updated_chunks.into_iter().enumerate() {
            PartClayChunks::install(&mut resident, c.coord, c.indices.is_empty(), || n);
            if c.mask.iter().any(|&bits| bits != 0) {
                part.masks.insert(c.coord, c.mask);
            }
        }
        assert!(!resident.is_empty() && !part.masks.is_empty() && part.is_identity_transport);
        let (before, extracted) = (resident.clone(), work.extractions);

        // Tier 1: the face rose 3.3 mm, slid, and turned 30 degrees about its normal.
        let (sin, cos) = 30f64.to_radians().sin_cos();
        let next = RigidPose { origin: [2.9, -1.3, 13.3], u: [cos, sin, 0.], v: [-sin, cos, 0.], normal: [0., 0., 1.] };
        let mut moved = (*island).clone();
        moved.set_anchor_pose(next, AnchorStatus::Bound);
        let shape = clay_shape(moved.clone(), *of);
        let next_base = Base { key: shape.key(), shape, ..b.clone() };
        assert_ne!(next_base.key, b.key, "a moved island keys anew");
        // The layer's part: the new key and pose, every resident chunk as it was, nothing queued.
        assert!(part.is_transport_of(next_base.key, &moved) && part.transport(next_base.key, &moved));
        assert_eq!((part.key, part.from_canonical, part.to_canonical, part.is_identity_transport), (next_base.key, moved.from_canonical, moved.to_canonical, false));
        assert!(part.pending.is_empty() && part.shown_masks().is_empty() && part.mask_dirty, "the canonical masks are held back at the new pose");
        assert_eq!(resident, before);
        assert!(!part.transport(next_base.key, &moved), "the same field again is no move");
        let mut edited = moved.clone();
        edited.materialize_region([9.; 3], [9.5; 3], &|_| 1.);
        assert!(!part.is_transport_of([7; 32], &edited), "other bricks are no transport");
        // The worker's island: the same bricks and meshes, no extraction, one delta with the
        // part-frame masks and no chunk.
        assert!(work.transport(next_base.clone()));
        let delta = work.publish(BTreeSet::new(), BTreeSet::new(), Instant::now());
        assert_eq!((work.extractions, delta.updated_chunks.len(), delta.base_key, delta.live.sdf.key), (extracted, 0, next_base.key, next_base.key));
        assert_eq!(delta.active_bounds_mm.map(|(lo, hi)| (lo, hi)), moved.bounds.map(|(lo, hi)| (lo.map(|x| x as f32), hi.map(|x| x as f32))));
        let masks = delta.part_masks.expect("a moved island sends part-frame masks");
        // Conservative: each masked part brick's eight corners lie in canonical bricks that
        // are occupied with all their neighbours.
        let edge = 8. * f64::from(b.pitch);
        let interior = |p: [f64; 3]| {
            let c = apply_rigid(&moved.to_canonical, p).map(|v| (v / edge).floor() as i32);
            (0..27).all(|i| work.island.bricks.get([c[0] + i % 3 - 1, c[1] + i / 3 % 3 - 1, c[2] + i / 9 - 1]).is_some())
        };
        let mut masked = 0;
        for (chunk, bits) in &masks {
            for bit in 0..512i32 {
                if (bits[bit as usize / 16] >> (bit % 16)) & 1 == 0 {
                    continue;
                }
                masked += 1;
                let brick = [chunk[0] * 8 + bit % 8, chunk[1] * 8 + bit / 8 % 8, chunk[2] * 8 + bit / 64];
                for corner in 0..8 {
                    let p: [f64; 3] = std::array::from_fn(|k| f64::from(brick[k] + ((corner >> k) & 1)) * edge);
                    assert!(interior(p), "part brick {brick:?} is masked with a corner outside the clay's interior");
                }
            }
        }
        let canonical: u32 = part.masks.values().flatten().map(|bits| bits.count_ones()).sum();
        assert!(masked > 0 && masked <= canonical as i32, "{masked} part bricks masked of {canonical} canonical");
        // The moved clay draws through its pose: a canonical vertex lands on the moved face.
        let frame = mul_affine(ID, part.from_canonical);
        let inverse = mul_linear_inv(ID, part.to_canonical);
        let top = apply_rigid(&frame, [0., 0., 10.]);
        assert!((0..3).all(|k| (top[k] - next.origin[k]).abs() < 1e-12));
        let back = apply_rigid(&inverse, top);
        assert!((0..3).all(|k| (back[k] - [0., 0., 10.][k]).abs() < 1e-12));
        // A dab in the part's frame lands on the moved island, in its canonical bricks.
        let at = apply_rigid(&moved.from_canonical, [6., -5., 10.]);
        let dab = ClayDab { op: ClayBrushOp::ClayAdd, a: at, b: at, radius: 1., strength: 1., plane: None, color: None, finish: None };
        let (mut touched, mut recolored) = (BTreeSet::new(), BTreeSet::new());
        work.apply(1, &[dab], true, &mut touched, &mut recolored);
        let root = underlying(&next_base.shape);
        let part_field = |p: [f64; 3]| work.island.sample(p, &|q| value(root, q));
        let above = |p: [f64; 3]| [p[0], p[1], p[2] + 0.5];
        assert!(!touched.is_empty() && part_field(above(at)) < 0., "the dab raised the moved face where the brush was");
        assert!(work.island.sample_canonical([6., -5., 10.5], &|p| value(root, apply_rigid(&moved.from_canonical, p))) < 0., "in the canonical frame it is where the face was baked");
        let after = work.publish(touched, recolored, Instant::now());
        assert!(!after.updated_chunks.is_empty() && after.part_masks.is_some() && work.extractions > extracted);
    }

    #[test]
    fn clay_worker_tier3_atomic_revision_swap_and_epoch_cancel() {
        use makepad_csg_sdf::clay_regen::{bake_island, regenerate_tiers_1_2, RegenTier};
        // A bump on the top of a 20 mm high box; the box then grows 0.4 mm taller under it.
        let mut log = Strokes::default();
        log.begin(StrokeOp::ClayAdd, 1.5, 1.);
        log.extend(&[[0., 0., 10.], [1., 0., 10.]]);
        log.begin(StrokeOp::Smooth, 1.5, 1.);
        log.extend(&[[0.5, 0., 10.8]]);
        let low = box_mesh([20., 20., 10.]);
        let low_field = LocalBaseField::whole(&low);
        let baked = bake_island(DEFAULT_PITCH_MM, &log, None, &|p| low_field.signed_distance(p));
        let tall = Arc::new(box_mesh([20., 20., 10.4]));
        let tier2 = regenerate_tiers_1_2(&baked, None, &tall, None, AnchorStatus::Bound, &log);
        assert_eq!(tier2.tier, RegenTier::Tier2Transfer);
        let plan = tier2.tier3_plan.clone().expect("the strokes reach the raised top");
        let log = Arc::new(log);
        let of = SdfNode::Box { size: [40., 40., 20.8], radius: 0. };
        let tier2_base = |epoch: u64| {
            let shape = Arc::new(SdfShape { root: SdfNode::Clay { island: Arc::new(tier2.island.clone()), of: Box::new(of.clone()) }, min: [-20., -20., -10.4], max: [20., 20., 12.5], materials: vec![] });
            Base { object: "box".into(), key: shape.key(), shape, to_printer: ID, pitch: DEFAULT_PITCH_MM, albedo: [0.8, 0.6, 0.4], epoch }
        };
        let job = |epoch: u64, key: ShapeKey| ClayCmd::RegenTier3 { object: "box".into(), epoch, tier2_key: key, mesh: tall.clone(), strokes: log.clone(), plan: plan.clone() };
        // What the replay makes of it, computed here.
        let expected = {
            let mut work = Working::new(tier2_base(1));
            work.regen_tier3(&tall, &log, &plan, &|| false).expect("not cancelled");
            work.island
        };
        assert_ne!(expected.content_hash, tier2.island.content_hash, "the replay refines the transfer");

        let (w, run) = ClayWorker::channel();
        let thread = std::thread::spawn(run);
        let first = tier2_base(1);
        w.send_all([ClayCmd::SyncBase(first.clone()), job(1, first.key)]);
        // One coherent delta: the refined island, its chunks, the next revision.
        let d = w.output.recv().unwrap();
        assert_eq!((d.epoch, d.revision, d.base_key), (1, 1, first.key));
        let SdfNode::Clay { island: live, .. } = d.live.sdf.shape.sculpt_root() else { panic!("no clay") };
        assert_eq!((live.content_hash, live.colors.signature()), (expected.content_hash, expected.colors.signature()));
        assert!(!d.updated_chunks.is_empty() && d.part_masks.is_none());
        assert_eq!(d.tier3_sig, Some((expected.bricks.signature(), expected.colors.signature())), "the delta says it is the replay's island");
        for c in &d.updated_chunks {
            assert!(c.indices.iter().all(|&j| (j as usize) < c.vertices.len() / 12));
        }
        // The layer's rule for it: the same base and epoch, a newer revision.
        let mut part = PartClayChunks { key: first.key, epoch: 1, ..Default::default() };
        let takes = |p: &PartClayChunks, d: &ClayChunkDelta| p.key == d.base_key && p.epoch == d.epoch && p.revision < d.revision;
        assert!(takes(&part, &d));
        part.revision = d.revision;
        assert!(!takes(&part, &d), "a revision is installed once");
        // The committed field of that replay (another key, the same island where it was) is
        // then these chunks: taken as a move, nothing uploaded again. The transfer is not.
        part.pose(&tier2.island);
        assert!(!part.is_transport_of([7; 32], &expected), "before the delta the chunks show the transfer");
        (part.clay_sig, part.tier3_sent) = (d.tier3_sig, Some(first.key));
        assert!(!part.is_transport_of([7; 32], &expected), "nor before its replay landed");
        part.tier3_landed = true;
        assert!(part.is_transport_of([7; 32], &expected) && !part.is_transport_of(first.key, &expected) && !part.is_transport_of([7; 32], &tier2.island));
        assert!(part.transport([7; 32], &expected) && part.key == [7; 32] && part.chunks.is_empty() && part.pending.is_empty());
        part.key = first.key;
        // A replay for another field, or for an epoch the worker does not hold, does nothing.
        w.send_all([job(1, [9; 32]), job(5, first.key)]);
        // An epoch 2 replay with the epoch 3 base already waiting behind it: superseded, it
        // is cancelled at its first poll and nothing of it is published.
        let (second, third) = (tier2_base(2), tier2_base(3));
        w.send_all([ClayCmd::SyncBase(second.clone()), job(2, second.key), ClayCmd::SyncBase(third.clone())]);
        let dab = ClayDab { op: ClayBrushOp::ClayAdd, a: [8., 8., 10.4], b: [8., 8., 10.4], radius: 0.8, strength: 1., plane: None, color: None, finish: None };
        w.send(ClayCmd::ApplyDabs { object: "box".into(), epoch: 3, draft: 1, dabs: vec![dab], finish: true });
        let next = w.output.recv().unwrap();
        assert_eq!((next.epoch, next.revision, next.base_key), (3, 1, third.key), "the first delta after is the new epoch's own");
        assert_eq!(next.tier3_sig, None, "a drawn stroke's island is no replay's");
        assert!(!takes(&part, &next), "and the layer's part of the old epoch never takes it");
        let SdfNode::Clay { island: live, .. } = next.live.sdf.shape.sculpt_root() else { panic!("no clay") };
        // The superseded replay left the epoch 3 island the transfer's own, with the dab on it.
        let far = makepad_csg_sdf::clay_regen::brick_of_point([0., 0., 10.4], DEFAULT_PITCH_MM);
        assert_eq!(live.bricks.get(far), tier2.island.bricks.get(far));
        assert!(w.output.try_recv().is_err(), "nothing else was published");
        // A replay does not run over a stroke being drawn.
        w.send(ClayCmd::ApplyDabs { object: "box".into(), epoch: 3, draft: 2, dabs: vec![ClayDab { a: [9., 8., 10.4], b: [9., 8., 10.4], ..dab }], finish: false });
        let drawing = w.output.recv().unwrap();
        w.send(job(3, third.key));
        w.send(ClayCmd::ApplyDabs { object: "box".into(), epoch: 3, draft: 2, dabs: vec![ClayDab { a: [9., 8., 10.4], b: [9.5, 8., 10.4], ..dab }], finish: true });
        let finished = w.output.recv().unwrap();
        assert_eq!((drawing.revision, finished.revision), (2, 3));
        let SdfNode::Clay { island: live, .. } = finished.live.sdf.shape.sculpt_root() else { panic!("no clay") };
        assert_eq!(live.bricks.get(far), tier2.island.bricks.get(far), "the open stroke kept the replay out");
        drop(w);
        thread.join().unwrap();
    }
}
