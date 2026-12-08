
    use super::*;
    use crate::curve::line::Line;
    use crate::geom::extent1d::Extent1d;
    use crate::kernel::Kernel;

    fn canonical(
        degree: usize,
        points: &[Vec3],
        multiplicities: &[usize],
        knots: &[f64],
        weights: Option<&[f64]>,
    ) -> BSplineCurve {
        use crate::nurbs::b_spline_curve::{BSplineCurveForm, CanonicalData, KnotType};
        BSplineCurve::create_canonical(&CanonicalData {
            dim: 3,
            degree,
            control_points: points,
            form: BSplineCurveForm::Unspecified,
            knot_multiplicities: multiplicities,
            knots,
            knot_type: KnotType::Unspecified,
            weights,
            trim: None,
        })
        .unwrap()
    }

    /// The near-singular refusal is for a closed path only: a path returns to its start
    /// when its end point lies within the tolerance of its start point, and an open path
    /// (a line, an arc, a loop with a gap) does not.
    #[test]
    fn a_path_returns_to_its_start_only_when_it_closes() {
        let tol = 1e-6;
        let square = |gap: f64| {
            let points = [
                Vec3::ZERO,
                Vec3::new(10.0, 0.0, 0.0),
                Vec3::new(10.0, 10.0, 0.0),
                Vec3::new(0.0, 10.0, 0.0),
                Vec3::new(0.0, gap, 0.0),
            ];
            canonical(
                1,
                &points,
                &[2, 1, 1, 1, 2],
                &[0.0, 0.25, 0.5, 0.75, 1.0],
                None,
            )
        };
        assert!(path_returns_to_its_start(&square(0.0), tol).unwrap());
        assert!(path_returns_to_its_start(&square(1e-7), tol).unwrap());
        assert!(!path_returns_to_its_start(&square(1e-3), tol).unwrap());
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let points = [
            Vec3::new(1.0, 0.0, 0.0),
            Vec3::new(1.0, 1.0, 0.0),
            Vec3::new(0.0, 1.0, 0.0),
        ];
        let arc = canonical(
            2,
            &points,
            &[3, 3],
            &[0.0, 1.0],
            Some(&[1.0, half, 1.0][..]),
        );
        assert!(!path_returns_to_its_start(&arc, tol).unwrap());
    }

    /// A review case on #17100: a closed path whose parameter dwells near its start. The
    /// square loop of side `10 s` spends 90% of its parameter on its first `1e-9 s`, so
    /// the quarter, half and three-quarter points all lie within the tolerance of the
    /// start. The Greville points (the polyline's corners) still certify that it leaves.
    /// Scaled until the whole loop fits inside the tolerance, no point certifies it.
    #[test]
    fn a_loop_that_dwells_near_its_start_still_leaves_it() {
        let tol = 1e-6;
        let loop_of = |s: f64| {
            let points = [
                Vec3::ZERO,
                Vec3::new(1e-9 * s, 0.0, 0.0),
                Vec3::new(10.0 * s, 0.0, 0.0),
                Vec3::new(10.0 * s, 10.0 * s, 0.0),
                Vec3::new(0.0, 10.0 * s, 0.0),
                Vec3::ZERO,
            ];
            canonical(
                1,
                &points,
                &[2, 1, 1, 1, 1, 2],
                &[0.0, 0.9, 0.92, 0.94, 0.96, 1.0],
                None,
            )
        };
        let path = loop_of(1.0);
        let start = path.evaluate_point(0.0).unwrap();
        for t in [0.25, 0.5, 0.75] {
            assert!(start.distance(path.evaluate_point(t).unwrap()) < tol);
        }
        assert!(path_leaves_its_start(&path, tol).unwrap());
        assert!(!path_leaves_its_start(&loop_of(1e-8), tol).unwrap());
    }

    /// A rational quarter circle of radius `r` about a far centre: the enclosure counts
    /// the weights and the division. Radius 1 at 1e12 from the origin still leaves a
    /// ball of 1e-6 (the enclosed rounding there is about 1e-2); radius 1e-8 near the origin
    /// stays inside it.
    #[test]
    fn a_rational_arc_leaves_its_start_by_its_radius() {
        let half = std::f64::consts::FRAC_1_SQRT_2;
        let arc = |centre: Vec3, r: f64| {
            let points = [
                centre + Vec3::new(r, 0.0, 0.0),
                centre + Vec3::new(r, r, 0.0),
                centre + Vec3::new(0.0, r, 0.0),
            ];
            canonical(
                2,
                &points,
                &[3, 3],
                &[0.0, 1.0],
                Some(&[1.0, half, 1.0][..]),
            )
        };
        assert!(path_leaves_its_start(&arc(Vec3::new(1e12, 0.0, 0.0), 1.0), 1e-6).unwrap());
        assert!(path_leaves_its_start(&arc(Vec3::new(1.0, 2.0, 3.0), 1.0), 1e-6).unwrap());
        assert!(!path_leaves_its_start(&arc(Vec3::new(1.0, 2.0, 3.0), 1e-8), 1e-6).unwrap());
    }

    #[test]
    fn closed_sections_allow_proportional_rational_weights() {
        use crate::nurbs::b_spline_curve::p1::KnotType;
        use crate::nurbs::b_spline_surface::p1::{BSplineSurfaceForm, CanonicalSurfaceData};

        let k = Kernel::default();
        let mut points = [Vec3::ZERO, Vec3::Y, Vec3::Z, Vec3::ZERO, Vec3::Y, Vec3::Z];
        for expected in [true, false] {
            if !expected {
                points[4] += 0.1 * Vec3::X;
            }
            let surface = BSplineSurface::create_canonical(&CanonicalSurfaceData {
                u_degree: 1,
                v_degree: 2,
                control_points: &points,
                form: BSplineSurfaceForm::Unspecified,
                u_multiplicities: &[2, 2],
                v_multiplicities: &[3, 3],
                u_knots: &[0.0, 1.0],
                v_knots: &[0.0, 1.0],
                knot_type: KnotType::Unspecified,
                weights: Some(&[1.0, 0.5, 1.0, 2.0, 1.0, 2.0]),
                uv_domain: None,
            })
            .unwrap();
            assert_eq!(
                sweep_ends_coincide(&k, &surface, false, 1e-6).unwrap(),
                expected
            );
        }
        // Equal control points far from the anchor whose weight ratios both round to 3:
        // the exact bases differ, and the sections lie about 1.85e-7 apart midway.
        let far = 1e10 * Vec3::X;
        let points = [Vec3::ZERO, far, Vec3::ZERO, far];
        let surface = BSplineSurface::create_canonical(&CanonicalSurfaceData {
            u_degree: 1,
            v_degree: 1,
            control_points: &points,
            form: BSplineSurfaceForm::Unspecified,
            u_multiplicities: &[2, 2],
            v_multiplicities: &[2, 2],
            u_knots: &[0.0, 1.0],
            v_knots: &[0.0, 1.0],
            knot_type: KnotType::Unspecified,
            weights: Some(&[1.0, 1.0 + f64::EPSILON, 3.0, 3.0 + 2.0 * f64::EPSILON]),
            uv_domain: None,
        })
        .unwrap();
        assert!(!sweep_ends_coincide(&k, &surface, false, 1e-8).unwrap());
    }

    // An imported line may have last-bit differences between its analytic data
    // and cached NURB. Virtual evaluations must continue to use the analytic data.
    fn imported_line(point: Vec3, vector: Vec3, scale: f64) -> Curve {
        let cached_point = Vec3::new(f64::from_bits(point.x.to_bits() + 2), point.y, point.z);
        let base =
            BSplineCurve::create_line_segment(3, cached_point, cached_point + scale * vector)
                .unwrap();
        Curve::from(Line::from_parts(
            base,
            point,
            vector,
            Extent1d::from_min_max(0.0, 1.0),
            scale,
            false,
        ))
    }

    #[test]
    fn swung_builder_materializes_lazy_line_nurbs() -> Result<()> {
        let kernel = Kernel::default();
        let p0 = Vec3::new(1.0, 0.0, 0.0);
        let p1 = Vec3::new(1.0, 0.0, 1.0);
        let t0 = Vec3::new(2.0, -1.0, 0.0);
        let t1 = Vec3::new(2.0, 1.0, 0.0);
        let profile = Line::create_line_segment(3, p0, p1, None)?;
        let path = Line::create_line_segment(3, t0, t1, None)?;
        let expected = Surface::from(BSplineSurface::create_swung_surface(
            profile.base(),
            path.base(),
            0.5,
        )?);
        let lazy_profile = Line::from_points(p0, p1, 3);
        let lazy_path = Line::from_points(t0, t1, 3);
        assert!(lazy_profile.base().gw_nurb().is_none());
        assert!(lazy_path.base().gw_nurb().is_none());
        // Each input must reach its own virtual MakeNurb, including when both
        // caches are empty. The old base copies fail before building a surface.
        for (profile, path) in [
            (lazy_profile.clone(), path.clone()),
            (profile, lazy_path.clone()),
            (lazy_profile, lazy_path),
        ] {
            let surface = Surface::from(swung_surface(
                &kernel,
                &Curve::from(path),
                &Curve::from(profile),
                0.5,
            )?);
            let domain = surface.natural_uv_domain_if_built();
            assert_eq!(domain, expected.natural_uv_domain_if_built());
            for i in 0..=4 {
                for j in 0..=4 {
                    let uv = domain.evaluate(f64::from(i) / 4.0, f64::from(j) / 4.0);
                    assert_eq!(
                        surface.evaluate_point(&Kernel::default(), uv)?,
                        expected.evaluate_point(&Kernel::default(), uv)?,
                    );
                }
            }
        }
        Ok(())
    }

    #[test]
    fn swung_builder_keeps_an_existing_cached_nurb() -> Result<()> {
        let kernel = Kernel::default();
        let profile = imported_line(Vec3::new(2.0, 0.0, 0.0), Vec3::Z, 1.0);
        let path = Curve::from(Line::from_points(Vec3::X, Vec3::X + Vec3::Y, 3));
        let surface = Surface::from(swung_surface(&kernel, &path, &profile, 1.0)?);
        let uv = surface.natural_uv_domain_if_built().min();
        let point = surface.evaluate_point(&kernel, uv)?;
        // Surface construction uses the existing NURB, even though scale
        // initialization above must use the original analytic evaluations.
        assert_eq!(point.x, f64::from_bits(2.0_f64.to_bits() + 2));
        assert_ne!(point.x, 2.0);
        Ok(())
    }

    #[test]
    fn swung_scale_keeps_analytic_profile_when_no_plane_intersection_exists() {
        let kernel = Kernel::default();
        let path = Curve::from(BSplineCurve::create_line_segment(3, Vec3::ZERO, Vec3::X).unwrap());
        let profile = imported_line(Vec3::new(2.0, 2.0, 0.0), Vec3::Z, 1.0);
        assert_eq!(
            swung_curve_scale(&kernel, &path, &profile, 1e-5).unwrap(),
            0.5
        );
        let sliced = Curve::from(super::super::geometry::bspline(&profile).unwrap());
        assert_ne!(
            swung_curve_scale(&kernel, &path, &sliced, 1e-5).unwrap(),
            0.5
        );
    }

    #[test]
    fn swung_scale_keeps_analytic_path_after_plane_intersection() {
        let kernel = Kernel::default();
        let path = imported_line(Vec3::new(2.0, -1.0, 0.0), Vec3::Y, 2.0);
        let profile =
            Curve::from(BSplineCurve::create_line_segment(3, Vec3::X, Vec3::X + Vec3::Z).unwrap());
        assert_eq!(
            swung_curve_scale(&kernel, &path, &profile, 1e-5).unwrap(),
            0.5
        );
        let sliced = Curve::from(super::super::geometry::bspline(&path).unwrap());
        assert_ne!(
            swung_curve_scale(&kernel, &sliced, &profile, 1e-5).unwrap(),
            0.5
        );
    }

    fn path_line(a: [f64; 3], b: [f64; 3]) -> BSplineCurve {
        BSplineCurve::create_line_segment(
            3,
            Vec3::new(a[0], a[1], a[2]),
            Vec3::new(b[0], b[1], b[2]),
        )
        .unwrap()
    }

    /// The ends of each piece of `pieces`; `None` for a piece that is no straight line.
    fn ends(pieces: &[BSplineCurve]) -> Vec<Option<(Point3, Point3)>> {
        pieces
            .iter()
            .map(|b| line_segment_ends(b).unwrap())
            .collect()
    }

    /// #24492: a path's 1 mm and 3 mm lines in a row along x become the one 4 mm line, and the
    /// quadratic after them is kept as it is.
    #[test]
    fn a_path_s_collinear_lines_join_into_one_line() {
        let quadratic = canonical(
            2,
            &[
                Vec3::new(4.0, 0.0, 0.0),
                Vec3::new(5.0, 0.0, 0.0),
                Vec3::new(6.0, 1.0, 0.0),
            ],
            &[3, 3],
            &[0.0, 1.0],
            None,
        );
        let pieces = vec![
            path_line([0.0; 3], [1.0, 0.0, 0.0]),
            path_line([1.0, 0.0, 0.0], [4.0, 0.0, 0.0]),
            quadratic,
        ];
        let out = join_collinear_path_lines(&pieces, 1e-5).unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(
            ends(&out)[0],
            Some((Vec3::new(0.0, 0.0, 0.0), Vec3::new(4.0, 0.0, 0.0)))
        );
        assert_eq!(out[1].degree().unwrap(), 2);
    }

    /// Lines that do not make one line stay apart: a path doubling back along its line, a joint
    /// 2e-5 off the line through the run's ends (over the tolerance 1e-5), a next line starting
    /// 9e-6 from the joint but 1.5e-5 off that line, and a rational degree-1 line (no straight
    /// piece by its form). A joint 2e-6 off the line joins: its lines' directions, carried the
    /// run's 3 mm, stay 6e-6 and 3e-6 off the line's.
    #[test]
    fn a_path_s_lines_that_are_not_one_line_stay_apart() {
        let tol = 1e-5;
        let kept = |pieces: Vec<BSplineCurve>| {
            let before = ends(&pieces);
            let out = join_collinear_path_lines(&pieces, tol).unwrap();
            assert_eq!(ends(&out), before);
        };
        kept(vec![
            path_line([0.0; 3], [2.0, 0.0, 0.0]),
            path_line([2.0, 0.0, 0.0], [1.0, 0.0, 0.0]),
        ]);
        kept(vec![
            path_line([0.0; 3], [1.0, 2e-5, 0.0]),
            path_line([1.0, 2e-5, 0.0], [3.0, 0.0, 0.0]),
        ]);
        kept(vec![
            path_line([0.0; 3], [1.0, 6e-6, 0.0]),
            path_line([1.0, 1.5e-5, 0.0], [3.0, 0.0, 0.0]),
        ]);
        let rational = canonical(
            1,
            &[Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)],
            &[2, 2],
            &[0.0, 1.0],
            Some(&[1.0, 2.0]),
        );
        let out = join_collinear_path_lines(
            &[rational, path_line([1.0, 0.0, 0.0], [3.0, 0.0, 0.0])],
            tol,
        )
        .unwrap();
        assert_eq!(out.len(), 2);
        let joined = join_collinear_path_lines(
            &[
                path_line([0.0; 3], [1.0, 2e-6, 0.0]),
                path_line([1.0, 2e-6, 0.0], [3.0, 0.0, 0.0]),
            ],
            tol,
        )
        .unwrap();
        assert_eq!(
            ends(&joined),
            vec![Some((Vec3::new(0.0, 0.0, 0.0), Vec3::new(3.0, 0.0, 0.0)))]
        );
    }

    /// A path's short first leg that runs off the line's direction is not joined into it, though
    /// its joint lies within the tolerance of the line through the run's ends: the leg from the
    /// origin to (d, d, 0), d a quarter of the tolerance 1e-5, runs at 45 degrees, the line
    /// through the run's ends at 0, and a curve sweep turns its profile with the path's direction.
    /// A leg whose direction, carried the run's length, stays within the tolerance joins.
    #[test]
    fn a_path_s_short_leg_off_the_line_s_direction_stays_apart() {
        let tol = 1e-5;
        let d = tol / 4.0;
        let pieces = vec![
            path_line([0.0; 3], [d, d, 0.0]),
            path_line([d, d, 0.0], [1.0, 0.0, 0.0]),
        ];
        let out = join_collinear_path_lines(&pieces, tol).unwrap();
        assert_eq!(ends(&out), ends(&pieces));
        let joined = join_collinear_path_lines(
            &[
                path_line([0.0; 3], [0.5, 2e-6, 0.0]),
                path_line([0.5, 2e-6, 0.0], [1.0, 0.0, 0.0]),
            ],
            tol,
        )
        .unwrap();
        assert_eq!(
            ends(&joined),
            vec![Some((Vec3::new(0.0, 0.0, 0.0), Vec3::new(1.0, 0.0, 0.0)))]
        );
    }

    /// A tolerance that is not finite is refused, whatever the pieces: with an infinite one,
    /// every forward-running run of lines would be joined into one line.
    #[test]
    fn a_path_s_join_refuses_a_tolerance_that_is_not_finite() {
        let pieces = vec![
            path_line([0.0; 3], [1.0, 1.0, 0.0]),
            path_line([1.0, 1.0, 0.0], [2.0, 0.0, 0.0]),
        ];
        for tol in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(join_collinear_path_lines(&pieces, tol).is_err(), "{tol}");
            assert!(join_collinear_path_lines(&[], tol).is_err(), "{tol}");
        }
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
