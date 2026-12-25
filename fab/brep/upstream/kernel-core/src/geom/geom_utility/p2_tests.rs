
    use super::*;

    fn v(x: f64, y: f64, z: f64) -> Vec3 {
        Vec3::new(x, y, z)
    }

    #[test]
    fn mult_4x4_identity_and_product() {
        let id = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        let a = [
            [1.0, 2.0, 3.0, 4.0],
            [5.0, 6.0, 7.0, 8.0],
            [9.0, 10.0, 11.0, 12.0],
            [13.0, 14.0, 15.0, 16.0],
        ];
        assert_eq!(mult_4x4(&a, &id), a);
        assert_eq!(mult_4x4(&id, &a), a);
        let sq = mult_4x4(&a, &a);
        assert_eq!(sq[0], [90.0, 100.0, 110.0, 120.0]);
        assert_eq!(sq[3], [426.0, 484.0, 542.0, 600.0]);
    }

    #[test]
    fn minor_skips_row_and_column() {
        let a = [
            [1.0, 2.0, 3.0, 4.0],
            [5.0, 6.0, 7.0, 8.0],
            [9.0, 10.0, 11.0, 12.0],
            [13.0, 14.0, 15.0, 16.0],
        ];
        assert_eq!(
            minor_3x3(&a, 1, 0),
            [[2.0, 3.0, 4.0], [10.0, 11.0, 12.0], [14.0, 15.0, 16.0]]
        );
        assert_eq!(
            minor_3x3(&a, 3, 2),
            [[1.0, 2.0, 4.0], [5.0, 6.0, 8.0], [9.0, 10.0, 12.0]]
        );
    }

    #[test]
    fn frenet_low_orders() {
        let vals = [v(1.0, 2.0, 3.0), v(2.0, 0.0, 0.0), v(0.0, 4.0, 0.0)];
        assert_eq!(frenet_from_derivatives(&vals, 0).unwrap(), vec![vals[0]]);
        assert_eq!(
            frenet_from_derivatives(&vals, 1).unwrap(),
            vec![vals[0], vals[1]]
        );
        let f = frenet_from_derivatives(&vals, 2).unwrap();
        // ((2,0,0) x (0,4,0)) x (2,0,0) / 16 = (0,16,0)/16
        assert_eq!(f[2], v(0.0, 1.0, 0.0));
        assert!(frenet_from_derivatives(&vals, 3).is_err());
        assert!(frenet_from_derivatives(&vals, 4).is_err());
        let flat = [Vec3::ZERO, Vec3::ZERO, v(1.0, 0.0, 0.0)];
        assert!(matches!(
            frenet_from_derivatives(&flat, 2),
            Err(e) if e.upstream_status() == Some(1001)
        ));
    }

    #[test]
    fn frenet_torsion() {
        // straight curve: zero second derivative -> SM_ERR
        let vals = [Vec3::ZERO, v(1.0, 0.0, 0.0), Vec3::ZERO, v(0.0, 0.0, 1.0)];
        assert!(matches!(
            frenet_from_derivatives(&vals, 3),
            Err(e) if e.upstream_status() == Some(1001)
        ));
        let vals = [
            Vec3::ZERO,
            v(1.0, 0.0, 0.0),
            v(0.0, 1.0, 0.0),
            v(0.0, 0.0, 1.0),
        ];
        let f = frenet_from_derivatives(&vals, 3).unwrap();
        assert_eq!(f.len(), 4);
    }

    #[test]
    fn continuity_levels() {
        let p = v(1.0, 1.0, 0.0);
        let t = v(1.0, 0.0, 0.0);
        let k = v(0.0, 2.0, 0.0);
        let ev = |position, first, second, third| CurveEval {
            position,
            first,
            second,
            third,
        };
        let e1 = ev(p, t, k, None);
        let c = |p2, t2, k2| evaluate_curve_continuity(&e1, &ev(p2, t2, k2, None), 1.0);
        assert_eq!(
            c(v(2.0, 1.0, 0.0), t, k).unwrap(),
            ContinuityType::Discontinuous
        );
        assert_eq!(c(p, Vec3::ZERO, k).unwrap(), ContinuityType::C0);
        assert_eq!(c(p, v(0.0, 1.0, 0.0), k).unwrap(), ContinuityType::C0);
        assert_eq!(c(p, t * 2.0, k * 3.0).unwrap(), ContinuityType::G1);
        // twice the speed: the same curvature needs four times the second derivative
        assert_eq!(c(p, t * 2.0, k).unwrap(), ContinuityType::G1);
        assert_eq!(c(p, t * 2.0, k * 4.0).unwrap(), ContinuityType::G1G2);
        // the same curvature with a tangential part: C1G2; the mirrored normal: C1
        assert_eq!(c(p, t, k + t).unwrap(), ContinuityType::C1G2);
        assert_eq!(c(p, t, v(0.0, -2.0, 0.0)).unwrap(), ContinuityType::C1);
        assert_eq!(c(p, t, k).unwrap(), ContinuityType::C1C2);
        let third = Some(v(0.0, 0.0, 1.0));
        assert!(evaluate_curve_continuity(&ev(p, t, k, third), &ev(p, t, k, third), 1.0).is_ok());
    }

    #[test]
    fn two_planes_parallel_and_invalid() {
        let z = v(0.0, 0.0, 1.0);
        assert_eq!(
            intersect_two_planes(Point3::ZERO, z, v(5.0, 0.0, 0.0), z).unwrap(),
            PlanesIntersection::Parallel { coincident: true }
        );
        assert_eq!(
            intersect_two_planes(Point3::ZERO, z, v(0.0, 0.0, 1.0), -z).unwrap(),
            PlanesIntersection::Parallel { coincident: false }
        );
        assert!(matches!(
            intersect_two_planes(Point3::ZERO, z * 2.0, Point3::ZERO, z),
            Err(SolidError::InvalidInput { .. })
        ));
        assert!(matches!(
            intersect_two_planes(Point3::ZERO, z, Point3::ZERO, v(1.0, 0.0, 0.0)).unwrap(),
            PlanesIntersection::Line { .. }
        ));
    }

    /// solidcraft#33607: antiparallel planes separated in the negative normal direction have equal
    /// negative signed distances `(p2 - p1)·v1 == (p1 - p2)·v2 < 0` and must be classified as
    /// parallel non-coincident, not coincident.
    #[test]
    fn issue_33607_antiparallel_separated_planes_are_not_coincident() {
        let z = v(0.0, 0.0, 1.0);
        // Exact #33607 input: z = 0 (+z) vs z = -5 (-z), and reversed order.
        assert_eq!(
            intersect_two_planes(Point3::ZERO, z, v(0.0, 0.0, -5.0), -z).unwrap(),
            PlanesIntersection::Parallel { coincident: false }
        );
        assert_eq!(
            intersect_two_planes(v(0.0, 0.0, -5.0), -z, Point3::ZERO, z).unwrap(),
            PlanesIntersection::Parallel { coincident: false }
        );
        // Facing inward (z = +5, -z) and parallel on both sides.
        assert_eq!(
            intersect_two_planes(Point3::ZERO, z, v(0.0, 0.0, 5.0), -z).unwrap(),
            PlanesIntersection::Parallel { coincident: false }
        );
        assert_eq!(
            intersect_two_planes(Point3::ZERO, z, v(0.0, 0.0, -5.0), z).unwrap(),
            PlanesIntersection::Parallel { coincident: false }
        );
        assert_eq!(
            intersect_two_planes(Point3::ZERO, z, v(0.0, 0.0, 5.0), z).unwrap(),
            PlanesIntersection::Parallel { coincident: false }
        );
        // Antiparallel but genuinely coincident (shifted laterally in-plane).
        assert_eq!(
            intersect_two_planes(Point3::ZERO, z, v(5.0, -3.0, 0.0), -z).unwrap(),
            PlanesIntersection::Parallel { coincident: true }
        );
        // Tilted unit normal (1, 2, 2)/3 at negative and positive offset and in-plane shift.
        let n = v(1.0 / 3.0, 2.0 / 3.0, 2.0 / 3.0);
        let in_plane = v(2.0, -1.0, 0.0);
        let origin = v(10.0, -20.0, 30.0);
        assert_eq!(
            intersect_two_planes(origin, n, origin - n * 5.0, -n).unwrap(),
            PlanesIntersection::Parallel { coincident: false }
        );
        assert_eq!(
            intersect_two_planes(origin, n, origin + n * 5.0, -n).unwrap(),
            PlanesIntersection::Parallel { coincident: false }
        );
        assert_eq!(
            intersect_two_planes(origin, n, origin + in_plane, -n).unwrap(),
            PlanesIntersection::Parallel { coincident: true }
        );
        // Caller check: circle on z = 0 (+z) against antiparallel plane at z = -5 (-z) has no hit.
        assert_eq!(
            circle_plane_intersect(1e-6, 1.0, Point3::ZERO, z, v(0.0, 0.0, -5.0), -z).unwrap(),
            CurveIntersection::Points(Vec::new())
        );
        assert_eq!(
            sphere_circle_sphere_circle_intersect(
                Point3::ZERO,
                5.0,
                v(0.0, 0.0, 3.0),
                z,
                v(0.0, 0.0, -3.0),
                -z,
                1e-6
            )
            .unwrap(),
            CurveIntersection::Points(Vec::new())
        );
    }

    #[test]
    fn sphere_circles_parallel() {
        let z = v(0.0, 0.0, 1.0);
        let r = sphere_circle_sphere_circle_intersect(
            Point3::ZERO,
            2.0,
            v(0.0, 0.0, 1.0),
            z,
            v(0.0, 0.0, 1.0),
            z,
            1e-6,
        );
        assert_eq!(r.unwrap(), CurveIntersection::Coincident);
        let r = sphere_circle_sphere_circle_intersect(
            Point3::ZERO,
            2.0,
            v(0.0, 0.0, 1.0),
            z,
            v(0.0, 0.0, -1.0),
            z,
            1e-6,
        );
        assert_eq!(r.unwrap(), CurveIntersection::Points(Vec::new()));
    }

    #[test]
    fn calls_into_p1() {
        let p = Point3::ZERO;
        let x = v(1.0, 0.0, 0.0);
        let y = v(0.0, 1.0, 0.0);
        assert_eq!(triangle_point_distance(p, x, y, p).unwrap().distance, 0.0);
        assert_eq!(
            segment_segment_intersect(p, x, p, y, 1e-6).unwrap(),
            vec![p]
        );
        let fit = best_fit_plane_to_points(&[p, x, y, v(1.0, 1.0, 0.0)], 1e-6).unwrap();
        assert_eq!(fit.set_type, PointSetType::Planar);
        let zero = mult_4x4(&[[1.0; 4]; 4], &[[0.0; 4]; 4]);
        assert!(inverse_4x4(&zero).is_err());
    }

    /// tangency-labs/solidcore#933, #838 (WR-380): G2 compares the Frenet curvatures and
    /// the two normals. Upstream's test (the first normal against itself, the raw
    /// second-derivative lengths) gave `C1G2` across the flip and `G1` for the faster
    /// circle.
    #[test]
    fn issue_933_geometric_g2_continuity() {
        let ev = |first, second| CurveEval {
            position: v(1.0, 1.0, 0.0),
            first,
            second,
            third: None,
        };
        let c = |a: &CurveEval, b: &CurveEval| evaluate_curve_continuity(a, b, 1.0).unwrap();

        // #933: equal tangents and curvatures, opposite normals: not G2
        let up = ev(v(1.0, 0.0, 0.0), v(0.0, 1.0, 0.0));
        let down = ev(v(1.0, 0.0, 0.0), v(0.0, -1.0, 0.0));
        assert_eq!(c(&up, &down), ContinuityType::C1);

        // #838: the same circle of radius 1 at twice the parameter speed (|P''| = 4):
        // geometrically G2
        let fast = ev(v(2.0, 0.0, 0.0), v(0.0, 4.0, 0.0));
        assert_eq!(c(&up, &fast), ContinuityType::G1G2);

        // the same curve: C2
        assert_eq!(c(&up, &up), ContinuityType::C1C2);

        // a straight join whose second derivatives are rounding noise (1e-9, opposite
        // sides): both curvatures are zero at the gap tolerance, so they have no normal
        // to compare, and the join is C2 (`nurbs.b_spline_curve_p1` curve0's knots)
        let noise_up = ev(v(1.0, 0.0, 0.0), v(0.0, 1e-9, 0.0));
        let noise_down = ev(v(1.0, 0.0, 0.0), v(0.0, -1e-9, 0.0));
        assert_eq!(c(&noise_up, &noise_down), ContinuityType::C1C2);
        // the same at twice the speed on one side (G1): curvatures 1e-9 and 2.5e-10
        let noise_fast = ev(v(2.0, 0.0, 0.0), v(0.0, -1e-9, 0.0));
        assert_eq!(c(&noise_up, &noise_fast), ContinuityType::G1G2);

        // one curvature within the gap (9e-8), the other above it (1.8e-7), opposite:
        // the vectors are 2.7e-7 apart, over the gap, so the join is not G2
        let small = ev(v(1.0, 0.0, 0.0), v(0.0, 9e-8, 0.0));
        let small_flip = ev(v(2.0, 0.0, 0.0), v(0.0, -7.2e-7, 0.0));
        assert_eq!(c(&small, &small_flip), ContinuityType::G1);

        // a slow parameter does not hide a flip: speed 1e-3, second derivatives
        // ±4e-7 (within the C2 gap) are curvatures 0.4 with mirrored normals
        let slow_up = ev(v(1e-3, 0.0, 0.0), v(0.0, 4e-7, 0.0));
        let slow_down = ev(v(1e-3, 0.0, 0.0), v(0.0, -4e-7, 0.0));
        assert_eq!(c(&slow_up, &slow_down), ContinuityType::C1);

        // the curvature gap decides G2 before the C2 gap: equal second derivatives,
        // mostly tangential (|P''| 600), and first derivatives 1e-7 apart move the
        // curvatures (9) by 1.8e-6, over the curvature gap (`geom.geom_utility_p2`
        // gen0721)
        let a = ev(v(1.0, 0.0, 0.0), v(600.0, 9.0, 0.0));
        let b = ev(v(1.0 + 1e-7, 0.0, 0.0), v(600.0, 9.0, 0.0));
        assert_eq!(c(&a, &b), ContinuityType::C1);

        // a curvature of length 1e200, whose square is past f64::MAX: an infinite length
        // would make the gap tolerance infinite, and `inf <= inf` would accept any pair:
        // opposite normals, and a unit curvature against the long one, are not G2
        let huge_up = ev(v(1.0, 0.0, 0.0), v(0.0, 1e200, 0.0));
        let huge_down = ev(v(1.0, 0.0, 0.0), v(0.0, -1e200, 0.0));
        assert_eq!(c(&huge_up, &huge_down), ContinuityType::C1);
        assert_eq!(c(&up, &huge_up), ContinuityType::C1);
        assert_eq!(c(&huge_up, &up), ContinuityType::C1);
        // the same overflowing curvature on both sides is the same curve: C2
        assert_eq!(c(&huge_up, &huge_up), ContinuityType::C1C2);

        // |P'|^4 overflows in the Frenet curvature (|P'| 2e77) while the true curvatures
        // are 0.0625 with opposite normals: not G2 (both read as 0 when the denominator
        // overflows)
        let fast_up = ev(v(2e77, 0.0, 0.0), v(0.0, 2.5e153, 0.0));
        let fast_down = ev(v(2e77, 0.0, 0.0), v(0.0, -2.5e153, 0.0));
        assert_eq!(c(&fast_up, &fast_down), ContinuityType::C1);

        // a short tangent (|P'| 2e-6) with P'' near f64::MAX whose products cancel: the
        // curvature (0, 0, 1 / (2 a^2)) is finite, so the same evaluation on both sides is
        // C2 (scaling P' up alone would overflow the cross product to NaN)
        let a = 1.5 * det::powi(2f64, -20);
        let big = 1.5 * det::powi(2f64, 1023);
        let cancel = ev(v(a, a, 0.0), v(big, big, 1.0));
        assert_eq!(c(&cancel, &cancel), ContinuityType::C1C2);

        // perpendicular tangents whose squared lengths overflow (|P'| 1e160): not G1
        // (both unit tangents read as zero when the length overflows)
        let along_x = ev(v(1e160, 0.0, 0.0), Vec3::ZERO);
        let along_y = ev(v(0.0, 1e160, 0.0), Vec3::ZERO);
        assert_eq!(c(&along_x, &along_y), ContinuityType::C0);

        // G3: second derivatives (±1e200, 1, 0) along equal unit tangents are G2 (the
        // same curvature 1) but not G3 by the Taylor test, whose gap is about 6e200; the
        // overflowing gap must not pass as G3
        let ev3 = |second| CurveEval {
            position: v(1.0, 1.0, 0.0),
            first: v(1.0, 0.0, 0.0),
            second,
            third: Some(Vec3::ZERO),
        };
        let g3_ahead = ev3(v(1e200, 1.0, 0.0));
        let g3_behind = ev3(v(-1e200, 1.0, 0.0));
        assert_eq!(c(&g3_ahead, &g3_behind), ContinuityType::C1G2);
    }

    /// The power-of-two scale at the ends of the `f64` range, and lengths of a 3-4-5
    /// vector from the smallest normal to the largest finite exponent.
    #[test]
    fn scaled_length_is_exact_and_does_not_overflow() {
        assert_eq!(pow2_unit_scale(1.0), 1.0);
        assert_eq!(pow2_unit_scale(1.5), 1.0);
        assert_eq!(pow2_unit_scale(-3.0), 0.5);
        assert_eq!(pow2_unit_scale(0.0), det::powi(2f64, 1023));
        assert_eq!(
            pow2_unit_scale(f64::MIN_POSITIVE / 4.0),
            det::powi(2f64, 1023)
        );
        assert_eq!(pow2_unit_scale(f64::MAX), f64::MIN_POSITIVE);
        assert_eq!(pow2_unit_scale(f64::INFINITY), f64::MIN_POSITIVE);
        assert_eq!(pow2_unit_scale(f64::NAN), f64::MIN_POSITIVE);

        // where the plain length is finite and normal, the same bits
        for (x, y, z) in [(3.0, 4.0, 0.0), (0.1, 0.2, 0.3), (1e150, -2e149, 7e148)] {
            let a = v(x, y, z);
            assert_eq!(scaled_length(a).to_bits(), a.length().to_bits());
        }
        // 3-4-5 at 2^e for e from -1020 to 1020: exactly 5 * 2^e
        for e in (-1020..=1020).step_by(17) {
            let p = det::powi(2f64, e);
            assert_eq!(scaled_length(v(3.0 * p, 4.0 * p, 0.0)), 5.0 * p);
        }
        // 2^e in four factors: exact across the whole range, overflow only past it
        let one = v(1.0, 0.0, 0.0);
        assert_eq!(times_pow2(one, 3068).x, f64::INFINITY);
        assert_eq!(
            times_pow2(v(det::powi(2f64, -1022), 0.0, 0.0), 2045).x,
            det::powi(2f64, 1023)
        );
        assert_eq!(
            times_pow2(v(det::powi(2f64, 1023), 0.0, 0.0), -2045).x,
            det::powi(2f64, -1022)
        );
        assert_eq!(times_pow2(one, -5).x, 1.0 / 32.0);
        assert_eq!(times_pow2(one, 0).x, 1.0);
        assert_eq!(scaled_length(Vec3::ZERO), 0.0);
        assert_eq!(scaled_length(v(f64::MAX, f64::MAX, 0.0)), f64::INFINITY);
        assert!(scaled_length(v(f64::NAN, 1.0, 0.0)).is_nan());
    }

    /// WR-10: an oblique collinear set is Linear with the line tangent (pinned v1.0.1:
    /// Planar); planar and scattered sets keep their class.
    #[test]
    fn wr10_plane_fit_collinear_planar_and_scattered() {
        // Oblique collinear set along (3, -2, 1).
        let dir = v(3.0, -2.0, 1.0);
        let unit_dir = dir.unitize().unwrap();
        let col = [-3.0, -1.0, 0.5, 3.5].map(|t| v(-1.0, 2.0, 0.5) + t * dir);

        let fit_col = best_fit_plane_to_points(&col, 1e-6).unwrap();
        assert_eq!(fit_col.set_type, PointSetType::Linear);
        assert!(fit_col.normal.dot(unit_dir).abs() > 1.0 - 1e-12);
        assert!(fit_col.max_plane_gap < 1e-14);

        // Tilted planar set on 2x - y + 2z = 6.
        let n_unit = v(2.0 / 3.0, -1.0 / 3.0, 2.0 / 3.0);
        let u1 = v(2.0 / 3.0, 2.0 / 3.0, -1.0 / 3.0);
        let u2 = n_unit.cross(u1);
        let c0 = v(1.0, 0.0, 2.0);
        let planar = [
            c0 - 3.0 * u1 - 1.0 * u2,
            c0 + 3.0 * u1 - 1.0 * u2,
            c0 + 3.0 * u1 + 1.0 * u2,
            c0 - 3.0 * u1 + 1.0 * u2,
        ];
        let p_fit = best_fit_plane_to_points(&planar, 1e-6).unwrap();
        assert_eq!(p_fit.set_type, PointSetType::Planar);
        assert!(p_fit.normal.dot(n_unit).abs() > 1.0 - 1e-12);
        assert!(p_fit.max_plane_gap < 1e-13);

        // Non-coplanar 3D tetrahedron stays Scattered.
        let tetra = [
            v(0.0, 0.0, 0.0),
            v(4.0, 0.0, 0.0),
            v(0.0, 3.0, 0.0),
            v(0.0, 0.0, 2.0),
        ];
        let s_fit = best_fit_plane_to_points(&tetra, 1e-6).unwrap();
        assert_eq!(s_fit.set_type, PointSetType::Scattered);
        assert!(s_fit.max_plane_gap > 0.1);
    }

    /// solidcraft#33608: `best_fit_plane_to_points` must take absolute signed distance from the
    /// fitted plane so outliers on the negative-normal side are not ignored.
    ///
    /// On a symmetric 5x5 grid `{(i, j, 0) : 0 <= i, j < 5}` plus one bump at `(2, 2, ±1)`,
    /// symmetry about `(2, 2)` makes the scatter matrix diagonal with smallest-eigenvalue
    /// eigenvector `±z` and centroid `(2, 2, ±1/26)`, so the exact largest orthogonal distance
    /// is `|±1 - (±1/26)| = 25/26 = 0.9615384615384616`.
    #[test]
    fn issue_33608_best_fit_plane_counts_points_below_plane() {
        let mut grid = Vec::with_capacity(26);
        for i in 0..5 {
            for j in 0..5 {
                grid.push(v(f64::from(i), f64::from(j), 0.0));
            }
        }
        let want_gap = 25.0 / 26.0;
        for bump_z in [-1.0_f64, 1.0] {
            let mut pts = grid.clone();
            pts.push(v(2.0, 2.0, bump_z));

            let fit = best_fit_plane_to_points(&pts, 0.5).unwrap();
            assert_eq!(fit.set_type, PointSetType::Scattered, "bump_z={bump_z}");
            assert!(
                (fit.max_plane_gap - want_gap).abs() < 1e-12,
                "bump_z={bump_z}: got {}, expected {want_gap}",
                fit.max_plane_gap
            );

            // Above the exact gap (tol = 1.0 > 25/26), both sides classify as Planar with the
            // same exact gap.
            let loose = best_fit_plane_to_points(&pts, 1.0).unwrap();
            assert_eq!(
                loose.set_type,
                PointSetType::Planar,
                "loose bump_z={bump_z}"
            );
            assert!(
                (loose.max_plane_gap - want_gap).abs() < 1e-12,
                "loose bump_z={bump_z}: got {}, expected {want_gap}",
                loose.max_plane_gap
            );
        }

        // Tilted frame: 5x5 grid in plane with normal (2, -1, 2)/3 plus bump along ±n.
        let n = v(2.0 / 3.0, -1.0 / 3.0, 2.0 / 3.0);
        let u1 = v(2.0 / 3.0, 2.0 / 3.0, -1.0 / 3.0);
        let u2 = n.cross(u1);
        let origin = v(10.0, -5.0, 3.0);
        for sign in [-1.0_f64, 1.0] {
            let mut pts = Vec::with_capacity(26);
            for i in -2..=2 {
                for j in -2..=2 {
                    pts.push(origin + f64::from(i) * u1 + f64::from(j) * u2);
                }
            }
            pts.push(origin + sign * n);
            let fit = best_fit_plane_to_points(&pts, 0.5).unwrap();
            assert_eq!(fit.set_type, PointSetType::Scattered, "tilted sign={sign}");
            assert!(
                (fit.max_plane_gap - want_gap).abs() < 1e-12,
                "tilted sign={sign}: got {}, expected {want_gap}",
                fit.max_plane_gap
            );
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
