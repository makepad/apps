//! Mesh-stage clearance, narrow-gap, small-hole, and mesh-defect highlight analysis.
//!
//! Shoots outward-normal rays through the mesh's BVH to measure air-gap / slot / hole clearance
//! between opposing faces (`dot(n_a, n_b) < -0.45`):
//! - Narrow slots / grooves / print-in-place gaps narrower than nozzle width fuse shut (`narrow_gap`)
//! - Small cylindrical holes under 2.2 mm typically print undersized (`small_hole`)
//! - Open, non-manifold, and flipped-normal triangles are highlighted at critical degree 5 so
//!   broken mesh edges stand out directly in 3D Analysis mode.

use crate::mesh::stopped;
use crate::{Footprint, Issue, Severity};
use fab_plate::Bounds;
use makepad_csg_math::{dvec3, Vec3d};
use makepad_csg_mesh::{bvh::Bvh, TriMesh};
use std::collections::HashMap;

/// Output of the mesh-stage clearance + mesh-defect pass for one part.
#[derive(Clone, Debug)]
pub struct ClearanceAnalysis {
    /// Per-triangle severity degree `0..=5` for the Gaps & Clearance surface heatmap.
    pub degrees: Vec<u8>,
    /// Detected narrow gaps and small holes.
    pub issues: Vec<Issue>,
}

/// Analyze outward-facing gaps, small holes, and mesh topology defect triangles for one part.
pub fn analyze_clearance(
    object: Option<&str>,
    tri: &TriMesh,
    bvh: &Bvh,
    line_width: f64,
    stop: &dyn Fn() -> bool,
) -> Option<ClearanceAnalysis> {
    let n_tris = tri.triangles.len();
    let mut degrees = vec![0u8; n_tris];
    let mut issues = Vec::new();
    if n_tris == 0 {
        return Some(ClearanceAnalysis { degrees, issues });
    }

    let line_w = line_width.max(0.2);
    // Narrow gaps under `critical_gap` fuse solid; under `tight_gap` risk welding shut.
    let critical_gap = line_w * 1.05;
    let tight_gap = (line_w * 1.55).max(0.55);
    let hole_warn_max = 2.2f64;
    let search_max = hole_warn_max.max(tight_gap * 1.5);

    let mut centroids = Vec::with_capacity(n_tris);
    let mut normals = Vec::with_capacity(n_tris);
    let mut areas = Vec::with_capacity(n_tris);
    for (i, t) in tri.triangles.iter().enumerate() {
        if stopped(i, stop) {
            return None;
        }
        let a = tri.vertices[t[0] as usize];
        let b = tri.vertices[t[1] as usize];
        let c = tri.vertices[t[2] as usize];
        let cross = (b - a).cross(c - a);
        let len = cross.length();
        areas.push(0.5 * len);
        normals.push(if len > 1e-12 { cross * (1.0 / len) } else { dvec3(0.0, 0.0, 0.0) });
        centroids.push((a + b + c) * (1.0 / 3.0));
    }

    // 1. Outward-normal raycast: measure nearest opposing face distance across air space.
    let mut gap_mm = vec![f32::INFINITY; n_tris];
    let eps = (line_w * 1e-3).max(1e-4);
    for i in 0..n_tris {
        if stopped(i, stop) {
            return None;
        }
        if areas[i] <= 1e-8 {
            continue;
        }
        let n = normals[i];
        let origin = centroids[i] + n * eps;
        if let Some((dist, hit_tri)) = bvh.ray(origin, n, search_max, Some(i as u32)) {
            let h = hit_tri as usize;
            if h != i && h < n_tris && dist > 0.005 {
                let n_h = normals[h];
                // True opposing face across an air gap (rejects 90° L-corners where dot ≈ 0).
                if n.dot(n_h) < -0.45 {
                    let d = (dist + eps) as f32;
                    if d < gap_mm[i] {
                        gap_mm[i] = d;
                    }
                    if d < gap_mm[h] {
                        gap_mm[h] = d;
                    }
                }
            }
        }
    }

    // 2. Flood-fill connected patches of triangles with opposing air gaps <= hole_warn_max.
    let mut edge_map: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (i, t) in tri.triangles.iter().enumerate() {
        if stopped(i, stop) {
            return None;
        }
        if !(gap_mm[i] as f64 <= search_max && areas[i] > 1e-8) {
            continue;
        }
        for e in 0..3 {
            let u = t[e];
            let v = t[(e + 1) % 3];
            let key = if u < v { (u, v) } else { (v, u) };
            edge_map.entry(key).or_default().push(i);
        }
    }
    let mut adj: Vec<Vec<usize>> = vec![Vec::new(); n_tris];
    for tris in edge_map.values() {
        if tris.len() >= 2 && tris.len() <= 4 {
            for &a in tris {
                for &b in tris {
                    if a != b {
                        adj[a].push(b);
                    }
                }
            }
        }
    }

    let mut seen = vec![false; n_tris];
    let mut queue = Vec::new();
    let mut narrow_found: Vec<(f64, Issue)> = Vec::new();
    let mut hole_found: Vec<(f64, Issue)> = Vec::new();

    for start in 0..n_tris {
        if stopped(start, stop) {
            return None;
        }
        if seen[start] || !(gap_mm[start] as f64 <= search_max && areas[start] > 1e-8) {
            continue;
        }
        seen[start] = true;
        queue.clear();
        queue.push(start);
        let mut comp = Vec::new();
        while let Some(cur) = queue.pop() {
            comp.push(cur);
            for &nb in &adj[cur] {
                if !seen[nb] {
                    seen[nb] = true;
                    queue.push(nb);
                }
            }
        }

        // Gather stats for this gap/hole region.
        let mut total_area = 0.0;
        let mut min_gap = f64::INFINITY;
        let mut sum_gap_area = 0.0;
        let mut center = dvec3(0.0, 0.0, 0.0);
        let mut n_sum = dvec3(0.0, 0.0, 0.0);
        let mut p_bounds = Bounds::EMPTY;
        for &ti in &comp {
            let a = areas[ti];
            let g = gap_mm[ti] as f64;
            total_area += a;
            sum_gap_area += g * a;
            if g < min_gap {
                min_gap = g;
            }
            center = center + centroids[ti] * a;
            n_sum = n_sum + normals[ti] * a;
            for &v in &tri.triangles[ti] {
                let p = tri.vertices[v as usize];
                p_bounds.add_point([p.x, p.y, p.z]);
            }
        }
        if total_area < 0.5 {
            continue;
        }
        center = center * (1.0 / total_area);
        let mean_gap = sum_gap_area / total_area;

        if min_gap <= tight_gap {
            // Narrow slot, groove, or fusing print-in-place clearance!
            for &ti in &comp {
                let g = gap_mm[ti] as f64;
                let deg = if g < critical_gap {
                    5
                } else if g < tight_gap * 0.85 {
                    4
                } else if g <= tight_gap {
                    3
                } else {
                    0
                };
                degrees[ti] = degrees[ti].max(deg);
            }
            let at = [center.x, center.y, center.z];
            let (sev, msg, hint) = if min_gap < critical_gap {
                (
                    Severity::Error,
                    format!(
                        "Narrow gap {:.2} mm is under {:.2} mm nozzle width — will fuse solid",
                        min_gap, line_w
                    ),
                    "Increase the gap/slot clearance to at least 1.5× nozzle width (or use a smaller nozzle).",
                )
            } else {
                (
                    Severity::Warning,
                    format!(
                        "Tight clearance gap {:.2} mm (recommended ≥ {:.2} mm)",
                        min_gap, tight_gap
                    ),
                    "Tight clearances often weld shut from filament expansion: widen the gap or tune XY hole/contour compensation.",
                )
            };
            let mut issue = Issue::new(
                "narrow_gap",
                sev,
                object,
                at,
                Footprint::of_bounds(p_bounds),
                min_gap,
                msg,
                hint,
            );
            issue.area_mm2 = total_area;
            issue.lowest_z = p_bounds.min[2];
            issue.highest_z = p_bounds.max[2];
            narrow_found.push((min_gap, issue));
        } else if mean_gap <= hole_warn_max && total_area >= 2.5 {
            // Distinguish a closed cylindrical small hole from an open flat parallel slot:
            // In a cylindrical bore, normals cancel out (`|n_sum|/total_area < 0.35`) AND spread
            // across 2 orthogonal directions (not just ±1 axis like a parallel-wall slot).
            let cancel = n_sum.length() / total_area;
            if cancel < 0.35 && is_cylindrical_bore(&comp, &normals, &areas, total_area) {
                let horizontal = is_horizontal_bore(&comp, &normals, &areas, total_area);
                let deg = if horizontal { 2 } else { 1 };
                for &ti in &comp {
                    degrees[ti] = degrees[ti].max(deg);
                }
                let at = [center.x, center.y, center.z];
                let msg = if horizontal {
                    format!(
                        "Small horizontal hole Ø {:.2} mm — will sag slightly and print undersized",
                        mean_gap
                    )
                } else {
                    format!(
                        "Small hole Ø {:.2} mm — holes under 2.2 mm typically print 0.1–0.3 mm undersized",
                        mean_gap
                    )
                };
                let hint = if horizontal {
                    "Horizontal small holes sag at the top: oversize by +0.2–0.3 mm, use a teardrop roof, or ream after printing."
                } else {
                    "Oversize small vertical holes by +0.15–0.25 mm (or enable XY hole compensation) for accurate fastener fits."
                };
                let mut issue = Issue::new(
                    "small_hole",
                    Severity::Info,
                    object,
                    at,
                    Footprint::of_bounds(p_bounds),
                    mean_gap,
                    msg,
                    hint,
                );
                issue.area_mm2 = total_area;
                issue.lowest_z = p_bounds.min[2];
                issue.highest_z = p_bounds.max[2];
                hole_found.push((mean_gap, issue));
            }
        }
    }

    // 3. Mark mesh topology defect triangles (open edges, non-manifold edges, flipped edges) at degree 5.
    mark_topology_defect_triangles(tri, &mut degrees, stop)?;

    // Cluster/limit narrow_gap & small_hole issues so complex lattices stay readable.
    narrow_found.sort_by(narrowest_first);
    for (_, issue) in narrow_found.into_iter().take(6) {
        issues.push(issue);
    }
    hole_found.sort_by(narrowest_first);
    for (_, issue) in hole_found.into_iter().take(4) {
        issues.push(issue);
    }

    Some(ClearanceAnalysis { degrees, issues })
}

/// Fast display-mesh helper for `Evaluated::shown_clearance` when a high-res display mesh differs
/// from the plate mesh.
pub fn render_clearance(rm: &fab_plate::RenderMesh, line_width: f64) -> Vec<u8> {
    let mut vertices = HashMap::with_capacity(rm.positions.len());
    let ids: Vec<usize> = rm
        .positions
        .iter()
        .map(|p| {
            let next = vertices.len();
            *vertices.entry(p.map(|v| if v == 0.0 { 0 } else { v.to_bits() })).or_insert(next)
        })
        .collect();
    let tri = crate::thickness::welded_mesh(
        rm.positions.iter().map(|p| p.map(f64::from)),
        &ids,
        rm.indices.chunks_exact(3).map(|t| [t[0], t[1], t[2]]),
    );
    if tri.triangles.is_empty() {
        return Vec::new();
    }
    let bvh = Bvh::build(&tri);
    analyze_clearance(None, &tri, &bvh, line_width, &|| false)
        .map(|c| c.degrees)
        .unwrap_or_default()
}

/// Mark triangles touching boundary (open), non-manifold (>2 faces), or flipped-winding edges
/// with degree 5 so mesh errors light up directly on the 3D surface.
fn mark_topology_defect_triangles(
    tri: &TriMesh,
    degrees: &mut [u8],
    stop: &dyn Fn() -> bool,
) -> Option<()> {
    // Undirected edge -> Vec<(tri_index, oriented_forward)>
    let mut edges: HashMap<(u32, u32), Vec<(usize, bool)>> = HashMap::with_capacity(tri.triangles.len() * 2);
    for (ti, t) in tri.triangles.iter().enumerate() {
        if stopped(ti, stop) {
            return None;
        }
        for e in 0..3 {
            let u = t[e];
            let v = t[(e + 1) % 3];
            if u < v {
                edges.entry((u, v)).or_default().push((ti, true));
            } else {
                edges.entry((v, u)).or_default().push((ti, false));
            }
        }
    }
    for uses in edges.values() {
        let bad = uses.len() != 2 || uses[0].1 == uses[1].1;
        if bad {
            for &(ti, _) in uses {
                degrees[ti] = 5;
            }
        }
    }
    Some(())
}

/// True if a region's surface normals span a 2D circle (a cylindrical bore/hole) rather than a
/// single ±1 normal direction (two flat parallel walls of a slot).
fn is_cylindrical_bore(comp: &[usize], normals: &[Vec3d], areas: &[f64], total_area: f64) -> bool {
    if comp.len() < 6 || total_area <= 1e-6 {
        return false;
    }
    // Find dominant normal direction `d0` from the largest face, then check how much area has
    // normals significantly orthogonal to `d0` (`|dot(n, d0)| < 0.7`).
    let mut best_i = comp[0];
    for &ti in comp {
        if areas[ti] > areas[best_i] {
            best_i = ti;
        }
    }
    let d0 = normals[best_i];
    let ortho_area: f64 = comp
        .iter()
        .filter(|&&ti| normals[ti].dot(d0).abs() < 0.7)
        .map(|&ti| areas[ti])
        .sum();
    ortho_area / total_area >= 0.25
}

/// True if a cylindrical bore's axis is roughly horizontal (meaning its walls include strong Z
/// normal components at roof and floor, causing roof sag).
fn is_horizontal_bore(comp: &[usize], normals: &[Vec3d], areas: &[f64], total_area: f64) -> bool {
    if total_area <= 1e-6 {
        return false;
    }
    let z_weight: f64 = comp.iter().map(|&ti| normals[ti].z.abs() * areas[ti]).sum::<f64>() / total_area;
    z_weight > 0.30
}

/// `(gap, issue)`, the narrowest first.
fn narrowest_first(a: &(f64, Issue), b: &(f64, Issue)) -> std::cmp::Ordering {
    a.0.total_cmp(&b.0)
}
