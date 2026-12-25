
    use super::{
        crossing_radius, linear_spline_ends, plane_value, position_box, rail_from, ridge_outside,
        wedge_closes_in_box, within_plane, Plane,
    };
    use crate::geom::extent1d::Extent1d;
    use crate::geom::extent3d::Extent3d;
    use crate::math::{det, Point3, Vec3};
    use crate::nurbs::b_spline_curve::BSplineCurve;
    use crate::nurbs::math::CPoint;

    #[test]
    fn a_straight_chamfer_trim_lies_on_an_oblique_rail_even_when_its_box_crosses_it() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let rail = Plane {
            origin: Point3::ZERO,
            normal: Vec3::new(s, s, 0.0),
        };
        let z = 1e9;
        let controls = [
            CPoint::new(-2.0, 2.0, z, 1.0),
            CPoint::new(2.0, -2.0, z, 1.0),
        ];
        let trim = BSplineCurve::from_data(3, 1, 3, 1, &controls, &[0.0, 1.0, 3.0, 4.0]).unwrap();
        let interval = Extent1d::from_min_max(1.5, 2.5);
        let ends = linear_spline_ends(&trim, interval).unwrap().unwrap();

        // The active span is [1, 3]. The trimmed endpoints are (-1, 1, z) and
        // (1, -1, z), both on x + y = 0. The box adds a corner at (-1, -1, z).
        for (bounds, x) in ends.into_iter().zip([-1.0, 1.0]) {
            assert!(bounds[0].lo <= x && x <= bounds[0].hi);
            assert!(within_plane(plane_value(rail, bounds), 1e-12));
        }
        let bounds = Extent3d::from_points(Point3::new(-1.0, -1.0, z), Point3::new(1.0, 1.0, z));
        assert!(plane_value(rail, position_box(bounds)).lo < -1.0);
    }

    /// With the walls inset to x = y = 2, the strip's signed plane value on their
    /// ridge is `(1.17156 - 4 + 4e-15 z) / sqrt(2) + 2` to rounding. It is below
    /// the tolerance at z = 0 and above it at z = 1e10, even though the angle
    /// between the ridge and strip is smaller than the normal's roundoff bound.
    #[test]
    fn a_long_ridge_can_leave_a_nearly_parallel_chamfer_inset_nonempty() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let strip = Plane {
            origin: Point3::new(1.17156, 0.0, 0.0),
            normal: Vec3::new(-s, -s, 4e-15 * s),
        };
        let x = Plane {
            origin: Point3::ZERO,
            normal: Vec3::new(-1.0, 0.0, 0.0),
        };
        let y = Plane {
            origin: Point3::ZERO,
            normal: Vec3::new(0.0, -1.0, 0.0),
        };
        let bounds = |z| Extent3d::from_points(Point3::ZERO, Point3::new(4.0, 4.0, z));
        assert!(wedge_closes_in_box(strip, x, y, 2.0, bounds(10.0), 1e-5));
        assert!(!wedge_closes_in_box(strip, x, y, 2.0, bounds(1e10), 1e-5));
    }

    /// A 0.5 chamfer between the wall x = 0 (material at x > 0) and the top z = 0
    /// (material below): its plane through (0, 0, -0.5) and (0.5, 0, 0). Each rail is 0.5
    /// inside the other face. The faces meet in the line x = z = 0, 0.5 / √2 outside the
    /// chamfer; inset by d that ridge is at (d, -d) and the chamfer's plane has moved d, so
    /// the ridge stands 0.5 / √2 - d (√2 - 1) outside it: on it at d = 0.5 / (2 - √2), the
    /// distance at which the chamfer, 0.5 √2 wide and narrowing by 2 d tan 22.5°, closes.
    #[test]
    fn a_chamfers_ridge_reaches_its_inset_where_the_strip_closes() {
        let s = std::f64::consts::FRAC_1_SQRT_2;
        let strip = Plane {
            origin: Point3::new(0.25, 3.0, -0.25),
            normal: Vec3::new(-s, 0.0, s),
        };
        let wall = Plane {
            origin: Point3::new(0.0, 1.0, -4.0),
            normal: Vec3::new(-1.0, 0.0, 0.0),
        };
        let top = Plane {
            origin: Point3::new(7.0, -2.0, 0.0),
            normal: Vec3::new(0.0, 0.0, 1.0),
        };
        for (near, far) in [(wall, top), (top, wall)] {
            let got = rail_from(strip, near, far).unwrap();
            assert!((got + 0.5).abs() < 1e-14, "{got}");
        }
        let closes = 0.5 / (2.0 - std::f64::consts::SQRT_2);
        for d in [0.0, 0.5, closes, 1.0, 2.0] {
            let want = 0.5 * s - d * (std::f64::consts::SQRT_2 - 1.0);
            for (n1, n2) in [(wall, top), (top, wall)] {
                let got = ridge_outside(strip, n1, n2, d).unwrap();
                assert!((got - want).abs() < 1e-14, "{d}: {got} {want}");
            }
        }
    }

    /// Between neighbours nearly parallel to each other the ridge is far outside the
    /// strip's inset while the rails' insets are still close: the strip z = 0 between the
    /// planes through (-1, 0, 0) and (1, 0, 0) with normals (-c, 0, s) and (c, 0, s),
    /// c = 9999 / 10001, s = 200 / 10001 (c² + s² = 1). Inset by d the neighbours are
    /// ∓c x + s z = c - d and meet at x = 0, z = (c - d) / s, which is
    /// (c - d (1 - s)) / s outside the strip's inset z = -d. At d = (c - τ / 4) / (1 - s)
    /// that is τ / (4 s) = 12.5025 τ, though each rail's inset is only τ / 2 from the other
    /// neighbour's: the strip is not eliminated there.
    #[test]
    fn a_ridge_far_outside_a_strip_between_nearly_parallel_faces_is_measured_as_such() {
        let (c, s) = (9999.0 / 10001.0, 200.0 / 10001.0);
        let strip = Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vec3::new(0.0, 0.0, 1.0),
        };
        let left = Plane {
            origin: Point3::new(-1.0, 0.0, 0.0),
            normal: Vec3::new(-c, 0.0, s),
        };
        let right = Plane {
            origin: Point3::new(1.0, 0.0, 0.0),
            normal: Vec3::new(c, 0.0, s),
        };
        let tau = 1e-6;
        let d = (c - tau / 4.0) / (1.0 - s);
        let got = ridge_outside(strip, left, right, d).unwrap();
        let want = tau / (4.0 * s);
        assert!((got - want).abs() < 1e-12, "{got} {want}");
        assert!(got > 12.0 * tau);
        // and it reaches the inset at d = c / (1 - s)
        let closed = ridge_outside(strip, left, right, c / (1.0 - s)).unwrap();
        assert!(closed.abs() < 1e-12, "{closed}");
    }

    /// A base between two flanks that lean towards each other is no chamfer of their wedge:
    /// the base y = 0 (material above, normal (0, -1, 0)) of a section 20 wide whose flanks
    /// rise through (∓10, 0) to (∓1, 10), normals (∓10, 9, 0) / √181. Then
    /// n = a n1 + b n2 needs 9 (a + b) / √181 = -1 with a = b: a = b = -√181 / 18, both
    /// negative, at every distance.
    #[test]
    fn a_base_between_flanks_leaning_together_is_no_strip_of_their_wedge() {
        let r = 181f64.sqrt();
        let base = Plane {
            origin: Point3::new(0.0, 0.0, 15.0),
            normal: Vec3::new(0.0, -1.0, 0.0),
        };
        let left = Plane {
            origin: Point3::new(-10.0, 0.0, 0.0),
            normal: Vec3::new(-10.0 / r, 9.0 / r, 0.0),
        };
        let right = Plane {
            origin: Point3::new(10.0, 0.0, 0.0),
            normal: Vec3::new(10.0 / r, 9.0 / r, 0.0),
        };
        for d in [0.0, 1.5, 3.0, 50.0] {
            assert!(ridge_outside(base, left, right, d).is_none(), "{d}");
            assert!(ridge_outside(base, right, left, d).is_none(), "{d}");
        }
        // each rail is 200 / √181 inside the other flank: both convex
        let inside = rail_from(base, left, right).unwrap();
        assert!((inside + 200.0 / r).abs() < 1e-12, "{inside}");
    }

    /// A cylinder's rim chamfer in its meridian: the top z = 30, the side r = 20 and the
    /// cone through (17, 30) and (20, 26), 4 r + 3 z = 158. Its normal is 3/5 of the top's
    /// and 4/5 of the side's, the side is 3 beyond the cone's point (17, 30) and the top on
    /// it, so the ridge stands 12/5 - 2 d / 5 outside the cone's inset: on it at d = 6, where
    /// the circles at r = 17 - d / 2 (on the top's inset) and r = 20 - d (on the side's)
    /// are one, of radius 14.
    #[test]
    fn a_rim_chamfers_ridge_reaches_its_inset_where_its_circles_are_one() {
        let cone = Plane {
            origin: Point3::new(17.0, 0.0, 30.0),
            normal: Vec3::new(0.8, 0.0, 0.6),
        };
        let top = Plane {
            origin: Point3::new(0.0, 0.0, 30.0),
            normal: Vec3::new(0.0, 0.0, 1.0),
        };
        let side = Plane {
            origin: Point3::new(20.0, 0.0, 0.0),
            normal: Vec3::new(1.0, 0.0, 0.0),
        };
        for d in [0.0, 5.9, 6.0, 6.5, 10.0] {
            for (n1, n2) in [(top, side), (side, top)] {
                let got = ridge_outside(cone, n1, n2, d).unwrap();
                assert!((got - (2.4 - 0.4 * d)).abs() < 1e-13, "{d}: {got}");
            }
            let on_top = crossing_radius(cone, top, d).unwrap();
            let on_side = crossing_radius(cone, side, d).unwrap();
            let ridge = crossing_radius(top, side, d).unwrap();
            assert!((on_top - (17.0 - d / 2.0)).abs() < 1e-13, "{d}: {on_top}");
            assert!((on_side - (20.0 - d)).abs() < 1e-13, "{d}: {on_side}");
            assert!((ridge - (20.0 - d)).abs() < 1e-13, "{d}: {ridge}");
        }
        assert!((rail_from(cone, top, side).unwrap() + 3.0).abs() < 1e-13);
        assert!((rail_from(cone, side, top).unwrap() + 4.0).abs() < 1e-13);
        // parallel lines do not cross
        assert!(crossing_radius(top, top, 1.0).is_none());
    }

    /// SolidCraft #32442: a 0.5 mm chamfer between the top plane `z = 0` and a hemispherical
    /// ball pocket of radius `R = 6` centred at `(0, 0)` (cavity: `outward = -1`). The rails
    /// sit at `q1 = (6.5, 0)` and `q2 = (71.75 / 12, -sqrt(36 - (71.75/12)^2))`. At inset `d`,
    /// the inset plane `z = -d` meets the expanded pocket `r² + z² = (6 + d)²` at
    /// `r_ridge = sqrt(36 + 12 d)`. At `d = 0.9` the ridge is still outside the chamfer's
    /// inset; at `d = 1.0, 1.5, 2.0, 3.0` the chamfer has closed and returns `r_ridge`.
    #[test]
    fn closed_curved_section_eliminates_ball_pocket_rim_chamfer_past_collapse() {
        use super::{closed_curved_section, MeridianCurve};

        let r = 6.0_f64;
        let q1 = (6.5_f64, 0.0_f64);
        let q2_r = 71.75_f64 / 12.0;
        let q2 = (q2_r, -(r * r - q2_r * q2_r).sqrt());
        let (dr, dz) = (q1.0 - q2.0, q1.1 - q2.1);
        let len = det::hypot(dr, dz);
        // Outward normal points up and into the pocket (`(-dz, dr) / len`).
        let strip = Plane {
            origin: Point3::new(q1.0, 0.0, q1.1),
            normal: Vec3::new(-dz / len, 0.0, dr / len),
        };
        let top = MeridianCurve::Line(Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vec3::new(0.0, 0.0, 1.0),
        });
        let pocket = MeridianCurve::Circle {
            z_c: 0.0,
            radius: r,
            outward: -1.0,
        };
        let parallel = det::sin(0.5_f64.to_radians());
        let tol = 1e-6;

        assert!(closed_curved_section(strip, top, pocket, q1, q2, 0.9, parallel, tol).is_none());
        for d in [1.0, 1.5, 2.0, 3.0] {
            let want = (r * r + 2.0 * r * d).sqrt();
            let got = closed_curved_section(strip, top, pocket, q1, q2, d, parallel, tol)
                .unwrap_or_else(|| panic!("expected collapse at d={d}"));
            assert!((got - want).abs() < 1e-12, "d={d}: got={got} want={want}");
            // Neighbour order symmetry.
            let got_rev = closed_curved_section(strip, pocket, top, q2, q1, d, parallel, tol)
                .unwrap_or_else(|| panic!("expected collapse (reversed) at d={d}"));
            assert!((got_rev - want).abs() < 1e-12);
        }
    }

    /// Convex solid ball (`outward = +1`) capped at `z = 0` (`R = 10`, centre at `z_c = -6`,
    /// rim at `r = 8, z = 0`) with a convex rim chamfer, plus concave and collapsed controls.
    #[test]
    fn closed_curved_section_handles_convex_ball_cap_and_rejects_invalid_cases() {
        use super::{closed_curved_section, MeridianCurve};

        let z_c = -6.0_f64;
        let r = 10.0_f64;
        // Plane z = 0 (material below) meets ball r² + (z + 6)² = 100 at q0 = (8, 0).
        // Chamfer rails at q1 = (7.5, 0) on the plane and q2 = (sqrt(100 - 5.5²), -0.5) on ball.
        let q1 = (7.5_f64, 0.0_f64);
        let q2_z = -0.5_f64;
        let q2_dz = q2_z - z_c;
        let q2 = ((r * r - q2_dz * q2_dz).sqrt(), q2_z);
        let (dr, dz) = (q2.0 - q1.0, q2.1 - q1.1);
        let len = det::hypot(dr, dz);
        // Outward normal points up and right (`(-dz, dr) / len`).
        let strip = Plane {
            origin: Point3::new(q1.0, 0.0, q1.1),
            normal: Vec3::new(-dz / len, 0.0, dr / len),
        };
        let top = MeridianCurve::Line(Plane {
            origin: Point3::new(0.0, 0.0, 0.0),
            normal: Vec3::new(0.0, 0.0, 1.0),
        });
        let ball = MeridianCurve::Circle {
            z_c,
            radius: r,
            outward: 1.0,
        };
        let parallel = det::sin(0.5_f64.to_radians());
        let tol = 1e-6;

        // Small inset leaves the chamfer alive.
        assert!(closed_curved_section(strip, top, ball, q1, q2, 0.2, parallel, tol).is_none());
        // Inset d = 2.0 shrinks ball to R' = 8 and drops plane to z = -2 (dz = 4 above z_c):
        // ridge at r = sqrt(64 - 16) = sqrt(48).
        let got = closed_curved_section(strip, top, ball, q1, q2, 2.0, parallel, tol).unwrap();
        assert!((got - 48.0_f64.sqrt()).abs() < 1e-12, "got={got}");
        // Inset past the ball's top (`R - d <= -(z_c + d)` -> `d = 5` gives `R' = 5`, `z = -5`,
        // still meets; `d = 10` collapses the ball completely) is refused.
        assert!(closed_curved_section(strip, top, ball, q1, q2, 10.0, parallel, tol).is_none());
        // Flipping `outward` to `-1` makes q1/q2 non-convex -> refused.
        let wrong_side = MeridianCurve::Circle {
            z_c,
            radius: r,
            outward: -1.0,
        };
        assert!(
            closed_curved_section(strip, top, wrong_side, q1, q2, 2.0, parallel, tol).is_none()
        );

        // Concave sphere rail whose rail points still pass the position tests: top plane
        // `z = 0` (material below), cavity sphere `R = 10` centred at `z_c = -6`, strip
        // from `q1 = (9, 0)` (outside sphere) to `q2 = (6, -14)` (below top plane) enters
        // the cavity at `q2` and must be rejected.
        let c_q1 = (9.0_f64, 0.0_f64);
        let c_q2 = (6.0_f64, -14.0_f64);
        let (cdr, cdz) = (c_q1.0 - c_q2.0, c_q1.1 - c_q2.1);
        let clen = det::hypot(cdr, cdz);
        let concave_strip = Plane {
            origin: Point3::new(c_q1.0, 0.0, c_q1.1),
            normal: Vec3::new(-cdz / clen, 0.0, cdr / clen),
        };
        assert!(closed_curved_section(
            concave_strip,
            top,
            wrong_side,
            c_q1,
            c_q2,
            2.0,
            parallel,
            tol
        )
        .is_none());
    }

    /// Two coaxial solid spheres (`z_c = 0` and `z_c = 12`, both `R = 10`, meeting at
    /// `q0 = (8, 6)`) with a convex waist chamfer eliminated once inset consumes it.
    #[test]
    fn closed_curved_section_handles_two_coaxial_spheres() {
        use super::{closed_curved_section, MeridianCurve};

        let s1 = MeridianCurve::Circle {
            z_c: 0.0,
            radius: 10.0,
            outward: 1.0,
        };
        let s2 = MeridianCurve::Circle {
            z_c: 12.0,
            radius: 10.0,
            outward: 1.0,
        };
        // Symmetrical chamfer across their convex rim q0 = (8, 6): rails at z = 5.5 and z = 6.5
        // (wait: for two overlapping balls, material is their intersection, so the rim at (8, 6)
        // is convex!).
        let z1 = 5.5_f64;
        let dz1 = z1 - 12.0;
        let q1 = ((100.0_f64 - dz1 * dz1).sqrt(), z1);
        let z2 = 6.5_f64;
        let q2 = ((100.0_f64 - z2 * z2).sqrt(), z2);
        // Strip is vertical cylinder at r = q1.0 = q2.0 = sqrt(57.75), outward normal (+1, 0).
        let strip = Plane {
            origin: Point3::new(q1.0, 0.0, 6.0),
            normal: Vec3::new(1.0, 0.0, 0.0),
        };
        let parallel = det::sin(0.5_f64.to_radians());
        let tol = 1e-6;

        // At d = 0.1 the ridge at sqrt(9.9² - 6²) = 7.874 > 7.599 - 0.1 = 7.499 (still outside).
        assert!(closed_curved_section(strip, s2, s1, q1, q2, 0.1, parallel, tol).is_none());
        // At d = 2.0 the ridge is at sqrt(8² - 6²) = sqrt(28) = 5.2915 < 7.599 - 2.0 = 5.599.
        let got = closed_curved_section(strip, s2, s1, q1, q2, 2.0, parallel, tol).unwrap();
        assert!((got - 28.0_f64.sqrt()).abs() < 1e-12, "got={got}");
    }

    #[test]
    fn spherical_strip_eliminates_when_inset_ridge_enters_offset_ball() {
        use crate::boolean::api_brep::boolean_intersection;
        use crate::kernel::Kernel;
        use crate::mass::integrator::properties::brep_volume_default;
        use crate::offset::offset_executive::p2::{offset_brep_simple, OffsetOptions};
        use crate::primitive::api_primitives::{create_box, create_sphere};
        use crate::topology::brep::p1 as bp1;
        use crate::topology::brep::validation::{check_brep, CheckLevel};

        let make = |k: &mut Kernel| {
            let block = create_box(k, Point3::new(-30.0, -20.0, 0.0), 60.0, 40.0, 25.0).unwrap();
            let ball = create_sphere(k, Point3::new(0.0, 0.0, 12.5), 35.75).unwrap();
            boolean_intersection(k, block, ball).unwrap()
        };
        let mut k = Kernel::default();
        for t in [4.0, 6.0, 12.0] {
            let mut b = make(&mut k);
            let opts = OffsetOptions {
                distance: -t,
                extend_convex_edges: true,
                merge_results: true,
            };
            let mut out = offset_brep_simple(&mut k, &mut b, opts)
                .unwrap_or_else(|e| panic!("t={t} failed: {e:?}"));
            assert_eq!(bp1::num_faces(&out), 6, "t={t} plain box");
            let report = check_brep(&mut k, &mut out, CheckLevel::Level2).unwrap();
            assert!(
                report.failures().next().is_none(),
                "t={t} check failed: {:?}",
                report.failures().collect::<Vec<_>>()
            );
            let want = (60.0 - 2.0 * t) * (40.0 - 2.0 * t) * (25.0 - 2.0 * t);
            let got = brep_volume_default(&k, &mut out, 1e-9).unwrap();
            assert!(((got - want) / want).abs() < 1e-6, "t={t}: {got} vs {want}");
        }
        // At t = 3.0, the inset corners still protrude outside the offset sphere (33.29 > 32.75),
        // so the spherical faces are not eliminated and the 8 trimmed corners remain.
        let mut b3 = make(&mut k);
        let opts3 = OffsetOptions {
            distance: -3.0,
            extend_convex_edges: true,
            merge_results: true,
        };
        let out3 = offset_brep_simple(&mut k, &mut b3, opts3).expect("t=3 builds");
        assert_eq!(bp1::num_faces(&out3), 14, "t=3 keeps 8 corner patches");
    }

    #[test]
    fn spherical_large_component_is_not_eliminated_when_small_strip_is() {
        use super::{brep_bounding_box, face2, rails};
        use crate::boolean::api_brep::boolean_intersection;
        use crate::kernel::Kernel;
        use crate::primitive::api_primitives::{create_box, create_sphere};
        use crate::surface::surface::SurfaceKind;

        // Clip ball((0, 0, 12.5), 35.75) by ONLY x <= 30, y <= 20, 0 <= z <= 25 (the far
        // box walls at -50 lie outside the ball). This yields TWO spherical faces bounded
        // by the exact same four planes {x=30, y=20, z=0, z=25}:
        //  1. the small corner strip at (+x, +y), which vanishes at d = 4.0;
        //  2. the large back component containing (-35.75, 0, 12.5), which MUST stay.
        let mut k = Kernel::default();
        let block = create_box(&mut k, Point3::new(-50.0, -50.0, 0.0), 80.0, 70.0, 25.0).unwrap();
        let ball = create_sphere(&mut k, Point3::new(0.0, 0.0, 12.5), 35.75).unwrap();
        let mut b = boolean_intersection(&mut k, block, ball).unwrap();

        let mut small_eliminated = 0_usize;
        let mut large_kept = 0_usize;
        for f in b.face_list().to_vec() {
            let Some(s) = face2::surface(&b, f).unwrap() else {
                continue;
            };
            if !matches!(s.kind(), SurfaceKind::Sphere(_)) {
                continue;
            }
            let bb = crate::query::face::p1::calculate_bounding_box(&k, &b, f, true).unwrap();
            let got = rails(&k, &mut b, f, 4.0, 0.5, &[], true).unwrap();
            if bb.min().x < 0.0 {
                assert!(
                    got.is_none(),
                    "large spherical component (bbox={bb:?}) must NOT be eliminated, got {got:?}"
                );
                large_kept += 1;
            } else {
                assert!(
                    got.is_some(),
                    "small eclipsed corner strip (bbox={bb:?}) must be eliminated"
                );
                small_eliminated += 1;
            }
        }
        assert_eq!(small_eliminated, 1, "expected 1 small corner strip");
        assert_eq!(
            large_kept, 1,
            "expected 1 large surviving spherical component"
        );

        // Also run the full inward offset at t = 4.0: the small corner strip vanishes into a
        // sharp ridge while the large spherical face survives (reaching x = -31.75).
        let opts = crate::offset::offset_executive::p2::OffsetOptions {
            distance: -4.0,
            extend_convex_edges: true,
            merge_results: true,
        };
        let mut out = crate::offset::offset_executive::p2::offset_brep_simple(&mut k, &mut b, opts)
            .expect("offset of single-corner clipped ball should build");
        let report = crate::topology::brep::validation::check_brep(
            &mut k,
            &mut out,
            crate::topology::brep::validation::CheckLevel::Level2,
        )
        .unwrap();
        assert!(
            report.failures().next().is_none(),
            "check failed: {:?}",
            report.failures().collect::<Vec<_>>()
        );
        let out_bb = brep_bounding_box(&k, &out, true).unwrap();
        assert!(
            (out_bb.min().x - (-31.75)).abs() < 1e-4,
            "large spherical component must survive to x = -31.75, got {out_bb:?}"
        );
        assert!(
            (out_bb.max().x - 26.0).abs() < 1e-4 && (out_bb.max().y - 16.0).abs() < 1e-4,
            "inset box walls should meet at x=26, y=16, got {out_bb:?}"
        );
    }

    #[test]
    fn spherical_strip_retains_when_large_coordinates_straddle_tolerance() {
        use super::{intersect_three_planes_centered_box, ivl_norm_sq3, ivl_vec_stored, Interval};
        // At origin (0, 0, 0) vs (5e8, 5e8, 5e8), place a 3-plane ridge whose inset corner
        // lies exactly on the boundary `R - d + 0.5 * tol` (within tolerance by 5e-8).
        // At origin, the interval upper bound is strictly <= R - d + tol; at 5e8, 1 ULP
        // exceeds tol so the enclosure straddles and must NOT certify containment.
        let tol = 1e-7_f64;
        let radius = 35.75_f64;
        let d = 4.0_f64;
        let target_r = radius - d + 0.5 * tol;
        let c = target_r / 3.0_f64.sqrt();
        let r_in_sq = Interval::point(radius)
            .sub(Interval::point(d))
            .add(Interval::point(tol))
            .square();

        let check_at = |shift: f64| -> bool {
            let ctr = Point3::new(shift, shift, shift);
            let pa = Plane {
                origin: Point3::new(shift + c + d, shift, shift),
                normal: Vec3::X,
            };
            let pb = Plane {
                origin: Point3::new(shift, shift + c + d, shift),
                normal: Vec3::Y,
            };
            let pc = Plane {
                origin: Point3::new(shift, shift, shift + c + d),
                normal: Vec3::Z,
            };
            let delta =
                intersect_three_planes_centered_box(pa, pb, pc, ivl_vec_stored(ctr), d, 1e-6)
                    .unwrap();
            ivl_norm_sq3(delta).hi <= r_in_sq.lo
        };

        assert!(
            check_at(0.0),
            "at origin, ridge at R - d + 0.5*tol must be certified inside R - d + tol"
        );
        assert!(
            !check_at(5e8),
            "at 5e8, 1 ULP exceeds tol so the straddling enclosure must refuse certification"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
