//! Snapping for the measure tool.
//!
//! The BVH picks the triangle under the cursor, and the candidates are the
//! corners, edge midpoints and edges of the triangles of that element that
//! are near the pick, ranked by CAD osnap priority (vertex → midpoint → edge
//! → face) and then by screen distance: any candidate of a higher priority
//! inside `radius_px` beats every lower-priority one, ties break on
//! `screen_dist`; `Face`/`Ground` are always available as fallbacks;
//! `SnapHit::normal` is the picked triangle's geometric normal facing the ray
//! (section-from-face uses it); every point of every measurement — distance,
//! area, angle — comes from this one call, and its `SnapKind` is kept so the
//! overlay can show why the point landed where it did.
//!
//! Known gap: this snap does **not** reject points clipped away by an active
//! section plane / box.

use crate::api::*;
use makepad_widgets_core::*;

/// Triangles are only scanned for an element up to this many indices; past it
/// (a densely tessellated imported mesh) only the picked triangle
/// contributes candidates, which keeps every snap under a frame.
pub(super) const MAX_SCANNED_INDICES: usize = 90_000;

/// Osnap priority: corners and measurement endpoints beat centers/midpoints, which beat
/// edges/lines, which beat faces and ground.
fn priority(kind: SnapKind) -> u8 {
    kind.priority()
}

fn enabled(opts: &SnapOptions, kind: SnapKind) -> bool {
    match kind {
        SnapKind::Vertex | SnapKind::CircleCenter => opts.vertex,
        SnapKind::FaceCenter => opts.vertex || opts.face,
        SnapKind::EdgeMidpoint => opts.edge_midpoint,
        SnapKind::Edge => opts.edge,
        SnapKind::MeasurePoint | SnapKind::MeasureMidpoint | SnapKind::MeasureLine => true,
        SnapKind::Face | SnapKind::Ground => true,
    }
}

struct Search<'a> {
    proj: &'a ViewProjector,
    screen: DVec2,
    opts: &'a SnapOptions,
    best: Option<SnapHit>,
}

impl Search<'_> {
    fn offer(&mut self, kind: SnapKind, point: Vec3f, element: Option<ElementId>, normal: Option<Vec3f>) {
        if !enabled(self.opts, kind) {
            return;
        }
        let Some(s) = self.proj.project(point) else {
            return;
        };
        let d = (s - self.screen).length() as f32;
        if d > self.opts.radius_px {
            return;
        }
        let better = match &self.best {
            None => true,
            Some(b) => {
                let (pa, pb) = (priority(kind), priority(b.kind));
                pa < pb || (pa == pb && d < b.screen_dist)
            }
        };
        if better {
            self.best = Some(SnapHit {
                kind,
                point,
                element,
                normal,
                screen_dist: d,
            });
        }
    }
}

/// Closest point on segment `a..b` to `p`, all in screen points; returns the
/// parameter along the segment.
fn closest_t(a: DVec2, b: DVec2, p: DVec2) -> f64 {
    let ab = b - a;
    let len2 = ab.x * ab.x + ab.y * ab.y;
    if len2 < 1e-9 {
        return 0.0;
    }
    let ap = p - a;
    ((ap.x * ab.x + ap.y * ab.y) / len2).clamp(0.0, 1.0)
}

fn lerp3(a: Vec3f, b: Vec3f, t: f32) -> Vec3f {
    a + (b - a) * t
}

/// Snap the cursor to the model. Returns `None` only for an empty scene with
/// a ray that misses the ground plane too.
pub fn snap(
    scene: &Scene,
    proj: &ViewProjector,
    screen: DVec2,
    opts: &SnapOptions,
    visible: &dyn Fn(ElementId) -> bool,
) -> Option<SnapHit> {
    let ray = proj.ray(screen);
    let hit = if scene.is_empty() {
        None
    } else {
        scene.bvh.raycast(&scene.batches, &ray, visible)
    };

    let Some(hit) = hit else {
        // Nothing under the cursor: fall back to the plate (z = 0), so a
        // distance between parts can be measured.
        let t = ray.intersect_plane(&Plane { a: 0.0, b: 0.0, c: 1.0, d: 0.0 })?;
        return Some(SnapHit {
            kind: SnapKind::Ground,
            point: ray.at(t),
            element: None,
            normal: Some(vec3(0.0, 0.0, 1.0)),
            screen_dist: 0.0,
        });
    };

    let mut search = Search {
        proj,
        screen,
        opts,
        best: None,
    };
    // The face point is always available; every sharper candidate outranks it.
    search.offer(SnapKind::Face, hit.point, Some(hit.element), Some(hit.normal));

    // World-space radius that matches the screen radius at the pick depth, so
    // the triangle filter costs no projections.
    let ppm = proj.points_per_meter_at(hit.point);
    let world_radius = if ppm > 1e-6 {
        (opts.radius_px as f64 / ppm) as f32
    } else {
        0.0
    };

    let element = scene.element(hit.element);
    let scan_all = element
        .map(|e| e.ranges.iter().map(|r| r.2 as usize).sum::<usize>() <= MAX_SCANNED_INDICES)
        .unwrap_or(false);

    let offer_tri = |search: &mut Search, a: Vec3f, b: Vec3f, c: Vec3f| {
        let tri = [(a, b), (b, c), (c, a)];
        for (p, q) in tri {
            if (p - hit.point).length() <= world_radius {
                search.offer(SnapKind::Vertex, p, Some(hit.element), Some(hit.normal));
            }
            let mid = (p + q) * 0.5;
            if (mid - hit.point).length() <= world_radius {
                search.offer(SnapKind::EdgeMidpoint, mid, Some(hit.element), Some(hit.normal));
            }
            if opts.edge {
                if let (Some(sp), Some(sq)) = (search.proj.project(p), search.proj.project(q)) {
                    let t = closest_t(sp, sq, screen) as f32;
                    let e = lerp3(p, q, t);
                    if (e - hit.point).length() <= world_radius * 1.5 {
                        search.offer(SnapKind::Edge, e, Some(hit.element), Some(hit.normal));
                    }
                }
            }
        }
    };

    if scan_all {
        if let Some(el) = element {
            for (bi, first, count) in el.ranges.iter().copied() {
                let Some(batch) = scene.batches.get(bi as usize) else {
                    continue;
                };
                let start = first as usize;
                let end = (start + count as usize).min(batch.indices.len());
                let mut i = start;
                while i + 2 < end {
                    let a = batch.position(batch.indices[i]);
                    let b = batch.position(batch.indices[i + 1]);
                    let c = batch.position(batch.indices[i + 2]);
                    i += 3;
                    // Cheap reject: the whole triangle out of reach.
                    if (a - hit.point).length() > world_radius * 3.0
                        && (b - hit.point).length() > world_radius * 3.0
                        && (c - hit.point).length() > world_radius * 3.0
                    {
                        continue;
                    }
                    offer_tri(&mut search, a, b, c);
                }
            }
        }
    } else if let Some(batch) = scene.batches.get(hit.batch as usize) {
        let i = hit.triangle as usize * 3;
        if i + 2 < batch.indices.len() {
            let a = batch.position(batch.indices[i]);
            let b = batch.position(batch.indices[i + 1]);
            let c = batch.position(batch.indices[i + 2]);
            offer_tri(&mut search, a, b, c);
        }
    }

    search.best
}

/// Closest 3D point on segment `a..b` to ray `ray` (clamped to `[0, 1]`).
fn closest_on_segment_to_ray(ray: &Ray, a: Vec3f, b: Vec3f) -> Vec3f {
    let u = ray.dir;
    let v = b - a;
    let w = ray.origin - a;
    let aa = u.dot(u);
    let bb = u.dot(v);
    let cc = v.dot(v);
    if cc < 1e-12 {
        return a;
    }
    let dd = u.dot(w);
    let ee = v.dot(w);
    let denom = aa * cc - bb * bb;
    let t = if denom.abs() < 1e-10 {
        (ee / cc).clamp(0.0, 1.0)
    } else {
        ((aa * ee - bb * dd) / denom).clamp(0.0, 1.0)
    };
    a + v * t
}

#[inline]
fn mm_to_world_v3(p: [f64; 3]) -> Vec3f {
    vec3((p[0] * 0.001) as f32, (p[1] * 0.001) as f32, (p[2] * 0.001) as f32)
}

#[inline]
fn dir_to_v3(d: [f64; 3]) -> Vec3f {
    vec3(d[0] as f32, d[1] as f32, d[2] as f32)
}

/// Rich 3D snapping for the measure tool and measurement endpoint dragging:
/// snaps to CAD object features (`Vertex`, `CircleCenter`, `FaceCenter`, `EdgeMidpoint`, `Edge`
/// from `obj_snap`), existing measurements (`MeasurePoint`, `MeasureMidpoint`, `MeasureLine`),
/// active draft measurement points, and falls back to `Face` / `Ground`.
#[allow(clippy::too_many_arguments)]
pub fn snap_for_measure(
    state: &AppState,
    pane: PaneId,
    proj: &ViewProjector,
    screen: DVec2,
    opts: &SnapOptions,
    include_measures: bool,
    skip_measure: Option<(usize, usize)>,
    draft_points: &[Vec3f],
) -> Option<SnapHit> {
    let ray = proj.ray(screen);
    let visible = |id: ElementId| state.is_visible(id) && !state.plate.is_context(id) && !state.case_hidden_in(pane, id);
    let hit = if state.scene.is_empty() {
        None
    } else {
        state.scene.bvh.raycast(&state.scene.batches, &ray, &visible)
    };

    let mut search = Search {
        proj,
        screen,
        opts,
        best: None,
    };

    let depth_limit = hit.map(|h| {
        let ppm = proj.points_per_meter_at(h.point);
        let world_r = if ppm > 1e-6 { (opts.radius_px as f64 / ppm) as f32 } else { 0.005 };
        h.t + (world_r * 2.5).max(0.004)
    });
    let depth_ok = |pt: Vec3f| -> bool {
        let t = (pt - ray.origin).dot(ray.dir);
        if t <= 1e-4 {
            return false;
        }
        depth_limit.is_none_or(|lim| t <= lim)
    };

    if let Some(h) = hit {
        if opts.face {
            search.offer(SnapKind::Face, h.point, Some(h.element), Some(h.normal));
        }
    }

    // 1. Object CAD features (vertices, circle centers, face centers, edge midpoints, sharp edges)
    //    using cached `obj_snap` extraction + live pane pose transforms.
    let want_obj_features = opts.vertex || opts.edge_midpoint || opts.edge;
    if want_obj_features && !state.scene.elements.is_empty() {
        let poses = state.pane_poses(pane);
        for el in &state.scene.elements {
            let id = el.id;
            if !visible(id) || (state.is_ghost_under(poses, id) && !state.is_pickable_sheet(id)) {
                continue;
            }
            let pose = state.pose_in(pane, id);
            let xform_pt = |p_mm: [f64; 3]| -> Vec3f {
                mm_to_world_v3(super::obj_snap::pose_point_mm(pose, p_mm))
            };
            let xform_dir = |d: [f64; 3]| -> Vec3f {
                dir_to_v3(super::obj_snap::pose_dir(pose, d))
            };
            let feats = crate::tools::obj_snap::cached_features(&state.scene, id);

            if opts.vertex {
                for &v_mm in &feats.vertices {
                    let pt = xform_pt(v_mm);
                    if depth_ok(pt) {
                        search.offer(SnapKind::Vertex, pt, Some(id), hit.filter(|h| h.element == id).map(|h| h.normal));
                    }
                }
                for cc in &feats.circle_centers {
                    let pt = xform_pt(cc.pos);
                    if depth_ok(pt) {
                        search.offer(SnapKind::CircleCenter, pt, Some(id), Some(xform_dir(cc.normal)));
                    }
                }
                for fc in &feats.face_centers {
                    let n = xform_dir(fc.normal);
                    if n.dot(ray.dir) > 0.05 {
                        continue;
                    }
                    let pt = xform_pt(fc.pos);
                    if depth_ok(pt) {
                        search.offer(SnapKind::FaceCenter, pt, Some(id), Some(n));
                    }
                }
            }
            if opts.edge_midpoint {
                for &m_mm in &feats.edge_midpoints {
                    let pt = xform_pt(m_mm);
                    if depth_ok(pt) {
                        search.offer(SnapKind::EdgeMidpoint, pt, Some(id), hit.filter(|h| h.element == id).map(|h| h.normal));
                    }
                }
            }
            if opts.edge {
                for seg in &feats.edges {
                    let a = xform_pt(seg.a);
                    let b = xform_pt(seg.b);
                    let pt = closest_on_segment_to_ray(&ray, a, b);
                    if depth_ok(pt) {
                        search.offer(SnapKind::Edge, pt, Some(id), hit.filter(|h| h.element == id).map(|h| h.normal));
                    }
                }
            }
        }
    }

    // 2. Existing measurements & active draft measurement geometry.
    if include_measures {
        let offer_measure_seg = |search: &mut Search<'_>, a: Vec3f, b: Vec3f| {
            let mid = (a + b) * 0.5;
            if (mid - ray.origin).dot(ray.dir) > 1e-4 {
                search.offer(SnapKind::MeasureMidpoint, mid, None, None);
            }
            let pt = closest_on_segment_to_ray(&ray, a, b);
            if (pt - ray.origin).dot(ray.dir) > 1e-4 {
                search.offer(SnapKind::MeasureLine, pt, None, None);
            }
        };

        if state.view.overlays.measurements {
            for (mi, m) in state.measurements.iter().enumerate() {
                let skip_pt = skip_measure.and_then(|(si, sp)| (si == mi).then_some(sp));
                match m.kind {
                    MeasureKind::Distance => {
                        for (pi, &p) in m.points.iter().enumerate() {
                            if skip_pt != Some(pi) && (p - ray.origin).dot(ray.dir) > 1e-4 {
                                search.offer(SnapKind::MeasurePoint, p, None, None);
                            }
                        }
                        if m.points.len() >= 2 && skip_pt.is_none() {
                            offer_measure_seg(&mut search, m.points[0], m.points[1]);
                        }
                    }
                    MeasureKind::Angle => {
                        for (pi, &p) in m.points.iter().enumerate() {
                            if skip_pt != Some(pi) && (p - ray.origin).dot(ray.dir) > 1e-4 {
                                search.offer(SnapKind::MeasurePoint, p, None, None);
                            }
                        }
                        if m.points.len() >= 2 && skip_pt != Some(0) && skip_pt != Some(1) {
                            offer_measure_seg(&mut search, m.points[0], m.points[1]);
                        }
                        if m.points.len() >= 3 && skip_pt != Some(1) && skip_pt != Some(2) {
                            offer_measure_seg(&mut search, m.points[1], m.points[2]);
                        }
                    }
                    MeasureKind::Area => {
                        let n = m.points.len();
                        for (pi, &p) in m.points.iter().enumerate() {
                            if skip_pt != Some(pi) && (p - ray.origin).dot(ray.dir) > 1e-4 {
                                search.offer(SnapKind::MeasurePoint, p, None, None);
                            }
                        }
                        if n >= 3 && skip_pt.is_none() {
                            let mut sum = vec3(0.0, 0.0, 0.0);
                            for &p in &m.points { sum = sum + p; }
                            let centroid = sum * (1.0 / n as f32);
                            if (centroid - ray.origin).dot(ray.dir) > 1e-4 {
                                search.offer(SnapKind::MeasureMidpoint, centroid, None, None);
                            }
                        }
                        if n >= 2 {
                            for i in 0..n {
                                let j = (i + 1) % n;
                                if skip_pt != Some(i) && skip_pt != Some(j) {
                                    offer_measure_seg(&mut search, m.points[i], m.points[j]);
                                }
                            }
                        }
                    }
                    MeasureKind::EdgeLength => {
                        if let Some(&first) = m.points.first() {
                            if (first - ray.origin).dot(ray.dir) > 1e-4 {
                                search.offer(SnapKind::MeasurePoint, first, None, None);
                            }
                        }
                        if let Some(&last) = m.points.last() {
                            if (last - ray.origin).dot(ray.dir) > 1e-4 {
                                search.offer(SnapKind::MeasurePoint, last, None, None);
                            }
                        }
                        for w in m.points.windows(2) {
                            let pt = closest_on_segment_to_ray(&ray, w[0], w[1]);
                            if (pt - ray.origin).dot(ray.dir) > 1e-4 {
                                search.offer(SnapKind::MeasureLine, pt, None, None);
                            }
                        }
                    }
                    MeasureKind::Radius => {
                        if let Some(c) = m.circle {
                            let center = super::measure::world(c.center);
                            if (center - ray.origin).dot(ray.dir) > 1e-4 {
                                search.offer(SnapKind::MeasurePoint, center, None, None);
                            }
                            if let Some([a, b]) = super::measure::dimension(m) {
                                if (b - ray.origin).dot(ray.dir) > 1e-4 {
                                    search.offer(SnapKind::MeasurePoint, b, None, None);
                                }
                                offer_measure_seg(&mut search, a, b);
                            }
                        }
                    }
                    MeasureKind::FaceDistance => {
                        for (pi, &p) in m.points.iter().enumerate() {
                            if skip_pt != Some(pi) && (p - ray.origin).dot(ray.dir) > 1e-4 {
                                search.offer(SnapKind::MeasurePoint, p, None, None);
                            }
                        }
                        if skip_pt.is_none() {
                            if let Some([a, b]) = super::measure::dimension(m) {
                                if (b - ray.origin).dot(ray.dir) > 1e-4 {
                                    search.offer(SnapKind::MeasurePoint, b, None, None);
                                }
                                offer_measure_seg(&mut search, a, b);
                            }
                        }
                    }
                }
            }
        }

        for &p in draft_points {
            if (p - ray.origin).dot(ray.dir) > 1e-4 {
                search.offer(SnapKind::MeasurePoint, p, None, None);
            }
        }
        for w in draft_points.windows(2) {
            offer_measure_seg(&mut search, w[0], w[1]);
        }
    }

    if search.best.is_some() {
        return search.best;
    }

    let t = ray.intersect_plane(&Plane { a: 0.0, b: 0.0, c: 1.0, d: 0.0 })?;
    Some(SnapHit {
        kind: SnapKind::Ground,
        point: ray.at(t),
        element: None,
        normal: Some(vec3(0.0, 0.0, 1.0)),
        screen_dist: 0.0,
    })
}

/// Short tag drawn next to the snap glyph.
pub fn tag(kind: SnapKind) -> &'static str {
    match kind {
        SnapKind::Vertex => "V",
        SnapKind::MeasurePoint => "P",
        SnapKind::CircleCenter => "C",
        SnapKind::FaceCenter => "FC",
        SnapKind::EdgeMidpoint => "M",
        SnapKind::MeasureMidpoint => "MM",
        SnapKind::Edge => "E",
        SnapKind::MeasureLine => "ML",
        SnapKind::Face => "F",
        SnapKind::Ground => "G",
    }
}

pub fn label(kind: SnapKind) -> &'static str {
    kind.label()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn parts_scene() -> Scene {
        Scene::from_model(crate::model::fixture::parts(), &mut |_| {})
    }

    /// Aiming just inside a part's corner snaps to the exact corner, not to
    /// the face point under the cursor.
    #[test]
    fn corner_pick_snaps_to_the_corner() {
        let scene = parts_scene();
        // One part on its own — the same thing the user gets after isolating.
        let part = scene
            .elements
            .iter()
            .find(|e| e.has_geometry())
            .expect("the fixture has parts");
        let b = part.bounds;
        let corner = vec3(b.max.x, b.min.y, b.max.z);
        let mut cam = Camera::default();
        cam.target = aabb_center(&b);
        cam.eye = cam.target + vec3(1.0, -1.0, 0.6).normalize() * (aabb_radius(&b) * 3.0);
        cam.frame_bounds(&b, 1.5);
        cam.fit_clip_planes(&b, 1.5);
        let rect = Rect {
            pos: dvec2(0.0, 0.0),
            size: dvec2(1200.0, 800.0),
        };
        let proj = ViewProjector::new(cam, rect);
        // Aim a few points inside the corner so the ray lands on the part,
        // with the corner still inside the snap radius.
        let screen_corner = proj.project(corner).expect("corner on screen");
        let inward = (proj.project(aabb_center(&b)).unwrap() - screen_corner).normalize();
        let id = part.id;
        let mut hit = None;
        for push in [4.0, 6.0, 9.0] {
            hit = snap(
                &scene,
                &proj,
                screen_corner + inward * push,
                &SnapOptions::default(),
                &|e| e == id,
            );
            if hit.map_or(false, |h| h.kind == SnapKind::Vertex) {
                break;
            }
        }
        let hit = hit.expect("something under the cursor");
        assert_eq!(hit.kind, SnapKind::Vertex, "{hit:?}");
        assert!(
            (hit.point - corner).length() < 1e-3,
            "snapped to {:?}, wanted {:?}",
            hit.point,
            corner
        );
    }

    /// Snapping never wanders off the element under the cursor: the face
    /// fallback is always available and always on the picked element.
    #[test]
    fn a_pick_in_the_middle_of_a_face_stays_on_the_face() {
        let scene = parts_scene();
        let part = scene
            .elements
            .iter()
            .find(|e| e.has_geometry())
            .unwrap();
        let b = part.bounds;
        let mut cam = Camera::default();
        cam.target = aabb_center(&b);
        cam.eye = cam.target + vec3(0.6, -1.0, 0.4).normalize() * (aabb_radius(&b) * 3.0);
        cam.frame_bounds(&b, 1.5);
        let proj = ViewProjector::new(
            cam,
            Rect {
                pos: dvec2(0.0, 0.0),
                size: dvec2(1200.0, 800.0),
            },
        );
        let centre = proj.project(aabb_center(&b)).unwrap();
        let id = part.id;
        let hit = snap(&scene, &proj, centre, &SnapOptions::default(), &|e| e == id).unwrap();
        assert_eq!(hit.element, Some(id));
        assert!(matches!(hit.kind, SnapKind::Face | SnapKind::Edge | SnapKind::Vertex));
    }

    /// With no model under the cursor the plate (z = 0) still answers, so a
    /// distance between parts can be measured.
    #[test]
    fn empty_ray_snaps_to_ground() {
        let scene = Scene::empty();
        let mut cam = Camera::default();
        cam.eye = vec3(0.0, -20.0, 10.0);
        cam.target = vec3(0.0, 0.0, 0.0);
        let proj = ViewProjector::new(
            cam,
            Rect {
                pos: dvec2(0.0, 0.0),
                size: dvec2(800.0, 600.0),
            },
        );
        let hit = snap(&scene, &proj, dvec2(400.0, 300.0), &SnapOptions::default(), &|_| true).unwrap();
        assert_eq!(hit.kind, SnapKind::Ground);
        assert!(hit.point.z.abs() < 1e-4);
    }

    #[test]
    fn measure_snap_catches_object_features_and_other_measurements() {
        let mut state = AppState::default();
        state.scene = std::sync::Arc::new(parts_scene());
        state.view.overlays.measurements = true;
        let part = state
            .scene
            .elements
            .iter()
            .find(|e| e.name == "post")
            .expect("the fixture has post");
        let id = part.id;
        let b = part.bounds;
        let pane = PaneId::PLATE_ZERO;
        let mut cam = Camera::default();
        cam.target = aabb_center(&b);
        cam.eye = cam.target + vec3(1.0, -1.0, 0.8).normalize() * (aabb_radius(&b) * 3.0);
        cam.frame_bounds(&b, 4.0 / 3.0);
        cam.fit_clip_planes(&b, 4.0 / 3.0);
        *state.view.camera_mut(pane) = cam;
        let proj = ViewProjector::new(cam, Rect { pos: dvec2(0.0, 0.0), size: dvec2(800.0, 600.0) });
        let opts = SnapOptions::default();

        // 1. Snaps to an existing measurement's endpoint, midpoint, and line in open space above the part.
        let r = aabb_radius(&b).max(0.05);
        let p0 = vec3(b.min.x - r * 0.6, b.min.y, b.max.z + r * 0.4);
        let p1 = vec3(b.max.x + r * 0.6, b.min.y, b.max.z + r * 0.4);
        let mid = (p0 + p1) * 0.5;
        let on_line = p0 + (p1 - p0) * 0.25;
        state.measurements.push(Measurement {
            name: None,
            kind: MeasureKind::Distance,
            points: vec![p0, p1],
            normals: Vec::new(),
            value: (p1 - p0).length() as f64,
            label: "60.0 mm".into(),
            circle: None,
            gap: None,
        });

        let s_p0 = proj.project(p0).expect("p0 on screen");
        let h_pt = snap_for_measure(&state, pane, &proj, s_p0 + dvec2(3.0, -2.0), &opts, true, None, &[]).unwrap();
        assert_eq!(h_pt.kind, SnapKind::MeasurePoint);
        assert!((h_pt.point - p0).length() < 1e-5, "must snap to exact measurement endpoint, got {:?}", h_pt);

        let h_skip = snap_for_measure(&state, pane, &proj, s_p0, &opts, true, Some((0, 0)), &[]).unwrap();
        assert_ne!(h_skip.kind, SnapKind::MeasurePoint, "dragged point skips itself");

        let s_mid = proj.project(mid).expect("mid on screen");
        let h_mid = snap_for_measure(&state, pane, &proj, s_mid + dvec2(2.0, 2.0), &opts, true, None, &[]).unwrap();
        assert_eq!(h_mid.kind, SnapKind::MeasureMidpoint);
        assert!((h_mid.point - mid).length() < 1e-5, "must snap to exact measurement midpoint");

        let s_line = proj.project(on_line).expect("on_line on screen");
        let h_line = snap_for_measure(&state, pane, &proj, s_line + dvec2(0.0, 3.0), &opts, true, None, &[]).unwrap();
        assert_eq!(h_line.kind, SnapKind::MeasureLine);
        assert!((h_line.point - on_line).length() < r * 0.15, "must snap onto measurement segment");

        // 2. Snaps to 3D CAD object features (e.g. a box face center from obj_snap).
        let feats = crate::tools::obj_snap::cached_features(&state.scene, id);
        let top_fc = feats.face_centers.iter().max_by(|a, b| a.pos[2].total_cmp(&b.pos[2])).expect("top face center");
        let fc_world = mm_to_world_v3(top_fc.pos);
        let s_fc = proj.project(fc_world).expect("face center on screen");
        let h_fc = snap_for_measure(&state, pane, &proj, s_fc + dvec2(2.0, 1.0), &opts, true, None, &[]).unwrap();
        assert_eq!(h_fc.kind, SnapKind::FaceCenter, "must snap to CAD FaceCenter feature, got {:?}", h_fc);
        assert!((h_fc.point - fc_world).length() < 1e-4);
    }
}
