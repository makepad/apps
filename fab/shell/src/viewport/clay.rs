//! Live clay in part-local millimetres. A single worker owns replay and meshing.
//! Both viewport passes share the resident geometry for each dirty chunk.
use super::*;
use crate::tools::sculpt;
use makepad_csg_sdf::clay::{
    affected_mesh_bricks, chunk_of_brick, decode_oct_normal, dirty_chunks, stroke_op_to_clay, ClayBrickMesh, ClayBrushOp, ClayDab,
    ClayIsland, BAND_HALF_CELLS, DEFAULT_PITCH_MM,
};
use makepad_csg_sdf::strokes::{StrokeOp, Strokes};
use makepad_csg_sdf::{distance, SdfNode, SdfShape};
use makepad_widgets_core::makepad_platform::thread::ThreadOptions;
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};
use std::sync::{mpsc, Mutex};
use std::time::Instant;

type Coord = [i32; 3];
type Frame = [[f64; 4]; 3];
type ShapeKey = [u8; 32];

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
            if self.space.x > 0.5 {
                wp = vec3(wp.x, wp.z, 0.0 - wp.y)
                wn = vec3(wn.x, wn.z, 0.0 - wn.y)
            }
            let view4 = self.draw_pass.camera_view * vec4(wp, 1.0)
            self.v_view = view4.xyz
            self.v_vnormal = (self.draw_pass.camera_view * vec4(wn, 0.0)).xyz
            let clip = self.draw_pass.camera_projection * view4
            self.vertex_pos = vec4(clip.xyz - vec3(0.0, 0.0, 0.0000001 * clip.w), clip.w)
        }
        pixel: fn() -> vec4f {
            var n = normalize(self.v_normal)
            if dot(normalize(self.v_vnormal), self.v_view) > 0.0 { n = 0.0 - n }
            let base = self.v_color.xyz
            let albedo = pow(max(base, vec3(0.0, 0.0, 0.0)), vec3(2.2, 2.2, 2.2))
            let l = normalize(self.u_sun_dir.xyz)
            let hemi = mix(self.u_sun_ground.xyz, self.u_sun_sky.xyz, clamp(n.z * 0.5 + 0.5, 0.0, 1.0))
            let lit = albedo * (hemi + self.u_sun_color.xyz * max(dot(n, l), 0.0)) * self.u_sun_dir.w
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
    matches!(op, StrokeOp::ClayAdd | StrokeOp::ClayCarve | StrokeOp::Smooth | StrokeOp::Flatten | StrokeOp::Spraypaint { .. })
}

pub(super) fn routed(part: &PlatePart, drafts: &[&sculpt::Stroke]) -> bool {
    part.sdf
        .as_ref()
        .is_some_and(|s| matches!(s.shape.sculpt_root(), SdfNode::Clay { .. }) || drafts.iter().any(|d| grid(d.op)))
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

enum ClayCmd {
    SyncBase(Base),
    HoverPrewarm {
        object: String,
        epoch: u64,
        point: [f64; 3],
        radius: f64,
    },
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
    live: LiveSdf,
    finished: Option<u64>,
    active_bounds_mm: Option<([f32; 3], [f32; 3])>,
    dab_ms: f64,
    mesh_ms: f64,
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

/// One brick's packed vertices, and its extracted mesh: a colour-only dab bakes the mesh's
/// colours anew and repacks them, with no extraction.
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
            vertices.extend_from_slice(&[x, y, z, crate::api::FILAMENT_ROUGHNESS, nx, ny, nz, 0., r, g, b, a]);
        }
        Self { vertices, mesh }
    }

    /// Bake the colours anew from `island`. Returns whether any vertex changed.
    fn recolor(&mut self, island: &ClayIsland, albedo: [f32; 3]) -> bool {
        let before: Vec<[u8; 4]> = self.mesh.vertices.iter().map(|v| v.rgba).collect();
        let own = base_rgba(albedo);
        island.recolor_brick_mesh(own, &mut self.mesh);
        let mut changed = false;
        for ((v, was), packed) in self.mesh.vertices.iter().zip(before).zip(self.vertices.chunks_exact_mut(12)) {
            if v.rgba != was {
                packed[8..].copy_from_slice(&shown_color(v.rgba, own, albedo));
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
    dirty: BTreeSet<Coord>,
    // The bricks the open gesture has recoloured: rolled back with the provisional sphere.
    color_dirty: BTreeSet<Coord>,
    // Surface extractions so far: a colour-only dab adds none.
    extractions: usize,
    active: Option<u64>,
    finished: Option<u64>,
    replay_legacy: bool,
    revision: u64,
    points: Strokes,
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
            finished: None,
            base,
            island,
            singleton: None,
            dirty: BTreeSet::new(),
            color_dirty: BTreeSet::new(),
            extractions: 0,
            active: None,
            revision: 0,
            points: Strokes::default(),
        }
    }

    fn prewarm(&mut self, p: [f64; 3], radius: f64) {
        let reach = radius * 1.45 + f64::from(BAND_HALF_CELLS * self.island.pitch);
        // Keep only the latest cursor neighbourhood. Seed it from the previous
        // one through apply_dab_cached's same pristine-brick store.
        let root = underlying(&self.base.shape);
        self.warm
            .prewarm_region(p.map(|x| x - reach), p.map(|x| x + reach), &|p| value(root, p));
    }

    /// `touched`: the bricks whose field changed; `recolored`: those whose colour did.
    fn apply(&mut self, draft: u64, dabs: &[ClayDab], finish: bool, touched: &mut BTreeSet<Coord>, recolored: &mut BTreeSet<Coord>) {
        let node = underlying(&self.base.shape);
        let sample = |p| value(node, p);
        if std::mem::take(&mut self.replay_legacy) {
            if let SdfNode::Sculpt { strokes, .. } = self.base.shape.sculpt_root() {
                self.island = ClayIsland::from_strokes(self.base.pitch, strokes, &sample);
                // Changing from analytic tubes to ordered grid replay also changes
                // the surface of any earlier strokes, including distant ones.
                touched.extend(self.island.bricks.iter().map(|(coord, _)| coord));
            }
        }
        for &dab in dabs {
            let first = self.active != Some(draft);
            if first {
                self.singleton = Some(self.island.clone());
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
                    a: points[k.saturating_sub(1)],
                    b: points[k],
                    radius: dab.radius as f32 as f64,
                    strength: dab.strength as f32 as f64,
                    ..dab
                };
                let dirty = self.island.apply_dab_full(&canonical, &sample, Some(&self.warm.bricks));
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
        for &brick in &affected {
            let mesh = self.island.mesh_brick_colored(brick, &|p| value(root, p), own);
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
            live,
            finished: self.finished,
            active_bounds_mm: self.island.bounds.map(|(a, b)| (a.map(|x| x as f32), b.map(|x| x as f32))),
            dab_ms: started.elapsed().as_secs_f64() * 1000.,
            mesh_ms,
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
            while rx.recv().is_ok() {
                let commands = std::mem::take(&mut *inbox.lock().unwrap());
                let mut edits = BTreeMap::<String, (Instant, BTreeSet<Coord>, BTreeSet<Coord>)>::new();
                for cmd in commands {
                    if stopped.load(std::sync::atomic::Ordering::Acquire) {
                        return;
                    }
                    match cmd {
                        #[cfg(test)]
                        ClayCmd::InspectWarm(reply) => {
                            reply.send(parts.values().map(|p| p.warm.bricks.len()).sum()).unwrap();
                        }
                        ClayCmd::SyncBase(base) => {
                            edits.remove(&base.object);
                            parts.insert(base.object.clone(), Working::new(base));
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
        let mut inbox = self.inbox.lock().unwrap();
        if matches!(cmd, ClayCmd::HoverPrewarm { .. }) && matches!(inbox.back(), Some(ClayCmd::HoverPrewarm { .. })) {
            inbox.pop_back();
        }
        inbox.push_back(cmd);
        drop(inbox);
        let _ = self.wake.try_send(());
    }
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
#[derive(Default)]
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
}

impl PartClayChunks {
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
        if masks_changed {
            // Ordered headers for binary search, followed by 512 packed bits per chunk.
            // Sixteen RGBA texels per entry keep rows and blocks aligned.
            let blocks = self.masks.len().clamp(1, 64);
            let width = blocks * 16;
            let height = self.masks.len().max(1).div_ceil(blocks);
            let mut data = vec![0.; width * height * 4];
            for (record, (coord, bits)) in data.chunks_exact_mut(64).zip(&self.masks) {
                for k in 0..3 {
                    record[k] = coord[k] as f32;
                }
                for (dst, &v) in record[4..].iter_mut().zip(bits) {
                    *dst = f32::from(v);
                }
            }
            self.mask_size = [width as f32, height as f32];
            self.mask_texture = (!self.masks.is_empty()).then(|| {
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
}

impl ClayLayer {
    pub(super) fn has_chunks(&self) -> bool {
        self.parts.values().any(|p| !p.chunks.is_empty())
    }
    pub(super) fn take_woke(&self) -> bool {
        self.worker.as_ref().is_some_and(|w| w.signal.check_and_clear())
    }

    pub(super) fn sync(&mut self, cx: &mut Cx, state: &AppState, sdf: &mut sdf::SdfLayer) -> bool {
        let hover = sculpt::hover_model(state);
        let mut changed = false;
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
                    if (waiting || matched) && !sdf.draws_committed(&part.object, field.key) {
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
                let reset = old.is_none_or(|p| {
                    p.key != field.key
                        || p.sent.len() > drafts.len()
                        || p.sent.iter().zip(drafts).any(|(&(id, n, _), s)| id != s.id || n > s.model.len())
                });
                if reset {
                    self.epoch += 1;
                    let pitch = match field.shape.sculpt_root() {
                        SdfNode::Clay { island, .. } => island.pitch,
                        _ => DEFAULT_PITCH_MM,
                    };
                    let scale = match &field.shape.root {
                        SdfNode::Deform {
                            deform: makepad_csg_sdf::SdfDeform::Stretch { scale },
                            ..
                        } => scale.map(|x| x as f32),
                        _ => [1.; 3],
                    };
                    let part_chunks = PartClayChunks {
                        epoch: self.epoch,
                        key: field.key,
                        pitch,
                        scale,
                        ..Default::default()
                    };
                    changed |= self
                        .parts
                        .insert(part.object.clone(), part_chunks)
                        .is_some_and(|p| p.live.is_some());
                    let albedo = sdf::tile_look(&field.shape.materials, part.color, state.view.colours, None)
                        .albedo
                        .map(|c| c.max(0.).powf(1. / 2.2));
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
                let p = self.parts.get_mut(&part.object).unwrap();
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
                        worker.send(ClayCmd::HoverPrewarm {
                            object: part.object.clone(),
                            epoch: p.epoch,
                            point,
                            radius,
                        });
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
                        })
                        .collect();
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
            self.parts.retain(|object, p| {
                if keep.contains(object) {
                    return true;
                }
                if let Some(w) = &self.worker {
                    w.send(ClayCmd::ClearPreview(object.clone()));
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
                p.revision = delta.revision;
                for chunk in delta.updated_chunks {
                    p.pending.insert(chunk.coord, chunk);
                }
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
                &[p.masks.len() as f32, p.mask_size[0], p.mask_size[1], 1. / (8. * p.pitch)],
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
            if let Some(light) = lit {
                shade.place(p.to_printer, p.model_from_printer, p.code, true);
                super::print::bind_light(&mut shade.draw_vars, cx.cx, light);
                for g in p.chunks.values() {
                    shade.draw(cx.cx, g);
                }
            } else {
                aux.place(p.to_printer, p.model_from_printer, p.code, false);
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
                        color: None,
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
                    color: None,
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
            color: None,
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
        let add = ClayDab { op: ClayBrushOp::ClayAdd, a: [2., 2., 10.4], b: [2., 2., 10.4], radius: 0.6, strength: 1., plane: None, color: Some([255, 0, 0, 255]) };
        let (sdf, added, added_key) = publish(&mut work, 1, add);
        let extracted = work.extractions;
        assert!(sdf > 0 && extracted > 0);
        let red = colors(&added).iter().filter(|c| **c == [1f32, 0., 0.].map(f32::to_bits)).count();
        let plain = colors(&added).iter().filter(|c| **c == own).count();
        assert!(red > 20 && plain > 20, "{red} red and {plain} unpainted vertices");
        // A green spray from above: no brick's field moves, no surface is extracted, and the
        // one chunk is packed again with the same vertices in new colours.
        let top = [2., 2., 11.];
        let spray = ClayDab { op: ClayBrushOp::Spraypaint, a: top, b: top, radius: 2., strength: 1., plane: Some((top, [0., 0., 1.])), color: Some([0, 255, 0, 255]) };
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
            color: None,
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
}
