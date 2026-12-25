
    use super::*;

    #[test]
    fn a_transverse_disc_keeps_its_seam_when_the_corner_is_valid() {
        use crate::nurbs::b_spline_curve::NurbCircleParam;

        let k = Kernel::default();
        let circle = BSplineCurve::create_circle_segment(
            3,
            &Axis2Placement::new(Point3::new(10.0, 0.0, 0.0), Vec3::X, Vec3::Y),
            1.0,
            0.0,
            360.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        let original = circle.control_points().unwrap().to_vec();
        for lead in [4.0, -4.0] {
            let m = screw_of(Point3::ZERO, Vec3::Z, lead, 0.75, 1e-4).unwrap();
            let section = section_seam(&k, &[Curve::from(circle.clone())], &m).unwrap();
            assert_eq!(
                bspline_of(&section[0]).unwrap().control_points().unwrap(),
                original
            );
        }
        let m = screw_of(Point3::ZERO, Vec3::Z, 0.5, 0.75, 1e-4).unwrap();
        let section = section_seam(&k, &[Curve::from(circle)], &m).unwrap();
        assert_ne!(
            bspline_of(&section[0]).unwrap().control_points().unwrap()[0],
            original[0]
        );
    }

    /// An ellipse has area pi*a*b, hence screw volume pi*a*b*lead*turns.
    /// Even below recognition tolerance its poles must survive exactly: the
    /// non-circular point (10, b, 0) must never become (10, 1, 0).
    #[test]
    fn a_closed_non_circular_rational_section_keeps_its_shape() {
        use crate::nurbs::b_spline_curve::NurbCircleParam;

        let k = Kernel::default();
        let m = screw_of(Point3::ZERO, Vec3::Z, 0.5, 280.0 / 360.0, 1e-4).unwrap();
        let circle = BSplineCurve::create_circle_segment(
            3,
            &Axis2Placement::new(Point3::new(10.0, 0.0, 0.0), Vec3::X, Vec3::Y),
            1.0,
            0.0,
            360.0,
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        for b in [1.25, 1.0 + 1e-14] {
            let mut poles = circle.control_points().unwrap().to_vec();
            for p in &mut poles {
                p.y *= b;
            }
            let knots = circle.nurb_ref().unwrap().knots();
            let ellipse =
                BSplineCurve::from_data(3, poles.len() - 1, knots.len() - 1, 2, &poles, knots)
                    .unwrap();
            let section = section_seam(&k, &[Curve::from(ellipse)], &m).unwrap();
            let result = bspline_of(&section[0]).unwrap();
            let actual = result.control_points().unwrap();
            // Seam rotation can only permute original poles. Exact equality,
            // rather than a geometric tolerance, detects even the tiny ellipse.
            assert_eq!(actual.len(), poles.len());
            for p in &poles {
                assert!(actual.contains(p), "lost original pole {p:?}");
            }
            let (points, _) = result.control_polygon().unwrap();
            assert!(points.iter().any(|p| p.y.abs() > 1.0));
        }
    }

    #[test]
    fn screw_section_follows_the_cylinder_extension_in_both_orders() {
        use crate::math::Point2;
        use crate::surface::cone::Cone;
        use crate::surface::extend::Continuity;
        use crate::surface::side::BoxSide;

        let k = Kernel::default();
        let tolerance = 2.5e-6;
        let points = [Vec3::new(4.0, 0.0, -0.5), Vec3::new(6.0, 0.0, 0.5)];
        let profile = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 1,
            control_points: &points,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[2, 2],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        let motion = ScrewMotion::new(Vec3::ZERO, Vec3::Z, 2.5, None).unwrap();
        let definition = ProceduralSweep::create(&profile, motion, &[0.0, 0.25], &[0.125]).unwrap();
        let wall = offset_screw_support(&k, &definition, -0.2, tolerance).unwrap();
        let wall_domain = wall.natural_uv_domain_with_nurb(&k).unwrap();

        let cylinder = |radius| {
            Surface::from(Cone::new_cylinder_bounded(
                Vec3::new(0.0, 0.0, -0.1),
                -Vec3::X,
                -Vec3::Y,
                radius,
                0.0,
                360.0,
                2.0,
                false,
                false,
                false,
            ))
        };
        let source = cylinder(5.0);
        let extension = source
            .extended_sides_keeping_parameters(&k, &BoxSide::ALL, Continuity::Natural, 0.5)
            .unwrap()
            .surface;
        assert!(matches!(extension.kind(), SurfaceKind::BSpline(_)));
        let cylinder_domain = extension.natural_uv_domain_with_nurb(&k).unwrap();

        for wall_first in [true, false] {
            let section = wall
                .offset_screw_cylinder_section(
                    &k,
                    &wall_domain,
                    &source,
                    &extension,
                    &cylinder_domain,
                    tolerance,
                    wall_first,
                )
                .unwrap()
                .unwrap();
            let [curve] = section.curves_3d.as_slice() else {
                panic!("expected one section inside the cylinder's seam and ends");
            };
            let [deviation] = section.deviations.as_slice() else {
                panic!("expected a deviation bound for the section");
            };
            assert!(*deviation <= tolerance);
            let (surfaces, trims) = if wall_first {
                (
                    [&wall, &extension],
                    [section.surface1_uv_curves, section.surface2_uv_curves],
                )
            } else {
                (
                    [&extension, &wall],
                    [section.surface1_uv_curves, section.surface2_uv_curves],
                )
            };
            let interval = curve.natural_interval();
            for (surface, trims) in surfaces.into_iter().zip(trims) {
                let [Some(trim)] = trims.as_slice() else {
                    panic!("expected a trim on each surface");
                };
                assert_eq!(trim.natural_interval(), interval);
                for fraction in [0.0, 0.25, 0.5, 0.75, 1.0] {
                    let t = interval.evaluate(fraction);
                    let p = curve.evaluate_point(&k, t).unwrap();
                    let uv = trim.evaluate_point(&k, t).unwrap();
                    let q = surface.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap();
                    assert!(p.distance(q) <= *deviation + 1e-12);
                    assert!((det::hypot(p.x, p.y) - 5.0).abs() <= tolerance);
                }
            }
        }

        assert!(wall
            .offset_screw_cylinder_section(
                &k,
                &wall_domain,
                &cylinder(5.1),
                &extension,
                &cylinder_domain,
                tolerance,
                true,
            )
            .unwrap()
            .is_none());
    }

    #[test]
    fn stored_screw_offset_rebuilds_both_axial_lift_degrees() {
        use crate::surface::procedural_sweep::record::{face_sweep, sweep_of};

        let kernel = Kernel::default();
        let points = [Vec3::new(4.0, 0.0, -0.5), Vec3::new(6.0, 0.0, 0.5)];
        let profile = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 1,
            control_points: &points,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[2, 2],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        let motion = ScrewMotion::new(Vec3::ZERO, Vec3::Z, 2.5, None).unwrap();
        let definition =
            ProceduralSweep::create(&profile, motion, &[0.0, 0.25, 0.5], &[0.125, 0.125]).unwrap();
        let tolerance = 2.5e-6;
        for lift in [ScrewAxialLift::Quadratic, ScrewAxialLift::Cubic] {
            let wall = offset_screw_support_with_lift(&kernel, &definition, -0.2, tolerance, lift)
                .unwrap();
            let record = face_sweep(&kernel, &wall).unwrap().unwrap();
            assert!(record.bound <= tolerance);
            let mut reopened = wall.clone_for_evaluation().unwrap();
            reopened.set_sweep_definition(sweep_of(&record).unwrap());
            let checked = verified_screw_definition(&kernel, &reopened)
                .unwrap()
                .unwrap();
            assert!(checked.is_label());
            assert_eq!(retained_screw_lift(&reopened, checked), lift);
            // The read-back label conservatively widens the original bound.
            // Matching every stored control against the rebuilt chart is the check above.
            assert!(checked.bound() >= record.bound);
        }
    }

    #[test]
    fn neighboring_offset_flanks_keep_their_shared_physical_meridian() {
        use crate::math::Point2;
        use solidcore_kernel::surface::procedural_sweep::meridian_separator::build_meridian_separator;

        let origin = Vec3::new(-1.0, -64.0, 0.0);
        let points = [
            origin + Vec3::new(8.5, 0.0, -2.8),
            origin + Vec3::new(10.2, 0.0, -3.7),
        ];
        let profile = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 1,
            control_points: &points,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[2, 2],
            knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        let k = Kernel::default();
        let motion = ScrewMotion::new(origin, Vec3::Z, 2.5, None).unwrap();
        let station = 0.125;
        let radial = Vec3::new(det::cos(station), det::sin(station), 0.0);
        let normal = Vec3::Z.cross(radial);
        for distance in [0.1, -0.1] {
            let continued = |stations: [f64; 2]| {
                let half = (stations[1] - stations[0]) * 0.5;
                let source =
                    ProceduralSweep::create(&profile, motion.clone(), &stations, &[half]).unwrap();
                let offset = offset_screw_support(&k, &source, distance, 1e-5).unwrap();
                continue_screw_support(&k, offset.kept_sweep().unwrap(), 0.2, 0.02, 1e-5).unwrap()
            };
            let [a, b] = [continued([0.0, station]), continued([station, 0.25])];
            let [rail, trim_a, trim_b] = build_meridian_separator(
                &k,
                [a.kept_sweep().unwrap(), b.kept_sweep().unwrap()],
                Vec3::X,
                station,
                [Ivl::from(8.7), Ivl::from(9.9)],
                1e-5,
            )
            .unwrap()
            .unwrap();
            let interval = rail.natural_interval();
            assert_eq!(trim_a.natural_interval(), interval);
            assert_eq!(trim_b.natural_interval(), interval);
            for index in 0..=32 {
                let t = interval.evaluate(f64::from(index) / 32.0);
                let p = rail.evaluate_point(&k, t).unwrap();
                assert!((p - origin).dot(normal).abs() <= 1e-12, "{p:?}");
                for (wall, trim) in [(&a, &trim_a), (&b, &trim_b)] {
                    let uv = trim.evaluate_point(&k, t).unwrap();
                    let q = wall.evaluate_point(&k, Point2::new(uv.x, uv.y)).unwrap();
                    assert!(q.distance(p) <= 1e-5, "{p:?} {q:?}");
                }
            }
            for (parameter, radius) in [(interval.min(), 8.7), (interval.max(), 9.9)] {
                let p = rail.evaluate_point(&k, parameter).unwrap() - origin;
                assert!((p.dot(radial) - radius).abs() < 1e-10, "{p:?}");
            }
            // The stored cap may be slightly tilted after a design round trip.
            // A cylinder and that cap meet the wall at the meridian's first end
            // when the cap is anchored there.
            let target = rail.evaluate_point(&k, interval.min()).unwrap();
            let cap = Axis2Placement::new(
                target,
                Vec3::new(1.0, 0.0, 4.6e-16),
                Vec3::new(0.0, 1.0, 2.3e-16),
            );
            let mut cap_kernel = Kernel::default();
            let cylinder = crate::primitive::api_primitives::create_cylinder(
                &mut cap_kernel,
                origin,
                8.7,
                1.0,
            )
            .unwrap();
            let cylinder = cylinder
                .faces()
                .iter()
                .find_map(|(_, face)| {
                    let SurfaceKind::Cone(cone) = face.surface.as_ref()?.kind() else {
                        return None;
                    };
                    cone.is_cylinder().then_some(cone)
                })
                .unwrap();
            let corner =
                solidcore_kernel::surface::procedural_sweep::section_order::thread_cap_corner(
                    &k,
                    a.kept_sweep().unwrap(),
                    cylinder,
                    &cap,
                    1e-8,
                )
                .unwrap()
                .unwrap();
            assert!(corner.distance(target) <= 1e-8, "{corner:?} {target:?}");
        }
    }

    #[test]
    fn a_screw_support_keeps_the_exact_normal_and_original_source_after_two_moves() {
        let points = [Vec3::new(4.0, 0.0, -0.3), Vec3::new(5.0, 0.0, 0.25)];
        let profile = BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree: 1,
            control_points: &points,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: &[2, 2],
            knots: &[2.0, 4.0],
            knot_type: KnotType::Unspecified,
            weights: None,
            trim: None,
        })
        .unwrap();
        let motion = ScrewMotion::new(Vec3::ZERO, Vec3::Z, 1.5, None).unwrap();
        let original = ProceduralSweep::create(&profile, motion, &[0.0, 0.02], &[0.01]).unwrap();
        let k = Kernel::default();
        let first = offset_screw_support(&k, &original, 0.05, 1e-5).unwrap();
        let first = first.kept_sweep().unwrap();
        let second = offset_screw_support(&k, first, 0.01, 1e-5).unwrap();
        let second = second.kept_sweep().unwrap();
        let source = second.normal_offset_source().unwrap();
        assert_eq!(source.points, points);
        assert_eq!(source.parameters, [2.0, 4.0]);
        assert!((source.distance - 0.06).abs() < 1e-15);
        let at = crate::math::Point2::new(2.71, 0.016);
        let original = original.evaluate_definition(at, 1, 1).unwrap();
        let normal = original[1][0].cross(original[0][1]);
        let expected = original[0][0] + normal * (0.06 / normal.length());
        let actual = second.evaluate_definition_point(at).unwrap();
        assert!((expected - actual).length() < 1e-13);
        assert!(second.bound() <= 1e-5);
        let continued = continue_screw_support(&k, second, 0.02, 0.01, 1e-5).unwrap();
        let continued = continued.kept_sweep().unwrap();
        assert!(continued.profile().natural_interval().min() < 2.0);
        assert!(continued.profile().natural_interval().max() > 4.0);
        assert!(continued.stations().first().is_some_and(|a| *a < 0.0));
        assert!(continued.stations().last().is_some_and(|b| *b > 0.02));
        assert!((continued.evaluate_definition_point(at).unwrap() - actual).length() < 1e-13);
    }

    /// A square section off the axis, with the screw's origin off zero (so `o + (p - o)` is not
    /// `p` in floating point for some of its corners).
    fn screw_off_zero() -> (Screw, Vec<Point3>) {
        let o = Point3::new(0.1, 0.7, 0.3);
        let m = screw_of(o, Vec3::new(0.0, 0.0, 1.0), 1.5, 2.0, 1e-4).unwrap();
        let corners = vec![
            Point3::new(5.3, 0.7, 0.1),
            Point3::new(6.1, 0.7, 0.1),
            Point3::new(6.1, 0.7, 0.9),
            Point3::new(5.3, 0.7, 0.9),
        ];
        (m, corners)
    }

    #[test]
    fn the_start_cap_and_the_walls_first_station_are_the_same_points() {
        let k = Kernel::default();
        let (mut m, corners) = screw_off_zero();
        // Some corner must be one where o + (p - o) is not p, or the test proves nothing.
        assert!(corners.iter().any(|&p| m.o + (p - m.o) != p));
        for law in [None, Some(0.25)] {
            if let Some(offset) = law {
                m.e = Vec3::new(1.0, 0.0, 0.0);
                m.angles = vec![0.0];
                m.offsets = vec![offset];
            }
            let st = Stations::new(0.0, 1.0, 4);
            let cap = m.placement(0.0);
            for &p in &corners {
                let first = path(&m, p, &st).first().copied().unwrap();
                assert_eq!(first, p + m.shift(0.0), "the wall's first station");
                let mut edge = Curve::from(
                    Line::create_line_segment(3, p, p + Vec3::new(0.0, 0.0, 1.0), None).unwrap(),
                );
                edge.transform(&k, &cap, None).unwrap();
                assert_eq!(edge.ends(&k).unwrap().start, first, "the start cap's point");
            }
        }
    }

    #[test]
    fn the_end_cap_and_the_walls_last_station_are_the_same_points() {
        let k = Kernel::default();
        let (mut m, corners) = screw_off_zero();
        // Some corner must be one where the motion's own formula is not the cap's, or the
        // test proves nothing.
        let end = m.placement(m.total);
        let formula = |m: &Screw, p: Point3| {
            m.o + m.turn(p - m.o + m.shift(m.total), m.total) + m.k * m.lift(m.total)
        };
        assert!(corners
            .iter()
            .any(|&p| formula(&m, p) != end.transform_point(p)));
        for law in [None, Some(0.25)] {
            if let Some(offset) = law {
                m.e = Vec3::new(1.0, 0.0, 0.0);
                m.angles = vec![0.0, m.total];
                m.offsets = vec![0.0, offset];
            }
            let st = Stations::new(0.5 * m.total, m.total, 4);
            let cap = m.placement(m.total);
            for &p in &corners {
                let last = path(&m, p, &st).last().copied().unwrap();
                let mut edge = Curve::from(
                    Line::create_line_segment(3, p, p + Vec3::new(0.0, 0.0, 1.0), None).unwrap(),
                );
                edge.transform(&k, &cap, None).unwrap();
                assert_eq!(edge.ends(&k).unwrap().start, last, "the end cap's point");
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
