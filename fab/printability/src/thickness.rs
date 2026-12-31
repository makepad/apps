//! Local wall thickness per facet of a closed mesh, in printer millimetres: a ray from each
//! facet into the solid finds the wall opposite it. About five short rays a facet through the
//! mesh's box tree, so linear in the facets; the searches stop at [`ThicknessConfig::search_max_mm`].

use crate::mesh::stopped;
use makepad_csg_math::{dvec3, Vec3d};
use makepad_csg_mesh::{bvh::Bvh, TriMesh};
use std::collections::HashMap;

/// Per-part local wall thickness analysis result (mesh stage).
#[derive(Clone, Debug)]
pub struct ThicknessMap {
    /// Quantized severity per triangle: 0 = safe (>= warn_mm), 1..=5 = progressively thinner,
    /// 5 = critical (< critical_mm, unprintable with current nozzle).
    pub degrees: Vec<u8>,
    /// Local wall thickness in mm per triangle (f32::INFINITY when no opposing wall within search_max_mm).
    pub mm: Vec<f32>,
    /// Global minimum measured wall thickness across the part (None if open/empty).
    pub min_mm: Option<f64>,
    /// 3D location (printer frame mm) of the thinnest feature.
    pub min_at: Option<[f64; 3]>,
    /// Connected patches of triangles thinner than `warn_mm`, sorted thinnest/largest first.
    pub patches: Vec<ThinPatch>,
}

#[derive(Clone, Debug)]
pub struct ThinPatch {
    pub part: usize,
    pub area_mm2: f64,
    pub min_mm: f64,
    pub mean_mm: f64,
    pub center: [f64; 3],
    pub degree: u8,
    pub triangle_count: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThicknessConfig {
    /// Nozzle line width (mm); walls below `critical_mm = line_width * 1.05` get degree 5.
    pub critical_mm: f64,
    /// Minimum safe two-perimeter wall (mm); default `line_width * 2.0` (0.8 mm for 0.4 mm nozzle).
    pub warn_mm: f64,
    /// Upper clamp for ray searches (mm); default `warn_mm * 3.0`.
    pub search_max_mm: f64,
    /// Maximum dot product n_f . n_h to count hit triangle h as an opposing wall (default -0.4226 = cos(115 deg)).
    pub opposing_cos: f64,
}

impl ThicknessConfig {
    /// The limits of a nozzle laying lines `line_width` mm wide.
    pub fn for_line_width(line_width: f64) -> Self {
        let warn_mm = line_width * 2.0;
        Self { critical_mm: line_width * 1.05, warn_mm, search_max_mm: warn_mm * 4.5, opposing_cos: -0.4226 }
    }

    /// A wall `t` mm thick as its degree, 0 (safe) to 5 (under a line).
    pub fn degree(&self, t: f64) -> u8 {
        if !(t < self.warn_mm) {
            return 0;
        }
        if t < self.critical_mm {
            return 5;
        }
        match t / self.warn_mm {
            r if r >= 0.85 => 1,
            r if r >= 0.70 => 2,
            r if r >= 0.55 => 3,
            _ => 4,
        }
    }
}

/// A 0.4 mm line: the plan's defaults.
impl Default for ThicknessConfig {
    fn default() -> Self {
        Self::for_line_width(0.4)
    }
}

/// How far (mm) inside its facet a ray starts.
const EPS: f64 = 1e-4;
/// Facets under this area (mm²) measure nothing.
const MIN_AREA: f64 = 1e-10;
/// A patch under this area (mm²) is a speckle, dropped unless it is under a line thick.
const SPECKLE_MM2: f64 = 0.25;
/// The fallback cone's tilt off the facet's inward normal: cos and sin of 20 degrees.
const CONE: (f64, f64) = (0.939_692_620_785_908_4, 0.342_020_143_325_668_7);

/// A mesh's triangles over welded vertices: `ids[v]` is position `v`'s welded vertex (dense, in
/// order of first appearance), and triangle `i` stays triangle `i`.
pub(crate) fn welded_mesh(positions: impl Iterator<Item = [f64; 3]>, ids: &[usize], triangles: impl Iterator<Item = [u32; 3]>) -> TriMesh {
    let mut mesh = TriMesh::new();
    mesh.vertices = vec![Vec3d::ZERO; ids.iter().max().map_or(0, |&n| n + 1)];
    for (p, &id) in positions.zip(ids) {
        mesh.vertices[id] = dvec3(p[0], p[1], p[2]);
    }
    mesh.triangles = triangles.map(|t| t.map(|v| ids[v as usize] as u32)).collect();
    mesh
}

/// The local wall thickness of `mesh` (closed, outward, its vertices welded) per triangle, `bvh`
/// built of it. Its patches say `part_index`.
pub fn analyze_part_thickness(part_index: usize, mesh: &TriMesh, bvh: &Bvh, cfg: ThicknessConfig) -> ThicknessMap {
    analyze_stoppable(part_index, mesh, bvh, cfg, true, &|| false).expect("nothing stops it")
}

/// [`analyze_part_thickness`], None once `stop` is true (asked as the plate's checks ask it).
pub(crate) fn analyze_stoppable(part_index: usize, mesh: &TriMesh, bvh: &Bvh, cfg: ThicknessConfig, build_patches: bool, stop: &dyn Fn() -> bool) -> Option<ThicknessMap> {
    let n = mesh.triangles.len();
    // per facet: its centre, unit outward normal and area
    let faces: Vec<(Vec3d, Vec3d, f64)> = (0..n).map(|f| {
        let (a, b, c) = mesh.triangle_vertices(f);
        let normal = (b - a).cross(c - a);
        ((a + b + c) * (1.0 / 3.0), normal.normalize(), normal.length() * 0.5)
    }).collect();
    let opposing = |f: usize, h: u32| {
        let (tf, th) = (mesh.triangles[f], mesh.triangles[h as usize]);
        h as usize != f && !tf.iter().any(|v| th.contains(v)) && faces[f].1.dot(faces[h as usize].1) <= cfg.opposing_cos
    };
    // The wall under point `p` of facet `f`: its thickness and the facet across it.
    let probe = |f: usize, p: Vec3d| -> Option<(f64, u32)> {
        let inward = faces[f].1 * -1.0;
        let origin = p + inward * EPS;
        let cast = |d: Vec3d| bvh.ray(origin, d, cfg.search_max_mm, Some(f as u32)).filter(|&(_, h)| opposing(f, h)).map(|(t, h)| (t + EPS, h));
        if let Some(hit) = cast(inward) {
            return Some(hit);
        }
        // A drafted or chamfered wall leans away from the straight ray: four rays around it,
        // each hit taken back to the perpendicular.
        let axis = if inward.x.abs() <= inward.y.abs() && inward.x.abs() <= inward.z.abs() { Vec3d::X } else if inward.y.abs() <= inward.z.abs() { Vec3d::Y } else { Vec3d::Z };
        let u = inward.cross(axis).normalize();
        let v = inward.cross(u);
        [u, u * -1.0, v, v * -1.0].into_iter()
            .filter_map(|side| cast(inward * CONE.0 + side * CONE.1))
            .map(|(t, h)| (t * CONE.0, h))
            .min_by(|a, b| a.0.total_cmp(&b.0))
    };
    let mut mm = vec![f64::INFINITY; n];
    let mut least: Option<(f64, Vec3d)> = None;
    let refine = (4.0 * cfg.warn_mm).powi(2);
    for f in 0..n {
        if stopped(f, stop) {
            return None;
        }
        let (centre, _, area) = faces[f];
        if !(area >= MIN_AREA) {
            continue;
        }
        let mut measure = |p: Vec3d| {
            let Some((t, h)) = probe(f, p) else { return };
            // both sides of the wall show it: a small facet across a large one marks that too
            mm[f] = mm[f].min(t);
            mm[h as usize] = mm[h as usize].min(t);
            if least.is_none_or(|(least, _)| t < least) {
                least = Some((t, p));
            }
        };
        measure(centre);
        // A large facet is thin only where a feature meets it: three more places inside it.
        if area > refine {
            let (a, b, c) = mesh.triangle_vertices(f);
            for corner in [a, b, c] {
                measure((centre + corner) * 0.5);
            }
        }
    }
    let degrees: Vec<u8> = mm.iter().map(|&t| cfg.degree(t)).collect();
    let (patches, mm) = if build_patches {
        (patches(part_index, mesh, &faces, &mm, &degrees, cfg, stop)?, mm.into_iter().map(|t| t as f32).collect())
    } else {
        (Vec::new(), Vec::new())
    };
    Some(ThicknessMap {
        degrees,
        mm,
        min_mm: least.map(|l| l.0),
        min_at: least.map(|(_, p)| [p.x, p.y, p.z]),
        patches,
    })
}

/// The connected stretches of facets under `warn_mm` (joined through shared edges), thinnest
/// first, of the same thinness the largest first.
fn patches(part: usize, mesh: &TriMesh, faces: &[(Vec3d, Vec3d, f64)], mm: &[f64], degrees: &[u8], cfg: ThicknessConfig, stop: &dyn Fn() -> bool) -> Option<Vec<ThinPatch>> {
    let mut edges: HashMap<(u32, u32), u32> = HashMap::new();
    let mut adjacent: HashMap<u32, Vec<u32>> = HashMap::new();
    for (i, t) in mesh.triangles.iter().enumerate() {
        if stopped(i, stop) {
            return None;
        }
        if degrees[i] == 0 { continue; }
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if let Some(j) = edges.insert((a.min(b), a.max(b)), i as u32) {
                adjacent.entry(i as u32).or_default().push(j);
                adjacent.entry(j).or_default().push(i as u32);
            }
        }
    }
    let mut out = Vec::new();
    let mut seen = vec![false; degrees.len()];
    for start in 0..degrees.len() {
        if stopped(start, stop) {
            return None;
        }
        if degrees[start] == 0 || seen[start] { continue; }
        seen[start] = true;
        let mut pending = vec![start as u32];
        let mut patch = ThinPatch { part, area_mm2: 0.0, min_mm: f64::INFINITY, mean_mm: 0.0, center: [0.0; 3], degree: 0, triangle_count: 0 };
        let mut centre = Vec3d::ZERO;
        while let Some(i) = pending.pop() {
            let (c, _, area) = faces[i as usize];
            patch.triangle_count += 1;
            patch.degree = patch.degree.max(degrees[i as usize]);
            patch.min_mm = patch.min_mm.min(mm[i as usize]);
            patch.area_mm2 += area;
            patch.mean_mm += mm[i as usize] * area;
            centre = centre + c * area;
            for &j in adjacent.get(&i).map_or(&[][..], |v| &v[..]) {
                if !seen[j as usize] { seen[j as usize] = true; pending.push(j); }
            }
        }
        if patch.area_mm2 < SPECKLE_MM2 && !(patch.min_mm < cfg.critical_mm) {
            continue;
        }
        if patch.area_mm2 > 0.0 {
            patch.mean_mm /= patch.area_mm2;
            centre = centre * (1.0 / patch.area_mm2);
        } else {
            (patch.mean_mm, centre) = (patch.min_mm, faces[start].0);
        }
        patch.center = [centre.x, centre.y, centre.z];
        out.push(patch);
    }
    out.sort_by(thinnest_first);
    Some(out)
}

/// One thickness degree per triangle of a display mesh (printer frame, mm) at `cfg`: its
/// vertices welded where they coincide, then measured as a part's mesh is.
pub fn render_thickness(rm: &fab_plate::RenderMesh, cfg: ThicknessConfig) -> Vec<u8> {
    render_thickness_map(rm, cfg).degrees
}

/// Full [`ThicknessMap`] for a display mesh (printer frame, mm) at `cfg`, reused by both the Thin
/// Walls overlay and the Flimsy & Stability display-mesh overlay.
pub(crate) fn render_thickness_map(rm: &fab_plate::RenderMesh, cfg: ThicknessConfig) -> ThicknessMap {
    let mut vertices = HashMap::with_capacity(rm.positions.len());
    let ids: Vec<usize> = rm.positions.iter().map(|p| {
        let next = vertices.len();
        *vertices.entry(p.map(|v| if v == 0.0 { 0 } else { v.to_bits() })).or_insert(next)
    }).collect();
    let mesh = welded_mesh(rm.positions.iter().map(|p| p.map(f64::from)), &ids, rm.indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]));
    if mesh.triangles.is_empty() {
        return ThicknessMap { degrees: Vec::new(), mm: Vec::new(), min_mm: None, min_at: None, patches: Vec::new() };
    }
    analyze_stoppable(0, &mesh, &Bvh::build(&mesh), cfg, false, &|| false).expect("nothing stops it")
}

/// The thinnest patch first, the larger of two as thin.
pub(crate) fn thinnest_first(a: &ThinPatch, b: &ThinPatch) -> std::cmp::Ordering {
    a.min_mm.total_cmp(&b.min_mm).then(b.area_mm2.total_cmp(&a.area_mm2))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{analyse_plate, Materials, Severity};
    use fab_plate::{machine::Machine, Part, PartMesh, Plate};
    use makepad_csg_mesh::validate_mesh;

    fn box_mesh(lo: [f64; 3], size: [f64; 3]) -> PartMesh {
        PartMesh {
            positions: (0..8).map(|i| [lo[0] + size[0] * (i & 1) as f64, lo[1] + size[1] * ((i >> 1) & 1) as f64, lo[2] + size[2] * ((i >> 2) & 1) as f64]).collect(),
            triangles: vec![[0, 2, 1], [1, 2, 3], [4, 5, 6], [5, 7, 6], [0, 1, 4], [1, 5, 4], [2, 6, 3], [3, 6, 7], [0, 4, 2], [2, 4, 6], [1, 3, 5], [3, 7, 5]],
        }
    }

    /// The outside of the `occupied` cells of a grid, its lines at `xs`, `ys` and `zs`: each
    /// cell a box of its own, the faces between two occupied cells left out.
    fn cells(xs: &[f64], ys: &[f64], zs: &[f64], occupied: &dyn Fn(i32, i32, i32) -> bool) -> PartMesh {
        let inside = |x: i32, y: i32, z: i32| x >= 0 && y >= 0 && z >= 0 && (x as usize) < xs.len() - 1 && (y as usize) < ys.len() - 1 && (z as usize) < zs.len() - 1 && occupied(x, y, z);
        let mut mesh = PartMesh::default();
        for x in 0..xs.len() as i32 - 1 {
            for y in 0..ys.len() as i32 - 1 {
                for z in 0..zs.len() as i32 - 1 {
                    if !inside(x, y, z) { continue; }
                    let (i, j, k) = (x as usize, y as usize, z as usize);
                    let cell = box_mesh([xs[i], ys[j], zs[k]], [xs[i + 1] - xs[i], ys[j + 1] - ys[j], zs[k + 1] - zs[k]]);
                    let base = mesh.positions.len() as u32;
                    mesh.positions.extend(cell.positions);
                    // box_mesh's faces in order: -z, +z, -y, +y, -x, +x
                    let beyond = [(0, 0, -1), (0, 0, 1), (0, -1, 0), (0, 1, 0), (-1, 0, 0), (1, 0, 0)];
                    for (pair, d) in cell.triangles.chunks_exact(2).zip(beyond) {
                        if !inside(x + d.0, y + d.1, z + d.2) {
                            mesh.triangles.extend(pair.iter().map(|t| t.map(|v| v + base)));
                        }
                    }
                }
            }
        }
        mesh
    }

    /// A part mesh measured as the plate's checks measure it, and its facets' unit normals.
    fn measured(mesh: &PartMesh) -> (ThicknessMap, Vec<[f64; 3]>) {
        let mut vertices = HashMap::new();
        let ids: Vec<usize> = mesh.positions.iter().map(|p| {
            let next = vertices.len();
            *vertices.entry(p.map(f64::to_bits)).or_insert(next)
        }).collect();
        let tri = welded_mesh(mesh.positions.iter().copied(), &ids, mesh.triangles.iter().copied());
        assert!(validate_mesh(&tri).is_watertight, "the test's mesh is a closed solid");
        let normals = (0..tri.triangle_count()).map(|f| { let n = tri.triangle_normal(f); [n.x, n.y, n.z] }).collect();
        (analyze_part_thickness(3, &tri, &Bvh::build(&tri), ThicknessConfig::default()), normals)
    }

    fn corners(mesh: &PartMesh, f: usize) -> [[f64; 3]; 3] {
        mesh.triangles[f].map(|v| mesh.positions[v as usize])
    }

    fn part(name: &str, mesh: PartMesh) -> Part {
        Part { object: name.into(), name: name.into(), filament: 1, color: [1.0; 4], mesh, ..Default::default() }
    }

    #[test]
    fn thin_fin_on_thick_block_detected_and_block_corners_clean() {
        // a 40 mm block, a 0.35 x 10 x 10 mm fin standing on its top
        let mesh = cells(&[0.0, 20.0, 20.35, 40.0], &[0.0, 15.0, 25.0, 40.0], &[0.0, 40.0, 50.0], &|x, y, z| z == 0 || (x == 1 && y == 1));
        let (map, normals) = measured(&mesh);
        let min = map.min_mm.expect("the fin has a wall");
        assert!((0.34..=0.36).contains(&min), "the fin's thickness: {min}");
        let at = map.min_at.unwrap();
        assert!((19.9..=20.5).contains(&at[0]) && at[2] > 40.0, "the thinnest place is on the fin: {at:?}");
        let mut sides = 0;
        for f in 0..mesh.triangles.len() {
            let fin_side = corners(&mesh, f).iter().all(|p| p[2] >= 40.0) && normals[f][0].abs() > 0.5;
            if fin_side {
                sides += 1;
                assert_eq!(map.degrees[f], 5, "fin side facet {f}: under a line thick");
                assert!((map.mm[f] - 0.35).abs() < 0.01, "fin side facet {f}: {} mm", map.mm[f]);
            } else {
                // the block's faces, its square corners and the fin's narrow rim: no wall across
                assert_eq!(map.degrees[f], 0, "facet {f} at {:?} is no thin wall", corners(&mesh, f));
            }
        }
        assert_eq!(sides, 4, "the fin's two sides");
        assert_eq!(map.patches.len(), 2, "one patch a side: {:?}", map.patches);
        let patch = &map.patches[0];
        assert_eq!((patch.part, patch.degree, patch.triangle_count), (3, 5, 2));
        assert!((patch.area_mm2 - 100.0).abs() < 1e-6 && (patch.mean_mm - 0.35).abs() < 0.01 && (patch.center[2] - 45.0).abs() < 1e-6, "{patch:?}");
    }

    #[test]
    fn drafted_thin_wall_10_deg_measured_accurately() {
        // A wall 20 mm long and 1 mm high, 0.6 mm thick at its foot, one side drafted 10
        // degrees: about 0.42 mm at its top. Eight strips up each side.
        let (strips, height, foot) = (8, 1.0, 0.6);
        let draft = 10f64.to_radians().tan();
        let thick = |z: f64| foot - z * draft;
        let mut mesh = PartMesh::default();
        // per level: the upright side's two corners, then the drafted side's
        for k in 0..=strips {
            let z = height * k as f64 / strips as f64;
            mesh.positions.extend([[0.0, 0.0, z], [0.0, 20.0, z], [thick(z), 0.0, z], [thick(z), 20.0, z]]);
        }
        let top = 4 * strips as u32;
        mesh.triangles.extend([[0, 1, 3], [0, 3, 2], [top, top + 2, top + 3], [top, top + 3, top + 1]]);
        for k in 0..strips as u32 {
            let (a, b) = (4 * k, 4 * k + 4);
            mesh.triangles.extend([
                [a, b, b + 1], [a, b + 1, a + 1],             // the upright side, facing -x
                [a + 2, a + 3, b + 3], [a + 2, b + 3, b + 2], // the drafted side
                [a, a + 2, b + 2], [a, b + 2, b],             // the end at y = 0
                [a + 1, b + 1, b + 3], [a + 1, b + 3, a + 3], // the end at y = 20
            ]);
        }
        let (map, normals) = measured(&mesh);
        let min = map.min_mm.expect("the wall has two sides");
        assert!((min - thick(height)).abs() < 0.05, "thinnest at the top: {min} of {}", thick(height));
        let mut sides = 0;
        for f in 0..mesh.triangles.len() {
            if normals[f][0].abs() < 0.5 { continue; }
            sides += 1;
            let p = corners(&mesh, f);
            let z = (p[0][2] + p[1][2] + p[2][2]) / 3.0;
            assert!((map.mm[f] as f64 - thick(z)).abs() < 0.05, "side facet {f} at z {z}: {} of {}", map.mm[f], thick(z));
            if z > 0.9 {
                assert!(map.degrees[f] >= 3, "the top strip, {} mm: degree {}", map.mm[f], map.degrees[f]);
            }
        }
        assert_eq!(sides, 4 * strips, "both sides, every strip");
        assert!(map.degrees.iter().copied().max() >= Some(3) && map.patches[0].degree >= 3, "{:?}", map.patches);
    }

    #[test]
    fn tiny_pocket_into_large_wall_scatters_to_both_sides() {
        // A 50 x 50 x 5 mm plate, its underside two facets; a 10 mm square pocket 4.6 mm deep
        // in its top leaves a 0.4 mm floor. No facet centre of the underside is under the pocket.
        let ring = |lo: f64, hi: f64, z: f64| [[lo, lo, z], [hi, lo, z], [hi, hi, z], [lo, hi, z]];
        let mut mesh = PartMesh::default();
        for level in [ring(0.0, 50.0, 0.0), ring(0.0, 50.0, 5.0), ring(20.0, 30.0, 5.0), ring(20.0, 30.0, 0.4)] {
            mesh.positions.extend(level);
        }
        mesh.triangles.extend([[0, 2, 1], [0, 3, 2], [12, 13, 14], [12, 14, 15]]);
        for k in 0..4u32 {
            let n = (k + 1) % 4;
            mesh.triangles.extend([
                [k, n, 4 + n], [k, 4 + n, 4 + k],             // an outer side
                [4 + k, 4 + n, 8 + n], [4 + k, 8 + n, 8 + k], // the top, around the pocket
                [8 + k, 8 + n, 12 + n], [8 + k, 12 + n, 12 + k], // a pocket wall
            ]);
        }
        let (map, _) = measured(&mesh);
        assert!(map.min_mm.is_some_and(|t| t <= 0.42 && t >= 0.39), "the floor's thickness: {:?}", map.min_mm);
        for (f, what) in [(0, "underside"), (1, "underside"), (2, "pocket floor"), (3, "pocket floor")] {
            assert!(map.mm[f] <= 0.42, "{what} facet {f}: {} mm", map.mm[f]);
            assert_eq!(map.degrees[f], 5, "{what} facet {f}");
        }
        assert!(map.degrees[4..].iter().all(|&d| d == 0), "the sides, top and pocket walls are thick: {:?}", map.degrees);
        assert_eq!(map.patches.len(), 2, "the floor and the underside: {:?}", map.patches);
    }

    #[test]
    fn printability_mesh_catches_inverted_normals_and_pinch_vertex() {
        let mut inside_out = box_mesh([100.0, 100.0, 0.0], [10.0, 10.0, 10.0]);
        for t in &mut inside_out.triangles { t.swap(1, 2); }
        // two cubes that meet in one corner
        let mut bow_tie = box_mesh([140.0, 100.0, 0.0], [10.0, 10.0, 10.0]);
        let other = box_mesh([150.0, 110.0, 10.0], [10.0, 10.0, 10.0]);
        bow_tie.triangles.extend(other.triangles.iter().map(|t| t.map(|v| v + 8)));
        bow_tie.positions.extend(other.positions);
        let sound = box_mesh([180.0, 100.0, 0.0], [10.0, 10.0, 10.0]);
        let bounds = fab_plate::Bounds { min: [200., 100., 0.], max: [210., 110., 10.] };
        let field = Part { field_bounds: Some(bounds), ..part("field", PartMesh::default()) };
        let plate = Plate { excluded: Vec::new(), settings: Vec::new(), parts: vec![part("inside_out", inside_out), part("bow_tie", bow_tie), part("sound", sound), field] };
        let report = analyse_plate(&Machine::dual_nozzle_350(), &plate, &Materials::default());
        let errors = |object: &str| -> Vec<&'static str> {
            report.issues.iter().filter(|i| i.object.as_deref() == Some(object) && i.severity == Severity::Error && i.fix == Some("make_printable")).map(|i| i.kind).collect()
        };
        assert_eq!(errors("inside_out"), ["flipped_normals"], "{:?}", report.issues);
        assert_eq!(errors("bow_tie"), ["nonmanifold_vertices"], "{:?}", report.issues);
        assert!(errors("sound").is_empty(), "{:?}", report.issues);
        let stats = |object: &str| report.objects.iter().find(|o| o.object == object).unwrap();
        let (flipped, pinched, sound) = (stats("inside_out"), stats("bow_tie"), stats("sound"));
        assert!(!flipped.is_watertight && !flipped.is_outward && flipped.open_edges == 0, "{flipped:?}");
        assert!(!pinched.is_watertight && pinched.non_manifold_vertices == 1 && pinched.open_edges == 0, "{pinched:?}");
        assert!(sound.is_watertight && sound.is_outward && sound.euler == 2 && sound.genus == Some(0), "{sound:?}");
        assert!((sound.volume_mm3 - 1000.0).abs() < 1e-6 && (sound.surface_area_mm2 - 600.0).abs() < 1e-6 && sound.bounds.max == [190.0, 110.0, 10.0], "{sound:?}");
        assert_eq!(stats("field").bounds, bounds, "a field-only part retains its bounds");
        assert_eq!((report.thickness.len(), report.thickness[2].len(), sound.min_wall_mm), (4, 12, None), "a 10 mm cube has no thin wall");
    }
}
