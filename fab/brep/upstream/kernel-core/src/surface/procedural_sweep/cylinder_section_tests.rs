
    use super::*;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::surface::plane::Plane;

    /// Where a round profile of radius 1 about `(x, 0, 0)`, two half circles, touches the radius 11
    /// about the z axis (#36481): at its outermost point from inside (`x = 10`), at its innermost from
    /// outside (`x = 12`), also a tenth of the tolerance short of it or past it. One that crosses the
    /// radius, stays clear of it or crosses it after touching is no touch, and neither is one that
    /// touches at its own end or runs along the radius for a stretch.
    #[test]
    fn a_round_profile_touches_the_radius_at_its_outermost_or_innermost_point() {
        use crate::math::det;
        use crate::nurbs::b_spline_curve::p1::CanonicalData;
        use crate::nurbs::b_spline_curve::{BSplineCurveForm, KnotType};
        let tolerance = 1e-5;
        // from the angle `from`, twice half a turn, each a quadratic of two quarter arcs
        let round = |x: f64, from: f64| {
            let point = |i: u32| {
                let angle = from + f64::from(i) * std::f64::consts::FRAC_PI_4;
                let r = if i % 2 == 0 {
                    1.0
                } else {
                    std::f64::consts::SQRT_2
                };
                Point3::new(x + r * det::cos(angle), 0.0, r * det::sin(angle))
            };
            let points: Vec<Point3> = (0..9).map(point).collect();
            let weights: Vec<f64> = (0..9)
                .map(|i| {
                    if i % 2 == 0 {
                        1.0
                    } else {
                        std::f64::consts::FRAC_1_SQRT_2
                    }
                })
                .collect();
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 2,
                control_points: &points,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[3, 2, 2, 2, 3],
                knots: &[0.0, 0.25, 0.5, 0.75, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&weights),
                trim: None,
            })
            .unwrap()
        };
        let find = |c: &BSplineCurve| {
            touch(c, Point3::ZERO, Vec3::Z, 11.0, 0.0, 1.0, tolerance)
                .unwrap()
                .map(|w| c.evaluate_point(w).unwrap())
        };
        for from in [-1.0, -std::f64::consts::FRAC_PI_2, 2.0] {
            for off in [0.0, 0.1 * tolerance, -0.1 * tolerance] {
                let p = find(&round(10.0 + off, from))
                    .unwrap_or_else(|| panic!("no touch: {off} off, from {from}"));
                assert!(
                    (p - Point3::new(11.0 + off, 0.0, 0.0)).length() < 1e-7,
                    "{p:?}"
                );
            }
        }
        for from in [0.0, 1.0] {
            let p = find(&round(12.0, from)).unwrap();
            assert!((p - Point3::new(11.0, 0.0, 0.0)).length() < 1e-7, "{p:?}");
        }
        // two quarter arcs with a straight stretch between them, along the radius: a strip
        for land in [0.01, 2.0] {
            let half = 0.5 * land;
            let w = std::f64::consts::FRAC_1_SQRT_2;
            let points = [
                (10.0, -half - 1.0),
                (11.0, -half - 1.0),
                (11.0, -half),
                (11.0, 0.0),
                (11.0, half),
                (11.0, half + 1.0),
                (10.0, half + 1.0),
            ]
            .map(|(x, z)| Point3::new(x, 0.0, z));
            let c = BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 2,
                control_points: &points,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: &[3, 2, 2, 3],
                knots: &[0.0, 0.4, 0.6, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&[1.0, w, 1.0, 1.0, 1.0, w, 1.0]),
                trim: None,
            })
            .unwrap();
            assert_eq!(find(&c), None, "a stretch of {land} on the radius");
        }
        for (x, from) in [
            (10.5, 1.0),
            (9.9, 1.0),
            (12.1, 1.0),
            (10.001, 1.0),
            (10.0, 0.0),
        ] {
            assert_eq!(find(&round(x, from)), None, "about {x} from {from}");
        }
    }

    /// A curved profile's crossings with a coaxial radius, against the crossings found apart
    /// from [`curve_crossings`] (its distance sampled densely and each sign change bisected): a
    /// quadratic flank in the plane `y = 0` and a rational quarter circle each crossing radius 5
    /// once; a quarter circle of radius 2 about `x = 5` crossing radius 6 at 60°, where its
    /// point is `(6, 0, √3)` in closed form; a profile wholly on the radius, which is no crossing
    /// (`None`: the general way reads the coincidence); and the flank, wholly outside radius 3,
    /// crossing none.
    #[test]
    fn a_curved_profile_crosses_the_radius_where_its_distance_does() {
        use crate::nurbs::b_spline_curve::p1::CanonicalData;
        use crate::nurbs::b_spline_curve::{BSplineCurveForm, KnotType};
        let curve = |points: &[Point3], weights: Option<&[f64]>, knots: &[f64], mult: &[usize]| {
            BSplineCurve::create_canonical(&CanonicalData {
                dim: 3,
                degree: 2,
                control_points: points,
                form: BSplineCurveForm::Unspecified,
                knot_multiplicities: mult,
                knots,
                knot_type: KnotType::Unspecified,
                weights,
                trim: None,
            })
            .unwrap()
        };
        // the distance from the z axis less `radius`, sampled, each sign change bisected
        let apart = |c: &BSplineCurve, radius: f64| -> Vec<f64> {
            let gap = |w: f64| {
                let p = c.evaluate_point(w).unwrap();
                Vec3::new(p.x, p.y, 0.0).length() - radius
            };
            let n = 20_000_i32;
            let mut found = Vec::new();
            for i in 0..n {
                let (mut a, mut b) = (f64::from(i) / f64::from(n), f64::from(i + 1) / f64::from(n));
                if gap(a).signum() == gap(b).signum() {
                    continue;
                }
                let start = gap(a).signum();
                for _ in 0..200 {
                    let m = 0.5 * (a + b);
                    if gap(m).signum() == start {
                        a = m;
                    } else {
                        b = m;
                    }
                }
                found.push(0.5 * (a + b));
            }
            found
        };
        let flank = curve(
            &[
                Point3::new(4.0, 0.0, 0.0),
                Point3::new(6.0, 0.0, 0.3),
                Point3::new(6.5, 0.0, 1.0),
            ],
            None,
            &[0.0, 1.0],
            &[3, 3],
        );
        let w = std::f64::consts::FRAC_1_SQRT_2;
        let arc = curve(
            &[
                Point3::new(3.0, 0.0, 0.0),
                Point3::new(7.0, 0.0, 0.0),
                Point3::new(7.0, 0.0, 4.0),
            ],
            Some(&[1.0, w, 1.0]),
            &[0.0, 1.0],
            &[3, 3],
        );
        for (name, c, radius, count) in [("flank", &flank, 5.0, 1), ("arc", &arc, 5.0, 1)] {
            let found = curve_crossings(c, Point3::ZERO, Vec3::Z, radius, 0.0, 1.0, 1e-9)
                .unwrap()
                .unwrap();
            let expected = apart(c, radius);
            assert_eq!(found.len(), count, "{name}: {found:?}");
            assert_eq!(expected.len(), count, "{name}: {expected:?}");
            for (f, e) in found.iter().zip(&expected) {
                assert!((f - e).abs() <= 1e-12, "{name}: {f} against {e}");
                let p = c.evaluate_point(*f).unwrap();
                let off = Vec3::new(p.x, p.y, 0.0).length() - radius;
                assert!(off.abs() <= 1e-12, "{name}: {p:?}");
            }
        }
        // x = 5 + 2 cos θ = 6 at θ = 60°, where z = 2 sin θ = √3
        let ring = curve(
            &[
                Point3::new(7.0, 0.0, 0.0),
                Point3::new(7.0, 0.0, 2.0),
                Point3::new(5.0, 0.0, 2.0),
            ],
            Some(&[1.0, w, 1.0]),
            &[0.0, 1.0],
            &[3, 3],
        );
        let found = curve_crossings(&ring, Point3::ZERO, Vec3::Z, 6.0, 0.0, 1.0, 1e-9)
            .unwrap()
            .unwrap();
        let [one] = found.as_slice() else {
            panic!("{found:?}");
        };
        let p = ring.evaluate_point(*one).unwrap();
        assert!(
            (p.x - 6.0).abs() <= 1e-12 && (p.z - 3f64.sqrt()).abs() <= 1e-12,
            "{p:?}"
        );
        // a profile wholly on radius 5 (a wall on the cylinder) is no crossing: it goes the
        // general way, which reads the coincidence
        let on_radius = curve(
            &[
                Point3::new(5.0, 0.0, 0.0),
                Point3::new(5.0, 0.0, 0.5),
                Point3::new(5.0, 0.0, 1.0),
            ],
            None,
            &[0.0, 1.0],
            &[3, 3],
        );
        assert_eq!(
            curve_crossings(&on_radius, Point3::ZERO, Vec3::Z, 5.0, 0.0, 1.0, 1e-6).unwrap(),
            None
        );
        // the flank's nearest point to the axis is its start, x = 4: radius 3 is never reached
        assert_eq!(
            curve_crossings(&flank, Point3::ZERO, Vec3::Z, 3.0, 0.0, 1.0, 1e-9).unwrap(),
            Some(Vec::new())
        );
    }

    #[test]
    fn reparameterized_wall_trim_is_certified_on_the_whole_section() {
        let k = Kernel::default();
        let wall = Surface::from(Plane::create_canonical(&Axis2Placement::IDENTITY).unwrap());
        let trim = Curve::from(
            Line::create_line_segment(
                2,
                Point3::new(1.0, 0.5, 0.0),
                Point3::new(0.0, 0.5, 0.0),
                None,
            )
            .unwrap(),
        );
        let interval = Extent1d::from_min_max(2.0, 3.0);
        assert_ne!(trim.natural_interval(), interval);
        let section = |height| {
            Curve::from(
                Line::create_line_segment(
                    3,
                    Point3::new(1.0, 0.5, height),
                    Point3::new(0.0, 0.5, height),
                    Some(&interval),
                )
                .unwrap(),
            )
        };
        let tolerance = 1e-6;
        let aligned = wall_iso_trim(
            true,
            0.5,
            Extent1d::from_min_max(0.0, 1.0),
            true,
            interval,
            None,
        )
        .unwrap();
        assert_eq!(aligned.natural_interval(), interval);
        let lift = |height| {
            ignored(certified_lift(
                &k,
                &wall,
                &aligned,
                &section(height),
                interval,
                tolerance,
            ))
            .unwrap()
        };
        assert!((0.5 * tolerance..=tolerance).contains(&lift(0.5 * tolerance).unwrap()));
        assert!(lift(2.0 * tolerance).is_none());
    }

    #[test]
    fn clipped_screw_section_keeps_both_trims_on_the_space_curves_interval() {
        use crate::error::SolidError;
        use crate::surface::extend::Continuity;
        use crate::surface::procedural_sweep::{NormalOffsetSource, ScrewMotion};
        use crate::surface::side::BoxSide;
        use crate::surface::surface::exact_pieces::APPROXIMATE_NET_REASON;

        let k = Kernel::default();
        let tolerance = 2.5e-6;
        let source = NormalOffsetSource {
            points: [Point3::new(4.0, 0.0, -0.5), Point3::new(6.0, 0.0, 0.5)],
            parameters: [0.0, 1.0],
            distance: -0.2,
        };
        let motion = ScrewMotion::new(Point3::ZERO, Vec3::Z, 2.5, None).unwrap();
        let (profile, _) = source
            .section(&motion)
            .unwrap()
            .approximate_profile(source.parameters, source.parameters, tolerance * 0.25)
            .unwrap();
        let start = 0.1;
        let span = 0.7;
        let mut sweep = ProceduralSweep::create_normal_offset(
            &profile,
            motion,
            &[start, start + span],
            &[span / 2.0],
            source,
        )
        .unwrap();
        let net = sweep
            .refined_normal_support(&k, None, tolerance, 128, 8192)
            .unwrap();
        // Clipping the high end of this non-zero turn interval rounds the standalone
        // UV line's end and the rational space curve's end one float apart.
        let mut domain = net.natural_uv_domain();
        domain.max.y -= 0.3;
        let mut wall = Surface::from(net);
        wall.set_sweep_definition(sweep);
        let cylinder = Surface::from(Cone::new_cylinder_bounded(
            Point3::new(0.0, 0.0, -0.1),
            -Vec3::X,
            -Vec3::Y,
            5.0,
            0.0,
            360.0,
            2.0,
            false,
            false,
            false,
        ));
        let extension = cylinder
            .extended_sides_keeping_parameters(&k, &BoxSide::ALL, Continuity::Natural, 0.5)
            .unwrap()
            .surface;
        let cylinder_domain = extension.natural_uv_domain_with_nurb(&k).unwrap();
        for wall_first in [true, false] {
            let section = wall
                .offset_screw_cylinder_section(
                    &k,
                    &domain,
                    &cylinder,
                    &extension,
                    &cylinder_domain,
                    tolerance,
                    wall_first,
                )
                .unwrap()
                .unwrap();
            let [curve] = section.curves_3d.as_slice() else {
                panic!("expected one rail");
            };
            let [deviation] = section.deviations.as_slice() else {
                panic!("expected one certified bound");
            };
            assert!(*deviation <= tolerance);
            let ([Some(first)], [Some(second)]) = (
                section.surface1_uv_curves.as_slice(),
                section.surface2_uv_curves.as_slice(),
            ) else {
                panic!("expected one UV trim on each surface");
            };
            let (on_wall, on_cylinder) = if wall_first {
                (first, second)
            } else {
                (second, first)
            };
            let interval = curve.natural_interval();
            assert_eq!(on_wall.natural_interval(), interval);
            assert_eq!(on_cylinder.natural_interval(), interval);
            let (CurveKind::BSpline(rail), CurveKind::Line(trim)) = (curve.kind(), on_wall.kind())
            else {
                panic!("expected a spline rail and its bounded linear wall trim");
            };
            assert_eq!(
                rail.gw_nurb().unwrap().knots(),
                trim.base().gw_nurb().unwrap().knots(),
            );
            let mismatched_interval =
                Extent1d::from_min_max(interval.min(), interval.evaluate(0.5));
            let error = wall_iso_trim(false, 0.0, interval, false, mismatched_interval, Some(rail))
                .unwrap_err();
            assert_eq!(
                error.surface_failure(),
                Some(&SurfaceFailure::WallTrimRailKnotsIncompatible)
            );
            for fraction in [0.0, 0.25, 0.5, 0.75, 1.0] {
                let t = interval.evaluate(fraction);
                let p = curve.evaluate_point(&k, t).unwrap();
                let uv = on_wall.evaluate_point(&k, t).unwrap();
                let mathematical = wall
                    .kept_sweep()
                    .unwrap()
                    .evaluate_definition_point(Point2::new(uv.x, uv.y))
                    .unwrap();
                assert!(p.distance(mathematical) <= *deviation);
                let uv = on_cylinder.evaluate_point(&k, t).unwrap();
                let q = extension
                    .evaluate_point(&k, Point2::new(uv.x, uv.y))
                    .unwrap();
                assert!(p.distance(q) <= *deviation);
            }
            // The net can certify this displaced rail by itself. Reserving the
            // exact wall's share leaves too little room for the same displacement.
            let sweep = wall.kept_sweep().unwrap();
            let SurfaceKind::BSpline(net) = wall.kind() else {
                panic!("expected fitted chart");
            };
            let chart = Surface::from(net.clone_exact_shared());
            let wall_error = wall_chart_error(sweep, on_wall).unwrap();
            let mut displaced = curve.copy(&k).unwrap();
            let mut translation = Axis2Placement::IDENTITY;
            translation.translate(Vec3::Z * (tolerance - 0.5 * wall_error));
            displaced.transform(&k, &translation, None).unwrap();
            assert!(certified_lift(&k, &chart, on_wall, &displaced, interval, tolerance).is_ok());
            assert!(
                prove_wall_trim(&k, sweep, &chart, on_wall, &displaced, tolerance)
                    .unwrap()
                    .is_none()
            );
            // The analytic trim itself must remain on the certified chart, including
            // an end just one float off it even if the space curve still fits.
            let reversed = on_wall.evaluate_point(&k, interval.min()).unwrap().y
                > on_wall.evaluate_point(&k, interval.max()).unwrap().y;
            let outside = wall_iso_trim(
                false,
                wall_profile_coordinate(sweep, on_wall).unwrap(),
                Extent1d::from_min_max(domain.min.y.next_down(), domain.max.y),
                reversed,
                interval,
                None,
            )
            .unwrap();
            assert!(certified_lift(&k, &chart, &outside, curve, interval, tolerance).is_ok());
            assert!(
                prove_wall_trim(&k, sweep, &chart, &outside, curve, tolerance)
                    .unwrap()
                    .is_none()
            );
            assert!(matches!(
                certified_lift(&k, &wall, on_wall, curve, interval, tolerance),
                Err(SolidError::Unsupported {
                    reason: APPROXIMATE_NET_REASON,
                    ..
                })
            ));
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
