
    use super::*;
    use crate::math::det;

    fn square() -> Vec<Point3> {
        vec![
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0),
            Vec3::new(2.0, 2.0, 0.0),
            Vec3::new(0.0, 2.0, 0.0),
        ]
    }

    #[test]
    fn square_area_and_containment() {
        let mut n = Vec3::new(0.0, 0.0, 3.0);
        let mut seq = PointSequence::new(square(), 1e-9, true, Some(&mut n));
        assert_eq!(n, Vec3::Z);
        assert!((seq.area().unwrap() - 4.0).abs() < 1e-12);
        let c =
            |seq: &mut PointSequence, x, y| seq.point_containment(Vec3::new(x, y, 0.0)).unwrap();
        assert_eq!(c(&mut seq, 1.0, 1.0), PointContainment::Inside);
        assert_eq!(c(&mut seq, 3.0, 1.0), PointContainment::Outside);
        assert_eq!(c(&mut seq, 1.0, 0.0), PointContainment::OnBoundary);
        assert_eq!(c(&mut seq, 2.0, 2.0), PointContainment::OnBoundary);
    }

    /// Fuzz regression: the tolerance is an `SmTol3d` upstream, so a negative one
    /// behaves as its magnitude.
    #[test]
    fn negative_tolerance_is_its_magnitude() {
        let p = Vec3::new(1.0, 0.05, 0.0);
        let mut neg = PointSequence::new(square(), -0.1, true, None);
        let mut pos = PointSequence::new(square(), 0.1, true, None);
        assert_eq!(
            neg.point_containment(p).unwrap(),
            PointContainment::OnBoundary
        );
        assert_eq!(
            neg.point_containment(p).unwrap(),
            pos.point_containment(p).unwrap()
        );
    }

    #[test]
    fn open_sequence_is_outside() {
        let mut seq = PointSequence::new(square(), 1e-9, false, None);
        assert_eq!(
            seq.point_containment(Vec3::new(1.0, 1.0, 0.0)).unwrap(),
            PointContainment::Outside
        );
    }

    #[test]
    fn best_fit_normal_and_boxes() {
        let mut set = PointSet3d::new(square(), 1e-9, None);
        let n = set.normal().unwrap();
        assert!((n.z.abs() - 1.0).abs() < 1e-12);
        let bb = set.bbox(None).unwrap();
        assert_eq!(bb.max_at(0), 2.0);
        let pb = set.tight_pbox(None).unwrap();
        assert!(pb.xy_area() <= 4.0 + 1e-9);
    }

    /// A constant 100-point set has that same point as its mean (WR-15).
    #[test]
    fn wr15_default_centroid_includes_every_full_block() {
        let point = Vec3::new(2.0, 4.0, 6.0);
        let mut set = PointSet3d::new(vec![point; 100], 1e-9, None);
        assert_eq!(set.centroid(), point);
    }

    #[test]
    fn empty_set() {
        let mut seq = PointSequence::new(Vec::new(), 1e-9, true, None);
        assert_eq!(seq.centroid(), Vec3::ZERO);
        assert_eq!(seq.normal().unwrap(), Vec3::Z);
        assert_eq!(seq.area().unwrap(), -1.0);
        assert_eq!(
            seq.point_containment(Vec3::ZERO).unwrap(),
            PointContainment::Outside
        );
    }

    #[test]
    fn given_pbox_z_is_unitized_in_place() {
        let mut set = PointSet3d::new(square(), 1e-9, None);
        let mut z = Vec3::new(0.0, 0.0, 5.0);
        let _ = set.tight_pbox(Some(&mut z)).unwrap();
        assert_eq!(z, Vec3::Z);
    }

    /// Constructs symmetric planar pairs about a known centre.
    fn planar_paired_points(half_count: u32, center: Point3) -> Vec<Point3> {
        let mut pts = Vec::with_capacity((half_count * 2) as usize);
        for i in 0..half_count {
            let t = f64::from(i) + 1.0;
            let delta = if i % 2 == 0 {
                Vec3::new(t, 0.0, 0.0)
            } else {
                Vec3::new(0.0, t, 0.0)
            };
            pts.push(center + delta);
        }
        for i in 0..half_count {
            let t = f64::from(i) + 1.0;
            let delta = if i % 2 == 0 {
                Vec3::new(t, 0.0, 0.0)
            } else {
                Vec3::new(0.0, t, 0.0)
            };
            pts.push(center - delta);
        }
        pts
    }

    /// Empty and partial blocks preserve their closed-form means and cache state.
    #[test]
    fn wr15_empty_and_non_multiple_block_sizes() {
        let mut empty = PointSet3d::new(Vec::new(), 1e-9, None);
        assert_eq!(empty.centroid(), Vec3::ZERO);
        assert!(empty.cache.has(Cache::CENTROID));
        for (count, expected) in [
            (49_u32, Vec3::new(24.0, 43.0, 3.5)),
            (51, Vec3::new(25.0, 45.0, 3.5)),
        ] {
            let pts = (0..count)
                .map(|i| Vec3::new(f64::from(i), 2.0 * f64::from(i) - 5.0, 3.5))
                .collect();
            let mut set = PointSet3d::new(pts, 1e-9, None);
            let first = set.centroid();
            assert!((first - expected).length() < 1e-12);
            assert!(set.cache.has(Cache::CENTROID));
            assert_eq!(set.centroid(), first);
            set.clear_cache();
            assert!(!set.cache.has(Cache::CENTROID));
            assert_eq!(set.centroid(), first);
        }
    }

    /// Full blocks and inherited sequence queries use analytic arithmetic means.
    #[test]
    fn wr15_multiples_of_50_points_50_100_150() {
        for count in [50_u32, 100, 150] {
            let pts: Vec<_> = (1..=count)
                .map(|i| Vec3::new(f64::from(i), -2.0 * f64::from(i), 4.0))
                .collect();
            let mean = (f64::from(count) + 1.0) / 2.0;
            let expected = Vec3::new(mean, -2.0 * mean, 4.0);
            let mut set = PointSet3d::new(pts.clone(), 1e-9, None);
            assert!((set.centroid() - expected).length() < 1e-12);
            assert!(set.cache.has(Cache::CENTROID));
            let mut seq = PointSequence::new(pts, 1e-9, true, None);
            assert!((seq.centroid() - expected).length() < 1e-12);
            assert!(seq.cache.has(Cache::CENTROID));
        }
    }

    /// Normal and box queries preserve the known centre on symmetric planar inputs.
    #[test]
    fn wr15_call_order_before_and_after_normal_and_bbox() {
        let center = Vec3::new(7.0, -2.0, 1.5);
        for half_count in [25, 50] {
            let pts = planar_paired_points(half_count, center);
            for given in [false, true] {
                for bbox_first in [false, true] {
                    let mut normal = Vec3::Z;
                    let mut set = PointSet3d::new(pts.clone(), 1e-9, given.then_some(&mut normal));
                    if !bbox_first {
                        assert!((set.centroid() - center).length() < 1e-12);
                    }
                    let n = set.normal().unwrap();
                    assert!((n.z.abs() - 1.0).abs() < 1e-12);
                    set.bbox(None).unwrap();
                    assert!((set.centroid() - center).length() < 1e-12);
                    set.clear_cache();
                    assert!((set.centroid() - center).length() < 1e-12);
                }
                let mut normal = Vec3::Z;
                let mut set = PointSet3d::new(pts.clone(), 1e-9, given.then_some(&mut normal));
                set.bbox(None).unwrap();
                assert!((set.centroid() - center).length() < 1e-12);
            }
        }
    }

    /// Non-finite coordinates continue through the existing IEEE arithmetic path.
    #[test]
    fn wr15_nonfinite_coordinates_follow_existing_arithmetic() {
        let mut set = PointSet3d::new(vec![Vec3::new(f64::INFINITY, 2.0, 4.0)], 1e-9, None);
        let c = set.centroid();
        assert_eq!(c.x, f64::INFINITY);
        assert_eq!(c.y, 2.0);
        assert_eq!(c.z, 4.0);
    }

    /// WR-10: axis-aligned collinear points are Linear (pinned v1.0.1: Planar), with
    /// `x_axis` along the line and a degenerate tight box.
    #[test]
    fn wr10_point_set_collinear_axes() {
        let pts_x = vec![
            Vec3::new(-3.0, 0.0, 0.0),
            Vec3::new(0.0, 0.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
        ];

        let mut set = PointSet3d::new(pts_x.clone(), 1e-6, None);
        let n = set.normal().unwrap();
        assert_eq!(set.point_set_type, PointSetType::Linear);
        assert!(set.x_axis.dot(Vec3::X).abs() > 1.0 - 1e-12);
        assert!(set.y_axis.dot(Vec3::X).abs() < 1e-12);
        assert!(n.dot(Vec3::X).abs() < 1e-12);
        assert!((set.x_axis.cross(set.y_axis) - n).length() < 1e-12);
        assert!(set.max_dev <= 1e-15);

        let bb = set.bbox(None).unwrap();
        assert_eq!(bb.min_at(0), -3.0);
        assert_eq!(bb.max_at(0), 3.0);
        assert_eq!(bb.min_at(1), 0.0);
        assert_eq!(bb.max_at(1), 0.0);
        assert_eq!(bb.min_at(2), 0.0);
        assert_eq!(bb.max_at(2), 0.0);

        let pb = set.tight_pbox(None).unwrap();
        assert!(pb.xy_area() <= 1e-24);

        // A user-given normal is kept and the set stays Planar.
        let mut user_n = Vec3::new(0.0, 0.0, 4.0);
        let mut set_given = PointSet3d::new(pts_x.clone(), 1e-6, Some(&mut user_n));
        assert_eq!(set_given.normal().unwrap(), Vec3::Z);
        assert_eq!(set_given.point_set_type, PointSetType::Planar);

        let mut seq = PointSequence::new(pts_x, 1e-6, true, None);
        assert!(seq.area().unwrap().abs() <= 1e-15);
        assert_eq!(seq.point_set_type, PointSetType::Linear);
        assert_eq!(
            seq.point_containment(Vec3::new(1.0, 0.0, 0.0)).unwrap(),
            PointContainment::OnBoundary
        );
        assert_eq!(
            seq.point_containment(Vec3::new(1.0, 1.0, 0.0)).unwrap(),
            PointContainment::Outside
        );
    }

    /// WR-10 tight boxes (golden `geom.point_set` `gen0034`): six collinear points
    /// along an oblique line, classified Linear, boxed about an explicit `+z`. Only
    /// the 15-degree rotation search ran for Linear sets, leaving a 12.7 area box
    /// (pinned v1.0.1 misclassified the set as Planar and its hull-edge alignment
    /// found the line, area ~1e-13). The alignment now runs for Linear sets too: the
    /// box lies along the line's projection and still holds every point.
    #[test]
    fn wr10_linear_set_tight_box_aligns_with_the_line() {
        let pts = vec![
            Vec3::new(21.80485446950501, 2.127459047116308, -16.137096725968778),
            Vec3::new(7.345372386578687, -0.9303172661055201, -20.022576112649997),
            Vec3::new(12.803349297106683, 0.22389229820735135, -18.5559359759414),
            Vec3::new(6.7065268606288875, -1.065415238899695, -20.19424347307935),
            Vec3::new(7.529993876510043, -0.8912749812168781, -19.972965553340014),
            Vec3::new(14.860701819016317, 0.6589648529063028, -18.003094541568345),
        ];
        let mut seq = PointSequence::new(pts.clone(), 1e-6, true, None);
        seq.normal().unwrap();
        assert_eq!(seq.point_set_type, PointSetType::Linear);
        let mut z = Vec3::Z;
        let pb = seq.tight_pbox(Some(&mut z)).unwrap();
        // The line's projection onto z = 0 is 15.4 long; its box has no width.
        let along = Vec3::new(pts[0].x - pts[3].x, pts[0].y - pts[3].y, 0.0);
        assert!(pb.basis()[0].cross(along).length() < 1e-9 * along.length());
        assert!(pb.xy_area() < 1e-9, "area {}", pb.xy_area());
        for &p in &pts {
            assert!(pb.contains_point(p, 1e-9));
        }
    }

    /// Builds a 6-point convex footprint in the `(nx, ny)` frame rotated by `theta = 0.08`
    /// rad with a `chamfer_ang` upper-right chamfer, lifted along `nz` by `ws`.
    fn wr14_tilted_hull_points(
        nx: Vec3,
        ny: Vec3,
        nz: Vec3,
        chamfer_ang: f64,
        ws: [f64; 6],
    ) -> Vec<Point3> {
        let theta = 0.08_f64;
        let (c, s) = (det::cos(theta), det::sin(theta));
        let rot2 = |u: f64, v: f64| (u * c - v * s, u * s + v * c);
        let d = rot2(-10.0, 1.0); // beg0 (min x)
        let b = rot2(10.0, -1.0); // end0 (max x)
        let a = rot2(-10.0, -1.0); // beg1 (min y)
        let top = (5.0, 2.0); // end1 (max y)
        let p4 = rot2(0.0, -1.0); // on long bottom edge A -> B (+0.08 rad from beg1)
        let p5 = (5.0 + det::cos(chamfer_ang), 2.0 - det::sin(chamfer_ang)); // chamfer from end1
        let coords_2d = [d, b, a, top, p4, p5];
        coords_2d
            .into_iter()
            .zip(ws)
            .map(|((u, v), w)| nx * u + ny * v + nz * w)
            .collect()
    }

    /// WR-14: the tight box measures hull-chord angles between points projected onto
    /// the box plane (upstream discards the projections). Planar sets at any elevation
    /// select the `+0.08` rad hull edge. For points up to 4e5 off the plane, the
    /// unprojected chords tie the `+0.08` rad edge with the `-0.08` rad chamfer and
    /// roundoff picks the chamfer, whose rotated box is rejected (area > 75); the
    /// projected chords select the long edge, a box about 30% smaller.
    #[test]
    fn wr14_tight_box_on_projected_points() {
        // Planar set in `z = 0` with `normal = None` (best-fit plane).
        let pts_xy0 = wr14_tilted_hull_points(Vec3::X, Vec3::Y, Vec3::Z, 0.06, [0.0; 6]);
        let mut set_xy0 = PointSet3d::new(pts_xy0.clone(), 1e-9, None);
        let pb_xy0 = set_xy0.tight_pbox(None).unwrap();
        for &p in &pts_xy0 {
            assert!(pb_xy0.contains_point(p, 1e-12));
        }

        // The same footprint at `z = 3.5` with an explicit `+Z` normal gives the same
        // rotation.
        let pts_elev = wr14_tilted_hull_points(Vec3::X, Vec3::Y, Vec3::Z, 0.06, [3.5; 6]);
        let mut z = Vec3::new(0.0, 0.0, 2.0);
        let mut set_elev = PointSet3d::new(pts_elev.clone(), 1e-9, Some(&mut z));
        let pb_elev = set_elev.tight_pbox(None).unwrap();
        assert!((pb_elev.xy_area() - pb_xy0.xy_area()).abs() < 1e-11);
        for &p in &pts_elev {
            assert!(pb_elev.contains_point(p, 1e-12));
        }

        // Oblique planar set (`w = 7.5` along `nz` for `n0 = (1, 2, 3)`): the box turns
        // onto the `+0.08` rad hull edge.
        let n0 = Vec3::new(1.0, 2.0, 3.0);
        let [nz, nx, ny] = n0.make_unit_ortho_vectors(None).unwrap();
        let pts_obl = wr14_tilted_hull_points(nx, ny, nz, 0.06, [7.5; 6]);
        let mut n_obl = n0;
        let mut set_obl = PointSet3d::new(pts_obl.clone(), 1e-9, Some(&mut n_obl));
        let pb_obl = set_obl.tight_pbox(None).unwrap();
        let rot = nx.angle_between(pb_obl.basis()[0]).unwrap();
        assert!((rot - 0.08).abs() < 1e-10);
        assert!((pb_obl.xy_area() - pb_xy0.xy_area()).abs() < 1e-11);
        for &p in &pts_obl {
            assert!(pb_obl.contains_point(p, 1e-9));
        }

        // Points far off the box plane: the long hull edge is selected.
        let ws = [2.0e5, -2.0e5, -3.0e5, 4.0e5, 3.0e5, -4.0e5];
        let pts_far = wr14_tilted_hull_points(nx, ny, nz, 0.08, ws);
        let mut n_far = n0;
        let mut set_far = PointSet3d::new(pts_far.clone(), 1e-9, Some(&mut n_far));
        let pb_far = set_far.tight_pbox(None).unwrap();
        let rot_far = nx.angle_between(pb_far.basis()[0]).unwrap();
        assert!((rot_far - 0.08).abs() < 1e-10, "rotation {rot_far}");
        assert!(pb_far.xy_area() < 53.0, "area {}", pb_far.xy_area());
        assert!(pb_far.volume() < 4.2e7, "volume {}", pb_far.volume());
        let mut z_far = n0;
        let pb_far_z = set_far.tight_pbox(Some(&mut z_far)).unwrap();
        assert!(pb_far_z.xy_area() < 53.0, "area {}", pb_far_z.xy_area());
        for &p in &pts_far {
            assert!(pb_far.contains_point(p, 1e-7));
            assert!(pb_far_z.contains_point(p, 1e-7));
        }
    }

    /// solidcraft#33608: `PointSet3d` classifies a 5x5 grid with a single outlier on the
    /// negative-normal side as Scattered with exact deviation `25/26`.
    #[test]
    fn issue_33608_point_set_sees_negative_side_outlier() {
        let mut pts = Vec::with_capacity(26);
        for i in 0..5 {
            for j in 0..5 {
                pts.push(Point3::new(f64::from(i), f64::from(j), 0.0));
            }
        }
        pts.push(Point3::new(2.0, 2.0, -1.0));
        let mut set = PointSet3d::new(pts, 0.5, None);
        let _ = set.normal().unwrap();
        assert_eq!(set.point_set_type, PointSetType::Scattered);
        assert!((set.max_dev - 25.0 / 26.0).abs() < 1e-12);
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
