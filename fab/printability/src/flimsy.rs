//! Mesh-stage structural & stability printability analysis:
//! - Slender / flimsy protruding details (pins, posts, tabs, unbraced fins) and Z layer-line shear
//! - Thin necks / hourglass bottlenecks beneath wider upper sections
//! - Bed contact footprint, exact Center-of-Mass tipping stability, tall-slender knock-over risk,
//!   and sharp warping-prone corners on large flat bed footprints
//! - Local mid-air hanging tips / stalactites inside connected shells

use crate::mesh::stopped;
use crate::{Footprint, Issue, Materials, Severity};
use fab_plate::Bounds;
use makepad_csg_math::{dvec3, Vec3d};
use makepad_csg_mesh::{bvh::Bvh, TriMesh};
use std::collections::HashMap;

/// Per-part bed-contact and static stability telemetry, exposed on [`crate::ObjectStats`] so the
/// 3D Analysis viewport can draw the base contact convex hull, Center-of-Mass plumb-line, and
/// sharp warp-corner markers directly on the build plate.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct PartStability {
    /// Exact signed-tetrahedron center of mass in printer millimetres (None if zero volume).
    pub com_mm: Option<[f64; 3]>,
    /// Area of the part's first-layer contact with the build plate (mm²).
    pub bed_contact_mm2: f64,
    /// 2D convex hull of the first-layer bed contact polygon (CCW, printer XY mm).
    pub bed_hull_xy: Vec<[f64; 2]>,
    /// Z height of the part's lowest point (mm).
    pub base_z_mm: f64,
    /// Signed distance from CoM XY projection to the bed convex hull boundary (mm):
    /// positive = inside hull (stable), negative = outside hull (tips over!).
    pub com_margin_mm: f64,
    /// Part height divided by minimum caliper width of the bed convex hull.
    pub aspect_ratio: f64,
    /// Sharp exterior corners on long flat bed edges: `(pos_mm, angle_deg, min_edge_len_mm)`.
    pub warp_corners: Vec<([f64; 3], f64, f64)>,
}

/// Output of the mesh-stage flimsy + stability + hanging-tip pass for one part.
#[derive(Clone, Debug)]
pub struct FlimsyAnalysis {
    /// Per-triangle severity degree `0..=5` for the Flimsy & Stability surface heatmap.
    pub degrees: Vec<u8>,
    /// Per-triangle hanging-tip degree boost (`0` or `5`) folded into the Overhangs heatmap.
    pub hanging_degrees: Vec<u8>,
    /// Bed contact, CoM stability, and warp-corner metrics for this part.
    pub stability: PartStability,
    /// Detected issues (flimsy details, thin necks, tipping/stability, warp corners, hanging tips).
    pub issues: Vec<Issue>,
}

/// Whether `kind` is a high-shrinkage polymer prone to corner warping on flat bed edges.
fn high_shrinkage_filament(kind: &str) -> bool {
    let u = kind.to_ascii_uppercase();
    u.contains("ABS")
        || u.contains("ASA")
        || u.contains("PC")
        || u.contains("PA")
        || u.contains("NYLON")
        || u.contains("PP")
        || u.contains("POM")
        || u.contains("HIPS")
}

/// Run flimsy-detail, thin-neck, bed-stability, warp-corner, and hanging-tip checks on a welded
/// triangle mesh (reusing the already-built `bvh` and per-triangle `thickness_mm` from thickness).
pub fn analyze_flimsy_and_stability(
    object: Option<&str>,
    tri: &TriMesh,
    bvh: &Bvh,
    thickness_mm: &[f32],
    overhang_degrees: &[u8],
    bounds: Bounds,
    materials: &Materials,
    filament_kind: &str,
    stop: &dyn Fn() -> bool,
) -> Option<FlimsyAnalysis> {
    let n_tris = tri.triangles.len();
    let mut degrees = vec![0u8; n_tris];
    let mut hanging_degrees = vec![0u8; n_tris];
    let mut issues = Vec::new();
    let mut stability = PartStability::default();

    if n_tris == 0 || bounds.is_empty() {
        return Some(FlimsyAnalysis { degrees, hanging_degrees, stability, issues });
    }

    let line_w = materials.line_width.max(0.2);
    let layer_h = materials.first_layer_height.max(0.05);

    // Precompute centroids, unit normals, and areas once for all sub-checks.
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
        let area = 0.5 * len;
        let normal = if len > 1e-12 { cross * (1.0 / len) } else { dvec3(0.0, 0.0, 0.0) };
        let cen = (a + b + c) * (1.0 / 3.0);
        centroids.push(cen);
        normals.push(normal);
        areas.push(area);
    }

    // 1. Slender / flimsy protruding details (pins, posts, tabs, unbraced fins, Z-shear).
    detect_flimsy_details(
        object,
        tri,
        thickness_mm,
        &centroids,
        &normals,
        &areas,
        bounds,
        line_w,
        layer_h,
        &mut degrees,
        &mut issues,
        stop,
    )?;

    // 2. Thin necks / hourglass bottlenecks along Z.
    detect_thin_necks(object, tri, bounds, &mut degrees, &mut issues, stop)?;

    // 3. Bed contact, exact CoM static tipping stability, tall-slender ratio, and warp corners.
    stability = analyze_bed_stability(
        object,
        tri,
        &centroids,
        &normals,
        &areas,
        bounds,
        layer_h,
        filament_kind,
        &mut degrees,
        &mut issues,
        stop,
    )?;

    // 4. Local mid-air hanging tips / stalactites inside a connected shell.
    detect_hanging_tips(
        object,
        tri,
        bvh,
        &normals,
        overhang_degrees,
        bounds,
        layer_h,
        &mut hanging_degrees,
        &mut issues,
        stop,
    )?;

    Some(FlimsyAnalysis { degrees, hanging_degrees, stability, issues })
}

/// Fast display-mesh helper for `Evaluated::shown_flimsy` when a high-res display mesh differs
/// from the plate mesh. Runs the exact same geometric shading logic without emitting duplicate
/// issues.
pub fn render_flimsy(
    rm: &fab_plate::RenderMesh,
    thickness_mm: &[f32],
    line_width: f64,
    first_layer_height: f64,
    filament_kind: &str,
) -> Vec<u8> {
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
    let mut bounds = Bounds::EMPTY;
    for v in &tri.vertices {
        bounds.add_point([v.x, v.y, v.z]);
    }
    let n_tris = tri.triangles.len();
    let mut degrees = vec![0u8; n_tris];
    let mut dummy_issues = Vec::new();
    let mut centroids = Vec::with_capacity(n_tris);
    let mut normals = Vec::with_capacity(n_tris);
    let mut areas = Vec::with_capacity(n_tris);
    for t in &tri.triangles {
        let a = tri.vertices[t[0] as usize];
        let b = tri.vertices[t[1] as usize];
        let c = tri.vertices[t[2] as usize];
        let cross = (b - a).cross(c - a);
        let len = cross.length();
        areas.push(0.5 * len);
        normals.push(if len > 1e-12 { cross * (1.0 / len) } else { dvec3(0.0, 0.0, 0.0) });
        centroids.push((a + b + c) * (1.0 / 3.0));
    }
    let _ = detect_flimsy_details(
        None,
        &tri,
        thickness_mm,
        &centroids,
        &normals,
        &areas,
        bounds,
        line_width.max(0.2),
        first_layer_height.max(0.05),
        &mut degrees,
        &mut dummy_issues,
        &|| false,
    );
    let _ = detect_thin_necks(None, &tri, bounds, &mut degrees, &mut dummy_issues, &|| false);
    let _ = analyze_bed_stability(
        None,
        &tri,
        &centroids,
        &normals,
        &areas,
        bounds,
        first_layer_height.max(0.05),
        filament_kind,
        &mut degrees,
        &mut dummy_issues,
        &|| false,
    );
    degrees
}

// ---------------------------------------------------------------------------
// 1. Slender / Flimsy protruding details & Z layer-line shear
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn detect_flimsy_details(
    object: Option<&str>,
    tri: &TriMesh,
    thickness_mm: &[f32],
    centroids: &[Vec3d],
    normals: &[Vec3d],
    areas: &[f64],
    bounds: Bounds,
    line_w: f64,
    layer_h: f64,
    degrees: &mut [u8],
    issues: &mut Vec<Issue>,
    stop: &dyn Fn() -> bool,
) -> Option<()> {
    let n_tris = tri.triangles.len();
    if thickness_mm.len() != n_tris {
        return Some(());
    }
    // Features thinner than this threshold are candidates for slenderness clustering.
    let slender_max_mm = (line_w * 6.5).max(2.6);
    let bed_z = bounds.min[2] + (layer_h * 1.5).max(0.35);

    let mut eligible = vec![false; n_tris];
    let mut any = false;
    for i in 0..n_tris {
        let t = thickness_mm[i] as f64;
        if !t.is_finite() || t <= 0.01 || t > slender_max_mm || areas[i] <= 1e-8 {
            continue;
        }
        // Exclude flat bottom faces sitting directly on the build plate so vertical pins resting
        // on a thin base plate stay cleanly separated from the base itself.
        let flat_on_bed = normals[i].z.abs() > 0.85
            && tri.triangles[i]
                .iter()
                .all(|&v| tri.vertices[v as usize].z <= bed_z + 0.15);
        if flat_on_bed {
            continue;
        }
        eligible[i] = true;
        any = true;
    }
    if !any {
        return Some(());
    }

    // Build edge adjacency only among eligible triangles.
    let mut edge_map: HashMap<(u32, u32), Vec<usize>> = HashMap::new();
    for (i, t) in tri.triangles.iter().enumerate() {
        if stopped(i, stop) {
            return None;
        }
        if !eligible[i] {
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
    let mut found: Vec<(f64, Issue, Vec<usize>, u8)> = Vec::new();

    for start in 0..n_tris {
        if stopped(start, stop) {
            return None;
        }
        if !eligible[start] || seen[start] {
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

        // Compute area-weighted centroid, total area, median thickness, and 3x3 covariance PCA.
        let mut total_area = 0.0;
        let mut mean = dvec3(0.0, 0.0, 0.0);
        let mut comp_bounds = Bounds::EMPTY;
        let mut thick_samples: Vec<f64> = Vec::with_capacity(comp.len());
        for &ti in &comp {
            let a = areas[ti];
            total_area += a;
            mean = mean + centroids[ti] * a;
            thick_samples.push(thickness_mm[ti] as f64);
            for &v in &tri.triangles[ti] {
                let p = tri.vertices[v as usize];
                comp_bounds.add_point([p.x, p.y, p.z]);
            }
        }
        if total_area < 2.0 || thick_samples.is_empty() {
            continue;
        }
        mean = mean * (1.0 / total_area);
        thick_samples.sort_by(|a, b| a.total_cmp(b));
        let median_d = thick_samples[thick_samples.len() / 2].max(0.05);

        // 3x3 symmetric covariance matrix of area-weighted triangle centroids.
        let mut cov = [[0.0f64; 3]; 3];
        for &ti in &comp {
            let a = areas[ti];
            let d = centroids[ti] - mean;
            let v = [d.x, d.y, d.z];
            for r in 0..3 {
                for c in 0..3 {
                    cov[r][c] += a * v[r] * v[c];
                }
            }
        }
        for r in 0..3 {
            for c in 0..3 {
                cov[r][c] /= total_area;
            }
        }
        let axes = jacobi_axes_3x3(cov); // sorted descending by variance: axes[0] = longest axis

        // Exact extents of component vertices along the 3 principal axes.
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        for &ti in &comp {
            for &vi in &tri.triangles[ti] {
                let p = tri.vertices[vi as usize];
                for k in 0..3 {
                    let proj = p.x * axes[k][0] + p.y * axes[k][1] + p.z * axes[k][2];
                    if proj < lo[k] { lo[k] = proj; }
                    if proj > hi[k] { hi[k] = proj; }
                }
            }
        }
        let spans = [
            (hi[0] - lo[0]).max(0.0),
            (hi[1] - lo[1]).max(0.0),
            (hi[2] - lo[2]).max(0.0),
        ];

        // Classify 1D slender pin/post vs 2D unbraced thin fin/tab.
        // A 3D self-braced hollow box has large extent along ALL 3 axes (spans[2] >> slender_max_mm).
        let is_pin = spans[1] <= (line_w * 9.0).max(3.6) && spans[0] >= 4.0;
        let flat_plate_on_bed = spans[2] <= slender_max_mm
            && axes[2][2].abs() > 0.85
            && comp_bounds.min[2] <= bed_z + 0.3;
        let is_unbraced_fin = !is_pin
            && !flat_plate_on_bed
            && spans[2] <= (line_w * 5.0).max(2.2)
            && spans[0] >= 7.0;

        if !is_pin && !is_unbraced_fin {
            continue;
        }

        let eff_d = if is_pin {
            median_d.min(spans[1].max(0.1)).max(0.1)
        } else {
            median_d.min(spans[2].max(0.1)).max(0.1)
        };
        let ratio = spans[0] / eff_d;
        let upright_z = axes[0][2].abs();

        // Thresholds:
        // - Vertical pin standing across Z layer lines snaps easily even at 3.5:1 when <= 2.4 mm.
        // - Non-vertical pins / cantilevers warn at >= 4.5:1.
        // - Unbraced thin fins/tabs warn at >= 6.5:1 (or 5.0:1 when standing vertically).
        let is_z_shear_pin = is_pin && upright_z >= 0.65 && eff_d <= 2.4 && ratio >= 3.5;
        let triggered = if is_pin {
            ratio >= 4.5 || is_z_shear_pin
        } else {
            let fin_upright = axes[2][2].abs() < 0.45;
            ratio >= if fin_upright { 5.0 } else { 6.5 }
        };
        if !triggered {
            continue;
        }

        let deg = if (is_z_shear_pin && ratio >= 5.0) || ratio >= 9.0 || eff_d < line_w * 2.0 {
            5
        } else if is_z_shear_pin || ratio >= 6.5 {
            4
        } else {
            3
        };
        let severity = if deg >= 5 && eff_d < line_w * 1.5 {
            Severity::Error
        } else {
            Severity::Warning
        };

        let (kind, message, hint) = if is_z_shear_pin {
            (
                "layer_shear",
                format!(
                    "Flimsy vertical pin: {:.2} mm thick × {:.1} mm tall ({:.1}:1) across layer lines",
                    eff_d, spans[0], ratio
                ),
                "Vertical slender pins snap easily along Z layer bonds: thicken, add a base fillet/rib, or reorient the part to print the pin flat.",
            )
        } else if is_pin {
            (
                "flimsy_detail",
                format!(
                    "Flimsy slender detail: {:.2} mm thick × {:.1} mm long ({:.1}:1)",
                    eff_d, spans[0], ratio
                ),
                "High aspect-ratio detail is prone to flexing, curling, or breaking off: thicken it or add a gusset/fillet at its root.",
            )
        } else {
            (
                "flimsy_detail",
                format!(
                    "Unbraced thin fin/tab: {:.2} mm thick × {:.1} mm span ({:.1}:1)",
                    eff_d, spans[0], ratio
                ),
                "Thin unbraced wall or tab can wobble during printing and snap in use: thicken to at least 2–3× nozzle width or add stiffening ribs.",
            )
        };

        let at = [mean.x, mean.y, mean.z];
        let mut issue = Issue::new(kind, severity, object, at, Footprint::of_bounds(comp_bounds), ratio, message, hint);
        issue.area_mm2 = total_area;
        issue.lowest_z = comp_bounds.min[2];
        issue.highest_z = comp_bounds.max[2];
        found.push((ratio * (if is_z_shear_pin { 1.4 } else { 1.0 }), issue, comp, deg));
    }

    // Sort worst first, shade all detected flimsy components, and emit up to top 8 distinct issues.
    found.sort_by(|a, b| b.0.total_cmp(&a.0));
    for (idx, (_, issue, comp, deg)) in found.into_iter().enumerate() {
        for ti in comp {
            degrees[ti] = degrees[ti].max(deg);
        }
        if idx < 8 {
            issues.push(issue);
        }
    }
    Some(())
}

// ---------------------------------------------------------------------------
// 2. Mesh-stage Thin Neck / Bottleneck scan (fast O(T) Z-band shoelace area)
// ---------------------------------------------------------------------------

fn detect_thin_necks(
    object: Option<&str>,
    tri: &TriMesh,
    bounds: Bounds,
    degrees: &mut [u8],
    issues: &mut Vec<Issue>,
    stop: &dyn Fn() -> bool,
) -> Option<()> {
    let height = bounds.max[2] - bounds.min[2];
    if height < 8.0 || tri.triangles.len() < 8 {
        return Some(());
    }
    let samples = ((height / 1.2).round() as usize).clamp(12, 48);
    let dz = height / (samples + 1) as f64;
    let mut zs = Vec::with_capacity(samples);
    for k in 0..samples {
        zs.push(bounds.min[2] + dz * (k + 1) as f64);
    }
    let mut band_area = vec![0.0f64; samples];
    let mut band_sum_xy = vec![[0.0f64; 2]; samples];
    let mut band_len = vec![0.0f64; samples];
    let mut band_bounds = vec![Bounds::EMPTY; samples];

    for (ti, t) in tri.triangles.iter().enumerate() {
        if stopped(ti, stop) {
            return None;
        }
        let p = [
            tri.vertices[t[0] as usize],
            tri.vertices[t[1] as usize],
            tri.vertices[t[2] as usize],
        ];
        let t_min_z = p[0].z.min(p[1].z).min(p[2].z);
        let t_max_z = p[0].z.max(p[1].z).max(p[2].z);
        if t_max_z <= zs[0] || t_min_z >= zs[samples - 1] {
            continue;
        }
        let k0 = (((t_min_z - zs[0]) / dz).floor() as isize).max(0) as usize;
        let k1 = (((t_max_z - zs[0]) / dz).ceil() as isize).min(samples as isize - 1) as usize;
        let tri_n = (p[1] - p[0]).cross(p[2] - p[0]);

        for k in k0..=k1 {
            let z = zs[k];
            if z <= t_min_z || z >= t_max_z {
                continue;
            }
            if let Some((q0, q1)) = slice_triangle_at_z(p, z, tri_n) {
                // Signed shoelace contribution of oriented cut edge q0 -> q1.
                band_area[k] += 0.5 * (q0[0] * q1[1] - q1[0] * q0[1]);
                let seg_len = (q1[0] - q0[0]).hypot(q1[1] - q0[1]);
                band_len[k] += seg_len;
                band_sum_xy[k][0] += 0.5 * (q0[0] + q1[0]) * seg_len;
                band_sum_xy[k][1] += 0.5 * (q0[1] + q1[1]) * seg_len;
                band_bounds[k].add_point([q0[0], q0[1], z]);
                band_bounds[k].add_point([q1[0], q1[1], z]);
            }
        }
    }

    // Find worst bottleneck where area < 40 mm² and < 14% of a significantly wider section within 16 mm above.
    let window = ((16.0 / dz).ceil() as usize).max(2);
    let mut best: Option<(f64, usize, f64, f64)> = None;
    for k in 0..samples {
        let a = band_area[k].abs();
        if !(a > 0.15 && a < 40.0) {
            continue;
        }
        let above_end = (k + 1 + window).min(samples);
        let mut max_above = 0.0f64;
        for j in (k + 1)..above_end {
            max_above = max_above.max(band_area[j].abs());
        }
        if max_above > 35.0 && a < 0.14 * max_above {
            let ratio = a / max_above;
            if best.map_or(true, |b| ratio < b.0) {
                best = Some((ratio, k, a, max_above));
            }
        }
    }

    if let Some((ratio, k, area, max_above)) = best {
        let z = zs[k];
        let cx = if band_len[k] > 1e-6 { band_sum_xy[k][0] / band_len[k] } else { bounds.center()[0] };
        let cy = if band_len[k] > 1e-6 { band_sum_xy[k][1] / band_len[k] } else { bounds.center()[1] };
        let at = [cx, cy, z];
        let deg = if area < 12.0 || ratio < 0.06 { 5 } else { 4 };
        // Shade triangles passing through this bottleneck band (±dz).
        for (ti, t) in tri.triangles.iter().enumerate() {
            let z0 = tri.vertices[t[0] as usize].z;
            let z1 = tri.vertices[t[1] as usize].z;
            let z2 = tri.vertices[t[2] as usize].z;
            let lo = z0.min(z1).min(z2);
            let hi = z0.max(z1).max(z2);
            if lo <= z + dz && hi >= z - dz {
                degrees[ti] = degrees[ti].max(deg);
            }
        }
        let mut issue = Issue::new(
            "thin_neck",
            Severity::Warning,
            object,
            at,
            Footprint::of_bounds(band_bounds[k]),
            area,
            format!(
                "Thin neck at z = {:.1} mm ({:.1} mm² supporting {:.0} mm² above)",
                z, area, max_above
            ),
            "Narrow cross-section carries a much wider upper section along layer lines: thicken the waist, add fillets/ribs, or split the part.",
        );
        issue.area_mm2 = area;
        issue.lowest_z = (z - dz).max(bounds.min[2]);
        issue.highest_z = (z + dz).min(bounds.max[2]);
        issues.push(issue);
    }
    Some(())
}

/// Oriented horizontal cut segment across a triangle at plane `z`, oriented so the mesh exterior
/// (projected outward normal) sits to the right of `q0 -> q1` (CCW exterior contour => positive area).
fn slice_triangle_at_z(p: [Vec3d; 3], z: f64, tri_n: Vec3d) -> Option<([f64; 2], [f64; 2])> {
    let mut hits = [[0.0f64; 2]; 2];
    let mut count = 0usize;
    for e in 0..3 {
        let a = p[e];
        let b = p[(e + 1) % 3];
        if (a.z < z && b.z >= z) || (b.z < z && a.z >= z) {
            let dz = b.z - a.z;
            if dz.abs() < 1e-12 {
                continue;
            }
            let t = (z - a.z) / dz;
            if count < 2 {
                hits[count] = [a.x + (b.x - a.x) * t, a.y + (b.y - a.y) * t];
                count += 1;
            }
        }
    }
    if count != 2 {
        return None;
    }
    let dx = hits[1][0] - hits[0][0];
    let dy = hits[1][1] - hits[0][1];
    // For CCW contour, outward normal in XY is (dy, -dx). Ensure dot((dy, -dx), tri_n.xy) >= 0.
    if dy * tri_n.x - dx * tri_n.y >= 0.0 {
        Some((hits[0], hits[1]))
    } else {
        Some((hits[1], hits[0]))
    }
}

// ---------------------------------------------------------------------------
// 3. Bed Contact, Exact CoM Tipping Stability, Tall-Slender Ratio, Warp Corners
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn analyze_bed_stability(
    object: Option<&str>,
    tri: &TriMesh,
    centroids: &[Vec3d],
    normals: &[Vec3d],
    areas: &[f64],
    bounds: Bounds,
    layer_h: f64,
    filament_kind: &str,
    degrees: &mut [u8],
    issues: &mut Vec<Issue>,
    stop: &dyn Fn() -> bool,
) -> Option<PartStability> {
    let mut st = PartStability { base_z_mm: bounds.min[2], ..Default::default() };

    // Exact signed volume and center of mass via origin-tetrahedra (shifted to bounds.min for precision).
    let origin = dvec3(bounds.min[0], bounds.min[1], bounds.min[2]);
    let mut vol6 = 0.0f64;
    let mut com_acc = dvec3(0.0, 0.0, 0.0);
    let contact_tol = (layer_h * 1.5).max(0.35);
    let z_cut = bounds.min[2] + contact_tol;
    let mut bed_pts: Vec<[f64; 2]> = Vec::new();
    let mut flat_contact_area = 0.0f64;

    for (i, t) in tri.triangles.iter().enumerate() {
        if stopped(i, stop) {
            return None;
        }
        let a = tri.vertices[t[0] as usize] - origin;
        let b = tri.vertices[t[1] as usize] - origin;
        let c = tri.vertices[t[2] as usize] - origin;
        let v6 = a.dot(b.cross(c));
        vol6 += v6;
        com_acc = com_acc + (a + b + c) * (v6 * 0.25);

        let pa = tri.vertices[t[0] as usize];
        let pb = tri.vertices[t[1] as usize];
        let pc = tri.vertices[t[2] as usize];
        let on_bed = [pa.z <= z_cut, pb.z <= z_cut, pc.z <= z_cut];
        if on_bed[0] && on_bed[1] && on_bed[2] && normals[i].z < -0.85 {
            flat_contact_area += areas[i];
        }
        for (p, &flag) in [(pa, &on_bed[0]), (pb, &on_bed[1]), (pc, &on_bed[2])] {
            if flag {
                bed_pts.push([p.x, p.y]);
            }
        }
    }

    if vol6.abs() > 1e-3 {
        let c = com_acc * (1.0 / vol6) + origin;
        st.com_mm = Some([c.x, c.y, c.z]);
    }

    // Only run bed-adhesion / tipping / warp checks for parts that actually rest near the build plate.
    if bounds.min[2] > layer_h + 0.5 || bed_pts.is_empty() {
        return Some(st);
    }

    let hull = convex_hull_2d(bed_pts);
    let hull_area = polygon_area_2d(&hull);
    st.bed_contact_mm2 = if flat_contact_area > 0.1 { flat_contact_area } else { hull_area };
    st.bed_hull_xy = hull;

    let height = bounds.max[2] - bounds.min[2];
    let min_w = hull_min_width(&st.bed_hull_xy);
    if min_w > 1e-3 {
        st.aspect_ratio = height / min_w;
    }

    // Static tipping check: signed distance from CoM XY projection to the bed support convex hull.
    let mut unstable_base = false;
    if let Some(com) = st.com_mm {
        let com_h = (com[2] - bounds.min[2]).max(0.1);
        if st.bed_hull_xy.len() >= 3 {
            let margin = signed_dist_inside_convex_ccw([com[0], com[1]], &st.bed_hull_xy);
            st.com_margin_mm = margin;
            if margin < -0.5 {
                unstable_base = true;
                let at = [com[0], com[1], bounds.min[2]];
                let mut issue = Issue::new(
                    "tipping_risk",
                    Severity::Error,
                    object,
                    at,
                    Footprint::of_bounds(bounds),
                    -margin,
                    format!(
                        "Part will tip over: center of mass overhangs {:.1} mm outside its base footprint",
                        -margin
                    ),
                    "Reorient the part onto a wider flat face, add supports beneath the overhang, or add a wide brim.",
                );
                issue.area_mm2 = st.bed_contact_mm2;
                issue.lowest_z = bounds.min[2];
                issue.highest_z = bounds.max[2];
                issues.push(issue);
                shade_bed_band(tri, centroids, bounds.min[2], 3.0, 5, degrees);
            } else if com_h > 10.0 && margin / com_h < 0.10 {
                unstable_base = true;
                let at = [com[0], com[1], bounds.min[2]];
                let mut issue = Issue::new(
                    "tipping_risk",
                    Severity::Warning,
                    object,
                    at,
                    Footprint::of_bounds(bounds),
                    margin,
                    format!(
                        "Unstable base: center of mass is only {:.1} mm inside the tipping edge (CoM height {:.1} mm)",
                        margin, com_h
                    ),
                    "Add a brim for bed adhesion or lay the part onto a broader face.",
                );
                issue.area_mm2 = st.bed_contact_mm2;
                issue.lowest_z = bounds.min[2];
                issue.highest_z = bounds.max[2];
                issues.push(issue);
                shade_bed_band(tri, centroids, bounds.min[2], 2.5, 4, degrees);
            }
        } else if height > 6.0 {
            // Point or knife-edge contact only (degenerate hull < 3 vertices).
            unstable_base = true;
            st.com_margin_mm = -1.0;
            let at = [com[0], com[1], bounds.min[2]];
            let mut issue = Issue::new(
                "small_bed_contact",
                Severity::Error,
                object,
                at,
                Footprint::of_bounds(bounds),
                st.bed_contact_mm2,
                "Part touches the bed only on a point or line (zero flat contact area)".to_string(),
                "Lay a flat face onto the build plate, flatten the bottom, or add supports/raft.",
            );
            issue.lowest_z = bounds.min[2];
            issue.highest_z = bounds.max[2];
            issues.push(issue);
            shade_bed_band(tri, centroids, bounds.min[2], 3.0, 5, degrees);
        }
    }

    // Tall-slender knock-over risk & small bed adhesion area.
    let bbox_xy_area = (bounds.max[0] - bounds.min[0]).max(0.0) * (bounds.max[1] - bounds.min[1]).max(0.0);
    if !unstable_base && height > 20.0 && min_w > 0.1 && st.aspect_ratio > 5.0 {
        let c = bounds.center();
        let at = [c[0], c[1], bounds.min[2]];
        let deg = if st.aspect_ratio > 8.0 { 4 } else { 3 };
        let mut issue = Issue::new(
            "tall_slender",
            Severity::Warning,
            object,
            at,
            Footprint::of_bounds(bounds),
            st.aspect_ratio,
            format!(
                "Tall slender footprint: {:.0} mm tall on {:.1} mm base ({:.1}:1)",
                height, min_w, st.aspect_ratio
            ),
            "Tall narrow parts can wobble or get knocked off the bed by the nozzle: add a brim or lay the part flat.",
        );
        issue.area_mm2 = st.bed_contact_mm2;
        issue.lowest_z = bounds.min[2];
        issue.highest_z = bounds.max[2];
        issues.push(issue);
        shade_bed_band(tri, centroids, bounds.min[2], 3.0, deg, degrees);
    } else if !unstable_base
        && height > 10.0
        && st.bed_contact_mm2 > 0.0
        && (st.bed_contact_mm2 < 20.0 || (bbox_xy_area > 120.0 && st.bed_contact_mm2 < 0.05 * bbox_xy_area))
    {
        let c = bounds.center();
        let at = [c[0], c[1], bounds.min[2]];
        let mut issue = Issue::new(
            "small_bed_contact",
            Severity::Warning,
            object,
            at,
            Footprint::of_bounds(bounds),
            st.bed_contact_mm2,
            format!(
                "Small bed contact: only {:.1} mm² touching the plate for a {:.0} mm tall part",
                st.bed_contact_mm2, height
            ),
            "Add a brim, rotate onto a larger flat face, or use supports for bed adhesion.",
        );
        issue.area_mm2 = st.bed_contact_mm2;
        issue.lowest_z = bounds.min[2];
        issue.highest_z = bounds.max[2];
        issues.push(issue);
        shade_bed_band(tri, centroids, bounds.min[2], 2.5, 3, degrees);
    }

    // Sharp exterior corner warping risk on large flat footprints.
    let high_warp = high_shrinkage_filament(filament_kind);
    let hull_diag = hull_diagonal(&st.bed_hull_xy);
    let min_diag = if high_warp { 38.0 } else { 65.0 };
    let min_edge = if high_warp { 16.0 } else { 28.0 };
    if st.bed_hull_xy.len() >= 3 && hull_diag >= min_diag && st.bed_contact_mm2 >= 250.0 {
        let m = st.bed_hull_xy.len();
        let mut corners = Vec::new();
        for i in 0..m {
            let prev = st.bed_hull_xy[(i + m - 1) % m];
            let curr = st.bed_hull_xy[i];
            let next = st.bed_hull_xy[(i + 1) % m];
            let e1 = [prev[0] - curr[0], prev[1] - curr[1]];
            let e2 = [next[0] - curr[0], next[1] - curr[1]];
            let l1 = e1[0].hypot(e1[1]);
            let l2 = e2[0].hypot(e2[1]);
            if l1 < min_edge || l2 < min_edge {
                continue;
            }
            let cos_a = ((e1[0] * e2[0] + e1[1] * e2[1]) / (l1 * l2)).clamp(-1.0, 1.0);
            let angle_deg = cos_a.acos().to_degrees();
            if angle_deg <= 100.0 {
                corners.push(([curr[0], curr[1], bounds.min[2]], angle_deg, l1.min(l2)));
            }
        }
        if !corners.is_empty() {
            let deg = if high_warp { 4 } else { 2 };
            let sev = if high_warp { Severity::Warning } else { Severity::Info };
            for &(pos, _, _) in &corners {
                for (ti, c) in centroids.iter().enumerate() {
                    if c.z <= bounds.min[2] + 4.5 && (c.x - pos[0]).hypot(c.y - pos[1]) <= 5.5 {
                        degrees[ti] = degrees[ti].max(deg);
                    }
                }
            }
            let (worst_pos, worst_ang, worst_edge) = corners[0];
            let mat_note = if high_warp {
                format!(" ({filament_kind} has high shrinkage)")
            } else {
                String::new()
            };
            let msg = if corners.len() == 1 {
                format!(
                    "Sharp {:.0}° bed corner on {:.0} mm edge — warping risk{}",
                    worst_ang, worst_edge, mat_note
                )
            } else {
                format!(
                    "{} sharp {:.0}° bed corners on large footprint ({:.0} mm) — warping risk{}",
                    corners.len(),
                    worst_ang,
                    hull_diag,
                    mat_note
                )
            };
            let mut issue = Issue::new(
                "warp_corner",
                sev,
                object,
                worst_pos,
                Footprint::square(worst_pos, 12.0),
                worst_ang,
                msg,
                "Sharp 90° corners concentrate cooling stress and curl off the bed: add 2–5 mm vertical corner fillets, a brim, or helper discs.",
            );
            issue.lowest_z = bounds.min[2];
            issue.highest_z = bounds.min[2] + 4.0;
            issues.push(issue);
            st.warp_corners = corners;
        }
    }

    Some(st)
}

fn shade_bed_band(tri: &TriMesh, centroids: &[Vec3d], base_z: f64, band_h: f64, deg: u8, degrees: &mut [u8]) {
    let top = base_z + band_h;
    for (ti, c) in centroids.iter().enumerate() {
        if c.z <= top || tri.triangles[ti].iter().any(|&v| tri.vertices[v as usize].z <= base_z + 0.4) {
            degrees[ti] = degrees[ti].max(deg);
        }
    }
}

// ---------------------------------------------------------------------------
// 4. Local mid-air hanging tips / stalactites inside connected shells
// ---------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)]
fn detect_hanging_tips(
    object: Option<&str>,
    tri: &TriMesh,
    bvh: &Bvh,
    normals: &[Vec3d],
    overhang_degrees: &[u8],
    bounds: Bounds,
    layer_h: f64,
    hanging_degrees: &mut [u8],
    issues: &mut Vec<Issue>,
    stop: &dyn Fn() -> bool,
) -> Option<()> {
    let n_verts = tri.vertices.len();
    if n_verts == 0 || tri.triangles.is_empty() {
        return Some(());
    }
    let min_z_thresh = bounds.min[2] + (layer_h * 2.0).max(0.4);
    let mut min_nb_z = vec![f64::INFINITY; n_verts];
    let mut vert_tris: Vec<Vec<usize>> = vec![Vec::new(); n_verts];
    for (ti, t) in tri.triangles.iter().enumerate() {
        if stopped(ti, stop) {
            return None;
        }
        let zs = [
            tri.vertices[t[0] as usize].z,
            tri.vertices[t[1] as usize].z,
            tri.vertices[t[2] as usize].z,
        ];
        for e in 0..3 {
            let vi = t[e] as usize;
            vert_tris[vi].push(ti);
            let other_min = zs[(e + 1) % 3].min(zs[(e + 2) % 3]);
            if other_min < min_nb_z[vi] {
                min_nb_z[vi] = other_min;
            }
        }
    }

    // Collect strict local Z minima suspended above the bed with no solid directly underneath.
    let mut tips: Vec<([f64; 3], Vec<usize>)> = Vec::new();
    for vi in 0..n_verts {
        if stopped(vi, stop) {
            return None;
        }
        let v = tri.vertices[vi];
        if v.z <= min_z_thresh || !min_nb_z[vi].is_finite() {
            continue;
        }
        // Must be strictly lower than all neighbor vertices (a hanging point/chin/stalactite).
        if v.z >= min_nb_z[vi] - 0.02 {
            continue;
        }
        // Incident faces must actually face downward on average (not an inverted interior roof).
        let avg_nz: f64 = vert_tris[vi].iter().map(|&ti| normals[ti].z).sum::<f64>()
            / vert_tris[vi].len().max(1) as f64;
        if avg_nz > -0.15 {
            continue;
        }
        // Check downward ray: if another part of this solid sits within 1.5 layers below, it's supported.
        let origin = dvec3(v.x, v.y, v.z - 0.02);
        let dir = dvec3(0.0, 0.0, -1.0);
        if let Some((dist, _)) = bvh.ray(origin, dir, (layer_h * 1.5).max(0.3), None) {
            if dist < (layer_h * 1.5).max(0.3) {
                continue;
            }
        }
        tips.push(([v.x, v.y, v.z], vert_tris[vi].clone()));
    }

    if tips.is_empty() {
        return Some(());
    }

    // Cluster nearby tips (within 4 mm) so dense meshes emit one crisp issue per hanging feature.
    tips.sort_by(|a, b| a.0[2].total_cmp(&b.0[2]));
    let mut clusters: Vec<([f64; 3], Vec<usize>)> = Vec::new();
    for (pt, tris) in tips {
        if let Some(c) = clusters.iter_mut().find(|(cp, _)| {
            (cp[0] - pt[0]).hypot(cp[1] - pt[1]).hypot(cp[2] - pt[2]) < 4.0
        }) {
            c.1.extend(tris);
        } else {
            clusters.push((pt, tris));
        }
    }

    for (pt, tris) in clusters.into_iter().take(6) {
        // Shade incident triangles brightly in the Overhangs/All heatmap.
        for &ti in &tris {
            hanging_degrees[ti] = 5;
        }
        // Skip emitting a duplicate issue if all incident triangles are already covered by a severe
        // overhang patch AND this isn't a sharp isolated tip (keep it if incident overhang area is small).
        let already_high = overhang_degrees.len() == tri.triangles.len()
            && !tris.is_empty()
            && tris.iter().all(|&ti| overhang_degrees[ti] >= 5);
        let severity = if already_high { Severity::Info } else { Severity::Warning };
        let mut issue = Issue::new(
            "hanging_tip",
            severity,
            object,
            pt,
            Footprint::square(pt, 6.0),
            pt[2] - bounds.min[2],
            format!("Mid-air hanging tip at z = {:.1} mm", pt[2]),
            "Feature starts printing in mid-air with nothing directly underneath: enable supports, flatten/chamfer the bottom, or reorient the part.",
        );
        issue.lowest_z = pt[2];
        issue.highest_z = pt[2];
        issues.push(issue);
    }
    Some(())
}

// ---------------------------------------------------------------------------
// Geometry math helpers (2D convex hull, caliper width, signed distance, 3x3 Jacobi PCA)
// ---------------------------------------------------------------------------

fn convex_hull_2d(mut pts: Vec<[f64; 2]>) -> Vec<[f64; 2]> {
    if pts.len() <= 1 {
        return pts;
    }
    pts.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    pts.dedup_by(|a, b| (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6);
    if pts.len() <= 2 {
        return pts;
    }
    let cross = |o: [f64; 2], a: [f64; 2], b: [f64; 2]| (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0]);
    let mut lower: Vec<[f64; 2]> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 1e-9 {
            lower.pop();
        }
        lower.push(p);
    }
    let mut upper: Vec<[f64; 2]> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 1e-9 {
            upper.pop();
        }
        upper.push(p);
    }
    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

fn polygon_area_2d(poly: &[[f64; 2]]) -> f64 {
    if poly.len() < 3 {
        return 0.0;
    }
    let mut sum = 0.0;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        sum += a[0] * b[1] - b[0] * a[1];
    }
    0.5 * sum.abs()
}

/// Signed distance from `p` to a CCW convex polygon: positive inside, negative outside.
fn signed_dist_inside_convex_ccw(p: [f64; 2], poly: &[[f64; 2]]) -> f64 {
    if poly.len() < 3 {
        return -1.0;
    }
    let mut min_inward = f64::INFINITY;
    let mut min_outside_dist2 = f64::INFINITY;
    let mut inside = true;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let ex = b[0] - a[0];
        let ey = b[1] - a[1];
        let len = ex.hypot(ey);
        if len < 1e-12 {
            continue;
        }
        // Left-hand inward normal for CCW edge a->b is (-ey/len, ex/len).
        let signed = ((p[0] - a[0]) * (-ey) + (p[1] - a[1]) * ex) / len;
        if signed < 0.0 {
            inside = false;
        }
        if signed < min_inward {
            min_inward = signed;
        }
        let t = (((p[0] - a[0]) * ex + (p[1] - a[1]) * ey) / (len * len)).clamp(0.0, 1.0);
        let qx = a[0] + ex * t;
        let qy = a[1] + ey * t;
        let d2 = (p[0] - qx).powi(2) + (p[1] - qy).powi(2);
        if d2 < min_outside_dist2 {
            min_outside_dist2 = d2;
        }
    }
    if inside {
        min_inward
    } else {
        -min_outside_dist2.sqrt()
    }
}

/// Minimum width (diameter across narrowest direction) of a 2D convex polygon.
fn hull_min_width(poly: &[[f64; 2]]) -> f64 {
    if poly.len() < 3 {
        return 0.0;
    }
    let mut best = f64::INFINITY;
    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        let ex = b[0] - a[0];
        let ey = b[1] - a[1];
        let len = ex.hypot(ey);
        if len < 1e-12 {
            continue;
        }
        let nx = -ey / len;
        let ny = ex / len;
        let mut max_d = 0.0f64;
        for &q in poly {
            let d = (q[0] - a[0]) * nx + (q[1] - a[1]) * ny;
            if d > max_d {
                max_d = d;
            }
        }
        if max_d < best {
            best = max_d;
        }
    }
    if best.is_finite() { best } else { 0.0 }
}

fn hull_diagonal(poly: &[[f64; 2]]) -> f64 {
    let mut best = 0.0f64;
    for i in 0..poly.len() {
        for j in (i + 1)..poly.len() {
            let d = (poly[i][0] - poly[j][0]).hypot(poly[i][1] - poly[j][1]);
            if d > best {
                best = d;
            }
        }
    }
    best
}

/// Principal axes of a 3×3 symmetric covariance matrix via cyclic Jacobi rotations, returned in
/// descending eigenvalue order (`axes[0]` = longest principal direction).
fn jacobi_axes_3x3(mut a: [[f64; 3]; 3]) -> [[f64; 3]; 3] {
    let mut v = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    for _ in 0..16 {
        let mut p = 0;
        let mut q = 1;
        let mut max_off = a[0][1].abs();
        if a[0][2].abs() > max_off { max_off = a[0][2].abs(); p = 0; q = 2; }
        if a[1][2].abs() > max_off { max_off = a[1][2].abs(); p = 1; q = 2; }
        if max_off < 1e-12 {
            break;
        }
        let app = a[p][p];
        let aqq = a[q][q];
        let apq = a[p][q];
        let tau = (aqq - app) / (2.0 * apq);
        let t = if tau >= 0.0 {
            1.0 / (tau + (1.0 + tau * tau).sqrt())
        } else {
            -1.0 / (-tau + (1.0 + tau * tau).sqrt())
        };
        let c = 1.0 / (1.0 + t * t).sqrt();
        let s = t * c;

        a[p][p] = app - t * apq;
        a[q][q] = aqq + t * apq;
        a[p][q] = 0.0;
        a[q][p] = 0.0;
        let r = 3 - p - q;
        let arp = a[r][p];
        let arq = a[r][q];
        a[r][p] = c * arp - s * arq;
        a[p][r] = a[r][p];
        a[r][q] = s * arp + c * arq;
        a[q][r] = a[r][q];

        for row in 0..3 {
            let vp = v[row][p];
            let vq = v[row][q];
            v[row][p] = c * vp - s * vq;
            v[row][q] = s * vp + c * vq;
        }
    }
    let mut cols = [
        (a[0][0], [v[0][0], v[1][0], v[2][0]]),
        (a[1][1], [v[0][1], v[1][1], v[2][1]]),
        (a[2][2], [v[0][2], v[1][2], v[2][2]]),
    ];
    cols.sort_by(|x, y| y.0.total_cmp(&x.0));
    [cols[0].1, cols[1].1, cols[2].1]
}

#[cfg(test)]
mod tests {
    use crate::{analyse_plate, Materials, Severity};
    use fab_plate::{machine::Machine, Part, PartMesh, Plate};

    fn box_mesh(lo: [f64; 3], size: [f64; 3]) -> PartMesh {
        PartMesh {
            positions: (0..8)
                .map(|i| [
                    lo[0] + size[0] * (i & 1) as f64,
                    lo[1] + size[1] * ((i >> 1) & 1) as f64,
                    lo[2] + size[2] * ((i >> 2) & 1) as f64,
                ])
                .collect(),
            triangles: vec![
                [0, 2, 1], [1, 2, 3],
                [4, 5, 6], [5, 7, 6],
                [0, 1, 4], [1, 5, 4],
                [2, 6, 3], [3, 6, 7],
                [0, 4, 2], [2, 4, 6],
                [1, 3, 5], [3, 7, 5],
            ],
        }
    }

    fn grid_mesh(xs: &[f64], ys: &[f64], zs: &[f64], occ: &dyn Fn(i32, i32, i32) -> bool) -> PartMesh {
        let inside = |x: i32, y: i32, z: i32| {
            x >= 0 && y >= 0 && z >= 0
                && (x as usize) < xs.len() - 1
                && (y as usize) < ys.len() - 1
                && (z as usize) < zs.len() - 1
                && occ(x, y, z)
        };
        let mut mesh = PartMesh::default();
        for x in 0..xs.len() as i32 - 1 {
            for y in 0..ys.len() as i32 - 1 {
                for z in 0..zs.len() as i32 - 1 {
                    if !inside(x, y, z) { continue; }
                    let (i, j, k) = (x as usize, y as usize, z as usize);
                    let cell = box_mesh([xs[i], ys[j], zs[k]], [xs[i + 1] - xs[i], ys[j + 1] - ys[j], zs[k + 1] - zs[k]]);
                    let base = mesh.positions.len() as u32;
                    mesh.positions.extend(cell.positions);
                    let sides = [(-1, 0, 0, 8), (1, 0, 0, 10), (0, -1, 0, 4), (0, 1, 0, 6), (0, 0, -1, 0), (0, 0, 1, 2)];
                    for (dx, dy, dz, f) in sides {
                        if !inside(x + dx, y + dy, z + dz) {
                            mesh.triangles.extend([cell.triangles[f], cell.triangles[f + 1]].map(|t| t.map(|v| v + base)));
                        }
                    }
                }
            }
        }
        mesh
    }

    fn make_part(name: &str, mesh: PartMesh) -> Part {
        Part {
            object: name.into(),
            name: name.into(),
            filament: 1,
            color: [0.8, 0.8, 0.8, 1.0],
            mesh,
            ..Default::default()
        }
    }

    #[test]
    fn sturdy_cube_has_zero_printability_issues() {
        let plate = Plate {
            parts: vec![make_part("cube", box_mesh([100.0, 100.0, 0.0], [20.0, 20.0, 20.0]))],
            ..Default::default()
        };
        let report = analyse_plate(&Machine::dual_nozzle_350(), &plate, &Materials::default());
        assert!(report.issues.is_empty(), "sturdy 20 mm cube should have zero issues: {:?}", report.issues);
        let st = &report.objects[0].stability;
        assert!((st.bed_contact_mm2 - 400.0).abs() < 1e-3);
        assert!(st.com_margin_mm > 9.5, "CoM centered well inside base: {}", st.com_margin_mm);
    }

    #[test]
    fn detects_flimsy_vertical_pin_with_layer_shear() {
        // 20x20x4 mm solid base with a 1.2x1.2x12 mm vertical pin standing on top (10:1 aspect).
        let xs = [100.0, 109.4, 110.6, 120.0];
        let ys = [100.0, 109.4, 110.6, 120.0];
        let zs = [0.0, 4.0, 16.0];
        let mesh = grid_mesh(&xs, &ys, &zs, &|x, y, z| z == 0 || (x == 1 && y == 1 && z == 1));
        let plate = Plate { parts: vec![make_part("pin_part", mesh)], ..Default::default() };
        let report = analyse_plate(&Machine::dual_nozzle_350(), &plate, &Materials::default());
        assert!(
            report.issues.iter().any(|i| i.kind == "layer_shear" || i.kind == "flimsy_detail"),
            "expected flimsy/layer_shear issue for 1.2x12 mm vertical pin, got: {:?}",
            report.issues
        );
        assert!(report.flimsy[0].iter().any(|&d| d >= 4), "pin triangles should be shaded in flimsy overlay");
        assert!(report.all_risk[0].iter().any(|&d| d >= 4), "pin triangles should be shaded in all_risk overlay");
    }

    #[test]
    fn detects_tipping_overhang_com_outside_base() {
        // L-shaped cantilever: small 6x10x10 base on left, heavy 30x10x10 block overhanging right.
        let xs = [100.0, 106.0, 136.0];
        let ys = [100.0, 110.0];
        let zs = [0.0, 10.0, 20.0];
        let mesh = grid_mesh(&xs, &ys, &zs, &|x, _y, z| (x == 0 && z == 0) || z == 1);
        let plate = Plate { parts: vec![make_part("tipper", mesh)], ..Default::default() };
        let report = analyse_plate(&Machine::dual_nozzle_350(), &plate, &Materials::default());
        assert!(
            report.issues.iter().any(|i| i.kind == "tipping_risk" && i.severity == Severity::Error),
            "expected critical tipping_risk when CoM overhangs outside base, got: {:?}",
            report.issues
        );
        assert!(report.objects[0].stability.com_margin_mm < -0.5);
    }

    #[test]
    fn detects_narrow_fusing_gap_slot() {
        // 20x10x10 block split by a 0.30 mm narrow vertical slot (< 0.42 mm nozzle width).
        let xs = [100.0, 109.85, 110.15, 120.0];
        let ys = [100.0, 110.0];
        let zs = [0.0, 3.0, 10.0];
        let mesh = grid_mesh(&xs, &ys, &zs, &|x, _y, z| z == 0 || x != 1);
        let plate = Plate { parts: vec![make_part("slotted", mesh)], ..Default::default() };
        let report = analyse_plate(&Machine::dual_nozzle_350(), &plate, &Materials::default());
        assert!(
            report.issues.iter().any(|i| i.kind == "narrow_gap" && i.severity == Severity::Error),
            "expected critical narrow_gap for 0.30 mm slot, got: {:?}",
            report.issues
        );
        assert!(report.clearance[0].iter().any(|&d| d == 5), "slot walls should be shaded degree 5 in clearance overlay");
    }

    #[test]
    fn detects_sharp_warp_corners_on_large_abs_footprint() {
        let mut mats = Materials::default();
        let mut abs = mats.filament(1);
        abs.kind = "ABS".into();
        mats.filaments = vec![abs];
        let plate = Plate {
            parts: vec![make_part("abs_slab", box_mesh([80.0, 80.0, 0.0], [60.0, 50.0, 12.0]))],
            ..Default::default()
        };
        let report = analyse_plate(&Machine::dual_nozzle_350(), &plate, &mats);
        assert!(
            report.issues.iter().any(|i| i.kind == "warp_corner" && i.severity == Severity::Warning),
            "expected ABS warp_corner warning on 60x50 sharp-cornered plate, got: {:?}",
            report.issues
        );
        assert_eq!(report.objects[0].stability.warp_corners.len(), 4);
    }
}
