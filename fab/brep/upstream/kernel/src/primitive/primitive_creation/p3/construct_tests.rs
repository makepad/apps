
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

    /// An annulus swept along a line and a tangent quarter arc gets its two caps
    /// with the opt-in: each wall is two faces, one per path piece (WR-404).
    #[test]
    fn issue_411_holed_profile_sweeps_along_a_curved_path() {
        use crate::geom::attribute::{AttributeStore, ObjectKey};
        use crate::mass::integrator::properties::{brep_volume, PropertyAttributes};
        use crate::nurbs::b_spline_curve::p1::NurbCircleParam;
        use crate::primitive::api_curves::create_circle;
        use crate::sweep::api_brep::create_curve_sweep;

        let o = Vec3::new(0.0, 0.0, 0.0);
        let line = BSplineCurve::create_line_segment(3, o, Vec3::new(0.0, 0.0, 10.0)).unwrap();
        let arc = BSplineCurve::create_arc_from_points(
            Vec3::new(10.0, 0.0, 10.0),
            Vec3::new(0.0, 0.0, 10.0),
            Vec3::new(10.0, 0.0, 20.0),
            NurbCircleParam::Quadratic,
        )
        .unwrap();
        let k0 = Kernel::default();
        let mut built = CompositeCurve::build_composites_from_curves(
            &k0,
            vec![Curve::from(line), Curve::from(arc)],
            1e-6,
            0.0,
        )
        .unwrap();
        let path = Curve::from(built.composites[0].make_composite_nurb().unwrap());
        let outer = Curve::from(create_circle(o, 2.0).unwrap());
        let inner = Curve::from(create_circle(o, 1.0).unwrap());
        let options = SweepOptions {
            cap_ends: true,
            ..SweepOptions::default()
        };

        let store = AttributeStore::default();
        let key_of = |_| ObjectKey(0);
        let attributes = PropertyAttributes {
            store: &store,
            key_of: &key_of,
        };
        let mut k = Kernel::default();
        let sweep = |k: &mut Kernel, profile: &[Option<&Curve>]| {
            let swept =
                create_curve_sweep(k, profile, Some(&path), None, None, Some(&options)).unwrap();
            assert_eq!(swept.start_faces.len(), 1);
            assert_eq!(swept.end_faces.len(), 1);
            assert!(crate::topology::brep::p2::is_manifold_solid(&swept.brep).unwrap());
            swept
        };
        let mut outer_solid = sweep(&mut k, &[Some(&outer)]).brep;
        let solid_outer = brep_volume(&k, &mut outer_solid, 1e-6, &attributes).unwrap();

        let mut pipe = sweep(&mut k, &[Some(&outer), Some(&inner)]);
        // each cap is the annulus: the outer loop and the hole
        for cap in [pipe.start_faces[0], pipe.end_faces[0]] {
            let loops = crate::topology::face::p2::loops(&pipe.brep, cap, false, None).unwrap();
            assert_eq!(loops.len(), 2);
        }
        // (the precise integration is not trusted to 1e-3 across this path's C1 joint,
        // tangency-labs/solidcore#384, so only the hole's removal is checked)
        let volume = brep_volume(&k, &mut pipe.brep, 1e-6, &attributes).unwrap();
        assert!(
            volume > 0.0 && volume < 0.9 * solid_outer,
            "volume {volume}, outer {solid_outer}"
        );
    }

// Modified for Makepad by fab/brep/sync/tool (fab/brep/SYNC.md): T1.
