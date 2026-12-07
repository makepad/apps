
    use super::*;
    use crate::curve::line::Line;
    use crate::mass::integrator::properties::brep_volume_default;
    use std::f64::consts::PI;

    /// The closed polygon through `points` in the plane `y = 0`, `(x, z)` each.
    fn polygon(points: &[(f64, f64)]) -> Vec<Curve> {
        (0..points.len())
            .map(|i| {
                let (a, b) = (points[i], points[(i + 1) % points.len()]);
                Curve::from(
                    Line::create_line_segment(
                        3,
                        Point3::new(a.0, 0.0, a.1),
                        Point3::new(b.0, 0.0, b.1),
                        None,
                    )
                    .unwrap(),
                )
            })
            .collect()
    }

    /// `profile` turned `angle` about z, as the second profile.
    fn turned(profile: &[Curve], angle: f64) -> Vec<Curve> {
        let k = Kernel::default();
        let (s, c) = det::sin_cos(angle);
        let place = crate::geom::axis2_placement::Axis2Placement::new(
            Point3::ZERO,
            Vec3::new(c, s, 0.0),
            Vec3::new(-s, c, 0.0),
        );
        profile
            .iter()
            .map(|curve| {
                let mut moved = curve.copy(&k).unwrap();
                moved.transform(&k, &place, None).unwrap();
                moved
            })
            .collect()
    }

    fn revolve(from: &[Curve], to: &[Curve], angle: f64) -> (Kernel, Brep) {
        let mut k = Kernel::default();
        let b = blended_revolve(
            &mut k,
            from,
            to,
            Point3::ZERO,
            Vec3::new(0.0, 0.0, 1.0),
            angle,
            0.0,
        )
        .unwrap();
        (k, b)
    }

    /// The same profile at both ends is the plain revolve: a right triangle with a leg on the
    /// axis (legs `l` out and up), Pappus's `angle l^2 h / 6`, at a quarter and at 150 degrees
    /// (two spans).
    #[test]
    fn the_same_profile_at_both_ends_is_the_revolve() {
        let (l, h) = (5.0, 3.0);
        let profile = polygon(&[(0.0, 0.0), (l, 0.0), (0.0, h)]);
        for angle in [0.5 * PI, 150.0_f64.to_radians()] {
            let (k, mut b) = revolve(&profile, &turned(&profile, angle), angle);
            let got = brep_volume_default(&k, &mut b, 1e-10).unwrap();
            let want = angle * l * l * h / 6.0;
            assert!((got - want).abs() < 1e-8 * want, "{angle}: {got} {want}");
        }
    }

    /// A rectangle off the axis, `r` from 2 to 6, whose height grows from 1 to 4 round a
    /// quarter turn: the inner and outer walls are exact cylinders, and the top's height less
    /// the mean height is odd about the middle of the turn (the arcs' weights and the heights'
    /// steps are symmetric), so the volume is the mean height's, `angle (6^2 - 2^2) / 2 * 2.5`.
    #[test]
    fn a_height_that_blends_keeps_the_mean_height_s_volume() {
        let angle = 0.5 * PI;
        let from = polygon(&[(2.0, 0.0), (6.0, 0.0), (6.0, 1.0), (2.0, 1.0)]);
        let to = turned(
            &polygon(&[(2.0, 0.0), (6.0, 0.0), (6.0, 4.0), (2.0, 4.0)]),
            angle,
        );
        let (k, mut b) = revolve(&from, &to, angle);
        let got = brep_volume_default(&k, &mut b, 1e-10).unwrap();
        let want = angle * (36.0 - 4.0) / 2.0 * 2.5;
        assert!((got - want).abs() < 1e-8 * want, "{got} {want}");
    }

    /// A triangle on the axis that grows from legs 5 to legs 8 round a quarter turn: a closed
    /// solid whose volume lies between the two triangles' revolves, and is the same turned the
    /// other way from the larger to the smaller (the mirror body).
    #[test]
    fn a_section_that_grows_lies_between_its_two_revolves() {
        let angle = 0.5 * PI;
        let small = polygon(&[(0.0, 0.0), (5.0, 0.0), (0.0, 5.0)]);
        let large = polygon(&[(0.0, 0.0), (8.0, 0.0), (0.0, 8.0)]);
        let (k, mut b) = revolve(&small, &turned(&large, angle), angle);
        let got = brep_volume_default(&k, &mut b, 1e-10).unwrap();
        let (low, high) = (angle * 125.0 / 6.0, angle * 512.0 / 6.0);
        assert!(got > low && got < high, "{low} {got} {high}");
        let (k, mut back) = revolve(&large, &turned(&small, angle), angle);
        let mirror = brep_volume_default(&k, &mut back, 1e-10).unwrap();
        assert!((got - mirror).abs() < 1e-8 * got, "{got} {mirror}");
    }

    /// A quarter disc of radius 4 about `(2, 0)` in the plane `y = 0`: a line out along the
    /// bottom, a rational quadratic arc from `(6, 0)` to `(2, 4)` with `weights` (`[s, s cos
    /// 45, s]` the quarter circle) and a line back down to the start.
    fn quarter_disc(weights: [f64; 3]) -> Vec<Curve> {
        use crate::nurbs::b_spline_curve::p1::{BSplineCurveForm, CanonicalData};
        let line = |a: (f64, f64), b: (f64, f64)| {
            Curve::from(
                Line::create_line_segment(
                    3,
                    Point3::new(a.0, 0.0, a.1),
                    Point3::new(b.0, 0.0, b.1),
                    None,
                )
                .unwrap(),
            )
        };
        let arc = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 2,
            control_points: &[
                Point3::new(6.0, 0.0, 0.0),
                Point3::new(6.0, 0.0, 4.0),
                Point3::new(2.0, 0.0, 4.0),
            ],
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[3, 3],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&weights),
            trim: None,
        })
        .unwrap();
        vec![
            line((2.0, 0.0), (6.0, 0.0)),
            Curve::from(arc),
            line((2.0, 4.0), (2.0, 0.0)),
        ]
    }

    /// A rational curve's weights scaled alike are the same curve, and turn the same body: a
    /// quarter disc at both ends, the second's arc's weights tripled, is still the plain
    /// revolve, Pappus's `angle 4 pi (2 + 16 / (3 pi))` (the disc's area and its centroid's
    /// distance from the axis). The arc's wall and its lines' walls meet along one turn of each
    /// shared vertex, whatever the weights' scale.
    #[test]
    fn a_rational_curve_s_weights_scaled_alike_turn_the_same_body() {
        let angle = 0.5 * PI;
        let c = std::f64::consts::FRAC_1_SQRT_2;
        let from = quarter_disc([1.0, c, 1.0]);
        let want = angle * 4.0 * PI * (2.0 + 16.0 / (3.0 * PI));
        for s in [1.0, 3.0] {
            let to = turned(&quarter_disc([s, s * c, s]), angle);
            let (k, mut b) = revolve(&from, &to, angle);
            let got = brep_volume_default(&k, &mut b, 1e-10).unwrap();
            assert!((got - want).abs() < 1e-8 * want, "{s}: {got} {want}");
        }
    }

    /// #26921 review: an arc whose middle weight changes round the turn (0.3 to 1.5, the ends'
    /// 1), turned 150 degrees (two spans): every wall has one tangent plane on either side of
    /// the spans' joint (the joint the homogeneous midpoint; the plain midpoint creases there
    /// where the weights change). Read from points `h` either side of the joint, the normals
    /// agree to `1e-4`.
    #[test]
    fn a_wall_whose_weights_change_round_the_turn_has_no_crease_at_its_spans_joint() {
        use crate::surface::surface::SurfaceKind;
        let angle = 150.0_f64.to_radians();
        let from = quarter_disc([1.0, 0.3, 1.0]);
        let to = turned(&quarter_disc([1.0, 1.5, 1.0]), angle);
        let (k, b) = revolve(&from, &to, angle);
        let h = 1e-6;
        let mut walls = 0;
        for &f in b.face_list() {
            let Some(s) = b.face(f).unwrap().surface.clone() else {
                continue;
            };
            if !matches!(s.kind(), SurfaceKind::BSpline(_)) {
                continue;
            }
            walls += 1;
            let dom = s.natural_uv_domain_with_nurb(&k).unwrap();
            let at = |u: f64, v: f64| s.evaluate_point(&k, dom.evaluate(u, v)).unwrap();
            for i in 1..10_u32 {
                let u = f64::from(i) / 10.0;
                let across = at(u + h, 0.5) - at(u - h, 0.5);
                let before = at(u, 0.5) - at(u, 0.5 - h);
                let after = at(u, 0.5 + h) - at(u, 0.5);
                let n0 = across.cross(before).unitize().unwrap();
                let n1 = across.cross(after).unitize().unwrap();
                assert!(
                    n0.cross(n1).length() < 1e-4,
                    "wall {walls}, u {u}: {n0:?} {n1:?}"
                );
            }
        }
        assert!(walls >= 3, "{walls} walls");
    }

    /// #26921 review: the axis's point far along the axis (1e9 mm up it) does not size the
    /// rounding that drops a wall lying on the axis: a ring from `r` 0.25 to 3 keeps its inner
    /// wall, Pappus's `angle (3^2 - 0.25^2) / 2`. A point past the coordinates' range (1e14)
    /// is refused as invalid input, not built without its inner wall.
    #[test]
    fn a_thin_ring_turns_about_an_axis_whose_point_lies_far_along_it() {
        let angle = 0.5 * PI;
        let z = Vec3::new(0.0, 0.0, 1.0);
        let ring = polygon(&[(0.25, 0.0), (3.0, 0.0), (3.0, 1.0), (0.25, 1.0)]);
        let to = turned(&ring, angle);
        let mut k = Kernel::default();
        let far = Point3::new(0.0, 0.0, 1e9);
        let mut b = blended_revolve(&mut k, &ring, &to, far, z, angle, 0.0).unwrap();
        let got = brep_volume_default(&k, &mut b, 1e-10).unwrap();
        let want = angle * (9.0 - 0.0625) / 2.0;
        assert!((got - want).abs() < 1e-6 * want, "{got} {want}");
        let past = Point3::new(0.0, 0.0, 1e14);
        let err = blended_revolve(&mut k, &ring, &to, past, z, angle, 0.0).unwrap_err();
        assert!(matches!(err, SolidError::InvalidInput { .. }), "{err:?}");
    }

    /// Profiles of different counts, a profile across the axis and a second profile off the
    /// first's half-plane turned are refused as invalid input.
    #[test]
    fn profiles_that_do_not_pair_or_cross_the_axis_are_refused() {
        let mut k = Kernel::default();
        let z = Vec3::new(0.0, 0.0, 1.0);
        let tri = polygon(&[(0.0, 0.0), (5.0, 0.0), (0.0, 5.0)]);
        let quad = polygon(&[(1.0, 0.0), (5.0, 0.0), (5.0, 1.0), (1.0, 1.0)]);
        let across = polygon(&[(-1.0, 0.0), (5.0, 0.0), (0.0, 5.0)]);
        let cases = [
            (tri.clone(), turned(&quad, 1.0)),
            (across.clone(), turned(&across, 1.0)),
            (tri.clone(), turned(&tri, 1.2)),
        ];
        for (from, to) in cases {
            let err = blended_revolve(&mut k, &from, &to, Point3::ZERO, z, 1.0, 0.0).unwrap_err();
            assert!(matches!(err, SolidError::InvalidInput { .. }), "{err:?}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
