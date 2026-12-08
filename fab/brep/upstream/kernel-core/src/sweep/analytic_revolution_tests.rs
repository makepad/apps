
    use super::*;
    use crate::curve::curve::CurveKind;
    use crate::geom::axis2_placement::Axis2Placement;
    use crate::nurbs::b_spline_curve::{BSplineCurve, NurbCircleParam};
    use crate::nurbs::b_spline_surface::BSplineSurface;

    fn bspline_rev(k: &Kernel, curve: &Curve, angle: f64) -> Surface {
        let CurveKind::BSpline(b) = curve.kind() else {
            panic!("B-spline profile")
        };
        Surface::from(
            BSplineSurface::create_surf_of_revolution_with_line_vector(
                k,
                b,
                None,
                Vec3::ZERO,
                Vec3::Z,
                angle,
                false,
                None,
            )
            .unwrap(),
        )
    }

    fn line(a: Vec3, b: Vec3) -> Curve {
        Curve::from(BSplineCurve::create_line_segment(3, a, b).unwrap())
    }

    /// The arc of radius `r` about `centre` in the XZ plane from `start` to `end`
    /// degrees, measured from `x` towards `y`.
    fn arc(centre: Vec3, x: Vec3, y: Vec3, r: f64, start: f64, end: f64) -> Curve {
        Curve::from(
            BSplineCurve::create_circle_segment(
                3,
                &Axis2Placement::new(centre, x, y),
                r,
                start,
                end,
                NurbCircleParam::Quadratic,
            )
            .unwrap(),
        )
    }

    fn kind(s: &Surface) -> &'static str {
        use crate::surface::surface::SurfaceKind;
        match s.kind() {
            SurfaceKind::Cone(c) if c.is_cylinder_class() => "cylinder",
            SurfaceKind::Cone(_) => "cone",
            SurfaceKind::Sphere(_) => "sphere",
            SurfaceKind::Torus(_) => "torus",
            _ => "other",
        }
    }

    /// The expected kind of a profile that keeps the B-spline surface.
    const UPSTREAM: &str = "upstream";

    /// Every profile kind, both ways along the curve: (name, curve, expected kind).
    fn profiles() -> Vec<(&'static str, Curve, &'static str)> {
        let mut out = vec![
            (
                "cylinder up",
                line(Vec3::new(2.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 3.0)),
                "cylinder",
            ),
            (
                "cylinder down",
                line(Vec3::new(2.0, 0.0, 3.0), Vec3::new(2.0, 0.0, 0.0)),
                "cylinder",
            ),
            (
                "cone up",
                line(Vec3::new(1.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 1.0)),
                "cone",
            ),
            (
                "cone down",
                line(Vec3::new(2.0, 0.0, 1.0), Vec3::new(1.0, 0.0, 0.0)),
                "cone",
            ),
            (
                "drill point",
                line(Vec3::new(1.0, 0.0, 1.0), Vec3::new(0.0, 0.0, 0.0)),
                "cone",
            ),
            (
                "apex first",
                line(Vec3::new(0.0, 0.0, 2.0), Vec3::new(1.5, 0.0, 0.0)),
                "cone",
            ),
        ];
        // the partial sphere's half circle: x = -Z, z = Y, pole to pole
        out.push((
            "half circle",
            arc(Vec3::ZERO, -Vec3::Z, Vec3::X, 3.0, 0.0, 180.0),
            "sphere",
        ));
        out.push((
            "half circle down",
            arc(Vec3::ZERO, Vec3::Z, Vec3::X, 3.0, 0.0, 180.0),
            "sphere",
        ));
        out.push((
            "dome",
            arc(Vec3::ZERO, Vec3::X, Vec3::Z, 2.0, 0.0, 90.0),
            "sphere",
        ));
        out.push((
            "dome down",
            arc(Vec3::ZERO, Vec3::Z, Vec3::X, 2.0, 0.0, 90.0),
            "sphere",
        ));
        // a full minor circle from its outer point (tube angle 0)
        out.push((
            "minor circle",
            arc(Vec3::new(5.0, 0.0, 0.0), Vec3::X, Vec3::Z, 1.5, 0.0, 360.0),
            "torus",
        ));
        out.push((
            "minor circle reversed",
            arc(Vec3::new(5.0, 0.0, 0.0), Vec3::X, -Vec3::Z, 1.5, 0.0, 360.0),
            "torus",
        ));
        // full minor circles from another point (the torus's iso circles there are
        // whole since #899). The partial torus's circle: x = -Z, about Y, from the
        // bottom
        out.push((
            "minor circle from the bottom",
            arc(Vec3::new(5.0, 0.0, 0.0), -Vec3::Z, Vec3::X, 1.5, 0.0, 360.0),
            "torus",
        ));
        out.push((
            "minor circle from the bottom reversed",
            arc(
                Vec3::new(5.0, 0.0, 0.0),
                -Vec3::Z,
                -Vec3::X,
                1.5,
                0.0,
                360.0,
            ),
            "torus",
        ));
        out.push((
            "horn minor circle",
            arc(
                Vec3::new(5.0, 0.0, 0.0),
                -Vec3::Z,
                Vec3::X,
                5.0,
                -180.0,
                180.0,
            ),
            "torus",
        ));
        out.push((
            "fillet arc",
            arc(
                Vec3::new(4.0, 0.0, 1.0),
                Vec3::X,
                Vec3::Z,
                1.0,
                270.0,
                360.0,
            ),
            "torus",
        ));
        out.push((
            "fillet arc reversed",
            arc(Vec3::new(4.0, 0.0, 1.0), Vec3::Z, Vec3::X, 1.0, 0.0, 90.0),
            "torus",
        ));
        out
    }

    #[test]
    fn each_profile_curve_sweeps_its_analytic_surface_in_the_b_spline_layout() {
        let k = Kernel::default();
        for angle in [90.0, 200.0, 360.0] {
            for (name, curve, expected) in profiles() {
                let reference = bspline_rev(&k, &curve, angle);
                for r in [None, Some(&reference)] {
                    let s = analytic_revolution(&k, &curve, Vec3::ZERO, Vec3::Z, angle, 1e-6, r)
                        .unwrap();
                    assert_eq!(
                        s.as_ref().map_or(UPSTREAM, kind),
                        expected,
                        "{name} {angle}"
                    );
                }
            }
        }
    }

    /// The distance from `p`, turned back into the half-plane `y = 0, x >= 0`, to the
    /// line or circle the profile lies on.
    fn off_profile(curve: &Curve, p: Vec3) -> f64 {
        let k = Kernel::default();
        let q = Vec3::new((p.x * p.x + p.y * p.y).sqrt(), 0.0, p.z);
        let ends = curve.ends(&k).unwrap();
        if let Some((frame, r, _, _)) = curve.is_arc(&k, 8, 1e-9).unwrap() {
            return ((q - frame.origin()).length() - r).abs();
        }
        let d = (ends.end - ends.start).unitize().unwrap();
        (q - ends.start).cross(d).length()
    }

    #[test]
    fn the_analytic_surface_is_the_swept_one() {
        let k = Kernel::default();
        for (name, curve, expected) in profiles() {
            if expected == UPSTREAM {
                continue;
            }
            let reference = bspline_rev(&k, &curve, 120.0);
            let s = analytic_revolution(
                &k,
                &curve,
                Vec3::ZERO,
                Vec3::Z,
                120.0,
                1e-6,
                Some(&reference),
            )
            .unwrap()
            .unwrap();
            let a = s.natural_uv_domain_if_built();
            for i in 0..=6 {
                for j in 0..=6 {
                    let (f, g) = (f64::from(i) / 6.0, f64::from(j) / 6.0);
                    let p = s.evaluate_point(&k, a.evaluate(f, g)).unwrap();
                    assert!(off_profile(&curve, p) < 1e-9, "{name} {f} {g}: {p:?}");
                    let azimuth = det::atan2(p.y, p.x).to_degrees();
                    if det::hypot(p.x, p.y) > 1e-3 {
                        assert!(
                            (-1e-9..=120.0 + 1e-9).contains(&azimuth),
                            "{name}: {azimuth}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn a_curve_only_near_an_arc_keeps_the_upstream_surface() {
        // sweep.api_surfaces gen0102: a 0.1 mm wave lies within a 1e-6 tolerance of an
        // arc, but its B-spline surface is not that torus (2.2e-7 off at a corner)
        let k = Kernel::default();
        let ys = [
            4.6447970745125225e-5,
            4.436047980382209e-5,
            3.1159569933491e-5,
            2.843411450601963e-5,
            1.5526105242107882e-5,
            2.5365927447340398e-5,
        ];
        let points: Vec<_> = ys
            .iter()
            .enumerate()
            .map(|(i, &y)| Vec3::new(2e-5 * i as f64, y, 0.0))
            .collect();
        let wave = Curve::from(crate::primitive::api_curves::create_curve(&points).unwrap());
        for tol in [1e-6, 1e-9] {
            let r = analytic_revolution(&k, &wave, Vec3::ZERO, Vec3::X, 180.03, tol, None);
            assert!(r.unwrap().is_none(), "{tol}");
        }
        // true lines and arcs still qualify at any scale
        for s in [1e-5, 1.0, 1e5] {
            let cases = [
                (
                    line(Vec3::new(2.0, 0.0, 0.0) * s, Vec3::new(1.0, 0.0, 3.0) * s),
                    "cone",
                ),
                (
                    arc(
                        Vec3::new(5.0, 0.0, 0.0) * s,
                        Vec3::X,
                        Vec3::Z,
                        1.5 * s,
                        0.0,
                        360.0,
                    ),
                    "torus",
                ),
                (
                    arc(Vec3::ZERO, Vec3::X, Vec3::Z, 2.0 * s, 0.0, 90.0),
                    "sphere",
                ),
            ];
            for (c, expected) in cases {
                let reference = bspline_rev(&k, &c, 90.0);
                let r =
                    analytic_revolution(&k, &c, Vec3::ZERO, Vec3::Z, 90.0, 1e-6, Some(&reference))
                        .unwrap()
                        .unwrap_or_else(|| panic!("{expected} at {s}"));
                assert_eq!(kind(&r), expected, "{s}");
            }
        }
    }

    #[test]
    fn tube_ranges_stay_inside_a_turn_each_way() {
        assert_eq!(tube_range(-90.0, 360.0), (-90.0, 270.0));
        assert_eq!(tube_range(0.0, 360.0), (0.0, 360.0));
        assert_eq!(tube_range(-1e-14, 360.0), (0.0, 360.0));
        assert_eq!(tube_range(270.0, 90.0), (270.0, 360.0));
        assert_eq!(tube_range(300.0, 90.0), (-60.0, 30.0));
        assert_eq!(tube_range(-180.0, 360.0), (-180.0, 180.0));
    }

    #[test]
    fn other_curves_keep_the_upstream_surface() {
        let k = Kernel::default();
        let none = |c: &Curve| {
            analytic_revolution(&k, c, Vec3::ZERO, Vec3::Z, 90.0, 1e-6, None)
                .unwrap()
                .is_none()
        };
        // perpendicular to the axis (a plane), on the axis, skew to the axis
        assert!(none(&line(
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(2.0, 0.0, 0.0)
        )));
        assert!(none(&line(Vec3::ZERO, Vec3::new(0.0, 0.0, 2.0))));
        assert!(none(&line(
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 1.0)
        )));
        // an arc not in a plane through the axis
        assert!(none(&arc(
            Vec3::new(4.0, 0.0, 0.0),
            Vec3::X,
            Vec3::Y,
            1.0,
            0.0,
            90.0
        )));
        // an arc in a plane through the axis, crossing to its other side
        assert!(none(&arc(Vec3::ZERO, Vec3::X, Vec3::Z, 2.0, 0.0, 270.0)));
        // no turn, no axis
        let c = line(Vec3::new(2.0, 0.0, 0.0), Vec3::new(2.0, 0.0, 3.0));
        assert!(
            analytic_revolution(&k, &c, Vec3::ZERO, Vec3::Z, 0.0, 1e-6, None)
                .unwrap()
                .is_none()
        );
        assert!(
            analytic_revolution(&k, &c, Vec3::ZERO, Vec3::ZERO, 90.0, 1e-6, None)
                .unwrap()
                .is_none()
        );
    }

    /// tangency-labs/solidcraft#17085: a line almost square to the axis that rises less along
    /// it than `Cone::MIN_HEIGHT` gives no analytic surface, so the caller keeps its own (a
    /// whole turn's surface of revolution): `Cone::is_nurb_surface_cone` refuses a cone that
    /// low, and a body with one does not read back. A rise of 1e-9 is under the fit tolerance
    /// (about 2e-9 here) and is already refused as perpendicular, before the height floor; the
    /// other rises below the floor reach it. The line starts at z = 0, so the cone's height is the rise exactly.
    #[test]
    fn a_cone_lower_than_the_recogniser_floor_keeps_the_surface_of_revolution() {
        let k = Kernel::default();
        let sweep = |rise: f64| {
            let c = line(Vec3::new(1.0, 0.0, 0.0), Vec3::new(1.01, 0.0, rise));
            analytic_revolution(&k, &c, Vec3::ZERO, Vec3::Z, 360.0, 1e-6, None).unwrap()
        };
        let kept: Vec<_> = [1e-9, 1e-8, 1e-7, -1e-7, 9e-7, 9.99e-7]
            .into_iter()
            .filter_map(|rise| sweep(rise).map(|s| format!("{rise:e}: {}", kind(&s))))
            .collect();
        assert!(kept.is_empty(), "{kept:?}");
        // At the floor and just above it the sweep still writes the cone. The recogniser can
        // still refuse some of these cones: by its other tests, and at the floor because it
        // measures the height between the NURB's circle centres, not as the sweep does, so
        // a cone just at the floor here can be just under it there (tracked in
        // tangency-labs/solidcraft#18226). This does not assert that they read back.
        for rise in [1e-6, 1.000_000_1e-6, 1.5e-6, 2e-6, 1e-5] {
            let s = sweep(rise);
            assert_eq!(s.as_ref().map_or("none", kind), "cone", "{rise:e}");
        }
    }

    /// WR-471 (the fork's c4209ab): a half circle of radius 5 whose centre, and so both
    /// ends, are off the axis by less than the caller's tolerance 1e-6 (probe batch 53i).
    /// The sphere is centred on the axis through both ends and the ends, which the sweep
    /// takes to be on the axis, are its poles: latitudes exactly -90 and 90 (the port's
    /// earlier rule gave -89.9999966 and 89.9999966 for 3e-7, a parallel of radius 3e-7).
    #[test]
    fn wr471_arc_ends_within_tolerance_of_the_axis_are_the_poles() {
        use crate::surface::surface::SurfaceKind;
        let k = Kernel::default();
        for off in [3e-7, 9e-7] {
            let c = arc(Vec3::new(off, 0.0, 0.0), -Vec3::Z, Vec3::X, 5.0, 0.0, 180.0);
            let tol = 1e-6_f64.min(FIT_REL * (1.0 + 5.0));
            let (s, reversed) = candidate(&k, &c, Vec3::ZERO, Vec3::Z, 360.0, tol, 1e-6, 0.0)
                .unwrap()
                .unwrap();
            assert!(!reversed, "{off}");
            let SurfaceKind::Sphere(sphere) = s.kind() else {
                panic!("{off}: {}", kind(&s))
            };
            let d = sphere.step_uv_domain();
            assert_eq!((d.min().y, d.max().y), (-90.0, 90.0), "{off}");
            // the fork's radius, from the ends' heights and distances from the axis
            let ends = c.ends(&k).unwrap();
            let (frame, ..) = c.is_arc(&k, 8, tol).unwrap().unwrap();
            let radial = |p: Point3| Vec3::new(p.x, p.y, 0.0).length();
            let (r0, r1) = (radial(ends.start), radial(ends.end));
            let (a0, a1) = (
                ends.start.z - frame.origin().z,
                ends.end.z - frame.origin().z,
            );
            let h = 0.5 * (a0 + a1) + 0.5 * (r1 - r0) * (r1 + r0) / (a1 - a0);
            let (a0, a1) = (a0 - h, a1 - h);
            let want = 0.5 * ((a0 * a0 + r0 * r0).sqrt() + (a1 * a1 + r1 * r1).sqrt());
            assert_eq!(sphere.radius(), want, "{off}");
            for lat in [-90.0, 90.0] {
                let pole = sphere
                    .evaluate_step_point(crate::geom::vector2d::Point2::new(0.0, lat))
                    .unwrap();
                assert!(det::hypot(pole.x, pole.y) <= 1e-12, "{off} {lat}: {pole:?}");
            }
        }
    }

    /// WR-471, our own corner and boundary tests skipped for the fork's sphere: the same
    /// half circles, their ends off the axis by more than the fit tolerance but within
    /// the caller's 1e-6, give the sphere with true poles the fork gives, with and
    /// without the B-spline reference (whose ends are parallels of radius 3e-7, 9e-7).
    #[test]
    fn wr471_sphere_with_poles_on_the_axis_replaces_the_b_spline() {
        use crate::surface::surface::SurfaceKind;
        let k = Kernel::default();
        for off in [3e-7, 9e-7] {
            let c = arc(Vec3::new(off, 0.0, 0.0), -Vec3::Z, Vec3::X, 5.0, 0.0, 180.0);
            assert!(off > FIT_REL * (1.0 + 5.0));
            let reference = bspline_rev(&k, &c, 360.0);
            for given in [None, Some(&reference)] {
                let s = analytic_revolution(&k, &c, Vec3::ZERO, Vec3::Z, 360.0, 1e-6, given)
                    .unwrap()
                    .unwrap_or_else(|| panic!("{off} {}: the B-spline stays", given.is_some()));
                let SurfaceKind::Sphere(sphere) = s.kind() else {
                    panic!("{off}: {}", kind(&s))
                };
                let d = sphere.step_uv_domain();
                assert_eq!((d.min().y, d.max().y), (-90.0, 90.0), "{off}");
                let n = s.natural_uv_domain_with_nurb(&k).unwrap();
                for (u, v) in [(0.0, 0.0), (0.0, 1.0), (1.0, 0.0), (1.0, 1.0)] {
                    let pole = s.evaluate_point(&k, n.evaluate(u, v)).unwrap();
                    assert!(
                        det::hypot(pole.x, pole.y) <= 1e-12,
                        "{off} {u} {v}: {pole:?}"
                    );
                }
            }
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
